// Shared values, ordering, and built-in method semantics for `lt-interp`.

use crate::int::*;
use crate::ir_interp::call_ir_fn_val;
use crate::json::{quote, Json};
use crate::runtime::{CallCtx, EvalResult, InterpRuntime, UNSUPPORTED_CONSTRUCT};
use lt_hir::DecimalWidth;
use std::collections::BTreeMap;
use std::fmt;

/// An opaque closure payload owned by a host evaluator (for example the
/// verifier's AST lambda closure). The shared IR interpreter never constructs
/// these; it only carries them through values and delegates invocation back to
/// the runtime.
pub trait HostClosure: fmt::Debug {
    fn clone_box(&self) -> Box<dyn HostClosure>;
    fn as_any(&self) -> &dyn std::any::Any;
}

/// Wrapper carrying a host closure inside [`Val`] with `Clone`/`Debug`.
pub struct HostFn(pub Box<dyn HostClosure>);

impl HostFn {
    pub fn new<T: HostClosure + 'static>(closure: T) -> Self {
        HostFn(Box::new(closure))
    }

    pub fn closure(&self) -> &dyn HostClosure {
        self.0.as_ref()
    }

    pub fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        self.0.as_any().downcast_ref::<T>()
    }
}

impl fmt::Debug for HostFn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.0.as_ref(), f)
    }
}

impl Clone for HostFn {
    fn clone(&self) -> Self {
        HostFn(self.0.clone_box())
    }
}

#[derive(Debug, Clone)]
pub enum Val {
    Int(i128),
    Fixed {
        ty: IntType,
        value: IntValue,
    },
    Bool(bool),
    Str(String),
    Decimal {
        coef: i128,
        scale: u8,
        width: DecimalWidth,
    },
    Bytes(Vec<u8>),
    JsonNumber(String),
    Unit,
    List(Vec<Val>),
    /// Ordered map sorted by typed `Ord` key order.
    Map(Vec<(Val, Val)>),
    /// String-keyed insertion-ordered dictionary built from dict literals.
    Dict(Vec<(Val, Val)>),
    /// Sorted set of values.
    Set(Vec<Val>),
    Struct {
        ty: String,
        fields: BTreeMap<String, Val>,
    },
    Variant {
        ty: String,
        variant: String,
        payload: Vec<Val>,
    },
    /// A host-evaluated closure (e.g. the verifier AST evaluator).
    Fn(HostFn),
    /// A closure or function reference compiled to the compiler IR.
    IrFn(Box<IrFnVal>),
}

#[derive(Debug, Clone)]
pub struct IrFnVal {
    pub module: usize,
    pub params: Vec<lt_ir::IrParam>,
    pub ret: lt_hir::Ty,
    pub body: Option<lt_ir::IrLambdaBody>,
    pub fn_name: Option<String>,
    pub env: crate::runtime::Env,
}

pub fn int(v: i64) -> Val {
    Val::Int(v as i128)
}
pub fn int128(v: i128) -> Val {
    Val::Int(v)
}
pub fn fixed(ty: IntType, value: IntValue) -> Val {
    Val::Fixed { ty, value }
}
pub fn num_error(e: NumError) -> Val {
    Val::Variant {
        ty: "NumError".to_string(),
        variant: e.as_str().to_string(),
        payload: Vec::new(),
    }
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

fn numeric_parts(v: &Val) -> Option<(bool, u128)> {
    match v {
        Val::Int(n) => {
            let neg = *n < 0;
            let mag = n.unsigned_abs();
            Some((neg, mag))
        }
        Val::Fixed { value, .. } => match value {
            IntValue::Signed(n) => Some((*n < 0, n.unsigned_abs())),
            IntValue::Unsigned(u) => Some((false, *u)),
        },
        _ => None,
    }
}

/// Compare two numeric values (legacy `Int` or fixed-width, signed or
/// unsigned) by mathematical value, without narrowing `U128` through `i128`.
pub fn numeric_cmp(a: &Val, b: &Val) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    let (an, am) = numeric_parts(a)?;
    let (bn, bm) = numeric_parts(b)?;
    Some(match (an, bn) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => am.cmp(&bm),
        (true, true) => bm.cmp(&am),
    })
}

pub fn val_cmp(a: &Val, b: &Val) -> std::cmp::Ordering {
    val_cmp_with_ir(a, b, None)
}

fn find_ir_enum_variants<'a>(
    ir: &'a lt_ir::IrProgram,
    tag: &str,
) -> Option<&'a [lt_ir::IrVariant]> {
    for (module, decl) in ir.modules.iter().enumerate() {
        for decl_enum in &decl.enums {
            if crate::ir_interp::named_tag(ir, module, &decl_enum.name) == tag {
                return Some(&decl_enum.variants);
            }
        }
    }
    None
}

fn find_ir_struct_fields<'a>(ir: &'a lt_ir::IrProgram, tag: &str) -> Option<&'a [lt_ir::IrField]> {
    for (module, decl) in ir.modules.iter().enumerate() {
        for decl_struct in &decl.structs {
            if crate::ir_interp::named_tag(ir, module, &decl_struct.name) == tag {
                return Some(&decl_struct.fields);
            }
        }
    }
    None
}

/// Type-directed ordering. When a compiler IR is available, enum variants and
/// struct fields compare in declaration order (`LT` derived `Ord`); otherwise
/// the legacy name/alphabetical order is retained for the AST fallback.
pub fn val_cmp_with_ir(a: &Val, b: &Val, ir: Option<&lt_ir::IrProgram>) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    if let Some(ord) = numeric_cmp(a, b) {
        return ord;
    }
    let rank = |v: &Val| -> u8 {
        match v {
            Val::Int(_) | Val::Fixed { .. } => 0,
            Val::Bool(_) => 1,
            Val::Str(_) => 2,
            Val::Unit => 3,
            Val::List(_) => 4,
            Val::Map(_) => 5,
            Val::Dict(_) => 6,
            Val::Set(_) => 7,
            Val::Struct { .. } => 8,
            Val::Variant { .. } => 9,
            Val::Fn(_) | Val::IrFn(_) => 10,
            Val::Decimal { .. } => 0,
            Val::Bytes(_) => 11,
            Val::JsonNumber(_) => 12,
        }
    };
    let ra = rank(a);
    let rb = rank(b);
    if ra != rb {
        return ra.cmp(&rb);
    }
    match (a, b) {
        (Val::Bool(x), Val::Bool(y)) => x.cmp(y),
        (Val::Str(x), Val::Str(y)) => x.cmp(y),
        (
            Val::Decimal {
                coef: ac,
                scale: as_,
                ..
            },
            Val::Decimal {
                coef: bc,
                scale: bs,
                ..
            },
        ) => crate::host::dec_cmp((*ac, *as_), (*bc, *bs)),
        (Val::Bytes(x), Val::Bytes(y)) => x.cmp(y),
        (Val::JsonNumber(x), Val::JsonNumber(y)) => x.cmp(y),
        (Val::Unit, Val::Unit) => Ordering::Equal,
        (Val::List(xs), Val::List(ys)) => cmp_seq_with_ir(xs.iter(), ys.iter(), ir),
        (Val::Map(xs), Val::Map(ys)) => cmp_pairs_with_ir(xs, ys, ir),
        (Val::Dict(xs), Val::Dict(ys)) => {
            let mut left = xs.clone();
            let mut right = ys.clone();
            left.sort_by(|a, b| val_cmp_with_ir(&a.0, &b.0, ir));
            right.sort_by(|a, b| val_cmp_with_ir(&a.0, &b.0, ir));
            cmp_pairs_with_ir(&left, &right, ir)
        }
        (Val::Set(xs), Val::Set(ys)) => cmp_seq_with_ir(xs.iter(), ys.iter(), ir),
        (Val::Struct { ty: at, fields: af }, Val::Struct { ty: bt, fields: bf }) => {
            let type_cmp = at.cmp(bt);
            if type_cmp != Ordering::Equal {
                return type_cmp;
            }
            if let Some(fields) = ir.and_then(|ir| find_ir_struct_fields(ir, at)) {
                for field in fields {
                    match (af.get(&field.name), bf.get(&field.name)) {
                        (Some(av), Some(bv)) => {
                            let c = val_cmp_with_ir(av, bv, ir);
                            if c != Ordering::Equal {
                                return c;
                            }
                        }
                        (None, Some(_)) => return Ordering::Less,
                        (Some(_), None) => return Ordering::Greater,
                        (None, None) => {}
                    }
                }
                return Ordering::Equal;
            }
            let mut ai = af.iter();
            let mut bi = bf.iter();
            loop {
                match (ai.next(), bi.next()) {
                    (None, None) => break Ordering::Equal,
                    (None, Some(_)) => break Ordering::Less,
                    (Some(_), None) => break Ordering::Greater,
                    (Some((ak, av)), Some((bk, bv))) => {
                        let c = ak.cmp(bk).then_with(|| val_cmp_with_ir(av, bv, ir));
                        if c != Ordering::Equal {
                            break c;
                        }
                    }
                }
            }
        }
        (
            Val::Variant {
                ty: at,
                variant: av,
                payload: ap,
            },
            Val::Variant {
                ty: bt,
                variant: bv,
                payload: bp,
            },
        ) => {
            let type_cmp = at.cmp(bt);
            if type_cmp != Ordering::Equal {
                return type_cmp;
            }
            let short = at.rsplit('.').next().unwrap_or(at);
            let builtin_order = match short {
                "Option" => Some((["None", "Some"], av.as_str(), bv.as_str())),
                "Result" => Some((["Ok", "Err"], av.as_str(), bv.as_str())),
                _ => None,
            };
            let variant_cmp = if let Some((order, av, bv)) = builtin_order {
                let ai = order.iter().position(|v| *v == av);
                let bi = order.iter().position(|v| *v == bv);
                match (ai, bi) {
                    (Some(ai), Some(bi)) => ai.cmp(&bi),
                    _ => av.cmp(bv),
                }
            } else {
                match ir.and_then(|ir| find_ir_enum_variants(ir, at)) {
                    Some(variants) => {
                        let ai = variants.iter().position(|variant| variant.name == *av);
                        let bi = variants.iter().position(|variant| variant.name == *bv);
                        match (ai, bi) {
                            (Some(ai), Some(bi)) => ai.cmp(&bi),
                            _ => av.cmp(bv),
                        }
                    }
                    None => av.cmp(bv),
                }
            };
            variant_cmp.then_with(|| cmp_seq_with_ir(ap.iter(), bp.iter(), ir))
        }
        _ => canonical(a).cmp(&canonical(b)),
    }
}

fn cmp_seq_with_ir<'a>(
    mut xs: impl Iterator<Item = &'a Val>,
    mut ys: impl Iterator<Item = &'a Val>,
    ir: Option<&lt_ir::IrProgram>,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    loop {
        match (xs.next(), ys.next()) {
            (None, None) => break Ordering::Equal,
            (None, Some(_)) => break Ordering::Less,
            (Some(_), None) => break Ordering::Greater,
            (Some(x), Some(y)) => {
                let c = val_cmp_with_ir(x, y, ir);
                if c != Ordering::Equal {
                    break c;
                }
            }
        }
    }
}

fn cmp_pairs_with_ir(
    xs: &[(Val, Val)],
    ys: &[(Val, Val)],
    ir: Option<&lt_ir::IrProgram>,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    for (x, y) in xs.iter().zip(ys.iter()) {
        let c = val_cmp_with_ir(&x.0, &y.0, ir).then_with(|| val_cmp_with_ir(&x.1, &y.1, ir));
        if c != Ordering::Equal {
            return c;
        }
    }
    xs.len().cmp(&ys.len())
}

pub fn map_insert(
    entries: &mut Vec<(Val, Val)>,
    key: Val,
    value: Val,
    ir: Option<&lt_ir::IrProgram>,
) {
    match entries.binary_search_by(|(k, _)| val_cmp_with_ir(k, &key, ir)) {
        Ok(index) => entries[index].1 = value,
        Err(index) => entries.insert(index, (key, value)),
    }
}

pub fn map_get(entries: &[(Val, Val)], key: &Val, ir: Option<&lt_ir::IrProgram>) -> Option<Val> {
    entries
        .binary_search_by(|(k, _)| val_cmp_with_ir(k, key, ir))
        .ok()
        .map(|index| entries[index].1.clone())
}

fn map_remove(entries: &mut Vec<(Val, Val)>, key: &Val, ir: Option<&lt_ir::IrProgram>) {
    if let Ok(index) = entries.binary_search_by(|(k, _)| val_cmp_with_ir(k, key, ir)) {
        entries.remove(index);
    }
}

pub fn dict_insert(entries: &mut Vec<(Val, Val)>, key: Val, value: Val) {
    if let Some(index) = entries.iter().position(|(k, _)| val_eq(k, &key)) {
        entries[index].1 = value;
    } else {
        entries.push((key, value));
    }
}

pub fn dict_get(entries: &[(Val, Val)], key: &Val) -> Option<Val> {
    entries
        .iter()
        .find(|(k, _)| val_eq(k, key))
        .map(|(_, v)| v.clone())
}

fn dict_remove(entries: &mut Vec<(Val, Val)>, key: &Val) {
    if let Some(index) = entries.iter().position(|(k, _)| val_eq(k, key)) {
        entries.remove(index);
    }
}

pub fn set_insert(items: &mut Vec<Val>, value: Val, ir: Option<&lt_ir::IrProgram>) {
    if let Err(index) = items.binary_search_by(|x| val_cmp_with_ir(x, &value, ir)) {
        items.insert(index, value);
    }
}

fn set_remove(items: &mut Vec<Val>, value: &Val, ir: Option<&lt_ir::IrProgram>) {
    if let Ok(index) = items.binary_search_by(|x| val_cmp_with_ir(x, value, ir)) {
        items.remove(index);
    }
}

/// Render a value using the language's structural `Display` format.
pub fn pretty(v: &Val) -> String {
    match v {
        Val::Int(v) => v.to_string(),
        Val::Fixed { value, .. } => value.to_string_radix10(),
        Val::Bool(b) => b.to_string(),
        Val::Str(s) => s.clone(),
        Val::Decimal { coef, scale, .. } => crate::host::dec_format(*coef, *scale),
        Val::Bytes(items) => {
            let parts: Vec<String> = items.iter().map(|b| b.to_string()).collect();
            format!("Bytes({})", parts.join(", "))
        }
        Val::JsonNumber(raw) => raw.clone(),
        Val::Unit => "()".to_string(),
        Val::List(items) => {
            let parts: Vec<String> = items.iter().map(pretty).collect();
            format!("List({})", parts.join(", "))
        }
        Val::Map(entries) => {
            let parts: Vec<String> = entries
                .iter()
                .map(|(k, v)| format!("{}: {}", pretty(k), pretty(v)))
                .collect();
            format!("Map({})", parts.join(", "))
        }
        Val::Dict(entries) => {
            let parts: Vec<String> = entries
                .iter()
                .map(|(k, v)| format!("{}: {}", pretty(k), pretty(v)))
                .collect();
            format!("Dict({})", parts.join(", "))
        }
        Val::Set(items) => {
            let parts: Vec<String> = items.iter().map(pretty).collect();
            format!("Set({})", parts.join(", "))
        }
        Val::Struct { ty, fields } => {
            let name = display_ty_name(ty);
            if fields.is_empty() {
                name.to_string()
            } else {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|(k, x)| format!("{}: {}", k, pretty(x)))
                    .collect();
                format!("{}({})", name, parts.join(", "))
            }
        }
        Val::Variant {
            ty,
            variant,
            payload,
        } => {
            let shown_ty = display_ty_name(ty);
            if shown_ty == "Option" || shown_ty == "Result" {
                let parts: Vec<String> = payload.iter().map(pretty).collect();
                if payload.is_empty() {
                    variant.clone()
                } else {
                    format!("{}({})", variant, parts.join(", "))
                }
            } else if payload.is_empty() {
                format!("{}.{}", shown_ty, variant)
            } else {
                let parts: Vec<String> = payload.iter().map(pretty).collect();
                format!("{}.{}({})", shown_ty, variant, parts.join(", "))
            }
        }
        Val::Fn(_) | Val::IrFn(_) => "<fn>".to_string(),
    }
}

fn display_ty_name(ty: &str) -> &str {
    ty.rsplit("::").next().unwrap_or(ty)
}

pub fn canonical(v: &Val) -> String {
    match v {
        Val::Int(v) => format!("i:{}", v),
        Val::Fixed { value, .. } => format!("i:{}", value),
        Val::Bool(b) => format!("b:{}", b),
        Val::Str(s) => format!("s:{}", quote(s)),
        Val::Decimal { coef, scale, .. } => {
            let mut coef = *coef;
            let mut scale = *scale;
            while scale > 0 && coef % 10 == 0 {
                coef /= 10;
                scale -= 1;
            }
            format!("d:{}:{}", coef, scale)
        }
        Val::Bytes(items) => format!(
            "y:[{}]",
            items
                .iter()
                .map(|b| b.to_string())
                .collect::<Vec<_>>()
                .join(",")
        ),
        Val::JsonNumber(raw) => format!("j:{}", raw),
        Val::Unit => "u".to_string(),
        Val::List(items) => {
            let parts: Vec<String> = items.iter().map(canonical).collect();
            format!("[{}]", parts.join(","))
        }
        Val::Map(entries) => {
            let parts: Vec<String> = entries
                .iter()
                .map(|(k, v)| format!("{}:{}", canonical(k), canonical(v)))
                .collect();
            format!("map{{{}}}", parts.join(","))
        }
        Val::Dict(entries) => {
            let mut parts: Vec<(String, String)> = entries
                .iter()
                .map(|(k, v)| (canonical(k), canonical(v)))
                .collect();
            parts.sort();
            let parts: Vec<String> = parts
                .into_iter()
                .map(|(k, v)| format!("{}:{}", k, v))
                .collect();
            format!("dict{{{}}}", parts.join(","))
        }
        Val::Set(items) => {
            let mut parts: Vec<String> = items.iter().map(canonical).collect();
            parts.sort();
            format!("set{{{}}}", parts.join(","))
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
        Val::Fn(_) | Val::IrFn(_) => "<fn>".to_string(),
    }
}

pub fn val_eq(a: &Val, b: &Val) -> bool {
    canonical(a) == canonical(b)
}

pub fn value_to_json(v: &Val) -> Json {
    match v {
        Val::Int(v) => Json::Str(v.to_string()),
        Val::Fixed { value, .. } => Json::Str(value.to_string_radix10()),
        Val::Bool(b) => Json::Bool(*b),
        Val::Str(s) => Json::Str(s.clone()),
        Val::Decimal { coef, scale, .. } => Json::Str(crate::host::dec_format(*coef, *scale)),
        Val::Bytes(items) => Json::Arr(items.iter().map(|b| Json::Num(*b as i64)).collect()),
        Val::JsonNumber(raw) => Json::RawNum(raw.clone()),
        Val::Unit => Json::Null,
        Val::List(items) => Json::Arr(items.iter().map(value_to_json).collect()),
        Val::Map(entries) | Val::Dict(entries) => Json::Arr(
            entries
                .iter()
                .map(|(k, v)| Json::Arr(vec![value_to_json(k), value_to_json(v)]))
                .collect(),
        ),
        Val::Set(items) => Json::Arr(items.iter().map(value_to_json).collect()),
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
                return Json::Str(format!("{}.{}", display_ty_name(ty), variant));
            }
            Json::Obj(vec![(
                variant.clone(),
                Json::Arr(payload.iter().map(value_to_json).collect()),
            )])
        }
        Val::Fn(_) | Val::IrFn(_) => Json::Str("<fn>".to_string()),
    }
}

pub fn numeric_i128(v: &Val) -> Option<i128> {
    match v {
        Val::Int(n) => Some(*n),
        Val::Fixed { value, .. } => value.as_i128(),
        _ => None,
    }
}

pub fn expect_arg(args: &[Val], n: usize, what: &str) -> EvalResult<()> {
    if args.len() != n {
        Err(format!("{} expects {} arg(s), got {}", what, n, args.len()))
    } else {
        Ok(())
    }
}

const LIST_METHODS: &[&str] = &[
    "len",
    "get",
    "push",
    "pop",
    "map",
    "filter",
    "fold",
    "any",
    "all",
    "sort",
    "reverse",
    "enumerate",
    "zip",
    "sort_by",
    "concat",
    "slice",
    "take",
    "drop",
    "flat_map",
    "unique",
    "min",
    "max",
    "contains",
    "index_of",
    "join",
];
const MAP_METHODS: &[&str] = &[
    "len",
    "get",
    "insert",
    "remove",
    "keys",
    "values",
    "entries",
    "contains_key",
    "contains",
];
const SET_METHODS: &[&str] = &[
    "len",
    "insert",
    "remove",
    "contains",
    "union",
    "intersect",
    "difference",
    "is_subset",
    "is_superset",
    "symmetric_difference",
];
const STR_METHODS: &[&str] = &[
    "len",
    "get",
    "trim",
    "trim_indent",
    "lower",
    "upper",
    "chars",
    "parse_int",
    "parse_decimal",
    "parse",
    "parse_bool",
    "byte_len",
    "utf16_len",
    "find",
    "lines",
    "repeat",
    "split",
    "starts_with",
    "ends_with",
    "contains",
    "replace",
    "slice",
    "to_ascii",
    "to_utf8",
    "to_utf16",
    "to_utf32",
    "to_bytes",
    "to_bytes_le",
    "to_bytes_be",
];
const DECIMAL_METHODS: &[&str] = &[
    "add",
    "sub",
    "mul",
    "div",
    "rem",
    "neg",
    "abs",
    "round",
    "to_int",
    "scale",
    "to_string",
];
const BYTES_METHODS: &[&str] = &[
    "len",
    "get",
    "slice",
    "concat",
    "to_utf8",
    "to_ascii",
    "to_utf16",
    "to_utf16_le",
    "to_utf16_be",
    "to_utf32",
    "to_utf32_le",
    "to_utf32_be",
    "to_string",
];
const JSON_NUMBER_METHODS: &[&str] = &["to_decimal", "parse_decimal", "to_string"];
const OPTION_METHODS: &[&str] = &[
    "is_some",
    "is_none",
    "unwrap_or",
    "map",
    "and_then",
    "ok_or",
    "filter",
    "or_else",
];
const RESULT_METHODS: &[&str] = &[
    "is_ok",
    "is_err",
    "unwrap_or",
    "map",
    "map_err",
    "and_then",
    "or_else",
    "unwrap_or_else",
];

fn builtin_methods(base: &Val) -> Option<&'static [&'static str]> {
    match base {
        Val::List(_) => Some(LIST_METHODS),
        Val::Map(_) | Val::Dict(_) => Some(MAP_METHODS),
        Val::Set(_) => Some(SET_METHODS),
        Val::Str(_) => Some(STR_METHODS),
        Val::Decimal { .. } => Some(DECIMAL_METHODS),
        Val::Bytes(_) => Some(BYTES_METHODS),
        Val::JsonNumber(_) => Some(JSON_NUMBER_METHODS),
        Val::Variant { ty, .. } if ty == "Option" => Some(OPTION_METHODS),
        Val::Variant { ty, .. } if ty == "Result" => Some(RESULT_METHODS),
        _ => None,
    }
}

fn is_valid_builtin_method(base: &Val, method: &str) -> bool {
    if matches!(base, Val::Fixed { .. }) {
        return method.starts_with("to_") || method.starts_with("try_to_");
    }
    builtin_methods(base).is_some_and(|methods| methods.contains(&method))
}

fn is_implemented_builtin_method(base: &Val, method: &str) -> bool {
    match base {
        Val::Fixed { .. } => false,
        Val::Str(_) if matches!(method, "to_bytes" | "to_bytes_le" | "to_bytes_be") => false,
        _ => is_valid_builtin_method(base, method),
    }
}

fn pair_value(first: Val, second: Val) -> Val {
    let mut fields = BTreeMap::new();
    fields.insert("first".to_string(), first);
    fields.insert("second".to_string(), second);
    Val::Struct {
        ty: "Pair".to_string(),
        fields,
    }
}

fn is_unicode_whitespace(ch: char) -> bool {
    let cp = ch as u32;
    (0x0009..=0x000D).contains(&cp)
        || cp == 0x0020
        || cp == 0x0085
        || cp == 0x00A0
        || cp == 0x1680
        || (0x2000..=0x200A).contains(&cp)
        || matches!(cp, 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000)
}

fn is_blank_line(line: &str) -> bool {
    line.chars().all(is_unicode_whitespace)
}

fn leading_whitespace_count(line: &str) -> usize {
    line.chars()
        .take_while(|ch| is_unicode_whitespace(*ch))
        .count()
}

fn trim_ascii_whitespace(value: &str) -> &str {
    value.trim_matches(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r'))
}

fn trim_indent_text(value: &str) -> String {
    let mut lines: Vec<&str> = value.split('\n').collect();
    if lines.first().is_some_and(|line| line.is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|line| is_blank_line(line)) {
        lines.pop();
    }
    let indent = lines
        .iter()
        .filter(|line| !is_blank_line(line))
        .map(|line| leading_whitespace_count(line))
        .min()
        .unwrap_or(0);
    let out: Vec<String> = lines
        .iter()
        .map(|line| line.chars().skip(indent).collect())
        .collect();
    out.join("\n")
}

fn call_host_method(base: Val, method: &str, args: &[Val]) -> EvalResult<Val> {
    let dec_result = |res: Result<(i128, u8, lt_hir::DecimalWidth), NumError>| match res {
        Ok((coef, scale, width)) => Ok(ok(Val::Decimal { coef, scale, width })),
        Err(e) => Ok(err(num_error(e))),
    };
    match base {
        Val::Decimal { coef, scale, width } => {
            let a = (coef, scale);
            match method {
                "add" | "sub" | "mul" | "div" | "rem" => {
                    let b = match args.first() {
                        Some(Val::Decimal { coef, scale, .. }) => (*coef, *scale),
                        Some(Val::Int(n)) => (*n, 0),
                        _ => return Err(format!("decimal.{method} expects Decimal")),
                    };
                    let r = match method {
                        "add" => crate::host::dec_add(a, b),
                        "sub" => crate::host::dec_sub(a, b),
                        "mul" => crate::host::dec_mul(a, b),
                        "div" => crate::host::dec_div(a, b),
                        _ => crate::host::dec_rem(a, b),
                    };
                    dec_result(r.map(|(c, s)| (c, s, width)))
                }
                "neg" | "abs" => {
                    let r = if method == "neg" {
                        coef.checked_neg()
                    } else {
                        coef.checked_abs()
                    };
                    dec_result(match r {
                        Some(c) if crate::host::dec_fits(c, width) => Ok((c, scale, width)),
                        Some(_) | None => Err(NumError::Overflow),
                    })
                }
                "round" => {
                    let mode = args
                        .first()
                        .and_then(|v| match v {
                            Val::Variant { variant, .. } => Some(variant.as_str()),
                            _ => None,
                        })
                        .unwrap_or("Trunc");
                    let target = args
                        .get(1)
                        .and_then(numeric_i128)
                        .and_then(|n| u8::try_from(n).ok())
                        .unwrap_or(scale);
                    match crate::host::dec_round_to_scale(coef, scale, target, mode) {
                        Some(c) if crate::host::dec_fits(c, width) => {
                            dec_result(Ok((c, target, width)))
                        }
                        _ => dec_result(Err(NumError::Overflow)),
                    }
                }
                "to_int" => {
                    let factor = crate::host::pow10_i128(scale as u32).unwrap_or(1);
                    let v = coef / factor;
                    if v >= i64::MIN as i128 && v <= i64::MAX as i128 {
                        Ok(some(fixed(IntType::I64, IntValue::Signed(v))))
                    } else {
                        Ok(none())
                    }
                }
                "scale" => Ok(int128(scale as i128)),
                "to_string" => Ok(str_(&crate::host::dec_format(coef, scale))),
                _ => Err(format!("unsupported decimal method `{method}`")),
            }
        }
        Val::Bytes(bytes) => match method {
            "len" => Ok(fixed(IntType::U64, IntValue::Unsigned(bytes.len() as u128))),
            "get" => {
                let idx = args.first().and_then(numeric_i128).unwrap_or(-1);
                if idx < 0 || idx as usize >= bytes.len() {
                    Ok(none())
                } else {
                    Ok(some(fixed(
                        IntType::U8,
                        IntValue::Unsigned(bytes[idx as usize] as u128),
                    )))
                }
            }
            "slice" => {
                let len = bytes.len() as i128;
                let mut start = args.first().and_then(numeric_i128).unwrap_or(0);
                let mut end = args.get(1).and_then(numeric_i128).unwrap_or(len);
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
            "concat" => match args.first() {
                Some(Val::Bytes(right)) => {
                    let mut out = bytes;
                    out.extend_from_slice(right);
                    Ok(Val::Bytes(out))
                }
                _ => Err("bytes.concat expects Bytes".to_string()),
            },
            "to_utf8" | "to_ascii" | "to_utf16" | "to_utf32" | "to_utf16_le" | "to_utf16_be"
            | "to_utf32_le" | "to_utf32_be" => {
                let (kind, little) = match method {
                    "to_utf8" => (lt_hir::TextType::Utf8, true),
                    "to_ascii" => (lt_hir::TextType::Ascii, true),
                    "to_utf16" | "to_utf16_le" => (lt_hir::TextType::Utf16, true),
                    "to_utf16_be" => (lt_hir::TextType::Utf16, false),
                    "to_utf32" | "to_utf32_le" => (lt_hir::TextType::Utf32, true),
                    _ => (lt_hir::TextType::Utf32, false),
                };
                Ok(crate::host::bytes_to_str(kind, &bytes, little)
                    .map(|s| some(str_(&s)))
                    .unwrap_or_else(none))
            }
            "to_string" => Ok(str_(&pretty(&Val::Bytes(bytes)))),
            _ => Err(format!("unsupported bytes method `{method}`")),
        },
        Val::JsonNumber(raw) => match method {
            "to_decimal" | "parse_decimal" => match crate::host::dec_parse_dynamic(&raw) {
                Some((coef, scale)) => Ok(some(Val::Decimal {
                    coef,
                    scale,
                    width: lt_hir::DecimalWidth::I128,
                })),
                None => Ok(none()),
            },
            "to_string" => Ok(str_(&raw)),
            _ => Err(format!("unsupported JsonNumber method `{method}`")),
        },
        _ => unreachable!(),
    }
}

pub fn call_method(
    base: Val,
    method: &str,
    args: &[Val],
    ir: Option<&lt_ir::IrProgram>,
    rt: &mut dyn InterpRuntime,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    if matches!(
        &base,
        Val::Decimal { .. } | Val::Bytes(_) | Val::JsonNumber(_)
    ) {
        return call_host_method(base, method, args);
    }
    if is_valid_builtin_method(&base, method) && !is_implemented_builtin_method(&base, method) {
        return Err(format!(
            "{}: builtin `{}` is not implemented",
            UNSUPPORTED_CONSTRUCT, method
        ));
    }
    match method {
        "len" => {
            expect_arg(args, 0, "len")?;
            match base {
                Val::List(items) => Ok(int(items.len() as i64)),
                Val::Map(entries) | Val::Dict(entries) => Ok(int(entries.len() as i64)),
                Val::Set(items) => Ok(int(items.len() as i64)),
                Val::Str(s) => Ok(int(s.chars().count() as i64)),
                _ => Err("len() expects List, Map, Dict, Set, or Utf8".to_string()),
            }
        }
        "get" => {
            expect_arg(args, 1, "get")?;
            match base {
                Val::List(items) => {
                    let idx = numeric_i128(&args[0]).unwrap_or(-1);
                    if idx >= 0 && (idx as usize) < items.len() {
                        Ok(some(items[idx as usize].clone()))
                    } else {
                        Ok(none())
                    }
                }
                Val::Map(entries) => Ok(map_get(&entries, &args[0], ir)
                    .map(some)
                    .unwrap_or_else(none)),
                Val::Dict(entries) => {
                    Ok(dict_get(&entries, &args[0]).map(some).unwrap_or_else(none))
                }
                Val::Str(s) => {
                    let idx = numeric_i128(&args[0]).unwrap_or(-1);
                    let ch = if idx >= 0 {
                        s.chars().nth(idx as usize)
                    } else {
                        None
                    };
                    Ok(ch.map(|c| some(int(c as i64))).unwrap_or_else(none))
                }
                _ => Err("get() expects List, Map, Dict, or Utf8".to_string()),
            }
        }
        "index_of" => {
            expect_arg(args, 1, "index_of")?;
            match base {
                Val::List(items) => {
                    let found = items
                        .iter()
                        .position(|v| val_eq(v, &args[0]))
                        .map(|i| some(int(i as i64)))
                        .unwrap_or_else(none);
                    Ok(found)
                }
                _ => Err("index_of() expects List".to_string()),
            }
        }
        "contains" => {
            expect_arg(args, 1, "contains")?;
            match base {
                Val::List(items) => Ok(bool_(items.iter().any(|v| val_eq(v, &args[0])))),
                Val::Map(entries) => Ok(bool_(map_get(&entries, &args[0], ir).is_some())),
                Val::Dict(entries) => Ok(bool_(dict_get(&entries, &args[0]).is_some())),
                Val::Set(items) => Ok(bool_(items.iter().any(|v| val_eq(v, &args[0])))),
                Val::Str(s) => match &args[0] {
                    Val::Str(needle) => Ok(bool_(s.contains(needle))),
                    _ => Err("contains() on Utf8 expects Utf8".to_string()),
                },
                _ => Err("contains() expects List, Map, Dict, Set, or Utf8".to_string()),
            }
        }
        "contains_key" => {
            expect_arg(args, 1, "contains_key")?;
            match base {
                Val::Map(entries) => Ok(bool_(map_get(&entries, &args[0], ir).is_some())),
                Val::Dict(entries) => Ok(bool_(dict_get(&entries, &args[0]).is_some())),
                _ => Err("contains_key() expects Map or Dict".to_string()),
            }
        }
        "push" => {
            expect_arg(args, 1, "push")?;
            match base {
                Val::List(mut items) => {
                    items.push(args[0].clone());
                    Ok(Val::List(items))
                }
                _ => Err("push() expects List".to_string()),
            }
        }
        "pop" => {
            expect_arg(args, 0, "pop")?;
            match base {
                Val::List(mut items) => {
                    let tail = items.pop();
                    match tail {
                        Some(v) => Ok(some(v)),
                        None => Ok(none()),
                    }
                }
                _ => Err("pop() expects List".to_string()),
            }
        }
        "insert" => match base {
            Val::Map(mut entries) => {
                expect_arg(args, 2, "insert")?;
                map_insert(&mut entries, args[0].clone(), args[1].clone(), ir);
                Ok(Val::Map(entries))
            }
            Val::Dict(mut entries) => {
                expect_arg(args, 2, "insert")?;
                dict_insert(&mut entries, args[0].clone(), args[1].clone());
                Ok(Val::Dict(entries))
            }
            Val::Set(mut items) => {
                expect_arg(args, 1, "insert")?;
                set_insert(&mut items, args[0].clone(), ir);
                Ok(Val::Set(items))
            }
            _ => Err("insert() expects Map, Dict, or Set".to_string()),
        },
        "remove" => match base {
            Val::Map(mut entries) => {
                expect_arg(args, 1, "remove")?;
                map_remove(&mut entries, &args[0], ir);
                Ok(Val::Map(entries))
            }
            Val::Dict(mut entries) => {
                expect_arg(args, 1, "remove")?;
                dict_remove(&mut entries, &args[0]);
                Ok(Val::Dict(entries))
            }
            Val::Set(mut items) => {
                expect_arg(args, 1, "remove")?;
                set_remove(&mut items, &args[0], ir);
                Ok(Val::Set(items))
            }
            _ => Err("remove() expects Map, Dict, or Set".to_string()),
        },
        "keys" => {
            expect_arg(args, 0, "keys")?;
            match base {
                Val::Map(entries) | Val::Dict(entries) => {
                    Ok(Val::List(entries.iter().map(|(k, _)| k.clone()).collect()))
                }
                _ => Err("keys() expects Map or Dict".to_string()),
            }
        }
        "values" => {
            expect_arg(args, 0, "values")?;
            match base {
                Val::Map(entries) | Val::Dict(entries) => {
                    Ok(Val::List(entries.iter().map(|(_, v)| v.clone()).collect()))
                }
                _ => Err("values() expects Map or Dict".to_string()),
            }
        }
        "entries" => {
            expect_arg(args, 0, "entries")?;
            match base {
                Val::Map(entries) | Val::Dict(entries) => {
                    let mut out = Vec::new();
                    for (k, v) in &entries {
                        let mut fields = BTreeMap::new();
                        fields.insert("first".to_string(), k.clone());
                        fields.insert("second".to_string(), v.clone());
                        out.push(Val::Struct {
                            ty: "Pair".to_string(),
                            fields,
                        });
                    }
                    Ok(Val::List(out))
                }
                _ => Err("entries() expects Map or Dict".to_string()),
            }
        }
        "union" | "intersect" | "difference" => {
            expect_arg(args, 1, method)?;
            match (base, &args[0]) {
                (Val::Set(left), Val::Set(right)) => {
                    let mut out = Vec::new();
                    match method {
                        "union" => {
                            out = left;
                            for item in right {
                                set_insert(&mut out, item.clone(), ir);
                            }
                        }
                        "intersect" => {
                            for item in &left {
                                if right.iter().any(|x| val_eq(x, item)) {
                                    out.push(item.clone());
                                }
                            }
                        }
                        "difference" => {
                            for item in &left {
                                if !right.iter().any(|x| val_eq(x, item)) {
                                    out.push(item.clone());
                                }
                            }
                        }
                        _ => unreachable!(),
                    }
                    Ok(Val::Set(out))
                }
                _ => Err(format!("{}() expects Set", method)),
            }
        }
        "is_subset" | "is_superset" | "symmetric_difference" => {
            expect_arg(args, 1, method)?;
            match (base, &args[0]) {
                (Val::Set(left), Val::Set(right)) => match method {
                    "is_subset" => Ok(bool_(
                        left.iter()
                            .all(|item| right.iter().any(|other| val_eq(item, other))),
                    )),
                    "is_superset" => Ok(bool_(
                        right
                            .iter()
                            .all(|item| left.iter().any(|other| val_eq(item, other))),
                    )),
                    _ => {
                        let mut out: Vec<Val> = left
                            .iter()
                            .filter(|item| !right.iter().any(|other| val_eq(item, other)))
                            .cloned()
                            .collect();
                        out.extend(
                            right
                                .iter()
                                .filter(|item| !left.iter().any(|other| val_eq(item, other)))
                                .cloned(),
                        );
                        out.sort_by(|a, b| val_cmp_with_ir(a, b, ir));
                        out.dedup_by(|a, b| val_eq(a, b));
                        Ok(Val::Set(out))
                    }
                },
                _ => Err(format!("{}() expects Set", method)),
            }
        }
        "reverse" => {
            expect_arg(args, 0, "reverse")?;
            match base {
                Val::List(mut items) => {
                    items.reverse();
                    Ok(Val::List(items))
                }
                _ => Err("reverse() expects List".to_string()),
            }
        }
        "sort" => {
            expect_arg(args, 0, "sort")?;
            match base {
                Val::List(mut items) => {
                    items.sort_by(|a, b| val_cmp_with_ir(a, b, ir));
                    Ok(Val::List(items))
                }
                _ => Err("sort() expects List".to_string()),
            }
        }
        "sort_by" => {
            expect_arg(args, 1, "sort_by")?;
            let f = match &args[0] {
                Val::Fn(_) | Val::IrFn(_) => args[0].clone(),
                _ => return Err("sort_by() expects a function".to_string()),
            };
            match base {
                Val::List(items) => {
                    let mut keyed = Vec::with_capacity(items.len());
                    for item in items {
                        let key = call_callable(&f, vec![item.clone()], ir, rt, ctx)?;
                        keyed.push((key, item));
                    }
                    keyed.sort_by(|a, b| val_cmp_with_ir(&a.0, &b.0, ir));
                    Ok(Val::List(keyed.into_iter().map(|(_, item)| item).collect()))
                }
                _ => Err("sort_by() expects List".to_string()),
            }
        }
        "enumerate" => {
            expect_arg(args, 0, "enumerate")?;
            match base {
                Val::List(items) => {
                    let out = items
                        .into_iter()
                        .enumerate()
                        .map(|(index, item)| {
                            pair_value(fixed(IntType::U64, IntValue::Unsigned(index as u128)), item)
                        })
                        .collect();
                    Ok(Val::List(out))
                }
                _ => Err("enumerate() expects List".to_string()),
            }
        }
        "zip" => {
            expect_arg(args, 1, "zip")?;
            match (base, &args[0]) {
                (Val::List(left), Val::List(right)) => {
                    let out = left
                        .into_iter()
                        .zip(right.iter().cloned())
                        .map(|(a, b)| pair_value(a, b))
                        .collect();
                    Ok(Val::List(out))
                }
                _ => Err("zip() expects List".to_string()),
            }
        }
        "trim" => {
            expect_arg(args, 0, "trim")?;
            match base {
                Val::Str(s) => Ok(str_(trim_ascii_whitespace(&s))),
                _ => Err("trim() expects Utf8".to_string()),
            }
        }
        "trim_indent" => {
            expect_arg(args, 0, "trim_indent")?;
            match base {
                Val::Str(s) => Ok(str_(&trim_indent_text(&s))),
                _ => Err("trim_indent() expects Utf8".to_string()),
            }
        }
        "lower" => {
            expect_arg(args, 0, "lower")?;
            match base {
                Val::Str(s) => Ok(str_(
                    &s.chars()
                        .map(|ch| {
                            if ch.is_ascii_uppercase() {
                                ch.to_ascii_lowercase()
                            } else {
                                ch
                            }
                        })
                        .collect::<String>(),
                )),
                _ => Err("lower() expects Utf8".to_string()),
            }
        }
        "upper" => {
            expect_arg(args, 0, "upper")?;
            match base {
                Val::Str(s) => Ok(str_(
                    &s.chars()
                        .map(|ch| {
                            if ch.is_ascii_lowercase() {
                                ch.to_ascii_uppercase()
                            } else {
                                ch
                            }
                        })
                        .collect::<String>(),
                )),
                _ => Err("upper() expects Utf8".to_string()),
            }
        }
        "chars" => {
            expect_arg(args, 0, "chars")?;
            match base {
                Val::Str(s) => Ok(Val::List(
                    s.chars().map(|ch| str_(&ch.to_string())).collect(),
                )),
                _ => Err("chars() expects Utf8".to_string()),
            }
        }
        "slice" => {
            expect_arg(args, 2, "slice")?;
            match base {
                Val::Str(s) => {
                    let start = numeric_i128(&args[0])
                        .ok_or_else(|| "slice() start expects Int".to_string())?;
                    let end = numeric_i128(&args[1])
                        .ok_or_else(|| "slice() end expects Int".to_string())?;
                    let chars: Vec<char> = s.chars().collect();
                    let len = chars.len() as i128;
                    let mut from = if start < 0 { start + len } else { start };
                    let mut to = if end < 0 { end + len } else { end };
                    from = from.clamp(0, len);
                    to = to.clamp(0, len);
                    if from > to {
                        from = to;
                    }
                    let out: String = chars[from as usize..to as usize].iter().collect();
                    Ok(str_(&out))
                }
                Val::List(items) => {
                    let start = numeric_i128(&args[0])
                        .ok_or_else(|| "slice() start expects Int".to_string())?;
                    let end = numeric_i128(&args[1])
                        .ok_or_else(|| "slice() end expects Int".to_string())?;
                    let len = items.len() as i128;
                    let from = start.clamp(0, len) as usize;
                    let to = end.clamp(0, len) as usize;
                    if from > to {
                        Ok(Val::List(Vec::new()))
                    } else {
                        Ok(Val::List(items[from..to].to_vec()))
                    }
                }
                _ => Err("slice() expects List or Utf8".to_string()),
            }
        }
        "take" | "drop" => {
            expect_arg(args, 1, method)?;
            let count =
                numeric_i128(&args[0]).ok_or_else(|| format!("{method}() count expects Int"))?;
            match base {
                Val::List(items) => {
                    let len = items.len() as i128;
                    let index = count.clamp(0, len) as usize;
                    if method == "take" {
                        Ok(Val::List(items[..index].to_vec()))
                    } else {
                        Ok(Val::List(items[index..].to_vec()))
                    }
                }
                _ => Err(format!("{method}() expects List")),
            }
        }
        "flat_map" => {
            expect_arg(args, 1, "flat_map")?;
            let f = match &args[0] {
                Val::Fn(_) | Val::IrFn(_) => args[0].clone(),
                _ => return Err("flat_map() expects a function".to_string()),
            };
            match base {
                Val::List(items) => {
                    let mut out = Vec::new();
                    for item in items {
                        match call_callable(&f, vec![item], ir, rt, ctx)? {
                            Val::List(produced) => out.extend(produced),
                            _ => return Err("flat_map() mapper must return List".to_string()),
                        }
                    }
                    Ok(Val::List(out))
                }
                _ => Err("flat_map() expects List".to_string()),
            }
        }
        "unique" => {
            expect_arg(args, 0, "unique")?;
            match base {
                Val::List(items) => {
                    let mut out = Vec::new();
                    for item in items {
                        if !out.iter().any(|seen| val_eq(seen, &item)) {
                            out.push(item);
                        }
                    }
                    Ok(Val::List(out))
                }
                _ => Err("unique() expects List".to_string()),
            }
        }
        "min" | "max" => {
            expect_arg(args, 0, method)?;
            match base {
                Val::List(items) => {
                    let Some(first) = items.first() else {
                        return Ok(none());
                    };
                    let want_min = method == "min";
                    let mut best = first;
                    for item in items.iter().skip(1) {
                        let order = val_cmp_with_ir(item, best, ir);
                        let better = if want_min {
                            order == std::cmp::Ordering::Less
                        } else {
                            order == std::cmp::Ordering::Greater
                        };
                        if better {
                            best = item;
                        }
                    }
                    Ok(some(best.clone()))
                }
                _ => Err(format!("{method}() expects List")),
            }
        }
        "split" => {
            expect_arg(args, 1, "split")?;
            let sep = match &args[0] {
                Val::Str(s) => s.clone(),
                _ => return Err("split() expects a Utf8 separator".to_string()),
            };
            match base {
                Val::Str(s) => {
                    if sep.is_empty() {
                        Ok(Val::List(
                            s.chars().map(|ch| str_(&ch.to_string())).collect(),
                        ))
                    } else {
                        Ok(Val::List(s.split(&sep).map(str_).collect()))
                    }
                }
                _ => Err("split() expects Utf8".to_string()),
            }
        }
        "starts_with" | "ends_with" => {
            expect_arg(args, 1, method)?;
            let needle = match &args[0] {
                Val::Str(s) => s.as_str(),
                _ => return Err(format!("{}() expects Utf8", method)),
            };
            match base {
                Val::Str(s) => Ok(bool_(if method == "starts_with" {
                    s.starts_with(needle)
                } else {
                    s.ends_with(needle)
                })),
                _ => Err(format!("{}() expects Utf8", method)),
            }
        }
        "replace" => {
            expect_arg(args, 2, "replace")?;
            let (from, to) = match (&args[0], &args[1]) {
                (Val::Str(a), Val::Str(b)) => (a.clone(), b.clone()),
                _ => return Err("replace() expects Utf8 arguments".to_string()),
            };
            match base {
                Val::Str(s) => {
                    let out = if from.is_empty() {
                        s
                    } else {
                        s.replace(&from, &to)
                    };
                    Ok(str_(&out))
                }
                _ => Err("replace() expects Utf8".to_string()),
            }
        }
        "parse_int" => {
            expect_arg(args, 0, "parse_int")?;
            match base {
                Val::Str(s) => match trim_ascii_whitespace(&s).parse::<i64>() {
                    Ok(n) => Ok(some(fixed(IntType::I64, IntValue::Signed(n as i128)))),
                    Err(_) => Ok(none()),
                },
                _ => Err("parse_int() expects Utf8".to_string()),
            }
        }
        "parse_decimal" => {
            expect_arg(args, 0, "parse_decimal")?;
            match base {
                Val::Str(s) => match crate::host::dec_parse_dynamic(&s) {
                    Some((coef, scale)) => Ok(some(Val::Decimal {
                        coef,
                        scale,
                        width: DecimalWidth::I128,
                    })),
                    None => Ok(none()),
                },
                _ => Err("parse_decimal() expects Utf8".to_string()),
            }
        }
        "byte_len" => {
            expect_arg(args, 0, "byte_len")?;
            match base {
                Val::Str(s) => Ok(int(s.len() as i64)),
                _ => Err("byte_len() expects Utf8".to_string()),
            }
        }
        "utf16_len" => {
            expect_arg(args, 0, "utf16_len")?;
            match base {
                Val::Str(s) => Ok(int(s
                    .chars()
                    .map(|ch| if (ch as u32) > 0xffff { 2 } else { 1 })
                    .sum::<i64>())),
                _ => Err("utf16_len() expects Utf8".to_string()),
            }
        }
        "find" => {
            expect_arg(args, 1, "find")?;
            let needle = match &args[0] {
                Val::Str(s) => s.clone(),
                _ => return Err("find() expects a Utf8 needle".to_string()),
            };
            match base {
                Val::Str(s) => {
                    if needle.is_empty() {
                        return Ok(some(int(0)));
                    }
                    match s.find(&needle) {
                        Some(byte_index) => Ok(some(int(s[..byte_index].chars().count() as i64))),
                        None => Ok(none()),
                    }
                }
                _ => Err("find() expects Utf8".to_string()),
            }
        }
        "lines" => {
            expect_arg(args, 0, "lines")?;
            match base {
                Val::Str(s) => {
                    if s.is_empty() {
                        return Ok(Val::List(Vec::new()));
                    }
                    let mut parts: Vec<&str> = s.split('\n').collect();
                    if s.ends_with('\n') {
                        parts.pop();
                    }
                    Ok(Val::List(
                        parts
                            .into_iter()
                            .map(|line| str_(line.strip_suffix('\r').unwrap_or(line)))
                            .collect(),
                    ))
                }
                _ => Err("lines() expects Utf8".to_string()),
            }
        }
        "repeat" => {
            expect_arg(args, 1, "repeat")?;
            let count = numeric_i128(&args[0])
                .and_then(|n| u64::try_from(n).ok())
                .ok_or_else(|| "repeat() expects a non-negative count".to_string())?;
            match base {
                Val::Str(s) => {
                    let length = s.len() as u64;
                    if count == 0 || length == 0 {
                        return Ok(str_(""));
                    }
                    const MAX_REPEAT_BYTES: u64 = (1 << 53) - 1;
                    if count > MAX_REPEAT_BYTES / length {
                        return Err("utf8.repeat length overflow".to_string());
                    }
                    let count = usize::try_from(count)
                        .map_err(|_| "utf8.repeat length overflow".to_string())?;
                    let total = usize::try_from(length * count as u64)
                        .map_err(|_| "utf8.repeat length overflow".to_string())?;
                    if total > isize::MAX as usize {
                        return Err("utf8.repeat length overflow".to_string());
                    }
                    Ok(str_(&s.repeat(count)))
                }
                _ => Err("repeat() expects Utf8".to_string()),
            }
        }
        "to_ascii" | "to_utf8" | "to_utf16" | "to_utf32" => {
            expect_arg(args, 0, method)?;
            match base {
                Val::Str(s) => {
                    if method == "to_ascii" && s.chars().any(|ch| ch as u32 > 0x7F) {
                        Ok(none())
                    } else {
                        Ok(some(str_(&s)))
                    }
                }
                _ => Err(format!("{}() expects Utf8", method)),
            }
        }
        "map" => {
            expect_arg(args, 1, "map")?;
            let f = match &args[0] {
                Val::Fn(_) | Val::IrFn(_) => args[0].clone(),
                _ => return Err("map() expects a function".to_string()),
            };
            match base {
                Val::List(items) => {
                    let mut out = Vec::with_capacity(items.len());
                    for item in items {
                        out.push(call_callable(&f, vec![item], ir, rt, ctx)?);
                    }
                    Ok(Val::List(out))
                }
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Option" && variant == "Some" && payload.len() == 1 => Ok(some(
                    call_callable(&f, vec![payload[0].clone()], ir, rt, ctx)?,
                )),
                Val::Variant {
                    ty,
                    variant,
                    payload: _,
                } if ty == "Option" && variant == "None" => Ok(none()),
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Result" && variant == "Ok" && payload.len() == 1 => Ok(ok(
                    call_callable(&f, vec![payload[0].clone()], ir, rt, ctx)?,
                )),
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Result" && variant == "Err" => Ok(Val::Variant {
                    ty,
                    variant,
                    payload,
                }),
                _ => Err("map() expects List, Option, or Result".to_string()),
            }
        }
        "filter" if matches!(&base, Val::List(_)) => {
            expect_arg(args, 1, "filter")?;
            let f = match &args[0] {
                Val::Fn(_) | Val::IrFn(_) => args[0].clone(),
                _ => return Err("filter() expects a function".to_string()),
            };
            match base {
                Val::List(items) => {
                    let mut out = Vec::new();
                    for item in items {
                        match call_callable(&f, vec![item.clone()], ir, rt, ctx)? {
                            Val::Bool(true) => out.push(item),
                            Val::Bool(false) => {}
                            _ => return Err("filter() predicate must return Bool".to_string()),
                        }
                    }
                    Ok(Val::List(out))
                }
                _ => Err("filter() expects List".to_string()),
            }
        }
        "fold" => {
            expect_arg(args, 2, "fold")?;
            let f = match &args[1] {
                Val::Fn(_) | Val::IrFn(_) => args[1].clone(),
                _ => return Err("fold() expects a function".to_string()),
            };
            match base {
                Val::List(items) => {
                    let mut acc = args[0].clone();
                    for item in items {
                        acc = call_callable(&f, vec![acc, item], ir, rt, ctx)?;
                    }
                    Ok(acc)
                }
                _ => Err("fold() expects List".to_string()),
            }
        }
        "any" | "all" => {
            expect_arg(args, 1, method)?;
            let f = match &args[0] {
                Val::Fn(_) | Val::IrFn(_) => args[0].clone(),
                _ => return Err(format!("{}() expects a function", method)),
            };
            match base {
                Val::List(items) => {
                    let mut result = method == "all";
                    for item in items {
                        match call_callable(&f, vec![item], ir, rt, ctx)? {
                            Val::Bool(true) => {
                                if method == "any" {
                                    result = true;
                                    break;
                                }
                            }
                            Val::Bool(false) => {
                                if method == "all" {
                                    result = false;
                                    break;
                                }
                            }
                            _ => return Err(format!("{}() predicate must return Bool", method)),
                        }
                    }
                    Ok(bool_(result))
                }
                _ => Err(format!("{}() expects List", method)),
            }
        }
        "concat" => {
            expect_arg(args, 1, "concat")?;
            match (base, &args[0]) {
                (Val::List(mut left), Val::List(right)) => {
                    left.extend(right.clone());
                    Ok(Val::List(left))
                }
                _ => Err("concat() expects List".to_string()),
            }
        }
        "join" => {
            expect_arg(args, 1, "join")?;
            let sep = match &args[0] {
                Val::Str(s) => s.clone(),
                _ => return Err("join() expects a Utf8 separator".to_string()),
            };
            match base {
                Val::List(items) => {
                    let mut parts = Vec::new();
                    for item in items {
                        match item {
                            Val::Str(s) => parts.push(s),
                            _ => return Err("join() expects List<Utf8>".to_string()),
                        }
                    }
                    Ok(str_(&parts.join(&sep)))
                }
                _ => Err("join() expects List".to_string()),
            }
        }
        "is_some" => Ok(bool_(matches!(
            &base,
            Val::Variant { ty, variant, .. } if ty == "Option" && variant == "Some"
        ))),
        "is_none" => Ok(bool_(matches!(
            &base,
            Val::Variant { ty, variant, .. } if ty == "Option" && variant == "None"
        ))),
        "is_ok" => Ok(bool_(matches!(
            &base,
            Val::Variant { ty, variant, .. } if ty == "Result" && variant == "Ok"
        ))),
        "is_err" => Ok(bool_(matches!(
            &base,
            Val::Variant { ty, variant, .. } if ty == "Result" && variant == "Err"
        ))),
        "unwrap_or" => {
            expect_arg(args, 1, "unwrap_or")?;
            match base {
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Option" && variant == "Some" && payload.len() == 1 => {
                    Ok(payload[0].clone())
                }
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Result" && variant == "Ok" && payload.len() == 1 => {
                    Ok(payload[0].clone())
                }
                Val::Variant { ty, .. } if ty == "Option" || ty == "Result" => Ok(args[0].clone()),
                _ => Err("unwrap_or() expects Option/Result".to_string()),
            }
        }
        "and_then" => {
            expect_arg(args, 1, "and_then")?;
            let f = match &args[0] {
                Val::Fn(_) | Val::IrFn(_) => args[0].clone(),
                _ => return Err("and_then() expects a function".to_string()),
            };
            match base {
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Option" && variant == "Some" && payload.len() == 1 => {
                    call_callable(&f, vec![payload[0].clone()], ir, rt, ctx)
                }
                Val::Variant {
                    ty,
                    variant,
                    payload: _,
                } if ty == "Option" && variant == "None" => Ok(none()),
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Result" && variant == "Ok" && payload.len() == 1 => {
                    call_callable(&f, vec![payload[0].clone()], ir, rt, ctx)
                }
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Result" => Ok(Val::Variant {
                    ty,
                    variant,
                    payload,
                }),
                _ => Err("and_then() expects Option/Result".to_string()),
            }
        }
        "map_err" => {
            expect_arg(args, 1, "map_err")?;
            let f = match &args[0] {
                Val::Fn(_) | Val::IrFn(_) => args[0].clone(),
                _ => return Err("map_err() expects a function".to_string()),
            };
            match base {
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Result" && variant == "Err" && payload.len() == 1 => Ok(err(
                    call_callable(&f, vec![payload[0].clone()], ir, rt, ctx)?,
                )),
                other @ Val::Variant { .. } => Ok(other),
                _ => Err("map_err() expects Result".to_string()),
            }
        }
        "ok_or" => {
            expect_arg(args, 1, "ok_or")?;
            match base {
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Option" && variant == "Some" && payload.len() == 1 => {
                    Ok(ok(payload[0].clone()))
                }
                Val::Variant { ty, variant, .. } if ty == "Option" && variant == "None" => {
                    Ok(err(args[0].clone()))
                }
                _ => Err("ok_or() expects Option".to_string()),
            }
        }
        "filter" if matches!(&base, Val::Variant { ty, .. } if ty == "Option") => {
            expect_arg(args, 1, "filter")?;
            let f = match &args[0] {
                Val::Fn(_) | Val::IrFn(_) => args[0].clone(),
                _ => return Err("filter() expects a function".to_string()),
            };
            match base {
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Option" && variant == "Some" && payload.len() == 1 => {
                    match call_callable(&f, vec![payload[0].clone()], ir, rt, ctx)? {
                        Val::Bool(true) => Ok(Val::Variant {
                            ty,
                            variant,
                            payload,
                        }),
                        Val::Bool(false) => Ok(none()),
                        _ => Err("Option.filter predicate must return Bool".to_string()),
                    }
                }
                Val::Variant { ty, variant, .. } if ty == "Option" && variant == "None" => {
                    Ok(Val::Variant {
                        ty,
                        variant,
                        payload: Vec::new(),
                    })
                }
                _ => Err("filter() expects Option".to_string()),
            }
        }
        "or_else" => {
            expect_arg(args, 1, "or_else")?;
            let f = match &args[0] {
                Val::Fn(_) | Val::IrFn(_) => args[0].clone(),
                _ => return Err("or_else() expects a function".to_string()),
            };
            match base {
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Option" && variant == "Some" => Ok(Val::Variant {
                    ty,
                    variant,
                    payload,
                }),
                Val::Variant { ty, variant, .. } if ty == "Option" && variant == "None" => {
                    call_callable(&f, Vec::new(), ir, rt, ctx)
                }
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Result" && variant == "Ok" => Ok(Val::Variant {
                    ty,
                    variant,
                    payload,
                }),
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Result" && variant == "Err" && payload.len() == 1 => {
                    call_callable(&f, vec![payload[0].clone()], ir, rt, ctx)
                }
                _ => Err("or_else() expects Option/Result".to_string()),
            }
        }
        "unwrap_or_else" => {
            expect_arg(args, 1, "unwrap_or_else")?;
            let f = match &args[0] {
                Val::Fn(_) | Val::IrFn(_) => args[0].clone(),
                _ => return Err("unwrap_or_else() expects a function".to_string()),
            };
            match base {
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Result" && variant == "Ok" && payload.len() == 1 => {
                    Ok(payload[0].clone())
                }
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Result" && variant == "Err" && payload.len() == 1 => {
                    call_callable(&f, vec![payload[0].clone()], ir, rt, ctx)
                }
                _ => Err("unwrap_or_else() expects Result".to_string()),
            }
        }
        "parse" => {
            expect_arg(args, 0, "parse")?;
            match base {
                Val::Str(s) => {
                    let trimmed = trim_ascii_whitespace(&s);
                    let (neg, body) = if let Some(rest) = trimmed.strip_prefix('-') {
                        (true, rest)
                    } else {
                        (false, trimmed.strip_prefix('+').unwrap_or(trimmed))
                    };
                    if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit()) {
                        Ok(none())
                    } else {
                        let Ok(magnitude) = body.parse::<u128>() else {
                            return Ok(none());
                        };
                        let value = if neg {
                            if magnitude == (1u128 << 127) {
                                Some(i128::MIN)
                            } else if magnitude <= i128::MAX as u128 {
                                Some(-(magnitude as i128))
                            } else {
                                None
                            }
                        } else if magnitude <= i128::MAX as u128 {
                            Some(magnitude as i128)
                        } else {
                            None
                        };
                        Ok(value.map(|n| some(int128(n))).unwrap_or_else(none))
                    }
                }
                _ => Err("parse() expects Utf8".to_string()),
            }
        }
        "parse_bool" => {
            expect_arg(args, 0, "parse_bool")?;
            match base {
                Val::Str(s) => {
                    let trimmed = trim_ascii_whitespace(&s);
                    if trimmed == "true" {
                        Ok(some(bool_(true)))
                    } else if trimmed == "false" {
                        Ok(some(bool_(false)))
                    } else {
                        Ok(none())
                    }
                }
                _ => Err("parse_bool() expects Utf8".to_string()),
            }
        }
        _ => {
            if is_valid_builtin_method(&base, method) {
                Err(format!(
                    "{}: builtin `{}` is not implemented",
                    UNSUPPORTED_CONSTRUCT, method
                ))
            } else {
                Err(format!("unknown method '{}'", method))
            }
        }
    }
}

/// Call a host closure (AST fallback) or a compiled IR closure.
pub fn call_callable(
    f: &Val,
    args: Vec<Val>,
    ir: Option<&lt_ir::IrProgram>,
    rt: &mut dyn InterpRuntime,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    match f {
        Val::Fn(host) => rt.call_host_closure(host.closure(), args, ctx),
        Val::IrFn(f) => call_ir_fn_val(f, args, ir, rt, ctx),
        _ => Err("callee is not callable".to_string()),
    }
}
