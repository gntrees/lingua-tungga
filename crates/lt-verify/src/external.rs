// External SMT solver adapter (z3-compatible SMT-LIB2 over stdin/stdout).
// Encodes quantifier-free linear integer formulas from solver.rs, runs a
// solver process with a bounded timeout, and parses sat/unsat/unknown plus
// simple `get-model` integer assignments.

use crate::solver::{Frac, Lin, F};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const DEFAULT_SOLVER_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub enum SolverBackend {
    Builtin,
    External { path: PathBuf, version: String },
}

impl SolverBackend {
    pub fn builtin() -> Self {
        SolverBackend::Builtin
    }

    pub fn name(&self) -> &'static str {
        match self {
            SolverBackend::Builtin => "builtin-linear",
            SolverBackend::External { .. } => "z3",
        }
    }

    pub fn version(&self) -> &str {
        match self {
            SolverBackend::Builtin => "0.1",
            SolverBackend::External { version, .. } => version,
        }
    }
}

/// Resolve a CLI `--solver` value. `None` is treated as builtin for library
/// callers; the CLI boundary separately rejects missing `--solver` for
/// `--level smt`.
pub fn resolve_backend(spec: Option<&str>) -> Result<SolverBackend, String> {
    match spec {
        None | Some("builtin") => Ok(SolverBackend::Builtin),
        Some("z3") => {
            let path = find_on_path("z3").ok_or_else(|| {
                "solver 'z3' not found on PATH; install z3 or pass --solver PATH".to_string()
            })?;
            let version = query_version(&path)?;
            Ok(SolverBackend::External { path, version })
        }
        Some(raw) => {
            let path = PathBuf::from(raw);
            let version = query_version(&path)?;
            Ok(SolverBackend::External { path, version })
        }
    }
}

fn is_executable_file(path: &Path) -> bool {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(_) => return false,
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn find_on_path(program: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let cand = dir.join(program);
        if is_executable_file(&cand) {
            return Some(cand);
        }
    }
    None
}

fn query_version(path: &Path) -> Result<String, String> {
    if !is_executable_file(path) {
        return Err(format!(
            "solver '{}' is missing or not executable",
            path.display()
        ));
    }
    let out = run_process_with_timeout(path, &["--version"], None, DEFAULT_SOLVER_TIMEOUT)?;
    let first = out
        .stdout
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("unknown");
    Ok(first.to_string())
}

// ---------- SMT-LIB2 encoding ----------

#[derive(Debug, Clone)]
pub struct SmtEncoding {
    pub text: String,
    /// original symbolic variable name -> SMT-LIB symbol
    pub symbols: BTreeMap<String, String>,
    /// SMT-LIB symbol -> original symbolic variable name
    pub reverse: BTreeMap<String, String>,
}

fn lin_diff(l: &Lin, r: &Lin) -> Lin {
    let mut t = l.t.clone();
    for (k, v) in &r.t {
        let prev = t.get(k).copied().unwrap_or_else(Frac::zero);
        let nv = prev.sub(*v);
        if nv.is_zero() {
            t.remove(k);
        } else {
            t.insert(k.clone(), nv);
        }
    }
    Lin { c: l.c.sub(r.c), t }
}

fn gcd_i128(mut a: i128, mut b: i128) -> i128 {
    if a < 0 {
        a = -a;
    }
    if b < 0 {
        b = -b;
    }
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    if a == 0 {
        1
    } else {
        a
    }
}

fn lcm_i128(a: i128, b: i128) -> i128 {
    if a == 0 || b == 0 {
        return 0;
    }
    let g = gcd_i128(a, b);
    (a / g) * b
}

fn int_lit(n: i128) -> String {
    if n < 0 {
        format!("(- {})", n.unsigned_abs())
    } else {
        n.to_string()
    }
}

fn bool_lit(v: bool) -> String {
    if v {
        "true".to_string()
    } else {
        "false".to_string()
    }
}

fn is_simple_symbol(s: &str) -> bool {
    let mut chars = s.chars();
    let first = match chars.next() {
        Some(c) => c,
        None => return false,
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return false;
    }
    !matches!(
        s,
        "true"
            | "false"
            | "and"
            | "or"
            | "not"
            | "let"
            | "ite"
            | "distinct"
            | "assert"
            | "check-sat"
            | "get-model"
            | "declare-const"
    )
}

fn collect_vars(f: &F, out: &mut BTreeSet<String>) {
    match f {
        F::Const(_) => {}
        F::Cmp { l, r, .. } => {
            for k in l.t.keys() {
                out.insert(k.clone());
            }
            for k in r.t.keys() {
                out.insert(k.clone());
            }
        }
        F::And(xs) | F::Or(xs) => {
            for x in xs {
                collect_vars(x, out);
            }
        }
        F::Not(x) => collect_vars(x, out),
    }
}

fn encode_cmp(
    op: &str,
    l: &Lin,
    r: &Lin,
    symbols: &BTreeMap<String, String>,
) -> Result<String, String> {
    let d = lin_diff(l, r);
    let mut den: i128 = 1;
    den = lcm_i128(den, d.c.d);
    for v in d.t.values() {
        den = lcm_i128(den, v.d);
    }
    let const_i: i128 = d.c.n * (den / d.c.d);
    let mut coeffs: BTreeMap<String, i128> = BTreeMap::new();
    for (name, v) in &d.t {
        let c = v.n * (den / v.d);
        if c != 0 {
            coeffs.insert(name.clone(), c);
        }
    }
    let smt_op = match op {
        "==" => "=",
        "!=" => "distinct",
        "<" => "<",
        "<=" => "<=",
        ">" => ">",
        ">=" => ">=",
        _ => return Err(format!("unsupported comparison operator '{}'", op)),
    };
    if coeffs.is_empty() {
        let holds = match op {
            "==" => const_i == 0,
            "!=" => const_i != 0,
            "<" => const_i < 0,
            "<=" => const_i <= 0,
            ">" => const_i > 0,
            ">=" => const_i >= 0,
            _ => return Err(format!("unsupported comparison operator '{}'", op)),
        };
        return Ok(bool_lit(holds));
    }
    let mut parts: Vec<String> = Vec::new();
    for (name, c) in coeffs {
        let sym = symbols
            .get(&name)
            .cloned()
            .unwrap_or_else(|| format!("|{}|", name));
        if c == 1 {
            parts.push(sym);
        } else if c == -1 {
            parts.push(format!("(- {})", sym));
        } else {
            parts.push(format!("(* {} {})", int_lit(c), sym));
        }
    }
    if const_i != 0 {
        parts.push(int_lit(const_i));
    }
    let lhs = if parts.len() == 1 {
        parts[0].clone()
    } else {
        format!("(+ {})", parts.join(" "))
    };
    Ok(format!("({} {} 0)", smt_op, lhs))
}

fn encode_formula_inner(f: &F, symbols: &BTreeMap<String, String>) -> Result<String, String> {
    match f {
        F::Const(v) => Ok(bool_lit(*v)),
        F::Cmp { op, l, r } => encode_cmp(op, l, r, symbols),
        F::And(xs) => {
            if xs.is_empty() {
                return Ok("true".to_string());
            }
            let mut parts = Vec::with_capacity(xs.len());
            for x in xs {
                parts.push(encode_formula_inner(x, symbols)?);
            }
            Ok(format!("(and {})", parts.join(" ")))
        }
        F::Or(xs) => {
            if xs.is_empty() {
                return Ok("false".to_string());
            }
            let mut parts = Vec::with_capacity(xs.len());
            for x in xs {
                parts.push(encode_formula_inner(x, symbols)?);
            }
            Ok(format!("(or {})", parts.join(" ")))
        }
        F::Not(x) => Ok(format!("(not {})", encode_formula_inner(x, symbols)?)),
    }
}

pub fn encode_formula(formula: &F) -> Result<SmtEncoding, String> {
    let mut var_set: BTreeSet<String> = BTreeSet::new();
    collect_vars(formula, &mut var_set);
    let mut symbols: BTreeMap<String, String> = BTreeMap::new();
    let mut reverse: BTreeMap<String, String> = BTreeMap::new();
    let mut used: BTreeSet<String> = BTreeSet::new();
    for (idx, name) in var_set.into_iter().enumerate() {
        let mut candidate = if is_simple_symbol(&name) {
            name.clone()
        } else {
            format!("v{}", idx)
        };
        if used.contains(&candidate) {
            let mut n = idx;
            loop {
                candidate = format!("v{}", n);
                if !used.contains(&candidate) {
                    break;
                }
                n += 1;
            }
        }
        used.insert(candidate.clone());
        symbols.insert(name.clone(), candidate.clone());
        reverse.insert(candidate, name);
    }
    let body = encode_formula_inner(formula, &symbols)?;
    let mut lines: Vec<String> = vec![
        "(set-logic QF_LIA)".to_string(),
        "(set-option :produce-models true)".to_string(),
    ];
    for sym in symbols.values() {
        lines.push(format!("(declare-const {} Int)", sym));
    }
    lines.push(format!("(assert {})", body));
    lines.push("(check-sat)".to_string());
    lines.push("(get-model)".to_string());
    Ok(SmtEncoding {
        text: lines.join("\n") + "\n",
        symbols,
        reverse,
    })
}

/// Encode a verification condition: path conditions ∧ ¬post.
pub fn encode_vc(conds: &[F], post: &F) -> Result<SmtEncoding, String> {
    let mut parts: Vec<F> = conds.to_vec();
    parts.push(F::Not(Box::new(post.clone())));
    let formula = if parts.len() == 1 {
        parts.into_iter().next().unwrap()
    } else {
        F::And(parts)
    };
    encode_formula(&formula)
}

// ---------- solver output parsing ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseStatus {
    Sat,
    Unsat,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct SolverResponse {
    pub status: ResponseStatus,
    pub model: BTreeMap<String, String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    LParen,
    RParen,
    Atom(String),
}

fn tokenize(text: &str) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == ';' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '(' {
            out.push(Tok::LParen);
            i += 1;
            continue;
        }
        if c == ')' {
            out.push(Tok::RParen);
            i += 1;
            continue;
        }
        if c == '"' {
            i += 1;
            let mut s = String::new();
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    s.push(chars[i + 1]);
                    i += 2;
                } else if chars[i] == '"' {
                    i += 1;
                    break;
                } else {
                    s.push(chars[i]);
                    i += 1;
                }
            }
            out.push(Tok::Atom(format!("\"{}\"", s)));
            continue;
        }
        if c == '|' {
            i += 1;
            let mut s = String::new();
            while i < chars.len() && chars[i] != '|' {
                s.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                i += 1;
            }
            out.push(Tok::Atom(s));
            continue;
        }
        let mut s = String::new();
        while i < chars.len()
            && !chars[i].is_whitespace()
            && chars[i] != '('
            && chars[i] != ')'
            && chars[i] != ';'
        {
            s.push(chars[i]);
            i += 1;
        }
        out.push(Tok::Atom(s));
    }
    Ok(out)
}

#[derive(Debug, Clone)]
enum SExpr {
    Atom(String),
    List(Vec<SExpr>),
}

fn parse_sexprs(toks: &[Tok]) -> Result<Vec<SExpr>, String> {
    fn parse_one(toks: &[Tok], idx: &mut usize, depth: usize) -> Result<SExpr, String> {
        if depth > 256 {
            return Err("solver model nesting too deep".to_string());
        }
        match toks.get(*idx) {
            None => Err("unexpected end of solver model".to_string()),
            Some(Tok::RParen) => Err("unexpected ')' in solver model".to_string()),
            Some(Tok::LParen) => {
                *idx += 1;
                let mut items = Vec::new();
                loop {
                    match toks.get(*idx) {
                        None => return Err("unclosed '(' in solver model".to_string()),
                        Some(Tok::RParen) => {
                            *idx += 1;
                            break;
                        }
                        Some(_) => items.push(parse_one(toks, idx, depth + 1)?),
                    }
                }
                Ok(SExpr::List(items))
            }
            Some(Tok::Atom(a)) => {
                *idx += 1;
                Ok(SExpr::Atom(a.clone()))
            }
        }
    }
    let mut idx = 0usize;
    let mut out = Vec::new();
    while idx < toks.len() {
        out.push(parse_one(toks, &mut idx, 0)?);
    }
    Ok(out)
}

fn sexpr_to_int(e: &SExpr) -> Result<String, String> {
    match e {
        SExpr::Atom(a) => {
            let n: i128 = a
                .parse()
                .map_err(|_| format!("non-integer model value '{}'", a))?;
            Ok(n.to_string())
        }
        SExpr::List(items) if items.len() == 2 => match &items[0] {
            SExpr::Atom(op) if op == "-" => {
                let inner = sexpr_to_int(&items[1])?;
                let n: i128 = inner
                    .parse()
                    .map_err(|_| format!("invalid negated model value '{}'", inner))?;
                let neg = n
                    .checked_neg()
                    .ok_or_else(|| "integer overflow in model value".to_string())?;
                Ok(neg.to_string())
            }
            _ => Err("unsupported model list value".to_string()),
        },
        _ => Err("unsupported model value".to_string()),
    }
}

fn collect_model_defs(exprs: &[SExpr], out: &mut BTreeMap<String, String>) -> Result<(), String> {
    for e in exprs {
        let items = match e {
            SExpr::List(items) => items,
            _ => continue,
        };
        let head = match items.first() {
            Some(SExpr::Atom(h)) => h.as_str(),
            _ => {
                collect_model_defs(items, out)?;
                continue;
            }
        };
        if head == "define-fun" {
            if items.len() < 5 {
                return Err("malformed define-fun in solver model".to_string());
            }
            let name = match &items[1] {
                SExpr::Atom(n) => n.clone(),
                _ => return Err("define-fun name is not a symbol".to_string()),
            };
            // Only constant assignments (no parameters) are needed here.
            let params_empty = matches!(&items[2], SExpr::List(p) if p.is_empty());
            if !params_empty {
                continue;
            }
            let value = sexpr_to_int(&items[items.len() - 1])?;
            out.insert(name, value);
        } else if head == "error" {
            continue;
        } else {
            collect_model_defs(items, out)?;
        }
    }
    Ok(())
}

pub fn parse_model(text: &str) -> Result<BTreeMap<String, String>, String> {
    if text.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let toks = tokenize(text)?;
    let exprs = parse_sexprs(&toks)?;
    let mut out = BTreeMap::new();
    collect_model_defs(&exprs, &mut out)?;
    Ok(out)
}

fn clean_reason(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn parse_solver_response(stdout: &str) -> Result<SolverResponse, String> {
    let lines: Vec<&str> = stdout.lines().collect();
    let mut found: Option<(usize, ResponseStatus)> = None;
    for (i, line) in lines.iter().enumerate() {
        match line.trim() {
            "sat" => {
                found = Some((i, ResponseStatus::Sat));
                break;
            }
            "unsat" => {
                found = Some((i, ResponseStatus::Unsat));
                break;
            }
            "unknown" => {
                found = Some((i, ResponseStatus::Unknown));
                break;
            }
            _ => {}
        }
    }
    let (idx, status) = match found {
        Some(v) => v,
        None => {
            let snippet = clean_reason(stdout);
            let snippet: String = snippet.chars().take(160).collect();
            if snippet.is_empty() {
                return Err("solver-output: empty output".to_string());
            }
            return Err(format!("solver-output: {}", snippet));
        }
    };
    let rest = lines[idx + 1..].join("\n");
    match status {
        ResponseStatus::Sat => {
            let model = parse_model(&rest).map_err(|e| format!("solver-model: {}", e))?;
            Ok(SolverResponse {
                status,
                model,
                reason: None,
            })
        }
        ResponseStatus::Unsat => Ok(SolverResponse {
            status,
            model: BTreeMap::new(),
            reason: None,
        }),
        ResponseStatus::Unknown => {
            let low = rest.to_ascii_lowercase();
            let reason = if low.contains("timeout") || low.contains("time-out") {
                "solver-timeout"
            } else {
                "solver-unknown"
            };
            Ok(SolverResponse {
                status,
                model: BTreeMap::new(),
                reason: Some(reason.to_string()),
            })
        }
    }
}

// ---------- external process invocation ----------

pub enum ExternalOutcome {
    Sat(BTreeMap<String, String>),
    Unsat,
    Unknown(String),
}

struct RawRun {
    stdout: String,
    stderr: String,
}

fn run_process_with_timeout(
    path: &Path,
    args: &[&str],
    input: Option<&str>,
    timeout: Duration,
) -> Result<RawRun, String> {
    let mut cmd = Command::new(path);
    cmd.args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // ETXTBSY (26) can occur transiently right after a test/script writes a
    // fresh solver binary; retry briefly instead of treating it as fatal.
    let mut child = {
        let mut attempt = 0;
        loop {
            match cmd.spawn() {
                Ok(child) => break child,
                Err(e) if e.raw_os_error() == Some(26) && attempt < 20 => {
                    attempt += 1;
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => return Err(format!("solver-spawn: {}", e)),
            }
        }
    };
    let deadline = Instant::now() + timeout;
    let writer_thread = if let Some(data) = input {
        let stdin = child.stdin.take();
        let owned = data.to_string();
        Some(std::thread::spawn(move || {
            if let Some(mut stdin) = stdin {
                let _ = stdin.write_all(owned.as_bytes());
            }
        }))
    } else {
        None
    };
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut pipe) = stdout_pipe {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            s = String::from_utf8_lossy(&buf).to_string();
        }
        s
    });
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut pipe) = stderr_pipe {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            s = String::from_utf8_lossy(&buf).to_string();
        }
        s
    });
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_thread.join();
                    let _ = err_thread.join();
                    if let Some(w) = writer_thread {
                        let _ = w.join();
                    }
                    return Err("solver-timeout".to_string());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_thread.join();
                let _ = err_thread.join();
                if let Some(w) = writer_thread {
                    let _ = w.join();
                }
                return Err(format!("solver-wait: {}", e));
            }
        }
    };
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    if let Some(w) = writer_thread {
        let _ = w.join();
    }
    if !status.success() {
        let code = status
            .code()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "signal".to_string());
        let err_snip: String = clean_reason(&stderr).chars().take(120).collect();
        if err_snip.is_empty() {
            return Err(format!("solver-exit: {}", code));
        }
        return Err(format!("solver-exit: {} ({})", code, err_snip));
    }
    Ok(RawRun { stdout, stderr })
}

pub fn run_external_solver(path: &Path, script: &str) -> Result<SolverResponse, String> {
    let run = run_process_with_timeout(path, &["-in"], Some(script), DEFAULT_SOLVER_TIMEOUT)?;
    let _ = run.stderr;
    parse_solver_response(&run.stdout)
}

pub fn solve_external(path: &Path, encoding: &SmtEncoding) -> ExternalOutcome {
    let resp = match run_external_solver(path, &encoding.text) {
        Ok(r) => r,
        Err(reason) => return ExternalOutcome::Unknown(reason),
    };
    match resp.status {
        ResponseStatus::Unsat => ExternalOutcome::Unsat,
        ResponseStatus::Unknown => {
            ExternalOutcome::Unknown(resp.reason.unwrap_or_else(|| "solver-unknown".to_string()))
        }
        ResponseStatus::Sat => {
            let mut model = BTreeMap::new();
            for (smt_name, value) in resp.model {
                let orig = encoding.reverse.get(&smt_name).cloned().unwrap_or(smt_name);
                model.insert(orig, value);
            }
            ExternalOutcome::Sat(model)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solver::{Frac, Lin, F};

    fn lin_var_test(name: &str) -> Lin {
        let mut t = BTreeMap::new();
        t.insert(name.to_string(), Frac::from_i64(1));
        Lin { c: Frac::zero(), t }
    }

    fn lin_const_test(n: i64) -> Lin {
        Lin {
            c: Frac::from_i64(n),
            t: BTreeMap::new(),
        }
    }

    fn cmp(op: &str, l: Lin, r: Lin) -> F {
        F::Cmp {
            op: op.to_string(),
            l,
            r,
        }
    }

    #[test]
    fn encoding_is_deterministic_and_has_declarations_assertions_check_sat() {
        let x = lin_var_test("x");
        let lo = lin_var_test("lo");
        let pre = cmp("<=", lo, x.clone());
        let post = cmp("==", x, lin_const_test(0));
        let a = encode_vc(std::slice::from_ref(&pre), &post).unwrap();
        let b = encode_vc(&[pre], &post).unwrap();
        assert_eq!(a.text, b.text);
        assert!(a.text.contains("(set-logic QF_LIA)"));
        assert!(a.text.contains("(declare-const lo Int)"));
        assert!(a.text.contains("(declare-const x Int)"));
        assert!(a.text.contains("(assert "));
        assert!(a.text.contains("(check-sat)"));
        assert!(a.text.contains("(get-model)"));
        // negated post appears in the assertion
        assert!(a.text.contains("(not "));
        let lo_idx = a.text.find("(declare-const lo Int)").unwrap();
        let x_idx = a.text.find("(declare-const x Int)").unwrap();
        assert!(lo_idx < x_idx, "declarations are sorted by variable name");
    }

    #[test]
    fn encoding_boolean_structure_and_constant_folding() {
        let x = lin_var_test("x");
        let f = F::And(vec![
            cmp(">", x.clone(), lin_const_test(0)),
            F::Or(vec![
                cmp("==", x.clone(), lin_const_test(1)),
                F::Not(Box::new(cmp("<", x, lin_const_test(0)))),
            ]),
        ]);
        let enc = encode_formula(&f).unwrap();
        assert!(enc.text.contains("(and "));
        assert!(enc.text.contains("(or "));
        assert!(enc.text.contains("(> x 0)") || enc.text.contains("(> (+ x) 0)"));
        assert!(enc.text.contains("(not "));
        // constant comparison folds
        let c = encode_formula(&cmp("<", lin_const_test(2), lin_const_test(1))).unwrap();
        assert!(c.text.contains("(assert false)"));
        assert!(c.symbols.is_empty());
    }

    #[test]
    fn parses_standard_z3_model_and_negative_values() {
        let out =
            "sat\n(\n  (define-fun lo () Int\n    0)\n  (define-fun x () Int\n    (- 5))\n)\n";
        let resp = parse_solver_response(out).unwrap();
        assert_eq!(resp.status, ResponseStatus::Sat);
        assert_eq!(resp.model.get("lo").map(String::as_str), Some("0"));
        assert_eq!(resp.model.get("x").map(String::as_str), Some("-5"));
    }

    #[test]
    fn parses_unsat_and_unknown_and_rejects_garbage() {
        let unsat = parse_solver_response("unsat\n(error \"model is not available\")\n").unwrap();
        assert_eq!(unsat.status, ResponseStatus::Unsat);
        assert!(unsat.model.is_empty());

        let unknown = parse_solver_response("unknown\n(:reason-unknown timeout)\n").unwrap();
        assert_eq!(unknown.status, ResponseStatus::Unknown);
        assert_eq!(unknown.reason.as_deref(), Some("solver-timeout"));

        let garbage = parse_solver_response("hello world\n");
        assert!(garbage.is_err());
    }

    #[test]
    fn model_parser_maps_nonstandard_symbol_names() {
        let mut t = BTreeMap::new();
        t.insert("odd name".to_string(), Frac::from_i64(2));
        let f = cmp(">=", Lin { c: Frac::zero(), t }, lin_const_test(0));
        let enc = encode_formula(&f).unwrap();
        assert!(enc.text.contains("(declare-const v0 Int)"));
        assert_eq!(enc.reverse.get("v0").map(String::as_str), Some("odd name"));
    }
}
