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
use lt_hir::{check_entries, FsLoader};
use lt_ir::IrProgram;
use std::collections::{BTreeMap, BTreeSet};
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
        is_api: bool,
        is_export: bool,
        fields: Vec<(String, DescNode)>,
    },
    Enum {
        name: String,
        module_name: String,
        is_api: bool,
        is_export: bool,
        variants: Vec<(String, Vec<DescNode>)>,
    },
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

fn target_type_string(
    target: &str,
    ir: &IrProgram,
    module: &lt_ir::IrModule,
    ty: &lt_hir::Ty,
) -> Option<String> {
    Some(match target {
        "ts" => lt_emit_ts::native_contract_type(ir, module, ty),
        "py" => lt_emit_py::native_contract_type(ir, module, ty),
        "go" => lt_emit_go::native_contract_type(ir, module, ty),
        "c" => lt_emit_c::native_contract_type(ir, module, ty),
        "rs" => lt_emit_rs::native_contract_type(ir, module, ty),
        _ => return None,
    })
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
    stack: &mut Vec<(usize, String)>,
) -> Result<DescNode, String> {
    if depth > 8 {
        return Err("unsupported recursive/too-deep composite type".to_string());
    }
    let target_ty = target_type_string(target, ir, module, ty)
        .ok_or_else(|| format!("unknown target {}", target))?;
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
            let child = desc_from_ty(target, ir, module, inner, depth + 1, stack)?;
            Desc::Option(Box::new(child))
        }
        lt_hir::Ty::Result(ok, err) => {
            let ok_node = desc_from_ty(target, ir, module, ok, depth + 1, stack)?;
            let err_node = desc_from_ty(target, ir, module, err, depth + 1, stack)?;
            Desc::Result(Box::new(ok_node), Box::new(err_node))
        }
        lt_hir::Ty::List(inner) => {
            let child = desc_from_ty(target, ir, module, inner, depth + 1, stack)?;
            Desc::List(Box::new(child))
        }
        lt_hir::Ty::Map(key, value) => {
            let key_node = desc_from_ty(target, ir, module, key, depth + 1, stack)?;
            let value_node = desc_from_ty(target, ir, module, value, depth + 1, stack)?;
            Desc::Map(Box::new(key_node), Box::new(value_node))
        }
        lt_hir::Ty::Dict(value) => {
            let value_node = desc_from_ty(target, ir, module, value, depth + 1, stack)?;
            Desc::Dict(Box::new(value_node))
        }
        lt_hir::Ty::Set(inner) => {
            let item_node = desc_from_ty(target, ir, module, inner, depth + 1, stack)?;
            Desc::Set(Box::new(item_node))
        }
        lt_hir::Ty::Named(name, args) => {
            if !args.is_empty() {
                return Err(format!("unsupported generic named type {}", name.name));
            }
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
                    module_name,
                    is_api: false,
                    is_export: false,
                    variants: variants.into_iter().map(|v| (v, Vec::new())).collect(),
                }
            } else if name.module != module.id {
                return Err(format!("unsupported cross-module named type {}", name.name));
            } else if let Some(st) = ir
                .modules
                .get(name.module)
                .and_then(|m| m.structs.iter().find(|s| s.name == name.name))
            {
                if !st.generics.is_empty() {
                    return Err(format!("unsupported generic struct {}", st.name));
                }
                let key = (name.module, name.name.clone());
                if stack.contains(&key) {
                    return Err(format!("recursive struct {}", st.name));
                }
                stack.push(key);
                let mut fields = Vec::new();
                for field in &st.fields {
                    let child = desc_from_ty(target, ir, module, &field.ty, depth + 1, stack)?;
                    fields.push((field.name.clone(), child));
                }
                stack.pop();
                Desc::Struct {
                    name: st.name.clone(),
                    module_name: module.name.clone(),
                    is_api: st.is_api,
                    is_export: st.is_export,
                    fields,
                }
            } else if let Some(en) = ir
                .modules
                .get(name.module)
                .and_then(|m| m.enums.iter().find(|e| e.name == name.name))
            {
                if !en.generics.is_empty() {
                    return Err(format!("unsupported generic enum {}", en.name));
                }
                let key = (name.module, name.name.clone());
                if stack.contains(&key) {
                    return Err(format!("recursive enum {}", en.name));
                }
                stack.push(key);
                let mut variants = Vec::new();
                for variant in &en.variants {
                    let mut payload = Vec::new();
                    for pty in &variant.payload {
                        payload.push(desc_from_ty(target, ir, module, pty, depth + 1, stack)?);
                    }
                    variants.push((variant.name.clone(), payload));
                }
                stack.pop();
                Desc::Enum {
                    name: en.name.clone(),
                    module_name: module.name.clone(),
                    is_api: en.is_api,
                    is_export: en.is_export,
                    variants,
                }
            } else {
                return Err(format!("unsupported named type {}", name.name));
            }
        }
        other => return Err(format!("unsupported native parameter type {other}")),
    };
    Ok(DescNode {
        desc,
        ty: ty.clone(),
        target_ty,
        module_id: module.id,
    })
}

fn collection_method_arity(method: &str) -> Option<&'static [usize]> {
    match method {
        "len" | "keys" | "values" | "entries" | "is_some" | "is_none" | "is_ok" | "is_err" => {
            Some(&[0])
        }
        "get" | "contains" | "contains_key" | "remove" | "union" | "intersect" | "difference"
        | "unwrap_or" => Some(&[1]),
        "insert" => Some(&[1, 2]),
        _ => None,
    }
}

fn coll_method_args_supported(e: &Expr, names: &BTreeSet<String>, pkg: &Package) -> bool {
    match &e.kind {
        ExprKind::Call { callee, args } => {
            let method = match &callee.kind {
                ExprKind::Field { base, name } => {
                    if !expr_supported(base, names, pkg) {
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
                    if !expr_supported(&base, names, pkg) {
                        return false;
                    }
                    parts.last().map(|s| s.as_str()).unwrap_or("")
                }
                _ => return false,
            };
            let Some(arities) = collection_method_arity(method) else {
                return false;
            };
            arities.contains(&args.len()) && args.iter().all(|a| expr_supported(&a.e, names, pkg))
        }
        _ => false,
    }
}

fn struct_field_order(name: &str, pkg: &Package) -> Option<Vec<String>> {
    if name == "Entry" {
        return Some(vec!["key".to_string(), "value".to_string()]);
    }
    pkg.find_struct(name)
        .map(|st| st.fields.iter().map(|(fname, _)| fname.clone()).collect())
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
        crate::ast::Pattern::Struct { fields, .. } => {
            fields.iter().all(|(_, inner)| pattern_supported(inner))
        }
        crate::ast::Pattern::Or(alts) => alts.iter().all(pattern_supported),
        crate::ast::Pattern::Variant { args, .. } => args.iter().all(pattern_supported),
    }
}

fn pattern_bindings(p: &crate::ast::Pattern, out: &mut BTreeSet<String>) {
    match p {
        crate::ast::Pattern::Wildcard | crate::ast::Pattern::NoneLit => {}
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

fn match_body_expr(body: &crate::ast::MatchBody) -> Option<&Expr> {
    match body {
        crate::ast::MatchBody::Expr(e) => Some(e),
        crate::ast::MatchBody::Block(stmts) => single_expr_stmt(stmts),
    }
}

fn expr_supported(e: &Expr, names: &BTreeSet<String>, pkg: &Package) -> bool {
    match &e.kind {
        ExprKind::Num(_) | ExprKind::Bool(_) | ExprKind::Str(_) => true,
        ExprKind::Try(inner) => expr_supported(inner, names, pkg),
        ExprKind::Match { scrutinee, arms } => {
            expr_supported(scrutinee, names, pkg)
                && arms.iter().all(|arm| {
                    if !pattern_supported(&arm.pattern) {
                        return false;
                    }
                    let mut arm_names = names.clone();
                    pattern_bindings(&arm.pattern, &mut arm_names);
                    arm.guard
                        .as_ref()
                        .map(|g| expr_supported(g, &arm_names, pkg))
                        .unwrap_or(true)
                        && match_body_expr(&arm.body)
                            .map(|b| expr_supported(b, &arm_names, pkg))
                            .unwrap_or(false)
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
            }
            if parts.len() == 2 {
                let ty = parts[0].as_str();
                let variant = parts[1].as_str();
                if ty == "NumError" {
                    return matches!(
                        variant,
                        "DivisionByZero" | "Overflow" | "ScaleOverflow" | "NonTerminating"
                    );
                }
                if ty == "Rounding" {
                    return matches!(variant, "HalfEven" | "HalfUp" | "Trunc" | "Floor" | "Ceil");
                }
                if let Some(en) = pkg.find_enum(ty) {
                    return en
                        .variants
                        .iter()
                        .any(|(v, p)| v == variant && p.is_empty());
                }
            }
            false
        }
        ExprKind::Un { op, e } => matches!(op.as_str(), "-" | "!") && expr_supported(e, names, pkg),
        ExprKind::Bin { op, l, r } => {
            matches!(
                op.as_str(),
                "+" | "-" | "*" | "/" | "%" | "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||"
            ) && expr_supported(l, names, pkg)
                && expr_supported(r, names, pkg)
        }
        ExprKind::Call { callee, args } => {
            if let ExprKind::Field { base: _, name } = &callee.kind {
                if collection_method_arity(name).is_some() {
                    return coll_method_args_supported(e, names, pkg);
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
                    return expr_supported(&args[0].e, names, pkg);
                }
                if parts.len() >= 2
                    && (names.contains(&parts[0]) || pkg.find_binding(&parts[0]).is_some())
                    && collection_method_arity(parts.last().map(|s| s.as_str()).unwrap_or(""))
                        .is_some()
                {
                    return coll_method_args_supported(e, names, pkg);
                }
                if parts.len() == 1 {
                    if let Some(fields) = struct_field_order(&parts[0], pkg) {
                        return call_args_match_fields(args, &fields)
                            && args.iter().all(|a| expr_supported(&a.e, names, pkg));
                    }
                }
                if args.iter().all(|a| expr_supported(&a.e, names, pkg)) {
                    if let Some(last) = parts.last() {
                        if parts.len() == 1
                            && matches!(last.as_str(), "Some" | "Ok" | "Err")
                            && args.len() == 1
                        {
                            return true;
                        }
                    }
                    if parts.len() == 2 {
                        let ty = parts[0].as_str();
                        let variant = parts[1].as_str();
                        if let Some(en) = pkg.find_enum(ty) {
                            return en
                                .variants
                                .iter()
                                .any(|(v, p)| v == variant && p.len() == args.len());
                        }
                    }
                }
            }
            false
        }
        ExprKind::Field { base, .. } => expr_supported(base, names, pkg),
        ExprKind::Index { base, index } => {
            expr_supported(base, names, pkg) && expr_supported(index, names, pkg)
        }
        ExprKind::List(items) => items.iter().all(|item| expr_supported(item, names, pkg)),
        ExprKind::Map(entries) | ExprKind::Dict(entries) => entries
            .iter()
            .all(|(k, v)| expr_supported(k, names, pkg) && expr_supported(v, names, pkg)),
        ExprKind::If {
            cond,
            then_body,
            else_body,
        } => {
            let then_expr = single_expr_stmt(then_body);
            let else_expr = else_body.as_deref().and_then(single_expr_stmt);
            match (then_expr, else_expr) {
                (Some(t), Some(f)) => {
                    expr_supported(cond, names, pkg)
                        && expr_supported(t, names, pkg)
                        && expr_supported(f, names, pkg)
                }
                _ => false,
            }
        }
        _ => false,
    }
}

fn single_expr_stmt(body: &[crate::ast::Stmt]) -> Option<&Expr> {
    if body.len() != 1 {
        return None;
    }
    match &body[0] {
        crate::ast::Stmt::Expr(e) => Some(e),
        crate::ast::Stmt::Return(Some(e)) => Some(e),
        _ => None,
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
    fn add_enum(name: &str, pkg: &Package, out: &mut Vec<(String, Vec<String>)>) {
        if let Some(en) = pkg.find_enum(name) {
            if !out.iter().any(|(n, _)| n == &en.name) {
                out.push((
                    en.name.clone(),
                    en.variants.iter().map(|(v, _)| v.clone()).collect(),
                ));
            }
        }
    }
    fn walk_expr(e: &Expr, pkg: &Package, out: &mut Vec<(String, Vec<String>)>) {
        match &e.kind {
            ExprKind::Path(parts) => {
                if parts.len() >= 2 {
                    add_enum(&parts[0], pkg, out);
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
            Desc::Enum { name, variants, .. } => {
                let tags: Vec<String> = variants.iter().map(|(v, _)| v.clone()).collect();
                if !out.iter().any(|(n, _)| n == name) {
                    out.push((name.clone(), tags));
                }
                for (_, ps) in variants {
                    for p in ps {
                        walk(p, out);
                    }
                }
            }
            Desc::Num { .. } | Desc::Bool | Desc::Str | Desc::Unit => {}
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
            "NumError",
            vec![
                "DivisionByZero",
                "Overflow",
                "ScaleOverflow",
                "NonTerminating",
            ],
        ),
        (
            "Rounding",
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
            let mut stack = Vec::new();
            let node = match desc_from_ty(target, ir, module, &ir_fn.params[idx].ty, 0, &mut stack)
            {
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
                if !expr_supported(&r.predicate, &rnames, pkg) {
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
        let mut stack = Vec::new();
        let ret_node = match desc_from_ty(target, ir, module, &ir_fn.ret, 0, &mut stack) {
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
                if !expr_supported(&c.e, &names, pkg) {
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
    HarnessSpec {
        target: target.to_string(),
        file: file.to_string(),
        attempts,
        min_accepted,
        procs,
        supported_ids,
        skipped_ids,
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

fn render_expr(
    syntax: &dyn Syntax,
    e: &Expr,
    bindings: &BTreeMap<String, String>,
    pkg: &Package,
) -> Result<String, String> {
    let mut fresh = 0usize;
    render_expr_inner(syntax, e, bindings, pkg, &mut fresh)
}

fn render_expr_inner(
    syntax: &dyn Syntax,
    e: &Expr,
    bindings: &BTreeMap<String, String>,
    pkg: &Package,
    fresh: &mut usize,
) -> Result<String, String> {
    match &e.kind {
        ExprKind::Num(n) => Ok(format!("ltvIntS({})", syntax.quote(&n.to_string()))),
        ExprKind::Bool(b) => Ok(format!("ltvBool({})", syntax.bool_lit(*b))),
        ExprKind::Str(s) => Ok(syntax.str_lit(s)),
        ExprKind::Try(inner) => {
            let code = render_expr_inner(syntax, inner, bindings, pkg, fresh)?;
            Ok(format!("ltvTry({})", code))
        }
        ExprKind::Match { scrutinee, arms } => {
            let temp = format!("__ltv_m{}", *fresh);
            *fresh += 1;
            let scrutinee_code = render_expr_inner(syntax, scrutinee, bindings, pkg, fresh)?;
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
                    let g = render_expr_inner(syntax, guard, &arm_bindings, pkg, fresh)?;
                    cond = syntax.and_bool(&cond, &format!("ltvTruth({})", g));
                }
                let body_expr = match &arm.body {
                    crate::ast::MatchBody::Expr(e) => e,
                    crate::ast::MatchBody::Block(body) => single_expr_stmt(body)
                        .ok_or_else(|| "unsupported match arm block in contract".to_string())?,
                };
                let body = render_expr_inner(syntax, body_expr, &arm_bindings, pkg, fresh)?;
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
            if parts.len() == 2 {
                let name = parts[0].as_str();
                let variant = parts[1].as_str();
                if name == "Option" && variant == "None" {
                    return Ok("ltvNone()".to_string());
                }
                return Ok(syntax.variant_lit(name, variant, &[]));
            }
            Err(format!("unsupported path in contract: {:?}", parts))
        }
        ExprKind::Un { op, e } => {
            let inner = render_expr_inner(syntax, e, bindings, pkg, fresh)?;
            match op.as_str() {
                "-" => Ok(format!("ltvNeg({})", inner)),
                "!" => Ok(format!("ltvNot({})", inner)),
                _ => Err(format!("unsupported unary op {}", op)),
            }
        }
        ExprKind::Bin { op, l, r } => {
            let left = render_expr_inner(syntax, l, bindings, pkg, fresh)?;
            let right = render_expr_inner(syntax, r, bindings, pkg, fresh)?;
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
                if name == "len" && args.is_empty() {
                    let b = render_expr_inner(syntax, base, bindings, pkg, fresh)?;
                    return Ok(format!("ltvLen({})", b));
                }
                if collection_method_arity(name).is_some() {
                    let b = render_expr_inner(syntax, base, bindings, pkg, fresh)?;
                    let rendered: Vec<String> = args
                        .iter()
                        .map(|arg| render_expr_inner(syntax, &arg.e, bindings, pkg, fresh))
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
                    let entries = render_expr_inner(syntax, &args[0].e, bindings, pkg, fresh)?;
                    return Ok(format!("ltvMapFrom({})", entries));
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
                    let b = render_expr_inner(syntax, &base, bindings, pkg, fresh)?;
                    let rendered: Vec<String> = args
                        .iter()
                        .map(|arg| render_expr_inner(syntax, &arg.e, bindings, pkg, fresh))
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
                    let b = render_expr_inner(syntax, &base, bindings, pkg, fresh)?;
                    return Ok(format!("ltvLen({})", b));
                }
                if parts.len() == 1 {
                    if let Some(order) = struct_field_order(&parts[0], pkg) {
                        let mut by_name = BTreeMap::new();
                        let mut positional = Vec::new();
                        for arg in args {
                            let code = render_expr_inner(syntax, &arg.e, bindings, pkg, fresh)?;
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
                        return Ok(syntax.struct_lit(&parts[0], &fields));
                    }
                }
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| render_expr_inner(syntax, &arg.e, bindings, pkg, fresh))
                    .collect::<Result<_, _>>()?;
                if parts.len() == 1 {
                    if args.len() == 1 {
                        match parts[0].as_str() {
                            "Some" => return Ok(format!("ltvSome({})", rendered[0])),
                            "Ok" => return Ok(format!("ltvOk({})", rendered[0])),
                            "Err" => return Ok(format!("ltvErr({})", rendered[0])),
                            _ => {}
                        }
                    }
                } else if parts.len() == 2 {
                    let ename = parts[0].as_str();
                    let variant = parts[1].as_str();
                    if ename == "Option" && variant == "Some" && rendered.len() == 1 {
                        return Ok(format!("ltvSome({})", rendered[0]));
                    }
                    if ename == "Result" && variant == "Ok" && rendered.len() == 1 {
                        return Ok(format!("ltvOk({})", rendered[0]));
                    }
                    if ename == "Result" && variant == "Err" && rendered.len() == 1 {
                        return Ok(format!("ltvErr({})", rendered[0]));
                    }
                    return Ok(syntax.variant_lit(ename, variant, &rendered));
                }
            }
            Err("unsupported call in contract".to_string())
        }
        ExprKind::Field { base, name } => {
            let b = render_expr_inner(syntax, base, bindings, pkg, fresh)?;
            Ok(format!("ltvField({}, {})", b, syntax.quote(name)))
        }
        ExprKind::Index { base, index } => {
            let b = render_expr_inner(syntax, base, bindings, pkg, fresh)?;
            let i = render_expr_inner(syntax, index, bindings, pkg, fresh)?;
            Ok(format!("ltvIndex({}, {})", b, i))
        }
        ExprKind::List(items) => {
            let rendered: Vec<String> = items
                .iter()
                .map(|item| render_expr_inner(syntax, item, bindings, pkg, fresh))
                .collect::<Result<_, _>>()?;
            Ok(syntax.list_lit(&rendered))
        }
        ExprKind::Map(entries) | ExprKind::Dict(entries) => {
            let mut pairs = Vec::new();
            for (k, v) in entries {
                let key = render_expr_inner(syntax, k, bindings, pkg, fresh)?;
                let value = render_expr_inner(syntax, v, bindings, pkg, fresh)?;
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
            let c = render_expr_inner(syntax, cond, bindings, pkg, fresh)?;
            let t = single_expr_stmt(then_body)
                .ok_or_else(|| "unsupported if branch in contract".to_string())?;
            let f = else_body
                .as_deref()
                .and_then(single_expr_stmt)
                .ok_or_else(|| "unsupported if branch in contract".to_string())?;
            let te = render_expr_inner(syntax, t, bindings, pkg, fresh)?;
            let fe = render_expr_inner(syntax, f, bindings, pkg, fresh)?;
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
    let entries: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
    let mut loader = FsLoader;
    let checked = check_entries(&entries, &mut loader);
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
        .map(|m| m.name.clone())
        .collect();
    let (mut ir, diagnostics) = lt_ir::lower_program(&checked.program, &checked.types, names);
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

fn write_go_bridges(out_dir: &Path, ir: &IrProgram) -> Result<(), String> {
    for module in &ir.modules {
        let mut out = String::new();
        out.push_str("// Generated by lt-verify: exported wrappers for native Tier 1 harnesses.\n");
        out.push_str(&format!("package {}\n\n", go_package_name(&module.name)));
        if module.functions.is_empty() {
            continue;
        }
        out.push_str("import lt \"linguatungga/lt\"\n\n");
        out.push_str("var _ = lt.Boundary[any]\n\n");
        for (index, function) in module.functions.iter().enumerate() {
            if !function.generics.is_empty() {
                continue;
            }
            let params: Vec<String> = function
                .params
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    format!(
                        "p{i} {}",
                        lt_emit_go::native_contract_type(ir, module, &p.ty)
                    )
                })
                .collect();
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
            out.push_str(&sig);
            if is_unit {
                out.push_str(&format!("\n\t{}({})\n", target, args.join(", ")));
            } else {
                out.push_str(&format!("\n\treturn {}({})\n", target, args.join(", ")));
            }
            out.push_str("}\n\n");
        }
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
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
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

pub fn run_harness(
    target: &str,
    workspace: &Path,
    harness_path: &Path,
    harness_filename: &str,
) -> RunnerOutcome {
    match target {
        "ts" => {
            let mut cmd = std::process::Command::new("node");
            cmd.arg("--test").arg(harness_path);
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
            let stem = Path::new(harness_filename)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("verify_test");
            let mut cmd = std::process::Command::new("cargo");
            cmd.arg("test")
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
