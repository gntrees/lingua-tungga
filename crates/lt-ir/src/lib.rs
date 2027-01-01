//! Target-neutral typed IR for Lingua Tungga.
//!
//! `lower` consumes a type-checked program and produces a tree in which every
//! semantic question (which class, which variant, which builtin) is already
//! answered. Emitters render that tree; they never re-analyse the source.

pub mod domains;
pub mod ir;
pub mod lower;
pub mod ownership;

pub use domains::{used_domains, Domains};
pub use ir::*;
pub use lower::{lower, LowerOutput};
pub use ownership::apply_ownership;

use lt_hir::{ModuleId, Program, Ty, TypeTable};
use lt_syntax::Diagnostic;

/// Convenience wrapper: lower a checked program (ownership pass on).
pub fn lower_program(
    program: &Program,
    types: &TypeTable,
    names: Vec<String>,
) -> (IrProgram, Vec<(ModuleId, Diagnostic)>) {
    lower_program_with_boundary(program, types, names, lt_hir::BoundaryMode::Convert)
}

/// Lower with the project's default `api` boundary mode from `lt.toml`.
pub fn lower_program_with_boundary(
    program: &Program,
    types: &TypeTable,
    names: Vec<String>,
    default_boundary: lt_hir::BoundaryMode,
) -> (IrProgram, Vec<(ModuleId, Diagnostic)>) {
    lower_program_with_ownership(program, types, names, default_boundary, true)
}

/// Lower with the project's default boundary mode and an explicit switch for
/// the ownership pass (`x = x.push(v)` rewritten to an in-place builtin).
/// `false` is a verification/diagnostic mode: emitted code then always copies.
pub fn lower_program_with_ownership(
    program: &Program,
    types: &TypeTable,
    names: Vec<String>,
    default_boundary: lt_hir::BoundaryMode,
    ownership: bool,
) -> (IrProgram, Vec<(ModuleId, Diagnostic)>) {
    let output = lower::lower_with_boundary(program, types, names, default_boundary);
    let mut ir = output.program;
    if ownership {
        apply_ownership(&mut ir);
    }
    (ir, output.diagnostics)
}

/// Synthesize the body of a "call this from the host language" program.
///
/// Every `test` declaration is replayed, but `expect.*` is replaced by printing
/// its first argument. The result is a runnable program that shows the real
/// argument values and the real results, derived from the same IR the tests use
/// so it can never drift from the library API.
pub fn usage_block(module: &IrModule) -> Option<IrBlock> {
    let mut stmts = Vec::new();
    for test in &module.tests {
        for stmt in &test.body.stmts {
            let mut stmt = stmt.clone();
            rewrite_expect(&mut stmt);
            stmts.push(stmt);
        }
    }
    if stmts.is_empty() {
        return None;
    }
    Some(IrBlock {
        stmts,
        ty: lt_hir::Ty::Unit,
    })
}

/// Replace every `expect.*` with a print of its first argument, including
/// expectations nested in matches, loops, and lambdas. A top-level rewrite is
/// not enough: an expectation in a match arm would abort the example.
fn rewrite_expect(stmt: &mut IrStmt) {
    match stmt {
        IrStmt::Let { value, .. } | IrStmt::Assign { value, .. } => rewrite_expr(value),
        IrStmt::Return(Some(value)) | IrStmt::Expr(value) => rewrite_expr(value),
        IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => {}
        IrStmt::For { iter, body, .. } => {
            rewrite_expr(iter);
            rewrite_block(body);
        }
        IrStmt::While { cond, body } => {
            rewrite_expr(cond);
            rewrite_block(body);
        }
    }
}

fn rewrite_block(block: &mut IrBlock) {
    for stmt in &mut block.stmts {
        rewrite_expect(stmt);
    }
}

fn rewrite_expr(expr: &mut IrExpr) {
    if let IrExpr::Expect { args, .. } = expr {
        if let Some(first) = args.first().cloned() {
            let mut value = first;
            rewrite_expr(&mut value);
            *expr = IrExpr::Print {
                value: Box::new(value),
            };
        }
        return;
    }
    match expr {
        IrExpr::Int(_)
        | IrExpr::FixedInt { .. }
        | IrExpr::Decimal(_)
        | IrExpr::DecimalFixed { .. }
        | IrExpr::Str { .. }
        | IrExpr::Bytes { .. }
        | IrExpr::Bool(_) => {}
        IrExpr::List { items, .. } => {
            for item in items {
                rewrite_expr(item);
            }
        }
        IrExpr::DictLit { entries, .. } => {
            for (key, value) in entries {
                rewrite_expr(key);
                rewrite_expr(value);
            }
        }
        IrExpr::OrdCmp { left, right, .. } => {
            rewrite_expr(left);
            rewrite_expr(right);
        }
        IrExpr::CallValue { callee, args, .. } => {
            rewrite_expr(callee);
            for arg in args {
                rewrite_expr(arg);
            }
        }
        IrExpr::MapFrom { entries, .. } => rewrite_expr(entries),
        IrExpr::Json { args, .. } => {
            for arg in args {
                rewrite_expr(arg);
            }
        }
        IrExpr::EmptyCollection { .. } | IrExpr::Var(_) | IrExpr::BindingRef { .. } => {}
        IrExpr::Field { base, .. } => rewrite_expr(base),
        IrExpr::Upcast { value, .. } | IrExpr::WrapFnPtr { value, .. } => rewrite_expr(value),
        IrExpr::StructNew { args, .. } => {
            for (_, arg) in args {
                rewrite_expr(arg);
            }
        }
        IrExpr::NewVariant { args, .. } => {
            for arg in args {
                rewrite_expr(arg);
            }
        }
        IrExpr::FnCall { args, .. } => {
            for arg in args {
                rewrite_expr(arg);
            }
        }
        IrExpr::FnRef { .. } => {}
        IrExpr::Builtin { receiver, args, .. } => {
            rewrite_expr(receiver);
            for arg in args {
                rewrite_expr(arg);
            }
        }
        IrExpr::Expect { args, .. } => {
            for arg in args {
                rewrite_expr(arg);
            }
        }
        IrExpr::Print { value } | IrExpr::ToStr { value, .. } | IrExpr::Try { value, .. } => {
            rewrite_expr(value)
        }
        IrExpr::Template { exprs, .. } => {
            for expr in exprs {
                rewrite_expr(expr);
            }
        }
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            rewrite_expr(cond);
            rewrite_block(then_block);
            match else_branch {
                Some(IrElse::Block(block)) => rewrite_block(block),
                Some(IrElse::If(expr)) => rewrite_expr(expr),
                None => {}
            }
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            rewrite_expr(scrutinee);
            for arm in arms {
                if let Some(guard) = &mut arm.guard {
                    rewrite_expr(guard);
                }
                rewrite_block(&mut arm.body);
            }
        }
        IrExpr::Bin { lhs, rhs, .. } => {
            rewrite_expr(lhs);
            rewrite_expr(rhs);
        }
        IrExpr::Un { value, .. } => rewrite_expr(value),
        IrExpr::Lambda { body, .. } => match body {
            IrLambdaBody::Expr(expr) => rewrite_expr(expr),
            IrLambdaBody::Block(block) => rewrite_block(block),
        },
    }
}

/// Does any module (other than the prelude itself) mention the prelude?
///
/// The `value` package is only emitted when something actually refers to
/// `Value`/`Entry`, so builds that never touch `json` or `map.from` keep their
/// output unchanged.
pub fn prelude_is_referenced(program: &IrProgram) -> bool {
    let Some(prelude) = program
        .modules
        .iter()
        .find(|module| module.is_prelude)
        .map(|module| module.id)
    else {
        return false;
    };
    program.modules.iter().any(|module| {
        !module.is_stdlib
            && module.id != prelude
            && (module.structs.iter().any(|decl| {
                decl.fields
                    .iter()
                    .any(|field| type_mentions(&field.ty, prelude))
            }) || module.enums.iter().any(|decl| {
                decl.variants
                    .iter()
                    .any(|variant| variant.payload.iter().any(|ty| type_mentions(ty, prelude)))
            }) || module.functions.iter().any(|func| {
                func.params
                    .iter()
                    .any(|param| type_mentions(&param.ty, prelude))
                    || type_mentions(&func.ret, prelude)
                    || block_mentions(&func.body, prelude)
            }) || module.bindings.iter().any(|binding| {
                type_mentions(&binding.ty, prelude) || expr_mentions(&binding.value, prelude)
            }) || module
                .tests
                .iter()
                .any(|test| block_mentions(&test.body, prelude)))
    })
}

fn type_mentions(ty: &Ty, module: ModuleId) -> bool {
    match ty {
        Ty::Named(name, args) => {
            name.module == module || args.iter().any(|arg| type_mentions(arg, module))
        }
        Ty::Handle(name) => name.module == module,
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            type_mentions(inner, module)
        }
        Ty::Array(inner, _) => type_mentions(inner, module),
        Ty::Map(key, value) | Ty::Result(key, value) => {
            type_mentions(key, module) || type_mentions(value, module)
        }
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
            params.iter().any(|param| type_mentions(param, module)) || type_mentions(ret, module)
        }
        _ => false,
    }
}

fn block_mentions(block: &IrBlock, module: ModuleId) -> bool {
    block.stmts.iter().any(|stmt| match stmt {
        IrStmt::Let { ty, value, .. } => type_mentions(ty, module) || expr_mentions(value, module),
        IrStmt::Assign { value, .. } => expr_mentions(value, module),
        IrStmt::Return(value) => value
            .as_ref()
            .is_some_and(|value| expr_mentions(value, module)),
        IrStmt::Break | IrStmt::Continue => false,
        IrStmt::For { ty, iter, body, .. } => {
            type_mentions(ty, module) || expr_mentions(iter, module) || block_mentions(body, module)
        }
        IrStmt::While { cond, body } => expr_mentions(cond, module) || block_mentions(body, module),
        IrStmt::Expr(expr) => expr_mentions(expr, module),
    })
}

fn expr_mentions(expr: &IrExpr, module: ModuleId) -> bool {
    match expr {
        IrExpr::List { items, ty } => {
            type_mentions(ty, module) || items.iter().any(|item| expr_mentions(item, module))
        }
        IrExpr::DictLit { entries, ty } => {
            type_mentions(ty, module)
                || entries
                    .iter()
                    .any(|(key, value)| expr_mentions(key, module) || expr_mentions(value, module))
        }
        IrExpr::MapFrom {
            entries,
            key_ty,
            value_ty,
            ty,
            prelude,
        } => {
            *prelude == module
                || type_mentions(key_ty, module)
                || type_mentions(value_ty, module)
                || type_mentions(ty, module)
                || expr_mentions(entries, module)
        }
        IrExpr::Json { args, prelude, .. } => {
            *prelude == module || args.iter().any(|arg| expr_mentions(arg, module))
        }
        IrExpr::OrdCmp {
            left,
            right,
            prelude,
            ..
        } => *prelude == module || expr_mentions(left, module) || expr_mentions(right, module),
        IrExpr::CallValue { callee, args, .. } => {
            expr_mentions(callee, module) || args.iter().any(|arg| expr_mentions(arg, module))
        }
        IrExpr::WrapFnPtr { value, .. } => expr_mentions(value, module),
        IrExpr::BindingRef { module: target, .. } => *target == module,
        IrExpr::StructNew {
            module: target,
            args,
            ..
        } => *target == module || args.iter().any(|(_, value)| expr_mentions(value, module)),
        IrExpr::NewVariant { target, args, .. } => {
            matches!(target, VariantRef::Enum { module: target, .. } if *target == module)
                || args.iter().any(|arg| expr_mentions(arg, module))
        }
        IrExpr::FnCall {
            module: target,
            args,
            ..
        } => *target == module || args.iter().any(|arg| expr_mentions(arg, module)),
        IrExpr::Builtin {
            receiver,
            args,
            recv_ty,
            ty,
            ..
        } => {
            expr_mentions(receiver, module)
                || args.iter().any(|arg| expr_mentions(arg, module))
                || type_mentions(recv_ty, module)
                || type_mentions(ty, module)
        }
        IrExpr::Expect { args, .. } => args.iter().any(|arg| expr_mentions(arg, module)),
        IrExpr::Print { value } | IrExpr::ToStr { value, .. } | IrExpr::Try { value, .. } => {
            expr_mentions(value, module)
        }
        IrExpr::Template { exprs, .. } => exprs.iter().any(|inner| expr_mentions(inner, module)),
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            expr_mentions(cond, module)
                || block_mentions(then_block, module)
                || else_branch.as_ref().is_some_and(|branch| match branch {
                    IrElse::Block(block) => block_mentions(block, module),
                    IrElse::If(expr) => expr_mentions(expr, module),
                })
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            expr_mentions(scrutinee, module)
                || arms.iter().any(|arm| {
                    pattern_mentions(&arm.pattern, module)
                        || arm
                            .guard
                            .as_ref()
                            .is_some_and(|guard| expr_mentions(guard, module))
                        || block_mentions(&arm.body, module)
                })
        }
        IrExpr::Bin { lhs, rhs, .. } => expr_mentions(lhs, module) || expr_mentions(rhs, module),
        IrExpr::Un { value, .. } => expr_mentions(value, module),
        IrExpr::Field { base, .. } => expr_mentions(base, module),
        IrExpr::Upcast { value, .. } => expr_mentions(value, module),
        IrExpr::EmptyCollection { ty } => type_mentions(ty, module),
        IrExpr::Lambda { params, ret, body } => {
            params.iter().any(|param| type_mentions(&param.ty, module))
                || type_mentions(ret, module)
                || match body {
                    IrLambdaBody::Expr(expr) => expr_mentions(expr, module),
                    IrLambdaBody::Block(block) => block_mentions(block, module),
                }
        }
        IrExpr::FnRef { module: target, .. } => *target == module,
        _ => false,
    }
}

fn pattern_mentions(pattern: &IrPattern, module: ModuleId) -> bool {
    match pattern {
        IrPattern::Binding { ty, .. } => type_mentions(ty, module),
        IrPattern::Struct { fields, .. } => fields
            .iter()
            .any(|(_, ty, pattern)| type_mentions(ty, module) || pattern_mentions(pattern, module)),
        IrPattern::Variant { args, .. } => args.iter().any(|arg| pattern_mentions(arg, module)),
        IrPattern::Literal { ty, .. } => type_mentions(ty, module),
        IrPattern::Wildcard => false,
    }
}
