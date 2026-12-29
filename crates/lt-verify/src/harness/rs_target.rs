use super::*;

struct RsSyntax;

impl Syntax for RsSyntax {
    fn quote(&self, s: &str) -> String {
        double_quote(s)
    }
    fn bool_lit(&self, b: bool) -> String {
        if b {
            "true".to_string()
        } else {
            "false".to_string()
        }
    }
    fn and_expr(&self, l: &str, r: &str) -> String {
        format!("if {} {{ {} }} else {{ ltvBool(false) }}", l, r)
    }
    fn or_expr(&self, l: &str, r: &str) -> String {
        format!("if {} {{ ltvBool(true) }} else {{ {} }}", l, r)
    }
    fn if_expr(&self, c: &str, t: &str, f: &str) -> String {
        format!("if {} {{ {} }} else {{ {} }}", c, t, f)
    }
    fn var_ref(&self, v: &str) -> String {
        format!("{}.clone()", v)
    }
}

const LIB: &str = r#"
#[derive(Clone, Debug, PartialEq)]
enum LVal {
    Int(i128),
    Bool(bool),
    Str(String),
    Unit,
}

fn ltvIntN(n: i128) -> LVal { LVal::Int(n) }
fn ltvIntS(s: &str) -> LVal { LVal::Int(s.parse::<i128>().expect("int literal")) }
fn ltvBool(b: bool) -> LVal { LVal::Bool(b) }
fn ltvStr(s: impl Into<String>) -> LVal { LVal::Str(s.into()) }
fn ltvUnit() -> LVal { LVal::Unit }

fn ltvNum(v: LVal) -> i128 {
    match v {
        LVal::Int(n) => n,
        _ => panic!("expected int LVal"),
    }
}
fn ltvTruth(v: LVal) -> bool {
    match v {
        LVal::Bool(b) => b,
        _ => panic!("expected bool LVal"),
    }
}
fn ltvStrVal(v: LVal) -> String {
    match v {
        LVal::Str(s) => s,
        _ => panic!("expected str LVal"),
    }
}
fn ltvLen(v: LVal) -> LVal {
    match v {
        LVal::Str(s) => LVal::Int(s.chars().count() as i128),
        _ => panic!("len unsupported on this value"),
    }
}
fn ltvEq(a: LVal, b: LVal) -> LVal {
    ltvBool(a == b)
}
fn ltvNe(a: LVal, b: LVal) -> LVal {
    ltvBool(a != b)
}
fn ltvCmp(a: LVal, b: LVal) -> i128 {
    match (a, b) {
        (LVal::Int(x), LVal::Int(y)) => {
            if x < y { -1 } else if x > y { 1 } else { 0 }
        }
        (LVal::Str(x), LVal::Str(y)) => {
            if x < y { -1 } else if x > y { 1 } else { 0 }
        }
        (LVal::Bool(x), LVal::Bool(y)) => {
            if x == y { 0 } else if x { 1 } else { -1 }
        }
        _ => 0,
    }
}
fn ltvLt(a: LVal, b: LVal) -> LVal { ltvBool(ltvCmp(a, b) < 0) }
fn ltvLe(a: LVal, b: LVal) -> LVal { ltvBool(ltvCmp(a, b) <= 0) }
fn ltvGt(a: LVal, b: LVal) -> LVal { ltvBool(ltvCmp(a, b) > 0) }
fn ltvGe(a: LVal, b: LVal) -> LVal { ltvBool(ltvCmp(a, b) >= 0) }
fn ltvAdd(a: LVal, b: LVal) -> LVal { LVal::Int(ltvNum(a) + ltvNum(b)) }
fn ltvSub(a: LVal, b: LVal) -> LVal { LVal::Int(ltvNum(a) - ltvNum(b)) }
fn ltvMul(a: LVal, b: LVal) -> LVal { LVal::Int(ltvNum(a) * ltvNum(b)) }
fn ltvDiv(a: LVal, b: LVal) -> LVal {
    let y = ltvNum(b);
    if y == 0 { panic!("division by zero"); }
    LVal::Int(ltvNum(a) / y)
}
fn ltvRem(a: LVal, b: LVal) -> LVal {
    let y = ltvNum(b);
    if y == 0 { panic!("division by zero"); }
    LVal::Int(ltvNum(a) % y)
}
fn ltvNeg(a: LVal) -> LVal { LVal::Int(-ltvNum(a)) }
fn ltvNot(a: LVal) -> LVal { ltvBool(!ltvTruth(a)) }

struct LtvRng { a: u32 }
impl LtvRng {
    fn new(seed: u32) -> Self { LtvRng { a: seed } }
    fn next(&mut self) -> f64 {
        self.a = self.a.wrapping_add(0x6d2b79f5);
        let mut t = self.a;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64) / 4294967296.0
    }
}

#[derive(Clone)]
struct LtvDesc {
    kind: &'static str,
    edges: &'static [i64],
    special: bool,
    unsigned: bool,
    min: i64,
    max: i64,
}

fn ltvPick<T: Clone>(rng: &mut LtvRng, xs: &[T]) -> T {
    let mut idx = (rng.next() * xs.len() as f64).floor() as usize;
    if idx >= xs.len() { idx = xs.len() - 1; }
    xs[idx].clone()
}
fn ltvGen(rng: &mut LtvRng, d: &LtvDesc) -> LVal {
    if d.kind == "num" {
        if rng.next() < 0.55 {
            let edges: Vec<LVal> = d.edges.iter().map(|e| LVal::Int(*e as i128)).collect();
            return ltvPick(rng, &edges);
        }
        let mut v = (rng.next() * 21.0).floor() as i64 - 10;
        if d.unsigned {
            if v < 0 { v = -v; }
        } else if !d.special {
            if v < d.min { v = d.min; }
            if v > d.max { v = d.max; }
        }
        return LVal::Int(v as i128);
    }
    if d.kind == "bool" { return ltvBool(rng.next() < 0.5); }
    if d.kind == "str" {
        let opts = ["", "a", "ab", "abc", "hello"];
        return ltvStr(ltvPick(rng, &opts));
    }
    ltvUnit()
}

fn ltvShrinkValue(v: &LVal, d: &LtvDesc) -> Vec<LVal> {
    let mut out: Vec<LVal> = Vec::new();
    if d.kind == "num" {
        let n = ltvNum(v.clone());
        let mut add = |x: i128| {
            if x == n { return; }
            if d.unsigned && x < 0 { return; }
            if !d.special && (x < d.min as i128 || x > d.max as i128) { return; }
            let cand = LVal::Int(x);
            if out.contains(&cand) { return; }
            out.push(cand);
        };
        add(0);
        if d.unsigned {
            if n > 1 {
                add(n / 2);
                add(n - 1);
            }
        } else {
            if n != 1 && n != -1 { add(n / 2); }
            if n > 1 || n < -1 { add(if n > 0 { n - 1 } else { n + 1 }); }
        }
        return out;
    }
    if d.kind == "bool" {
        if let LVal::Bool(true) = v { out.push(ltvBool(false)); }
        return out;
    }
    if d.kind == "str" {
        if let LVal::Str(s) = v {
            if s.is_empty() { return out; }
            out.push(ltvStr(""));
            let chars: Vec<char> = s.chars().collect();
            if chars.len() > 1 {
                out.push(ltvStr(chars[..chars.len() - 1].iter().collect::<String>()));
            }
        }
        return out;
    }
    out
}

fn ltvJsonQuote(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn ltvJsonVal(v: &LVal) -> String {
    match v {
        LVal::Int(n) => ltvJsonQuote(&n.to_string()),
        LVal::Bool(b) => if *b { "true".to_string() } else { "false".to_string() },
        LVal::Str(s) => ltvJsonQuote(s),
        LVal::Unit => "null".to_string(),
    }
}
fn ltvJsonObj(pairs: &[(&str, &LVal)]) -> String {
    let mut out = String::from("{");
    for (i, (name, value)) in pairs.iter().enumerate() {
        if i > 0 { out.push(','); }
        out.push_str(&ltvJsonQuote(name));
        out.push(':');
        out.push_str(&ltvJsonVal(value));
    }
    out.push('}');
    out
}
fn ltvJsonArr(vals: &[LVal]) -> String {
    let mut out = String::from("[");
    for (i, v) in vals.iter().enumerate() {
        if i > 0 { out.push(','); }
        out.push_str(&ltvJsonVal(v));
    }
    out.push(']');
    out
}
fn ltvEmitResult(id: &str, target: &str, status: &str, seed: u32, attempts: u64, accepted: u64, min_accepted: u64, shrunk: Option<&str>, witness: Option<&str>, reason: Option<&str>) {
    let mut parts: Vec<String> = vec![
        format!("\"obligation_id\":{}", ltvJsonQuote(id)),
        format!("\"target\":{}", ltvJsonQuote(target)),
        format!("\"status\":{}", ltvJsonQuote(status)),
        format!("\"seed\":{}", seed),
        format!("\"attempts\":{}", attempts),
        format!("\"accepted\":{}", accepted),
        format!("\"min_accepted\":{}", min_accepted),
    ];
    if let Some(s) = shrunk { parts.push(format!("\"shrunk_input\":{}", s)); }
    if let Some(w) = witness { parts.push(format!("\"witness_input\":{}", w)); }
    if let Some(r) = reason { parts.push(format!("\"reason\":{}", ltvJsonQuote(r))); }
    println!("LT_VERIFY_RESULT {{{}}}", parts.join(","));
}
"#;

fn desc_lit(d: &Desc) -> String {
    match d {
        Desc::Num {
            edges,
            special,
            unsigned,
            min,
            max,
        } => {
            let edges = edges
                .iter()
                .map(|e| format!("{}", e))
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "LtvDesc {{ kind: \"num\", edges: &[{}], special: {}, unsigned: {}, min: {}, max: {} }}",
                edges,
                if *special { "true" } else { "false" },
                if *unsigned { "true" } else { "false" },
                min,
                max
            )
        }
        Desc::Bool => "LtvDesc { kind: \"bool\", edges: &[], special: false, unsigned: false, min: 0, max: 0 }".to_string(),
        Desc::Str => "LtvDesc { kind: \"str\", edges: &[], special: false, unsigned: false, min: 0, max: 0 }".to_string(),
        Desc::Unit => "LtvDesc { kind: \"unit\", edges: &[], special: false, unsigned: false, min: 0, max: 0 }".to_string(),
    }
}

fn rs_type(ft: IntType) -> &'static str {
    match ft {
        IntType::U8 => "u8",
        IntType::U16 => "u16",
        IntType::U32 => "u32",
        IntType::U64 => "u64",
        IntType::I8 => "i8",
        IntType::I16 => "i16",
        IntType::I32 => "i32",
        IntType::I64 => "i64",
        _ => "i64",
    }
}

fn to_target(ty: &str, expr: &str) -> String {
    match scalar_kind(ty) {
        Some(ScalarKind::Fixed(ft)) => format!("(ltvNum({}) as {})", expr, rs_type(ft)),
        Some(ScalarKind::Int) => format!("(ltvNum({}) as i64)", expr),
        Some(ScalarKind::Bool) => format!("ltvTruth({})", expr),
        Some(ScalarKind::Str) => {
            if ty == "Utf8" {
                format!("lingua_tungga_out::lt::Utf8(ltvStrVal({}))", expr)
            } else if ty == "Ascii" {
                format!("lingua_tungga_out::lt::Ascii(ltvStrVal({}))", expr)
            } else {
                format!("ltvStrVal({})", expr)
            }
        }
        _ => "()".to_string(),
    }
}

fn from_target(ty: &str, expr: &str) -> String {
    match scalar_kind(ty) {
        Some(ScalarKind::Fixed(_)) | Some(ScalarKind::Int) => {
            format!("ltvIntN(({}) as i128)", expr)
        }
        Some(ScalarKind::Bool) => format!("ltvBool({})", expr),
        Some(ScalarKind::Str) => {
            if ty == "Utf8" || ty == "Ascii" {
                format!("ltvStr(({}).0.clone())", expr)
            } else {
                format!("ltvStr({})", expr)
            }
        }
        _ => "ltvUnit()".to_string(),
    }
}

fn render_proc(
    syntax: &RsSyntax,
    spec: &HarnessSpec,
    proc: &ProcSpec,
    pkg: &Package,
    idx: usize,
) -> Result<String, String> {
    let mut out = String::new();
    let mut bindings = BTreeMap::new();
    for (i, p) in proc.params.iter().enumerate() {
        bindings.insert(p.name.clone(), format!("a{}", i));
    }
    let mut ensure_bindings = bindings.clone();
    ensure_bindings.insert("out".to_string(), "outv".to_string());

    out.push_str(&format!(
        "fn ltvRun_{}(args: &[LVal]) -> (bool, bool) {{\n",
        idx
    ));
    for (i, _) in proc.params.iter().enumerate() {
        out.push_str(&format!("    let a{} = args[{}].clone();\n", i, i));
    }
    for (i, p) in proc.params.iter().enumerate() {
        if let Some(pred) = &p.refine_pred {
            let mut pb = BTreeMap::new();
            pb.insert("self".to_string(), format!("a{}", i));
            let code = render_expr(syntax, pred, &pb, pkg)?;
            out.push_str(&format!(
                "    if !ltvTruth({}) {{ return (true, false); }}\n",
                code
            ));
        }
    }
    for c in &proc.guard_clauses {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "    if !ltvTruth({}) {{ return (true, false); }}\n",
            code
        ));
    }
    let mut arg_exprs = Vec::new();
    for (i, p) in proc.params.iter().enumerate() {
        arg_exprs.push(to_target(&p.base_type, &format!("a{}.clone()", i)));
    }
    let fn_path = format!("{}::{}", proc.target_import, proc.target_symbol);
    let call = format!("{}({})", fn_path, arg_exprs.join(", "));
    let is_unit = proc.ret_type.as_deref() == Some("Unit");
    if is_unit {
        out.push_str(&format!(
            "    {};\n    let outv = ltvUnit();\n    let _ = &outv;\n",
            call
        ));
    } else {
        out.push_str(&format!("    let res = {};\n", call));
        out.push_str(&format!(
            "    let outv = {};\n    let _ = &outv;\n",
            from_target(proc.ret_type.as_deref().unwrap_or("Unit"), "res")
        ));
    }
    if proc.ensures.is_empty() {
        out.push_str("    (true, true)\n}\n");
    } else {
        let checks: Vec<String> = proc
            .ensures
            .iter()
            .map(|c| render_expr(syntax, &c.expr, &ensure_bindings, pkg))
            .collect::<Result<_, _>>()?;
        let expr = checks
            .iter()
            .map(|c| format!("ltvTruth({})", c))
            .collect::<Vec<_>>()
            .join(" && ");
        out.push_str(&format!("    ({}, true)\n}}\n", expr));
    }

    out.push_str(&format!(
        "fn ltvShrink_{}(args: &[LVal]) -> Vec<LVal> {{\n",
        idx
    ));
    out.push_str("    let mut best: Vec<LVal> = args.to_vec();\n");
    out.push_str(&if proc.params.is_empty() {
        "    let descs: Vec<LtvDesc> = Vec::new();\n".to_string()
    } else {
        format!(
            "    let descs = vec![{}];\n",
            proc.params
                .iter()
                .map(|p| desc_lit(&p.desc))
                .collect::<Vec<_>>()
                .join(", ")
        )
    });
    out.push_str("    for _iter in 0..50 {\n        let mut improved = false;\n        for i in 0..args.len() {\n");
    out.push_str("            let cands = ltvShrinkValue(&best[i], &descs[i]);\n            for cand in cands {\n");
    out.push_str(
        "                let mut trial = best.clone();\n                trial[i] = cand;\n",
    );
    out.push_str(&format!(
        "                let (ok, req) = ltvRun_{}(&trial);\n",
        idx
    ));
    out.push_str("                if req && !ok { best = trial; improved = true; break; }\n            }\n            if improved { break; }\n        }\n        if !improved { break; }\n    }\n    best\n}\n");

    out.push_str(&format!("fn ltvObligation_{}() -> u64 {{\n", idx));
    out.push_str(&format!("    let mut rng = LtvRng::new({});\n", proc.seed));
    out.push_str(&if proc.params.is_empty() {
        "    let descs: Vec<LtvDesc> = Vec::new();\n".to_string()
    } else {
        format!(
            "    let descs = vec![{}];\n",
            proc.params
                .iter()
                .map(|p| desc_lit(&p.desc))
                .collect::<Vec<_>>()
                .join(", ")
        )
    });
    out.push_str("    let mut accepted: u64 = 0;\n    let mut attempts_done: u64 = 0;\n    let mut failed = false;\n    let mut shrunk: Option<Vec<LVal>> = None;\n    let mut first: Option<Vec<LVal>> = None;\n");
    out.push_str(&format!("    for _attempt in 0..{}u64 {{\n", spec.attempts));
    out.push_str("        attempts_done += 1;\n        let mut args: Vec<LVal> = Vec::new();\n        for d in &descs { args.push(ltvGen(&mut rng, d)); }\n");
    out.push_str(&format!("        let (ok, req) = ltvRun_{}(&args);\n", idx));
    out.push_str("        if !req { continue; }\n        accepted += 1;\n        if first.is_none() { first = Some(args.clone()); }\n");
    out.push_str(&format!(
        "        if !ok {{ failed = true; shrunk = Some(ltvShrink_{}(&args)); break; }}\n",
        idx
    ));
    out.push_str("    }\n");
    out.push_str("    let mut status = \"tested\";\n    let mut reason: Option<&str> = None;\n");
    out.push_str(&format!("    if failed && shrunk.is_some() {{ status = \"failed\"; }} else if accepted == 0 {{ status = \"failed\"; reason = Some(\"no_accepted_samples\"); }} else if accepted < {}u64 {{ status = \"unknown\"; reason = Some(\"under-sampled\"); }}\n", spec.min_accepted));
    out.push_str(
        "    let mut req_status = \"tested\";\n    let mut req_reason: Option<&str> = None;\n",
    );
    out.push_str(&format!("    if accepted == 0 {{ req_status = \"failed\"; req_reason = Some(\"no_accepted_samples\"); }} else if accepted < {}u64 {{ req_status = \"unknown\"; req_reason = Some(\"under-sampled\"); }}\n", spec.min_accepted));
    if proc.assumption_count > 0 {
        out.push_str("    if status == \"tested\" { status = \"assumed\"; }\n");
        out.push_str("    if req_status == \"tested\" { req_status = \"assumed\"; }\n");
    }
    out.push_str("    let mut failed_count: u64 = 0;\n");
    let param_pairs: Vec<String> = proc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| format!("({}, &s[{}])", double_quote(&p.name), i))
        .collect();
    let first_pairs: Vec<String> = proc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| format!("({}, &s[{}])", double_quote(&p.name), i))
        .collect();
    out.push_str(&format!(
        "    let shrunk_json = shrunk.as_ref().map(|s| ltvJsonObj(&[{}]));\n",
        param_pairs.join(", ")
    ));
    if proc.api {
        out.push_str(&format!(
            "    let witness_json = first.as_ref().map(|s| ltvJsonObj(&[{}]));\n",
            first_pairs.join(", ")
        ));
    } else {
        out.push_str("    let witness_json: Option<String> = None;\n");
    }
    for c in &proc.requires {
        out.push_str(&format!(
            "    ltvEmitResult({}, \"rs\", req_status, {}, attempts_done, accepted, {}, None, witness_json.as_deref(), req_reason);\n    if req_status == \"failed\" {{ failed_count += 1; }}\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    for c in &proc.ensures {
        out.push_str(&format!(
            "    ltvEmitResult({}, \"rs\", status, {}, attempts_done, accepted, {}, shrunk_json.as_deref(), witness_json.as_deref(), reason);\n    if status == \"failed\" {{ failed_count += 1; }}\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    out.push_str("    failed_count\n}\n");
    Ok(out)
}

fn sanitize_test_name(file: &str) -> String {
    let mut out = String::from("contracts_");
    for ch in file.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    out
}

pub fn render(spec: &HarnessSpec, pkg: &Package) -> Result<String, String> {
    let syntax = RsSyntax;
    let header = format!(
        "// Generated by lt-verify (Tier 1 native property tests).\n// target: rs\n// deterministic-seed: SHA-256(file|procedure|idx) low 32 bits LE -> mulberry32\n// seeds: {} attempts\n// source: {}\n",
        spec.attempts, spec.file
    );
    let mut body = String::new();
    body.push_str(&header);
    body.push_str("#![allow(dead_code, unused_variables, unused_mut, unused_assignments, unused_parens, non_snake_case, non_camel_case_types, unreachable_patterns, unused_imports, clippy::all)]\n");
    body.push_str(LIB);
    for (idx, proc) in spec.procs.iter().enumerate() {
        body.push_str(&render_proc(&syntax, spec, proc, pkg, idx)?);
    }
    body.push_str("fn ltvDumpCandidates(n: usize) -> bool {\n");
    if let Some(first) = spec.procs.first() {
        body.push_str(&format!("    let mut rng = LtvRng::new({});\n", first.seed));
        body.push_str(&if first.params.is_empty() {
            "    let descs: Vec<LtvDesc> = Vec::new();\n".to_string()
        } else {
            format!(
                "    let descs = vec![{}];\n",
                first
                    .params
                    .iter()
                    .map(|p| desc_lit(&p.desc))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        });
        body.push_str("    for _ in 0..n {\n        let mut args: Vec<LVal> = Vec::new();\n        for d in &descs { args.push(ltvGen(&mut rng, d)); }\n");
        body.push_str(
            "        println!(\"LT_VERIFY_CANDIDATE {}\", ltvJsonArr(&args));\n    }\n    true\n",
        );
    } else {
        body.push_str("    let _ = n; false\n");
    }
    body.push_str("}\nfn ltvRunAll() -> u64 {\n");
    body.push_str("    if let Ok(dump) = std::env::var(\"LT_VERIFY_DUMP_CANDIDATES\") {\n        if let Ok(n) = dump.parse::<usize>() {\n            if ltvDumpCandidates(n) { return 0; }\n        }\n    }\n");
    body.push_str("    let mut failed = 0u64;\n");
    for idx in 0..spec.procs.len() {
        body.push_str(&format!("    failed += ltvObligation_{}();\n", idx));
    }
    body.push_str("    failed\n}\n");
    body.push_str(&format!(
        "#[test]\nfn {}() {{\n    assert_eq!(ltvRunAll(), 0, \"failed obligations for target rs\");\n}}\n",
        sanitize_test_name(&spec.file)
    ));
    Ok(body)
}
