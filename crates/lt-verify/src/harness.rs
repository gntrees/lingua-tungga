//! Native Tier 1 harness generation (design amendment A2).
//!
//! Each target harness contains the shared mulberry32 PRNG, type-directed
//! sampler, greedy shrinker and accepted-count accounting, imports the compiled
//! LT package for the input, calls the real target procedures, evaluates the
//! `requires`/`ensures` contracts, and prints one `LT_VERIFY_RESULT {...}` line
//! per obligation. `lt verify --level contracts` runs these harnesses and
//! parses those lines into the receipt.

use crate::ast::{ClauseKind, Expr, ExprKind, FnDecl, Package, Stmt, TypeExpr};
use crate::hash::seed_for;
use crate::int::{IntLit, IntType};
use crate::json::Json;
use lt_hir::{
    check_entries, check_entries_with_dependencies, BoundaryMode, DependencyResolver, FsLoader,
};
use lt_ir::IrProgram;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

mod c_target;
mod go_target;
mod py_target;
mod rs_target;
mod ts_target;

pub const RESULT_PREFIX: &str = "LT_VERIFY_RESULT ";
pub const CANDIDATE_PREFIX: &str = "LT_VERIFY_CANDIDATE ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Desc {
    Num {
        edges: Vec<i128>,
        special: bool,
        unsigned: bool,
        min: i128,
        max: i128,
    },
    Bool,
    Str,
    Unit,
    Option(Box<DescNode>),
    Result(Box<DescNode>, Box<DescNode>),
    List(Box<DescNode>),
    Map(Box<DescNode>, Box<DescNode>),
    Dict(Box<DescNode>),
    Set(Box<DescNode>),
    Struct {
        name: String,
        module_name: String,
        module_id: usize,
        is_api: bool,
        is_export: bool,
        fields: Vec<(String, DescNode)>,
        /// Target type arguments of a monomorphized generic instantiation.
        type_args: Vec<String>,
    },
    Enum {
        name: String,
        /// Runtime/value identity qualified by the declaring module
        /// (`<module-key>::<Enum>`), so same-named enums from different
        /// modules do not share ordering or equality metadata.
        qualified_name: String,
        module_name: String,
        module_id: usize,
        is_api: bool,
        is_export: bool,
        variants: Vec<(String, Vec<DescNode>)>,
        /// Target type arguments of a monomorphized generic instantiation.
        type_args: Vec<String>,
    },
    /// Cutoff marker for recursive type expansion. Never sampled directly:
    /// enclosing containers treat it as an empty/None base case.
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescNode {
    pub desc: Desc,
    pub ty: lt_hir::Ty,
    /// Exact target type spelling in the declaring module context.
    pub target_ty: String,
    pub module_id: usize,
}

#[derive(Debug, Clone)]
pub struct ParamSpec {
    pub name: String,
    /// Resolved (refinement-erased) scalar/composite type display name.
    pub base_type: String,
    pub node: DescNode,
    pub refine_pred: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct ClauseSpec {
    pub id: String,
    pub expr: Expr,
}

#[derive(Debug, Clone)]
pub struct ProcSpec {
    pub qual: String,
    pub seed: u32,
    pub api: bool,
    pub params: Vec<ParamSpec>,
    pub ret_type: Option<String>,
    pub ret_node: DescNode,
    pub requires: Vec<ClauseSpec>,
    pub guard_clauses: Vec<ClauseSpec>,
    pub ensures: Vec<ClauseSpec>,
    pub assumption_count: usize,
    pub module_id: usize,
    pub fn_index: usize,
    pub module_name: String,
    pub fn_name: String,
    pub target_symbol: String,
    pub target_import: String,
}

#[derive(Debug, Clone)]
pub struct HarnessSpec {
    pub target: String,
    pub file: String,
    pub attempts: u64,
    pub min_accepted: u64,
    pub procs: Vec<ProcSpec>,
    pub supported_ids: Vec<String>,
    pub skipped_ids: Vec<String>,
    /// Module imports needed by this harness's type descriptors:
    /// `(module id, target import path)`.
    pub module_imports: Vec<(usize, String)>,
}

pub struct RenderedHarness {
    pub content: String,
    pub supported_ids: BTreeSet<String>,
    pub skipped_ids: BTreeSet<String>,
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

fn scalar_kind(name: &str) -> Option<ScalarKind> {
    if let Some(ft) = IntType::from_name(name) {
        return Some(ScalarKind::Fixed(ft));
    }
    match name {
        "Int" | "Z" | "Nat" => Some(ScalarKind::Int),
        "Bool" => Some(ScalarKind::Bool),
        "Utf8" | "Str" | "Ascii" => Some(ScalarKind::Str),
        "Unit" => Some(ScalarKind::Unit),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScalarKind {
    Fixed(IntType),
    Int,
    Bool,
    Str,
    Unit,
}

fn ty_supported_ast(ty: &TypeExpr, pkg: &Package, depth: usize) -> bool {
    if depth > 8 {
        return false;
    }
    let base = base_type(ty, pkg);
    if scalar_kind(&base.name).is_some() {
        return true;
    }
    match base.name.as_str() {
        "Option" | "List" | "Dict" | "Set" if base.args.len() == 1 => {
            ty_supported_ast(&base.args[0], pkg, depth + 1)
        }
        "Map" if base.args.len() == 2 => {
            ty_supported_ast(&base.args[0], pkg, depth + 1)
                && ty_supported_ast(&base.args[1], pkg, depth + 1)
        }
        "Result" if base.args.len() == 2 => {
            ty_supported_ast(&base.args[0], pkg, depth + 1)
                && ty_supported_ast(&base.args[1], pkg, depth + 1)
        }
        _ => {
            if let Some(st) = pkg.find_struct(&base.name) {
                if st.generic {
                    return false;
                }
                st.fields
                    .iter()
                    .all(|(_, fty)| ty_supported_ast(fty, pkg, depth + 1))
            } else if let Some(en) = pkg.find_enum(&base.name) {
                if en.generic {
                    return false;
                }
                en.variants.iter().all(|(_, payload)| {
                    payload
                        .iter()
                        .all(|pty| ty_supported_ast(pty, pkg, depth + 1))
                })
            } else {
                false
            }
        }
    }
}

pub fn type_supported(_target: &str, ty: &TypeExpr, pkg: &Package) -> bool {
    ty_supported_ast(ty, pkg, 0)
}

/// Compile-time target spelling for `ty` evaluated in a module context that
/// never matches a real declaration. Every user named type is therefore
/// qualified absolutely (`m<id>.Name` for TS/Py/Go, `crate::pkg::Name` for
/// Rust, and the package-mangled name for C), which keeps generated harness
/// conversion code independent of the caller module's local import aliases.
fn target_type_string(
    target: &str,
    ir: &IrProgram,
    module: &lt_ir::IrModule,
    ty: &lt_hir::Ty,
) -> Option<String> {
    let mut fake = module.clone();
    fake.id = usize::MAX - 7;
    fake.name.clear();
    Some(match target {
        "ts" => lt_emit_ts::native_contract_type(ir, &fake, ty),
        "py" => lt_emit_py::native_contract_type(ir, &fake, ty),
        "go" => lt_emit_go::native_contract_type(ir, &fake, ty),
        "c" => lt_emit_c::native_contract_type(ir, &fake, ty),
        "rs" => lt_emit_rs::native_contract_type(ir, &fake, ty),
        _ => return None,
    })
}

const MAX_TYPE_DEPTH: usize = 8;

fn module_by_id(ir: &IrProgram, id: usize) -> Option<&lt_ir::IrModule> {
    ir.modules
        .iter()
        .find(|m| m.id == id)
        .or_else(|| ir.modules.get(id))
}

/// Mirror the frontend package key for an IR module: package names are unique
/// per dependency, but duplicate module names get a `#<index>` suffix.
fn ir_module_key(ir: &IrProgram, module: &lt_ir::IrModule) -> String {
    if ir.modules.iter().filter(|m| m.name == module.name).count() > 1 {
        let index = ir
            .modules
            .iter()
            .position(|m| m.id == module.id)
            .unwrap_or(module.id);
        format!("{}#{}", module.name, index)
    } else {
        module.name.clone()
    }
}

fn type_module_id(ty: &lt_hir::Ty, fallback: &lt_ir::IrModule) -> usize {
    match ty {
        lt_hir::Ty::Named(name, _) => name.module,
        _ => fallback.id,
    }
}

fn is_unsafe_stop(desc: &Desc) -> bool {
    matches!(desc, Desc::Stop)
}

fn contains_unsafe_stop(desc: &Desc) -> bool {
    match desc {
        Desc::Stop => true,
        Desc::Option(inner) | Desc::List(inner) | Desc::Dict(inner) | Desc::Set(inner) => {
            // A container directly wrapping Stop is safe: sampling forces its
            // empty/None base case instead of invoking the cutoff child.
            !is_unsafe_stop(&inner.desc) && contains_unsafe_stop(&inner.desc)
        }
        Desc::Result(ok, err) | Desc::Map(ok, err) => {
            (!is_unsafe_stop(&ok.desc) && contains_unsafe_stop(&ok.desc))
                || (!is_unsafe_stop(&err.desc) && contains_unsafe_stop(&err.desc))
        }
        Desc::Struct { fields, .. } => fields.iter().any(|(_, f)| contains_unsafe_stop(&f.desc)),
        Desc::Enum { variants, .. } => variants.iter().any(|(_, ps)| {
            ps.iter()
                .any(|p| !is_unsafe_stop(&p.desc) && contains_unsafe_stop(&p.desc))
        }),
        Desc::Num { .. } | Desc::Bool | Desc::Str | Desc::Unit => false,
    }
}

fn has_unresolved_generic(ty: &lt_hir::Ty) -> bool {
    match ty {
        lt_hir::Ty::Generic(_) | lt_hir::Ty::Var(_) | lt_hir::Ty::Error => true,
        lt_hir::Ty::List(inner)
        | lt_hir::Ty::Set(inner)
        | lt_hir::Ty::Option(inner)
        | lt_hir::Ty::Dict(inner) => has_unresolved_generic(inner),
        lt_hir::Ty::Map(key, value) | lt_hir::Ty::Result(key, value) => {
            has_unresolved_generic(key) || has_unresolved_generic(value)
        }
        lt_hir::Ty::Array(inner, _) => has_unresolved_generic(inner),
        lt_hir::Ty::Fn(params, ret) | lt_hir::Ty::FnPtr(params, ret) => {
            params.iter().any(has_unresolved_generic) || has_unresolved_generic(ret)
        }
        lt_hir::Ty::Named(_, args) => args.iter().any(has_unresolved_generic),
        _ => false,
    }
}

fn num_desc_from_ft(ft: IntType) -> Desc {
    if ft == IntType::I64 {
        return Desc::Num {
            edges: vec![-10, -5, -1, 0, 1, 2, 3, 5, 10, 255],
            special: true,
            unsigned: false,
            min: i64::MIN as i128,
            max: i64::MAX as i128,
        };
    }
    let base_edges: Vec<i128> = if ft.is_signed() {
        vec![-10, -5, -1, 0, 1, 2, 3, 5, 10, 127]
    } else {
        vec![0, 1, 2, 3, 5, 10, 20, 255]
    };
    let mut edges: Vec<i128> = base_edges
        .into_iter()
        .filter(|v| ft.contains_i128(*v))
        .collect();
    if let Some((mn, mx)) = ft.symbolic_bounds() {
        if ft.bits() <= 32 {
            if !edges.contains(&mn) {
                edges.push(mn);
            }
            if !edges.contains(&mx) {
                edges.push(mx);
            }
        }
    }
    if edges.is_empty() {
        edges.push(0);
    }
    let (mn, mx) = if ft.is_signed() {
        (ft.min_i128(), ft.max_i128().unwrap_or(i128::MAX))
    } else {
        (0, ft.max_i128().unwrap_or(i128::MAX))
    };
    Desc::Num {
        edges,
        special: false,
        unsigned: !ft.is_signed(),
        min: mn,
        max: mx,
    }
}

fn desc_from_ty(
    target: &str,
    ir: &IrProgram,
    module: &lt_ir::IrModule,
    ty: &lt_hir::Ty,
    depth: usize,
) -> Result<DescNode, String> {
    let target_ty = target_type_string(target, ir, module, ty)
        .ok_or_else(|| format!("unknown target {}", target))?;
    let module_id = type_module_id(ty, module);
    let desc = match ty {
        lt_hir::Ty::Int => Desc::Num {
            edges: vec![-10, -5, -1, 0, 1, 2, 3, 5, 10, 255],
            special: true,
            unsigned: false,
            min: i64::MIN as i128,
            max: i64::MAX as i128,
        },
        lt_hir::Ty::Fixed(ft) => {
            let int_ty = IntType::from_name(ft.name())
                .ok_or_else(|| format!("unsupported fixed integer {}", ft.name()))?;
            num_desc_from_ft(int_ty)
        }
        lt_hir::Ty::Bool => Desc::Bool,
        lt_hir::Ty::Str | lt_hir::Ty::Text(lt_hir::TextType::Utf8) => Desc::Str,
        lt_hir::Ty::Text(lt_hir::TextType::Ascii) => Desc::Str,
        lt_hir::Ty::Unit => Desc::Unit,
        lt_hir::Ty::Option(inner) => {
            let child = desc_from_ty(target, ir, module, inner, depth + 1)?;
            Desc::Option(Box::new(child))
        }
        lt_hir::Ty::Result(ok, err) => {
            let ok_node = desc_from_ty(target, ir, module, ok, depth + 1)?;
            let err_node = desc_from_ty(target, ir, module, err, depth + 1)?;
            Desc::Result(Box::new(ok_node), Box::new(err_node))
        }
        lt_hir::Ty::List(inner) => {
            let child = desc_from_ty(target, ir, module, inner, depth + 1)?;
            Desc::List(Box::new(child))
        }
        lt_hir::Ty::Map(key, value) => {
            let key_node = desc_from_ty(target, ir, module, key, depth + 1)?;
            let value_node = desc_from_ty(target, ir, module, value, depth + 1)?;
            Desc::Map(Box::new(key_node), Box::new(value_node))
        }
        lt_hir::Ty::Dict(value) => {
            let value_node = desc_from_ty(target, ir, module, value, depth + 1)?;
            Desc::Dict(Box::new(value_node))
        }
        lt_hir::Ty::Set(inner) => {
            let item_node = desc_from_ty(target, ir, module, inner, depth + 1)?;
            Desc::Set(Box::new(item_node))
        }
        lt_hir::Ty::Named(name, args) => {
            if name.name == "NumError" || name.name == "Rounding" {
                let (variants, module_name) = if name.name == "NumError" {
                    (
                        vec![
                            "DivisionByZero".to_string(),
                            "Overflow".to_string(),
                            "ScaleOverflow".to_string(),
                            "NonTerminating".to_string(),
                        ],
                        "value".to_string(),
                    )
                } else {
                    (
                        vec![
                            "HalfEven".to_string(),
                            "HalfUp".to_string(),
                            "Trunc".to_string(),
                            "Floor".to_string(),
                            "Ceil".to_string(),
                        ],
                        "value".to_string(),
                    )
                };
                Desc::Enum {
                    name: name.name.clone(),
                    qualified_name: format!("value::{}", name.name),
                    module_name,
                    module_id: module.id,
                    is_api: false,
                    is_export: false,
                    variants: variants.into_iter().map(|v| (v, Vec::new())).collect(),
                    type_args: Vec::new(),
                }
            } else {
                if depth >= MAX_TYPE_DEPTH {
                    return Ok(DescNode {
                        desc: Desc::Stop,
                        ty: ty.clone(),
                        target_ty,
                        module_id,
                    });
                }
                if args.iter().any(has_unresolved_generic) {
                    return Err(format!(
                        "unsupported unresolved generic named type {}",
                        name.name
                    ));
                }
                let decl_module = module_by_id(ir, name.module)
                    .ok_or_else(|| format!("unknown module for named type {}", name.name))?;
                let type_args: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        target_type_string(target, ir, decl_module, arg)
                            .ok_or_else(|| format!("unknown target {}", target))
                    })
                    .collect::<Result<_, _>>()?;
                if let Some(st) = decl_module.structs.iter().find(|s| s.name == name.name) {
                    if st.generics.len() != args.len() {
                        return Err(format!(
                            "unsupported generic struct {} with {} arguments",
                            st.name,
                            args.len()
                        ));
                    }
                    let subst: HashMap<String, lt_hir::Ty> = st
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    let mut fields = Vec::new();
                    for field in &st.fields {
                        let field_ty = lt_hir::types::substitute(&field.ty, &subst);
                        let child = desc_from_ty(target, ir, decl_module, &field_ty, depth + 1)?;
                        if child.desc == Desc::Stop {
                            return Err(format!(
                                "unsupported recursive struct {} at bounded depth",
                                st.name
                            ));
                        }
                        fields.push((field.name.clone(), child));
                    }
                    Desc::Struct {
                        name: st.name.clone(),
                        module_name: decl_module.name.clone(),
                        module_id: decl_module.id,
                        is_api: st.is_api,
                        is_export: st.is_export,
                        fields,
                        type_args,
                    }
                } else if let Some(en) = decl_module.enums.iter().find(|e| e.name == name.name) {
                    if en.generics.len() != args.len() {
                        return Err(format!(
                            "unsupported generic enum {} with {} arguments",
                            en.name,
                            args.len()
                        ));
                    }
                    let subst: HashMap<String, lt_hir::Ty> = en
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    let mut variants = Vec::new();
                    for variant in &en.variants {
                        let mut payload = Vec::new();
                        let mut usable = true;
                        for pty in &variant.payload {
                            let pty = lt_hir::types::substitute(pty, &subst);
                            let child = desc_from_ty(target, ir, decl_module, &pty, depth + 1)?;
                            if child.desc == Desc::Stop {
                                usable = false;
                                break;
                            }
                            payload.push(child);
                        }
                        if usable {
                            variants.push((variant.name.clone(), payload));
                        }
                    }
                    if variants.is_empty() {
                        return Err(format!(
                            "unsupported recursive enum {} without a base variant",
                            en.name
                        ));
                    }
                    Desc::Enum {
                        name: en.name.clone(),
                        qualified_name: format!("{}::{}", ir_module_key(ir, decl_module), en.name),
                        module_name: decl_module.name.clone(),
                        module_id: decl_module.id,
                        is_api: en.is_api,
                        is_export: en.is_export,
                        variants,
                        type_args,
                    }
                } else {
                    return Err(format!("unsupported named type {}", name.name));
                }
            }
        }
        other => return Err(format!("unsupported native parameter type {other}")),
    };
    if contains_unsafe_stop(&desc) {
        return Err("unsupported recursive type at bounded depth".to_string());
    }
    Ok(DescNode {
        desc,
        ty: ty.clone(),
        target_ty,
        module_id,
    })
}

// Method arities and helper support come from the shared verifier catalog.
fn collection_method_arity(method: &str) -> Option<&'static [usize]> {
    crate::support::method_arity(method)
}

fn coll_method_args_supported(
    e: &Expr,
    names: &BTreeSet<String>,
    pkg: &Package,
    call_depth: usize,
) -> bool {
    match &e.kind {
        ExprKind::Call { callee, args } => {
            let method = match &callee.kind {
                ExprKind::Field { base, name } => {
                    if !expr_supported_depth(base, names, pkg, call_depth) {
                        return false;
                    }
                    name.as_str()
                }
                ExprKind::Path(parts) if parts.len() >= 2 => {
                    if matches!(parts[0].as_str(), "map" | "set" | "dict" | "list")
                        && parts.len() == 2
                    {
                        return false;
                    }
                    let base = Expr {
                        kind: ExprKind::Path(parts[..parts.len() - 1].to_vec()),
                        line: callee.line,
                    };
                    if !expr_supported_depth(&base, names, pkg, call_depth) {
                        return false;
                    }
                    parts.last().map(|s| s.as_str()).unwrap_or("")
                }
                _ => return false,
            };
            let Some(arities) = collection_method_arity(method) else {
                return false;
            };
            arities.contains(&args.len())
                && args
                    .iter()
                    .all(|a| expr_supported_depth(&a.e, names, pkg, call_depth))
        }
        _ => false,
    }
}

fn struct_fields_for_path(parts: &[String], pkg: &Package) -> Option<(String, Vec<String>)> {
    let full = parts.join(".");
    if full == "Entry" {
        return Some((
            "Entry".to_string(),
            vec!["key".to_string(), "value".to_string()],
        ));
    }
    pkg.find_struct(&full).map(|st| {
        (
            st.name.clone(),
            st.fields.iter().map(|(fname, _)| fname.clone()).collect(),
        )
    })
}

/// Resolve an enum variant path into `(qualified identity, local enum name,
/// variant name)`. The qualified identity matches descriptor/LVal enum names
/// and keeps same-named enums from different modules distinct.
fn enum_variant_for_path(parts: &[String], pkg: &Package) -> Option<(String, String, String)> {
    if parts.len() < 2 {
        return None;
    }
    let variant = parts.last()?.clone();
    let prefix = parts[..parts.len() - 1].join(".");
    if prefix == "NumError"
        && matches!(
            variant.as_str(),
            "DivisionByZero" | "Overflow" | "ScaleOverflow" | "NonTerminating"
        )
    {
        return Some((
            "value::NumError".to_string(),
            "NumError".to_string(),
            variant,
        ));
    }
    if prefix == "Rounding"
        && matches!(
            variant.as_str(),
            "HalfEven" | "HalfUp" | "Trunc" | "Floor" | "Ceil"
        )
    {
        return Some((
            "value::Rounding".to_string(),
            "Rounding".to_string(),
            variant,
        ));
    }
    if prefix == "Option" && matches!(variant.as_str(), "Some" | "None") {
        return Some(("Option".to_string(), "Option".to_string(), variant));
    }
    if prefix == "Result" && matches!(variant.as_str(), "Ok" | "Err") {
        return Some(("Result".to_string(), "Result".to_string(), variant));
    }
    let (owner, en) = pkg.find_enum_owner(&prefix)?;
    if en.variants.iter().any(|(v, _)| v == &variant) {
        Some((owner.canonical_name(&en.name), en.name.clone(), variant))
    } else {
        None
    }
}

fn call_args_match_fields(args: &[crate::ast::CallArg], fields: &[String]) -> bool {
    let mut used = BTreeSet::new();
    let mut positional = 0usize;
    for arg in args {
        match &arg.name {
            Some(name) => {
                if !fields.iter().any(|f| f == name) || !used.insert(name.clone()) {
                    return false;
                }
            }
            None => positional += 1,
        }
    }
    if positional > 0 {
        positional == fields.len() && used.is_empty()
    } else {
        used.len() == fields.len()
    }
}

fn pattern_supported(p: &crate::ast::Pattern) -> bool {
    match p {
        crate::ast::Pattern::Wildcard | crate::ast::Pattern::NoneLit => true,
        crate::ast::Pattern::Literal(expr) => matches!(
            expr.kind,
            crate::ast::ExprKind::Bool(_)
                | crate::ast::ExprKind::Str(_)
                | crate::ast::ExprKind::Num(_)
                | crate::ast::ExprKind::Un { .. }
        ),
        crate::ast::Pattern::Struct { fields, .. } => {
            fields.iter().all(|(_, inner)| pattern_supported(inner))
        }
        crate::ast::Pattern::Or(alts) => alts.iter().all(pattern_supported),
        crate::ast::Pattern::Variant { args, .. } => args.iter().all(pattern_supported),
    }
}

fn pattern_bindings(p: &crate::ast::Pattern, out: &mut BTreeSet<String>) {
    match p {
        crate::ast::Pattern::Wildcard
        | crate::ast::Pattern::NoneLit
        | crate::ast::Pattern::Literal(_) => {}
        crate::ast::Pattern::Struct { fields, .. } => {
            for (_, inner) in fields {
                pattern_bindings(inner, out);
            }
        }
        crate::ast::Pattern::Or(alts) => {
            for alt in alts {
                pattern_bindings(alt, out);
            }
        }
        crate::ast::Pattern::Variant { path, args } => {
            if args.is_empty() && path.len() == 1 {
                out.insert(path[0].clone());
            }
            for arg in args {
                pattern_bindings(arg, out);
            }
        }
    }
}

fn block_expr_supported(
    stmts: &[crate::ast::Stmt],
    names: &BTreeSet<String>,
    pkg: &Package,
    call_depth: usize,
) -> bool {
    if stmts.is_empty() {
        return false;
    }
    let mut current = names.clone();
    for (index, stmt) in stmts.iter().enumerate() {
        let last = index + 1 == stmts.len();
        match stmt {
            crate::ast::Stmt::Let { name, e, .. } => {
                if !expr_supported_depth(e, &current, pkg, call_depth) {
                    return false;
                }
                current.insert(name.clone());
                if last {
                    return false;
                }
            }
            crate::ast::Stmt::Assign { name, e } => {
                if !expr_supported_depth(e, &current, pkg, call_depth) {
                    return false;
                }
                current.insert(name.clone());
                if last {
                    return false;
                }
            }
            crate::ast::Stmt::Expr(e) => {
                if !expr_supported_depth(e, &current, pkg, call_depth) {
                    return false;
                }
                if !last {
                    return false;
                }
            }
            crate::ast::Stmt::If {
                cond,
                then_body,
                else_body,
            } => {
                if !expr_supported_depth(cond, &current, pkg, call_depth) {
                    return false;
                }
                let Some(else_body) = else_body else {
                    return false;
                };
                if last {
                    if !block_expr_supported(then_body, &current, pkg, call_depth)
                        || !block_expr_supported(else_body, &current, pkg, call_depth)
                    {
                        return false;
                    }
                } else {
                    let rest = &stmts[index + 1..];
                    let mut then_all = then_body.clone();
                    then_all.extend_from_slice(rest);
                    let mut else_all = else_body.clone();
                    else_all.extend_from_slice(rest);
                    return block_expr_supported(&then_all, &current, pkg, call_depth)
                        && block_expr_supported(&else_all, &current, pkg, call_depth);
                }
            }
            _ => return false,
        }
    }
    true
}

fn helper_body_supported(
    owner: &Package,
    fn_decl: &FnDecl,
    _names: &BTreeSet<String>,
    call_depth: usize,
) -> bool {
    if call_depth >= 4 || fn_decl.generic {
        return false;
    }
    let mut body_names = BTreeSet::new();
    for (p, _) in &fn_decl.params {
        body_names.insert(p.clone());
    }
    // Locals inside the helper are added by block_expr_supported.
    match fn_decl.body.as_slice() {
        [crate::ast::Stmt::Expr(e)] => expr_supported_depth(e, &body_names, owner, call_depth + 1),
        [crate::ast::Stmt::Return(Some(e))] => {
            expr_supported_depth(e, &body_names, owner, call_depth + 1)
        }
        body => block_expr_supported(body, &body_names, owner, call_depth + 1),
    }
}

fn utf8_parse_path(pkg: &Package, parts: &[String]) -> bool {
    crate::support::resolve_std_helper(pkg, parts)
        .is_some_and(|h| h.std_package == "utf8" && h.item == "parse")
}

/// Context validation for helpers whose result type is contextual (currently
/// `utf8.parse`). Contracts that cannot preserve a fixed-width target at the
/// harness seam are skipped instead of running unchecked semantics.
fn block_context_supported(
    stmts: &[crate::ast::Stmt],
    pkg: &Package,
    expected: Option<&TypeExpr>,
    depth: usize,
) -> bool {
    if depth > 8 {
        return false;
    }
    for (idx, stmt) in stmts.iter().enumerate() {
        let last = idx + 1 == stmts.len();
        let ok = match stmt {
            crate::ast::Stmt::Let { ty, e, .. } => {
                expr_context_supported(e, pkg, ty.as_ref(), depth)
            }
            crate::ast::Stmt::Assign { e, .. } => expr_context_supported(e, pkg, None, depth),
            crate::ast::Stmt::Expr(e) => {
                let stmt_expected = if last { expected } else { None };
                expr_context_supported(e, pkg, stmt_expected, depth)
            }
            crate::ast::Stmt::Return(Some(e)) => expr_context_supported(e, pkg, expected, depth),
            crate::ast::Stmt::Return(None) => true,
            crate::ast::Stmt::If {
                cond,
                then_body,
                else_body,
            } => {
                let branch_expected = if last { expected } else { None };
                expr_context_supported(cond, pkg, None, depth)
                    && block_context_supported(then_body, pkg, branch_expected, depth)
                    && else_body
                        .as_ref()
                        .is_none_or(|els| block_context_supported(els, pkg, branch_expected, depth))
            }
            _ => true,
        };
        if !ok {
            return false;
        }
    }
    true
}

fn expr_context_supported(
    e: &Expr,
    pkg: &Package,
    expected: Option<&TypeExpr>,
    depth: usize,
) -> bool {
    if depth > 8 {
        return false;
    }
    match &e.kind {
        ExprKind::Call { callee, args } => {
            if let ExprKind::Field { base, name } = &callee.kind {
                if name == "parse" && args.is_empty() && fixed_parse_target(expected, pkg).is_none()
                {
                    return false;
                }
                return expr_context_supported(base, pkg, None, depth)
                    && args
                        .iter()
                        .all(|arg| expr_context_supported(&arg.e, pkg, None, depth));
            }
            if let ExprKind::Path(parts) = &callee.kind {
                let receiver_parse = parts.len() >= 2
                    && parts.last().is_some_and(|p| p == "parse")
                    && args.is_empty();
                if (utf8_parse_path(pkg, parts) || receiver_parse)
                    && fixed_parse_target(expected, pkg).is_none()
                {
                    return false;
                }
                if parts.len() == 1
                    && args.len() == 1
                    && matches!(parts[0].as_str(), "Some" | "Ok" | "Err")
                {
                    let inner = constructor_inner_expected(expected, &parts[0]);
                    return expr_context_supported(&args[0].e, pkg, inner.as_ref(), depth);
                }
                let full = parts.join(".");
                if let Some((owner, fn_decl)) = pkg.find_fn_owner(&full) {
                    if !fn_decl.generic && fn_decl.params.len() == args.len() {
                        let args_ok =
                            fn_decl
                                .params
                                .iter()
                                .zip(args.iter())
                                .all(|((_, pty), arg)| {
                                    expr_context_supported(&arg.e, pkg, Some(pty), depth + 1)
                                });
                        if !args_ok {
                            return false;
                        }
                        return match fn_decl.body.as_slice() {
                            [crate::ast::Stmt::Expr(body)] => {
                                expr_context_supported(body, owner, fn_decl.ret.as_ref(), depth + 1)
                            }
                            [crate::ast::Stmt::Return(Some(body))] => {
                                expr_context_supported(body, owner, fn_decl.ret.as_ref(), depth + 1)
                            }
                            body => block_context_supported(
                                body,
                                owner,
                                fn_decl.ret.as_ref(),
                                depth + 1,
                            ),
                        };
                    }
                }
                return args
                    .iter()
                    .all(|arg| expr_context_supported(&arg.e, pkg, None, depth));
            }
            expr_context_supported(callee, pkg, None, depth)
                && args
                    .iter()
                    .all(|arg| expr_context_supported(&arg.e, pkg, None, depth))
        }
        ExprKind::Match { scrutinee, arms } => {
            expr_context_supported(scrutinee, pkg, None, depth)
                && arms.iter().all(|arm| {
                    arm.guard
                        .as_ref()
                        .is_none_or(|g| expr_context_supported(g, pkg, None, depth))
                        && match &arm.body {
                            crate::ast::MatchBody::Expr(body) => {
                                expr_context_supported(body, pkg, expected, depth)
                            }
                            crate::ast::MatchBody::Block(body) => {
                                block_context_supported(body, pkg, expected, depth)
                            }
                        }
                })
        }
        ExprKind::If {
            cond,
            then_body,
            else_body,
        } => {
            expr_context_supported(cond, pkg, None, depth)
                && block_context_supported(then_body, pkg, expected, depth)
                && else_body
                    .as_ref()
                    .is_none_or(|els| block_context_supported(els, pkg, expected, depth))
        }
        ExprKind::Un { e, .. } | ExprKind::Try(e) | ExprKind::Field { base: e, .. } => {
            expr_context_supported(e, pkg, None, depth)
        }
        ExprKind::Bin { l, r, .. } => {
            expr_context_supported(l, pkg, None, depth)
                && expr_context_supported(r, pkg, None, depth)
        }
        ExprKind::Index { base, index } => {
            expr_context_supported(base, pkg, None, depth)
                && expr_context_supported(index, pkg, None, depth)
        }
        ExprKind::List(items) => {
            let inner = list_element_expected(expected);
            items
                .iter()
                .all(|item| expr_context_supported(item, pkg, inner, depth))
        }
        ExprKind::Map(entries) | ExprKind::Dict(entries) => entries.iter().all(|(k, v)| {
            expr_context_supported(k, pkg, None, depth)
                && expr_context_supported(v, pkg, None, depth)
        }),
        ExprKind::Record(fields) => fields
            .iter()
            .all(|(_, value)| expr_context_supported(value, pkg, None, depth)),
        ExprKind::Lambda { body, .. } => match body {
            crate::ast::LambdaBody::Expr(body) => expr_context_supported(body, pkg, None, depth),
            crate::ast::LambdaBody::Block(body) => block_context_supported(body, pkg, None, depth),
        },
        _ => true,
    }
}

fn expr_supported(e: &Expr, names: &BTreeSet<String>, pkg: &Package) -> bool {
    expr_supported_depth(e, names, pkg, 0)
}

fn expr_supported_depth(
    e: &Expr,
    names: &BTreeSet<String>,
    pkg: &Package,
    call_depth: usize,
) -> bool {
    match &e.kind {
        ExprKind::Num(_) | ExprKind::Bool(_) | ExprKind::Str(_) => true,
        ExprKind::Try(inner) => expr_supported_depth(inner, names, pkg, call_depth),
        ExprKind::Lambda { params, body } => {
            let mut inner = names.clone();
            for p in params {
                inner.insert(p.clone());
            }
            match body {
                crate::ast::LambdaBody::Expr(e) => expr_supported_depth(e, &inner, pkg, call_depth),
                crate::ast::LambdaBody::Block(stmts) => {
                    block_expr_supported(stmts, &inner, pkg, call_depth)
                }
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            expr_supported_depth(scrutinee, names, pkg, call_depth)
                && arms.iter().all(|arm| {
                    if !pattern_supported(&arm.pattern) {
                        return false;
                    }
                    let mut arm_names = names.clone();
                    pattern_bindings(&arm.pattern, &mut arm_names);
                    arm.guard
                        .as_ref()
                        .map(|g| expr_supported_depth(g, &arm_names, pkg, call_depth))
                        .unwrap_or(true)
                        && match &arm.body {
                            crate::ast::MatchBody::Expr(b) => {
                                expr_supported_depth(b, &arm_names, pkg, call_depth)
                            }
                            crate::ast::MatchBody::Block(stmts) => {
                                block_expr_supported(stmts, &arm_names, pkg, call_depth)
                            }
                        }
                })
        }
        ExprKind::Path(parts) => {
            if !parts.is_empty() && names.contains(&parts[0]) {
                return true;
            }
            if parts.len() == 1 {
                if parts[0] == "None" {
                    return true;
                }
                if let Some(b) = pkg.find_binding(&parts[0]) {
                    if let Some(v) = &b.value {
                        return const_expr_value(v, pkg).is_some();
                    }
                }
                return false;
            }
            if let Some((enum_identity, enum_name, variant)) = enum_variant_for_path(parts, pkg) {
                if matches!(enum_name.as_str(), "NumError" | "Rounding") {
                    return true;
                }
                if let Some((_, en)) = pkg.find_enum_owner(&enum_identity) {
                    return en
                        .variants
                        .iter()
                        .any(|(v, p)| v == &variant && p.is_empty());
                }
            }
            false
        }
        ExprKind::Un { op, e } => {
            matches!(op.as_str(), "-" | "!") && expr_supported_depth(e, names, pkg, call_depth)
        }
        ExprKind::Bin { op, l, r } => {
            matches!(
                op.as_str(),
                "+" | "-" | "*" | "/" | "%" | "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||"
            ) && expr_supported_depth(l, names, pkg, call_depth)
                && expr_supported_depth(r, names, pkg, call_depth)
        }
        ExprKind::Call { callee, args } => {
            if let ExprKind::Field { base: _, name } = &callee.kind {
                if collection_method_arity(name).is_some() {
                    return coll_method_args_supported(e, names, pkg, call_depth);
                }
                return false;
            }
            if let ExprKind::Path(parts) = &callee.kind {
                if parts.len() == 2
                    && matches!(parts[0].as_str(), "map" | "set")
                    && parts[1] == "empty"
                    && args.is_empty()
                {
                    return true;
                }
                if parts.len() == 2 && parts[0] == "map" && parts[1] == "from" && args.len() == 1 {
                    return expr_supported_depth(&args[0].e, names, pkg, call_depth);
                }
                if let Some(helper) = crate::support::resolve_std_helper(pkg, parts) {
                    if helper.arity == args.len()
                        && !helper.host_only
                        && args
                            .iter()
                            .all(|a| expr_supported_depth(&a.e, names, pkg, call_depth))
                    {
                        return true;
                    }
                }
                if parts.len() >= 2
                    && (names.contains(&parts[0]) || pkg.find_binding(&parts[0]).is_some())
                    && collection_method_arity(parts.last().map(|s| s.as_str()).unwrap_or(""))
                        .is_some()
                {
                    return coll_method_args_supported(e, names, pkg, call_depth);
                }
                // `Some`/`Ok`/`Err` constructors.
                if parts.len() == 1
                    && matches!(
                        parts.last().map(|s| s.as_str()),
                        Some("Some" | "Ok" | "Err")
                    )
                    && args.len() == 1
                {
                    return args
                        .iter()
                        .all(|a| expr_supported_depth(&a.e, names, pkg, call_depth));
                }
                // Struct constructors (including cross-module qualified paths).
                if let Some((_, fields)) = struct_fields_for_path(parts, pkg) {
                    return call_args_match_fields(args, &fields)
                        && args
                            .iter()
                            .all(|a| expr_supported_depth(&a.e, names, pkg, call_depth));
                }
                // User enum variant constructors.
                if let Some((enum_identity, _enum_name, variant)) =
                    enum_variant_for_path(parts, pkg)
                {
                    if let Some((_, en)) = pkg.find_enum_owner(&enum_identity) {
                        if en
                            .variants
                            .iter()
                            .any(|(v, p)| v == &variant && p.len() == args.len())
                        {
                            return args
                                .iter()
                                .all(|a| expr_supported_depth(&a.e, names, pkg, call_depth));
                        }
                    }
                }
                // Pure helper/spec procedure calls are inlined in contracts.
                let full = parts.join(".");
                if let Some((owner, fn_decl)) = pkg.find_fn_owner(&full) {
                    if !fn_decl.generic
                        && fn_decl.params.len() == args.len()
                        && args
                            .iter()
                            .all(|a| expr_supported_depth(&a.e, names, pkg, call_depth))
                        && helper_body_supported(owner, fn_decl, names, call_depth)
                    {
                        return true;
                    }
                }
            }
            false
        }
        ExprKind::Field { base, .. } => expr_supported_depth(base, names, pkg, call_depth),
        ExprKind::Index { base, index } => {
            expr_supported_depth(base, names, pkg, call_depth)
                && expr_supported_depth(index, names, pkg, call_depth)
        }
        ExprKind::List(items) => items
            .iter()
            .all(|item| expr_supported_depth(item, names, pkg, call_depth)),
        ExprKind::Map(entries) | ExprKind::Dict(entries) => entries.iter().all(|(k, v)| {
            expr_supported_depth(k, names, pkg, call_depth)
                && expr_supported_depth(v, names, pkg, call_depth)
        }),
        ExprKind::If {
            cond,
            then_body,
            else_body,
        } => {
            expr_supported_depth(cond, names, pkg, call_depth)
                && block_expr_supported(then_body, names, pkg, call_depth)
                && else_body
                    .as_deref()
                    .map(|f| block_expr_supported(f, names, pkg, call_depth))
                    .unwrap_or(false)
        }
        _ => false,
    }
}

fn const_expr_value(e: &Expr, pkg: &Package) -> Option<ConstVal> {
    match &e.kind {
        ExprKind::Num(n) => Some(ConstVal::Int(n.to_i128()?)),
        ExprKind::Bool(b) => Some(ConstVal::Bool(*b)),
        ExprKind::Str(s) => Some(ConstVal::Str(s.clone())),
        ExprKind::Un { op, e } if op == "-" => match const_expr_value(e, pkg)? {
            ConstVal::Int(v) => Some(ConstVal::Int(v.checked_neg()?)),
            _ => None,
        },
        ExprKind::Path(parts) if parts.len() == 1 => {
            let b = pkg.find_binding(&parts[0])?;
            const_expr_value(b.value.as_ref()?, pkg)
        }
        _ => None,
    }
}

enum ConstVal {
    Int(i128),
    Bool(bool),
    Str(String),
}

fn target_fn_info(
    target: &str,
    pkg: &Package,
    ir: &IrProgram,
    fn_decl: &FnDecl,
) -> Option<(usize, usize, String, String, String)> {
    let module = ir.modules.iter().find(|m| m.name == pkg.name)?;
    let (fn_index, ir_fn) = module
        .functions
        .iter()
        .enumerate()
        .find(|(_, f)| f.name == fn_decl.name)?;
    if !ir_fn.generics.is_empty() {
        return None;
    }
    let module_name = module.name.clone();
    let (symbol, import) = match target {
        "ts" => {
            let slug: String = module
                .name
                .rsplit('/')
                .next()
                .unwrap_or("")
                .chars()
                .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
                .collect();
            let sym = if ir_fn.is_api {
                lt_emit_ts::ts::camel(&fn_decl.name)
            } else if ir_fn.is_export {
                format!("_lt_{}_{}", slug, lt_emit_ts::ts::camel(&fn_decl.name))
            } else {
                format!("_{}", lt_emit_ts::ts::camel(&fn_decl.name))
            };
            (sym, format!("./src/{}.ts", module.name))
        }
        "py" => {
            let sym = py_function_symbol(module, &fn_decl.name, ir_fn);
            let import = format!("gen.{}", module.name.replace('/', "."));
            (sym, import)
        }
        "go" => {
            let sym = format!("LtVerifyM{}F{}", module.id, fn_index);
            let import = format!("linguatungga/gen/{}", module.name);
            (sym, import)
        }
        "c" => {
            let package = module.name.rsplit('/').next().unwrap_or(&module.name);
            let sym = lt_emit_c::function_base(package, &fn_decl.name, ir_fn.is_api);
            (sym, "lt_api.h".to_string())
        }
        "rs" => {
            let package = module.name.rsplit('/').next().unwrap_or(&module.name);
            let module_ident = rust_ident(package);
            let sym = format!("{}::{}", module_ident, rust_ident(&fn_decl.name));
            (sym, "lingua_tungga_out".to_string())
        }
        _ => return None,
    };
    Some((module.id, fn_index, module_name, symbol, import))
}

const PY_RESERVED: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield", "match", "case", "self",
];

fn py_package_slug(module: &lt_ir::IrModule) -> String {
    module
        .name
        .rsplit('/')
        .next()
        .unwrap_or("")
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect()
}

fn py_top_name(slug: &str, name: &str, is_export: bool, is_api: bool) -> String {
    if is_api {
        lt_emit_py::py::snake(name)
    } else if is_export {
        format!("_lt_{}_{}", slug, lt_emit_py::py::snake(name))
    } else {
        format!("_{}", lt_emit_py::py::snake(name))
    }
}

fn py_binding_name(slug: &str, name: &str, is_export: bool) -> String {
    let base = if PY_RESERVED.contains(&name) {
        format!("{name}_")
    } else {
        name.to_string()
    };
    if is_export {
        format!("_lt_{}_{}", slug, base)
    } else {
        format!("_{}", base)
    }
}

fn py_function_symbol(module: &lt_ir::IrModule, name: &str, ir_fn: &lt_ir::IrFn) -> String {
    let slug = py_package_slug(module);
    if ir_fn.is_api || ir_fn.is_export {
        return py_top_name(&slug, name, ir_fn.is_export, ir_fn.is_api);
    }
    let mut candidate = format!("_{}", lt_emit_py::py::snake(name));
    if candidate != "_lt" {
        return candidate;
    }
    let mut suffix = 2;
    loop {
        candidate = format!("_lt_{}", suffix);
        let taken = module.functions.iter().any(|f| {
            f.name != name && py_top_name(&slug, &f.name, f.is_export, f.is_api) == candidate
        }) || module
            .bindings
            .iter()
            .any(|b| b.name != name && py_binding_name(&slug, &b.name, b.is_export) == candidate);
        if !taken {
            return candidate;
        }
        suffix += 1;
    }
}

fn rust_sanitize(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

fn rust_is_keyword(name: &str) -> bool {
    matches!(
        name,
        "as" | "break"
            | "const"
            | "continue"
            | "crate"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
            | "async"
            | "await"
            | "dyn"
            | "abstract"
            | "become"
            | "box"
            | "do"
            | "final"
            | "macro"
            | "override"
            | "priv"
            | "typeof"
            | "unsized"
            | "virtual"
            | "yield"
            | "try"
    )
}

fn rust_ident(name: &str) -> String {
    let name = rust_sanitize(name);
    if !rust_is_keyword(&name) {
        return name;
    }
    if matches!(name.as_str(), "self" | "Self" | "super" | "crate") {
        format!("{name}_")
    } else {
        format!("r#{name}")
    }
}

/// Whether the emitter uses a native host collection for `Map` keys / `Set`
/// elements of this type (matching each backend's `native_key` predicate).
pub fn target_native_key(target: &str, ty: &lt_hir::Ty) -> bool {
    use lt_hir::{TextType, Ty};
    match target {
        "ts" => matches!(
            ty,
            Ty::Int | Ty::Fixed(_) | Ty::Bool | Ty::Str | Ty::Text(_) | Ty::JsonNumber
        ),
        "py" => matches!(
            ty,
            Ty::Int | Ty::Fixed(_) | Ty::Bool | Ty::Str | Ty::Text(_) | Ty::Bytes | Ty::JsonNumber
        ),
        "go" => matches!(
            ty,
            Ty::Int
                | Ty::Fixed(_)
                | Ty::Bool
                | Ty::Str
                | Ty::JsonNumber
                | Ty::Text(TextType::Ascii | TextType::Utf8)
        ),
        _ => false,
    }
}

/// Ordered enum variant metadata (declaration order) collected from every
/// type descriptor used by a harness, contracts (including enums only named in
/// requires/ensures), and the built-in enums.
pub fn enum_order_table(spec: &HarnessSpec, pkg: &Package) -> Vec<(String, Vec<String>)> {
    fn add_enum(
        identity: &str,
        local_name: &str,
        pkg: &Package,
        out: &mut Vec<(String, Vec<String>)>,
    ) {
        if out.iter().any(|(n, _)| n == identity) {
            return;
        }
        let tags: Vec<String> = match local_name {
            "Option" => vec!["None".to_string(), "Some".to_string()],
            "Result" => vec!["Ok".to_string(), "Err".to_string()],
            "NumError" => [
                "DivisionByZero",
                "Overflow",
                "ScaleOverflow",
                "NonTerminating",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            "Rounding" => ["HalfEven", "HalfUp", "Trunc", "Floor", "Ceil"]
                .into_iter()
                .map(String::from)
                .collect(),
            _ => match pkg
                .find_enum_owner(identity)
                .or_else(|| pkg.find_enum_owner(local_name))
            {
                Some((_, en)) => en.variants.iter().map(|(v, _)| v.clone()).collect(),
                None => return,
            },
        };
        out.push((identity.to_string(), tags));
    }
    fn walk_expr(e: &Expr, pkg: &Package, out: &mut Vec<(String, Vec<String>)>) {
        match &e.kind {
            ExprKind::Path(parts) => {
                if parts.len() >= 2 {
                    if let Some((identity, local_name, _variant)) =
                        enum_variant_for_path(parts, pkg)
                    {
                        add_enum(&identity, &local_name, pkg, out);
                    }
                }
            }
            ExprKind::Un { e, .. } | ExprKind::Try(e) | ExprKind::Field { base: e, .. } => {
                walk_expr(e, pkg, out)
            }
            ExprKind::Bin { l, r, .. } => {
                walk_expr(l, pkg, out);
                walk_expr(r, pkg, out);
            }
            ExprKind::Call { callee, args } => {
                walk_expr(callee, pkg, out);
                for arg in args {
                    walk_expr(&arg.e, pkg, out);
                }
            }
            ExprKind::Index { base, index } => {
                walk_expr(base, pkg, out);
                walk_expr(index, pkg, out);
            }
            ExprKind::List(items) => {
                for item in items {
                    walk_expr(item, pkg, out);
                }
            }
            ExprKind::Map(entries) | ExprKind::Dict(entries) => {
                for (k, v) in entries {
                    walk_expr(k, pkg, out);
                    walk_expr(v, pkg, out);
                }
            }
            ExprKind::Record(fields) => {
                for (_, v) in fields {
                    walk_expr(v, pkg, out);
                }
            }
            ExprKind::If {
                cond,
                then_body,
                else_body,
            } => {
                walk_expr(cond, pkg, out);
                walk_stmts(then_body, pkg, out);
                if let Some(body) = else_body {
                    walk_stmts(body, pkg, out);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                walk_expr(scrutinee, pkg, out);
                for arm in arms {
                    if let Some(guard) = &arm.guard {
                        walk_expr(guard, pkg, out);
                    }
                    match &arm.body {
                        crate::ast::MatchBody::Expr(e) => walk_expr(e, pkg, out),
                        crate::ast::MatchBody::Block(body) => walk_stmts(body, pkg, out),
                    }
                }
            }
            ExprKind::Lambda { body, .. } => match body {
                crate::ast::LambdaBody::Expr(e) => walk_expr(e, pkg, out),
                crate::ast::LambdaBody::Block(body) => walk_stmts(body, pkg, out),
            },
            _ => {}
        }
    }
    fn walk_stmts(stmts: &[Stmt], pkg: &Package, out: &mut Vec<(String, Vec<String>)>) {
        for stmt in stmts {
            match stmt {
                Stmt::Let { e, .. }
                | Stmt::LetDestructure { e, .. }
                | Stmt::Assign { e, .. }
                | Stmt::Expr(e)
                | Stmt::Assume(e) => walk_expr(e, pkg, out),
                Stmt::Return(Some(e)) => walk_expr(e, pkg, out),
                Stmt::For {
                    iter,
                    invariant,
                    body,
                    ..
                } => {
                    walk_expr(iter, pkg, out);
                    if let Some(inv) = invariant {
                        walk_expr(inv, pkg, out);
                    }
                    walk_stmts(body, pkg, out);
                }
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                } => {
                    walk_expr(cond, pkg, out);
                    walk_stmts(then_body, pkg, out);
                    if let Some(body) = else_body {
                        walk_stmts(body, pkg, out);
                    }
                }
                Stmt::While {
                    cond,
                    invariant,
                    body,
                    ..
                } => {
                    walk_expr(cond, pkg, out);
                    if let Some(inv) = invariant {
                        walk_expr(inv, pkg, out);
                    }
                    walk_stmts(body, pkg, out);
                }
                _ => {}
            }
        }
    }
    fn walk(node: &DescNode, out: &mut Vec<(String, Vec<String>)>) {
        match &node.desc {
            Desc::Option(inner) | Desc::List(inner) | Desc::Dict(inner) | Desc::Set(inner) => {
                walk(inner, out)
            }
            Desc::Result(ok, err) | Desc::Map(ok, err) => {
                walk(ok, out);
                walk(err, out);
            }
            Desc::Struct { fields, .. } => {
                for (_, f) in fields {
                    walk(f, out);
                }
            }
            Desc::Enum {
                qualified_name,
                variants,
                ..
            } => {
                let tags: Vec<String> = variants.iter().map(|(v, _)| v.clone()).collect();
                if !out.iter().any(|(n, _)| n == qualified_name) {
                    out.push((qualified_name.clone(), tags));
                }
                for (_, ps) in variants {
                    for p in ps {
                        walk(p, out);
                    }
                }
            }
            Desc::Num { .. } | Desc::Bool | Desc::Str | Desc::Unit | Desc::Stop => {}
        }
    }
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for proc in &spec.procs {
        for p in &proc.params {
            walk(&p.node, &mut out);
            if let Some(pred) = &p.refine_pred {
                walk_expr(pred, pkg, &mut out);
            }
        }
        walk(&proc.ret_node, &mut out);
        for clause in proc
            .requires
            .iter()
            .chain(proc.guard_clauses.iter())
            .chain(proc.ensures.iter())
        {
            walk_expr(&clause.expr, pkg, &mut out);
        }
    }
    for (name, tags) in [
        ("Option", vec!["None", "Some"]),
        ("Result", vec!["Ok", "Err"]),
        (
            "value::NumError",
            vec![
                "DivisionByZero",
                "Overflow",
                "ScaleOverflow",
                "NonTerminating",
            ],
        ),
        (
            "value::Rounding",
            vec!["HalfEven", "HalfUp", "Trunc", "Floor", "Ceil"],
        ),
    ] {
        if !out.iter().any(|(n, _)| n == name) {
            out.push((
                name.to_string(),
                tags.into_iter().map(String::from).collect(),
            ));
        }
    }
    out
}

pub fn build_harness_spec(
    target: &str,
    pkg: &Package,
    file: &str,
    ir: &IrProgram,
    attempts: u64,
    min_accepted: u64,
) -> HarnessSpec {
    let mut procs = Vec::new();
    let mut supported_ids = Vec::new();
    let mut skipped_ids = Vec::new();
    let module = ir.modules.iter().find(|m| m.name == pkg.name);
    for fn_decl in &pkg.functions {
        if fn_decl.ghost {
            continue;
        }
        let requires: Vec<_> = fn_decl
            .clauses
            .iter()
            .filter(|c| c.kind == ClauseKind::Requires)
            .collect();
        let ensures: Vec<_> = fn_decl
            .clauses
            .iter()
            .filter(|c| c.kind == ClauseKind::Ensures)
            .collect();
        if requires.is_empty() && ensures.is_empty() {
            continue;
        }
        let qual = format!("{}.{}", pkg.name, fn_decl.name);
        let all_ids: Vec<String> = requires
            .iter()
            .enumerate()
            .map(|(i, _)| format!("{}#requires[{}]", qual, i))
            .chain(
                ensures
                    .iter()
                    .enumerate()
                    .map(|(i, _)| format!("{}#ensures[{}]", qual, i)),
            )
            .collect();

        // D11: never stage native Tier 1 tests for generic contracts (or
        // contracts that invoke generic procedures); they are `unknown: generic`
        // obligations only.
        if pkg.has_generic_contract_context(fn_decl) {
            skipped_ids.extend(all_ids);
            continue;
        }
        let mut names = BTreeSet::new();
        for (p, _) in &fn_decl.params {
            names.insert(p.clone());
        }
        names.insert("out".to_string());
        let Some(module) = module else {
            skipped_ids.extend(all_ids);
            continue;
        };
        let Some((_fn_index, ir_fn)) = module
            .functions
            .iter()
            .enumerate()
            .find(|(_, f)| f.name == fn_decl.name)
        else {
            skipped_ids.extend(all_ids);
            continue;
        };
        if !ir_fn.generics.is_empty() || ir_fn.params.len() != fn_decl.params.len() {
            skipped_ids.extend(all_ids);
            continue;
        }
        let mut supported = true;
        let mut params = Vec::new();
        for (idx, (pname, pty)) in fn_decl.params.iter().enumerate() {
            let node = match desc_from_ty(target, ir, module, &ir_fn.params[idx].ty, 0) {
                Ok(n) => n,
                Err(_) => {
                    supported = false;
                    break;
                }
            };
            let mut refine_pred = None;
            if let Some((_, r)) = pkg.find_refine_owner(&pty.name) {
                let mut rnames = BTreeSet::new();
                rnames.insert("self".to_string());
                if !expr_supported(&r.predicate, &rnames, pkg)
                    || !expr_context_supported(&r.predicate, pkg, None, 0)
                {
                    supported = false;
                    break;
                }
                refine_pred = Some(r.predicate.clone());
            }
            params.push(ParamSpec {
                name: pname.clone(),
                base_type: node.ty.to_string(),
                node,
                refine_pred,
            });
        }
        let ret_node = match desc_from_ty(target, ir, module, &ir_fn.ret, 0) {
            Ok(n) => n,
            Err(_) => {
                supported = false;
                DescNode {
                    desc: Desc::Unit,
                    ty: lt_hir::Ty::Unit,
                    target_ty: String::new(),
                    module_id: module.id,
                }
            }
        };
        if supported {
            for c in &fn_decl.clauses {
                if !matches!(
                    c.kind,
                    ClauseKind::Requires | ClauseKind::Ensures | ClauseKind::Assume
                ) {
                    continue;
                }
                if !expr_supported(&c.e, &names, pkg) || !expr_context_supported(&c.e, pkg, None, 0)
                {
                    supported = false;
                    break;
                }
            }
        }
        if !supported {
            skipped_ids.extend(all_ids);
            continue;
        }
        let Some((module_id, fn_index, module_name, symbol, import)) =
            target_fn_info(target, pkg, ir, fn_decl)
        else {
            skipped_ids.extend(all_ids);
            continue;
        };
        let mut requires_spec = Vec::new();
        for (i, c) in requires.iter().enumerate() {
            let id = format!("{}#requires[{}]", qual, i);
            supported_ids.push(id.clone());
            requires_spec.push(ClauseSpec {
                id,
                expr: c.e.clone(),
            });
        }
        let guard_clauses: Vec<ClauseSpec> = fn_decl
            .clauses
            .iter()
            .filter(|c| matches!(c.kind, ClauseKind::Requires | ClauseKind::Assume))
            .enumerate()
            .map(|(i, c)| ClauseSpec {
                id: format!("{}#guard[{}]", qual, i),
                expr: c.e.clone(),
            })
            .collect();
        let mut ensures_spec = Vec::new();
        for (i, c) in ensures.iter().enumerate() {
            let id = format!("{}#ensures[{}]", qual, i);
            supported_ids.push(id.clone());
            ensures_spec.push(ClauseSpec {
                id,
                expr: c.e.clone(),
            });
        }
        let ret_type = match &fn_decl.ret {
            Some(rty) => Some(base_type(rty, pkg).name),
            None => Some("Unit".to_string()),
        };
        procs.push(ProcSpec {
            qual,
            seed: seed_for(file, &format!("{}.{}", pkg.name, fn_decl.name), 0),
            api: fn_decl.api,
            params,
            ret_type,
            ret_node,
            requires: requires_spec,
            guard_clauses,
            ensures: ensures_spec,
            assumption_count: fn_decl
                .clauses
                .iter()
                .filter(|c| c.kind == ClauseKind::Assume)
                .count(),
            module_id,
            fn_index,
            module_name,
            fn_name: fn_decl.name.clone(),
            target_symbol: symbol,
            target_import: import,
        });
    }
    let mut used_modules: BTreeSet<usize> = BTreeSet::new();
    for proc in &procs {
        used_modules.insert(proc.module_id);
        for p in &proc.params {
            collect_desc_modules(&p.node, &mut used_modules);
        }
        collect_desc_modules(&proc.ret_node, &mut used_modules);
    }
    let mut module_imports = Vec::new();
    for id in used_modules {
        let Some(m) = module_by_id(ir, id) else {
            continue;
        };
        let path = match target {
            "ts" => Some(format!("./src/{}.ts", m.name)),
            "py" => Some(format!("gen.{}", m.name.replace('/', "."))),
            "go" => Some(format!("linguatungga/gen/{}", m.name)),
            _ => None,
        };
        if let Some(path) = path {
            module_imports.push((id, path));
        }
    }
    HarnessSpec {
        target: target.to_string(),
        file: file.to_string(),
        attempts,
        min_accepted,
        procs,
        supported_ids,
        skipped_ids,
        module_imports,
    }
}

fn collect_target_string_modules(text: &str, out: &mut BTreeSet<usize>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'm' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end < bytes.len() && bytes[end] == b'.' {
                if let Ok(id) = text[start..end].parse::<usize>() {
                    out.insert(id);
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }
}

fn collect_desc_modules(node: &DescNode, out: &mut BTreeSet<usize>) {
    collect_target_string_modules(&node.target_ty, out);
    match &node.desc {
        Desc::Struct {
            module_id,
            fields,
            type_args,
            ..
        } => {
            out.insert(*module_id);
            for arg in type_args {
                collect_target_string_modules(arg, out);
            }
            for (_, f) in fields {
                collect_desc_modules(f, out);
            }
        }
        Desc::Enum {
            module_id,
            variants,
            type_args,
            ..
        } => {
            out.insert(*module_id);
            for arg in type_args {
                collect_target_string_modules(arg, out);
            }
            for (_, ps) in variants {
                for p in ps {
                    collect_desc_modules(p, out);
                }
            }
        }
        Desc::Option(inner) | Desc::List(inner) | Desc::Dict(inner) | Desc::Set(inner) => {
            collect_desc_modules(inner, out)
        }
        Desc::Result(ok, err) | Desc::Map(ok, err) => {
            collect_desc_modules(ok, out);
            collect_desc_modules(err, out);
        }
        Desc::Num { .. } | Desc::Bool | Desc::Str | Desc::Unit | Desc::Stop => {}
    }
}

pub fn render_harness(spec: &HarnessSpec, pkg: &Package) -> Result<RenderedHarness, String> {
    let content = match spec.target.as_str() {
        "ts" => ts_target::render(spec, pkg)?,
        "py" => py_target::render(spec, pkg)?,
        "go" => go_target::render(spec, pkg)?,
        "c" => c_target::render(spec, pkg)?,
        "rs" => rs_target::render(spec, pkg)?,
        other => return Err(format!("unknown target {}", other)),
    };
    Ok(RenderedHarness {
        content,
        supported_ids: spec.supported_ids.iter().cloned().collect(),
        skipped_ids: spec.skipped_ids.iter().cloned().collect(),
    })
}

/* ------------------------- shared expression rendering ------------------ */

pub trait Syntax {
    fn quote(&self, s: &str) -> String;
    fn bool_lit(&self, b: bool) -> String;
    fn and_expr(&self, l: &str, r: &str) -> String;
    fn or_expr(&self, l: &str, r: &str) -> String;
    fn if_expr(&self, c: &str, t: &str, f: &str) -> String;
    fn var_ref(&self, v: &str) -> String {
        v.to_string()
    }
    fn list_lit(&self, items: &[String]) -> String {
        format!("ltvList([{}])", items.join(", "))
    }
    fn variant_lit(&self, name: &str, tag: &str, payload: &[String]) -> String {
        format!(
            "ltvVariant({}, {}, [{}])",
            self.quote(name),
            self.quote(tag),
            payload.join(", ")
        )
    }
    fn str_lit(&self, s: &str) -> String {
        format!("ltvStr({})", self.quote(s))
    }
    fn struct_lit(&self, name: &str, fields: &[(String, String)]) -> String;
    fn let_expr(&self, name: &str, value: &str, body: &str) -> String;
    fn clause_eval(&self, code: &str) -> String;
    fn lambda_expr(&self, id: usize, body: &str, captures: &[String]) -> String;
    fn lambda_arg_ref(&self, index: usize) -> String;
    fn lambda_env_ref(&self, index: usize) -> String;
    fn capture_ref(&self, value: &str) -> String {
        value.to_string()
    }
    fn and_bool(&self, l: &str, r: &str) -> String {
        format!("({} && {})", l, r)
    }
    fn or_bool(&self, l: &str, r: &str) -> String {
        format!("({} || {})", l, r)
    }
}

struct CompiledPattern {
    cond: String,
    bindings: Vec<(String, String)>,
}

fn compile_pattern(
    syntax: &dyn Syntax,
    pattern: &crate::ast::Pattern,
    base: &str,
) -> CompiledPattern {
    use crate::ast::Pattern;
    match pattern {
        Pattern::Wildcard => CompiledPattern {
            cond: syntax.bool_lit(true),
            bindings: Vec::new(),
        },
        Pattern::Literal(expr) => {
            let literal = match &expr.kind {
                crate::ast::ExprKind::Bool(value) => syntax.bool_lit(*value),
                crate::ast::ExprKind::Str(value) => syntax.str_lit(value),
                crate::ast::ExprKind::Num(value) => {
                    format!("ltvIntS({})", syntax.quote(&value.to_string()))
                }
                crate::ast::ExprKind::Un { op, e } if op == "-" => {
                    if let crate::ast::ExprKind::Num(value) = &e.kind {
                        format!("ltvIntS({})", syntax.quote(&format!("-{value}")))
                    } else {
                        syntax.bool_lit(false)
                    }
                }
                _ => syntax.bool_lit(false),
            };
            CompiledPattern {
                cond: format!("ltvEq({base}, {literal})"),
                bindings: Vec::new(),
            }
        }
        Pattern::NoneLit => CompiledPattern {
            cond: format!("ltvPatNone({})", base),
            bindings: Vec::new(),
        },
        Pattern::Struct { fields, .. } => {
            let mut cond = format!("ltvPatStruct({})", base);
            let mut bindings = Vec::new();
            for (fname, inner) in fields {
                let has = format!("ltvHasField({}, {})", base, syntax.quote(fname));
                let field_base = format!("ltvPatField({}, {})", base, syntax.quote(fname));
                let sub = compile_pattern(syntax, inner, &field_base);
                cond = syntax.and_bool(&syntax.and_bool(&cond, &has), &sub.cond);
                bindings.extend(sub.bindings);
            }
            CompiledPattern { cond, bindings }
        }
        Pattern::Or(alts) => {
            let compiled: Vec<_> = alts
                .iter()
                .map(|alt| compile_pattern(syntax, alt, base))
                .collect();
            let mut cond = compiled
                .first()
                .map(|c| c.cond.clone())
                .unwrap_or_else(|| syntax.bool_lit(false));
            for alt in compiled.iter().skip(1) {
                cond = syntax.or_bool(&cond, &alt.cond);
            }
            let mut names: Vec<String> = Vec::new();
            for alt in &compiled {
                for (name, _) in &alt.bindings {
                    if !names.contains(name) {
                        names.push(name.clone());
                    }
                }
            }
            let mut bindings = Vec::new();
            for name in names {
                let mut selected = "ltvUnit()".to_string();
                for alt in compiled.iter().rev() {
                    if let Some((_, value)) = alt.bindings.iter().find(|(n, _)| n == &name) {
                        selected = syntax.if_expr(&alt.cond, value, &selected);
                    }
                }
                bindings.push((name, selected));
            }
            CompiledPattern { cond, bindings }
        }
        Pattern::Variant { path, args } => {
            let name = path.last().cloned().unwrap_or_default();
            if args.is_empty() {
                let cond = format!("ltvPatNullary({}, {})", base, syntax.quote(&name));
                let bindings = if path.len() == 1 {
                    vec![(name, base.to_string())]
                } else {
                    Vec::new()
                };
                CompiledPattern { cond, bindings }
            } else {
                let mut cond = format!(
                    "ltvPatVariant({}, {}, {})",
                    base,
                    syntax.quote(&name),
                    args.len()
                );
                let mut bindings = Vec::new();
                for (i, arg) in args.iter().enumerate() {
                    let payload_base = format!("ltvPatPayload({}, {})", base, i);
                    let sub = compile_pattern(syntax, arg, &payload_base);
                    cond = syntax.and_bool(&cond, &sub.cond);
                    bindings.extend(sub.bindings);
                }
                CompiledPattern { cond, bindings }
            }
        }
    }
}

fn fixed_parse_target(expected: Option<&TypeExpr>, pkg: &Package) -> Option<IntType> {
    let ty = expected?;
    if ty.name == "Option" && ty.args.len() == 1 {
        let base = base_type(&ty.args[0], pkg);
        IntType::from_name(&base.name)
    } else {
        None
    }
}

fn list_element_expected(expected: Option<&TypeExpr>) -> Option<&TypeExpr> {
    expected.and_then(|ty| {
        (ty.name == "List" && ty.args.len() == 1)
            .then(|| ty.args.first())
            .flatten()
    })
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

fn render_parse_fixed(syntax: &dyn Syntax, base_code: &str, kind: IntType) -> String {
    format!(
        "ltvParseFixed({}, {}, {})",
        base_code,
        kind.bits(),
        syntax.bool_lit(kind.is_signed())
    )
}

fn render_expr(
    syntax: &dyn Syntax,
    e: &Expr,
    bindings: &BTreeMap<String, String>,
    pkg: &Package,
) -> Result<String, String> {
    let mut fresh = 0usize;
    render_expr_inner(syntax, e, bindings, pkg, &mut fresh, None)
}

fn render_block_stmts(
    syntax: &dyn Syntax,
    stmts: &[crate::ast::Stmt],
    bindings: &BTreeMap<String, String>,
    pkg: &Package,
    fresh: &mut usize,
    expected: Option<&TypeExpr>,
) -> Result<String, String> {
    use crate::ast::Stmt;
    let Some((first, rest)) = stmts.split_first() else {
        return Err("empty block in contract".to_string());
    };
    match first {
        Stmt::Let { name, ty, e, .. } => {
            let code = render_expr_inner(syntax, e, bindings, pkg, fresh, ty.as_ref())?;
            if rest.is_empty() {
                return Err("block does not end in a value".to_string());
            }
            let temp = format!("__ltv_v{}", *fresh);
            *fresh += 1;
            let mut inner = bindings.clone();
            inner.insert(name.clone(), temp.clone());
            let body = render_block_stmts(syntax, rest, &inner, pkg, fresh, expected)?;
            Ok(syntax.let_expr(&temp, &code, &body))
        }
        Stmt::Assign { name, e } => {
            let code = render_expr_inner(syntax, e, bindings, pkg, fresh, None)?;
            if rest.is_empty() {
                return Err("block does not end in a value".to_string());
            }
            let mut inner = bindings.clone();
            inner.insert(name.clone(), code);
            render_block_stmts(syntax, rest, &inner, pkg, fresh, expected)
        }
        Stmt::Expr(e) => {
            if !rest.is_empty() {
                return Err("unsupported statement after block value".to_string());
            }
            render_expr_inner(syntax, e, bindings, pkg, fresh, expected)
        }
        Stmt::If {
            cond,
            then_body,
            else_body,
        } => {
            let c = render_expr_inner(syntax, cond, bindings, pkg, fresh, None)?;
            let Some(else_body) = else_body else {
                return Err("if block requires else branch".to_string());
            };
            let te = if rest.is_empty() {
                render_block_stmts(syntax, then_body, bindings, pkg, fresh, expected)?
            } else {
                let mut then_all = then_body.clone();
                then_all.extend_from_slice(rest);
                render_block_stmts(syntax, &then_all, bindings, pkg, fresh, expected)?
            };
            let fe = if rest.is_empty() {
                render_block_stmts(syntax, else_body, bindings, pkg, fresh, expected)?
            } else {
                let mut else_all = else_body.clone();
                else_all.extend_from_slice(rest);
                render_block_stmts(syntax, &else_all, bindings, pkg, fresh, expected)?
            };
            Ok(syntax.if_expr(&format!("ltvTruth({})", c), &te, &fe))
        }
        _ => Err("unsupported statement in contract block".to_string()),
    }
}

fn render_expr_inner(
    syntax: &dyn Syntax,
    e: &Expr,
    bindings: &BTreeMap<String, String>,
    pkg: &Package,
    fresh: &mut usize,
    expected: Option<&TypeExpr>,
) -> Result<String, String> {
    match &e.kind {
        ExprKind::Num(n) => Ok(format!("ltvIntS({})", syntax.quote(&n.to_string()))),
        ExprKind::Bool(b) => Ok(format!("ltvBool({})", syntax.bool_lit(*b))),
        ExprKind::Str(s) => Ok(syntax.str_lit(s)),
        ExprKind::Try(inner) => {
            let code = render_expr_inner(syntax, inner, bindings, pkg, fresh, None)?;
            Ok(format!("ltvTry({})", code))
        }
        ExprKind::Lambda { params, body } => {
            let id = *fresh;
            *fresh += 1;
            let captures: Vec<String> = bindings
                .values()
                .map(|value| syntax.capture_ref(value))
                .collect();
            let mut inner = BTreeMap::new();
            for (i, (name, _)) in bindings.iter().enumerate() {
                inner.insert(name.clone(), syntax.lambda_env_ref(i));
            }
            for (i, p) in params.iter().enumerate() {
                inner.insert(p.clone(), syntax.lambda_arg_ref(i));
            }
            let body_code = match body {
                crate::ast::LambdaBody::Expr(e) => {
                    render_expr_inner(syntax, e, &inner, pkg, fresh, None)?
                }
                crate::ast::LambdaBody::Block(stmts) => {
                    render_block_stmts(syntax, stmts, &inner, pkg, fresh, None)?
                }
            };
            Ok(syntax.lambda_expr(id, &body_code, &captures))
        }
        ExprKind::Match { scrutinee, arms } => {
            let temp = format!("__ltv_m{}", *fresh);
            *fresh += 1;
            let scrutinee_code = render_expr_inner(syntax, scrutinee, bindings, pkg, fresh, None)?;
            let temp_ref = syntax.var_ref(&temp);
            let mut chain = "ltvMatchFail()".to_string();
            for arm in arms.iter().rev() {
                let compiled = compile_pattern(syntax, &arm.pattern, &temp_ref);
                let mut arm_bindings = bindings.clone();
                for (name, value) in compiled.bindings {
                    arm_bindings.insert(name, value);
                }
                let mut cond = compiled.cond;
                if let Some(guard) = &arm.guard {
                    let g = render_expr_inner(syntax, guard, &arm_bindings, pkg, fresh, None)?;
                    cond = syntax.and_bool(&cond, &format!("ltvTruth({})", g));
                }
                let body = match &arm.body {
                    crate::ast::MatchBody::Expr(e) => {
                        render_expr_inner(syntax, e, &arm_bindings, pkg, fresh, expected)?
                    }
                    crate::ast::MatchBody::Block(body) => {
                        render_block_stmts(syntax, body, &arm_bindings, pkg, fresh, expected)?
                    }
                };
                chain = syntax.if_expr(&cond, &body, &chain);
            }
            Ok(syntax.let_expr(&temp, &scrutinee_code, &chain))
        }
        ExprKind::Path(parts) => {
            if !parts.is_empty() {
                if let Some(v) = bindings.get(&parts[0]) {
                    let mut out = syntax.var_ref(v);
                    for field in &parts[1..] {
                        out = format!("ltvField({}, {})", out, syntax.quote(field));
                    }
                    return Ok(out);
                }
            }
            if parts.len() == 1 {
                if parts[0] == "None" {
                    return Ok("ltvNone()".to_string());
                }
                if let Some(b) = pkg.find_binding(&parts[0]) {
                    if let Some(v) = &b.value {
                        if let Some(c) = const_expr_value(v, pkg) {
                            return match c {
                                ConstVal::Int(i) => {
                                    Ok(format!("ltvIntS({})", syntax.quote(&i.to_string())))
                                }
                                ConstVal::Bool(b) => Ok(format!("ltvBool({})", syntax.bool_lit(b))),
                                ConstVal::Str(s) => Ok(syntax.str_lit(&s)),
                            };
                        }
                    }
                }
            }
            if let Some((enum_identity, enum_name, variant)) = enum_variant_for_path(parts, pkg) {
                if enum_name == "Option" && variant == "None" {
                    return Ok("ltvNone()".to_string());
                }
                return Ok(syntax.variant_lit(&enum_identity, &variant, &[]));
            }
            Err(format!("unsupported path in contract: {:?}", parts))
        }
        ExprKind::Un { op, e } => {
            let inner = render_expr_inner(syntax, e, bindings, pkg, fresh, None)?;
            match op.as_str() {
                "-" => Ok(format!("ltvNeg({})", inner)),
                "!" => Ok(format!("ltvNot({})", inner)),
                _ => Err(format!("unsupported unary op {}", op)),
            }
        }
        ExprKind::Bin { op, l, r } => {
            let left = render_expr_inner(syntax, l, bindings, pkg, fresh, None)?;
            let right = render_expr_inner(syntax, r, bindings, pkg, fresh, None)?;
            match op.as_str() {
                "+" => Ok(format!("ltvAdd({}, {})", left, right)),
                "-" => Ok(format!("ltvSub({}, {})", left, right)),
                "*" => Ok(format!("ltvMul({}, {})", left, right)),
                "/" => Ok(format!("ltvDiv({}, {})", left, right)),
                "%" => Ok(format!("ltvRem({}, {})", left, right)),
                "==" => Ok(format!("ltvEq({}, {})", left, right)),
                "!=" => Ok(format!("ltvNe({}, {})", left, right)),
                "<" => Ok(format!("ltvLt({}, {})", left, right)),
                "<=" => Ok(format!("ltvLe({}, {})", left, right)),
                ">" => Ok(format!("ltvGt({}, {})", left, right)),
                ">=" => Ok(format!("ltvGe({}, {})", left, right)),
                "&&" => {
                    let lcond = format!("ltvTruth({})", left);
                    Ok(syntax.and_expr(&lcond, &right))
                }
                "||" => {
                    let lcond = format!("ltvTruth({})", left);
                    Ok(syntax.or_expr(&lcond, &right))
                }
                _ => Err(format!("unsupported binary op {}", op)),
            }
        }
        ExprKind::Call { callee, args } => {
            if let ExprKind::Field { base, name } = &callee.kind {
                if name == "parse" && args.is_empty() {
                    let Some(kind) = fixed_parse_target(expected, pkg) else {
                        return Err(
                            "utf8.parse needs a contextual fixed-width integer Option<T> target"
                                .to_string(),
                        );
                    };
                    let b = render_expr_inner(syntax, base, bindings, pkg, fresh, None)?;
                    return Ok(render_parse_fixed(syntax, &b, kind));
                }
                if name == "len" && args.is_empty() {
                    let b = render_expr_inner(syntax, base, bindings, pkg, fresh, None)?;
                    return Ok(format!("ltvLen({})", b));
                }
                if collection_method_arity(name).is_some() {
                    let b = render_expr_inner(syntax, base, bindings, pkg, fresh, None)?;
                    let rendered: Vec<String> = args
                        .iter()
                        .map(|arg| render_expr_inner(syntax, &arg.e, bindings, pkg, fresh, None))
                        .collect::<Result<_, _>>()?;
                    return Ok(format!(
                        "ltvMethod({}, {}, {})",
                        b,
                        syntax.quote(name),
                        syntax.list_lit(&rendered)
                    ));
                }
                return Err("unsupported method call in contract".to_string());
            }
            if let ExprKind::Path(parts) = &callee.kind {
                if parts.len() == 2
                    && matches!(parts[0].as_str(), "map" | "set")
                    && parts[1] == "empty"
                    && args.is_empty()
                {
                    let empty = syntax.list_lit(&[]);
                    if parts[0] == "map" {
                        return Ok(format!("ltvMap({})", empty));
                    }
                    return Ok(format!("ltvSet({})", empty));
                }
                if parts.len() == 2 && parts[0] == "map" && parts[1] == "from" {
                    if args.len() != 1 {
                        return Err("map.from expects 1 argument in contract".to_string());
                    }
                    let entries =
                        render_expr_inner(syntax, &args[0].e, bindings, pkg, fresh, None)?;
                    return Ok(format!("ltvMapFrom({})", entries));
                }
                if let Some(helper) = crate::support::resolve_std_helper(pkg, parts) {
                    if helper.arity == args.len() && !helper.host_only {
                        let rendered: Vec<String> = args
                            .iter()
                            .map(|arg| {
                                render_expr_inner(syntax, &arg.e, bindings, pkg, fresh, None)
                            })
                            .collect::<Result<_, _>>()?;
                        if helper.std_package == "utf8" && helper.item == "parse" {
                            let Some(kind) = fixed_parse_target(expected, pkg) else {
                                return Err(
                                    "utf8.parse needs a contextual fixed-width integer Option<T> target"
                                        .to_string(),
                                );
                            };
                            if rendered.len() != 1 {
                                return Err("utf8.parse expects 1 argument".to_string());
                            }
                            return Ok(render_parse_fixed(syntax, &rendered[0], kind));
                        }
                        if helper.method == "empty" && helper.arity == 0 {
                            return Ok(match helper.std_package.as_str() {
                                "map" => format!("ltvMap({})", syntax.list_lit(&[])),
                                "set" => format!("ltvSet({})", syntax.list_lit(&[])),
                                "dict" => format!("ltvDict({})", syntax.list_lit(&[])),
                                _ => syntax.list_lit(&[]),
                            });
                        }
                        if rendered.is_empty() {
                            return Err("helper call needs a receiver".to_string());
                        }
                        return Ok(format!(
                            "ltvMethod({}, {}, {})",
                            rendered[0],
                            syntax.quote(&helper.method),
                            syntax.list_lit(&rendered[1..])
                        ));
                    }
                }
                if parts.len() >= 2
                    && (bindings.contains_key(&parts[0]) || pkg.find_binding(&parts[0]).is_some())
                    && parts.last().is_some_and(|p| p == "parse")
                    && args.is_empty()
                {
                    let Some(kind) = fixed_parse_target(expected, pkg) else {
                        return Err(
                            "utf8.parse needs a contextual fixed-width integer Option<T> target"
                                .to_string(),
                        );
                    };
                    let base = Expr {
                        kind: ExprKind::Path(parts[..parts.len() - 1].to_vec()),
                        line: callee.line,
                    };
                    let b = render_expr_inner(syntax, &base, bindings, pkg, fresh, None)?;
                    return Ok(render_parse_fixed(syntax, &b, kind));
                }
                if parts.len() >= 2
                    && (bindings.contains_key(&parts[0]) || pkg.find_binding(&parts[0]).is_some())
                    && collection_method_arity(parts.last().map(|s| s.as_str()).unwrap_or(""))
                        .is_some()
                {
                    let base = Expr {
                        kind: ExprKind::Path(parts[..parts.len() - 1].to_vec()),
                        line: callee.line,
                    };
                    let method = parts.last().cloned().unwrap_or_default();
                    let b = render_expr_inner(syntax, &base, bindings, pkg, fresh, None)?;
                    let rendered: Vec<String> = args
                        .iter()
                        .map(|arg| render_expr_inner(syntax, &arg.e, bindings, pkg, fresh, None))
                        .collect::<Result<_, _>>()?;
                    return Ok(format!(
                        "ltvMethod({}, {}, {})",
                        b,
                        syntax.quote(&method),
                        syntax.list_lit(&rendered)
                    ));
                }
                if parts.len() >= 2
                    && (bindings.contains_key(&parts[0]) || pkg.find_binding(&parts[0]).is_some())
                    && parts.last().is_some_and(|p| p == "len")
                    && args.is_empty()
                {
                    let base = Expr {
                        kind: ExprKind::Path(parts[..parts.len() - 1].to_vec()),
                        line: callee.line,
                    };
                    let b = render_expr_inner(syntax, &base, bindings, pkg, fresh, None)?;
                    return Ok(format!("ltvLen({})", b));
                }
                // Struct constructor.
                if let Some((resolved_name, order)) = struct_fields_for_path(parts, pkg) {
                    let mut by_name = BTreeMap::new();
                    let mut positional = Vec::new();
                    for arg in args {
                        let code = render_expr_inner(syntax, &arg.e, bindings, pkg, fresh, None)?;
                        match &arg.name {
                            Some(name) => {
                                if !order.iter().any(|f| f == name)
                                    || by_name.insert(name.clone(), code).is_some()
                                {
                                    return Err("invalid struct constructor fields".to_string());
                                }
                            }
                            None => positional.push(code),
                        }
                    }
                    if !positional.is_empty() {
                        if !by_name.is_empty() || positional.len() != order.len() {
                            return Err("invalid struct constructor arguments".to_string());
                        }
                        for (i, code) in positional.into_iter().enumerate() {
                            by_name.insert(order[i].clone(), code);
                        }
                    }
                    let mut fields = Vec::new();
                    for fname in &order {
                        let code = by_name
                            .get(fname)
                            .cloned()
                            .ok_or_else(|| "missing struct field".to_string())?;
                        fields.push((fname.clone(), code));
                    }
                    return Ok(syntax.struct_lit(&resolved_name, &fields));
                }
                if parts.len() == 1 && args.len() == 1 {
                    if matches!(parts[0].as_str(), "Some" | "Ok" | "Err") {
                        let inner_expected = constructor_inner_expected(expected, &parts[0]);
                        let code = render_expr_inner(
                            syntax,
                            &args[0].e,
                            bindings,
                            pkg,
                            fresh,
                            inner_expected.as_ref(),
                        )?;
                        let ctor = match parts[0].as_str() {
                            "Some" => "ltvSome",
                            "Ok" => "ltvOk",
                            _ => "ltvErr",
                        };
                        return Ok(format!("{ctor}({code})"));
                    }
                }
                // Inline pure user/spec helper procedure bodies.
                let full = parts.join(".");
                if let Some((owner, fn_decl)) = pkg.find_fn_owner(&full) {
                    if !fn_decl.generic && fn_decl.params.len() == args.len() {
                        let mut helper_bindings = BTreeMap::new();
                        for (idx, (pname, pty)) in fn_decl.params.iter().enumerate() {
                            let code = render_expr_inner(
                                syntax,
                                &args[idx].e,
                                bindings,
                                pkg,
                                fresh,
                                Some(pty),
                            )?;
                            helper_bindings.insert(pname.clone(), code);
                        }
                        match fn_decl.body.as_slice() {
                            [crate::ast::Stmt::Expr(body)] => {
                                return render_expr_inner(
                                    syntax,
                                    body,
                                    &helper_bindings,
                                    owner,
                                    fresh,
                                    fn_decl.ret.as_ref(),
                                );
                            }
                            [crate::ast::Stmt::Return(Some(body))] => {
                                return render_expr_inner(
                                    syntax,
                                    body,
                                    &helper_bindings,
                                    owner,
                                    fresh,
                                    fn_decl.ret.as_ref(),
                                );
                            }
                            body => {
                                return render_block_stmts(
                                    syntax,
                                    body,
                                    &helper_bindings,
                                    owner,
                                    fresh,
                                    fn_decl.ret.as_ref(),
                                );
                            }
                        }
                    }
                }
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| render_expr_inner(syntax, &arg.e, bindings, pkg, fresh, None))
                    .collect::<Result<_, _>>()?;
                if let Some((enum_identity, enum_name, variant)) = enum_variant_for_path(parts, pkg)
                {
                    if enum_name == "Option" && variant == "Some" && rendered.len() == 1 {
                        return Ok(format!("ltvSome({})", rendered[0]));
                    }
                    if enum_name == "Result" && variant == "Ok" && rendered.len() == 1 {
                        return Ok(format!("ltvOk({})", rendered[0]));
                    }
                    if enum_name == "Result" && variant == "Err" && rendered.len() == 1 {
                        return Ok(format!("ltvErr({})", rendered[0]));
                    }
                    return Ok(syntax.variant_lit(&enum_identity, &variant, &rendered));
                }
            }
            Err("unsupported call in contract".to_string())
        }
        ExprKind::Field { base, name } => {
            let b = render_expr_inner(syntax, base, bindings, pkg, fresh, None)?;
            Ok(format!("ltvField({}, {})", b, syntax.quote(name)))
        }
        ExprKind::Index { base, index } => {
            let b = render_expr_inner(syntax, base, bindings, pkg, fresh, None)?;
            let i = render_expr_inner(syntax, index, bindings, pkg, fresh, None)?;
            Ok(format!("ltvIndex({}, {})", b, i))
        }
        ExprKind::List(items) => {
            let inner = list_element_expected(expected);
            let rendered: Vec<String> = items
                .iter()
                .map(|item| render_expr_inner(syntax, item, bindings, pkg, fresh, inner))
                .collect::<Result<_, _>>()?;
            Ok(syntax.list_lit(&rendered))
        }
        ExprKind::Map(entries) | ExprKind::Dict(entries) => {
            let mut pairs = Vec::new();
            for (k, v) in entries {
                let key = render_expr_inner(syntax, k, bindings, pkg, fresh, None)?;
                let value = render_expr_inner(syntax, v, bindings, pkg, fresh, None)?;
                pairs.push(syntax.list_lit(&[key, value]));
            }
            let list = syntax.list_lit(&pairs);
            if matches!(e.kind, ExprKind::Map(_)) {
                Ok(format!("ltvMap({})", list))
            } else {
                Ok(format!("ltvDict({})", list))
            }
        }
        ExprKind::If {
            cond,
            then_body,
            else_body,
        } => {
            let c = render_expr_inner(syntax, cond, bindings, pkg, fresh, None)?;
            let te = render_block_stmts(syntax, then_body, bindings, pkg, fresh, expected)?;
            let else_body = else_body
                .as_deref()
                .ok_or_else(|| "unsupported if branch in contract".to_string())?;
            let fe = render_block_stmts(syntax, else_body, bindings, pkg, fresh, expected)?;
            Ok(syntax.if_expr(&format!("ltvTruth({})", c), &te, &fe))
        }
        _ => Err("unsupported expression in contract".to_string()),
    }
}

/* --------------------------- generated code helpers --------------------- */

pub fn numeric_lit(target: &str, v: i64) -> String {
    match target {
        "ts" => format!("{}n", v),
        "py" => v.to_string(),
        "go" => format!("int64({})", v),
        "c" => format!("INT64_C({})", v),
        "rs" => format!("{}i128", v),
        _ => v.to_string(),
    }
}

pub fn numeric_zero(target: &str) -> String {
    numeric_lit(target, 0)
}

pub fn numeric_one(target: &str) -> String {
    numeric_lit(target, 1)
}

pub fn numeric_neg_one(target: &str) -> String {
    numeric_lit(target, -1)
}

/* ------------------------- compilation + package write ----------------- */

fn is_predicate_support_message(message: &str) -> bool {
    message.contains("(unsupported-predicate)") || message.contains("(unsupported-generic)")
}

fn neutralize_unsupported_predicates(predicate: &mut lt_ir::IrPredicate) {
    match predicate {
        lt_ir::IrPredicate::Unsupported { .. } => {
            *predicate = lt_ir::IrPredicate::Bool(false);
        }
        lt_ir::IrPredicate::Field { base, .. } => neutralize_unsupported_predicates(base),
        lt_ir::IrPredicate::Unary { value, .. } => neutralize_unsupported_predicates(value),
        lt_ir::IrPredicate::Binary { lhs, rhs, .. } => {
            neutralize_unsupported_predicates(lhs);
            neutralize_unsupported_predicates(rhs);
        }
        _ => {}
    }
}

fn sanitize_ir_predicates(ir: &mut IrProgram) {
    for module in &mut ir.modules {
        for refine in &mut module.refines {
            neutralize_unsupported_predicates(&mut refine.predicate);
        }
        for strukt in &mut module.structs {
            if !strukt.generics.is_empty() {
                // Generic public invariants are rejected by HIR; when emission
                // tolerates that diagnostic, drop the invariant rather than
                // emitting a check function with unsatisfied trait bounds.
                strukt.invariant = None;
                continue;
            }
            if let Some(invariant) = &mut strukt.invariant {
                neutralize_unsupported_predicates(invariant);
            }
        }
        for enumeration in &mut module.enums {
            if !enumeration.generics.is_empty() {
                enumeration.invariant = None;
                continue;
            }
            if let Some(invariant) = &mut enumeration.invariant {
                neutralize_unsupported_predicates(invariant);
            }
        }
    }
}

pub fn compile_ir(files: &[String]) -> Result<IrProgram, String> {
    compile_ir_with_context(files, None, BoundaryMode::Convert)
}

pub fn compile_ir_with_context(
    files: &[String],
    resolver: Option<&mut dyn DependencyResolver>,
    boundary: BoundaryMode,
) -> Result<IrProgram, String> {
    let entries: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
    let mut loader = FsLoader;
    let checked = match resolver {
        Some(deps) => check_entries_with_dependencies(&entries, &mut loader, deps),
        None => check_entries(&entries, &mut loader),
    };
    if !checked.is_ok() {
        if let Some(first) = checked
            .diagnostics
            .iter()
            .find(|d| !is_predicate_support_message(&d.diagnostic.message))
        {
            return Err(first.diagnostic.message.clone());
        }
        let has_any = !checked.diagnostics.is_empty();
        if has_any {
            // Only tolerated predicate-support / generic diagnostics remain.
        } else {
            return Err("type check failed".to_string());
        }
    }
    let names: Vec<String> = checked
        .program
        .modules
        .iter()
        .map(|m| {
            if m.path == std::path::Path::new(lt_hir::PRELUDE_PATH) {
                "__core__".to_string()
            } else {
                m.name.clone()
            }
        })
        .collect();
    let (mut ir, diagnostics) =
        lt_ir::lower_program_with_boundary(&checked.program, &checked.types, names, boundary);
    if let Some((_, first)) = diagnostics
        .iter()
        .find(|(_, d)| !is_predicate_support_message(&d.message))
    {
        return Err(first.message.clone());
    }
    sanitize_ir_predicates(&mut ir);
    Ok(ir)
}

fn patch_ts_imports(content: &str) -> String {
    let mut out = String::new();
    for line in content.lines() {
        let mut changed = line.to_string();
        for marker in ["from \"", "import \""] {
            if let Some(pos) = changed.find(marker) {
                let start = pos + marker.len();
                if let Some(end_rel) = changed[start..].find('"') {
                    let end = start + end_rel;
                    let spec = &changed[start..end];
                    if spec.starts_with('.') && !spec.ends_with(".ts") && !spec.ends_with(".json") {
                        let last = spec.rsplit('/').next().unwrap_or(spec);
                        if !last.contains('.') {
                            changed.replace_range(end..end, ".ts");
                        }
                    }
                }
            }
        }
        out.push_str(&changed);
        out.push('\n');
    }
    out
}

fn write_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create '{}': {}", parent.display(), e))?;
    }
    fs::write(path, content).map_err(|e| format!("cannot write '{}': {}", path.display(), e))
}

fn go_package_name(module_name: &str) -> String {
    let base = module_name.rsplit('/').next().unwrap_or(module_name);
    let mut out = String::new();
    for ch in base.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, 'p');
    }
    out
}

fn collect_named_type_modules(ty: &lt_hir::Ty, out: &mut BTreeSet<usize>) {
    match ty {
        lt_hir::Ty::Named(name, args) => {
            out.insert(name.module);
            for arg in args {
                collect_named_type_modules(arg, out);
            }
        }
        lt_hir::Ty::List(inner)
        | lt_hir::Ty::Set(inner)
        | lt_hir::Ty::Option(inner)
        | lt_hir::Ty::Dict(inner)
        | lt_hir::Ty::Array(inner, _) => collect_named_type_modules(inner, out),
        lt_hir::Ty::Map(key, value) | lt_hir::Ty::Result(key, value) => {
            collect_named_type_modules(key, out);
            collect_named_type_modules(value, out);
        }
        lt_hir::Ty::Fn(params, ret) | lt_hir::Ty::FnPtr(params, ret) => {
            for param in params {
                collect_named_type_modules(param, out);
            }
            collect_named_type_modules(ret, out);
        }
        _ => {}
    }
}

fn write_go_bridges(out_dir: &Path, ir: &IrProgram) -> Result<(), String> {
    for module in &ir.modules {
        let mut body = String::new();
        let mut deps: BTreeSet<usize> = BTreeSet::new();
        for (index, function) in module.functions.iter().enumerate() {
            if !function.generics.is_empty() {
                continue;
            }
            let params: Vec<String> = function
                .params
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    collect_named_type_modules(&p.ty, &mut deps);
                    format!(
                        "p{i} {}",
                        lt_emit_go::native_contract_type(ir, module, &p.ty)
                    )
                })
                .collect();
            collect_named_type_modules(&function.ret, &mut deps);
            let ret_ty = lt_emit_go::native_contract_type(ir, module, &function.ret);
            let is_unit = matches!(function.ret, lt_hir::Ty::Unit);
            let target = if function.is_api {
                lt_emit_go::go::export_name(&function.name)
            } else if function.is_export {
                format!(
                    "Lt_{}{}",
                    lt_emit_go::go::module_label(ir, module.id),
                    lt_emit_go::go::export_name(&function.name)
                )
            } else {
                lt_emit_go::go::local_name(&function.name)
            };
            let args: Vec<String> = (0..function.params.len())
                .map(|i| format!("p{i}"))
                .collect();
            let sig = if is_unit {
                format!(
                    "func LtVerifyM{}F{}({}) {{",
                    module.id,
                    index,
                    params.join(", ")
                )
            } else {
                format!(
                    "func LtVerifyM{}F{}({}) {} {{",
                    module.id,
                    index,
                    params.join(", "),
                    ret_ty
                )
            };
            body.push_str(&sig);
            if is_unit {
                body.push_str(&format!("\n\t{}({})\n", target, args.join(", ")));
            } else {
                body.push_str(&format!("\n\treturn {}({})\n", target, args.join(", ")));
            }
            body.push_str("}\n\n");
        }
        let mut out = String::new();
        out.push_str("// Generated by lt-verify: exported wrappers for native Tier 1 harnesses.\n");
        out.push_str(&format!("package {}\n\n", go_package_name(&module.name)));
        if module.functions.is_empty() {
            let path = out_dir
                .join("gen")
                .join(&module.name)
                .join("verify_bridge.go");
            write_file(&path, &out)?;
            continue;
        }
        let dep_imports: Vec<(usize, String)> = deps
            .into_iter()
            .filter(|id| *id != module.id && body.contains(&format!("m{id}.")))
            .filter_map(|id| {
                module_by_id(ir, id).map(|m| (id, format!("linguatungga/gen/{}", m.name)))
            })
            .collect();
        out.push_str("import (\n\tlt \"linguatungga/lt\"\n");
        for (id, path) in &dep_imports {
            out.push_str(&format!("\tm{id} \"{path}\"\n"));
        }
        out.push_str(")\n\nvar _ = lt.Boundary[any]\n");
        out.push('\n');
        out.push_str(&body);
        let path = out_dir
            .join("gen")
            .join(&module.name)
            .join("verify_bridge.go");
        write_file(&path, &out)?;
    }
    Ok(())
}

/// Write the compiled LT package for `target` under `out_dir` (`<out>/<target>`).
pub fn write_compiled_package(target: &str, ir: &IrProgram, out_dir: &Path) -> Result<(), String> {
    let files: Vec<(PathBuf, String)> = match target {
        "ts" => lt_emit_ts::emit_package_with_tests(ir)
            .into_iter()
            .map(|f| (f.path, patch_ts_imports(&f.contents)))
            .collect(),
        "py" => lt_emit_py::emit_package(ir)
            .into_iter()
            .map(|f| (f.path, f.contents))
            .collect(),
        "go" => lt_emit_go::emit_package(ir)
            .into_iter()
            .map(|f| (f.path, f.contents))
            .collect(),
        "c" => lt_emit_c::emit_package(ir)
            .into_iter()
            .map(|f| (f.path, f.contents))
            .collect(),
        "rs" => lt_emit_rs::emit_package(ir)
            .into_iter()
            .map(|f| (f.path, f.contents))
            .collect(),
        _ => return Err(format!("unknown target {}", target)),
    };
    for (rel, content) in files {
        let mut rel = rel;
        // Go ignores source files whose names begin with `_` or `.`. The hidden
        // prelude module is named `__core__`, so its emitted `__core__.go`
        // would be skipped by the Go toolchain; keep the directory/package
        // name and rename only the file.
        if target == "go" {
            let rename = rel
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|name| name.starts_with('_') || name.starts_with('.'))
                .map(|name| {
                    let trimmed = name.trim_start_matches(['_', '.']);
                    if trimmed.is_empty() {
                        "module.go".to_string()
                    } else {
                        trimmed.to_string()
                    }
                });
            if let Some(renamed) = rename {
                rel.set_file_name(renamed);
            }
        }
        write_file(&out_dir.join(rel), &content)?;
    }
    // `Dict` has an implicit `Utf8` key, so an api package whose only text
    // type is the Dict key does not select the text runtime domain in the TS
    // and Py emitters even though boundary conversion calls `boundaryText`.
    // Stage the utf8 runtime module here so Dict-only harnesses compile.
    if lt_ir::used_domains(ir).dict {
        match target {
            "ts" => {
                let utf8 = out_dir.join("_lingua_rt").join("utf8.ts");
                if !utf8.exists() {
                    write_file(&utf8, &patch_ts_imports(lt_emit_ts::RUNTIME_UTF8))?;
                }
                let index = out_dir.join("_lingua_rt").join("index.ts");
                if let Ok(mut content) = fs::read_to_string(&index) {
                    if !content.contains("./utf8") {
                        content.push_str("export * from \"./utf8.ts\";\n");
                        write_file(&index, &content)?;
                    }
                }
            }
            "py" => {
                let utf8 = out_dir.join("lt_runtime").join("utf8.py");
                if !utf8.exists() {
                    write_file(&utf8, lt_emit_py::RUNTIME_UTF8)?;
                }
                let index = out_dir.join("lt_runtime").join("__init__.py");
                if let Ok(mut content) = fs::read_to_string(&index) {
                    if !content.contains(".utf8") {
                        content.push_str("from .utf8 import *  # noqa: F401,F403\n");
                        write_file(&index, &content)?;
                    }
                }
            }
            _ => {}
        }
    }
    if target == "go" {
        // The generated harness's shared LVal JSON/128-bit helpers reference
        // lt.U128/lt.I128 even when the input package itself uses no fixed
        // numeric domain, so make sure those runtime files are staged.
        for (name, source) in [
            ("fixed.go", lt_emit_go::RUNTIME_FIXED),
            ("num_error.go", lt_emit_go::RUNTIME_NUM_ERROR),
            ("option.go", lt_emit_go::RUNTIME_OPTION),
            ("result.go", lt_emit_go::RUNTIME_RESULT),
        ] {
            let path = out_dir.join("lt").join(name);
            if !path.exists() {
                write_file(&path, source)?;
            }
        }
        write_go_bridges(out_dir, ir)?;
    }
    Ok(())
}

/// Append one `[[test]]` entry per Rust harness file to the emitted Cargo.toml.
pub fn add_rust_test_entries(out_dir: &Path, harness_files: &[String]) -> Result<(), String> {
    if harness_files.is_empty() {
        return Ok(());
    }
    let cargo = out_dir.join("Cargo.toml");
    let mut content = fs::read_to_string(&cargo)
        .map_err(|e| format!("cannot read '{}': {}", cargo.display(), e))?;
    for file in harness_files {
        let stem = Path::new(file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("verify_test");
        if content.contains(&format!("name = \"{}\"", stem)) {
            continue;
        }
        content.push_str(&format!(
            "\n[[test]]\nname = \"{}\"\npath = \"{}\"\n",
            stem, file
        ));
    }
    fs::write(&cargo, content).map_err(|e| format!("cannot write '{}': {}", cargo.display(), e))
}

/* ------------------------------ JSON parsing --------------------------- */

pub fn parse_json(input: &str) -> Result<Json, String> {
    let bytes = input.as_bytes();
    let mut pos = 0usize;
    let value = parse_value(bytes, &mut pos)?;
    skip_ws(bytes, &mut pos);
    if pos != bytes.len() {
        return Err("trailing characters in JSON".to_string());
    }
    Ok(value)
}

fn skip_ws(b: &[u8], p: &mut usize) {
    while *p < b.len() && matches!(b[*p], b' ' | b'\t' | b'\r' | b'\n') {
        *p += 1;
    }
}

fn parse_value(b: &[u8], p: &mut usize) -> Result<Json, String> {
    skip_ws(b, p);
    let c = *b
        .get(*p)
        .ok_or_else(|| "unexpected end of JSON".to_string())?;
    match c {
        b'{' => {
            *p += 1;
            let mut fields = Vec::new();
            skip_ws(b, p);
            if b.get(*p) == Some(&b'}') {
                *p += 1;
                return Ok(Json::Obj(fields));
            }
            loop {
                skip_ws(b, p);
                let key = parse_string(b, p)?;
                skip_ws(b, p);
                if b.get(*p) != Some(&b':') {
                    return Err("expected ':' in JSON object".to_string());
                }
                *p += 1;
                let value = parse_value(b, p)?;
                fields.push((key, value));
                skip_ws(b, p);
                match b.get(*p) {
                    Some(b',') => *p += 1,
                    Some(b'}') => {
                        *p += 1;
                        break;
                    }
                    _ => return Err("expected ',' or '}' in JSON object".to_string()),
                }
            }
            Ok(Json::Obj(fields))
        }
        b'[' => {
            *p += 1;
            let mut items = Vec::new();
            skip_ws(b, p);
            if b.get(*p) == Some(&b']') {
                *p += 1;
                return Ok(Json::Arr(items));
            }
            loop {
                let value = parse_value(b, p)?;
                items.push(value);
                skip_ws(b, p);
                match b.get(*p) {
                    Some(b',') => *p += 1,
                    Some(b']') => {
                        *p += 1;
                        break;
                    }
                    _ => return Err("expected ',' or ']' in JSON array".to_string()),
                }
            }
            Ok(Json::Arr(items))
        }
        b'"' => Ok(Json::Str(parse_string(b, p)?)),
        b't' => {
            if b[*p..].starts_with(b"true") {
                *p += 4;
                Ok(Json::Bool(true))
            } else {
                Err("invalid JSON token".to_string())
            }
        }
        b'f' => {
            if b[*p..].starts_with(b"false") {
                *p += 5;
                Ok(Json::Bool(false))
            } else {
                Err("invalid JSON token".to_string())
            }
        }
        b'n' => {
            if b[*p..].starts_with(b"null") {
                *p += 4;
                Ok(Json::Null)
            } else {
                Err("invalid JSON token".to_string())
            }
        }
        b'-' | b'0'..=b'9' => {
            let start = *p;
            if b[*p] == b'-' {
                *p += 1;
            }
            while *p < b.len() && b[*p].is_ascii_digit() {
                *p += 1;
            }
            let s = std::str::from_utf8(&b[start..*p]).map_err(|e| e.to_string())?;
            let n = s
                .parse::<i64>()
                .map_err(|e| format!("invalid JSON number: {}", e))?;
            Ok(Json::Num(n))
        }
        _ => Err(format!("unexpected JSON character '{}'", c as char)),
    }
}

fn parse_string(b: &[u8], p: &mut usize) -> Result<String, String> {
    if b.get(*p) != Some(&b'"') {
        return Err("expected JSON string".to_string());
    }
    *p += 1;
    let mut out = String::new();
    while *p < b.len() {
        let c = b[*p];
        *p += 1;
        match c {
            b'"' => return Ok(out),
            b'\\' => {
                let esc = *b.get(*p).ok_or_else(|| "bad escape".to_string())?;
                *p += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{08}'),
                    b'f' => out.push('\u{0c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex = std::str::from_utf8(
                            b.get(*p..*p + 4)
                                .ok_or_else(|| "bad unicode escape".to_string())?,
                        )
                        .map_err(|e| e.to_string())?;
                        let code = u32::from_str_radix(hex, 16)
                            .map_err(|e| format!("bad unicode escape: {e}"))?;
                        *p += 4;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if b.get(*p) != Some(&b'\\') || b.get(*p + 1) != Some(&b'u') {
                                return Err("unpaired high surrogate in JSON string".to_string());
                            }
                            let low_hex = std::str::from_utf8(
                                b.get(*p + 2..*p + 6)
                                    .ok_or_else(|| "bad unicode escape".to_string())?,
                            )
                            .map_err(|e| e.to_string())?;
                            let low = u32::from_str_radix(low_hex, 16)
                                .map_err(|e| format!("bad unicode escape: {e}"))?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("invalid low surrogate in JSON string".to_string());
                            }
                            *p += 6;
                            let scalar = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                            let ch = char::from_u32(scalar)
                                .ok_or_else(|| "invalid unicode scalar".to_string())?;
                            out.push(ch);
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return Err("unpaired low surrogate in JSON string".to_string());
                        } else if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                        } else {
                            return Err("invalid unicode escape".to_string());
                        }
                    }
                    _ => return Err("unknown JSON escape".to_string()),
                }
            }
            _ => {
                let rest = std::str::from_utf8(&b[*p - 1..]).map_err(|e| e.to_string())?;
                let ch = rest.chars().next().ok_or_else(|| "bad utf8".to_string())?;
                out.push(ch);
                *p += ch.len_utf8() - 1;
            }
        }
    }
    Err("unterminated JSON string".to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub struct HarnessResult {
    pub obligation_id: String,
    pub target: String,
    pub status: String,
    pub seed: i64,
    pub attempts: i64,
    pub accepted: i64,
    pub min_accepted: i64,
    pub shrunk_input: Option<Json>,
    pub witness_input: Option<Json>,
    pub reason: Option<String>,
}

pub fn parse_result_lines(output: &str) -> Vec<HarnessResult> {
    let mut results = Vec::new();
    for raw in output.lines() {
        let mut line = raw.trim();
        if let Some(rest) = line.strip_prefix('#') {
            line = rest.trim_start();
        }
        // Rust test harnesses / Node TAP may prefix diagnostics with `test ...`.
        let Some(idx) = line.find(RESULT_PREFIX) else {
            continue;
        };
        let payload_raw = line[idx + RESULT_PREFIX.len()..].trim();
        // Node's TAP reporter escapes `#` inside diagnostic comments as `\#`;
        // undo that before parsing the JSON result line.
        let payload_unescaped = payload_raw.replace("\\#", "#");
        let payload = payload_unescaped.as_str();
        let Ok(json) = parse_json(payload) else {
            continue;
        };
        let Json::Obj(fields) = json else {
            continue;
        };
        let get =
            |key: &str| -> Option<&Json> { fields.iter().find(|(k, _)| k == key).map(|(_, v)| v) };
        let str_field = |key: &str| -> Option<String> {
            match get(key) {
                Some(Json::Str(s)) => Some(s.clone()),
                _ => None,
            }
        };
        let num_field = |key: &str| -> Option<i64> {
            match get(key) {
                Some(Json::Num(n)) => Some(*n),
                _ => None,
            }
        };
        let Some(obligation_id) = str_field("obligation_id") else {
            continue;
        };
        let Some(target) = str_field("target") else {
            continue;
        };
        let Some(status) = str_field("status") else {
            continue;
        };
        let Some(seed) = num_field("seed") else {
            continue;
        };
        let Some(attempts) = num_field("attempts") else {
            continue;
        };
        let Some(accepted) = num_field("accepted") else {
            continue;
        };
        let Some(min_accepted) = num_field("min_accepted") else {
            continue;
        };
        let shrunk_input = match get("shrunk_input") {
            Some(Json::Null) | None => None,
            Some(v) => Some(v.clone()),
        };
        let witness_input = match get("witness_input") {
            Some(Json::Null) | None => None,
            Some(v) => Some(v.clone()),
        };
        let reason = match get("reason") {
            Some(Json::Str(s)) if !s.is_empty() => Some(s.clone()),
            _ => None,
        };
        results.push(HarnessResult {
            obligation_id,
            target,
            status,
            seed,
            attempts,
            accepted,
            min_accepted,
            shrunk_input,
            witness_input,
            reason,
        });
    }
    results
}

pub fn parse_candidate_lines(output: &str) -> Vec<Json> {
    let mut results = Vec::new();
    for raw in output.lines() {
        let mut line = raw.trim();
        if let Some(rest) = line.strip_prefix('#') {
            line = rest.trim_start();
        }
        let Some(idx) = line.find(CANDIDATE_PREFIX) else {
            continue;
        };
        let payload = line[idx + CANDIDATE_PREFIX.len()..].trim();
        if let Ok(json) = parse_json(payload) {
            results.push(json);
        }
    }
    results
}

pub fn harness_expected_ids(spec: &HarnessSpec) -> BTreeSet<String> {
    spec.supported_ids.iter().cloned().collect()
}

pub fn json_to_string(value: &Json) -> String {
    value.to_string()
}

/// Escape a string as a target-language string literal (shared helper for
/// target modules that need a double-quoted literal).
pub fn double_quote(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn int_lit_to_i64(lit: &IntLit) -> Option<i64> {
    lit.to_i128().and_then(|v| i64::try_from(v).ok())
}

/* ------------------------------ runner --------------------------------- */

pub struct RunnerOutcome {
    pub output: String,
    pub unavailable: bool,
    pub error: Option<String>,
}

impl RunnerOutcome {
    pub fn results(&self) -> Vec<HarnessResult> {
        parse_result_lines(&self.output)
    }
}

fn combine_output(out: &std::process::Output) -> String {
    let mut s = String::new();
    s.push_str(&String::from_utf8_lossy(&out.stdout));
    if !out.stderr.is_empty() {
        s.push('\n');
        s.push_str(&String::from_utf8_lossy(&out.stderr));
    }
    s
}

fn spawn_outcome(
    cmd: &mut std::process::Command,
    cwd: &Path,
) -> Result<std::process::Output, RunnerOutcome> {
    cmd.current_dir(cwd);
    match cmd.output() {
        Ok(out) => Ok(out),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(RunnerOutcome {
            output: String::new(),
            unavailable: true,
            error: None,
        }),
        Err(e) => Err(RunnerOutcome {
            output: String::new(),
            unavailable: false,
            error: Some(format!("failed to run harness: {e}")),
        }),
    }
}

pub fn target_filename(target: &str, base: &str, single: bool) -> String {
    match target {
        "ts" => format!("verify_{}.test.ts", base),
        "py" => format!("test_verify_{}.py", base),
        "go" => format!("verify_{}_test.go", base),
        "c" => {
            if single {
                "verify_test.c".to_string()
            } else {
                format!("verify_{}_test.c", base)
            }
        }
        "rs" => {
            if single {
                "verify_test.rs".to_string()
            } else {
                format!("verify_{}_test.rs", base)
            }
        }
        _ => format!("verify_{}_test.txt", base),
    }
}

pub struct HarnessLock {
    path: PathBuf,
    token: String,
}
impl Drop for HarnessLock {
    fn drop(&mut self) {
        if lock_owner_token(&self.path).as_deref() == Some(self.token.as_str()) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

static LOCK_RECLAIM_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn default_harness_lock_path() -> PathBuf {
    std::env::temp_dir().join("lt-verify-rust-harness.lock")
}

fn default_harness_lock_timeout() -> std::time::Duration {
    std::env::var("LT_VERIFY_HARNESS_LOCK_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(std::time::Duration::from_millis)
        .unwrap_or_else(|| std::time::Duration::from_secs(180))
}

fn lock_owner_pid(path: &Path) -> Option<u32> {
    let text = fs::read_to_string(path.join("owner")).ok()?;
    text.lines().next()?.trim().parse::<u32>().ok()
}

fn lock_owner_token(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path.join("owner")).ok()?;
    text.lines().nth(1).map(|line| line.trim().to_string())
}

struct ReclaimGuard {
    path: PathBuf,
}
impl ReclaimGuard {
    fn try_acquire(lock_path: &Path) -> Option<Self> {
        let parent = lock_path.parent().unwrap_or_else(|| Path::new("."));
        let name = lock_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("lock");
        let path = parent.join(format!(".{name}.reclaim"));
        fs::create_dir(&path).ok().map(|()| ReclaimGuard { path })
    }
}
impl Drop for ReclaimGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn process_is_alive(pid: u32) -> Option<bool> {
    if pid == std::process::id() {
        return Some(true);
    }
    #[cfg(target_os = "linux")]
    {
        let proc_root = Path::new("/proc");
        if proc_root.exists() {
            let proc_dir = proc_root.join(pid.to_string());
            if !proc_dir.exists() {
                return Some(false);
            }
            if let Ok(stat) = fs::read_to_string(proc_dir.join("stat")) {
                if let Some(idx) = stat.rfind(')') {
                    let rest = stat[idx + 1..].trim_start();
                    if rest.starts_with('Z') || rest.starts_with('X') {
                        return Some(false);
                    }
                }
            }
            return Some(true);
        }
    }
    None
}

fn lock_is_stale(path: &Path) -> bool {
    if let Some(pid) = lock_owner_pid(path) {
        match process_is_alive(pid) {
            Some(alive) => return !alive,
            None => {
                // Cannot probe process liveness here; fall back to age.
                let owner = path.join("owner");
                return fs::metadata(&owner)
                    .or_else(|_| fs::metadata(path))
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age > std::time::Duration::from_secs(300));
            }
        }
    }
    // Owner file may still be being written by a live winner; only reclaim a
    // corrupt/empty lock directory after a generous grace period.
    fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age > std::time::Duration::from_secs(30))
}

fn try_reclaim_stale_lock(path: &Path) -> bool {
    let Some(_guard) = ReclaimGuard::try_acquire(path) else {
        return false;
    };
    // Re-check under the per-lock reclaim guard so two waiters cannot both
    // act on a stale observation and move a freshly acquired live lock.
    if !lock_is_stale(path) {
        return false;
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("lock");
    let seq = LOCK_RECLAIM_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let stale = parent.join(format!(".{}.stale-{}-{}", name, std::process::id(), seq));
    if fs::rename(path, &stale).is_err() {
        return false;
    }
    // Verify the moved directory still matches the stale observation; if a
    // live owner appeared between checks, restore it rather than deleting it.
    if !lock_is_stale(&stale) {
        let _ = fs::rename(&stale, path);
        return false;
    }
    let _ = fs::remove_dir_all(&stale);
    true
}

pub fn acquire_harness_lock_at(
    path: &Path,
    timeout: std::time::Duration,
) -> Result<HarnessLock, String> {
    let start = std::time::Instant::now();
    loop {
        match fs::create_dir(path) {
            Ok(()) => {
                let seq = LOCK_RECLAIM_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let token = format!(
                    "{}-{}-{}-{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0),
                    seq,
                    path.display()
                );
                if let Err(e) = fs::write(
                    path.join("owner"),
                    format!("{}\n{}\n", std::process::id(), token),
                ) {
                    let _ = fs::remove_dir_all(path);
                    return Err(format!(
                        "failed to write harness lock owner {}: {e}",
                        path.display()
                    ));
                }
                return Ok(HarnessLock {
                    path: path.to_path_buf(),
                    token,
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if lock_is_stale(path) && try_reclaim_stale_lock(path) {
                    continue;
                }
                if start.elapsed() >= timeout {
                    return Err(format!(
                        "timed out after {:?} waiting for harness lock {}",
                        timeout,
                        path.display()
                    ));
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => {
                return Err(format!(
                    "failed to create harness lock {}: {e}",
                    path.display()
                ))
            }
        }
    }
}

pub fn acquire_harness_lock() -> Result<HarnessLock, String> {
    acquire_harness_lock_at(&default_harness_lock_path(), default_harness_lock_timeout())
}

pub fn run_harness(
    target: &str,
    workspace: &Path,
    harness_path: &Path,
    harness_filename: &str,
) -> RunnerOutcome {
    run_harness_with_lock(
        target,
        workspace,
        harness_path,
        harness_filename,
        &default_harness_lock_path(),
        default_harness_lock_timeout(),
    )
}

fn run_harness_with_lock(
    target: &str,
    workspace: &Path,
    harness_path: &Path,
    harness_filename: &str,
    lock_path: &Path,
    lock_timeout: std::time::Duration,
) -> RunnerOutcome {
    match target {
        "ts" => {
            let mut cmd = std::process::Command::new("node");
            cmd.arg("--experimental-strip-types")
                .arg("--test")
                .arg(harness_path);
            cmd.env_remove("NODE_TEST_CONTEXT");
            match spawn_outcome(&mut cmd, workspace) {
                Ok(out) => RunnerOutcome {
                    output: combine_output(&out),
                    unavailable: false,
                    error: None,
                },
                Err(o) => o,
            }
        }
        "py" => {
            let mut cmd = std::process::Command::new("python3");
            cmd.arg(harness_path);
            match spawn_outcome(&mut cmd, workspace) {
                Ok(out) => RunnerOutcome {
                    output: combine_output(&out),
                    unavailable: false,
                    error: None,
                },
                Err(o) => o,
            }
        }
        "go" => {
            let mut cmd = std::process::Command::new("go");
            cmd.arg("test").arg("-v").arg(harness_filename);
            match spawn_outcome(&mut cmd, workspace) {
                Ok(out) => RunnerOutcome {
                    output: combine_output(&out),
                    unavailable: false,
                    error: None,
                },
                Err(o) => o,
            }
        }
        "c" => {
            let mut sources: Vec<PathBuf> = Vec::new();
            if let Ok(entries) = fs::read_dir(workspace) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|s| s.to_str()) == Some("c")
                        && p.file_name().and_then(|s| s.to_str()) != Some(harness_filename)
                    {
                        sources.push(p);
                    }
                }
            }
            sources.sort();
            let exe = workspace.join("lt_verify_harness_bin");
            let mut compile = std::process::Command::new("cc");
            compile
                .arg("-std=c11")
                .arg("-I")
                .arg(workspace)
                .arg(harness_path)
                .args(&sources)
                .arg("-lm")
                .arg("-o")
                .arg(&exe);
            match spawn_outcome(&mut compile, workspace) {
                Ok(out) => {
                    if !out.status.success() {
                        return RunnerOutcome {
                            output: combine_output(&out),
                            unavailable: false,
                            error: Some("C harness compilation failed".to_string()),
                        };
                    }
                }
                Err(o) => return o,
            }
            let mut run = std::process::Command::new(&exe);
            match spawn_outcome(&mut run, workspace) {
                Ok(out) => RunnerOutcome {
                    output: combine_output(&out),
                    unavailable: false,
                    error: None,
                },
                Err(o) => o,
            }
        }
        "rs" => {
            let _lock = match acquire_harness_lock_at(lock_path, lock_timeout) {
                Ok(lock) => lock,
                Err(err) => {
                    return RunnerOutcome {
                        output: String::new(),
                        unavailable: false,
                        error: Some(err),
                    };
                }
            };
            let stem = Path::new(harness_filename)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("verify_test");
            let mut cmd = std::process::Command::new("cargo");
            cmd.env("CARGO_BUILD_JOBS", "1")
                .env("CARGO_INCREMENTAL", "0")
                .env("CARGO_PROFILE_TEST_DEBUG", "0")
                .env("CARGO_PROFILE_DEV_DEBUG", "0")
                .arg("test")
                .arg("--manifest-path")
                .arg(workspace.join("Cargo.toml"))
                .arg("--test")
                .arg(stem)
                .arg("--")
                .arg("--nocapture");
            match spawn_outcome(&mut cmd, workspace) {
                Ok(out) => RunnerOutcome {
                    output: combine_output(&out),
                    unavailable: false,
                    error: None,
                },
                Err(o) => o,
            }
        }
        other => RunnerOutcome {
            output: String::new(),
            unavailable: false,
            error: Some(format!("unknown target {}", other)),
        },
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_lock_path(tag: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        std::env::temp_dir().join(format!(
            "lt-verify-harness-lock-{}-{}-{}",
            tag,
            std::process::id(),
            n
        ))
    }

    #[test]
    fn stale_lock_with_dead_owner_is_reclaimed() {
        let path = temp_lock_path("stale");
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        // No live process owns this PID on Linux (/proc/<max> is absent).
        let owner_path = path.join("owner");
        fs::write(&owner_path, "4294967295\n").unwrap();
        #[cfg(not(target_os = "linux"))]
        {
            // Non-Linux liveness falls back to owner-file age; age it past the
            // stale threshold so the reclaim path is exercised portably.
            let file = fs::OpenOptions::new()
                .write(true)
                .open(&owner_path)
                .unwrap();
            let old = std::time::SystemTime::now() - std::time::Duration::from_secs(601);
            let _ = file.set_modified(old);
        }
        let start = Instant::now();
        let lock = acquire_harness_lock_at(&path, Duration::from_secs(5))
            .expect("stale lock must be reclaimed");
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "stale reclaim took too long: {:?}",
            start.elapsed()
        );
        assert!(path.join("owner").exists());
        drop(lock);
        assert!(!path.exists(), "lock directory must be removed on drop");
    }

    #[test]
    fn live_lock_times_out_instead_of_unlocking() {
        let path = temp_lock_path("timeout");
        let _ = fs::remove_dir_all(&path);
        let first = acquire_harness_lock_at(&path, Duration::from_secs(1)).unwrap();
        let start = Instant::now();
        let err = acquire_harness_lock_at(&path, Duration::from_millis(120))
            .err()
            .expect("second acquisition must time out");
        assert!(err.contains("timed out"), "unexpected error: {err}");
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "timeout was not bounded: {:?}",
            start.elapsed()
        );
        drop(first);
        assert!(!path.exists());
    }

    #[test]
    fn run_harness_lock_timeout_returns_error_not_unlocked_run() {
        let path = temp_lock_path("run_harness");
        let _ = fs::remove_dir_all(&path);
        let _held = acquire_harness_lock_at(&path, Duration::from_secs(1)).unwrap();
        let workspace = std::env::temp_dir();
        let harness = workspace.join("missing_harness.rs");
        let outcome = run_harness_with_lock(
            "rs",
            &workspace,
            &harness,
            "missing_harness.rs",
            &path,
            Duration::from_millis(80),
        );
        assert!(
            outcome
                .error
                .as_deref()
                .is_some_and(|e| e.contains("timed out")),
            "expected lock timeout error, got error={:?} output={:?}",
            outcome.error,
            outcome.output
        );
        assert!(outcome.output.is_empty());
    }
}
