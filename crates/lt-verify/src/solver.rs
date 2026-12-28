// Tier 3 (symbolic execution + built-in linear verifier) and shared formula
// utilities used by Tier 4 refinements. Ported from spikes/verify/src/solver.ts.
// Sound but incomplete quantifier-free linear integer solver: DNF +
// Fourier-Motzkin over exact rationals (i128), plus integer counterexample
// search.

use crate::ast::*;
use crate::external::{encode_formula, encode_vc, solve_external, ExternalOutcome, SolverBackend};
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
    Lin {
        c: Frac::from_i64(n),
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
    Num(Lin),
    Bool(F),
    Struct { fields: BTreeMap<String, SV> },
}

fn sv_bool(f: F) -> SV {
    SV::Bool(f)
}
fn sv_num(lin: Lin) -> SV {
    SV::Num(lin)
}

#[derive(Debug, Clone)]
struct Outcome {
    conds: Vec<F>,
    env: BTreeMap<String, SV>,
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
}

struct SymCtx<'a> {
    fns: HashMap<String, &'a FnDecl>,
    structs: HashMap<String, &'a StructDecl>,
    stack: Vec<String>,
    inlining: i32,
    loop_count: i32,
    vcs: Vec<VC>,
}

impl<'a> SymCtx<'a> {
    fn new(pkg: &'a Package) -> Self {
        let mut fns = HashMap::new();
        for f in &pkg.functions {
            fns.insert(f.name.clone(), f);
        }
        let mut structs = HashMap::new();
        for s in &pkg.structs {
            structs.insert(s.name.clone(), s);
        }
        SymCtx {
            fns,
            structs,
            stack: Vec::new(),
            inlining: 50,
            loop_count: 0,
            vcs: Vec::new(),
        }
    }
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
            Stmt::While { body, .. } => collect_modified(body, out),
            _ => {}
        }
    }
}

fn expr_bool_to_f(e: &Expr, env: &BTreeMap<String, SV>, ctx: &mut SymCtx) -> UR<F> {
    let sv = eval_sym(e, env, ctx)?;
    match sv {
        SV::Bool(f) => Ok(f),
        _ => Err(Unknown::new("non_bool_condition")),
    }
}

fn eval_sym(e: &Expr, env: &BTreeMap<String, SV>, ctx: &mut SymCtx) -> UR<SV> {
    match &e.kind {
        ExprKind::Num(v) => Ok(sv_num(lin_num_i(*v))),
        ExprKind::Bool(v) => Ok(sv_bool(f_const(*v))),
        ExprKind::Str(_) => Err(Unknown::new("unsupported: string")),
        ExprKind::Path(parts) => {
            if parts.len() == 1 {
                match env.get(&parts[0]) {
                    Some(v) => Ok(v.clone()),
                    None => Err(Unknown::owned(format!("unbound:{}", parts[0]))),
                }
            } else {
                let mut cur = match env.get(&parts[0]) {
                    Some(v) => v.clone(),
                    None => return Err(Unknown::owned(format!("unbound:{}", parts[0]))),
                };
                for part in &parts[1..] {
                    cur = match cur {
                        SV::Struct { ref fields, .. } => match fields.get(part) {
                            Some(f) => f.clone(),
                            None => return Err(Unknown::owned(format!("unknown_field:{}", part))),
                        },
                        _ => return Err(Unknown::new("non_struct_field")),
                    };
                }
                Ok(cur)
            }
        }
        ExprKind::Un { op, e } => {
            let v = eval_sym(e, env, ctx)?;
            if op == "-" {
                match v {
                    SV::Num(lin) => Ok(sv_num(lin_neg(&lin))),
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
                let lv = eval_sym(l, env, ctx)?;
                let rv = eval_sym(r, env, ctx)?;
                let (lf, rf) = match (lv, rv) {
                    (SV::Bool(lf), SV::Bool(rf)) => (lf, rf),
                    _ => return Err(Unknown::new("logic_on_non_bool")),
                };
                return Ok(sv_bool(if op == "&&" {
                    f_and(vec![lf, rf])
                } else {
                    f_or(vec![lf, rf])
                }));
            }
            let lv = eval_sym(l, env, ctx)?;
            let rv = eval_sym(r, env, ctx)?;
            if matches!(op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=") {
                return match (lv, rv) {
                    (SV::Num(ll), SV::Num(rr)) => Ok(sv_bool(mk_cmp(op, &ll, &rr)?)),
                    _ => Err(Unknown::new("comparison_on_non_num")),
                };
            }
            let (ll, rr) = match (lv, rv) {
                (SV::Num(ll), SV::Num(rr)) => (ll, rr),
                _ => return Err(Unknown::new("arith_on_non_num")),
            };
            match op.as_str() {
                "+" => Ok(sv_num(lin_add(&ll, &rr))),
                "-" => Ok(sv_num(lin_sub(&ll, &rr))),
                "*" => {
                    let lc = lin_const(&ll);
                    let rc = lin_const(&rr);
                    if let Some(c) = lc {
                        return Ok(sv_num(lin_scale(&rr, c)));
                    }
                    if let Some(c) = rc {
                        return Ok(sv_num(lin_scale(&ll, c)));
                    }
                    Err(Unknown::new("nonlinear"))
                }
                "/" => {
                    let lc = lin_const(&ll);
                    let rc = lin_const(&rr);
                    if let (Some(lc), Some(rc)) = (lc, rc) {
                        if rc.is_zero() {
                            return Err(Unknown::new("division_by_zero"));
                        }
                        let q = lc.div(rc);
                        let t = q.n / q.d;
                        return Ok(sv_num(Lin {
                            c: Frac::new(t, 1),
                            t: BTreeMap::new(),
                        }));
                    }
                    let rc = match rc {
                        Some(rc) => rc,
                        None => return Err(Unknown::new("nonlinear")),
                    };
                    if rc.is_zero() {
                        return Err(Unknown::new("division_by_zero"));
                    }
                    let inv = Frac::new(1, 1).div(rc);
                    let scaled = lin_scale(&ll, inv);
                    let integral = scaled.c.d == 1 && scaled.t.values().all(|v| v.d == 1);
                    if !integral {
                        return Err(Unknown::new("division"));
                    }
                    Ok(sv_num(scaled))
                }
                "%" => {
                    let lc = lin_const(&ll);
                    let rc = lin_const(&rr);
                    if let (Some(lc), Some(rc)) = (lc, rc) {
                        if rc.is_zero() {
                            return Err(Unknown::new("division_by_zero"));
                        }
                        let a = lc.n / lc.d;
                        let b = rc.n / rc.d;
                        let rem = if b == 0 { 0 } else { a % b };
                        return Ok(sv_num(Lin {
                            c: Frac::new(rem, 1),
                            t: BTreeMap::new(),
                        }));
                    }
                    Err(Unknown::new("rem"))
                }
                _ => Err(Unknown::owned(format!("binop:{}", op))),
            }
        }
        ExprKind::Call { callee, args } => {
            let parts = match &callee.kind {
                ExprKind::Path(p) => p,
                _ => return Err(Unknown::new("call_of_non_path")),
            };
            if parts.len() != 1 {
                return Err(Unknown::new("qualified_call"));
            }
            let name = &parts[0];
            if ctx.structs.contains_key(name) {
                let mut fields = BTreeMap::new();
                for a in args {
                    match &a.name {
                        Some(fname) => {
                            fields.insert(fname.clone(), eval_sym(&a.e, env, ctx)?);
                        }
                        None => return Err(Unknown::new("positional_struct")),
                    }
                }
                return Ok(SV::Struct { fields });
            }
            let fn_decl = match ctx.fns.get(name) {
                Some(f) => (*f).clone(),
                None => return Err(Unknown::owned(format!("unknown_fn:{}", name))),
            };
            let mut eval_args = Vec::with_capacity(args.len());
            for a in args {
                eval_args.push(eval_sym(&a.e, env, ctx)?);
            }
            inline_call(&fn_decl, eval_args, ctx)
        }
        ExprKind::List(_) | ExprKind::Record(_) | ExprKind::Lambda { .. } | ExprKind::If { .. } => {
            Err(Unknown::new("unsupported_spec_expr"))
        }
    }
}

fn inline_call(fn_decl: &FnDecl, args: Vec<SV>, ctx: &mut SymCtx) -> UR<SV> {
    if ctx.stack.iter().any(|s| s == &fn_decl.name) {
        return Err(Unknown::new("recursion"));
    }
    if ctx.inlining <= 0 {
        return Err(Unknown::new("inlining"));
    }
    ctx.inlining -= 1;
    let result = (|| -> UR<SV> {
        if fn_decl.params.len() != args.len() {
            return Err(Unknown::new("arity"));
        }
        let mut fenv = BTreeMap::new();
        for (i, (pname, _)) in fn_decl.params.iter().enumerate() {
            fenv.insert(pname.clone(), args[i].clone());
        }
        let mut pre = Vec::new();
        for c in &fn_decl.clauses {
            if c.kind == ClauseKind::Requires {
                pre.push(expr_bool_to_f(&c.e, &fenv, ctx)?);
            }
        }
        ctx.stack.push(fn_decl.name.clone());
        let outs_res = exec_block(&fn_decl.body, pre, fenv, ctx);
        ctx.stack.pop();
        let outs = outs_res?;
        let res = finish_outcomes(&outs);
        if res.len() != 1 {
            return Err(Unknown::new("inlining"));
        }
        Ok(res[0].1.clone())
    })();
    ctx.inlining += 1;
    result
}

fn finish_outcomes(outs: &[Outcome]) -> Vec<(Vec<F>, SV)> {
    let mut res = Vec::new();
    for o in outs {
        if o.done {
            if let Some(v) = &o.ret {
                res.push((o.conds.clone(), v.clone()));
            }
        } else if let Some(v) = &o.last {
            res.push((o.conds.clone(), v.clone()));
        }
    }
    res
}

fn exec_block(
    stmts: &[Stmt],
    conds: Vec<F>,
    env: BTreeMap<String, SV>,
    ctx: &mut SymCtx,
) -> UR<Vec<Outcome>> {
    let mut outs = vec![Outcome {
        conds,
        env,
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
            next.extend(exec_stmt(s, o, ctx)?);
        }
        outs = next;
    }
    Ok(outs)
}

fn exec_stmt(s: &Stmt, o: Outcome, ctx: &mut SymCtx) -> UR<Vec<Outcome>> {
    match s {
        Stmt::Let { name, e, .. } => {
            let v = eval_sym(e, &o.env, ctx)?;
            let mut o = o;
            o.env.insert(name.clone(), v.clone());
            o.last = Some(v);
            Ok(vec![o])
        }
        Stmt::Assign { name, e } => {
            let v = eval_sym(e, &o.env, ctx)?;
            let mut o = o;
            o.env.insert(name.clone(), v.clone());
            o.last = Some(v);
            Ok(vec![o])
        }
        Stmt::Expr(e) => {
            let v = eval_sym(e, &o.env, ctx)?;
            let mut o = o;
            o.last = Some(v);
            Ok(vec![o])
        }
        Stmt::Assume(e) => {
            let f = expr_bool_to_f(e, &o.env, ctx)?;
            let mut o = o;
            o.conds.push(f);
            Ok(vec![o])
        }
        Stmt::Return(e) => {
            let v = match e {
                Some(expr) => eval_sym(expr, &o.env, ctx)?,
                None => sv_num(lin_num_i(0)),
            };
            let mut o = o;
            o.done = true;
            o.ret = Some(v.clone());
            o.last = Some(v);
            Ok(vec![o])
        }
        Stmt::If {
            cond,
            then_body,
            else_body,
        } => {
            let cond_f = expr_bool_to_f(cond, &o.env, ctx)?;
            let mut then_conds = o.conds.clone();
            then_conds.push(cond_f.clone());
            let then_outs = exec_block(then_body, then_conds, o.env.clone(), ctx)?;
            let else_outs = match else_body {
                Some(els) => {
                    let mut else_conds = o.conds.clone();
                    else_conds.push(f_not(cond_f));
                    exec_block(els, else_conds, o.env.clone(), ctx)?
                }
                None => {
                    let mut else_conds = o.conds.clone();
                    else_conds.push(f_not(cond_f));
                    vec![Outcome {
                        conds: else_conds,
                        env: o.env.clone(),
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
            let inv = expr_bool_to_f(inv_expr, &o.env, ctx)?;
            let _cond_f = expr_bool_to_f(cond, &o.env, ctx)?;
            ctx.loop_count += 1;
            let loop_ord = ctx.loop_count;
            let loop_line = *line;
            ctx.vcs.push(VC {
                kind: "loop_entry".to_string(),
                conds: o.conds.clone(),
                post: inv.clone(),
                id_suffix: Some(format!("#loop[{}].entry", loop_line)),
            });
            let mut modified = BTreeSet::new();
            collect_modified(body, &mut modified);
            let mut env_h = o.env.clone();
            for name in &modified {
                if env_h.contains_key(name) {
                    let v = sv_num(lin_var(&format!(
                        "__loop_{}_{}_{}",
                        loop_line, loop_ord, name
                    )));
                    env_h.insert(name.clone(), v);
                }
            }
            let inv_h = expr_bool_to_f(inv_expr, &env_h, ctx)?;
            let cond_h = expr_bool_to_f(cond, &env_h, ctx)?;
            let mut body_conds = o.conds.clone();
            body_conds.push(inv_h.clone());
            body_conds.push(cond_h.clone());
            let body_outs = exec_block(body, body_conds, env_h.clone(), ctx)?;
            let mut return_outs: Vec<Outcome> = Vec::new();
            for bo in body_outs {
                let inv_after = expr_bool_to_f(inv_expr, &bo.env, ctx)?;
                ctx.vcs.push(VC {
                    kind: "loop_preserve".to_string(),
                    conds: bo.conds.clone(),
                    post: inv_after,
                    id_suffix: Some(format!("#loop[{}].preserve", loop_line)),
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
                last: None,
                done: false,
                ret: None,
            };
            ctx.vcs.push(VC {
                kind: "loop_exit".to_string(),
                conds: exit_conds,
                post: inv_h,
                id_suffix: Some(format!("#loop[{}].exit", loop_line)),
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

fn eval_constraint(c: &Constraint, asn: &BTreeMap<String, i64>) -> bool {
    let mut lhs = 0.0f64;
    for (k, v) in &c.coeffs {
        let x = asn.get(k).copied().unwrap_or(0) as f64;
        lhs += v.to_f64() * x;
    }
    lhs <= c.rhs.to_f64() + 1e-9
}

fn find_assignment(cs: &[Constraint], vars: &[String]) -> Option<BTreeMap<String, i64>> {
    let dom: [i64; 11] = [-8, -5, -3, -2, -1, 0, 1, 2, 3, 5, 8];
    let n = vars.len();
    let mut limit = 30000i64;
    if n == 0 {
        let empty = BTreeMap::new();
        return if cs.iter().all(|c| eval_constraint(c, &empty)) {
            Some(empty)
        } else {
            None
        };
    }
    let mut idx = vec![0usize; n];
    let mut asn: BTreeMap<String, i64> = BTreeMap::new();
    while limit > 0 {
        limit -= 1;
        for i in 0..n {
            asn.insert(vars[i].clone(), dom[idx[i]]);
        }
        let mut ok = true;
        for c in cs {
            if !eval_constraint(c, &asn) {
                ok = false;
                break;
            }
        }
        if ok {
            return Some(asn);
        }
        let mut i = 0usize;
        while i < n {
            idx[i] += 1;
            if idx[i] < dom.len() {
                break;
            }
            idx[i] = 0;
            i += 1;
        }
        if i == n {
            break;
        }
    }
    let mut seed: i64 = 12345;
    let mut rnd = || -> i64 {
        seed = (seed.wrapping_mul(1103515245).wrapping_add(12345)) & 0x7fffffff;
        seed
    };
    let mut asn2: BTreeMap<String, i64> = BTreeMap::new();
    for _ in 0..2000 {
        for v in vars {
            asn2.insert(v.clone(), (rnd() % 41) - 20);
        }
        if cs.iter().all(|c| eval_constraint(c, &asn2)) {
            return Some(asn2);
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

pub fn is_refined_type_name(ty: &TypeExpr, pkg: &Package) -> bool {
    if ty.name == "Option" || ty.name == "Result" || !ty.args.is_empty() {
        return false;
    }
    pkg.refines.iter().any(|r| r.name == ty.name)
}

pub fn contains_refined_or_invariant(
    ty: &TypeExpr,
    pkg: &Package,
    seen: &mut BTreeSet<String>,
) -> bool {
    if pkg.refines.iter().any(|r| r.name == ty.name) {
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
        for (pname, _) in &fn_decl.params {
            param_env.insert(pname.clone(), sv_num(lin_var(pname)));
        }
        let mut param_pre: Vec<F> = Vec::new();
        let mut assume_pre: Vec<F> = Vec::new();
        let pre_setup: UR<()> = (|| {
            for (pname, pty) in &fn_decl.params {
                if let Some(ref_decl) = self.pkg.find_refine(&pty.name) {
                    let mut env_ref = param_env.clone();
                    let self_val = param_env.get(pname).cloned().unwrap();
                    env_ref.insert("self".to_string(), self_val);
                    let f = expr_bool_to_f(&ref_decl.predicate, &env_ref, &mut ctx0)?;
                    param_pre.push(f);
                }
            }
            for c in &assumes {
                assume_pre.push(expr_bool_to_f(&c.e, &param_env, &mut ctx0)?);
            }
            Ok(())
        })();
        if let Err(e) = pre_setup {
            let reason = format!("unknown: {}", e.reason);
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
                let _ = expr_bool_to_f(&c.e, &param_env, &mut ctx0)?;
                let mut all_pre: Vec<F> = Vec::new();
                all_pre.extend(param_pre.clone());
                all_pre.extend(assume_pre.clone());
                for r in &requires {
                    all_pre.push(expr_bool_to_f(&r.e, &param_env, &mut ctx0)?);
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
                    ob.reason = Some(format!("unknown: {}", e.reason));
                    obs.push(ob);
                }
            }
        }

        // Body symbolic execution.
        let body_res: UR<(SymCtx, Vec<(Vec<F>, SV)>)> = (|| {
            let mut ctx = self.sym_ctx();
            let mut env: BTreeMap<String, SV> = BTreeMap::new();
            for (pname, _) in &fn_decl.params {
                env.insert(pname.clone(), sv_num(lin_var(pname)));
            }
            let mut pre: Vec<F> = Vec::new();
            pre.extend(param_pre.clone());
            pre.extend(assume_pre.clone());
            for r in &requires {
                pre.push(expr_bool_to_f(&r.e, &env, &mut ctx)?);
            }
            let outs = exec_block(&fn_decl.body, pre, env, &mut ctx)?;
            let fin = finish_outcomes(&outs);
            Ok((ctx, fin))
        })();
        let (mut ctx, outcomes) = match body_res {
            Ok((ctx, outs)) => (ctx, outs),
            Err(e) => {
                let reason = format!("unknown: {}", e.reason);
                for (i, _) in ensures.iter().enumerate() {
                    let mut ob = Obligation::base(
                        &format!("{}#ensures[{}]", qual, i),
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
        };

        for (idx, c) in ensures.iter().enumerate() {
            let id = format!("{}#ensures[{}]", qual, idx);
            let mut all_valid = true;
            let mut any_failed: Option<BTreeMap<String, String>> = None;
            let mut any_unknown: Option<String> = None;
            let trivial = is_syntactically_true(&c.e);
            for (out_conds, out_val) in &outcomes {
                let eval_post: UR<VcResult> = (|| {
                    let mut env: BTreeMap<String, SV> = BTreeMap::new();
                    for (pname, _) in &fn_decl.params {
                        env.insert(pname.clone(), sv_num(lin_var(pname)));
                    }
                    env.insert("out".to_string(), out_val.clone());
                    let post = expr_bool_to_f(&c.e, &env, &mut ctx)?;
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
                    Err(_) => {
                        if any_unknown.is_none() {
                            any_unknown = Some("solver-incomplete".to_string());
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
                let ref_decl = self.pkg.find_refine(&ret.name).unwrap().clone();
                let id = format!("{}#refine[ret]", qual);
                if outcomes.is_empty() {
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
                    for (out_conds, out_val) in &outcomes {
                        let eval_post: UR<VcResult> = (|| {
                            let mut env: BTreeMap<String, SV> = BTreeMap::new();
                            for (pname, _) in &fn_decl.params {
                                env.insert(pname.clone(), sv_num(lin_var(pname)));
                            }
                            env.insert("self".to_string(), out_val.clone());
                            let post = expr_bool_to_f(&ref_decl.predicate, &env, &mut ctx)?;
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
                            Err(_) => {
                                if unknown.is_none() {
                                    unknown = Some("solver-incomplete".to_string());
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

        obs
    }

    pub fn verify_all_smts(&self) -> Vec<Obligation> {
        let mut out: Vec<Obligation> = Vec::new();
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
                    ob.reason = Some("refined_param_rejected".to_string());
                    out.push(ob);
                }
            }
        }
        for fn_decl in &self.pkg.functions {
            if fn_decl.ghost {
                continue;
            }
            let ret_refined = fn_decl
                .ret
                .as_ref()
                .map(|r| is_refined_type_name(r, self.pkg))
                .unwrap_or(false);
            let param_bad = fn_decl.params.iter().any(|(_, pty)| {
                let mut seen = BTreeSet::new();
                contains_refined_or_invariant(pty, self.pkg, &mut seen)
            });
            let has_spec = !fn_decl.clauses.is_empty() || ret_refined || param_bad;
            if !has_spec {
                continue;
            }
            out.extend(self.verify_smt_procedure(fn_decl));
        }
        out
    }
}
