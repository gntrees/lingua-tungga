// Tier 3 (symbolic execution + built-in linear verifier) and shared formula
// utilities used by Tier 4 refinements. Ported from spikes/verify/src/solver.ts.
// Sound but incomplete quantifier-free linear integer solver: DNF +
// Fourier-Motzkin over exact rationals (i128), plus integer counterexample
// search.

use crate::ast::*;
use crate::external::{encode_formula, encode_vc, solve_external, ExternalOutcome, SolverBackend};
use crate::int::*;
use crate::obligation::{cex_from_map, Assumption, Ce, Obligation, Status};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Clone)]
pub struct Unknown {
    pub reason: String,
}

impl Unknown {
    fn new(reason: &str) -> Self {
        Unknown {
            reason: reason.to_string(),
        }
    }
    fn owned(reason: String) -> Self {
        Unknown { reason }
    }
}

fn unknown_reason(raw: &str) -> String {
    let prefixed = if raw.trim().starts_with("unknown:") {
        raw.to_string()
    } else {
        format!("unknown: {}", raw)
    };
    crate::obligation::reason::normalize_solver_reason(&prefixed)
}

type UR<T> = Result<T, Unknown>;

// ---------- exact fractions ----------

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frac {
    pub n: i128,
    pub d: i128,
}

impl Frac {
    pub fn new(mut n: i128, mut d: i128) -> Frac {
        if d == 0 {
            panic!("zero denominator");
        }
        if d < 0 {
            n = -n;
            d = -d;
        }
        let g = gcd_i128(n, d);
        Frac { n: n / g, d: d / g }
    }
    pub fn from_i64(x: i64) -> Frac {
        Frac { n: x as i128, d: 1 }
    }
    pub fn from_i128(x: i128) -> Frac {
        Frac { n: x, d: 1 }
    }
    pub fn zero() -> Frac {
        Frac { n: 0, d: 1 }
    }
    pub fn add(self, o: Frac) -> Frac {
        Frac::new(self.n * o.d + o.n * self.d, self.d * o.d)
    }
    pub fn sub(self, o: Frac) -> Frac {
        Frac::new(self.n * o.d - o.n * self.d, self.d * o.d)
    }
    pub fn mul(self, o: Frac) -> Frac {
        Frac::new(self.n * o.n, self.d * o.d)
    }
    pub fn div(self, o: Frac) -> Frac {
        if o.n == 0 {
            panic!("division by zero");
        }
        Frac::new(self.n * o.d, self.d * o.n)
    }
    pub fn neg(self) -> Frac {
        Frac {
            n: -self.n,
            d: self.d,
        }
    }
    pub fn sign(self) -> i32 {
        if self.n == 0 {
            0
        } else if self.n > 0 {
            1
        } else {
            -1
        }
    }
    pub fn is_zero(self) -> bool {
        self.n == 0
    }
    pub fn to_f64(self) -> f64 {
        self.n as f64 / self.d as f64
    }
}

// ---------- linear expressions ----------

#[derive(Debug, Clone)]
pub struct Lin {
    pub c: Frac,
    pub t: BTreeMap<String, Frac>,
}

fn lin_clean(mut l: Lin) -> Lin {
    l.t.retain(|_, v| !v.is_zero());
    l
}

fn lin_num_i(n: i64) -> Lin {
    lin_num_i128(n as i128)
}

fn lin_num_i128(n: i128) -> Lin {
    Lin {
        c: Frac::from_i128(n),
        t: BTreeMap::new(),
    }
}

fn lin_var(name: &str) -> Lin {
    let mut t = BTreeMap::new();
    t.insert(name.to_string(), Frac::from_i64(1));
    Lin { c: Frac::zero(), t }
}

fn lin_const(x: &Lin) -> Option<Frac> {
    if x.t.is_empty() {
        Some(x.c)
    } else {
        None
    }
}

fn lin_add(a: &Lin, b: &Lin) -> Lin {
    let mut t = a.t.clone();
    for (k, v) in &b.t {
        let prev = t.get(k).copied().unwrap_or_else(Frac::zero);
        t.insert(k.clone(), prev.add(*v));
    }
    lin_clean(Lin { c: a.c.add(b.c), t })
}

fn lin_neg(a: &Lin) -> Lin {
    let mut t = BTreeMap::new();
    for (k, v) in &a.t {
        t.insert(k.clone(), v.neg());
    }
    Lin { c: a.c.neg(), t }
}

fn lin_sub(a: &Lin, b: &Lin) -> Lin {
    lin_add(a, &lin_neg(b))
}

fn lin_scale(a: &Lin, k: Frac) -> Lin {
    let mut t = BTreeMap::new();
    for (name, v) in &a.t {
        t.insert(name.clone(), v.mul(k));
    }
    lin_clean(Lin { c: a.c.mul(k), t })
}

// ---------- formulas ----------

#[derive(Debug, Clone)]
pub enum F {
    Const(bool),
    Cmp { op: String, l: Lin, r: Lin },
    And(Vec<F>),
    Or(Vec<F>),
    Not(Box<F>),
}

fn f_const(v: bool) -> F {
    F::Const(v)
}

fn f_and(xs: Vec<F>) -> F {
    let mut flat: Vec<F> = Vec::new();
    for x in xs {
        match x {
            F::Const(false) => return f_const(false),
            F::Const(true) => continue,
            F::And(inner) => flat.extend(inner),
            other => flat.push(other),
        }
    }
    if flat.is_empty() {
        f_const(true)
    } else if flat.len() == 1 {
        flat.into_iter().next().unwrap()
    } else {
        F::And(flat)
    }
}

fn f_or(xs: Vec<F>) -> F {
    let mut flat: Vec<F> = Vec::new();
    for x in xs {
        match x {
            F::Const(true) => return f_const(true),
            F::Const(false) => continue,
            F::Or(inner) => flat.extend(inner),
            other => flat.push(other),
        }
    }
    if flat.is_empty() {
        f_const(false)
    } else if flat.len() == 1 {
        flat.into_iter().next().unwrap()
    } else {
        F::Or(flat)
    }
}

fn f_not(f: F) -> F {
    F::Not(Box::new(f))
}

fn mk_cmp(op: &str, l: &Lin, r: &Lin) -> UR<F> {
    let d = lin_sub(l, r);
    if d.t.is_empty() {
        let c = d.c.sign();
        let v = match op {
            "==" => c == 0,
            "!=" => c != 0,
            "<" => c < 0,
            "<=" => c <= 0,
            ">" => c > 0,
            ">=" => c >= 0,
            _ => return Err(Unknown::new("nonlinear")),
        };
        return Ok(f_const(v));
    }
    Ok(F::Cmp {
        op: op.to_string(),
        l: l.clone(),
        r: r.clone(),
    })
}

// ---------- symbolic values and execution ----------

#[derive(Debug, Clone)]
enum SV {
    Num {
        lin: Lin,
        ty: Option<IntType>,
    },
    Bool(F),
    Struct {
        fields: BTreeMap<String, SV>,
    },
    Enum {
        ty: String,
        variant: String,
        payload: Vec<SV>,
    },
    Option {
        some: F,
        val: Box<SV>,
    },
    Unit,
}

fn sv_bool(f: F) -> SV {
    SV::Bool(f)
}
fn sv_num(lin: Lin) -> SV {
    SV::Num { lin, ty: None }
}
fn sv_num_typed(lin: Lin, ty: Option<IntType>) -> SV {
    SV::Num { lin, ty }
}
fn sv_some(v: SV) -> SV {
    SV::Option {
        some: f_const(true),
        val: Box::new(v),
    }
}
fn sv_none() -> SV {
    SV::Option {
        some: f_const(false),
        val: Box::new(SV::Unit),
    }
}
fn sv_iff(a: &F, b: &F) -> F {
    f_or(vec![
        f_and(vec![a.clone(), b.clone()]),
        f_and(vec![f_not(a.clone()), f_not(b.clone())]),
    ])
}

#[derive(Clone)]
struct EvalMode {
    checked: bool,
    conds: Vec<F>,
}

impl EvalMode {
    fn spec() -> Self {
        EvalMode {
            checked: false,
            conds: Vec::new(),
        }
    }
    fn with_checked(checked: bool, conds: Vec<F>) -> Self {
        EvalMode { checked, conds }
    }
}

#[derive(Debug, Clone)]
struct Outcome {
    conds: Vec<F>,
    env: BTreeMap<String, SV>,
    types: BTreeMap<String, TypeExpr>,
    last: Option<SV>,
    done: bool,
    ret: Option<SV>,
}

#[derive(Debug, Clone)]
struct VC {
    kind: String,
    conds: Vec<F>,
    post: F,
    id_suffix: Option<String>,
    unknown_reason: Option<String>,
}

struct SymCtx<'a> {
    pkg: &'a Package,
    stack: Vec<String>,
    binding_stack: Vec<String>,
    inlining: i32,
    loop_count: i32,
    overflow_counts: HashMap<usize, usize>,
    construct_counts: HashMap<usize, usize>,
    vcs: Vec<VC>,
    ret_fixed: Option<IntType>,
    ret_type: Option<TypeExpr>,
}

impl<'a> SymCtx<'a> {
    fn new(pkg: &'a Package) -> Self {
        SymCtx {
            pkg,
            stack: Vec::new(),
            binding_stack: Vec::new(),
            inlining: 50,
            loop_count: 0,
            overflow_counts: HashMap::new(),
            construct_counts: HashMap::new(),
            vcs: Vec::new(),
            ret_fixed: None,
            ret_type: None,
        }
    }
}

fn fixed_int_type(ty: &TypeExpr, pkg: &Package) -> Option<IntType> {
    let mut cur = ty.clone();
    for _ in 0..32 {
        if let Some(r) = pkg.find_refine(&cur.name) {
            cur = r.base.clone();
        } else {
            break;
        }
    }
    IntType::from_name(&cur.name)
}

fn apply_sv_type(v: SV, ty: &TypeExpr, pkg: &Package) -> SV {
    if let SV::Num { lin, .. } = v {
        if let Some(ft) = fixed_int_type(ty, pkg) {
            return sv_num_typed(lin, Some(ft));
        }
        return sv_num(lin);
    }
    v
}

fn merge_int_type(a: Option<IntType>, b: Option<IntType>, _checked: bool) -> UR<Option<IntType>> {
    match (a, b) {
        (Some(x), Some(y)) if x != y => Err(Unknown::new("mixed_fixed_width")),
        (Some(x), _) | (_, Some(x)) => Ok(Some(x)),
        (None, None) => Ok(None),
    }
}

fn range_condition(ty: IntType, lin: &Lin) -> UR<F> {
    if let Some((min, max)) = ty.symbolic_bounds() {
        let lo = mk_cmp(">=", lin, &lin_num_i128(min))?;
        let hi = mk_cmp("<=", lin, &lin_num_i128(max))?;
        Ok(f_and(vec![lo, hi]))
    } else {
        let reason = if ty.is_signed() {
            "i128_range"
        } else {
            "u128_range"
        };
        // 128-bit bounds exceed the i128 rational solver safely. Constants
        // are checked against the type directly; symbolic expressions degrade
        // to unknown, never proven.
        match lin_const(lin) {
            Some(c) if c.d == 1 => {
                if ty.is_signed() {
                    Ok(f_const(ty.contains_i128(c.n)))
                } else {
                    Ok(f_const(c.n >= 0))
                }
            }
            _ => Err(Unknown::new(reason)),
        }
    }
}

fn emit_checked_vc(ctx: &mut SymCtx, mode: &mut EvalMode, line: usize, safety: F) {
    let count = ctx.overflow_counts.entry(line).or_insert(0);
    *count += 1;
    let suffix = if *count == 1 {
        format!("#overflow[{}]", line)
    } else {
        format!("#overflow[{}].{}", line, *count)
    };
    ctx.vcs.push(VC {
        kind: "overflow".to_string(),
        conds: mode.conds.clone(),
        post: safety.clone(),
        id_suffix: Some(suffix),
        unknown_reason: None,
    });
    // Subsequent operations on this path only happen if this operation
    // returned Ok, so the safety side condition is assumed from here on.
    mode.conds.push(safety);
}

fn emit_unknown_vc(ctx: &mut SymCtx, mode: &EvalMode, line: usize, reason: &str) {
    let count = ctx.overflow_counts.entry(line).or_insert(0);
    *count += 1;
    let suffix = if *count == 1 {
        format!("#overflow[{}]", line)
    } else {
        format!("#overflow[{}].{}", line, *count)
    };
    ctx.vcs.push(VC {
        kind: "overflow".to_string(),
        conds: mode.conds.clone(),
        post: f_const(true),
        id_suffix: Some(suffix),
        unknown_reason: Some(unknown_reason(reason)),
    });
}

fn push_construct_vc(
    ctx: &mut SymCtx,
    conds: &[F],
    line: usize,
    post: F,
    unknown_reason: Option<String>,
) {
    let count = ctx.construct_counts.entry(line).or_insert(0);
    *count += 1;
    let suffix = if *count == 1 {
        format!("#constructs[{}]", line)
    } else {
        format!("#constructs[{}].{}", line, *count)
    };
    ctx.vcs.push(VC {
        kind: "constructs".to_string(),
        conds: conds.to_vec(),
        post,
        id_suffix: Some(suffix),
        unknown_reason,
    });
}

fn map_predicate_unknown(mut e: Unknown) -> Unknown {
    let code = crate::obligation::reason::code(&e.reason);
    if code == "unsupported_spec_expr" {
        e.reason = crate::obligation::reason::UNSUPPORTED_PREDICATE.to_string();
    }
    e
}

fn eval_predicate_bool(e: &Expr, env: &BTreeMap<String, SV>, ctx: &mut SymCtx) -> UR<F> {
    eval_spec_bool(e, env, ctx).map_err(map_predicate_unknown)
}

fn eval_refine_predicate<'a>(
    owner: &'a Package,
    decl: &RefineDecl,
    value: SV,
    ctx: &mut SymCtx<'a>,
) -> UR<F> {
    let mut env = BTreeMap::new();
    env.insert("self".to_string(), value);
    let previous = ctx.pkg;
    ctx.pkg = owner;
    let res = eval_predicate_bool(&decl.predicate, &env, ctx);
    ctx.pkg = previous;
    res
}

fn eval_struct_invariant<'a>(
    owner: &'a Package,
    decl: &StructDecl,
    fields: &BTreeMap<String, SV>,
    self_val: SV,
    ctx: &mut SymCtx<'a>,
) -> UR<F> {
    let inv = decl
        .invariant
        .as_ref()
        .ok_or_else(|| Unknown::new("unsupported-construct"))?;
    let mut env = fields.clone();
    env.insert("self".to_string(), self_val);
    let previous = ctx.pkg;
    ctx.pkg = owner;
    let res = eval_predicate_bool(inv, &env, ctx);
    ctx.pkg = previous;
    res
}

fn eval_enum_invariant<'a>(
    owner: &'a Package,
    decl: &EnumDecl,
    self_val: SV,
    ctx: &mut SymCtx<'a>,
) -> UR<F> {
    let inv = decl
        .invariant
        .as_ref()
        .ok_or_else(|| Unknown::new("unsupported-construct"))?;
    let mut env = BTreeMap::new();
    env.insert("self".to_string(), self_val);
    let previous = ctx.pkg;
    ctx.pkg = owner;
    let res = eval_predicate_bool(inv, &env, ctx);
    ctx.pkg = previous;
    res
}

fn type_construct_predicates(
    ctx: &mut SymCtx,
    ty: &TypeExpr,
    value: &SV,
    skip_refine: bool,
) -> UR<Vec<F>> {
    let pkg = ctx.pkg;
    if !skip_refine {
        if let Some((owner, decl)) = pkg.find_refine_owner(&ty.name) {
            let decl = decl.clone();
            return Ok(vec![eval_refine_predicate(
                owner,
                &decl,
                value.clone(),
                ctx,
            )?]);
        }
    }
    if let Some((owner, decl)) = pkg.find_struct_owner(&ty.name) {
        if decl.invariant.is_some() {
            let decl = decl.clone();
            let SV::Struct { fields } = value else {
                return Err(Unknown::new("unsupported-construct"));
            };
            return Ok(vec![eval_struct_invariant(
                owner,
                &decl,
                fields,
                value.clone(),
                ctx,
            )?]);
        }
    }
    if let Some((owner, decl)) = pkg.find_enum_owner(&ty.name) {
        if decl.invariant.is_some() {
            let decl = decl.clone();
            return Ok(vec![eval_enum_invariant(owner, &decl, value.clone(), ctx)?]);
        }
    }
    Ok(Vec::new())
}

fn emit_type_construction(
    ctx: &mut SymCtx,
    mode: &mut EvalMode,
    line: usize,
    ty: &TypeExpr,
    value: &SV,
    skip_refine: bool,
) -> UR<()> {
    if !mode.checked {
        return Ok(());
    }
    match type_construct_predicates(ctx, ty, value, skip_refine) {
        Ok(preds) => {
            let base_conds = mode.conds.clone();
            for pred in &preds {
                push_construct_vc(ctx, &base_conds, line, pred.clone(), None);
            }
            for pred in preds {
                mode.conds.push(pred);
            }
        }
        Err(e) => {
            let reason = unknown_reason(&e.reason);
            push_construct_vc(ctx, &mode.conds.clone(), line, f_const(true), Some(reason));
        }
    }
    Ok(())
}

fn emit_struct_constructor_constraints<'a>(
    ctx: &mut SymCtx<'a>,
    mode: &mut EvalMode,
    line: usize,
    owner: &'a Package,
    decl: &StructDecl,
    fields: &BTreeMap<String, SV>,
    self_val: &SV,
) -> UR<()> {
    if !mode.checked {
        return Ok(());
    }
    let previous = ctx.pkg;
    ctx.pkg = owner;
    for (fname, fty) in &decl.fields {
        if let Some(fval) = fields.get(fname) {
            emit_type_construction(ctx, mode, line, fty, fval, false)?;
        }
    }
    if decl.invariant.is_some() {
        match eval_struct_invariant(owner, decl, fields, self_val.clone(), ctx) {
            Ok(pred) => {
                push_construct_vc(ctx, &mode.conds.clone(), line, pred.clone(), None);
                mode.conds.push(pred);
            }
            Err(e) => {
                let reason = unknown_reason(&e.reason);
                push_construct_vc(ctx, &mode.conds.clone(), line, f_const(true), Some(reason));
            }
        }
    }
    ctx.pkg = previous;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_enum_constructor_constraints<'a>(
    ctx: &mut SymCtx<'a>,
    mode: &mut EvalMode,
    line: usize,
    owner: &'a Package,
    decl: &EnumDecl,
    variant: &str,
    payload: &[SV],
    self_val: &SV,
) -> UR<()> {
    if !mode.checked {
        return Ok(());
    }
    let previous = ctx.pkg;
    ctx.pkg = owner;
    if let Some((_, ptypes)) = decl.variants.iter().find(|(name, _)| name == variant) {
        for (arg, pty) in payload.iter().zip(ptypes.iter()) {
            emit_type_construction(ctx, mode, line, pty, arg, false)?;
        }
    }
    if decl.invariant.is_some() {
        match eval_enum_invariant(owner, decl, self_val.clone(), ctx) {
            Ok(pred) => {
                push_construct_vc(ctx, &mode.conds.clone(), line, pred.clone(), None);
                mode.conds.push(pred);
            }
            Err(e) => {
                let reason = unknown_reason(&e.reason);
                push_construct_vc(ctx, &mode.conds.clone(), line, f_const(true), Some(reason));
            }
        }
    }
    ctx.pkg = previous;
    Ok(())
}

enum CheckCtor<'a> {
    Refine(&'a Package, &'a RefineDecl),
    Struct(&'a Package, &'a StructDecl),
    Enum(&'a Package, &'a EnumDecl),
}

fn search_check_ctor<'a>(pkg: &'a Package, last: &str) -> Option<CheckCtor<'a>> {
    let suffix = last.strip_prefix("check_")?;
    let suffix_snake = crate::runtime::snake(suffix);
    for r in &pkg.refines {
        if crate::runtime::snake(&r.name) == suffix_snake || r.name == suffix {
            return Some(CheckCtor::Refine(pkg, r));
        }
    }
    for s in &pkg.structs {
        if s.invariant.is_some()
            && (crate::runtime::snake(&s.name) == suffix_snake || s.name == suffix)
        {
            return Some(CheckCtor::Struct(pkg, s));
        }
    }
    for e in &pkg.enums {
        if e.invariant.is_some()
            && (crate::runtime::snake(&e.name) == suffix_snake || e.name == suffix)
        {
            return Some(CheckCtor::Enum(pkg, e));
        }
    }
    None
}

fn resolve_check_ctor<'a>(pkg: &'a Package, name: &str) -> Option<CheckCtor<'a>> {
    let last = name.rsplit(['.', ':']).next().unwrap_or(name);
    if let Some((binding, _)) = name.split_once('.') {
        if let Some((_, dep)) = pkg.imports.iter().find(|(b, _)| b == binding) {
            if let Some(c) = search_check_ctor(dep, last) {
                return Some(c);
            }
        }
    }
    if let Some(c) = search_check_ctor(pkg, last) {
        return Some(c);
    }
    for (_, dep) in &pkg.imports {
        if let Some(c) = search_check_ctor(dep, last) {
            return Some(c);
        }
    }
    None
}

fn emit_range_safety(
    ctx: &mut SymCtx,
    mode: &mut EvalMode,
    line: usize,
    ty: IntType,
    lin: &Lin,
) -> UR<()> {
    match range_condition(ty, lin) {
        Ok(safety) => emit_checked_vc(ctx, mode, line, safety),
        Err(Unknown { reason }) if reason == "i128_range" || reason == "u128_range" => {
            emit_unknown_vc(ctx, mode, line, &reason);
        }
        Err(e) => return Err(e),
    }
    Ok(())
}

fn emit_div_safety(
    ctx: &mut SymCtx,
    mode: &mut EvalMode,
    line: usize,
    ty: IntType,
    a: &Lin,
    b: &Lin,
    result: Option<&Lin>,
) -> UR<()> {
    let mut parts: Vec<F> = Vec::new();
    parts.push(mk_cmp("!=", b, &lin_num_i128(0))?);
    if ty.is_signed() {
        if ty.symbolic_bounds().is_some() {
            let is_min = mk_cmp("==", a, &lin_num_i128(ty.min_i128()))?;
            let is_neg1 = mk_cmp("==", b, &lin_num_i128(-1))?;
            parts.push(f_not(f_and(vec![is_min, is_neg1])));
        } else {
            emit_unknown_vc(ctx, mode, line, "i128_range");
        }
    }
    if let Some(r) = result {
        match range_condition(ty, r) {
            Ok(f) => parts.push(f),
            Err(Unknown { reason }) if reason == "i128_range" || reason == "u128_range" => {
                emit_unknown_vc(ctx, mode, line, &reason);
            }
            Err(e) => return Err(e),
        }
    }
    let safety = f_and(parts);
    emit_checked_vc(ctx, mode, line, safety);
    Ok(())
}

fn emit_rem_safety(
    ctx: &mut SymCtx,
    mode: &mut EvalMode,
    line: usize,
    ty: IntType,
    b: &Lin,
    result: Option<&Lin>,
) -> UR<()> {
    let mut parts: Vec<F> = Vec::new();
    parts.push(mk_cmp("!=", b, &lin_num_i128(0))?);
    if let Some(r) = result {
        match range_condition(ty, r) {
            Ok(f) => parts.push(f),
            Err(Unknown { reason }) if reason == "i128_range" || reason == "u128_range" => {
                emit_unknown_vc(ctx, mode, line, &reason);
            }
            Err(e) => return Err(e),
        }
    }
    let safety = f_and(parts);
    emit_checked_vc(ctx, mode, line, safety);
    Ok(())
}

fn div_lin(ll: &Lin, rr: &Lin) -> UR<Lin> {
    let lc = lin_const(ll);
    let rc = lin_const(rr);
    if let (Some(lc), Some(rc)) = (lc, rc) {
        if rc.is_zero() {
            return Err(Unknown::new("division_by_zero"));
        }
        let q = lc.div(rc);
        let t = q.n / q.d;
        return Ok(lin_num_i128(t));
    }
    let rc = match rc {
        Some(rc) => rc,
        None => return Err(Unknown::new("nonlinear")),
    };
    if rc.is_zero() {
        return Err(Unknown::new("division_by_zero"));
    }
    let inv = Frac::new(1, 1).div(rc);
    let scaled = lin_scale(ll, inv);
    let integral = scaled.c.d == 1 && scaled.t.values().all(|v| v.d == 1);
    if !integral {
        return Err(Unknown::new("division"));
    }
    Ok(scaled)
}

fn rem_lin(ll: &Lin, rr: &Lin) -> UR<Lin> {
    let lc = lin_const(ll);
    let rc = lin_const(rr);
    if let Some(rc) = rc {
        // x % 1 == 0 and x % -1 == 0, including MIN % -1 == Ok(0).
        if rc.d == 1 && (rc.n == 1 || rc.n == -1) {
            return Ok(lin_num_i128(0));
        }
    }
    if let (Some(lc), Some(rc)) = (lc, rc) {
        if rc.is_zero() {
            return Err(Unknown::new("division_by_zero"));
        }
        let a = lc.n / lc.d;
        let b = rc.n / rc.d;
        let rem = if b == 0 {
            0
        } else if b == -1 {
            0
        } else {
            a % b
        };
        return Ok(lin_num_i128(rem));
    }
    Err(Unknown::new("rem"))
}

fn collect_modified(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    for s in stmts {
        match s {
            Stmt::Assign { name, .. } => {
                out.insert(name.clone());
            }
            Stmt::Let { name, mutable, .. } => {
                if *mutable {
                    out.insert(name.clone());
                }
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                collect_modified(then_body, out);
                if let Some(els) = else_body {
                    collect_modified(els, out);
                }
            }
            Stmt::For { body, .. } => collect_modified(body, out),
            Stmt::While { body, .. } => collect_modified(body, out),
            _ => {}
        }
    }
}

fn eval_bool(e: &Expr, env: &BTreeMap<String, SV>, ctx: &mut SymCtx, mode: &mut EvalMode) -> UR<F> {
    let sv = eval_sym(e, env, ctx, mode)?;
    match sv {
        SV::Bool(f) => Ok(f),
        _ => Err(Unknown::new("non_bool_condition")),
    }
}

fn eval_spec_bool(e: &Expr, env: &BTreeMap<String, SV>, ctx: &mut SymCtx) -> UR<F> {
    let mut mode = EvalMode::spec();
    eval_bool(e, env, ctx, &mut mode)
}

fn is_unimplemented_builtin_call(pkg: &Package, parts: &[String]) -> bool {
    if crate::runtime::is_unsupported_wave1_module_call(pkg, parts) {
        return true;
    }
    if parts.len() < 2 {
        return false;
    }
    let first = parts[0].as_str();
    let last = parts[parts.len() - 1].as_str();
    if matches!(
        first,
        "utf8"
            | "ascii"
            | "utf16"
            | "utf32"
            | "bytes"
            | "json"
            | "decimal"
            | "ord"
            | "eq"
            | "expect"
            | "display"
    ) {
        return true;
    }
    matches!(
        last,
        "any"
            | "all"
            | "sort"
            | "sort_by"
            | "enumerate"
            | "zip"
            | "join"
            | "lower"
            | "upper"
            | "trim"
            | "trim_indent"
            | "split"
            | "starts_with"
            | "ends_with"
            | "replace"
            | "slice"
            | "chars"
            | "parse_int"
            | "parse_decimal"
            | "to_ascii"
            | "to_utf8"
            | "to_utf16"
            | "to_utf32"
            | "to_bytes"
            | "to_bytes_le"
            | "to_bytes_be"
            | "union"
            | "intersect"
            | "difference"
            | "from"
    )
}

fn resolve_enum_path_value(ctx: &SymCtx, parts: &[String]) -> Option<SV> {
    if parts.len() < 2 {
        return None;
    }
    let variant = parts.last()?.clone();
    let type_name = parts[..parts.len() - 1].join(".");
    if type_name == "Option" || type_name == "Result" {
        if type_name == "Option" {
            return match variant.as_str() {
                "None" => Some(sv_none()),
                "Some" => Some(SV::Enum {
                    ty: "Option".to_string(),
                    variant,
                    payload: Vec::new(),
                }),
                _ => None,
            };
        }
        return Some(SV::Enum {
            ty: "Result".to_string(),
            variant,
            payload: Vec::new(),
        });
    }
    let (owner, decl) = ctx.pkg.find_enum_owner(&type_name)?;
    if !decl.variants.iter().any(|(v, _)| *v == variant) {
        return None;
    }
    Some(SV::Enum {
        ty: owner.canonical_name(&decl.name),
        variant,
        payload: Vec::new(),
    })
}

fn resolve_user_enum_variant<'a>(
    pkg: &'a Package,
    parts: &[String],
) -> Option<(&'a Package, &'a EnumDecl, String)> {
    if parts.len() < 2 {
        return None;
    }
    let variant = parts.last()?.clone();
    let type_name = parts[..parts.len() - 1].join(".");
    let (owner, decl) = pkg.find_enum_owner(&type_name)?;
    if !decl.variants.iter().any(|(v, _)| *v == variant) {
        return None;
    }
    Some((owner, decl, variant))
}

fn eval_sv_eq(a: &SV, b: &SV) -> UR<F> {
    match (a, b) {
        (SV::Num { lin: la, .. }, SV::Num { lin: lb, .. }) => mk_cmp("==", la, lb),
        (SV::Bool(fa), SV::Bool(fb)) => Ok(sv_iff(fa, fb)),
        (
            SV::Enum {
                ty: ta,
                variant: va,
                payload: pa,
            },
            SV::Enum {
                ty: tb,
                variant: vb,
                payload: pb,
            },
        ) => {
            if ta != tb || va != vb || pa.len() != pb.len() {
                return Ok(f_const(false));
            }
            let mut parts = Vec::new();
            for (x, y) in pa.iter().zip(pb.iter()) {
                parts.push(eval_sv_eq(x, y)?);
            }
            Ok(f_and(parts))
        }
        (SV::Option { some: sa, val: va }, SV::Option { some: sb, val: vb }) => {
            let sa_false = matches!(sa, F::Const(false));
            let sb_false = matches!(sb, F::Const(false));
            if sa_false {
                return Ok(f_not(sb.clone()));
            }
            if sb_false {
                return Ok(f_not(sa.clone()));
            }
            let both_none = f_and(vec![f_not(sa.clone()), f_not(sb.clone())]);
            let both_some = f_and(vec![sa.clone(), sb.clone(), eval_sv_eq(va, vb)?]);
            Ok(f_or(vec![both_none, both_some]))
        }
        (SV::Unit, SV::Unit) => Ok(f_const(true)),
        _ => Err(Unknown::new("comparison_on_non_num")),
    }
}

fn eval_method_sym(
    base: SV,
    method: &str,
    args: &[CallArg],
    env: &BTreeMap<String, SV>,
    ctx: &mut SymCtx,
    mode: &mut EvalMode,
) -> UR<SV> {
    if crate::runtime::is_unsupported_wave1_method(method) {
        return Err(Unknown::new("unsupported-construct"));
    }
    for a in args {
        eval_sym(&a.e, env, ctx, mode)?;
    }
    match method {
        "is_some" => match base {
            SV::Option { some, .. } => Ok(sv_bool(some)),
            SV::Enum { ty, variant, .. } if ty == "Option" => {
                Ok(sv_bool(f_const(variant == "Some")))
            }
            _ => Err(Unknown::new("unsupported-construct")),
        },
        "is_none" => match base {
            SV::Option { some, .. } => Ok(sv_bool(f_not(some))),
            SV::Enum { ty, variant, .. } if ty == "Option" => {
                Ok(sv_bool(f_const(variant == "None")))
            }
            _ => Err(Unknown::new("unsupported-construct")),
        },
        "len" => Err(Unknown::new("solver-incomplete")),
        _ => Err(Unknown::new("unsupported-construct")),
    }
}

fn eval_sym(e: &Expr, env: &BTreeMap<String, SV>, ctx: &mut SymCtx, mode: &mut EvalMode) -> UR<SV> {
    let line = e.line;
    match &e.kind {
        ExprKind::Num(v) => match v.to_i128() {
            // i128::MIN's negation (2^127) is outside the solver's i128
            // rational constants; degrade that boundary case to unknown
            // instead of overflowing.
            Some(i128::MIN) => Err(Unknown::new("literal_out_of_range")),
            Some(n) => Ok(sv_num(lin_num_i128(n))),
            None => Err(Unknown::new("literal_out_of_range")),
        },
        ExprKind::Decimal { .. } | ExprKind::Bytes(_) => Err(Unknown::new("unsupported-construct")),
        ExprKind::Bool(v) => Ok(sv_bool(f_const(*v))),
        ExprKind::Str(_) => Err(Unknown::new("unsupported: string")),
        ExprKind::Path(parts) => {
            if parts.len() == 1 {
                if let Some(v) = env.get(&parts[0]) {
                    return Ok(v.clone());
                }
                if parts[0] == "None" {
                    return Ok(sv_none());
                }
                if let Some(v) = eval_binding_sym(&parts[0], ctx, mode)? {
                    return Ok(v);
                }
                if let Some(v) = resolve_enum_path_value(ctx, parts) {
                    return Ok(v);
                }
                return Err(Unknown::owned(format!("unbound:{}", parts[0])));
            }
            if let Some(first) = env.get(&parts[0]) {
                return project_sv_fields(first.clone(), &parts[1..]);
            }
            // Resolve the longest package-binding prefix, then project fields.
            for cut in (1..=parts.len()).rev() {
                let prefix = parts[..cut].join(".");
                if let Some(v) = eval_binding_sym(&prefix, ctx, mode)? {
                    return project_sv_fields(v, &parts[cut..]);
                }
            }
            if let Some((owner, decl, variant)) = resolve_user_enum_variant(ctx.pkg, parts) {
                let decl = decl.clone();
                let self_val = SV::Enum {
                    ty: owner.canonical_name(&decl.name),
                    variant: variant.clone(),
                    payload: Vec::new(),
                };
                emit_enum_constructor_constraints(
                    ctx,
                    mode,
                    e.line,
                    owner,
                    &decl,
                    &variant,
                    &[],
                    &self_val,
                )?;
                return Ok(self_val);
            }
            if let Some(v) = resolve_enum_path_value(ctx, parts) {
                return Ok(v);
            }
            Err(Unknown::owned(format!("unbound:{}", parts[0])))
        }
        ExprKind::Un { op, e: inner } => {
            let v = eval_sym(inner, env, ctx, mode)?;
            if op == "-" {
                match v {
                    SV::Num { lin, ty } => {
                        let res = lin_neg(&lin);
                        if mode.checked {
                            if let Some(t) = ty {
                                emit_range_safety(ctx, mode, line, t, &res)?;
                            }
                        }
                        Ok(sv_num_typed(res, ty))
                    }
                    _ => Err(Unknown::new("unary_-_on_non_num")),
                }
            } else if op == "!" {
                match v {
                    SV::Bool(f) => Ok(sv_bool(f_not(f))),
                    _ => Err(Unknown::new("bang_on_non_bool")),
                }
            } else {
                Err(Unknown::owned(format!("unary:{}", op)))
            }
        }
        ExprKind::Bin { op, l, r } => {
            if op == "&&" || op == "||" {
                let lv = eval_sym(l, env, ctx, mode)?;
                let lf = match lv {
                    SV::Bool(lf) => lf,
                    _ => return Err(Unknown::new("logic_on_non_bool")),
                };
                let base_len = mode.conds.len();
                mode.conds.push(if op == "&&" {
                    lf.clone()
                } else {
                    f_not(lf.clone())
                });
                let mut rmode = mode.clone();
                let rv = eval_sym(r, env, ctx, &mut rmode)?;
                let rf = match rv {
                    SV::Bool(rf) => rf,
                    _ => return Err(Unknown::new("logic_on_non_bool")),
                };
                let extra: Vec<F> = rmode.conds[base_len + 1..].to_vec();
                mode.conds.truncate(base_len);
                for c in extra {
                    let guard = if op == "&&" {
                        f_not(lf.clone())
                    } else {
                        lf.clone()
                    };
                    mode.conds.push(f_or(vec![guard, c]));
                }
                return Ok(sv_bool(if op == "&&" {
                    f_and(vec![lf, rf])
                } else {
                    f_or(vec![lf, rf])
                }));
            }
            let lv = eval_sym(l, env, ctx, mode)?;
            let rv = eval_sym(r, env, ctx, mode)?;
            if matches!(op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=") {
                if matches!(op.as_str(), "==" | "!=") {
                    let eq = eval_sv_eq(&lv, &rv)?;
                    return Ok(sv_bool(if op == "!=" { f_not(eq) } else { eq }));
                }
                return match (lv, rv) {
                    (SV::Num { lin: ll, .. }, SV::Num { lin: rr, .. }) => {
                        Ok(sv_bool(mk_cmp(op, &ll, &rr)?))
                    }
                    _ => Err(Unknown::new("comparison_on_non_num")),
                };
            }
            let (ll, lty, rr, rty) = match (lv, rv) {
                (SV::Num { lin: ll, ty: lty }, SV::Num { lin: rr, ty: rty }) => (ll, lty, rr, rty),
                _ => return Err(Unknown::new("arith_on_non_num")),
            };
            let ty = merge_int_type(lty, rty, mode.checked)?;
            match op.as_str() {
                "+" | "-" => {
                    let res = if op == "+" {
                        lin_add(&ll, &rr)
                    } else {
                        lin_sub(&ll, &rr)
                    };
                    if mode.checked {
                        if let Some(t) = ty {
                            emit_range_safety(ctx, mode, line, t, &res)?;
                        }
                    }
                    Ok(sv_num_typed(res, ty))
                }
                "*" => {
                    let lc = lin_const(&ll);
                    let rc = lin_const(&rr);
                    let res = if let Some(c) = lc {
                        lin_scale(&rr, c)
                    } else if let Some(c) = rc {
                        lin_scale(&ll, c)
                    } else {
                        return Err(Unknown::new("nonlinear"));
                    };
                    if mode.checked {
                        if let Some(t) = ty {
                            emit_range_safety(ctx, mode, line, t, &res)?;
                        }
                    }
                    Ok(sv_num_typed(res, ty))
                }
                "/" => {
                    let res_lin = div_lin(&ll, &rr);
                    if mode.checked {
                        if let Some(t) = ty {
                            emit_div_safety(ctx, mode, line, t, &ll, &rr, res_lin.as_ref().ok())?;
                        }
                    }
                    let res = res_lin?;
                    Ok(sv_num_typed(res, ty))
                }
                "%" => {
                    let res_lin = rem_lin(&ll, &rr);
                    if mode.checked {
                        if let Some(t) = ty {
                            emit_rem_safety(ctx, mode, line, t, &rr, res_lin.as_ref().ok())?;
                        }
                    }
                    let res = res_lin?;
                    Ok(sv_num_typed(res, ty))
                }
                _ => Err(Unknown::owned(format!("binop:{}", op))),
            }
        }
        ExprKind::Call { callee, args } => {
            if let ExprKind::Field { base, name } = &callee.kind {
                if crate::runtime::is_unsupported_wave1_method(name) {
                    return Err(Unknown::new("unsupported-construct"));
                }
                let base_val = eval_sym(base, env, ctx, mode)?;
                return eval_method_sym(base_val, name, args, env, ctx, mode);
            }
            let parts = match &callee.kind {
                ExprKind::Path(p) => p,
                _ => return Err(Unknown::new("unsupported_spec_expr")),
            };
            let name = parts.join(".");
            if parts.len() >= 2
                && (env.contains_key(&parts[0]) || ctx.pkg.find_binding_owner(&parts[0]).is_some())
            {
                let method = parts.last().unwrap().as_str();
                if crate::runtime::is_unsupported_wave1_method(method) {
                    return Err(Unknown::new("unsupported-construct"));
                }
                let base_expr = Expr {
                    kind: ExprKind::Path(parts[..parts.len() - 1].to_vec()),
                    line: e.line,
                };
                let base_val = eval_sym(&base_expr, env, ctx, mode)?;
                return eval_method_sym(base_val, method, args, env, ctx, mode);
            }
            if parts.len() == 1 && matches!(name.as_str(), "Some" | "Ok" | "Err") {
                if args.len() != 1 {
                    return Err(Unknown::new("arity"));
                }
                let v = eval_sym(&args[0].e, env, ctx, mode)?;
                if name == "Some" {
                    return Ok(sv_some(v));
                }
                return Ok(SV::Enum {
                    ty: "Result".to_string(),
                    variant: name,
                    payload: vec![v],
                });
            }
            if parts.len() >= 2 {
                let variant = parts.last().unwrap().clone();
                let type_name = parts[..parts.len() - 1].join(".");
                if type_name == "Option" {
                    if args.len() != 1 {
                        return Err(Unknown::new("arity"));
                    }
                    let v = eval_sym(&args[0].e, env, ctx, mode)?;
                    return Ok(match variant.as_str() {
                        "Some" => sv_some(v),
                        "None" => sv_none(),
                        _ => return Err(Unknown::new("unsupported-construct")),
                    });
                }
                if type_name == "Result" {
                    let mut payload = Vec::new();
                    for a in args {
                        payload.push(eval_sym(&a.e, env, ctx, mode)?);
                    }
                    return Ok(SV::Enum {
                        ty: "Result".to_string(),
                        variant,
                        payload,
                    });
                }
                if let Some((owner, ed)) = ctx.pkg.find_enum_owner(&type_name) {
                    let ed = ed.clone();
                    if !ed.variants.iter().any(|(v, _)| *v == variant) {
                        return Err(Unknown::owned(format!("unknown_variant:{}", variant)));
                    }
                    let mut payload = Vec::with_capacity(args.len());
                    for a in args {
                        payload.push(eval_sym(&a.e, env, ctx, mode)?);
                    }
                    let self_val = SV::Enum {
                        ty: owner.canonical_name(&ed.name),
                        variant: variant.clone(),
                        payload: payload.clone(),
                    };
                    emit_enum_constructor_constraints(
                        ctx, mode, e.line, owner, &ed, &variant, &payload, &self_val,
                    )?;
                    return Ok(self_val);
                }
            }
            if let Some(ctor) = resolve_check_ctor(ctx.pkg, &name) {
                let mut eval_args = Vec::with_capacity(args.len());
                for a in args {
                    eval_args.push(eval_sym(&a.e, env, ctx, mode)?);
                }
                return match ctor {
                    CheckCtor::Refine(owner, decl) => {
                        if eval_args.len() != 1 {
                            return Err(Unknown::new("arity"));
                        }
                        let arg = eval_args[0].clone();
                        let pred = eval_refine_predicate(owner, decl, arg.clone(), ctx)?;
                        Ok(SV::Option {
                            some: pred,
                            val: Box::new(arg),
                        })
                    }
                    CheckCtor::Struct(owner, decl) => {
                        let mut fields = BTreeMap::new();
                        if args.iter().all(|a| a.name.is_none()) {
                            if eval_args.len() != decl.fields.len() {
                                return Err(Unknown::new("arity"));
                            }
                            for ((fname, _), v) in decl.fields.iter().zip(eval_args) {
                                fields.insert(fname.clone(), v);
                            }
                        } else {
                            for (a, v) in args.iter().zip(eval_args) {
                                match &a.name {
                                    Some(fname) => {
                                        fields.insert(fname.clone(), v);
                                    }
                                    None => return Err(Unknown::new("arity")),
                                }
                            }
                        }
                        let sv = SV::Struct {
                            fields: fields.clone(),
                        };
                        let pred = eval_struct_invariant(owner, decl, &fields, sv.clone(), ctx)?;
                        Ok(SV::Option {
                            some: pred,
                            val: Box::new(sv),
                        })
                    }
                    CheckCtor::Enum(owner, decl) => {
                        if eval_args.len() != 1 {
                            return Err(Unknown::new("arity"));
                        }
                        let arg = eval_args[0].clone();
                        let pred = eval_enum_invariant(owner, decl, arg.clone(), ctx)?;
                        Ok(SV::Option {
                            some: pred,
                            val: Box::new(arg),
                        })
                    }
                };
            }
            if let Some((owner, sd)) = ctx.pkg.find_struct_owner(&name) {
                let sd = sd.clone();
                let mut fields = BTreeMap::new();
                let has_named = args.iter().any(|a| a.name.is_some());
                if has_named {
                    for a in args {
                        match &a.name {
                            Some(fname) => {
                                fields.insert(fname.clone(), eval_sym(&a.e, env, ctx, mode)?);
                            }
                            None => {
                                return Err(Unknown::new("positional_struct"));
                            }
                        }
                    }
                } else {
                    if args.len() != sd.fields.len() {
                        return Err(Unknown::new("arity"));
                    }
                    for ((fname, _), a) in sd.fields.iter().zip(args.iter()) {
                        fields.insert(fname.clone(), eval_sym(&a.e, env, ctx, mode)?);
                    }
                }
                let self_val = SV::Struct {
                    fields: fields.clone(),
                };
                emit_struct_constructor_constraints(
                    ctx, mode, e.line, owner, &sd, &fields, &self_val,
                )?;
                return Ok(self_val);
            }
            let (owner, fn_decl) = match ctx.pkg.find_fn_owner(&name) {
                Some((owner, f)) => (owner, f.clone()),
                None => {
                    if is_unimplemented_builtin_call(ctx.pkg, parts) {
                        return Err(Unknown::new("unsupported-construct"));
                    }
                    return Err(Unknown::owned(format!("unknown_fn:{}", name)));
                }
            };
            if fn_decl.generic {
                return Err(Unknown::new(crate::obligation::reason::GENERIC));
            }
            let mut eval_args = Vec::with_capacity(args.len());
            for a in args {
                eval_args.push(eval_sym(&a.e, env, ctx, mode)?);
            }
            for (arg, (_, pty)) in eval_args.iter().zip(fn_decl.params.iter()) {
                emit_type_construction(ctx, mode, e.line, pty, arg, false)?;
            }
            let result = inline_call(owner, &fn_decl, eval_args, ctx, mode, e.line)?;
            if let Some(ret_ty) = &fn_decl.ret {
                emit_type_construction(ctx, mode, e.line, ret_ty, &result, false)?;
            }
            Ok(result)
        }
        ExprKind::Unsupported { .. }
        | ExprKind::Index { .. }
        | ExprKind::Try(_)
        | ExprKind::Match { .. } => Err(Unknown::new("unsupported-construct")),
        ExprKind::Field { base, name } => {
            let b = eval_sym(base, env, ctx, mode)?;
            match b {
                SV::Struct { fields } => fields
                    .get(name)
                    .cloned()
                    .ok_or_else(|| Unknown::owned(format!("unknown_field:{}", name))),
                _ => Err(Unknown::new("non_struct_field")),
            }
        }
        ExprKind::Map(_)
        | ExprKind::Dict(_)
        | ExprKind::List(_)
        | ExprKind::Record(_)
        | ExprKind::Lambda { .. }
        | ExprKind::If { .. } => Err(Unknown::new("unsupported_spec_expr")),
    }
}

fn project_sv_fields(mut cur: SV, parts: &[String]) -> UR<SV> {
    for part in parts {
        cur = match cur {
            SV::Struct { fields, .. } => match fields.get(part) {
                Some(v) => v.clone(),
                None => return Err(Unknown::owned(format!("unknown_field:{}", part))),
            },
            _ => return Err(Unknown::new("non_struct_field")),
        };
    }
    Ok(cur)
}

fn eval_binding_sym(name: &str, ctx: &mut SymCtx, mode: &mut EvalMode) -> UR<Option<SV>> {
    let Some((owner, decl)) = ctx.pkg.find_binding_owner(name) else {
        return Ok(None);
    };
    let decl = decl.clone();
    let key = format!("{}::{}", owner.key, decl.name);
    if ctx.binding_stack.iter().any(|k| k == &key) {
        return Err(Unknown::new("unsupported-construct"));
    }
    let Some(value) = decl.value.as_ref() else {
        return Err(Unknown::new("unsupported-construct"));
    };
    ctx.binding_stack.push(key);
    let previous_pkg = ctx.pkg;
    ctx.pkg = owner;
    let result = (|| -> UR<SV> {
        let empty = BTreeMap::new();
        let mut v = eval_sym(value, &empty, ctx, mode)?;
        if let Some(ty) = &decl.ty {
            v = apply_sv_type(v, ty, ctx.pkg);
        }
        Ok(v)
    })();
    ctx.pkg = previous_pkg;
    ctx.binding_stack.pop();
    result.map(Some)
}

fn inline_call<'a>(
    owner: &'a Package,
    fn_decl: &FnDecl,
    args: Vec<SV>,
    ctx: &mut SymCtx<'a>,
    mode: &mut EvalMode,
    _call_line: usize,
) -> UR<SV> {
    if fn_decl.generic {
        return Err(Unknown::new(crate::obligation::reason::GENERIC));
    }
    let stack_id = format!("{}::{}", owner.key, fn_decl.name);
    if ctx.stack.iter().any(|s| s == &stack_id) {
        return Err(Unknown::new("recursion"));
    }
    if ctx.inlining <= 0 {
        return Err(Unknown::new("inlining"));
    }
    ctx.inlining -= 1;
    let previous_pkg = ctx.pkg;
    ctx.pkg = owner;
    let result = (|| -> UR<SV> {
        if fn_decl.params.len() != args.len() {
            return Err(Unknown::new("arity"));
        }
        let mut fenv = BTreeMap::new();
        let mut ftypes = BTreeMap::new();
        for (i, (pname, pty)) in fn_decl.params.iter().enumerate() {
            let mut arg = args[i].clone();
            if mode.checked {
                if let Some(ft) = fixed_int_type(pty, ctx.pkg) {
                    if let SV::Num { lin, .. } = &arg {
                        emit_range_safety(ctx, mode, fn_decl.line, ft, lin)?;
                        arg = sv_num_typed(lin.clone(), Some(ft));
                    }
                }
            }
            fenv.insert(pname.clone(), arg);
            ftypes.insert(pname.clone(), pty.clone());
        }
        let mut pre = mode.conds.clone();
        let mut callee_assumes = Vec::new();
        for c in &fn_decl.clauses {
            match c.kind {
                ClauseKind::Requires => {
                    pre.push(eval_spec_bool(&c.e, &fenv, ctx)?);
                }
                ClauseKind::Assume => {
                    let guard = eval_spec_bool(&c.e, &fenv, ctx)?;
                    pre.push(guard.clone());
                    callee_assumes.push(guard);
                }
                ClauseKind::Ensures => {}
            }
        }
        mode.conds.extend(callee_assumes);
        let old_ret = ctx.ret_fixed;
        let old_ret_ty = ctx.ret_type.clone();
        ctx.ret_fixed = fn_decl
            .ret
            .as_ref()
            .and_then(|t| fixed_int_type(t, ctx.pkg));
        ctx.ret_type = fn_decl.ret.clone();
        ctx.stack.push(stack_id);
        let outs_res = exec_block(&fn_decl.body, pre, fenv, ftypes, ctx, mode.checked);
        ctx.stack.pop();
        ctx.ret_fixed = old_ret;
        ctx.ret_type = old_ret_ty;
        let outs = outs_res?;
        if outs.len() != 1 {
            return Err(Unknown::new("inlining"));
        }
        let outcome = &outs[0];
        let mut sv = match (&outcome.ret, &outcome.last) {
            (Some(v), _) => v.clone(),
            (None, Some(v)) => v.clone(),
            _ => return Err(Unknown::new("inlining")),
        };
        if let SV::Num { lin, .. } = sv {
            let ret_ty = fn_decl
                .ret
                .as_ref()
                .and_then(|t| fixed_int_type(t, ctx.pkg));
            if let Some(ft) = ret_ty {
                // Explicit `return` already emitted its range VC in
                // `Stmt::Return`; fallthrough values need it here.
                if mode.checked && !outcome.done {
                    emit_range_safety(ctx, mode, fn_decl.line, ft, &lin)?;
                }
            }
            sv = sv_num_typed(lin, ret_ty);
        }
        Ok(sv)
    })();
    ctx.pkg = previous_pkg;
    ctx.inlining += 1;
    result
}

fn finish_outcomes(outs: &[Outcome]) -> Vec<(Vec<F>, SV, bool)> {
    let mut res = Vec::new();
    for o in outs {
        if o.done {
            if let Some(v) = &o.ret {
                res.push((o.conds.clone(), v.clone(), true));
            }
        } else if let Some(v) = &o.last {
            res.push((o.conds.clone(), v.clone(), false));
        }
    }
    res
}

fn enum_variant_known(ctx: &SymCtx, ty: &str, name: &str) -> bool {
    if ty == "Option" {
        return name == "Some" || name == "None";
    }
    if ty == "Result" {
        return name == "Ok" || name == "Err";
    }
    if let Some(decl) = ctx.pkg.find_enum(ty) {
        return decl.variants.iter().any(|(v, _)| v == name);
    }
    false
}

fn match_pattern_sym(
    pattern: &Pattern,
    value: &SV,
    env: &mut BTreeMap<String, SV>,
    ctx: &SymCtx,
) -> UR<F> {
    match pattern {
        Pattern::Wildcard => Ok(f_const(true)),
        Pattern::Literal(_) => Err(Unknown::new("unsupported-construct")),
        Pattern::NoneLit => match value {
            SV::Option { some, .. } => Ok(f_not(some.clone())),
            SV::Enum { ty, variant, .. } if ty == "Option" => Ok(f_const(variant == "None")),
            _ => Err(Unknown::new("unsupported-construct")),
        },
        Pattern::Or(_) => Err(Unknown::new("unsupported-construct")),
        Pattern::Struct { fields, .. } => match value {
            SV::Struct { fields: actual } => {
                let mut parts = Vec::new();
                for (fname, fpat) in fields {
                    let fval = actual
                        .get(fname)
                        .ok_or_else(|| Unknown::new("unsupported-construct"))?;
                    parts.push(match_pattern_sym(fpat, fval, env, ctx)?);
                }
                Ok(f_and(parts))
            }
            _ => Err(Unknown::new("unsupported-construct")),
        },
        Pattern::Variant { path, args } => {
            if path.is_empty() {
                return Err(Unknown::new("unsupported-construct"));
            }
            let name = path.last().unwrap().as_str();
            match value {
                SV::Option { some, val } => {
                    if name == "Some" {
                        let mut conds = vec![some.clone()];
                        if args.len() > 1 {
                            return Err(Unknown::new("unsupported-construct"));
                        }
                        if let Some(inner) = args.first() {
                            conds.push(match_pattern_sym(inner, val, env, ctx)?);
                        }
                        Ok(f_and(conds))
                    } else if name == "None" {
                        if !args.is_empty() {
                            return Err(Unknown::new("unsupported-construct"));
                        }
                        Ok(f_not(some.clone()))
                    } else if path.len() == 1 && args.is_empty() {
                        env.insert(name.to_string(), value.clone());
                        Ok(f_const(true))
                    } else {
                        Ok(f_const(false))
                    }
                }
                SV::Enum {
                    ty,
                    variant,
                    payload,
                } => {
                    let known = enum_variant_known(ctx, ty, name);
                    if path.len() == 1 && args.is_empty() && !known {
                        env.insert(name.to_string(), value.clone());
                        return Ok(f_const(true));
                    }
                    if ty == "Option" {
                        return Ok(f_const(variant == name));
                    }
                    if variant != name || payload.len() != args.len() {
                        return Ok(f_const(false));
                    }
                    let mut conds = Vec::new();
                    for (p, v) in args.iter().zip(payload.iter()) {
                        conds.push(match_pattern_sym(p, v, env, ctx)?);
                    }
                    Ok(f_and(conds))
                }
                _ => {
                    if path.len() == 1 && args.is_empty() {
                        env.insert(name.to_string(), value.clone());
                        Ok(f_const(true))
                    } else {
                        Err(Unknown::new("unsupported-construct"))
                    }
                }
            }
        }
    }
}

fn eval_match_outcomes(
    scrutinee: &Expr,
    arms: &[MatchArm],
    base: Outcome,
    ctx: &mut SymCtx,
    checked: bool,
) -> UR<Vec<Outcome>> {
    let mut smode = EvalMode::with_checked(checked, base.conds.clone());
    let scrut = eval_sym(scrutinee, &base.env, ctx, &mut smode)?;
    let base_conds = smode.conds;
    match scrut {
        SV::Option { .. } | SV::Enum { .. } | SV::Struct { .. } => {}
        _ => return Err(Unknown::new("unsupported-construct")),
    }
    let mut prior: Vec<F> = Vec::new();
    let mut out: Vec<Outcome> = Vec::new();
    for arm in arms {
        let mut b_env = base.env.clone();
        let b_types = base.types.clone();
        let mut arm_conds = base_conds.clone();
        for p in &prior {
            arm_conds.push(f_not(p.clone()));
        }
        let pat_cond = match_pattern_sym(&arm.pattern, &scrut, &mut b_env, ctx)?;
        arm_conds.push(pat_cond.clone());
        let mut taken_cond = pat_cond;
        if let Some(guard) = &arm.guard {
            let mut gmode = EvalMode::with_checked(checked, arm_conds.clone());
            let gf = eval_bool(guard, &b_env, ctx, &mut gmode)?;
            arm_conds = gmode.conds;
            arm_conds.push(gf.clone());
            taken_cond = f_and(vec![taken_cond, gf]);
        }
        match &arm.body {
            MatchBody::Expr(e) => {
                let mut emode = EvalMode::with_checked(checked, arm_conds);
                let v = eval_sym(e, &b_env, ctx, &mut emode)?;
                out.push(Outcome {
                    conds: emode.conds,
                    env: b_env,
                    types: b_types,
                    last: Some(v),
                    done: false,
                    ret: None,
                });
            }
            MatchBody::Block(stmts) => {
                let mut branches = exec_block(stmts, arm_conds, b_env, b_types, ctx, checked)?;
                out.append(&mut branches);
            }
        }
        prior.push(taken_cond);
    }
    Ok(out)
}

fn finish_let_value(
    o: Outcome,
    name: &str,
    ty: &Option<TypeExpr>,
    line: usize,
    mut v: SV,
    ctx: &mut SymCtx,
    checked: bool,
) -> UR<Outcome> {
    let mut mode = EvalMode::with_checked(checked, o.conds.clone());
    if let Some(t) = ty {
        if let SV::Num { lin, .. } = &v {
            if let Some(ft) = fixed_int_type(t, ctx.pkg) {
                if checked {
                    emit_range_safety(ctx, &mut mode, line, ft, lin)?;
                }
            }
        }
        v = apply_sv_type(v, t, ctx.pkg);
        emit_type_construction(ctx, &mut mode, line, t, &v, false)?;
    }
    let mut o = o;
    o.conds = mode.conds;
    if let Some(t) = ty {
        o.types.insert(name.to_string(), t.clone());
    }
    o.env.insert(name.to_string(), v.clone());
    o.last = Some(v);
    Ok(o)
}

fn finish_assign_value(
    o: Outcome,
    name: &str,
    line: usize,
    mut v: SV,
    ctx: &mut SymCtx,
    checked: bool,
) -> UR<Outcome> {
    let mut mode = EvalMode::with_checked(checked, o.conds.clone());
    let declared_ty = o.types.get(name).cloned();
    if checked {
        if let Some(SV::Num { ty: Some(ft), .. }) = o.env.get(name) {
            if let SV::Num { lin, .. } = &v {
                let ft = *ft;
                emit_range_safety(ctx, &mut mode, line, ft, lin)?;
                v = sv_num_typed(lin.clone(), Some(ft));
            }
        }
    }
    if let Some(t) = &declared_ty {
        v = apply_sv_type(v, t, ctx.pkg);
        emit_type_construction(ctx, &mut mode, line, t, &v, false)?;
    }
    let mut o = o;
    o.conds = mode.conds;
    o.env.insert(name.to_string(), v.clone());
    o.last = Some(v);
    Ok(o)
}

fn finish_return_value(
    o: Outcome,
    line: usize,
    mut v: SV,
    ctx: &mut SymCtx,
    checked: bool,
) -> UR<Outcome> {
    let mut mode = EvalMode::with_checked(checked, o.conds.clone());
    if checked {
        if let Some(ft) = ctx.ret_fixed {
            if let SV::Num { lin, .. } = &v {
                emit_range_safety(ctx, &mut mode, line, ft, lin)?;
                v = sv_num_typed(lin.clone(), Some(ft));
            }
        }
    }
    if let Some(ret_ty) = ctx.ret_type.clone() {
        emit_type_construction(ctx, &mut mode, line, &ret_ty, &v, true)?;
    }
    let mut o = o;
    o.conds = mode.conds;
    o.done = true;
    o.ret = Some(v.clone());
    o.last = Some(v);
    Ok(o)
}

fn exec_block(
    stmts: &[Stmt],
    conds: Vec<F>,
    env: BTreeMap<String, SV>,
    types: BTreeMap<String, TypeExpr>,
    ctx: &mut SymCtx,
    checked: bool,
) -> UR<Vec<Outcome>> {
    let mut outs = vec![Outcome {
        conds,
        env,
        types,
        last: None,
        done: false,
        ret: None,
    }];
    for s in stmts {
        let mut next: Vec<Outcome> = Vec::new();
        for o in outs {
            if o.done {
                next.push(o);
                continue;
            }
            next.extend(exec_stmt(s, o, ctx, checked)?);
        }
        outs = next;
    }
    Ok(outs)
}

fn exec_stmt(s: &Stmt, o: Outcome, ctx: &mut SymCtx, checked: bool) -> UR<Vec<Outcome>> {
    match s {
        Stmt::LetDestructure { .. } | Stmt::For { .. } | Stmt::Break | Stmt::Continue => {
            Err(Unknown::new("unsupported-construct"))
        }
        Stmt::Let { name, ty, e, .. } => {
            if let ExprKind::Match { scrutinee, arms } = &e.kind {
                let branches = eval_match_outcomes(scrutinee, arms, o, ctx, checked)?;
                let mut out = Vec::new();
                for b in branches {
                    if b.done {
                        out.push(b);
                        continue;
                    }
                    let v = b
                        .last
                        .clone()
                        .ok_or_else(|| Unknown::new("unsupported-construct"))?;
                    out.push(finish_let_value(b, name, ty, e.line, v, ctx, checked)?);
                }
                return Ok(out);
            }
            let mut mode = EvalMode::with_checked(checked, o.conds.clone());
            let v = eval_sym(e, &o.env, ctx, &mut mode)?;
            let mut o = o;
            o.conds = mode.conds;
            finish_let_value(o, name, ty, e.line, v, ctx, checked).map(|x| vec![x])
        }
        Stmt::Assign { name, e } => {
            if let ExprKind::Match { scrutinee, arms } = &e.kind {
                let branches = eval_match_outcomes(scrutinee, arms, o, ctx, checked)?;
                let mut out = Vec::new();
                for b in branches {
                    if b.done {
                        out.push(b);
                        continue;
                    }
                    let v = b
                        .last
                        .clone()
                        .ok_or_else(|| Unknown::new("unsupported-construct"))?;
                    out.push(finish_assign_value(b, name, e.line, v, ctx, checked)?);
                }
                return Ok(out);
            }
            let mut mode = EvalMode::with_checked(checked, o.conds.clone());
            let v = eval_sym(e, &o.env, ctx, &mut mode)?;
            let mut o = o;
            o.conds = mode.conds;
            finish_assign_value(o, name, e.line, v, ctx, checked).map(|x| vec![x])
        }
        Stmt::Expr(e) => {
            if let ExprKind::Match { scrutinee, arms } = &e.kind {
                return eval_match_outcomes(scrutinee, arms, o, ctx, checked);
            }
            let mut mode = EvalMode::with_checked(checked, o.conds.clone());
            let v = eval_sym(e, &o.env, ctx, &mut mode)?;
            let mut o = o;
            o.conds = mode.conds;
            o.last = Some(v);
            Ok(vec![o])
        }
        Stmt::Assume(e) => {
            let mut mode = EvalMode::spec();
            mode.conds = o.conds.clone();
            let f = eval_bool(e, &o.env, ctx, &mut mode)?;
            let mut o = o;
            o.conds = mode.conds;
            o.conds.push(f);
            Ok(vec![o])
        }
        Stmt::Return(e) => {
            if let Some(expr) = e {
                if let ExprKind::Match { scrutinee, arms } = &expr.kind {
                    let branches = eval_match_outcomes(scrutinee, arms, o, ctx, checked)?;
                    let mut out = Vec::new();
                    for b in branches {
                        if b.done {
                            out.push(b);
                            continue;
                        }
                        let v = b
                            .last
                            .clone()
                            .ok_or_else(|| Unknown::new("unsupported-construct"))?;
                        out.push(finish_return_value(b, expr.line, v, ctx, checked)?);
                    }
                    return Ok(out);
                }
            }
            let mut mode = EvalMode::with_checked(checked, o.conds.clone());
            let v = match e {
                Some(expr) => eval_sym(expr, &o.env, ctx, &mut mode)?,
                None => sv_num(lin_num_i128(0)),
            };
            let line = e.as_ref().map(|x| x.line).unwrap_or(0);
            let mut o = o;
            o.conds = mode.conds;
            finish_return_value(o, line, v, ctx, checked).map(|x| vec![x])
        }
        Stmt::If {
            cond,
            then_body,
            else_body,
        } => {
            let mut cmode = EvalMode::with_checked(checked, o.conds.clone());
            let cond_f = eval_bool(cond, &o.env, ctx, &mut cmode)?;
            let base_conds = cmode.conds;
            let mut then_conds = base_conds.clone();
            then_conds.push(cond_f.clone());
            let then_outs = exec_block(
                then_body,
                then_conds,
                o.env.clone(),
                o.types.clone(),
                ctx,
                checked,
            )?;
            let else_outs = match else_body {
                Some(els) => {
                    let mut else_conds = base_conds.clone();
                    else_conds.push(f_not(cond_f));
                    exec_block(
                        els,
                        else_conds,
                        o.env.clone(),
                        o.types.clone(),
                        ctx,
                        checked,
                    )?
                }
                None => {
                    let mut else_conds = base_conds.clone();
                    else_conds.push(f_not(cond_f));
                    vec![Outcome {
                        conds: else_conds,
                        env: o.env.clone(),
                        types: o.types.clone(),
                        last: None,
                        done: false,
                        ret: None,
                    }]
                }
            };
            let mut out = then_outs;
            out.extend(else_outs);
            Ok(out)
        }
        Stmt::While {
            cond,
            invariant,
            body,
            line,
            ..
        } => {
            let inv_expr = match invariant {
                Some(inv) => inv,
                None => return Err(Unknown::new("loop")),
            };
            let inv = eval_spec_bool(inv_expr, &o.env, ctx)?;
            let _cond_f = eval_spec_bool(cond, &o.env, ctx)?;
            ctx.loop_count += 1;
            let loop_ord = ctx.loop_count;
            let loop_line = *line;
            ctx.vcs.push(VC {
                kind: "loop_entry".to_string(),
                conds: o.conds.clone(),
                post: inv.clone(),
                id_suffix: Some(format!("#loop[{}].entry", loop_line)),
                unknown_reason: None,
            });
            let mut modified = BTreeSet::new();
            collect_modified(body, &mut modified);
            let mut env_h = o.env.clone();
            for name in &modified {
                if let Some(old) = env_h.get(name).cloned() {
                    let old_ty = match old {
                        SV::Num { ty, .. } => ty,
                        _ => None,
                    };
                    let v = sv_num_typed(
                        lin_var(&format!("__loop_{}_{}_{}", loop_line, loop_ord, name)),
                        old_ty,
                    );
                    env_h.insert(name.clone(), v);
                }
            }
            let inv_h = eval_spec_bool(inv_expr, &env_h, ctx)?;
            let cond_h = eval_spec_bool(cond, &env_h, ctx)?;
            let mut body_conds = o.conds.clone();
            body_conds.push(inv_h.clone());
            body_conds.push(cond_h.clone());
            let body_outs = exec_block(
                body,
                body_conds,
                env_h.clone(),
                o.types.clone(),
                ctx,
                checked,
            )?;
            let mut return_outs: Vec<Outcome> = Vec::new();
            for bo in body_outs {
                let inv_after = eval_spec_bool(inv_expr, &bo.env, ctx)?;
                ctx.vcs.push(VC {
                    kind: "loop_preserve".to_string(),
                    conds: bo.conds.clone(),
                    post: inv_after,
                    id_suffix: Some(format!("#loop[{}].preserve", loop_line)),
                    unknown_reason: None,
                });
                if bo.done {
                    return_outs.push(bo);
                }
            }
            let mut exit_conds = o.conds.clone();
            exit_conds.push(inv_h.clone());
            exit_conds.push(f_not(cond_h));
            let exit = Outcome {
                conds: exit_conds.clone(),
                env: env_h,
                types: o.types.clone(),
                last: None,
                done: false,
                ret: None,
            };
            ctx.vcs.push(VC {
                kind: "loop_exit".to_string(),
                conds: exit_conds,
                post: inv_h,
                id_suffix: Some(format!("#loop[{}].exit", loop_line)),
                unknown_reason: None,
            });
            let mut result = vec![exit];
            result.extend(return_outs);
            Ok(result)
        }
    }
}

// ---------- DNF / Fourier-Motzkin ----------

#[derive(Debug, Clone)]
struct Constraint {
    coeffs: BTreeMap<String, Frac>,
    rhs: Frac,
}

#[derive(Debug)]
enum SolveError {
    Unknown(String),
    TooComplex,
}

impl From<Unknown> for SolveError {
    fn from(u: Unknown) -> Self {
        SolveError::Unknown(u.reason)
    }
}

fn nnf(f: &F, neg: bool) -> Result<F, SolveError> {
    match f {
        F::Const(v) => Ok(f_const(if neg { !*v } else { *v })),
        F::Not(inner) => nnf(inner, !neg),
        F::And(xs) => {
            let ps: Result<Vec<F>, SolveError> = xs.iter().map(|x| nnf(x, neg)).collect();
            let ps = ps?;
            Ok(if neg { f_or(ps) } else { f_and(ps) })
        }
        F::Or(xs) => {
            let ps: Result<Vec<F>, SolveError> = xs.iter().map(|x| nnf(x, neg)).collect();
            let ps = ps?;
            Ok(if neg { f_and(ps) } else { f_or(ps) })
        }
        F::Cmp { op, l, r } => {
            let nop = if neg {
                match op.as_str() {
                    "==" => "!=",
                    "!=" => "==",
                    "<" => ">=",
                    "<=" => ">",
                    ">" => "<=",
                    ">=" => "<",
                    other => other,
                }
            } else {
                op.as_str()
            };
            Ok(mk_cmp(nop, l, r)?)
        }
    }
}

fn to_constraint(l: &Lin) -> Constraint {
    Constraint {
        coeffs: l.t.clone(),
        rhs: l.c.neg(),
    }
}

fn cmp_to_dnf(op: &str, l: &Lin, r: &Lin) -> UR<Vec<Vec<Constraint>>> {
    let d = lin_sub(l, r);
    Ok(match op {
        "<=" => vec![vec![to_constraint(&d)]],
        "<" => vec![vec![to_constraint(&lin_add(&d, &lin_num_i(1)))]],
        ">" => vec![vec![to_constraint(&lin_add(&lin_neg(&d), &lin_num_i(1)))]],
        ">=" => vec![vec![to_constraint(&lin_neg(&d))]],
        "==" => vec![vec![to_constraint(&d), to_constraint(&lin_neg(&d))]],
        "!=" => vec![
            vec![to_constraint(&lin_add(&d, &lin_num_i(1)))],
            vec![to_constraint(&lin_add(&lin_neg(&d), &lin_num_i(1)))],
        ],
        _ => return Err(Unknown::owned(format!("op:{}", op))),
    })
}

fn dnf(f: &F) -> Result<Vec<Vec<Constraint>>, SolveError> {
    match f {
        F::Const(v) => Ok(if *v { vec![vec![]] } else { vec![] }),
        F::Not(_) => {
            let nf = nnf(f, false)?;
            dnf(&nf)
        }
        F::Cmp { op, l, r } => Ok(cmp_to_dnf(op, l, r)?),
        F::Or(xs) => {
            let mut out: Vec<Vec<Constraint>> = Vec::new();
            for x in xs {
                out.extend(dnf(x)?);
                if out.len() > 256 {
                    return Err(SolveError::TooComplex);
                }
            }
            Ok(out)
        }
        F::And(xs) => {
            let mut terms: Vec<Vec<Constraint>> = vec![vec![]];
            for x in xs {
                let dx = dnf(x)?;
                let mut nt: Vec<Vec<Constraint>> = Vec::new();
                for a in &terms {
                    for b in &dx {
                        let mut combined = a.clone();
                        combined.extend(b.clone());
                        nt.push(combined);
                        if nt.len() > 256 {
                            return Err(SolveError::TooComplex);
                        }
                    }
                }
                terms = nt;
            }
            Ok(terms)
        }
    }
}

enum Pruned {
    Unsat,
    Cs(Vec<Constraint>),
}

fn prune(cs: &[Constraint]) -> Pruned {
    let mut out = Vec::new();
    for c in cs {
        if c.coeffs.is_empty() {
            if c.rhs.sign() < 0 {
                return Pruned::Unsat;
            }
            continue;
        }
        out.push(c.clone());
    }
    Pruned::Cs(out)
}

fn fm_unsat(cs0: &[Constraint]) -> Result<bool, SolveError> {
    let mut cs = match prune(cs0) {
        Pruned::Unsat => return Ok(true),
        Pruned::Cs(cs) => cs,
    };
    if cs.len() > 400 {
        return Err(SolveError::TooComplex);
    }
    let mut guard = 0;
    while cs.iter().any(|c| !c.coeffs.is_empty()) {
        guard += 1;
        if guard > 64 {
            return Err(SolveError::TooComplex);
        }
        let var_name = cs
            .iter()
            .find(|c| !c.coeffs.is_empty())
            .and_then(|c| c.coeffs.keys().next().cloned())
            .unwrap();
        let mut pos: Vec<(Constraint, Frac)> = Vec::new();
        let mut neg: Vec<(Constraint, Frac)> = Vec::new();
        let mut rest: Vec<Constraint> = Vec::new();
        for c in cs {
            match c.coeffs.get(&var_name).copied() {
                Some(a) if !a.is_zero() => {
                    if a.sign() > 0 {
                        pos.push((c, a));
                    } else {
                        neg.push((c, a));
                    }
                }
                _ => rest.push(c),
            }
        }
        let mut combined: Vec<Constraint> = rest
            .into_iter()
            .map(|mut c| {
                c.coeffs.remove(&var_name);
                c
            })
            .collect();
        for (p, ca) in &pos {
            for (n, nb) in &neg {
                let cb = nb.neg();
                let mut coeffs: BTreeMap<String, Frac> = BTreeMap::new();
                for (k, v) in &p.coeffs {
                    if k == &var_name {
                        continue;
                    }
                    coeffs.insert(k.clone(), v.mul(cb));
                }
                for (k, v) in &n.coeffs {
                    if k == &var_name {
                        continue;
                    }
                    let prev = coeffs.get(k).copied().unwrap_or_else(Frac::zero);
                    coeffs.insert(k.clone(), prev.add(v.mul(*ca)));
                }
                let rhs = p.rhs.mul(cb).add(n.rhs.mul(*ca));
                combined.push(Constraint { coeffs, rhs });
                if combined.len() > 400 {
                    return Err(SolveError::TooComplex);
                }
            }
        }
        cs = match prune(&combined) {
            Pruned::Unsat => return Ok(true),
            Pruned::Cs(cs) => cs,
        };
    }
    Ok(false)
}

fn eval_constraint(c: &Constraint, asn: &BTreeMap<String, i128>) -> bool {
    let all_int = c.rhs.d == 1 && c.coeffs.values().all(|v| v.d == 1);
    if all_int {
        let mut sum: i128 = 0;
        let mut exact = true;
        for (k, v) in &c.coeffs {
            let x = asn.get(k).copied().unwrap_or(0);
            match v.n.checked_mul(x).and_then(|p| sum.checked_add(p)) {
                Some(s) => sum = s,
                None => {
                    exact = false;
                    break;
                }
            }
        }
        if exact {
            return sum <= c.rhs.n;
        }
    }
    let mut lhs = 0.0f64;
    for (k, v) in &c.coeffs {
        let x = asn.get(k).copied().unwrap_or(0) as f64;
        lhs += v.to_f64() * x;
    }
    let rhs = c.rhs.to_f64();
    let scale = 1.0f64.max(lhs.abs()).max(rhs.abs());
    lhs <= rhs + 1e-12 * scale
}

fn add_candidate(list: &mut Vec<i128>, x: i128) {
    if !list.contains(&x) {
        list.push(x);
    }
}

fn floor_ratio(num: i128, den: i128) -> Option<i128> {
    if den == 0 {
        return None;
    }
    let (n, d) = if den < 0 {
        (num.checked_neg()?, den.checked_neg()?)
    } else {
        (num, den)
    };
    // div_euclid with a positive divisor is floor division.
    Some(n.div_euclid(d))
}

fn variable_candidates(cs: &[Constraint], vars: &[String]) -> BTreeMap<String, Vec<i128>> {
    let mut out: BTreeMap<String, Vec<i128>> = BTreeMap::new();
    let small: [i128; 11] = [0, 1, -1, 2, -2, 3, -3, 5, -5, 8, -8];
    for v in vars {
        let mut list = small.to_vec();
        for c in cs {
            for (k, coeff) in &c.coeffs {
                if k != v || coeff.n == 0 {
                    continue;
                }
                // Threshold where this single variable meets the constraint
                // with all others at zero: x ≈ rhs / coeff.
                if let (Some(num), Some(den)) =
                    (c.rhs.n.checked_mul(coeff.d), c.rhs.d.checked_mul(coeff.n))
                {
                    if let Some(q) = floor_ratio(num, den) {
                        for delta in [-2i128, -1, 0, 1, 2] {
                            if let Some(x) = q.checked_add(delta) {
                                add_candidate(&mut list, x);
                            }
                        }
                    }
                }
            }
        }
        out.insert(v.clone(), list);
    }
    out
}

fn find_assignment(cs: &[Constraint], vars: &[String]) -> Option<BTreeMap<String, i128>> {
    let n = vars.len();
    if n == 0 {
        let empty = BTreeMap::new();
        return if cs.iter().all(|c| eval_constraint(c, &empty)) {
            Some(empty)
        } else {
            None
        };
    }
    let cand = variable_candidates(cs, vars);
    let empty: BTreeMap<String, i128> = vars.iter().map(|v| (v.clone(), 0)).collect();
    if cs.iter().all(|c| eval_constraint(c, &empty)) {
        return Some(empty);
    }
    // Single-variable pivot pass catches most single-threshold overflow
    // obligations before the cartesian search.
    for v in vars {
        if let Some(list) = cand.get(v) {
            for &x in list {
                let mut asn = empty.clone();
                asn.insert(v.clone(), x);
                if cs.iter().all(|c| eval_constraint(c, &asn)) {
                    return Some(asn);
                }
            }
        }
    }
    let domains: Vec<&Vec<i128>> = vars.iter().map(|v| cand.get(v).unwrap()).collect();
    let mut limit = 200000i64;
    let mut idx = vec![0usize; n];
    let mut asn: BTreeMap<String, i128> = BTreeMap::new();
    while limit > 0 {
        limit -= 1;
        for i in 0..n {
            asn.insert(vars[i].clone(), domains[i][idx[i]]);
        }
        if cs.iter().all(|c| eval_constraint(c, &asn)) {
            return Some(asn);
        }
        let mut i = 0usize;
        while i < n {
            idx[i] += 1;
            if idx[i] < domains[i].len() {
                break;
            }
            idx[i] = 0;
            i += 1;
        }
        if i == n {
            break;
        }
    }
    // Wider random search using candidate magnitudes and wider ranges.
    let mut seed: i128 = 12345;
    let mut rnd = || -> i128 {
        seed = (seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407))
            & ((1i128 << 63) - 1);
        seed
    };
    let mut magnitudes: Vec<i128> = vec![10, 100, 1000, 32767, 65535];
    for list in &domains {
        for &v in *list {
            let m = v.saturating_abs();
            if m > 0 && !magnitudes.contains(&m) {
                magnitudes.push(m);
            }
        }
    }
    for _ in 0..4000 {
        let mut asn2: BTreeMap<String, i128> = BTreeMap::new();
        for v in vars {
            let m = magnitudes[(rnd().unsigned_abs() as usize) % magnitudes.len()];
            let sign: i128 = if rnd() % 2 == 0 { 1 } else { -1 };
            asn2.insert(v.clone(), sign.saturating_mul(m));
        }
        if cs.iter().all(|c| eval_constraint(c, &asn2)) {
            return Some(asn2);
        }
        // Also sample one variable from its threshold candidates.
        let vi = (rnd().unsigned_abs() as usize) % n;
        if !domains[vi].is_empty() {
            let ci = (rnd().unsigned_abs() as usize) % domains[vi].len();
            asn2.insert(vars[vi].clone(), domains[vi][ci]);
            if cs.iter().all(|c| eval_constraint(c, &asn2)) {
                return Some(asn2);
            }
        }
    }
    None
}

pub enum VcResult {
    Valid,
    Invalid(BTreeMap<String, String>),
    Unknown(String),
}

pub fn check_vc(conds: &[F], post: F) -> VcResult {
    check_vc_with(&SolverBackend::Builtin, conds, post)
}

pub fn check_vc_with(backend: &SolverBackend, conds: &[F], post: F) -> VcResult {
    match backend {
        SolverBackend::Builtin => check_vc_builtin(conds, post),
        SolverBackend::External { path, .. } => {
            let encoding = match encode_vc(conds, &post) {
                Ok(e) => e,
                Err(e) => return VcResult::Unknown(format!("solver-encoding: {}", e)),
            };
            match solve_external(path, &encoding) {
                ExternalOutcome::Unsat => VcResult::Valid,
                ExternalOutcome::Sat(model) => VcResult::Invalid(model),
                ExternalOutcome::Unknown(reason) => VcResult::Unknown(reason),
            }
        }
    }
}

fn check_vc_builtin(conds: &[F], post: F) -> VcResult {
    let result: Result<VcResult, SolveError> = (|| {
        let mut all = conds.to_vec();
        all.push(f_not(post));
        let formula = f_and(all);
        let nf = nnf(&formula, false)?;
        let terms = dnf(&nf)?;
        let mut saw_complete = true;
        for term in terms {
            let r = match prune(&term) {
                Pruned::Unsat => continue,
                Pruned::Cs(r) => r,
            };
            match fm_unsat(&r) {
                Ok(true) => continue,
                Ok(false) => {}
                Err(_) => {
                    saw_complete = false;
                    continue;
                }
            }
            let mut vars: BTreeSet<String> = BTreeSet::new();
            for c in &r {
                for k in c.coeffs.keys() {
                    vars.insert(k.clone());
                }
            }
            let vlist: Vec<String> = vars.into_iter().collect();
            if let Some(asn) = find_assignment(&r, &vlist) {
                let mut cex = BTreeMap::new();
                for (k, v) in asn {
                    cex.insert(k, v.to_string());
                }
                return Ok(VcResult::Invalid(cex));
            }
            saw_complete = false;
        }
        if saw_complete {
            Ok(VcResult::Valid)
        } else {
            Ok(VcResult::Unknown("solver-incomplete".to_string()))
        }
    })();
    match result {
        Ok(v) => v,
        Err(SolveError::TooComplex) => VcResult::Unknown("solver-complexity".to_string()),
        Err(SolveError::Unknown(r)) => VcResult::Unknown(r),
    }
}

pub enum SatResult {
    Sat(BTreeMap<String, String>),
    Unsat,
    Unknown,
}

pub enum SatCheck {
    Sat(BTreeMap<String, String>),
    Unsat,
    Unknown(String),
}

pub fn check_sat(formula: &F) -> SatResult {
    match check_sat_with(&SolverBackend::Builtin, formula) {
        SatCheck::Sat(m) => SatResult::Sat(m),
        SatCheck::Unsat => SatResult::Unsat,
        SatCheck::Unknown(_) => SatResult::Unknown,
    }
}

pub fn check_sat_with(backend: &SolverBackend, formula: &F) -> SatCheck {
    match backend {
        SolverBackend::Builtin => check_sat_builtin(formula),
        SolverBackend::External { path, .. } => {
            let encoding = match encode_formula(formula) {
                Ok(e) => e,
                Err(e) => return SatCheck::Unknown(format!("solver-encoding: {}", e)),
            };
            match solve_external(path, &encoding) {
                ExternalOutcome::Unsat => SatCheck::Unsat,
                ExternalOutcome::Sat(model) => SatCheck::Sat(model),
                ExternalOutcome::Unknown(reason) => SatCheck::Unknown(reason),
            }
        }
    }
}

fn check_sat_builtin(formula: &F) -> SatCheck {
    let result: Result<SatCheck, SolveError> = (|| {
        let nf = nnf(formula, false)?;
        let terms = dnf(&nf)?;
        let mut unknown = false;
        for term in terms {
            let r = match prune(&term) {
                Pruned::Unsat => continue,
                Pruned::Cs(r) => r,
            };
            match fm_unsat(&r) {
                Err(SolveError::TooComplex) => {
                    unknown = true;
                    continue;
                }
                Ok(true) => continue,
                Ok(false) => {}
                Err(SolveError::Unknown(_)) => {
                    unknown = true;
                    continue;
                }
            }
            let mut vars: BTreeSet<String> = BTreeSet::new();
            for c in &r {
                for k in c.coeffs.keys() {
                    vars.insert(k.clone());
                }
            }
            let vlist: Vec<String> = vars.into_iter().collect();
            if let Some(asn) = find_assignment(&r, &vlist) {
                let mut model = BTreeMap::new();
                for (k, v) in asn {
                    model.insert(k, v.to_string());
                }
                return Ok(SatCheck::Sat(model));
            }
            unknown = true;
        }
        if unknown {
            Ok(SatCheck::Unknown("solver-incomplete".to_string()))
        } else {
            Ok(SatCheck::Unsat)
        }
    })();
    match result {
        Ok(v) => v,
        Err(SolveError::TooComplex) => SatCheck::Unknown("solver-complexity".to_string()),
        Err(SolveError::Unknown(r)) => SatCheck::Unknown(r),
    }
}

// ---------- function verification (Tier 3 + Tier 4 refinement returns) ----------

pub fn is_syntactically_true(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::Bool(true))
}

fn predicate_expr_supported(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Num(_) | ExprKind::Bool(_) | ExprKind::Str(_) | ExprKind::Path(_) => true,
        ExprKind::Un { op, e } => matches!(op.as_str(), "!" | "-") && predicate_expr_supported(e),
        ExprKind::Bin { op, l, r } => {
            matches!(
                op.as_str(),
                "+" | "-" | "*" | "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||"
            ) && predicate_expr_supported(l)
                && predicate_expr_supported(r)
        }
        _ => false,
    }
}

/// D11: report one `unknown: generic` obligation for every `requires` and
/// `ensures` clause on a generic procedure (or a procedure whose contract
/// context invokes a generic procedure). Assumption metadata is preserved.
pub fn generic_procedure_obligations(
    pkg: &Package,
    file: &str,
    fn_decl: &FnDecl,
) -> Vec<Obligation> {
    let qual = format!("{}.{}", pkg.name, fn_decl.name);
    let assumption_list: Vec<Assumption> = fn_decl
        .clauses
        .iter()
        .filter(|c| c.kind == ClauseKind::Assume)
        .map(|c| Assumption {
            file: file.to_string(),
            line: c.line,
        })
        .collect();
    let mut out = Vec::new();
    let mut req_idx = 0usize;
    let mut ens_idx = 0usize;
    for clause in &fn_decl.clauses {
        let (kind, idx) = match clause.kind {
            ClauseKind::Requires => {
                let idx = req_idx;
                req_idx += 1;
                ("requires", idx)
            }
            ClauseKind::Ensures => {
                let idx = ens_idx;
                ens_idx += 1;
                ("ensures", idx)
            }
            ClauseKind::Assume => continue,
        };
        let mut ob = Obligation::base(
            &format!("{}#{}[{}]", qual, kind, idx),
            &qual,
            kind,
            Some(file),
            Some(fn_decl.line),
            Status::Unknown,
        );
        ob.trivially_satisfied = false;
        ob.assumptions = assumption_list.clone();
        ob.reason = Some(crate::obligation::reason::UNKNOWN_GENERIC.to_string());
        out.push(ob);
    }
    out
}

/// Collect D11 generic-contract obligations for every function in `pkg`.
pub fn generic_contract_obligations(pkg: &Package, file: &str) -> Vec<Obligation> {
    let mut out = Vec::new();
    for fn_decl in &pkg.functions {
        if fn_decl.ghost {
            continue;
        }
        if !pkg.has_generic_contract_context(fn_decl) {
            continue;
        }
        out.extend(generic_procedure_obligations(pkg, file, fn_decl));
    }
    out
}

/// Collect A4/A9 declaration-support obligations for `pkg` and every imported
/// dependency, deduplicating packages through `seen`.
pub fn collect_declaration_support_obligations(
    pkg: &Package,
    file: &str,
    seen: &mut BTreeSet<String>,
    out: &mut Vec<Obligation>,
) {
    let key = if pkg.key.is_empty() {
        format!("name:{}", pkg.name)
    } else {
        pkg.key.clone()
    };
    if !seen.insert(key) {
        return;
    }
    let decl_file = if file.is_empty() {
        pkg.source_file.as_str()
    } else {
        file
    };
    for refine in &pkg.refines {
        if !(refine.api || refine.exported) {
            continue;
        }
        let qual = format!("{}.{}", pkg.name, refine.name);
        let reason_code = if refine.generic {
            Some("unsupported-generic")
        } else if refine.predicate_unsupported.is_some()
            || !predicate_expr_supported(&refine.predicate)
        {
            Some("unsupported-predicate")
        } else {
            None
        };
        if let Some(code) = reason_code {
            let mut ob = Obligation::base(
                &format!("{}#refine", qual),
                &qual,
                "refine",
                Some(decl_file),
                Some(refine.line),
                Status::Failed,
            );
            ob.trivially_satisfied = false;
            ob.reason = Some(code.to_string());
            out.push(ob);
        }
    }
    for sd in &pkg.structs {
        if !(sd.api || sd.exported) {
            continue;
        }
        let Some(inv) = &sd.invariant else {
            continue;
        };
        let qual = format!("{}.{}", pkg.name, sd.name);
        let reason_code = if sd.generic {
            Some("unsupported-generic")
        } else if sd.predicate_unsupported.is_some() || !predicate_expr_supported(inv) {
            Some("unsupported-predicate")
        } else {
            None
        };
        if let Some(code) = reason_code {
            let mut ob = Obligation::base(
                &format!("{}#invariant", qual),
                &qual,
                "invariant",
                Some(decl_file),
                Some(sd.line),
                Status::Failed,
            );
            ob.trivially_satisfied = false;
            ob.reason = Some(code.to_string());
            out.push(ob);
        }
    }
    for ed in &pkg.enums {
        if !(ed.api || ed.exported) {
            continue;
        }
        let Some(inv) = &ed.invariant else {
            continue;
        };
        let qual = format!("{}.{}", pkg.name, ed.name);
        let reason_code = if ed.generic {
            Some("unsupported-generic")
        } else if ed.predicate_unsupported.is_some() || !predicate_expr_supported(inv) {
            Some("unsupported-predicate")
        } else {
            None
        };
        if let Some(code) = reason_code {
            let mut ob = Obligation::base(
                &format!("{}#invariant", qual),
                &qual,
                "invariant",
                Some(decl_file),
                Some(ed.line),
                Status::Failed,
            );
            ob.trivially_satisfied = false;
            ob.reason = Some(code.to_string());
            out.push(ob);
        }
    }
    out.extend(generic_contract_obligations(pkg, decl_file));
    for (_, dep) in &pkg.imports {
        let dep_file = if dep.source_file.is_empty() {
            decl_file
        } else {
            dep.source_file.as_str()
        };
        collect_declaration_support_obligations(dep, dep_file, seen, out);
    }
}

pub fn is_refined_type_name(ty: &TypeExpr, pkg: &Package) -> bool {
    if ty.name == "Option" || ty.name == "Result" || !ty.args.is_empty() {
        return false;
    }
    pkg.find_refine(&ty.name).is_some()
}

pub fn contains_refined_or_invariant(
    ty: &TypeExpr,
    pkg: &Package,
    seen: &mut BTreeSet<String>,
) -> bool {
    if pkg.find_refine(&ty.name).is_some() {
        return true;
    }
    if let Some(st) = pkg.find_struct(&ty.name) {
        if st.invariant.is_some() {
            return true;
        }
        if seen.contains(&ty.name) {
            return false;
        }
        seen.insert(ty.name.clone());
        return st
            .fields
            .iter()
            .any(|(_, fty)| contains_refined_or_invariant(fty, pkg, seen));
    }
    if let Some(en) = pkg.find_enum(&ty.name) {
        if en.invariant.is_some() {
            return true;
        }
        if seen.contains(&ty.name) {
            return false;
        }
        seen.insert(ty.name.clone());
        return en.variants.iter().any(|(_, payload)| {
            payload
                .iter()
                .any(|p| contains_refined_or_invariant(p, pkg, seen))
        });
    }
    ty.args
        .iter()
        .any(|a| contains_refined_or_invariant(a, pkg, seen))
}

pub struct Verifier<'a> {
    pub pkg: &'a Package,
    pub file: String,
    pub backend: SolverBackend,
}

impl<'a> Verifier<'a> {
    pub fn new(pkg: &'a Package, file: &str) -> Self {
        Verifier {
            pkg,
            file: file.to_string(),
            backend: SolverBackend::Builtin,
        }
    }

    pub fn with_backend(pkg: &'a Package, file: &str, backend: SolverBackend) -> Self {
        Verifier {
            pkg,
            file: file.to_string(),
            backend,
        }
    }

    fn sym_ctx(&self) -> SymCtx<'a> {
        SymCtx::new(self.pkg)
    }

    pub fn verify_smt_procedure(&self, fn_decl: &FnDecl) -> Vec<Obligation> {
        if self.pkg.has_generic_contract_context(fn_decl) {
            return generic_procedure_obligations(self.pkg, &self.file, fn_decl);
        }
        let qual = format!("{}.{}", self.pkg.name, fn_decl.name);
        let mut obs: Vec<Obligation> = Vec::new();
        let requires: Vec<&Clause> = fn_decl
            .clauses
            .iter()
            .filter(|c| c.kind == ClauseKind::Requires)
            .collect();
        let ensures: Vec<&Clause> = fn_decl
            .clauses
            .iter()
            .filter(|c| c.kind == ClauseKind::Ensures)
            .collect();
        let assumes: Vec<&Clause> = fn_decl
            .clauses
            .iter()
            .filter(|c| c.kind == ClauseKind::Assume)
            .collect();
        let assumption_list: Vec<Assumption> = assumes
            .iter()
            .map(|c| Assumption {
                file: self.file.clone(),
                line: c.line,
            })
            .collect();
        let has_assumes = !assumes.is_empty();
        let mark = |status: Status| -> Status {
            if has_assumes && (status == Status::Proven || status == Status::Tested) {
                Status::Assumed
            } else {
                status
            }
        };

        let ctx0 = self.sym_ctx();
        let mut ctx0 = ctx0;
        let mut param_env: BTreeMap<String, SV> = BTreeMap::new();
        for (pname, pty) in &fn_decl.params {
            let ft = fixed_int_type(pty, self.pkg);
            param_env.insert(pname.clone(), sv_num_typed(lin_var(pname), ft));
        }
        let mut param_pre: Vec<F> = Vec::new();
        let mut assume_pre: Vec<F> = Vec::new();
        let pre_setup: UR<()> = (|| {
            for (pname, pty) in &fn_decl.params {
                if let Some(ft) = fixed_int_type(pty, self.pkg) {
                    let lv = lin_var(pname);
                    if let Some((min, max)) = ft.symbolic_bounds() {
                        param_pre.push(f_and(vec![
                            mk_cmp(">=", &lv, &lin_num_i128(min))?,
                            mk_cmp("<=", &lv, &lin_num_i128(max))?,
                        ]));
                    } else if !ft.is_signed() {
                        // U128: lower bound 0 is representable; the upper
                        // bound exceeds the i128 rational constant range.
                        param_pre.push(mk_cmp(">=", &lv, &lin_num_i128(0))?);
                    }
                }
                if let Some((ref_owner, ref_decl)) = self.pkg.find_refine_owner(&pty.name) {
                    let mut env_ref = param_env.clone();
                    let self_val = param_env.get(pname).cloned().unwrap();
                    env_ref.insert("self".to_string(), self_val);
                    let previous_pkg = ctx0.pkg;
                    ctx0.pkg = ref_owner;
                    let f_res = eval_predicate_bool(&ref_decl.predicate, &env_ref, &mut ctx0);
                    ctx0.pkg = previous_pkg;
                    param_pre.push(f_res?);
                }
            }
            for c in &assumes {
                assume_pre.push(eval_spec_bool(&c.e, &param_env, &mut ctx0)?);
            }
            Ok(())
        })();
        if let Err(e) = pre_setup {
            let reason = unknown_reason(&e.reason);
            for (idx, _) in requires.iter().enumerate() {
                let mut ob = Obligation::base(
                    &format!("{}#requires[{}]", qual, idx),
                    &qual,
                    "requires",
                    Some(&self.file),
                    Some(fn_decl.line),
                    mark(Status::Unknown),
                );
                ob.assumptions = assumption_list.clone();
                ob.reason = Some(reason.clone());
                obs.push(ob);
            }
            for (idx, _) in ensures.iter().enumerate() {
                let mut ob = Obligation::base(
                    &format!("{}#ensures[{}]", qual, idx),
                    &qual,
                    "ensures",
                    Some(&self.file),
                    Some(fn_decl.line),
                    mark(Status::Unknown),
                );
                ob.trivially_satisfied = false;
                ob.assumptions = assumption_list.clone();
                ob.reason = Some(reason.clone());
                obs.push(ob);
            }
            if let Some(ret) = &fn_decl.ret {
                if is_refined_type_name(ret, self.pkg) {
                    let mut ob = Obligation::base(
                        &format!("{}#refine[ret]", qual),
                        &qual,
                        "refine",
                        Some(&self.file),
                        Some(fn_decl.line),
                        mark(Status::Unknown),
                    );
                    ob.assumptions = assumption_list.clone();
                    ob.reason = Some(reason);
                    obs.push(ob);
                }
            }
            return obs;
        }

        // requires: every clause must be satisfiable (vacuity check).
        for (idx, c) in requires.iter().enumerate() {
            let id = format!("{}#requires[{}]", qual, idx);
            let res: UR<(Status, Option<String>, Ce)> = (|| {
                let _ = eval_spec_bool(&c.e, &param_env, &mut ctx0)?;
                let mut all_pre: Vec<F> = Vec::new();
                all_pre.extend(param_pre.clone());
                all_pre.extend(assume_pre.clone());
                for r in &requires {
                    all_pre.push(eval_spec_bool(&r.e, &param_env, &mut ctx0)?);
                }
                let sat = check_sat_with(&self.backend, &f_and(all_pre));
                Ok(match sat {
                    SatCheck::Unsat => (
                        Status::Failed,
                        Some("unsatisfiable_requires".to_string()),
                        Ce::Null,
                    ),
                    SatCheck::Unknown(reason) => (Status::Unknown, Some(reason), Ce::Absent),
                    SatCheck::Sat(_) => (Status::Proven, None, Ce::Absent),
                })
            })();
            match res {
                Ok((st, reason, ce)) => {
                    let mut ob = Obligation::base(
                        &id,
                        &qual,
                        "requires",
                        Some(&self.file),
                        Some(fn_decl.line),
                        mark(st),
                    );
                    ob.trivially_satisfied = false;
                    ob.counterexample = ce;
                    ob.assumptions = assumption_list.clone();
                    ob.reason = reason;
                    obs.push(ob);
                }
                Err(e) => {
                    let mut ob = Obligation::base(
                        &id,
                        &qual,
                        "requires",
                        Some(&self.file),
                        Some(fn_decl.line),
                        mark(Status::Unknown),
                    );
                    ob.assumptions = assumption_list.clone();
                    ob.reason = Some(unknown_reason(&e.reason));
                    obs.push(ob);
                }
            }
        }

        // Body symbolic execution. Keep the symbolic context even on an
        // execution error so overflow side-condition VCs collected before the
        // error are still reported.
        let mut ctx = self.sym_ctx();
        let body_run: UR<Vec<(Vec<F>, SV, bool)>> = (|| {
            let mut env: BTreeMap<String, SV> = BTreeMap::new();
            let mut types: BTreeMap<String, TypeExpr> = BTreeMap::new();
            for (pname, pty) in &fn_decl.params {
                let ft = fixed_int_type(pty, self.pkg);
                env.insert(pname.clone(), sv_num_typed(lin_var(pname), ft));
                types.insert(pname.clone(), pty.clone());
            }
            let mut pre: Vec<F> = Vec::new();
            pre.extend(param_pre.clone());
            pre.extend(assume_pre.clone());
            for r in &requires {
                pre.push(eval_spec_bool(&r.e, &env, &mut ctx)?);
            }
            ctx.ret_fixed = fn_decl
                .ret
                .as_ref()
                .and_then(|t| fixed_int_type(t, self.pkg));
            ctx.ret_type = fn_decl.ret.clone();
            let outs = exec_block(&fn_decl.body, pre, env, types, &mut ctx, true)?;
            Ok(finish_outcomes(&outs))
        })();
        let (outcomes, body_error) = match body_run {
            Ok(outs) => (outs, None),
            Err(e) => (Vec::new(), Some(unknown_reason(&e.reason))),
        };

        for (idx, c) in ensures.iter().enumerate() {
            let id = format!("{}#ensures[{}]", qual, idx);
            let mut all_valid = true;
            let mut any_failed: Option<BTreeMap<String, String>> = None;
            let mut any_unknown: Option<String> = None;
            let trivial = is_syntactically_true(&c.e);
            if let Some(reason) = &body_error {
                let mut ob = Obligation::base(
                    &id,
                    &qual,
                    "ensures",
                    Some(&self.file),
                    Some(fn_decl.line),
                    mark(Status::Unknown),
                );
                ob.trivially_satisfied = false;
                ob.assumptions = assumption_list.clone();
                ob.reason = Some(reason.clone());
                obs.push(ob);
                continue;
            }
            for (out_conds, out_val, _out_done) in &outcomes {
                let eval_post: UR<VcResult> = (|| {
                    let mut env: BTreeMap<String, SV> = BTreeMap::new();
                    for (pname, pty) in &fn_decl.params {
                        let ft = fixed_int_type(pty, self.pkg);
                        env.insert(pname.clone(), sv_num_typed(lin_var(pname), ft));
                    }
                    env.insert("out".to_string(), out_val.clone());
                    let post = eval_spec_bool(&c.e, &env, &mut ctx)?;
                    Ok(check_vc_with(&self.backend, out_conds, post))
                })();
                match eval_post {
                    Ok(VcResult::Valid) => {}
                    Ok(VcResult::Invalid(ce)) => {
                        all_valid = false;
                        if any_failed.is_none() {
                            any_failed = Some(ce);
                        }
                    }
                    Ok(VcResult::Unknown(reason)) => {
                        if any_unknown.is_none() {
                            any_unknown = Some(reason);
                        }
                    }
                    Err(e) => {
                        if any_unknown.is_none() {
                            any_unknown = Some(unknown_reason(&e.reason));
                        }
                    }
                }
            }
            let mut ob = Obligation::base(
                &id,
                &qual,
                "ensures",
                Some(&self.file),
                Some(fn_decl.line),
                Status::Proven,
            );
            if all_valid && any_unknown.is_none() && !outcomes.is_empty() {
                ob.status = mark(Status::Proven);
                ob.trivially_satisfied = trivial;
                ob.reason = None;
            } else if let Some(ce) = any_failed {
                ob.status = mark(Status::Failed);
                ob.trivially_satisfied = false;
                ob.counterexample = cex_from_map(&ce);
                ob.reason = None;
            } else {
                ob.status = mark(Status::Unknown);
                ob.trivially_satisfied = false;
                ob.reason = Some(any_unknown.unwrap_or_else(|| "solver-incomplete".to_string()));
            }
            ob.assumptions = assumption_list.clone();
            obs.push(ob);
        }

        // Loop obligations collected by symbolic execution.
        let mut groups: Vec<(String, Vec<VC>)> = Vec::new();
        for vc in ctx.vcs.clone() {
            let suffix = vc.id_suffix.clone().unwrap_or_else(|| "#loop".to_string());
            if let Some(g) = groups.iter_mut().find(|(s, _)| *s == suffix) {
                g.1.push(vc);
            } else {
                groups.push((suffix, vec![vc]));
            }
        }
        for (suffix, vcs) in groups {
            let id = format!("{}{}", qual, suffix);
            let mut failed: Option<BTreeMap<String, String>> = None;
            let mut unknown: Option<String> = None;
            for vc in &vcs {
                if let Some(reason) = &vc.unknown_reason {
                    if unknown.is_none() {
                        unknown = Some(reason.clone());
                    }
                    continue;
                }
                match check_vc_with(&self.backend, &vc.conds, vc.post.clone()) {
                    VcResult::Valid => {}
                    VcResult::Invalid(ce) => failed = Some(ce),
                    VcResult::Unknown(reason) => {
                        if unknown.is_none() {
                            unknown = Some(reason);
                        }
                    }
                }
            }
            let status = if failed.is_some() {
                mark(Status::Failed)
            } else if unknown.is_some() {
                mark(Status::Unknown)
            } else {
                mark(Status::Proven)
            };
            let mut ob = Obligation::base(
                &id,
                &qual,
                &vcs[0].kind,
                Some(&self.file),
                Some(fn_decl.line),
                status,
            );
            ob.trivially_satisfied = false;
            if let Some(ce) = &failed {
                ob.counterexample = cex_from_map(ce);
                ob.reason = None;
            } else if let Some(reason) = unknown {
                ob.reason = Some(reason);
            } else {
                ob.reason = None;
            }
            ob.assumptions = assumption_list.clone();
            obs.push(ob);
        }

        // Tier 4: refined return type construction obligation.
        if let Some(ret) = &fn_decl.ret {
            if is_refined_type_name(ret, self.pkg) {
                let (ref_owner, ref_decl) = self
                    .pkg
                    .find_refine_owner(&ret.name)
                    .map(|(p, d)| (p, d.clone()))
                    .unwrap();
                let id = format!("{}#refine[ret]", qual);
                if let Some(reason) = &body_error {
                    let mut ob = Obligation::base(
                        &id,
                        &qual,
                        "refine",
                        Some(&self.file),
                        Some(fn_decl.line),
                        mark(Status::Unknown),
                    );
                    ob.trivially_satisfied = false;
                    ob.assumptions = assumption_list.clone();
                    ob.reason = Some(reason.clone());
                    obs.push(ob);
                } else if outcomes.is_empty() {
                    let mut ob = Obligation::base(
                        &id,
                        &qual,
                        "refine",
                        Some(&self.file),
                        Some(fn_decl.line),
                        mark(Status::Unknown),
                    );
                    ob.trivially_satisfied = false;
                    ob.assumptions = assumption_list.clone();
                    ob.reason = Some("no_return_path".to_string());
                    obs.push(ob);
                } else {
                    let mut all_valid = true;
                    let mut failed: Option<BTreeMap<String, String>> = None;
                    let mut unknown: Option<String> = None;
                    for (out_conds, out_val, _out_done) in &outcomes {
                        let eval_post: UR<VcResult> = (|| {
                            let mut env: BTreeMap<String, SV> = BTreeMap::new();
                            for (pname, pty) in &fn_decl.params {
                                let ft = fixed_int_type(pty, self.pkg);
                                env.insert(pname.clone(), sv_num_typed(lin_var(pname), ft));
                            }
                            env.insert("self".to_string(), out_val.clone());
                            let previous_pkg = ctx.pkg;
                            ctx.pkg = ref_owner;
                            let post_res = eval_predicate_bool(&ref_decl.predicate, &env, &mut ctx);
                            ctx.pkg = previous_pkg;
                            let post = post_res?;
                            Ok(check_vc_with(&self.backend, out_conds, post))
                        })();
                        match eval_post {
                            Ok(VcResult::Valid) => {}
                            Ok(VcResult::Invalid(ce)) => {
                                all_valid = false;
                                if failed.is_none() {
                                    failed = Some(ce);
                                }
                            }
                            Ok(VcResult::Unknown(reason)) => {
                                if unknown.is_none() {
                                    unknown = Some(reason);
                                }
                            }
                            Err(e) => {
                                if unknown.is_none() {
                                    unknown = Some(unknown_reason(&e.reason));
                                }
                            }
                        }
                    }
                    let status = if failed.is_some() {
                        mark(Status::Failed)
                    } else if unknown.is_some() || !all_valid {
                        mark(Status::Unknown)
                    } else {
                        mark(Status::Proven)
                    };
                    let mut ob = Obligation::base(
                        &id,
                        &qual,
                        "refine",
                        Some(&self.file),
                        Some(fn_decl.line),
                        status,
                    );
                    ob.trivially_satisfied = false;
                    if let Some(ce) = &failed {
                        ob.counterexample = cex_from_map(ce);
                    }
                    ob.assumptions = assumption_list.clone();
                    ob.reason = if failed.is_some() {
                        None
                    } else if unknown.is_some() || !all_valid {
                        Some(unknown.unwrap_or_else(|| "solver-incomplete".to_string()))
                    } else {
                        None
                    };
                    obs.push(ob);
                }
            }
        }

        // Tier 4: fallthrough construction obligations for invariant-bearing
        // struct/enum return types. Explicit `return` statements emit their
        // own `#constructs[line]` obligations during symbolic execution.
        if let Some(ret) = &fn_decl.ret {
            if !is_refined_type_name(ret, self.pkg) {
                enum RetInv<'p> {
                    Struct(&'p Package, StructDecl),
                    Enum(&'p Package, EnumDecl),
                }
                let target = if let Some((owner, sd)) = self.pkg.find_struct_owner(&ret.name) {
                    if sd.invariant.is_some() {
                        Some(RetInv::Struct(owner, sd.clone()))
                    } else {
                        None
                    }
                } else if let Some((owner, ed)) = self.pkg.find_enum_owner(&ret.name) {
                    if ed.invariant.is_some() {
                        Some(RetInv::Enum(owner, ed.clone()))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(target) = target {
                    let id = format!("{}#constructs[{}]", qual, fn_decl.line);
                    let fallthrough: Vec<&(Vec<F>, SV, bool)> =
                        outcomes.iter().filter(|(_, _, done)| !*done).collect();
                    if let Some(reason) = &body_error {
                        let mut ob = Obligation::base(
                            &id,
                            &qual,
                            "constructs",
                            Some(&self.file),
                            Some(fn_decl.line),
                            mark(Status::Unknown),
                        );
                        ob.trivially_satisfied = false;
                        ob.assumptions = assumption_list.clone();
                        ob.reason = Some(reason.clone());
                        obs.push(ob);
                    } else if outcomes.is_empty() {
                        let mut ob = Obligation::base(
                            &id,
                            &qual,
                            "constructs",
                            Some(&self.file),
                            Some(fn_decl.line),
                            mark(Status::Unknown),
                        );
                        ob.trivially_satisfied = false;
                        ob.assumptions = assumption_list.clone();
                        ob.reason = Some("no_return_path".to_string());
                        obs.push(ob);
                    } else if !fallthrough.is_empty() {
                        let mut all_valid = true;
                        let mut failed: Option<BTreeMap<String, String>> = None;
                        let mut unknown: Option<String> = None;
                        for (out_conds, out_val, _) in fallthrough {
                            let eval_post: UR<VcResult> = (|| {
                                let mut env: BTreeMap<String, SV> = BTreeMap::new();
                                for (pname, pty) in &fn_decl.params {
                                    let ft = fixed_int_type(pty, self.pkg);
                                    env.insert(pname.clone(), sv_num_typed(lin_var(pname), ft));
                                }
                                let previous_pkg = ctx.pkg;
                                let post = match &target {
                                    RetInv::Struct(owner, sd) => {
                                        ctx.pkg = owner;
                                        let SV::Struct { fields } = out_val else {
                                            ctx.pkg = previous_pkg;
                                            return Err(Unknown::new("unsupported-construct"));
                                        };
                                        let mut senv = fields.clone();
                                        senv.insert("self".to_string(), out_val.clone());
                                        let inv = sd.invariant.as_ref().unwrap();
                                        let res = eval_predicate_bool(inv, &senv, &mut ctx);
                                        ctx.pkg = previous_pkg;
                                        res?
                                    }
                                    RetInv::Enum(owner, ed) => {
                                        ctx.pkg = owner;
                                        env.insert("self".to_string(), out_val.clone());
                                        let inv = ed.invariant.as_ref().unwrap();
                                        let res = eval_predicate_bool(inv, &env, &mut ctx);
                                        ctx.pkg = previous_pkg;
                                        res?
                                    }
                                };
                                Ok(check_vc_with(&self.backend, out_conds, post))
                            })();
                            match eval_post {
                                Ok(VcResult::Valid) => {}
                                Ok(VcResult::Invalid(ce)) => {
                                    all_valid = false;
                                    if failed.is_none() {
                                        failed = Some(ce);
                                    }
                                }
                                Ok(VcResult::Unknown(reason)) => {
                                    if unknown.is_none() {
                                        unknown = Some(reason);
                                    }
                                }
                                Err(e) => {
                                    if unknown.is_none() {
                                        unknown = Some(unknown_reason(&e.reason));
                                    }
                                }
                            }
                        }
                        let status = if failed.is_some() {
                            mark(Status::Failed)
                        } else if unknown.is_some() || !all_valid {
                            mark(Status::Unknown)
                        } else {
                            mark(Status::Proven)
                        };
                        let mut ob = Obligation::base(
                            &id,
                            &qual,
                            "constructs",
                            Some(&self.file),
                            Some(fn_decl.line),
                            status,
                        );
                        ob.trivially_satisfied = false;
                        if let Some(ce) = &failed {
                            ob.counterexample = cex_from_map(ce);
                        }
                        ob.assumptions = assumption_list.clone();
                        ob.reason = if failed.is_some() {
                            None
                        } else if unknown.is_some() || !all_valid {
                            Some(unknown.unwrap_or_else(|| "solver-incomplete".to_string()))
                        } else {
                            None
                        };
                        obs.push(ob);
                    }
                }
            }
        }

        obs
    }

    pub fn verify_all_smts(&self) -> Vec<Obligation> {
        let mut seen = BTreeSet::new();
        self.verify_all_smts_with_seen(&mut seen)
    }

    pub(crate) fn verify_all_smts_with_seen(
        &self,
        decl_seen: &mut BTreeSet<String>,
    ) -> Vec<Obligation> {
        let mut out: Vec<Obligation> = Vec::new();
        // A4/A9: public refined/invariant declarations with unsupported or
        // generic predicates are visible failed obligations with structured
        // reasons (error-level for api/export), including imported packages.
        collect_declaration_support_obligations(self.pkg, &self.file, decl_seen, &mut out);
        // Refined/invariant parameter rejection on api boundary.
        for fn_decl in &self.pkg.functions {
            if !fn_decl.api {
                continue;
            }
            for (pname, pty) in &fn_decl.params {
                let mut seen = BTreeSet::new();
                if contains_refined_or_invariant(pty, self.pkg, &mut seen) {
                    let qual = format!("{}.{}", self.pkg.name, fn_decl.name);
                    let mut ob = Obligation::base(
                        &format!("{}#param[{}]", qual, pname),
                        &qual,
                        "refine",
                        Some(&self.file),
                        Some(fn_decl.line),
                        Status::Failed,
                    );
                    ob.trivially_satisfied = false;
                    ob.assumptions = Vec::new();
                    ob.reason = Some(crate::obligation::reason::REFINED_PARAM_REJECTED.to_string());
                    out.push(ob);
                }
            }
        }
        for fn_decl in &self.pkg.functions {
            if fn_decl.ghost {
                continue;
            }
            // D11: generic procedures and procedures whose contract contexts
            // reference generic procedures stay `unknown: generic`; their
            // obligations are emitted once by declaration-support collection.
            if self.pkg.has_generic_contract_context(fn_decl) {
                continue;
            }
            // Verify all implementation procedures so checked-op overflow
            // side conditions are reported even when a procedure has no
            // contract clauses; procedures with no arithmetic and no contract
            // simply produce no obligations.
            out.extend(self.verify_smt_procedure(fn_decl));
        }
        out
    }
}
