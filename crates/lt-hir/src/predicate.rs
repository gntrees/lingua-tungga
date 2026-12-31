//! Shared support analysis for ghost `refine` / `invariant` predicates.
//!
//! The emitters generate a runtime `check_<type>` constructor from each
//! predicate. Their common translatable subset is deliberately narrow:
//! boolean/integer/string literals, variables and field projections, payload-
//! free enum variants, `!`/`-`, comparisons, `&&`/`||`, and `+`/`-`/`*`.
//! Emitter-specific limits that would otherwise turn an `api`/`export`
//! predicate into a `None` stub are folded into the same check (for example
//! 128-bit arithmetic/negation and unsupported string literal encodings).
//!
//! A public declaration outside this subset is rejected during HIR checking,
//! before any emitter runs. Private declarations keep the older
//! `IrPredicate::Unsupported` marker so the verifier can report `unknown`
//! instead of failing a private item.

use lt_syntax::ast::{self, BinOp as AstBinOp, UnOp as AstUnOp};
use lt_syntax::span::line_col_at;
use lt_syntax::{Diagnostic, Span};

use crate::program::{EnumInfo, ModuleId, Program};
use crate::types::{FixedInt, TextType, Ty, TypeTable};

/// Names and types in scope for one predicate expression.
pub struct PredicateSupportContext<'a> {
    pub program: &'a Program,
    pub types: &'a TypeTable,
    pub module: ModuleId,
    pub self_ty: Ty,
    pub fields: &'a [(String, Ty)],
}

/// Check every public `refine` and invariant struct/enum predicate in `program`
/// and report a declaration-span diagnostic when it is outside the common
/// emitter subset. Generic public refinements / invariant types report
/// `unsupported-generic`.
pub fn check_predicate_support(
    program: &Program,
    types: &TypeTable,
    diagnostics: &mut Vec<(ModuleId, Diagnostic)>,
) {
    for module in &program.modules {
        let source = &module.source;
        let mut push = |span: Span, message: String| {
            let loc = line_col_at(source, span.start);
            diagnostics.push((
                module.id,
                Diagnostic::error(message, span, loc.line, loc.col),
            ));
        };

        for refine in &module.refines {
            if !(refine.is_api || refine.is_export) {
                continue;
            }
            let ast::PackageItem::Refine(decl) = &module.ast.items[refine.ast_index] else {
                continue;
            };
            if !decl.generics.is_empty() {
                push(
                    decl.span,
                    format!(
                        "generic refined type `{}` is not supported for `api`/`export` (unsupported-generic)",
                        decl.name
                    ),
                );
                continue;
            }
            let ctx = PredicateSupportContext {
                program,
                types,
                module: module.id,
                self_ty: refine.base.clone(),
                fields: &[],
            };
            if let Some(reason) = unsupported_predicate_reason(&ctx, &decl.predicate) {
                push(
                    decl.span,
                    format!(
                        "refined type `{}` has a predicate outside the translatable subset (unsupported-predicate): {reason}",
                        decl.name
                    ),
                );
            }
        }

        for strukt in &module.structs {
            if !(strukt.is_api || strukt.is_export) {
                continue;
            }
            let ast::PackageItem::Struct(decl) = &module.ast.items[strukt.ast_index] else {
                continue;
            };
            let Some(invariant) = decl.invariant.as_ref() else {
                continue;
            };
            if !decl.generics.is_empty() {
                push(
                    decl.span,
                    format!(
                        "generic invariant struct `{}` is not supported for `api`/`export` (unsupported-generic)",
                        decl.name
                    ),
                );
                continue;
            }
            let self_ty = Ty::Named(
                crate::types::TypeName {
                    module: module.id,
                    name: strukt.name.clone(),
                },
                Vec::new(),
            );
            let fields: Vec<(String, Ty)> = strukt
                .fields
                .iter()
                .map(|field| (field.name.clone(), field.ty.clone()))
                .collect();
            let ctx = PredicateSupportContext {
                program,
                types,
                module: module.id,
                self_ty,
                fields: &fields,
            };
            if let Some(reason) = unsupported_predicate_reason(&ctx, invariant) {
                push(
                    decl.span,
                    format!(
                        "invariant on struct `{}` is outside the translatable predicate subset (unsupported-predicate): {reason}",
                        decl.name
                    ),
                );
            }
        }

        for enumeration in &module.enums {
            if !(enumeration.is_api || enumeration.is_export) {
                continue;
            }
            let ast::PackageItem::Enum(decl) = &module.ast.items[enumeration.ast_index] else {
                continue;
            };
            let Some(invariant) = decl.invariant.as_ref() else {
                continue;
            };
            if !decl.generics.is_empty() {
                push(
                    decl.span,
                    format!(
                        "generic invariant enum `{}` is not supported for `api`/`export` (unsupported-generic)",
                        decl.name
                    ),
                );
                continue;
            }
            let self_ty = Ty::Named(
                crate::types::TypeName {
                    module: module.id,
                    name: enumeration.name.clone(),
                },
                Vec::new(),
            );
            let ctx = PredicateSupportContext {
                program,
                types,
                module: module.id,
                self_ty,
                fields: &[],
            };
            if let Some(reason) = unsupported_predicate_reason(&ctx, invariant) {
                push(
                    decl.span,
                    format!(
                        "invariant on enum `{}` is outside the translatable predicate subset (unsupported-predicate): {reason}",
                        decl.name
                    ),
                );
            }
        }
    }
}

/// Why `expr` cannot be translated by the shared emitter subset, or `None`
/// when it is supported.
pub fn unsupported_predicate_reason(
    ctx: &PredicateSupportContext<'_>,
    expr: &ast::Expr,
) -> Option<String> {
    check_expr(ctx, expr).err()
}

fn check_expr(ctx: &PredicateSupportContext<'_>, expr: &ast::Expr) -> Result<(), String> {
    match expr {
        ast::Expr::Bool { .. } => Ok(()),
        ast::Expr::Int { .. } => {
            let ty = value_ty(ctx, expr, Ty::Fixed(FixedInt::I64));
            check_int_literal_ty(&ty)
        }
        ast::Expr::Str { .. } => {
            let ty = value_ty(ctx, expr, Ty::Text(TextType::Utf8));
            check_str_literal_ty(&ty)
        }
        ast::Expr::Ident { name, .. } => {
            if is_variable(ctx, name) {
                Ok(())
            } else {
                Err(format!("unsupported predicate variable `{name}`"))
            }
        }
        ast::Expr::Field { base, name, .. } => {
            let base_is_variable = matches!(
                base.as_ref(),
                ast::Expr::Ident { name: owner, .. } if is_variable(ctx, owner)
            );
            if !base_is_variable {
                if let Some(result) = variant_support(ctx, base, name) {
                    return result;
                }
            }
            check_expr(ctx, base)
        }
        ast::Expr::Unary { op, value, .. } => {
            check_expr(ctx, value)?;
            match op {
                AstUnOp::Not => Ok(()),
                AstUnOp::Neg => {
                    let ty = node_ty(ctx, value);
                    check_neg_ty(&ty)
                }
                AstUnOp::BitNot => Err("unsupported unary operator `~`".to_string()),
            }
        }
        ast::Expr::Binary { op, lhs, rhs, .. } => match op {
            AstBinOp::Div => Err("unsupported operator `/`".to_string()),
            AstBinOp::Rem => Err("unsupported operator `%`".to_string()),
            AstBinOp::BitAnd | AstBinOp::BitOr | AstBinOp::BitXor => {
                Err("unsupported bitwise operator".to_string())
            }
            AstBinOp::Shl | AstBinOp::Shr => Err("unsupported shift operator".to_string()),
            _ => {
                check_expr(ctx, lhs)?;
                check_expr(ctx, rhs)?;
                match op {
                    AstBinOp::And | AstBinOp::Or => Ok(()),
                    AstBinOp::Add | AstBinOp::Sub | AstBinOp::Mul => {
                        let operand = binary_operand_ty(ctx, lhs, rhs, expr);
                        check_arithmetic_ty(&operand)
                    }
                    AstBinOp::Eq | AstBinOp::Ne => {
                        let operand = binary_operand_ty(ctx, lhs, rhs, expr);
                        check_equality_ty(&operand)
                    }
                    AstBinOp::Lt | AstBinOp::Le | AstBinOp::Gt | AstBinOp::Ge => {
                        let operand = binary_operand_ty(ctx, lhs, rhs, expr);
                        check_ordering_ty(&operand)
                    }
                    _ => unreachable!("handled above"),
                }
            }
        },
        other => Err(format!(
            "unsupported predicate construct `{}`",
            construct_name(other)
        )),
    }
}

fn construct_name(expr: &ast::Expr) -> &'static str {
    match expr {
        ast::Expr::Decimal { .. } => "decimal literal",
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

fn is_variable(ctx: &PredicateSupportContext<'_>, name: &str) -> bool {
    name == "self" || ctx.fields.iter().any(|(field, _)| field == name)
}

fn value_ty(ctx: &PredicateSupportContext<'_>, expr: &ast::Expr, fallback: Ty) -> Ty {
    let span = expr.span();
    let raw = ctx
        .types
        .get(ctx.module, (span.start, span.end))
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

fn node_ty(ctx: &PredicateSupportContext<'_>, expr: &ast::Expr) -> Ty {
    match expr {
        ast::Expr::Bool { .. } => Ty::Bool,
        ast::Expr::Int { .. } => value_ty(ctx, expr, Ty::Fixed(FixedInt::I64)),
        ast::Expr::Str { .. } => value_ty(ctx, expr, Ty::Text(TextType::Utf8)),
        ast::Expr::Ident { name, .. } => {
            if name == "self" {
                ctx.self_ty.clone()
            } else {
                ctx.fields
                    .iter()
                    .find(|(field, _)| field == name)
                    .map(|(_, ty)| ty.clone())
                    .unwrap_or(Ty::Error)
            }
        }
        ast::Expr::Field { base, name, .. } => {
            let fallback = match base.as_ref() {
                ast::Expr::Ident { name: owner, .. } if owner == "self" => ctx
                    .fields
                    .iter()
                    .find(|(field, _)| field == name)
                    .map(|(_, ty)| ty.clone())
                    .unwrap_or(Ty::Error),
                _ => Ty::Error,
            };
            value_ty(ctx, expr, fallback)
        }
        other => value_ty(ctx, other, Ty::Error),
    }
}

fn binary_operand_ty(
    ctx: &PredicateSupportContext<'_>,
    lhs: &ast::Expr,
    rhs: &ast::Expr,
    whole: &ast::Expr,
) -> Ty {
    let left = node_ty(ctx, lhs);
    if !left.is_error() {
        return left;
    }
    let right = node_ty(ctx, rhs);
    if !right.is_error() {
        return right;
    }
    value_ty(ctx, whole, Ty::Error)
}

fn check_int_literal_ty(ty: &Ty) -> Result<(), String> {
    match ty {
        Ty::Fixed(_) | Ty::Error | Ty::Var(_) | Ty::Generic(_) => Ok(()),
        Ty::Int => Err("unsupported integer literal type `Int` in predicate".to_string()),
        other => Err(format!("unsupported integer predicate type `{other}`")),
    }
}

fn check_str_literal_ty(ty: &Ty) -> Result<(), String> {
    match ty {
        Ty::Text(TextType::Ascii | TextType::Utf8)
        | Ty::Str
        | Ty::Error
        | Ty::Var(_)
        | Ty::Generic(_) => Ok(()),
        other => Err(format!(
            "unsupported string literal type `{other}` in predicate"
        )),
    }
}

fn check_neg_ty(ty: &Ty) -> Result<(), String> {
    match ty {
        Ty::Fixed(kind) if kind.bits() > 64 => Err(format!(
            "negation of `{}` is not supported in a predicate",
            kind.name()
        )),
        Ty::Fixed(_) | Ty::Error | Ty::Var(_) | Ty::Generic(_) => Ok(()),
        Ty::Int => Err("unsupported negation operand `Int` in predicate".to_string()),
        other => Err(format!(
            "unsupported negation operand `{other}` in predicate"
        )),
    }
}

fn check_arithmetic_ty(ty: &Ty) -> Result<(), String> {
    match ty {
        Ty::Fixed(kind) if kind.bits() > 64 => Err(format!(
            "arithmetic on `{}` is not supported in a predicate",
            kind.name()
        )),
        Ty::Fixed(_) | Ty::Error | Ty::Var(_) | Ty::Generic(_) => Ok(()),
        Ty::Int => Err("unsupported arithmetic type `Int` in predicate".to_string()),
        other => Err(format!(
            "unsupported arithmetic type `{other}` in predicate"
        )),
    }
}

fn check_equality_ty(ty: &Ty) -> Result<(), String> {
    match ty {
        Ty::Int | Ty::Str | Ty::Decimal => {
            Err(format!("unsupported equality operand `{ty}` in predicate"))
        }
        Ty::Error | Ty::Var(_) | Ty::Generic(_) => Ok(()),
        _ => Ok(()),
    }
}

fn check_ordering_ty(ty: &Ty) -> Result<(), String> {
    match ty {
        Ty::Bool => Err("ordering on `Bool` is not supported in a predicate".to_string()),
        Ty::Int | Ty::Str | Ty::Decimal => Err(format!(
            "unsupported ordered comparison on `{ty}` in predicate"
        )),
        Ty::Error | Ty::Var(_) | Ty::Generic(_) => Ok(()),
        Ty::Fixed(_) | Ty::Text(_) | Ty::Bytes | Ty::DecimalFixed { .. } | Ty::JsonNumber => Ok(()),
        _ => Err(format!(
            "unsupported ordered comparison on `{ty}` in predicate"
        )),
    }
}

fn variant_support(
    ctx: &PredicateSupportContext<'_>,
    base: &ast::Expr,
    variant: &str,
) -> Option<Result<(), String>> {
    let (_module, decl) = match base {
        ast::Expr::Ident { name: owner, .. } => enum_ref(ctx.program, ctx.module, owner)?,
        ast::Expr::Field {
            base: inner,
            name: enum_name,
            ..
        } => {
            let ast::Expr::Ident { name: owner, .. } = inner.as_ref() else {
                return None;
            };
            let module = package_ref(ctx.program, ctx.module, owner)?;
            qualified_enum(ctx.program, ctx.module, module, enum_name)?
        }
        _ => return None,
    };
    let Some(found) = decl.variants.iter().find(|item| item.name == variant) else {
        return Some(Err(format!(
            "unknown enum variant `{}.{variant}`",
            decl.name
        )));
    };
    if !found.payload.is_empty() {
        return Some(Err(format!(
            "variant `{}.{variant}` carries a payload",
            decl.name
        )));
    }
    Some(Ok(()))
}

fn package_ref(program: &Program, module: ModuleId, name: &str) -> Option<ModuleId> {
    program.modules[module]
        .imports
        .iter()
        .find(|import| import.binding == name)
        .map(|import| import.module)
}

fn enum_ref<'a>(
    program: &'a Program,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a EnumInfo)> {
    if let Some(decl) = program.find_enum(module, name) {
        return Some((module, decl));
    }
    if let Some((target, target_name)) = destructured_import(program, module, name) {
        if let Some(found) = find_public_enum(program, module, target, &target_name) {
            return Some(found);
        }
    }
    if let Some((pkg, item)) = crate::check::std_imported_item(program, module, name) {
        if crate::std_catalog::has_type(pkg, &item) {
            if let Some(prelude) = program.prelude() {
                if let Some(decl) = program.find_enum(prelude, &item) {
                    return Some((prelude, decl));
                }
            }
        }
    }
    let prelude = program.prelude()?;
    let decl = program.find_enum(prelude, name)?;
    if !decl.is_export {
        return None;
    }
    Some((prelude, decl))
}

fn qualified_enum<'a>(
    program: &'a Program,
    viewer: ModuleId,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a EnumInfo)> {
    if let Some(pkg) = program.std_package_name(module) {
        if crate::std_catalog::has_type(pkg, name) {
            if let Some(prelude) = program.prelude() {
                if let Some(decl) = program.find_enum(prelude, name) {
                    return Some((prelude, decl));
                }
            }
        }
        return None;
    }
    find_public_enum(program, viewer, module, name)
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

fn find_public_enum<'a>(
    program: &'a Program,
    viewer: ModuleId,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a EnumInfo)> {
    let target = &program.modules[module];
    if let Some(decl) = target.enums.iter().find(|decl| decl.name == name) {
        if decl.is_export && crate::check::visible_to(program, module, name, viewer) {
            return Some((module, decl));
        }
        return None;
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    if !crate::check::visible_to(program, module, name, viewer) {
        return None;
    }
    find_public_enum(program, viewer, next, &target_name)
}
