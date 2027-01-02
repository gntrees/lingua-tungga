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

fn unsupported_generation(ty: &TypeExpr) -> String {
    format!(
        "{}: unsupported parameter type {}",
        UNSUPPORTED_CONSTRUCT, ty.name
    )
}

fn gen_value(ty0: &TypeExpr, rng: &mut Rng, pkg: &Package, depth: usize) -> Result<Val, String> {
    let ty = base_type(ty0, pkg);
    if depth > 8 {
        return Err(unsupported_generation(&ty));
    }
    let name = ty.name.as_str();
    if let Some(ft) = IntType::from_name(name) {
        let unsigned = !ft.is_signed();
        if name == "I64" {
            // Keep the original I64 edge/random sequence stable.
            let edges: &[i64] = &[-10, -5, -1, 0, 1, 2, 3, 5, 10, 255];
            if rng.next() < 0.55 {
                return Ok(fixed(ft, IntValue::Signed(*pick(rng, edges) as i128)));
            }
            let v = (rng.next() * 21.0).floor() as i64 - 10;
            return Ok(fixed(ft, IntValue::Signed(v as i128)));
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
        return Ok(if unsigned {
            fixed(ft, IntValue::Unsigned(value.max(0) as u128))
        } else {
            let max = ft.max_i128().unwrap_or(i128::MAX);
            fixed(ft, IntValue::Signed(value.clamp(ft.min_i128(), max)))
        });
    }
    if matches!(name, "Int" | "Z" | "Nat") {
        let unsigned = name == "Nat" || name == "U64";
        let edges: &[i64] = if unsigned {
            &[0, 1, 2, 3, 5, 10, 20, 255]
        } else {
            &[-10, -5, -1, 0, 1, 2, 3, 5, 10, 255]
        };
        if rng.next() < 0.55 {
            return Ok(int(*pick(rng, edges)));
        }
        let v = (rng.next() * 21.0).floor() as i64 - 10;
        return Ok(int(if unsigned { v.abs() } else { v }));
    }
    if name == "Bool" {
        return Ok(bool_(rng.next() < 0.5));
    }
    if name == "Decimal" {
        let (scale, width) = ty.decimal.unwrap_or((2, lt_hir::DecimalWidth::I128));
        let edges: &[i128] = &[-100, -1, 0, 1, 15, 50, 123, 1234];
        let coef = if rng.next() < 0.7 {
            *pick(rng, edges)
        } else {
            (rng.next() * 201.0).floor() as i128 - 100
        };
        let coef = match width {
            lt_hir::DecimalWidth::I64 => coef.clamp(i64::MIN as i128, i64::MAX as i128),
            lt_hir::DecimalWidth::I128 => coef,
        };
        return Ok(Val::Decimal { coef, scale, width });
    }
    if name == "Bytes" {
        let opts: &[&[u8]] = &[&[], &[0], &[0, 1, 255], b"hi", &[0xc0, 0xff, 0x10]];
        return Ok(Val::Bytes(pick(rng, opts).to_vec()));
    }
    if name == "JsonNumber" {
        let opts = ["0", "1", "-1", "1.50", "-0", "1e2", "3.14"];
        return Ok(Val::JsonNumber(pick(rng, &opts).to_string()));
    }
    if name == "NumError" {
        let variant = if rng.next() < 0.5 {
            "Overflow"
        } else {
            "DivisionByZero"
        };
        return Ok(Val::Variant {
            ty: "NumError".to_string(),
            variant: variant.to_string(),
            payload: Vec::new(),
        });
    }
    if matches!(name, "Utf8" | "Ascii" | "Str") {
        let opts = ["", "a", "ab", "abc", "hello"];
        return Ok(str_(pick(rng, &opts)));
    }
    if name == "Unit" {
        return Ok(unit());
    }
    if name == "Option" {
        if rng.next() < 0.25 || ty.args.is_empty() {
            return Ok(none());
        }
        return Ok(some(gen_value(&ty.args[0], rng, pkg, depth + 1)?));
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
        return Ok(Val::Variant {
            ty: "Result".to_string(),
            variant: if okv { "Ok" } else { "Err" }.to_string(),
            payload: vec![gen_value(
                if okv { &inner } else { &err_ty },
                rng,
                pkg,
                depth + 1,
            )?],
        });
    }
    if name == "List" {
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
            items.push(gen_value(&inner, rng, pkg, depth + 1)?);
        }
        return Ok(Val::List(items));
    }
    if name == "Map" {
        let key_ty = ty
            .args
            .get(0)
            .cloned()
            .unwrap_or_else(|| TypeExpr::simple("I64"));
        let value_ty = ty
            .args
            .get(1)
            .cloned()
            .unwrap_or_else(|| TypeExpr::simple("I64"));
        let n = if rng.next() < 0.25 {
            0
        } else {
            (rng.next() * 3.0).floor() as usize + 1
        };
        let mut entries = Vec::new();
        for _ in 0..n {
            let k = gen_value(&key_ty, rng, pkg, depth + 1)?;
            let v = gen_value(&value_ty, rng, pkg, depth + 1)?;
            map_insert(&mut entries, k, v, pkg.ir_program.as_deref());
        }
        return Ok(Val::Map(entries));
    }
    if name == "Dict" {
        let value_ty = ty
            .args
            .get(0)
            .cloned()
            .unwrap_or_else(|| TypeExpr::simple("I64"));
        let n = if rng.next() < 0.25 {
            0
        } else {
            (rng.next() * 3.0).floor() as usize + 1
        };
        let mut entries = Vec::new();
        for i in 0..n {
            let k = str_(&format!("k{}", i));
            let v = gen_value(&value_ty, rng, pkg, depth + 1)?;
            dict_insert(&mut entries, k, v);
        }
        return Ok(Val::Dict(entries));
    }
    if name == "Set" {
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
        let mut items: Vec<Val> = Vec::new();
        for _ in 0..n {
            let item = gen_value(&inner, rng, pkg, depth + 1)?;
            set_insert(&mut items, item, pkg.ir_program.as_deref());
        }
        return Ok(Val::Set(items));
    }
    if let Some(st) = pkg.find_struct(name) {
        let mut fields = BTreeMap::new();
        for (fname, fty) in &st.fields {
            fields.insert(fname.clone(), gen_value(fty, rng, pkg, depth + 1)?);
        }
        return Ok(Val::Struct {
            ty: name.to_string(),
            fields,
        });
    }
    if let Some(en) = pkg.find_enum(name) {
        if !en.variants.is_empty() {
            let v = pick(rng, &en.variants).clone();
            let mut payload = Vec::new();
            for p in &v.1 {
                payload.push(gen_value(p, rng, pkg, depth + 1)?);
            }
            return Ok(Val::Variant {
                ty: name.to_string(),
                variant: v.0,
                payload,
            });
        }
    }
    Err(unsupported_generation(&ty))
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
        Val::Decimal { coef, scale, width } => {
            let mut out = Vec::new();
            if *coef != 0 {
                out.push(Val::Decimal {
                    coef: 0,
                    scale: *scale,
                    width: *width,
                });
                out.push(Val::Decimal {
                    coef: coef / 2,
                    scale: *scale,
                    width: *width,
                });
                if *coef > 1 {
                    out.push(Val::Decimal {
                        coef: coef - 1,
                        scale: *scale,
                        width: *width,
                    });
                } else if *coef < -1 {
                    out.push(Val::Decimal {
                        coef: coef + 1,
                        scale: *scale,
                        width: *width,
                    });
                }
            }
            out
        }
        Val::Bytes(bytes) => {
            let mut out = Vec::new();
            if !bytes.is_empty() {
                out.push(Val::Bytes(Vec::new()));
                if bytes.len() > 1 {
                    out.push(Val::Bytes(bytes[..bytes.len() - 1].to_vec()));
                }
                for i in 0..bytes.len() {
                    if bytes[i] != 0 {
                        let mut next = bytes.clone();
                        next[i] = 0;
                        out.push(Val::Bytes(next));
                    }
                }
            }
            out
        }
        Val::JsonNumber(raw) => {
            if raw != "0" {
                vec![Val::JsonNumber("0".to_string())]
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
        Val::Map(entries) => {
            let mut out = Vec::new();
            if entries.is_empty() {
                return out;
            }
            out.push(Val::Map(Vec::new()));
            let key_ty = ty
                .args
                .get(0)
                .cloned()
                .unwrap_or_else(|| TypeExpr::simple("I64"));
            let value_ty = ty
                .args
                .get(1)
                .cloned()
                .unwrap_or_else(|| TypeExpr::simple("I64"));
            for i in 0..entries.len() {
                let mut removed = entries.clone();
                removed.remove(i);
                out.push(Val::Map(removed));
                for sk in simple_shrink(&entries[i].0, &key_ty, pkg) {
                    let mut next = Vec::new();
                    for (j, (k, val)) in entries.iter().enumerate() {
                        if j == i {
                            map_insert(
                                &mut next,
                                sk.clone(),
                                val.clone(),
                                pkg.ir_program.as_deref(),
                            );
                        } else {
                            map_insert(
                                &mut next,
                                k.clone(),
                                val.clone(),
                                pkg.ir_program.as_deref(),
                            );
                        }
                    }
                    out.push(Val::Map(next));
                }
                for sv in simple_shrink(&entries[i].1, &value_ty, pkg) {
                    let mut next = entries.clone();
                    next[i].1 = sv;
                    let mut sorted = Vec::new();
                    for (k, val) in next {
                        map_insert(&mut sorted, k, val, pkg.ir_program.as_deref());
                    }
                    out.push(Val::Map(sorted));
                }
            }
            out
        }
        Val::Dict(entries) => {
            let mut out = Vec::new();
            if entries.is_empty() {
                return out;
            }
            out.push(Val::Dict(Vec::new()));
            let key_ty = TypeExpr::simple("Utf8");
            let value_ty = ty
                .args
                .get(0)
                .cloned()
                .unwrap_or_else(|| TypeExpr::simple("I64"));
            for i in 0..entries.len() {
                let mut removed = entries.clone();
                removed.remove(i);
                out.push(Val::Dict(removed));
                for sk in simple_shrink(&entries[i].0, &key_ty, pkg) {
                    let mut next = entries.clone();
                    next[i].0 = sk;
                    out.push(Val::Dict(next));
                }
                for sv in simple_shrink(&entries[i].1, &value_ty, pkg) {
                    let mut next = entries.clone();
                    next[i].1 = sv;
                    out.push(Val::Dict(next));
                }
            }
            out
        }
        Val::Set(items) => {
            let mut out = Vec::new();
            if items.is_empty() {
                return out;
            }
            out.push(Val::Set(Vec::new()));
            let inner = ty
                .args
                .get(0)
                .cloned()
                .unwrap_or_else(|| TypeExpr::simple("I64"));
            for i in 0..items.len() {
                let mut removed = items.clone();
                removed.remove(i);
                out.push(Val::Set(removed));
                for s in simple_shrink(&items[i], &inner, pkg) {
                    let mut next: Vec<Val> = Vec::new();
                    for (j, item) in items.iter().enumerate() {
                        if j == i {
                            set_insert(&mut next, s.clone(), pkg.ir_program.as_deref());
                        } else {
                            set_insert(&mut next, item.clone(), pkg.ir_program.as_deref());
                        }
                    }
                    out.push(Val::Set(next));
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
                let arg_ty = if vty == "Result" && variant == "Err" {
                    ty.args
                        .get(1)
                        .cloned()
                        .unwrap_or_else(|| TypeExpr::simple("I64"))
                } else {
                    ty.args
                        .get(i)
                        .cloned()
                        .unwrap_or_else(|| TypeExpr::simple("I64"))
                };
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
    requires_ok: bool,
    requires_true: Vec<bool>,
    failed_ensures: Vec<usize>,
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
    let requires_count = fn_decl
        .clauses
        .iter()
        .filter(|c| c.kind == ClauseKind::Requires)
        .count();
    let ensures_count = fn_decl
        .clauses
        .iter()
        .filter(|c| c.kind == ClauseKind::Ensures)
        .count();
    let mut last_requires_true = vec![false; requires_count];
    let mut last_requires_ok = false;
    let inner = (|| -> Result<RunResult, String> {
        // Refined/invariant parameter values must satisfy their predicates.
        for (pname, pty) in &fn_decl.params {
            if let Some((ref_owner, ref_decl)) = rt.pkg.find_refine_owner(&pty.name) {
                let ref_decl = ref_decl.clone();
                let ref_bind = vec![(
                    "self".to_string(),
                    bindings
                        .iter()
                        .find(|(n, _)| n == pname)
                        .map(|(_, v)| v.clone())
                        .unwrap(),
                )];
                let previous_pkg = rt.pkg;
                rt.pkg = ref_owner;
                let pred_res = eval_contract(&ref_decl.predicate, &ref_bind, rt, &mut ctx);
                rt.pkg = previous_pkg;
                if !pred_res? {
                    return Ok(RunResult {
                        requires_ok: false,
                        requires_true: vec![false; requires_count],
                        failed_ensures: Vec::new(),
                        unsupported: None,
                        error: None,
                    });
                }
            }
        }
        let mut requires_true = vec![false; requires_count];
        let mut requires_ok = true;
        let mut req_index = 0usize;
        for c in &fn_decl.clauses {
            match c.kind {
                ClauseKind::Requires => {
                    let satisfied = eval_contract(&c.e, &bindings, rt, &mut ctx)?;
                    requires_true[req_index] = satisfied;
                    last_requires_true[req_index] = satisfied;
                    req_index += 1;
                    requires_ok &= satisfied;
                }
                ClauseKind::Assume => {
                    if !eval_contract(&c.e, &bindings, rt, &mut ctx)? {
                        requires_ok = false;
                    }
                }
                ClauseKind::Ensures => {}
            }
        }
        last_requires_ok = requires_ok;
        if !requires_ok {
            return Ok(RunResult {
                requires_ok: false,
                requires_true,
                failed_ensures: Vec::new(),
                unsupported: None,
                error: None,
            });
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
                    requires_ok: true,
                    requires_true,
                    failed_ensures: (0..ensures_count).collect(),
                    unsupported,
                    error: Some(e),
                });
            }
        };
        let mut bindings2 = bindings.clone();
        bindings2.push(("out".to_string(), out));
        let mut failed_ensures = Vec::new();
        for (idx, c) in fn_decl
            .clauses
            .iter()
            .filter(|c| c.kind == ClauseKind::Ensures)
            .enumerate()
        {
            if !eval_contract(&c.e, &bindings2, rt, &mut ctx)? {
                failed_ensures.push(idx);
            }
        }
        Ok(RunResult {
            requires_ok: true,
            requires_true,
            failed_ensures,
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
            if unsupported.is_some() {
                RunResult {
                    requires_ok: true,
                    requires_true: vec![false; requires_count],
                    failed_ensures: Vec::new(),
                    unsupported,
                    error: Some(e),
                }
            } else {
                // A trap while evaluating parameters/requires/ensures must not
                // count as passing every ensures clause.
                RunResult {
                    requires_ok: last_requires_ok,
                    requires_true: last_requires_true,
                    failed_ensures: (0..ensures_count).collect(),
                    unsupported: None,
                    error: Some(e),
                }
            }
        }
    }
}

fn shrink(
    rt: &mut Runtime,
    fn_decl: &FnDecl,
    args: &[Val],
    pkg: &Package,
    clause_index: usize,
) -> Vec<Val> {
    let mut best: Vec<Val> = args.to_vec();
    for _ in 0..50 {
        let mut improved = false;
        for i in 0..best.len() {
            let ty = fn_decl.params[i].1.clone();
            for cand in simple_shrink(&best[i], &ty, pkg) {
                let mut trial = best.clone();
                trial[i] = cand;
                let r = run_case(rt, fn_decl, &trial);
                if r.requires_ok && r.failed_ensures.contains(&clause_index) {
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

/// Generate the first `n` raw candidate argument vectors for a procedure with
/// the shared mulberry32 sampler. Used by Tier 1 harness conformance tests.
pub fn candidate_sequence(
    pkg: &Package,
    fn_name: &str,
    file: &str,
    n: usize,
) -> Result<Vec<Vec<Val>>, String> {
    let fn_decl = pkg
        .find_fn(fn_name)
        .ok_or_else(|| format!("missing procedure {}", fn_name))?;
    let qual = format!("{}.{}", pkg.name, fn_decl.name);
    let seed = seed_for(file, &qual, 0);
    let mut rng = Rng::new(seed);
    let mut out = Vec::new();
    for _ in 0..n {
        let mut args = Vec::with_capacity(fn_decl.params.len());
        for (_, ty) in &fn_decl.params {
            args.push(gen_value(ty, &mut rng, pkg, 0)?);
        }
        out.push(args);
    }
    Ok(out)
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

    // D11: generic contracts (and contracts that invoke generic procedures)
    // are explicit `unknown: generic` obligations, never sampled or shrunk.
    out.extend(crate::solver::generic_contract_obligations(pkg, file));

    for fn_decl in &pkg.functions {
        if fn_decl.ghost {
            continue;
        }
        if pkg.has_generic_contract_context(fn_decl) {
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
        let mut unsupported = false;
        let mut shrunk_ensures: Vec<Option<Vec<Val>>> = vec![None; ensures.len()];
        let mut requires_satisfied: Vec<u64> = vec![0; requires.len()];
        let mut first_accepted: Option<Vec<Val>> = None;
        for _ in 0..opts.attempts {
            attempts_done += 1;
            let mut args: Vec<Val> = Vec::with_capacity(fn_decl.params.len());
            let mut generation_failed = false;
            for (_, ty) in &fn_decl.params {
                match gen_value(ty, &mut rng, pkg, 0) {
                    Ok(value) => args.push(value),
                    Err(_) => {
                        generation_failed = true;
                        break;
                    }
                }
            }
            if generation_failed {
                unsupported = true;
                break;
            }
            let r = run_case(rt, fn_decl, &args);
            if r.unsupported.is_some() {
                unsupported = true;
                break;
            }
            for (idx, satisfied) in r.requires_true.iter().enumerate() {
                if *satisfied {
                    requires_satisfied[idx] += 1;
                }
            }
            if !r.requires_ok {
                continue;
            }
            accepted += 1;
            if first_accepted.is_none() {
                first_accepted = Some(args.clone());
            }
            for (clause_index, slot) in shrunk_ensures.iter_mut().enumerate() {
                if slot.is_none() && r.failed_ensures.contains(&clause_index) {
                    *slot = Some(shrink(rt, fn_decl, &args, pkg, clause_index));
                }
            }
            if !ensures.is_empty() && shrunk_ensures.iter().all(Option::is_some) {
                break;
            }
        }

        let param_json = |values: &[Val]| -> Json {
            let mut fields = Vec::new();
            for (i, (pname, _)) in fn_decl.params.iter().enumerate() {
                fields.push((pname.clone(), value_to_json(&values[i])));
            }
            Json::Obj(fields)
        };

        for (idx, satisfied) in requires_satisfied.iter().copied().enumerate() {
            let (req_status, req_reason) = if unsupported {
                (
                    Status::Unknown,
                    Some("unknown: unsupported-construct".to_string()),
                )
            } else if satisfied == 0 {
                (Status::Failed, Some("no_accepted_samples".to_string()))
            } else if satisfied < opts.min_accepted {
                (Status::Unknown, Some("under-sampled".to_string()))
            } else {
                (Status::Tested, None)
            };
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
            ob.reason = req_reason;
            ob.targets = Some(vec![entry]);
            out.push(ob);
        }

        for (idx, clause) in ensures.iter().enumerate() {
            let shrunk = shrunk_ensures[idx].as_ref();
            let shrunk_json = shrunk.map(|vals| param_json(vals));
            let (ensure_status, ensure_reason) = if unsupported {
                (
                    Status::Unknown,
                    Some("unknown: unsupported-construct".to_string()),
                )
            } else if shrunk_json.is_some() {
                (Status::Failed, None)
            } else if accepted == 0 {
                (Status::Failed, Some("no_accepted_samples".to_string()))
            } else if accepted < opts.min_accepted {
                (Status::Unknown, Some("under-sampled".to_string()))
            } else {
                (Status::Tested, None)
            };
            let st = mark_assumed(assumption_list.len(), ensure_status);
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
            ob.reason = ensure_reason;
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
