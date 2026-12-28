// Values and deterministic interpreter ported from spikes/verify/src/runtime.ts.

use crate::ast::*;
use crate::json::{quote, Json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Clone)]
pub enum Val {
    Int(i64),
    Bool(bool),
    Str(String),
    Unit,
    List(Vec<Val>),
    Struct {
        ty: String,
        fields: BTreeMap<String, Val>,
    },
    Variant {
        ty: String,
        variant: String,
        payload: Vec<Val>,
    },
    Fn(FnVal),
}

#[derive(Debug, Clone)]
pub struct FnVal {
    pub params: Vec<String>,
    pub body: LambdaBody,
    pub env: Env,
}

pub fn int(v: i64) -> Val {
    Val::Int(v)
}
pub fn bool_(v: bool) -> Val {
    Val::Bool(v)
}
pub fn str_(v: &str) -> Val {
    Val::Str(v.to_string())
}
pub fn unit() -> Val {
    Val::Unit
}
pub fn some(v: Val) -> Val {
    Val::Variant {
        ty: "Option".to_string(),
        variant: "Some".to_string(),
        payload: vec![v],
    }
}
pub fn none() -> Val {
    Val::Variant {
        ty: "Option".to_string(),
        variant: "None".to_string(),
        payload: Vec::new(),
    }
}
pub fn ok(v: Val) -> Val {
    Val::Variant {
        ty: "Result".to_string(),
        variant: "Ok".to_string(),
        payload: vec![v],
    }
}
pub fn err(v: Val) -> Val {
    Val::Variant {
        ty: "Result".to_string(),
        variant: "Err".to_string(),
        payload: vec![v],
    }
}

pub fn pretty(v: &Val) -> String {
    match v {
        Val::Int(v) => v.to_string(),
        Val::Bool(b) => b.to_string(),
        Val::Str(s) => quote(s),
        Val::Unit => "()".to_string(),
        Val::List(items) => {
            let parts: Vec<String> = items.iter().map(pretty).collect();
            format!("[{}]", parts.join(", "))
        }
        Val::Struct { ty, fields } => {
            let parts: Vec<String> = fields
                .iter()
                .map(|(k, x)| format!("{}: {}", k, pretty(x)))
                .collect();
            format!("{}({})", ty, parts.join(", "))
        }
        Val::Variant {
            ty,
            variant,
            payload,
        } => {
            if payload.is_empty() {
                format!("{}.{}", ty, variant)
            } else {
                let parts: Vec<String> = payload.iter().map(pretty).collect();
                format!("{}.{}({})", ty, variant, parts.join(", "))
            }
        }
        Val::Fn(_) => "<fn>".to_string(),
    }
}

pub fn canonical(v: &Val) -> String {
    match v {
        Val::Int(v) => format!("i:{}", v),
        Val::Bool(b) => format!("b:{}", b),
        Val::Str(s) => format!("s:{}", quote(s)),
        Val::Unit => "u".to_string(),
        Val::List(items) => {
            let parts: Vec<String> = items.iter().map(canonical).collect();
            format!("[{}]", parts.join(","))
        }
        Val::Struct { ty, fields } => {
            let parts: Vec<String> = fields
                .iter()
                .map(|(k, x)| format!("{}={}", k, canonical(x)))
                .collect();
            format!("{{{}:{}}}", ty, parts.join(","))
        }
        Val::Variant {
            ty,
            variant,
            payload,
        } => {
            let parts: Vec<String> = payload.iter().map(canonical).collect();
            format!("{}.{}({})", ty, variant, parts.join(","))
        }
        Val::Fn(_) => "<fn>".to_string(),
    }
}

pub fn val_eq(a: &Val, b: &Val) -> bool {
    canonical(a) == canonical(b)
}

pub fn value_to_json(v: &Val) -> Json {
    match v {
        Val::Int(v) => Json::Str(v.to_string()),
        Val::Bool(b) => Json::Bool(*b),
        Val::Str(s) => Json::Str(s.clone()),
        Val::Unit => Json::Null,
        Val::List(items) => Json::Arr(items.iter().map(value_to_json).collect()),
        Val::Struct { fields, .. } => Json::Obj(
            fields
                .iter()
                .map(|(k, x)| (k.clone(), value_to_json(x)))
                .collect(),
        ),
        Val::Variant {
            ty,
            variant,
            payload,
        } => {
            if ty == "Option" && variant == "None" {
                return Json::Null;
            }
            if ty == "Option" && variant == "Some" {
                return value_to_json(&payload[0]);
            }
            if ty == "Result" && variant == "Ok" {
                return value_to_json(&payload[0]);
            }
            if ty == "Result" && variant == "Err" {
                return Json::Obj(vec![("Err".to_string(), value_to_json(&payload[0]))]);
            }
            if payload.is_empty() {
                return Json::Str(format!("{}.{}", ty, variant));
            }
            Json::Obj(vec![(
                variant.clone(),
                Json::Arr(payload.iter().map(value_to_json).collect()),
            )])
        }
        Val::Fn(_) => Json::Str("<fn>".to_string()),
    }
}

#[derive(Debug, Clone)]
pub struct Binding {
    pub v: Val,
    pub mutable: bool,
}

#[derive(Debug, Clone)]
pub struct Env {
    pub scopes: Vec<HashMap<String, Binding>>,
}

impl Env {
    pub fn new() -> Self {
        Env {
            scopes: vec![HashMap::new()],
        }
    }
    pub fn from_parent(parent: &Env) -> Self {
        Env {
            scopes: parent.scopes.clone(),
        }
    }
    pub fn push(&mut self) {
        self.scopes.push(HashMap::new());
    }
    pub fn pop(&mut self) {
        self.scopes.pop();
    }
    pub fn declare(&mut self, name: &str, v: Val, mutable: bool) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), Binding { v, mutable });
        }
    }
    pub fn has(&self, name: &str) -> bool {
        self.scopes.iter().rev().any(|s| s.contains_key(name))
    }
    pub fn get(&self, name: &str) -> Option<Val> {
        for s in self.scopes.iter().rev() {
            if let Some(b) = s.get(name) {
                return Some(b.v.clone());
            }
        }
        None
    }
    pub fn assign(&mut self, name: &str, v: Val) -> Result<(), String> {
        for s in self.scopes.iter_mut().rev() {
            if let Some(b) = s.get_mut(name) {
                if !b.mutable {
                    return Err(format!("cannot assign to immutable local '{}'", name));
                }
                b.v = v;
                return Ok(());
            }
        }
        Err(format!("unknown local '{}'", name))
    }
}

impl Default for Env {
    fn default() -> Self {
        Env::new()
    }
}

pub type EvalResult<T> = Result<T, String>;

pub fn eval_err(msg: impl Into<String>) -> String {
    msg.into()
}

pub struct CallCtx {
    pub fuel: i64,
    pub depth: i64,
    pub stack: Vec<String>,
}

pub fn new_ctx(fuel: i64) -> CallCtx {
    CallCtx {
        fuel,
        depth: 0,
        stack: Vec::new(),
    }
}

impl Default for CallCtx {
    fn default() -> Self {
        new_ctx(200000)
    }
}

pub fn snake(name: &str) -> String {
    // Port of: replace(/([a-z0-9])([A-Z])/g,"$1_$2")
    //          .replace(/[^A-Za-z0-9]+/g,"_").toLowerCase()
    let chars: Vec<char> = name.chars().collect();
    let mut first = String::new();
    for i in 0..chars.len() {
        let c = chars[i];
        first.push(c);
        if i + 1 < chars.len() {
            let n = chars[i + 1];
            let prev = c;
            if (prev.is_ascii_lowercase() || prev.is_ascii_digit()) && n.is_ascii_uppercase() {
                first.push('_');
            }
        }
    }
    let mut out = String::new();
    let mut in_sep = false;
    for c in first.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            in_sep = false;
        } else if !in_sep {
            out.push('_');
            in_sep = true;
        }
    }
    out
}

pub struct Runtime<'a> {
    pub pkg: &'a Package,
    pub collecting: bool,
    pub called: BTreeSet<String>,
}

impl<'a> Runtime<'a> {
    pub fn new(pkg: &'a Package) -> Self {
        Runtime {
            pkg,
            collecting: false,
            called: BTreeSet::new(),
        }
    }

    pub fn call_fn(&mut self, name: &str, args: Vec<Val>, ctx: &mut CallCtx) -> EvalResult<Val> {
        let fn_decl = self
            .pkg
            .find_fn(name)
            .cloned()
            .ok_or_else(|| format!("unknown function '{}'", name))?;
        if !fn_decl.ghost && self.collecting {
            self.called.insert(format!("{}.{}", self.pkg.name, name));
        }
        if ctx.stack.iter().any(|s| s == name) && ctx.depth > 64 {
            return Err(format!("recursion depth exceeded in '{}'", name));
        }
        ctx.depth += 1;
        if ctx.depth > 128 {
            ctx.depth -= 1;
            return Err("call depth exceeded".to_string());
        }
        if fn_decl.params.len() != args.len() {
            ctx.depth -= 1;
            return Err(format!(
                "'{}' expects {} args, got {}",
                name,
                fn_decl.params.len(),
                args.len()
            ));
        }
        let mut env = Env::new();
        for (i, (pname, _)) in fn_decl.params.iter().enumerate() {
            env.declare(pname, args[i].clone(), false);
        }
        ctx.stack.push(name.to_string());
        let result = eval_stmts(&fn_decl.body, &mut env, self, ctx);
        ctx.stack.pop();
        ctx.depth -= 1;
        result.map(|r| r.v)
    }

    pub fn check_refined(
        &mut self,
        type_name: &str,
        args: Vec<Val>,
        ctx: &mut CallCtx,
    ) -> EvalResult<Val> {
        let ref_decl = self
            .pkg
            .find_refine(type_name)
            .cloned()
            .ok_or_else(|| format!("unknown refined type '{}'", type_name))?;
        if args.len() != 1 {
            return Err(format!("check_{} takes 1 arg", snake(type_name)));
        }
        let mut env = Env::new();
        env.declare("self", args[0].clone(), false);
        let okv = eval_expr(&ref_decl.predicate, &env, self, ctx)?;
        match okv {
            Val::Bool(true) => Ok(some(args[0].clone())),
            Val::Bool(false) => Ok(none()),
            _ => Err("refinement predicate is not Bool".to_string()),
        }
    }
}

pub fn eval_expr(e: &Expr, env: &Env, rt: &mut Runtime, ctx: &mut CallCtx) -> EvalResult<Val> {
    match &e.kind {
        ExprKind::Num(v) => Ok(int(*v)),
        ExprKind::Bool(b) => Ok(bool_(*b)),
        ExprKind::Str(s) => Ok(str_(s)),
        ExprKind::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for x in items {
                out.push(eval_expr(x, env, rt, ctx)?);
            }
            Ok(Val::List(out))
        }
        ExprKind::Record(fields) => {
            let mut map = BTreeMap::new();
            for (k, x) in fields {
                map.insert(k.clone(), eval_expr(x, env, rt, ctx)?);
            }
            Ok(Val::Struct {
                ty: "Record".to_string(),
                fields: map,
            })
        }
        ExprKind::Path(parts) => eval_path(parts, env, rt, ctx),
        ExprKind::Lambda { params, body } => Ok(Val::Fn(FnVal {
            params: params.clone(),
            body: body.clone(),
            env: Env::from_parent(env),
        })),
        ExprKind::Call { callee, args } => eval_call(callee, args, env, rt, ctx),
        ExprKind::Un { op, e } => {
            let v = eval_expr(e, env, rt, ctx)?;
            if op == "!" {
                match v {
                    Val::Bool(b) => Ok(bool_(!b)),
                    _ => Err("! expects Bool".to_string()),
                }
            } else {
                match v {
                    Val::Int(n) => Ok(int(n.wrapping_neg())),
                    _ => Err("unary - expects Int".to_string()),
                }
            }
        }
        ExprKind::Bin { op, l, r } => eval_bin(op, l, r, env, rt, ctx),
        ExprKind::If {
            cond,
            then_body,
            else_body,
        } => {
            let c = eval_expr(cond, env, rt, ctx)?;
            match c {
                Val::Bool(true) => eval_block_value(then_body, env, rt, ctx),
                Val::Bool(false) => {
                    if let Some(els) = else_body {
                        eval_block_value(els, env, rt, ctx)
                    } else {
                        Ok(unit())
                    }
                }
                _ => Err("if condition is not Bool".to_string()),
            }
        }
    }
}

fn eval_path(parts: &[String], env: &Env, rt: &mut Runtime, ctx: &mut CallCtx) -> EvalResult<Val> {
    if parts.len() == 1 {
        let name = &parts[0];
        if let Some(local) = env.get(name) {
            return Ok(local);
        }
        if name == "None" {
            return Ok(none());
        }
        if name == "true" {
            return Ok(bool_(true));
        }
        if name == "false" {
            return Ok(bool_(false));
        }
        return Err(format!("unknown identifier '{}'", name));
    }
    if let Some(first) = env.get(&parts[0]) {
        let mut cur = first;
        for part in &parts[1..] {
            match cur {
                Val::Struct { ty, fields } => match fields.get(part) {
                    Some(v) => cur = v.clone(),
                    None => return Err(format!("no field '{}' on {}", part, ty)),
                },
                other => {
                    let k = match other {
                        Val::Int(_) => "int",
                        Val::Bool(_) => "bool",
                        Val::Str(_) => "str",
                        Val::Unit => "unit",
                        Val::List(_) => "list",
                        Val::Fn(_) => "fn",
                        Val::Variant { .. } => "variant",
                        Val::Struct { .. } => "struct",
                    };
                    return Err(format!("cannot access .{} on {}", part, k));
                }
            }
        }
        return Ok(cur);
    }
    if parts.len() == 2 {
        return Ok(Val::Variant {
            ty: parts[0].clone(),
            variant: parts[1].clone(),
            payload: Vec::new(),
        });
    }
    let _ = (rt, ctx);
    Err(format!("unknown path '{}'", parts.join(".")))
}

fn eval_call(
    callee: &Expr,
    call_args: &[CallArg],
    env: &Env,
    rt: &mut Runtime,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    let mut args: Vec<Val> = Vec::new();
    for a in call_args {
        if a.name.is_none() {
            args.push(eval_expr(&a.e, env, rt, ctx)?);
        }
    }
    if let ExprKind::Path(parts) = &callee.kind {
        // receiver method: base.final(...)
        if parts.len() == 2 && env.has(&parts[0]) {
            let base = env.get(&parts[0]).unwrap();
            let method = &parts[1];
            if method == "len" && args.is_empty() {
                return match base {
                    Val::List(items) => Ok(int(items.len() as i64)),
                    Val::Str(s) => Ok(int(s.chars().count() as i64)),
                    _ => Err("len() expects List or Utf8".to_string()),
                };
            }
            return Err(format!("unknown method '{}'", method));
        }
        // qualified method chain: s.field.len()
        if parts.len() > 2 && env.has(&parts[0]) {
            let mut cur = env.get(&parts[0]).unwrap();
            for part in &parts[1..parts.len() - 1] {
                match cur {
                    Val::Struct { fields, .. } => match fields.get(part) {
                        Some(v) => cur = v.clone(),
                        None => return Err("bad receiver chain".to_string()),
                    },
                    _ => return Err("bad receiver chain".to_string()),
                }
            }
            let method = &parts[parts.len() - 1];
            if method == "len" && args.is_empty() {
                if let Val::List(items) = cur {
                    return Ok(int(items.len() as i64));
                }
            }
            return Err(format!("unknown method '{}'", method));
        }
        let name = parts.join(".");
        if name == "Some" || name == "Ok" || name == "Err" {
            if args.len() != 1 {
                return Err(format!("{} expects 1 arg", name));
            }
            let a = args[0].clone();
            return Ok(if name == "Some" {
                some(a)
            } else if name == "Ok" {
                ok(a)
            } else {
                err(a)
            });
        }
        if parts.len() == 2 {
            let ty = &parts[0];
            let variant = &parts[1];
            if rt.pkg.find_enum(ty).is_some() || ty == "Option" || ty == "Result" {
                return Ok(Val::Variant {
                    ty: ty.clone(),
                    variant: variant.clone(),
                    payload: args,
                });
            }
        }
        if parts.len() == 1 {
            let nm = parts[0].clone();
            if let Some(struct_decl) = rt.pkg.find_struct(&nm).cloned() {
                let mut fields = BTreeMap::new();
                for a in call_args {
                    match &a.name {
                        Some(key) => {
                            fields.insert(key.clone(), eval_expr(&a.e, env, rt, ctx)?);
                        }
                        None => {
                            return Err(format!("struct {} needs named args", nm));
                        }
                    }
                }
                for (fname, _) in &struct_decl.fields {
                    if !fields.contains_key(fname) {
                        return Err(format!("missing field '{}' in {}", fname, nm));
                    }
                }
                return Ok(Val::Struct { ty: nm, fields });
            }
            if nm == "abs" {
                if args.len() != 1 {
                    return Err("abs expects Int".to_string());
                }
                if let Val::Int(v) = args[0] {
                    return Ok(int(v.wrapping_abs()));
                }
                return Err("abs expects Int".to_string());
            }
            if nm == "min" || nm == "max" {
                if args.len() != 2 {
                    return Err(format!("{} expects two Ints", nm));
                }
                match (&args[0], &args[1]) {
                    (Val::Int(a), Val::Int(b)) => {
                        return Ok(int(if nm == "min" {
                            (*a).min(*b)
                        } else {
                            (*a).max(*b)
                        }))
                    }
                    _ => return Err(format!("{} expects two Ints", nm)),
                }
            }
            // Generated check_<type> refinement constructor
            let ref_match = rt
                .pkg
                .refines
                .iter()
                .find(|r| format!("check_{}", snake(&r.name)) == nm)
                .map(|r| r.name.clone());
            if let Some(ref_name) = ref_match {
                return rt.check_refined(&ref_name, args, ctx);
            }
            // Generated check_<type> constructor for invariant enums
            let enum_match = rt
                .pkg
                .enums
                .iter()
                .find(|e| format!("check_{}", snake(&e.name)) == nm)
                .cloned();
            if let Some(en) = enum_match {
                if args.len() != 1 {
                    return Err(format!("check_{} arity mismatch", snake(&en.name)));
                }
                if en.invariant.is_none() {
                    return Ok(some(args[0].clone()));
                }
                let inv = en.invariant.clone().unwrap();
                let mut env2 = Env::new();
                env2.declare("self", args[0].clone(), false);
                let r = eval_expr(&inv, &env2, rt, ctx)?;
                return match r {
                    Val::Bool(true) => Ok(some(args[0].clone())),
                    Val::Bool(false) => Ok(none()),
                    _ => Err("enum invariant is not Bool".to_string()),
                };
            }
            // Generated check_<type> constructor for invariant structs
            let struct_match = rt
                .pkg
                .structs
                .iter()
                .find(|s| format!("check_{}", snake(&s.name)) == nm)
                .cloned();
            if let Some(sd) = struct_match {
                let mut fields = BTreeMap::new();
                for (i, (fname, _)) in sd.fields.iter().enumerate() {
                    if i >= args.len() {
                        return Err(format!("check_{} arity mismatch", snake(&sd.name)));
                    }
                    fields.insert(fname.clone(), args[i].clone());
                }
                let sv = Val::Struct {
                    ty: sd.name.clone(),
                    fields: fields.clone(),
                };
                let inv = match &sd.invariant {
                    Some(inv) => inv.clone(),
                    None => return Ok(some(sv)),
                };
                let mut env2 = Env::new();
                for (k, v) in &fields {
                    env2.declare(k, v.clone(), false);
                }
                env2.declare("self", sv.clone(), false);
                let r = eval_expr(&inv, &env2, rt, ctx)?;
                return match r {
                    Val::Bool(true) => Ok(some(sv)),
                    Val::Bool(false) => Ok(none()),
                    _ => Err("struct invariant is not Bool".to_string()),
                };
            }
            return rt.call_fn(&nm, args, ctx);
        }
    }
    let fn_val = eval_expr(callee, env, rt, ctx)?;
    match fn_val {
        Val::Fn(f) => call_lambda(&f, args, rt, ctx),
        _ => Err("callee is not callable".to_string()),
    }
}

pub fn call_lambda(
    f: &FnVal,
    args: Vec<Val>,
    rt: &mut Runtime,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    if args.len() != f.params.len() {
        return Err(format!(
            "lambda expects {} args, got {}",
            f.params.len(),
            args.len()
        ));
    }
    let mut env = Env::from_parent(&f.env);
    for (i, p) in f.params.iter().enumerate() {
        env.declare(p, args[i].clone(), false);
    }
    ctx.depth += 1;
    if ctx.depth > 128 {
        ctx.depth -= 1;
        return Err("call depth exceeded".to_string());
    }
    let result = match &f.body {
        LambdaBody::Block(stmts) => eval_stmts(stmts, &mut env, rt, ctx).map(|r| r.v),
        LambdaBody::Expr(e) => eval_expr(e, &env, rt, ctx),
    };
    ctx.depth -= 1;
    result
}

fn eval_bin(
    op: &str,
    l: &Expr,
    r: &Expr,
    env: &Env,
    rt: &mut Runtime,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    if op == "&&" {
        let lv = eval_expr(l, env, rt, ctx)?;
        match lv {
            Val::Bool(false) => return Ok(bool_(false)),
            Val::Bool(true) => {}
            _ => return Err("&& expects Bool".to_string()),
        }
        let rv = eval_expr(r, env, rt, ctx)?;
        return match rv {
            Val::Bool(_) => Ok(rv),
            _ => Err("&& expects Bool".to_string()),
        };
    }
    if op == "||" {
        let lv = eval_expr(l, env, rt, ctx)?;
        match lv {
            Val::Bool(true) => return Ok(bool_(true)),
            Val::Bool(false) => {}
            _ => return Err("|| expects Bool".to_string()),
        }
        let rv = eval_expr(r, env, rt, ctx)?;
        return match rv {
            Val::Bool(_) => Ok(rv),
            _ => Err("|| expects Bool".to_string()),
        };
    }
    let lv = eval_expr(l, env, rt, ctx)?;
    let rv = eval_expr(r, env, rt, ctx)?;
    match op {
        "==" => Ok(bool_(val_eq(&lv, &rv))),
        "!=" => Ok(bool_(!val_eq(&lv, &rv))),
        "<" | "<=" | ">" | ">=" => match (&lv, &rv) {
            (Val::Int(a), Val::Int(b)) => {
                let ok = match op {
                    "<" => a < b,
                    "<=" => a <= b,
                    ">" => a > b,
                    ">=" => a >= b,
                    _ => false,
                };
                Ok(bool_(ok))
            }
            _ => Err("comparison expects Int".to_string()),
        },
        "+" | "-" | "*" | "/" | "%" => {
            if let (Val::Str(a), Val::Str(b), "+") = (&lv, &rv, op) {
                return Ok(Val::Str(format!("{}{}", a, b)));
            }
            match (&lv, &rv) {
                (Val::Int(a), Val::Int(b)) => {
                    if (op == "/" || op == "%") && *b == 0 {
                        return Err("division by zero".to_string());
                    }
                    let v = match op {
                        "+" => a.wrapping_add(*b),
                        "-" => a.wrapping_sub(*b),
                        "*" => a.wrapping_mul(*b),
                        "/" => a.checked_div(*b).unwrap_or(i64::MIN),
                        "%" => a.checked_rem(*b).unwrap_or(0),
                        _ => unreachable!(),
                    };
                    Ok(int(v))
                }
                _ => Err(format!("{} expects Ints", op)),
            }
        }
        _ => Err(format!("unknown operator {}", op)),
    }
}

pub struct ExecResult {
    pub ret: bool,
    pub v: Val,
}

pub fn eval_stmts(
    stmts: &[Stmt],
    env: &mut Env,
    rt: &mut Runtime,
    ctx: &mut CallCtx,
) -> EvalResult<ExecResult> {
    let mut last = unit();
    for s in stmts {
        ctx.fuel -= 1;
        if ctx.fuel <= 0 {
            return Err("fuel exhausted".to_string());
        }
        match s {
            Stmt::Let {
                name, mutable, e, ..
            } => {
                let v = eval_expr(e, env, rt, ctx)?;
                env.declare(name, v.clone(), *mutable);
                last = v;
            }
            Stmt::Assign { name, e } => {
                let v = eval_expr(e, env, rt, ctx)?;
                env.assign(name, v.clone())?;
                last = v;
            }
            Stmt::Return(e) => {
                let v = match e {
                    Some(expr) => eval_expr(expr, env, rt, ctx)?,
                    None => unit(),
                };
                return Ok(ExecResult { ret: true, v });
            }
            Stmt::Expr(e) => {
                last = eval_expr(e, env, rt, ctx)?;
            }
            Stmt::Assume(e) => {
                let v = eval_expr(e, env, rt, ctx)?;
                if !matches!(v, Val::Bool(_)) {
                    return Err("assume expects Bool".to_string());
                }
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
            } => {
                let c = eval_expr(cond, env, rt, ctx)?;
                let b = match c {
                    Val::Bool(b) => b,
                    _ => return Err("if condition is not Bool".to_string()),
                };
                if b {
                    env.push();
                    let r = eval_stmts(then_body, env, rt, ctx);
                    env.pop();
                    let r = r?;
                    if r.ret {
                        return Ok(r);
                    }
                    last = r.v;
                } else if let Some(els) = else_body {
                    env.push();
                    let r = eval_stmts(els, env, rt, ctx);
                    env.pop();
                    let r = r?;
                    if r.ret {
                        return Ok(r);
                    }
                    last = r.v;
                }
            }
            Stmt::While { cond, body, .. } => {
                let mut steps = 0i64;
                loop {
                    let c = eval_expr(cond, env, rt, ctx)?;
                    let b = match c {
                        Val::Bool(b) => b,
                        _ => return Err("while condition is not Bool".to_string()),
                    };
                    if !b {
                        break;
                    }
                    steps += 1;
                    if steps > 100000 {
                        return Err("loop step limit exceeded".to_string());
                    }
                    env.push();
                    let r = eval_stmts(body, env, rt, ctx);
                    env.pop();
                    let r = r?;
                    if r.ret {
                        return Ok(r);
                    }
                }
                last = unit();
            }
        }
    }
    Ok(ExecResult {
        ret: false,
        v: last,
    })
}

pub fn eval_block_value(
    stmts: &[Stmt],
    env: &Env,
    rt: &mut Runtime,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    let mut e = Env::from_parent(env);
    e.push();
    eval_stmts(stmts, &mut e, rt, ctx).map(|r| r.v)
}

pub fn eval_contract(
    e: &Expr,
    bindings: &[(String, Val)],
    rt: &mut Runtime,
    ctx: &mut CallCtx,
) -> EvalResult<bool> {
    let mut env = Env::new();
    for (k, v) in bindings {
        env.declare(k, v.clone(), false);
    }
    let r = eval_expr(e, &env, rt, ctx)?;
    match r {
        Val::Bool(b) => Ok(b),
        _ => Err("contract clause is not Bool".to_string()),
    }
}
