// Values, D2 spec evaluator, and fallback AST runtime.
//
// Executable calls for packages with a lowered compiler IR are handled by the
// shared `lt_interp` IR interpreter; this module keeps the verifier-specific
// value/spec helpers and the AST evaluator used for contract/spec
// expressions, ghost `spec` helpers, and lenient/non-lowering fallback
// fragments. See `README.md` (A8) and `ir_interp.rs` for the exact boundary.

use crate::ast::*;
pub use crate::int::*;
pub use lt_interp::runtime::{
    eval_err, flow_error, is_flow_error, new_ctx, Binding, CallCtx, CallError, CallErrorKind,
    CallFrame, Env, EvalError, EvalResult, Flow, InterpRuntime, NativeErrorInfo, NativeKind,
    UNSUPPORTED_CONSTRUCT,
};
pub use lt_interp::value::{
    bool_, canonical, dict_get, dict_insert, err, expect_arg, fixed, int, int128, map_get,
    map_insert, none, num_error, numeric_cmp, numeric_i128, ok, pretty, set_insert, some, str_,
    unit, val_cmp, val_cmp_with_ir, val_eq, value_to_json, HostClosure, HostFn, IrFnVal, Val,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Compatibility wrapper for the pre-extraction 4-argument `call_callable` API.
/// The shared interpreter entry point takes the attached IR explicitly; the
/// verifier runtime already carries it on `rt`.
pub fn call_callable(
    f: &Val,
    args: Vec<Val>,
    rt: &mut Runtime,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    lt_interp::value::call_callable(f, args, rt.ir, rt, ctx)
}

#[derive(Debug, Clone)]
pub struct FnVal {
    pub params: Vec<String>,
    pub body: LambdaBody,
    pub env: Env,
    pub(crate) local_types: Vec<HashMap<String, Option<TypeExpr>>>,
}

impl lt_interp::HostClosure for FnVal {
    fn clone_box(&self) -> Box<dyn lt_interp::HostClosure> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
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

pub fn fixed_type_of(ty: &TypeExpr, pkg: &Package) -> Option<IntType> {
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

pub fn coerce_value_to_type(v: Val, ty: &TypeExpr, pkg: &Package) -> EvalResult<Val> {
    if ty.name == "Decimal" {
        if let (
            Val::Decimal {
                coef,
                scale,
                width: _,
            },
            Some((target_scale, target_width)),
        ) = (&v, ty.decimal)
        {
            if let Some(aligned) = lt_interp::host::dec_align(*coef, *scale, target_scale) {
                if lt_interp::host::dec_fits(aligned, target_width) {
                    return Ok(Val::Decimal {
                        coef: aligned,
                        scale: target_scale,
                        width: target_width,
                    });
                }
                return Err(format!(
                    "decimal value out of range for Decimal<{target_scale}, {}>",
                    target_width.name()
                ));
            }
            return Err(format!(
                "decimal value cannot be represented at scale {target_scale}"
            ));
        }
        return Ok(v);
    }
    let ft = match fixed_type_of(ty, pkg) {
        Some(t) => t,
        None => return Ok(v),
    };
    match v {
        Val::Int(n) => {
            if ft.is_signed() {
                if ft.contains_i128(n) {
                    Ok(fixed(ft, IntValue::Signed(n)))
                } else {
                    Err(format!("value {} out of range for {}", n, ft.name()))
                }
            } else if n >= 0 && ft.contains_u128(n as u128) {
                Ok(fixed(ft, IntValue::Unsigned(n as u128)))
            } else {
                Err(format!("value {} out of range for {}", n, ft.name()))
            }
        }
        Val::Fixed { ty: vt, value } => {
            if vt == ft {
                Ok(fixed(ft, value))
            } else if ft.is_signed() {
                let n = value
                    .as_i128()
                    .ok_or_else(|| format!("value out of range for {}", ft.name()))?;
                if ft.contains_i128(n) {
                    Ok(fixed(ft, IntValue::Signed(n)))
                } else {
                    Err(format!("value {} out of range for {}", n, ft.name()))
                }
            } else {
                let u = value
                    .as_u128()
                    .ok_or_else(|| format!("value out of range for {}", ft.name()))?;
                if ft.contains_u128(u) {
                    Ok(fixed(ft, IntValue::Unsigned(u)))
                } else {
                    Err(format!("value {} out of range for {}", u, ft.name()))
                }
            }
        }
        other => Ok(other),
    }
}

fn operand_to_fixed(v: &Val, ty: IntType) -> Result<IntValue, String> {
    match v {
        Val::Fixed { ty: vt, value } => {
            if *vt == ty {
                Ok(*value)
            } else {
                Err(format!(
                    "mixed fixed-width operands: {} and {}",
                    vt.name(),
                    ty.name()
                ))
            }
        }
        Val::Int(n) => {
            if ty.is_signed() {
                if ty.contains_i128(*n) {
                    Ok(IntValue::Signed(*n))
                } else {
                    Err(format!("value {} out of range for {}", n, ty.name()))
                }
            } else if *n >= 0 && ty.contains_u128(*n as u128) {
                Ok(IntValue::Unsigned(*n as u128))
            } else {
                Err(format!("value {} out of range for {}", n, ty.name()))
            }
        }
        _ => Err("expected fixed-width integer".to_string()),
    }
}

fn common_operand(v: &Val) -> Option<IntType> {
    match v {
        Val::Fixed { ty, .. } => Some(*ty),
        _ => None,
    }
}

fn eval_int_builtin(op: &str, args: &[Val]) -> EvalResult<Val> {
    let mut vals: Vec<Val> = Vec::new();
    for a in args {
        match a {
            Val::Variant {
                ty,
                variant,
                payload,
            } if ty == "Result" && variant == "Err" => return Ok(a.clone()),
            Val::Variant {
                ty,
                variant,
                payload,
            } if ty == "Result" && variant == "Ok" && payload.len() == 1 => {
                vals.push(payload[0].clone());
            }
            other => vals.push(other.clone()),
        }
    }
    let expected = if op == "neg" || op == "abs" { 1 } else { 2 };
    if vals.len() != expected {
        return Err(format!("int.{} expects {} arg(s)", op, expected));
    }
    let ty = vals.iter().find_map(common_operand).unwrap_or(IntType::I64);
    let a = operand_to_fixed(&vals[0], ty)?;
    let res = match op {
        "neg" => checked_neg(ty, a),
        "abs" => match a {
            IntValue::Signed(n) => {
                if n == ty.min_i128() {
                    Err(NumError::Overflow)
                } else {
                    Ok(IntValue::Signed(n.abs()))
                }
            }
            IntValue::Unsigned(u) => Ok(IntValue::Unsigned(u)),
        },
        "add" | "sub" | "mul" | "div" | "rem" => {
            let b = operand_to_fixed(&vals[1], ty)?;
            match op {
                "add" => checked_add(ty, a, b),
                "sub" => checked_sub(ty, a, b),
                "mul" => checked_mul(ty, a, b),
                "div" => checked_div(ty, a, b),
                "rem" => checked_rem(ty, a, b),
                _ => unreachable!(),
            }
        }
        other => return Err(unsupported_builtin_error(&format!("int.{other}"))),
    };
    match res {
        Ok(v) => Ok(ok(fixed(ty, v))),
        Err(e) => Ok(err(num_error(e))),
    }
}

pub struct Runtime<'a> {
    pub pkg: &'a Package,
    pub collecting: bool,
    pub called: BTreeSet<String>,
    /// True while evaluating contract/spec expressions: integer arithmetic is
    /// mathematical and ignores runtime fixed-width overflow checks.
    pub spec_mode: bool,
    pub(crate) binding_cache: HashMap<String, Val>,
    pub(crate) binding_stack: Vec<String>,
    /// Lexical local type bindings mirroring `Env` scopes, used to propagate
    /// contextual expected types to assignments and `?` expressions.
    pub(crate) local_types: Vec<HashMap<String, Option<TypeExpr>>>,
    /// Enclosing procedure/lambda return type, used by `?` to mirror HIR
    /// `check_try` (which passes the return wrapper as the operand expected
    /// type).
    pub(crate) current_return_type: Option<TypeExpr>,
    /// Compiler IR attached to the package by the frontend, when lowering
    /// succeeded. Executable calls delegate to the IR interpreter; spec
    /// expressions and unsupported/lenient fragments remain on the AST path.
    pub(crate) ir: Option<&'a lt_ir::IrProgram>,
}

impl<'a> Runtime<'a> {
    pub fn new(pkg: &'a Package) -> Self {
        Runtime {
            pkg,
            collecting: false,
            called: BTreeSet::new(),
            spec_mode: false,
            binding_cache: HashMap::new(),
            binding_stack: Vec::new(),
            local_types: vec![HashMap::new()],
            current_return_type: None,
            ir: pkg.ir_program.as_deref(),
        }
    }

    fn push_type_scope(&mut self) {
        self.local_types.push(HashMap::new());
    }

    fn pop_type_scope(&mut self) {
        self.local_types.pop();
    }

    fn declare_local_type(&mut self, name: &str, ty: Option<&TypeExpr>) {
        if let Some(scope) = self.local_types.last_mut() {
            scope.insert(name.to_string(), ty.cloned());
        }
    }

    fn local_declared_type(&self, name: &str) -> Option<TypeExpr> {
        for scope in self.local_types.iter().rev() {
            if let Some(entry) = scope.get(name) {
                return entry.clone();
            }
        }
        None
    }

    fn enclosing_try_expected(&self) -> Option<TypeExpr> {
        let ret = self.current_return_type.as_ref()?;
        let is_wrapper = match ret.name.as_str() {
            "Option" => ret.args.len() == 1,
            "Result" => ret.args.len() == 2,
            _ => false,
        };
        is_wrapper.then(|| ret.clone())
    }

    /// Evaluate a package-level binding by resolved path (`NAME`, `pkg.NAME`,
    /// or a destructured imported item). Returns `None` when the path does not
    /// name a package binding. Results are cached per package+binding and
    /// cycles are rejected instead of recursing forever.
    fn eval_binding(&mut self, name: &str, ctx: &mut CallCtx) -> EvalResult<Option<Val>> {
        let Some((owner, decl)) = self.pkg.find_binding_owner(name) else {
            return Ok(None);
        };
        let decl = decl.clone();
        let cache_key = format!("{}::{}", owner.key, decl.name);
        if let Some(v) = self.binding_cache.get(&cache_key) {
            return Ok(Some(v.clone()));
        }
        if self.binding_stack.iter().any(|k| k == &cache_key) {
            return Err(format!("binding cycle at '{}'", decl.name));
        }
        let Some(value_expr) = decl.value.as_ref() else {
            return Err(format!(
                "{}: binding '{}' has no initializer",
                UNSUPPORTED_CONSTRUCT, decl.name
            ));
        };
        self.binding_stack.push(cache_key.clone());
        let previous_pkg = self.pkg;
        self.pkg = owner;
        let saved_types = std::mem::replace(&mut self.local_types, vec![HashMap::new()]);
        let saved_ret = self.current_return_type.take();
        let result = (|| -> EvalResult<Val> {
            let env = Env::new();
            let value = eval_expr_expected(value_expr, &env, self, ctx, decl.ty.as_ref())?;
            match &decl.ty {
                Some(ty) => coerce_value_to_type(value, ty, owner),
                None => Ok(value),
            }
        })();
        self.current_return_type = saved_ret;
        self.local_types = saved_types;
        self.pkg = previous_pkg;
        self.binding_stack.pop();
        match result {
            Ok(v) => {
                self.binding_cache.insert(cache_key, v.clone());
                Ok(Some(v))
            }
            Err(e) => Err(e),
        }
    }

    /// Call a package procedure. Compiled procedures delegate to the single
    /// interpreter over the compiler IR; contract/spec expressions (`spec_mode`)
    /// and packages without a lowered IR (lenient/unsupported sources, ghost
    /// `spec` helpers) use the AST evaluator carrying the D2 spec semantics.
    pub fn call_fn(&mut self, name: &str, args: Vec<Val>, ctx: &mut CallCtx) -> EvalResult<Val> {
        if !self.spec_mode {
            if let Some(ir) = self.ir {
                if let Some((owner, fn_decl)) = self.pkg.find_fn_owner(name) {
                    if !fn_decl.ghost {
                        let module_id = owner.module_id;
                        let fn_name = fn_decl.name.clone();
                        return crate::ir_interp::call_ir_fn(
                            self, ir, module_id, &fn_name, args, ctx,
                        );
                    }
                }
            }
        }
        self.call_fn_ast(name, args, ctx)
    }

    fn call_fn_ast(&mut self, name: &str, args: Vec<Val>, ctx: &mut CallCtx) -> EvalResult<Val> {
        let pkg_ref: &'a Package = self.pkg;
        let (owner, fn_ref) = pkg_ref
            .find_fn_owner(name)
            .ok_or_else(|| format!("unknown function '{}'", name))?;
        let fn_decl = fn_ref.clone();
        if !fn_decl.ghost && self.collecting {
            self.called
                .insert(format!("{}.{}", owner.name, fn_decl.name));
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
        let previous_pkg = self.pkg;
        self.pkg = owner;
        let saved_types = std::mem::replace(&mut self.local_types, vec![HashMap::new()]);
        let saved_ret = std::mem::replace(&mut self.current_return_type, fn_decl.ret.clone());
        let mut env = Env::new();
        for (i, (pname, pty)) in fn_decl.params.iter().enumerate() {
            let bound = match coerce_value_to_type(args[i].clone(), pty, owner) {
                Ok(v) => v,
                Err(e) => {
                    self.current_return_type = saved_ret;
                    self.local_types = saved_types;
                    self.pkg = previous_pkg;
                    ctx.depth -= 1;
                    return Err(e);
                }
            };
            env.declare(pname, bound, false);
            self.declare_local_type(pname, Some(pty));
        }
        ctx.stack.push(name.to_string());
        let result = eval_stmts_with_expected(
            &fn_decl.body,
            &mut env,
            self,
            ctx,
            fn_decl.ret.as_ref(),
            fn_decl.ret.as_ref(),
        );
        ctx.stack.pop();
        ctx.depth -= 1;
        let result = match result {
            Err(e) if is_flow_error(&e) => match ctx.flow.take() {
                Some(Flow::Return(v)) | Some(Flow::Propagate(v)) => Ok(ExecResult { ret: true, v }),
                Some(Flow::Break) | Some(Flow::Continue) => {
                    Err("break/continue outside loop".to_string())
                }
                None => Err("internal control-flow error".to_string()),
            },
            other => other,
        };
        let out = match result {
            Ok(r) => match &fn_decl.ret {
                Some(ret_ty) => coerce_value_to_type(r.v, ret_ty, owner),
                None => Ok(r.v),
            },
            Err(e) => Err(e),
        };
        self.current_return_type = saved_ret;
        self.local_types = saved_types;
        self.pkg = previous_pkg;
        out
    }

    pub fn check_refined(
        &mut self,
        type_name: &str,
        args: Vec<Val>,
        ctx: &mut CallCtx,
    ) -> EvalResult<Val> {
        let pkg_ref: &'a Package = self.pkg;
        let (owner, ref_decl) = pkg_ref
            .find_refine_owner(type_name)
            .map(|(p, d)| (p, d.clone()))
            .ok_or_else(|| format!("unknown refined type '{}'", type_name))?;
        if args.len() != 1 {
            return Err(format!("check_{} takes 1 arg", snake(type_name)));
        }
        let mut env = Env::new();
        env.declare("self", args[0].clone(), false);
        let prev_spec = self.spec_mode;
        let previous_pkg = self.pkg;
        let saved_types = std::mem::replace(&mut self.local_types, vec![HashMap::new()]);
        let saved_ret = self.current_return_type.take();
        self.spec_mode = true;
        self.pkg = owner;
        let okv_res = eval_expr(&ref_decl.predicate, &env, self, ctx);
        self.current_return_type = saved_ret;
        self.local_types = saved_types;
        self.spec_mode = prev_spec;
        self.pkg = previous_pkg;
        let okv = match okv_res {
            Err(e) if is_flow_error(&e) => {
                ctx.flow = None;
                return Err(format!(
                    "{}: control flow is not supported in contract expressions",
                    UNSUPPORTED_CONSTRUCT
                ));
            }
            other => other?,
        };
        match okv {
            Val::Bool(true) => Ok(some(args[0].clone())),
            Val::Bool(false) => Ok(none()),
            _ => Err("refinement predicate is not Bool".to_string()),
        }
    }
}

impl InterpRuntime for Runtime<'_> {
    fn collecting(&self) -> bool {
        self.collecting
    }
    fn record_called(&mut self, name: String) {
        self.called.insert(name);
    }
    fn binding_cache_get(&self, key: &str) -> Option<Val> {
        self.binding_cache.get(key).cloned()
    }
    fn binding_cache_insert(&mut self, key: String, value: Val) {
        self.binding_cache.insert(key, value);
    }
    fn binding_stack_contains(&self, key: &str) -> bool {
        self.binding_stack.iter().any(|k| k == key)
    }
    fn binding_stack_push(&mut self, key: String) {
        self.binding_stack.push(key);
    }
    fn binding_stack_pop(&mut self) {
        self.binding_stack.pop();
    }
    fn call_host_closure(
        &mut self,
        f: &dyn lt_interp::HostClosure,
        args: Vec<Val>,
        ctx: &mut CallCtx,
    ) -> EvalResult<Val> {
        let Some(ast_fn) = f.as_any().downcast_ref::<FnVal>() else {
            return Err("unsupported host closure".to_string());
        };
        call_lambda(ast_fn, args, self, ctx)
    }
}

pub fn eval_expr(e: &Expr, env: &Env, rt: &mut Runtime, ctx: &mut CallCtx) -> EvalResult<Val> {
    eval_expr_expected(e, env, rt, ctx, None)
}

fn eval_expr_expected(
    e: &Expr,
    env: &Env,
    rt: &mut Runtime,
    ctx: &mut CallCtx,
    expected: Option<&TypeExpr>,
) -> EvalResult<Val> {
    match &e.kind {
        ExprKind::Num(v) => {
            if let Some(n) = v.to_i128() {
                Ok(int128(n))
            } else if let Some(u) = v.to_u128() {
                // Literal beyond i128::MAX: defaults to U128 until a narrower
                // contextual type rejects it in coercion.
                Ok(fixed(IntType::U128, IntValue::Unsigned(u)))
            } else {
                Err("integer literal out of range".to_string())
            }
        }
        ExprKind::Decimal { raw } => {
            let (negative, body) = match raw.strip_prefix('-') {
                Some(rest) => (true, rest),
                None => (false, raw.as_str()),
            };
            let lit = lt_hir::parse_signed_decimal_literal(body, negative)
                .map_err(|e| format!("invalid decimal literal `{raw}`: {e}"))?;
            let value = Val::Decimal {
                coef: lit.coef,
                scale: lit.scale,
                width: lt_hir::DecimalWidth::I128,
            };
            if let Some((scale, width)) = expected.and_then(decimal_expected_target) {
                let target = TypeExpr {
                    name: "Decimal".to_string(),
                    args: Vec::new(),
                    decimal: Some((scale, width)),
                };
                coerce_value_to_type(value, &target, rt.pkg)
            } else {
                Ok(value)
            }
        }
        ExprKind::Bytes(bytes) => Ok(Val::Bytes(bytes.clone())),
        ExprKind::Bool(b) => Ok(bool_(*b)),
        ExprKind::Str(s) => Ok(str_(s)),
        ExprKind::List(items) => {
            let item_expected = expected.and_then(|ty| {
                if ty.name == "List" && ty.args.len() == 1 {
                    ty.args.first()
                } else {
                    None
                }
            });
            let mut out = Vec::with_capacity(items.len());
            for x in items {
                out.push(eval_expr_expected(x, env, rt, ctx, item_expected)?);
            }
            Ok(Val::List(out))
        }
        ExprKind::Map(entries) => {
            let mut out: Vec<(Val, Val)> = Vec::new();
            for (k, v) in entries {
                let k = eval_expr(k, env, rt, ctx)?;
                let v = eval_expr(v, env, rt, ctx)?;
                map_insert(&mut out, k, v, rt.ir);
            }
            Ok(Val::Map(out))
        }
        ExprKind::Dict(entries) => {
            let mut out: Vec<(Val, Val)> = Vec::new();
            for (k, v) in entries {
                let k = eval_expr(k, env, rt, ctx)?;
                let v = eval_expr(v, env, rt, ctx)?;
                dict_insert(&mut out, k, v);
            }
            Ok(Val::Dict(out))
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
        ExprKind::Field { base, name } => {
            let v = eval_expr(base, env, rt, ctx)?;
            match v {
                Val::Struct { ty, fields } => fields
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("no field '{}' on {}", name, ty)),
                Val::Map(entries) => map_get(&entries, &Val::Str(name.clone()), rt.ir)
                    .ok_or_else(|| format!("no map entry for '{}'", name)),
                Val::Dict(entries) => dict_get(&entries, &Val::Str(name.clone()))
                    .ok_or_else(|| format!("no map entry for '{}'", name)),
                other => Err(format!("cannot access .{} on {}", name, val_kind(&other))),
            }
        }
        ExprKind::Index { base, index } => {
            let base_val = eval_expr(base, env, rt, ctx)?;
            let idx_val = eval_expr(index, env, rt, ctx)?;
            match base_val {
                Val::List(items) => {
                    let idx = numeric_i128(&idx_val).unwrap_or(-1);
                    if idx >= 0 && (idx as usize) < items.len() {
                        Ok(some(items[idx as usize].clone()))
                    } else {
                        Ok(none())
                    }
                }
                Val::Map(entries) => Ok(map_get(&entries, &idx_val, rt.ir)
                    .map(some)
                    .unwrap_or_else(none)),
                Val::Dict(entries) => {
                    Ok(dict_get(&entries, &idx_val).map(some).unwrap_or_else(none))
                }
                Val::Str(s) => {
                    let idx = numeric_i128(&idx_val).unwrap_or(-1);
                    if idx >= 0 {
                        Ok(s.chars()
                            .nth(idx as usize)
                            .map(|c| some(str_(&c.to_string())))
                            .unwrap_or_else(none))
                    } else {
                        Ok(none())
                    }
                }
                _ => Err("indexing expects List, Map, Dict, or Utf8".to_string()),
            }
        }
        ExprKind::Try(inner) => {
            let inner_expected = try_inner_expected(inner, expected, rt);
            let v = eval_expr_expected(inner, env, rt, ctx, inner_expected.as_ref())?;
            match v {
                Val::Variant {
                    ref ty,
                    ref variant,
                    ref payload,
                } if ty == "Option" && variant == "Some" && payload.len() == 1 => {
                    Ok(payload[0].clone())
                }
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Option" && variant == "None" => {
                    ctx.flow = Some(Flow::Propagate(Val::Variant {
                        ty,
                        variant,
                        payload,
                    }));
                    flow_error()
                }
                Val::Variant {
                    ref ty,
                    ref variant,
                    ref payload,
                } if ty == "Result" && variant == "Ok" && payload.len() == 1 => {
                    Ok(payload[0].clone())
                }
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Result" && variant == "Err" && payload.len() == 1 => {
                    ctx.flow = Some(Flow::Propagate(Val::Variant {
                        ty,
                        variant,
                        payload,
                    }));
                    flow_error()
                }
                _ => Err("`?` expects Option or Result".to_string()),
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            let value = eval_expr(scrutinee, env, rt, ctx)?;
            let mut matched = false;
            let mut result = Ok(unit());
            'arms: for arm in arms {
                let mut bindings: Vec<(String, Val)> = Vec::new();
                if !match_pattern(&arm.pattern, &value, rt, &mut bindings) {
                    continue;
                }
                let mut arm_env = Env::from_parent(env);
                arm_env.push();
                rt.push_type_scope();
                for (name, v) in bindings {
                    arm_env.declare(&name, v, false);
                    rt.declare_local_type(&name, None);
                }
                let evaluated = (|| -> EvalResult<Option<(bool, Val)>> {
                    if let Some(guard) = &arm.guard {
                        match eval_expr(guard, &arm_env, rt, ctx)? {
                            Val::Bool(true) => {}
                            Val::Bool(false) => return Ok(None),
                            _ => return Err("match guard is not Bool".to_string()),
                        }
                    }
                    let v = match &arm.body {
                        MatchBody::Expr(e) => eval_expr_expected(e, &arm_env, rt, ctx, expected)?,
                        MatchBody::Block(stmts) => {
                            eval_block_value_expected(stmts, &arm_env, rt, ctx, expected)?
                        }
                    };
                    Ok(Some((true, v)))
                })();
                rt.pop_type_scope();
                match evaluated? {
                    Some((_, v)) => {
                        matched = true;
                        result = Ok(v);
                        break 'arms;
                    }
                    None => continue,
                }
            }
            if !matched {
                Err("non-exhaustive match at runtime".to_string())
            } else {
                result
            }
        }
        ExprKind::Unsupported { what } => Err(format!("{}: {}", UNSUPPORTED_CONSTRUCT, what)),
        ExprKind::Path(parts) => eval_path(parts, env, rt, ctx),
        ExprKind::Lambda { params, body } => Ok(Val::Fn(lt_interp::HostFn::new(FnVal {
            params: params.clone(),
            body: body.clone(),
            env: Env::from_parent(env),
            local_types: rt.local_types.clone(),
        }))),
        ExprKind::Call { callee, args } => eval_call(callee, args, env, rt, ctx, expected),
        ExprKind::Un { op, e } => {
            let inner_expected = if op == "-" { expected } else { None };
            let v = eval_expr_expected(e, env, rt, ctx, inner_expected)?;
            if op == "!" {
                match v {
                    Val::Bool(b) => Ok(bool_(!b)),
                    _ => Err("! expects Bool".to_string()),
                }
            } else {
                let v = match unwrap_arith_result(v) {
                    Ok(v) => v,
                    Err(e) => return Ok(e),
                };
                match v {
                    Val::Int(n) => match n.checked_neg() {
                        Some(v) => Ok(int128(v)),
                        None => Err("NumError.Overflow".to_string()),
                    },
                    Val::Fixed { ty, value } => {
                        if rt.spec_mode {
                            let n = value
                                .as_i128()
                                .ok_or_else(|| "spec integer out of range".to_string())?;
                            let neg = n
                                .checked_neg()
                                .ok_or_else(|| "spec integer overflow".to_string())?;
                            Ok(int128(neg))
                        } else {
                            match checked_neg(ty, value) {
                                Ok(v) => Ok(ok(fixed(ty, v))),
                                Err(e) => Ok(err(num_error(e))),
                            }
                        }
                    }
                    Val::Decimal { coef, scale, width } => {
                        let target = expected.and_then(decimal_expected_target);
                        decimal_unary_result("neg", Val::Decimal { coef, scale, width }, target)
                    }
                    _ => Err("unary - expects Int".to_string()),
                }
            }
        }
        ExprKind::Bin { op, l, r } => eval_bin(op, l, r, env, rt, ctx, expected),
        ExprKind::If {
            cond,
            then_body,
            else_body,
        } => {
            let c = eval_expr(cond, env, rt, ctx)?;
            match c {
                Val::Bool(true) => eval_block_value_expected(then_body, env, rt, ctx, expected),
                Val::Bool(false) => {
                    if let Some(els) = else_body {
                        eval_block_value_expected(els, env, rt, ctx, expected)
                    } else {
                        Ok(unit())
                    }
                }
                _ => Err("if condition is not Bool".to_string()),
            }
        }
    }
}

fn builtin_variant_name_known(ty: &str, name: &str) -> bool {
    let base = ty.rsplit("::").next().unwrap_or(ty);
    lt_hir::builtin_enum(base)
        .map(|variants| variants.iter().any(|(variant, _)| *variant == name))
        .unwrap_or(false)
}

fn variant_name_known(rt: &Runtime, value: &Val, name: &str) -> bool {
    match value {
        Val::Variant { ty, .. } => {
            if ty == "Option" {
                return name == "Some" || name == "None";
            }
            if ty == "Result" {
                return name == "Ok" || name == "Err";
            }
            if let Some(en) = rt.pkg.find_enum(ty) {
                return en.variants.iter().any(|(variant, _)| variant == name);
            }
            builtin_variant_name_known(ty, name)
        }
        _ => false,
    }
}

fn match_pattern(
    pattern: &Pattern,
    value: &Val,
    rt: &Runtime,
    bindings: &mut Vec<(String, Val)>,
) -> bool {
    match pattern {
        Pattern::Wildcard => true,
        Pattern::Literal(literal) => match &literal.kind {
            ExprKind::Bool(expected) => matches!(value, Val::Bool(actual) if actual == expected),
            ExprKind::Str(expected) => matches!(value, Val::Str(actual) if actual == expected),
            ExprKind::Decimal { raw } => {
                let (negative, body) = match raw.strip_prefix('-') {
                    Some(rest) => (true, rest),
                    None => (false, raw.as_str()),
                };
                match lt_hir::parse_signed_decimal_literal(body, negative) {
                    Ok(lit) => val_eq(
                        value,
                        &Val::Decimal {
                            coef: lit.coef,
                            scale: lit.scale,
                            width: lt_hir::DecimalWidth::I128,
                        },
                    ),
                    Err(_) => false,
                }
            }
            ExprKind::Bytes(expected) => matches!(value, Val::Bytes(actual) if actual == expected),
            ExprKind::Num(expected) => {
                if let Some(n) = expected.to_i128() {
                    val_eq(value, &int128(n))
                } else if let Some(u) = expected.to_u128() {
                    val_eq(value, &fixed(IntType::U128, IntValue::Unsigned(u)))
                } else {
                    false
                }
            }
            ExprKind::Un { op, e } if op == "-" => {
                if let ExprKind::Num(inner) = &e.kind {
                    if let Some(neg) = inner.negate() {
                        if let Some(n) = neg.to_i128() {
                            return val_eq(value, &int128(n));
                        }
                    }
                }
                false
            }
            _ => false,
        },
        Pattern::NoneLit => matches!(
            value,
            Val::Variant { ty, variant, .. } if ty == "Option" && variant == "None"
        ),
        Pattern::Or(alternatives) => {
            for alt in alternatives {
                let mut tmp = Vec::new();
                if match_pattern(alt, value, rt, &mut tmp) {
                    bindings.extend(tmp);
                    return true;
                }
            }
            false
        }
        Pattern::Struct { fields, .. } => {
            let Val::Struct { fields: actual, .. } = value else {
                return false;
            };
            for (fname, fpat) in fields {
                let Some(fval) = actual.get(fname) else {
                    return false;
                };
                if !match_pattern(fpat, fval, rt, bindings) {
                    return false;
                }
            }
            true
        }
        Pattern::Variant { path, args } => {
            if path.is_empty() {
                return false;
            }
            let name = path.last().unwrap().as_str();
            if path.len() == 1 && args.is_empty() && !variant_name_known(rt, value, name) {
                bindings.push((name.to_string(), value.clone()));
                return true;
            }
            let Val::Variant {
                variant, payload, ..
            } = value
            else {
                return false;
            };
            if variant != name || payload.len() != args.len() {
                return false;
            }
            for (arg_pat, payload_val) in args.iter().zip(payload.iter()) {
                if !match_pattern(arg_pat, payload_val, rt, bindings) {
                    return false;
                }
            }
            true
        }
    }
}

fn project_fields(
    mut cur: Val,
    parts: &[String],
    ir: Option<&lt_ir::IrProgram>,
) -> EvalResult<Val> {
    for part in parts {
        cur = match cur {
            Val::Struct { ty, fields } => match fields.get(part) {
                Some(v) => v.clone(),
                None => return Err(format!("no field '{}' on {}", part, ty)),
            },
            Val::Map(entries) => map_get(&entries, &Val::Str(part.clone()), ir)
                .ok_or_else(|| format!("no map entry for '{}'", part))?,
            Val::Dict(entries) => dict_get(&entries, &Val::Str(part.clone()))
                .ok_or_else(|| format!("no map entry for '{}'", part))?,
            other => {
                let k = val_kind(&other);
                return Err(format!("cannot access .{} on {}", part, k));
            }
        };
    }
    Ok(cur)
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
        if let Some(v) = rt.eval_binding(name, ctx)? {
            return Ok(v);
        }
        return Err(format!("unknown identifier '{}'", name));
    }
    if let Some(first) = env.get(&parts[0]) {
        return project_fields(first, &parts[1..], rt.ir);
    }
    // Resolve the longest package-binding prefix and project remaining fields.
    // If any prefix is a binding, never reinterpret the path as an enum value.
    for cut in (1..=parts.len()).rev() {
        let prefix = parts[..cut].join(".");
        if let Some(v) = rt.eval_binding(&prefix, ctx)? {
            return project_fields(v, &parts[cut..], rt.ir);
        }
    }
    if parts.len() == 2 {
        let mut ty = rt
            .pkg
            .enum_tag(&parts[0])
            .unwrap_or_else(|| parts[0].clone());
        if ty == "json"
            && matches!(
                parts[1].as_str(),
                "Null" | "Bool" | "Int" | "Number" | "Str" | "Array" | "Object"
            )
        {
            ty = "Value".to_string();
        }
        return Ok(Val::Variant {
            ty,
            variant: parts[1].clone(),
            payload: Vec::new(),
        });
    }
    if parts.len() == 3 {
        let (pkg_name, enum_name, variant) =
            (parts[0].as_str(), parts[1].as_str(), parts[2].as_str());
        if pkg_name == "decimal" && enum_name == "Rounding" {
            return Ok(Val::Variant {
                ty: "Rounding".to_string(),
                variant: variant.to_string(),
                payload: Vec::new(),
            });
        }
        if pkg_name == "json" && enum_name == "Value" {
            return Ok(Val::Variant {
                ty: "Value".to_string(),
                variant: variant.to_string(),
                payload: Vec::new(),
            });
        }
        if pkg_name == "ord" && enum_name == "Ordering" {
            return Ok(Val::Variant {
                ty: "Ordering".to_string(),
                variant: variant.to_string(),
                payload: Vec::new(),
            });
        }
    }
    if parts.len() >= 3 {
        let ty = parts[..parts.len() - 1].join(".");
        if rt.pkg.find_enum(&ty).is_some() || ty == "Option" || ty == "Result" {
            let tag = rt.pkg.enum_tag(&ty).unwrap_or(ty);
            return Ok(Val::Variant {
                ty: tag,
                variant: parts[parts.len() - 1].clone(),
                payload: Vec::new(),
            });
        }
    }
    Err(format!("unknown path '{}'", parts.join(".")))
}

fn val_kind(v: &Val) -> &'static str {
    match v {
        Val::Int(_) | Val::Fixed { .. } => "int",
        Val::Bool(_) => "bool",
        Val::Str(_) => "str",
        Val::Unit => "unit",
        Val::List(_) => "list",
        Val::Map(_) => "map",
        Val::Dict(_) => "dict",
        Val::Set(_) => "set",
        Val::Struct { .. } => "struct",
        Val::Variant { .. } => "variant",
        Val::Decimal { .. } => "decimal",
        Val::Bytes(_) => "bytes",
        Val::JsonNumber(_) => "json number",
        Val::Fn(_) | Val::IrFn(_) => "fn",
    }
}

fn type_decimal_info(ty: &TypeExpr) -> Option<(u8, lt_hir::DecimalWidth)> {
    if ty.name == "Decimal" {
        Some(ty.decimal.unwrap_or((2, lt_hir::DecimalWidth::I128)))
    } else {
        None
    }
}

/// Extract the contextual `Decimal<S, W>` target from an expected result or
/// decimal type (mirrors the checker's `decimal_expected_target`).
fn decimal_expected_target(ty: &TypeExpr) -> Option<(u8, lt_hir::DecimalWidth)> {
    let mut cur = ty.clone();
    for _ in 0..8 {
        if cur.name == "Result" && cur.args.len() == 2 {
            let err = &cur.args[1];
            if err.name == "NumError" || err.name.ends_with("::NumError") {
                cur = cur.args[0].clone();
                continue;
            }
            return None;
        }
        return type_decimal_info(&cur);
    }
    None
}

/// Extract the contextual `Option<Decimal<S, W>>` target.
fn option_decimal_expected_target(ty: &TypeExpr) -> Option<(u8, lt_hir::DecimalWidth)> {
    let mut cur = ty.clone();
    for _ in 0..8 {
        if cur.name == "Option" && cur.args.len() == 1 {
            cur = cur.args[0].clone();
            continue;
        }
        return type_decimal_info(&cur);
    }
    None
}

/// Extract the contextual `Option<T>` fixed-width integer target for
/// `utf8.parse`.
fn option_fixed_expected_target(ty: &TypeExpr, pkg: &Package) -> Option<IntType> {
    if ty.name == "Option" && ty.args.len() == 1 {
        fixed_type_of(&ty.args[0], pkg)
    } else {
        None
    }
}

fn constructor_inner_expected(expected: Option<&TypeExpr>, ctor: &str) -> Option<TypeExpr> {
    let ty = expected?;
    match ctor {
        "Some" if ty.name == "Option" && ty.args.len() == 1 => ty.args.first().cloned(),
        "Ok" if ty.name == "Result" && ty.args.len() == 2 => ty.args.first().cloned(),
        "Err" if ty.name == "Result" && ty.args.len() == 2 => ty.args.get(1).cloned(),
        _ => None,
    }
}

fn try_wrapped_type(name: &str, expected: &TypeExpr) -> TypeExpr {
    let args = if name == "Option" {
        vec![expected.clone()]
    } else {
        vec![expected.clone(), TypeExpr::simple("NumError")]
    };
    TypeExpr {
        name: name.to_string(),
        args,
        decimal: None,
    }
}

fn try_inner_expected(inner: &Expr, expected: Option<&TypeExpr>, rt: &Runtime) -> Option<TypeExpr> {
    if let Some(ret) = rt.enclosing_try_expected() {
        return Some(ret);
    }
    let expected = expected?;
    let option = || try_wrapped_type("Option", expected);
    let result = || try_wrapped_type("Result", expected);
    match &inner.kind {
        ExprKind::Bin { op, .. } if matches!(op.as_str(), "+" | "-" | "*" | "/" | "%") => {
            Some(result())
        }
        ExprKind::Un { op, .. } if op == "-" => Some(result()),
        ExprKind::Call { callee, .. } => match &callee.kind {
            ExprKind::Path(parts) => {
                let name = parts.join(".");
                if parts.len() == 1 && matches!(name.as_str(), "Some" | "Ok" | "Err") {
                    return Some(if name == "Some" { option() } else { result() });
                }
                if let Some((owner, decl)) = rt.pkg.find_fn_owner(&name) {
                    let _ = owner;
                    if decl.ret.is_some() {
                        return decl.ret.clone();
                    }
                }
                let resolved = crate::support::resolve_std_call(rt.pkg, parts).or_else(|| {
                    if parts.len() >= 2
                        && matches!(
                            parts[0].as_str(),
                            "utf8"
                                | "ascii"
                                | "utf16"
                                | "utf32"
                                | "bytes"
                                | "json"
                                | "decimal"
                                | "int"
                                | "option"
                                | "result"
                                | "list"
                                | "map"
                                | "dict"
                                | "set"
                                | "hex"
                                | "base64"
                        )
                    {
                        Some((parts[0].clone(), parts[1..].join(".")))
                    } else {
                        None
                    }
                });
                if let Some((pkg, item)) = resolved {
                    if pkg == "decimal" {
                        return Some(if item == "from_json_number" {
                            option()
                        } else {
                            result()
                        });
                    }
                    if pkg == "int" {
                        return Some(result());
                    }
                    if matches!(
                        item.as_str(),
                        "parse" | "parse_bool" | "parse_decimal" | "to_decimal" | "get"
                    ) {
                        return Some(option());
                    }
                }
                if parts.len() >= 2 {
                    let method = parts.last().map(String::as_str).unwrap_or("");
                    if matches!(
                        method,
                        "parse" | "parse_bool" | "parse_decimal" | "to_decimal"
                    ) {
                        return Some(option());
                    }
                    if decimal_method_name(method)
                        || matches!(
                            method,
                            "round" | "add_round" | "sub_round" | "mul_round" | "div_round"
                        )
                    {
                        return Some(result());
                    }
                }
                Some(option())
            }
            ExprKind::Field { name, .. } => {
                if matches!(
                    name.as_str(),
                    "parse" | "parse_bool" | "parse_decimal" | "to_decimal"
                ) {
                    Some(option())
                } else if decimal_method_name(name)
                    || matches!(
                        name.as_str(),
                        "round" | "add_round" | "sub_round" | "mul_round" | "div_round"
                    )
                {
                    Some(result())
                } else {
                    Some(option())
                }
            }
            _ => Some(option()),
        },
        _ => Some(option()),
    }
}

fn unsupported_decimal_context(what: &str) -> String {
    format!(
        "{}: `{what}` needs a contextual Decimal<S, W> target",
        UNSUPPORTED_CONSTRUCT
    )
}

fn unsupported_parse_context(what: &str) -> String {
    format!(
        "{}: `{what}` needs a contextual fixed-width integer Option<T> target",
        UNSUPPORTED_CONSTRUCT
    )
}

fn verifier_dec_round_quotient(num: i128, den: i128, mode: &str) -> Result<i128, NumError> {
    if den == 0 {
        return Err(NumError::DivisionByZero);
    }
    let (num, den) = if den < 0 {
        (
            num.checked_neg().ok_or(NumError::Overflow)?,
            den.checked_neg().ok_or(NumError::Overflow)?,
        )
    } else {
        (num, den)
    };
    let q = num.checked_div(den).ok_or(NumError::Overflow)?;
    let r = num.checked_rem(den).ok_or(NumError::Overflow)?;
    if r == 0 {
        return Ok(q);
    }
    let negative = num < 0;
    let twice = r.unsigned_abs().checked_mul(2).ok_or(NumError::Overflow)?;
    let den_u = den.unsigned_abs();
    let away = if negative { -1 } else { 1 };
    match mode {
        "Trunc" => Ok(q),
        "Floor" => {
            if negative {
                q.checked_sub(1).ok_or(NumError::Overflow)
            } else {
                Ok(q)
            }
        }
        "Ceil" => {
            if negative {
                Ok(q)
            } else {
                q.checked_add(1).ok_or(NumError::Overflow)
            }
        }
        "HalfUp" => {
            if twice >= den_u {
                q.checked_add(away).ok_or(NumError::Overflow)
            } else {
                Ok(q)
            }
        }
        "HalfEven" => {
            if twice > den_u {
                q.checked_add(away).ok_or(NumError::Overflow)
            } else if twice < den_u {
                Ok(q)
            } else if q % 2 == 0 {
                Ok(q)
            } else {
                q.checked_add(away).ok_or(NumError::Overflow)
            }
        }
        _ => Ok(q),
    }
}

fn verifier_dec_round_to_scale(coef: i128, from: u8, to: u8, mode: &str) -> Result<i128, NumError> {
    if from == to {
        return Ok(coef);
    }
    if from < to {
        let factor = lt_interp::host::pow10_i128((to - from) as u32).ok_or(NumError::Overflow)?;
        coef.checked_mul(factor).ok_or(NumError::Overflow)
    } else {
        let den = lt_interp::host::pow10_i128((from - to) as u32).ok_or(NumError::Overflow)?;
        verifier_dec_round_quotient(coef, den, mode)
    }
}

fn fixed_decimal_value(
    coef: i128,
    scale: u8,
    width: lt_hir::DecimalWidth,
) -> Result<Val, NumError> {
    if lt_interp::host::dec_fits(coef, width) {
        Ok(Val::Decimal { coef, scale, width })
    } else {
        Err(NumError::Overflow)
    }
}

fn wrap_num_result(result: Result<Val, NumError>) -> Val {
    match result {
        Ok(v) => ok(v),
        Err(e) => err(num_error(e)),
    }
}

fn rounding_mode_name(v: &Val) -> Option<String> {
    match v {
        Val::Variant { variant, .. } => Some(variant.clone()),
        _ => None,
    }
}

fn parse_fixed_text(text: &str, kind: IntType) -> Val {
    let trimmed = text.trim_matches(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r'));
    if trimmed.is_empty() {
        return none();
    }
    let (negative, body) = if let Some(rest) = trimmed.strip_prefix('-') {
        (true, rest)
    } else {
        (false, trimmed.strip_prefix('+').unwrap_or(trimmed))
    };
    if body.is_empty() || !body.bytes().all(|byte| byte.is_ascii_digit()) {
        return none();
    }
    if !kind.is_signed() && negative {
        return none();
    }
    let significant = body.trim_start_matches('0');
    let digits = if significant.is_empty() {
        "0"
    } else {
        significant
    };
    if digits.len() > 39 {
        return none();
    }
    let Ok(magnitude) = digits.parse::<u128>() else {
        return none();
    };
    if kind.is_signed() {
        let max_magnitude = if kind.bits() == 128 {
            1u128 << 127
        } else {
            1u128 << (kind.bits() - 1)
        };
        if negative {
            if magnitude > max_magnitude {
                return none();
            }
            let value = if magnitude == (1u128 << 127) {
                i128::MIN
            } else {
                -(magnitude as i128)
            };
            some(fixed(kind, IntValue::Signed(value)))
        } else {
            if magnitude >= max_magnitude {
                return none();
            }
            some(fixed(kind, IntValue::Signed(magnitude as i128)))
        }
    } else {
        let max = if kind.bits() == 128 {
            u128::MAX
        } else {
            (1u128 << kind.bits()) - 1
        };
        if magnitude > max {
            return none();
        }
        some(fixed(kind, IntValue::Unsigned(magnitude)))
    }
}

fn parse_fixed_expected(
    text: &str,
    expected: Option<&TypeExpr>,
    pkg: &Package,
    what: &str,
) -> EvalResult<Val> {
    let Some(kind) = expected.and_then(|ty| option_fixed_expected_target(ty, pkg)) else {
        return Err(unsupported_parse_context(what));
    };
    Ok(parse_fixed_text(text, kind))
}

fn parse_decimal_expected(text: &str, expected: Option<&TypeExpr>, what: &str) -> EvalResult<Val> {
    let Some((scale, width)) = expected.and_then(option_decimal_expected_target) else {
        return Err(format!(
            "{}: `{what}` needs a contextual Option<Decimal<S, W>> target",
            UNSUPPORTED_CONSTRUCT
        ));
    };
    Ok(match lt_interp::host::dec_parse_fixed(text, scale, width) {
        Some(coef) => some(Val::Decimal { coef, scale, width }),
        None => none(),
    })
}

/// Check a decimal result returned by the shared host methods against its
/// declared coefficient width; out-of-range coefficients become `Err(Overflow)`.
fn check_decimal_result_width(v: Val) -> EvalResult<Val> {
    match v {
        Val::Variant {
            ref ty,
            ref variant,
            ref payload,
        } if ty == "Result" && variant == "Ok" && payload.len() == 1 => {
            if let Val::Decimal { coef, width, .. } = &payload[0] {
                if !lt_interp::host::dec_fits(*coef, *width) {
                    return Ok(err(num_error(NumError::Overflow)));
                }
            }
            Ok(v)
        }
        Val::Decimal { coef, width, .. } if !lt_interp::host::dec_fits(coef, width) => {
            Err(format!("decimal value out of range for {}", width.name()))
        }
        other => Ok(other),
    }
}

fn decimal_operand(v: &Val) -> Option<(i128, u8, lt_hir::DecimalWidth)> {
    match v {
        Val::Decimal { coef, scale, width } => Some((*coef, *scale, *width)),
        Val::Int(n) => Some((*n, 0, lt_hir::DecimalWidth::I128)),
        _ => None,
    }
}

fn decimal_type_expr(scale: u8, width: lt_hir::DecimalWidth) -> TypeExpr {
    TypeExpr {
        name: "Decimal".to_string(),
        args: Vec::new(),
        decimal: Some((scale, width)),
    }
}

fn decimal_literal_scale(e: &Expr) -> Option<u8> {
    let ExprKind::Decimal { raw } = &e.kind else {
        return None;
    };
    let (negative, body) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw.as_str()),
    };
    lt_hir::parse_signed_decimal_literal(body, negative)
        .ok()
        .map(|literal| literal.scale)
}

fn decimal_coef_at(coef: i128, from: u8, to: u8) -> Result<i128, NumError> {
    if from == to {
        return Ok(coef);
    }
    lt_interp::host::dec_align(coef, from, to).ok_or(NumError::Overflow)
}

/// Exact fixed-scale decimal division matching the compiled IR's
/// `DecimalFixedDiv` semantics.
fn fixed_decimal_div_exact(a: i128, b: i128, scale: u8) -> Result<i128, NumError> {
    if b == 0 {
        return Err(NumError::DivisionByZero);
    }
    if a == 0 {
        return Ok(0);
    }
    let factor = lt_interp::host::pow10_i128(scale as u32).ok_or(NumError::Overflow)?;
    let mut num = a.checked_mul(factor).ok_or(NumError::Overflow)?;
    let mut den = b;
    if den < 0 {
        num = num.checked_neg().ok_or(NumError::Overflow)?;
        den = den.checked_neg().ok_or(NumError::Overflow)?;
    }
    let g = {
        let mut x = num.unsigned_abs();
        let mut y = den.unsigned_abs();
        while y != 0 {
            let r = x % y;
            x = y;
            y = r;
        }
        x.max(1)
    };
    num /= g as i128;
    den /= g as i128;
    let mut rest = den.unsigned_abs();
    let mut twos = 0u32;
    let mut fives = 0u32;
    while rest.is_multiple_of(2) {
        rest /= 2;
        twos += 1;
    }
    while rest.is_multiple_of(5) {
        rest /= 5;
        fives += 1;
    }
    if rest != 1 {
        return Err(NumError::NonTerminating);
    }
    if twos.max(fives) > scale as u32 || num % den != 0 {
        return Err(NumError::ScaleOverflow);
    }
    Ok(num / den)
}

fn decimal_binary_result(
    method: &str,
    left: Val,
    right: Val,
    target: Option<(u8, lt_hir::DecimalWidth)>,
) -> EvalResult<Val> {
    let left = match unwrap_arith_result(left) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };
    let right = match unwrap_arith_result(right) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };
    let (Some((a, sa, width)), Some((b, sb, _))) =
        (decimal_operand(&left), decimal_operand(&right))
    else {
        return Err(format!("decimal.{method} expects Decimal operands"));
    };
    let result: Result<(i128, u8), NumError> = (|| -> Result<(i128, u8), NumError> {
        match (method, target) {
            ("add" | "sub" | "rem", Some((target_scale, _))) => {
                let a = decimal_coef_at(a, sa, target_scale)?;
                let b = decimal_coef_at(b, sb, target_scale)?;
                let coef = match method {
                    "add" => a.checked_add(b).ok_or(NumError::Overflow)?,
                    "sub" => a.checked_sub(b).ok_or(NumError::Overflow)?,
                    _ => {
                        if b == 0 {
                            return Err(NumError::DivisionByZero);
                        }
                        if b == -1 {
                            0
                        } else {
                            a.checked_rem(b).ok_or(NumError::Overflow)?
                        }
                    }
                };
                Ok((coef, target_scale))
            }
            ("mul", Some((_, _))) => {
                let scale = sa as u16 + sb as u16;
                if scale > lt_interp::host::MAX_SCALE as u16 {
                    Err(NumError::ScaleOverflow)
                } else {
                    let coef = a.checked_mul(b).ok_or(NumError::Overflow)?;
                    Ok((coef, scale as u8))
                }
            }
            ("div", Some((target_scale, _))) => {
                let a = decimal_coef_at(a, sa, target_scale)?;
                let b = decimal_coef_at(b, sb, target_scale)?;
                fixed_decimal_div_exact(a, b, target_scale).map(|c| (c, target_scale))
            }
            ("add" | "sub" | "mul" | "div" | "rem", None) => match method {
                "add" => lt_interp::host::dec_add((a, sa), (b, sb)),
                "sub" => lt_interp::host::dec_sub((a, sa), (b, sb)),
                "mul" => lt_interp::host::dec_mul((a, sa), (b, sb)),
                "div" => lt_interp::host::dec_div((a, sa), (b, sb)),
                "rem" => lt_interp::host::dec_rem((a, sa), (b, sb)),
                _ => unreachable!(),
            },
            _ => Err(NumError::Overflow),
        }
    })();
    let result = result.and_then(|(coef, scale)| match target {
        Some((_, target_width)) => fixed_decimal_value(coef, scale, target_width),
        None => fixed_decimal_value(coef, scale, width),
    });
    Ok(wrap_num_result(result))
}

fn decimal_unary_result(
    method: &str,
    value: Val,
    target: Option<(u8, lt_hir::DecimalWidth)>,
) -> EvalResult<Val> {
    let value = match unwrap_arith_result(value) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };
    let Some((coef, scale, width)) = decimal_operand(&value) else {
        return Err(format!("decimal.{method} expects a Decimal operand"));
    };
    let (target_scale, target_width) = target.unwrap_or((scale, width));
    let result = decimal_coef_at(coef, scale, target_scale)
        .and_then(|c| match method {
            "neg" => c.checked_neg().ok_or(NumError::Overflow),
            "abs" => c.checked_abs().ok_or(NumError::Overflow),
            _ => Err(NumError::Overflow),
        })
        .and_then(|c| fixed_decimal_value(c, target_scale, target_width));
    Ok(wrap_num_result(result))
}

fn decimal_round_call(method: &str, args: &[Val], expected: Option<&TypeExpr>) -> EvalResult<Val> {
    let Some((target_scale, target_width)) = expected.and_then(decimal_expected_target) else {
        return Err(unsupported_decimal_context(&format!("decimal.{method}")));
    };
    let (vals, mode_arg) = match method {
        "round" => {
            expect_arg(args, 2, "decimal.round")?;
            (&args[..1], &args[1])
        }
        "add_round" | "sub_round" | "mul_round" | "div_round" => {
            expect_arg(args, 3, &format!("decimal.{method}"))?;
            (&args[..2], &args[2])
        }
        _ => return Err(format!("unknown decimal rounding method `{method}`")),
    };
    let mode = rounding_mode_name(mode_arg)
        .ok_or_else(|| format!("decimal.{method} expects a Rounding mode"))?;
    let mut operands: Vec<(i128, u8)> = Vec::with_capacity(vals.len());
    for (index, v) in vals.iter().enumerate() {
        let value = match unwrap_arith_result(v.clone()) {
            Ok(v) => v,
            Err(e) => return Ok(e),
        };
        let operand = match decimal_operand(&value) {
            Some((coef, scale, _)) => (coef, scale),
            None => {
                return Err(format!(
                    "decimal.{method} expects Decimal argument {}",
                    index + 1
                ))
            }
        };
        operands.push(operand);
    }
    let result: Result<(i128, u8), NumError> = (|| -> Result<(i128, u8), NumError> {
        match method {
            "round" => {
                let (coef, from) = operands[0];
                verifier_dec_round_to_scale(coef, from, target_scale, &mode)
                    .map(|c| (c, target_scale))
            }
            "add_round" | "sub_round" => {
                let (a, sa) = operands[0];
                let (b, sb) = operands[1];
                let common = sa.max(sb);
                let combined = (|| -> Result<i128, NumError> {
                    let left =
                        lt_interp::host::dec_align(a, sa, common).ok_or(NumError::Overflow)?;
                    let right =
                        lt_interp::host::dec_align(b, sb, common).ok_or(NumError::Overflow)?;
                    if method == "add_round" {
                        left.checked_add(right).ok_or(NumError::Overflow)
                    } else {
                        left.checked_sub(right).ok_or(NumError::Overflow)
                    }
                })()?;
                verifier_dec_round_to_scale(combined, common, target_scale, &mode)
                    .map(|c| (c, target_scale))
            }
            "mul_round" => {
                let (a, sa) = operands[0];
                let (b, sb) = operands[1];
                let product = a.checked_mul(b).ok_or(NumError::Overflow)?;
                verifier_dec_round_to_scale(product, sa + sb, target_scale, &mode)
                    .map(|c| (c, target_scale))
            }
            "div_round" => {
                let (a, sa) = operands[0];
                let (b, sb) = operands[1];
                if b == 0 {
                    Err(NumError::DivisionByZero)
                } else {
                    let num = a
                        .checked_mul(
                            lt_interp::host::pow10_i128(sb as u32 + target_scale as u32)
                                .ok_or(NumError::Overflow)?,
                        )
                        .ok_or(NumError::Overflow)?;
                    let den = b
                        .checked_mul(
                            lt_interp::host::pow10_i128(sa as u32).ok_or(NumError::Overflow)?,
                        )
                        .ok_or(NumError::Overflow)?;
                    verifier_dec_round_quotient(num, den, &mode).map(|c| (c, target_scale))
                }
            }
            _ => unreachable!(),
        }
    })();
    let result = result.and_then(|(c, s)| fixed_decimal_value(c, s, target_width));
    Ok(wrap_num_result(result))
}

fn decimal_from_int_call(
    method: &str,
    args: &[Val],
    expected: Option<&TypeExpr>,
) -> EvalResult<Option<Val>> {
    if method == "from_json_number" {
        let Some((scale, width)) = expected.and_then(option_decimal_expected_target) else {
            return Err(format!(
                "{}: `decimal.from_json_number` needs a contextual Option<Decimal<S, W>> target",
                UNSUPPORTED_CONSTRUCT
            ));
        };
        expect_arg(args, 1, "decimal.from_json_number")?;
        let Val::JsonNumber(raw) = &args[0] else {
            return Err("decimal.from_json_number expects JsonNumber".to_string());
        };
        return Ok(Some(
            match lt_interp::host::dec_parse_fixed(raw, scale, width) {
                Some(coef) => some(Val::Decimal { coef, scale, width }),
                None => none(),
            },
        ));
    }
    let Some((scale, width)) = expected.and_then(decimal_expected_target) else {
        return Err(unsupported_decimal_context(&format!("decimal.{method}")));
    };
    expect_arg(args, 1, &format!("decimal.{method}"))?;
    let Some(kind) = method.strip_prefix("from_").and_then(IntType::from_name) else {
        return Ok(None);
    };
    let value = match unwrap_arith_result(args[0].clone()) {
        Ok(v) => v,
        Err(e) => return Ok(Some(e)),
    };
    let result: Result<Val, NumError> = (|| {
        let int_value = match &value {
            Val::Fixed { value, .. } => match value {
                IntValue::Signed(n) => *n,
                IntValue::Unsigned(u) => i128::try_from(*u).map_err(|_| NumError::Overflow)?,
            },
            Val::Int(n) => *n,
            _ => return Err(NumError::Overflow),
        };
        let factor = lt_interp::host::pow10_i128(scale as u32).ok_or(NumError::Overflow)?;
        let coef = int_value.checked_mul(factor).ok_or(NumError::Overflow)?;
        let _ = kind;
        fixed_decimal_value(coef, scale, width)
    })();
    Ok(Some(wrap_num_result(result)))
}

/// Verifier-side method dispatch: serves as the public compatibility seam and
/// enforce decimal coefficient width limits on host-method results.
pub fn call_method(
    base: Val,
    method: &str,
    args: &[Val],
    ir: Option<&lt_ir::IrProgram>,
    rt: &mut dyn InterpRuntime,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    let result = lt_interp::value::call_method(base, method, args, ir, rt, ctx)?;
    let needs_decimal_width_check = match &result {
        Val::Decimal { .. } => true,
        Val::Variant { ty, variant, .. } => ty == "Result" && variant == "Ok",
        _ => false,
    };
    if needs_decimal_width_check {
        return check_decimal_result_width(result);
    }
    Ok(result)
}

fn receiver_sugar_candidates(base: &Val, method: &str) -> Option<&'static [&'static str]> {
    match (base, method) {
        (Val::Bytes(_), "encode") | (Val::Str(_), "decode") => Some(&["hex", "base64"]),
        _ => None,
    }
}

fn receiver_sugar_imported_package(rt: &Runtime, candidates: &[&str]) -> Result<String, String> {
    let mut imported: Vec<String> = Vec::new();
    for (_, dep) in &rt.pkg.imports {
        if lt_hir::std_catalog::is_std_package(&dep.name) {
            let name = dep.name.as_str();
            if candidates.contains(&name) && !imported.iter().any(|seen| seen == name) {
                imported.push(name.to_string());
            }
        }
    }
    match imported.as_slice() {
        [single] => Ok(single.clone()),
        [] => Err(format!(
            "{}: receiver method requires `hex :: use \"std\"` or `base64 :: use \"std\"`",
            UNSUPPORTED_CONSTRUCT
        )),
        _ => Err(format!(
            "{}: receiver method is ambiguous because both `hex` and `base64` are imported",
            UNSUPPORTED_CONSTRUCT
        )),
    }
}

fn call_method_with_context(
    base: Val,
    method: &str,
    args: &[Val],
    rt: &mut Runtime,
    ctx: &mut CallCtx,
    expected: Option<&TypeExpr>,
) -> EvalResult<Val> {
    if let Some(candidates) = receiver_sugar_candidates(&base, method) {
        expect_arg(args, 0, method)?;
        let package = receiver_sugar_imported_package(rt, candidates)?;
        return match (package.as_str(), base, method) {
            ("hex", Val::Bytes(bytes), "encode") => Ok(str_(&lt_interp::host::hex_encode(&bytes))),
            ("hex", Val::Str(text), "decode") => Ok(match lt_interp::host::hex_decode(&text) {
                Some(bytes) => some(Val::Bytes(bytes)),
                None => none(),
            }),
            ("base64", Val::Bytes(bytes), "encode") => {
                Ok(str_(&lt_interp::host::base64_encode(&bytes)))
            }
            ("base64", Val::Str(text), "decode") => {
                Ok(match lt_interp::host::base64_decode(&text) {
                    Some(bytes) => some(Val::Bytes(bytes)),
                    None => none(),
                })
            }
            _ => Err(format!(
                "{}: unsupported receiver method `{method}`",
                UNSUPPORTED_CONSTRUCT
            )),
        };
    }
    if matches!(base, Val::Bytes(_) | Val::Str(_)) && matches!(method, "encode" | "decode") {
        return Err(format!(
            "{}: unsupported receiver method `{method}`",
            UNSUPPORTED_CONSTRUCT
        ));
    }
    match (&base, method) {
        (Val::Decimal { .. }, "add" | "sub" | "mul" | "div" | "rem") => {
            expect_arg(args, 1, &format!("decimal.{method}"))?;
            let target = expected.and_then(decimal_expected_target);
            return decimal_binary_result(method, base, args[0].clone(), target);
        }
        (Val::Decimal { .. }, "neg" | "abs") => {
            expect_arg(args, 0, &format!("decimal.{method}"))?;
            let target = expected.and_then(decimal_expected_target);
            return decimal_unary_result(method, base, target);
        }
        (Val::Str(text), "parse") => {
            expect_arg(args, 0, "parse")?;
            return parse_fixed_expected(text, expected, rt.pkg, "parse");
        }
        (Val::Str(text), "parse_decimal") => {
            expect_arg(args, 0, "parse_decimal")?;
            return parse_decimal_expected(text, expected, "parse_decimal");
        }
        (Val::JsonNumber(raw), "to_decimal" | "parse_decimal") => {
            expect_arg(args, 0, method)?;
            return parse_decimal_expected(raw, expected, method);
        }
        _ => {}
    }
    call_method(base, method, args, rt.ir, rt, ctx)
}

fn decimal_method_name(method: &str) -> bool {
    matches!(
        method,
        "add" | "sub" | "mul" | "div" | "rem" | "neg" | "abs"
    )
}

fn decimal_call_arg_expectations(
    method: &str,
    call_args: &[CallArg],
    target: (u8, lt_hir::DecimalWidth),
) -> Vec<Option<TypeExpr>> {
    let (scale, width) = target;
    match method {
        "add" | "sub" | "div" | "rem" | "neg" | "abs" => call_args
            .iter()
            .map(|_| Some(decimal_type_expr(scale, width)))
            .collect(),
        "mul" => call_args
            .iter()
            .map(|arg| {
                decimal_literal_scale(&arg.e).map(|lit_scale| decimal_type_expr(lit_scale, width))
            })
            .collect(),
        _ => vec![None; call_args.len()],
    }
}

fn resolve_arg_expectations(
    callee: &Expr,
    call_args: &[CallArg],
    env: &Env,
    rt: &Runtime,
    expected: Option<&TypeExpr>,
) -> Vec<Option<TypeExpr>> {
    let mut out = vec![None; call_args.len()];
    let decimal_target = expected.and_then(decimal_expected_target);
    match &callee.kind {
        ExprKind::Path(parts) => {
            let name = parts.join(".");
            if let Some(target) = decimal_target {
                let decimal_method = if parts.len() >= 2
                    && (env.has(&parts[0]) || rt.pkg.find_binding_owner(&parts[0]).is_some())
                    && decimal_method_name(parts.last().map(String::as_str).unwrap_or(""))
                {
                    parts.last().cloned()
                } else if let Some((pkg, item)) = crate::support::resolve_std_call(rt.pkg, parts) {
                    (pkg == "decimal" && decimal_method_name(&item)).then_some(item)
                } else if parts.len() == 2
                    && parts[0] == "decimal"
                    && decimal_method_name(&parts[1])
                {
                    Some(parts[1].clone())
                } else {
                    None
                };
                if let Some(method) = decimal_method {
                    return decimal_call_arg_expectations(&method, call_args, target);
                }
            }
            if parts.len() == 1 && matches!(name.as_str(), "Some" | "Ok" | "Err") {
                if let Some(inner) = constructor_inner_expected(expected, &name) {
                    if let Some(slot) = out.first_mut() {
                        *slot = Some(inner);
                    }
                }
                return out;
            }
            if let Some((owner, decl)) = rt.pkg.find_fn_owner(&name) {
                let _ = owner;
                for (idx, (_, pty)) in decl.params.iter().enumerate() {
                    if idx < out.len() {
                        out[idx] = Some(pty.clone());
                    }
                }
            }
        }
        ExprKind::Field { name, .. } => {
            if let Some(target) = decimal_target {
                if decimal_method_name(name) {
                    return decimal_call_arg_expectations(name, call_args, target);
                }
            }
        }
        _ => {}
    }
    out
}

fn eval_call(
    callee: &Expr,
    call_args: &[CallArg],
    env: &Env,
    rt: &mut Runtime,
    ctx: &mut CallCtx,
    expected: Option<&TypeExpr>,
) -> EvalResult<Val> {
    let arg_expectations = resolve_arg_expectations(callee, call_args, env, rt, expected);
    let mut args: Vec<Val> = Vec::new();
    let mut positional_idx = 0usize;
    for (idx, a) in call_args.iter().enumerate() {
        if a.name.is_none() {
            let arg_expected = arg_expectations.get(idx).and_then(|e| e.as_ref());
            args.push(eval_expr_expected(&a.e, env, rt, ctx, arg_expected)?);
            positional_idx += 1;
        }
    }
    let _ = positional_idx;
    if let ExprKind::Field { base, name } = &callee.kind {
        let base_val = eval_expr(base, env, rt, ctx)?;
        return call_method_with_context(base_val, name, &args, rt, ctx, expected);
    }
    if let ExprKind::Path(parts) = &callee.kind {
        // Receiver method: base.len(...) or base.field.method(...).
        if parts.len() >= 2
            && (env.has(&parts[0]) || rt.pkg.find_binding_owner(&parts[0]).is_some())
        {
            let cur = eval_path(&parts[..parts.len() - 1], env, rt, ctx)?;
            let method = parts.last().unwrap().as_str();
            return call_method_with_context(cur, method, &args, rt, ctx, expected);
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
        if let Some(helper) = crate::support::resolve_std_helper(rt.pkg, parts) {
            if helper.std_package == "int" {
                return eval_int_builtin(&helper.item, &args);
            }
            if helper.std_package == "expect" {
                return lt_interp::ir_interp::eval_expect(&helper.item, &args);
            }
            if let Some(v) =
                builtin_module_call(&helper.std_package, &helper.item, &args, rt, ctx, expected)?
            {
                return Ok(v);
            }
        }
        if let Some(op) = name.strip_prefix("int.") {
            return eval_int_builtin(op, &args);
        }
        if parts.len() >= 2
            && !env.has(&parts[0])
            && matches!(
                parts[0].as_str(),
                "list"
                    | "map"
                    | "dict"
                    | "set"
                    | "array"
                    | "option"
                    | "result"
                    | "utf8"
                    | "ascii"
                    | "utf16"
                    | "utf32"
                    | "bytes"
                    | "decimal"
                    | "json"
                    | "ord"
                    | "eq"
                    | "expect"
                    | "display"
            )
        {
            let owner = parts[0].as_str();
            let method = parts[1..].join(".");
            if let Some(v) = builtin_module_call(owner, &method, &args, rt, ctx, expected)? {
                return Ok(v);
            }
        }
        if parts.len() >= 2 {
            let variant = parts[parts.len() - 1].clone();
            let ty = parts[..parts.len() - 1].join(".");
            if rt.pkg.find_enum(&ty).is_some() || ty == "Option" || ty == "Result" {
                let tag = rt.pkg.enum_tag(&ty).unwrap_or(ty);
                return Ok(Val::Variant {
                    ty: tag,
                    variant,
                    payload: args,
                });
            }
        }
        if name == "Entry" {
            let mut fields = BTreeMap::new();
            let has_named = call_args.iter().any(|a| a.name.is_some());
            if has_named {
                for a in call_args {
                    let Some(key) = &a.name else {
                        return Err("Entry mixes named and positional args".to_string());
                    };
                    fields.insert(key.clone(), eval_expr(&a.e, env, rt, ctx)?);
                }
            } else {
                if args.len() != 2 {
                    return Err(format!("Entry expects 2 fields, got {}", args.len()));
                }
                fields.insert("key".to_string(), args[0].clone());
                fields.insert("value".to_string(), args[1].clone());
            }
            if !fields.contains_key("key") || !fields.contains_key("value") {
                return Err("Entry requires key and value fields".to_string());
            }
            return Ok(Val::Struct {
                ty: "Entry".to_string(),
                fields,
            });
        }
        if let Some(struct_decl) = rt.pkg.find_struct(&name).cloned() {
            let struct_tag = rt.pkg.struct_tag(&name).unwrap_or_else(|| name.clone());
            let mut fields = BTreeMap::new();
            let has_named = call_args.iter().any(|a| a.name.is_some());
            if has_named {
                let field_types: HashMap<String, TypeExpr> = struct_decl
                    .fields
                    .iter()
                    .map(|(fname, fty)| (fname.clone(), fty.clone()))
                    .collect();
                for a in call_args {
                    match &a.name {
                        Some(key) => {
                            let expected_field = field_types.get(key);
                            fields.insert(
                                key.clone(),
                                eval_expr_expected(&a.e, env, rt, ctx, expected_field)?,
                            );
                        }
                        None => {
                            return Err(format!("struct {} mixes named and positional args", name))
                        }
                    }
                }
            } else {
                if args.len() != struct_decl.fields.len() {
                    return Err(format!(
                        "struct {} expects {} fields, got {}",
                        name,
                        struct_decl.fields.len(),
                        args.len()
                    ));
                }
                for ((fname, _), value) in struct_decl.fields.iter().zip(args.iter()) {
                    fields.insert(fname.clone(), value.clone());
                }
            }
            for (fname, _) in &struct_decl.fields {
                if !fields.contains_key(fname) {
                    return Err(format!("missing field '{}' in {}", fname, name));
                }
            }
            return Ok(Val::Struct {
                ty: struct_tag,
                fields,
            });
        }
        if parts.len() == 1 && (name == "abs" || name == "min" || name == "max") {
            if name == "abs" {
                if args.len() != 1 {
                    return Err("abs expects Int".to_string());
                }
                if let Some(v) = numeric_i128(&args[0]) {
                    return match v.checked_abs() {
                        Some(a) => Ok(int128(a)),
                        None => Err("NumError.Overflow".to_string()),
                    };
                }
                return Err("abs expects Int".to_string());
            }
            if args.len() != 2 {
                return Err(format!("{} expects two Ints", name));
            }
            match (numeric_i128(&args[0]), numeric_i128(&args[1])) {
                (Some(a), Some(b)) => {
                    return Ok(int128(if name == "min" { a.min(b) } else { a.max(b) }))
                }
                _ => return Err(format!("{} expects two Ints", name)),
            }
        }
        // Generated check_<type> refinement constructor
        let ref_match = rt
            .pkg
            .refines
            .iter()
            .find(|r| format!("check_{}", snake(&r.name)) == name)
            .map(|r| r.name.clone());
        if let Some(ref_name) = ref_match {
            return rt.check_refined(&ref_name, args, ctx);
        }
        // Generated check_<type> constructor for invariant enums
        let enum_match = rt
            .pkg
            .enums
            .iter()
            .find(|e| format!("check_{}", snake(&e.name)) == name)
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
            .find(|s| format!("check_{}", snake(&s.name)) == name)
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
                ty: rt
                    .pkg
                    .struct_tag(&sd.name)
                    .unwrap_or_else(|| sd.name.clone()),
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
        if rt.pkg.find_fn(&name).is_some() {
            return rt.call_fn(&name, args, ctx);
        }
        return Err(format!("unknown function '{}'", name));
    }
    let fn_val = eval_expr(callee, env, rt, ctx)?;
    match fn_val {
        Val::Fn(_) | Val::IrFn(_) => call_callable(&fn_val, args, rt, ctx),
        _ => Err("callee is not callable".to_string()),
    }
}

fn unsupported_builtin_error(label: &str) -> String {
    format!(
        "{}: builtin `{label}` is not implemented",
        UNSUPPORTED_CONSTRUCT
    )
}

fn builtin_module_call(
    owner: &str,
    method: &str,
    args: &[Val],
    rt: &mut Runtime,
    ctx: &mut CallCtx,
    expected: Option<&TypeExpr>,
) -> EvalResult<Option<Val>> {
    if owner == "decimal" && method.starts_with("from_") {
        if let Some(v) = decimal_from_int_call(method, args, expected)? {
            return Ok(Some(v));
        }
    }
    let val = match (owner, method) {
        ("map", "empty") => {
            expect_arg(args, 0, "map.empty")?;
            Val::Map(Vec::new())
        }
        ("set", "empty") => {
            expect_arg(args, 0, "set.empty")?;
            Val::Set(Vec::new())
        }
        ("dict", "empty") => {
            expect_arg(args, 0, "dict.empty")?;
            Val::Dict(Vec::new())
        }
        ("map", "from") => {
            expect_arg(args, 1, "map.from")?;
            let Val::List(items) = &args[0] else {
                return Err("map.from expects a list of entries".to_string());
            };
            let mut out: Vec<(Val, Val)> = Vec::new();
            for item in items {
                let (key, value) = match item {
                    Val::Struct { fields, .. } => {
                        let key = fields
                            .get("key")
                            .or_else(|| fields.get("first"))
                            .cloned()
                            .ok_or_else(|| "map.from entry has no key field".to_string())?;
                        let value = fields
                            .get("value")
                            .or_else(|| fields.get("second"))
                            .cloned()
                            .ok_or_else(|| "map.from entry has no value field".to_string())?;
                        (key, value)
                    }
                    Val::List(pair) if pair.len() == 2 => (pair[0].clone(), pair[1].clone()),
                    _ => return Err("map.from expects Entry(key, value) values".to_string()),
                };
                map_insert(&mut out, key, value, rt.ir);
            }
            Val::Map(out)
        }
        ("expect", _) => {
            return lt_interp::ir_interp::eval_expect(method, args).map(Some);
        }
        ("display", "to_string") => {
            expect_arg(args, 1, "display.to_string")?;
            return Ok(Some(str_(&pretty(&args[0]))));
        }
        ("hex", "encode") => {
            expect_arg(args, 1, "hex.encode")?;
            let Val::Bytes(bytes) = &args[0] else {
                return Err("hex.encode expects Bytes".to_string());
            };
            return Ok(Some(str_(&lt_interp::host::hex_encode(bytes))));
        }
        ("hex", "decode") => {
            expect_arg(args, 1, "hex.decode")?;
            let Val::Str(text) = &args[0] else {
                return Err("hex.decode expects Utf8".to_string());
            };
            return Ok(Some(match lt_interp::host::hex_decode(text) {
                Some(bytes) => some(Val::Bytes(bytes)),
                None => none(),
            }));
        }
        ("base64", "encode") => {
            expect_arg(args, 1, "base64.encode")?;
            let Val::Bytes(bytes) = &args[0] else {
                return Err("base64.encode expects Bytes".to_string());
            };
            return Ok(Some(str_(&lt_interp::host::base64_encode(bytes))));
        }
        ("base64", "decode") => {
            expect_arg(args, 1, "base64.decode")?;
            let Val::Str(text) = &args[0] else {
                return Err("base64.decode expects Utf8".to_string());
            };
            return Ok(Some(match lt_interp::host::base64_decode(text) {
                Some(bytes) => some(Val::Bytes(bytes)),
                None => none(),
            }));
        }
        ("bytes", "empty") => {
            expect_arg(args, 0, "bytes.empty")?;
            return Ok(Some(Val::Bytes(Vec::new())));
        }
        ("bytes", "from_utf8" | "from_ascii") => {
            expect_arg(args, 1, "bytes.from_*")?;
            let Val::Str(text) = &args[0] else {
                return Err("bytes.from_utf8 expects Utf8".to_string());
            };
            if method == "from_ascii" && text.chars().any(|ch| (ch as u32) > 0x7F) {
                return Err("bytes.from_ascii expects ASCII".to_string());
            }
            return Ok(Some(Val::Bytes(text.as_bytes().to_vec())));
        }
        ("bytes", "from_utf16_le" | "from_utf16_be" | "from_utf32_le" | "from_utf32_be") => {
            expect_arg(args, 1, &format!("bytes.{method}"))?;
            let Val::Str(text) = &args[0] else {
                return Err(format!("bytes.{method} expects Utf8"));
            };
            let (kind, little) = match method {
                "from_utf16_le" => (lt_hir::TextType::Utf16, true),
                "from_utf16_be" => (lt_hir::TextType::Utf16, false),
                "from_utf32_le" => (lt_hir::TextType::Utf32, true),
                _ => (lt_hir::TextType::Utf32, false),
            };
            let bytes = lt_interp::host::text_to_bytes(kind, text, little)
                .ok_or_else(|| format!("bytes.{method} invalid text"))?;
            return Ok(Some(Val::Bytes(bytes)));
        }
        ("bytes", method) => {
            if let Some((is_get, bits, signed, little)) = lt_hir::parse_endian_helper(method) {
                if is_get {
                    expect_arg(args, 2, &format!("bytes.{method}"))?;
                    let Val::Bytes(bytes) = &args[0] else {
                        return Err(format!("bytes.{method} expects Bytes"));
                    };
                    let offset = numeric_i128(&args[1]).unwrap_or(-1);
                    let width = (bits / 8) as usize;
                    if offset < 0 || offset as usize + width > bytes.len() {
                        return Ok(Some(none()));
                    }
                    let start = offset as usize;
                    let mut raw: u128 = 0;
                    if little {
                        for i in 0..width {
                            raw |= (bytes[start + i] as u128) << (8 * i);
                        }
                    } else {
                        for i in 0..width {
                            raw = (raw << 8) | bytes[start + i] as u128;
                        }
                    }
                    let ft = lt_hir::fixed_int_for(bits, signed).unwrap_or(lt_hir::FixedInt::U64);
                    let val = fixed_from_bits(ft, raw);
                    return Ok(Some(some(val)));
                } else {
                    expect_arg(args, 3, &format!("bytes.{method}"))?;
                    let Val::Bytes(bytes) = &args[0] else {
                        return Err(format!("bytes.{method} expects Bytes"));
                    };
                    let offset = numeric_i128(&args[1]).unwrap_or(-1);
                    let width = (bits / 8) as usize;
                    if offset < 0 || offset as usize + width > bytes.len() {
                        return Ok(Some(none()));
                    }
                    let ft = lt_hir::fixed_int_for(bits, false).unwrap_or(lt_hir::FixedInt::U64);
                    let raw_u: u128 = match &args[2] {
                        Val::Fixed { value, .. } => match value {
                            IntValue::Signed(n) => (*n as u128) & ft.mask(),
                            IntValue::Unsigned(u) => *u & ft.mask(),
                        },
                        Val::Int(n) => (*n as u128) & ft.mask(),
                        _ => return Err(format!("bytes.{method} expects an integer value")),
                    };
                    let mut out = bytes.clone();
                    let start = offset as usize;
                    for i in 0..width {
                        let byte = ((raw_u >> (8 * i)) & 0xff) as u8;
                        let pos = if little {
                            start + i
                        } else {
                            start + width - 1 - i
                        };
                        out[pos] = byte;
                    }
                    return Ok(Some(some(Val::Bytes(out))));
                }
            }
            if args.is_empty() {
                return Err(format!("bytes.{method} expects a receiver argument"));
            }
            return call_method_with_context(
                args[0].clone(),
                method,
                &args[1..],
                rt,
                ctx,
                expected,
            )
            .map(Some);
        }
        ("decimal", "add" | "sub" | "mul" | "div" | "rem") => {
            expect_arg(args, 2, &format!("decimal.{method}"))?;
            let target = expected.and_then(decimal_expected_target);
            return Ok(Some(decimal_binary_result(
                method,
                args[0].clone(),
                args[1].clone(),
                target,
            )?));
        }
        ("decimal", "neg" | "abs") => {
            expect_arg(args, 1, &format!("decimal.{method}"))?;
            let target = expected.and_then(decimal_expected_target);
            return Ok(Some(decimal_unary_result(method, args[0].clone(), target)?));
        }
        ("decimal", "round" | "add_round" | "sub_round" | "mul_round" | "div_round") => {
            return Ok(Some(decimal_round_call(method, args, expected)?));
        }
        ("json", "number") => {
            expect_arg(args, 1, "json.number")?;
            let Val::Str(text) = &args[0] else {
                return Err("json.number expects Utf8".to_string());
            };
            return Ok(Some(lt_interp::host::json_number_result(text)));
        }
        ("json", "parse") => {
            expect_arg(args, 1, "json.parse")?;
            let Val::Str(text) = &args[0] else {
                return Err("json.parse expects Utf8".to_string());
            };
            let Some(ir) = rt.ir else {
                return Err(format!(
                    "{}: json.parse needs compiler IR",
                    UNSUPPORTED_CONSTRUCT
                ));
            };
            let prelude = ir
                .modules
                .iter()
                .position(|m| m.name == "__core__")
                .unwrap_or(0);
            return Ok(Some(lt_interp::host::json_parse_result(ir, prelude, text)));
        }
        ("json", "stringify") => {
            expect_arg(args, 1, "json.stringify")?;
            let text = lt_interp::host::stringify_value(&args[0], false, 0)
                .map_err(|e| format!("json.stringify: {e}"))?;
            return Ok(Some(str_(&text)));
        }
        ("json", "pretty") => {
            expect_arg(args, 2, "json.pretty")?;
            let indent = numeric_i128(&args[1]).unwrap_or(2).max(0) as usize;
            let text = lt_interp::host::stringify_value(&args[0], true, indent)
                .map_err(|e| format!("json.pretty: {e}"))?;
            return Ok(Some(str_(&text)));
        }
        ("utf8", "parse") => {
            expect_arg(args, 1, "utf8.parse")?;
            let Val::Str(text) = &args[0] else {
                return Err("utf8.parse expects Utf8".to_string());
            };
            return parse_fixed_expected(text, expected, rt.pkg, "utf8.parse").map(Some);
        }
        ("utf8", "parse_decimal") => {
            expect_arg(args, 1, "utf8.parse_decimal")?;
            let Val::Str(text) = &args[0] else {
                return Err("utf8.parse_decimal expects Utf8".to_string());
            };
            return parse_decimal_expected(text, expected, "utf8.parse_decimal").map(Some);
        }
        ("ord", _) | ("eq", _) | ("array", _) => {
            return Err(format!(
                "{}: builtin `{}.{}` is not implemented",
                UNSUPPORTED_CONSTRUCT, owner, method
            ));
        }
        ("list", _)
        | ("map", _)
        | ("dict", _)
        | ("set", _)
        | ("option", _)
        | ("result", _)
        | ("utf8", _)
        | ("ascii", _)
        | ("utf16", _)
        | ("utf32", _) => {
            if args.is_empty() {
                return Err(format!("{}.{} expects a receiver argument", owner, method));
            }
            return call_method_with_context(
                args[0].clone(),
                method,
                &args[1..],
                rt,
                ctx,
                expected,
            )
            .map(Some);
        }
        _ => return Ok(None),
    };
    Ok(Some(val))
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
    let saved_types = std::mem::replace(&mut rt.local_types, f.local_types.clone());
    let saved_ret = rt.current_return_type.take();
    for (i, p) in f.params.iter().enumerate() {
        env.declare(p, args[i].clone(), false);
        rt.declare_local_type(p, None);
    }
    ctx.depth += 1;
    if ctx.depth > 128 {
        ctx.depth -= 1;
        rt.current_return_type = saved_ret;
        rt.local_types = saved_types;
        return Err("call depth exceeded".to_string());
    }
    let result = match &f.body {
        LambdaBody::Block(stmts) => eval_stmts(stmts, &mut env, rt, ctx).map(|r| r.v),
        LambdaBody::Expr(e) => eval_expr(e, &env, rt, ctx),
    };
    let result = match result {
        Err(e) if is_flow_error(&e) => match ctx.flow.take() {
            Some(Flow::Return(v)) | Some(Flow::Propagate(v)) => Ok(v),
            Some(Flow::Break) | Some(Flow::Continue) => {
                Err("break/continue outside loop".to_string())
            }
            None => Err("internal control-flow error".to_string()),
        },
        other => other,
    };
    ctx.depth -= 1;
    rt.current_return_type = saved_ret;
    rt.local_types = saved_types;
    result
}

fn int_bin_legacy(op: &str, a: i128, b: i128) -> Result<i128, String> {
    match op {
        "+" => a
            .checked_add(b)
            .ok_or_else(|| "NumError.Overflow".to_string()),
        "-" => a
            .checked_sub(b)
            .ok_or_else(|| "NumError.Overflow".to_string()),
        "*" => a
            .checked_mul(b)
            .ok_or_else(|| "NumError.Overflow".to_string()),
        "/" => {
            if b == 0 {
                return Err("NumError.DivisionByZero".to_string());
            }
            if a == i128::MIN && b == -1 {
                return Err("NumError.Overflow".to_string());
            }
            Ok(a / b)
        }
        "%" => {
            if b == 0 {
                return Err("NumError.DivisionByZero".to_string());
            }
            if b == -1 {
                Ok(0)
            } else {
                Ok(a % b)
            }
        }
        _ => Err(format!("unknown operator {}", op)),
    }
}

fn unwrap_arith_result(v: Val) -> Result<Val, Val> {
    match v {
        Val::Variant {
            ty,
            variant,
            payload,
        } if ty == "Result" && variant == "Err" => Err(Val::Variant {
            ty,
            variant,
            payload,
        }),
        Val::Variant {
            ty,
            variant,
            payload,
        } if ty == "Result" && variant == "Ok" && payload.len() == 1 => Ok(payload[0].clone()),
        other => Ok(other),
    }
}

fn eval_bin(
    op: &str,
    l: &Expr,
    r: &Expr,
    env: &Env,
    rt: &mut Runtime,
    ctx: &mut CallCtx,
    expected: Option<&TypeExpr>,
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
    let decimal_target = expected.and_then(decimal_expected_target);
    let (l_expected, r_expected) = if let Some((scale, width)) = decimal_target {
        match op {
            "+" | "-" | "/" | "%" => {
                let target = decimal_type_expr(scale, width);
                (Some(target.clone()), Some(target))
            }
            "*" => (
                decimal_literal_scale(l).map(|s| decimal_type_expr(s, width)),
                decimal_literal_scale(r).map(|s| decimal_type_expr(s, width)),
            ),
            _ => (None, None),
        }
    } else {
        let shared = match op {
            "+" | "-" | "/" | "%" => expected.cloned(),
            _ => None,
        };
        (shared.clone(), shared)
    };
    let lv = eval_expr_expected(l, env, rt, ctx, l_expected.as_ref())?;
    let rv = eval_expr_expected(r, env, rt, ctx, r_expected.as_ref())?;
    match op {
        "==" => Ok(bool_(val_eq(&lv, &rv))),
        "!=" => Ok(bool_(!val_eq(&lv, &rv))),
        "<" | "<=" | ">" | ">=" => match numeric_cmp(&lv, &rv) {
            Some(ord) => Ok(bool_(match op {
                "<" => ord.is_lt(),
                "<=" => ord.is_le(),
                ">" => ord.is_gt(),
                ">=" => ord.is_ge(),
                _ => false,
            })),
            None => match (&lv, &rv) {
                (Val::Str(a), Val::Str(b)) => {
                    let ord = a.cmp(b);
                    Ok(bool_(match op {
                        "<" => ord.is_lt(),
                        "<=" => ord.is_le(),
                        ">" => ord.is_gt(),
                        ">=" => ord.is_ge(),
                        _ => false,
                    }))
                }
                (Val::Decimal { .. }, Val::Decimal { .. })
                | (Val::Bytes(_), Val::Bytes(_))
                | (Val::JsonNumber(_), Val::JsonNumber(_)) => {
                    let ord = val_cmp_with_ir(&lv, &rv, rt.ir);
                    Ok(bool_(match op {
                        "<" => ord.is_lt(),
                        "<=" => ord.is_le(),
                        ">" => ord.is_gt(),
                        ">=" => ord.is_ge(),
                        _ => false,
                    }))
                }
                _ => Err("comparison expects Int".to_string()),
            },
        },
        "+" | "-" | "*" | "/" | "%" => {
            if let (Val::Str(a), Val::Str(b), "+") = (&lv, &rv, op) {
                return Ok(Val::Str(format!("{}{}", a, b)));
            }
            let lv = match unwrap_arith_result(lv) {
                Ok(v) => v,
                Err(e) => return Ok(e),
            };
            let rv = match unwrap_arith_result(rv) {
                Ok(v) => v,
                Err(e) => return Ok(e),
            };
            if let (Val::Int(a), Val::Int(b)) = (&lv, &rv) {
                return Ok(int128(int_bin_legacy(op, *a, *b)?));
            }
            if matches!((&lv, &rv), (Val::Decimal { .. }, Val::Decimal { .. })) {
                let method = match op {
                    "+" => "add",
                    "-" => "sub",
                    "*" => "mul",
                    "/" => "div",
                    "%" => "rem",
                    _ => unreachable!(),
                };
                return decimal_binary_result(method, lv, rv, decimal_target);
            }
            let ty = match common_operand(&lv).or_else(|| common_operand(&rv)) {
                Some(t) => t,
                None => return Err(format!("{} expects Ints", op)),
            };
            let a = operand_to_fixed(&lv, ty)?;
            let b = operand_to_fixed(&rv, ty)?;
            if rt.spec_mode {
                let ai = a
                    .as_i128()
                    .ok_or_else(|| "spec integer out of range".to_string())?;
                let bi = b
                    .as_i128()
                    .ok_or_else(|| "spec integer out of range".to_string())?;
                return Ok(int128(int_bin_legacy(op, ai, bi)?));
            }
            let res = match op {
                "+" => checked_add(ty, a, b),
                "-" => checked_sub(ty, a, b),
                "*" => checked_mul(ty, a, b),
                "/" => checked_div(ty, a, b),
                "%" => checked_rem(ty, a, b),
                _ => unreachable!(),
            };
            match res {
                Ok(v) => Ok(ok(fixed(ty, v))),
                Err(e) => Ok(err(num_error(e))),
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
    eval_stmts_with_expected(stmts, env, rt, ctx, None, None)
}

fn eval_stmts_with_expected(
    stmts: &[Stmt],
    env: &mut Env,
    rt: &mut Runtime,
    ctx: &mut CallCtx,
    tail_expected: Option<&TypeExpr>,
    ret_expected: Option<&TypeExpr>,
) -> EvalResult<ExecResult> {
    let mut last = unit();
    for (stmt_idx, s) in stmts.iter().enumerate() {
        let is_last = stmt_idx + 1 == stmts.len();
        ctx.fuel -= 1;
        if ctx.fuel <= 0 {
            return Err("fuel exhausted".to_string());
        }
        match s {
            Stmt::Let {
                name,
                ty,
                mutable,
                e,
            } => {
                let rhs_expected = ty.as_ref().or(if is_last { tail_expected } else { None });
                let v = eval_expr_expected(e, env, rt, ctx, rhs_expected)?;
                let v = match ty {
                    Some(t) => coerce_value_to_type(v, t, rt.pkg)?,
                    None => v,
                };
                env.declare(name, v.clone(), *mutable);
                rt.declare_local_type(name, ty.as_ref());
                last = v;
            }
            Stmt::LetDestructure { mutable, fields, e } => {
                let v = eval_expr(e, env, rt, ctx)?;
                let (ty, values) = match &v {
                    Val::Struct { ty, fields } => (ty.clone(), fields.clone()),
                    _ => return Err("destructuring needs a struct value".to_string()),
                };
                for (field, alias) in fields {
                    let Some(fv) = values.get(field) else {
                        return Err(format!("no field '{}' on {}", field, ty));
                    };
                    let binding = alias.as_deref().unwrap_or(field);
                    env.declare(binding, fv.clone(), *mutable);
                    rt.declare_local_type(binding, None);
                }
                last = v;
            }
            Stmt::Assign { name, e } => {
                let declared = rt.local_declared_type(name);
                let v = eval_expr_expected(e, env, rt, ctx, declared.as_ref())?;
                let v = match &declared {
                    Some(t) => coerce_value_to_type(v, t, rt.pkg)?,
                    None => v,
                };
                env.assign(name, v.clone())?;
                last = v;
            }
            Stmt::Return(e) => {
                let v = match e {
                    Some(expr) => eval_expr_expected(expr, env, rt, ctx, ret_expected)?,
                    None => unit(),
                };
                return Ok(ExecResult { ret: true, v });
            }
            Stmt::Break => {
                ctx.flow = Some(Flow::Break);
                return flow_error();
            }
            Stmt::Continue => {
                ctx.flow = Some(Flow::Continue);
                return flow_error();
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                let iter_val = eval_expr(iter, env, rt, ctx)?;
                let items: Vec<Val> = match iter_val {
                    Val::List(items) | Val::Set(items) => items,
                    Val::Map(entries) | Val::Dict(entries) => {
                        entries.into_iter().map(|(k, _)| k).collect()
                    }
                    _ => {
                        return Err("for expects a List, Set, Map, or Dict".to_string());
                    }
                };
                let mut steps = 0i64;
                for item in items {
                    steps += 1;
                    if steps > 100000 {
                        return Err("loop step limit exceeded".to_string());
                    }
                    env.push();
                    rt.push_type_scope();
                    env.declare(var, item, false);
                    rt.declare_local_type(var, None);
                    let r = eval_stmts_with_expected(body, env, rt, ctx, None, ret_expected);
                    rt.pop_type_scope();
                    env.pop();
                    match r {
                        Ok(r) if r.ret => return Ok(r),
                        Ok(_) => {}
                        Err(e) if is_flow_error(&e) => match ctx.flow.take() {
                            Some(Flow::Return(v)) => {
                                return Ok(ExecResult { ret: true, v });
                            }
                            Some(Flow::Propagate(v)) => {
                                ctx.flow = Some(Flow::Propagate(v));
                                return flow_error();
                            }
                            Some(Flow::Break) => break,
                            Some(Flow::Continue) => continue,
                            None => return Err("internal control-flow error".to_string()),
                        },
                        Err(e) => return Err(e),
                    }
                }
                last = unit();
            }
            Stmt::Expr(e) => {
                let stmt_expected = if is_last { tail_expected } else { None };
                last = eval_expr_expected(e, env, rt, ctx, stmt_expected)?;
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
                let branch_expected = if is_last { tail_expected } else { None };
                if b {
                    env.push();
                    rt.push_type_scope();
                    let r = eval_stmts_with_expected(
                        then_body,
                        env,
                        rt,
                        ctx,
                        branch_expected,
                        ret_expected,
                    );
                    rt.pop_type_scope();
                    env.pop();
                    let r = r?;
                    if r.ret {
                        return Ok(r);
                    }
                    last = r.v;
                } else if let Some(els) = else_body {
                    env.push();
                    rt.push_type_scope();
                    let r =
                        eval_stmts_with_expected(els, env, rt, ctx, branch_expected, ret_expected);
                    rt.pop_type_scope();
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
                    rt.push_type_scope();
                    let r = eval_stmts_with_expected(body, env, rt, ctx, None, ret_expected);
                    rt.pop_type_scope();
                    env.pop();
                    match r {
                        Ok(r) if r.ret => return Ok(r),
                        Ok(_) => {}
                        Err(e) if is_flow_error(&e) => match ctx.flow.take() {
                            Some(Flow::Return(v)) => {
                                return Ok(ExecResult { ret: true, v });
                            }
                            Some(Flow::Propagate(v)) => {
                                ctx.flow = Some(Flow::Propagate(v));
                                return flow_error();
                            }
                            Some(Flow::Break) => break,
                            Some(Flow::Continue) => continue,
                            None => return Err("internal control-flow error".to_string()),
                        },
                        Err(e) => return Err(e),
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
    eval_block_value_expected(stmts, env, rt, ctx, None)
}

fn eval_block_value_expected(
    stmts: &[Stmt],
    env: &Env,
    rt: &mut Runtime,
    ctx: &mut CallCtx,
    expected: Option<&TypeExpr>,
) -> EvalResult<Val> {
    let mut e = Env::from_parent(env);
    e.push();
    rt.push_type_scope();
    let result = eval_stmts_with_expected(stmts, &mut e, rt, ctx, expected, None);
    rt.pop_type_scope();
    match result {
        Ok(r) if r.ret => {
            ctx.flow = Some(Flow::Return(r.v));
            flow_error()
        }
        Ok(r) => Ok(r.v),
        Err(e) => Err(e),
    }
}

fn contract_control_flow_in_expr(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Num(_)
        | ExprKind::Decimal { .. }
        | ExprKind::Bytes(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Path(_)
        | ExprKind::Unsupported { .. } => false,
        ExprKind::Un { e, .. } | ExprKind::Try(e) | ExprKind::Field { base: e, .. } => {
            contract_control_flow_in_expr(e)
        }
        ExprKind::Bin { l, r, .. } => {
            contract_control_flow_in_expr(l) || contract_control_flow_in_expr(r)
        }
        ExprKind::Call { callee, args } => {
            contract_control_flow_in_expr(callee)
                || args.iter().any(|arg| contract_control_flow_in_expr(&arg.e))
        }
        ExprKind::Index { base, index } => {
            contract_control_flow_in_expr(base) || contract_control_flow_in_expr(index)
        }
        ExprKind::Match { scrutinee, arms } => {
            contract_control_flow_in_expr(scrutinee)
                || arms.iter().any(|arm| {
                    arm.guard
                        .as_ref()
                        .is_some_and(contract_control_flow_in_expr)
                        || match &arm.body {
                            MatchBody::Expr(e) => contract_control_flow_in_expr(e),
                            MatchBody::Block(stmts) => contract_control_flow_in_stmts(stmts),
                        }
                })
        }
        ExprKind::List(items) => items.iter().any(contract_control_flow_in_expr),
        ExprKind::Map(entries) | ExprKind::Dict(entries) => entries
            .iter()
            .any(|(k, v)| contract_control_flow_in_expr(k) || contract_control_flow_in_expr(v)),
        ExprKind::Record(fields) => fields
            .iter()
            .any(|(_, value)| contract_control_flow_in_expr(value)),
        ExprKind::Lambda { body, .. } => match body {
            LambdaBody::Expr(e) => contract_control_flow_in_expr(e),
            LambdaBody::Block(stmts) => contract_control_flow_in_stmts(stmts),
        },
        ExprKind::If {
            cond,
            then_body,
            else_body,
        } => {
            contract_control_flow_in_expr(cond)
                || contract_control_flow_in_stmts(then_body)
                || else_body
                    .as_deref()
                    .is_some_and(contract_control_flow_in_stmts)
        }
    }
}

fn contract_control_flow_in_stmts(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|stmt| match stmt {
        Stmt::Return(_) | Stmt::Break | Stmt::Continue => true,
        Stmt::Let { e, .. }
        | Stmt::LetDestructure { e, .. }
        | Stmt::Assign { e, .. }
        | Stmt::Expr(e)
        | Stmt::Assume(e) => contract_control_flow_in_expr(e),
        Stmt::For {
            iter,
            invariant,
            decreases,
            body,
            ..
        } => {
            contract_control_flow_in_expr(iter)
                || invariant
                    .as_ref()
                    .is_some_and(contract_control_flow_in_expr)
                || decreases
                    .as_ref()
                    .is_some_and(contract_control_flow_in_expr)
                || contract_control_flow_in_stmts(body)
        }
        Stmt::If {
            cond,
            then_body,
            else_body,
        } => {
            contract_control_flow_in_expr(cond)
                || contract_control_flow_in_stmts(then_body)
                || else_body
                    .as_deref()
                    .is_some_and(contract_control_flow_in_stmts)
        }
        Stmt::While {
            cond,
            invariant,
            decreases,
            body,
            ..
        } => {
            contract_control_flow_in_expr(cond)
                || invariant
                    .as_ref()
                    .is_some_and(contract_control_flow_in_expr)
                || decreases
                    .as_ref()
                    .is_some_and(contract_control_flow_in_expr)
                || contract_control_flow_in_stmts(body)
        }
    })
}

pub fn eval_contract(
    e: &Expr,
    bindings: &[(String, Val)],
    rt: &mut Runtime,
    ctx: &mut CallCtx,
) -> EvalResult<bool> {
    if contract_control_flow_in_expr(e) {
        ctx.flow = None;
        return Err(format!(
            "{}: control flow is not supported in contract expressions",
            UNSUPPORTED_CONSTRUCT
        ));
    }
    let mut env = Env::new();
    let saved_types = std::mem::replace(&mut rt.local_types, vec![HashMap::new()]);
    let saved_ret = rt.current_return_type.take();
    for (k, v) in bindings {
        env.declare(k, v.clone(), false);
        rt.declare_local_type(k, None);
    }
    let prev_spec = rt.spec_mode;
    rt.spec_mode = true;
    let r_res = eval_expr(e, &env, rt, ctx);
    rt.spec_mode = prev_spec;
    let result = (|| -> EvalResult<bool> {
        let r = match r_res {
            Err(err) if is_flow_error(&err) => {
                let flow = ctx.flow.take();
                if matches!(flow, Some(Flow::Propagate(_))) {
                    return Ok(false);
                }
                return Err(format!(
                    "{}: control flow is not supported in contract expressions",
                    UNSUPPORTED_CONSTRUCT
                ));
            }
            other => other?,
        };
        match r {
            Val::Bool(b) => Ok(b),
            _ => Err("contract clause is not Bool".to_string()),
        }
    })();
    rt.current_return_type = saved_ret;
    rt.local_types = saved_types;
    result
}

fn fixed_from_bits(kind: lt_hir::FixedInt, bits: u128) -> Val {
    let ty = IntType::from_name(kind.name()).unwrap_or(IntType::U64);
    if kind.signed() {
        fixed(ty, IntValue::Signed(kind.to_i128(bits)))
    } else {
        fixed(ty, IntValue::Unsigned(bits & kind.mask()))
    }
}

#[cfg(test)]
mod builtin_order_tests {
    use super::*;

    #[test]
    fn result_variant_ordering_matches_native_targets() {
        let ok = ok(int(0));
        let err = err(str_("x"));
        assert_eq!(val_cmp_with_ir(&ok, &err, None), std::cmp::Ordering::Less);
        let none = none();
        let some = some(int(1));
        assert_eq!(
            val_cmp_with_ir(&none, &some, None),
            std::cmp::Ordering::Less
        );
    }
}
