//! Lowering: type-checked AST -> target-neutral IR.

use std::collections::{HashMap, HashSet};

use lt_hir::{
    builtin_enum, fixed_int_for, parse_decimal_literal, parse_decimal_literal_for,
    parse_integer_magnitude, parse_signed_decimal_literal, types::substitute, BindingInfo,
    BoundaryMode, DecimalWidth, EnumInfo, FixedInt, FnInfo, ModuleId, Program, RefineInfo,
    StructInfo, TextType, Ty, TypeName, TypeTable,
};
use lt_syntax::ast::{self, LambdaBody, MatchBody, Pattern};
use lt_syntax::span::line_col_at;
use lt_syntax::{BinOp as AstBinOp, Diagnostic, Span, UnOp as AstUnOp};

use crate::ir::*;

pub struct LowerOutput {
    pub program: IrProgram,
    pub diagnostics: Vec<(ModuleId, Diagnostic)>,
}

pub fn lower(program: &Program, types: &TypeTable, names: Vec<String>) -> LowerOutput {
    lower_with_boundary(program, types, names, BoundaryMode::Convert)
}

pub fn lower_with_boundary(
    program: &Program,
    types: &TypeTable,
    names: Vec<String>,
    default_boundary: BoundaryMode,
) -> LowerOutput {
    let mut modules = Vec::new();
    let mut diagnostics = Vec::new();

    for (module_id, module) in program.modules.iter().enumerate() {
        let mut lowerer = Lowerer {
            program,
            types,
            module: module_id,
            output_name: names[module_id].clone(),
            default_boundary,
            diags: Vec::new(),
            scopes: Vec::new(),
            fn_generics: Vec::new(),
            ret_ty: Ty::Unit,
            lambda_floors: Vec::new(),
            captures: Vec::new(),
            capture_snapshots: Vec::new(),
            capture_stmts: Vec::new(),
            pending: Vec::new(),
            names: source_identifiers(&module.source),
        };

        let mut structs = Vec::new();
        let mut enums = Vec::new();
        let mut handles = Vec::new();
        let mut functions = Vec::new();
        let mut bindings = Vec::new();
        let mut tests = Vec::new();
        let mut refines = Vec::new();

        for item in &module.ast.items {
            match item {
                ast::PackageItem::Struct(decl) => {
                    if let Some(info) = module.structs.iter().find(|s| s.name == decl.name) {
                        structs.push(lowerer.lower_struct(decl, info));
                    }
                }
                ast::PackageItem::Enum(decl) => {
                    if let Some(info) = module.enums.iter().find(|e| e.name == decl.name) {
                        enums.push(lowerer.lower_enum(decl, info));
                    }
                }
                ast::PackageItem::Handle(decl) => {
                    if let Some(info) = module.handles.iter().find(|h| h.name == decl.name) {
                        handles.push(IrHandle {
                            name: info.name.clone(),
                            is_export: info.is_export,
                            is_abi: info.is_abi,
                        });
                    }
                }
                ast::PackageItem::Fn(decl) => {
                    if decl.ghost {
                        continue;
                    }
                    if let Some(info) = module.functions.iter().find(|f| f.name == decl.name) {
                        functions.push(lowerer.lower_fn(decl, info));
                    }
                }
                ast::PackageItem::Binding(decl) => {
                    if let Some(info) = module.bindings.iter().find(|b| b.name == decl.name) {
                        bindings.push(lowerer.lower_binding(decl, info));
                    }
                }
                ast::PackageItem::Test(decl) => {
                    lowerer.scopes.clear();
                    lowerer.scopes.push(HashMap::new());
                    let body = lowerer.block(&decl.body);
                    lowerer.scopes.clear();
                    tests.push(IrTest {
                        title: decl.name.clone(),
                        body,
                    });
                }
                // Refinements keep only the metadata needed for the generated
                // runtime `check_<type>` constructor; models and type aliases
                // stay erased.
                ast::PackageItem::Refine(decl) => {
                    if let Some(info) = module.refines.iter().find(|r| r.name == decl.name) {
                        refines.push(lowerer.lower_refine(decl, info));
                    }
                }
                ast::PackageItem::Alias(_) | ast::PackageItem::VerifyModel(_) => {}
            }
        }

        let capture_snapshots = std::mem::take(&mut lowerer.capture_snapshots);
        diagnostics.extend(lowerer.diags.into_iter().map(|d| (module_id, d)));
        // Bindings are eager and order-independent in the language, but target
        // runtimes evaluate in file order: emit a binding after the bindings it
        // reads (the checker rejects cycles).
        let bindings = order_bindings(bindings, module_id, &functions);

        modules.push(IrModule {
            id: module_id,
            name: names[module_id].clone(),
            is_root: program.dependencies[module.dependency].is_root,
            is_stdlib: module.is_stdlib,
            is_prelude: module.path.to_str() == Some(lt_hir::PRELUDE_PATH),
            is_native: module.is_native,
            native_impl_entry: None,
            structs,
            enums,
            handles,
            functions,
            bindings,
            tests,
            refines,
            capture_snapshots,
        });
    }

    LowerOutput {
        program: IrProgram { modules, names },
        diagnostics,
    }
}

/// Every identifier-looking token in the module source. Generated temporaries
/// must not reuse one of them.
fn source_identifiers(source: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    let mut current = String::new();
    for ch in source.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            current.push(ch);
        } else if !current.is_empty() {
            names.insert(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        names.insert(current);
    }
    names
}

/// Bindings in dependency order: a binding that reads another follows it.
/// A binding also follows bindings read by same-module functions it calls.
fn order_bindings(
    bindings: Vec<IrBinding>,
    module: ModuleId,
    functions: &[IrFn],
) -> Vec<IrBinding> {
    let names: HashSet<String> = bindings.iter().map(|b| b.name.clone()).collect();
    let mut fn_deps: HashMap<String, HashSet<String>> = HashMap::new();
    let mut fn_calls: HashMap<String, HashSet<String>> = HashMap::new();
    for function in functions {
        let mut direct = Vec::new();
        block_deps(&function.body, module, &mut direct);
        fn_deps
            .entry(function.name.clone())
            .or_default()
            .extend(direct);
        let mut calls = HashSet::new();
        collect_fn_calls_block(&function.body, module, &mut calls);
        fn_calls
            .entry(function.name.clone())
            .or_default()
            .extend(calls);
    }
    loop {
        let mut changed = false;
        let names: Vec<String> = fn_deps.keys().cloned().collect();
        for function in names {
            let calls = fn_calls.get(&function).cloned().unwrap_or_default();
            let mut extra = Vec::new();
            for call in calls {
                if let Some(deps) = fn_deps.get(&call) {
                    extra.extend(deps.iter().cloned());
                }
            }
            let entry = fn_deps.entry(function).or_default();
            for dep in extra {
                if entry.insert(dep) {
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }

    let mut pending: Vec<IrBinding> = bindings;
    let mut emitted: HashSet<String> = HashSet::new();
    let mut order: Vec<IrBinding> = Vec::new();
    while !pending.is_empty() {
        let mut rest = Vec::new();
        let mut progressed = false;
        for binding in pending {
            let mut deps = Vec::new();
            binding_deps(&binding.value, module, &mut deps);
            let mut calls = HashSet::new();
            collect_fn_calls_expr(&binding.value, module, &mut calls);
            for call in calls {
                if let Some(extra) = fn_deps.get(&call) {
                    deps.extend(extra.iter().cloned());
                }
            }
            let ready = deps
                .iter()
                .all(|dep| !names.contains(dep) || emitted.contains(dep));
            if ready {
                emitted.insert(binding.name.clone());
                order.push(binding);
                progressed = true;
            } else {
                rest.push(binding);
            }
        }
        if !progressed {
            // A cycle is a checker error; keep the remaining source order.
            order.extend(rest);
            break;
        }
        pending = rest;
    }
    order
}

fn binding_deps(expr: &IrExpr, module: ModuleId, out: &mut Vec<String>) {
    match expr {
        IrExpr::BindingRef {
            module: target,
            name,
            ..
        } => {
            if *target == module {
                out.push(name.clone());
            }
        }
        IrExpr::List { items, .. }
        | IrExpr::Expect { args: items, .. }
        | IrExpr::Json { args: items, .. }
        | IrExpr::NewVariant { args: items, .. }
        | IrExpr::FnCall { args: items, .. }
        | IrExpr::Template { exprs: items, .. } => {
            for item in items {
                binding_deps(item, module, out);
            }
        }
        IrExpr::CallValue { callee, args, .. } => {
            binding_deps(callee, module, out);
            for item in args {
                binding_deps(item, module, out);
            }
        }
        IrExpr::MapFrom { entries, .. } => binding_deps(entries, module, out),
        IrExpr::OrdCmp { left, right, .. }
        | IrExpr::Bin {
            lhs: left,
            rhs: right,
            ..
        } => {
            binding_deps(left, module, out);
            binding_deps(right, module, out);
        }
        IrExpr::DictLit { entries, .. } => {
            for (key, value) in entries {
                binding_deps(key, module, out);
                binding_deps(value, module, out);
            }
        }
        IrExpr::StructNew { args, .. } => {
            for (_, value) in args {
                binding_deps(value, module, out);
            }
        }
        IrExpr::Builtin { receiver, args, .. } => {
            binding_deps(receiver, module, out);
            for arg in args {
                binding_deps(arg, module, out);
            }
        }
        IrExpr::Print { value }
        | IrExpr::ToStr { value, .. }
        | IrExpr::Try { value, .. }
        | IrExpr::Field { base: value, .. }
        | IrExpr::Upcast { value, .. }
        | IrExpr::WrapFnPtr { value, .. }
        | IrExpr::Un { value, .. } => binding_deps(value, module, out),
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            binding_deps(cond, module, out);
            block_deps(then_block, module, out);
            match else_branch {
                Some(IrElse::Block(block)) => block_deps(block, module, out),
                Some(IrElse::If(expr)) => binding_deps(expr, module, out),
                None => {}
            }
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            binding_deps(scrutinee, module, out);
            for arm in arms {
                block_deps(&arm.body, module, out);
                if let Some(guard) = &arm.guard {
                    binding_deps(guard, module, out);
                }
            }
        }
        IrExpr::Lambda { body, .. } => match body {
            IrLambdaBody::Expr(expr) => binding_deps(expr, module, out),
            IrLambdaBody::Block(block) => block_deps(block, module, out),
        },
        _ => {}
    }
}

fn block_deps(block: &IrBlock, module: ModuleId, out: &mut Vec<String>) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Let { value, .. } | IrStmt::Assign { value, .. } => {
                binding_deps(value, module, out)
            }
            IrStmt::Return(Some(value)) | IrStmt::Expr(value) => binding_deps(value, module, out),
            IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => {}
            IrStmt::For { iter, body, .. } => {
                binding_deps(iter, module, out);
                block_deps(body, module, out);
            }
            IrStmt::While { cond, body } => {
                binding_deps(cond, module, out);
                block_deps(body, module, out);
            }
        }
    }
}

fn collect_fn_calls_expr(expr: &IrExpr, module: ModuleId, out: &mut HashSet<String>) {
    match expr {
        IrExpr::FnCall {
            module: target,
            name,
            args,
            ..
        } => {
            if *target == module {
                out.insert(name.clone());
            }
            for arg in args {
                collect_fn_calls_expr(arg, module, out);
            }
        }
        IrExpr::List { items, .. }
        | IrExpr::Expect { args: items, .. }
        | IrExpr::Json { args: items, .. }
        | IrExpr::NewVariant { args: items, .. }
        | IrExpr::Template { exprs: items, .. } => {
            for item in items {
                collect_fn_calls_expr(item, module, out);
            }
        }
        IrExpr::CallValue { callee, args, .. } => {
            collect_fn_calls_expr(callee, module, out);
            for item in args {
                collect_fn_calls_expr(item, module, out);
            }
        }
        IrExpr::MapFrom { entries, .. } => collect_fn_calls_expr(entries, module, out),
        IrExpr::OrdCmp { left, right, .. }
        | IrExpr::Bin {
            lhs: left,
            rhs: right,
            ..
        } => {
            collect_fn_calls_expr(left, module, out);
            collect_fn_calls_expr(right, module, out);
        }
        IrExpr::DictLit { entries, .. } => {
            for (key, value) in entries {
                collect_fn_calls_expr(key, module, out);
                collect_fn_calls_expr(value, module, out);
            }
        }
        IrExpr::StructNew { args, .. } => {
            for (_, value) in args {
                collect_fn_calls_expr(value, module, out);
            }
        }
        IrExpr::Builtin { receiver, args, .. } => {
            collect_fn_calls_expr(receiver, module, out);
            for arg in args {
                collect_fn_calls_expr(arg, module, out);
            }
        }
        IrExpr::Print { value }
        | IrExpr::ToStr { value, .. }
        | IrExpr::Try { value, .. }
        | IrExpr::Field { base: value, .. }
        | IrExpr::Upcast { value, .. }
        | IrExpr::WrapFnPtr { value, .. }
        | IrExpr::Un { value, .. } => collect_fn_calls_expr(value, module, out),
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            collect_fn_calls_expr(cond, module, out);
            collect_fn_calls_block(then_block, module, out);
            match else_branch {
                Some(IrElse::Block(block)) => collect_fn_calls_block(block, module, out),
                Some(IrElse::If(expr)) => collect_fn_calls_expr(expr, module, out),
                None => {}
            }
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            collect_fn_calls_expr(scrutinee, module, out);
            for arm in arms {
                collect_fn_calls_block(&arm.body, module, out);
                if let Some(guard) = &arm.guard {
                    collect_fn_calls_expr(guard, module, out);
                }
            }
        }
        IrExpr::Lambda { body, .. } => match body {
            IrLambdaBody::Expr(expr) => collect_fn_calls_expr(expr, module, out),
            IrLambdaBody::Block(block) => collect_fn_calls_block(block, module, out),
        },
        _ => {}
    }
}

fn collect_fn_calls_block(block: &IrBlock, module: ModuleId, out: &mut HashSet<String>) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Let { value, .. } | IrStmt::Assign { value, .. } => {
                collect_fn_calls_expr(value, module, out)
            }
            IrStmt::Return(Some(value)) | IrStmt::Expr(value) => {
                collect_fn_calls_expr(value, module, out)
            }
            IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => {}
            IrStmt::For { iter, body, .. } => {
                collect_fn_calls_expr(iter, module, out);
                collect_fn_calls_block(body, module, out);
            }
            IrStmt::While { cond, body } => {
                collect_fn_calls_expr(cond, module, out);
                collect_fn_calls_block(body, module, out);
            }
        }
    }
}

/// Collect the type parameters of `declared` from a concrete `actual` type.
fn unify_ty(declared: &Ty, actual: &Ty, subst: &mut HashMap<String, Ty>) {
    if matches!(actual, Ty::Error) {
        return;
    }
    match (declared, actual) {
        (Ty::Generic(name), ty) => {
            subst.entry(name.clone()).or_insert_with(|| ty.clone());
        }
        (Ty::List(a), Ty::List(b))
        | (Ty::Set(a), Ty::Set(b))
        | (Ty::Option(a), Ty::Option(b))
        | (Ty::Dict(a), Ty::Dict(b)) => unify_ty(a, b, subst),
        (Ty::Map(ak, av), Ty::Map(bk, bv)) | (Ty::Result(ak, av), Ty::Result(bk, bv)) => {
            unify_ty(ak, bk, subst);
            unify_ty(av, bv, subst);
        }
        (Ty::Array(a, da), Ty::Array(b, db)) if da == db => unify_ty(a, b, subst),
        (Ty::Fn(ap, ar), Ty::Fn(bp, br)) | (Ty::FnPtr(ap, ar), Ty::FnPtr(bp, br))
            if ap.len() == bp.len() =>
        {
            for (a, b) in ap.iter().zip(bp.iter()) {
                unify_ty(a, b, subst);
            }
            unify_ty(ar, br, subst);
        }
        (Ty::Named(a, aa), Ty::Named(b, ba)) if a == b && aa.len() == ba.len() => {
            for (a, b) in aa.iter().zip(ba.iter()) {
                unify_ty(a, b, subst);
            }
        }
        _ => {}
    }
}

/// Option/Result use lower-case runtime tags; user enums keep their variant name.
fn runtime_tag(scrutinee: &Ty, variant: &str) -> String {
    match (scrutinee, variant) {
        (Ty::Option(_), "Some") => "some".to_string(),
        (Ty::Option(_), "None") => "none".to_string(),
        (Ty::Result(_, _), "Ok") => "ok".to_string(),
        (Ty::Result(_, _), "Err") => "err".to_string(),
        _ => variant.to_string(),
    }
}

fn result_ok_ty(ty: &Ty) -> Ty {
    match ty {
        Ty::Result(ok, _) => (**ok).clone(),
        other => other.clone(),
    }
}

fn decimal_fixed_info(ty: &Ty) -> Option<(u8, DecimalWidth)> {
    match result_ok_ty(ty) {
        Ty::DecimalFixed { scale, width } => Some((scale, width)),
        _ => None,
    }
}

fn option_decimal_fixed_info(ty: &Ty) -> Option<(u8, DecimalWidth)> {
    match ty {
        Ty::Option(inner) => match inner.as_ref() {
            Ty::DecimalFixed { scale, width } => Some((*scale, *width)),
            _ => None,
        },
        _ => None,
    }
}

fn predicate_construct_name(expr: &ast::Expr) -> &'static str {
    match expr {
        ast::Expr::Decimal { .. } => "decimal literal",
        ast::Expr::Bytes { .. } => "bytes literal",
        ast::Expr::NoneLit { .. } => "None",
        ast::Expr::List { .. } => "list",
        ast::Expr::Dict { .. } => "dict",
        ast::Expr::Index { .. } => "index",
        ast::Expr::Call { .. } => "call",
        ast::Expr::Try { .. } => "?",
        ast::Expr::Template { .. } => "template",
        ast::Expr::TaggedTemplate { .. } => "tagged template",
        ast::Expr::Jsx(_) => "JSX",
        ast::Expr::Lambda { .. } => "lambda",
        ast::Expr::If { .. } => "if",
        ast::Expr::Match { .. } => "match",
        _ => "expression",
    }
}

fn lower_binop(op: AstBinOp) -> BinOp {
    match op {
        AstBinOp::Add => BinOp::Add,
        AstBinOp::Sub => BinOp::Sub,
        AstBinOp::Mul => BinOp::Mul,
        AstBinOp::Div => BinOp::Div,
        AstBinOp::Rem => BinOp::Rem,
        AstBinOp::Eq => BinOp::Eq,
        AstBinOp::Ne => BinOp::Ne,
        AstBinOp::Lt => BinOp::Lt,
        AstBinOp::Le => BinOp::Le,
        AstBinOp::Gt => BinOp::Gt,
        AstBinOp::Ge => BinOp::Ge,
        AstBinOp::And => BinOp::And,
        AstBinOp::Or => BinOp::Or,
        AstBinOp::BitAnd | AstBinOp::BitOr | AstBinOp::BitXor | AstBinOp::Shl | AstBinOp::Shr => {
            BinOp::And
        }
    }
}

/// Names and types in scope for a ghost refinement/invariant predicate.
struct PredicateContext<'a> {
    self_ty: Ty,
    fields: &'a [(String, Ty)],
}

struct Lowerer<'a> {
    program: &'a Program,
    types: &'a TypeTable,
    module: ModuleId,
    /// Output module name used to derive native provider impl symbols.
    output_name: String,
    default_boundary: BoundaryMode,
    diags: Vec<Diagnostic>,
    scopes: Vec<HashMap<String, Ty>>,
    fn_generics: Vec<String>,
    ret_ty: Ty,
    /// Scope index of the innermost lambda's parameters, when inside one.
    lambda_floors: Vec<usize>,
    /// Captured name -> snapshot name, innermost lambda last.
    captures: Vec<HashMap<String, String>>,
    /// Names of capture snapshots created in this module.
    capture_snapshots: Vec<String>,
    /// Snapshot declarations per active lambda, aligned with `captures`. Each
    /// inner list runs at that lambda's creation point.
    capture_stmts: Vec<Vec<IrStmt>>,
    /// Statements that must run before the enclosing statement (snapshot lets).
    pending: Vec<IrStmt>,
    /// Identifiers the source already uses, so generated temporaries never
    /// collide with a user name.
    names: HashSet<String>,
}

fn reexport_target(program: &Program, module: ModuleId, name: &str) -> Option<(ModuleId, String)> {
    for import in &program.modules[module].imports {
        for item in &import.items {
            if item.is_export && item.binding == name {
                return Some((import.module, item.name.clone()));
            }
        }
    }
    None
}

fn find_public_struct<'a>(
    program: &'a Program,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a StructInfo)> {
    let target = &program.modules[module];
    if let Some(decl) = target.structs.iter().find(|decl| decl.name == name) {
        if decl.is_export {
            return Some((module, decl));
        }
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    find_public_struct(program, next, &target_name)
}

fn find_public_enum<'a>(
    program: &'a Program,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a EnumInfo)> {
    let target = &program.modules[module];
    if let Some(decl) = target.enums.iter().find(|decl| decl.name == name) {
        if decl.is_export {
            return Some((module, decl));
        }
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    find_public_enum(program, next, &target_name)
}

fn find_public_fn<'a>(
    program: &'a Program,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a FnInfo)> {
    let target = &program.modules[module];
    if let Some(decl) = target.functions.iter().find(|decl| decl.name == name) {
        if decl.is_export {
            return Some((module, decl));
        }
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    find_public_fn(program, next, &target_name)
}

fn find_public_binding<'a>(
    program: &'a Program,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a BindingInfo)> {
    let target = &program.modules[module];
    if let Some(decl) = target.bindings.iter().find(|decl| decl.name == name) {
        if decl.is_export {
            return Some((module, decl));
        }
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    find_public_binding(program, next, &target_name)
}

fn destructured_import(
    program: &Program,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, String)> {
    for import in &program.modules[module].imports {
        for item in &import.items {
            if item.binding == name {
                return Some((import.module, item.name.clone()));
            }
        }
    }
    None
}

fn std_origin(
    program: &Program,
    viewer: ModuleId,
    module_id: ModuleId,
    name: &str,
) -> Option<(&'static str, String)> {
    if let Some(pkg_owned) = program.std_package_name(module_id) {
        let pkg = lt_hir::std_catalog::PACKAGES
            .iter()
            .find(|p| p.name == pkg_owned)
            .map(|p| p.name)?;
        return lt_hir::std_catalog::is_exported_name(pkg, name).then(|| (pkg, name.to_string()));
    }
    for import in &program.modules[module_id].imports {
        for item in &import.items {
            if item.is_export && item.binding == name {
                if !lt_hir::visible_to(program, module_id, name, viewer) {
                    return None;
                }
                if let Some(found) = std_origin(program, viewer, import.module, &item.name) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn std_imported_item(
    program: &Program,
    module_id: ModuleId,
    binding: &str,
) -> Option<(&'static str, String)> {
    for import in &program.modules[module_id].imports {
        for item in &import.items {
            if item.binding == binding {
                if let Some(found) = std_origin(program, module_id, import.module, &item.name) {
                    return Some(found);
                }
            }
        }
    }
    None
}

impl<'a> Lowerer<'a> {
    // ------------------------------------------------------------- helpers

    fn diag(&mut self, span: Span, message: impl Into<String>) {
        let loc = line_col_at(&self.program.modules[self.module].source, span.start);
        self.diags
            .push(Diagnostic::error(message, span, loc.line, loc.col));
    }

    fn unsupported(&mut self, span: Span, message: impl Into<String>) -> IrExpr {
        self.diag(span, message);
        IrExpr::Var("undefined".to_string())
    }

    fn ty_of(&self, expr: &ast::Expr) -> Ty {
        let span = expr.span();
        self.types
            .get(self.module, (span.start, span.end))
            .cloned()
            .unwrap_or(Ty::Error)
    }

    fn has_std_package(&self, package: &str) -> bool {
        self.program.modules[self.module]
            .imports
            .iter()
            .any(|import| self.program.std_package_name(import.module) == Some(package))
    }

    fn declare(&mut self, name: &str, ty: Ty) {
        self.names.insert(name.to_string());
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), ty);
        }
    }

    /// Insert the embed projection when `actual` is exactly the declared base
    /// of `actual`'s single embed field. The IR keeps this explicit so each
    /// emitter renders a normal field access instead of guessing.
    fn coerce(&self, value: IrExpr, actual: &Ty, expected: &Ty) -> IrExpr {
        if actual == expected {
            return value;
        }
        if matches!(actual, Ty::FnPtr(_, _)) && matches!(expected, Ty::Fn(_, _)) {
            return IrExpr::WrapFnPtr {
                value: Box::new(value),
                ty: expected.clone(),
            };
        }
        if matches!(actual, Ty::Int) && matches!(expected, Ty::Decimal) {
            return IrExpr::Builtin {
                kind: Builtin::DecimalFromInt,
                receiver: Box::new(value),
                recv_ty: Ty::Int,
                args: Vec::new(),
                ty: Ty::Decimal,
            };
        }
        if matches!(actual, Ty::Str) && matches!(expected, Ty::Text(TextType::Utf8)) {
            return IrExpr::Builtin {
                kind: Builtin::LegacyStrToUtf8,
                receiver: Box::new(value),
                recv_ty: Ty::Str,
                args: Vec::new(),
                ty: expected.clone(),
            };
        }
        if matches!(actual, Ty::Text(TextType::Utf8)) && matches!(expected, Ty::Str) {
            return IrExpr::Builtin {
                kind: Builtin::Utf8ToLegacyStr,
                receiver: Box::new(value),
                recv_ty: Ty::Text(TextType::Utf8),
                args: Vec::new(),
                ty: Ty::Str,
            };
        }
        if let Some((field, target)) = self.program.embed_target(actual) {
            if &target == expected {
                return IrExpr::Upcast {
                    value: Box::new(value),
                    field: field.to_string(),
                    ty: expected.clone(),
                };
            }
        }
        value
    }

    fn decimal_value(&self, value: IrExpr, actual: &Ty) -> IrExpr {
        if matches!(actual, Ty::Int) {
            IrExpr::Builtin {
                kind: Builtin::DecimalFromInt,
                receiver: Box::new(value),
                recv_ty: Ty::Int,
                args: Vec::new(),
                ty: Ty::Decimal,
            }
        } else {
            value
        }
    }

    fn numeric_result_builtin(
        &mut self,
        kind: Builtin,
        operands: &[(IrExpr, Ty)],
        extra: &[(IrExpr, Ty)],
        result_ty: Ty,
        target_ty: &Ty,
    ) -> IrExpr {
        let mut prefix = Vec::new();
        self.numeric_result_at(
            kind,
            None,
            operands,
            extra,
            0,
            &mut prefix,
            &result_ty,
            target_ty,
        )
    }

    fn numeric_compare_result(
        &mut self,
        op: BinOp,
        operands: &[(IrExpr, Ty)],
        result_ty: Ty,
        target_ty: &Ty,
    ) -> IrExpr {
        let mut prefix = Vec::new();
        self.numeric_result_at(
            Builtin::IntAdd,
            Some(op),
            operands,
            &[],
            0,
            &mut prefix,
            &result_ty,
            target_ty,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn numeric_result_at(
        &mut self,
        kind: Builtin,
        compare_op: Option<BinOp>,
        operands: &[(IrExpr, Ty)],
        extra: &[(IrExpr, Ty)],
        index: usize,
        prefix: &mut Vec<IrExpr>,
        result_ty: &Ty,
        target_ty: &Ty,
    ) -> IrExpr {
        if index == operands.len() + extra.len() {
            if let Some(op) = compare_op {
                let mut iter = prefix.clone().into_iter();
                let lhs = iter
                    .next()
                    .unwrap_or_else(|| IrExpr::Var("undefined".to_string()));
                let rhs = iter
                    .next()
                    .unwrap_or_else(|| IrExpr::Var("undefined".to_string()));
                let comparison = IrExpr::Bin {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                    ty: Ty::Bool,
                };
                return IrExpr::NewVariant {
                    target: VariantRef::Result,
                    variant: "Ok".to_string(),
                    args: vec![comparison],
                    ty: result_ty.clone(),
                };
            }
            let mut iter = prefix.clone().into_iter();
            let receiver = iter
                .next()
                .unwrap_or_else(|| IrExpr::Var("undefined".to_string()));
            return IrExpr::Builtin {
                kind,
                receiver: Box::new(receiver),
                recv_ty: target_ty.clone(),
                args: iter.collect(),
                ty: result_ty.clone(),
            };
        }
        let has_result = operands
            .iter()
            .any(|(_, ty)| matches!(ty, Ty::Result(_, _)));
        let is_operand = index < operands.len();
        let (value, ty) = if is_operand {
            let (value, ty) = &operands[index];
            (value.clone(), ty.clone())
        } else {
            let (value, ty) = &extra[index - operands.len()];
            (value.clone(), ty.clone())
        };
        if is_operand {
            if let Ty::Result(ok, err) = ty.clone() {
                let ok_ty = *ok;
                let err_ty = *err;
                let scrutinee_ty = ty.clone();
                let ok_name = self.temp("decimal_value");
                let err_name = self.temp("decimal_error");
                let ok_value = if *target_ty == Ty::Decimal {
                    self.decimal_value(IrExpr::Var(ok_name.clone()), &ok_ty)
                } else {
                    IrExpr::Var(ok_name.clone())
                };
                prefix.push(ok_value);
                let body = self.numeric_result_at(
                    kind,
                    compare_op,
                    operands,
                    extra,
                    index + 1,
                    prefix,
                    result_ty,
                    target_ty,
                );
                prefix.pop();
                let ok_arm = IrArm {
                    pattern: IrPattern::Variant {
                        variant: runtime_tag(&scrutinee_ty, "Ok"),
                        enum_ty: None,
                        args: vec![IrPattern::Binding {
                            name: ok_name,
                            ty: ok_ty,
                        }],
                    },
                    guard: None,
                    body: IrBlock {
                        stmts: vec![IrStmt::Expr(body)],
                        ty: result_ty.clone(),
                    },
                };
                let err_value = IrExpr::NewVariant {
                    target: VariantRef::Result,
                    variant: "Err".to_string(),
                    args: vec![IrExpr::Var(err_name.clone())],
                    ty: result_ty.clone(),
                };
                let err_arm = IrArm {
                    pattern: IrPattern::Variant {
                        variant: runtime_tag(&scrutinee_ty, "Err"),
                        enum_ty: None,
                        args: vec![IrPattern::Binding {
                            name: err_name,
                            ty: err_ty,
                        }],
                    },
                    guard: None,
                    body: IrBlock {
                        stmts: vec![IrStmt::Expr(err_value)],
                        ty: result_ty.clone(),
                    },
                };
                return IrExpr::Match {
                    scrutinee: Box::new(value),
                    arms: vec![ok_arm, err_arm],
                    ty: result_ty.clone(),
                };
            }
        }
        if !has_result {
            let coerced = if is_operand && *target_ty == Ty::Decimal {
                self.decimal_value(value, &ty)
            } else {
                value
            };
            prefix.push(coerced);
            let body = self.numeric_result_at(
                kind,
                compare_op,
                operands,
                extra,
                index + 1,
                prefix,
                result_ty,
                target_ty,
            );
            prefix.pop();
            return body;
        }
        let name = self.seq_temp(if is_operand {
            "numeric_arg"
        } else {
            "extra_value"
        });
        let bound = IrExpr::Var(name.clone());
        let coerced = if is_operand && *target_ty == Ty::Decimal {
            self.decimal_value(bound, &ty)
        } else {
            bound
        };
        prefix.push(coerced);
        let body = self.numeric_result_at(
            kind,
            compare_op,
            operands,
            extra,
            index + 1,
            prefix,
            result_ty,
            target_ty,
        );
        prefix.pop();
        IrExpr::Match {
            scrutinee: Box::new(value),
            arms: vec![IrArm {
                pattern: IrPattern::Binding { name, ty },
                guard: None,
                body: IrBlock {
                    stmts: vec![IrStmt::Expr(body)],
                    ty: result_ty.clone(),
                },
            }],
            ty: result_ty.clone(),
        }
    }

    fn expect_fail(&self) -> IrExpr {
        IrExpr::Expect {
            name: "true".to_string(),
            args: vec![IrExpr::Bool(false)],
            tys: vec![Ty::Bool],
        }
    }

    fn is_num_error_result(&self, ty: &Ty) -> Option<(Ty, Ty)> {
        if let Ty::Result(ok, err) = ty {
            if matches!(&**err, Ty::Named(name, _) if name.name == "NumError") {
                return Some(((**ok).clone(), (**err).clone()));
            }
        }
        None
    }

    fn expect_with_results(
        &mut self,
        name: &str,
        lowered: Vec<IrExpr>,
        raw_tys: Vec<Ty>,
    ) -> IrExpr {
        let left_num = self.is_num_error_result(&raw_tys[0]);
        let right_num = self.is_num_error_result(&raw_tys[1]);
        let both_results = left_num.is_some() && right_num.is_some();
        let unwrap_flags = vec![
            !both_results && left_num.is_some(),
            !both_results && right_num.is_some(),
        ];
        let base_tys = vec![
            if unwrap_flags[0] {
                left_num.as_ref().unwrap().0.clone()
            } else {
                raw_tys[0].clone()
            },
            if unwrap_flags[1] {
                right_num.as_ref().unwrap().0.clone()
            } else {
                raw_tys[1].clone()
            },
        ];
        let numeric_mix = matches!(
            (&base_tys[0], &base_tys[1]),
            (Ty::Int, Ty::Decimal) | (Ty::Decimal, Ty::Int)
        );
        let target_tys = if numeric_mix {
            vec![Ty::Decimal, Ty::Decimal]
        } else {
            base_tys.clone()
        };
        if !unwrap_flags[0] && !unwrap_flags[1] {
            let args = lowered
                .into_iter()
                .enumerate()
                .map(|(index, arg)| {
                    if numeric_mix {
                        self.coerce(arg, &base_tys[index], &target_tys[index])
                    } else {
                        arg
                    }
                })
                .collect();
            return IrExpr::Expect {
                name: name.to_string(),
                args,
                tys: target_tys,
            };
        }
        let mut prefix = Vec::new();
        self.expect_result_at(
            name,
            &lowered,
            &raw_tys,
            &unwrap_flags,
            0,
            &mut prefix,
            &base_tys,
            &target_tys,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn expect_result_at(
        &mut self,
        name: &str,
        lowered: &[IrExpr],
        raw_tys: &[Ty],
        unwrap_flags: &[bool],
        index: usize,
        prefix: &mut Vec<IrExpr>,
        base_tys: &[Ty],
        target_tys: &[Ty],
    ) -> IrExpr {
        if index == lowered.len() {
            return IrExpr::Expect {
                name: name.to_string(),
                args: prefix.clone(),
                tys: target_tys.to_vec(),
            };
        }
        let later_unwrap = unwrap_flags[index + 1..].iter().any(|flag| *flag);
        let plain_operand = |lowerer: &mut Self, prefix: &mut Vec<IrExpr>| -> IrExpr {
            if !later_unwrap {
                let value = if base_tys[index] == target_tys[index] {
                    lowered[index].clone()
                } else {
                    lowerer.coerce(lowered[index].clone(), &base_tys[index], &target_tys[index])
                };
                prefix.push(value);
                let body = lowerer.expect_result_at(
                    name,
                    lowered,
                    raw_tys,
                    unwrap_flags,
                    index + 1,
                    prefix,
                    base_tys,
                    target_tys,
                );
                prefix.pop();
                return body;
            }
            let pattern_name = lowerer.seq_temp("expected_value");
            let value = if base_tys[index] == target_tys[index] {
                IrExpr::Var(pattern_name.clone())
            } else {
                lowerer.coerce(
                    IrExpr::Var(pattern_name.clone()),
                    &base_tys[index],
                    &target_tys[index],
                )
            };
            prefix.push(value);
            let body = lowerer.expect_result_at(
                name,
                lowered,
                raw_tys,
                unwrap_flags,
                index + 1,
                prefix,
                base_tys,
                target_tys,
            );
            prefix.pop();
            IrExpr::Match {
                scrutinee: Box::new(lowered[index].clone()),
                arms: vec![IrArm {
                    pattern: IrPattern::Binding {
                        name: pattern_name,
                        ty: raw_tys[index].clone(),
                    },
                    guard: None,
                    body: IrBlock {
                        stmts: vec![IrStmt::Expr(body)],
                        ty: Ty::Unit,
                    },
                }],
                ty: Ty::Unit,
            }
        };
        if !unwrap_flags[index] {
            return plain_operand(self, prefix);
        }
        let Ty::Result(ok, err) = &raw_tys[index] else {
            return plain_operand(self, prefix);
        };
        let ok_ty = (**ok).clone();
        let err_ty = (**err).clone();
        let scrutinee_ty = raw_tys[index].clone();
        let ok_name = self.temp("ok_value");
        let err_name = self.temp("err_value");
        let ok_value = if ok_ty == target_tys[index] {
            IrExpr::Var(ok_name.clone())
        } else {
            self.coerce(IrExpr::Var(ok_name.clone()), &ok_ty, &target_tys[index])
        };
        prefix.push(ok_value);
        let ok_body = self.expect_result_at(
            name,
            lowered,
            raw_tys,
            unwrap_flags,
            index + 1,
            prefix,
            base_tys,
            target_tys,
        );
        prefix.pop();
        let ok_arm = IrArm {
            pattern: IrPattern::Variant {
                variant: runtime_tag(&scrutinee_ty, "Ok"),
                enum_ty: None,
                args: vec![IrPattern::Binding {
                    name: ok_name,
                    ty: ok_ty,
                }],
            },
            guard: None,
            body: IrBlock {
                stmts: vec![IrStmt::Expr(ok_body)],
                ty: Ty::Unit,
            },
        };
        let err_arm = IrArm {
            pattern: IrPattern::Variant {
                variant: runtime_tag(&scrutinee_ty, "Err"),
                enum_ty: None,
                args: vec![IrPattern::Binding {
                    name: err_name,
                    ty: err_ty,
                }],
            },
            guard: None,
            body: IrBlock {
                stmts: vec![IrStmt::Expr(self.expect_fail())],
                ty: Ty::Unit,
            },
        };
        IrExpr::Match {
            scrutinee: Box::new(lowered[index].clone()),
            arms: vec![ok_arm, err_arm],
            ty: Ty::Unit,
        }
    }

    fn comparison_bin(&mut self, op: BinOp, lhs: &ast::Expr, rhs: &ast::Expr, ty: Ty) -> IrExpr {
        let lhs_ty = self.ty_of(lhs);
        let rhs_ty = self.ty_of(rhs);
        let numeric_mix = matches!(
            (&lhs_ty, &rhs_ty),
            (Ty::Int, Ty::Decimal) | (Ty::Decimal, Ty::Int)
        );
        let mut lhs_ir = self.expr(lhs);
        let mut rhs_ir = self.expr(rhs);
        if numeric_mix {
            if matches!(lhs_ty, Ty::Int) {
                lhs_ir = self.coerce(lhs_ir, &lhs_ty, &Ty::Decimal);
            }
            if matches!(rhs_ty, Ty::Int) {
                rhs_ir = self.coerce(rhs_ir, &rhs_ty, &Ty::Decimal);
            }
        }
        IrExpr::Bin {
            op,
            lhs: Box::new(lhs_ir),
            rhs: Box::new(rhs_ir),
            ty,
        }
    }

    fn int_namespace_call(&mut self, name: &str, args: &ast::Args, span: Span, ty: Ty) -> IrExpr {
        let Some(items) = self.positional(args, span) else {
            return IrExpr::Var("undefined".to_string());
        };
        let lower_value = |lowerer: &mut Self, item: &ast::Expr| -> (IrExpr, Ty) {
            let actual = lowerer.ty_of(item);
            (lowerer.expr(item), actual)
        };
        let fixed = match &ty {
            Ty::Result(ok, _) => match ok.as_ref() {
                Ty::Fixed(kind) => *kind,
                _ => {
                    return self.unsupported(span, format!("unsupported builtin call `int.{name}`"))
                }
            },
            Ty::Fixed(kind) => *kind,
            _ => return self.unsupported(span, format!("unsupported builtin call `int.{name}`")),
        };
        match name {
            "add" | "sub" | "mul" | "div" | "rem" => {
                if items.len() < 2 {
                    return IrExpr::Var("undefined".to_string());
                }
                let kind = match name {
                    "add" => Builtin::FixedAdd(fixed),
                    "sub" => Builtin::FixedSub(fixed),
                    "mul" => Builtin::FixedMul(fixed),
                    "div" => Builtin::FixedDiv(fixed),
                    _ => Builtin::FixedRem(fixed),
                };
                let operands = vec![lower_value(self, items[0]), lower_value(self, items[1])];
                self.numeric_result_builtin(kind, &operands, &[], ty, &Ty::Fixed(fixed))
            }
            "neg" | "abs" => {
                let Some(item) = items.first() else {
                    return IrExpr::Var("undefined".to_string());
                };
                let operands = vec![lower_value(self, item)];
                let kind = if name == "neg" {
                    Builtin::FixedNeg(fixed)
                } else {
                    Builtin::FixedAbs(fixed)
                };
                self.numeric_result_builtin(kind, &operands, &[], ty, &Ty::Fixed(fixed))
            }
            _ => self.unsupported(span, format!("unsupported builtin call `int.{name}`")),
        }
    }

    fn decimal_namespace_call(
        &mut self,
        name: &str,
        args: &ast::Args,
        span: Span,
        ty: Ty,
    ) -> IrExpr {
        let Some(items) = self.positional(args, span) else {
            return IrExpr::Var("undefined".to_string());
        };
        let lower_value = |lowerer: &mut Self, item: &ast::Expr| -> (IrExpr, Ty) {
            let actual = lowerer.ty_of(item);
            (lowerer.expr(item), actual)
        };
        let lower_decimal = |lowerer: &mut Self, item: &ast::Expr| -> IrExpr {
            let actual = lowerer.ty_of(item);
            let value = lowerer.expr(item);
            lowerer.coerce(value, &actual, &Ty::Decimal)
        };
        if name == "from_json_number" {
            if let Some((scale, width)) = option_decimal_fixed_info(&ty) {
                if let Some(item) = items.first() {
                    let receiver = self.expr(item);
                    let recv_ty = self.ty_of(item);
                    return IrExpr::Builtin {
                        kind: Builtin::DecimalFixedFromJsonNumber { scale, width },
                        receiver: Box::new(receiver),
                        recv_ty,
                        args: Vec::new(),
                        ty,
                    };
                }
            }
            return IrExpr::Var("undefined".to_string());
        }
        if let Some((result_scale, result_width)) = decimal_fixed_info(&ty) {
            if let Some(rest) = name.strip_prefix("from_") {
                if let Some(from) = FixedInt::from_name(rest) {
                    let Some(item) = items.first() else {
                        return IrExpr::Var("undefined".to_string());
                    };
                    let operand = lower_value(self, item);
                    return self.numeric_result_builtin(
                        Builtin::DecimalFixedFromInt {
                            scale: result_scale,
                            width: result_width,
                            from,
                        },
                        &[operand],
                        &[],
                        ty,
                        &Ty::Fixed(from),
                    );
                }
            }
            match name {
                "add" | "sub" | "mul" | "div" | "rem" => {
                    if items.len() < 2 {
                        return IrExpr::Var("undefined".to_string());
                    }
                    let left_ty = self.ty_of(items[0]);
                    let right_ty = self.ty_of(items[1]);
                    let (ls, lw) =
                        decimal_fixed_info(&left_ty).unwrap_or((result_scale, result_width));
                    let (rs, _rw) = decimal_fixed_info(&right_ty).unwrap_or((ls, lw));
                    let kind = match name {
                        "add" => Builtin::DecimalFixedAdd {
                            scale: result_scale,
                            width: result_width,
                        },
                        "sub" => Builtin::DecimalFixedSub {
                            scale: result_scale,
                            width: result_width,
                        },
                        "mul" => Builtin::DecimalFixedMul {
                            s1: ls,
                            s2: rs,
                            width: result_width,
                        },
                        "div" => Builtin::DecimalFixedDiv {
                            scale: result_scale,
                            width: result_width,
                        },
                        _ => Builtin::DecimalFixedRem {
                            scale: result_scale,
                            width: result_width,
                        },
                    };
                    let operands = vec![lower_value(self, items[0]), lower_value(self, items[1])];
                    let target = Ty::decimal_fixed(ls, lw);
                    return self.numeric_result_builtin(kind, &operands, &[], ty, &target);
                }
                "neg" | "abs" => {
                    let Some(item) = items.first() else {
                        return IrExpr::Var("undefined".to_string());
                    };
                    let target = Ty::decimal_fixed(result_scale, result_width);
                    let kind = if name == "neg" {
                        Builtin::DecimalFixedNeg {
                            scale: result_scale,
                            width: result_width,
                        }
                    } else {
                        Builtin::DecimalFixedAbs {
                            scale: result_scale,
                            width: result_width,
                        }
                    };
                    let operand = lower_value(self, item);
                    return self.numeric_result_builtin(kind, &[operand], &[], ty, &target);
                }
                "round" if items.len() == 2 => {
                    let from_ty = self.ty_of(items[0]);
                    let (from_scale, from_width) =
                        decimal_fixed_info(&from_ty).unwrap_or((result_scale, result_width));
                    let value = lower_value(self, items[0]);
                    let mode_ty = self.ty_of(items[1]);
                    let mode = self.expr(items[1]);
                    let target = Ty::decimal_fixed(from_scale, from_width);
                    return self.numeric_result_builtin(
                        Builtin::DecimalFixedRound {
                            from_scale,
                            from_width,
                            to_scale: result_scale,
                            to_width: result_width,
                        },
                        &[value],
                        &[(mode, mode_ty)],
                        ty,
                        &target,
                    );
                }
                "add_round" | "sub_round" | "mul_round" | "div_round" if items.len() == 3 => {
                    let left_ty = self.ty_of(items[0]);
                    let right_ty = self.ty_of(items[1]);
                    let (s1, w1) =
                        decimal_fixed_info(&left_ty).unwrap_or((result_scale, result_width));
                    let (s2, _w2) = decimal_fixed_info(&right_ty).unwrap_or((s1, w1));
                    let kind = match name {
                        "add_round" => Builtin::DecimalFixedAddRound {
                            s1,
                            s2,
                            width: w1,
                            to_scale: result_scale,
                            to_width: result_width,
                        },
                        "sub_round" => Builtin::DecimalFixedSubRound {
                            s1,
                            s2,
                            width: w1,
                            to_scale: result_scale,
                            to_width: result_width,
                        },
                        "mul_round" => Builtin::DecimalFixedMulRound {
                            s1,
                            s2,
                            width: w1,
                            to_scale: result_scale,
                            to_width: result_width,
                        },
                        _ => Builtin::DecimalFixedDivRound {
                            s1,
                            s2,
                            width: w1,
                            to_scale: result_scale,
                            to_width: result_width,
                        },
                    };
                    let operands = vec![lower_value(self, items[0]), lower_value(self, items[1])];
                    let mode_ty = self.ty_of(items[2]);
                    let mode = self.expr(items[2]);
                    let target = Ty::decimal_fixed(s1, w1);
                    return self.numeric_result_builtin(
                        kind,
                        &operands,
                        &[(mode, mode_ty)],
                        ty,
                        &target,
                    );
                }
                _ => {}
            }
        }
        match name {
            "from_int" => {
                let Some(item) = items.first() else {
                    return IrExpr::Var("undefined".to_string());
                };
                let actual = self.ty_of(item);
                let value = self.expr(item);
                let value = self.coerce(value, &actual, &Ty::Int);
                IrExpr::Builtin {
                    kind: Builtin::DecimalFromInt,
                    receiver: Box::new(value),
                    recv_ty: Ty::Int,
                    args: Vec::new(),
                    ty,
                }
            }
            "to_int" | "scale" => {
                let Some(item) = items.first() else {
                    return IrExpr::Var("undefined".to_string());
                };
                let value = lower_decimal(self, item);
                IrExpr::Builtin {
                    kind: if name == "to_int" {
                        Builtin::DecimalToInt
                    } else {
                        Builtin::DecimalScale
                    },
                    receiver: Box::new(value),
                    recv_ty: Ty::Decimal,
                    args: Vec::new(),
                    ty,
                }
            }
            "add" | "sub" | "mul" | "div" | "rem" => {
                if items.len() < 2 {
                    return IrExpr::Var("undefined".to_string());
                }
                let kind = match name {
                    "add" => Builtin::DecimalAdd,
                    "sub" => Builtin::DecimalSub,
                    "mul" => Builtin::DecimalMul,
                    "div" => Builtin::DecimalDiv,
                    _ => Builtin::DecimalRem,
                };
                let operands = vec![lower_value(self, items[0]), lower_value(self, items[1])];
                self.numeric_result_builtin(kind, &operands, &[], ty, &Ty::Decimal)
            }
            "neg" | "abs" => {
                let Some(item) = items.first() else {
                    return IrExpr::Var("undefined".to_string());
                };
                let kind = if name == "neg" {
                    Builtin::DecimalNeg
                } else {
                    Builtin::DecimalAbs
                };
                let operands = vec![lower_value(self, item)];
                self.numeric_result_builtin(kind, &operands, &[], ty, &Ty::Decimal)
            }
            "round" => {
                if items.len() < 3 {
                    return IrExpr::Var("undefined".to_string());
                }
                let value = lower_value(self, items[0]);
                let scale_ty = self.ty_of(items[1]);
                let scale = self.expr(items[1]);
                let mode_ty = self.ty_of(items[2]);
                let mode = self.expr(items[2]);
                self.numeric_result_builtin(
                    Builtin::DecimalRound,
                    &[value],
                    &[(scale, scale_ty), (mode, mode_ty)],
                    ty,
                    &Ty::Decimal,
                )
            }
            "add_round" | "sub_round" | "mul_round" | "div_round" => {
                if items.len() < 4 {
                    return IrExpr::Var("undefined".to_string());
                }
                let kind = match name {
                    "add_round" => Builtin::DecimalAddRound,
                    "sub_round" => Builtin::DecimalSubRound,
                    "mul_round" => Builtin::DecimalMulRound,
                    _ => Builtin::DecimalDivRound,
                };
                let operands = vec![lower_value(self, items[0]), lower_value(self, items[1])];
                let scale_ty = self.ty_of(items[2]);
                let scale = self.expr(items[2]);
                let mode_ty = self.ty_of(items[3]);
                let mode = self.expr(items[3]);
                self.numeric_result_builtin(
                    kind,
                    &operands,
                    &[(scale, scale_ty), (mode, mode_ty)],
                    ty,
                    &Ty::Decimal,
                )
            }
            _ => self.unsupported(span, format!("unsupported builtin call `decimal.{name}`")),
        }
    }

    fn local_ty(&self, name: &str) -> Option<Ty> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).cloned())
    }

    /// Resolve the variable's annotated type from the type table. The checker
    /// records it at the name occurrence, which is the first word match inside
    /// the statement span.
    fn declared_let_ty(&self, span: Span, name: &str) -> Option<Ty> {
        let source = &self.program.modules[self.module].source;
        let text = source.get(span.start..span.end)?;
        let mut from = 0;
        while let Some(index) = text[from..].find(name) {
            let start = from + index;
            let end = start + name.len();
            let before = text[..start].chars().next_back();
            let after = text[end..].chars().next();
            let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '_');
            if boundary(before) && boundary(after) {
                let found = Span::new(span.start + start, span.start + end);
                if let Some(ty) = self.types.get(self.module, (found.start, found.end)) {
                    return Some(ty.clone());
                }
            }
            from = end;
        }
        None
    }

    fn coerce_tail(&self, mut block: IrBlock, actual: &Ty, expected: &Ty) -> IrBlock {
        if let Some(IrStmt::Expr(expr)) = block.stmts.last_mut() {
            let replacement = self.coerce(expr.clone(), actual, expected);
            *expr = replacement;
        }
        block
    }

    fn lower_args(&mut self, items: &[&ast::Expr], params: &[(String, Ty, Span)]) -> Vec<IrExpr> {
        items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let value = self.expr(item);
                let actual = self.ty_of(item);
                match params.get(index) {
                    Some((_, expected, _)) => self.coerce(value, &actual, expected),
                    None => value,
                }
            })
            .collect()
    }

    fn variant_args(&mut self, items: &[&ast::Expr], payload: &[Ty]) -> Vec<IrExpr> {
        let span = items
            .first()
            .map(|item| item.span())
            .unwrap_or_else(|| Span::new(0, 0));
        let params: Vec<(String, Ty, Span)> = payload
            .iter()
            .enumerate()
            .map(|(index, ty)| (format!("_{index}"), ty.clone(), span))
            .collect();
        self.lower_args(items, &params)
    }

    /// Expected argument types for builtins whose checker calls `expect`.
    /// Lambda slots are omitted: functions are never widened.
    fn builtin_arg_types(&self, kind: Builtin, receiver: &Ty, result_ty: &Ty) -> Vec<Option<Ty>> {
        use Builtin::*;
        let one = |ty: Ty| vec![Some(ty)];
        let u64_ty = Ty::Fixed(FixedInt::U64);
        if let Ty::Text(kind_text) = receiver {
            let text_ty = Ty::Text(*kind_text);
            return match kind {
                StrSlice | TextSlice => vec![Some(u64_ty.clone()), Some(u64_ty)],
                StrSplit | StrStartsWith | StrEndsWith | StrContains | StrFind => one(text_ty),
                StrRepeat => one(u64_ty),
                StrReplace => vec![Some(text_ty.clone()), Some(text_ty)],
                StrChar | TextGet | TextIndex => one(u64_ty),
                _ => Vec::new(),
            };
        }
        match (kind, receiver) {
            (ListLen, _) => Vec::new(),
            (BytesGet, _) => one(Ty::Fixed(FixedInt::U64)),
            (BytesSlice, _) => vec![
                Some(Ty::Fixed(FixedInt::U64)),
                Some(Ty::Fixed(FixedInt::U64)),
            ],
            (BytesGetEndian { .. }, _) => one(Ty::Fixed(FixedInt::U64)),
            (BytesPutEndian { bits, signed, .. }, _) => vec![
                Some(Ty::Fixed(FixedInt::U64)),
                fixed_int_for(bits, signed).map(Ty::Fixed),
            ],
            (BytesConcat, _) => one(Ty::Bytes),
            (ListGet, _) => one(Ty::Fixed(FixedInt::U64)),
            (ListSlice, _) => vec![
                Some(Ty::Fixed(FixedInt::U64)),
                Some(Ty::Fixed(FixedInt::U64)),
            ],
            (ListTake | ListDrop, _) => one(Ty::Fixed(FixedInt::U64)),
            (ArrayGet, _) => one(Ty::Fixed(FixedInt::U64)),
            (ListPush, Ty::List(inner)) => one((**inner).clone()),
            (ListConcat, Ty::List(inner)) => one(Ty::list((**inner).clone())),
            (ListContains | ListIndexOf, Ty::List(inner)) => one((**inner).clone()),
            (ListJoin, Ty::List(inner)) => match inner.as_ref() {
                Ty::Text(TextType::Utf8) => one(Ty::Text(TextType::Utf8)),
                _ => one(Ty::Text(TextType::Utf8)),
            },
            (SetInsert | SetRemove | SetContains, Ty::Set(inner)) => one((**inner).clone()),
            (SetUnion | SetIntersect | SetDifference | SetSymmetricDifference, Ty::Set(inner)) => {
                one(Ty::set((**inner).clone()))
            }
            (SetIsSubset | SetIsSuperset, Ty::Set(inner)) => one(Ty::set((**inner).clone())),
            (MapGet | MapRemove | MapContainsKey, Ty::Map(key, _)) => one((**key).clone()),
            (MapInsert, Ty::Map(key, value)) => {
                vec![Some((**key).clone()), Some((**value).clone())]
            }
            (DictGet | DictRemove | DictContainsKey, _) => one(Ty::Text(TextType::Utf8)),
            (DictInsert, Ty::Dict(value)) => {
                vec![Some(Ty::Text(TextType::Utf8)), Some((**value).clone())]
            }
            (OptionUnwrapOr, Ty::Option(inner)) => one((**inner).clone()),
            (OptionOkOr, _) => match result_ty {
                Ty::Result(_, err) => one((**err).clone()),
                _ => Vec::new(),
            },
            (ResultUnwrapOr, Ty::Result(ok, _)) => one((**ok).clone()),
            _ => Vec::new(),
        }
    }

    fn enum_payload(&self, decl: &EnumInfo, variant: &str, ty: &Ty) -> Vec<Ty> {
        let args = match ty {
            Ty::Named(_, args) => args.clone(),
            _ => Vec::new(),
        };
        let subst: HashMap<String, Ty> = decl
            .generics
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        decl.variants
            .iter()
            .find(|candidate| candidate.name == variant)
            .map(|found| {
                found
                    .payload
                    .iter()
                    .map(|payload| substitute(payload, &subst))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn qualified_enum(&self, module: ModuleId, name: &str) -> Option<(&'a EnumInfo, TypeName)> {
        if let Some(pkg_owned) = self.program.std_package_name(module) {
            let pkg = lt_hir::std_catalog::PACKAGES
                .iter()
                .find(|p| p.name == pkg_owned)
                .map(|p| p.name)?;
            if lt_hir::std_catalog::has_type(pkg, name) {
                let prelude = self.program.prelude()?;
                let decl = self.program.find_enum(prelude, name)?;
                return Some((
                    decl,
                    TypeName {
                        module: prelude,
                        name: name.to_string(),
                    },
                ));
            }
            return None;
        }
        if let Some((pkg, item)) = std_origin(self.program, self.module, module, name) {
            if lt_hir::std_catalog::has_type(pkg, &item) {
                let prelude = self.program.prelude()?;
                if let Some(decl) = self.program.find_enum(prelude, &item) {
                    return Some((
                        decl,
                        TypeName {
                            module: prelude,
                            name: item,
                        },
                    ));
                }
            }
        }
        let (owner, decl) = find_public_enum(self.program, module, name)?;
        Some((
            decl,
            TypeName {
                module: owner,
                name: decl.name.clone(),
            },
        ))
    }

    fn struct_ref(&self, name: &str) -> Option<(&'a StructInfo, TypeName)> {
        let program = self.program;
        // The checker resolves local first, then a destructured import, then
        // the prelude; lowering must agree or a shadowing name lands on the
        // prelude type.
        if let Some(decl) = program.find_struct(self.module, name) {
            return Some((
                decl,
                TypeName {
                    module: self.module,
                    name: name.to_string(),
                },
            ));
        }
        if let Some((module, target_name)) = destructured_import(program, self.module, name) {
            if let Some((owner, decl)) = find_public_struct(program, module, &target_name) {
                return Some((
                    decl,
                    TypeName {
                        module: owner,
                        name: decl.name.clone(),
                    },
                ));
            }
        }
        if let Some((pkg, item)) = std_imported_item(program, self.module, name) {
            if lt_hir::std_catalog::has_type(pkg, &item) {
                if let Some(prelude) = program.prelude() {
                    if let Some(decl) = program.find_struct(prelude, &item) {
                        return Some((
                            decl,
                            TypeName {
                                module: prelude,
                                name: item,
                            },
                        ));
                    }
                }
            }
        }
        if name == "Pair" {
            let prelude = program.prelude()?;
            let (owner, decl) = find_public_struct(program, prelude, name)?;
            return Some((
                decl,
                TypeName {
                    module: owner,
                    name: decl.name.clone(),
                },
            ));
        }
        None
    }

    fn fn_ref(&self, name: &str) -> Option<(ModuleId, &'a FnInfo)> {
        let program = self.program;
        if let Some(decl) = program.find_fn(self.module, name) {
            return Some((self.module, decl));
        }
        let (module, target_name) = destructured_import(program, self.module, name)?;
        find_public_fn(program, module, &target_name)
    }

    fn binding_ref(&self, name: &str) -> Option<(ModuleId, &'a BindingInfo)> {
        let program = self.program;
        if let Some(decl) = program.find_binding(self.module, name) {
            return Some((self.module, decl));
        }
        let (module, target_name) = destructured_import(program, self.module, name)?;
        find_public_binding(program, module, &target_name)
    }

    fn package_ref(&self, name: &str) -> Option<ModuleId> {
        self.program.modules[self.module]
            .imports
            .iter()
            .find(|import| import.binding == name)
            .map(|import| import.module)
    }

    fn enum_ref(&self, name: &str) -> Option<(&'a EnumInfo, TypeName)> {
        let program = self.program;
        if let Some(decl) = program.find_enum(self.module, name) {
            return Some((
                decl,
                TypeName {
                    module: self.module,
                    name: name.to_string(),
                },
            ));
        }
        if let Some((module, target_name)) = destructured_import(program, self.module, name) {
            if let Some((owner, decl)) = find_public_enum(program, module, &target_name) {
                return Some((
                    decl,
                    TypeName {
                        module: owner,
                        name: decl.name.clone(),
                    },
                ));
            }
        }
        if let Some((pkg, item)) = std_imported_item(program, self.module, name) {
            if lt_hir::std_catalog::has_type(pkg, &item) {
                if let Some(prelude) = program.prelude() {
                    if let Some(decl) = program.find_enum(prelude, &item) {
                        return Some((
                            decl,
                            TypeName {
                                module: prelude,
                                name: item,
                            },
                        ));
                    }
                }
            }
        }
        if name == "NumError" {
            let module = program.prelude()?;
            let decl = program.find_enum(module, name)?;
            if decl.is_export {
                return Some((
                    decl,
                    TypeName {
                        module,
                        name: name.to_string(),
                    },
                ));
            }
        }
        None
    }

    fn variants_of(&self, ty: &Ty) -> Option<Vec<(String, Vec<Ty>)>> {
        match ty {
            Ty::Option(inner) => Some(vec![
                ("Some".to_string(), vec![(**inner).clone()]),
                ("None".to_string(), vec![]),
            ]),
            Ty::Result(ok, err) => Some(vec![
                ("Ok".to_string(), vec![(**ok).clone()]),
                ("Err".to_string(), vec![(**err).clone()]),
            ]),
            Ty::Named(name, args) => {
                if name.is_builtin() {
                    if let Some(variants) = builtin_enum(&name.name) {
                        return Some(
                            variants
                                .iter()
                                .map(|(variant, arity)| {
                                    (variant.to_string(), vec![Ty::Error; *arity])
                                })
                                .collect(),
                        );
                    }
                }
                let decl = self.program.enum_of(name)?;
                let subst: HashMap<String, Ty> = decl
                    .generics
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect();
                Some(
                    decl.variants
                        .iter()
                        .map(|variant| {
                            (
                                variant.name.clone(),
                                variant
                                    .payload
                                    .iter()
                                    .map(|ty| substitute(ty, &subst))
                                    .collect(),
                            )
                        })
                        .collect(),
                )
            }
            _ => None,
        }
    }

    // ------------------------------------------------------------ top items

    fn lower_struct(&mut self, decl: &ast::StructDecl, info: &StructInfo) -> IrStruct {
        let fields: Vec<(String, Ty)> = info
            .fields
            .iter()
            .map(|field| (field.name.clone(), field.ty.clone()))
            .collect();
        let self_ty = Ty::Named(
            TypeName {
                module: self.module,
                name: info.name.clone(),
            },
            decl.generics
                .iter()
                .map(|generic| Ty::Generic(generic.clone()))
                .collect(),
        );
        if info.is_api || info.is_export {
            if let Some(expr) = decl.invariant.as_ref() {
                self.report_public_predicate_issue(
                    decl.span,
                    "invariant struct",
                    &decl.name,
                    &decl.generics,
                    expr,
                    self_ty.clone(),
                    &fields,
                );
            }
        }
        let ctx = PredicateContext {
            self_ty,
            fields: &fields,
        };
        let invariant = decl
            .invariant
            .as_ref()
            .map(|expr| self.lower_predicate(expr, &ctx));
        IrStruct {
            name: decl.name.clone(),
            generics: decl.generics.clone(),
            is_export: info.is_export,
            is_api: info.is_api,
            is_abi: info.is_abi,
            fields: info
                .fields
                .iter()
                .map(|field| IrField {
                    name: field.name.clone(),
                    ty: field.ty.clone(),
                })
                .collect(),
            invariant,
        }
    }

    fn lower_refine(&mut self, decl: &ast::RefineDecl, info: &RefineInfo) -> IrRefine {
        if info.is_api || info.is_export {
            self.report_public_predicate_issue(
                decl.span,
                "refined type",
                &decl.name,
                &decl.generics,
                &decl.predicate,
                info.base.clone(),
                &[],
            );
        }
        let ctx = PredicateContext {
            self_ty: info.base.clone(),
            fields: &[],
        };
        let predicate = self.lower_predicate(&decl.predicate, &ctx);
        IrRefine {
            name: decl.name.clone(),
            is_export: info.is_export,
            is_api: info.is_api,
            base: info.base.clone(),
            predicate,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn report_public_predicate_issue(
        &mut self,
        span: Span,
        kind: &str,
        name: &str,
        generics: &[String],
        expr: &ast::Expr,
        self_ty: Ty,
        fields: &[(String, Ty)],
    ) {
        if !generics.is_empty() {
            self.diag(
                span,
                format!(
                    "generic {kind} `{name}` is not supported for `api`/`expose` (unsupported-generic)"
                ),
            );
            return;
        }
        let ctx = lt_hir::predicate::PredicateSupportContext {
            program: self.program,
            types: self.types,
            module: self.module,
            self_ty,
            fields,
        };
        if let Some(reason) = lt_hir::predicate::unsupported_predicate_reason(&ctx, expr) {
            self.diag(
                span,
                format!(
                    "{kind} `{name}` has a predicate outside the translatable subset (unsupported-predicate): {reason}"
                ),
            );
        }
    }

    fn lower_predicate(&self, expr: &ast::Expr, ctx: &PredicateContext) -> IrPredicate {
        match self.predicate_expr(expr, ctx) {
            Ok(predicate) => predicate,
            Err(reason) => IrPredicate::Unsupported { reason },
        }
    }

    fn predicate_expr(
        &self,
        expr: &ast::Expr,
        ctx: &PredicateContext,
    ) -> Result<IrPredicate, String> {
        match expr {
            ast::Expr::Bool { value, .. } => Ok(IrPredicate::Bool(*value)),
            ast::Expr::Int { raw, .. } => {
                let ty = self.predicate_value_ty(expr, Ty::Fixed(FixedInt::I64));
                Ok(IrPredicate::Int {
                    raw: raw.replace('_', ""),
                    ty,
                })
            }
            ast::Expr::Str { value, .. } => {
                let ty = self.predicate_value_ty(expr, Ty::Text(TextType::Utf8));
                Ok(IrPredicate::Str {
                    value: value.clone(),
                    ty,
                })
            }
            ast::Expr::Ident { name, .. } => {
                let ty = if name == "self" {
                    ctx.self_ty.clone()
                } else if let Some((_, ty)) = ctx.fields.iter().find(|(field, _)| field == name) {
                    ty.clone()
                } else {
                    return Err(format!("unsupported predicate variable `{name}`"));
                };
                Ok(IrPredicate::Var {
                    name: name.clone(),
                    ty,
                })
            }
            ast::Expr::Field { base, name, .. } => {
                let base_is_variable = matches!(
                    base.as_ref(),
                    ast::Expr::Ident { name: owner, .. }
                        if owner == "self" || ctx.fields.iter().any(|(field, _)| field == owner)
                );
                if !base_is_variable {
                    if let Some(variant) = self.predicate_variant(base, name) {
                        return Ok(variant);
                    }
                }
                let lowered = self.predicate_expr(base, ctx)?;
                let fallback = match base.as_ref() {
                    ast::Expr::Ident { name: owner, .. } if owner == "self" => ctx
                        .fields
                        .iter()
                        .find(|(field, _)| field == name)
                        .map(|(_, ty)| ty.clone())
                        .unwrap_or(Ty::Error),
                    _ => Ty::Error,
                };
                let ty = self.predicate_value_ty(expr, fallback);
                Ok(IrPredicate::Field {
                    base: Box::new(lowered),
                    name: name.clone(),
                    ty,
                })
            }
            ast::Expr::Unary { op, value, .. } => {
                let lowered = self.predicate_expr(value, ctx)?;
                match op {
                    AstUnOp::Not => Ok(IrPredicate::Unary {
                        op: UnOp::Not,
                        value: Box::new(lowered),
                        ty: Ty::Bool,
                    }),
                    AstUnOp::Neg => {
                        let fallback = lowered.ty().cloned().unwrap_or(Ty::Error);
                        let ty = self.predicate_value_ty(expr, fallback);
                        Ok(IrPredicate::Unary {
                            op: UnOp::Neg,
                            value: Box::new(lowered),
                            ty,
                        })
                    }
                    AstUnOp::BitNot => Err("unsupported unary operator `~`".to_string()),
                }
            }
            ast::Expr::Binary { op, lhs, rhs, .. } => {
                let bin = match op {
                    AstBinOp::Add => BinOp::Add,
                    AstBinOp::Sub => BinOp::Sub,
                    AstBinOp::Mul => BinOp::Mul,
                    AstBinOp::Eq => BinOp::Eq,
                    AstBinOp::Ne => BinOp::Ne,
                    AstBinOp::Lt => BinOp::Lt,
                    AstBinOp::Le => BinOp::Le,
                    AstBinOp::Gt => BinOp::Gt,
                    AstBinOp::Ge => BinOp::Ge,
                    AstBinOp::And => BinOp::And,
                    AstBinOp::Or => BinOp::Or,
                    AstBinOp::Div => return Err("unsupported operator `/`".to_string()),
                    AstBinOp::Rem => return Err("unsupported operator `%`".to_string()),
                    AstBinOp::BitAnd | AstBinOp::BitOr | AstBinOp::BitXor => {
                        return Err("unsupported bitwise operator".to_string())
                    }
                    AstBinOp::Shl | AstBinOp::Shr => {
                        return Err("unsupported shift operator".to_string())
                    }
                };
                let left = self.predicate_expr(lhs, ctx)?;
                let right = self.predicate_expr(rhs, ctx)?;
                let ty = match bin {
                    BinOp::And | BinOp::Or => Ty::Bool,
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        Ty::Bool
                    }
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                        let fallback = left.ty().cloned().unwrap_or(Ty::Error);
                        self.predicate_value_ty(expr, fallback)
                    }
                };
                Ok(IrPredicate::Binary {
                    op: bin,
                    lhs: Box::new(left),
                    rhs: Box::new(right),
                    ty,
                })
            }
            other => Err(format!(
                "unsupported predicate construct `{}`",
                predicate_construct_name(other)
            )),
        }
    }

    /// A bare enum variant such as `Color.Red` or `pkg.Color.Red` in a
    /// predicate. Returns `None` when the expression is a field projection
    /// instead.
    fn predicate_variant(&self, base: &ast::Expr, variant: &str) -> Option<IrPredicate> {
        let (decl, type_name) = match base {
            ast::Expr::Ident { name: owner, .. } => self.enum_ref(owner)?,
            ast::Expr::Field {
                base: inner,
                name: enum_name,
                ..
            } => {
                let ast::Expr::Ident { name: owner, .. } = inner.as_ref() else {
                    return None;
                };
                let module = self.package_ref(owner)?;
                self.qualified_enum(module, enum_name)?
            }
            _ => return None,
        };
        if !decl
            .variants
            .iter()
            .any(|candidate| candidate.name == variant)
        {
            return None;
        }
        Some(IrPredicate::Variant {
            module: type_name.module,
            enum_name: decl.name.clone(),
            variant: variant.to_string(),
            ty: Ty::Named(type_name, Vec::new()),
        })
    }

    fn predicate_value_ty(&self, expr: &ast::Expr, fallback: Ty) -> Ty {
        let span = expr.span();
        let raw = self
            .types
            .get(self.module, (span.start, span.end))
            .cloned()
            .unwrap_or(Ty::Error);
        let value = match raw {
            Ty::Result(ok, _) => *ok,
            other => other,
        };
        if value.is_error() {
            fallback
        } else {
            value
        }
    }

    fn lower_fn(&mut self, decl: &ast::FnDecl, info: &FnInfo) -> IrFn {
        self.fn_generics = decl.generics.clone();
        self.ret_ty = info.ret.clone();
        self.scopes.clear();
        self.scopes.push(HashMap::new());
        let params: Vec<IrParam> = info
            .params
            .iter()
            .map(|(name, ty, _)| IrParam {
                name: name.clone(),
                ty: ty.clone(),
            })
            .collect();
        for param in &params {
            self.declare(&param.name, param.ty.clone());
        }
        let is_native = self.program.modules[self.module].is_native;
        let body = match &decl.body {
            Some(body) => {
                let lowered = self.block(body);
                let tail_actual = match body.stmts.last() {
                    Some(ast::Stmt::Expr(expr)) => self.ty_of(expr),
                    _ => Ty::Unit,
                };
                if matches!(info.ret, Ty::Unit) {
                    lowered
                } else {
                    self.coerce_tail(lowered, &tail_actual, &info.ret)
                }
            }
            // A native procedure has no LT body; the wrapper calls the exact
            // compiler-owned provider symbol with the parameters.
            None => {
                let call = IrExpr::FnCall {
                    module: self.module,
                    name: decl.name.clone(),
                    args: params
                        .iter()
                        .map(|param| IrExpr::Var(param.name.clone()))
                        .collect(),
                    type_args: Vec::new(),
                    ty: info.ret.clone(),
                    impl_name: Some(native_fn_impl_name(&self.output_name, &decl.name)),
                };
                let stmts = if matches!(info.ret, Ty::Unit) {
                    vec![IrStmt::Expr(call)]
                } else {
                    vec![IrStmt::Return(Some(call))]
                };
                IrBlock {
                    stmts,
                    ty: info.ret.clone(),
                }
            }
        };
        self.scopes.clear();

        let is_receiver = info.params.first().is_some_and(
            |(_, ty, _)| matches!(ty, Ty::Named(name, _) if name.module == self.module),
        );

        IrFn {
            name: decl.name.clone(),
            is_export: info.is_export,
            is_api: info.is_api,
            is_abi: info.is_abi,
            is_native,
            boundary: if info.is_abi {
                BoundaryMode::Strict
            } else {
                info.boundary.unwrap_or(self.default_boundary)
            },
            generics: decl.generics.clone(),
            params,
            ret: info.ret.clone(),
            body,
            is_receiver,
        }
    }

    fn lower_binding(&mut self, decl: &ast::BindingDecl, info: &BindingInfo) -> IrBinding {
        let is_native = self.program.modules[self.module].is_native;
        if let Some(expr) = &decl.value {
            self.scopes.clear();
            let value = self.expr(expr);
            let actual = self.ty_of(expr);
            let value = self.coerce(value, &actual, &info.ty);
            self.scopes.clear();
            return IrBinding {
                name: decl.name.clone(),
                is_export: info.is_export,
                ty: info.ty.clone(),
                is_native,
                value,
            };
        }
        // Native bindings are immutable accessors backed by the provider; the
        // emitted accessor evaluates the getter (stable by contract).
        IrBinding {
            name: decl.name.clone(),
            is_export: info.is_export,
            ty: info.ty.clone(),
            is_native,
            value: IrExpr::FnCall {
                module: self.module,
                name: decl.name.clone(),
                args: Vec::new(),
                type_args: Vec::new(),
                ty: info.ty.clone(),
                impl_name: Some(native_binding_impl_name(&self.output_name, &decl.name)),
            },
        }
    }

    fn lower_enum(&mut self, decl: &ast::EnumDecl, info: &EnumInfo) -> IrEnum {
        let self_ty = Ty::Named(
            TypeName {
                module: self.module,
                name: info.name.clone(),
            },
            decl.generics
                .iter()
                .map(|generic| Ty::Generic(generic.clone()))
                .collect(),
        );
        if info.is_api || info.is_export {
            if let Some(expr) = decl.invariant.as_ref() {
                self.report_public_predicate_issue(
                    decl.span,
                    "invariant enum",
                    &decl.name,
                    &decl.generics,
                    expr,
                    self_ty.clone(),
                    &[],
                );
            }
        }
        let ctx = PredicateContext {
            self_ty,
            fields: &[],
        };
        let invariant = decl
            .invariant
            .as_ref()
            .map(|expr| self.lower_predicate(expr, &ctx));
        IrEnum {
            name: decl.name.clone(),
            generics: decl.generics.clone(),
            is_export: info.is_export,
            is_api: info.is_api,
            is_abi: info.is_abi,
            variants: info
                .variants
                .iter()
                .map(|variant| IrVariant {
                    name: variant.name.clone(),
                    payload: variant.payload.clone(),
                })
                .collect(),
            invariant,
        }
    }
    // -------------------------------------------------------------- blocks

    fn block(&mut self, block: &ast::Block) -> IrBlock {
        self.scopes.push(HashMap::new());
        let mut stmts = Vec::new();
        for stmt in &block.stmts {
            let lowered = self.stmt_many(stmt);
            if self.pending.is_empty() {
                stmts.extend(lowered);
            } else {
                let mut hoisted = std::mem::take(&mut self.pending);
                hoisted.extend(lowered);
                stmts.extend(hoisted);
            }
        }
        self.scopes.pop();

        let ty = match block.stmts.last() {
            Some(ast::Stmt::Expr(expr)) => self.ty_of(expr),
            _ => Ty::Unit,
        };

        IrBlock { stmts, ty }
    }

    /// Resolve a name used inside a lambda: locals stay, outer bindings are
    /// snapshotted once and renamed to the snapshot.
    fn capture_reference(&mut self, name: &str) -> String {
        let Some(floor) = self.lambda_floors.last().copied() else {
            return name.to_string();
        };
        let is_local = self
            .scopes
            .iter()
            .enumerate()
            .any(|(index, scope)| index >= floor && scope.contains_key(name));
        if is_local {
            return name.to_string();
        }
        let Some((owner_scope, ty)) = self
            .scopes
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, scope)| scope.get(name).map(|ty| (index, ty.clone())))
        else {
            return name.to_string();
        };
        let owner_lambda = self
            .lambda_floors
            .iter()
            .enumerate()
            .rev()
            .find(|(_, floor)| owner_scope >= **floor)
            .map(|(index, _)| index);
        // Capture at every lambda layer from the owner's boundary down to the
        // current lambda: each lambda takes its own value snapshot from its
        // enclosing layer, so mutations in a nested lambda never leak back into
        // the enclosing lambda's snapshot, and each outer invocation creates a
        // fresh snapshot for its inner lambdas.
        let start = owner_lambda.map_or(0, |index| index + 1);
        let current = self.captures.len().saturating_sub(1);
        let mut source = name.to_string();
        for lambda_index in start..=current {
            if let Some(snapshot) = self.captures[lambda_index].get(name).cloned() {
                source = snapshot;
                continue;
            }
            let snapshot = self.temp("captured_value");
            self.capture_snapshots.push(snapshot.clone());
            // The snapshot is written inside the lambda when the captured
            // binding is reassigned there; the write must not leak out.
            let stmt = IrStmt::Let {
                name: snapshot.clone(),
                ty: ty.clone(),
                mutable: true,
                value: IrExpr::Var(source.clone()),
            };
            self.capture_stmts[lambda_index].push(stmt);
            self.captures[lambda_index].insert(name.to_string(), snapshot.clone());
            source = snapshot;
        }
        source
    }

    /// A readable local name for a generated binding. The base is used as-is
    /// when no source identifier or earlier temporary contains it; otherwise a
    /// numeric suffix keeps every temporary distinct.
    fn fresh(&mut self, base: &str) -> String {
        let name = if !self.names.contains(base) {
            base.to_string()
        } else {
            let mut suffix = 2usize;
            loop {
                let candidate = format!("{base}_{suffix}");
                if !self.names.contains(&candidate) {
                    break candidate;
                }
                suffix += 1;
            }
        };
        self.names.insert(name.clone());
        name
    }

    fn temp(&mut self, base: &str) -> String {
        self.fresh(base)
    }

    fn seq_temp(&mut self, base: &str) -> String {
        self.fresh(base)
    }

    /// Move this lambda's snapshots into the enclosing pending prelude: they
    /// run once when the lambda is created, never per call.
    fn flush_captures(&mut self) {
        if let Some(captures) = self.capture_stmts.pop() {
            self.pending.extend(captures);
        }
    }

    /// Lower an expression that feeds a nested block (`if`/`for`/`while`
    /// condition, `for` iterable, `match` scrutinee). Statements produced by
    /// the expression belong before the construct, not inside the block that
    /// happens to be lowered next.
    fn take_prelude(&mut self) -> Vec<IrStmt> {
        std::mem::take(&mut self.pending)
    }

    /// Type arguments of a generic callee, unified from its declared parameter
    /// types and the actual argument types.
    fn fn_type_args(
        &self,
        params: &[(String, Ty, Span)],
        generics: &[String],
        actual: &[Ty],
    ) -> Vec<Ty> {
        if generics.is_empty() {
            return Vec::new();
        }
        let mut subst: HashMap<String, Ty> = HashMap::new();
        for (param, actual) in params.iter().zip(actual.iter()) {
            unify_ty(&param.1, actual, &mut subst);
        }
        generics
            .iter()
            .map(|generic| subst.get(generic).cloned().unwrap_or(Ty::Error))
            .collect()
    }

    /// Statements that expand to several IR statements.
    fn stmt_many(&mut self, stmt: &ast::Stmt) -> Vec<IrStmt> {
        if let ast::Stmt::LetDestructure {
            mutable,
            fields,
            value,
            span: _,
            ..
        } = stmt
        {
            let temp = self.temp("destructured_value");
            let value_ty = self.ty_of(value);
            let value_ir = self.expr(value);
            let mut out = vec![IrStmt::Let {
                name: temp.clone(),
                ty: value_ty.clone(),
                mutable: false,
                value: value_ir,
            }];
            self.lower_destructure_fields(&temp, &value_ty, fields, *mutable, &mut out);
            return out;
        }
        vec![self.stmt(stmt)]
    }

    fn lower_destructure_fields(
        &mut self,
        base: &str,
        base_ty: &Ty,
        fields: &[ast::DestructureField],
        mutable: bool,
        out: &mut Vec<IrStmt>,
    ) {
        for field in fields {
            match field {
                ast::DestructureField::Binding {
                    field: name, alias, ..
                } => {
                    let binding = alias.clone().unwrap_or_else(|| name.clone());
                    let ty = self.field_type(base_ty, name);
                    self.declare(&binding, ty.clone());
                    out.push(IrStmt::Let {
                        name: binding,
                        ty: ty.clone(),
                        mutable,
                        value: IrExpr::Field {
                            base: Box::new(IrExpr::Var(base.to_string())),
                            name: name.clone(),
                            ty,
                        },
                    });
                }
                ast::DestructureField::Nested {
                    field: name,
                    fields: nested,
                    ..
                } => {
                    let nested_ty = self.field_type(base_ty, name);
                    let nested_temp = self.temp("destructured_nested");
                    out.push(IrStmt::Let {
                        name: nested_temp.clone(),
                        ty: nested_ty.clone(),
                        mutable: false,
                        value: IrExpr::Field {
                            base: Box::new(IrExpr::Var(base.to_string())),
                            name: name.clone(),
                            ty: nested_ty.clone(),
                        },
                    });
                    self.lower_destructure_fields(&nested_temp, &nested_ty, nested, mutable, out);
                }
            }
        }
    }

    fn field_type(&self, ty: &Ty, field: &str) -> Ty {
        let Ty::Named(type_name, args) = ty else {
            return Ty::Error;
        };
        let Some(decl) = self.program.struct_of(type_name) else {
            return Ty::Error;
        };
        let Some(declared) = decl.fields.iter().find(|candidate| candidate.name == field) else {
            return Ty::Error;
        };
        let subst: HashMap<String, Ty> = decl
            .generics
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        substitute(&declared.ty, &subst)
    }

    fn stmt(&mut self, stmt: &ast::Stmt) -> IrStmt {
        match stmt {
            ast::Stmt::Let {
                mutable,
                name,
                value,
                span,
                ..
            } => {
                let value_ir = self.expr(value);
                let actual = self.ty_of(value);
                let ty = self
                    .declared_let_ty(*span, name)
                    .unwrap_or_else(|| actual.clone());
                let value_ir = self.coerce(value_ir, &actual, &ty);
                self.declare(name, ty.clone());
                IrStmt::Let {
                    name: name.clone(),
                    ty,
                    mutable: *mutable,
                    value: value_ir,
                }
            }
            ast::Stmt::Assign { name, value, .. } => {
                let value_ir = self.expr(value);
                let actual = self.ty_of(value);
                let value_ir = match self.local_ty(name) {
                    Some(expected) => self.coerce(value_ir, &actual, &expected),
                    None => value_ir,
                };
                // Inside a lambda, a write to an outer binding goes to the
                // snapshot, exactly like a read: mutations must not leak out
                // (docs/spec.md, "Closures").
                let target = self.capture_reference(name);
                IrStmt::Assign {
                    name: target,
                    value: value_ir,
                }
            }
            ast::Stmt::Return { value, .. } => {
                let expected = self.ret_ty.clone();
                IrStmt::Return(value.as_ref().map(|expr| {
                    let value_ir = self.expr(expr);
                    let actual = self.ty_of(expr);
                    self.coerce(value_ir, &actual, &expected)
                }))
            }
            ast::Stmt::For {
                var, iter, body, ..
            } => {
                let iter_ty = self.ty_of(iter);
                let (element, iter_ir) = match iter_ty.clone() {
                    Ty::List(inner) => (*inner, self.expr(iter)),
                    Ty::Dict(_) => (
                        Ty::Text(TextType::Utf8),
                        IrExpr::Builtin {
                            kind: Builtin::DictKeys,
                            receiver: Box::new(self.expr(iter)),
                            recv_ty: iter_ty.clone(),
                            args: Vec::new(),
                            ty: Ty::list(Ty::Text(TextType::Utf8)),
                        },
                    ),
                    Ty::Set(inner) => {
                        let items = Ty::list((*inner).clone());
                        (
                            (*inner).clone(),
                            IrExpr::Builtin {
                                kind: Builtin::SetItems,
                                receiver: Box::new(self.expr(iter)),
                                recv_ty: iter_ty.clone(),
                                args: Vec::new(),
                                ty: items,
                            },
                        )
                    }
                    Ty::Map(key, _) => {
                        let keys = Ty::list((*key).clone());
                        (
                            (*key).clone(),
                            IrExpr::Builtin {
                                kind: Builtin::MapKeys,
                                receiver: Box::new(self.expr(iter)),
                                recv_ty: iter_ty.clone(),
                                args: Vec::new(),
                                ty: keys,
                            },
                        )
                    }
                    _ => (Ty::Error, self.expr(iter)),
                };
                let iter_prelude = self.take_prelude();
                self.scopes.push(HashMap::new());
                self.declare(var, element.clone());
                let body_ir = self.block(body);
                self.scopes.pop();
                self.pending.extend(iter_prelude);
                IrStmt::For {
                    var: var.clone(),
                    ty: element,
                    iter: iter_ir,
                    body: body_ir,
                }
            }
            ast::Stmt::LetDestructure { span, .. } => {
                self.diag(*span, "destructuring is lowered as several bindings");
                IrStmt::Expr(IrExpr::Var("undefined".to_string()))
            }
            ast::Stmt::Break { .. } => IrStmt::Break,
            ast::Stmt::Continue { .. } => IrStmt::Continue,
            ast::Stmt::While { cond, body, .. } => {
                let cond = self.expr(cond);
                let cond_prelude = self.take_prelude();
                let body = self.block(body);
                if cond_prelude.is_empty() {
                    IrStmt::While { cond, body }
                } else {
                    let mut stmts = cond_prelude;
                    let break_if_false = IrExpr::If {
                        cond: Box::new(IrExpr::Un {
                            op: UnOp::Not,
                            value: Box::new(cond),
                            ty: Ty::Bool,
                        }),
                        then_block: IrBlock {
                            stmts: vec![IrStmt::Break],
                            ty: Ty::Unit,
                        },
                        else_branch: Some(IrElse::Block(body)),
                        ty: Ty::Unit,
                    };
                    stmts.push(IrStmt::Expr(break_if_false));
                    IrStmt::While {
                        cond: IrExpr::Bool(true),
                        body: IrBlock {
                            stmts,
                            ty: Ty::Unit,
                        },
                    }
                }
            }
            ast::Stmt::Expr(expr) => IrStmt::Expr(self.expr(expr)),
        }
    }

    // --------------------------------------------------------- expressions

    fn expr(&mut self, expr: &ast::Expr) -> IrExpr {
        match expr {
            ast::Expr::Int { raw, span } => {
                if let Ty::Fixed(kind) = self.ty_of(expr) {
                    match kind.parse_literal(raw, false) {
                        Ok(bits) => IrExpr::FixedInt { ty: kind, bits },
                        Err(message) => {
                            self.diag(*span, message);
                            IrExpr::FixedInt { ty: kind, bits: 0 }
                        }
                    }
                } else {
                    match parse_integer_magnitude(raw)
                        .ok()
                        .and_then(|magnitude| i64::try_from(magnitude).ok())
                    {
                        Some(value) => IrExpr::Int(value),
                        None => {
                            self.diag(*span, "integer literal does not fit in `Int` (i64)");
                            IrExpr::Int(0)
                        }
                    }
                }
            }
            ast::Expr::Decimal { raw, span } => {
                let literal = match self.ty_of(expr) {
                    Ty::DecimalFixed { scale, width } => {
                        parse_decimal_literal_for(raw, false, scale, width)
                    }
                    _ => parse_decimal_literal(raw),
                };
                let ty = self.ty_of(expr);
                let fixed = matches!(ty, Ty::DecimalFixed { .. });
                match literal {
                    Ok(value) if fixed => IrExpr::DecimalFixed { value, ty },
                    Ok(value) => IrExpr::Decimal(value),
                    Err(message) => {
                        let scale = decimal_fixed_info(&ty).map(|(scale, _)| scale).unwrap_or(0);
                        let value = lt_hir::DecimalLit { coef: 0, scale };
                        self.diag(*span, message);
                        if fixed {
                            IrExpr::DecimalFixed { value, ty }
                        } else {
                            IrExpr::Decimal(value)
                        }
                    }
                }
            }
            ast::Expr::Str { value, .. } => IrExpr::Str {
                value: value.clone(),
                ty: self.ty_of(expr),
            },
            ast::Expr::Bytes { value, .. } => IrExpr::Bytes {
                value: value.clone(),
                ty: self.ty_of(expr),
            },
            ast::Expr::Bool { value, .. } => IrExpr::Bool(*value),
            ast::Expr::NoneLit { .. } => IrExpr::NewVariant {
                target: VariantRef::Option,
                variant: "None".to_string(),
                args: Vec::new(),
                ty: self.ty_of(expr),
            },
            ast::Expr::Ident { name, .. } => {
                if self.scopes.iter().any(|scope| scope.contains_key(name)) {
                    let resolved = self.capture_reference(name);
                    IrExpr::Var(resolved)
                } else if let Some((module, binding)) = self.binding_ref(name) {
                    IrExpr::BindingRef {
                        module,
                        name: binding.name.clone(),
                        ty: binding.ty.clone(),
                    }
                } else if let Some((module, decl)) = self.fn_ref(name) {
                    IrExpr::FnRef {
                        module,
                        name: decl.name.clone(),
                        ty: self.ty_of(expr),
                    }
                } else {
                    IrExpr::Var(name.clone())
                }
            }
            ast::Expr::List { items, .. } => {
                let ty = self.ty_of(expr);
                let element = match &ty {
                    Ty::List(inner) => Some((**inner).clone()),
                    Ty::Array(inner, dims) => Some(if dims.len() == 1 {
                        (**inner).clone()
                    } else {
                        Ty::Array(inner.clone(), dims[1..].to_vec())
                    }),
                    _ => None,
                };
                let lowered = items
                    .iter()
                    .map(|item| {
                        let value = self.expr(item);
                        let actual = self.ty_of(item);
                        match &element {
                            Some(expected) => self.coerce(value, &actual, expected),
                            None => value,
                        }
                    })
                    .collect();
                IrExpr::List { items: lowered, ty }
            }
            ast::Expr::Index { base, index, .. } => {
                let receiver_ty = self.ty_of(base);
                let kind = match receiver_ty {
                    Ty::List(_) => Builtin::ListGet,
                    Ty::Array(_, _) => Builtin::ArrayGet,
                    Ty::Str => Builtin::StrChar,
                    Ty::Text(_) => Builtin::TextIndex,
                    Ty::Map(_, _) => Builtin::MapGet,
                    Ty::Dict(_) => Builtin::DictGet,
                    _ => Builtin::ListGet,
                };
                IrExpr::Builtin {
                    kind,
                    receiver: Box::new(self.expr(base)),
                    recv_ty: receiver_ty,
                    args: vec![self.expr(index)],
                    ty: self.ty_of(expr),
                }
            }
            ast::Expr::Dict { entries, .. } => {
                let ty = self.ty_of(expr);
                let value_ty = match &ty {
                    Ty::Dict(inner) => Some((**inner).clone()),
                    _ => None,
                };
                let lowered = entries
                    .iter()
                    .map(|(key, value)| {
                        let value_ir = self.expr(value);
                        let actual = self.ty_of(value);
                        let value_ir = match &value_ty {
                            Some(expected) => self.coerce(value_ir, &actual, expected),
                            None => value_ir,
                        };
                        (self.expr(key), value_ir)
                    })
                    .collect();
                IrExpr::DictLit {
                    entries: lowered,
                    ty,
                }
            }
            ast::Expr::Call { callee, args, span } => self.call(callee, args, *span, expr),
            ast::Expr::Lambda { params, body, .. } => {
                let ty = self.ty_of(expr);
                let has_ret = matches!(ty, Ty::Fn(_, _));
                let (param_tys, ret) = match ty {
                    Ty::Fn(params, ret) => (params, *ret),
                    _ => (Vec::new(), Ty::Error),
                };
                self.scopes.push(HashMap::new());
                self.lambda_floors.push(self.scopes.len() - 1);
                self.captures.push(HashMap::new());
                self.capture_stmts.push(Vec::new());
                let mut ir_params = Vec::new();
                for (param, ty) in params.iter().zip(param_tys) {
                    self.declare(&param.name, ty.clone());
                    ir_params.push(IrParam {
                        name: param.name.clone(),
                        ty,
                    });
                }
                // A lambda body is checked against the lambda's own return
                // type, not the enclosing function's: `?` and `return` inside
                // it must not resolve to the outer signature, and a widened
                // result needs the same coercion the builtin-callback path
                // applies.
                let previous_ret = self.ret_ty.clone();
                if has_ret {
                    self.ret_ty = ret.clone();
                }
                let body_base = self.pending.len();
                let (body, body_ty) = match body {
                    LambdaBody::Expr(inner) => {
                        let actual = self.ty_of(inner);
                        let lowered = self.expr(inner);
                        (
                            IrLambdaBody::Expr(Box::new(self.coerce(lowered, &actual, &ret))),
                            actual,
                        )
                    }
                    LambdaBody::Block(block) => {
                        let actual = match block.stmts.last() {
                            Some(ast::Stmt::Expr(inner)) => self.ty_of(inner),
                            _ => Ty::Unit,
                        };
                        let lowered = self.block(block);
                        (
                            IrLambdaBody::Block(self.coerce_tail(lowered, &actual, &ret)),
                            actual,
                        )
                    }
                };
                // A nested lambda's snapshot is created when it is *created*,
                // which is inside this body: it must run per call, so an
                // expression body becomes a block that carries the prelude.
                let body = match body {
                    IrLambdaBody::Expr(value) => {
                        let prelude = self.pending.split_off(body_base);
                        if prelude.is_empty() {
                            IrLambdaBody::Expr(value)
                        } else {
                            let mut stmts = prelude;
                            stmts.push(IrStmt::Expr(*value));
                            IrLambdaBody::Block(IrBlock { stmts, ty: body_ty })
                        }
                    }
                    other => other,
                };
                self.ret_ty = previous_ret;
                self.flush_captures();
                self.captures.pop();
                self.lambda_floors.pop();
                self.scopes.pop();
                IrExpr::Lambda {
                    params: ir_params,
                    ret,
                    body,
                }
            }
            ast::Expr::Field { base, name, .. } => {
                // `pkg.Enum.Variant`
                if let ast::Expr::Field {
                    base: inner,
                    name: enum_name,
                    ..
                } = base.as_ref()
                {
                    if let ast::Expr::Ident { name: owner, .. } = inner.as_ref() {
                        let is_local = self.scopes.iter().any(|scope| scope.contains_key(owner));
                        if !is_local {
                            if let Some(module) = self.package_ref(owner) {
                                if let Some((decl, type_name)) =
                                    self.qualified_enum(module, enum_name)
                                {
                                    return IrExpr::NewVariant {
                                        target: VariantRef::Enum {
                                            module: type_name.module,
                                            name: decl.name.clone(),
                                        },
                                        variant: name.clone(),
                                        args: Vec::new(),
                                        ty: self.ty_of(expr),
                                    };
                                }
                            }
                        }
                    }
                }
                if let ast::Expr::Ident { name: owner, .. } = base.as_ref() {
                    let is_local = self.scopes.iter().any(|scope| scope.contains_key(owner));
                    if !is_local {
                        if let Some(module) = self.package_ref(owner) {
                            if let Some((owner, binding)) =
                                find_public_binding(self.program, module, name)
                            {
                                return IrExpr::BindingRef {
                                    module: owner,
                                    name: binding.name.clone(),
                                    ty: binding.ty.clone(),
                                };
                            }
                        }
                    }
                    if let Some((decl, type_name)) = self.enum_ref(owner) {
                        return IrExpr::NewVariant {
                            target: VariantRef::Enum {
                                module: type_name.module,
                                name: decl.name.clone(),
                            },
                            variant: name.clone(),
                            args: Vec::new(),
                            ty: self.ty_of(expr),
                        };
                    }
                }
                IrExpr::Field {
                    base: Box::new(self.expr(base)),
                    name: name.clone(),
                    ty: self.ty_of(expr),
                }
            }
            ast::Expr::Try { value, .. } => {
                let source_ty = self.ty_of(value);
                let value_ir = self.expr(value);
                let ty = self.ty_of(expr);
                IrExpr::Try {
                    value: Box::new(value_ir),
                    source_ty,
                    ty,
                }
            }
            ast::Expr::Template { parts, exprs, .. } => IrExpr::Template {
                parts: parts.clone(),
                exprs: exprs.iter().map(|inner| self.expr(inner)).collect(),
                ty: self.ty_of(expr),
            },
            ast::Expr::TaggedTemplate {
                tag, parts, exprs, ..
            } => self.tagged(tag, parts, exprs, expr),
            ast::Expr::Jsx(element) => {
                let ty = self.ty_of(expr);
                self.jsx(element, ty)
            }
            ast::Expr::If {
                cond,
                then_block,
                else_branch,
                ..
            } => {
                let result_ty = self.ty_of(expr);
                let cond = Box::new(self.expr(cond));
                // Statements from the condition run before the `if`, never
                // inside the branch that is lowered next.
                let cond_prelude = self.take_prelude();
                let then_block_ir = self.block(then_block);
                let then_actual = then_block_ir.ty.clone();
                let then_block = self.coerce_tail(then_block_ir, &then_actual, &result_ty);
                let else_branch = else_branch.as_ref().map(|branch| match branch {
                    ast::ElseBranch::Block(block) => {
                        let block_ir = self.block(block);
                        let actual = block_ir.ty.clone();
                        IrElse::Block(self.coerce_tail(block_ir, &actual, &result_ty))
                    }
                    ast::ElseBranch::If(nested) => {
                        let actual = self.ty_of(nested);
                        let nested_ir = self.expr(nested);
                        IrElse::If(Box::new(self.coerce(nested_ir, &actual, &result_ty)))
                    }
                });
                self.pending.extend(cond_prelude);
                IrExpr::If {
                    cond,
                    then_block,
                    else_branch,
                    ty: result_ty,
                }
            }
            ast::Expr::Match {
                scrutinee, arms, ..
            } => self.match_expr(scrutinee, arms, expr),
            ast::Expr::Binary {
                op,
                lhs,
                rhs,
                span: _,
            } => {
                let ty = self.ty_of(expr);
                let result_base = match &ty {
                    Ty::Result(ok, _) if matches!(**ok, Ty::Decimal) => Some(Ty::Decimal),
                    Ty::Result(ok, _) if matches!(**ok, Ty::Int) => Some(Ty::Int),
                    Ty::Result(ok, _) if matches!(**ok, Ty::Fixed(_)) => Some((**ok).clone()),
                    Ty::Result(ok, _) if matches!(**ok, Ty::DecimalFixed { .. }) => {
                        Some((**ok).clone())
                    }
                    Ty::Result(ok, _) if matches!(**ok, Ty::Bool) => Some(Ty::Bool),
                    _ => None,
                };
                let arithmetic = matches!(
                    op,
                    AstBinOp::Add | AstBinOp::Sub | AstBinOp::Mul | AstBinOp::Div | AstBinOp::Rem
                );
                if let (Some(base), true) = (result_base.clone(), arithmetic) {
                    if let Ty::DecimalFixed { scale, width } = base {
                        let lhs_ty = self.ty_of(lhs);
                        let rhs_ty = self.ty_of(rhs);
                        let lhs_info = decimal_fixed_info(&lhs_ty).unwrap_or((scale, width));
                        let rhs_info = decimal_fixed_info(&rhs_ty).unwrap_or((scale, width));
                        let kind = match op {
                            AstBinOp::Add => Builtin::DecimalFixedAdd { scale, width },
                            AstBinOp::Sub => Builtin::DecimalFixedSub { scale, width },
                            AstBinOp::Mul => Builtin::DecimalFixedMul {
                                s1: lhs_info.0,
                                s2: rhs_info.0,
                                width,
                            },
                            AstBinOp::Div => Builtin::DecimalFixedDiv { scale, width },
                            AstBinOp::Rem => Builtin::DecimalFixedRem { scale, width },
                            _ => unreachable!(),
                        };
                        let lhs_ir = self.expr(lhs);
                        let rhs_ir = self.expr(rhs);
                        let operands = vec![(lhs_ir, lhs_ty), (rhs_ir, rhs_ty)];
                        let target = Ty::decimal_fixed(lhs_info.0, width);
                        return self.numeric_result_builtin(kind, &operands, &[], ty, &target);
                    }
                    let kind = match (op, &base) {
                        (AstBinOp::Add, Ty::Decimal) => Builtin::DecimalAdd,
                        (AstBinOp::Sub, Ty::Decimal) => Builtin::DecimalSub,
                        (AstBinOp::Mul, Ty::Decimal) => Builtin::DecimalMul,
                        (AstBinOp::Div, Ty::Decimal) => Builtin::DecimalDiv,
                        (AstBinOp::Rem, Ty::Decimal) => Builtin::DecimalRem,
                        (AstBinOp::Add, Ty::Int) => Builtin::IntAdd,
                        (AstBinOp::Sub, Ty::Int) => Builtin::IntSub,
                        (AstBinOp::Mul, Ty::Int) => Builtin::IntMul,
                        (AstBinOp::Div, Ty::Int) => Builtin::IntDiv,
                        (AstBinOp::Rem, Ty::Int) => Builtin::IntRem,
                        (AstBinOp::Add, Ty::Fixed(k)) => Builtin::FixedAdd(*k),
                        (AstBinOp::Sub, Ty::Fixed(k)) => Builtin::FixedSub(*k),
                        (AstBinOp::Mul, Ty::Fixed(k)) => Builtin::FixedMul(*k),
                        (AstBinOp::Div, Ty::Fixed(k)) => Builtin::FixedDiv(*k),
                        (AstBinOp::Rem, Ty::Fixed(k)) => Builtin::FixedRem(*k),
                        _ => unreachable!(),
                    };
                    let lhs_ty = self.ty_of(lhs);
                    let rhs_ty = self.ty_of(rhs);
                    let lhs_ir = self.expr(lhs);
                    let rhs_ir = self.expr(rhs);
                    let operands = vec![(lhs_ir, lhs_ty), (rhs_ir, rhs_ty)];
                    return self.numeric_result_builtin(kind, &operands, &[], ty, &base);
                }
                let comparison = matches!(
                    op,
                    AstBinOp::Eq
                        | AstBinOp::Ne
                        | AstBinOp::Lt
                        | AstBinOp::Le
                        | AstBinOp::Gt
                        | AstBinOp::Ge
                );
                if result_base.is_some() && comparison {
                    let strip = |ty: &Ty| match ty {
                        Ty::Result(ok, err) if matches!(err.as_ref(), Ty::Named(name, _) if name.name == "NumError") => {
                            (**ok).clone()
                        }
                        other => other.clone(),
                    };
                    let lhs_ty = self.ty_of(lhs);
                    let rhs_ty = self.ty_of(rhs);
                    let left_base = strip(&lhs_ty);
                    let right_base = strip(&rhs_ty);
                    let target = if matches!(
                        (&left_base, &right_base),
                        (Ty::Int, Ty::Decimal) | (Ty::Decimal, Ty::Int)
                    ) {
                        Ty::Decimal
                    } else if matches!(left_base, Ty::DecimalFixed { .. }) {
                        left_base.clone()
                    } else if matches!(right_base, Ty::DecimalFixed { .. }) {
                        right_base.clone()
                    } else if matches!(left_base, Ty::Decimal) || matches!(right_base, Ty::Decimal)
                    {
                        Ty::Decimal
                    } else if matches!(left_base, Ty::Fixed(_)) {
                        left_base.clone()
                    } else if matches!(right_base, Ty::Fixed(_)) {
                        right_base.clone()
                    } else {
                        left_base.clone()
                    };
                    let lhs_ir = self.expr(lhs);
                    let rhs_ir = self.expr(rhs);
                    let operands = vec![(lhs_ir, lhs_ty), (rhs_ir, rhs_ty)];
                    return self.numeric_compare_result(lower_binop(*op), &operands, ty, &target);
                }
                if let Ty::Fixed(kind) = ty.clone() {
                    let receiver = self.expr(lhs);
                    let lhs_ty = self.ty_of(lhs);
                    let arg = self.expr(rhs);
                    let builtin_kind = match op {
                        AstBinOp::BitAnd => Builtin::FixedBitAnd(kind),
                        AstBinOp::BitOr => Builtin::FixedBitOr(kind),
                        AstBinOp::BitXor => Builtin::FixedBitXor(kind),
                        AstBinOp::Shl => Builtin::FixedShl(kind),
                        AstBinOp::Shr => Builtin::FixedShr(kind),
                        _ => Builtin::FixedAdd(kind),
                    };
                    return IrExpr::Builtin {
                        kind: builtin_kind,
                        receiver: Box::new(receiver),
                        recv_ty: lhs_ty,
                        args: vec![arg],
                        ty,
                    };
                }
                let lhs_ty = self.ty_of(lhs);
                let rhs_ty = self.ty_of(rhs);
                let numeric_mix = matches!(
                    (&lhs_ty, &rhs_ty),
                    (Ty::Int, Ty::Decimal) | (Ty::Decimal, Ty::Int)
                );
                let mut lhs_ir = self.expr(lhs);
                let mut rhs_ir = self.expr(rhs);
                if numeric_mix {
                    if matches!(lhs_ty, Ty::Int) {
                        lhs_ir = self.coerce(lhs_ir, &lhs_ty, &Ty::Decimal);
                    }
                    if matches!(rhs_ty, Ty::Int) {
                        rhs_ir = self.coerce(rhs_ir, &rhs_ty, &Ty::Decimal);
                    }
                }
                if matches!(
                    *op,
                    AstBinOp::Eq
                        | AstBinOp::Ne
                        | AstBinOp::Lt
                        | AstBinOp::Le
                        | AstBinOp::Gt
                        | AstBinOp::Ge
                ) {
                    let unified = if matches!(lhs_ty, Ty::Text(_)) || matches!(rhs_ty, Ty::Text(_))
                    {
                        Ty::Text(TextType::Utf8)
                    } else if matches!(lhs_ty, Ty::Str) && matches!(rhs_ty, Ty::Str) {
                        Ty::Str
                    } else {
                        Ty::Error
                    };
                    if !matches!(unified, Ty::Error) {
                        lhs_ir = self.coerce(lhs_ir, &lhs_ty, &unified);
                        rhs_ir = self.coerce(rhs_ir, &rhs_ty, &unified);
                    }
                }
                IrExpr::Bin {
                    op: lower_binop(*op),
                    lhs: Box::new(lhs_ir),
                    rhs: Box::new(rhs_ir),
                    ty,
                }
            }
            ast::Expr::Unary { op, value, .. } => {
                let ty = self.ty_of(expr);
                if matches!(op, AstUnOp::Neg) {
                    match value.as_ref() {
                        ast::Expr::Int { raw, span } => {
                            if let Ty::Fixed(kind) = ty.clone() {
                                return match kind.parse_literal(raw, true) {
                                    Ok(bits) => IrExpr::FixedInt { ty: kind, bits },
                                    Err(message) => {
                                        self.diag(*span, message);
                                        IrExpr::FixedInt { ty: kind, bits: 0 }
                                    }
                                };
                            }
                            let value = parse_integer_magnitude(raw).ok().and_then(|magnitude| {
                                if magnitude == (i64::MAX as u128) + 1 {
                                    Some(i64::MIN)
                                } else if magnitude <= i64::MAX as u128 {
                                    Some(-(magnitude as i64))
                                } else {
                                    None
                                }
                            });
                            return match value {
                                Some(value) => IrExpr::Int(value),
                                None => {
                                    self.diag(
                                        *span,
                                        "negated integer literal does not fit in `Int` (i64)",
                                    );
                                    IrExpr::Int(0)
                                }
                            };
                        }
                        ast::Expr::Decimal { raw, span } => {
                            let literal = match &ty {
                                Ty::DecimalFixed { scale, width } => {
                                    parse_decimal_literal_for(raw, true, *scale, *width)
                                }
                                _ => parse_signed_decimal_literal(raw, true),
                            };
                            match literal {
                                Ok(literal) => {
                                    return if matches!(ty, Ty::DecimalFixed { .. }) {
                                        IrExpr::DecimalFixed {
                                            value: literal,
                                            ty: ty.clone(),
                                        }
                                    } else {
                                        IrExpr::Decimal(literal)
                                    };
                                }
                                Err(message) => {
                                    self.diag(*span, message);
                                    let scale = match &ty {
                                        Ty::DecimalFixed { scale, .. } => *scale,
                                        _ => 0,
                                    };
                                    let value = lt_hir::DecimalLit { coef: 0, scale };
                                    return if matches!(ty, Ty::DecimalFixed { .. }) {
                                        IrExpr::DecimalFixed {
                                            value,
                                            ty: ty.clone(),
                                        }
                                    } else {
                                        IrExpr::Decimal(value)
                                    };
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if matches!(op, AstUnOp::Neg) {
                    let neg_base = match &ty {
                        Ty::Result(ok, _) if matches!(**ok, Ty::Decimal) => Some(Ty::Decimal),
                        Ty::Result(ok, _) if matches!(**ok, Ty::Int) => Some(Ty::Int),
                        Ty::Result(ok, _) if matches!(**ok, Ty::Fixed(_)) => Some((**ok).clone()),
                        Ty::Result(ok, _) if matches!(**ok, Ty::DecimalFixed { .. }) => {
                            Some((**ok).clone())
                        }
                        _ => None,
                    };
                    if let Some(base) = neg_base {
                        let value_ty = self.ty_of(value);
                        let value_ir = self.expr(value);
                        let kind = match &base {
                            Ty::Decimal => Builtin::DecimalNeg,
                            Ty::Int => Builtin::IntNeg,
                            Ty::Fixed(k) => Builtin::FixedNeg(*k),
                            Ty::DecimalFixed { scale, width } => Builtin::DecimalFixedNeg {
                                scale: *scale,
                                width: *width,
                            },
                            _ => unreachable!(),
                        };
                        return self.numeric_result_builtin(
                            kind,
                            &[(value_ir, value_ty)],
                            &[],
                            ty,
                            &base,
                        );
                    }
                }
                if let (AstUnOp::BitNot, Ty::Fixed(kind)) = (op, &ty) {
                    let value_ty = self.ty_of(value);
                    let value_ir = self.expr(value);
                    return IrExpr::Builtin {
                        kind: Builtin::FixedBitNot(*kind),
                        receiver: Box::new(value_ir),
                        recv_ty: value_ty,
                        args: Vec::new(),
                        ty,
                    };
                }
                IrExpr::Un {
                    op: match op {
                        AstUnOp::Not => UnOp::Not,
                        AstUnOp::Neg => UnOp::Neg,
                        AstUnOp::BitNot => UnOp::Not,
                    },
                    value: Box::new(self.expr(value)),
                    ty,
                }
            }
        }
    }

    fn positional<'e>(&mut self, args: &'e ast::Args, span: Span) -> Option<Vec<&'e ast::Expr>> {
        match args {
            ast::Args::Empty => Some(Vec::new()),
            ast::Args::Positional(items) => Some(items.iter().collect()),
            ast::Args::Named(_) => {
                self.diag(span, "this call takes positional arguments only");
                None
            }
        }
    }

    fn struct_new(
        &mut self,
        decl: &StructInfo,
        type_name: TypeName,
        args: &ast::Args,
        span: Span,
        ty: Ty,
    ) -> IrExpr {
        let ast::Args::Named(named) = args else {
            return self.unsupported(span, "construction needs named arguments");
        };
        let subst: HashMap<String, Ty> = match &ty {
            Ty::Named(_, type_args) if type_args.len() == decl.generics.len() => decl
                .generics
                .iter()
                .cloned()
                .zip(type_args.iter().cloned())
                .collect(),
            _ => HashMap::new(),
        };
        let lowered: Vec<(String, IrExpr)> = decl
            .fields
            .iter()
            .map(|field| {
                let value = named
                    .iter()
                    .find(|arg| arg.name == field.name)
                    .map(|arg| {
                        let value = self.expr(&arg.value);
                        let actual = self.ty_of(&arg.value);
                        let expected = substitute(&field.ty, &subst);
                        self.coerce(value, &actual, &expected)
                    })
                    .unwrap_or_else(|| IrExpr::Var("undefined".to_string()));
                (field.name.clone(), value)
            })
            .collect();
        IrExpr::StructNew {
            module: type_name.module,
            strukt: decl.name.clone(),
            args: lowered,
            ty,
        }
    }

    fn positional_call(
        &mut self,
        args: &ast::Args,
        span: Span,
        module: ModuleId,
        name: &str,
        ty: Ty,
    ) -> IrExpr {
        let Some(items) = self.positional(args, span) else {
            return IrExpr::Var("undefined".to_string());
        };
        let (params, generics) = self
            .program
            .find_fn(module, name)
            .map(|decl| (decl.params.clone(), decl.generics.clone()))
            .unwrap_or_default();
        let actual: Vec<Ty> = items.iter().map(|item| self.ty_of(item)).collect();
        let args = self.lower_args(&items, &params);
        let type_args = self.fn_type_args(&params, &generics, &actual);
        IrExpr::FnCall {
            module,
            name: name.to_string(),
            args,
            type_args,
            ty,
            impl_name: None,
        }
    }

    fn package_call(
        &mut self,
        module: ModuleId,
        name: &str,
        args: &ast::Args,
        span: Span,
        ty: Ty,
    ) -> IrExpr {
        let program = self.program;
        if let Some((owner, decl)) = find_public_fn(program, module, name) {
            let fn_name = decl.name.clone();
            return self.positional_call(args, span, owner, &fn_name, ty);
        }
        if let Some((owner, binding)) = find_public_binding(program, module, name) {
            let binding = binding.clone();
            let Some(items) = self.positional(args, span) else {
                return IrExpr::Var("undefined".to_string());
            };
            let params: Vec<(String, Ty, Span)> = match &binding.ty {
                Ty::Fn(params, _) | Ty::FnPtr(params, _) => params
                    .iter()
                    .enumerate()
                    .map(|(index, ty)| (format!("_{index}"), ty.clone(), span))
                    .collect(),
                _ => Vec::new(),
            };
            let args = self.lower_args(&items, &params);
            return IrExpr::CallValue {
                callee: Box::new(IrExpr::BindingRef {
                    module: owner,
                    name: binding.name.clone(),
                    ty: binding.ty.clone(),
                }),
                args,
                ty,
            };
        }
        if let Some((owner, decl)) = find_public_struct(program, module, name) {
            let decl = decl.clone();
            let type_name = TypeName {
                module: owner,
                name: decl.name.clone(),
            };
            return self.struct_new(&decl, type_name, args, span, ty);
        }
        self.unsupported(span, format!("unsupported package member `{name}`"))
    }

    fn call(
        &mut self,
        callee: &ast::Expr,
        args: &ast::Args,
        span: Span,
        whole: &ast::Expr,
    ) -> IrExpr {
        let ty = self.ty_of(whole);

        match callee {
            ast::Expr::Ident { name, .. } => {
                if let Some((decl, type_name)) = self.struct_ref(name) {
                    let decl = decl.clone();
                    return self.struct_new(&decl, type_name, args, span, ty);
                }

                if matches!(name.as_str(), "Some" | "Ok" | "Err") {
                    let Some(items) = self.positional(args, span) else {
                        return IrExpr::Var("undefined".to_string());
                    };
                    let target = if name == "Some" {
                        VariantRef::Option
                    } else {
                        VariantRef::Result
                    };
                    let payload = match (&target, &ty) {
                        (VariantRef::Option, Ty::Option(inner)) => vec![(**inner).clone()],
                        (VariantRef::Result, Ty::Result(ok, _)) if name == "Ok" => {
                            vec![(**ok).clone()]
                        }
                        (VariantRef::Result, Ty::Result(_, err)) => vec![(**err).clone()],
                        _ => Vec::new(),
                    };
                    let args = self.variant_args(&items, &payload);
                    return IrExpr::NewVariant {
                        target,
                        variant: name.clone(),
                        args,
                        ty,
                    };
                }

                // A local variable shadows a package function of the same name.
                let local_ty = self
                    .scopes
                    .iter()
                    .rev()
                    .find_map(|scope| scope.get(name).cloned());
                if let Some(callee_ty) = local_ty {
                    if matches!(callee_ty, Ty::Fn(_, _) | Ty::FnPtr(_, _)) {
                        let Some(items) = self.positional(args, span) else {
                            return IrExpr::Var("undefined".to_string());
                        };
                        let params: Vec<(String, Ty, Span)> = match &callee_ty {
                            Ty::Fn(params, _) | Ty::FnPtr(params, _) => params
                                .iter()
                                .enumerate()
                                .map(|(index, ty)| (format!("_{index}"), ty.clone(), span))
                                .collect(),
                            _ => Vec::new(),
                        };
                        let args = self.lower_args(&items, &params);
                        return IrExpr::CallValue {
                            callee: Box::new(self.expr(callee)),
                            args,
                            ty,
                        };
                    }
                    return self.unsupported(span, format!("`{name}` is not callable"));
                }

                if let Some((module, decl)) = self.fn_ref(name) {
                    let fn_name = decl.name.clone();
                    return self.positional_call(args, span, module, &fn_name, ty);
                }

                // A local or package binding of function type. The callee's own
                // span may not be in the type table, so consult the scope first.
                let callee_ty = self.ty_of(callee);
                if matches!(callee_ty, Ty::Fn(_, _) | Ty::FnPtr(_, _)) {
                    let Some(items) = self.positional(args, span) else {
                        return IrExpr::Var("undefined".to_string());
                    };
                    let params: Vec<(String, Ty, Span)> = match &callee_ty {
                        Ty::Fn(params, _) | Ty::FnPtr(params, _) => params
                            .iter()
                            .enumerate()
                            .map(|(index, ty)| (format!("_{index}"), ty.clone(), span))
                            .collect(),
                        _ => Vec::new(),
                    };
                    let args = self.lower_args(&items, &params);
                    return IrExpr::CallValue {
                        callee: Box::new(self.expr(callee)),
                        args,
                        ty,
                    };
                }

                if let Some((pkg, item)) = std_imported_item(self.program, self.module, name) {
                    if lt_hir::std_catalog::has_function(pkg, &item) {
                        return self.std_call(pkg, &item, args, span, ty);
                    }
                }
                self.unsupported(span, format!("unsupported call of `{name}`"))
            }
            ast::Expr::Field { base, name, .. } => {
                if let ast::Expr::Field {
                    base: inner,
                    name: enum_name,
                    ..
                } = base.as_ref()
                {
                    if let ast::Expr::Ident { name: owner, .. } = inner.as_ref() {
                        let is_local = self.scopes.iter().any(|scope| scope.contains_key(owner));
                        if !is_local {
                            if let Some(module) = self.package_ref(owner) {
                                if let Some((decl, type_name)) =
                                    self.qualified_enum(module, enum_name)
                                {
                                    let Some(items) = self.positional(args, span) else {
                                        return IrExpr::Var("undefined".to_string());
                                    };
                                    let payload = self.enum_payload(decl, name, &ty);
                                    let args = self.variant_args(&items, &payload);
                                    return IrExpr::NewVariant {
                                        target: VariantRef::Enum {
                                            module: type_name.module,
                                            name: decl.name.clone(),
                                        },
                                        variant: name.clone(),
                                        args,
                                        ty,
                                    };
                                }
                            }
                        }
                    }
                }
                if let ast::Expr::Ident { name: owner, .. } = base.as_ref() {
                    let is_local = self.scopes.iter().any(|scope| scope.contains_key(owner));
                    let mut std_pkg: Option<&str> = None;
                    if !is_local {
                        if let Some(module) = self.package_ref(owner) {
                            if let Some(pkg) = self.program.std_package_name(module) {
                                std_pkg = lt_hir::std_catalog::PACKAGES
                                    .iter()
                                    .find(|p| p.name == pkg)
                                    .map(|p| p.name);
                            } else {
                                return self.package_call(module, name, args, span, ty);
                            }
                        }
                    }
                    if let Some((decl, type_name)) = self.enum_ref(owner) {
                        let decl = decl.clone();
                        let Some(items) = self.positional(args, span) else {
                            return IrExpr::Var("undefined".to_string());
                        };
                        let payload = self.enum_payload(&decl, name, &ty);
                        let args = self.variant_args(&items, &payload);
                        return IrExpr::NewVariant {
                            target: VariantRef::Enum {
                                module: type_name.module,
                                name: decl.name.clone(),
                            },
                            variant: name.clone(),
                            args,
                            ty,
                        };
                    }
                    if let Some(pkg) = std_pkg {
                        if lt_hir::std_catalog::has_type(pkg, name) {
                            if let Some(prelude) = self.program.prelude() {
                                if let Some(decl) = self.program.find_struct(prelude, name).cloned()
                                {
                                    let type_name = TypeName {
                                        module: prelude,
                                        name: decl.name.clone(),
                                    };
                                    return self.struct_new(&decl, type_name, args, span, ty);
                                }
                            }
                        }
                        return self.std_call(pkg, name, args, span, ty);
                    }
                }

                let receiver_ty = self.ty_of(base);
                let receiver = self.expr(base);
                let Some(items) = self.positional(args, span) else {
                    return IrExpr::Var("undefined".to_string());
                };

                if let Some(candidates) =
                    lt_hir::std_catalog::receiver_method_packages(&receiver_ty, name)
                {
                    let imported: Vec<&'static str> = candidates
                        .iter()
                        .copied()
                        .filter(|package| self.has_std_package(package))
                        .collect();
                    match imported.as_slice() {
                        [] => {
                            let choices = candidates
                                .iter()
                                .map(|package| format!("`{package} :: use \"std\"`"))
                                .collect::<Vec<_>>()
                                .join(" or ");
                            self.diag(
                                span,
                                format!(
                                    "`{receiver_ty}` has no method `{name}` in this package; `{name}` comes from std package `{}`; add {choices} to this package",
                                    candidates.join("` or `")
                                ),
                            );
                            return IrExpr::Var("undefined".to_string());
                        }
                        [_single] => {
                            if !items.is_empty() {
                                self.diag(
                                    span,
                                    format!(
                                        "`{receiver_ty}.{name}` expects 0 argument(s), found {}",
                                        items.len()
                                    ),
                                );
                            }
                            let kind = match (name.as_str(), imported[0]) {
                                ("encode", "hex") => Builtin::HexEncode,
                                ("decode", "hex") => Builtin::HexDecode,
                                ("encode", "base64") => Builtin::Base64Encode,
                                ("decode", "base64") => Builtin::Base64Decode,
                                _ => {
                                    self.diag(span, format!("unsupported method call `{name}`"));
                                    return IrExpr::Var("undefined".to_string());
                                }
                            };
                            return IrExpr::Builtin {
                                kind,
                                receiver: Box::new(receiver),
                                recv_ty: receiver_ty,
                                args: Vec::new(),
                                ty,
                            };
                        }
                        _ => {
                            self.diag(
                                span,
                                format!(
                                    "`{receiver_ty}.{name}()` is ambiguous: both std packages `hex` and `base64` are imported; keep exactly one of them to use receiver sugar"
                                ),
                            );
                            return IrExpr::Var("undefined".to_string());
                        }
                    }
                }

                // A function-typed field is called as a value.
                let field_is_fn = match &receiver_ty {
                    Ty::Named(type_name, _) => self
                        .program
                        .struct_of(type_name)
                        .and_then(|decl| decl.fields.iter().find(|field| field.name == *name))
                        .map(|field| matches!(field.ty, Ty::Fn(_, _) | Ty::FnPtr(_, _)))
                        .unwrap_or(false),
                    _ => false,
                };
                if field_is_fn {
                    let callee_ty = self.ty_of(callee);
                    let params: Vec<(String, Ty, Span)> = match &callee_ty {
                        Ty::Fn(params, _) | Ty::FnPtr(params, _) => params
                            .iter()
                            .enumerate()
                            .map(|(index, ty)| (format!("_{index}"), ty.clone(), span))
                            .collect(),
                        _ => Vec::new(),
                    };
                    let lowered = self.lower_args(&items, &params);
                    return IrExpr::CallValue {
                        callee: Box::new(self.expr(callee)),
                        args: lowered,
                        ty,
                    };
                }

                if let Ty::Named(type_name, _) = &receiver_ty {
                    let program = self.program;
                    if let Some(decl) = program.find_fn(type_name.module, name) {
                        let is_receiver = lt_hir::visible_to(
                            program,
                            type_name.module,
                            &decl.name,
                            self.module,
                        ) && decl.params.first().is_some_and(|(_, ty, _)| {
                                matches!(ty, Ty::Named(first, _) if first.module == type_name.module && first.name == type_name.name)
                            });
                        if is_receiver {
                            let module = type_name.module;
                            let fn_name = decl.name.clone();
                            let params = decl.params.clone();
                            let generics = decl.generics.clone();
                            let receiver = self.coerce(receiver, &receiver_ty, &params[0].1);
                            let mut lowered = vec![receiver];
                            lowered.extend(self.lower_args(&items, &params[1..]));
                            let mut actual = vec![receiver_ty.clone()];
                            actual.extend(items.iter().map(|item| self.ty_of(item)));
                            let type_args = self.fn_type_args(&params, &generics, &actual);
                            return IrExpr::FnCall {
                                module,
                                name: fn_name,
                                args: lowered,
                                type_args,
                                ty,
                                impl_name: None,
                            };
                        }
                    }
                }

                if matches!(receiver_ty, Ty::JsonNumber)
                    && matches!(name.as_str(), "to_decimal" | "parse_decimal")
                {
                    if let Some((scale, width)) = option_decimal_fixed_info(&ty) {
                        return IrExpr::Builtin {
                            kind: Builtin::DecimalFixedFromJsonNumber { scale, width },
                            receiver: Box::new(receiver),
                            recv_ty: Ty::JsonNumber,
                            args: Vec::new(),
                            ty,
                        };
                    }
                }
                if matches!(&receiver_ty, Ty::Text(TextType::Utf8)) && name == "parse" {
                    if let Ty::Option(inner) = &ty {
                        if let Ty::Fixed(kind) = inner.as_ref() {
                            return IrExpr::Builtin {
                                kind: Builtin::StrParseFixed(*kind),
                                receiver: Box::new(receiver),
                                recv_ty: receiver_ty,
                                args: Vec::new(),
                                ty,
                            };
                        }
                    }
                }
                if let Some(kind) = Builtin::from_method(&receiver_ty, name) {
                    let first_ty = items.first().map(|item| self.ty_of(item));
                    let lambda_params = kind.lambda_params(&receiver_ty, first_ty.as_ref());
                    let expected = self.builtin_arg_types(kind, &receiver_ty, &ty);
                    let lowered: Vec<IrExpr> = items
                        .iter()
                        .enumerate()
                        .map(|(index, item)| {
                            let value = match (&lambda_params, &item) {
                                (Some(params), ast::Expr::Lambda { .. }) => {
                                    self.lambda(item, params.clone())
                                }
                                _ => self.expr(item),
                            };
                            let actual = self.ty_of(item);
                            match expected.get(index).and_then(|expected| expected.as_ref()) {
                                Some(expected) => self.coerce(value, &actual, expected),
                                None => value,
                            }
                        })
                        .collect();
                    return IrExpr::Builtin {
                        kind,
                        receiver: Box::new(receiver),
                        recv_ty: receiver_ty,
                        args: lowered,
                        ty,
                    };
                }

                if name == "to_string" && items.is_empty() {
                    return IrExpr::ToStr {
                        value: Box::new(receiver),
                        ty: receiver_ty,
                        out: self.ty_of(whole),
                    };
                }

                self.unsupported(span, format!("unsupported method call `{name}`"))
            }
            _ => {
                let Some(items) = self.positional(args, span) else {
                    return IrExpr::Var("undefined".to_string());
                };
                let params: Vec<(String, Ty, Span)> = match self.ty_of(callee) {
                    Ty::Fn(params, _) | Ty::FnPtr(params, _) => params
                        .iter()
                        .enumerate()
                        .map(|(index, ty)| (format!("_{index}"), ty.clone(), span))
                        .collect(),
                    _ => Vec::new(),
                };
                let args = self.lower_args(&items, &params);
                IrExpr::CallValue {
                    callee: Box::new(self.expr(callee)),
                    args,
                    ty,
                }
            }
        }
    }

    /// Lower a canonical `namespace.fn(receiver, args…)` call to the same
    /// `Builtin` node that receiver sugar produces.
    fn std_call(&mut self, pkg: &str, name: &str, args: &ast::Args, span: Span, ty: Ty) -> IrExpr {
        if pkg == "map" && name == "from" {
            let Some(items) = self.positional(args, span) else {
                return IrExpr::Var("undefined".to_string());
            };
            let Some(prelude) = self.program.prelude() else {
                self.diag(span, "the `value` prelude is missing");
                return IrExpr::Var("undefined".to_string());
            };
            let (key_ty, value_ty) = match ty {
                Ty::Map(ref key, ref value) => ((**key).clone(), (**value).clone()),
                _ => (Ty::Error, Ty::Error),
            };
            return IrExpr::MapFrom {
                entries: Box::new(self.expr(items[0])),
                key_ty,
                value_ty,
                ty,
                prelude,
            };
        }
        if (pkg == "map" || pkg == "set" || pkg == "dict" || pkg == "bytes") && name == "empty" {
            let Some(items) = self.positional(args, span) else {
                return IrExpr::Var("undefined".to_string());
            };
            if !items.is_empty() {
                self.diag(span, format!("`{pkg}.empty` takes no arguments"));
            }
            return IrExpr::EmptyCollection { ty };
        }
        if pkg == "bytes"
            && matches!(
                name,
                "from_utf8"
                    | "from_ascii"
                    | "from_utf16_le"
                    | "from_utf16_be"
                    | "from_utf32_le"
                    | "from_utf32_be"
            )
        {
            let Some(items) = self.positional(args, span) else {
                return IrExpr::Var("undefined".to_string());
            };
            if items.len() != 1 {
                self.diag(
                    span,
                    format!("`bytes.{name}` expects 1 argument, found {}", items.len()),
                );
                return IrExpr::Var("undefined".to_string());
            }
            let (from, endian) = match name {
                "from_utf8" => (TextType::Utf8, None),
                "from_ascii" => (TextType::Ascii, None),
                "from_utf16_le" => (TextType::Utf16, Some(true)),
                "from_utf16_be" => (TextType::Utf16, Some(false)),
                "from_utf32_le" => (TextType::Utf32, Some(true)),
                _ => (TextType::Utf32, Some(false)),
            };
            let value = self.expr(items[0]);
            return IrExpr::Builtin {
                kind: Builtin::TextToBytes {
                    from,
                    endian,
                    optional: false,
                },
                receiver: Box::new(value),
                recv_ty: Ty::Text(from),
                args: Vec::new(),
                ty,
            };
        }
        if pkg == "bytes" && name == "from_str" {
            let Some(items) = self.positional(args, span) else {
                return IrExpr::Var("undefined".to_string());
            };
            if items.len() != 1 {
                self.diag(
                    span,
                    format!("`bytes.from_str` expects 1 argument, found {}", items.len()),
                );
                return IrExpr::Var("undefined".to_string());
            }
            return IrExpr::Builtin {
                kind: Builtin::BytesFromStr,
                receiver: Box::new(self.expr(items[0])),
                recv_ty: Ty::Str,
                args: Vec::new(),
                ty,
            };
        }
        if pkg == "ord" && name == "cmp" {
            let Some(items) = self.positional(args, span) else {
                return IrExpr::Var("undefined".to_string());
            };
            let Some(prelude) = self.program.prelude() else {
                self.diag(span, "the `value` prelude is missing");
                return IrExpr::Var("undefined".to_string());
            };
            let left_ty = self.ty_of(items[0]);
            let right_ty = self.ty_of(items[1]);
            let numeric_mix = matches!(
                (&left_ty, &right_ty),
                (Ty::Int, Ty::Decimal) | (Ty::Decimal, Ty::Int)
            );
            let mut left = self.expr(items[0]);
            let mut right = self.expr(items[1]);
            if numeric_mix {
                if matches!(left_ty, Ty::Int) {
                    left = self.coerce(left, &left_ty, &Ty::Decimal);
                }
                if matches!(right_ty, Ty::Int) {
                    right = self.coerce(right, &right_ty, &Ty::Decimal);
                }
            }
            return IrExpr::OrdCmp {
                left: Box::new(left),
                right: Box::new(right),
                prelude,
                ty,
            };
        }
        if pkg == "json" {
            let Some(items) = self.positional(args, span) else {
                return IrExpr::Var("undefined".to_string());
            };
            if name == "number" {
                let receiver_ty = items
                    .first()
                    .map(|item| self.ty_of(item))
                    .unwrap_or(Ty::Error);
                let receiver = items
                    .first()
                    .map(|item| self.expr(item))
                    .unwrap_or_else(|| IrExpr::Var("undefined".to_string()));
                return IrExpr::Builtin {
                    kind: Builtin::JsonNumber,
                    receiver: Box::new(receiver),
                    recv_ty: receiver_ty,
                    args: Vec::new(),
                    ty,
                };
            }
            let Some(prelude) = self.program.prelude() else {
                self.diag(span, "the `value` prelude is missing");
                return IrExpr::Var("undefined".to_string());
            };
            let mut lowered = Vec::new();
            for (index, item) in items.iter().enumerate() {
                let actual = self.ty_of(item);
                let value = self.expr(item);
                let expected = match (name, index) {
                    ("parse", 0) => Some(Ty::Text(TextType::Utf8)),
                    ("pretty", 1) => Some(Ty::Fixed(FixedInt::U64)),
                    _ => None,
                };
                let value = match expected {
                    Some(expected) => self.coerce(value, &actual, &expected),
                    None => value,
                };
                lowered.push(value);
            }
            return IrExpr::Json {
                parse: name == "parse",
                pretty: name == "pretty",
                args: lowered,
                prelude,
                ty,
            };
        }
        if pkg == "expect" {
            let Some(items) = self.positional(args, span) else {
                return IrExpr::Var("undefined".to_string());
            };
            let lowered: Vec<IrExpr> = items.iter().map(|item| self.expr(item)).collect();
            let tys: Vec<Ty> = items.iter().map(|item| self.ty_of(item)).collect();
            if matches!(name, "eq" | "not_equal") && items.len() == 2 {
                return self.expect_with_results(name, lowered, tys);
            }
            return IrExpr::Expect {
                name: name.to_string(),
                args: lowered,
                tys,
            };
        }
        if pkg == "display" && name == "to_string" {
            let Some(items) = self.positional(args, span) else {
                return IrExpr::Var("undefined".to_string());
            };
            if let Some(first) = items.first() {
                let value_ty = self.ty_of(first);
                let value = self.expr(first);
                return IrExpr::ToStr {
                    value: Box::new(value),
                    ty: value_ty,
                    out: ty,
                };
            }
            return IrExpr::Var("undefined".to_string());
        }
        if pkg == "decimal" {
            return self.decimal_namespace_call(name, args, span, ty);
        }
        if pkg == "int" {
            return self.int_namespace_call(name, args, span, ty);
        }
        if pkg == "eq" {
            let Some(items) = self.positional(args, span) else {
                return IrExpr::Var("undefined".to_string());
            };
            if items.len() == 2 {
                let op = if name == "eq" { BinOp::Eq } else { BinOp::Ne };
                return self.comparison_bin(op, items[0], items[1], ty);
            }
        }
        if pkg == "ord" && matches!(name, "lt" | "le" | "gt" | "ge") {
            let Some(items) = self.positional(args, span) else {
                return IrExpr::Var("undefined".to_string());
            };
            if items.len() == 2 {
                let op = match name {
                    "lt" => BinOp::Lt,
                    "le" => BinOp::Le,
                    "gt" => BinOp::Gt,
                    _ => BinOp::Ge,
                };
                return self.comparison_bin(op, items[0], items[1], ty);
            }
        }
        if pkg == "hex" || pkg == "base64" {
            let Some(items) = self.positional(args, span) else {
                return IrExpr::Var("undefined".to_string());
            };
            if items.len() != 1 {
                self.diag(
                    span,
                    format!("`{pkg}.{name}` expects 1 argument, found {}", items.len()),
                );
                return IrExpr::Var("undefined".to_string());
            }
            let receiver_ty = self.ty_of(items[0]);
            let receiver = self.expr(items[0]);
            let kind = match (pkg, name) {
                ("hex", "encode") => Builtin::HexEncode,
                ("hex", "decode") => Builtin::HexDecode,
                ("base64", "encode") => Builtin::Base64Encode,
                ("base64", "decode") => Builtin::Base64Decode,
                _ => {
                    self.diag(span, format!("`{pkg}` has no function `{name}`"));
                    return IrExpr::Var("undefined".to_string());
                }
            };
            return IrExpr::Builtin {
                kind,
                receiver: Box::new(receiver),
                recv_ty: receiver_ty,
                args: Vec::new(),
                ty,
            };
        }
        if matches!(
            pkg,
            "str"
                | "utf8"
                | "ascii"
                | "utf16"
                | "utf32"
                | "list"
                | "map"
                | "dict"
                | "set"
                | "array"
                | "option"
                | "result"
                | "bytes"
        ) {
            return self.builtin_namespace_call(name, args, span, ty);
        }
        self.unsupported(span, format!("unsupported std call `{pkg}.{name}`"))
    }

    fn builtin_namespace_call(
        &mut self,
        name: &str,
        args: &ast::Args,
        span: Span,
        ty: Ty,
    ) -> IrExpr {
        let Some(items) = self.positional(args, span) else {
            return IrExpr::Var("undefined".to_string());
        };
        let Some((first, rest)) = items.split_first() else {
            self.diag(
                span,
                format!("`{name}` expects a receiver as its first argument"),
            );
            return IrExpr::Var("undefined".to_string());
        };
        let recv_ty = self.ty_of(first);
        let receiver = self.expr(first);
        if matches!(&recv_ty, Ty::Text(TextType::Utf8)) && name == "parse" {
            if let Ty::Option(inner) = &ty {
                if let Ty::Fixed(kind) = inner.as_ref() {
                    return IrExpr::Builtin {
                        kind: Builtin::StrParseFixed(*kind),
                        receiver: Box::new(receiver),
                        recv_ty,
                        args: Vec::new(),
                        ty,
                    };
                }
            }
        }
        let Some(kind) = Builtin::from_method(&recv_ty, name) else {
            self.unsupported(span, format!("unsupported builtin call `{name}`"));
            return IrExpr::Var("undefined".to_string());
        };
        let first_ty = rest.first().map(|item| self.ty_of(item));
        let lambda_params = kind.lambda_params(&recv_ty, first_ty.as_ref());
        let expected = self.builtin_arg_types(kind, &recv_ty, &ty);
        let lowered: Vec<IrExpr> = rest
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let value = match (&lambda_params, &item) {
                    (Some(params), ast::Expr::Lambda { .. }) => self.lambda(item, params.clone()),
                    _ => self.expr(item),
                };
                let actual = self.ty_of(item);
                match expected.get(index).and_then(|expected| expected.as_ref()) {
                    Some(expected) => self.coerce(value, &actual, expected),
                    None => value,
                }
            })
            .collect();
        IrExpr::Builtin {
            kind,
            receiver: Box::new(receiver),
            recv_ty,
            args: lowered,
            ty,
        }
    }

    fn lambda(&mut self, expr: &ast::Expr, param_types: Vec<Ty>) -> IrExpr {
        let ast::Expr::Lambda {
            params: names,
            body,
            span,
        } = expr
        else {
            return self.unsupported(expr.span(), "expected a lambda");
        };

        if names.len() != param_types.len() {
            return self.unsupported(*span, "lambda parameter count mismatch");
        }

        self.scopes.push(HashMap::new());
        // A callback lambda is a lambda like any other: its parameters are a
        // capture floor, and names it reads from outside are snapshotted.
        self.lambda_floors.push(self.scopes.len() - 1);
        self.captures.push(HashMap::new());
        self.capture_stmts.push(Vec::new());
        let mut params = Vec::new();
        for (param, ty) in names.iter().zip(param_types) {
            self.declare(&param.name, ty.clone());
            params.push(IrParam {
                name: param.name.clone(),
                ty,
            });
        }

        let expected_ret = match self.ty_of(expr) {
            Ty::Fn(_, ret) | Ty::FnPtr(_, ret) => Some(*ret),
            Ty::Error => None,
            other => Some(other),
        };
        let previous_ret_ty = self.ret_ty.clone();
        if let Some(ret) = &expected_ret {
            self.ret_ty = ret.clone();
        }
        let body_base = self.pending.len();
        let (body, body_ty) = match body {
            LambdaBody::Expr(inner) => {
                let value = self.expr(inner);
                let actual = self.ty_of(inner);
                let value = match &expected_ret {
                    Some(expected) => self.coerce(value, &actual, expected),
                    None => value,
                };
                (IrLambdaBody::Expr(Box::new(value)), actual)
            }
            LambdaBody::Block(block) => {
                let actual = match block.stmts.last() {
                    Some(ast::Stmt::Expr(inner)) => self.ty_of(inner),
                    _ => Ty::Unit,
                };
                let lowered = self.block(block);
                let body = match &expected_ret {
                    Some(expected) => {
                        IrLambdaBody::Block(self.coerce_tail(lowered, &actual, expected))
                    }
                    None => IrLambdaBody::Block(lowered),
                };
                (body, actual)
            }
        };
        let body = match body {
            IrLambdaBody::Expr(value) => {
                let prelude = self.pending.split_off(body_base);
                if prelude.is_empty() {
                    IrLambdaBody::Expr(value)
                } else {
                    let mut stmts = prelude;
                    stmts.push(IrStmt::Expr(*value));
                    IrLambdaBody::Block(IrBlock { stmts, ty: body_ty })
                }
            }
            other => other,
        };
        self.ret_ty = previous_ret_ty;
        self.flush_captures();
        self.captures.pop();
        self.lambda_floors.pop();
        self.scopes.pop();
        let ret = self.ty_of(expr);
        IrExpr::Lambda { params, ret, body }
    }

    fn match_expr(
        &mut self,
        scrutinee: &ast::Expr,
        arms: &[ast::MatchArm],
        whole: &ast::Expr,
    ) -> IrExpr {
        let scrutinee_ty = self.ty_of(scrutinee);
        let variants = self.variants_of(&scrutinee_ty).unwrap_or_default();
        let scrutinee_ir = self.expr(scrutinee);
        // Statements from the scrutinee run before the match, not inside the
        // first arm body.
        let scrutinee_prelude = self.take_prelude();
        let result_ty = self.ty_of(whole);

        let mut lowered = Vec::new();
        for arm in arms {
            // An or-pattern is expanded into one arm per alternative, sharing the
            // body: the checker already proved every alternative binds the same
            // names with the same types.
            let alternatives: Vec<&ast::Pattern> = match &arm.pattern {
                ast::Pattern::Or { patterns, .. } => patterns.iter().collect(),
                other => vec![other],
            };
            let patterns: Vec<IrPattern> = alternatives
                .iter()
                .map(|alternative| self.pattern(alternative, &scrutinee_ty, &variants))
                .collect();
            let bindings = patterns
                .first()
                .map(Self::ir_pattern_bindings)
                .unwrap_or_default();
            self.scopes.push(HashMap::new());
            for (name, ty) in bindings {
                self.declare(&name, ty);
            }
            // Lower the guard before the body. A lambda in the guard snapshots
            // its captures through `pending`; those statements must run before
            // the guard, not inside whichever arm is lowered next. They are
            // hoisted ahead of the whole match, which is valid because every
            // binding they read is immutable and only pattern bindings are
            // created inside an arm.
            let base = self.pending.len();
            let guard = arm.guard.as_ref().map(|guard| self.expr(guard));
            let guard_prelude: Vec<IrStmt> = self.pending.drain(base..).collect();
            let guard = match (guard, guard_prelude.is_empty()) {
                (Some(guard), false) => {
                    let mut stmts = guard_prelude;
                    stmts.push(IrStmt::Return(Some(guard)));
                    Some(IrExpr::CallValue {
                        callee: Box::new(IrExpr::Lambda {
                            params: Vec::new(),
                            ret: Ty::Bool,
                            body: IrLambdaBody::Block(IrBlock {
                                stmts,
                                ty: Ty::Unit,
                            }),
                        }),
                        args: Vec::new(),
                        ty: Ty::Bool,
                    })
                }
                (guard, _) => guard,
            };
            let body = match &arm.body {
                MatchBody::Expr(expr) => {
                    let base = self.pending.len();
                    let value = self.expr(expr);
                    let ty = self.ty_of(expr);
                    let mut stmts: Vec<IrStmt> = self.pending.drain(base..).collect();
                    stmts.push(IrStmt::Expr(value));
                    IrBlock { stmts, ty }
                }
                MatchBody::Block(block) => self.block(block),
            };
            let body_actual = body.ty.clone();
            let body = self.coerce_tail(body, &body_actual, &result_ty);
            self.scopes.pop();
            for pattern in patterns {
                lowered.push(IrArm {
                    pattern,
                    guard: guard.clone(),
                    body: body.clone(),
                });
            }
        }
        self.pending.extend(scrutinee_prelude);

        IrExpr::Match {
            scrutinee: Box::new(scrutinee_ir),
            arms: lowered,
            ty: self.ty_of(whole),
        }
    }

    fn ir_pattern_bindings(pattern: &IrPattern) -> Vec<(String, Ty)> {
        let mut out = Vec::new();
        fn collect(pattern: &IrPattern, out: &mut Vec<(String, Ty)>) {
            match pattern {
                IrPattern::Binding { name, ty } => out.push((name.clone(), ty.clone())),
                IrPattern::Struct { fields, .. } => {
                    for (_, _, field) in fields {
                        collect(field, out);
                    }
                }
                IrPattern::Variant { args, .. } => {
                    for arg in args {
                        collect(arg, out);
                    }
                }
                IrPattern::Literal { .. } | IrPattern::Wildcard => {}
            }
        }
        collect(pattern, &mut out);
        out
    }

    fn pattern_literal_expr(&mut self, expr: &ast::Expr, ty: &Ty, span: Span) -> IrExpr {
        match expr {
            ast::Expr::Bool { value, .. } => IrExpr::Bool(*value),
            ast::Expr::Str { value, .. } => IrExpr::Str {
                value: value.clone(),
                ty: ty.clone(),
            },
            ast::Expr::Bytes { value, .. } => IrExpr::Bytes {
                value: value.clone(),
                ty: ty.clone(),
            },
            ast::Expr::Int { raw, span } => {
                if let Ty::Fixed(kind) = ty {
                    match kind.parse_literal(raw, false) {
                        Ok(bits) => IrExpr::FixedInt { ty: *kind, bits },
                        Err(message) => {
                            self.diag(*span, message);
                            IrExpr::FixedInt { ty: *kind, bits: 0 }
                        }
                    }
                } else {
                    let value = parse_integer_magnitude(raw)
                        .ok()
                        .and_then(|magnitude| i64::try_from(magnitude).ok())
                        .unwrap_or(0);
                    IrExpr::Int(value)
                }
            }
            ast::Expr::Decimal { raw, span } => {
                let literal = match ty {
                    Ty::DecimalFixed { scale, width } => {
                        parse_decimal_literal_for(raw, false, *scale, *width)
                    }
                    _ => parse_decimal_literal(raw),
                };
                let fixed = matches!(ty, Ty::DecimalFixed { .. });
                match literal {
                    Ok(value) if fixed => IrExpr::DecimalFixed {
                        value,
                        ty: ty.clone(),
                    },
                    Ok(value) => IrExpr::Decimal(value),
                    Err(message) => {
                        self.diag(*span, message);
                        let scale = decimal_fixed_info(ty).map(|(scale, _)| scale).unwrap_or(0);
                        let value = lt_hir::DecimalLit { coef: 0, scale };
                        if fixed {
                            IrExpr::DecimalFixed {
                                value,
                                ty: ty.clone(),
                            }
                        } else {
                            IrExpr::Decimal(value)
                        }
                    }
                }
            }
            ast::Expr::Unary {
                op: AstUnOp::Neg,
                value,
                ..
            } => match value.as_ref() {
                ast::Expr::Int { raw, span } => {
                    if let Ty::Fixed(kind) = ty {
                        match kind.parse_literal(raw, true) {
                            Ok(bits) => IrExpr::FixedInt { ty: *kind, bits },
                            Err(message) => {
                                self.diag(*span, message);
                                IrExpr::FixedInt { ty: *kind, bits: 0 }
                            }
                        }
                    } else {
                        let magnitude = parse_integer_magnitude(raw).ok().unwrap_or(0);
                        let value = if magnitude == (i64::MAX as u128) + 1 {
                            i64::MIN
                        } else {
                            -(magnitude as i64)
                        };
                        IrExpr::Int(value)
                    }
                }
                ast::Expr::Decimal { raw, span } => {
                    let literal = match ty {
                        Ty::DecimalFixed { scale, width } => {
                            parse_decimal_literal_for(raw, true, *scale, *width)
                        }
                        _ => parse_signed_decimal_literal(raw, true),
                    };
                    let fixed = matches!(ty, Ty::DecimalFixed { .. });
                    match literal {
                        Ok(value) if fixed => IrExpr::DecimalFixed {
                            value,
                            ty: ty.clone(),
                        },
                        Ok(value) => IrExpr::Decimal(value),
                        Err(message) => {
                            self.diag(*span, message);
                            let scale = decimal_fixed_info(ty).map(|(scale, _)| scale).unwrap_or(0);
                            let value = lt_hir::DecimalLit { coef: 0, scale };
                            if fixed {
                                IrExpr::DecimalFixed {
                                    value,
                                    ty: ty.clone(),
                                }
                            } else {
                                IrExpr::Decimal(value)
                            }
                        }
                    }
                }
                _ => {
                    self.diag(span, "expected a literal pattern".to_string());
                    IrExpr::Bool(false)
                }
            },
            _ => {
                self.diag(span, "expected a literal pattern".to_string());
                IrExpr::Bool(false)
            }
        }
    }

    fn pattern(
        &mut self,
        pattern: &Pattern,
        scrutinee_ty: &Ty,
        variants: &[(String, Vec<Ty>)],
    ) -> IrPattern {
        match pattern {
            Pattern::Wildcard { .. } => IrPattern::Wildcard,
            Pattern::Struct { fields, .. } => {
                let Ty::Named(type_name, args) = scrutinee_ty else {
                    return IrPattern::Wildcard;
                };
                let Some(decl) = self.program.struct_of(type_name) else {
                    return IrPattern::Wildcard;
                };
                let decl = decl.clone();
                let subst: HashMap<String, Ty> = decl
                    .generics
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect();
                let lowered: Vec<(String, Ty, IrPattern)> = fields
                    .iter()
                    .filter_map(|(field, field_pattern)| {
                        let declared = decl.fields.iter().find(|f| f.name == *field)?;
                        let field_ty = substitute(&declared.ty, &subst);
                        let variants = self.variants_of(&field_ty).unwrap_or_default();
                        Some((
                            field.clone(),
                            field_ty.clone(),
                            self.pattern(field_pattern, &field_ty, &variants),
                        ))
                    })
                    .collect();
                IrPattern::Struct {
                    ty: scrutinee_ty.clone(),
                    fields: lowered,
                }
            }
            // Or-patterns are expanded a level up, so seeing one here means a
            // nested alternative; treat it as the first option (the checker
            // already required identical bindings).
            Pattern::Or { patterns, span } => match patterns.as_slice() {
                [first, ..] => self.pattern(first, scrutinee_ty, variants),
                [] => {
                    self.diag(*span, "empty or-pattern".to_string());
                    IrPattern::Wildcard
                }
            },
            Pattern::NoneLit { .. } => IrPattern::Variant {
                variant: match scrutinee_ty {
                    Ty::Option(_) => "none".to_string(),
                    _ => "None".to_string(),
                },
                enum_ty: None,
                args: Vec::new(),
            },
            Pattern::Literal { value, span } => IrPattern::Literal {
                value: self.pattern_literal_expr(value, scrutinee_ty, *span),
                ty: scrutinee_ty.clone(),
            },
            Pattern::Variant { path, args, span } => {
                let name = path.last().cloned().unwrap_or_default();
                if let Some((_, payload)) = variants.iter().find(|(variant, _)| *variant == name) {
                    let args: Vec<IrPattern> = args
                        .iter()
                        .zip(payload.iter())
                        .map(|(arg, payload_ty)| match arg {
                            Pattern::Wildcard { .. } => IrPattern::Wildcard,
                            Pattern::Struct { .. } => {
                                let variants = self.variants_of(payload_ty).unwrap_or_default();
                                self.pattern(arg, payload_ty, &variants)
                            }
                            Pattern::Or { patterns, .. } => match patterns.as_slice() {
                                [first, ..] => self.pattern(
                                    first,
                                    payload_ty,
                                    &self.variants_of(payload_ty).unwrap_or_default(),
                                ),
                                [] => IrPattern::Wildcard,
                            },
                            Pattern::Literal { value, span } => IrPattern::Literal {
                                value: self.pattern_literal_expr(value, payload_ty, *span),
                                ty: payload_ty.clone(),
                            },
                            Pattern::NoneLit { .. } => IrPattern::Variant {
                                variant: match payload_ty {
                                    Ty::Option(_) => "none".to_string(),
                                    _ => "None".to_string(),
                                },
                                enum_ty: None,
                                args: Vec::new(),
                            },
                            Pattern::Variant {
                                path: inner,
                                args: inner_args,
                                span: inner_span,
                            } => {
                                let inner_name = inner.last().cloned().unwrap_or_default();
                                let inner_variants =
                                    self.variants_of(payload_ty).unwrap_or_default();
                                // A bare name is a variant when the payload type
                                // declares it; only then is it a binding. The
                                // checker resolved it the same way, so a nullary
                                // variant such as `One(Red)` must not match every
                                // payload.
                                let known = inner_variants
                                    .iter()
                                    .any(|(variant, _)| *variant == inner_name);
                                if inner.len() == 1 && inner_args.is_empty() && !known {
                                    IrPattern::Binding {
                                        name: inner_name,
                                        ty: payload_ty.clone(),
                                    }
                                } else {
                                    let lowered = self.pattern(arg, payload_ty, &inner_variants);
                                    if matches!(lowered, IrPattern::Wildcard)
                                        && inner_variants.is_empty()
                                    {
                                        self.diag(
                                            *inner_span,
                                            format!(
                                                "`{inner_name}` is not a variant of this value"
                                            ),
                                        );
                                    }
                                    lowered
                                }
                            }
                        })
                        .collect();
                    IrPattern::Variant {
                        variant: runtime_tag(scrutinee_ty, &name),
                        enum_ty: match scrutinee_ty {
                            Ty::Named(enum_name, _) => Some(enum_name.clone()),
                            _ => None,
                        },
                        args,
                    }
                } else if path.len() == 1 && args.is_empty() {
                    IrPattern::Binding {
                        name,
                        ty: scrutinee_ty.clone(),
                    }
                } else {
                    self.diag(*span, format!("unknown variant `{name}` in pattern"));
                    IrPattern::Wildcard
                }
            }
        }
    }

    fn tagged(
        &mut self,
        tag: &ast::Expr,
        parts: &[String],
        exprs: &[ast::Expr],
        whole: &ast::Expr,
    ) -> IrExpr {
        let ty = self.ty_of(whole);

        let (module, decl) = match tag {
            ast::Expr::Ident { name, .. } => match self.fn_ref(name) {
                Some((module, decl)) => (module, decl.clone()),
                None => return self.unsupported(tag.span(), format!("unknown tag `{name}`")),
            },
            ast::Expr::Field { base, name, .. } => {
                let ast::Expr::Ident { name: owner, .. } = base.as_ref() else {
                    return self.unsupported(tag.span(), "unsupported tagged template");
                };
                let Some(module) = self.package_ref(owner) else {
                    return self.unsupported(tag.span(), format!("unknown package `{owner}`"));
                };
                match find_public_fn(self.program, module, name) {
                    Some((owner, decl)) => (owner, decl.clone()),
                    None => {
                        return self
                            .unsupported(tag.span(), format!("`{owner}.{name}` is not a function"))
                    }
                }
            }
            _ => return self.unsupported(tag.span(), "unsupported tagged template"),
        };

        let value_ty = decl
            .params
            .get(1)
            .map(|(_, ty, _)| ty.clone())
            .unwrap_or_else(|| Ty::list(Ty::Text(TextType::Utf8)));

        let type_args = self.fn_type_args(
            &decl.params,
            &decl.generics,
            &[
                Ty::list(Ty::Text(TextType::Utf8)),
                Ty::list(Ty::Text(TextType::Utf8)),
            ],
        );
        IrExpr::FnCall {
            module,
            name: decl.name.clone(),
            type_args,
            args: vec![
                IrExpr::List {
                    items: parts
                        .iter()
                        .map(|part| IrExpr::Str {
                            value: part.clone(),
                            ty: Ty::Text(TextType::Utf8),
                        })
                        .collect(),
                    ty: Ty::list(Ty::Text(TextType::Utf8)),
                },
                IrExpr::List {
                    items: exprs.iter().map(|inner| self.expr(inner)).collect(),
                    ty: value_ty,
                },
            ],
            ty,
            impl_name: None,
        }
    }

    fn jsx_struct(&self, path: &[String]) -> Option<(StructInfo, TypeName)> {
        match path {
            [name] => self
                .struct_ref(name)
                .map(|(decl, type_name)| (decl.clone(), type_name)),
            [package, name] => {
                let module = self.package_ref(package)?;
                let (owner, decl) = find_public_struct(self.program, module, name)?;
                Some((
                    decl.clone(),
                    TypeName {
                        module: owner,
                        name: decl.name.clone(),
                    },
                ))
            }
            _ => None,
        }
    }

    fn jsx(&mut self, element: &ast::JsxElement, ty: Ty) -> IrExpr {
        let Some((class, type_name)) = self.jsx_struct(&element.path) else {
            return self.unsupported(
                element.span,
                format!("unknown struct `{}`", element.path.join(".")),
            );
        };
        let class = class.clone();
        let subst: HashMap<String, Ty> = match &ty {
            Ty::Named(_, type_args) if type_args.len() == class.generics.len() => class
                .generics
                .iter()
                .cloned()
                .zip(type_args.iter().cloned())
                .collect(),
            _ => HashMap::new(),
        };

        let mut provided: HashMap<String, IrExpr> = HashMap::new();
        for attr in &element.attrs {
            let value = match &attr.value {
                ast::JsxAttrValue::Str(value) => IrExpr::Str {
                    value: value.clone(),
                    ty: Ty::Text(TextType::Utf8),
                },
                ast::JsxAttrValue::Expr(expr) => self.expr(expr),
            };
            provided.insert(attr.name.clone(), value);
        }

        if let Some(children_field) = class.fields.iter().find(|field| field.name == "children") {
            let children_ty = substitute(&children_field.ty, &subst);
            let element_ty = match &children_ty {
                Ty::List(inner) => (**inner).clone(),
                _ => Ty::Error,
            };
            let items: Vec<IrExpr> = element
                .children
                .iter()
                .map(|child| {
                    let (value, actual) = match child {
                        ast::JsxChild::Element(nested) => {
                            let own = self
                                .types
                                .get(self.module, (nested.span.start, nested.span.end))
                                .cloned()
                                .unwrap_or_else(|| match self.jsx_struct(&nested.path) {
                                    Some((_, type_name)) => Ty::Named(type_name, Vec::new()),
                                    None => element_ty.clone(),
                                });
                            (self.jsx(nested, own.clone()), own)
                        }
                        ast::JsxChild::Text(text) => (
                            IrExpr::Str {
                                value: text.clone(),
                                ty: Ty::Text(TextType::Utf8),
                            },
                            Ty::Text(TextType::Utf8),
                        ),
                        ast::JsxChild::Expr(expr) => (self.expr(expr), self.ty_of(expr)),
                    };
                    self.coerce(value, &actual, &element_ty)
                })
                .collect();
            provided.insert(
                "children".to_string(),
                IrExpr::List {
                    items,
                    ty: Ty::list(element_ty),
                },
            );
        }

        let args = class
            .fields
            .iter()
            .map(|field| {
                let expected = substitute(&field.ty, &subst);
                let value = provided
                    .remove(&field.name)
                    .unwrap_or_else(|| IrExpr::Var("undefined".to_string()));
                let actual = match element.attrs.iter().find(|attr| attr.name == field.name) {
                    Some(attr) => match &attr.value {
                        ast::JsxAttrValue::Expr(expr) => self.ty_of(expr),
                        ast::JsxAttrValue::Str(_) => Ty::Text(TextType::Utf8),
                    },
                    None => expected.clone(),
                };
                (field.name.clone(), self.coerce(value, &actual, &expected))
            })
            .collect();

        IrExpr::StructNew {
            module: type_name.module,
            strukt: class.name.clone(),
            args,
            ty,
        }
    }
}
