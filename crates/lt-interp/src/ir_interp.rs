//! Single executable interpreter over the compiler IR (`lt-ir`).
//!
//! Tier 1 property execution, Tier 2 model callbacks and generated runtime
//! `check_<type>` constructors execute `IrModule` functions over `IrExpr` /
//! `IrStmt`. Fixed-width arithmetic follows the compiler's D2 semantics:
//! checked add/sub/mul/div/rem/neg returning `Ok`/`Err(NumError)`, truncating
//! division, dividend-signed remainder, `MIN / -1 == Err(Overflow)` and
//! `MIN % -1 == Ok(0)`.
//!
//! Contract/spec clauses, ghost `spec` helpers and packages whose compiler IR
//! could not be lowered remain on the AST evaluator in `runtime.rs`; this
//! module is authoritative for every compiled procedure call when an IR is
//! attached.

use crate::int::{
    checked_add, checked_div, checked_mul, checked_neg, checked_rem, checked_sub, IntLit, IntType,
    IntValue, NumError,
};
use crate::runtime::{
    flow_error, is_flow_error, CallCtx, CallError, CallErrorKind, CallFrame, Env, EvalResult, Flow,
    InterpRuntime, NativeErrorInfo, NativeKind, UNSUPPORTED_CONSTRUCT,
};
use crate::value::*;
use lt_hir::{DecimalWidth, FixedInt, Ty};
use lt_ir::*;
use std::collections::BTreeMap;

pub const IR_MODEL_PREFIX: &str = "__lt_verify_model_";

pub fn model_fn_name(model: &str, part: &str) -> String {
    format!("{IR_MODEL_PREFIX}{model}__{part}")
}

fn unsupported(what: impl AsRef<str>) -> String {
    format!("{}: {}", UNSUPPORTED_CONSTRUCT, what.as_ref())
}

fn int_type_of(kind: FixedInt) -> IntType {
    match kind {
        FixedInt::U8 => IntType::U8,
        FixedInt::U16 => IntType::U16,
        FixedInt::U32 => IntType::U32,
        FixedInt::U64 => IntType::U64,
        FixedInt::U128 => IntType::U128,
        FixedInt::I8 => IntType::I8,
        FixedInt::I16 => IntType::I16,
        FixedInt::I32 => IntType::I32,
        FixedInt::I64 => IntType::I64,
        FixedInt::I128 => IntType::I128,
    }
}

fn try_convert_signed(n: i128, target: IntType) -> Option<IntValue> {
    if target.is_signed() {
        target.contains_i128(n).then_some(IntValue::Signed(n))
    } else if n >= 0 && target.contains_u128(n as u128) {
        Some(IntValue::Unsigned(n as u128))
    } else {
        None
    }
}

fn try_convert_unsigned(u: u128, target: IntType) -> Option<IntValue> {
    if target.is_signed() {
        let n = i128::try_from(u).ok()?;
        target.contains_i128(n).then_some(IntValue::Signed(n))
    } else {
        target.contains_u128(u).then_some(IntValue::Unsigned(u))
    }
}

fn parse_fixed_value(receiver: &Val, kind: FixedInt) -> EvalResult<Val> {
    let Val::Str(text) = receiver else {
        return Err("Utf8.parse expects Utf8".to_string());
    };
    let trimmed = text.trim_matches(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r'));
    if trimmed.is_empty() {
        return Ok(none());
    }
    let (negative, body) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    if body.is_empty() || !body.bytes().all(|byte| byte.is_ascii_digit()) {
        return Ok(none());
    }
    if !kind.signed() && negative {
        return Ok(none());
    }
    let significant = body.trim_start_matches('0');
    let digits = if significant.is_empty() {
        "0"
    } else {
        significant
    };
    if digits.len() > 39 {
        return Ok(none());
    }
    let Ok(magnitude) = digits.parse::<u128>() else {
        return Ok(none());
    };
    let ty = int_type_of(kind);
    if kind.signed() {
        let max_magnitude = if kind.bits() == 128 {
            1u128 << 127
        } else {
            1u128 << (kind.bits() - 1)
        };
        let value = if negative {
            if magnitude > max_magnitude {
                return Ok(none());
            }
            if magnitude == (1u128 << 127) {
                i128::MIN
            } else {
                -(magnitude as i128)
            }
        } else {
            if magnitude >= max_magnitude {
                return Ok(none());
            }
            magnitude as i128
        };
        Ok(some(fixed(ty, crate::int::IntValue::Signed(value))))
    } else {
        let max = if kind.bits() == 128 {
            u128::MAX
        } else {
            (1u128 << kind.bits()) - 1
        };
        if magnitude > max {
            return Ok(none());
        }
        Ok(some(fixed(ty, crate::int::IntValue::Unsigned(magnitude))))
    }
}

fn fixed_value(kind: FixedInt, bits: u128) -> Val {
    let ty = int_type_of(kind);
    if kind.signed() {
        fixed(ty, IntValue::Signed(kind.to_i128(bits)))
    } else {
        fixed(ty, IntValue::Unsigned(bits & kind.mask()))
    }
}

fn module_key(ir: &IrProgram, module: usize) -> String {
    let Some(m) = ir.modules.get(module) else {
        return format!("module#{module}");
    };
    let name = m.name.clone();
    let count = ir.modules.iter().filter(|x| x.name == name).count();
    if count > 1 {
        format!("{}#{}", m.name, module)
    } else {
        m.name.clone()
    }
}

pub fn named_tag(ir: &IrProgram, module: usize, name: &str) -> String {
    if module == usize::MAX {
        return name.to_string();
    }
    if let Some(m) = ir.modules.get(module) {
        if m.is_prelude {
            return name.to_string();
        }
    }
    format!("{}::{}", module_key(ir, module), name)
}

fn coerce_fixed(v: Val, target: IntType) -> EvalResult<Val> {
    match v {
        Val::Int(n) => {
            if target.is_signed() {
                if target.contains_i128(n) {
                    Ok(fixed(target, IntValue::Signed(n)))
                } else {
                    Err(format!("value {} out of range for {}", n, target.name()))
                }
            } else if n >= 0 && target.contains_u128(n as u128) {
                Ok(fixed(target, IntValue::Unsigned(n as u128)))
            } else {
                Err(format!("value {} out of range for {}", n, target.name()))
            }
        }
        Val::Fixed { ty: vt, value } => {
            if vt == target {
                Ok(fixed(target, value))
            } else {
                match value.as_i128() {
                    Some(n) if target.is_signed() && target.contains_i128(n) => {
                        Ok(fixed(target, IntValue::Signed(n)))
                    }
                    _ => match value.as_u128() {
                        Some(u) if !target.is_signed() && target.contains_u128(u) => {
                            Ok(fixed(target, IntValue::Unsigned(u)))
                        }
                        _ => Err(format!("value out of range for {}", target.name())),
                    },
                }
            }
        }
        other => Ok(other),
    }
}

fn coerce_hir(ty: &Ty, v: Val) -> EvalResult<Val> {
    match ty {
        Ty::Fixed(kind) => coerce_fixed(v, int_type_of(*kind)),
        _ => Ok(v),
    }
}

fn fixed_operand(v: &Val, target: IntType) -> EvalResult<IntValue> {
    match v {
        Val::Fixed { ty, value } if *ty == target => Ok(*value),
        Val::Fixed { value, .. } => {
            if target.is_signed() {
                value
                    .as_i128()
                    .filter(|n| target.contains_i128(*n))
                    .map(IntValue::Signed)
                    .ok_or_else(|| format!("value out of range for {}", target.name()))
            } else {
                value
                    .as_u128()
                    .filter(|u| target.contains_u128(*u))
                    .map(IntValue::Unsigned)
                    .ok_or_else(|| format!("value out of range for {}", target.name()))
            }
        }
        Val::Int(n) => {
            if target.is_signed() {
                if target.contains_i128(*n) {
                    Ok(IntValue::Signed(*n))
                } else {
                    Err(format!("value {} out of range for {}", n, target.name()))
                }
            } else if *n >= 0 && target.contains_u128(*n as u128) {
                Ok(IntValue::Unsigned(*n as u128))
            } else {
                Err(format!("value {} out of range for {}", n, target.name()))
            }
        }
        _ => Err("expected fixed-width integer".to_string()),
    }
}

fn wrap_arith_result(ty: &Ty, result: Result<Val, NumError>) -> EvalResult<Val> {
    if matches!(ty, Ty::Result(_, _)) {
        match result {
            Ok(v) => Ok(ok(v)),
            Err(e) => Ok(err(num_error(e))),
        }
    } else {
        match result {
            Ok(v) => Ok(v),
            Err(e) => Err(format!("NumError.{}", e.as_str())),
        }
    }
}

fn eval_fixed_bin(
    op: BinOp,
    kind: FixedInt,
    receiver: Val,
    args: &[Val],
    ty: &Ty,
) -> EvalResult<Val> {
    if args.len() != 1 {
        return Err(format!("fixed {:?} expects 1 argument", op));
    }
    let target = int_type_of(kind);
    let a = fixed_operand(&receiver, target)?;
    let b = fixed_operand(&args[0], target)?;
    let r = match op {
        BinOp::Add => checked_add(target, a, b),
        BinOp::Sub => checked_sub(target, a, b),
        BinOp::Mul => checked_mul(target, a, b),
        BinOp::Div => checked_div(target, a, b),
        BinOp::Rem => checked_rem(target, a, b),
        _ => return Err(format!("unsupported fixed operator {:?}", op)),
    };
    wrap_arith_result(ty, r.map(|v| fixed(target, v)))
}

fn eval_fixed_neg(kind: FixedInt, receiver: Val, ty: &Ty) -> EvalResult<Val> {
    let target = int_type_of(kind);
    let a = fixed_operand(&receiver, target)?;
    wrap_arith_result(ty, checked_neg(target, a).map(|v| fixed(target, v)))
}

fn eval_fixed_abs(kind: FixedInt, receiver: Val, ty: &Ty) -> EvalResult<Val> {
    let target = int_type_of(kind);
    let a = fixed_operand(&receiver, target)?;
    let result = match a {
        IntValue::Signed(n) => {
            if n == target.min_i128() {
                Err(NumError::Overflow)
            } else {
                Ok(IntValue::Signed(n.abs()))
            }
        }
        IntValue::Unsigned(u) => Ok(IntValue::Unsigned(u)),
    };
    wrap_arith_result(ty, result.map(|v| fixed(target, v)))
}

fn eval_int_bin(op: BinOp, a: Val, b: Val, ty: &Ty) -> EvalResult<Val> {
    let x = match a {
        Val::Int(v) => v,
        other => match numeric_i128_local(&other) {
            Some(v) => v,
            None => return Err(format!("{:?} expects Ints", op)),
        },
    };
    let y = match b {
        Val::Int(v) => v,
        other => match numeric_i128_local(&other) {
            Some(v) => v,
            None => return Err(format!("{:?} expects Ints", op)),
        },
    };
    let result = match op {
        BinOp::Add => x.checked_add(y).ok_or(NumError::Overflow),
        BinOp::Sub => x.checked_sub(y).ok_or(NumError::Overflow),
        BinOp::Mul => x.checked_mul(y).ok_or(NumError::Overflow),
        BinOp::Div => {
            if y == 0 {
                Err(NumError::DivisionByZero)
            } else if x == i128::MIN && y == -1 {
                Err(NumError::Overflow)
            } else {
                Ok(x / y)
            }
        }
        BinOp::Rem => {
            if y == 0 {
                Err(NumError::DivisionByZero)
            } else if y == -1 {
                Ok(0)
            } else {
                Ok(x % y)
            }
        }
        _ => return Err(format!("unsupported operator {:?}", op)),
    };
    wrap_arith_result(ty, result.map(int128))
}

fn numeric_i128_local(v: &Val) -> Option<i128> {
    match v {
        Val::Int(n) => Some(*n),
        Val::Fixed { value, .. } => value.as_i128(),
        _ => None,
    }
}

fn unwrap_result_operand(v: Val) -> Result<Val, Val> {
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

fn normalize_option_result_variant(value_ty: &str, pattern: &str) -> String {
    if value_ty == "Option" || value_ty == "Result" {
        match pattern.to_ascii_lowercase().as_str() {
            "some" => "Some".to_string(),
            "none" => "None".to_string(),
            "ok" => "Ok".to_string(),
            "err" => "Err".to_string(),
            _ => pattern.to_string(),
        }
    } else {
        pattern.to_string()
    }
}

fn match_pattern(pattern: &IrPattern, value: &Val, bindings: &mut Vec<(String, Val)>) -> bool {
    match pattern {
        IrPattern::Wildcard => true,
        IrPattern::Binding { name, .. } => {
            bindings.push((name.clone(), value.clone()));
            true
        }
        IrPattern::Struct { fields, .. } => {
            let Val::Struct { fields: actual, .. } = value else {
                return false;
            };
            for (fname, _, fpat) in fields {
                let Some(fval) = actual.get(fname) else {
                    return false;
                };
                if !match_pattern(fpat, fval, bindings) {
                    return false;
                }
            }
            true
        }
        IrPattern::Variant { variant, args, .. } => {
            let Val::Variant {
                ty,
                variant: actual_variant,
                payload,
            } = value
            else {
                return false;
            };
            let expected = normalize_option_result_variant(ty, variant);
            if *actual_variant != expected || payload.len() != args.len() {
                return false;
            }
            for (pat, val) in args.iter().zip(payload.iter()) {
                if !match_pattern(pat, val, bindings) {
                    return false;
                }
            }
            true
        }
        IrPattern::Literal { value: lit, .. } => {
            let expected = match lit {
                IrExpr::Bool(value) => bool_(*value),
                IrExpr::Int(value) => Val::Int(*value as i128),
                IrExpr::FixedInt { ty, bits } => fixed_value(*ty, *bits),
                IrExpr::Str { value, .. } => str_(value),
                IrExpr::Bytes { value, .. } => Val::Bytes(value.clone()),
                IrExpr::Decimal(value) => Val::Decimal {
                    coef: value.coef,
                    scale: value.scale,
                    width: DecimalWidth::I128,
                },
                IrExpr::DecimalFixed { value, ty } => Val::Decimal {
                    coef: value.coef,
                    scale: value.scale,
                    width: match ty {
                        Ty::DecimalFixed { width, .. } => *width,
                        _ => DecimalWidth::I128,
                    },
                },
                _ => return false,
            };
            val_eq(value, &expected)
        }
    }
}

fn display_ty_short(ty: &str) -> &str {
    ty.rsplit("::").next().unwrap_or(ty)
}

fn find_ir_struct_decl<'a>(ir: &'a IrProgram, tag: &str) -> Option<&'a IrStruct> {
    for module in &ir.modules {
        for decl in &module.structs {
            if named_tag(ir, module.id, &decl.name) == tag {
                return Some(decl);
            }
        }
    }
    None
}

fn find_to_string_override(ir: &IrProgram, tag: &str) -> Option<(usize, usize)> {
    for module in &ir.modules {
        for (index, function) in module.functions.iter().enumerate() {
            if function.name != "to_string" || !function.is_receiver {
                continue;
            }
            if let Some(Ty::Named(name, _)) = function.params.first().map(|param| &param.ty) {
                if named_tag(ir, module.id, &name.name) == tag {
                    return Some((module.id, index));
                }
            }
        }
    }
    None
}

fn display_value(
    rt: &mut dyn InterpRuntime,
    ir: Option<&IrProgram>,
    ctx: &mut CallCtx,
    v: &Val,
    depth: usize,
) -> EvalResult<String> {
    if depth > 128 {
        return Ok(pretty(v));
    }
    if let (Some(ir), Val::Struct { ty, .. } | Val::Variant { ty, .. }) = (ir, v) {
        let short = display_ty_short(ty);
        if short != "Option" && short != "Result" {
            if let Some((module, index)) = find_to_string_override(ir, ty) {
                let rendered = call_ir_fn_index(rt, ir, module, index, vec![v.clone()], ctx)?;
                return match rendered {
                    Val::Str(s) => Ok(s),
                    other => Ok(pretty(&other)),
                };
            }
        }
    }
    match v {
        Val::Str(s) => Ok(s.clone()),
        Val::Bool(b) => Ok(b.to_string()),
        Val::Int(n) => Ok(n.to_string()),
        Val::Fixed { value, .. } => Ok(value.to_string_radix10()),
        Val::Unit => Ok("()".to_string()),
        Val::List(items) => {
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                parts.push(display_value(rt, ir, ctx, item, depth + 1)?);
            }
            Ok(format!("List({})", parts.join(", ")))
        }
        Val::Map(entries) => {
            let mut parts = Vec::with_capacity(entries.len());
            for (key, item) in entries {
                let key = display_value(rt, ir, ctx, key, depth + 1)?;
                let item = display_value(rt, ir, ctx, item, depth + 1)?;
                parts.push(format!("{key}: {item}"));
            }
            Ok(format!("Map({})", parts.join(", ")))
        }
        Val::Dict(entries) => {
            let mut parts = Vec::with_capacity(entries.len());
            for (key, item) in entries {
                let key = display_value(rt, ir, ctx, key, depth + 1)?;
                let item = display_value(rt, ir, ctx, item, depth + 1)?;
                parts.push(format!("{key}: {item}"));
            }
            Ok(format!("Dict({})", parts.join(", ")))
        }
        Val::Set(items) => {
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                parts.push(display_value(rt, ir, ctx, item, depth + 1)?);
            }
            Ok(format!("Set({})", parts.join(", ")))
        }
        Val::Struct { ty, fields } => {
            let name = display_ty_short(ty).to_string();
            if fields.is_empty() {
                return Ok(name);
            }
            let ordered: Vec<(String, &Val)> = if let Some(ir) = ir {
                match find_ir_struct_decl(ir, ty) {
                    Some(decl) => decl
                        .fields
                        .iter()
                        .filter_map(|field| {
                            fields
                                .get(&field.name)
                                .map(|value| (field.name.clone(), value))
                        })
                        .collect(),
                    None => fields.iter().map(|(k, v)| (k.clone(), v)).collect(),
                }
            } else {
                fields.iter().map(|(k, v)| (k.clone(), v)).collect()
            };
            let mut parts = Vec::with_capacity(ordered.len());
            for (key, item) in ordered {
                let item = display_value(rt, ir, ctx, item, depth + 1)?;
                parts.push(format!("{key}: {item}"));
            }
            Ok(format!("{name}({})", parts.join(", ")))
        }
        Val::Variant {
            ty,
            variant,
            payload,
        } => {
            let shown_ty = display_ty_short(ty);
            if shown_ty == "Option" || shown_ty == "Result" {
                if payload.is_empty() {
                    return Ok(variant.clone());
                }
                let inner = display_value(rt, ir, ctx, &payload[0], depth + 1)?;
                return Ok(format!("{variant}({inner})"));
            }
            if payload.is_empty() {
                return Ok(format!("{shown_ty}.{variant}"));
            }
            let mut parts = Vec::with_capacity(payload.len());
            for item in payload {
                parts.push(display_value(rt, ir, ctx, item, depth + 1)?);
            }
            Ok(format!("{}.{}({})", shown_ty, variant, parts.join(", ")))
        }
        Val::Decimal { coef, scale, .. } => Ok(crate::host::dec_format(*coef, *scale)),
        Val::Bytes(items) => {
            let parts: Vec<String> = items.iter().map(|b| b.to_string()).collect();
            Ok(format!("Bytes({})", parts.join(", ")))
        }
        Val::JsonNumber(raw) => Ok(raw.clone()),
        Val::Fn(_) | Val::IrFn(_) => Ok("<fn>".to_string()),
    }
}

pub fn eval_expect(name: &str, args: &[Val]) -> EvalResult<Val> {
    match name {
        "eq" | "equal" => {
            if args.len() != 2 {
                return Err(format!("expect.eq expects 2 arguments, got {}", args.len()));
            }
            if val_eq(&args[0], &args[1]) {
                Ok(unit())
            } else {
                Err(format!(
                    "expectation failed: {} == {}",
                    pretty(&args[0]),
                    pretty(&args[1])
                ))
            }
        }
        "not_equal" => {
            if args.len() != 2 {
                return Err(format!(
                    "expect.not_equal expects 2 arguments, got {}",
                    args.len()
                ));
            }
            if !val_eq(&args[0], &args[1]) {
                Ok(unit())
            } else {
                Err(format!(
                    "expectation failed: {} != {}",
                    pretty(&args[0]),
                    pretty(&args[1])
                ))
            }
        }
        "true" | "false" => {
            if args.len() != 1 {
                return Err(format!(
                    "expect.{} expects 1 argument, got {}",
                    name,
                    args.len()
                ));
            }
            let expected = name == "true";
            match &args[0] {
                Val::Bool(actual) if *actual == expected => Ok(unit()),
                Val::Bool(actual) => Err(format!(
                    "expectation failed: expect.{} got {}",
                    name, actual
                )),
                other => Err(format!(
                    "expect.{} expects Bool, got {}",
                    name,
                    val_kind_local(other)
                )),
            }
        }
        "some" | "none" | "ok" | "err" => {
            if args.len() != 1 {
                return Err(format!(
                    "expect.{} expects 1 argument, got {}",
                    name,
                    args.len()
                ));
            }
            let matched = match (name, &args[0]) {
                ("some", Val::Variant { ty, variant, .. }) => ty == "Option" && variant == "Some",
                ("none", Val::Variant { ty, variant, .. }) => ty == "Option" && variant == "None",
                ("ok", Val::Variant { ty, variant, .. }) => ty == "Result" && variant == "Ok",
                ("err", Val::Variant { ty, variant, .. }) => ty == "Result" && variant == "Err",
                _ => false,
            };
            if matched {
                Ok(unit())
            } else {
                let expected = match name {
                    "some" => "Some(_)",
                    "none" => "None",
                    "ok" => "Ok(_)",
                    _ => "Err(_)",
                };
                Err(format!(
                    "expectation failed: expected {expected}, got {}",
                    pretty(&args[0])
                ))
            }
        }
        "contains" => {
            if args.len() != 2 {
                return Err(format!(
                    "expect.contains expects 2 arguments, got {}",
                    args.len()
                ));
            }
            let found = match &args[0] {
                Val::Str(text) => matches!(&args[1], Val::Str(needle) if text.contains(needle)),
                Val::List(items) | Val::Set(items) => {
                    items.iter().any(|item| val_eq(item, &args[1]))
                }
                Val::Map(entries) | Val::Dict(entries) => {
                    entries.iter().any(|(key, _)| val_eq(key, &args[1]))
                }
                _ => return Err("expect.contains expects a container or Utf8 haystack".to_string()),
            };
            if found {
                Ok(unit())
            } else {
                Err(format!(
                    "expectation failed: container does not contain {}",
                    pretty(&args[1])
                ))
            }
        }
        other => Err(unsupported(format!("expect.{}", other))),
    }
}

fn eval_predicate_int_literal(raw: &str, ty: &Ty, negated: bool) -> EvalResult<Val> {
    let (raw_negated, digits) = if let Some(rest) = raw.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = raw.strip_prefix('+') {
        (false, rest)
    } else {
        (false, raw)
    };
    let magnitude = lt_hir::parse_integer_magnitude(digits)
        .map_err(|_| format!("invalid predicate integer literal `{raw}`"))?;
    let lit = IntLit {
        neg: (raw_negated ^ negated) && magnitude != 0,
        mag: magnitude,
    };
    if let Ty::Fixed(kind) = ty {
        let target = int_type_of(*kind);
        let value = lit
            .to_typed_value(target)
            .ok_or_else(|| format!("literal out of range for {}", target.name()))?;
        Ok(fixed(target, value))
    } else if let Some(n) = lit.to_i128() {
        Ok(int128(n))
    } else if let Some(u) = lit.to_u128() {
        Ok(fixed(IntType::U128, IntValue::Unsigned(u)))
    } else {
        Err("predicate integer out of range".to_string())
    }
}

fn eval_predicate(pred: &IrPredicate, env: &Env, ir: &IrProgram) -> EvalResult<Val> {
    match pred {
        IrPredicate::Bool(b) => Ok(bool_(*b)),
        IrPredicate::Int { raw, ty } => eval_predicate_int_literal(raw, ty, false),
        IrPredicate::Str { value, .. } => Ok(str_(value)),
        IrPredicate::Var { name, .. } => env
            .get(name)
            .ok_or_else(|| format!("unknown predicate variable `{name}`")),
        IrPredicate::Field { base, name, .. } => {
            let b = eval_predicate(base, env, ir)?;
            match b {
                Val::Struct { ty, fields } => fields
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("no field '{}' on {}", name, ty)),
                Val::Map(entries) => map_get(&entries, &str_(name), Some(ir))
                    .ok_or_else(|| format!("no map entry for '{}'", name)),
                Val::Dict(entries) => dict_get(&entries, &str_(name))
                    .ok_or_else(|| format!("no dict entry for '{}'", name)),
                other => Err(format!(
                    "cannot access .{} on {}",
                    name,
                    val_kind_local(&other)
                )),
            }
        }
        IrPredicate::Variant {
            module: owner,
            enum_name,
            variant,
            ..
        } => Ok(Val::Variant {
            ty: named_tag(ir, *owner, enum_name),
            variant: variant.clone(),
            payload: Vec::new(),
        }),
        IrPredicate::Unary { op, value, .. } => {
            // Lowering represents a negated numeric literal as `Neg(Int(raw))`.
            // Parse the combined `-raw` first so signed minimum literals
            // (`-128` for I8, i64/i128 minima) range-check as the negative
            // value instead of overflowing the positive literal.
            if matches!(op, UnOp::Neg) {
                if let IrPredicate::Int { raw, ty } = value.as_ref() {
                    return eval_predicate_int_literal(raw, ty, true);
                }
            }
            let v = eval_predicate(value, env, ir)?;
            match op {
                UnOp::Not => match v {
                    Val::Bool(b) => Ok(bool_(!b)),
                    _ => Err("! expects Bool".to_string()),
                },
                UnOp::Neg => match numeric_i128_local(&v) {
                    Some(n) => n
                        .checked_neg()
                        .map(int128)
                        .ok_or_else(|| "NumError.Overflow".to_string()),
                    None => Err("unary - expects Int".to_string()),
                },
            }
        }
        IrPredicate::Binary { op, lhs, rhs, .. } => {
            if matches!(op, BinOp::And) {
                let l = eval_predicate(lhs, env, ir)?;
                return match l {
                    Val::Bool(false) => Ok(bool_(false)),
                    Val::Bool(true) => match eval_predicate(rhs, env, ir)? {
                        Val::Bool(b) => Ok(bool_(b)),
                        _ => Err("&& expects Bool".to_string()),
                    },
                    _ => Err("&& expects Bool".to_string()),
                };
            }
            if matches!(op, BinOp::Or) {
                let l = eval_predicate(lhs, env, ir)?;
                return match l {
                    Val::Bool(true) => Ok(bool_(true)),
                    Val::Bool(false) => match eval_predicate(rhs, env, ir)? {
                        Val::Bool(b) => Ok(bool_(b)),
                        _ => Err("|| expects Bool".to_string()),
                    },
                    _ => Err("|| expects Bool".to_string()),
                };
            }
            let l = eval_predicate(lhs, env, ir)?;
            let r = eval_predicate(rhs, env, ir)?;
            match op {
                BinOp::Eq => Ok(bool_(val_eq(&l, &r))),
                BinOp::Ne => Ok(bool_(!val_eq(&l, &r))),
                BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    let ord = match numeric_cmp(&l, &r) {
                        Some(ord) => ord,
                        None => match (&l, &r) {
                            (Val::Str(a), Val::Str(b)) => a.cmp(b),
                            _ => return Err("comparison expects Int".to_string()),
                        },
                    };
                    Ok(bool_(match op {
                        BinOp::Lt => ord.is_lt(),
                        BinOp::Le => ord.is_le(),
                        BinOp::Gt => ord.is_gt(),
                        BinOp::Ge => ord.is_ge(),
                        _ => unreachable!(),
                    }))
                }
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                    let (Some(a), Some(b)) = (numeric_i128_local(&l), numeric_i128_local(&r))
                    else {
                        return Err("arithmetic expects Int".to_string());
                    };
                    let out = match op {
                        BinOp::Add => a.checked_add(b),
                        BinOp::Sub => a.checked_sub(b),
                        BinOp::Mul => a.checked_mul(b),
                        BinOp::Div => {
                            if b == 0 {
                                None
                            } else {
                                a.checked_div(b)
                            }
                        }
                        BinOp::Rem => {
                            if b == 0 {
                                None
                            } else {
                                a.checked_rem(b)
                            }
                        }
                        _ => unreachable!(),
                    };
                    out.map(int128)
                        .ok_or_else(|| "NumError.Overflow".to_string())
                }
                _ => Err(format!("unsupported predicate binary op {:?}", op)),
            }
        }
        IrPredicate::Unsupported { reason } => Err(unsupported(reason)),
    }
}

fn val_kind_local(v: &Val) -> &'static str {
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

pub fn eval_ir_binding(
    rt: &mut dyn InterpRuntime,
    ir: &IrProgram,
    module: usize,
    name: &str,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    let Some(module_decl) = ir.modules.get(module) else {
        return Err(format!("unknown IR module {}", module));
    };
    let Some(binding) = module_decl.bindings.iter().find(|b| b.name == name) else {
        return Err(format!("unknown binding '{}'", name));
    };
    let binding = binding.clone();
    let frame = CallFrame {
        module,
        item: binding.name.clone(),
    };
    if binding.is_native || module_decl.is_native {
        if ctx.error_frames.is_none() {
            let mut frames = ctx.frames.clone();
            frames.push(frame);
            ctx.capture_frames(&frames);
        }
        if ctx.native_error.is_none() {
            ctx.native_error = Some(NativeErrorInfo {
                module,
                item: binding.name.clone(),
                kind: NativeKind::Binding,
            });
        }
        return Err(unsupported(format!("native binding `{}`", name)));
    }
    let cache_key = format!("ir:{}::{}", module_key(ir, module), name);
    if let Some(v) = rt.binding_cache_get(&cache_key) {
        return Ok(v);
    }
    if rt.binding_stack_contains(&cache_key) {
        return Err(format!("binding cycle at '{}'", name));
    }
    rt.binding_stack_push(cache_key.clone());
    let mut env = Env::new();
    ctx.frames.push(frame);
    let result = eval_ir_expr(&binding.value, &mut env, rt, ir, module, ctx)
        .and_then(|v| coerce_hir(&binding.ty, v));
    if result.is_err() {
        let frames = ctx.frames.clone();
        ctx.capture_frames(&frames);
    }
    ctx.frames.pop();
    rt.binding_stack_pop();
    let value = result?;
    rt.binding_cache_insert(cache_key, value.clone());
    Ok(value)
}

fn try_generated_check(
    ir: &IrProgram,
    module: usize,
    name: &str,
    args: &[Val],
) -> EvalResult<Option<Val>> {
    let Some(m) = ir.modules.get(module) else {
        return Ok(None);
    };
    if let Some(r) = m
        .refines
        .iter()
        .find(|r| runtime_check_name(&r.name) == name)
    {
        if args.len() != 1 {
            return Err(format!("{} takes 1 arg, got {}", name, args.len()));
        }
        let mut env = Env::new();
        env.declare("self", args[0].clone(), false);
        let v = eval_predicate(&r.predicate, &env, ir)?;
        return match v {
            Val::Bool(true) => Ok(Some(some(args[0].clone()))),
            Val::Bool(false) => Ok(Some(none())),
            _ => Err("refinement predicate is not Bool".to_string()),
        };
    }
    if let Some(s) = m
        .structs
        .iter()
        .find(|s| runtime_check_name(&s.name) == name)
    {
        if args.len() != s.fields.len() {
            return Err(format!(
                "{} expects {} args, got {}",
                name,
                s.fields.len(),
                args.len()
            ));
        }
        let mut fields = BTreeMap::new();
        for (field, val) in s.fields.iter().zip(args.iter()) {
            fields.insert(field.name.clone(), val.clone());
        }
        let sv = Val::Struct {
            ty: named_tag(ir, module, &s.name),
            fields: fields.clone(),
        };
        let Some(invariant) = &s.invariant else {
            return Ok(Some(some(sv)));
        };
        let mut env = Env::new();
        for (k, v) in &fields {
            env.declare(k, v.clone(), false);
        }
        env.declare("self", sv.clone(), false);
        return match eval_predicate(invariant, &env, ir)? {
            Val::Bool(true) => Ok(Some(some(sv))),
            Val::Bool(false) => Ok(Some(none())),
            _ => Err("struct invariant is not Bool".to_string()),
        };
    }
    if let Some(e) = m.enums.iter().find(|e| runtime_check_name(&e.name) == name) {
        if args.len() != 1 {
            return Err(format!("{} takes 1 arg, got {}", name, args.len()));
        }
        let Some(invariant) = &e.invariant else {
            return Ok(Some(some(args[0].clone())));
        };
        let mut env = Env::new();
        env.declare("self", args[0].clone(), false);
        return match eval_predicate(invariant, &env, ir)? {
            Val::Bool(true) => Ok(Some(some(args[0].clone()))),
            Val::Bool(false) => Ok(Some(none())),
            _ => Err("enum invariant is not Bool".to_string()),
        };
    }
    Ok(None)
}

fn receiver_matches_arg(ir: &IrProgram, param: &Ty, arg: Option<&Val>) -> bool {
    let Ty::Named(name, _) = param else {
        return false;
    };
    let expected = named_tag(ir, name.module, &name.name);
    match arg {
        Some(Val::Struct { ty, .. }) | Some(Val::Variant { ty, .. }) => *ty == expected,
        _ => false,
    }
}

fn select_function_index(
    ir: &IrProgram,
    module: &IrModule,
    name: &str,
    args: &[Val],
) -> Result<usize, String> {
    let candidates: Vec<usize> = module
        .functions
        .iter()
        .enumerate()
        .filter(|(_, function)| function.name == name)
        .map(|(index, _)| index)
        .collect();
    if candidates.is_empty() {
        return Err(format!("unknown function '{}'", name));
    }
    if candidates.len() == 1 {
        return Ok(candidates[0]);
    }
    let matching: Vec<usize> = candidates
        .iter()
        .copied()
        .filter(|index| {
            let function = &module.functions[*index];
            function.params.len() == args.len()
                && function
                    .params
                    .first()
                    .is_some_and(|param| receiver_matches_arg(ir, &param.ty, args.first()))
        })
        .collect();
    match matching.as_slice() {
        [index] => Ok(*index),
        _ => Err(format!(
            "ambiguous function '{}': arguments do not select a unique overload",
            name
        )),
    }
}

pub fn call_ir_fn(
    rt: &mut dyn InterpRuntime,
    ir: &IrProgram,
    module: usize,
    name: &str,
    args: Vec<Val>,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    if let Some(v) = try_generated_check(ir, module, name, &args)? {
        return Ok(v);
    }
    let Some(m) = ir.modules.get(module) else {
        return Err(format!("unknown IR module {}", module));
    };
    let index = select_function_index(ir, m, name, &args)?;
    call_ir_fn_index(rt, ir, module, index, args, ctx)
}

/// Invoke a specific function declaration index in `ir.modules[module]`.
pub fn call_ir_fn_index(
    rt: &mut dyn InterpRuntime,
    ir: &IrProgram,
    module: usize,
    index: usize,
    args: Vec<Val>,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    let Some(m) = ir.modules.get(module) else {
        return Err(format!("unknown IR module {}", module));
    };
    let Some(function) = m.functions.get(index) else {
        return Err(format!("unknown function index {} in module", index));
    };
    let function = function.clone();
    let name = function.name.clone();
    let frame = CallFrame {
        module,
        item: function.name.clone(),
    };
    if function.is_native || m.is_native {
        if ctx.error_frames.is_none() {
            let mut frames = ctx.frames.clone();
            frames.push(frame);
            ctx.capture_frames(&frames);
        }
        if ctx.native_error.is_none() {
            ctx.native_error = Some(NativeErrorInfo {
                module,
                item: function.name.clone(),
                kind: NativeKind::Procedure,
            });
        }
        return Err(unsupported(format!("native procedure `{}`", name)));
    }
    if rt.collecting() && !name.starts_with(IR_MODEL_PREFIX) {
        rt.record_called(format!("{}.{}", m.name, function.name));
    }
    let key = format!("{}::{}#{}", module, name, index);
    if ctx.stack.iter().any(|s| s == &key) && ctx.depth > 64 {
        let mut frames = ctx.frames.clone();
        frames.push(frame);
        ctx.capture_frames(&frames);
        return Err(format!("recursion depth exceeded in '{}'", name));
    }
    ctx.depth += 1;
    if ctx.depth > 128 {
        ctx.depth -= 1;
        let mut frames = ctx.frames.clone();
        frames.push(frame);
        ctx.capture_frames(&frames);
        return Err("call depth exceeded".to_string());
    }
    if function.params.len() != args.len() {
        ctx.depth -= 1;
        let mut frames = ctx.frames.clone();
        frames.push(frame);
        ctx.capture_frames(&frames);
        return Err(format!(
            "'{}' expects {} args, got {}",
            name,
            function.params.len(),
            args.len()
        ));
    }
    let mut env = Env::new();
    for (param, arg) in function.params.iter().zip(args) {
        let v = match coerce_hir(&param.ty, arg) {
            Ok(v) => v,
            Err(e) => {
                ctx.depth -= 1;
                let mut frames = ctx.frames.clone();
                frames.push(frame);
                ctx.capture_frames(&frames);
                return Err(e);
            }
        };
        env.declare(&param.name, v, false);
    }
    ctx.stack.push(key);
    ctx.frames.push(frame);
    let result = eval_ir_stmts(&function.body.stmts, &mut env, rt, ir, module, ctx);
    let value = match result {
        Ok(v) => Ok(v),
        Err(e) if is_flow_error(&e) => match ctx.flow.take() {
            Some(Flow::Return(v)) | Some(Flow::Propagate(v)) => Ok(v),
            Some(Flow::Break) | Some(Flow::Continue) => {
                Err("break/continue outside loop".to_string())
            }
            None => Err("internal control-flow error".to_string()),
        },
        Err(e) => Err(e),
    };
    let outcome = value.and_then(|v| coerce_hir(&function.ret, v));
    if outcome.is_err() {
        let frames = ctx.frames.clone();
        ctx.capture_frames(&frames);
    }
    ctx.frames.pop();
    ctx.stack.pop();
    ctx.depth -= 1;
    outcome
}

pub fn call_ir_fn_val(
    f: &IrFnVal,
    args: Vec<Val>,
    ir: Option<&IrProgram>,
    rt: &mut dyn InterpRuntime,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    let ir = ir.ok_or_else(|| "IR function value without program".to_string())?;
    if let Some(name) = &f.fn_name {
        return call_ir_fn(rt, ir, f.module, name, args, ctx);
    }
    let Some(body) = &f.body else {
        return Err("closure has no body".to_string());
    };
    let frame = CallFrame {
        module: f.module,
        item: f.fn_name.clone().unwrap_or_else(|| "<lambda>".to_string()),
    };
    if f.params.len() != args.len() {
        let mut frames = ctx.frames.clone();
        frames.push(frame);
        ctx.capture_frames(&frames);
        return Err(format!(
            "lambda expects {} args, got {}",
            f.params.len(),
            args.len()
        ));
    }
    ctx.depth += 1;
    if ctx.depth > 128 {
        ctx.depth -= 1;
        let mut frames = ctx.frames.clone();
        frames.push(frame);
        ctx.capture_frames(&frames);
        return Err("call depth exceeded".to_string());
    }
    let mut env = Env::from_parent(&f.env);
    env.push();
    for (param, arg) in f.params.iter().zip(args) {
        let v = match coerce_hir(&param.ty, arg) {
            Ok(v) => v,
            Err(e) => {
                ctx.depth -= 1;
                let mut frames = ctx.frames.clone();
                frames.push(frame);
                ctx.capture_frames(&frames);
                return Err(e);
            }
        };
        env.declare(&param.name, v, false);
    }
    ctx.frames.push(frame);
    let result = match body {
        IrLambdaBody::Expr(expr) => eval_ir_expr(expr, &mut env, rt, ir, f.module, ctx),
        IrLambdaBody::Block(block) => eval_ir_stmts(&block.stmts, &mut env, rt, ir, f.module, ctx),
    };
    let value = match result {
        Ok(v) => Ok(v),
        Err(e) if is_flow_error(&e) => match ctx.flow.take() {
            Some(Flow::Return(v)) | Some(Flow::Propagate(v)) => Ok(v),
            Some(Flow::Break) | Some(Flow::Continue) => {
                Err("break/continue outside loop".to_string())
            }
            None => Err("internal control-flow error".to_string()),
        },
        Err(e) => Err(e),
    };
    let outcome = value.and_then(|v| coerce_hir(&f.ret, v));
    if outcome.is_err() {
        let frames = ctx.frames.clone();
        ctx.capture_frames(&frames);
    }
    ctx.frames.pop();
    ctx.depth -= 1;
    outcome
}

fn eval_ir_block(
    block: &IrBlock,
    env: &mut Env,
    rt: &mut dyn InterpRuntime,
    ir: &IrProgram,
    module: usize,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    env.push();
    let result = eval_ir_stmts(&block.stmts, env, rt, ir, module, ctx);
    env.pop();
    result
}

pub fn eval_ir_stmts(
    stmts: &[IrStmt],
    env: &mut Env,
    rt: &mut dyn InterpRuntime,
    ir: &IrProgram,
    module: usize,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    let mut last = unit();
    for stmt in stmts {
        ctx.fuel -= 1;
        if ctx.fuel <= 0 {
            return Err("fuel exhausted".to_string());
        }
        match stmt {
            IrStmt::Let {
                name,
                ty,
                mutable,
                value,
            } => {
                let v = eval_ir_expr(value, env, rt, ir, module, ctx)?;
                let v = coerce_hir(ty, v)?;
                env.declare(name, v.clone(), *mutable);
                last = v;
            }
            IrStmt::Assign { name, value } => {
                let v = eval_ir_expr(value, env, rt, ir, module, ctx)?;
                env.assign(name, v.clone())?;
                last = v;
            }
            IrStmt::Return(value) => {
                let v = match value {
                    Some(expr) => eval_ir_expr(expr, env, rt, ir, module, ctx)?,
                    None => unit(),
                };
                ctx.flow = Some(Flow::Return(v));
                return flow_error();
            }
            IrStmt::Break => {
                ctx.flow = Some(Flow::Break);
                return flow_error();
            }
            IrStmt::Continue => {
                ctx.flow = Some(Flow::Continue);
                return flow_error();
            }
            IrStmt::For {
                var,
                ty,
                iter,
                body,
            } => {
                let iter_val = eval_ir_expr(iter, env, rt, ir, module, ctx)?;
                let items: Vec<Val> = match iter_val {
                    Val::List(items) | Val::Set(items) => items,
                    Val::Map(entries) | Val::Dict(entries) => {
                        entries.into_iter().map(|(k, _)| k).collect()
                    }
                    _ => return Err("for expects a List, Set, Map, or Dict".to_string()),
                };
                let mut steps = 0i64;
                for item in items {
                    steps += 1;
                    if steps > 100000 {
                        return Err("loop step limit exceeded".to_string());
                    }
                    env.push();
                    let bound = coerce_hir(ty, item)?;
                    env.declare(var, bound, false);
                    let r = eval_ir_stmts(&body.stmts, env, rt, ir, module, ctx);
                    env.pop();
                    match r {
                        Ok(_) => {}
                        Err(e) if is_flow_error(&e) => match ctx.flow.take() {
                            Some(Flow::Return(v)) => {
                                ctx.flow = Some(Flow::Return(v));
                                return flow_error();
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
            IrStmt::While { cond, body } => {
                let mut steps = 0i64;
                loop {
                    let c = eval_ir_expr(cond, env, rt, ir, module, ctx)?;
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
                    let r = eval_ir_stmts(&body.stmts, env, rt, ir, module, ctx);
                    env.pop();
                    match r {
                        Ok(_) => {}
                        Err(e) if is_flow_error(&e) => match ctx.flow.take() {
                            Some(Flow::Return(v)) => {
                                ctx.flow = Some(Flow::Return(v));
                                return flow_error();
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
            IrStmt::Expr(expr) => {
                last = eval_ir_expr(expr, env, rt, ir, module, ctx)?;
            }
        }
    }
    Ok(last)
}

fn eval_ir_expr(
    expr: &IrExpr,
    env: &mut Env,
    rt: &mut dyn InterpRuntime,
    ir: &IrProgram,
    module: usize,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    match expr {
        IrExpr::Int(v) => Ok(int128(*v as i128)),
        IrExpr::FixedInt { ty, bits } => Ok(fixed_value(*ty, *bits)),
        IrExpr::Decimal(value) => Ok(Val::Decimal {
            coef: value.coef,
            scale: value.scale,
            width: DecimalWidth::I128,
        }),
        IrExpr::DecimalFixed { value, ty } => {
            let width = match ty {
                Ty::DecimalFixed { width, .. } => *width,
                _ => DecimalWidth::I128,
            };
            Ok(Val::Decimal {
                coef: value.coef,
                scale: value.scale,
                width,
            })
        }
        IrExpr::Str { value, .. } => Ok(str_(value)),
        IrExpr::Bytes { value, .. } => Ok(Val::Bytes(value.clone())),
        IrExpr::Bool(b) => Ok(bool_(*b)),
        IrExpr::List { items, .. } => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(eval_ir_expr(item, env, rt, ir, module, ctx)?);
            }
            Ok(Val::List(out))
        }
        IrExpr::DictLit { entries, .. } => {
            let mut out: Vec<(Val, Val)> = Vec::new();
            for (k, v) in entries {
                let key = eval_ir_expr(k, env, rt, ir, module, ctx)?;
                let value = eval_ir_expr(v, env, rt, ir, module, ctx)?;
                dict_insert(&mut out, key, value);
            }
            Ok(Val::Dict(out))
        }
        IrExpr::OrdCmp { left, right, .. } => {
            let l = eval_ir_expr(left, env, rt, ir, module, ctx)?;
            let r = eval_ir_expr(right, env, rt, ir, module, ctx)?;
            let variant = match val_cmp_with_ir(&l, &r, Some(ir)) {
                std::cmp::Ordering::Less => "Less",
                std::cmp::Ordering::Equal => "Equal",
                std::cmp::Ordering::Greater => "Greater",
            };
            Ok(Val::Variant {
                ty: "Ordering".to_string(),
                variant: variant.to_string(),
                payload: Vec::new(),
            })
        }
        IrExpr::CallValue { callee, args, .. } => {
            let callee_val = eval_ir_expr(callee, env, rt, ir, module, ctx)?;
            let mut vals = Vec::with_capacity(args.len());
            for arg in args {
                vals.push(eval_ir_expr(arg, env, rt, ir, module, ctx)?);
            }
            call_callable(&callee_val, vals, Some(ir), rt, ctx)
        }
        IrExpr::MapFrom { entries, .. } => {
            let entries_val = eval_ir_expr(entries, env, rt, ir, module, ctx)?;
            let Val::List(items) = entries_val else {
                return Err("map.from expects a list of entries".to_string());
            };
            let mut out: Vec<(Val, Val)> = Vec::new();
            for item in items {
                let Val::Struct { fields, .. } = item else {
                    return Err("map.from expects entry structs".to_string());
                };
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
                map_insert(&mut out, key, value, Some(ir));
            }
            Ok(Val::Map(out))
        }
        IrExpr::Json {
            parse,
            pretty,
            args,
            prelude,
            ..
        } => {
            let mut vals = Vec::with_capacity(args.len());
            for arg in args {
                vals.push(eval_ir_expr(arg, env, rt, ir, module, ctx)?);
            }
            if *parse {
                let text = match vals.first() {
                    Some(Val::Str(text)) => text.clone(),
                    _ => return Err("json.parse expects Utf8".to_string()),
                };
                Ok(crate::host::json_parse_result(ir, *prelude, &text))
            } else {
                let value = vals
                    .first()
                    .ok_or_else(|| "json operation needs a Value".to_string())?;
                let indent = if *pretty {
                    vals.get(1).and_then(numeric_i128_local).unwrap_or(2).max(0) as usize
                } else {
                    0
                };
                let rendered = crate::host::stringify_value(value, *pretty, indent)?;
                Ok(str_(&rendered))
            }
        }
        IrExpr::EmptyCollection { ty } => match ty {
            Ty::Map(_, _) => Ok(Val::Map(Vec::new())),
            Ty::Dict(_) => Ok(Val::Dict(Vec::new())),
            Ty::Set(_) => Ok(Val::Set(Vec::new())),
            Ty::List(_) => Ok(Val::List(Vec::new())),
            other => Err(unsupported(format!("{} empty collection", other))),
        },
        IrExpr::Var(name) => env
            .get(name)
            .ok_or_else(|| format!("unknown identifier '{}'", name)),
        IrExpr::BindingRef {
            module: owner,
            name,
            ..
        } => eval_ir_binding(rt, ir, *owner, name, ctx),
        IrExpr::Field { base, name, .. } => {
            let v = eval_ir_expr(base, env, rt, ir, module, ctx)?;
            match v {
                Val::Struct { ty, fields } => fields
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("no field '{}' on {}", name, ty)),
                Val::Map(entries) => map_get(&entries, &str_(name), Some(ir))
                    .ok_or_else(|| format!("no map entry for '{}'", name)),
                Val::Dict(entries) => dict_get(&entries, &str_(name))
                    .ok_or_else(|| format!("no map entry for '{}'", name)),
                other => Err(format!(
                    "cannot access .{} on {}",
                    name,
                    val_kind_local(&other)
                )),
            }
        }
        IrExpr::Upcast { value, field, .. } => {
            let v = eval_ir_expr(value, env, rt, ir, module, ctx)?;
            match v {
                Val::Struct { ty, fields } => fields
                    .get(field)
                    .cloned()
                    .ok_or_else(|| format!("no field '{}' on {}", field, ty)),
                other => Err(format!(
                    "cannot upcast {} via .{}",
                    val_kind_local(&other),
                    field
                )),
            }
        }
        IrExpr::WrapFnPtr { value, .. } => eval_ir_expr(value, env, rt, ir, module, ctx),
        IrExpr::StructNew {
            module: owner,
            strukt,
            args,
            ..
        } => {
            let mut fields = BTreeMap::new();
            for (name, expr) in args {
                let v = eval_ir_expr(expr, env, rt, ir, module, ctx)?;
                fields.insert(name.clone(), v);
            }
            Ok(Val::Struct {
                ty: named_tag(ir, *owner, strukt),
                fields,
            })
        }
        IrExpr::NewVariant {
            target,
            variant,
            args,
            ..
        } => {
            let mut payload = Vec::with_capacity(args.len());
            for arg in args {
                payload.push(eval_ir_expr(arg, env, rt, ir, module, ctx)?);
            }
            match target {
                VariantRef::Option => {
                    match normalize_option_result_variant("Option", variant).as_str() {
                        "Some" => Ok(some(
                            payload
                                .into_iter()
                                .next()
                                .ok_or_else(|| "Some expects a payload".to_string())?,
                        )),
                        "None" => Ok(none()),
                        _ => Err(format!("unknown Option variant '{}'", variant)),
                    }
                }
                VariantRef::Result => {
                    match normalize_option_result_variant("Result", variant).as_str() {
                        "Ok" => Ok(ok(payload
                            .into_iter()
                            .next()
                            .ok_or_else(|| "Ok expects a payload".to_string())?)),
                        "Err" => Ok(err(payload
                            .into_iter()
                            .next()
                            .ok_or_else(|| "Err expects a payload".to_string())?)),
                        _ => Err(format!("unknown Result variant '{}'", variant)),
                    }
                }
                VariantRef::Enum {
                    module: owner,
                    name,
                } => Ok(Val::Variant {
                    ty: named_tag(ir, *owner, name),
                    variant: variant.clone(),
                    payload,
                }),
            }
        }
        IrExpr::FnCall {
            module: owner,
            name,
            args,
            impl_name,
            ..
        } => {
            if impl_name.is_some() {
                if ctx.error_frames.is_none() {
                    let mut frames = ctx.frames.clone();
                    frames.push(CallFrame {
                        module: *owner,
                        item: name.clone(),
                    });
                    ctx.capture_frames(&frames);
                }
                if ctx.native_error.is_none() {
                    ctx.native_error = Some(NativeErrorInfo {
                        module: *owner,
                        item: name.clone(),
                        kind: NativeKind::Procedure,
                    });
                }
                return Err(unsupported(format!("native call `{}`", name)));
            }
            let mut vals = Vec::with_capacity(args.len());
            for arg in args {
                vals.push(eval_ir_expr(arg, env, rt, ir, module, ctx)?);
            }
            call_ir_fn(rt, ir, *owner, name, vals, ctx)
        }
        IrExpr::FnRef {
            module: owner,
            name,
            ty,
        } => {
            let params = ir
                .modules
                .get(*owner)
                .and_then(|m| m.functions.iter().find(|f| f.name == *name))
                .map(|f| f.params.clone())
                .unwrap_or_default();
            let ret = match ty {
                Ty::Fn(_, ret) => (**ret).clone(),
                _ => Ty::Unit,
            };
            Ok(Val::IrFn(Box::new(IrFnVal {
                module: *owner,
                params,
                ret,
                body: None,
                fn_name: Some(name.clone()),
                env: Env::new(),
            })))
        }
        IrExpr::Builtin {
            kind,
            receiver,
            recv_ty,
            args,
            ty,
        } => {
            let receiver_val = eval_ir_expr(receiver, env, rt, ir, module, ctx)?;
            let mut arg_vals = Vec::with_capacity(args.len());
            for arg in args {
                arg_vals.push(eval_ir_expr(arg, env, rt, ir, module, ctx)?);
            }
            eval_builtin(Some(ir), rt, kind, receiver_val, recv_ty, arg_vals, ty, ctx)
        }
        IrExpr::Expect { name, args, .. } => {
            let mut vals = Vec::with_capacity(args.len());
            for arg in args {
                vals.push(eval_ir_expr(arg, env, rt, ir, module, ctx)?);
            }
            eval_expect(name, &vals)
        }
        IrExpr::Print { value } => {
            eval_ir_expr(value, env, rt, ir, module, ctx)?;
            Ok(unit())
        }
        IrExpr::ToStr { value, .. } => {
            let v = eval_ir_expr(value, env, rt, ir, module, ctx)?;
            let shown = display_value(rt, Some(ir), ctx, &v, 0)?;
            Ok(str_(&shown))
        }
        IrExpr::Template { parts, exprs, .. } => {
            let mut out = String::new();
            for (index, part) in parts.iter().enumerate() {
                out.push_str(part);
                if let Some(expr) = exprs.get(index) {
                    let v = eval_ir_expr(expr, env, rt, ir, module, ctx)?;
                    let shown = display_value(rt, Some(ir), ctx, &v, 0)?;
                    out.push_str(&shown);
                }
            }
            Ok(str_(&out))
        }
        IrExpr::Try { value, .. } => {
            let v = eval_ir_expr(value, env, rt, ir, module, ctx)?;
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
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            let c = eval_ir_expr(cond, env, rt, ir, module, ctx)?;
            match c {
                Val::Bool(true) => eval_ir_block(then_block, env, rt, ir, module, ctx),
                Val::Bool(false) => match else_branch {
                    Some(IrElse::Block(block)) => eval_ir_block(block, env, rt, ir, module, ctx),
                    Some(IrElse::If(nested)) => eval_ir_expr(nested, env, rt, ir, module, ctx),
                    None => Ok(unit()),
                },
                _ => Err("if condition is not Bool".to_string()),
            }
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            let value = eval_ir_expr(scrutinee, env, rt, ir, module, ctx)?;
            let mut matched = false;
            let mut result = Ok(unit());
            for arm in arms {
                let mut bindings = Vec::new();
                if !match_pattern(&arm.pattern, &value, &mut bindings) {
                    continue;
                }
                env.push();
                for (name, v) in &bindings {
                    env.declare(name, v.clone(), false);
                }
                if let Some(guard) = &arm.guard {
                    match eval_ir_expr(guard, env, rt, ir, module, ctx) {
                        Ok(Val::Bool(true)) => {}
                        Ok(Val::Bool(false)) => {
                            env.pop();
                            continue;
                        }
                        Ok(_) => {
                            env.pop();
                            return Err("match guard is not Bool".to_string());
                        }
                        Err(e) => {
                            env.pop();
                            return Err(e);
                        }
                    }
                }
                matched = true;
                result = eval_ir_stmts(&arm.body.stmts, env, rt, ir, module, ctx);
                env.pop();
                break;
            }
            if matched {
                result
            } else {
                Err("non-exhaustive match at runtime".to_string())
            }
        }
        IrExpr::Bin { op, lhs, rhs, ty } => {
            eval_ir_bin(*op, lhs, rhs, ty, env, rt, ir, module, ctx)
        }
        IrExpr::Un { op, value, ty } => {
            let v = eval_ir_expr(value, env, rt, ir, module, ctx)?;
            match op {
                UnOp::Not => match v {
                    Val::Bool(b) => Ok(bool_(!b)),
                    _ => Err("! expects Bool".to_string()),
                },
                UnOp::Neg => match v {
                    Val::Int(n) => match n.checked_neg() {
                        Some(v) => Ok(int128(v)),
                        None => Err("NumError.Overflow".to_string()),
                    },
                    Val::Fixed { ty: fty, value } => {
                        let result = checked_neg(fty, value).map(|v| fixed(fty, v));
                        if matches!(ty, Ty::Result(_, _)) {
                            wrap_arith_result(ty, result)
                        } else {
                            result.map_err(|e| format!("NumError.{}", e.as_str()))
                        }
                    }
                    Val::Decimal { coef, scale, width } => {
                        let result = coef
                            .checked_neg()
                            .filter(|v| crate::host::dec_fits(*v, width))
                            .map(|v| Val::Decimal {
                                coef: v,
                                scale,
                                width,
                            })
                            .ok_or(NumError::Overflow);
                        wrap_arith_result(ty, result)
                    }
                    _ => Err("unary - expects Int".to_string()),
                },
            }
        }
        IrExpr::Lambda { params, ret, body } => Ok(Val::IrFn(Box::new(IrFnVal {
            module,
            params: params.clone(),
            ret: ret.clone(),
            body: Some(body.clone()),
            fn_name: None,
            env: Env::from_parent(env),
        }))),
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_ir_bin(
    op: BinOp,
    lhs: &IrExpr,
    rhs: &IrExpr,
    ty: &Ty,
    env: &mut Env,
    rt: &mut dyn InterpRuntime,
    ir: &IrProgram,
    module: usize,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    if matches!(op, BinOp::And) {
        let l = eval_ir_expr(lhs, env, rt, ir, module, ctx)?;
        return match l {
            Val::Bool(false) => Ok(bool_(false)),
            Val::Bool(true) => match eval_ir_expr(rhs, env, rt, ir, module, ctx)? {
                Val::Bool(b) => Ok(bool_(b)),
                _ => Err("&& expects Bool".to_string()),
            },
            _ => Err("&& expects Bool".to_string()),
        };
    }
    if matches!(op, BinOp::Or) {
        let l = eval_ir_expr(lhs, env, rt, ir, module, ctx)?;
        return match l {
            Val::Bool(true) => Ok(bool_(true)),
            Val::Bool(false) => match eval_ir_expr(rhs, env, rt, ir, module, ctx)? {
                Val::Bool(b) => Ok(bool_(b)),
                _ => Err("|| expects Bool".to_string()),
            },
            _ => Err("|| expects Bool".to_string()),
        };
    }
    let lv = eval_ir_expr(lhs, env, rt, ir, module, ctx)?;
    let rv = eval_ir_expr(rhs, env, rt, ir, module, ctx)?;
    match op {
        BinOp::Eq => Ok(bool_(val_eq(&lv, &rv))),
        BinOp::Ne => Ok(bool_(!val_eq(&lv, &rv))),
        BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
            let ord = val_cmp_with_ir(&lv, &rv, Some(ir));
            Ok(bool_(match op {
                BinOp::Lt => ord.is_lt(),
                BinOp::Le => ord.is_le(),
                BinOp::Gt => ord.is_gt(),
                BinOp::Ge => ord.is_ge(),
                _ => unreachable!(),
            }))
        }
        BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
            if let (Val::Str(a), Val::Str(b), BinOp::Add) = (&lv, &rv, op) {
                return Ok(Val::Str(format!("{}{}", a, b)));
            }
            let lv = match unwrap_result_operand(lv) {
                Ok(v) => v,
                Err(e) => return Ok(e),
            };
            let rv = match unwrap_result_operand(rv) {
                Ok(v) => v,
                Err(e) => return Ok(e),
            };
            if matches!(lv, Val::Int(_)) && matches!(rv, Val::Int(_)) {
                return eval_int_bin(op, lv, rv, ty);
            }
            let target = match &lv {
                Val::Fixed { ty, .. } => Some(*ty),
                _ => match &rv {
                    Val::Fixed { ty, .. } => Some(*ty),
                    _ => None,
                },
            };
            let Some(target) = target else {
                return Err(format!("{:?} expects Ints", op));
            };
            let a = fixed_operand(&lv, target)?;
            let b = fixed_operand(&rv, target)?;
            let result = match op {
                BinOp::Add => checked_add(target, a, b),
                BinOp::Sub => checked_sub(target, a, b),
                BinOp::Mul => checked_mul(target, a, b),
                BinOp::Div => checked_div(target, a, b),
                BinOp::Rem => checked_rem(target, a, b),
                _ => unreachable!(),
            };
            wrap_arith_result(ty, result.map(|v| fixed(target, v)))
        }
        _ => Err(format!("unsupported operator {:?}", op)),
    }
}

fn as_decimal(v: &Val) -> EvalResult<(i128, u8, lt_hir::DecimalWidth)> {
    match v {
        Val::Decimal { coef, scale, width } => Ok((*coef, *scale, *width)),
        Val::Int(n) => Ok((*n, 0, lt_hir::DecimalWidth::I128)),
        _ => Err(format!("expected Decimal, got {}", val_kind_local(v))),
    }
}

fn decimal_result(
    ty: &Ty,
    result: Result<(i128, u8, lt_hir::DecimalWidth), NumError>,
) -> EvalResult<Val> {
    wrap_arith_result(
        ty,
        result.map(|(coef, scale, width)| Val::Decimal { coef, scale, width }),
    )
}

fn fixed_decimal_value(
    coef: i128,
    scale: u8,
    width: lt_hir::DecimalWidth,
) -> Result<Val, NumError> {
    if crate::host::dec_fits(coef, width) {
        Ok(Val::Decimal { coef, scale, width })
    } else {
        Err(NumError::Overflow)
    }
}

fn rounding_mode(v: &Val) -> String {
    match v {
        Val::Variant { variant, .. } => variant.clone(),
        _ => "Trunc".to_string(),
    }
}

fn parse_scale_arg(v: &Val) -> Result<u8, NumError> {
    let n = numeric_i128_local(v).ok_or(NumError::ScaleOverflow)?;
    if (0..=28).contains(&n) {
        Ok(n as u8)
    } else {
        Err(NumError::ScaleOverflow)
    }
}

fn decimal_round_value(coef: i128, from: u8, to: u8, mode: &str) -> Result<i128, NumError> {
    crate::host::dec_round_to_scale(coef, from, to, mode).ok_or(NumError::Overflow)
}

fn fixed_round_pair(
    a: i128,
    sa: u8,
    b: i128,
    sb: u8,
    to: u8,
    mode: &str,
    add: bool,
) -> Result<i128, NumError> {
    let common = sa.max(sb);
    let left = crate::host::dec_align(a, sa, common).ok_or(NumError::Overflow)?;
    let right = crate::host::dec_align(b, sb, common).ok_or(NumError::Overflow)?;
    let sum = if add {
        left.checked_add(right).ok_or(NumError::Overflow)?
    } else {
        left.checked_sub(right).ok_or(NumError::Overflow)?
    };
    crate::host::dec_round_to_scale(sum, common, to, mode).ok_or(NumError::Overflow)
}

fn round_rational(num: i128, den: i128, mode: &str) -> Result<i128, NumError> {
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
        _ => Ok(q),
    }
}

fn fixed_div_exact(a: i128, b: i128, scale: u8) -> Result<i128, NumError> {
    if b == 0 {
        return Err(NumError::DivisionByZero);
    }
    if a == 0 {
        return Ok(0);
    }
    let factor = crate::host::pow10_i128(scale as u32).ok_or(NumError::Overflow)?;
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

fn dec_binary(a: &Val, b: &Val, width: lt_hir::DecimalWidth, op: BinOp) -> Result<Val, NumError> {
    let (ac, as_, _) = as_decimal(a).map_err(|_| NumError::Overflow)?;
    let (bc, bs, _) = as_decimal(b).map_err(|_| NumError::Overflow)?;
    let (coef, scale) = match op {
        BinOp::Add => crate::host::dec_add((ac, as_), (bc, bs))?,
        BinOp::Sub => crate::host::dec_sub((ac, as_), (bc, bs))?,
        BinOp::Mul => crate::host::dec_mul((ac, as_), (bc, bs))?,
        BinOp::Div => crate::host::dec_div((ac, as_), (bc, bs))?,
        BinOp::Rem => crate::host::dec_rem((ac, as_), (bc, bs))?,
        _ => return Err(NumError::Overflow),
    };
    fixed_decimal_value(coef, scale, width)
}

#[allow(clippy::too_many_arguments)]
fn eval_builtin(
    ir: Option<&IrProgram>,
    rt: &mut dyn InterpRuntime,
    kind: &Builtin,
    receiver: Val,
    recv_ty: &Ty,
    args: Vec<Val>,
    ty: &Ty,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    match kind {
        Builtin::FixedAdd(k) => eval_fixed_bin(BinOp::Add, *k, receiver, &args, ty),
        Builtin::FixedSub(k) => eval_fixed_bin(BinOp::Sub, *k, receiver, &args, ty),
        Builtin::FixedMul(k) => eval_fixed_bin(BinOp::Mul, *k, receiver, &args, ty),
        Builtin::FixedDiv(k) => eval_fixed_bin(BinOp::Div, *k, receiver, &args, ty),
        Builtin::FixedRem(k) => eval_fixed_bin(BinOp::Rem, *k, receiver, &args, ty),
        Builtin::FixedNeg(k) => eval_fixed_neg(*k, receiver, ty),
        Builtin::FixedAbs(k) => eval_fixed_abs(*k, receiver, ty),
        Builtin::IntAdd | Builtin::IntSub | Builtin::IntMul | Builtin::IntDiv | Builtin::IntRem => {
            let op = match kind {
                Builtin::IntAdd => BinOp::Add,
                Builtin::IntSub => BinOp::Sub,
                Builtin::IntMul => BinOp::Mul,
                Builtin::IntDiv => BinOp::Div,
                Builtin::IntRem => BinOp::Rem,
                _ => unreachable!(),
            };
            if args.len() != 1 {
                return Err(format!("int {:?} expects one argument", op));
            }
            eval_int_bin(op, receiver, args[0].clone(), ty)
        }
        Builtin::IntNeg => {
            let result = match numeric_i128_local(&receiver) {
                Some(n) => n.checked_neg().ok_or(NumError::Overflow),
                None => return Err("int.neg expects Int".to_string()),
            };
            wrap_arith_result(ty, result.map(int128))
        }
        Builtin::FixedTo { from: _, to } => {
            // Wrapping conversion is defined on the target width: a signed
            // negative source sign-extends (`(n as u128)`), an unsigned source
            // zero-extends, and the low `to.bits()` bits become the target
            // pattern.
            let mask = to.mask();
            let bits = match receiver {
                Val::Fixed { value, .. } => match value {
                    IntValue::Signed(n) => (n as u128) & mask,
                    IntValue::Unsigned(u) => u & mask,
                },
                Val::Int(n) => (n as u128) & mask,
                other => {
                    return Err(format!(
                        "fixed cast expects int, got {}",
                        val_kind_local(&other)
                    ))
                }
            };
            Ok(fixed_value(*to, bits))
        }
        Builtin::FixedTryTo { from: _, to } => {
            let target = int_type_of(*to);
            let converted = match &receiver {
                Val::Fixed { value, .. } => match value {
                    IntValue::Signed(n) => try_convert_signed(*n, target),
                    IntValue::Unsigned(u) => try_convert_unsigned(*u, target),
                },
                Val::Int(n) => try_convert_signed(*n, target),
                _ => return Err("fixed try cast expects int".to_string()),
            };
            Ok(match converted {
                Some(value) => some(fixed(target, value)),
                None => none(),
            })
        }
        Builtin::FixedBitAnd(k)
        | Builtin::FixedBitOr(k)
        | Builtin::FixedBitXor(k)
        | Builtin::FixedShl(k)
        | Builtin::FixedShr(k) => {
            let target = int_type_of(*k);
            let a = fixed_operand(&receiver, target)?;
            if args.len() != 1 {
                return Err("bitwise operator expects one argument".to_string());
            }
            let bits = match a {
                IntValue::Signed(n) => (n as u128) & k.mask(),
                IntValue::Unsigned(u) => u & k.mask(),
            };
            let result_bits = match kind {
                Builtin::FixedBitAnd(_) => {
                    let b = fixed_operand(&args[0], target)?;
                    let bb = match b {
                        IntValue::Signed(n) => (n as u128) & k.mask(),
                        IntValue::Unsigned(u) => u & k.mask(),
                    };
                    bits & bb
                }
                Builtin::FixedBitOr(_) => {
                    let b = fixed_operand(&args[0], target)?;
                    let bb = match b {
                        IntValue::Signed(n) => (n as u128) & k.mask(),
                        IntValue::Unsigned(u) => u & k.mask(),
                    };
                    bits | bb
                }
                Builtin::FixedBitXor(_) => {
                    let b = fixed_operand(&args[0], target)?;
                    let bb = match b {
                        IntValue::Signed(n) => (n as u128) & k.mask(),
                        IntValue::Unsigned(u) => u & k.mask(),
                    };
                    bits ^ bb
                }
                Builtin::FixedShl(_) => {
                    let count =
                        numeric_i128_local(&args[0]).unwrap_or(0) as u128 % target.bits() as u128;
                    (bits << count) & k.mask()
                }
                Builtin::FixedShr(_) => {
                    let count =
                        numeric_i128_local(&args[0]).unwrap_or(0) as u128 % target.bits() as u128;
                    if k.signed() {
                        let signed = k.to_i128(bits);
                        ((signed >> count) as u128) & k.mask()
                    } else {
                        (bits >> count) & k.mask()
                    }
                }
                _ => unreachable!(),
            };
            Ok(fixed_value(*k, result_bits))
        }
        Builtin::FixedBitNot(k) => {
            let target = int_type_of(*k);
            let a = fixed_operand(&receiver, target)?;
            let bits = match a {
                IntValue::Signed(n) => (n as u128) & k.mask(),
                IntValue::Unsigned(u) => u & k.mask(),
            };
            Ok(fixed_value(*k, (!bits) & k.mask()))
        }
        Builtin::TextConvert { from, to } => match receiver {
            Val::Str(s) => {
                let non_ascii = |text: &str| text.chars().any(|ch| ch as u32 > 0x7F);
                let decoded = if matches!(from, lt_hir::TextType::Utf16) {
                    std::char::decode_utf16(s.encode_utf16())
                        .collect::<Result<String, _>>()
                        .ok()
                } else {
                    Some(s.clone())
                };
                let invalid_from = matches!(from, lt_hir::TextType::Ascii) && non_ascii(&s);
                match decoded {
                    Some(text)
                        if !(invalid_from
                            || (matches!(to, lt_hir::TextType::Ascii) && non_ascii(&text))) =>
                    {
                        Ok(some(str_(&text)))
                    }
                    _ => Ok(none()),
                }
            }
            other => Err(format!(
                "text conversion expects Utf8, got {}",
                val_kind_local(&other)
            )),
        },
        Builtin::LegacyStrToUtf8 | Builtin::Utf8ToLegacyStr => Ok(receiver),
        _ => eval_builtin_method(ir, rt, kind, receiver, recv_ty, args, ty, ctx),
    }
}

fn text_kind(recv_ty: &Ty) -> Option<lt_hir::TextType> {
    match recv_ty {
        Ty::Text(kind) => Some(*kind),
        _ => None,
    }
}

fn text_unit_fixed(kind: lt_hir::TextType) -> FixedInt {
    match kind {
        lt_hir::TextType::Ascii => FixedInt::U8,
        lt_hir::TextType::Utf16 => FixedInt::U16,
        lt_hir::TextType::Utf8 | lt_hir::TextType::Utf32 => FixedInt::U32,
    }
}

fn text_units(value: &str, kind: lt_hir::TextType) -> Vec<u32> {
    match kind {
        lt_hir::TextType::Utf16 => value.encode_utf16().map(u32::from).collect::<Vec<_>>(),
        _ => value.chars().map(|ch| ch as u32).collect(),
    }
}

fn text_units_string(kind: lt_hir::TextType, units: &[u32]) -> String {
    match kind {
        lt_hir::TextType::Utf16 => {
            let code_units: Vec<u16> = units.iter().map(|unit| *unit as u16).collect();
            String::from_utf16_lossy(&code_units)
        }
        _ => units
            .iter()
            .filter_map(|unit| char::from_u32(*unit))
            .collect(),
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_builtin_method(
    ir: Option<&IrProgram>,
    rt: &mut dyn InterpRuntime,
    kind: &Builtin,
    receiver: Val,
    recv_ty: &Ty,
    args: Vec<Val>,
    ty: &Ty,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    use Builtin::*;
    let call_method_named =
        |rt: &mut dyn InterpRuntime, receiver: Val, name: &str, args: &[Val], ctx: &mut CallCtx| {
            call_method(receiver, name, args, ir, rt, ctx)
        };
    match kind {
        TextIndex => {
            let idx = args.first().and_then(numeric_i128_local).unwrap_or(-1);
            let kind = text_kind(recv_ty).unwrap_or(lt_hir::TextType::Utf8);
            match receiver {
                Val::Str(s) => {
                    if idx >= 0 {
                        let units = text_units(&s, kind);
                        Ok(units
                            .get(idx as usize)
                            .map(|unit| some(str_(&text_units_string(kind, &[*unit]))))
                            .unwrap_or_else(none))
                    } else {
                        Ok(none())
                    }
                }
                _ => Err("indexing expects List, Map, Dict, or Utf8".to_string()),
            }
        }
        TextLen => {
            expect_arg(&args, 0, "len")?;
            let kind = text_kind(recv_ty).unwrap_or(lt_hir::TextType::Utf8);
            match receiver {
                Val::Str(s) => Ok(fixed_value(
                    FixedInt::U64,
                    text_units(&s, kind).len() as u128,
                )),
                _ => Err("len() expects text".to_string()),
            }
        }
        TextGet => {
            expect_arg(&args, 1, "get")?;
            let idx = numeric_i128_local(&args[0]).unwrap_or(-1);
            let kind = text_kind(recv_ty).unwrap_or(lt_hir::TextType::Utf8);
            match receiver {
                Val::Str(s) => {
                    if idx < 0 {
                        return Ok(none());
                    }
                    let units = text_units(&s, kind);
                    let Some(unit) = units.get(idx as usize) else {
                        return Ok(none());
                    };
                    Ok(some(fixed_value(text_unit_fixed(kind), *unit as u128)))
                }
                _ => Err("get() expects text".to_string()),
            }
        }
        TextChars => {
            expect_arg(&args, 0, "chars")?;
            let kind = text_kind(recv_ty).unwrap_or(lt_hir::TextType::Utf8);
            match receiver {
                Val::Str(s) => Ok(Val::List(
                    text_units(&s, kind)
                        .into_iter()
                        .map(|unit| str_(&text_units_string(kind, &[unit])))
                        .collect(),
                )),
                _ => Err("chars() expects text".to_string()),
            }
        }
        TextSlice => {
            expect_arg(&args, 2, "slice")?;
            let kind = text_kind(recv_ty).unwrap_or(lt_hir::TextType::Utf8);
            match receiver {
                Val::Str(s) => {
                    let start = numeric_i128_local(&args[0])
                        .ok_or_else(|| "slice() start expects Int".to_string())?;
                    let end = numeric_i128_local(&args[1])
                        .ok_or_else(|| "slice() end expects Int".to_string())?;
                    let units = text_units(&s, kind);
                    let len = units.len() as i128;
                    let mut from = if start < 0 { start + len } else { start };
                    let mut to = if end < 0 { end + len } else { end };
                    from = from.clamp(0, len);
                    to = to.clamp(0, len);
                    if from > to {
                        from = to;
                    }
                    Ok(str_(&text_units_string(
                        kind,
                        &units[from as usize..to as usize],
                    )))
                }
                _ => Err("slice() expects text".to_string()),
            }
        }
        StrLen => call_method_named(rt, receiver, "len", &args, ctx),
        StrChars => call_method_named(rt, receiver, "chars", &args, ctx),
        StrSlice => call_method_named(rt, receiver, "slice", &args, ctx),
        StrTrim => call_method_named(rt, receiver, "trim", &args, ctx),
        StrTrimIndent => call_method_named(rt, receiver, "trim_indent", &args, ctx),
        StrLower => call_method_named(rt, receiver, "lower", &args, ctx),
        StrUpper => call_method_named(rt, receiver, "upper", &args, ctx),
        StrSplit => call_method_named(rt, receiver, "split", &args, ctx),
        StrStartsWith => call_method_named(rt, receiver, "starts_with", &args, ctx),
        StrEndsWith => call_method_named(rt, receiver, "ends_with", &args, ctx),
        StrContains => call_method_named(rt, receiver, "contains", &args, ctx),
        StrReplace => call_method_named(rt, receiver, "replace", &args, ctx),
        StrParseBool => call_method_named(rt, receiver, "parse_bool", &args, ctx),
        StrParseFixed(kind) => parse_fixed_value(&receiver, *kind),
        StrParseInt => call_method_named(rt, receiver, "parse_int", &args, ctx),
        StrByteLen => call_method_named(rt, receiver, "byte_len", &args, ctx),
        StrUtf16Len => call_method_named(rt, receiver, "utf16_len", &args, ctx),
        StrFind => call_method_named(rt, receiver, "find", &args, ctx),
        StrLines => call_method_named(rt, receiver, "lines", &args, ctx),
        StrRepeat => call_method_named(rt, receiver, "repeat", &args, ctx),
        StrChar => call_method_named(rt, receiver, "get", &args, ctx),
        ListLen | ArrayLen => call_method_named(rt, receiver, "len", &args, ctx),
        ListGet | ArrayGet => call_method_named(rt, receiver, "get", &args, ctx),
        ListPush | ListPushMut => call_method_named(rt, receiver, "push", &args, ctx),
        ListPop => call_method_named(rt, receiver, "pop", &args, ctx),
        ListMap => call_method_named(rt, receiver, "map", &args, ctx),
        ListFilter => call_method_named(rt, receiver, "filter", &args, ctx),
        ListFold => call_method_named(rt, receiver, "fold", &args, ctx),
        ListAny => call_method_named(rt, receiver, "any", &args, ctx),
        ListAll => call_method_named(rt, receiver, "all", &args, ctx),
        ListSort => call_method_named(rt, receiver, "sort", &args, ctx),
        ListSortBy => call_method_named(rt, receiver, "sort_by", &args, ctx),
        ListEnumerate => call_method_named(rt, receiver, "enumerate", &args, ctx),
        ListZip => call_method_named(rt, receiver, "zip", &args, ctx),
        ListReverse => call_method_named(rt, receiver, "reverse", &args, ctx),
        ListConcat => call_method_named(rt, receiver, "concat", &args, ctx),
        ListSlice => call_method_named(rt, receiver, "slice", &args, ctx),
        ListTake => call_method_named(rt, receiver, "take", &args, ctx),
        ListDrop => call_method_named(rt, receiver, "drop", &args, ctx),
        ListFlatMap => call_method_named(rt, receiver, "flat_map", &args, ctx),
        ListUnique => call_method_named(rt, receiver, "unique", &args, ctx),
        ListMin => call_method_named(rt, receiver, "min", &args, ctx),
        ListMax => call_method_named(rt, receiver, "max", &args, ctx),
        ListContains => call_method_named(rt, receiver, "contains", &args, ctx),
        ListIndexOf => call_method_named(rt, receiver, "index_of", &args, ctx),
        ListJoin => call_method_named(rt, receiver, "join", &args, ctx),
        MapLen | DictLen | SetLen => call_method_named(rt, receiver, "len", &args, ctx),
        MapGet | DictGet => call_method_named(rt, receiver, "get", &args, ctx),
        MapInsert | MapInsertMut | DictInsert | DictInsertMut | SetInsert => {
            call_method_named(rt, receiver, "insert", &args, ctx)
        }
        MapRemove | MapRemoveMut | DictRemove | DictRemoveMut | SetRemove => {
            call_method_named(rt, receiver, "remove", &args, ctx)
        }
        MapKeys | DictKeys => call_method_named(rt, receiver, "keys", &args, ctx),
        MapValues | DictValues => call_method_named(rt, receiver, "values", &args, ctx),
        MapEntries | DictEntries => call_method_named(rt, receiver, "entries", &args, ctx),
        MapContainsKey | DictContainsKey | SetContains => {
            call_contains_or_key(ir, rt, receiver, &args, ctx)
        }
        SetItems => match receiver {
            Val::Set(items) => Ok(Val::List(items)),
            other => Err(format!(
                "set.items expects Set, got {}",
                val_kind_local(&other)
            )),
        },
        SetUnion => call_method_named(rt, receiver, "union", &args, ctx),
        SetIntersect => call_method_named(rt, receiver, "intersect", &args, ctx),
        SetDifference => call_method_named(rt, receiver, "difference", &args, ctx),
        SetIsSubset => call_method_named(rt, receiver, "is_subset", &args, ctx),
        SetIsSuperset => call_method_named(rt, receiver, "is_superset", &args, ctx),
        SetSymmetricDifference => {
            call_method_named(rt, receiver, "symmetric_difference", &args, ctx)
        }
        OptionIsSome => call_method_named(rt, receiver, "is_some", &args, ctx),
        OptionIsNone => call_method_named(rt, receiver, "is_none", &args, ctx),
        OptionUnwrapOr => call_method_named(rt, receiver, "unwrap_or", &args, ctx),
        OptionMap => call_method_named(rt, receiver, "map", &args, ctx),
        OptionAndThen => call_method_named(rt, receiver, "and_then", &args, ctx),
        OptionOkOr => call_method_named(rt, receiver, "ok_or", &args, ctx),
        OptionFilter => call_method_named(rt, receiver, "filter", &args, ctx),
        OptionOrElse => call_method_named(rt, receiver, "or_else", &args, ctx),
        ResultIsOk => call_method_named(rt, receiver, "is_ok", &args, ctx),
        ResultIsErr => call_method_named(rt, receiver, "is_err", &args, ctx),
        ResultUnwrapOr => call_method_named(rt, receiver, "unwrap_or", &args, ctx),
        ResultMap => call_method_named(rt, receiver, "map", &args, ctx),
        ResultMapErr => call_method_named(rt, receiver, "map_err", &args, ctx),
        ResultAndThen => call_method_named(rt, receiver, "and_then", &args, ctx),
        ResultOrElse => call_method_named(rt, receiver, "or_else", &args, ctx),
        ResultUnwrapOrElse => call_method_named(rt, receiver, "unwrap_or_else", &args, ctx),
        HexEncode => match receiver {
            Val::Bytes(bytes) => Ok(str_(&crate::host::hex_encode(&bytes))),
            other => Err(format!(
                "hex.encode expects Bytes, got {}",
                val_kind_local(&other)
            )),
        },
        HexDecode => match receiver {
            Val::Str(text) => match crate::host::hex_decode(&text) {
                Some(bytes) => Ok(some(Val::Bytes(bytes))),
                None => Ok(none()),
            },
            other => Err(format!(
                "hex.decode expects Utf8, got {}",
                val_kind_local(&other)
            )),
        },
        Base64Encode => match receiver {
            Val::Bytes(bytes) => Ok(str_(&crate::host::base64_encode(&bytes))),
            other => Err(format!(
                "base64.encode expects Bytes, got {}",
                val_kind_local(&other)
            )),
        },
        Base64Decode => match receiver {
            Val::Str(text) => match crate::host::base64_decode(&text) {
                Some(bytes) => Ok(some(Val::Bytes(bytes))),
                None => Ok(none()),
            },
            other => Err(format!(
                "base64.decode expects Utf8, got {}",
                val_kind_local(&other)
            )),
        },
        StrParseDecimal => {
            let Val::Str(text) = receiver else {
                return Err("parse_decimal expects Utf8".to_string());
            };
            let target = match ty {
                Ty::Option(inner) => match inner.as_ref() {
                    Ty::DecimalFixed { scale, width } => Some((*scale, *width)),
                    _ => None,
                },
                Ty::Result(ok, _) => match ok.as_ref() {
                    Ty::Option(inner) => match inner.as_ref() {
                        Ty::DecimalFixed { scale, width } => Some((*scale, *width)),
                        _ => None,
                    },
                    _ => None,
                },
                _ => None,
            };
            if let Some((scale, width)) = target {
                match crate::host::dec_parse_fixed(&text, scale, width) {
                    Some(coef) => Ok(some(Val::Decimal { coef, scale, width })),
                    None => Ok(none()),
                }
            } else {
                match crate::host::dec_parse_dynamic(&text) {
                    Some((coef, scale)) => Ok(some(Val::Decimal {
                        coef,
                        scale,
                        width: DecimalWidth::I128,
                    })),
                    None => Ok(none()),
                }
            }
        }
        TextToBytes {
            from,
            endian,
            optional,
        } => {
            let text = match receiver {
                Val::Str(text) => text,
                other => {
                    return Err(format!(
                        "text to bytes expects Utf8, got {}",
                        val_kind_local(&other)
                    ))
                }
            };
            let little = endian.unwrap_or(true);
            let converted = crate::host::text_to_bytes(*from, &text, little);
            if *optional {
                Ok(converted.map(|b| some(Val::Bytes(b))).unwrap_or_else(none))
            } else {
                match converted {
                    Some(bytes) => Ok(Val::Bytes(bytes)),
                    None => Err("invalid text conversion".to_string()),
                }
            }
        }
        BytesToText { to, endian } => {
            let bytes = match receiver {
                Val::Bytes(bytes) => bytes,
                other => {
                    return Err(format!(
                        "bytes to text expects Bytes, got {}",
                        val_kind_local(&other)
                    ))
                }
            };
            let little = endian.unwrap_or(true);
            match crate::host::bytes_to_str(*to, &bytes, little) {
                Some(text) => Ok(some(str_(&text))),
                None => Ok(none()),
            }
        }
        BytesFromStr => match receiver {
            Val::Str(text) => Ok(Val::Bytes(text.into_bytes())),
            other => Err(format!(
                "bytes.from_str expects Utf8, got {}",
                val_kind_local(&other)
            )),
        },
        BytesToStr => match receiver {
            Val::Bytes(bytes) => {
                match crate::host::bytes_to_str(lt_hir::TextType::Utf8, &bytes, true) {
                    Some(text) => Ok(some(str_(&text))),
                    None => Ok(none()),
                }
            }
            other => Err(format!(
                "bytes.to_str expects Bytes, got {}",
                val_kind_local(&other)
            )),
        },
        BytesLen => match receiver {
            Val::Bytes(bytes) => Ok(fixed_value(FixedInt::U64, bytes.len() as u128)),
            other => Err(format!(
                "bytes.len expects Bytes, got {}",
                val_kind_local(&other)
            )),
        },
        BytesGet => match receiver {
            Val::Bytes(bytes) => {
                let index = args.first().and_then(numeric_i128_local).unwrap_or(-1);
                if index < 0 || index as usize >= bytes.len() {
                    Ok(none())
                } else {
                    Ok(some(fixed_value(
                        FixedInt::U8,
                        bytes[index as usize] as u128,
                    )))
                }
            }
            other => Err(format!(
                "bytes.get expects Bytes, got {}",
                val_kind_local(&other)
            )),
        },
        BytesSlice => match receiver {
            Val::Bytes(bytes) => {
                let len = bytes.len() as i128;
                let mut start = args.first().and_then(numeric_i128_local).unwrap_or(0);
                let mut end = args.get(1).and_then(numeric_i128_local).unwrap_or(len);
                if start < 0 {
                    start += len;
                }
                if end < 0 {
                    end += len;
                }
                start = start.clamp(0, len);
                end = end.clamp(0, len);
                if start > end {
                    start = end;
                }
                Ok(Val::Bytes(bytes[start as usize..end as usize].to_vec()))
            }
            other => Err(format!(
                "bytes.slice expects Bytes, got {}",
                val_kind_local(&other)
            )),
        },
        BytesConcat => match receiver {
            Val::Bytes(left) => match args.first() {
                Some(Val::Bytes(right)) => {
                    let mut out = left;
                    out.extend_from_slice(right);
                    Ok(Val::Bytes(out))
                }
                _ => Err("bytes.concat expects Bytes argument".to_string()),
            },
            other => Err(format!(
                "bytes.concat expects Bytes, got {}",
                val_kind_local(&other)
            )),
        },
        BytesGetEndian {
            bits,
            signed,
            little,
        } => match receiver {
            Val::Bytes(bytes) => {
                let kind = lt_hir::fixed_int_for(*bits, *signed).unwrap_or(FixedInt::U64);
                let width = (*bits / 8) as usize;
                let offset = args.first().and_then(numeric_i128_local).unwrap_or(-1);
                if offset < 0 || offset as usize + width > bytes.len() {
                    return Ok(none());
                }
                let start = offset as usize;
                let mut raw: u128 = 0;
                if *little {
                    for i in 0..width {
                        raw |= (bytes[start + i] as u128) << (8 * i);
                    }
                } else {
                    for i in 0..width {
                        raw = (raw << 8) | bytes[start + i] as u128;
                    }
                }
                Ok(some(fixed_value(kind, raw)))
            }
            other => Err(format!(
                "bytes endian read expects Bytes, got {}",
                val_kind_local(&other)
            )),
        },
        BytesPutEndian {
            bits,
            signed: _,
            little,
        } => match receiver {
            Val::Bytes(mut bytes) => {
                let width = (*bits / 8) as usize;
                let offset = args.first().and_then(numeric_i128_local).unwrap_or(-1);
                if offset < 0 || offset as usize + width > bytes.len() {
                    return Ok(none());
                }
                let kind = lt_hir::fixed_int_for(*bits, false).unwrap_or(FixedInt::U64);
                let value = args
                    .get(1)
                    .ok_or_else(|| "bytes.put expects a value".to_string())?;
                let raw: u128 = match value {
                    Val::Fixed { value, .. } => match value {
                        crate::int::IntValue::Signed(n) => (*n as u128) & kind.mask(),
                        crate::int::IntValue::Unsigned(u) => *u & kind.mask(),
                    },
                    Val::Int(n) => (*n as u128) & kind.mask(),
                    _ => return Err("bytes.put expects an integer".to_string()),
                };
                let start = offset as usize;
                for i in 0..width {
                    let byte = ((raw >> (8 * i)) & 0xff) as u8;
                    let pos = if *little {
                        start + i
                    } else {
                        start + width - 1 - i
                    };
                    bytes[pos] = byte;
                }
                Ok(some(Val::Bytes(bytes)))
            }
            other => Err(format!(
                "bytes endian write expects Bytes, got {}",
                val_kind_local(&other)
            )),
        },
        DecimalFromInt => {
            let value = numeric_i128_local(&receiver)
                .ok_or_else(|| "decimal.from_int expects int".to_string())?;
            Ok(Val::Decimal {
                coef: value,
                scale: 0,
                width: DecimalWidth::I128,
            })
        }
        DecimalToInt => match as_decimal(&receiver) {
            Ok((coef, scale, _)) => {
                let factor = crate::host::pow10_i128(scale as u32).unwrap_or(1);
                let value = coef / factor;
                match i64::try_from(value) {
                    Ok(n) => Ok(some(fixed_value(FixedInt::I64, n as u128))),
                    Err(_) => Ok(none()),
                }
            }
            Err(e) => Err(e),
        },
        DecimalScale => match as_decimal(&receiver) {
            Ok((_, scale, _)) => Ok(int128(scale as i128)),
            Err(e) => Err(e),
        },
        DecimalAdd | DecimalSub | DecimalMul | DecimalDiv | DecimalRem => {
            let width = match ty {
                Ty::Result(ok, _) => match ok.as_ref() {
                    Ty::DecimalFixed { width, .. } => *width,
                    _ => DecimalWidth::I128,
                },
                _ => DecimalWidth::I128,
            };
            let op = match kind {
                Builtin::DecimalAdd => BinOp::Add,
                Builtin::DecimalSub => BinOp::Sub,
                Builtin::DecimalMul => BinOp::Mul,
                Builtin::DecimalDiv => BinOp::Div,
                _ => BinOp::Rem,
            };
            let b = args.first().cloned().unwrap_or(Val::Unit);
            let result = dec_binary(&receiver, &b, width, op);
            wrap_arith_result(ty, result)
        }
        DecimalNeg => {
            let result: Result<Val, NumError> = as_decimal(&receiver)
                .map_err(|_| NumError::Overflow)
                .and_then(|(coef, scale, width)| {
                    coef.checked_neg()
                        .ok_or(NumError::Overflow)
                        .and_then(|c| fixed_decimal_value(c, scale, width))
                });
            wrap_arith_result(ty, result)
        }
        DecimalAbs => {
            let result: Result<Val, NumError> = as_decimal(&receiver)
                .map_err(|_| NumError::Overflow)
                .and_then(|(coef, scale, width)| {
                    coef.checked_abs()
                        .ok_or(NumError::Overflow)
                        .and_then(|c| fixed_decimal_value(c, scale, width))
                });
            wrap_arith_result(ty, result)
        }
        DecimalRound => {
            let (coef, from_scale, _) = as_decimal(&receiver)?;
            let target = parse_scale_arg(args.first().unwrap_or(&Val::Unit));
            let mode = rounding_mode(args.get(1).unwrap_or(&Val::Unit));
            let result = target.and_then(|to| {
                decimal_round_value(coef, from_scale, to, &mode)
                    .map(|c| (c, to, DecimalWidth::I128))
            });
            decimal_result(ty, result)
        }
        DecimalAddRound | DecimalSubRound | DecimalMulRound | DecimalDivRound => {
            let (ac, as_, _) = as_decimal(&receiver)?;
            let (bc, bs, _) = as_decimal(args.first().unwrap_or(&Val::Unit))?;
            let target = parse_scale_arg(args.get(1).unwrap_or(&Val::Unit));
            let mode = rounding_mode(args.get(2).unwrap_or(&Val::Unit));
            let result = target.and_then(|to| {
                let coef = match kind {
                    Builtin::DecimalAddRound => fixed_round_pair(ac, as_, bc, bs, to, &mode, true)?,
                    Builtin::DecimalSubRound => {
                        fixed_round_pair(ac, as_, bc, bs, to, &mode, false)?
                    }
                    Builtin::DecimalMulRound => {
                        let product = ac.checked_mul(bc).ok_or(NumError::Overflow)?;
                        crate::host::dec_round_to_scale(product, as_ + bs, to, &mode)
                            .ok_or(NumError::Overflow)?
                    }
                    _ => {
                        if bc == 0 {
                            return Err(NumError::DivisionByZero);
                        }
                        let shift = bs as u32 + to as u32;
                        let num = ac
                            .checked_mul(crate::host::pow10_i128(shift).ok_or(NumError::Overflow)?)
                            .ok_or(NumError::Overflow)?;
                        let den = bc
                            .checked_mul(
                                crate::host::pow10_i128(as_ as u32).ok_or(NumError::Overflow)?,
                            )
                            .ok_or(NumError::Overflow)?;
                        round_rational(num, den, &mode)?
                    }
                };
                Ok((coef, to, DecimalWidth::I128))
            });
            decimal_result(ty, result)
        }
        DecimalFixedFromInt { scale, width, from } => {
            let result: Result<Val, NumError> = (|| {
                let value = match &receiver {
                    Val::Fixed { value, .. } => match value {
                        crate::int::IntValue::Signed(n) => *n,
                        crate::int::IntValue::Unsigned(u) => {
                            i128::try_from(*u).map_err(|_| NumError::Overflow)?
                        }
                    },
                    Val::Int(n) => *n,
                    _ => return Err(NumError::Overflow),
                };
                let _ = from;
                let factor = crate::host::pow10_i128(*scale as u32).ok_or(NumError::Overflow)?;
                let coef = value.checked_mul(factor).ok_or(NumError::Overflow)?;
                fixed_decimal_value(coef, *scale, *width)
            })();
            wrap_arith_result(ty, result)
        }
        DecimalFixedFromJsonNumber { scale, width } => match receiver {
            Val::JsonNumber(raw) => match crate::host::dec_parse_fixed(&raw, *scale, *width) {
                Some(coef) => Ok(some(Val::Decimal {
                    coef,
                    scale: *scale,
                    width: *width,
                })),
                None => Ok(none()),
            },
            other => Err(format!(
                "expected JsonNumber, got {}",
                val_kind_local(&other)
            )),
        },
        DecimalFixedAdd { scale, width } | DecimalFixedSub { scale, width } => {
            let (a, _, _) = as_decimal(&receiver)?;
            let (b, _, _) = as_decimal(args.first().unwrap_or(&Val::Unit))?;
            let result = match kind {
                Builtin::DecimalFixedAdd { .. } => a.checked_add(b),
                _ => a.checked_sub(b),
            }
            .ok_or(NumError::Overflow)
            .and_then(|c| fixed_decimal_value(c, *scale, *width));
            wrap_arith_result(ty, result)
        }
        DecimalFixedMul { s1, s2, width } => {
            let (a, _, _) = as_decimal(&receiver)?;
            let (b, _, _) = as_decimal(args.first().unwrap_or(&Val::Unit))?;
            let result = a
                .checked_mul(b)
                .ok_or(NumError::Overflow)
                .and_then(|c| fixed_decimal_value(c, s1.saturating_add(*s2), *width));
            wrap_arith_result(ty, result)
        }
        DecimalFixedDiv { scale, width } => {
            let (a, _, _) = as_decimal(&receiver)?;
            let (b, _, _) = as_decimal(args.first().unwrap_or(&Val::Unit))?;
            let result =
                fixed_div_exact(a, b, *scale).and_then(|c| fixed_decimal_value(c, *scale, *width));
            wrap_arith_result(ty, result)
        }
        DecimalFixedRem { scale, width } => {
            let (a, _, _) = as_decimal(&receiver)?;
            let (b, _, _) = as_decimal(args.first().unwrap_or(&Val::Unit))?;
            let result = if b == 0 {
                Err(NumError::DivisionByZero)
            } else if b == -1 {
                fixed_decimal_value(0, *scale, *width)
            } else {
                match a.checked_rem(b) {
                    Some(rem) => fixed_decimal_value(rem, *scale, *width),
                    None => Err(NumError::Overflow),
                }
            };
            wrap_arith_result(ty, result)
        }
        DecimalFixedNeg { scale, width } => {
            let (a, _, _) = as_decimal(&receiver)?;
            let result = a
                .checked_neg()
                .ok_or(NumError::Overflow)
                .and_then(|c| fixed_decimal_value(c, *scale, *width));
            wrap_arith_result(ty, result)
        }
        DecimalFixedAbs { scale, width } => {
            let (a, _, _) = as_decimal(&receiver)?;
            let result = a
                .checked_abs()
                .ok_or(NumError::Overflow)
                .and_then(|c| fixed_decimal_value(c, *scale, *width));
            wrap_arith_result(ty, result)
        }
        DecimalFixedRound {
            from_scale,
            to_scale,
            to_width,
            ..
        } => {
            let (a, _, _) = as_decimal(&receiver)?;
            let mode = rounding_mode(args.first().unwrap_or(&Val::Unit));
            let result = decimal_round_value(a, *from_scale, *to_scale, &mode)
                .and_then(|c| fixed_decimal_value(c, *to_scale, *to_width));
            wrap_arith_result(ty, result)
        }
        DecimalFixedAddRound {
            s1,
            s2,
            to_scale,
            to_width,
            ..
        }
        | DecimalFixedSubRound {
            s1,
            s2,
            to_scale,
            to_width,
            ..
        } => {
            let (a, _, _) = as_decimal(&receiver)?;
            let (b, _, _) = as_decimal(args.first().unwrap_or(&Val::Unit))?;
            let mode = rounding_mode(args.get(1).unwrap_or(&Val::Unit));
            let add = matches!(kind, Builtin::DecimalFixedAddRound { .. });
            let result = fixed_round_pair(a, *s1, b, *s2, *to_scale, &mode, add)
                .and_then(|c| fixed_decimal_value(c, *to_scale, *to_width));
            wrap_arith_result(ty, result)
        }
        DecimalFixedMulRound {
            s1,
            s2,
            to_scale,
            to_width,
            ..
        } => {
            let (a, _, _) = as_decimal(&receiver)?;
            let (b, _, _) = as_decimal(args.first().unwrap_or(&Val::Unit))?;
            let mode = rounding_mode(args.get(1).unwrap_or(&Val::Unit));
            let result = a
                .checked_mul(b)
                .ok_or(NumError::Overflow)
                .and_then(|c| {
                    crate::host::dec_round_to_scale(c, s1.saturating_add(*s2), *to_scale, &mode)
                        .ok_or(NumError::Overflow)
                })
                .and_then(|c| fixed_decimal_value(c, *to_scale, *to_width));
            wrap_arith_result(ty, result)
        }
        DecimalFixedDivRound {
            s1,
            s2,
            to_scale,
            to_width,
            ..
        } => {
            let (a, _, _) = as_decimal(&receiver)?;
            let (b, _, _) = as_decimal(args.first().unwrap_or(&Val::Unit))?;
            let mode = rounding_mode(args.get(1).unwrap_or(&Val::Unit));
            let result = (|| -> Result<Val, NumError> {
                if b == 0 {
                    return Err(NumError::DivisionByZero);
                }
                let num = a
                    .checked_mul(
                        crate::host::pow10_i128(*s2 as u32 + *to_scale as u32)
                            .ok_or(NumError::Overflow)?,
                    )
                    .ok_or(NumError::Overflow)?;
                let den = b
                    .checked_mul(crate::host::pow10_i128(*s1 as u32).ok_or(NumError::Overflow)?)
                    .ok_or(NumError::Overflow)?;
                let rounded = round_rational(num, den, &mode)?;
                fixed_decimal_value(rounded, *to_scale, *to_width)
            })();
            wrap_arith_result(ty, result)
        }
        JsonNumber => match receiver {
            Val::Str(text) => Ok(crate::host::json_number_result(&text)),
            other => Err(format!(
                "json.number expects Utf8, got {}",
                val_kind_local(&other)
            )),
        },
        other => Err(unsupported(format!("builtin {:?}", other))),
    }
}

// Compatibility helper: `contains_key` is used for maps/dicts while `contains`
// is used for sets. Route by value kind so reuse of `call_method` stays exact.
fn call_contains_or_key(
    ir: Option<&IrProgram>,
    rt: &mut dyn InterpRuntime,
    receiver: Val,
    args: &[Val],
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    match receiver {
        Val::Set(_) => call_method(receiver, "contains", args, ir, rt, ctx),
        _ => call_method(receiver, "contains_key", args, ir, rt, ctx),
    }
}

/// Classify an interpreter string error into the structured public error.
fn structured_error(ir: &IrProgram, err: String, ctx: &mut CallCtx) -> CallError {
    let frames = ctx
        .error_frames
        .take()
        .unwrap_or_else(|| ctx.frames.clone());
    let native = ctx.native_error.take();
    let kind = if let Some(native) = native {
        let module_name = ir
            .modules
            .get(native.module)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| format!("module#{}", native.module));
        CallErrorKind::Native {
            module: module_name,
            module_id: native.module,
            item: native.item,
            kind: native.kind,
        }
    } else if err == "fuel exhausted" {
        CallErrorKind::Fuel
    } else if err.starts_with("call depth exceeded") || err.starts_with("recursion depth exceeded")
    {
        CallErrorKind::Recursion
    } else if let Some(rest) = err.strip_prefix(UNSUPPORTED_CONSTRUCT) {
        let construct = rest.strip_prefix(": ").unwrap_or(rest).trim().to_string();
        CallErrorKind::Unsupported { construct }
    } else {
        CallErrorKind::Runtime
    };
    CallError {
        kind,
        message: err,
        frames,
    }
}

/// Invoke a compiled function with structured error information and call-stack
/// context. Intended for the CLI `lt call` interpreter backend.
pub fn invoke_fn(
    ir: &IrProgram,
    module: usize,
    name: &str,
    args: Vec<Val>,
    ctx: &mut CallCtx,
) -> Result<Val, CallError> {
    ctx.reset_error_state();
    let mut rt = crate::runtime::Runtime::new(ir);
    rt.collecting = false;
    rt.spec_mode = false;
    match call_ir_fn(&mut rt, ir, module, name, args, ctx) {
        Ok(value) => Ok(value),
        Err(err) => Err(structured_error(ir, err, ctx)),
    }
}

/// Invoke a specific function declaration index (used when overloaded receiver
/// functions share a name).
pub fn invoke_fn_index(
    ir: &IrProgram,
    module: usize,
    index: usize,
    args: Vec<Val>,
    ctx: &mut CallCtx,
) -> Result<Val, CallError> {
    ctx.reset_error_state();
    let mut rt = crate::runtime::Runtime::new(ir);
    rt.collecting = false;
    rt.spec_mode = false;
    match call_ir_fn_index(&mut rt, ir, module, index, args, ctx) {
        Ok(value) => Ok(value),
        Err(err) => Err(structured_error(ir, err, ctx)),
    }
}

/// Evaluate a compiled package binding with structured error information and
/// call-stack context. Intended for the CLI `lt call` interpreter backend.
pub fn invoke_binding(
    ir: &IrProgram,
    module: usize,
    name: &str,
    ctx: &mut CallCtx,
) -> Result<Val, CallError> {
    ctx.reset_error_state();
    let mut rt = crate::runtime::Runtime::new(ir);
    rt.collecting = false;
    rt.spec_mode = false;
    match eval_ir_binding(&mut rt, ir, module, name, ctx) {
        Ok(value) => Ok(value),
        Err(err) => Err(structured_error(ir, err, ctx)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{new_ctx, Env, Runtime};
    use crate::value::{bool_, canonical, int128 as val_int128, unit};
    use lt_hir::{check_entries, MapLoader};
    use std::path::PathBuf;

    const EXPECT_SRC: &str = r#"wave9_expect :: package {
  int, expect :: use "std"
  add8 :: (a: U8, b: U8) -> Result<U8, NumError> { int.add(a, b) }
  pass_eq :: test { expect.eq(add8(1, 2), 3) }
  fail_eq :: test { expect.eq(1, 2) }
  fail_eq_from_err :: test { expect.eq(add8(255, 1), 2) }
  pass_not_equal :: test { expect.not_equal(1, 2) }
  fail_not_equal :: test { expect.not_equal(1, 1) }
  pass_true :: test { expect.true(true) }
  fail_true :: test { expect.true(false) }
  pass_false :: test { expect.false(false) }
  fail_false :: test { expect.false(true) }
}"#;

    fn fixture() -> lt_ir::IrProgram {
        let mut loader = MapLoader::default();
        loader.add("app.lt", EXPECT_SRC);
        let checked = check_entries(&[PathBuf::from("app.lt")], &mut loader);
        assert!(
            checked.is_ok(),
            "fixture diagnostics: {:?}",
            checked.diagnostics
        );
        let names: Vec<String> = checked
            .program
            .modules
            .iter()
            .map(|module| module.name.clone())
            .collect();
        let (ir, diagnostics) = lt_ir::lower_program(&checked.program, &checked.types, names);
        assert!(diagnostics.is_empty(), "lower diagnostics: {diagnostics:?}");
        ir
    }

    fn run_test(ir: &lt_ir::IrProgram, title: &str) -> EvalResult<Val> {
        let module = ir
            .modules
            .iter()
            .position(|module| module.name == "wave9_expect")
            .expect("root module");
        let test = ir.modules[module]
            .tests
            .iter()
            .find(|test| test.title == title)
            .unwrap_or_else(|| panic!("missing test {title}"));
        let mut rt = Runtime::new(ir);
        let mut ctx = new_ctx(100_000);
        let mut env = Env::new();
        eval_ir_stmts(&test.body.stmts, &mut env, &mut rt, ir, module, &mut ctx)
    }

    #[test]
    fn expect_assertions_pass_and_fail_with_diagnostics() {
        let ir = fixture();
        for passing in ["pass_eq", "pass_not_equal", "pass_true", "pass_false"] {
            let out = run_test(&ir, passing);
            assert!(out.is_ok(), "{passing} should pass: {out:?}");
            assert_eq!(canonical(&out.unwrap()), canonical(&unit()));
        }
        for failing in [
            "fail_eq",
            "fail_eq_from_err",
            "fail_not_equal",
            "fail_true",
            "fail_false",
        ] {
            let err = run_test(&ir, failing).expect_err(failing);
            assert!(
                err.contains("expectation failed"),
                "{failing} should report an expectation failure, got `{err}`"
            );
            assert!(
                !err.contains(UNSUPPORTED_CONSTRUCT),
                "{failing} must not be reported as unsupported: `{err}`"
            );
        }
    }

    #[test]
    fn expect_aliases_and_unknown_names() {
        assert!(eval_expect("equal", &[val_int128(4), val_int128(4)]).is_ok());
        assert!(eval_expect("equal", &[val_int128(4), val_int128(5)]).is_err());
        assert!(eval_expect("true", &[bool_(true)]).is_ok());
        assert!(eval_expect("false", &[bool_(false)]).is_ok());
        let err = eval_expect("bogus", &[]).expect_err("unknown expect name");
        assert!(
            err.contains(UNSUPPORTED_CONSTRUCT),
            "unknown expect names must be unsupported-construct: `{err}`"
        );
    }
}
