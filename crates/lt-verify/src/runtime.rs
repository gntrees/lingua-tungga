// Values, D2 spec evaluator, and fallback AST runtime.
//
// Executable calls for packages with a lowered compiler IR are handled by
// `crate::ir_interp` (the single interpreter over `lt-ir`); this module keeps
// the value/spec helpers and the AST evaluator used for contract/spec
// expressions, ghost `spec` helpers, and lenient/non-lowering fallback
// fragments. See `README.md` (A8) and `ir_interp.rs` for the exact boundary.

use crate::ast::*;
pub use crate::int::*;
use crate::json::{quote, Json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Marker used in interpreter errors for constructs outside the verifier
/// fragment; callers translate it to `unknown: unsupported-construct`.
pub const UNSUPPORTED_CONSTRUCT: &str = "unsupported-construct";

/// Internal sentinel propagated through `EvalResult` for non-local control
/// flow (`return`, `break`, `continue`) escaping an expression. The actual
/// control payload lives in `CallCtx::flow` until a function/lambda/loop
/// boundary consumes it.
pub(crate) const FLOW_SENTINEL: &str = "\u{0}lt-verify-flow";

#[derive(Debug, Clone)]
pub(crate) enum Flow {
    Return(Val),
    /// `?` unwraps Option/Result and propagates `None`/`Err` from the current
    /// function. Kept distinct from `Return` so contract evaluation can map
    /// only `?` propagation to a failing clause and reject explicit control
    /// flow as unsupported.
    Propagate(Val),
    Break,
    Continue,
}

pub(crate) fn flow_error<T>() -> EvalResult<T> {
    Err(FLOW_SENTINEL.to_string())
}

pub(crate) fn is_flow_error(e: &str) -> bool {
    e == FLOW_SENTINEL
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
    Fn(FnVal),
    /// A closure or function reference compiled to the compiler IR.
    IrFn(Box<IrFnVal>),
}

#[derive(Debug, Clone)]
pub struct FnVal {
    pub params: Vec<String>,
    pub body: LambdaBody,
    pub env: Env,
}

#[derive(Debug, Clone)]
pub struct IrFnVal {
    pub module: usize,
    pub params: Vec<lt_ir::IrParam>,
    pub ret: lt_hir::Ty,
    pub body: Option<lt_ir::IrLambdaBody>,
    pub fn_name: Option<String>,
    pub env: Env,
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
pub(crate) fn numeric_cmp(a: &Val, b: &Val) -> Option<std::cmp::Ordering> {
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
pub(crate) fn val_cmp_with_ir(
    a: &Val,
    b: &Val,
    ir: Option<&lt_ir::IrProgram>,
) -> std::cmp::Ordering {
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

pub fn pretty(v: &Val) -> String {
    match v {
        Val::Int(v) => v.to_string(),
        Val::Fixed { value, .. } => value.to_string(),
        Val::Bool(b) => b.to_string(),
        Val::Str(s) => quote(s),
        Val::Unit => "()".to_string(),
        Val::List(items) => {
            let parts: Vec<String> = items.iter().map(pretty).collect();
            format!("[{}]", parts.join(", "))
        }
        Val::Map(entries) | Val::Dict(entries) => {
            let parts: Vec<String> = entries
                .iter()
                .map(|(k, v)| format!("{}: {}", pretty(k), pretty(v)))
                .collect();
            format!("[{}]", parts.join(", "))
        }
        Val::Set(items) => {
            let parts: Vec<String> = items.iter().map(pretty).collect();
            format!("{{{}}}", parts.join(", "))
        }
        Val::Struct { ty, fields } => {
            let parts: Vec<String> = fields
                .iter()
                .map(|(k, x)| format!("{}: {}", k, pretty(x)))
                .collect();
            format!("{}({})", display_ty_name(ty), parts.join(", "))
        }
        Val::Variant {
            ty,
            variant,
            payload,
        } => {
            let shown_ty = display_ty_name(ty);
            if payload.is_empty() {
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
    pub(crate) flow: Option<Flow>,
}

pub fn new_ctx(fuel: i64) -> CallCtx {
    CallCtx {
        fuel,
        depth: 0,
        stack: Vec::new(),
        flow: None,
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

fn numeric_i128(v: &Val) -> Option<i128> {
    match v {
        Val::Int(n) => Some(*n),
        Val::Fixed { value, .. } => value.as_i128(),
        _ => None,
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
    let expected = if op == "neg" { 1 } else { 2 };
    if vals.len() != expected {
        return Err(format!("int.{} expects {} arg(s)", op, expected));
    }
    let ty = vals.iter().find_map(common_operand).unwrap_or(IntType::I64);
    let a = operand_to_fixed(&vals[0], ty)?;
    let res = match op {
        "neg" => checked_neg(ty, a),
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
        other => return Err(format!("unknown int builtin '{}'", other)),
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
            ir: pkg.ir_program.as_deref(),
        }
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
        let result = (|| -> EvalResult<Val> {
            let env = Env::new();
            let value = eval_expr(value_expr, &env, self, ctx)?;
            match &decl.ty {
                Some(ty) => coerce_value_to_type(value, ty, owner),
                None => Ok(value),
            }
        })();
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
        let mut env = Env::new();
        for (i, (pname, pty)) in fn_decl.params.iter().enumerate() {
            let bound = match coerce_value_to_type(args[i].clone(), pty, owner) {
                Ok(v) => v,
                Err(e) => {
                    self.pkg = previous_pkg;
                    ctx.depth -= 1;
                    return Err(e);
                }
            };
            env.declare(pname, bound, false);
        }
        ctx.stack.push(name.to_string());
        let result = eval_stmts(&fn_decl.body, &mut env, self, ctx);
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
        self.spec_mode = true;
        self.pkg = owner;
        let okv_res = eval_expr(&ref_decl.predicate, &env, self, ctx);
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

pub fn eval_expr(e: &Expr, env: &Env, rt: &mut Runtime, ctx: &mut CallCtx) -> EvalResult<Val> {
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
        ExprKind::Bool(b) => Ok(bool_(*b)),
        ExprKind::Str(s) => Ok(str_(s)),
        ExprKind::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for x in items {
                out.push(eval_expr(x, env, rt, ctx)?);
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
            let v = eval_expr(inner, env, rt, ctx)?;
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
                for (name, v) in bindings {
                    arm_env.declare(&name, v, false);
                }
                if let Some(guard) = &arm.guard {
                    match eval_expr(guard, &arm_env, rt, ctx)? {
                        Val::Bool(true) => {}
                        Val::Bool(false) => continue,
                        _ => return Err("match guard is not Bool".to_string()),
                    }
                }
                matched = true;
                result = match &arm.body {
                    MatchBody::Expr(e) => eval_expr(e, &arm_env, rt, ctx),
                    MatchBody::Block(stmts) => eval_block_value(stmts, &arm_env, rt, ctx),
                };
                break 'arms;
            }
            if !matched {
                Err("non-exhaustive match at runtime".to_string())
            } else {
                result
            }
        }
        ExprKind::Unsupported { what } => Err(format!("{}: {}", UNSUPPORTED_CONSTRUCT, what)),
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
        let ty = rt
            .pkg
            .enum_tag(&parts[0])
            .unwrap_or_else(|| parts[0].clone());
        return Ok(Val::Variant {
            ty,
            variant: parts[1].clone(),
            payload: Vec::new(),
        });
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
        Val::Fn(_) | Val::IrFn(_) => "fn",
    }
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
    if let ExprKind::Field { base, name } = &callee.kind {
        let base_val = eval_expr(base, env, rt, ctx)?;
        return call_method(base_val, name, &args, rt, ctx);
    }
    if let ExprKind::Path(parts) = &callee.kind {
        // Receiver method: base.len(...) or base.field.method(...).
        if parts.len() >= 2 && env.has(&parts[0]) {
            let mut cur = env.get(&parts[0]).unwrap();
            for part in &parts[1..parts.len() - 1] {
                cur = match cur {
                    Val::Struct { fields, .. } => fields
                        .get(part)
                        .cloned()
                        .ok_or_else(|| format!("bad receiver chain at .{}", part))?,
                    other => {
                        return Err(format!("cannot access .{} on {}", part, val_kind(&other)))
                    }
                };
            }
            let method = parts.last().unwrap().as_str();
            return call_method(cur, method, &args, rt, ctx);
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
            if let Some(v) = builtin_module_call(owner, &method, &args, rt, ctx)? {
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
                for a in call_args {
                    match &a.name {
                        Some(key) => {
                            fields.insert(key.clone(), eval_expr(&a.e, env, rt, ctx)?);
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

fn expect_arg(args: &[Val], n: usize, what: &str) -> EvalResult<()> {
    if args.len() != n {
        Err(format!("{} expects {} arg(s), got {}", what, n, args.len()))
    } else {
        Ok(())
    }
}

fn is_valid_builtin_method(base: &Val, method: &str) -> bool {
    match base {
        Val::List(_) => matches!(
            method,
            "len"
                | "get"
                | "push"
                | "pop"
                | "map"
                | "filter"
                | "fold"
                | "any"
                | "all"
                | "sort"
                | "reverse"
                | "enumerate"
                | "zip"
                | "sort_by"
                | "concat"
                | "contains"
                | "index_of"
                | "join"
        ),
        Val::Map(_) | Val::Dict(_) => matches!(
            method,
            "len"
                | "get"
                | "insert"
                | "remove"
                | "keys"
                | "values"
                | "entries"
                | "contains_key"
                | "contains"
        ),
        Val::Set(_) => matches!(
            method,
            "len" | "insert" | "remove" | "contains" | "union" | "intersect" | "difference"
        ),
        Val::Str(_) => matches!(
            method,
            "len"
                | "get"
                | "trim"
                | "trim_indent"
                | "lower"
                | "upper"
                | "chars"
                | "parse_int"
                | "parse_decimal"
                | "split"
                | "starts_with"
                | "ends_with"
                | "contains"
                | "replace"
                | "slice"
                | "to_ascii"
                | "to_utf8"
                | "to_utf16"
                | "to_utf32"
                | "to_bytes"
                | "to_bytes_le"
                | "to_bytes_be"
        ),
        Val::Fixed { .. } => method.starts_with("to_") || method.starts_with("try_to_"),
        Val::Variant { ty, .. } if ty == "Option" => {
            matches!(
                method,
                "is_some" | "is_none" | "unwrap_or" | "map" | "and_then"
            )
        }
        Val::Variant { ty, .. } if ty == "Result" => matches!(
            method,
            "is_ok" | "is_err" | "unwrap_or" | "map" | "map_err" | "and_then"
        ),
        _ => false,
    }
}

fn is_implemented_builtin_method(base: &Val, method: &str) -> bool {
    match base {
        Val::List(_) => matches!(
            method,
            "len"
                | "get"
                | "push"
                | "pop"
                | "map"
                | "filter"
                | "fold"
                | "any"
                | "all"
                | "sort"
                | "sort_by"
                | "enumerate"
                | "zip"
                | "concat"
                | "join"
                | "reverse"
                | "contains"
                | "index_of"
        ),
        Val::Map(_) | Val::Dict(_) => matches!(
            method,
            "len"
                | "get"
                | "insert"
                | "remove"
                | "keys"
                | "values"
                | "entries"
                | "contains_key"
                | "contains"
        ),
        Val::Set(_) => matches!(
            method,
            "len" | "insert" | "remove" | "contains" | "union" | "intersect" | "difference"
        ),
        Val::Str(_) => matches!(
            method,
            "len"
                | "get"
                | "contains"
                | "trim"
                | "trim_indent"
                | "lower"
                | "upper"
                | "chars"
                | "split"
                | "starts_with"
                | "ends_with"
                | "replace"
                | "slice"
                | "parse_int"
                | "to_ascii"
                | "to_utf8"
                | "to_utf16"
                | "to_utf32"
        ),
        Val::Variant { ty, .. } if ty == "Option" => {
            matches!(
                method,
                "is_some" | "is_none" | "unwrap_or" | "map" | "and_then"
            )
        }
        Val::Variant { ty, .. } if ty == "Result" => matches!(
            method,
            "is_ok" | "is_err" | "unwrap_or" | "map" | "map_err" | "and_then"
        ),
        _ => false,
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

fn trim_indent_text(value: &str) -> String {
    let mut lines: Vec<&str> = value.split('\n').collect();
    if lines.first().is_some_and(|line| line.is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    let indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            line.chars()
                .count()
                .saturating_sub(line.trim_start().chars().count())
        })
        .min()
        .unwrap_or(0);
    let out: Vec<String> = lines
        .iter()
        .map(|line| line.chars().skip(indent).collect())
        .collect();
    out.join("\n")
}

pub(crate) fn call_method(
    base: Val,
    method: &str,
    args: &[Val],
    rt: &mut Runtime,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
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
                Val::Map(entries) => Ok(map_get(&entries, &args[0], rt.ir)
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
                Val::Map(entries) => Ok(bool_(map_get(&entries, &args[0], rt.ir).is_some())),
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
                Val::Map(entries) => Ok(bool_(map_get(&entries, &args[0], rt.ir).is_some())),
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
                map_insert(&mut entries, args[0].clone(), args[1].clone(), rt.ir);
                Ok(Val::Map(entries))
            }
            Val::Dict(mut entries) => {
                expect_arg(args, 2, "insert")?;
                dict_insert(&mut entries, args[0].clone(), args[1].clone());
                Ok(Val::Dict(entries))
            }
            Val::Set(mut items) => {
                expect_arg(args, 1, "insert")?;
                set_insert(&mut items, args[0].clone(), rt.ir);
                Ok(Val::Set(items))
            }
            _ => Err("insert() expects Map, Dict, or Set".to_string()),
        },
        "remove" => match base {
            Val::Map(mut entries) => {
                expect_arg(args, 1, "remove")?;
                map_remove(&mut entries, &args[0], rt.ir);
                Ok(Val::Map(entries))
            }
            Val::Dict(mut entries) => {
                expect_arg(args, 1, "remove")?;
                dict_remove(&mut entries, &args[0]);
                Ok(Val::Dict(entries))
            }
            Val::Set(mut items) => {
                expect_arg(args, 1, "remove")?;
                set_remove(&mut items, &args[0], rt.ir);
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
                                set_insert(&mut out, item.clone(), rt.ir);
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
                    let ir = rt.ir;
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
                        let key = call_callable(&f, vec![item.clone()], rt, ctx)?;
                        keyed.push((key, item));
                    }
                    let ir = rt.ir;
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
                Val::Str(s) => Ok(str_(s.trim())),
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
                Val::Str(s) => Ok(str_(&s.to_lowercase())),
                _ => Err("lower() expects Utf8".to_string()),
            }
        }
        "upper" => {
            expect_arg(args, 0, "upper")?;
            match base {
                Val::Str(s) => Ok(str_(&s.to_uppercase())),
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
                _ => Err("slice() expects Utf8".to_string()),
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
                Val::Str(s) => match s.trim().parse::<i64>() {
                    Ok(n) => Ok(some(fixed(IntType::I64, IntValue::Signed(n as i128)))),
                    Err(_) => Ok(none()),
                },
                _ => Err("parse_int() expects Utf8".to_string()),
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
                        out.push(call_callable(&f, vec![item], rt, ctx)?);
                    }
                    Ok(Val::List(out))
                }
                Val::Variant {
                    ty,
                    variant,
                    payload,
                } if ty == "Option" && variant == "Some" && payload.len() == 1 => {
                    Ok(some(call_callable(&f, vec![payload[0].clone()], rt, ctx)?))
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
                    Ok(ok(call_callable(&f, vec![payload[0].clone()], rt, ctx)?))
                }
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
        "filter" => {
            expect_arg(args, 1, "filter")?;
            let f = match &args[0] {
                Val::Fn(_) | Val::IrFn(_) => args[0].clone(),
                _ => return Err("filter() expects a function".to_string()),
            };
            match base {
                Val::List(items) => {
                    let mut out = Vec::new();
                    for item in items {
                        match call_callable(&f, vec![item.clone()], rt, ctx)? {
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
                        acc = call_callable(&f, vec![acc, item], rt, ctx)?;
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
                        match call_callable(&f, vec![item], rt, ctx)? {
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
                    call_callable(&f, vec![payload[0].clone()], rt, ctx)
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
                    call_callable(&f, vec![payload[0].clone()], rt, ctx)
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
                } if ty == "Result" && variant == "Err" && payload.len() == 1 => {
                    Ok(err(call_callable(&f, vec![payload[0].clone()], rt, ctx)?))
                }
                other @ Val::Variant { .. } => Ok(other),
                _ => Err("map_err() expects Result".to_string()),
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

fn builtin_module_call(
    owner: &str,
    method: &str,
    args: &[Val],
    rt: &mut Runtime,
    ctx: &mut CallCtx,
) -> EvalResult<Option<Val>> {
    let val = match (owner, method) {
        ("map", "empty") => {
            expect_arg(args, 0, "map.empty")?;
            Val::Map(Vec::new())
        }
        ("set", "empty") => {
            expect_arg(args, 0, "set.empty")?;
            Val::Set(Vec::new())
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
        ("bytes", _)
        | ("decimal", _)
        | ("json", _)
        | ("ord", _)
        | ("eq", _)
        | ("expect", _)
        | ("display", _)
        | ("array", _) => {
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
            return call_method(args[0].clone(), method, &args[1..], rt, ctx).map(Some);
        }
        _ => return Ok(None),
    };
    Ok(Some(val))
}

/// Call either an AST lambda (spec/fallback path) or a compiled IR closure.
pub fn call_callable(
    f: &Val,
    args: Vec<Val>,
    rt: &mut Runtime,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    match f {
        Val::Fn(f) => call_lambda(f, args, rt, ctx),
        Val::IrFn(f) => crate::ir_interp::call_ir_fn_val(f, args, rt, ctx),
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
    let mut last = unit();
    for s in stmts {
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
                let v = eval_expr(e, env, rt, ctx)?;
                let v = match ty {
                    Some(t) => coerce_value_to_type(v, t, rt.pkg)?,
                    None => v,
                };
                env.declare(name, v.clone(), *mutable);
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
                }
                last = v;
            }
            Stmt::Assign { name, e } => {
                let v = eval_expr(e, env, rt, ctx)?;
                env.assign(name, v.clone())?;
                last = v;
            }
            Stmt::Return(e) => {
                if rt.spec_mode {
                    return Err(format!(
                        "{}: control flow is not supported in contract expressions",
                        UNSUPPORTED_CONSTRUCT
                    ));
                }
                let v = match e {
                    Some(expr) => eval_expr(expr, env, rt, ctx)?,
                    None => unit(),
                };
                return Ok(ExecResult { ret: true, v });
            }
            Stmt::Break => {
                if rt.spec_mode {
                    return Err(format!(
                        "{}: control flow is not supported in contract expressions",
                        UNSUPPORTED_CONSTRUCT
                    ));
                }
                ctx.flow = Some(Flow::Break);
                return flow_error();
            }
            Stmt::Continue => {
                if rt.spec_mode {
                    return Err(format!(
                        "{}: control flow is not supported in contract expressions",
                        UNSUPPORTED_CONSTRUCT
                    ));
                }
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
                    env.declare(var, item, false);
                    let r = eval_stmts(body, env, rt, ctx);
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
    let mut e = Env::from_parent(env);
    e.push();
    match eval_stmts(stmts, &mut e, rt, ctx) {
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
    for (k, v) in bindings {
        env.declare(k, v.clone(), false);
    }
    let prev_spec = rt.spec_mode;
    rt.spec_mode = true;
    let r_res = eval_expr(e, &env, rt, ctx);
    rt.spec_mode = prev_spec;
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
