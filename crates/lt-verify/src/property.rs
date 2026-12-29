// Tier 1: seeded property tests over contracts with accepted-count accounting
// and greedy shrinking (ported from spikes/verify/src/property.ts).

use crate::ast::*;
use crate::hash::seed_for;
use crate::int::*;
use crate::json::Json;
use crate::obligation::{Assumption, Ce, Obligation, Status};
use crate::runtime::*;
use crate::solver::is_syntactically_true;
use std::collections::BTreeMap;

pub struct Tier1Options {
    pub attempts: u64,
    pub min_accepted: u64,
    pub target: String,
}

pub fn tier1_options(seeds: Option<u64>, fuzz: bool, target: &str) -> Tier1Options {
    let mut attempts = seeds.unwrap_or(1000);
    if fuzz {
        attempts *= 2;
    }
    let min_accepted = std::cmp::min(100, std::cmp::max(1, attempts / 10));
    Tier1Options {
        attempts,
        min_accepted,
        target: target.to_string(),
    }
}

struct Rng {
    a: u32,
}

impl Rng {
    fn new(seed: u32) -> Self {
        Rng { a: seed }
    }
    fn next(&mut self) -> f64 {
        self.a = self.a.wrapping_add(0x6d2b79f5);
        let mut t = self.a;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64) / 4294967296.0
    }
}

fn pick<'a, T>(rng: &mut Rng, xs: &'a [T]) -> &'a T {
    let idx = ((rng.next() * xs.len() as f64).floor() as usize).min(xs.len() - 1);
    &xs[idx]
}

fn base_type(ty0: &TypeExpr, pkg: &Package) -> TypeExpr {
    let mut ty = ty0.clone();
    loop {
        if let Some(r) = pkg.find_refine(&ty.name) {
            ty = r.base.clone();
        } else {
            return ty;
        }
    }
}

fn gen_value(ty0: &TypeExpr, rng: &mut Rng, pkg: &Package, depth: usize) -> Val {
    let ty = base_type(ty0, pkg);
    if depth > 4 {
        return int(0);
    }
    let name = ty.name.as_str();
    if let Some(ft) = IntType::from_name(name) {
        let unsigned = !ft.is_signed();
        if name == "I64" {
            // Keep the original I64 edge/random sequence stable.
            let edges: &[i64] = &[-10, -5, -1, 0, 1, 2, 3, 5, 10, 255];
            if rng.next() < 0.55 {
                return fixed(ft, IntValue::Signed(*pick(rng, edges) as i128));
            }
            let v = (rng.next() * 21.0).floor() as i64 - 10;
            return fixed(ft, IntValue::Signed(v as i128));
        }
        let base_edges: &[i128] = if unsigned {
            &[0, 1, 2, 3, 5, 10, 20, 255]
        } else {
            &[-10, -5, -1, 0, 1, 2, 3, 5, 10, 127]
        };
        let mut edges: Vec<i128> = base_edges
            .iter()
            .copied()
            .filter(|v| ft.contains_i128(*v))
            .collect();
        if let Some((min, max)) = ft.symbolic_bounds() {
            if !edges.contains(&min) && ft.bits() <= 32 {
                edges.push(min);
            }
            if !edges.contains(&max) && ft.bits() <= 32 {
                edges.push(max);
            }
        }
        if edges.is_empty() {
            edges.push(0);
        }
        let value = if rng.next() < 0.55 {
            *pick(rng, &edges)
        } else {
            let v = (rng.next() * 21.0).floor() as i64 - 10;
            if unsigned {
                (v.abs()).max(0) as i128
            } else {
                v as i128
            }
        };
        return if unsigned {
            fixed(ft, IntValue::Unsigned(value.max(0) as u128))
        } else {
            let max = ft.max_i128().unwrap_or(i128::MAX);
            fixed(ft, IntValue::Signed(value.clamp(ft.min_i128(), max)))
        };
    }
    if matches!(name, "Int" | "Z" | "Nat") {
        let unsigned = name == "Nat" || name == "U64";
        let edges: &[i64] = if unsigned {
            &[0, 1, 2, 3, 5, 10, 20, 255]
        } else {
            &[-10, -5, -1, 0, 1, 2, 3, 5, 10, 255]
        };
        if rng.next() < 0.55 {
            return int(*pick(rng, edges));
        }
        let v = (rng.next() * 21.0).floor() as i64 - 10;
        return int(if unsigned { v.abs() } else { v });
    }
    if name == "Bool" {
        return bool_(rng.next() < 0.5);
    }
    if matches!(name, "Utf8" | "Ascii" | "Str") {
        let opts = ["", "a", "ab", "abc", "hello"];
        return str_(pick(rng, &opts));
    }
    if name == "Option" {
        if rng.next() < 0.25 || ty.args.is_empty() {
            return none();
        }
        return some(gen_value(&ty.args[0], rng, pkg, depth + 1));
    }
    if name == "Result" {
        let inner = ty
            .args
            .get(0)
            .cloned()
            .unwrap_or_else(|| TypeExpr::simple("I64"));
        let err_ty = ty
            .args
            .get(1)
            .cloned()
            .unwrap_or_else(|| TypeExpr::simple("I64"));
        let okv = rng.next() < 0.6;
        return Val::Variant {
            ty: "Result".to_string(),
            variant: if okv { "Ok" } else { "Err" }.to_string(),
            payload: vec![gen_value(
                if okv { &inner } else { &err_ty },
                rng,
                pkg,
                depth + 1,
            )],
        };
    }
    if name == "List" || (ty.args.len() == 1 && name == "Set") {
        let inner = ty
            .args
            .get(0)
            .cloned()
            .unwrap_or_else(|| TypeExpr::simple("I64"));
        let n = if rng.next() < 0.25 {
            0
        } else {
            (rng.next() * 3.0).floor() as usize + 1
        };
        let mut items = Vec::with_capacity(n);
        for _ in 0..n {
            items.push(gen_value(&inner, rng, pkg, depth + 1));
        }
        return Val::List(items);
    }
    if let Some(st) = pkg.find_struct(name) {
        let mut fields = BTreeMap::new();
        for (fname, fty) in &st.fields {
            fields.insert(fname.clone(), gen_value(fty, rng, pkg, depth + 1));
        }
        return Val::Struct {
            ty: name.to_string(),
            fields,
        };
    }
    if let Some(en) = pkg.find_enum(name) {
        if !en.variants.is_empty() {
            let v = pick(rng, &en.variants).clone();
            let payload =
                v.1.iter()
                    .map(|p| gen_value(p, rng, pkg, depth + 1))
                    .collect();
            return Val::Variant {
                ty: name.to_string(),
                variant: v.0,
                payload,
            };
        }
    }
    int(0)
}

fn simple_shrink(v: &Val, ty0: &TypeExpr, pkg: &Package) -> Vec<Val> {
    let ty = base_type(ty0, pkg);
    match v {
        Val::Int(n) => {
            let mut out = Vec::new();
            if *n != 0 {
                out.push(int128(0));
            }
            if *n != 1 && *n != -1 {
                let half = n / 2;
                if half != *n {
                    out.push(int128(half));
                }
            }
            if *n > 1 || *n < -1 {
                out.push(int128(if *n > 0 { n - 1 } else { n + 1 }));
            }
            out
        }
        Val::Fixed { ty: fty, value } => {
            let mut vals: Vec<IntValue> = Vec::new();
            match value {
                IntValue::Signed(n) => {
                    let min = fty.min_i128();
                    let max = fty.max_i128().unwrap_or(i128::MAX);
                    let mut add = |x: i128| {
                        if x != *n && x >= min && x <= max {
                            let iv = IntValue::Signed(x);
                            if !vals.contains(&iv) {
                                vals.push(iv);
                            }
                        }
                    };
                    add(0);
                    if *n != 1 && *n != -1 {
                        add(n / 2);
                    }
                    if *n > 1 || *n < -1 {
                        add(if *n > 0 { n - 1 } else { n + 1 });
                    }
                }
                IntValue::Unsigned(u) => {
                    let max = fty.max_u128().unwrap_or(u128::MAX);
                    let mut add = |x: u128| {
                        if x != *u && x <= max {
                            let iv = IntValue::Unsigned(x);
                            if !vals.contains(&iv) {
                                vals.push(iv);
                            }
                        }
                    };
                    add(0);
                    if *u > 1 {
                        add(u / 2);
                        add(u - 1);
                    }
                }
            }
            vals.into_iter()
                .map(|v| Val::Fixed { ty: *fty, value: v })
                .collect()
        }
        Val::Bool(b) => {
            if *b {
                vec![bool_(false)]
            } else {
                vec![]
            }
        }
        Val::Str(s) => {
            if s.is_empty() {
                return vec![];
            }
            let mut out = vec![str_("")];
            if s.chars().count() > 1 {
                let mut truncated = s.clone();
                truncated.pop();
                out.push(Val::Str(truncated));
            }
            out
        }
        Val::List(items) => {
            let mut out = Vec::new();
            if !items.is_empty() {
                out.push(Val::List(Vec::new()));
                out.push(Val::List(items[..items.len() - 1].to_vec()));
                let inner = ty
                    .args
                    .get(0)
                    .cloned()
                    .unwrap_or_else(|| TypeExpr::simple("I64"));
                for i in 0..items.len() {
                    for s in simple_shrink(&items[i], &inner, pkg) {
                        let mut next = items.clone();
                        next[i] = s;
                        out.push(Val::List(next));
                    }
                }
            }
            out
        }
        Val::Struct { ty: vty, fields } => {
            let st = match pkg.find_struct(vty) {
                Some(s) => s.clone(),
                None => return vec![],
            };
            let mut out = Vec::new();
            for (fname, fty) in &st.fields {
                let cur = match fields.get(fname) {
                    Some(c) => c,
                    None => continue,
                };
                for s in simple_shrink(cur, fty, pkg) {
                    let mut nf = fields.clone();
                    nf.insert(fname.clone(), s);
                    out.push(Val::Struct {
                        ty: vty.clone(),
                        fields: nf,
                    });
                }
            }
            out
        }
        Val::Variant {
            ty: vty,
            variant,
            payload,
        } => {
            let mut out = Vec::new();
            if vty == "Option" && variant == "Some" {
                out.push(none());
            }
            for i in 0..payload.len() {
                let arg_ty = ty
                    .args
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| TypeExpr::simple("I64"));
                for s in simple_shrink(&payload[i], &arg_ty, pkg) {
                    let mut np = payload.clone();
                    np[i] = s;
                    out.push(Val::Variant {
                        ty: vty.clone(),
                        variant: variant.clone(),
                        payload: np,
                    });
                }
            }
            out
        }
        _ => vec![],
    }
}

struct RunResult {
    ok: bool,
    requires_ok: bool,
    unsupported: Option<String>,
    #[allow(dead_code)]
    error: Option<String>,
}

fn run_case(rt: &mut Runtime, fn_decl: &FnDecl, args: &[Val]) -> RunResult {
    let mut ctx = new_ctx(200000);
    let bindings: Vec<(String, Val)> = fn_decl
        .params
        .iter()
        .enumerate()
        .map(|(i, (p, _))| (p.clone(), args[i].clone()))
        .collect();
    let inner = (|| -> Result<RunResult, String> {
        // Refined/invariant parameter values must satisfy their predicates.
        for (pname, pty) in &fn_decl.params {
            if let Some(ref_decl) = rt.pkg.find_refine(&pty.name).cloned() {
                let ref_bind = vec![(
                    "self".to_string(),
                    bindings
                        .iter()
                        .find(|(n, _)| n == pname)
                        .map(|(_, v)| v.clone())
                        .unwrap(),
                )];
                if !eval_contract(&ref_decl.predicate, &ref_bind, rt, &mut ctx)? {
                    return Ok(RunResult {
                        ok: true,
                        requires_ok: false,
                        unsupported: None,
                        error: None,
                    });
                }
            }
        }
        for c in &fn_decl.clauses {
            if c.kind == ClauseKind::Requires || c.kind == ClauseKind::Assume {
                if !eval_contract(&c.e, &bindings, rt, &mut ctx)? {
                    return Ok(RunResult {
                        ok: true,
                        requires_ok: false,
                        unsupported: None,
                        error: None,
                    });
                }
            }
        }
        let out = match rt.call_fn(&fn_decl.name, args.to_vec(), &mut ctx) {
            Ok(v) => v,
            Err(e) => {
                let unsupported = if e.starts_with(UNSUPPORTED_CONSTRUCT) {
                    Some(e.clone())
                } else {
                    None
                };
                return Ok(RunResult {
                    ok: unsupported.is_some(),
                    requires_ok: true,
                    unsupported,
                    error: Some(e),
                });
            }
        };
        let mut bindings2 = bindings.clone();
        bindings2.push(("out".to_string(), out));
        for c in &fn_decl.clauses {
            if c.kind != ClauseKind::Ensures {
                continue;
            }
            if !eval_contract(&c.e, &bindings2, rt, &mut ctx)? {
                return Ok(RunResult {
                    ok: false,
                    requires_ok: true,
                    unsupported: None,
                    error: None,
                });
            }
        }
        Ok(RunResult {
            ok: true,
            requires_ok: true,
            unsupported: None,
            error: None,
        })
    })();
    match inner {
        Ok(r) => r,
        Err(e) => {
            let unsupported = if e.starts_with(UNSUPPORTED_CONSTRUCT) {
                Some(e.clone())
            } else {
                None
            };
            RunResult {
                ok: unsupported.is_some(),
                requires_ok: true,
                unsupported,
                error: Some(e),
            }
        }
    }
}

fn shrink(rt: &mut Runtime, fn_decl: &FnDecl, args: &[Val], pkg: &Package) -> Vec<Val> {
    let mut best: Vec<Val> = args.to_vec();
    for _ in 0..50 {
        let mut improved = false;
        for i in 0..best.len() {
            let ty = fn_decl.params[i].1.clone();
            for cand in simple_shrink(&best[i], &ty, pkg) {
                let mut trial = best.clone();
                trial[i] = cand;
                let r = run_case(rt, fn_decl, &trial);
                if r.requires_ok && !r.ok {
                    best = trial;
                    improved = true;
                    break;
                }
            }
            if improved {
                break;
            }
        }
        if !improved {
            break;
        }
    }
    best
}

pub struct Tier1Outcome {
    pub obligations: Vec<Obligation>,
    pub witnesses: BTreeMap<String, BTreeMap<String, Val>>,
}

fn mark_assumed(assumption_count: usize, st: Status) -> Status {
    if assumption_count > 0 && (st == Status::Tested || st == Status::Proven) {
        Status::Assumed
    } else {
        st
    }
}

fn target_entry(
    opts: &Tier1Options,
    seed: u32,
    attempts: u64,
    accepted: u64,
    status: Status,
    shrunk_json: Option<&Json>,
) -> Json {
    let mut fields: Vec<(String, Json)> = vec![
        ("target".to_string(), Json::Str(opts.target.clone())),
        ("seed".to_string(), Json::Num(seed as i64)),
        ("attempts".to_string(), Json::Num(attempts as i64)),
        ("accepted".to_string(), Json::Num(accepted as i64)),
        (
            "min_accepted".to_string(),
            Json::Num(opts.min_accepted as i64),
        ),
        ("status".to_string(), Json::Str(status.as_str().to_string())),
    ];
    if let Some(sj) = shrunk_json {
        fields.push(("shrunk_input".to_string(), sj.clone()));
    }
    Json::Obj(fields)
}

pub fn verify_contracts(
    pkg: &Package,
    rt: &mut Runtime,
    file: &str,
    opts: &Tier1Options,
) -> Tier1Outcome {
    let mut out: Vec<Obligation> = Vec::new();
    let mut witnesses: BTreeMap<String, BTreeMap<String, Val>> = BTreeMap::new();

    for fn_decl in &pkg.functions {
        if fn_decl.ghost {
            continue;
        }
        let ensures: Vec<&Clause> = fn_decl
            .clauses
            .iter()
            .filter(|c| c.kind == ClauseKind::Ensures)
            .collect();
        let requires: Vec<&Clause> = fn_decl
            .clauses
            .iter()
            .filter(|c| c.kind == ClauseKind::Requires)
            .collect();
        if ensures.is_empty() && requires.is_empty() {
            continue;
        }
        let qual = format!("{}.{}", pkg.name, fn_decl.name);
        let assumes: Vec<&Clause> = fn_decl
            .clauses
            .iter()
            .filter(|c| c.kind == ClauseKind::Assume)
            .collect();
        let assumption_list: Vec<Assumption> = assumes
            .iter()
            .map(|c| Assumption {
                file: file.to_string(),
                line: c.line,
            })
            .collect();
        let seed = seed_for(file, &qual, 0);
        let mut rng = Rng::new(seed);
        let mut accepted = 0u64;
        let mut attempts_done = 0u64;
        let mut failed = false;
        let mut unsupported = false;
        let mut shrunk: Option<Vec<Val>> = None;
        let mut first_accepted: Option<Vec<Val>> = None;
        for _ in 0..opts.attempts {
            attempts_done += 1;
            let args: Vec<Val> = fn_decl
                .params
                .iter()
                .map(|(_, ty)| gen_value(ty, &mut rng, pkg, 0))
                .collect();
            let r = run_case(rt, fn_decl, &args);
            if r.unsupported.is_some() {
                unsupported = true;
                break;
            }
            if !r.requires_ok {
                continue;
            }
            accepted += 1;
            if first_accepted.is_none() {
                first_accepted = Some(args.clone());
            }
            if !r.ok {
                failed = true;
                let s = shrink(rt, fn_decl, &args, pkg);
                shrunk = Some(s);
                break;
            }
        }
        let status = if unsupported {
            Status::Unknown
        } else if failed && shrunk.is_some() {
            Status::Failed
        } else if accepted == 0 {
            Status::Failed
        } else if accepted < opts.min_accepted {
            Status::Unknown
        } else {
            Status::Tested
        };
        let reason: Option<String> = if unsupported {
            Some("unknown: unsupported-construct".to_string())
        } else if !(failed && shrunk.is_some()) && accepted == 0 {
            Some("no_accepted_samples".to_string())
        } else if !(failed && shrunk.is_some()) && accepted < opts.min_accepted {
            Some("under-sampled".to_string())
        } else {
            None
        };
        let shrunk_json: Option<Json> = shrunk.as_ref().map(|vals| {
            let mut fields = Vec::new();
            for (i, (pname, _)) in fn_decl.params.iter().enumerate() {
                fields.push((pname.clone(), value_to_json(&vals[i])));
            }
            Json::Obj(fields)
        });

        let req_status = if unsupported {
            Status::Unknown
        } else if accepted == 0 {
            Status::Failed
        } else if accepted < opts.min_accepted {
            Status::Unknown
        } else {
            Status::Tested
        };
        let req_reason: Option<String> = if unsupported {
            Some("unknown: unsupported-construct".to_string())
        } else if accepted == 0 {
            Some("no_accepted_samples".to_string())
        } else if accepted < opts.min_accepted {
            Some("under-sampled".to_string())
        } else {
            None
        };

        for (idx, _) in requires.iter().enumerate() {
            let st = mark_assumed(assumption_list.len(), req_status);
            let entry = target_entry(opts, seed, attempts_done, accepted, st, None);
            let mut ob = Obligation::base(
                &format!("{}#requires[{}]", qual, idx),
                &qual,
                "requires",
                Some(file),
                Some(fn_decl.line),
                st,
            );
            ob.trivially_satisfied = false;
            ob.assumptions = assumption_list.clone();
            ob.reason = req_reason.clone();
            ob.targets = Some(vec![entry]);
            out.push(ob);
        }

        for (idx, clause) in ensures.iter().enumerate() {
            let st = mark_assumed(assumption_list.len(), status);
            let entry = target_entry(
                opts,
                seed,
                attempts_done,
                accepted,
                st,
                shrunk_json.as_ref(),
            );
            let mut ob = Obligation::base(
                &format!("{}#ensures[{}]", qual, idx),
                &qual,
                "ensures",
                Some(file),
                Some(fn_decl.line),
                st,
            );
            ob.trivially_satisfied = is_syntactically_true(&clause.e);
            if let Some(sj) = &shrunk_json {
                ob.counterexample = Ce::Value(sj.clone());
            }
            ob.assumptions = assumption_list.clone();
            ob.reason = reason.clone();
            ob.targets = Some(vec![entry]);
            out.push(ob);
        }

        if let Some(first) = first_accepted {
            if fn_decl.api {
                let mut w = BTreeMap::new();
                for (i, (pname, _)) in fn_decl.params.iter().enumerate() {
                    w.insert(pname.clone(), first[i].clone());
                }
                witnesses.insert(qual, w);
            }
        }
    }

    Tier1Outcome {
        obligations: out,
        witnesses,
    }
}
