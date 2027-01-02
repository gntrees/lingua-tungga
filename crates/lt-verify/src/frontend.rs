//! Unified front-end adapter for `lt-verify`.
//!
//! Real `.lt` files are parsed and type-checked by `lt-syntax`/`lt-hir`; this
//! module lowers the typed package declarations into the verifier's internal
//! `ast::Package`. Constructs outside the verifier fragment are preserved as
//! explicit `Unsupported` nodes (which become `unknown: unsupported-construct`)
//! instead of failing to parse.

use crate::ast::*;
use crate::int::IntLit;
use crate::ir_interp::IR_MODEL_PREFIX;
use lt_hir::{
    check_entries, check_entries_with_dependencies, BoundaryMode, DependencyResolver, FsLoader,
    MapLoader, Program, TypeTable,
};
use lt_syntax::ast as sast;
use lt_syntax::span::line_col_at;
use std::collections::{BTreeSet, HashMap};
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

fn span_source(src: &str, span: lt_syntax::Span) -> &str {
    src.get(span.start..span.end).map(str::trim).unwrap_or("")
}

fn unsupported_detail(src: &str, span: lt_syntax::Span, label: &str) -> String {
    let raw = span_source(src, span);
    if raw.is_empty() {
        label.to_string()
    } else {
        format!("{}: {}", label, raw)
    }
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

fn is_predicate_support_diagnostic(fd: &lt_hir::FileDiagnostic) -> bool {
    let msg = &fd.diagnostic.message;
    msg.contains("(unsupported-predicate)") || msg.contains("(unsupported-generic)")
}

fn package_error(message: impl Into<String>) -> String {
    message.into()
}

fn convert_program(
    program: &Program,
    types: &TypeTable,
    ir: Option<Rc<lt_ir::IrProgram>>,
) -> Result<HashMap<usize, Rc<Package>>, String> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for module in &program.modules {
        *counts.entry(module.name.clone()).or_insert(0) += 1;
    }
    let mut keys: HashMap<usize, String> = HashMap::new();
    for (id, module) in program.modules.iter().enumerate() {
        let key = if counts.get(&module.name).copied().unwrap_or(0) > 1 {
            format!("{}#{}", module.name, id)
        } else {
            module.name.clone()
        };
        keys.insert(id, key);
    }
    let mut memo: HashMap<usize, Rc<Package>> = HashMap::new();
    for id in 0..program.modules.len() {
        let mut stack = Vec::new();
        convert_module(program, types, &keys, &ir, id, &mut memo, &mut stack)?;
    }
    Ok(memo)
}

fn convert_module(
    program: &Program,
    types: &TypeTable,
    keys: &HashMap<usize, String>,
    ir: &Option<Rc<lt_ir::IrProgram>>,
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
    let mut imported_bindings: Vec<(String, Rc<Package>, String)> = Vec::new();
    for imp in &module.imports {
        let dep = convert_module(program, types, keys, ir, imp.module, memo, stack)?;
        for item in &imp.items {
            imported_bindings.push((item.binding.clone(), dep.clone(), item.name.clone()));
        }
        imports.push((imp.binding.clone(), dep));
    }
    stack.pop();
    let ctx = LowerCtx {
        program,
        types,
        keys,
        module_id: id,
        src: &module.source,
        ir: ir.clone(),
    };
    let pkg = ctx.convert_package(&module.ast, imports, imported_bindings)?;
    let pkg = Rc::new(pkg);
    memo.insert(id, pkg.clone());
    Ok(pkg)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeclKind {
    Struct,
    Enum,
    Refine,
    Handle,
}

struct LowerCtx<'a> {
    program: &'a Program,
    types: &'a TypeTable,
    keys: &'a HashMap<usize, String>,
    module_id: usize,
    src: &'a str,
    ir: Option<Rc<lt_ir::IrProgram>>,
}

impl<'a> LowerCtx<'a> {
    fn predicate_unsupported(
        &self,
        expr: &sast::Expr,
        self_ty: lt_hir::Ty,
        fields: &[(String, lt_hir::Ty)],
    ) -> Option<String> {
        let ctx = lt_hir::predicate::PredicateSupportContext {
            program: self.program,
            types: self.types,
            module: self.module_id,
            self_ty,
            fields,
        };
        lt_hir::predicate::unsupported_predicate_reason(&ctx, expr)
    }
}

impl<'a> LowerCtx<'a> {
    fn key(&self, module_id: usize) -> &str {
        self.keys.get(&module_id).map(|s| s.as_str()).unwrap_or("")
    }

    fn local_decl(&self, module_id: usize, name: &str) -> Option<DeclKind> {
        let module = self.program.modules.get(module_id)?;
        if module.refines.iter().any(|r| r.name == name) {
            Some(DeclKind::Refine)
        } else if module.structs.iter().any(|s| s.name == name) {
            Some(DeclKind::Struct)
        } else if module.enums.iter().any(|e| e.name == name) {
            Some(DeclKind::Enum)
        } else if module.handles.iter().any(|h| h.name == name) {
            Some(DeclKind::Handle)
        } else {
            None
        }
    }

    fn lookup_decl(&self, module_id: usize, path: &[String]) -> Option<(usize, DeclKind, String)> {
        if path.len() == 1 {
            let name = &path[0];
            if let Some(kind) = self.local_decl(module_id, name) {
                return Some((module_id, kind, name.clone()));
            }
            let module = self.program.modules.get(module_id)?;
            for imp in &module.imports {
                for item in &imp.items {
                    if item.binding == *name {
                        if let Some(kind) = self.local_decl(imp.module, &item.name) {
                            return Some((imp.module, kind, item.name.clone()));
                        }
                    }
                }
                if let Some(kind) = self.local_decl(imp.module, name) {
                    return Some((imp.module, kind, name.clone()));
                }
            }
            None
        } else if path.len() == 2 {
            let binding = &path[0];
            let name = &path[1];
            let module = self.program.modules.get(module_id)?;
            for imp in &module.imports {
                if imp.binding == *binding || imp.package == *binding {
                    if let Some(kind) = self.local_decl(imp.module, name) {
                        return Some((imp.module, kind, name.clone()));
                    }
                }
            }
            None
        } else {
            None
        }
    }

    fn decl_supported(
        &self,
        module_id: usize,
        kind: DeclKind,
        name: &str,
        seen: &mut BTreeSet<(usize, String)>,
    ) -> bool {
        if !seen.insert((module_id, name.to_string())) {
            return true;
        }
        let ok = match kind {
            DeclKind::Handle => false,
            DeclKind::Refine => match self.program.find_refine(module_id, name) {
                Some(r) => self.hir_ty_supported(&r.base, seen),
                None => false,
            },
            DeclKind::Struct => match self.program.find_struct(module_id, name) {
                Some(s) if s.generics.is_empty() => {
                    s.fields.iter().all(|f| self.hir_ty_supported(&f.ty, seen))
                }
                _ => false,
            },
            DeclKind::Enum => match self.program.find_enum(module_id, name) {
                Some(e) if e.generics.is_empty() => e
                    .variants
                    .iter()
                    .all(|v| v.payload.iter().all(|p| self.hir_ty_supported(p, seen))),
                _ => false,
            },
        };
        seen.remove(&(module_id, name.to_string()));
        ok
    }

    fn hir_ty_supported(&self, ty: &lt_hir::Ty, seen: &mut BTreeSet<(usize, String)>) -> bool {
        use lt_hir::Ty;
        match ty {
            Ty::Int | Ty::Fixed(_) | Ty::Bool | Ty::Str | Ty::Unit => true,
            Ty::Text(kind) => matches!(kind, lt_hir::TextType::Utf8 | lt_hir::TextType::Ascii),
            Ty::List(inner) | Ty::Option(inner) | Ty::Set(inner) | Ty::Dict(inner) => {
                self.hir_ty_supported(inner, seen)
            }
            Ty::Map(key, value) => {
                self.hir_ty_supported(key, seen) && self.hir_ty_supported(value, seen)
            }
            Ty::Result(ok, err) => {
                self.hir_ty_supported(ok, seen) && self.hir_ty_supported(err, seen)
            }
            Ty::Named(name, args) => {
                if !args.is_empty() {
                    return false;
                }
                if name.is_builtin() {
                    return matches!(name.name.as_str(), "NumError" | "Ordering");
                }
                if let Some(kind) = self.local_decl(name.module, &name.name) {
                    self.decl_supported(name.module, kind, &name.name, seen)
                } else {
                    false
                }
            }
            Ty::Decimal | Ty::DecimalFixed { .. } | Ty::JsonNumber | Ty::Bytes => true,
            Ty::Array(_, _)
            | Ty::Fn(_, _)
            | Ty::FnPtr(_, _)
            | Ty::Handle(_)
            | Ty::Generic(_)
            | Ty::Var(_)
            | Ty::Error => false,
        }
    }

    fn unsupported_type_name(&self, ty: &sast::Type) -> String {
        let raw = span_source(self.src, ty.span);
        let shown = if raw.is_empty() {
            ty.name()
        } else {
            raw.to_string()
        };
        format!("Unsupported:{}", shown)
    }

    fn convert_type(&self, ty: &sast::Type) -> (TypeExpr, bool) {
        let mut seen = BTreeSet::new();
        let (base, bad) = self.convert_type_inner(ty, &mut seen);
        if ty.optional {
            (
                TypeExpr {
                    name: "Option".to_string(),
                    args: vec![base],
                    decimal: None,
                },
                bad,
            )
        } else {
            (base, bad)
        }
    }

    fn convert_type_inner(
        &self,
        ty: &sast::Type,
        seen: &mut BTreeSet<(usize, String)>,
    ) -> (TypeExpr, bool) {
        if ty.is_fn {
            return (
                TypeExpr {
                    name: "__unsupported_fn".to_string(),
                    args: Vec::new(),
                    decimal: None,
                },
                true,
            );
        }
        let shown = ty.name();
        if !ty.decimal_args.is_empty() || shown == "Decimal" {
            let scale = ty
                .decimal_args
                .first()
                .and_then(|raw| raw.replace('_', "").parse::<u8>().ok())
                .unwrap_or(2);
            let width = match ty.decimal_args.get(1).map(String::as_str) {
                Some("I64") => lt_hir::DecimalWidth::I64,
                _ => lt_hir::DecimalWidth::I128,
            };
            return (
                TypeExpr {
                    name: "Decimal".to_string(),
                    args: Vec::new(),
                    decimal: Some((scale, width)),
                },
                false,
            );
        }
        if !ty.array_dims.is_empty() {
            return (
                TypeExpr {
                    name: self.unsupported_type_name(ty),
                    args: Vec::new(),
                    decimal: None,
                },
                true,
            );
        }
        if ty.path.len() == 1 {
            let name = ty.path[0].as_str();
            match name {
                "U8" | "U16" | "U32" | "U64" | "U128" | "I8" | "I16" | "I32" | "I64" | "I128"
                | "Int" | "Bool" | "Str" | "Utf8" | "Ascii" | "Unit" | "NumError" | "Ordering"
                | "JsonNumber" | "Bytes" => {
                    return (TypeExpr::simple(name), false);
                }
                "Utf16" | "Utf32" => {
                    return (
                        TypeExpr {
                            name: self.unsupported_type_name(ty),
                            args: Vec::new(),
                            decimal: None,
                        },
                        true,
                    );
                }
                "List" | "Map" | "Option" | "Result" | "Dict" | "Set" => {
                    let mut bad = false;
                    let mut args = Vec::new();
                    for arg in &ty.args {
                        let (converted, arg_bad) = self.convert_type(arg);
                        bad |= arg_bad;
                        args.push(converted);
                    }
                    return (
                        TypeExpr {
                            name: name.to_string(),
                            args,
                            decimal: None,
                        },
                        bad,
                    );
                }
                _ => {}
            }
        }
        if let Some((target_module, kind, local_name)) = self.lookup_decl(self.module_id, &ty.path)
        {
            let canonical = format!("{}::{}", self.key(target_module), local_name);
            let mut bad = !ty.args.is_empty() || kind == DeclKind::Handle;
            if !bad {
                bad = !self.decl_supported(target_module, kind, &local_name, seen);
            }
            return (
                TypeExpr {
                    name: canonical,
                    args: Vec::new(),
                    decimal: None,
                },
                bad,
            );
        }
        // Unknown named type: keep it visible and mark it unsupported instead
        // of silently treating it like a scalar.
        let mut bad = true;
        let mut args = Vec::new();
        for arg in &ty.args {
            let (converted, arg_bad) = self.convert_type(arg);
            bad |= arg_bad;
            args.push(converted);
        }
        (
            TypeExpr {
                name: self.unsupported_type_name(ty),
                args,
                decimal: None,
            },
            bad,
        )
    }

    fn convert_package(
        &self,
        pkg_decl: &sast::PackageDecl,
        imports: Vec<(String, Rc<Package>)>,
        imported_bindings: Vec<(String, Rc<Package>, String)>,
    ) -> Result<Package, String> {
        let mut pkg = Package {
            name: pkg_decl.name.clone(),
            key: self.key(self.module_id).to_string(),
            source_file: self
                .program
                .modules
                .get(self.module_id)
                .map(|m| m.path.to_string_lossy().to_string())
                .unwrap_or_default(),
            functions: Vec::new(),
            structs: Vec::new(),
            enums: Vec::new(),
            refines: Vec::new(),
            models: Vec::new(),
            bindings: Vec::new(),
            imported_bindings,
            imports,
            module_id: self.module_id,
            ir_program: self.ir.clone(),
        };
        for item in &pkg_decl.items {
            match item {
                sast::PackageItem::Struct(decl) => {
                    let mut fields = Vec::new();
                    for field in &decl.fields {
                        let (ty, _) = self.convert_type(&field.ty);
                        fields.push((field.name.clone(), ty));
                    }
                    let invariant = decl.invariant.as_ref().map(|e| self.convert_expr(e));
                    let hir_fields: Vec<(String, lt_hir::Ty)> = self
                        .program
                        .modules
                        .get(self.module_id)
                        .and_then(|m| m.structs.iter().find(|s| s.name == decl.name))
                        .map(|s| {
                            s.fields
                                .iter()
                                .map(|f| (f.name.clone(), f.ty.clone()))
                                .collect()
                        })
                        .unwrap_or_default();
                    let self_ty = lt_hir::Ty::Named(
                        lt_hir::TypeName {
                            module: self.module_id,
                            name: decl.name.clone(),
                        },
                        Vec::new(),
                    );
                    let predicate_unsupported = decl
                        .invariant
                        .as_ref()
                        .and_then(|inv| self.predicate_unsupported(inv, self_ty, &hir_fields));
                    pkg.structs.push(StructDecl {
                        name: decl.name.clone(),
                        api: decl.is_api,
                        exported: decl.is_export,
                        generic: !decl.generics.is_empty(),
                        predicate_unsupported,
                        fields,
                        invariant,
                        line: line_of(self.src, decl.span.start),
                    });
                }
                sast::PackageItem::Enum(decl) => {
                    let mut variants = Vec::new();
                    for variant in &decl.variants {
                        let payload = variant
                            .payload
                            .iter()
                            .map(|t| self.convert_type(t).0)
                            .collect();
                        variants.push((variant.name.clone(), payload));
                    }
                    let invariant = decl.invariant.as_ref().map(|e| self.convert_expr(e));
                    let self_ty = lt_hir::Ty::Named(
                        lt_hir::TypeName {
                            module: self.module_id,
                            name: decl.name.clone(),
                        },
                        Vec::new(),
                    );
                    let predicate_unsupported = decl
                        .invariant
                        .as_ref()
                        .and_then(|inv| self.predicate_unsupported(inv, self_ty, &[]));
                    pkg.enums.push(EnumDecl {
                        name: decl.name.clone(),
                        api: decl.is_api,
                        exported: decl.is_export,
                        generic: !decl.generics.is_empty(),
                        predicate_unsupported,
                        variants,
                        invariant,
                        line: line_of(self.src, decl.span.start),
                    });
                }
                sast::PackageItem::Handle(_) => {
                    // Handles are explicit outside the verifier fragment. They
                    // have no user-visible declaration body; references through
                    // handle values become unsupported expressions.
                }
                sast::PackageItem::Alias(_) => {
                    // Transparent aliases are erased by HIR and convert_type
                    // resolves their targets when they appear in signatures.
                }
                sast::PackageItem::Binding(decl) => {
                    let (ty, bad_ty) = match &decl.ty {
                        Some(ty) => {
                            let (converted, bad) = self.convert_type(ty);
                            (Some(converted), bad)
                        }
                        None => (None, false),
                    };
                    let value = match &decl.value {
                        Some(_) if bad_ty => {
                            let detail = decl
                                .ty
                                .as_ref()
                                .map(|ty| span_source(self.src, ty.span))
                                .unwrap_or("");
                            let label = if detail.is_empty() {
                                "unsupported-type".to_string()
                            } else {
                                format!("unsupported-type: {}", detail)
                            };
                            Some(unsupported(self.src, decl.span, &label))
                        }
                        Some(value) => Some(self.convert_expr(value)),
                        None => None,
                    };
                    pkg.bindings.push(BindingDecl {
                        name: decl.name.clone(),
                        exported: decl.is_export,
                        ty,
                        value,
                        line: line_of(self.src, decl.span.start),
                    });
                }
                sast::PackageItem::Test(_) => {}
                sast::PackageItem::Refine(decl) => {
                    let (base, _unsupported_base) = self.convert_type(&decl.base);
                    let line = line_of(self.src, decl.span.start);
                    let predicate = self.convert_expr(&decl.predicate);
                    let base_ty = self
                        .program
                        .modules
                        .get(self.module_id)
                        .and_then(|m| m.refines.iter().find(|r| r.name == decl.name))
                        .map(|r| r.base.clone());
                    let predicate_unsupported =
                        base_ty.and_then(|ty| self.predicate_unsupported(&decl.predicate, ty, &[]));
                    pkg.refines.push(RefineDecl {
                        name: decl.name.clone(),
                        api: decl.is_api,
                        exported: decl.is_export,
                        generic: !decl.generics.is_empty(),
                        predicate_unsupported,
                        base,
                        predicate,
                        line,
                    });
                }
                sast::PackageItem::VerifyModel(decl) => {
                    let (state, state_unsupported) = self.convert_type(&decl.state);
                    let (action, action_unsupported) = self.convert_type(&decl.action);
                    let mut init = self.convert_expr(&decl.init);
                    let actions = self.convert_expr(&decl.actions);
                    let step = self.convert_expr(&decl.step);
                    let check = self.convert_expr(&decl.check);
                    if state_unsupported || action_unsupported {
                        let mut bad_types = Vec::new();
                        if state_unsupported {
                            bad_types.push(span_source(self.src, decl.state.span));
                        }
                        if action_unsupported {
                            bad_types.push(span_source(self.src, decl.action.span));
                        }
                        let label = format!("unsupported-type: {}", bad_types.join(", "));
                        init = unsupported(self.src, decl.init.span(), &label);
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
                        line: line_of(self.src, decl.span.start),
                    });
                }
                sast::PackageItem::Fn(decl) if decl.name.starts_with(IR_MODEL_PREFIX) => {}
                sast::PackageItem::Fn(decl) => {
                    let mut unsupported_sig = !decl.generics.is_empty();
                    let mut unsupported_details = Vec::new();
                    if !decl.generics.is_empty() {
                        unsupported_details.push(format!("generic<{}>", decl.generics.join(", ")));
                    }
                    let mut params = Vec::new();
                    for param in &decl.params {
                        let (ty, bad) = self.convert_type(&param.ty);
                        unsupported_sig |= bad;
                        if bad {
                            unsupported_details.push(format!(
                                "param {}: {}",
                                param.name,
                                span_source(self.src, param.ty.span)
                            ));
                        }
                        params.push((param.name.clone(), ty));
                    }
                    let ret = match &decl.ret {
                        Some(ty) => {
                            let (converted, bad) = self.convert_type(ty);
                            unsupported_sig |= bad;
                            if bad {
                                unsupported_details
                                    .push(format!("ret: {}", span_source(self.src, ty.span)));
                            }
                            Some(converted)
                        }
                        None => None,
                    };
                    let clauses = decl
                        .clauses
                        .iter()
                        .map(|c| Clause {
                            kind: match c.kind {
                                sast::ClauseKind::Requires => ClauseKind::Requires,
                                sast::ClauseKind::Ensures => ClauseKind::Ensures,
                                sast::ClauseKind::Assume => ClauseKind::Assume,
                            },
                            e: self.convert_expr(&c.expr),
                            line: line_of(self.src, c.span.start),
                        })
                        .collect();
                    let decreases = decl.decreases.as_ref().map(|e| self.convert_expr(e));
                    let mut body = decl
                        .body
                        .as_ref()
                        .map(|b| self.convert_block(b))
                        .unwrap_or_default();
                    if unsupported_sig {
                        let what = if unsupported_details.is_empty() {
                            "unsupported-type".to_string()
                        } else {
                            format!("unsupported-signature: {}", unsupported_details.join("; "))
                        };
                        body.insert(0, unsupported_stmt(self.src, decl.span, &what));
                    }
                    pkg.functions.push(FnDecl {
                        name: decl.name.clone(),
                        api: decl.is_api,
                        exported: decl.is_export,
                        ghost: decl.ghost,
                        generic: !decl.generics.is_empty(),
                        params,
                        ret,
                        clauses,
                        decreases,
                        body,
                        line: line_of(self.src, decl.span.start),
                    });
                }
            }
        }
        Ok(pkg)
    }

    fn convert_expr(&self, expr: &sast::Expr) -> Expr {
        let line = line_of(self.src, expr.span().start);
        let kind = match expr {
            sast::Expr::Int { raw, .. } => match lt_hir::parse_integer_magnitude(raw) {
                Ok(mag) => ExprKind::Num(IntLit { neg: false, mag }),
                Err(_) => ExprKind::Unsupported {
                    what: unsupported_detail(self.src, expr.span(), "integer-literal"),
                },
            },
            sast::Expr::Decimal { raw, .. } => ExprKind::Decimal { raw: raw.clone() },
            sast::Expr::Str { value, .. } => ExprKind::Str(value.clone()),
            sast::Expr::Bytes { value, .. } => ExprKind::Bytes(value.clone()),
            sast::Expr::Bool { value, .. } => ExprKind::Bool(*value),
            sast::Expr::NoneLit { .. } => ExprKind::Path(vec!["None".to_string()]),
            sast::Expr::Ident { name, .. } => ExprKind::Path(vec![name.clone()]),
            sast::Expr::List { items, .. } => {
                ExprKind::List(items.iter().map(|i| self.convert_expr(i)).collect())
            }
            sast::Expr::Dict { entries, .. } => ExprKind::Dict(
                entries
                    .iter()
                    .map(|(k, v)| (self.convert_expr(k), self.convert_expr(v)))
                    .collect(),
            ),
            sast::Expr::Index { base, index, .. } => ExprKind::Index {
                base: Box::new(self.convert_expr(base)),
                index: Box::new(self.convert_expr(index)),
            },
            sast::Expr::Call { callee, args, .. } => {
                let converted_callee = if let Some(parts) = flatten_path(callee) {
                    Expr {
                        kind: ExprKind::Path(parts),
                        line: line_of(self.src, callee.span().start),
                    }
                } else {
                    self.convert_expr(callee)
                };
                let mut converted_args = Vec::new();
                match args {
                    sast::Args::Empty => {}
                    sast::Args::Positional(items) => {
                        for item in items {
                            converted_args.push(CallArg {
                                name: None,
                                e: self.convert_expr(item),
                            });
                        }
                    }
                    sast::Args::Named(items) => {
                        for item in items {
                            converted_args.push(CallArg {
                                name: Some(item.name.clone()),
                                e: self.convert_expr(&item.value),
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
                        base: Box::new(self.convert_expr(base)),
                        name: name.clone(),
                    }
                }
            }
            sast::Expr::Try { value, .. } => ExprKind::Try(Box::new(self.convert_expr(value))),
            sast::Expr::Template { .. } => ExprKind::Unsupported {
                what: unsupported_detail(self.src, expr.span(), "template"),
            },
            sast::Expr::TaggedTemplate { .. } => ExprKind::Unsupported {
                what: unsupported_detail(self.src, expr.span(), "tagged-template"),
            },
            sast::Expr::Jsx(_) => ExprKind::Unsupported {
                what: unsupported_detail(self.src, expr.span(), "jsx"),
            },
            sast::Expr::Lambda { params, body, .. } => {
                let names = params.iter().map(|p| p.name.clone()).collect();
                let converted_body = match body {
                    sast::LambdaBody::Expr(e) => LambdaBody::Expr(Box::new(self.convert_expr(e))),
                    sast::LambdaBody::Block(b) => LambdaBody::Block(self.convert_block(b)),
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
                    sast::ElseBranch::Block(b) => self.convert_block(b),
                    sast::ElseBranch::If(inner) => vec![self.convert_if_stmt(inner)],
                });
                ExprKind::If {
                    cond: Box::new(self.convert_expr(cond)),
                    then_body: self.convert_block(then_block),
                    else_body,
                }
            }
            sast::Expr::Match {
                scrutinee, arms, ..
            } => ExprKind::Match {
                scrutinee: Box::new(self.convert_expr(scrutinee)),
                arms: arms
                    .iter()
                    .map(|arm| MatchArm {
                        pattern: self.convert_pattern(&arm.pattern),
                        guard: arm.guard.as_ref().map(|g| self.convert_expr(g)),
                        body: match &arm.body {
                            sast::MatchBody::Expr(e) => MatchBody::Expr(self.convert_expr(e)),
                            sast::MatchBody::Block(b) => MatchBody::Block(self.convert_block(b)),
                        },
                        line: line_of(self.src, arm.span.start),
                    })
                    .collect(),
            },
            sast::Expr::Binary { op, lhs, rhs, .. } => match convert_binop(*op) {
                Some(op) => ExprKind::Bin {
                    op: op.to_string(),
                    l: Box::new(self.convert_expr(lhs)),
                    r: Box::new(self.convert_expr(rhs)),
                },
                None => ExprKind::Unsupported {
                    what: unsupported_detail(
                        self.src,
                        expr.span(),
                        match op {
                            sast::BinOp::Shl | sast::BinOp::Shr => "shift",
                            _ => "bitwise",
                        },
                    ),
                },
            },
            sast::Expr::Unary { op, value, .. } => match op {
                sast::UnOp::Not => ExprKind::Un {
                    op: "!".to_string(),
                    e: Box::new(self.convert_expr(value)),
                },
                sast::UnOp::Neg => {
                    let inner = self.convert_expr(value);
                    if let ExprKind::Num(lit) = &inner.kind {
                        if let Some(neg) = lit.negate() {
                            ExprKind::Num(neg)
                        } else {
                            ExprKind::Un {
                                op: "-".to_string(),
                                e: Box::new(Expr {
                                    kind: ExprKind::Num(*lit),
                                    line: inner.line,
                                }),
                            }
                        }
                    } else if let ExprKind::Decimal { raw } = &inner.kind {
                        ExprKind::Decimal {
                            raw: format!("-{raw}"),
                        }
                    } else {
                        ExprKind::Un {
                            op: "-".to_string(),
                            e: Box::new(inner),
                        }
                    }
                }
                sast::UnOp::BitNot => ExprKind::Unsupported {
                    what: unsupported_detail(self.src, expr.span(), "bitwise"),
                },
            },
        };
        Expr { kind, line }
    }

    fn convert_pattern(&self, pattern: &sast::Pattern) -> Pattern {
        match pattern {
            sast::Pattern::Wildcard { .. } => Pattern::Wildcard,
            sast::Pattern::NoneLit { .. } => Pattern::NoneLit,
            sast::Pattern::Literal { value, .. } => {
                Pattern::Literal(Box::new(self.convert_expr(value)))
            }
            sast::Pattern::Struct { path, fields, .. } => Pattern::Struct {
                path: path.clone(),
                fields: fields
                    .iter()
                    .map(|(name, inner)| (name.clone(), self.convert_pattern(inner)))
                    .collect(),
            },
            sast::Pattern::Or { patterns, .. } => {
                Pattern::Or(patterns.iter().map(|p| self.convert_pattern(p)).collect())
            }
            sast::Pattern::Variant { path, args, .. } => Pattern::Variant {
                path: path.clone(),
                args: args.iter().map(|p| self.convert_pattern(p)).collect(),
            },
        }
    }

    fn convert_if_stmt(&self, expr: &sast::Expr) -> Stmt {
        match expr {
            sast::Expr::If {
                cond,
                then_block,
                else_branch,
                ..
            } => {
                let else_body = else_branch.as_ref().map(|branch| match branch {
                    sast::ElseBranch::Block(b) => self.convert_block(b),
                    sast::ElseBranch::If(inner) => vec![self.convert_if_stmt(inner)],
                });
                Stmt::If {
                    cond: self.convert_expr(cond),
                    then_body: self.convert_block(then_block),
                    else_body,
                }
            }
            other => Stmt::Expr(self.convert_expr(other)),
        }
    }

    fn convert_block(&self, block: &sast::Block) -> Vec<Stmt> {
        block.stmts.iter().map(|s| self.convert_stmt(s)).collect()
    }

    fn convert_stmt(&self, stmt: &sast::Stmt) -> Stmt {
        match stmt {
            sast::Stmt::Let {
                mutable,
                name,
                ty,
                value,
                span,
            } => {
                let (ty_expr, bad) = match ty {
                    Some(t) => {
                        let (converted, bad) = self.convert_type(t);
                        (Some(converted), bad)
                    }
                    None => (None, false),
                };
                if bad {
                    let detail = ty
                        .as_ref()
                        .map(|t| span_source(self.src, t.span))
                        .unwrap_or("");
                    let label = if detail.is_empty() {
                        "unsupported-type".to_string()
                    } else {
                        format!("unsupported-type: {}", detail)
                    };
                    return unsupported_stmt(self.src, *span, &label);
                }
                Stmt::Let {
                    name: name.clone(),
                    ty: ty_expr,
                    mutable: *mutable,
                    e: self.convert_expr(value),
                }
            }
            sast::Stmt::LetDestructure {
                mutable,
                fields,
                value,
                span,
                ..
            } => {
                let mut flat = Vec::new();
                let mut nested = false;
                for field in fields {
                    match field {
                        sast::DestructureField::Binding { field, alias, .. } => {
                            flat.push((field.clone(), alias.clone()));
                        }
                        sast::DestructureField::Nested { .. } => nested = true,
                    }
                }
                if nested {
                    unsupported_stmt(self.src, *span, "nested-destructuring")
                } else {
                    Stmt::LetDestructure {
                        mutable: *mutable,
                        fields: flat,
                        e: self.convert_expr(value),
                    }
                }
            }
            sast::Stmt::Assign { name, value, .. } => Stmt::Assign {
                name: name.clone(),
                e: self.convert_expr(value),
            },
            sast::Stmt::Return { value, .. } => {
                Stmt::Return(value.as_ref().map(|e| self.convert_expr(e)))
            }
            sast::Stmt::Break { .. } => Stmt::Break,
            sast::Stmt::Continue { .. } => Stmt::Continue,
            sast::Stmt::For {
                var,
                iter,
                invariant,
                decreases,
                body,
                span,
            } => Stmt::For {
                var: var.clone(),
                iter: self.convert_expr(iter),
                invariant: invariant.as_ref().map(|e| self.convert_expr(e)),
                decreases: decreases.as_ref().map(|e| self.convert_expr(e)),
                body: self.convert_block(body),
                line: line_of(self.src, span.start),
            },
            sast::Stmt::While {
                cond,
                invariant,
                decreases,
                body,
                span,
            } => Stmt::While {
                cond: self.convert_expr(cond),
                invariant: invariant.as_ref().map(|e| self.convert_expr(e)),
                decreases: decreases.as_ref().map(|e| self.convert_expr(e)),
                body: self.convert_block(body),
                line: line_of(self.src, span.start),
            },
            sast::Stmt::Expr(e) => match e {
                sast::Expr::If { .. } => self.convert_if_stmt(e),
                _ => Stmt::Expr(self.convert_expr(e)),
            },
        }
    }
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
            if let Some(v) = lt_hir::parse_integer_magnitude(raw)
                .ok()
                .and_then(|magnitude| i64::try_from(magnitude).ok())
            {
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

/// Strict adapter for CLI verification: parse and type-check through
/// `lt-syntax`/`lt-hir`, returning diagnostics as errors.
pub fn parse_files(files: &[String]) -> Result<Vec<FrontendFile>, String> {
    parse_files_impl(files, false, None, BoundaryMode::Convert)
}

/// Parse files for verification: public predicate-support diagnostics are
/// retained as declaration obligations in the receipt rather than aborting
/// parsing. All other HIR diagnostics still fail.
pub(crate) fn parse_files_for_verify_with_context(
    files: &[String],
    resolver: Option<&mut dyn DependencyResolver>,
    boundary: BoundaryMode,
) -> Result<Vec<FrontendFile>, String> {
    parse_files_impl(files, true, resolver, boundary)
}

fn is_predicate_support_message(message: &str) -> bool {
    message.contains("(unsupported-predicate)") || message.contains("(unsupported-generic)")
}

fn lower_verify_ir(
    program: &Program,
    types: &TypeTable,
    boundary: BoundaryMode,
) -> Option<Rc<lt_ir::IrProgram>> {
    let names: Vec<String> = program
        .modules
        .iter()
        .map(|m| {
            if m.path == Path::new(lt_hir::PRELUDE_PATH) {
                "__core__".to_string()
            } else {
                m.name.clone()
            }
        })
        .collect();
    let (ir, diagnostics) = lt_ir::lower_program_with_boundary(program, types, names, boundary);
    if diagnostics
        .iter()
        .any(|(_, d)| !is_predicate_support_message(&d.message))
    {
        return None;
    }
    Some(Rc::new(ir))
}

fn simple_ast_type(name: &str, span: lt_syntax::Span) -> sast::Type {
    sast::Type {
        path: vec![name.to_string()],
        args: Vec::new(),
        is_fn: false,
        decimal_args: Vec::new(),
        array_dims: Vec::new(),
        array_dim_spellings: Vec::new(),
        optional: false,
        ret: None,
        span,
    }
}

fn generic_ast_type(name: &str, args: Vec<sast::Type>, span: lt_syntax::Span) -> sast::Type {
    sast::Type {
        path: vec![name.to_string()],
        args,
        is_fn: false,
        decimal_args: Vec::new(),
        array_dims: Vec::new(),
        array_dim_spellings: Vec::new(),
        optional: false,
        ret: None,
        span,
    }
}

fn fn_ast_type(params: Vec<sast::Type>, ret: sast::Type, span: lt_syntax::Span) -> sast::Type {
    sast::Type {
        path: vec!["fn".to_string()],
        args: params,
        is_fn: true,
        decimal_args: Vec::new(),
        array_dims: Vec::new(),
        array_dim_spellings: Vec::new(),
        optional: false,
        ret: Some(Box::new(ret)),
        span,
    }
}

/// Add one synthetic zero-argument function per `verify.model` callback to the
/// checked HIR program before lowering, so the compiler IR contains the model
/// `init`/`actions`/`step`/`check` expressions and Tier 2 executes them through
/// the same IR interpreter as ordinary procedures. The synthetic AST items are
/// filtered out of the verifier `Package` and never become obligations.
fn add_ir_model_functions(program: &mut Program) {
    for module in &mut program.modules {
        if module.models.is_empty() {
            continue;
        }
        let models = module.models.clone();
        let mut new_items: Vec<sast::PackageItem> = Vec::new();
        let mut new_fns: Vec<lt_hir::FnInfo> = Vec::new();
        for model in &models {
            let Some(sast::PackageItem::VerifyModel(decl)) = module.ast.items.get(model.ast_index)
            else {
                continue;
            };
            let decl = decl.clone();
            let span = decl.span;
            let state = model.state.clone();
            let action = model.action.clone();
            let state_ast = decl.state.clone();
            let action_ast = decl.action.clone();
            let parts: [(&str, sast::Expr, lt_hir::Ty, sast::Type); 4] = [
                (
                    "init",
                    decl.init.clone(),
                    lt_hir::Ty::list(state.clone()),
                    generic_ast_type("List", vec![state_ast.clone()], span),
                ),
                (
                    "actions",
                    decl.actions.clone(),
                    lt_hir::Ty::function(vec![state.clone()], lt_hir::Ty::list(action.clone())),
                    fn_ast_type(
                        vec![state_ast.clone()],
                        generic_ast_type("List", vec![action_ast.clone()], span),
                        span,
                    ),
                ),
                (
                    "step",
                    decl.step.clone(),
                    lt_hir::Ty::function(
                        vec![state.clone(), action.clone()],
                        lt_hir::Ty::option(state.clone()),
                    ),
                    fn_ast_type(
                        vec![state_ast.clone(), action_ast.clone()],
                        generic_ast_type("Option", vec![state_ast.clone()], span),
                        span,
                    ),
                ),
                (
                    "check",
                    decl.check.clone(),
                    lt_hir::Ty::function(vec![state.clone()], lt_hir::Ty::Bool),
                    fn_ast_type(vec![state_ast.clone()], simple_ast_type("Bool", span), span),
                ),
            ];
            for (part, expr, ret_ty, ret_ast) in parts {
                let name = format!("{IR_MODEL_PREFIX}{}__{part}", model.name);
                let ast_index = module.ast.items.len() + new_items.len();
                let fn_decl = sast::FnDecl {
                    is_export: false,
                    is_api: false,
                    is_abi: false,
                    boundary: None,
                    name: name.clone(),
                    generics: Vec::new(),
                    params: Vec::new(),
                    ret: Some(ret_ast),
                    ghost: false,
                    clauses: Vec::new(),
                    decreases: None,
                    body: Some(sast::Block {
                        stmts: vec![sast::Stmt::Expr(expr)],
                        span,
                    }),
                    span,
                };
                new_items.push(sast::PackageItem::Fn(fn_decl));
                new_fns.push(lt_hir::FnInfo {
                    name,
                    is_export: false,
                    is_api: false,
                    is_abi: false,
                    boundary: None,
                    generics: Vec::new(),
                    params: Vec::new(),
                    ret: ret_ty,
                    span,
                    ast_index,
                });
            }
        }
        module.ast.items.extend(new_items);
        module.functions.extend(new_fns);
    }
}

fn parse_files_impl(
    files: &[String],
    tolerate_predicate_support: bool,
    resolver: Option<&mut dyn DependencyResolver>,
    boundary: BoundaryMode,
) -> Result<Vec<FrontendFile>, String> {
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
    let out = match resolver {
        Some(deps) => check_entries_with_dependencies(&entries, &mut loader, deps),
        None => check_entries(&entries, &mut loader),
    };
    let remaining: Vec<_> = out
        .diagnostics
        .iter()
        .filter(|fd| !(tolerate_predicate_support && is_predicate_support_diagnostic(fd)))
        .cloned()
        .collect();
    if !remaining.is_empty() {
        return Err(format_diagnostics(&remaining, &sources));
    }
    let mut out = out;
    add_ir_model_functions(&mut out.program);
    let ir = lower_verify_ir(&out.program, &out.types, boundary);
    let packages = convert_program(&out.program, &out.types, ir)?;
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
    let mut out = out;
    add_ir_model_functions(&mut out.program);
    let ir = lower_verify_ir(&out.program, &out.types, BoundaryMode::Convert);
    let packages = convert_program(&out.program, &out.types, ir)?;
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

/// Canonical ghost-only spec hash for a parsed package (A3). Exposed for
/// receipts and tests; ordinary implementation edits do not change this hash.
pub fn spec_sha256(pkg: &Package) -> String {
    crate::hash::ghost_spec_hash(pkg)
}
