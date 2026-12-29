//! Unified front-end adapter for `lt-verify`.
//!
//! Real `.lt` files are parsed and type-checked by `lt-syntax`/`lt-hir`; this
//! module lowers the typed package declarations into the verifier's internal
//! `ast::Package`. Constructs outside the verifier fragment are preserved as
//! explicit `Unsupported` nodes (which become `unknown: unsupported-construct`)
//! instead of failing to parse.

use crate::ast::*;
use crate::int::IntLit;
use lt_hir::{check_entries, FsLoader, MapLoader, Program};
use lt_syntax::ast as sast;
use lt_syntax::span::line_col_at;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub struct FrontendFile {
    pub file: String,
    pub pkg: Package,
    pub text: String,
}

fn line_of(src: &str, offset: usize) -> usize {
    line_col_at(src, offset).line as usize
}

fn unsupported(src: &str, span: lt_syntax::Span, what: &str) -> Expr {
    Expr {
        kind: ExprKind::Unsupported {
            what: what.to_string(),
        },
        line: line_of(src, span.start),
    }
}

fn unsupported_stmt(src: &str, span: lt_syntax::Span, what: &str) -> Stmt {
    Stmt::Expr(unsupported(src, span, what))
}

fn format_diagnostics(
    diagnostics: &[lt_hir::FileDiagnostic],
    sources: &HashMap<PathBuf, String>,
) -> String {
    let mut lines = Vec::new();
    for fd in diagnostics {
        let path = fd.path.display().to_string();
        let d = &fd.diagnostic;
        if let Some(src) = sources.get(&fd.path) {
            lines.push(d.render(&path, src));
        } else {
            lines.push(format!("{}:{}:{}: {}", path, d.line, d.col, d.message));
        }
    }
    lines.join("\n")
}

fn package_error(message: impl Into<String>) -> String {
    message.into()
}

fn convert_program(program: &Program) -> Result<HashMap<usize, Rc<Package>>, String> {
    let mut memo: HashMap<usize, Rc<Package>> = HashMap::new();
    for id in 0..program.modules.len() {
        let mut stack = Vec::new();
        convert_module(program, id, &mut memo, &mut stack)?;
    }
    Ok(memo)
}

fn convert_module(
    program: &Program,
    id: usize,
    memo: &mut HashMap<usize, Rc<Package>>,
    stack: &mut Vec<usize>,
) -> Result<Rc<Package>, String> {
    if let Some(pkg) = memo.get(&id) {
        return Ok(pkg.clone());
    }
    if stack.contains(&id) {
        return Err(format!(
            "import cycle through module `{}`",
            program.modules[id].name
        ));
    }
    stack.push(id);
    let module = &program.modules[id];
    let mut imports: Vec<(String, Rc<Package>)> = Vec::new();
    for imp in &module.imports {
        let dep = convert_module(program, imp.module, memo, stack)?;
        imports.push((imp.binding.clone(), dep));
    }
    stack.pop();
    let pkg = convert_package(&module.ast, &module.source, imports)?;
    let pkg = Rc::new(pkg);
    memo.insert(id, pkg.clone());
    Ok(pkg)
}

fn convert_package(
    pkg_decl: &sast::PackageDecl,
    src: &str,
    imports: Vec<(String, Rc<Package>)>,
) -> Result<Package, String> {
    let mut pkg = Package {
        name: pkg_decl.name.clone(),
        functions: Vec::new(),
        structs: Vec::new(),
        enums: Vec::new(),
        refines: Vec::new(),
        models: Vec::new(),
        imports,
    };
    for item in &pkg_decl.items {
        match item {
            sast::PackageItem::Struct(decl) => {
                let mut fields = Vec::new();
                for field in &decl.fields {
                    let (ty, _) = convert_type(&field.ty);
                    fields.push((field.name.clone(), ty));
                }
                let invariant = decl.invariant.as_ref().map(|e| convert_expr(e, src));
                pkg.structs.push(StructDecl {
                    name: decl.name.clone(),
                    api: decl.is_api,
                    fields,
                    invariant,
                    line: line_of(src, decl.span.start),
                });
            }
            sast::PackageItem::Enum(decl) => {
                let mut variants = Vec::new();
                for variant in &decl.variants {
                    let payload = variant.payload.iter().map(|t| convert_type(t).0).collect();
                    variants.push((variant.name.clone(), payload));
                }
                let invariant = decl.invariant.as_ref().map(|e| convert_expr(e, src));
                pkg.enums.push(EnumDecl {
                    name: decl.name.clone(),
                    api: decl.is_api,
                    variants,
                    invariant,
                    line: line_of(src, decl.span.start),
                });
            }
            sast::PackageItem::Handle(_) => {
                // Handles are explicit outside the verifier fragment. They
                // have no user-visible declaration body; references through
                // handle values become unsupported expressions.
            }
            sast::PackageItem::Binding(_) => {
                // Package-level bindings are not part of the verifier's
                // package declaration subset yet; expressions that reference
                // them fail visibly as unknown at runtime/solver time.
            }
            sast::PackageItem::Test(_) => {}
            sast::PackageItem::Refine(decl) => {
                let (base, _unsupported_base) = convert_type(&decl.base);
                let line = line_of(src, decl.span.start);
                let predicate = convert_expr(&decl.predicate, src);
                pkg.refines.push(RefineDecl {
                    name: decl.name.clone(),
                    base,
                    predicate,
                    line,
                });
            }
            sast::PackageItem::VerifyModel(decl) => {
                let (state, state_unsupported) = convert_type(&decl.state);
                let (action, action_unsupported) = convert_type(&decl.action);
                let mut init = convert_expr(&decl.init, src);
                let actions = convert_expr(&decl.actions, src);
                let step = convert_expr(&decl.step, src);
                let check = convert_expr(&decl.check, src);
                if state_unsupported || action_unsupported {
                    init = unsupported(src, decl.init.span(), "unsupported-type");
                }
                let (max_states, max_depth) = decl
                    .limits
                    .as_ref()
                    .map(extract_limits)
                    .unwrap_or((None, None));
                pkg.models.push(ModelDecl {
                    name: decl.name.clone(),
                    state,
                    action,
                    init,
                    actions,
                    step,
                    check,
                    max_states,
                    max_depth,
                    line: line_of(src, decl.span.start),
                });
            }
            sast::PackageItem::Fn(decl) => {
                let mut unsupported_sig = !decl.generics.is_empty();
                let mut params = Vec::new();
                for param in &decl.params {
                    let (ty, bad) = convert_type(&param.ty);
                    unsupported_sig |= bad;
                    params.push((param.name.clone(), ty));
                }
                let ret = decl.ret.as_ref().map(|ty| {
                    let (converted, bad) = convert_type(ty);
                    unsupported_sig |= bad;
                    converted
                });
                let clauses = decl
                    .clauses
                    .iter()
                    .map(|c| Clause {
                        kind: match c.kind {
                            sast::ClauseKind::Requires => ClauseKind::Requires,
                            sast::ClauseKind::Ensures => ClauseKind::Ensures,
                            sast::ClauseKind::Assume => ClauseKind::Assume,
                        },
                        e: convert_expr(&c.expr, src),
                        line: line_of(src, c.span.start),
                    })
                    .collect();
                let decreases = decl.decreases.as_ref().map(|e| convert_expr(e, src));
                let mut body = decl
                    .body
                    .as_ref()
                    .map(|b| convert_block(b, src))
                    .unwrap_or_default();
                if unsupported_sig {
                    let what = if !decl.generics.is_empty() {
                        "generic"
                    } else {
                        "unsupported-type"
                    };
                    body.insert(0, unsupported_stmt(src, decl.span, what));
                }
                pkg.functions.push(FnDecl {
                    name: decl.name.clone(),
                    api: decl.is_api,
                    exported: decl.is_export,
                    ghost: decl.ghost,
                    params,
                    ret,
                    clauses,
                    decreases,
                    body,
                    line: line_of(src, decl.span.start),
                });
            }
        }
    }
    Ok(pkg)
}

fn extract_limits(expr: &sast::Expr) -> (Option<i64>, Option<i64>) {
    let mut max_states = None;
    let mut max_depth = None;
    let sast::Expr::Call { callee, args, .. } = expr else {
        return (None, None);
    };
    let is_limits = flatten_path(callee)
        .map(|p| p.last().map(|s| s == "Limits").unwrap_or(false))
        .unwrap_or(false);
    if !is_limits {
        return (None, None);
    }
    if let sast::Args::Named(items) = args {
        for item in items {
            let Some(raw) = int_raw(&item.value) else {
                continue;
            };
            if let Ok(v) = raw.replace('_', "").parse::<i64>() {
                if item.name == "max_states" {
                    max_states = Some(v);
                } else if item.name == "max_depth" {
                    max_depth = Some(v);
                }
            }
        }
    }
    (max_states, max_depth)
}

fn int_raw(expr: &sast::Expr) -> Option<&str> {
    match expr {
        sast::Expr::Int { raw, .. } => Some(raw),
        _ => None,
    }
}

fn convert_type(ty: &sast::Type) -> (TypeExpr, bool) {
    if ty.is_fn {
        let args = ty
            .args
            .iter()
            .map(|a| convert_type(a).0)
            .chain(ty.ret.iter().map(|r| convert_type(r).0))
            .collect();
        return (
            TypeExpr {
                name: "__unsupported_fn".to_string(),
                args,
            },
            true,
        );
    }
    let shown = ty.name();
    if !ty.decimal_args.is_empty() || shown == "Decimal" {
        return (
            TypeExpr {
                name: format!("Unsupported:{shown}"),
                args: Vec::new(),
            },
            true,
        );
    }
    if !ty.array_dims.is_empty() {
        return (
            TypeExpr {
                name: format!("Unsupported:{shown}[]"),
                args: Vec::new(),
            },
            true,
        );
    }
    let mut bad = false;
    let mut args = Vec::new();
    for arg in &ty.args {
        let (converted, arg_bad) = convert_type(arg);
        bad |= arg_bad;
        args.push(converted);
    }
    let base = TypeExpr { name: shown, args };
    if ty.optional {
        (
            TypeExpr {
                name: "Option".to_string(),
                args: vec![base],
            },
            bad,
        )
    } else {
        (base, bad)
    }
}

fn flatten_path(expr: &sast::Expr) -> Option<Vec<String>> {
    match expr {
        sast::Expr::Ident { name, .. } => Some(vec![name.clone()]),
        sast::Expr::Field { base, name, .. } => {
            let mut parts = flatten_path(base)?;
            parts.push(name.clone());
            Some(parts)
        }
        _ => None,
    }
}

fn convert_expr(expr: &sast::Expr, src: &str) -> Expr {
    let line = line_of(src, expr.span().start);
    let kind = match expr {
        sast::Expr::Int { raw, .. } => match IntLit::parse_decimal(&raw.replace('_', "")) {
            Some(v) => ExprKind::Num(v),
            None => ExprKind::Unsupported {
                what: "integer-literal".to_string(),
            },
        },
        sast::Expr::Decimal { .. } => ExprKind::Unsupported {
            what: "decimal".to_string(),
        },
        sast::Expr::Str { value, .. } => ExprKind::Str(value.clone()),
        sast::Expr::Bool { value, .. } => ExprKind::Bool(*value),
        sast::Expr::NoneLit { .. } => ExprKind::Path(vec!["None".to_string()]),
        sast::Expr::Ident { name, .. } => ExprKind::Path(vec![name.clone()]),
        sast::Expr::List { items, .. } => {
            ExprKind::List(items.iter().map(|i| convert_expr(i, src)).collect())
        }
        sast::Expr::Dict { entries, .. } => ExprKind::Map(
            entries
                .iter()
                .map(|(k, v)| (convert_expr(k, src), convert_expr(v, src)))
                .collect(),
        ),
        sast::Expr::Index { .. } => ExprKind::Unsupported {
            what: "index".to_string(),
        },
        sast::Expr::Call { callee, args, .. } => {
            let converted_callee = if let Some(parts) = flatten_path(callee) {
                Expr {
                    kind: ExprKind::Path(parts),
                    line: line_of(src, callee.span().start),
                }
            } else {
                convert_expr(callee, src)
            };
            let mut converted_args = Vec::new();
            match args {
                sast::Args::Empty => {}
                sast::Args::Positional(items) => {
                    for item in items {
                        converted_args.push(CallArg {
                            name: None,
                            e: convert_expr(item, src),
                        });
                    }
                }
                sast::Args::Named(items) => {
                    for item in items {
                        converted_args.push(CallArg {
                            name: Some(item.name.clone()),
                            e: convert_expr(&item.value, src),
                        });
                    }
                }
            }
            ExprKind::Call {
                callee: Box::new(converted_callee),
                args: converted_args,
            }
        }
        sast::Expr::Field { base, name, .. } => {
            if let Some(parts) = flatten_path(expr) {
                ExprKind::Path(parts)
            } else {
                ExprKind::Field {
                    base: Box::new(convert_expr(base, src)),
                    name: name.clone(),
                }
            }
        }
        sast::Expr::Try { .. } => ExprKind::Unsupported {
            what: "try".to_string(),
        },
        sast::Expr::Template { .. } => ExprKind::Unsupported {
            what: "template".to_string(),
        },
        sast::Expr::TaggedTemplate { .. } => ExprKind::Unsupported {
            what: "tagged-template".to_string(),
        },
        sast::Expr::Jsx(_) => ExprKind::Unsupported {
            what: "jsx".to_string(),
        },
        sast::Expr::Lambda { params, body, .. } => {
            let names = params.iter().map(|p| p.name.clone()).collect();
            let converted_body = match body {
                sast::LambdaBody::Expr(e) => LambdaBody::Expr(Box::new(convert_expr(e, src))),
                sast::LambdaBody::Block(b) => LambdaBody::Block(convert_block(b, src)),
            };
            ExprKind::Lambda {
                params: names,
                body: converted_body,
            }
        }
        sast::Expr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            let else_body = else_branch.as_ref().map(|branch| match branch {
                sast::ElseBranch::Block(b) => convert_block(b, src),
                sast::ElseBranch::If(inner) => vec![convert_if_stmt(inner, src)],
            });
            ExprKind::If {
                cond: Box::new(convert_expr(cond, src)),
                then_body: convert_block(then_block, src),
                else_body,
            }
        }
        sast::Expr::Match { .. } => ExprKind::Unsupported {
            what: "match".to_string(),
        },
        sast::Expr::Binary { op, lhs, rhs, .. } => match convert_binop(*op) {
            Some(op) => ExprKind::Bin {
                op: op.to_string(),
                l: Box::new(convert_expr(lhs, src)),
                r: Box::new(convert_expr(rhs, src)),
            },
            None => ExprKind::Unsupported {
                what: match op {
                    sast::BinOp::Shl | sast::BinOp::Shr => "shift".to_string(),
                    _ => "bitwise".to_string(),
                },
            },
        },
        sast::Expr::Unary { op, value, .. } => match op {
            sast::UnOp::Not => ExprKind::Un {
                op: "!".to_string(),
                e: Box::new(convert_expr(value, src)),
            },
            sast::UnOp::Neg => {
                let inner = convert_expr(value, src);
                if let ExprKind::Num(lit) = inner.kind {
                    if let Some(neg) = lit.negate() {
                        ExprKind::Num(neg)
                    } else {
                        ExprKind::Un {
                            op: "-".to_string(),
                            e: Box::new(Expr {
                                kind: ExprKind::Num(lit),
                                line: inner.line,
                            }),
                        }
                    }
                } else {
                    ExprKind::Un {
                        op: "-".to_string(),
                        e: Box::new(inner),
                    }
                }
            }
            sast::UnOp::BitNot => ExprKind::Unsupported {
                what: "bitwise".to_string(),
            },
        },
    };
    Expr { kind, line }
}

fn convert_binop(op: sast::BinOp) -> Option<&'static str> {
    Some(match op {
        sast::BinOp::Add => "+",
        sast::BinOp::Sub => "-",
        sast::BinOp::Mul => "*",
        sast::BinOp::Div => "/",
        sast::BinOp::Rem => "%",
        sast::BinOp::Eq => "==",
        sast::BinOp::Ne => "!=",
        sast::BinOp::Lt => "<",
        sast::BinOp::Le => "<=",
        sast::BinOp::Gt => ">",
        sast::BinOp::Ge => ">=",
        sast::BinOp::And => "&&",
        sast::BinOp::Or => "||",
        sast::BinOp::BitAnd
        | sast::BinOp::BitOr
        | sast::BinOp::BitXor
        | sast::BinOp::Shl
        | sast::BinOp::Shr => return None,
    })
}

fn convert_if_stmt(expr: &sast::Expr, src: &str) -> Stmt {
    match expr {
        sast::Expr::If {
            cond,
            then_block,
            else_branch,
            span,
        } => {
            let else_body = else_branch.as_ref().map(|branch| match branch {
                sast::ElseBranch::Block(b) => convert_block(b, src),
                sast::ElseBranch::If(inner) => vec![convert_if_stmt(inner, src)],
            });
            let _ = span;
            Stmt::If {
                cond: convert_expr(cond, src),
                then_body: convert_block(then_block, src),
                else_body,
            }
        }
        other => Stmt::Expr(convert_expr(other, src)),
    }
}

fn convert_block(block: &sast::Block, src: &str) -> Vec<Stmt> {
    block.stmts.iter().map(|s| convert_stmt(s, src)).collect()
}

fn convert_stmt(stmt: &sast::Stmt, src: &str) -> Stmt {
    match stmt {
        sast::Stmt::Let {
            mutable,
            name,
            ty,
            value,
            ..
        } => Stmt::Let {
            name: name.clone(),
            ty: ty.as_ref().map(|t| convert_type(t).0),
            mutable: *mutable,
            e: convert_expr(value, src),
        },
        sast::Stmt::LetDestructure { span, .. } => unsupported_stmt(src, *span, "destructure"),
        sast::Stmt::Assign { name, value, .. } => Stmt::Assign {
            name: name.clone(),
            e: convert_expr(value, src),
        },
        sast::Stmt::Return { value, .. } => {
            Stmt::Return(value.as_ref().map(|e| convert_expr(e, src)))
        }
        sast::Stmt::Break { span } => unsupported_stmt(src, *span, "break"),
        sast::Stmt::Continue { span } => unsupported_stmt(src, *span, "continue"),
        sast::Stmt::For { span, .. } => unsupported_stmt(src, *span, "for"),
        sast::Stmt::While {
            cond,
            invariant,
            decreases,
            body,
            span,
        } => Stmt::While {
            cond: convert_expr(cond, src),
            invariant: invariant.as_ref().map(|e| convert_expr(e, src)),
            decreases: decreases.as_ref().map(|e| convert_expr(e, src)),
            body: convert_block(body, src),
            line: line_of(src, span.start),
        },
        sast::Stmt::Expr(e) => match e {
            sast::Expr::If { .. } => convert_if_stmt(e, src),
            _ => Stmt::Expr(convert_expr(e, src)),
        },
    }
}

/// Strict adapter for CLI verification: parse and type-check through
/// `lt-syntax`/`lt-hir`, returning diagnostics as errors.
pub fn parse_files(files: &[String]) -> Result<Vec<FrontendFile>, String> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let entries: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
    let mut sources = HashMap::new();
    for file in files {
        let text =
            fs::read_to_string(file).map_err(|e| format!("cannot read '{}': {}", file, e))?;
        sources.insert(lt_hir::normalize(PathBuf::from(file)), text);
    }
    let mut loader = FsLoader;
    let out = check_entries(&entries, &mut loader);
    if !out.diagnostics.is_empty() {
        return Err(format_diagnostics(&out.diagnostics, &sources));
    }
    let packages = convert_program(&out.program)?;
    let mut result = Vec::new();
    for file in files {
        let normalized = lt_hir::normalize(PathBuf::from(file));
        let text = sources.get(&normalized).cloned().unwrap_or_default();
        let mut found = false;
        for (id, module) in out.program.modules.iter().enumerate() {
            if module.path == normalized && module.path != Path::new(lt_hir::PRELUDE_PATH) {
                if let Some(pkg) = packages.get(&id) {
                    result.push(FrontendFile {
                        file: file.clone(),
                        pkg: (**pkg).clone(),
                        text: text.clone(),
                    });
                    found = true;
                }
            }
        }
        if !found {
            return Err(format!("{}: no package declaration found", file));
        }
    }
    Ok(result)
}

fn load_source(src: &str, strict: bool) -> Result<Package, String> {
    if strict {
        let parsed = lt_syntax::parse(src);
        if !parsed.diagnostics.is_empty() {
            let mut out = Vec::new();
            for d in &parsed.diagnostics {
                out.push(d.render("inline.lt", src));
            }
            return Err(out.join("\n"));
        }
    }
    let mut loader = MapLoader::new();
    loader.add("inline.lt", src);
    let entry = PathBuf::from("inline.lt");
    let out = check_entries(&[entry], &mut loader);
    if strict && !out.diagnostics.is_empty() {
        let mut sources = HashMap::new();
        sources.insert(
            lt_hir::normalize(PathBuf::from("inline.lt")),
            src.to_string(),
        );
        return Err(format_diagnostics(&out.diagnostics, &sources));
    }
    if !out.diagnostics.is_empty() && !strict {
        // Reject syntax errors even in lenient mode; type-check diagnostics are
        // tolerated for direct engine tests that construct small fragments.
        let parsed = lt_syntax::parse(src);
        if !parsed.diagnostics.is_empty() {
            let mut messages = Vec::new();
            for d in &parsed.diagnostics {
                messages.push(d.render("inline.lt", src));
            }
            return Err(messages.join("\n"));
        }
    }
    let packages = convert_program(&out.program)?;
    let normalized = lt_hir::normalize(PathBuf::from("inline.lt"));
    for (id, module) in out.program.modules.iter().enumerate() {
        if module.path == normalized && module.path != Path::new(lt_hir::PRELUDE_PATH) {
            if let Some(pkg) = packages.get(&id) {
                return Ok((**pkg).clone());
            }
        }
    }
    Err(package_error("inline.lt: no package declaration found"))
}

/// Parse one source string through the real LT parser and checker.
pub fn parse_program(src: &str) -> Result<Package, String> {
    load_source(src, true)
}

/// Parse one source string through `lt-syntax`/`lt-hir`, tolerating type
/// diagnostics for small verifier-engine test fragments.
pub fn parse_program_lenient(src: &str) -> Result<Package, String> {
    load_source(src, false)
}

/// Parse a single package from a source string, without an enclosing file.
pub fn parse_source(src: &str) -> Result<Package, String> {
    parse_program(src)
}
