//! Type-directed JSON codec shared by `lt call` backends.
//!
//! Decoding, encoding, and canonicalization are driven by the declared
//! `lt_hir::Ty` and the IR declaration metadata (`IrStruct`/`IrEnum`). The
//! interpreter value type [`Val`] cannot represent every LT type (Decimal,
//! Bytes, JsonNumber, functions, handles); those are rejected with a clear
//! `Unsupported` error for interpreter execution while canonicalization still
//! validates them for the host backend.

use crate::int::{IntLit, IntType, IntValue};
use crate::ir_interp::named_tag;
use crate::json::Json;
use crate::value::{bool_, err, fixed, int128, none, ok, some, str_, unit, Val};
use lt_hir::types::substitute;
use lt_hir::{DecimalWidth, FixedInt, TextType, Ty, TypeName};
use lt_ir::{IrEnum, IrModule, IrProgram, IrStruct};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    /// Invalid input/result JSON (argument error, exit 2 at the CLI boundary).
    Invalid { path: String, message: String },
    /// Construct outside the interpreter's value model (exit 1).
    Unsupported { message: String },
}

impl CodecError {
    pub fn is_invalid(&self) -> bool {
        matches!(self, CodecError::Invalid { .. })
    }

    pub fn is_unsupported(&self) -> bool {
        matches!(self, CodecError::Unsupported { .. })
    }

    pub fn message(&self) -> String {
        match self {
            CodecError::Invalid { path, message } => format!("{path}: {message}"),
            CodecError::Unsupported { message } => message.clone(),
        }
    }
}

impl std::fmt::Display for CodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CodecError::Invalid { path, message } => write!(f, "{path}: {message}"),
            CodecError::Unsupported { message } => f.write_str(message),
        }
    }
}

impl std::error::Error for CodecError {}

fn invalid(path: &str, message: impl Into<String>) -> CodecError {
    CodecError::Invalid {
        path: path.to_string(),
        message: message.into(),
    }
}

fn unsupported(message: impl Into<String>) -> CodecError {
    CodecError::Unsupported {
        message: message.into(),
    }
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

fn is_prelude_pair(ir: &IrProgram, name: &TypeName) -> bool {
    name.name == "Pair" && ir.modules.get(name.module).is_some_and(|m| m.is_prelude)
}

fn lookup_module<'a>(
    ir: &'a IrProgram,
    module: usize,
    name: &TypeName,
) -> Result<&'a IrModule, CodecError> {
    ir.modules.get(module).ok_or_else(|| {
        unsupported(format!(
            "cannot resolve codec metadata for type `{name}` (module {module} missing)"
        ))
    })
}

fn lookup_struct<'a>(
    ir: &'a IrProgram,
    name: &TypeName,
    args: &[Ty],
) -> Result<(&'a IrStruct, HashMap<String, Ty>), CodecError> {
    let module = lookup_module(ir, name.module, name)?;
    let decl = module
        .structs
        .iter()
        .find(|decl| decl.name == name.name)
        .ok_or_else(|| unsupported(format!("cannot resolve struct type `{name}`")))?;
    let subst = generic_subst(&decl.generics, args, name)?;
    Ok((decl, subst))
}

fn lookup_enum<'a>(
    ir: &'a IrProgram,
    name: &TypeName,
    args: &[Ty],
) -> Result<(&'a IrEnum, HashMap<String, Ty>), CodecError> {
    let module = lookup_module(ir, name.module, name)?;
    let decl = module
        .enums
        .iter()
        .find(|decl| decl.name == name.name)
        .ok_or_else(|| unsupported(format!("cannot resolve enum type `{name}`")))?;
    let subst = generic_subst(&decl.generics, args, name)?;
    Ok((decl, subst))
}

fn generic_subst(
    generics: &[String],
    args: &[Ty],
    name: &TypeName,
) -> Result<HashMap<String, Ty>, CodecError> {
    if generics.len() != args.len() {
        return Err(unsupported(format!(
            "type `{name}` expects {} type argument(s), got {}",
            generics.len(),
            args.len()
        )));
    }
    let mut subst = HashMap::new();
    for (generic, arg) in generics.iter().zip(args.iter()) {
        subst.insert(generic.clone(), arg.clone());
    }
    Ok(subst)
}

fn encodes_null(ty: &Ty) -> bool {
    matches!(ty, Ty::Option(_) | Ty::Unit)
}

fn contains_handle(ty: &Ty) -> bool {
    match ty {
        Ty::Handle(_) => true,
        Ty::List(inner)
        | Ty::Set(inner)
        | Ty::Option(inner)
        | Ty::Dict(inner)
        | Ty::Array(inner, _) => contains_handle(inner),
        Ty::Map(k, v) | Ty::Result(k, v) => contains_handle(k) || contains_handle(v),
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
            params.iter().any(contains_handle) || contains_handle(ret)
        }
        Ty::Named(_, args) => args.iter().any(contains_handle),
        _ => false,
    }
}

/// Check whether the interpreter can represent values of `ty` as [`Val`].
/// Unsupported types return a clear `Unsupported` error instead of silently
/// mis-decoding.
pub fn ensure_val_representable(ty: &Ty, ir: &IrProgram) -> Result<(), CodecError> {
    let mut visiting = Vec::new();
    ensure_representable_rec(ty, ir, &mut visiting)
}

fn ensure_representable_rec(
    ty: &Ty,
    ir: &IrProgram,
    visiting: &mut Vec<(usize, String)>,
) -> Result<(), CodecError> {
    match ty {
        Ty::Decimal | Ty::DecimalFixed { .. } | Ty::JsonNumber | Ty::Bytes => Ok(()),
        Ty::Fn(..) | Ty::FnPtr(..) => Err(unsupported(format!(
            "function value type `{ty}` is not supported by `lt call`"
        ))),
        Ty::Handle(name) => Err(unsupported(format!(
            "handle type `handle({})` is not supported by `lt call`",
            name.name
        ))),
        Ty::Generic(name) => Err(unsupported(format!(
            "unresolved generic type parameter `{name}` is not supported by `lt call`"
        ))),
        Ty::Var(_) | Ty::Error => Err(unsupported(format!(
            "type `{ty}` is not representable in `lt call`"
        ))),
        Ty::List(inner)
        | Ty::Set(inner)
        | Ty::Option(inner)
        | Ty::Dict(inner)
        | Ty::Array(inner, _) => ensure_representable_rec(inner, ir, visiting),
        Ty::Map(k, v) | Ty::Result(k, v) => {
            ensure_representable_rec(k, ir, visiting)?;
            ensure_representable_rec(v, ir, visiting)
        }
        Ty::Named(name, args) => {
            if is_prelude_pair(ir, name) {
                for arg in args {
                    ensure_representable_rec(arg, ir, visiting)?;
                }
                return Ok(());
            }
            if let Ok((decl, subst)) = lookup_struct(ir, name, args) {
                let key = (name.module, decl.name.clone());
                if visiting.contains(&key) {
                    return Ok(());
                }
                visiting.push(key);
                for field in &decl.fields {
                    let field_ty = substitute(&field.ty, &subst);
                    ensure_representable_rec(&field_ty, ir, visiting)?;
                }
                visiting.pop();
                return Ok(());
            }
            if let Ok((decl, subst)) = lookup_enum(ir, name, args) {
                let key = (name.module, decl.name.clone());
                if visiting.contains(&key) {
                    return Ok(());
                }
                visiting.push(key);
                for variant in &decl.variants {
                    for payload in &variant.payload {
                        let payload_ty = substitute(payload, &subst);
                        ensure_representable_rec(&payload_ty, ir, visiting)?;
                    }
                }
                visiting.pop();
                return Ok(());
            }
            Err(unsupported(format!(
                "cannot resolve named type `{name}` in program IR"
            )))
        }
        Ty::Int | Ty::Fixed(_) | Ty::Bool | Ty::Str | Ty::Text(_) | Ty::Unit => Ok(()),
    }
}

/// Does this type contain a handle anywhere? Used by CLI selector preflight.
pub fn type_contains_handle(ty: &Ty) -> bool {
    contains_handle(ty)
}

// ---------------------------------------------------------------------------
// Canonicalization: JSON -> canonical JSON, without needing Val.
// ---------------------------------------------------------------------------

pub fn canonicalize_json(ty: &Ty, json: &Json, ir: &IrProgram) -> Result<Json, CodecError> {
    canonicalize_json_at(ty, json, ir, "$")
}

pub fn canonicalize_json_at(
    ty: &Ty,
    json: &Json,
    ir: &IrProgram,
    path: &str,
) -> Result<Json, CodecError> {
    canon(ir, ty, json, path)
}

fn require_str<'a>(json: &'a Json, path: &str, expected: &str) -> Result<&'a str, CodecError> {
    match json {
        Json::Str(s) => Ok(s.as_str()),
        other => Err(invalid(
            path,
            format!("expected {expected}, got {}", json_kind(other)),
        )),
    }
}

fn require_bool(json: &Json, path: &str) -> Result<bool, CodecError> {
    match json {
        Json::Bool(b) => Ok(*b),
        other => Err(invalid(
            path,
            format!("expected boolean, got {}", json_kind(other)),
        )),
    }
}

fn require_arr<'a>(json: &'a Json, path: &str) -> Result<&'a [Json], CodecError> {
    match json {
        Json::Arr(items) => Ok(items.as_slice()),
        other => Err(invalid(
            path,
            format!("expected array, got {}", json_kind(other)),
        )),
    }
}

fn require_obj<'a>(json: &'a Json, path: &str) -> Result<&'a [(String, Json)], CodecError> {
    match json {
        Json::Obj(fields) => Ok(fields.as_slice()),
        other => Err(invalid(
            path,
            format!("expected object, got {}", json_kind(other)),
        )),
    }
}

fn json_kind(json: &Json) -> &'static str {
    match json {
        Json::Null => "null",
        Json::Bool(_) => "boolean",
        Json::Num(_) | Json::RawNum(_) => "number",
        Json::Str(_) => "string",
        Json::Arr(_) => "array",
        Json::Obj(_) => "object",
    }
}

fn valid_integer_string(text: &str) -> bool {
    let digits = if let Some(rest) = text.strip_prefix('-') {
        rest
    } else {
        text
    };
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

fn parse_integer_arg(json: &Json, path: &str) -> Result<String, CodecError> {
    match json {
        Json::Num(n) => Ok(n.to_string()),
        Json::RawNum(raw) => {
            if valid_integer_string(raw) && !raw.starts_with('+') {
                Ok(raw.clone())
            } else {
                Err(invalid(
                    path,
                    format!("expected an exact integer, got JSON number `{raw}`"),
                ))
            }
        }
        Json::Str(s) => {
            if valid_integer_string(s) {
                Ok(s.clone())
            } else {
                Err(invalid(
                    path,
                    format!("expected a decimal integer string, got `{s}`"),
                ))
            }
        }
        other => Err(invalid(
            path,
            format!(
                "expected an integer as JSON number or decimal string, got {}",
                json_kind(other)
            ),
        )),
    }
}

fn parse_int_lit_arg(json: &Json, path: &str) -> Result<IntLit, CodecError> {
    let text = parse_integer_arg(json, path)?;
    IntLit::parse_decimal(&text)
        .ok_or_else(|| invalid(path, format!("invalid integer value `{text}`")))
}

fn int_lit_to_i128(lit: IntLit) -> Option<i128> {
    lit.to_i128()
}

fn json_text_number(json: &Json) -> Option<String> {
    match json {
        Json::Num(n) => Some(n.to_string()),
        Json::RawNum(raw) => Some(raw.clone()),
        Json::Str(s) => Some(s.clone()),
        _ => None,
    }
}

struct ParsedDecimal {
    neg: bool,
    digits: String,
    frac_len: i64,
    exp: i64,
}

fn parse_decimal_parts(text: &str, path: &str) -> Result<ParsedDecimal, CodecError> {
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    let mut neg = false;
    if matches!(bytes.get(pos), Some(b'+') | Some(b'-')) {
        neg = bytes[pos] == b'-';
        pos += 1;
    }
    let int_start = pos;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        pos += 1;
    }
    if pos == int_start {
        return Err(invalid(path, format!("malformed decimal `{text}`")));
    }
    let int_part = &text[int_start..pos];
    let mut frac_part = "";
    if bytes.get(pos) == Some(&b'.') {
        pos += 1;
        let frac_start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos == frac_start {
            return Err(invalid(path, format!("malformed decimal `{text}`")));
        }
        frac_part = &text[frac_start..pos];
    }
    let mut exp: i64 = 0;
    if matches!(bytes.get(pos), Some(b'e') | Some(b'E')) {
        pos += 1;
        let mut exp_neg = false;
        if matches!(bytes.get(pos), Some(b'+') | Some(b'-')) {
            exp_neg = bytes[pos] == b'-';
            pos += 1;
        }
        let exp_start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos == exp_start {
            return Err(invalid(path, format!("malformed decimal `{text}`")));
        }
        let exp_text = &text[exp_start..pos];
        let trimmed = exp_text.trim_start_matches('0');
        if trimmed.len() > 6 {
            return Err(invalid(
                path,
                format!("decimal exponent out of range `{text}`"),
            ));
        }
        let magnitude = if trimmed.is_empty() {
            0
        } else {
            trimmed
                .parse::<i64>()
                .map_err(|_| invalid(path, format!("decimal exponent out of range `{text}`")))?
        };
        exp = if exp_neg { -magnitude } else { magnitude };
    }
    if pos != bytes.len() {
        return Err(invalid(path, format!("malformed decimal `{text}`")));
    }
    let mut digits = String::with_capacity(int_part.len() + frac_part.len());
    digits.push_str(int_part);
    digits.push_str(frac_part);
    let trimmed = digits.trim_start_matches('0').to_string();
    Ok(ParsedDecimal {
        neg: neg && !trimmed.is_empty(),
        digits: trimmed,
        frac_len: frac_part.len() as i64,
        exp,
    })
}

fn format_decimal_fixed(coef: i128, scale: u8) -> String {
    if scale == 0 {
        return coef.to_string();
    }
    let scale = scale as usize;
    let sign = if coef < 0 { "-" } else { "" };
    let digits = coef.unsigned_abs().to_string();
    let padded = if digits.len() <= scale {
        format!("{}{}", "0".repeat(scale - digits.len() + 1), digits)
    } else {
        digits
    };
    let split = padded.len() - scale;
    format!("{sign}{}.{}", &padded[..split], &padded[split..])
}

fn parse_decimal_fixed_arg(
    json: &Json,
    path: &str,
    scale: u8,
    width: DecimalWidth,
) -> Result<i128, CodecError> {
    let text = match json_text_number(json) {
        Some(text) => text,
        None => {
            return Err(invalid(
                path,
                format!(
                    "expected decimal string or JSON number, got {}",
                    json_kind(json)
                ),
            ))
        }
    };
    let parsed = parse_decimal_parts(&text, path)?;
    let coefficient = scale_decimal_to_fixed(&parsed, scale, width, path, &text)?;
    Ok(coefficient)
}

fn scale_decimal_to_fixed(
    parsed: &ParsedDecimal,
    scale: u8,
    width: DecimalWidth,
    path: &str,
    text: &str,
) -> Result<i128, CodecError> {
    let mag = if parsed.digits.is_empty() {
        0u128
    } else {
        let shift = parsed.exp - parsed.frac_len + scale as i64;
        if shift >= 0 {
            if shift > 40 || parsed.digits.len() as i64 + shift > 40 {
                return Err(invalid(
                    path,
                    format!(
                        "decimal `{text}` is out of range for `Decimal<{scale}, {}>`",
                        width.name()
                    ),
                ));
            }
            let mut digits = parsed.digits.clone();
            digits.push_str(&"0".repeat(shift as usize));
            digits.parse::<u128>().map_err(|_| {
                invalid(
                    path,
                    format!(
                        "decimal `{text}` is out of range for `Decimal<{scale}, {}>`",
                        width.name()
                    ),
                )
            })?
        } else {
            let drop = -shift;
            if drop > parsed.digits.len() as i64 {
                return Err(invalid(
                    path,
                    format!(
                        "decimal `{text}` has a non-zero digit beyond scale {scale} (no silent rounding)"
                    ),
                ));
            }
            let end = parsed.digits.len() - drop as usize;
            if parsed.digits.as_bytes()[end..].iter().any(|b| *b != b'0') {
                return Err(invalid(
                    path,
                    format!(
                        "decimal `{text}` has a non-zero digit beyond scale {scale} (no silent rounding)"
                    ),
                ));
            }
            let kept = &parsed.digits[..end];
            if kept.is_empty() {
                0
            } else {
                kept.parse::<u128>().map_err(|_| {
                    invalid(
                        path,
                        format!(
                            "decimal `{text}` is out of range for `Decimal<{scale}, {}>`",
                            width.name()
                        ),
                    )
                })?
            }
        }
    };
    let min_mag = width.min().unsigned_abs();
    let max_mag = width.max() as u128;
    if parsed.neg {
        if mag > min_mag {
            return Err(invalid(
                path,
                format!(
                    "decimal `{text}` is out of range for `Decimal<{scale}, {}>`",
                    width.name()
                ),
            ));
        }
        if mag == min_mag {
            Ok(width.min())
        } else if mag == 0 {
            Ok(0)
        } else {
            Ok(-(mag as i128))
        }
    } else {
        if mag > max_mag {
            return Err(invalid(
                path,
                format!(
                    "decimal `{text}` is out of range for `Decimal<{scale}, {}>`",
                    width.name()
                ),
            ));
        }
        Ok(mag as i128)
    }
}

fn parse_dynamic_decimal(json: &Json, path: &str) -> Result<String, CodecError> {
    let text = match json_text_number(json) {
        Some(text) => text,
        None => {
            return Err(invalid(
                path,
                format!(
                    "expected decimal string or JSON number, got {}",
                    json_kind(json)
                ),
            ))
        }
    };
    let parsed = parse_decimal_parts(&text, path)?;
    if parsed.digits.is_empty() {
        return Ok("0".to_string());
    }
    let mut digits = parsed.digits.clone();
    let mut scale = parsed.frac_len - parsed.exp;
    if scale < 0 {
        let zeros = (-scale) as usize;
        if zeros > 40 || digits.len() + zeros > 40 {
            return Err(invalid(path, format!("decimal `{text}` is out of range")));
        }
        digits.push_str(&"0".repeat(zeros));
        scale = 0;
    }
    let mut scale_usize = scale as usize;
    if scale_usize > 40 {
        return Err(invalid(path, format!("decimal `{text}` is out of range")));
    }
    if scale_usize > 28 {
        while scale_usize > 28 && digits.ends_with('0') {
            digits.pop();
            scale_usize -= 1;
        }
        if scale_usize > 28 {
            return Err(invalid(
                path,
                format!("decimal `{text}` needs more than 28 fractional digits"),
            ));
        }
    }
    let magnitude = digits
        .parse::<u128>()
        .map_err(|_| invalid(path, format!("decimal `{text}` is out of range")))?;
    let limit_neg = 1u128 << 127;
    let limit_pos = i128::MAX as u128;
    let coef = if parsed.neg {
        if magnitude > limit_neg {
            return Err(invalid(path, format!("decimal `{text}` is out of range")));
        }
        if magnitude == limit_neg {
            i128::MIN
        } else {
            -(magnitude as i128)
        }
    } else {
        if magnitude > limit_pos {
            return Err(invalid(path, format!("decimal `{text}` is out of range")));
        }
        magnitude as i128
    };
    Ok(format_decimal_fixed(coef, scale_usize as u8))
}

fn valid_json_number_lexeme(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    if bytes.get(pos) == Some(&b'-') {
        pos += 1;
    }
    match bytes.get(pos) {
        Some(b'0') => pos += 1,
        Some(b'1'..=b'9') => {
            pos += 1;
            while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                pos += 1;
            }
        }
        _ => return false,
    }
    if bytes.get(pos) == Some(&b'.') {
        pos += 1;
        let start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos == start {
            return false;
        }
    }
    if matches!(bytes.get(pos), Some(b'e') | Some(b'E')) {
        pos += 1;
        if matches!(bytes.get(pos), Some(b'+') | Some(b'-')) {
            pos += 1;
        }
        let start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos == start {
            return false;
        }
    }
    pos == bytes.len()
}

fn canon_json_number(json: &Json, path: &str) -> Result<Json, CodecError> {
    let text = match json {
        Json::RawNum(raw) => raw.clone(),
        Json::Num(n) => n.to_string(),
        Json::Str(s) => s.clone(),
        other => {
            return Err(invalid(
                path,
                format!(
                    "expected JSON number or numeric string, got {}",
                    json_kind(other)
                ),
            ))
        }
    };
    if !valid_json_number_lexeme(&text) {
        return Err(invalid(
            path,
            format!("`{text}` is not a valid JSON number"),
        ));
    }
    Ok(Json::RawNum(text))
}

fn canon(ir: &IrProgram, ty: &Ty, json: &Json, path: &str) -> Result<Json, CodecError> {
    match ty {
        Ty::Unit => match json {
            Json::Null => Ok(Json::Null),
            other => Err(invalid(
                path,
                format!("expected null for Unit, got {}", json_kind(other)),
            )),
        },
        Ty::Bool => Ok(Json::Bool(require_bool(json, path)?)),
        Ty::Int => {
            let lit = parse_int_lit_arg(json, path)?;
            let value = int_lit_to_i128(lit)
                .and_then(|n| i64::try_from(n).ok())
                .ok_or_else(|| invalid(path, "integer does not fit in Int (i64)"))?;
            Ok(Json::Str(value.to_string()))
        }
        Ty::Fixed(kind) => {
            let lit = parse_int_lit_arg(json, path)?;
            let target = int_type_of(*kind);
            let value = lit.to_typed_value(target).ok_or_else(|| {
                invalid(path, format!("integer does not fit in `{}`", kind.name()))
            })?;
            Ok(Json::Str(value.to_string_radix10()))
        }
        Ty::DecimalFixed { scale, width } => {
            let coef = parse_decimal_fixed_arg(json, path, *scale, *width)?;
            Ok(Json::Str(format_decimal_fixed(coef, *scale)))
        }
        Ty::Decimal => {
            let text = parse_dynamic_decimal(json, path)?;
            Ok(Json::Str(text))
        }
        Ty::JsonNumber => canon_json_number(json, path),
        Ty::Str => Ok(Json::Str(require_str(json, path, "string")?.to_string())),
        Ty::Text(kind) => {
            let text = require_str(json, path, "string")?;
            if *kind == TextType::Ascii && text.chars().any(|ch| ch as u32 > 0x7F) {
                return Err(invalid(path, "string is not valid ASCII"));
            }
            Ok(Json::Str(text.to_string()))
        }
        Ty::Bytes => {
            let items = require_arr(json, path)?;
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                let item_path = format!("{path}[{index}]");
                match item {
                    Json::Num(_) | Json::RawNum(_) => {
                        let lit = parse_int_lit_arg(item, &item_path)?;
                        let value = lit.to_u128().filter(|v| *v <= 255).ok_or_else(|| {
                            invalid(&item_path, "byte must be an integer in 0..=255")
                        })?;
                        out.push(Json::Num(value as i64));
                    }
                    other => {
                        return Err(invalid(
                            &item_path,
                            format!("byte must be a JSON integer, got {}", json_kind(other)),
                        ))
                    }
                }
            }
            Ok(Json::Arr(out))
        }
        Ty::List(inner) => {
            let items = require_arr(json, path)?;
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                out.push(canon(ir, inner, item, &format!("{path}[{index}]"))?);
            }
            Ok(Json::Arr(out))
        }
        Ty::Array(inner, dims) => canon_array(ir, inner, dims, json, path),
        Ty::Set(inner) => {
            let items = require_arr(json, path)?;
            let mut canon_items = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                canon_items.push(canon(ir, inner, item, &format!("{path}[{index}]"))?);
            }
            let sorted = sort_and_dedup(ir, inner, canon_items, path)?;
            Ok(Json::Arr(sorted))
        }
        Ty::Map(key_ty, value_ty) => {
            let items = require_arr(json, path)?;
            let mut entries: Vec<(Json, Json)> = Vec::new();
            for (index, item) in items.iter().enumerate() {
                let item_path = format!("{path}[{index}]");
                let pair = require_arr(item, &item_path)?;
                if pair.len() != 2 {
                    return Err(invalid(
                        &item_path,
                        format!(
                            "map entry must be a 2-element array, got {} elements",
                            pair.len()
                        ),
                    ));
                }
                let key = canon(ir, key_ty, &pair[0], &format!("{item_path}[0]"))?;
                let value = canon(ir, value_ty, &pair[1], &format!("{item_path}[1]"))?;
                let mut replaced = false;
                let mut insert_at = entries.len();
                for (pos, (existing_key, existing_value)) in entries.iter_mut().enumerate() {
                    match typed_cmp(ir, key_ty, &key, existing_key)? {
                        Ordering::Less => {
                            insert_at = pos;
                            break;
                        }
                        Ordering::Equal => {
                            *existing_value = value.clone();
                            replaced = true;
                            break;
                        }
                        Ordering::Greater => {}
                    }
                }
                if !replaced {
                    entries.insert(insert_at, (key, value));
                }
            }
            Ok(Json::Arr(
                entries
                    .into_iter()
                    .map(|(key, value)| Json::Arr(vec![key, value]))
                    .collect(),
            ))
        }
        Ty::Dict(value_ty) => {
            let fields = require_obj(json, path)?;
            let mut seen = HashSet::new();
            let mut out = Vec::with_capacity(fields.len());
            for (key, value) in fields {
                if !seen.insert(key.clone()) {
                    return Err(invalid(
                        &format!("{path}.{key}"),
                        format!("duplicate object key `{key}`"),
                    ));
                }
                let value_path = format!("{path}.{key}");
                out.push((key.clone(), canon(ir, value_ty, value, &value_path)?));
            }
            Ok(Json::Obj(out))
        }
        Ty::Option(inner) => {
            if matches!(json, Json::Null) {
                return Ok(Json::Null);
            }
            if encodes_null(inner) {
                let fields = require_obj(json, path)?;
                if fields.len() != 1 || fields[0].0 != "some" {
                    return Err(invalid(
                        path,
                        format!(
                            "Option<{}> Some value must be encoded as {{\"some\": value}}",
                            inner
                        ),
                    ));
                }
                let wrapped = canon(ir, inner, &fields[0].1, &format!("{path}.some"))?;
                Ok(Json::Obj(vec![("some".to_string(), wrapped)]))
            } else {
                canon(ir, inner, json, path)
            }
        }
        Ty::Result(ok_ty, err_ty) => {
            let fields = require_obj(json, path)?;
            if fields.len() != 1 {
                return Err(invalid(
                    path,
                    "Result must be encoded as {\"ok\": value} or {\"err\": value}",
                ));
            }
            match fields[0].0.as_str() {
                "ok" => Ok(Json::Obj(vec![(
                    "ok".to_string(),
                    canon(ir, ok_ty, &fields[0].1, &format!("{path}.ok"))?,
                )])),
                "err" => Ok(Json::Obj(vec![(
                    "err".to_string(),
                    canon(ir, err_ty, &fields[0].1, &format!("{path}.err"))?,
                )])),
                other => Err(invalid(
                    path,
                    format!("unknown Result wrapper `{other}`; expected `ok` or `err`"),
                )),
            }
        }
        Ty::Fn(..) | Ty::FnPtr(..) => Err(unsupported(format!(
            "function value type `{ty}` is not representable in JSON"
        ))),
        Ty::Handle(name) => Err(unsupported(format!(
            "handle type `handle({})` is not representable in JSON",
            name.name
        ))),
        Ty::Generic(name) => Err(unsupported(format!(
            "unresolved generic type parameter `{name}` is not representable in JSON"
        ))),
        Ty::Var(_) | Ty::Error => Err(unsupported(format!(
            "type `{ty}` is not representable in JSON"
        ))),
        Ty::Named(name, args) => {
            if is_prelude_pair(ir, name) {
                if args.len() != 2 {
                    return Err(unsupported(format!(
                        "Pair expects 2 type arguments, got {}",
                        args.len()
                    )));
                }
                let items = require_arr(json, path)?;
                if items.len() != 2 {
                    return Err(invalid(
                        path,
                        format!(
                            "Pair must be a 2-element array, got {} elements",
                            items.len()
                        ),
                    ));
                }
                Ok(Json::Arr(vec![
                    canon(ir, &args[0], &items[0], &format!("{path}[0]"))?,
                    canon(ir, &args[1], &items[1], &format!("{path}[1]"))?,
                ]))
            } else if let Ok((decl, subst)) = lookup_struct(ir, name, args) {
                canon_struct(ir, decl, &subst, json, path)
            } else if let Ok((decl, subst)) = lookup_enum(ir, name, args) {
                canon_enum(ir, decl, &subst, json, path)
            } else {
                Err(unsupported(format!(
                    "cannot resolve named type `{name}` in program IR"
                )))
            }
        }
    }
}

fn canon_array(
    ir: &IrProgram,
    inner: &Ty,
    dims: &[u64],
    json: &Json,
    path: &str,
) -> Result<Json, CodecError> {
    if dims.is_empty() {
        return canon(ir, inner, json, path);
    }
    let items = require_arr(json, path)?;
    let expected = dims[0] as usize;
    if items.len() != expected {
        return Err(invalid(
            path,
            format!("expected array of length {expected}, got {}", items.len()),
        ));
    }
    let mut out = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let item_path = format!("{path}[{index}]");
        let value = if dims.len() == 1 {
            canon(ir, inner, item, &item_path)?
        } else {
            canon_array(ir, inner, &dims[1..], item, &item_path)?
        };
        out.push(value);
    }
    Ok(Json::Arr(out))
}

fn canon_struct(
    ir: &IrProgram,
    decl: &IrStruct,
    subst: &HashMap<String, Ty>,
    json: &Json,
    path: &str,
) -> Result<Json, CodecError> {
    let fields = require_obj(json, path)?;
    let mut provided: HashMap<&str, &Json> = HashMap::new();
    let mut seen = HashSet::new();
    for (key, value) in fields {
        if !decl.fields.iter().any(|field| field.name == *key) {
            return Err(invalid(
                &format!("{path}.{key}"),
                format!("unknown field `{key}` for struct `{}`", decl.name),
            ));
        }
        if !seen.insert(key.clone()) {
            return Err(invalid(
                &format!("{path}.{key}"),
                format!("duplicate field `{key}` for struct `{}`", decl.name),
            ));
        }
        provided.insert(key.as_str(), value);
    }
    let mut out = Vec::with_capacity(decl.fields.len());
    for field in &decl.fields {
        let field_path = format!("{path}.{}", field.name);
        let value = provided.get(field.name.as_str()).ok_or_else(|| {
            invalid(
                &field_path,
                format!(
                    "missing required field `{}` for struct `{}`",
                    field.name, decl.name
                ),
            )
        })?;
        let field_ty = substitute(&field.ty, subst);
        let canon_value = canon(ir, &field_ty, value, &field_path)?;
        out.push((field.name.clone(), canon_value));
    }
    Ok(Json::Obj(out))
}

fn canon_enum(
    ir: &IrProgram,
    decl: &IrEnum,
    subst: &HashMap<String, Ty>,
    json: &Json,
    path: &str,
) -> Result<Json, CodecError> {
    match json {
        Json::Str(variant_name) => {
            let variant = decl
                .variants
                .iter()
                .find(|variant| variant.name == *variant_name)
                .ok_or_else(|| {
                    invalid(
                        path,
                        format!("unknown variant `{variant_name}` for enum `{}`", decl.name),
                    )
                })?;
            if !variant.payload.is_empty() {
                return Err(invalid(
                    path,
                    format!(
                        "variant `{variant_name}` expects {} payload value(s)",
                        variant.payload.len()
                    ),
                ));
            }
            Ok(Json::Str(variant_name.clone()))
        }
        Json::Obj(fields) => {
            if fields.len() != 1 {
                return Err(invalid(
                    path,
                    format!(
                        "enum `{}` object must contain exactly one variant key",
                        decl.name
                    ),
                ));
            }
            let (variant_name, payload_json) = &fields[0];
            let variant = decl
                .variants
                .iter()
                .find(|variant| variant.name == *variant_name)
                .ok_or_else(|| {
                    invalid(
                        path,
                        format!("unknown variant `{variant_name}` for enum `{}`", decl.name),
                    )
                })?;
            if variant.payload.is_empty() {
                return Err(invalid(
                    path,
                    format!("variant `{variant_name}` has no payload; encode it as a string"),
                ));
            }
            let variant_path = format!("{path}.{variant_name}");
            if variant.payload.len() == 1 {
                let payload_ty = substitute(&variant.payload[0], subst);
                let value = canon(ir, &payload_ty, payload_json, &variant_path)?;
                Ok(Json::Obj(vec![(variant_name.clone(), value)]))
            } else {
                let items = require_arr(payload_json, &variant_path)?;
                if items.len() != variant.payload.len() {
                    return Err(invalid(
                        &variant_path,
                        format!(
                            "variant `{variant_name}` expects {} payload values, got {}",
                            variant.payload.len(),
                            items.len()
                        ),
                    ));
                }
                let mut values = Vec::with_capacity(items.len());
                for (index, (payload_ty, item)) in
                    variant.payload.iter().zip(items.iter()).enumerate()
                {
                    let payload_ty = substitute(payload_ty, subst);
                    values.push(canon(
                        ir,
                        &payload_ty,
                        item,
                        &format!("{variant_path}[{index}]"),
                    )?);
                }
                Ok(Json::Obj(vec![(variant_name.clone(), Json::Arr(values))]))
            }
        }
        other => Err(invalid(
            path,
            format!(
                "expected enum variant string or object, got {}",
                json_kind(other)
            ),
        )),
    }
}

fn sort_and_dedup(
    ir: &IrProgram,
    ty: &Ty,
    items: Vec<Json>,
    path: &str,
) -> Result<Vec<Json>, CodecError> {
    let mut out: Vec<Json> = Vec::new();
    for item in items {
        let mut insert_at = out.len();
        let mut duplicate = false;
        for (index, existing) in out.iter().enumerate() {
            let ord = typed_cmp(ir, ty, &item, existing).map_err(|error| match error {
                CodecError::Invalid { message, .. } => invalid(path, message),
                other => other,
            })?;
            match ord {
                Ordering::Less => {
                    insert_at = index;
                    break;
                }
                Ordering::Equal => {
                    duplicate = true;
                    break;
                }
                Ordering::Greater => {}
            }
        }
        if !duplicate {
            out.insert(insert_at, item);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Typed ordering over canonical JSON (for Map key order / Set order).
// ---------------------------------------------------------------------------

fn cmp_int_values(a: &str, b: &str) -> Ordering {
    let parse = |text: &str| IntLit::parse_decimal(text).unwrap_or(IntLit { neg: false, mag: 0 });
    let left = parse(a);
    let right = parse(b);
    match (left.neg && left.mag != 0, right.neg && right.mag != 0) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => left.mag.cmp(&right.mag),
        (true, true) => right.mag.cmp(&left.mag),
    }
}

fn decimal_parts_for_cmp(text: &str) -> (bool, String, String) {
    let parsed = parse_decimal_parts(text, "$").unwrap_or(ParsedDecimal {
        neg: false,
        digits: String::new(),
        frac_len: 0,
        exp: 0,
    });
    let mut digits = parsed.digits;
    let mut scale = parsed.frac_len - parsed.exp;
    let mut frac = String::new();
    let mut int_part = String::new();
    if digits.is_empty() {
        return (false, "0".to_string(), String::new());
    }
    if scale < 0 {
        digits.push_str(&"0".repeat((-scale) as usize));
        scale = 0;
    }
    let scale = scale as usize;
    if scale == 0 {
        int_part.push_str(&digits);
    } else if digits.len() <= scale {
        int_part.push('0');
        frac = format!("{}{}", "0".repeat(scale - digits.len()), digits);
    } else {
        let split = digits.len() - scale;
        int_part.push_str(&digits[..split]);
        frac.push_str(&digits[split..]);
    }
    let int_part = int_part.trim_start_matches('0').to_string();
    let int_part = if int_part.is_empty() {
        "0".to_string()
    } else {
        int_part
    };
    (parsed.neg, int_part, frac)
}

fn cmp_decimal_texts(a: &str, b: &str) -> Ordering {
    let (neg_a, int_a, frac_a) = decimal_parts_for_cmp(a);
    let (neg_b, int_b, frac_b) = decimal_parts_for_cmp(b);
    if neg_a != neg_b {
        return if neg_a {
            Ordering::Less
        } else {
            Ordering::Greater
        };
    }
    let max_frac = frac_a.len().max(frac_b.len());
    let frac_a_padded = format!("{}{}", frac_a, "0".repeat(max_frac - frac_a.len()));
    let frac_b_padded = format!("{}{}", frac_b, "0".repeat(max_frac - frac_b.len()));
    let magnitude_cmp = int_a
        .len()
        .cmp(&int_b.len())
        .then_with(|| int_a.cmp(&int_b))
        .then_with(|| frac_a_padded.cmp(&frac_b_padded));
    if neg_a {
        magnitude_cmp.reverse()
    } else {
        magnitude_cmp
    }
}

fn cmp_str_json(a: &Json, b: &Json) -> Ordering {
    match (a, b) {
        (Json::Str(x), Json::Str(y)) => x.cmp(y),
        _ => Ordering::Equal,
    }
}

fn cmp_arrays(ir: &IrProgram, elem_ty: &Ty, a: &Json, b: &Json) -> Result<Ordering, CodecError> {
    let left = require_arr(a, "$")?;
    let right = require_arr(b, "$")?;
    for (x, y) in left.iter().zip(right.iter()) {
        let cmp = typed_cmp(ir, elem_ty, x, y)?;
        if cmp != Ordering::Equal {
            return Ok(cmp);
        }
    }
    Ok(left.len().cmp(&right.len()))
}

fn array_elem_ty(inner: &Ty, dims: &[u64]) -> Ty {
    if dims.len() <= 1 {
        inner.clone()
    } else {
        Ty::Array(Box::new(inner.clone()), dims[1..].to_vec())
    }
}

fn option_some_value<'a>(inner: &Ty, json: &'a Json) -> &'a Json {
    if encodes_null(inner) {
        if let Json::Obj(fields) = json {
            if fields.len() == 1 && fields[0].0 == "some" {
                return &fields[0].1;
            }
        }
    }
    json
}

fn typed_cmp(ir: &IrProgram, ty: &Ty, a: &Json, b: &Json) -> Result<Ordering, CodecError> {
    if a == b {
        return Ok(Ordering::Equal);
    }
    match ty {
        Ty::Unit => Ok(Ordering::Equal),
        Ty::Bool => match (a, b) {
            (Json::Bool(x), Json::Bool(y)) => Ok(x.cmp(y)),
            _ => Err(invalid("$", "internal canonical boolean mismatch")),
        },
        Ty::Int | Ty::Fixed(_) => Ok(cmp_int_values(
            require_str(a, "$", "canonical integer string")?,
            require_str(b, "$", "canonical integer string")?,
        )),
        Ty::DecimalFixed { .. } | Ty::Decimal => Ok(cmp_decimal_texts(
            require_str(a, "$", "canonical decimal string")?,
            require_str(b, "$", "canonical decimal string")?,
        )),
        Ty::JsonNumber => {
            let text_of = |json: &Json| match json {
                Json::RawNum(raw) => raw.clone(),
                Json::Num(n) => n.to_string(),
                Json::Str(s) => s.clone(),
                _ => String::new(),
            };
            Ok(text_of(a).cmp(&text_of(b)))
        }
        Ty::Str | Ty::Text(_) => Ok(cmp_str_json(a, b)),
        Ty::Bytes => {
            let left = require_arr(a, "$")?;
            let right = require_arr(b, "$")?;
            for (x, y) in left.iter().zip(right.iter()) {
                let xv = match x {
                    Json::Num(n) => *n as u8,
                    _ => 0,
                };
                let yv = match y {
                    Json::Num(n) => *n as u8,
                    _ => 0,
                };
                let cmp = xv.cmp(&yv);
                if cmp != Ordering::Equal {
                    return Ok(cmp);
                }
            }
            Ok(left.len().cmp(&right.len()))
        }
        Ty::List(inner) | Ty::Set(inner) => cmp_arrays(ir, inner, a, b),
        Ty::Array(inner, dims) => cmp_arrays(ir, &array_elem_ty(inner, dims), a, b),
        Ty::Map(key_ty, value_ty) => {
            let left = require_arr(a, "$")?;
            let right = require_arr(b, "$")?;
            for (x, y) in left.iter().zip(right.iter()) {
                let xp = require_arr(x, "$")?;
                let yp = require_arr(y, "$")?;
                if xp.len() != 2 || yp.len() != 2 {
                    return Err(invalid("$", "internal canonical map mismatch"));
                }
                let key_cmp = typed_cmp(ir, key_ty, &xp[0], &yp[0])?;
                if key_cmp != Ordering::Equal {
                    return Ok(key_cmp);
                }
                let value_cmp = typed_cmp(ir, value_ty, &xp[1], &yp[1])?;
                if value_cmp != Ordering::Equal {
                    return Ok(value_cmp);
                }
            }
            Ok(left.len().cmp(&right.len()))
        }
        Ty::Dict(value_ty) => {
            let left = require_obj(a, "$")?;
            let right = require_obj(b, "$")?;
            let mut left_sorted: Vec<&(String, Json)> = left.iter().collect();
            let mut right_sorted: Vec<&(String, Json)> = right.iter().collect();
            left_sorted.sort_by(|x, y| x.0.cmp(&y.0));
            right_sorted.sort_by(|x, y| x.0.cmp(&y.0));
            for (x, y) in left_sorted.iter().zip(right_sorted.iter()) {
                let key_cmp = x.0.cmp(&y.0);
                if key_cmp != Ordering::Equal {
                    return Ok(key_cmp);
                }
                let value_cmp = typed_cmp(ir, value_ty, &x.1, &y.1)?;
                if value_cmp != Ordering::Equal {
                    return Ok(value_cmp);
                }
            }
            Ok(left.len().cmp(&right.len()))
        }
        Ty::Option(inner) => {
            let left_none = matches!(a, Json::Null);
            let right_none = matches!(b, Json::Null);
            if left_none != right_none {
                return Ok(if left_none {
                    Ordering::Less
                } else {
                    Ordering::Greater
                });
            }
            if left_none {
                return Ok(Ordering::Equal);
            }
            typed_cmp(
                ir,
                inner,
                option_some_value(inner, a),
                option_some_value(inner, b),
            )
        }
        Ty::Result(ok_ty, err_ty) => {
            let af = require_obj(a, "$")?;
            let bf = require_obj(b, "$")?;
            let (ak, av) = (&af[0].0, &af[0].1);
            let (bk, bv) = (&bf[0].0, &bf[0].1);
            let rank = |key: &str| if key == "ok" { 0 } else { 1 };
            let key_cmp = rank(ak).cmp(&rank(bk));
            if key_cmp != Ordering::Equal {
                return Ok(key_cmp);
            }
            if ak == "ok" {
                typed_cmp(ir, ok_ty, av, bv)
            } else {
                typed_cmp(ir, err_ty, av, bv)
            }
        }
        Ty::Named(name, args) => {
            if is_prelude_pair(ir, name) {
                let left = require_arr(a, "$")?;
                let right = require_arr(b, "$")?;
                let first = typed_cmp(ir, &args[0], &left[0], &right[0])?;
                if first != Ordering::Equal {
                    return Ok(first);
                }
                return typed_cmp(ir, &args[1], &left[1], &right[1]);
            }
            if let Ok((decl, subst)) = lookup_struct(ir, name, args) {
                let left = require_obj(a, "$")?;
                let right = require_obj(b, "$")?;
                for field in &decl.fields {
                    let lv = left
                        .iter()
                        .find(|(key, _)| key == &field.name)
                        .map(|(_, value)| value)
                        .ok_or_else(|| invalid("$", "internal canonical struct mismatch"))?;
                    let rv = right
                        .iter()
                        .find(|(key, _)| key == &field.name)
                        .map(|(_, value)| value)
                        .ok_or_else(|| invalid("$", "internal canonical struct mismatch"))?;
                    let field_ty = substitute(&field.ty, &subst);
                    let cmp = typed_cmp(ir, &field_ty, lv, rv)?;
                    if cmp != Ordering::Equal {
                        return Ok(cmp);
                    }
                }
                return Ok(Ordering::Equal);
            }
            if let Ok((decl, subst)) = lookup_enum(ir, name, args) {
                let (av, araw) = enum_variant_raw(a)?;
                let (bv, braw) = enum_variant_raw(b)?;
                let ai = decl
                    .variants
                    .iter()
                    .position(|variant| variant.name == av)
                    .unwrap_or(usize::MAX);
                let bi = decl
                    .variants
                    .iter()
                    .position(|variant| variant.name == bv)
                    .unwrap_or(usize::MAX);
                let variant_cmp = ai.cmp(&bi);
                if variant_cmp != Ordering::Equal {
                    return Ok(variant_cmp);
                }
                let Some(variant) = decl.variants.get(ai) else {
                    return Ok(Ordering::Equal);
                };
                let ap = enum_payloads_for_count(araw.as_ref(), variant.payload.len())?;
                let bp = enum_payloads_for_count(braw.as_ref(), variant.payload.len())?;
                for (index, payload_ty) in variant.payload.iter().enumerate() {
                    let lt = substitute(payload_ty, &subst);
                    let lv = &ap[index];
                    let rv = &bp[index];
                    let cmp = typed_cmp(ir, &lt, lv, rv)?;
                    if cmp != Ordering::Equal {
                        return Ok(cmp);
                    }
                }
                return Ok(Ordering::Equal);
            }
            Err(unsupported(format!(
                "cannot resolve named type `{name}` while ordering values"
            )))
        }
        Ty::Fn(..) | Ty::FnPtr(..) => Err(unsupported("function values are not ordered")),
        Ty::Handle(name) => Err(unsupported(format!(
            "handle type `handle({})` is not ordered",
            name.name
        ))),
        Ty::Generic(name) => Err(unsupported(format!(
            "unresolved generic type parameter `{name}`"
        ))),
        Ty::Var(_) | Ty::Error => Err(unsupported("unrepresentable type in ordering")),
    }
}

fn enum_variant_raw(json: &Json) -> Result<(String, Option<Json>), CodecError> {
    match json {
        Json::Str(name) => Ok((name.clone(), None)),
        Json::Obj(fields) if fields.len() == 1 => {
            let (name, payload) = &fields[0];
            Ok((name.clone(), Some(payload.clone())))
        }
        _ => Err(invalid("$", "internal canonical enum mismatch")),
    }
}

fn enum_payloads_for_count(raw: Option<&Json>, expected: usize) -> Result<Vec<Json>, CodecError> {
    match expected {
        0 => Ok(Vec::new()),
        1 => Ok(vec![raw.cloned().ok_or_else(|| {
            invalid("$", "internal canonical enum mismatch")
        })?]),
        _ => match raw {
            Some(Json::Arr(items)) if items.len() == expected => Ok(items.clone()),
            _ => Err(invalid("$", "internal canonical enum mismatch")),
        },
    }
}

// ---------------------------------------------------------------------------
// Decode JSON -> Val (interpreter execution).
// ---------------------------------------------------------------------------

pub fn decode_json(ty: &Ty, json: &Json, ir: &IrProgram) -> Result<Val, CodecError> {
    decode_json_at(ty, json, ir, "$")
}

pub fn decode_json_at(ty: &Ty, json: &Json, ir: &IrProgram, path: &str) -> Result<Val, CodecError> {
    ensure_val_representable(ty, ir)?;
    let canonical = canon(ir, ty, json, path)?;
    canon_to_val(ir, ty, &canonical, path)
}

fn canon_to_val(ir: &IrProgram, ty: &Ty, json: &Json, path: &str) -> Result<Val, CodecError> {
    match ty {
        Ty::Unit => Ok(unit()),
        Ty::Bool => Ok(bool_(require_bool(json, path)?)),
        Ty::Int => {
            let text = require_str(json, path, "canonical integer string")?;
            let n = text
                .parse::<i64>()
                .map_err(|_| invalid(path, format!("invalid canonical Int `{text}`")))?;
            Ok(int128(n as i128))
        }
        Ty::Fixed(kind) => {
            let text = require_str(json, path, "canonical integer string")?;
            let lit = IntLit::parse_decimal(text)
                .ok_or_else(|| invalid(path, format!("invalid canonical integer `{text}`")))?;
            let target = int_type_of(*kind);
            let value = lit.to_typed_value(target).ok_or_else(|| {
                invalid(path, format!("integer out of range for `{}`", kind.name()))
            })?;
            Ok(fixed(target, value))
        }
        Ty::Str => Ok(str_(require_str(json, path, "string")?)),
        Ty::DecimalFixed { scale, width } => {
            let text = require_str(json, path, "canonical decimal string")?;
            let coef = crate::host::dec_parse_fixed(text, *scale, *width)
                .ok_or_else(|| invalid(path, format!("invalid canonical decimal `{text}`")))?;
            Ok(Val::Decimal {
                coef,
                scale: *scale,
                width: *width,
            })
        }
        Ty::Decimal => {
            let text = require_str(json, path, "canonical decimal string")?;
            let (coef, scale) = crate::host::dec_parse_dynamic(text)
                .ok_or_else(|| invalid(path, format!("invalid canonical decimal `{text}`")))?;
            Ok(Val::Decimal {
                coef,
                scale,
                width: DecimalWidth::I128,
            })
        }
        Ty::JsonNumber => {
            let raw = match json {
                Json::RawNum(text) | Json::Str(text) => text.clone(),
                Json::Num(n) => n.to_string(),
                _ => return Err(invalid(path, "internal canonical json number mismatch")),
            };
            Ok(Val::JsonNumber(raw))
        }
        Ty::Bytes => {
            let items = require_arr(json, path)?;
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                let byte = match item {
                    Json::Num(n) if (0..=255).contains(n) => *n as u8,
                    _ => {
                        return Err(invalid(
                            &format!("{path}[{index}]"),
                            "internal byte mismatch",
                        ))
                    }
                };
                out.push(byte);
            }
            Ok(Val::Bytes(out))
        }
        Ty::Text(kind) => {
            let text = require_str(json, path, "string")?;
            if *kind == TextType::Ascii && text.chars().any(|ch| ch as u32 > 0x7F) {
                return Err(invalid(path, "string is not valid ASCII"));
            }
            Ok(str_(text))
        }
        Ty::List(inner) => {
            let items = require_arr(json, path)?;
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                out.push(canon_to_val(ir, inner, item, &format!("{path}[{index}]"))?);
            }
            Ok(Val::List(out))
        }
        Ty::Array(inner, dims) => array_val(ir, inner, dims, json, path),
        Ty::Set(inner) => {
            let items = require_arr(json, path)?;
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                out.push(canon_to_val(ir, inner, item, &format!("{path}[{index}]"))?);
            }
            Ok(Val::Set(out))
        }
        Ty::Map(key_ty, value_ty) => {
            let items = require_arr(json, path)?;
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                let item_path = format!("{path}[{index}]");
                let pair = require_arr(item, &item_path)?;
                if pair.len() != 2 {
                    return Err(invalid(&item_path, "internal canonical map mismatch"));
                }
                let key = canon_to_val(ir, key_ty, &pair[0], &format!("{item_path}[0]"))?;
                let value = canon_to_val(ir, value_ty, &pair[1], &format!("{item_path}[1]"))?;
                out.push((key, value));
            }
            Ok(Val::Map(out))
        }
        Ty::Dict(value_ty) => {
            let fields = require_obj(json, path)?;
            let mut out = Vec::with_capacity(fields.len());
            for (key, value) in fields {
                let value_path = format!("{path}.{key}");
                out.push((str_(key), canon_to_val(ir, value_ty, value, &value_path)?));
            }
            Ok(Val::Dict(out))
        }
        Ty::Option(inner) => {
            if matches!(json, Json::Null) {
                return Ok(none());
            }
            if encodes_null(inner) {
                let fields = require_obj(json, path)?;
                if fields.len() != 1 || fields[0].0 != "some" {
                    return Err(invalid(path, "internal canonical Option wrapper mismatch"));
                }
                Ok(some(canon_to_val(
                    ir,
                    inner,
                    &fields[0].1,
                    &format!("{path}.some"),
                )?))
            } else {
                Ok(some(canon_to_val(ir, inner, json, path)?))
            }
        }
        Ty::Result(ok_ty, err_ty) => {
            let fields = require_obj(json, path)?;
            if fields.len() != 1 {
                return Err(invalid(path, "internal canonical Result mismatch"));
            }
            match fields[0].0.as_str() {
                "ok" => Ok(ok(canon_to_val(
                    ir,
                    ok_ty,
                    &fields[0].1,
                    &format!("{path}.ok"),
                )?)),
                "err" => Ok(err(canon_to_val(
                    ir,
                    err_ty,
                    &fields[0].1,
                    &format!("{path}.err"),
                )?)),
                _ => Err(invalid(path, "internal canonical Result mismatch")),
            }
        }
        Ty::Named(name, args) => {
            if is_prelude_pair(ir, name) {
                let items = require_arr(json, path)?;
                let first = canon_to_val(ir, &args[0], &items[0], &format!("{path}[0]"))?;
                let second = canon_to_val(ir, &args[1], &items[1], &format!("{path}[1]"))?;
                let mut fields = BTreeMap::new();
                fields.insert("first".to_string(), first);
                fields.insert("second".to_string(), second);
                Ok(Val::Struct {
                    ty: "Pair".to_string(),
                    fields,
                })
            } else if let Ok((decl, subst)) = lookup_struct(ir, name, args) {
                let fields_json = require_obj(json, path)?;
                let mut fields = BTreeMap::new();
                for field in &decl.fields {
                    let field_path = format!("{path}.{}", field.name);
                    let value = fields_json
                        .iter()
                        .find(|(key, _)| key == &field.name)
                        .map(|(_, value)| value)
                        .ok_or_else(|| {
                            invalid(&field_path, "internal canonical struct mismatch")
                        })?;
                    let field_ty = substitute(&field.ty, &subst);
                    fields.insert(
                        field.name.clone(),
                        canon_to_val(ir, &field_ty, value, &field_path)?,
                    );
                }
                Ok(Val::Struct {
                    ty: named_tag(ir, name.module, &decl.name),
                    fields,
                })
            } else if let Ok((decl, subst)) = lookup_enum(ir, name, args) {
                let (variant_name, raw_payload) = enum_variant_raw(json)
                    .map_err(|_| invalid(path, "internal canonical enum mismatch"))?;
                let variant = decl
                    .variants
                    .iter()
                    .find(|variant| variant.name == variant_name)
                    .ok_or_else(|| invalid(path, "internal canonical enum mismatch"))?;
                let payload_values =
                    enum_payloads_for_count(raw_payload.as_ref(), variant.payload.len())
                        .map_err(|_| invalid(path, "internal canonical enum mismatch"))?;
                let variant_path = format!("{path}.{variant_name}");
                let mut payload = Vec::with_capacity(variant.payload.len());
                for (index, payload_ty) in variant.payload.iter().enumerate() {
                    let value = &payload_values[index];
                    let payload_ty = substitute(payload_ty, &subst);
                    payload.push(canon_to_val(
                        ir,
                        &payload_ty,
                        value,
                        &format!("{variant_path}[{index}]"),
                    )?);
                }
                Ok(Val::Variant {
                    ty: named_tag(ir, name.module, &decl.name),
                    variant: variant_name,
                    payload,
                })
            } else {
                Err(unsupported(format!(
                    "cannot resolve named type `{name}` in program IR"
                )))
            }
        }
        Ty::Fn(..) | Ty::FnPtr(..) | Ty::Handle(_) | Ty::Generic(_) | Ty::Var(_) | Ty::Error => {
            Err(unsupported(format!(
                "interpreter cannot represent `{ty}` values"
            )))
        }
    }
}

fn array_val(
    ir: &IrProgram,
    inner: &Ty,
    dims: &[u64],
    json: &Json,
    path: &str,
) -> Result<Val, CodecError> {
    if dims.is_empty() {
        return canon_to_val(ir, inner, json, path);
    }
    let items = require_arr(json, path)?;
    let mut out = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let item_path = format!("{path}[{index}]");
        let value = if dims.len() == 1 {
            canon_to_val(ir, inner, item, &item_path)?
        } else {
            array_val(ir, inner, &dims[1..], item, &item_path)?
        };
        out.push(value);
    }
    Ok(Val::List(out))
}

// ---------------------------------------------------------------------------
// Encode Val -> JSON (`--json` output).
// ---------------------------------------------------------------------------

pub fn encode_val(ty: &Ty, val: &Val, ir: &IrProgram) -> Result<Json, CodecError> {
    let raw = val_to_raw_json(ir, ty, val, "$")?;
    canon(ir, ty, &raw, "$")
}

fn val_to_raw_json(ir: &IrProgram, ty: &Ty, val: &Val, path: &str) -> Result<Json, CodecError> {
    match ty {
        Ty::Unit => match val {
            Val::Unit => Ok(Json::Null),
            other => Err(invalid(
                path,
                format!("expected Unit value, got {}", val_kind(other)),
            )),
        },
        Ty::Bool => match val {
            Val::Bool(b) => Ok(Json::Bool(*b)),
            other => Err(invalid(
                path,
                format!("expected Bool value, got {}", val_kind(other)),
            )),
        },
        Ty::Int => match val {
            Val::Int(n) => {
                let n =
                    i64::try_from(*n).map_err(|_| invalid(path, "Int value out of i64 range"))?;
                Ok(Json::Str(n.to_string()))
            }
            Val::Fixed { value, .. } => {
                let n = value
                    .as_i128()
                    .and_then(|n| i64::try_from(n).ok())
                    .ok_or_else(|| invalid(path, "Int value out of i64 range"))?;
                Ok(Json::Str(n.to_string()))
            }
            other => Err(invalid(
                path,
                format!("expected Int value, got {}", val_kind(other)),
            )),
        },
        Ty::Fixed(kind) => {
            let target = int_type_of(*kind);
            let value = val_fixed_value(val, target, path)?;
            Ok(Json::Str(value.to_string_radix10()))
        }
        Ty::Decimal | Ty::DecimalFixed { .. } => match val {
            Val::Decimal { coef, scale, .. } => {
                Ok(Json::Str(crate::host::dec_format(*coef, *scale)))
            }
            other => Err(invalid(
                path,
                format!("expected Decimal value, got {}", val_kind(other)),
            )),
        },
        Ty::JsonNumber => match val {
            Val::JsonNumber(raw) => Ok(Json::RawNum(raw.clone())),
            other => Err(invalid(
                path,
                format!("expected JsonNumber value, got {}", val_kind(other)),
            )),
        },
        Ty::Bytes => match val {
            Val::Bytes(items) => Ok(Json::Arr(
                items.iter().map(|b| Json::Num(*b as i64)).collect(),
            )),
            other => Err(invalid(
                path,
                format!("expected Bytes value, got {}", val_kind(other)),
            )),
        },
        Ty::Str => match val {
            Val::Str(s) => Ok(Json::Str(s.clone())),
            other => Err(invalid(
                path,
                format!("expected string value, got {}", val_kind(other)),
            )),
        },
        Ty::Text(kind) => match val {
            Val::Str(s) => {
                if *kind == TextType::Ascii && s.chars().any(|ch| ch as u32 > 0x7F) {
                    return Err(invalid(path, "string is not valid ASCII"));
                }
                Ok(Json::Str(s.clone()))
            }
            other => Err(invalid(
                path,
                format!("expected text value, got {}", val_kind(other)),
            )),
        },
        Ty::List(inner) => match val {
            Val::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for (index, item) in items.iter().enumerate() {
                    out.push(val_to_raw_json(
                        ir,
                        inner,
                        item,
                        &format!("{path}[{index}]"),
                    )?);
                }
                Ok(Json::Arr(out))
            }
            other => Err(invalid(
                path,
                format!("expected list value, got {}", val_kind(other)),
            )),
        },
        Ty::Array(inner, dims) => array_raw_json(ir, inner, dims, val, path),
        Ty::Set(inner) => match val {
            Val::Set(items) => {
                let mut out = Vec::with_capacity(items.len());
                for (index, item) in items.iter().enumerate() {
                    out.push(val_to_raw_json(
                        ir,
                        inner,
                        item,
                        &format!("{path}[{index}]"),
                    )?);
                }
                Ok(Json::Arr(out))
            }
            other => Err(invalid(
                path,
                format!("expected set value, got {}", val_kind(other)),
            )),
        },
        Ty::Map(key_ty, value_ty) => match val {
            Val::Map(entries) => {
                let mut out = Vec::with_capacity(entries.len());
                for (index, (key, value)) in entries.iter().enumerate() {
                    out.push(Json::Arr(vec![
                        val_to_raw_json(ir, key_ty, key, &format!("{path}[{index}][0]"))?,
                        val_to_raw_json(ir, value_ty, value, &format!("{path}[{index}][1]"))?,
                    ]));
                }
                Ok(Json::Arr(out))
            }
            other => Err(invalid(
                path,
                format!("expected map value, got {}", val_kind(other)),
            )),
        },
        Ty::Dict(value_ty) => match val {
            Val::Dict(entries) => {
                let mut out = Vec::with_capacity(entries.len());
                for (key, value) in entries {
                    let Val::Str(key_str) = key else {
                        return Err(invalid(
                            path,
                            format!("Dict key must be a string, got {}", val_kind(key)),
                        ));
                    };
                    let value_path = format!("{path}.{key_str}");
                    out.push((
                        key_str.clone(),
                        val_to_raw_json(ir, value_ty, value, &value_path)?,
                    ));
                }
                Ok(Json::Obj(out))
            }
            other => Err(invalid(
                path,
                format!("expected dict value, got {}", val_kind(other)),
            )),
        },
        Ty::Option(inner) => match val {
            Val::Variant {
                ty,
                variant,
                payload,
            } if ty == "Option" => match variant.as_str() {
                "None" => Ok(Json::Null),
                "Some" if payload.len() == 1 => {
                    let inner_json = val_to_raw_json(ir, inner, &payload[0], path)?;
                    if encodes_null(inner) {
                        Ok(Json::Obj(vec![("some".to_string(), inner_json)]))
                    } else {
                        Ok(inner_json)
                    }
                }
                _ => Err(invalid(path, "malformed Option value")),
            },
            other => Err(invalid(
                path,
                format!("expected Option value, got {}", val_kind(other)),
            )),
        },
        Ty::Result(ok_ty, err_ty) => match val {
            Val::Variant {
                ty,
                variant,
                payload,
            } if ty == "Result" && payload.len() == 1 => match variant.as_str() {
                "Ok" => Ok(Json::Obj(vec![(
                    "ok".to_string(),
                    val_to_raw_json(ir, ok_ty, &payload[0], &format!("{path}.ok"))?,
                )])),
                "Err" => Ok(Json::Obj(vec![(
                    "err".to_string(),
                    val_to_raw_json(ir, err_ty, &payload[0], &format!("{path}.err"))?,
                )])),
                _ => Err(invalid(path, "malformed Result value")),
            },
            other => Err(invalid(
                path,
                format!("expected Result value, got {}", val_kind(other)),
            )),
        },
        Ty::Named(name, args) => {
            if is_prelude_pair(ir, name) {
                let Val::Struct { fields, .. } = val else {
                    return Err(invalid(
                        path,
                        format!("expected Pair value, got {}", val_kind(val)),
                    ));
                };
                let first = fields
                    .get("first")
                    .ok_or_else(|| invalid(path, "Pair value missing field `first`"))?;
                let second = fields
                    .get("second")
                    .ok_or_else(|| invalid(path, "Pair value missing field `second`"))?;
                Ok(Json::Arr(vec![
                    val_to_raw_json(ir, &args[0], first, &format!("{path}[0]"))?,
                    val_to_raw_json(ir, &args[1], second, &format!("{path}[1]"))?,
                ]))
            } else if let Ok((decl, subst)) = lookup_struct(ir, name, args) {
                let Val::Struct { fields, .. } = val else {
                    return Err(invalid(
                        path,
                        format!(
                            "expected struct `{}` value, got {}",
                            decl.name,
                            val_kind(val)
                        ),
                    ));
                };
                let mut out = Vec::with_capacity(decl.fields.len());
                for field in &decl.fields {
                    let field_path = format!("{path}.{}", field.name);
                    let Some(field_val) = fields.get(&field.name) else {
                        return Err(invalid(
                            &field_path,
                            format!("value missing field `{}`", field.name),
                        ));
                    };
                    let field_ty = substitute(&field.ty, &subst);
                    out.push((
                        field.name.clone(),
                        val_to_raw_json(ir, &field_ty, field_val, &field_path)?,
                    ));
                }
                for key in fields.keys() {
                    if !decl.fields.iter().any(|field| field.name == *key) {
                        return Err(invalid(
                            &format!("{path}.{key}"),
                            format!("unknown field `{key}` for struct `{}`", decl.name),
                        ));
                    }
                }
                Ok(Json::Obj(out))
            } else if let Ok((decl, subst)) = lookup_enum(ir, name, args) {
                let Val::Variant {
                    variant, payload, ..
                } = val
                else {
                    return Err(invalid(
                        path,
                        format!("expected enum `{}` value, got {}", decl.name, val_kind(val)),
                    ));
                };
                let variant_decl = decl
                    .variants
                    .iter()
                    .find(|candidate| candidate.name == *variant)
                    .ok_or_else(|| {
                        invalid(
                            path,
                            format!("unknown variant `{variant}` for enum `{}`", decl.name),
                        )
                    })?;
                if payload.len() != variant_decl.payload.len() {
                    return Err(invalid(
                        path,
                        format!(
                            "variant `{variant}` expects {} payload value(s), got {}",
                            variant_decl.payload.len(),
                            payload.len()
                        ),
                    ));
                }
                let variant_path = format!("{path}.{variant}");
                match variant_decl.payload.len() {
                    0 => Ok(Json::Str(variant.clone())),
                    1 => {
                        let payload_ty = substitute(&variant_decl.payload[0], &subst);
                        let value = val_to_raw_json(ir, &payload_ty, &payload[0], &variant_path)?;
                        Ok(Json::Obj(vec![(variant.clone(), value)]))
                    }
                    count => {
                        let mut values = Vec::with_capacity(count);
                        for (index, payload_ty) in variant_decl.payload.iter().enumerate() {
                            let payload_ty = substitute(payload_ty, &subst);
                            values.push(val_to_raw_json(
                                ir,
                                &payload_ty,
                                &payload[index],
                                &format!("{variant_path}[{index}]"),
                            )?);
                        }
                        Ok(Json::Obj(vec![(variant.clone(), Json::Arr(values))]))
                    }
                }
            } else {
                Err(unsupported(format!(
                    "cannot resolve named type `{name}` in program IR"
                )))
            }
        }
        Ty::Fn(..) | Ty::FnPtr(..) => Err(unsupported(format!(
            "function value type `{ty}` is not representable in JSON"
        ))),
        Ty::Handle(name) => Err(unsupported(format!(
            "handle type `handle({})` is not representable in JSON",
            name.name
        ))),
        Ty::Generic(name) => Err(unsupported(format!(
            "unresolved generic type parameter `{name}` is not representable in JSON"
        ))),
        Ty::Var(_) | Ty::Error => Err(unsupported(format!(
            "type `{ty}` is not representable in JSON"
        ))),
    }
}

fn array_raw_json(
    ir: &IrProgram,
    inner: &Ty,
    dims: &[u64],
    val: &Val,
    path: &str,
) -> Result<Json, CodecError> {
    if dims.is_empty() {
        return val_to_raw_json(ir, inner, val, path);
    }
    let Val::List(items) = val else {
        return Err(invalid(
            path,
            format!("expected array value, got {}", val_kind(val)),
        ));
    };
    let mut out = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let item_path = format!("{path}[{index}]");
        let value = if dims.len() == 1 {
            val_to_raw_json(ir, inner, item, &item_path)?
        } else {
            array_raw_json(ir, inner, &dims[1..], item, &item_path)?
        };
        out.push(value);
    }
    Ok(Json::Arr(out))
}

fn val_fixed_value(val: &Val, target: IntType, path: &str) -> Result<IntValue, CodecError> {
    match val {
        Val::Int(n) => {
            if target.is_signed() {
                if target.contains_i128(*n) {
                    Ok(IntValue::Signed(*n))
                } else {
                    Err(invalid(
                        path,
                        format!("value {n} out of range for `{}`", target.name()),
                    ))
                }
            } else if *n >= 0 && target.contains_u128(*n as u128) {
                Ok(IntValue::Unsigned(*n as u128))
            } else {
                Err(invalid(
                    path,
                    format!("value {n} out of range for `{}`", target.name()),
                ))
            }
        }
        Val::Fixed { value, .. } => {
            if target.is_signed() {
                let n = value
                    .as_i128()
                    .filter(|n| target.contains_i128(*n))
                    .ok_or_else(|| {
                        invalid(path, format!("value out of range for `{}`", target.name()))
                    })?;
                Ok(IntValue::Signed(n))
            } else {
                let u = value
                    .as_u128()
                    .filter(|u| target.contains_u128(*u))
                    .ok_or_else(|| {
                        invalid(path, format!("value out of range for `{}`", target.name()))
                    })?;
                Ok(IntValue::Unsigned(u))
            }
        }
        other => Err(invalid(
            path,
            format!("expected integer value, got {}", val_kind(other)),
        )),
    }
}

fn val_kind(val: &Val) -> &'static str {
    match val {
        Val::Int(_) | Val::Fixed { .. } => "int",
        Val::Bool(_) => "bool",
        Val::Str(_) => "string",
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
        Val::Fn(_) | Val::IrFn(_) => "function",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse_json;
    use lt_hir::{check_entries, MapLoader};
    use std::path::PathBuf;

    const SOURCE: &str = r#"app :: package {
  list { List } :: use "std"

  Box<T> :: struct {
    value: T
  }
  Pairish<A, B> :: struct {
    left: A
    right: B
  }
  Choice :: enum {
    Empty
    One(I64)
    Two(I64, Bool)
  }
  GenericChoice<T> :: enum {
    SomeV(T)
    NoneV
  }
  Holder :: struct {
    xs: List<Option<Option<I64>>>
  }

  expose { Box, Choice, GenericChoice, Holder, Pairish }
}
"#;

    struct Fixture {
        checked: lt_hir::CheckOutput,
        ir: IrProgram,
    }

    fn fixture() -> Fixture {
        let mut loader = MapLoader::default();
        loader.add("app.lt", SOURCE);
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
        Fixture { checked, ir }
    }

    impl Fixture {
        fn module_id(&self, name: &str) -> usize {
            self.checked
                .program
                .modules
                .iter()
                .find(|module| module.name == name)
                .map(|module| module.id)
                .unwrap_or_else(|| panic!("missing module {name}"))
        }

        fn named(&self, package: &str, name: &str) -> Ty {
            Ty::Named(
                TypeName {
                    module: self.module_id(package),
                    name: name.to_string(),
                },
                Vec::new(),
            )
        }

        fn named_args(&self, package: &str, name: &str, args: Vec<Ty>) -> Ty {
            Ty::Named(
                TypeName {
                    module: self.module_id(package),
                    name: name.to_string(),
                },
                args,
            )
        }
    }

    fn canon_str(ir: &IrProgram, ty: &Ty, input: &str) -> Result<String, CodecError> {
        let json = parse_json(input).expect("valid test JSON");
        let out = canonicalize_json(ty, &json, ir)?;
        Ok(out.to_string())
    }

    #[test]
    fn unit_bool_int_and_fixed_width_contract() {
        let f = fixture();
        let ir = &f.ir;
        assert_eq!(canon_str(ir, &Ty::Unit, "null").unwrap(), "null");
        assert!(canon_str(ir, &Ty::Unit, "0").unwrap_err().is_invalid());
        assert_eq!(canon_str(ir, &Ty::Bool, "true").unwrap(), "true");
        assert!(canon_str(ir, &Ty::Bool, "\"true\"")
            .unwrap_err()
            .is_invalid());

        assert_eq!(canon_str(ir, &Ty::Int, "42").unwrap(), "\"42\"");
        assert_eq!(canon_str(ir, &Ty::Int, "\"-42\"").unwrap(), "\"-42\"");
        assert_eq!(
            canon_str(ir, &Ty::Int, "-9223372036854775808").unwrap(),
            "\"-9223372036854775808\""
        );
        assert!(canon_str(ir, &Ty::Int, "1.5").unwrap_err().is_invalid());
        assert!(canon_str(ir, &Ty::Int, "1e3").unwrap_err().is_invalid());

        assert_eq!(
            canon_str(ir, &Ty::Fixed(FixedInt::U8), "255").unwrap(),
            "\"255\""
        );
        assert!(canon_str(ir, &Ty::Fixed(FixedInt::U8), "256")
            .unwrap_err()
            .is_invalid());
        assert!(canon_str(ir, &Ty::Fixed(FixedInt::U8), "-1")
            .unwrap_err()
            .is_invalid());
        assert_eq!(
            canon_str(ir, &Ty::Fixed(FixedInt::I8), "\"-128\"").unwrap(),
            "\"-128\""
        );
        assert!(canon_str(ir, &Ty::Fixed(FixedInt::I8), "128")
            .unwrap_err()
            .is_invalid());
        assert_eq!(
            canon_str(
                ir,
                &Ty::Fixed(FixedInt::U128),
                "340282366920938463463374607431768211455"
            )
            .unwrap(),
            "\"340282366920938463463374607431768211455\""
        );
        assert_eq!(
            canon_str(
                ir,
                &Ty::Fixed(FixedInt::I128),
                "\"-170141183460469231731687303715884105728\""
            )
            .unwrap(),
            "\"-170141183460469231731687303715884105728\""
        );
    }

    #[test]
    fn decimal_and_json_number_canonicalization() {
        let f = fixture();
        let ir = &f.ir;
        let dec2 = Ty::DecimalFixed {
            scale: 2,
            width: DecimalWidth::I128,
        };
        assert_eq!(canon_str(ir, &dec2, "\"12.50\"").unwrap(), "\"12.50\"");
        assert_eq!(canon_str(ir, &dec2, "12.5").unwrap(), "\"12.50\"");
        assert_eq!(canon_str(ir, &dec2, "\"12.500\"").unwrap(), "\"12.50\"");
        assert_eq!(canon_str(ir, &dec2, "\"-0.01\"").unwrap(), "\"-0.01\"");
        assert!(canon_str(ir, &dec2, "\"12.501\"").unwrap_err().is_invalid());
        let dec2_i64 = Ty::DecimalFixed {
            scale: 2,
            width: DecimalWidth::I64,
        };
        assert!(canon_str(ir, &dec2_i64, "\"92233720368547758.08\"")
            .unwrap_err()
            .is_invalid());
        assert!(matches!(
            decode_json(&dec2, &parse_json("\"12.50\"").unwrap(), ir),
            Ok(Val::Decimal {
                coef: 1250,
                scale: 2,
                ..
            })
        ));
        assert!(matches!(
            encode_val(&dec2, &unit(), ir),
            Err(CodecError::Invalid { .. })
        ));

        let scale0 = Ty::DecimalFixed {
            scale: 0,
            width: DecimalWidth::I64,
        };
        assert_eq!(canon_str(ir, &scale0, "12").unwrap(), "\"12\"");
        assert_eq!(
            canon_str(ir, &Ty::Decimal, "\"1.2500\"").unwrap(),
            "\"1.2500\""
        );

        assert_eq!(canon_str(ir, &Ty::JsonNumber, "1.5e2").unwrap(), "1.5e2");
        assert_eq!(
            canon_str(ir, &Ty::JsonNumber, "\"12.50\"").unwrap(),
            "12.50"
        );
        assert!(canon_str(ir, &Ty::JsonNumber, "\"NaN\"")
            .unwrap_err()
            .is_invalid());
        assert!(matches!(
            decode_json(&Ty::JsonNumber, &parse_json("1").unwrap(), ir),
            Ok(Val::JsonNumber(raw)) if raw == "1"
        ));
    }

    #[test]
    fn text_bytes_and_collections_contract() {
        let f = fixture();
        let ir = &f.ir;
        assert_eq!(canon_str(ir, &Ty::Str, "\"héllo\"").unwrap(), "\"héllo\"");
        assert_eq!(
            canon_str(ir, &Ty::Text(TextType::Ascii), "\"abc\"").unwrap(),
            "\"abc\""
        );
        assert!(canon_str(ir, &Ty::Text(TextType::Ascii), "\"é\"")
            .unwrap_err()
            .is_invalid());
        assert_eq!(
            canon_str(ir, &Ty::Text(TextType::Utf8), "\"é\"").unwrap(),
            "\"é\""
        );

        assert_eq!(
            canon_str(ir, &Ty::Bytes, "[0, 255, 7]").unwrap(),
            "[0,255,7]"
        );
        assert!(canon_str(ir, &Ty::Bytes, "[-1]").unwrap_err().is_invalid());
        assert!(canon_str(ir, &Ty::Bytes, "[256]").unwrap_err().is_invalid());
        assert!(canon_str(ir, &Ty::Bytes, "[\"1\"]")
            .unwrap_err()
            .is_invalid());
        assert!(matches!(
            decode_json(&Ty::Bytes, &parse_json("[1]").unwrap(), ir),
            Ok(Val::Bytes(bytes)) if bytes == vec![1]
        ));

        let list = Ty::list(Ty::Fixed(FixedInt::U8));
        assert_eq!(canon_str(ir, &list, "[1, \"2\"]").unwrap(), "[\"1\",\"2\"]");
        assert!(canon_str(ir, &list, "[\"1\", 256]")
            .unwrap_err()
            .is_invalid());

        let arr = Ty::Array(Box::new(Ty::Bool), vec![2]);
        assert_eq!(
            canon_str(ir, &arr, "[true, false]").unwrap(),
            "[true,false]"
        );
        assert!(canon_str(ir, &arr, "[true]").unwrap_err().is_invalid());
        let arr2 = Ty::Array(Box::new(Ty::Bool), vec![2, 2]);
        assert_eq!(
            canon_str(ir, &arr2, "[[true,false],[false,true]]").unwrap(),
            "[[true,false],[false,true]]"
        );
        assert!(canon_str(ir, &arr2, "[[true],[false]]")
            .unwrap_err()
            .is_invalid());

        let set = Ty::set(Ty::Int);
        assert_eq!(
            canon_str(ir, &set, "[\"10\", \"2\", \"2\"]").unwrap(),
            "[\"2\",\"10\"]"
        );

        let map = Ty::map(Ty::Int, Ty::Str);
        assert_eq!(
            canon_str(ir, &map, "[[\"10\", \"ten\"], [\"2\", \"two\"]]").unwrap(),
            "[[\"2\",\"two\"],[\"10\",\"ten\"]]"
        );
        assert!(canon_str(ir, &map, "[[\"1\"]]").unwrap_err().is_invalid());

        let dict = Ty::dict(Ty::Int);
        assert_eq!(
            canon_str(ir, &dict, "{\"b\": 2, \"a\": \"1\"}").unwrap(),
            "{\"b\":\"2\",\"a\":\"1\"}"
        );
        assert!(canon_str(ir, &dict, "{\"a\": 1, \"a\": 2}")
            .unwrap_err()
            .is_invalid());

        let pair = f.named_args("value", "Pair", vec![Ty::Int, Ty::Bool]);
        assert_eq!(
            canon_str(ir, &pair, "[\"1\", true]").unwrap(),
            "[\"1\",true]"
        );
        assert!(canon_str(ir, &pair, "[\"1\"]").unwrap_err().is_invalid());
    }

    #[test]
    fn structs_enums_generics_and_options_contract() {
        let f = fixture();
        let ir = &f.ir;
        let box_int = f.named_args("app", "Box", vec![Ty::Fixed(FixedInt::U8)]);
        assert_eq!(
            canon_str(ir, &box_int, "{\"value\": \"7\"}").unwrap(),
            "{\"value\":\"7\"}"
        );
        assert!(canon_str(ir, &box_int, "{\"value\": 256}")
            .unwrap_err()
            .is_invalid());
        assert!(canon_str(ir, &box_int, "{}").unwrap_err().is_invalid());
        assert!(canon_str(ir, &box_int, "{\"value\": 1, \"extra\": 2}")
            .unwrap_err()
            .is_invalid());

        let pairish = f.named_args("app", "Pairish", vec![Ty::Int, Ty::Bool]);
        assert_eq!(
            canon_str(ir, &pairish, "{\"right\": true, \"left\": 1}").unwrap(),
            "{\"left\":\"1\",\"right\":true}"
        );

        let choice = f.named("app", "Choice");
        assert_eq!(canon_str(ir, &choice, "\"Empty\"").unwrap(), "\"Empty\"");
        assert_eq!(
            canon_str(ir, &choice, "{\"One\": 5}").unwrap(),
            "{\"One\":\"5\"}"
        );
        assert_eq!(
            canon_str(ir, &choice, "{\"Two\": [5, true]}").unwrap(),
            "{\"Two\":[\"5\",true]}"
        );
        assert!(canon_str(ir, &choice, "{\"Empty\": null}")
            .unwrap_err()
            .is_invalid());
        assert!(canon_str(ir, &choice, "{\"One\": [1]}")
            .unwrap_err()
            .is_invalid());
        assert!(canon_str(ir, &choice, "\"Bogus\"")
            .unwrap_err()
            .is_invalid());

        let generic_choice = f.named_args("app", "GenericChoice", vec![Ty::Int]);
        assert_eq!(
            canon_str(ir, &generic_choice, "{\"SomeV\": 3}").unwrap(),
            "{\"SomeV\":\"3\"}"
        );
        assert_eq!(
            canon_str(ir, &generic_choice, "\"NoneV\"").unwrap(),
            "\"NoneV\""
        );

        let opt_int = Ty::option(Ty::Int);
        assert_eq!(canon_str(ir, &opt_int, "null").unwrap(), "null");
        assert_eq!(canon_str(ir, &opt_int, "3").unwrap(), "\"3\"");
        let nested = Ty::option(Ty::option(Ty::Int));
        assert_eq!(canon_str(ir, &nested, "null").unwrap(), "null");
        assert_eq!(
            canon_str(ir, &nested, "{\"some\": null}").unwrap(),
            "{\"some\":null}"
        );
        assert_eq!(
            canon_str(ir, &nested, "{\"some\": 3}").unwrap(),
            "{\"some\":\"3\"}"
        );
        assert!(canon_str(ir, &nested, "3").unwrap_err().is_invalid());
        assert!(canon_str(ir, &nested, "{\"other\": 3}")
            .unwrap_err()
            .is_invalid());
        let opt_unit = Ty::option(Ty::Unit);
        assert_eq!(
            canon_str(ir, &opt_unit, "{\"some\": null}").unwrap(),
            "{\"some\":null}"
        );
        assert_eq!(canon_str(ir, &opt_unit, "null").unwrap(), "null");

        let res = Ty::result(Ty::Int, Ty::Str);
        assert_eq!(
            canon_str(ir, &res, "{\"ok\": 4}").unwrap(),
            "{\"ok\":\"4\"}"
        );
        assert_eq!(
            canon_str(ir, &res, "{\"err\": \"bad\"}").unwrap(),
            "{\"err\":\"bad\"}"
        );
        assert!(canon_str(ir, &res, "{}").unwrap_err().is_invalid());
        assert!(canon_str(ir, &res, "{\"ok\": 1, \"err\": \"x\"}")
            .unwrap_err()
            .is_invalid());
    }

    #[test]
    fn decode_and_encode_roundtrip_for_representable_types() {
        let f = fixture();
        let ir = &f.ir;
        let choice = f.named("app", "Choice");
        let json = parse_json("{\"Two\": [7, true]}").unwrap();
        let val = decode_json(&choice, &json, ir).unwrap();
        let canonical = canonicalize_json(&choice, &json, ir).unwrap();
        assert_eq!(canonical.to_string(), "{\"Two\":[\"7\",true]}");
        assert_eq!(encode_val(&choice, &val, ir).unwrap(), canonical);

        let opt_nested = Ty::option(Ty::option(Ty::Int));
        let val = decode_json(&opt_nested, &parse_json("{\"some\": 9}").unwrap(), ir).unwrap();
        assert_eq!(val.pretty_for_test(), "Some(Some(9))");
        assert_eq!(
            encode_val(&opt_nested, &val, ir).unwrap().to_string(),
            "{\"some\":\"9\"}"
        );

        let map = Ty::map(Ty::Int, Ty::Str);
        let json = parse_json("[[\"10\", \"ten\"], [\"2\", \"two\"]]").unwrap();
        let val = decode_json(&map, &json, ir).unwrap();
        assert_eq!(
            encode_val(&map, &val, ir).unwrap().to_string(),
            "[[\"2\",\"two\"],[\"10\",\"ten\"]]"
        );

        let func_ty = Ty::Fn(vec![Ty::Int], Box::new(Ty::Int));
        assert!(matches!(
            canonicalize_json(&func_ty, &Json::Null, ir),
            Err(CodecError::Unsupported { .. })
        ));
        let handle = Ty::Handle(TypeName::builtin("Session"));
        assert!(matches!(
            canonicalize_json(&handle, &Json::Null, ir),
            Err(CodecError::Unsupported { .. })
        ));
    }

    trait PrettyTest {
        fn pretty_for_test(&self) -> String;
    }
    impl PrettyTest for Val {
        fn pretty_for_test(&self) -> String {
            crate::value::pretty(self)
        }
    }
}
