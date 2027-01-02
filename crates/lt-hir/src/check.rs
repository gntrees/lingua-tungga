//! Declaration collection, type resolution, and body type checking.

use std::collections::{HashMap, HashSet};

use lt_syntax::ast::{self, BinOp, LambdaBody, MatchBody, Pattern, UnOp};
use lt_syntax::span::line_col_at;
use lt_syntax::{Diagnostic, Span};

use crate::program::{
    builtin_enum, runtime_check_name, AliasInfo, BindingInfo, EnumInfo, FieldInfo, FnInfo,
    HandleInfo, ImportInfo, ModelInfo, ModuleId, Program, RefineInfo, StructInfo, TestInfo,
    VariantInfo,
};
use crate::types::{
    contains_fnptr, contains_function, fixed_int_for, mentions_any_generic,
    parse_decimal_literal_for, parse_endian_helper, parse_integer_magnitude,
    parse_signed_decimal_literal, substitute, DecimalWidth, FixedInt, Refs, Subst, TextType, Ty,
    TypeName, TypeTable,
};

pub fn check_program(
    mut program: Program,
) -> (Program, Vec<(ModuleId, Diagnostic)>, TypeTable, Refs) {
    let mut diagnostics = Vec::new();
    let mut types = TypeTable::default();
    let mut refs = Refs::default();
    collect_declarations(&mut program, &mut diagnostics);
    check_native_items(&program, &mut diagnostics);
    resolve_declarations(&mut program, &mut diagnostics, &mut refs);
    check_display_overrides(&program, &mut diagnostics);
    check_embed_cycles(&program, &mut diagnostics);
    check_api_surface(&program, &mut diagnostics);
    check_abi_surface(&program, &mut diagnostics);
    check_imports(&program, &mut diagnostics, &mut refs);
    check_exposure_rules(&program, &mut diagnostics);
    check_function_placements(&program, &mut diagnostics);
    check_bindings(&mut program, &mut diagnostics, &mut types, &mut refs);
    check_bodies(&mut program, &mut diagnostics, &mut types, &mut refs);
    check_spec_items(&program, &mut diagnostics, &mut types, &mut refs);
    check_unused_imports(&program, &types, &mut diagnostics);
    crate::predicate::check_predicate_support(&program, &types, &mut diagnostics);
    check_ghost_rules(&program, &mut diagnostics);
    (program, diagnostics, types, refs)
}

/// Does this type still mention an inference variable?
fn mentions_any_var(ty: &Ty) -> bool {
    match ty {
        Ty::Var(_) => true,
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            mentions_any_var(inner)
        }
        Ty::Array(inner, _) => mentions_any_var(inner),
        Ty::Map(key, value) | Ty::Result(key, value) => {
            mentions_any_var(key) || mentions_any_var(value)
        }
        Ty::Named(_, args) => args.iter().any(mentions_any_var),
        _ => false,
    }
}

#[derive(Clone, Debug)]
enum ExPat {
    Wild,
    Ctor(String, Vec<ExPat>),
}

/// A type containing a closure, a contract function pointer, or an opaque
/// handle has no `Eq`, `Ord`, or `Display`.
fn type_contains_non_comparable(program: &Program, ty: &Ty, seen: &mut HashSet<TypeName>) -> bool {
    match ty {
        Ty::Fn(_, _) | Ty::FnPtr(_, _) | Ty::Handle(_) => true,
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            type_contains_non_comparable(program, inner, seen)
        }
        Ty::Array(inner, _) => type_contains_non_comparable(program, inner, seen),
        Ty::Map(key, value) | Ty::Result(key, value) => {
            type_contains_non_comparable(program, key, seen)
                || type_contains_non_comparable(program, value, seen)
        }
        Ty::Named(name, args) => {
            if args
                .iter()
                .any(|arg| type_contains_non_comparable(program, arg, seen))
            {
                return true;
            }
            if !seen.insert(name.clone()) {
                return false;
            }
            let result = if let Some(decl) = program.struct_of(name) {
                decl.fields
                    .iter()
                    .any(|field| type_contains_non_comparable(program, &field.ty, seen))
            } else if let Some(decl) = program.enum_of(name) {
                decl.variants.iter().any(|variant| {
                    variant
                        .payload
                        .iter()
                        .any(|payload| type_contains_non_comparable(program, payload, seen))
                })
            } else {
                false
            };
            seen.remove(name);
            result
        }
        _ => false,
    }
}

/// Does this type contain the poison value anywhere?
fn contains_error(ty: &Ty) -> bool {
    match ty {
        Ty::Error => true,
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            contains_error(inner)
        }
        Ty::Array(inner, _) => contains_error(inner),
        Ty::Map(key, value) | Ty::Result(key, value) => {
            contains_error(key) || contains_error(value)
        }
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
            params.iter().any(contains_error) || contains_error(ret)
        }
        Ty::Named(_, args) => args.iter().any(contains_error),
        _ => false,
    }
}

// ----------------------------------------------------------------- api types

fn gdiag(
    diagnostics: &mut Vec<(ModuleId, Diagnostic)>,
    id: ModuleId,
    src: &str,
    span: Span,
    message: String,
) {
    let loc = line_col_at(src, span.start);
    diagnostics.push((id, Diagnostic::error(message, span, loc.line, loc.col)));
}

fn check_ghost_rules(program: &Program, diagnostics: &mut Vec<(ModuleId, Diagnostic)>) {
    for module in &program.modules {
        let source = &module.source;
        // S6: assume only on private contracts and ghost spec helpers.
        for fn_info in &module.functions {
            if fn_info.is_api || fn_info.is_export {
                if let Some(ast::PackageItem::Fn(decl)) = module.ast.items.get(fn_info.ast_index) {
                    for clause in &decl.clauses {
                        if matches!(clause.kind, ast::ClauseKind::Assume) {
                            gdiag(diagnostics, module.id, source,
                                clause.span,
                                "`assume` is only allowed on private contracts and ghost `spec` helpers"
                                    .to_string(),
                            );
                        }
                    }
                }
            }
        }
        // S8: invariants only on api struct/enum declarations.
        for item in &module.ast.items {
            match item {
                ast::PackageItem::Struct(decl) if decl.invariant.is_some() && !decl.is_api => {
                    gdiag(
                        diagnostics,
                        module.id,
                        source,
                        decl.span,
                        "`invariant` is only allowed on `api struct` declarations".to_string(),
                    );
                }
                ast::PackageItem::Enum(decl) if decl.invariant.is_some() && !decl.is_api => {
                    gdiag(
                        diagnostics,
                        module.id,
                        source,
                        decl.span,
                        "`invariant` is only allowed on `api enum` declarations".to_string(),
                    );
                }
                _ => {}
            }
        }
        // S5: refined types (or types transitively containing one) rejected in
        // api parameter and api struct/enum field positions.
        for fn_info in &module.functions {
            if !fn_info.is_api {
                continue;
            }
            if let Some(ast::PackageItem::Fn(decl)) = module.ast.items.get(fn_info.ast_index) {
                for param in &decl.params {
                    if type_mentions_refined(program, module.id, &param.ty, &mut HashSet::new()) {
                        gdiag(diagnostics, module.id, source,
                            param.span,
                            "refined or invariant-bearing types are not allowed in `api` parameter position"
                                .to_string(),
                        );
                    }
                }
            }
        }
        for item in &module.ast.items {
            match item {
                ast::PackageItem::Struct(decl) if decl.is_api => {
                    for field in &decl.fields {
                        if type_mentions_refined(program, module.id, &field.ty, &mut HashSet::new())
                        {
                            gdiag(diagnostics, module.id, source,
                                field.span,
                                "refined or invariant-bearing types are not allowed in `api` struct fields"
                                    .to_string(),
                            );
                        }
                    }
                }
                ast::PackageItem::Enum(decl) if decl.is_api => {
                    for variant in &decl.variants {
                        for ty in &variant.payload {
                            if type_mentions_refined(program, module.id, ty, &mut HashSet::new()) {
                                gdiag(diagnostics, module.id, source,
                                    variant.span,
                                    "refined or invariant-bearing types are not allowed in `api` enum payloads"
                                        .to_string(),
                                );
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        // S7: verify.model limits shape and integer literal values.
        for item in &module.ast.items {
            if let ast::PackageItem::VerifyModel(model) = item {
                if let Some(limits) = &model.limits {
                    if !valid_limits_expr(limits) {
                        gdiag(diagnostics, module.id, source,
                            limits.span(),
                            "`limits` must be `Limits(max_states: <int>, max_depth: <int>)` with integer literals"
                                .to_string(),
                        );
                    }
                }
            }
        }
    }
}

fn type_mentions_refined(
    program: &Program,
    module_id: ModuleId,
    ty: &ast::Type,
    seen: &mut HashSet<(ModuleId, String)>,
) -> bool {
    if ty
        .args
        .iter()
        .any(|a| type_mentions_refined(program, module_id, a, seen))
    {
        return true;
    }
    let Some(last) = ty.path.last() else {
        return false;
    };
    let module = &program.modules[module_id];
    if ty.path.len() >= 2 {
        let qualifier = &ty.path[ty.path.len() - 2];
        if let Some(imp) = module.imports.iter().find(|imp| &imp.binding == qualifier) {
            return mentions_in_module(program, imp.module, last, seen, false);
        }
        return false;
    }
    mentions_in_module(program, module_id, last, seen, true)
}

fn mentions_in_module(
    program: &Program,
    module_id: ModuleId,
    name: &str,
    seen: &mut HashSet<(ModuleId, String)>,
    follow_all_imports: bool,
) -> bool {
    let Some(m) = program.modules.get(module_id) else {
        return false;
    };
    if !seen.insert((module_id, name.to_string())) {
        return false;
    }
    if m.refines.iter().any(|r| r.name == name) {
        return true;
    }
    if let Some(alias) = m.aliases.iter().find(|a| a.name == name) {
        if let Some(ast::PackageItem::Alias(decl)) = m.ast.items.get(alias.ast_index) {
            if type_mentions_refined(program, module_id, &decl.target, seen) {
                return true;
            }
        }
    }
    for item in &m.ast.items {
        match item {
            ast::PackageItem::Struct(d) if d.name == name => {
                if d.invariant.is_some() {
                    return true;
                }
                if d.fields
                    .iter()
                    .any(|f| type_mentions_refined(program, module_id, &f.ty, seen))
                {
                    return true;
                }
            }
            ast::PackageItem::Enum(d) if d.name == name => {
                if d.invariant.is_some() {
                    return true;
                }
                if d.variants.iter().any(|v| {
                    v.payload
                        .iter()
                        .any(|t| type_mentions_refined(program, module_id, t, seen))
                }) {
                    return true;
                }
            }
            _ => {}
        }
    }
    for imp in &m.imports {
        if !follow_all_imports && !imp.items.iter().any(|item| item.is_export) {
            continue;
        }
        for import_item in &imp.items {
            if import_item.binding == name
                && mentions_in_module(program, imp.module, &import_item.name, seen, false)
            {
                return true;
            }
        }
    }
    false
}

fn valid_limits_expr(expr: &ast::Expr) -> bool {
    match expr {
        ast::Expr::Call { callee, args, .. } => {
            let name = match &**callee {
                ast::Expr::Ident { name, .. } => Some(name.as_str()),
                _ => None,
            };
            if name != Some("Limits") {
                return false;
            }
            match args {
                ast::Args::Named(fields) => {
                    let mut seen = HashSet::new();
                    fields.iter().all(|f| {
                        (f.name == "max_states" || f.name == "max_depth")
                            && seen.insert(f.name.as_str())
                            && matches!(f.value, ast::Expr::Int { .. })
                    })
                }
                _ => false,
            }
        }
        // Accept a record-shaped struct literal if parsed as StructInit; not
        // required by the locked syntax, so reject with the diagnostic above.
        _ => false,
    }
}

/// Every plain `api` declaration must be expressible without the LT runtime:
/// scalars, `Option`/`Result` of api types, fixed-size arrays of them, and
/// non-generic api records/enums. Recursion is rejected because a by-value
/// layout would be infinite. `api abi` declarations are checked separately by
/// `check_abi_surface`, which has the stricter ABI-safe closure rules.
fn check_api_surface(program: &Program, diagnostics: &mut Vec<(ModuleId, Diagnostic)>) {
    let mut api_types: HashSet<TypeName> = HashSet::new();
    for module in &program.modules {
        for strukt in &module.structs {
            if strukt.is_api {
                api_types.insert(TypeName {
                    module: module.id,
                    name: strukt.name.clone(),
                });
            }
        }
        for enumeration in &module.enums {
            if enumeration.is_api {
                api_types.insert(TypeName {
                    module: module.id,
                    name: enumeration.name.clone(),
                });
            }
        }
    }

    for module in &program.modules {
        let source = &module.source;
        let mut api = ApiCheck {
            module_id: module.id,
            source,
            api_types: &api_types,
            prelude: program.prelude(),
            diagnostics,
        };
        for strukt in &module.structs {
            if !strukt.is_api || strukt.is_abi {
                continue;
            }
            for field in &strukt.fields {
                api.check(
                    &field.ty,
                    field.span,
                    &format!("field `{}` of `api struct {}`", field.name, strukt.name),
                );
            }
        }
        for enumeration in &module.enums {
            if !enumeration.is_api || enumeration.is_abi {
                continue;
            }
            for variant in &enumeration.variants {
                for payload in &variant.payload {
                    api.check(
                        payload,
                        variant.span,
                        &format!(
                            "variant `{}` of `api enum {}`",
                            variant.name, enumeration.name
                        ),
                    );
                }
            }
        }
        for function in &module.functions {
            if !function.is_api || function.is_abi {
                continue;
            }
            for (name, ty, span) in &function.params {
                api.check(
                    ty,
                    *span,
                    &format!("parameter `{name}` of `api {} :: ...`", function.name),
                );
            }
            if !matches!(function.ret, Ty::Unit) {
                api.check(
                    &function.ret,
                    function.span,
                    &format!("return type of `api {} :: ...`", function.name),
                );
            }
        }
    }

    let mut adjacency: HashMap<TypeName, Vec<TypeName>> = HashMap::new();
    for module in &program.modules {
        for strukt in &module.structs {
            if !strukt.is_api {
                continue;
            }
            let name = TypeName {
                module: module.id,
                name: strukt.name.clone(),
            };
            let mut edges = Vec::new();
            for field in &strukt.fields {
                collect_api_refs(&field.ty, &api_types, &mut edges);
            }
            adjacency.insert(name, edges);
        }
        for enumeration in &module.enums {
            if !enumeration.is_api {
                continue;
            }
            let name = TypeName {
                module: module.id,
                name: enumeration.name.clone(),
            };
            let mut edges = Vec::new();
            for variant in &enumeration.variants {
                for payload in &variant.payload {
                    collect_api_refs(payload, &api_types, &mut edges);
                }
            }
            adjacency.insert(name, edges);
        }
    }

    let mut state: HashMap<TypeName, u8> = HashMap::new();
    let mut cyclic: HashSet<TypeName> = HashSet::new();
    for name in adjacency.keys() {
        let mut stack = Vec::new();
        visit_api_graph(name, &adjacency, &mut state, &mut stack, &mut cyclic);
    }
    let mut cyclic_nodes: Vec<TypeName> = cyclic.into_iter().collect();
    cyclic_nodes.sort_by_key(|name| match api_type_span(program, name) {
        Some((module_id, span)) => (module_id, span.start, name.name.clone()),
        None => (usize::MAX, usize::MAX, name.name.clone()),
    });
    for cyclic in cyclic_nodes {
        if let Some((module_id, span)) = api_type_span(program, &cyclic) {
            let loc = line_col_at(&program.modules[module_id].source, span.start);
            diagnostics.push((
                module_id,
                Diagnostic::error(
                    format!(
                        "`api` type `{}` is recursive; a by-value layout would be infinite (recursion needs a pointer, which is not runtime-free)",
                        cyclic.name
                    ),
                    span,
                    loc.line,
                    loc.col,
                ),
            ));
        }
    }
}

struct ApiCheck<'a, 'b> {
    module_id: ModuleId,
    source: &'a str,
    api_types: &'a HashSet<TypeName>,
    prelude: Option<ModuleId>,
    diagnostics: &'b mut Vec<(ModuleId, Diagnostic)>,
}

impl ApiCheck<'_, '_> {
    fn diag(&mut self, span: Span, message: String) {
        let loc = line_col_at(self.source, span.start);
        self.diagnostics.push((
            self.module_id,
            Diagnostic::error(message, span, loc.line, loc.col),
        ));
    }

    fn check(&mut self, ty: &Ty, span: Span, where_: &str) {
        match ty {
            Ty::Int
            | Ty::Fixed(_)
            | Ty::Decimal
            | Ty::DecimalFixed { .. }
            | Ty::JsonNumber
            | Ty::Bool
            | Ty::Str
            | Ty::Text(_)
            | Ty::Bytes
            | Ty::Unit
            | Ty::Error => {}
            Ty::Handle(_) => {}
            Ty::Array(inner, _) => self.check(inner, span, where_),
            Ty::Result(ok, err) => {
                self.check(ok, span, where_);
                self.check(err, span, where_);
            }
            Ty::Named(name, args) => {
                if TypeName::is_builtin_enum(name)
                    || self.api_types.contains(name)
                    || self.prelude == Some(name.module)
                {
                    for arg in args {
                        self.check(arg, span, where_);
                    }
                    return;
                }
                let described = ty.to_string();
                self.diag(
                    span,
                    format!(
                        "{where_} uses `{described}`, which is not an `api` type; mark its declaration `api` or keep it out of the contract"
                    ),
                );
            }
            Ty::List(inner) | Ty::Set(inner) | Ty::Dict(inner) | Ty::Option(inner) => {
                self.check(inner, span, where_);
            }
            Ty::Map(key, value) => {
                self.check(key, span, where_);
                self.check(value, span, where_);
            }
            Ty::Fn(params, ret) => {
                for param in params {
                    self.check(param, span, where_);
                }
                self.check(ret, span, where_);
            }
            Ty::FnPtr(params, ret) => {
                for param in params {
                    self.check(param, span, where_);
                }
                self.check(ret, span, where_);
            }
            Ty::Generic(_) | Ty::Var(_) => {}
        }
    }
}

fn collect_api_refs(ty: &Ty, api_types: &HashSet<TypeName>, out: &mut Vec<TypeName>) {
    match ty {
        Ty::Named(name, args) => {
            if api_types.contains(name) {
                out.push(name.clone());
            }
            for arg in args {
                collect_api_refs(arg, api_types, out);
            }
        }
        Ty::Array(inner, _)
        | Ty::Option(inner)
        | Ty::List(inner)
        | Ty::Set(inner)
        | Ty::Dict(inner) => collect_api_refs(inner, api_types, out),
        Ty::Map(key, value) | Ty::Result(key, value) => {
            collect_api_refs(key, api_types, out);
            collect_api_refs(value, api_types, out);
        }
        _ => {}
    }
}

/// Depth-first search with three colours. Nodes on a cycle are inserted into
/// `cyclic`; every node is finalised on unwind so later callers never see a
/// stale gray state from an earlier cycle.
fn visit_api_graph(
    name: &TypeName,
    adjacency: &HashMap<TypeName, Vec<TypeName>>,
    state: &mut HashMap<TypeName, u8>,
    stack: &mut Vec<TypeName>,
    cyclic: &mut HashSet<TypeName>,
) {
    match state.get(name).copied().unwrap_or(0) {
        1 => {
            if let Some(position) = stack.iter().position(|node| node == name) {
                for node in &stack[position..] {
                    cyclic.insert(node.clone());
                }
            }
            return;
        }
        2 => return,
        _ => {}
    }
    state.insert(name.clone(), 1);
    stack.push(name.clone());
    if let Some(edges) = adjacency.get(name) {
        for edge in edges {
            visit_api_graph(edge, adjacency, state, stack, cyclic);
        }
    }
    stack.pop();
    state.insert(name.clone(), 2);
}

fn api_type_span(program: &Program, name: &TypeName) -> Option<(ModuleId, Span)> {
    let module = program.modules.get(name.module)?;
    if let Some(strukt) = module.structs.iter().find(|decl| decl.name == name.name) {
        return Some((module.id, strukt.span));
    }
    module
        .enums
        .iter()
        .find(|decl| decl.name == name.name)
        .map(|decl| (module.id, decl.span))
}

// ----------------------------------------------------------------- abi types

/// `api abi` is the nominal, opt-in ABI-safe surface. Every declaration marked
/// `api abi` must be non-generic, and every type reachable from its fields,
/// enum payloads, and procedure signature must itself be ABI-safe: fixed-width
/// scalars, text/bytes/JSON/decimal values, fixed arrays, `Option`/`Result`,
/// thin function pointers, builtin enums, and `api abi` named types/handles.
/// Collections and closures are outside C ABI v1.
fn check_abi_surface(program: &Program, diagnostics: &mut Vec<(ModuleId, Diagnostic)>) {
    for module in &program.modules {
        let mut abi = AbiCheck {
            program,
            module_id: module.id,
            source: &module.source,
            diagnostics,
        };
        for strukt in &module.structs {
            if !strukt.is_abi {
                continue;
            }
            if !strukt.generics.is_empty() {
                abi.reject(
                    strukt.span,
                    format!(
                        "`api abi` struct `{}` cannot be generic; declare `{}` without type parameters (generic declarations are not ABI-safe)",
                        strukt.name, strukt.name
                    ),
                );
                continue;
            }
            for field in &strukt.fields {
                abi.check(
                    &field.ty,
                    field.span,
                    &format!("field `{}` of `api abi struct {}`", field.name, strukt.name),
                );
            }
        }
        for enumeration in &module.enums {
            if !enumeration.is_abi {
                continue;
            }
            if !enumeration.generics.is_empty() {
                abi.reject(
                    enumeration.span,
                    format!(
                        "`api abi` enum `{}` cannot be generic; declare `{}` without type parameters (generic declarations are not ABI-safe)",
                        enumeration.name, enumeration.name
                    ),
                );
                continue;
            }
            for variant in &enumeration.variants {
                for payload in &variant.payload {
                    abi.check(
                        payload,
                        variant.span,
                        &format!(
                            "variant `{}` of `api abi enum {}`",
                            variant.name, enumeration.name
                        ),
                    );
                }
            }
        }
        for function in &module.functions {
            if !function.is_abi {
                continue;
            }
            if function.boundary.is_some() {
                abi.reject(
                    function.span,
                    format!(
                        "`api abi` procedure `{}` cannot use `api(convert)`/`api(trap)`; `api abi` procedures are always strict",
                        function.name
                    ),
                );
            }
            if !function.generics.is_empty() {
                abi.reject(
                    function.span,
                    format!(
                        "`api abi` procedure `{}` cannot be generic; declare `{}` without type parameters (generic declarations are not ABI-safe)",
                        function.name, function.name
                    ),
                );
                continue;
            }
            for (name, ty, span) in &function.params {
                abi.check(
                    ty,
                    *span,
                    &format!("parameter `{name}` of `api abi {} :: ...`", function.name),
                );
            }
            if !matches!(function.ret, Ty::Unit) {
                abi.check(
                    &function.ret,
                    function.span,
                    &format!("return type of `api abi {} :: ...`", function.name),
                );
            }
        }
    }
}

struct AbiCheck<'a, 'b> {
    program: &'a Program,
    module_id: ModuleId,
    source: &'a str,
    diagnostics: &'b mut Vec<(ModuleId, Diagnostic)>,
}

impl AbiCheck<'_, '_> {
    fn reject(&mut self, span: Span, message: String) {
        let loc = line_col_at(self.source, span.start);
        self.diagnostics.push((
            self.module_id,
            Diagnostic::error(message, span, loc.line, loc.col),
        ));
    }

    fn check(&mut self, ty: &Ty, span: Span, where_: &str) {
        match ty {
            Ty::Fixed(_)
            | Ty::Bool
            | Ty::DecimalFixed { .. }
            | Ty::JsonNumber
            | Ty::Text(_)
            | Ty::Bytes
            | Ty::Unit
            | Ty::Error => {}
            Ty::Int => self.reject(
                span,
                format!(
                    "{where_}: `Int` is native-only and not ABI-safe; use a fixed-width integer (`I8`..`U128`)"
                ),
            ),
            Ty::Decimal => self.reject(
                span,
                format!(
                    "{where_}: `Decimal` is native-only and not ABI-safe; use `Decimal<S, W>`"
                ),
            ),
            Ty::Str => self.reject(
                span,
                format!(
                    "{where_}: `Str` is native-only and not ABI-safe; use `Utf8` or `Ascii`"
                ),
            ),
            Ty::List(_) | Ty::Map(_, _) | Ty::Dict(_) | Ty::Set(_) => {
                let described = ty.to_string();
                self.reject(
                    span,
                    format!(
                        "{where_}: `{described}` is native-only and not ABI-safe (collections are outside C ABI v1)"
                    ),
                );
            }
            Ty::Fn(_, _) => {
                let described = ty.to_string();
                self.reject(
                    span,
                    format!(
                        "{where_}: `{described}` is native-only and not ABI-safe (closures capture a runtime environment; only thin `(A, ...) -> R` function pointers cross C ABI v1)"
                    ),
                );
            }
            Ty::Option(inner) | Ty::Array(inner, _) => self.check(inner, span, where_),
            Ty::Result(ok, err) => {
                self.check(ok, span, where_);
                self.check(err, span, where_);
            }
            Ty::FnPtr(params, ret) => {
                for param in params {
                    self.check(param, span, where_);
                }
                self.check(ret, span, where_);
            }
            Ty::Named(name, args) => self.check_named(ty, name, args, span, where_),
            Ty::Handle(name) => {
                if self
                    .program
                    .handle_of(name)
                    .is_some_and(|handle| handle.is_abi)
                {
                    return;
                }
                if self.program.handle_of(name).is_some() {
                    self.reject(
                        span,
                        format!(
                            "{where_}: `{}` is an `api` handle but not ABI-safe; declare it `api abi {} :: handle`",
                            name.name, name.name
                        ),
                    );
                } else {
                    self.reject(
                        span,
                        format!(
                            "{where_}: `{}` is not an `api abi` handle",
                            name.name
                        ),
                    );
                }
            }
            Ty::Generic(name) => self.reject(
                span,
                format!(
                    "{where_}: `{name}` is a generic type parameter, which is not ABI-safe (generic declarations cannot be `api abi`)"
                ),
            ),
            Ty::Var(_) => self.reject(
                span,
                format!(
                    "{where_}: `{ty}` is an unresolved type, which is not ABI-safe"
                ),
            ),
        }
    }

    fn check_named(&mut self, ty: &Ty, name: &TypeName, args: &[Ty], span: Span, where_: &str) {
        if TypeName::is_builtin_enum(name)
            || (self.program.prelude() == Some(name.module) && builtin_enum(&name.name).is_some())
        {
            return;
        }
        let described = ty.to_string();
        if let Some(strukt) = self.program.struct_of(name) {
            if !strukt.is_api {
                self.reject(
                    span,
                    format!(
                        "{where_}: `{described}` is not an `api abi` type; declare `api abi {} :: struct` if it belongs in the ABI",
                        name.name
                    ),
                );
            } else if !strukt.is_abi {
                self.reject(
                    span,
                    format!(
                        "{where_}: `{described}` is an `api` type but not ABI-safe; declare it `api abi`"
                    ),
                );
            } else if !args.is_empty() {
                self.reject(
                    span,
                    format!(
                        "{where_}: `{described}` uses generic arguments, which are not ABI-safe (generic declarations cannot be `api abi`)"
                    ),
                );
            }
            return;
        }
        if let Some(enumer) = self.program.enum_of(name) {
            if !enumer.is_api {
                self.reject(
                    span,
                    format!(
                        "{where_}: `{described}` is not an `api abi` type; declare `api abi {} :: enum` if it belongs in the ABI",
                        name.name
                    ),
                );
            } else if !enumer.is_abi {
                self.reject(
                    span,
                    format!(
                        "{where_}: `{described}` is an `api` type but not ABI-safe; declare it `api abi`"
                    ),
                );
            } else if !args.is_empty() {
                self.reject(
                    span,
                    format!(
                        "{where_}: `{described}` uses generic arguments, which are not ABI-safe (generic declarations cannot be `api abi`)"
                    ),
                );
            }
            return;
        }
        self.reject(
            span,
            format!("{where_}: `{described}` is not an `api abi` type"),
        );
    }
}

/// Function types are values, not data: they cannot be stored in a struct, an
/// enum payload, or a collection (which would break derived `Eq`/`Ord`).
fn check_function_placements(program: &Program, diagnostics: &mut Vec<(ModuleId, Diagnostic)>) {
    for module in &program.modules {
        for strukt in &module.structs {
            for field in &strukt.fields {
                if contains_function(&field.ty) {
                    let loc = line_col_at(&module.source, field.span.start);
                    diagnostics.push((
                        module.id,
                        Diagnostic::error(
                            format!(
                                "field `{}` cannot hold a function; keep it in a parameter or a local",
                                field.name
                            ),
                            field.span,
                            loc.line,
                            loc.col,
                        ),
                    ));
                }
            }
        }
        for enumeration in &module.enums {
            for variant in &enumeration.variants {
                if variant.payload.iter().any(contains_function) {
                    let loc = line_col_at(&module.source, variant.span.start);
                    diagnostics.push((
                        module.id,
                        Diagnostic::error(
                            format!(
                                "variant `{}` cannot carry a function; keep it in a parameter or a local",
                                variant.name
                            ),
                            variant.span,
                            loc.line,
                            loc.col,
                        ),
                    ));
                }
            }
        }
    }
}

fn diag(diagnostics: &mut Vec<Diagnostic>, src: &str, span: Span, message: String) {
    let loc = line_col_at(src, span.start);
    diagnostics.push(Diagnostic::error(message, span, loc.line, loc.col));
}

// ------------------------------------------------------------------- naming

fn is_pascal_case(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_uppercase() => {}
        _ => return false,
    }
    name.chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// Type alias names must be `PascalCase` with at least one lowercase letter so
/// `Name :: Type` cannot be confused with an `UPPER_SNAKE_CASE` binding whose
/// initializer is a bare identifier.
fn is_type_alias_name(name: &str) -> bool {
    is_pascal_case(name) && name.chars().any(|ch| ch.is_ascii_lowercase())
}

fn is_snake_case(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

fn is_lowercase_snake(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

fn is_upper_snake_case(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_uppercase() => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_')
}

/// Casefolded, underscore-less key used for package-scope uniqueness.
/// `MAX_AMOUNT`, `MaxAmount`, and `Max_Amount` all map to `maxamount`.
pub(crate) fn collision_key(name: &str) -> String {
    name.chars()
        .filter(|ch| *ch != '_')
        .flat_map(|ch| ch.to_lowercase())
        .collect()
}

fn is_reserved_builtin_type_name(name: &str) -> bool {
    FixedInt::from_name(name).is_some()
        || TextType::from_name(name).is_some()
        || matches!(
            name,
            "Bool" | "Bytes" | "Decimal" | "NumError" | "Option" | "Result" | "Pair"
        )
}

fn check_type_name(
    diagnostics: &mut Vec<Diagnostic>,
    source: &str,
    span: Span,
    name: &str,
    kind: &str,
    is_prelude: bool,
) {
    if !is_prelude
        && is_reserved_builtin_type_name(name)
        && matches!(
            kind,
            "struct" | "enum" | "handle" | "refined type" | "type alias"
        )
    {
        diag(
            diagnostics,
            source,
            span,
            format!(
                "`{name}` is a reserved built-in type name; `{kind} {name}` cannot be declared"
            ),
        );
    }
    if !is_pascal_case(name) {
        diag(
            diagnostics,
            source,
            span,
            format!("{kind} `{name}` must be `PascalCase`"),
        );
    }
}

fn check_reserved_generics(
    diagnostics: &mut Vec<Diagnostic>,
    source: &str,
    span: Span,
    generics: &[String],
) {
    let mut seen = HashSet::new();
    for generic in generics {
        if !seen.insert(generic) {
            diag(
                diagnostics,
                source,
                span,
                format!("duplicate type parameter `{generic}`"),
            );
        }
        if is_reserved_builtin_type_name(generic) {
            diag(
                diagnostics,
                source,
                span,
                format!(
                    "`{generic}` is a reserved built-in type name and cannot be a type parameter"
                ),
            );
        }
        if !is_pascal_case(generic) {
            diag(
                diagnostics,
                source,
                span,
                format!("type parameter `{generic}` must be `PascalCase`"),
            );
        }
    }
}

fn check_value_name(
    diagnostics: &mut Vec<Diagnostic>,
    source: &str,
    span: Span,
    name: &str,
    kind: &str,
) {
    if !is_snake_case(name) {
        diag(
            diagnostics,
            source,
            span,
            format!("{kind} `{name}` must be `snake_case`"),
        );
    }
}

fn check_binding_name(diagnostics: &mut Vec<Diagnostic>, source: &str, span: Span, name: &str) {
    if !is_upper_snake_case(name) {
        diag(
            diagnostics,
            source,
            span,
            format!("binding `{name}` must be `UPPER_SNAKE_CASE`"),
        );
    }
}

// -------------------------------------------------------------- declarations

struct ReservedName {
    description: String,
    derived: bool,
}

fn reserve_primary_name(
    taken: &mut HashMap<String, ReservedName>,
    diagnostics: &mut Vec<Diagnostic>,
    source: &str,
    span: Span,
    name: &str,
    description: String,
) -> bool {
    let key = collision_key(name);
    if let Some(existing) = taken.get(&key) {
        let message = if existing.derived {
            format!(
                "`{name}` is declared more than once in this package: {description} collides with {}",
                existing.description
            )
        } else {
            format!("`{name}` is declared more than once in this package")
        };
        diag(diagnostics, source, span, message);
        false
    } else {
        taken.insert(
            key,
            ReservedName {
                description,
                derived: false,
            },
        );
        true
    }
}

fn reserve_derived_name(
    taken: &mut HashMap<String, ReservedName>,
    diagnostics: &mut Vec<Diagnostic>,
    source: &str,
    span: Span,
    derived_name: &str,
    description: String,
) -> bool {
    let key = collision_key(derived_name);
    if let Some(existing) = taken.get(&key) {
        diag(
            diagnostics,
            source,
            span,
            format!(
                "`{derived_name}` is declared more than once in this package: {description} collides with {}",
                existing.description
            ),
        );
        false
    } else {
        taken.insert(
            key,
            ReservedName {
                description,
                derived: true,
            },
        );
        true
    }
}

fn collect_declarations(program: &mut Program, diagnostics: &mut Vec<(ModuleId, Diagnostic)>) {
    for module_id in 0..program.modules.len() {
        let mut structs: Vec<StructInfo> = Vec::new();
        let mut enums: Vec<EnumInfo> = Vec::new();
        let mut handles: Vec<HandleInfo> = Vec::new();
        let mut functions: Vec<FnInfo> = Vec::new();
        let mut ghost_functions: Vec<FnInfo> = Vec::new();
        let mut bindings: Vec<BindingInfo> = Vec::new();
        let mut tests: Vec<TestInfo> = Vec::new();
        let mut refines: Vec<RefineInfo> = Vec::new();
        let mut aliases: Vec<AliasInfo> = Vec::new();
        let mut models: Vec<ModelInfo> = Vec::new();
        let mut local = Vec::new();
        // One namespace per package, casefolded with underscores removed
        // because host target names can collide across case/underscore styles.
        let mut taken: HashMap<String, ReservedName> = HashMap::new();

        {
            let module = &program.modules[module_id];
            let source = &module.source;
            let is_prelude = module.path.to_str() == Some(crate::loader::PRELUDE_PATH);

            if !is_lowercase_snake(&module.name) {
                diag(
                    &mut local,
                    source,
                    module.ast.span,
                    format!(
                        "package name `{}` must be `snake_case` (lowercase, digits, `_`)",
                        module.name
                    ),
                );
            }

            for (index, item) in module.ast.items.iter().enumerate() {
                // Ghost declarations and specification metadata are erased
                // before HIR lowering, but their names still occupy this
                // package's namespace and their expressions are type-checked.
                let (name, span, description): (&str, Span, String) = match item {
                    ast::PackageItem::Struct(decl) => {
                        (&decl.name, decl.span, format!("struct `{}`", decl.name))
                    }
                    ast::PackageItem::Enum(decl) => {
                        (&decl.name, decl.span, format!("enum `{}`", decl.name))
                    }
                    ast::PackageItem::Handle(decl) => {
                        (&decl.name, decl.span, format!("handle `{}`", decl.name))
                    }
                    ast::PackageItem::Fn(decl) if decl.ghost => (
                        &decl.name,
                        decl.span,
                        format!("specification helper `{}`", decl.name),
                    ),
                    ast::PackageItem::Fn(decl) => {
                        (&decl.name, decl.span, format!("function `{}`", decl.name))
                    }
                    ast::PackageItem::Binding(decl) => {
                        (&decl.name, decl.span, format!("binding `{}`", decl.name))
                    }
                    ast::PackageItem::Test(decl) => {
                        (&decl.name, decl.span, format!("test `{}`", decl.name))
                    }
                    ast::PackageItem::Refine(decl) => (
                        &decl.name,
                        decl.span,
                        format!("refined type `{}`", decl.name),
                    ),
                    ast::PackageItem::Alias(decl) => {
                        (&decl.name, decl.span, format!("type alias `{}`", decl.name))
                    }
                    ast::PackageItem::VerifyModel(decl) => {
                        (&decl.name, decl.span, format!("model `{}`", decl.name))
                    }
                };
                if !reserve_primary_name(&mut taken, &mut local, source, span, name, description) {
                    continue;
                }
                match item {
                    ast::PackageItem::Struct(decl) => {
                        check_type_name(
                            &mut local, source, decl.span, &decl.name, "struct", is_prelude,
                        );
                        structs.push(StructInfo {
                            name: decl.name.clone(),
                            is_export: decl.is_export,
                            is_api: decl.is_api,
                            is_abi: decl.is_abi,
                            generics: decl.generics.clone(),
                            fields: Vec::new(),
                            span: decl.span,
                            ast_index: index,
                        });
                        if decl.invariant.is_some() {
                            let derived = runtime_check_name(&decl.name);
                            reserve_derived_name(
                                &mut taken,
                                &mut local,
                                source,
                                decl.span,
                                &derived,
                                format!(
                                    "invariant struct `{}` (generated check `{derived}`)",
                                    decl.name
                                ),
                            );
                        }
                    }
                    ast::PackageItem::Enum(decl) => {
                        check_type_name(
                            &mut local, source, decl.span, &decl.name, "enum", is_prelude,
                        );
                        let package_label = module.name.rsplit('/').next().unwrap_or(&module.name);
                        for variant in &decl.variants {
                            let derived = format!("{}_{}", decl.name, variant.name);
                            reserve_derived_name(
                                &mut taken,
                                &mut local,
                                source,
                                variant.span,
                                &derived,
                                format!(
                                    "enum variant `{}.{}` (derived target `{derived}`)",
                                    decl.name, variant.name
                                ),
                            );
                            if decl.is_export && !decl.is_api {
                                let prefixed =
                                    format!("Lt_{package_label}{}{}", decl.name, variant.name);
                                reserve_derived_name(
                                    &mut taken,
                                    &mut local,
                                    source,
                                    variant.span,
                                    &prefixed,
                                    format!(
                                        "enum variant `{}.{}` (derived Go export target `{prefixed}`)",
                                        decl.name, variant.name
                                    ),
                                );
                            }
                        }
                        enums.push(EnumInfo {
                            name: decl.name.clone(),
                            is_export: decl.is_export,
                            is_api: decl.is_api,
                            is_abi: decl.is_abi,
                            generics: decl.generics.clone(),
                            variants: Vec::new(),
                            span: decl.span,
                            ast_index: index,
                        });
                        if decl.invariant.is_some() {
                            let derived = runtime_check_name(&decl.name);
                            reserve_derived_name(
                                &mut taken,
                                &mut local,
                                source,
                                decl.span,
                                &derived,
                                format!(
                                    "invariant enum `{}` (generated check `{derived}`)",
                                    decl.name
                                ),
                            );
                        }
                    }
                    ast::PackageItem::Handle(decl) => {
                        check_type_name(
                            &mut local, source, decl.span, &decl.name, "handle", is_prelude,
                        );
                        handles.push(HandleInfo {
                            name: decl.name.clone(),
                            is_export: decl.is_export,
                            is_abi: decl.is_abi,
                            span: decl.span,
                            ast_index: index,
                        });
                    }
                    ast::PackageItem::Fn(decl) => {
                        if decl.ghost {
                            check_value_name(
                                &mut local,
                                source,
                                decl.span,
                                &decl.name,
                                "specification helper",
                            );
                            ghost_functions.push(FnInfo {
                                name: decl.name.clone(),
                                is_export: decl.is_export,
                                is_api: decl.is_api,
                                is_abi: decl.is_abi,
                                boundary: None,
                                generics: decl.generics.clone(),
                                params: Vec::new(),
                                ret: Ty::Error,
                                span: decl.span,
                                ast_index: index,
                            });
                        } else {
                            check_value_name(&mut local, source, decl.span, &decl.name, "function");
                            functions.push(FnInfo {
                                name: decl.name.clone(),
                                is_export: decl.is_export,
                                is_api: decl.is_api,
                                is_abi: decl.is_abi,
                                boundary: decl.boundary.map(|mode| match mode {
                                    ast::ApiBoundary::Convert => crate::BoundaryMode::Convert,
                                    ast::ApiBoundary::Trap => crate::BoundaryMode::Trap,
                                }),
                                generics: decl.generics.clone(),
                                params: Vec::new(),
                                ret: Ty::Error,
                                span: decl.span,
                                ast_index: index,
                            });
                        }
                    }
                    ast::PackageItem::Binding(decl) => {
                        check_binding_name(&mut local, source, decl.span, &decl.name);
                        bindings.push(BindingInfo {
                            name: decl.name.clone(),
                            is_export: decl.is_export,
                            ty: Ty::Error,
                            span: decl.span,
                            ast_index: index,
                        });
                    }
                    ast::PackageItem::Test(decl) => {
                        check_value_name(&mut local, source, decl.span, &decl.name, "test");
                        let derived = format!("test_{}", decl.name);
                        reserve_derived_name(
                            &mut taken,
                            &mut local,
                            source,
                            decl.span,
                            &derived,
                            format!("test `{}` (derived target `{derived}`)", decl.name),
                        );
                        tests.push(TestInfo {
                            title: decl.name.clone(),
                            span: decl.span,
                            ast_index: index,
                        });
                    }
                    ast::PackageItem::Refine(decl) => {
                        check_type_name(
                            &mut local,
                            source,
                            decl.span,
                            &decl.name,
                            "refined type",
                            is_prelude,
                        );
                        refines.push(RefineInfo {
                            name: decl.name.clone(),
                            is_export: decl.is_export,
                            is_api: decl.is_api,
                            base: Ty::Error,
                            span: decl.span,
                            ast_index: index,
                        });
                        let derived = runtime_check_name(&decl.name);
                        reserve_derived_name(
                            &mut taken,
                            &mut local,
                            source,
                            decl.span,
                            &derived,
                            format!("refined type `{}` (generated check `{derived}`)", decl.name),
                        );
                    }
                    ast::PackageItem::Alias(decl) => {
                        check_type_name(
                            &mut local,
                            source,
                            decl.span,
                            &decl.name,
                            "type alias",
                            is_prelude,
                        );
                        if is_pascal_case(&decl.name) && !is_type_alias_name(&decl.name) {
                            diag(
                                &mut local,
                                source,
                                decl.span,
                                format!(
                                    "type alias `{}` must be `PascalCase` with at least one lowercase letter (e.g. `Url`); uppercase-only names are reserved for `UPPER_SNAKE_CASE` bindings",
                                    decl.name
                                ),
                            );
                        }
                        check_reserved_generics(&mut local, source, decl.span, &decl.generics);
                        aliases.push(AliasInfo {
                            name: decl.name.clone(),
                            is_export: decl.is_export,
                            generics: decl.generics.clone(),
                            span: decl.span,
                            ast_index: index,
                        });
                    }
                    ast::PackageItem::VerifyModel(decl) => {
                        check_value_name(&mut local, source, decl.span, &decl.name, "model");
                        models.push(ModelInfo {
                            name: decl.name.clone(),
                            is_export: decl.is_export,
                            is_api: decl.is_api,
                            state: Ty::Error,
                            action: Ty::Error,
                            span: decl.span,
                            ast_index: index,
                        });
                    }
                }
            }
        }

        diagnostics.extend(local.into_iter().map(|d| (module_id, d)));
        program.modules[module_id].structs = structs;
        program.modules[module_id].enums = enums;
        program.modules[module_id].handles = handles;
        program.modules[module_id].functions = functions;
        program.modules[module_id].ghost_functions = ghost_functions;
        program.modules[module_id].bindings = bindings;
        program.modules[module_id].tests = tests;
        program.modules[module_id].refines = refines;
        program.modules[module_id].aliases = aliases;
        program.modules[module_id].models = models;
    }
}

/// Native packages are interface-only: no LT bodies, initializers, tests, or
/// generic procedures/bindings. The parser rejects these too; the checker
/// enforces the same rules for programs assembled from a parsed AST.
fn check_native_items(program: &Program, diagnostics: &mut Vec<(ModuleId, Diagnostic)>) {
    for module in &program.modules {
        if !module.is_native {
            continue;
        }
        let source = &module.source;
        let module_id = module.id;
        let mut push = |span: Span, message: String| {
            let loc = line_col_at(source, span.start);
            diagnostics.push((
                module_id,
                Diagnostic::error(message, span, loc.line, loc.col),
            ));
        };
        for item in &module.ast.items {
            match item {
                ast::PackageItem::Fn(decl) => {
                    if decl.is_abi {
                        push(
                            decl.span,
                            format!(
                                "`api abi` is not supported in a `native` package: `{}` (v1 supports ordinary packages only)",
                                decl.name
                            ),
                        );
                    }
                    if let Some(body) = &decl.body {
                        push(
                            body.span,
                            "a procedure in a native package cannot have a body; declare only its signature"
                                .to_string(),
                        );
                    }
                    if !decl.generics.is_empty() {
                        push(
                            decl.span,
                            format!(
                                "generic parameters are not allowed on native procedure `{}`",
                                decl.name
                            ),
                        );
                    }
                }
                ast::PackageItem::Binding(decl) => {
                    if let Some(value) = &decl.value {
                        push(
                            value.span(),
                            format!(
                                "a binding in a native package cannot have an initializer: `{}`",
                                decl.name
                            ),
                        );
                    }
                    if decl.ty.is_none() {
                        push(
                            decl.span,
                            format!(
                                "a binding in a native package must have an explicit type: `{}: Type`",
                                decl.name
                            ),
                        );
                    }
                }
                ast::PackageItem::Test(decl) => {
                    push(
                        decl.span,
                        "`test` declarations are not allowed in a native package".to_string(),
                    );
                }
                ast::PackageItem::Struct(decl) => {
                    if decl.is_abi {
                        push(
                            decl.span,
                            format!(
                                "`api abi` is not supported in a `native` package: `{}` (v1 supports ordinary packages only)",
                                decl.name
                            ),
                        );
                    }
                }
                ast::PackageItem::Enum(decl) => {
                    if decl.is_abi {
                        push(
                            decl.span,
                            format!(
                                "`api abi` is not supported in a `native` package: `{}` (v1 supports ordinary packages only)",
                                decl.name
                            ),
                        );
                    }
                }
                ast::PackageItem::Handle(decl) => {
                    if decl.is_abi {
                        push(
                            decl.span,
                            format!(
                                "`api abi` is not supported in a `native` package: `{}` (v1 supports ordinary packages only)",
                                decl.name
                            ),
                        );
                    }
                }
                ast::PackageItem::Refine(_)
                | ast::PackageItem::Alias(_)
                | ast::PackageItem::VerifyModel(_) => {}
            }
        }
    }
}

/// A receiver `to_string` override on a non-generic type must not declare type
/// parameters. Specialized overrides on generic types remain valid in shared
/// semantics; targets with different representation rules handle them there.
fn check_display_overrides(program: &Program, diagnostics: &mut Vec<(ModuleId, Diagnostic)>) {
    for module in &program.modules {
        let source = &module.source;
        for function in &module.functions {
            if function.name != "to_string" || function.params.len() != 1 {
                continue;
            }
            let (_, param_ty, span) = &function.params[0];
            let Ty::Named(owner, args) = param_ty else {
                continue;
            };
            if owner.module != module.id {
                continue;
            }
            let generics = module
                .structs
                .iter()
                .find(|decl| decl.name == owner.name)
                .map(|decl| &decl.generics)
                .or_else(|| {
                    module
                        .enums
                        .iter()
                        .find(|decl| decl.name == owner.name)
                        .map(|decl| &decl.generics)
                });
            let Some(generics) = generics else {
                continue;
            };
            if generics.is_empty() {
                if !args.is_empty() || !function.generics.is_empty() {
                    let loc = line_col_at(source, span.start);
                    diagnostics.push((
                        module.id,
                        Diagnostic::error(
                            format!(
                                "`to_string` override for non-generic type `{}` must not declare type parameters",
                                owner.name
                            ),
                            *span,
                            loc.line,
                            loc.col,
                        ),
                    ));
                }
                continue;
            }
        }
    }
}

fn resolve_declarations(
    program: &mut Program,
    diagnostics: &mut Vec<(ModuleId, Diagnostic)>,
    refs: &mut Refs,
) {
    // Validate every type alias target (and catch recursive aliases) before
    // resolving signatures, so an unused bad alias still reports a diagnostic.
    for module_id in 0..program.modules.len() {
        let mut local = Vec::new();
        {
            let module = &program.modules[module_id];
            for alias_info in &module.aliases {
                let ast::PackageItem::Alias(decl) = &module.ast.items[alias_info.ast_index] else {
                    continue;
                };
                let mut stack = vec![(module_id, alias_info.name.clone())];
                let _ = resolve_type_inner(
                    program,
                    module_id,
                    &decl.generics,
                    &decl.target,
                    false,
                    false,
                    &mut local,
                    refs,
                    &mut stack,
                );
            }
        }
        diagnostics.extend(local.into_iter().map(|d| (module_id, d)));
    }

    // Resolve every refinement base first so signatures in any module can
    // name a refined type and see its erased base type.
    for module_id in 0..program.modules.len() {
        let mut resolved_refines = Vec::new();
        let mut local = Vec::new();
        {
            let module = &program.modules[module_id];
            let source = &module.source;
            for refine_info in &module.refines {
                let ast::PackageItem::Refine(decl) = &module.ast.items[refine_info.ast_index]
                else {
                    continue;
                };
                let syntactically_allowed = is_allowed_refine_base_ast(&decl.base);
                let base = resolve_type(
                    program,
                    module_id,
                    &[],
                    &decl.base,
                    refine_info.is_api,
                    false,
                    &mut local,
                    refs,
                );
                let allowed = syntactically_allowed && is_allowed_refine_base_ty(&base);
                if !allowed {
                    // `resolve_type` already reported an unknown type; avoid a
                    // second refinement-specific diagnostic for that case.
                    let known =
                        !base.is_error() || type_reference_known(program, module_id, &decl.base);
                    if known {
                        let shown = if base.is_error() {
                            decl.base.name()
                        } else {
                            base.to_string()
                        };
                        diag(
                            &mut local,
                            source,
                            decl.base.span,
                            format!(
                                "refine base `{shown}` is not allowed for `{}`; allowed bases are fixed-width integers (`U8`..`I64`, `U128`, `I128`), `Utf8`, `Ascii`, and `Bytes`",
                                decl.name
                            ),
                        );
                    }
                }
                let mut info = refine_info.clone();
                info.base = base;
                resolved_refines.push(info);
            }
        }
        diagnostics.extend(local.into_iter().map(|d| (module_id, d)));
        program.modules[module_id].refines = resolved_refines;
    }

    for module_id in 0..program.modules.len() {
        let mut structs = Vec::new();
        let mut enums = Vec::new();
        let mut functions = Vec::new();
        let mut ghost_functions = Vec::new();
        let mut bindings = Vec::new();
        let mut models = Vec::new();
        let mut local = Vec::new();
        {
            let module = &program.modules[module_id];
            for struct_info in &module.structs {
                let ast::PackageItem::Struct(decl) = &module.ast.items[struct_info.ast_index]
                else {
                    continue;
                };
                structs.push(resolve_struct(
                    program,
                    module_id,
                    struct_info,
                    decl,
                    &mut local,
                    refs,
                ));
            }
            for enum_info in &module.enums {
                let ast::PackageItem::Enum(decl) = &module.ast.items[enum_info.ast_index] else {
                    continue;
                };
                enums.push(resolve_enum(
                    program, module_id, enum_info, decl, &mut local, refs,
                ));
            }
            for fn_info in &module.functions {
                let ast::PackageItem::Fn(decl) = &module.ast.items[fn_info.ast_index] else {
                    continue;
                };
                functions.push(resolve_fn(
                    program, module_id, fn_info, decl, &mut local, refs,
                ));
            }
            for fn_info in &module.ghost_functions {
                let ast::PackageItem::Fn(decl) = &module.ast.items[fn_info.ast_index] else {
                    continue;
                };
                ghost_functions.push(resolve_fn(
                    program, module_id, fn_info, decl, &mut local, refs,
                ));
            }
            for binding_info in &module.bindings {
                let ast::PackageItem::Binding(decl) = &module.ast.items[binding_info.ast_index]
                else {
                    continue;
                };
                let mut info = binding_info.clone();
                if let Some(ty) = &decl.ty {
                    info.ty =
                        resolve_type(program, module_id, &[], ty, false, false, &mut local, refs);
                }
                bindings.push(info);
            }
            for model_info in &module.models {
                let ast::PackageItem::VerifyModel(decl) = &module.ast.items[model_info.ast_index]
                else {
                    continue;
                };
                let mut info = model_info.clone();
                info.state = resolve_type(
                    program,
                    module_id,
                    &[],
                    &decl.state,
                    false,
                    true,
                    &mut local,
                    refs,
                );
                info.action = resolve_type(
                    program,
                    module_id,
                    &[],
                    &decl.action,
                    false,
                    true,
                    &mut local,
                    refs,
                );
                models.push(info);
            }
        }
        diagnostics.extend(local.into_iter().map(|d| (module_id, d)));
        program.modules[module_id].structs = structs;
        program.modules[module_id].enums = enums;
        program.modules[module_id].functions = functions;
        program.modules[module_id].ghost_functions = ghost_functions;
        program.modules[module_id].bindings = bindings;
        program.modules[module_id].models = models;
        let existing: HashSet<String> = program.modules[module_id]
            .functions
            .iter()
            .map(|function| function.name.clone())
            .collect();
        let generated: Vec<FnInfo> = generated_check_functions(program, module_id)
            .into_iter()
            .filter(|function| !existing.contains(&function.name))
            .collect();
        program.modules[module_id].functions.extend(generated);
    }
    check_declared_collection_keys(program, diagnostics);
}

/// Synthesize the package-level runtime constructors emitted for refinements
/// and invariant-bearing structs/enums. They are ordinary callable procedures
/// in HIR, but have no user AST item of their own and are never lowered as
/// declared functions; emitters render them from IR metadata.
fn generated_check_functions(program: &Program, module_id: ModuleId) -> Vec<FnInfo> {
    let module = &program.modules[module_id];
    let mut generated = Vec::new();
    for refine in &module.refines {
        generated.push(FnInfo {
            name: runtime_check_name(&refine.name),
            is_export: refine.is_export,
            is_api: refine.is_api,
            is_abi: false,
            boundary: None,
            generics: Vec::new(),
            params: vec![("n".to_string(), refine.base.clone(), refine.span)],
            ret: Ty::option(refine.base.clone()),
            span: refine.span,
            ast_index: refine.ast_index,
        });
    }
    for strukt in &module.structs {
        let has_invariant = matches!(
            module.ast.items.get(strukt.ast_index),
            Some(ast::PackageItem::Struct(decl)) if decl.invariant.is_some()
        );
        if !has_invariant {
            continue;
        }
        let named = Ty::Named(
            TypeName {
                module: module_id,
                name: strukt.name.clone(),
            },
            strukt
                .generics
                .iter()
                .map(|generic| Ty::Generic(generic.clone()))
                .collect(),
        );
        generated.push(FnInfo {
            name: runtime_check_name(&strukt.name),
            is_export: strukt.is_export,
            is_api: strukt.is_api,
            is_abi: false,
            boundary: None,
            generics: strukt.generics.clone(),
            params: strukt
                .fields
                .iter()
                .map(|field| (field.name.clone(), field.ty.clone(), field.span))
                .collect(),
            ret: Ty::option(named),
            span: strukt.span,
            ast_index: strukt.ast_index,
        });
    }
    for enumeration in &module.enums {
        let has_invariant = matches!(
            module.ast.items.get(enumeration.ast_index),
            Some(ast::PackageItem::Enum(decl)) if decl.invariant.is_some()
        );
        if !has_invariant {
            continue;
        }
        let named = Ty::Named(
            TypeName {
                module: module_id,
                name: enumeration.name.clone(),
            },
            enumeration
                .generics
                .iter()
                .map(|generic| Ty::Generic(generic.clone()))
                .collect(),
        );
        generated.push(FnInfo {
            name: runtime_check_name(&enumeration.name),
            is_export: enumeration.is_export,
            is_api: enumeration.is_api,
            is_abi: false,
            boundary: None,
            generics: enumeration.generics.clone(),
            params: vec![("value".to_string(), named.clone(), enumeration.span)],
            ret: Ty::option(named),
            span: enumeration.span,
            ast_index: enumeration.ast_index,
        });
    }
    generated
}

/// Syntactically allowed D8 refinement bases: fixed-width integers, `Utf8`,
/// `Ascii`, and `Bytes`, with no type arguments, arrays, or optional sugar.
fn is_allowed_refine_base_ast(ty: &ast::Type) -> bool {
    if ty.is_fn
        || !ty.args.is_empty()
        || !ty.decimal_args.is_empty()
        || !ty.array_dims.is_empty()
        || ty.optional
        || ty.path.len() != 1
    {
        return false;
    }
    let name = &ty.path[0];
    FixedInt::from_name(name).is_some() || matches!(name.as_str(), "Utf8" | "Ascii" | "Bytes")
}

fn is_allowed_refine_base_ty(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Fixed(_) | Ty::Text(TextType::Utf8 | TextType::Ascii) | Ty::Bytes
    )
}

/// Was a disallowed refinement base at least a nameable type? Used only to
/// distinguish "not an allowed base" from "unknown type" (already diagnosed).
fn type_reference_known(program: &Program, module_id: ModuleId, ty: &ast::Type) -> bool {
    if ty.is_fn {
        return true;
    }
    if ty.path.len() > 2 {
        return false;
    }
    let name = ty.path.last().cloned().unwrap_or_default();
    let qualifier = (ty.path.len() == 2).then_some(ty.path[0].as_str());
    if qualifier.is_none()
        && (primitive_type(&name).is_some() || builtin_arity(&name).is_some() || name == "Decimal")
    {
        return true;
    }
    lookup_type(program, module_id, qualifier, &name).is_some()
}

fn check_type_collection_keys(
    program: &Program,
    source: &str,
    ty: &Ty,
    span: Span,
    diagnostics: &mut Vec<Diagnostic>,
    seen: &mut HashSet<TypeName>,
) {
    match ty {
        Ty::List(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            check_type_collection_keys(program, source, inner, span, diagnostics, seen)
        }
        Ty::Array(inner, _) => {
            check_type_collection_keys(program, source, inner, span, diagnostics, seen)
        }
        Ty::Set(inner) => {
            if type_contains_non_comparable(program, inner, &mut HashSet::new()) {
                diag(
                    diagnostics,
                    source,
                    span,
                    "`Set` elements must support `Eq` and `Ord`; this element type contains a function or opaque handle"
                        .to_string(),
                );
            }
            check_type_collection_keys(program, source, inner, span, diagnostics, seen);
        }
        Ty::Map(key, value) => {
            if type_contains_non_comparable(program, key, &mut HashSet::new()) {
                diag(
                    diagnostics,
                    source,
                    span,
                    "`Map` keys must support `Eq` and `Ord`; this key type contains a function or opaque handle"
                        .to_string(),
                );
            }
            check_type_collection_keys(program, source, key, span, diagnostics, seen);
            check_type_collection_keys(program, source, value, span, diagnostics, seen);
        }
        Ty::Result(ok, err) => {
            check_type_collection_keys(program, source, ok, span, diagnostics, seen);
            check_type_collection_keys(program, source, err, span, diagnostics, seen);
        }
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
            for param in params {
                check_type_collection_keys(program, source, param, span, diagnostics, seen);
            }
            check_type_collection_keys(program, source, ret, span, diagnostics, seen);
        }
        Ty::Named(name, args) => {
            for arg in args {
                check_type_collection_keys(program, source, arg, span, diagnostics, seen);
            }
            if !seen.insert(name.clone()) {
                return;
            }
            if let Some(decl) = program.struct_of(name) {
                if !decl.generics.is_empty() {
                    let subst: HashMap<String, Ty> = decl
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    for field in &decl.fields {
                        let field_ty = substitute(&field.ty, &subst);
                        check_type_collection_keys(
                            program,
                            source,
                            &field_ty,
                            span,
                            diagnostics,
                            seen,
                        );
                    }
                }
            } else if let Some(decl) = program.enum_of(name) {
                if !decl.generics.is_empty() {
                    let subst: HashMap<String, Ty> = decl
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    for variant in &decl.variants {
                        for payload in &variant.payload {
                            let payload = substitute(payload, &subst);
                            check_type_collection_keys(
                                program,
                                source,
                                &payload,
                                span,
                                diagnostics,
                                seen,
                            );
                        }
                    }
                }
            }
            seen.remove(name);
        }
        _ => {}
    }
}

fn check_declared_collection_keys(
    program: &Program,
    diagnostics: &mut Vec<(ModuleId, Diagnostic)>,
) {
    let mut seen = HashSet::new();
    for module in &program.modules {
        let source = &module.source;
        let mut local = Vec::new();
        for strukt in &module.structs {
            for field in &strukt.fields {
                seen.clear();
                check_type_collection_keys(
                    program, source, &field.ty, field.span, &mut local, &mut seen,
                );
            }
        }
        for enumeration in &module.enums {
            for variant in &enumeration.variants {
                for payload in &variant.payload {
                    seen.clear();
                    check_type_collection_keys(
                        program,
                        source,
                        payload,
                        variant.span,
                        &mut local,
                        &mut seen,
                    );
                }
            }
        }
        for function in &module.functions {
            for (_, ty, span) in &function.params {
                seen.clear();
                check_type_collection_keys(program, source, ty, *span, &mut local, &mut seen);
            }
            seen.clear();
            check_type_collection_keys(
                program,
                source,
                &function.ret,
                function.span,
                &mut local,
                &mut seen,
            );
        }
        for binding in &module.bindings {
            seen.clear();
            check_type_collection_keys(
                program,
                source,
                &binding.ty,
                binding.span,
                &mut local,
                &mut seen,
            );
        }
        diagnostics.extend(local.into_iter().map(|d| (module.id, d)));
    }
}

fn resolve_struct(
    program: &Program,
    module_id: ModuleId,
    info: &StructInfo,
    decl: &ast::StructDecl,
    diagnostics: &mut Vec<Diagnostic>,
    refs: &mut Refs,
) -> StructInfo {
    let source = &program.modules[module_id].source;
    check_reserved_generics(diagnostics, source, decl.span, &decl.generics);
    let mut fields: Vec<FieldInfo> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for field in &decl.fields {
        check_value_name(diagnostics, source, field.span, &field.name, "field");
        if !seen.insert(field.name.to_lowercase()) {
            diag(
                diagnostics,
                source,
                field.span,
                format!("duplicate field `{}` in `{}`", field.name, decl.name),
            );
        }
        let ty = resolve_type(
            program,
            module_id,
            &decl.generics,
            &field.ty,
            info.is_api,
            false,
            diagnostics,
            refs,
        );
        fields.push(FieldInfo {
            name: field.name.clone(),
            ty,
            is_embed: field.is_embed,
            span: field.span,
        });
    }

    let embed_count = fields.iter().filter(|field| field.is_embed).count();
    if embed_count > 1 {
        diag(
            diagnostics,
            source,
            decl.span,
            format!(
                "`{}` embeds {} fields; a struct can embed at most one field",
                decl.name, embed_count
            ),
        );
    }
    if let Some(field) = fields.iter().find(|field| field.is_embed) {
        match &field.ty {
            Ty::Named(type_name, _) => {
                if program.struct_of(type_name).is_none() {
                    diag(
                        diagnostics,
                        source,
                        field.span,
                        format!(
                            "embed field `{}` must have a struct type, not `{}`",
                            field.name, field.ty
                        ),
                    );
                }
            }
            Ty::Error => {}
            other => diag(
                diagnostics,
                source,
                field.span,
                format!(
                    "embed field `{}` must have a struct type, not `{other}`",
                    field.name
                ),
            ),
        }
    }

    StructInfo {
        name: info.name.clone(),
        is_export: info.is_export,
        is_api: info.is_api,
        is_abi: info.is_abi,
        generics: info.generics.clone(),
        fields,
        span: info.span,
        ast_index: info.ast_index,
    }
}

/// An embed chain must terminate: `A embed b: B` and `B embed a: A` cannot be
/// constructed and would make the generated host record infinitely large.
fn check_embed_cycles(program: &Program, diagnostics: &mut Vec<(ModuleId, Diagnostic)>) {
    for module in &program.modules {
        for strukt in &module.structs {
            let mut seen: HashSet<TypeName> = HashSet::new();
            let mut current = TypeName {
                module: module.id,
                name: strukt.name.clone(),
            };
            loop {
                if !seen.insert(current.clone()) {
                    let field = program
                        .struct_of(&current)
                        .and_then(|decl| decl.embed_field());
                    let span = field.map(|field| field.span).unwrap_or(strukt.span);
                    let loc = line_col_at(&module.source, span.start);
                    diagnostics.push((
                        module.id,
                        Diagnostic::error(
                            format!(
                                "embed cycle: `{}` is embedded inside itself through `{}`",
                                strukt.name, current.name
                            ),
                            span,
                            loc.line,
                            loc.col,
                        ),
                    ));
                    break;
                }
                let Some(decl) = program.struct_of(&current) else {
                    break;
                };
                let Some(field) = decl.embed_field() else {
                    break;
                };
                let Ty::Named(next, _) = &field.ty else {
                    break;
                };
                current = next.clone();
            }
        }
    }
}

fn resolve_enum(
    program: &Program,
    module_id: ModuleId,
    info: &EnumInfo,
    decl: &ast::EnumDecl,
    diagnostics: &mut Vec<Diagnostic>,
    refs: &mut Refs,
) -> EnumInfo {
    let source = &program.modules[module_id].source;
    check_reserved_generics(diagnostics, source, decl.span, &decl.generics);
    let mut variants: Vec<VariantInfo> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for variant in &decl.variants {
        check_type_name(
            diagnostics,
            source,
            variant.span,
            &variant.name,
            "enum variant",
            false,
        );
        if !seen.insert(variant.name.to_lowercase()) {
            diag(
                diagnostics,
                source,
                variant.span,
                format!(
                    "duplicate variant `{}` in enum `{}`",
                    variant.name, decl.name
                ),
            );
        }
        let payload = variant
            .payload
            .iter()
            .map(|ty| {
                resolve_type(
                    program,
                    module_id,
                    &decl.generics,
                    ty,
                    info.is_api,
                    false,
                    diagnostics,
                    refs,
                )
            })
            .collect();
        variants.push(VariantInfo {
            name: variant.name.clone(),
            payload,
            span: variant.span,
        });
    }

    EnumInfo {
        name: info.name.clone(),
        is_export: info.is_export,
        is_api: info.is_api,
        is_abi: info.is_abi,
        generics: info.generics.clone(),
        variants,
        span: info.span,
        ast_index: info.ast_index,
    }
}

fn resolve_fn(
    program: &Program,
    module_id: ModuleId,
    info: &FnInfo,
    decl: &ast::FnDecl,
    diagnostics: &mut Vec<Diagnostic>,
    refs: &mut Refs,
) -> FnInfo {
    let source = &program.modules[module_id].source;
    check_reserved_generics(diagnostics, source, decl.span, &decl.generics);
    let mut seen: HashSet<String> = HashSet::new();
    for param in &decl.params {
        check_value_name(diagnostics, source, param.span, &param.name, "parameter");
        if !seen.insert(param.name.clone()) {
            diag(
                diagnostics,
                source,
                param.span,
                format!("duplicate parameter `{}`", param.name),
            );
        }
    }

    let params = decl
        .params
        .iter()
        .map(|param| {
            (
                param.name.clone(),
                resolve_type(
                    program,
                    module_id,
                    &decl.generics,
                    &param.ty,
                    info.is_api,
                    false,
                    diagnostics,
                    refs,
                ),
                param.span,
            )
        })
        .collect::<Vec<_>>();

    let ret = match &decl.ret {
        Some(ty) => resolve_type(
            program,
            module_id,
            &decl.generics,
            ty,
            info.is_api,
            false,
            diagnostics,
            refs,
        ),
        None => Ty::Unit,
    };

    // Generics need not be used, but a generic that appears only in the
    // return type cannot be inferred, so report it at the declaration.
    for generic in &decl.generics {
        if !params
            .iter()
            .any(|(_, ty, _)| mentions_any_generic(ty, std::slice::from_ref(generic)))
            && mentions_any_generic(&ret, std::slice::from_ref(generic))
        {
            diag(
                diagnostics,
                source,
                decl.span,
                format!(
                    "type parameter `{generic}` of `{}` appears only in the return type and cannot be inferred",
                    decl.name
                ),
            );
        }
    }

    FnInfo {
        name: info.name.clone(),
        is_export: info.is_export,
        is_api: info.is_api,
        is_abi: info.is_abi,
        boundary: info.boundary,
        generics: info.generics.clone(),
        params,
        ret,
        span: info.span,
        ast_index: info.ast_index,
    }
}

/// Follow exports/imports until reaching a std package export visible to
/// `viewer`.
fn std_origin(
    program: &Program,
    viewer: ModuleId,
    module_id: ModuleId,
    name: &str,
) -> Option<(&'static str, String)> {
    if let Some(pkg_owned) = program.std_package_name(module_id) {
        let pkg = crate::std_catalog::PACKAGES
            .iter()
            .find(|p| p.name == pkg_owned)
            .map(|p| p.name)?;
        return crate::std_catalog::is_exported_name(pkg, name).then(|| (pkg, name.to_string()));
    }
    for import in &program.modules[module_id].imports {
        for item in &import.items {
            if item.is_export && item.binding == name {
                if !visible_to(program, module_id, name, viewer) {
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

/// Package + source item name of an unqualified import binding that points at
/// a standard-library package export (directly or through a re-export).
pub(crate) fn std_imported_item(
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

fn imported_std_package(
    program: &Program,
    module_id: ModuleId,
    qualifier: Option<&str>,
    name: &str,
) -> Option<(&'static str, String)> {
    if let Some(qualifier) = qualifier {
        let module = qualifier_module(program, module_id, qualifier)?;
        let (pkg, item) = std_origin(program, module_id, module, name)?;
        return crate::std_catalog::has_type(pkg, &item).then_some((pkg, item));
    }
    let (pkg, item) = std_imported_item(program, module_id, name)?;
    crate::std_catalog::has_type(pkg, &item).then_some((pkg, item))
}

/// Resolve a syntactic type annotation against the module's scope.
#[allow(clippy::too_many_arguments)]
fn resolve_type(
    program: &Program,
    module_id: ModuleId,
    generics: &[String],
    ty: &ast::Type,
    in_api: bool,
    check_keys: bool,
    diagnostics: &mut Vec<Diagnostic>,
    refs: &mut Refs,
) -> Ty {
    resolve_type_inner(
        program,
        module_id,
        generics,
        ty,
        in_api,
        check_keys,
        diagnostics,
        refs,
        &mut Vec::new(),
    )
}

#[allow(clippy::too_many_arguments)]
fn resolve_type_inner(
    program: &Program,
    module_id: ModuleId,
    generics: &[String],
    ty: &ast::Type,
    in_api: bool,
    check_keys: bool,
    diagnostics: &mut Vec<Diagnostic>,
    refs: &mut Refs,
    alias_stack: &mut Vec<(ModuleId, String)>,
) -> Ty {
    let source = &program.modules[module_id].source;

    if ty.path.len() > 2 {
        diag(
            diagnostics,
            source,
            ty.span,
            "type paths have at most two segments: `package.Type`".to_string(),
        );
        return Ty::Error;
    }
    // `(A, B) -> R`
    if ty.is_fn {
        let params: Vec<Ty> = ty
            .args
            .iter()
            .map(|arg| {
                resolve_type_inner(
                    program,
                    module_id,
                    generics,
                    arg,
                    in_api,
                    check_keys,
                    diagnostics,
                    refs,
                    alias_stack,
                )
            })
            .collect();
        let ret = match &ty.ret {
            Some(ret) => resolve_type_inner(
                program,
                module_id,
                generics,
                ret,
                in_api,
                check_keys,
                diagnostics,
                refs,
                alias_stack,
            ),
            None => Ty::Unit,
        };
        if in_api {
            // In a contract position `(A, B) -> R` is a thin, environment-free
            // function pointer. Its parameters and result are themselves
            // contract types; `ApiCheck` validates that. Fixed arrays and
            // `?` are ordinary contract structure around the pointer.
            let base = if ty.array_dims.is_empty() {
                Ty::fn_ptr(params, ret)
            } else {
                Ty::Array(Box::new(Ty::fn_ptr(params, ret)), ty.array_dims.clone())
            };
            return if ty.optional { Ty::option(base) } else { base };
        }
        if params.iter().any(contains_function) || contains_function(&ret) {
            diag(
                diagnostics,
                source,
                ty.span,
                "a function type cannot take or return another function type".to_string(),
            );
        }
        if !ty.array_dims.is_empty() {
            diag(
                diagnostics,
                source,
                ty.span,
                "a function type cannot be an array outside an `api` position".to_string(),
            );
        }
        if ty.optional {
            diag(
                diagnostics,
                source,
                ty.span,
                "a function type cannot be optional outside an `api` position; use a plain `(A) -> B`".to_string(),
            );
        }
        return Ty::function(params, ret);
    }

    let name = ty.path.last().cloned().unwrap_or_default();
    let qualifier = if ty.path.len() == 2 {
        Some(ty.path[0].as_str())
    } else {
        None
    };

    let args: Vec<Ty> = ty
        .args
        .iter()
        .map(|arg| {
            resolve_type_inner(
                program,
                module_id,
                generics,
                arg,
                in_api,
                check_keys,
                diagnostics,
                refs,
                alias_stack,
            )
        })
        .collect();

    let arity_error = |expected: usize, diagnostics: &mut Vec<Diagnostic>| {
        diag(
            diagnostics,
            source,
            ty.span,
            format!(
                "`{name}` expects {expected} type argument(s), found {}",
                args.len()
            ),
        );
    };

    let std_import = Some(module_id) != program.prelude()
        && imported_std_package(program, module_id, qualifier, &name).is_some();
    let base = if qualifier.is_none() && generics.iter().any(|generic| generic == &name) {
        Ty::Generic(name)
    } else if qualifier.is_none() && name == "Decimal" && !ty.decimal_args.is_empty() {
        let mut ok = true;
        if ty.decimal_args.len() > 2 {
            diag(
                diagnostics,
                source,
                ty.span,
                "`Decimal<S, W>` takes one scale and an optional width".to_string(),
            );
            ok = false;
        }
        let scale = ty.decimal_args.first().and_then(|raw| {
            parse_integer_magnitude(raw)
                .ok()
                .and_then(|magnitude| u32::try_from(magnitude).ok())
        });
        let scale = match scale {
            Some(value) if value <= 28 => value as u8,
            _ => {
                diag(
                    diagnostics,
                    source,
                    ty.span,
                    "`Decimal<S, W>` scale must be an integer in 0..=28".to_string(),
                );
                ok = false;
                0
            }
        };
        let width = match ty.decimal_args.get(1).map(String::as_str) {
            None => DecimalWidth::I128,
            Some(raw) => match DecimalWidth::from_name(raw) {
                Some(width) => width,
                None => {
                    diag(
                        diagnostics,
                        source,
                        ty.span,
                        "`Decimal<S, W>` coefficient width must be `I64` or `I128`".to_string(),
                    );
                    ok = false;
                    DecimalWidth::I128
                }
            },
        };
        if ok {
            Ty::decimal_fixed(scale, width)
        } else {
            Ty::Error
        }
    } else if std_import {
        let (pkg, item_name) = imported_std_package(program, module_id, qualifier, &name).unwrap();
        let prelude = program.prelude();
        let built = match (pkg, item_name.as_str()) {
            ("list", "List") => {
                if args.len() != 1 {
                    arity_error(1, diagnostics);
                    Ty::Error
                } else {
                    Ty::list(args[0].clone())
                }
            }
            ("map", "Map") => {
                if args.len() != 2 {
                    arity_error(2, diagnostics);
                    Ty::Error
                } else {
                    Ty::map(args[0].clone(), args[1].clone())
                }
            }
            ("dict", "Dict") => {
                if args.len() != 1 {
                    arity_error(1, diagnostics);
                    Ty::Error
                } else {
                    Ty::dict(args[0].clone())
                }
            }
            ("set", "Set") => {
                if args.len() != 1 {
                    arity_error(1, diagnostics);
                    Ty::Error
                } else {
                    Ty::set(args[0].clone())
                }
            }
            ("json", "JsonNumber") => {
                if !args.is_empty() {
                    arity_error(0, diagnostics);
                    Ty::Error
                } else {
                    Ty::JsonNumber
                }
            }
            ("map", "Entry") => {
                if args.len() != 2 {
                    arity_error(2, diagnostics);
                    Ty::Error
                } else {
                    match prelude {
                        Some(p) => Ty::Named(
                            TypeName {
                                module: p,
                                name: "Entry".to_string(),
                            },
                            args.clone(),
                        ),
                        None => Ty::Error,
                    }
                }
            }
            (_, "Ordering" | "Rounding" | "Value") => {
                if !args.is_empty() {
                    arity_error(0, diagnostics);
                    Ty::Error
                } else {
                    match prelude {
                        Some(p) => Ty::Named(
                            TypeName {
                                module: p,
                                name: item_name.clone(),
                            },
                            Vec::new(),
                        ),
                        None => Ty::Error,
                    }
                }
            }
            _ => Ty::Error,
        };
        if args
            .iter()
            .any(|arg| contains_function(arg) || contains_fnptr(arg))
            && !matches!(built, Ty::Error)
        {
            diag(
                diagnostics,
                source,
                ty.span,
                "a function cannot be stored inside a collection or `Option`/`Result`".to_string(),
            );
            Ty::Error
        } else if matches!(built, Ty::Error) {
            built
        } else {
            let mut seen = HashSet::new();
            match &built {
                Ty::Set(element)
                    if check_keys && type_contains_non_comparable(program, element, &mut seen) =>
                {
                    diag(
                        diagnostics,
                        source,
                        ty.span,
                        "`Set` elements must support `Eq` and `Ord`; this element type contains a function or opaque handle"
                            .to_string(),
                    );
                    Ty::Error
                }
                Ty::Map(key, _)
                    if check_keys && type_contains_non_comparable(program, key, &mut seen) =>
                {
                    diag(
                        diagnostics,
                        source,
                        ty.span,
                        "`Map` keys must support `Eq` and `Ord`; this key type contains a function or opaque handle"
                            .to_string(),
                    );
                    Ty::Error
                }
                _ => built,
            }
        }
    } else if qualifier.is_none()
        && primitive_type(&name).is_some()
        && (name != "JsonNumber" || Some(module_id) == program.prelude())
    {
        primitive_type(&name).unwrap()
    } else if qualifier.is_none()
        && builtin_arity(&name).is_some()
        && (matches!(name.as_str(), "Option" | "Result") || Some(module_id) == program.prelude())
    {
        let expected = builtin_arity(&name).unwrap();
        if args.len() != expected {
            arity_error(expected, diagnostics);
            Ty::Error
        } else {
            if args.iter().any(contains_function) {
                diag(
                    diagnostics,
                    source,
                    ty.span,
                    "a function cannot be stored inside a collection or `Option`/`Result`"
                        .to_string(),
                );
                Ty::Error
            } else {
                let built = builtin_type(&name, &args);
                let mut seen = HashSet::new();
                match &built {
                    Ty::Set(element)
                        if check_keys
                            && type_contains_non_comparable(program, element, &mut seen) =>
                    {
                        diag(
                            diagnostics,
                            source,
                            ty.span,
                            "`Set` elements must support `Eq` and `Ord`; this element type contains a function or opaque handle"
                                .to_string(),
                        );
                        Ty::Error
                    }
                    Ty::Map(key, _)
                        if check_keys && type_contains_non_comparable(program, key, &mut seen) =>
                    {
                        diag(
                            diagnostics,
                            source,
                            ty.span,
                            "`Map` keys must support `Eq` and `Ord`; this key type contains a function or opaque handle"
                                .to_string(),
                        );
                        Ty::Error
                    }
                    _ => built,
                }
            }
        }
    } else {
        match lookup_type(program, module_id, qualifier, &name) {
            Some((type_name, arity)) => {
                if let Some(token) = type_name_token(source, ty, &name) {
                    let declaration = program
                        .struct_of(&type_name)
                        .map(|decl| decl.span)
                        .or_else(|| program.enum_of(&type_name).map(|decl| decl.span))
                        .or_else(|| program.handle_of(&type_name).map(|decl| decl.span))
                        .or_else(|| {
                            program
                                .find_refine(type_name.module, &type_name.name)
                                .map(|decl| decl.span)
                        })
                        .or_else(|| {
                            program
                                .find_alias(type_name.module, &type_name.name)
                                .map(|decl| decl.span)
                        });
                    if let Some(decl_span) = declaration {
                        refs.insert(module_id, token, (type_name.module, decl_span));
                    }
                }
                if let Some(alias) = program
                    .find_alias(type_name.module, &type_name.name)
                    .cloned()
                {
                    if args.len() != arity {
                        arity_error(arity, diagnostics);
                        Ty::Error
                    } else if alias_stack
                        .iter()
                        .any(|(module, name)| *module == type_name.module && name == &alias.name)
                    {
                        diag(
                            diagnostics,
                            source,
                            ty.span,
                            format!(
                                "type alias `{}` is recursive; alias expansion must terminate",
                                alias.name
                            ),
                        );
                        Ty::Error
                    } else {
                        let target = program.modules[type_name.module]
                            .ast
                            .items
                            .get(alias.ast_index)
                            .and_then(|item| match item {
                                ast::PackageItem::Alias(decl) => {
                                    Some((decl.generics.clone(), decl.target.clone()))
                                }
                                _ => None,
                            });
                        match target {
                            Some((generics, target)) => {
                                alias_stack.push((type_name.module, alias.name.clone()));
                                let resolved = resolve_type_inner(
                                    program,
                                    type_name.module,
                                    &generics,
                                    &target,
                                    in_api,
                                    check_keys,
                                    diagnostics,
                                    refs,
                                    alias_stack,
                                );
                                alias_stack.pop();
                                let subst: Subst =
                                    generics.iter().cloned().zip(args.iter().cloned()).collect();
                                substitute(&resolved, &subst)
                            }
                            None => Ty::Error,
                        }
                    }
                } else if let Some(refine) = program.find_refine(type_name.module, &type_name.name)
                {
                    if args.len() != arity {
                        arity_error(arity, diagnostics);
                        Ty::Error
                    } else {
                        // Refinements are erased in signatures: `Month` is `U8`.
                        refine.base.clone()
                    }
                } else if program.handle_of(&type_name).is_some() {
                    if !args.is_empty() {
                        diag(
                            diagnostics,
                            source,
                            ty.span,
                            "an `api handle` takes no type arguments".to_string(),
                        );
                        Ty::Error
                    } else {
                        Ty::Handle(type_name)
                    }
                } else if args.len() != arity {
                    arity_error(arity, diagnostics);
                    Ty::Error
                } else if args
                    .iter()
                    .any(|arg| contains_function(arg) || contains_fnptr(arg))
                {
                    diag(
                        diagnostics,
                        source,
                        ty.span,
                        "a nominal type cannot hold a function type argument".to_string(),
                    );
                    Ty::Error
                } else {
                    Ty::Named(type_name, args.clone())
                }
            }
            None => {
                let described = match qualifier {
                    Some(package) => format!("{package}.{name}"),
                    None => name,
                };
                diag(
                    diagnostics,
                    source,
                    ty.span,
                    format!("unknown type `{described}`"),
                );
                Ty::Error
            }
        }
    };

    let base = if ty.array_dims.is_empty() {
        base
    } else {
        Ty::Array(Box::new(base), ty.array_dims.clone())
    };

    if ty.optional {
        Ty::option(base)
    } else {
        base
    }
}

/// Span of one segment of a dotted path at the start of `span`.
fn path_segment_token(source: &str, span: Span, path: &[String], index: usize) -> Option<Span> {
    let text = source.get(span.start..span.end)?;
    let mut cursor = 0;
    for (at, segment) in path.iter().enumerate() {
        let mut from = cursor;
        let mut found = None;
        while let Some(offset) = text[from..].find(segment) {
            let start = from + offset;
            let end = start + segment.len();
            let before = text[..start].chars().next_back();
            let after = text[end..].chars().next();
            let boundary = |c: Option<char>| c.is_none_or(|ch| !ch.is_alphanumeric() && ch != '_');
            if boundary(before) && boundary(after) {
                found = Some((start, end));
                break;
            }
            from = end;
        }
        let (start, end) = found?;
        if at == index {
            return Some(Span::new(span.start + start, span.start + end));
        }
        cursor = end;
    }
    None
}

/// Span of the final segment of a type path (`pkg.Point` -> `Point`).
fn type_name_token(source: &str, ty: &ast::Type, name: &str) -> Option<Span> {
    let text = source.get(ty.span.start..ty.span.end)?;
    let mut cursor = 0;
    for (index, segment) in ty.path.iter().enumerate() {
        let mut from = cursor;
        let mut found = None;
        while let Some(offset) = text[from..].find(segment) {
            let start = from + offset;
            let end = start + segment.len();
            let before = text[..start].chars().next_back();
            let after = text[end..].chars().next();
            let boundary = |c: Option<char>| c.is_none_or(|ch| !ch.is_alphanumeric() && ch != '_');
            if boundary(before) && boundary(after) {
                found = Some((start, end));
                break;
            }
            from = end;
        }
        let (start, end) = found?;
        if index + 1 == ty.path.len() {
            return (segment == name)
                .then(|| Span::new(ty.span.start + start, ty.span.start + end));
        }
        cursor = end;
    }
    None
}

fn pair_ty(prelude: ModuleId, first: Ty, second: Ty) -> Ty {
    Ty::Named(
        TypeName {
            module: prelude,
            name: "Pair".to_string(),
        },
        vec![first, second],
    )
}

fn primitive_type(name: &str) -> Option<Ty> {
    if let Some(fixed) = FixedInt::from_name(name) {
        return Some(Ty::Fixed(fixed));
    }
    if let Some(text) = TextType::from_name(name) {
        return Some(Ty::Text(text));
    }
    match name {
        "JsonNumber" => Some(Ty::JsonNumber),
        "Bool" => Some(Ty::Bool),
        "Bytes" => Some(Ty::Bytes),
        _ => None,
    }
}

fn builtin_arity(name: &str) -> Option<usize> {
    match name {
        "List" | "Set" | "Option" | "Dict" => Some(1),
        "Map" | "Result" => Some(2),
        _ => None,
    }
}

fn builtin_type(name: &str, args: &[Ty]) -> Ty {
    match name {
        "List" => Ty::list(args[0].clone()),
        "Set" => Ty::set(args[0].clone()),
        "Dict" => Ty::dict(args[0].clone()),
        "Option" => Ty::option(args[0].clone()),
        "Map" => Ty::map(args[0].clone(), args[1].clone()),
        "Result" => Ty::result(args[0].clone(), args[1].clone()),
        _ => Ty::Error,
    }
}

/// Module a package qualifier is bound to in `module_id`.
fn qualifier_module(program: &Program, module_id: ModuleId, qualifier: &str) -> Option<ModuleId> {
    program.modules[module_id]
        .imports
        .iter()
        .find(|import| import.binding == qualifier)
        .map(|import| import.module)
}

/// The public name `name` in `module` is re-exported from `(target, target_name)`.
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

enum DeclaredVisibility<'a> {
    Private,
    Public,
    Qualified(&'a [ast::AudienceRef]),
}

fn declared_visibility<'a>(
    program: &'a Program,
    module: ModuleId,
    name: &str,
) -> DeclaredVisibility<'a> {
    let target = &program.modules[module];
    if target.ast.exposures.is_empty() {
        // Synthetic std modules have no exposure list; user packages always
        // expose through an `expose` block.
        return if target.is_stdlib {
            DeclaredVisibility::Public
        } else {
            DeclaredVisibility::Private
        };
    }
    for exposure in &target.ast.exposures {
        for item in &exposure.items {
            if item.name == name {
                return if exposure.audiences.is_empty() {
                    DeclaredVisibility::Public
                } else {
                    DeclaredVisibility::Qualified(&exposure.audiences)
                };
            }
        }
    }
    if let Some(owner) = generated_check_owner(program, module, name) {
        for exposure in &target.ast.exposures {
            for item in &exposure.items {
                if item.name == owner {
                    return if exposure.audiences.is_empty() {
                        DeclaredVisibility::Public
                    } else {
                        DeclaredVisibility::Qualified(&exposure.audiences)
                    };
                }
            }
        }
    }
    DeclaredVisibility::Private
}

fn generated_check_owner(program: &Program, module: ModuleId, name: &str) -> Option<String> {
    let target = &program.modules[module];
    for item in &target.ast.items {
        match item {
            ast::PackageItem::Refine(decl) if runtime_check_name(&decl.name) == name => {
                return Some(decl.name.clone());
            }
            ast::PackageItem::Struct(decl)
                if decl.invariant.is_some() && runtime_check_name(&decl.name) == name =>
            {
                return Some(decl.name.clone());
            }
            ast::PackageItem::Enum(decl)
                if decl.invariant.is_some() && runtime_check_name(&decl.name) == name =>
            {
                return Some(decl.name.clone());
            }
            _ => {}
        }
    }
    None
}

fn module_identity(program: &Program, module: ModuleId) -> (String, String) {
    let target = &program.modules[module];
    (
        program.dependencies[target.dependency].key.clone(),
        target.name.clone(),
    )
}

fn audience_identity(
    program: &Program,
    source_module: ModuleId,
    audience: &ast::AudienceRef,
) -> (String, String) {
    let dependency = audience.dependency.clone().unwrap_or_else(|| {
        program.dependencies[program.modules[source_module].dependency]
            .key
            .clone()
    });
    (dependency, audience.package.clone())
}

pub fn visible_to(
    program: &Program,
    source_module: ModuleId,
    name: &str,
    viewer: ModuleId,
) -> bool {
    if source_module == viewer {
        return true;
    }
    match declared_visibility(program, source_module, name) {
        DeclaredVisibility::Private => false,
        DeclaredVisibility::Public => true,
        DeclaredVisibility::Qualified(audiences) => {
            let viewer_identity = module_identity(program, viewer);
            audiences.iter().any(|audience| {
                audience_identity(program, source_module, audience) == viewer_identity
            })
        }
    }
}

fn module_has_declaration(program: &Program, module: ModuleId, name: &str) -> bool {
    let target = &program.modules[module];
    target.structs.iter().any(|decl| decl.name == name)
        || target.enums.iter().any(|decl| decl.name == name)
        || target.handles.iter().any(|decl| decl.name == name)
        || target.functions.iter().any(|decl| decl.name == name)
        || target.ghost_functions.iter().any(|decl| decl.name == name)
        || target.bindings.iter().any(|decl| decl.name == name)
        || target.refines.iter().any(|decl| decl.name == name)
        || target.aliases.iter().any(|decl| decl.name == name)
        || target.models.iter().any(|decl| decl.name == name)
}

fn imported_binding_source(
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

fn root_declaration(
    program: &Program,
    module: ModuleId,
    name: &str,
    seen: &mut HashSet<(ModuleId, String)>,
) -> Option<(ModuleId, String)> {
    if module_has_declaration(program, module, name) {
        return Some((module, name.to_string()));
    }
    if !seen.insert((module, name.to_string())) {
        return None;
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    root_declaration(program, next, &target_name, seen)
}

fn check_exposure_rules(program: &Program, diagnostics: &mut Vec<(ModuleId, Diagnostic)>) {
    for module_id in 0..program.modules.len() {
        let module = &program.modules[module_id];
        if module.is_stdlib || module.ast.exposures.is_empty() {
            continue;
        }
        let self_identity = module_identity(program, module_id);
        for exposure in &module.ast.exposures {
            let mut seen_ids: Vec<(String, String)> = Vec::new();
            let mut seen_raw: Vec<(Option<String>, String)> = Vec::new();
            for audience in &exposure.audiences {
                let id = audience_identity(program, module_id, audience);
                let raw = (audience.dependency.clone(), audience.package.clone());
                if audience.dependency.is_some() && id == self_identity {
                    gdiag(
                        diagnostics,
                        module_id,
                        &module.source,
                        audience.span,
                        format!(
                            "cannot qualified-expose to package `{}` itself; remove the `to` target",
                            audience.package
                        ),
                    );
                } else if seen_ids.contains(&id) && !seen_raw.contains(&raw) {
                    gdiag(
                        diagnostics,
                        module_id,
                        &module.source,
                        audience.span,
                        format!(
                            "audience package `{}` is listed more than once",
                            audience.package
                        ),
                    );
                }
                if !seen_ids.contains(&id) {
                    seen_ids.push(id);
                }
                seen_raw.push(raw);
            }
        }
        for exposure in &module.ast.exposures {
            let current_public = exposure.audiences.is_empty();
            let current_identities: Vec<(String, String)> = exposure
                .audiences
                .iter()
                .map(|audience| audience_identity(program, module_id, audience))
                .collect();
            for item in &exposure.items {
                if module_has_declaration(program, module_id, &item.name) {
                    continue;
                }
                let Some((source_module, source_name)) =
                    imported_binding_source(program, module_id, &item.name)
                else {
                    continue;
                };
                let mut seen = HashSet::new();
                let Some((root_module, root_name)) =
                    root_declaration(program, source_module, &source_name, &mut seen)
                else {
                    continue;
                };
                let DeclaredVisibility::Qualified(root_audiences) =
                    declared_visibility(program, root_module, &root_name)
                else {
                    continue;
                };
                let root_identities: Vec<(String, String)> = root_audiences
                    .iter()
                    .map(|audience| audience_identity(program, root_module, audience))
                    .collect();
                let origin = &program.modules[root_module].name;
                if current_public {
                    gdiag(
                        diagnostics,
                        module_id,
                        &module.source,
                        exposure.span,
                        format!(
                            "`{}` cannot be publicly re-exposed: package `{origin}` only exposes it to specific packages",
                            item.name
                        ),
                    );
                    continue;
                }
                for (index, audience) in exposure.audiences.iter().enumerate() {
                    if !root_identities.contains(&current_identities[index]) {
                        gdiag(
                            diagnostics,
                            module_id,
                            &module.source,
                            audience.span,
                            format!(
                                "re-exposing `{}` to this package widens its effective audience; package `{origin}` does not expose it there",
                                item.name
                            ),
                        );
                    }
                }
            }
        }
    }
}

fn find_public_struct<'a>(
    program: &'a Program,
    viewer: ModuleId,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a StructInfo)> {
    let target = &program.modules[module];
    if let Some(decl) = target.structs.iter().find(|decl| decl.name == name) {
        if decl.is_export && visible_to(program, module, name, viewer) {
            return Some((module, decl));
        }
        return None;
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    if !visible_to(program, module, name, viewer) {
        return None;
    }
    find_public_struct(program, viewer, next, &target_name)
}

fn find_public_handle<'a>(
    program: &'a Program,
    viewer: ModuleId,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a HandleInfo)> {
    let target = &program.modules[module];
    if let Some(decl) = target.handles.iter().find(|decl| decl.name == name) {
        if decl.is_export && visible_to(program, module, name, viewer) {
            return Some((module, decl));
        }
        return None;
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    if !visible_to(program, module, name, viewer) {
        return None;
    }
    find_public_handle(program, viewer, next, &target_name)
}

fn find_public_enum<'a>(
    program: &'a Program,
    viewer: ModuleId,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a EnumInfo)> {
    let target = &program.modules[module];
    if let Some(decl) = target.enums.iter().find(|decl| decl.name == name) {
        if decl.is_export && visible_to(program, module, name, viewer) {
            return Some((module, decl));
        }
        return None;
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    if !visible_to(program, module, name, viewer) {
        return None;
    }
    find_public_enum(program, viewer, next, &target_name)
}

fn find_public_fn<'a>(
    program: &'a Program,
    viewer: ModuleId,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a FnInfo)> {
    let target = &program.modules[module];
    if let Some(decl) = target.functions.iter().find(|decl| decl.name == name) {
        if decl.is_export && visible_to(program, module, name, viewer) {
            return Some((module, decl));
        }
        return None;
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    if !visible_to(program, module, name, viewer) {
        return None;
    }
    find_public_fn(program, viewer, next, &target_name)
}

fn find_public_refine<'a>(
    program: &'a Program,
    viewer: ModuleId,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a RefineInfo)> {
    let target = &program.modules[module];
    if let Some(decl) = target.refines.iter().find(|decl| decl.name == name) {
        if decl.is_export && visible_to(program, module, name, viewer) {
            return Some((module, decl));
        }
        return None;
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    if !visible_to(program, module, name, viewer) {
        return None;
    }
    find_public_refine(program, viewer, next, &target_name)
}

fn find_public_alias<'a>(
    program: &'a Program,
    viewer: ModuleId,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a AliasInfo)> {
    let target = &program.modules[module];
    if let Some(decl) = target.aliases.iter().find(|decl| decl.name == name) {
        if decl.is_export && visible_to(program, module, name, viewer) {
            return Some((module, decl));
        }
        return None;
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    if !visible_to(program, module, name, viewer) {
        return None;
    }
    find_public_alias(program, viewer, next, &target_name)
}

fn find_public_ghost_fn<'a>(
    program: &'a Program,
    viewer: ModuleId,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a FnInfo)> {
    let target = &program.modules[module];
    if let Some(decl) = target.ghost_functions.iter().find(|decl| decl.name == name) {
        if decl.is_export && visible_to(program, module, name, viewer) {
            return Some((module, decl));
        }
        return None;
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    if !visible_to(program, module, name, viewer) {
        return None;
    }
    find_public_ghost_fn(program, viewer, next, &target_name)
}

fn find_public_model<'a>(
    program: &'a Program,
    viewer: ModuleId,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a ModelInfo)> {
    let target = &program.modules[module];
    if let Some(decl) = target.models.iter().find(|decl| decl.name == name) {
        if decl.is_export && visible_to(program, module, name, viewer) {
            return Some((module, decl));
        }
        return None;
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    if !visible_to(program, module, name, viewer) {
        return None;
    }
    find_public_model(program, viewer, next, &target_name)
}

fn find_public_binding<'a>(
    program: &'a Program,
    viewer: ModuleId,
    module: ModuleId,
    name: &str,
) -> Option<(ModuleId, &'a BindingInfo)> {
    let target = &program.modules[module];
    if let Some(decl) = target.bindings.iter().find(|decl| decl.name == name) {
        if decl.is_export && visible_to(program, module, name, viewer) {
            return Some((module, decl));
        }
        return None;
    }
    let (next, target_name) = reexport_target(program, module, name)?;
    if !visible_to(program, module, name, viewer) {
        return None;
    }
    find_public_binding(program, viewer, next, &target_name)
}

/// `(target module, target name)` for a destructured import binding.
fn destructured_import(
    program: &Program,
    module_id: ModuleId,
    name: &str,
) -> Option<(ModuleId, String)> {
    for import in &program.modules[module_id].imports {
        for item in &import.items {
            if item.binding == name {
                return Some((import.module, item.name.clone()));
            }
        }
    }
    None
}

/// Look up a struct/enum by bare or qualified name, following re-exports.
fn lookup_type(
    program: &Program,
    module_id: ModuleId,
    qualifier: Option<&str>,
    name: &str,
) -> Option<(TypeName, usize)> {
    if let Some(package) = qualifier {
        let module = qualifier_module(program, module_id, package)?;
        if let Some((owner, decl)) = find_public_struct(program, module_id, module, name) {
            return Some((
                TypeName {
                    module: owner,
                    name: decl.name.clone(),
                },
                decl.generics.len(),
            ));
        }
        if let Some((owner, decl)) = find_public_handle(program, module_id, module, name) {
            return Some((
                TypeName {
                    module: owner,
                    name: decl.name.clone(),
                },
                0,
            ));
        }
        if let Some((owner, decl)) = find_public_enum(program, module_id, module, name) {
            return Some((
                TypeName {
                    module: owner,
                    name: decl.name.clone(),
                },
                decl.generics.len(),
            ));
        }
        if let Some((owner, decl)) = find_public_refine(program, module_id, module, name) {
            return Some((
                TypeName {
                    module: owner,
                    name: decl.name.clone(),
                },
                0,
            ));
        }
        if let Some((owner, decl)) = find_public_alias(program, module_id, module, name) {
            return Some((
                TypeName {
                    module: owner,
                    name: decl.name.clone(),
                },
                decl.generics.len(),
            ));
        }
        return None;
    }

    if let Some(decl) = program.find_struct(module_id, name) {
        return Some((
            TypeName {
                module: module_id,
                name: name.to_string(),
            },
            decl.generics.len(),
        ));
    }
    if program.find_handle(module_id, name).is_some() {
        return Some((
            TypeName {
                module: module_id,
                name: name.to_string(),
            },
            0,
        ));
    }
    if let Some(decl) = program.find_enum(module_id, name) {
        return Some((
            TypeName {
                module: module_id,
                name: name.to_string(),
            },
            decl.generics.len(),
        ));
    }
    if program.find_refine(module_id, name).is_some() {
        return Some((
            TypeName {
                module: module_id,
                name: name.to_string(),
            },
            0,
        ));
    }
    if let Some(decl) = program.find_alias(module_id, name) {
        return Some((
            TypeName {
                module: module_id,
                name: name.to_string(),
            },
            decl.generics.len(),
        ));
    }

    if let Some((module, target_name)) = destructured_import(program, module_id, name) {
        if let Some((owner, decl)) = find_public_struct(program, module_id, module, &target_name) {
            return Some((
                TypeName {
                    module: owner,
                    name: decl.name.clone(),
                },
                decl.generics.len(),
            ));
        }
        if let Some((owner, decl)) = find_public_handle(program, module_id, module, &target_name) {
            return Some((
                TypeName {
                    module: owner,
                    name: decl.name.clone(),
                },
                0,
            ));
        }
        if let Some((owner, decl)) = find_public_enum(program, module_id, module, &target_name) {
            return Some((
                TypeName {
                    module: owner,
                    name: decl.name.clone(),
                },
                decl.generics.len(),
            ));
        }
        if let Some((owner, decl)) = find_public_refine(program, module_id, module, &target_name) {
            return Some((
                TypeName {
                    module: owner,
                    name: decl.name.clone(),
                },
                0,
            ));
        }
        if let Some((owner, decl)) = find_public_alias(program, module_id, module, &target_name) {
            return Some((
                TypeName {
                    module: owner,
                    name: decl.name.clone(),
                },
                decl.generics.len(),
            ));
        }
    }

    // Only the true core prelude types stay globally nameable without import.
    if matches!(name, "Pair" | "NumError") {
        if let Some(module) = program.prelude() {
            if let Some((owner, decl)) = find_public_struct(program, module_id, module, name) {
                return Some((
                    TypeName {
                        module: owner,
                        name: decl.name.clone(),
                    },
                    decl.generics.len(),
                ));
            }
            if let Some((owner, decl)) = find_public_handle(program, module_id, module, name) {
                return Some((
                    TypeName {
                        module: owner,
                        name: decl.name.clone(),
                    },
                    0,
                ));
            }
            if let Some((owner, decl)) = find_public_enum(program, module_id, module, name) {
                return Some((
                    TypeName {
                        module: owner,
                        name: decl.name.clone(),
                    },
                    decl.generics.len(),
                ));
            }
            if let Some((owner, decl)) = find_public_refine(program, module_id, module, name) {
                return Some((
                    TypeName {
                        module: owner,
                        name: decl.name.clone(),
                    },
                    0,
                ));
            }
        }
    }

    None
}

/// Every destructured import must name a declaration that exists **and** is
/// exported. Reported once per import item so the message is precise instead of
/// surfacing later as "unknown type".
fn check_imports(
    program: &Program,
    diagnostics: &mut Vec<(ModuleId, Diagnostic)>,
    refs: &mut Refs,
) {
    for module_id in 0..program.modules.len() {
        let module = &program.modules[module_id];

        // A file's imports are attached to every package it declares, so a name
        // that is also declared in this package would be ambiguous. Imported
        // item bindings are emitted into the package namespace, so they use the
        // normalized collision key; qualifiers are source-only names and keep
        // exact source-name uniqueness (allowing `user { User }`).
        let declared_exact: HashSet<&str> = module
            .structs
            .iter()
            .map(|decl| decl.name.as_str())
            .chain(module.enums.iter().map(|decl| decl.name.as_str()))
            .chain(module.handles.iter().map(|decl| decl.name.as_str()))
            .chain(module.functions.iter().map(|decl| decl.name.as_str()))
            .chain(module.ghost_functions.iter().map(|decl| decl.name.as_str()))
            .chain(module.bindings.iter().map(|decl| decl.name.as_str()))
            .chain(module.tests.iter().map(|decl| decl.title.as_str()))
            .chain(module.refines.iter().map(|decl| decl.name.as_str()))
            .chain(module.aliases.iter().map(|decl| decl.name.as_str()))
            .chain(module.models.iter().map(|decl| decl.name.as_str()))
            .collect();
        let declared: HashSet<String> = declared_exact.iter().copied().map(collision_key).collect();
        let mut seen: HashSet<String> = HashSet::new();
        let mut seen_items: HashSet<String> = HashSet::new();
        for import in &module.imports {
            if !is_lowercase_snake(&import.binding) {
                let loc = line_col_at(&module.source, import.span.start);
                diagnostics.push((
                    module_id,
                    Diagnostic::error(
                        format!(
                            "use binding `{}` must be `snake_case` (lowercase, digits, `_`)",
                            import.binding
                        ),
                        import.span,
                        loc.line,
                        loc.col,
                    ),
                ));
            }
            // Qualifier first, then destructured names, in source order.
            let mut bindings: Vec<(&str, Span, bool)> =
                vec![(import.binding.as_str(), import.span, false)];
            bindings.extend(
                import
                    .items
                    .iter()
                    .map(|item| (item.binding.as_str(), item.span, true)),
            );
            for (name, span, is_item) in bindings {
                let loc = line_col_at(&module.source, span.start);
                if is_item {
                    let key = collision_key(name);
                    if declared.contains(&key) {
                        diagnostics.push((
                            module_id,
                            Diagnostic::error(
                                format!(
                                    "`{name}` is declared in package `{}`; an import may not shadow a local name",
                                    module.name
                                ),
                                span,
                                loc.line,
                                loc.col,
                            ),
                        ));
                        continue;
                    }
                    if !seen_items.insert(key) {
                        diagnostics.push((
                            module_id,
                            Diagnostic::error(
                                format!("`{name}` is bound twice by use declarations in this file"),
                                span,
                                loc.line,
                                loc.col,
                            ),
                        ));
                        continue;
                    }
                } else if declared_exact.contains(name) {
                    diagnostics.push((
                        module_id,
                        Diagnostic::error(
                            format!(
                                "`{name}` is declared in package `{}`; an import may not shadow a local name",
                                module.name
                            ),
                            span,
                            loc.line,
                            loc.col,
                        ),
                    ));
                    continue;
                }
                if !seen.insert(name.to_string()) {
                    diagnostics.push((
                        module_id,
                        Diagnostic::error(
                            format!("`{name}` is bound twice by use declarations in this file"),
                            span,
                            loc.line,
                            loc.col,
                        ),
                    ));
                }
            }
        }

        for import in &module.imports {
            let target = &program.modules[import.module];
            for item in &import.items {
                if let Some((pkg, origin_name)) =
                    std_origin(program, module_id, import.module, &item.name)
                {
                    let is_type = crate::std_catalog::has_type(pkg, &origin_name);
                    let is_value = !is_type && crate::std_catalog::has_function(pkg, &origin_name);
                    if !is_type && !is_value {
                        let loc = line_col_at(&module.source, item.span.start);
                        diagnostics.push((
                            module_id,
                            Diagnostic::error(
                                format!("package `{}` has no `{}`", target.name, item.name),
                                item.span,
                                loc.line,
                                loc.col,
                            ),
                        ));
                        continue;
                    }
                    if item.alias.is_some() {
                        let alias = &item.binding;
                        let valid = if is_type {
                            is_pascal_case(alias)
                        } else {
                            is_snake_case(alias)
                        };
                        if !valid {
                            let expected = if is_type { "PascalCase" } else { "snake_case" };
                            let kind = if is_type { "type" } else { "value" };
                            let loc = line_col_at(&module.source, item.span.start);
                            diagnostics.push((
                                module_id,
                                Diagnostic::error(
                                    format!(
                                        "use alias `{alias}` for {kind} `{}` must be `{expected}`",
                                        item.name
                                    ),
                                    item.span,
                                    loc.line,
                                    loc.col,
                                ),
                            ));
                        }
                    }
                    continue;
                }
                let is_type = find_public_struct(program, module_id, import.module, &item.name)
                    .is_some()
                    || find_public_enum(program, module_id, import.module, &item.name).is_some()
                    || find_public_handle(program, module_id, import.module, &item.name).is_some()
                    || find_public_refine(program, module_id, import.module, &item.name).is_some()
                    || find_public_alias(program, module_id, import.module, &item.name).is_some();
                let is_value = !is_type
                    && (find_public_fn(program, module_id, import.module, &item.name).is_some()
                        || find_public_ghost_fn(program, module_id, import.module, &item.name)
                            .is_some()
                        || find_public_binding(program, module_id, import.module, &item.name)
                            .is_some()
                        || find_public_model(program, module_id, import.module, &item.name)
                            .is_some());

                if is_type || is_value {
                    let declaration =
                        find_public_struct(program, module_id, import.module, &item.name)
                            .map(|(module, decl)| (module, decl.span))
                            .or_else(|| {
                                find_public_enum(program, module_id, import.module, &item.name)
                                    .map(|(module, decl)| (module, decl.span))
                            })
                            .or_else(|| {
                                find_public_handle(program, module_id, import.module, &item.name)
                                    .map(|(module, decl)| (module, decl.span))
                            })
                            .or_else(|| {
                                find_public_fn(program, module_id, import.module, &item.name)
                                    .map(|(module, decl)| (module, decl.span))
                            })
                            .or_else(|| {
                                find_public_refine(program, module_id, import.module, &item.name)
                                    .map(|(module, decl)| (module, decl.span))
                            })
                            .or_else(|| {
                                find_public_alias(program, module_id, import.module, &item.name)
                                    .map(|(module, decl)| (module, decl.span))
                            })
                            .or_else(|| {
                                find_public_ghost_fn(program, module_id, import.module, &item.name)
                                    .map(|(module, decl)| (module, decl.span))
                            })
                            .or_else(|| {
                                find_public_binding(program, module_id, import.module, &item.name)
                                    .map(|(module, decl)| (module, decl.span))
                            })
                            .or_else(|| {
                                find_public_model(program, module_id, import.module, &item.name)
                                    .map(|(module, decl)| (module, decl.span))
                            });
                    if let Some((decl_module, declaration_span)) = declaration {
                        let name_span = if item.alias.is_some() {
                            Span::new(item.span.start, item.span.start + item.name.len())
                        } else {
                            item.span
                        };
                        refs.insert(module_id, name_span, (decl_module, declaration_span));
                    }
                    // Only explicit aliases are validated against the bound
                    // declaration kind; source names keep their own package's
                    // naming style (e.g. `MAX_AMOUNT`).
                    if item.alias.is_some() {
                        let alias = &item.binding;
                        let valid = if is_type {
                            is_pascal_case(alias)
                        } else {
                            is_snake_case(alias)
                        };
                        if !valid {
                            let expected = if is_type { "PascalCase" } else { "snake_case" };
                            let kind = if is_type { "type" } else { "value" };
                            let loc = line_col_at(&module.source, item.span.start);
                            diagnostics.push((
                                module_id,
                                Diagnostic::error(
                                    format!(
                                        "use alias `{alias}` for {kind} `{}` must be `{expected}`",
                                        item.name
                                    ),
                                    item.span,
                                    loc.line,
                                    loc.col,
                                ),
                            ));
                        }
                    }
                    continue;
                }

                let private = target.structs.iter().any(|decl| decl.name == item.name)
                    || target.enums.iter().any(|decl| decl.name == item.name)
                    || target.handles.iter().any(|decl| decl.name == item.name)
                    || target.functions.iter().any(|decl| decl.name == item.name)
                    || target
                        .ghost_functions
                        .iter()
                        .any(|decl| decl.name == item.name)
                    || target.bindings.iter().any(|decl| decl.name == item.name)
                    || target.refines.iter().any(|decl| decl.name == item.name)
                    || target.aliases.iter().any(|decl| decl.name == item.name)
                    || target.models.iter().any(|decl| decl.name == item.name)
                    || target.imports.iter().any(|import| {
                        import
                            .items
                            .iter()
                            .any(|it| it.is_export && it.binding == item.name)
                    });

                let loc = line_col_at(&module.source, item.span.start);
                let message = if private {
                    format!(
                        "`{}` is private to package `{}`; add it to the package's `expose` block",
                        item.name, target.name
                    )
                } else {
                    format!("package `{}` has no `{}`", target.name, item.name)
                };
                diagnostics.push((
                    module_id,
                    Diagnostic::error(message, item.span, loc.line, loc.col),
                ));
            }
        }
    }
}

/// Import indices with at least one binding referenced outside the import
/// declarations. Comment and string contents are not identifier tokens, so a
/// lexical scan is precise enough; shadowing is over-approximated (an import is
/// considered used when its name also names a local).
fn check_unused_imports(
    program: &Program,
    types: &TypeTable,
    diagnostics: &mut Vec<(ModuleId, Diagnostic)>,
) {
    for module_id in 0..program.modules.len() {
        let module = &program.modules[module_id];
        if module.is_stdlib {
            continue;
        }
        let used = used_import_bindings(
            program,
            module_id,
            &module.source,
            module.ast.span,
            &module.imports,
            types,
        );
        for (index, import) in module.imports.iter().enumerate() {
            if import.items.iter().any(|item| item.is_export) || used.contains(&index) {
                continue;
            }
            let loc = line_col_at(&module.source, import.span.start);
            diagnostics.push((
                module_id,
                Diagnostic::error(
                    format!(
                        "use `{}` is never used; remove it or reference one of its names",
                        import.binding
                    ),
                    import.span,
                    loc.line,
                    loc.col,
                ),
            ));
        }
    }
}

fn receiver_pattern_matches(param: &Ty, actual: &Ty, generics: &[String]) -> bool {
    match param {
        Ty::Generic(name) if generics.contains(name) => true,
        Ty::Named(pname, pargs) => match actual {
            Ty::Named(aname, aargs) => {
                pname == aname
                    && pargs.len() == aargs.len()
                    && pargs
                        .iter()
                        .zip(aargs.iter())
                        .all(|(p, a)| receiver_pattern_matches(p, a, generics))
            }
            _ => false,
        },
        Ty::List(inner) => {
            matches!(actual, Ty::List(a) if receiver_pattern_matches(inner, a, generics))
        }
        Ty::Set(inner) => {
            matches!(actual, Ty::Set(a) if receiver_pattern_matches(inner, a, generics))
        }
        Ty::Option(inner) => {
            matches!(actual, Ty::Option(a) if receiver_pattern_matches(inner, a, generics))
        }
        Ty::Dict(inner) => {
            matches!(actual, Ty::Dict(a) if receiver_pattern_matches(inner, a, generics))
        }
        Ty::Map(pk, pv) => matches!(
            actual,
            Ty::Map(ak, av)
                if receiver_pattern_matches(pk, ak, generics)
                    && receiver_pattern_matches(pv, av, generics)
        ),
        Ty::Result(pok, perr) => matches!(
            actual,
            Ty::Result(aok, aerr)
                if receiver_pattern_matches(pok, aok, generics)
                    && receiver_pattern_matches(perr, aerr, generics)
        ),
        Ty::Array(inner, dims) => matches!(
            actual,
            Ty::Array(a, adims)
                if dims == adims && receiver_pattern_matches(inner, a, generics)
        ),
        other => other == actual,
    }
}

fn used_import_bindings(
    program: &Program,
    module_id: ModuleId,
    source: &str,
    span: Span,
    imports: &[ImportInfo],
    types: &TypeTable,
) -> HashSet<usize> {
    let (tokens, _) = lt_syntax::tokenize(source);
    let mut used = HashSet::new();
    for token in tokens {
        if token.span.start < span.start || token.span.end > span.end {
            continue;
        }
        if imports.iter().any(|import| {
            import.span.start <= token.span.start && token.span.end <= import.span.end
        }) {
            continue;
        }
        let name = match &token.kind {
            lt_syntax::TokenKind::Ident(name) => name.as_str(),
            kind if kind.is_keyword() => kind.spelling(),
            _ => continue,
        };
        for (index, import) in imports.iter().enumerate() {
            if import.binding == name || import.items.iter().any(|item| item.binding == name) {
                used.insert(index);
            }
        }
    }
    // Receiver sugar: a recorded receiver expression followed by `.method`
    // counts as using the std package that owns that receiver type.
    for (m, type_span, ty) in types.iter() {
        if m != module_id || type_span.start < span.start || type_span.end > span.end {
            continue;
        }
        let Some(rest) = source.get(type_span.end..span.end) else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(after_dot) = rest.strip_prefix('.') else {
            continue;
        };
        let method: String = after_dot
            .chars()
            .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
            .collect();
        if method.is_empty() {
            continue;
        }
        let mut segment = rest;
        while segment.starts_with('.') {
            segment = segment[1..].trim_start();
            while segment
                .chars()
                .next()
                .is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
            {
                segment = &segment[1..];
            }
            segment = segment.trim_start();
        }
        if let Some(candidates) = crate::std_catalog::receiver_method_packages(ty, &method) {
            for (index, import) in imports.iter().enumerate() {
                if let Some(pkg) = program.std_package_name(import.module) {
                    if candidates.contains(&pkg) {
                        used.insert(index);
                    }
                }
            }
            continue;
        }
        let home = crate::std_catalog::home_package(ty);
        let is_conversion = method.starts_with("to_")
            && matches!(
                ty,
                Ty::Fixed(_) | Ty::Int | Ty::Text(_) | Ty::Str | Ty::Bytes
            );
        let user_to_string_override = method == "to_string"
            && matches!(
                ty,
                Ty::Named(type_name, _)
                    if program.find_fn(type_name.module, "to_string").is_some_and(|decl| {
                        let visible = visible_to(program, type_name.module, "to_string", module_id);
                        let receiver_matches = decl.params.first().is_some_and(|(_, param, _)| {
                            receiver_pattern_matches(param, ty, &decl.generics)
                        });
                        visible && receiver_matches
                    })
            );
        let method_home = if method == "to_string" {
            if user_to_string_override {
                None
            } else {
                Some("display")
            }
        } else if is_conversion {
            None
        } else {
            home
        };
        let Some(pkg) = method_home else {
            continue;
        };
        if method != "to_string" && !crate::std_catalog::has_function(pkg, &method) {
            continue;
        }
        for (index, import) in imports.iter().enumerate() {
            if program.std_package_name(import.module) == Some(pkg) {
                used.insert(index);
            }
        }
    }
    used
}

// ------------------------------------------------------------ body checking

/// Resolve package-level bindings. Annotated bindings are checked against their
/// annotation; unannotated ones are inferred in declaration order.
/// Names an expression reads that are not shadowed by a local.
///
/// Used only to order package bindings before they are checked: an initializer
/// that reads another binding must run after it, because a forward reference is
/// otherwise an untyped binding (spec §6.5 allows the reference, not an
/// unknown type).
struct IdentScan {
    found: HashSet<String>,
    /// `(qualifier, member)` for `pkg.member`, so a package-qualified binding
    /// still counts as a dependency.
    qualified: Vec<(String, String)>,
    scopes: Vec<HashSet<String>>,
}

impl IdentScan {
    fn new() -> Self {
        Self {
            found: HashSet::new(),
            qualified: Vec::new(),
            scopes: Vec::new(),
        }
    }

    fn is_bound(&self, name: &str) -> bool {
        self.scopes.iter().rev().any(|scope| scope.contains(name))
    }

    fn read(&mut self, name: &str) {
        if !self.is_bound(name) {
            self.found.insert(name.to_string());
        }
    }

    fn declare(&mut self, name: &str) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string());
        }
    }

    fn push(&mut self, names: Vec<String>) {
        self.scopes.push(names.into_iter().collect());
    }

    fn pop(&mut self) {
        self.scopes.pop();
    }

    fn block(&mut self, block: &ast::Block) {
        self.push(Vec::new());
        for stmt in &block.stmts {
            self.stmt(stmt);
        }
        self.pop();
    }

    fn function(&mut self, decl: &ast::FnDecl) {
        self.push(decl.params.iter().map(|param| param.name.clone()).collect());
        if let Some(body) = &decl.body {
            self.block(body);
        }
        self.pop();
    }

    fn stmt(&mut self, stmt: &ast::Stmt) {
        match stmt {
            ast::Stmt::Let { name, value, .. } => {
                self.expr(value);
                self.declare(name);
            }
            ast::Stmt::LetDestructure { fields, value, .. } => {
                self.expr(value);
                let mut names = Vec::new();
                destructure_binding_names(fields, &mut names);
                for name in names {
                    self.declare(&name);
                }
            }
            ast::Stmt::Assign { value, .. } => self.expr(value),
            ast::Stmt::Return { value, .. } => {
                if let Some(value) = value {
                    self.expr(value);
                }
            }
            ast::Stmt::Break { .. } | ast::Stmt::Continue { .. } => {}
            ast::Stmt::For {
                var, iter, body, ..
            } => {
                self.expr(iter);
                self.push(Vec::new());
                self.declare(var);
                self.block(body);
                self.pop();
            }
            ast::Stmt::While { cond, body, .. } => {
                self.expr(cond);
                self.block(body);
            }
            ast::Stmt::Expr(expr) => self.expr(expr),
        }
    }

    fn pattern(&mut self, pattern: &ast::Pattern, names: &mut Vec<String>) {
        match pattern {
            ast::Pattern::Wildcard { .. }
            | ast::Pattern::NoneLit { .. }
            | ast::Pattern::Literal { .. } => {}
            ast::Pattern::Or { patterns, .. } => {
                for pattern in patterns {
                    self.pattern(pattern, names);
                }
            }
            ast::Pattern::Struct { fields, .. } => {
                // Only what the inner pattern binds. The field name on the left
                // of `x: y` is not a binding, so it must not shadow a package
                // binding the initializer still reads. A shorthand `x` is
                // parsed as a bare variant pattern and does bind `x`.
                for (_, pattern) in fields {
                    match pattern {
                        ast::Pattern::Variant { path, args, .. }
                            if path.len() == 1 && args.is_empty() =>
                        {
                            names.push(path[0].clone());
                        }
                        _ => self.pattern(pattern, names),
                    }
                }
            }
            ast::Pattern::Variant { args, .. } => {
                for pattern in args {
                    if let ast::Pattern::Variant { path, args, .. } = pattern {
                        if path.len() == 1 && args.is_empty() {
                            names.push(path[0].clone());
                            continue;
                        }
                    }
                    self.pattern(pattern, names);
                }
            }
        }
    }

    fn expr(&mut self, expr: &ast::Expr) {
        match expr {
            ast::Expr::Ident { name, .. } => self.read(name),
            ast::Expr::List { items, .. } => {
                for item in items {
                    self.expr(item);
                }
            }
            ast::Expr::Dict { entries, .. } => {
                for (key, value) in entries {
                    self.expr(key);
                    self.expr(value);
                }
            }
            ast::Expr::Index { base, index, .. } => {
                self.expr(base);
                self.expr(index);
            }
            ast::Expr::Call { callee, args, .. } => {
                self.expr(callee);
                match args {
                    ast::Args::Empty => {}
                    ast::Args::Positional(items) => {
                        for item in items {
                            self.expr(item);
                        }
                    }
                    ast::Args::Named(items) => {
                        for item in items {
                            self.expr(&item.value);
                        }
                    }
                }
            }
            ast::Expr::Field { base, name, .. } => {
                if let ast::Expr::Ident {
                    name: qualifier, ..
                } = base.as_ref()
                {
                    self.qualified.push((qualifier.clone(), name.clone()));
                }
                self.expr(base);
            }
            ast::Expr::Try { value, .. } => self.expr(value),
            ast::Expr::Template { exprs, .. } => {
                for value in exprs {
                    self.expr(value);
                }
            }
            ast::Expr::TaggedTemplate { tag, exprs, .. } => {
                self.expr(tag);
                for value in exprs {
                    self.expr(value);
                }
            }
            ast::Expr::Jsx(element) => self.jsx(element),
            ast::Expr::Lambda { params, body, .. } => {
                self.push(params.iter().map(|param| param.name.clone()).collect());
                match body {
                    ast::LambdaBody::Expr(expr) => self.expr(expr),
                    ast::LambdaBody::Block(block) => self.block(block),
                }
                self.pop();
            }
            ast::Expr::If {
                cond,
                then_block,
                else_branch,
                ..
            } => {
                self.expr(cond);
                self.block(then_block);
                match else_branch {
                    Some(ast::ElseBranch::If(expr)) => self.expr(expr),
                    Some(ast::ElseBranch::Block(block)) => self.block(block),
                    None => {}
                }
            }
            ast::Expr::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee);
                for arm in arms {
                    let mut names = Vec::new();
                    self.pattern(&arm.pattern, &mut names);
                    self.push(names);
                    if let Some(guard) = &arm.guard {
                        self.expr(guard);
                    }
                    match &arm.body {
                        ast::MatchBody::Expr(expr) => self.expr(expr),
                        ast::MatchBody::Block(block) => self.block(block),
                    }
                    self.pop();
                }
            }
            ast::Expr::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ast::Expr::Unary { value, .. } => self.expr(value),
            ast::Expr::Int { .. }
            | ast::Expr::Decimal { .. }
            | ast::Expr::Str { .. }
            | ast::Expr::Bytes { .. }
            | ast::Expr::Bool { .. }
            | ast::Expr::NoneLit { .. } => {}
        }
    }

    fn jsx(&mut self, element: &ast::JsxElement) {
        for attr in &element.attrs {
            if let ast::JsxAttrValue::Expr(expr) = &attr.value {
                self.expr(expr);
            }
        }
        for child in &element.children {
            match child {
                ast::JsxChild::Element(element) => self.jsx(element),
                ast::JsxChild::Text(_) => {}
                ast::JsxChild::Expr(expr) => self.expr(expr),
            }
        }
    }
}

fn check_bindings(
    program: &mut Program,
    diagnostics: &mut Vec<(ModuleId, Diagnostic)>,
    types: &mut TypeTable,
    refs: &mut Refs,
) {
    // Every binding in the program, keyed by (module, index).
    let mut nodes: Vec<(ModuleId, usize)> = Vec::new();
    for (module, info) in program.modules.iter().enumerate() {
        for index in 0..info.bindings.len() {
            nodes.push((module, index));
        }
    }
    if nodes.is_empty() {
        return;
    }

    let mut deps: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()]; // node -> nodes it reads
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()]; // node -> nodes reading it
    for (slot, &(module, index)) in nodes.iter().enumerate() {
        if program.modules[module].is_native {
            continue;
        }
        let ast_index = program.modules[module].bindings[index].ast_index;
        let ast::PackageItem::Binding(decl) = &program.modules[module].ast.items[ast_index] else {
            continue;
        };
        let Some(value) = decl.value.as_ref() else {
            continue;
        };
        let mut scan = IdentScan::new();
        scan.expr(value);
        let checker = Checker::new(program, module);
        let mut seen_names: HashSet<String> = HashSet::new();
        let mut seen_functions: HashSet<usize> = HashSet::new();
        loop {
            let fresh: Vec<String> = scan
                .found
                .iter()
                .filter(|name| !seen_names.contains(*name))
                .cloned()
                .collect();
            if fresh.is_empty() {
                break;
            }
            for name in fresh {
                seen_names.insert(name.clone());
                if let Some((fn_module, info)) = checker.fn_ref(&name) {
                    if fn_module == module && seen_functions.insert(info.ast_index) {
                        if let Some(ast::PackageItem::Fn(decl)) = checker.program.modules[module]
                            .ast
                            .items
                            .get(info.ast_index)
                        {
                            scan.function(decl);
                        }
                    }
                }
            }
        }
        for name in scan.found {
            let Some((dep_module, info)) = checker.binding_ref(&name) else {
                continue;
            };
            let Some(dep_slot) = nodes.iter().position(|&(m, i)| {
                m == dep_module && program.modules[m].bindings[i].ast_index == info.ast_index
            }) else {
                continue;
            };
            if deps[slot].contains(&dep_slot) {
                continue;
            }
            // A self-edge is a cycle, not a no-op: `let a = a + 1`.
            deps[slot].push(dep_slot);
            dependents[dep_slot].push(slot);
        }
        for (qualifier, member) in scan.qualified {
            let Some(dep_module) = checker.package_ref(&qualifier) else {
                continue;
            };
            let Some((owner, info)) = find_public_binding(program, module, dep_module, &member)
            else {
                continue;
            };
            let Some(dep_slot) = nodes.iter().position(|&(m, i)| {
                m == owner && program.modules[m].bindings[i].ast_index == info.ast_index
            }) else {
                continue;
            };
            if deps[slot].contains(&dep_slot) {
                continue;
            }
            deps[slot].push(dep_slot);
            dependents[dep_slot].push(slot);
        }
    }

    // Check a binding only after everything it reads.
    let mut order: Vec<usize> = Vec::new();
    let mut remaining: Vec<usize> = deps.iter().map(|deps| deps.len()).collect();
    let mut queue: std::collections::VecDeque<usize> =
        (0..nodes.len()).filter(|&i| remaining[i] == 0).collect();
    while let Some(slot) = queue.pop_front() {
        order.push(slot);
        for &next in &dependents[slot] {
            remaining[next] -= 1;
            if remaining[next] == 0 {
                queue.push_back(next);
            }
        }
    }
    // Anything left is part of a cycle; report it and check in source order.
    let mut stuck: Vec<usize> = (0..nodes.len()).filter(|i| !order.contains(i)).collect();
    stuck.sort_unstable();
    fn reaches(deps: &[Vec<usize>], from: usize, target: usize) -> bool {
        let mut stack = deps[from].clone();
        let mut seen: HashSet<usize> = HashSet::new();
        while let Some(next) = stack.pop() {
            if next == target {
                return true;
            }
            if seen.insert(next) {
                stack.extend(deps[next].iter().copied());
            }
        }
        false
    }
    for &slot in &stuck {
        let (module, index) = nodes[slot];
        let span = program.modules[module].bindings[index].span;
        let loc = line_col_at(&program.modules[module].source, span.start);
        let message = if reaches(&deps, slot, slot) {
            "this binding is part of an initialization cycle"
        } else {
            "this binding depends on an initialization cycle"
        };
        diagnostics.push((
            module,
            Diagnostic::error(message.to_string(), span, loc.line, loc.col),
        ));
    }
    order.extend(stuck);

    for slot in order {
        let (module_id, index) = nodes[slot];
        if program.modules[module_id].is_native {
            continue;
        }
        let ast_index = program.modules[module_id].bindings[index].ast_index;
        let decl = match &program.modules[module_id].ast.items[ast_index] {
            ast::PackageItem::Binding(decl) => decl.clone(),
            _ => continue,
        };
        let Some(value) = decl.value.as_ref() else {
            continue;
        };
        let annotated = program.modules[module_id].bindings[index].ty.clone();

        let (ty, local_diags, local_types, local_refs) = {
            let mut checker = Checker::new(program, module_id);
            checker.in_package_binding = true;
            let expected = if matches!(annotated, Ty::Error) {
                None
            } else {
                Some(annotated.clone())
            };
            let value_ty = checker.check_expr(value, expected.as_ref());
            if !matches!(annotated, Ty::Error) {
                checker.expect(value.span(), &annotated, &value_ty, " in this binding");
            }
            let ty = if matches!(annotated, Ty::Error) {
                checker.resolve_deep(&value_ty)
            } else {
                annotated
            };
            let (local_diags, local_types, local_refs) = checker.finish();
            (ty, local_diags, local_types, local_refs)
        };

        program.modules[module_id].bindings[index].ty = ty;
        for ((start, end), ty) in local_types {
            types.insert(module_id, (start, end), ty);
        }
        for (_, from, decl_module, decl) in local_refs.iter() {
            refs.insert(module_id, from, (decl_module, decl));
        }
        diagnostics.extend(local_diags.into_iter().map(|d| (module_id, d)));
    }
}

fn check_bodies(
    program: &mut Program,
    diagnostics: &mut Vec<(ModuleId, Diagnostic)>,
    types: &mut TypeTable,
    refs: &mut Refs,
) {
    for module_id in 0..program.modules.len() {
        if program.modules[module_id].is_native {
            continue;
        }
        let source = program.modules[module_id].source.clone();

        // Functions.
        for fn_info in program.modules[module_id].functions.clone() {
            let ast::PackageItem::Fn(decl) =
                &program.modules[module_id].ast.items[fn_info.ast_index]
            else {
                continue;
            };
            let Some(body) = decl.body.as_ref() else {
                continue;
            };
            let decl = decl.clone();
            let (local_diags, local_types, local_refs) = {
                let mut checker = Checker::new(program, module_id);
                checker.fn_generics = fn_info.generics.clone();
                checker.ret = fn_info.ret.clone();
                checker.scopes.push(HashMap::new());
                for (param, (_, ty, _)) in decl.params.iter().zip(fn_info.params.iter()) {
                    checker.declare(&param.name, ty.clone(), false, param.span);
                }
                let body_ty = checker.check_block(body, Some(&fn_info.ret));
                checker.expect(body.span, &fn_info.ret, &body_ty, " as the function result");
                checker.scopes.pop();
                checker.finish()
            };
            for ((start, end), ty) in local_types {
                types.insert(module_id, (start, end), ty);
            }
            for (_, from, decl_module, decl) in local_refs.iter() {
                refs.insert(module_id, from, (decl_module, decl));
            }
            diagnostics.extend(local_diags.into_iter().map(|d| (module_id, d)));
        }

        // Tests.
        for test in program.modules[module_id].tests.clone() {
            let ast::PackageItem::Test(decl) =
                &program.modules[module_id].ast.items[test.ast_index]
            else {
                continue;
            };
            let decl = decl.clone();
            let (local_diags, local_types, local_refs) = {
                let mut checker = Checker::new(program, module_id);
                checker.in_test = true;
                checker.ret = Ty::Unit;
                checker.scopes.push(HashMap::new());
                let body_ty = checker.check_block(&decl.body, Some(&Ty::Unit));
                checker.expect(decl.body.span, &Ty::Unit, &body_ty, " as the test result");
                checker.scopes.pop();
                checker.finish()
            };
            for ((start, end), ty) in local_types {
                types.insert(module_id, (start, end), ty);
            }
            for (_, from, decl_module, decl) in local_refs.iter() {
                refs.insert(module_id, from, (decl_module, decl));
            }
            diagnostics.extend(local_diags.into_iter().map(|d| (module_id, d)));
        }

        let _ = &source;
    }
}

/// Type-check ghost verification syntax: procedure contracts/decreases, ghost
/// `spec` helper bodies, struct/enum invariants, refinement predicates, and
/// model expressions. These are erased from IR/codegen; only diagnostics and
/// the type/ref tables are produced here.
fn check_spec_items(
    program: &Program,
    diagnostics: &mut Vec<(ModuleId, Diagnostic)>,
    types: &mut TypeTable,
    refs: &mut Refs,
) {
    for module_id in 0..program.modules.len() {
        let module = &program.modules[module_id];

        for fn_info in &module.functions {
            let ast::PackageItem::Fn(decl) = &module.ast.items[fn_info.ast_index] else {
                continue;
            };
            check_fn_contracts(program, module_id, fn_info, decl, diagnostics, types, refs);
        }

        for fn_info in &module.ghost_functions {
            let ast::PackageItem::Fn(decl) = &module.ast.items[fn_info.ast_index] else {
                continue;
            };
            check_fn_contracts(program, module_id, fn_info, decl, diagnostics, types, refs);
            if module.is_native {
                continue;
            }
            let Some(body) = decl.body.as_ref() else {
                continue;
            };
            let result = {
                let mut checker = Checker::new(program, module_id);
                checker.in_spec = true;
                checker.fn_generics = fn_info.generics.clone();
                checker.ret = fn_info.ret.clone();
                checker.scopes.push(HashMap::new());
                for (param, (_, ty, _)) in decl.params.iter().zip(fn_info.params.iter()) {
                    checker.declare(&param.name, ty.clone(), false, param.span);
                }
                let body_ty = checker.check_block(body, Some(&fn_info.ret));
                checker.expect(body.span, &fn_info.ret, &body_ty, " as the function result");
                checker.scopes.pop();
                checker.finish()
            };
            absorb_check_result(module_id, result, diagnostics, types, refs);
        }

        for struct_info in &module.structs {
            let ast::PackageItem::Struct(decl) = &module.ast.items[struct_info.ast_index] else {
                continue;
            };
            let Some(invariant) = decl.invariant.as_ref() else {
                continue;
            };
            let result = {
                let mut checker = Checker::new(program, module_id);
                checker.in_spec = true;
                checker.fn_generics = decl.generics.clone();
                checker.scopes.push(HashMap::new());
                let self_ty = Ty::Named(
                    TypeName {
                        module: module_id,
                        name: struct_info.name.clone(),
                    },
                    decl.generics
                        .iter()
                        .map(|generic| Ty::Generic(generic.clone()))
                        .collect(),
                );
                checker.declare_spec_binding("self", self_ty, invariant.span());
                for field in &struct_info.fields {
                    checker.declare_spec_binding(&field.name, field.ty.clone(), invariant.span());
                }
                checker.check_predicate(invariant, invariant.span(), " in this `invariant`");
                checker.scopes.pop();
                checker.finish()
            };
            absorb_check_result(module_id, result, diagnostics, types, refs);
        }

        for enum_info in &module.enums {
            let ast::PackageItem::Enum(decl) = &module.ast.items[enum_info.ast_index] else {
                continue;
            };
            let Some(invariant) = decl.invariant.as_ref() else {
                continue;
            };
            let result = {
                let mut checker = Checker::new(program, module_id);
                checker.in_spec = true;
                checker.fn_generics = decl.generics.clone();
                checker.scopes.push(HashMap::new());
                let self_ty = Ty::Named(
                    TypeName {
                        module: module_id,
                        name: enum_info.name.clone(),
                    },
                    decl.generics
                        .iter()
                        .map(|generic| Ty::Generic(generic.clone()))
                        .collect(),
                );
                checker.declare_spec_binding("self", self_ty, invariant.span());
                checker.check_predicate(invariant, invariant.span(), " in this `invariant`");
                checker.scopes.pop();
                checker.finish()
            };
            absorb_check_result(module_id, result, diagnostics, types, refs);
        }

        for refine_info in &module.refines {
            let ast::PackageItem::Refine(decl) = &module.ast.items[refine_info.ast_index] else {
                continue;
            };
            let result = {
                let mut checker = Checker::new(program, module_id);
                checker.in_spec = true;
                checker.scopes.push(HashMap::new());
                checker.declare_spec_binding(
                    "self",
                    refine_info.base.clone(),
                    decl.predicate.span(),
                );
                checker.check_predicate(
                    &decl.predicate,
                    decl.predicate.span(),
                    " in this `refine` predicate",
                );
                checker.scopes.pop();
                checker.finish()
            };
            absorb_check_result(module_id, result, diagnostics, types, refs);
        }

        for model_info in &module.models {
            let ast::PackageItem::VerifyModel(decl) = &module.ast.items[model_info.ast_index]
            else {
                continue;
            };
            let result = {
                let mut checker = Checker::new(program, module_id);
                checker.in_spec = false;
                checker.scopes.push(HashMap::new());
                let state = model_info.state.clone();
                let action = model_info.action.clone();

                let init_expected = Ty::list(state.clone());
                let context = format!(" in the `init` field of model `{}`", decl.name);
                let before = checker.diags.len();
                let init_ty = checker.check_expr(&decl.init, Some(&init_expected));
                annotate_new_diags(&mut checker, before, &context);
                checker.expect(decl.init.span(), &init_expected, &init_ty, &context);

                let actions_expected = Ty::function(vec![state.clone()], Ty::list(action.clone()));
                let context = format!(" in the `actions` field of model `{}`", decl.name);
                let before = checker.diags.len();
                let actions_ty = checker.check_expr(&decl.actions, Some(&actions_expected));
                annotate_new_diags(&mut checker, before, &context);
                checker.expect(
                    decl.actions.span(),
                    &actions_expected,
                    &actions_ty,
                    &context,
                );

                let step_expected = Ty::function(
                    vec![state.clone(), action.clone()],
                    Ty::option(state.clone()),
                );
                let context = format!(" in the `step` field of model `{}`", decl.name);
                let before = checker.diags.len();
                let step_ty = checker.check_expr(&decl.step, Some(&step_expected));
                annotate_new_diags(&mut checker, before, &context);
                checker.expect(decl.step.span(), &step_expected, &step_ty, &context);

                let check_expected = Ty::function(vec![state], Ty::Bool);
                let context = format!(" in the `check` field of model `{}`", decl.name);
                let before = checker.diags.len();
                let check_ty = checker.check_expr(&decl.check, Some(&check_expected));
                annotate_new_diags(&mut checker, before, &context);
                checker.expect(decl.check.span(), &check_expected, &check_ty, &context);

                checker.scopes.pop();
                checker.finish()
            };
            absorb_check_result(module_id, result, diagnostics, types, refs);
        }
    }
}

fn check_fn_contracts(
    program: &Program,
    module_id: ModuleId,
    fn_info: &FnInfo,
    decl: &ast::FnDecl,
    diagnostics: &mut Vec<(ModuleId, Diagnostic)>,
    types: &mut TypeTable,
    refs: &mut Refs,
) {
    let result = {
        let mut checker = Checker::new(program, module_id);
        checker.in_spec = true;
        checker.fn_generics = fn_info.generics.clone();
        checker.ret = fn_info.ret.clone();
        checker.scopes.push(HashMap::new());
        for (param, (_, ty, _)) in decl.params.iter().zip(fn_info.params.iter()) {
            checker.declare(&param.name, ty.clone(), false, param.span);
        }

        for clause in &decl.clauses {
            let is_ensures = matches!(clause.kind, ast::ClauseKind::Ensures);
            if is_ensures {
                checker.scopes.push(HashMap::new());
                checker.declare_spec_binding("out", fn_info.ret.clone(), clause.span);
            }
            let before = checker.diags.len();
            checker.check_predicate(
                &clause.expr,
                clause.span,
                &format!(" in this `{}` clause", clause.kind.keyword()),
            );
            // Contract diagnostics are reported on the clause span.
            let loc = line_col_at(checker.source, clause.span.start);
            for diagnostic in &mut checker.diags[before..] {
                diagnostic.span = clause.span;
                diagnostic.line = loc.line;
                diagnostic.col = loc.col;
            }
            if is_ensures {
                checker.scopes.pop();
            }
        }

        if let Some(decreases) = &decl.decreases {
            let ty = checker.check_expr(decreases, None);
            let resolved = checker.resolve_deep(&ty);
            if !resolved.is_error() && !is_int_like_type(&resolved) {
                let shown = checker.display_ty(&resolved);
                checker.diag(
                    decreases.span(),
                    format!("`decreases` measure must be an integer, found `{shown}`"),
                );
            }
        }

        checker.scopes.pop();
        checker.finish()
    };
    absorb_check_result(module_id, result, diagnostics, types, refs);
}

fn annotate_new_diags(checker: &mut Checker, before: usize, context: &str) {
    for diagnostic in &mut checker.diags[before..] {
        diagnostic.message.push_str(context);
    }
}

fn is_int_like_type(ty: &Ty) -> bool {
    match ty {
        Ty::Int | Ty::Fixed(_) => true,
        Ty::Result(ok, err) => {
            is_int_like_type(ok)
                && matches!(err.as_ref(), Ty::Named(name, _) if name.name == "NumError")
        }
        _ => false,
    }
}

fn absorb_check_result(
    module_id: ModuleId,
    (local_diags, local_types, local_refs): (Vec<Diagnostic>, HashMap<(usize, usize), Ty>, Refs),
    diagnostics: &mut Vec<(ModuleId, Diagnostic)>,
    types: &mut TypeTable,
    refs: &mut Refs,
) {
    for ((start, end), ty) in local_types {
        types.insert(module_id, (start, end), ty);
    }
    for (_, from, decl_module, decl) in local_refs.iter() {
        refs.insert(module_id, from, (decl_module, decl));
    }
    diagnostics.extend(local_diags.into_iter().map(|d| (module_id, d)));
}

#[derive(Clone)]
struct VarInfo {
    ty: Ty,
    mutable: bool,
    span: Span,
}

struct Checker<'a> {
    program: &'a Program,
    source: &'a str,
    module: ModuleId,
    diags: Vec<Diagnostic>,
    vars: HashMap<u32, Ty>,
    next_var: u32,
    scopes: Vec<HashMap<String, VarInfo>>,
    fn_generics: Vec<String>,
    ret: Ty,
    in_test: bool,
    in_lambda: bool,
    in_package_binding: bool,
    /// True while checking a ghost/spec expression (contracts, invariants,
    /// refinement predicates, models, and `spec` helper bodies). Only here do
    /// ghost `spec` helpers resolve as callable procedures.
    in_spec: bool,
    /// Index of the innermost lambda's parameter scope, when inside one.
    lambda_floor: Option<usize>,
    loop_depth: u32,
    types: HashMap<(usize, usize), Ty>,
    refs: Refs,
}

fn resolve_vars(vars: &HashMap<u32, Ty>, ty: &Ty) -> Ty {
    match ty {
        Ty::Var(id) => match vars.get(id) {
            Some(bound) => resolve_vars(vars, bound),
            None => ty.clone(),
        },
        Ty::List(inner) => Ty::list(resolve_vars(vars, inner)),
        Ty::Set(inner) => Ty::set(resolve_vars(vars, inner)),
        Ty::Option(inner) => Ty::option(resolve_vars(vars, inner)),
        Ty::Dict(value) => Ty::dict(resolve_vars(vars, value)),
        Ty::Map(key, value) => Ty::map(resolve_vars(vars, key), resolve_vars(vars, value)),
        Ty::Result(ok, err) => Ty::result(resolve_vars(vars, ok), resolve_vars(vars, err)),
        Ty::Fn(params, ret) => Ty::function(
            params
                .iter()
                .map(|param| resolve_vars(vars, param))
                .collect(),
            resolve_vars(vars, ret),
        ),
        Ty::FnPtr(params, ret) => Ty::fn_ptr(
            params
                .iter()
                .map(|param| resolve_vars(vars, param))
                .collect(),
            resolve_vars(vars, ret),
        ),
        Ty::Named(name, args) => Ty::Named(
            name.clone(),
            args.iter().map(|arg| resolve_vars(vars, arg)).collect(),
        ),
        other => other.clone(),
    }
}

/// Does this block always leave without producing a value? A tail `return`,
/// `break`, or `continue` does, and so does a tail `if`/`match` whose every
/// branch leaves. A block that diverges is assignable to any expected type.
fn block_diverges(block: &ast::Block) -> bool {
    match block.stmts.last() {
        Some(ast::Stmt::Return { .. } | ast::Stmt::Break { .. } | ast::Stmt::Continue { .. }) => {
            true
        }
        Some(ast::Stmt::Expr(expr)) => expr_diverges(expr),
        _ => false,
    }
}

fn expr_diverges(expr: &ast::Expr) -> bool {
    match expr {
        ast::Expr::If {
            then_block,
            else_branch: Some(else_branch),
            ..
        } => {
            block_diverges(then_block)
                && match else_branch {
                    ast::ElseBranch::Block(block) => block_diverges(block),
                    ast::ElseBranch::If(nested) => expr_diverges(nested),
                }
        }
        ast::Expr::Match { arms, .. } => {
            !arms.is_empty()
                && arms.iter().all(|arm| match &arm.body {
                    MatchBody::Expr(expr) => expr_diverges(expr),
                    MatchBody::Block(block) => block_diverges(block),
                })
        }
        _ => false,
    }
}

fn is_decimal_literal_expr(expr: &ast::Expr) -> bool {
    matches!(expr, ast::Expr::Decimal { .. })
        || matches!(
            expr,
            ast::Expr::Unary {
                op: UnOp::Neg,
                value,
                ..
            } if matches!(value.as_ref(), ast::Expr::Decimal { .. })
        )
}

fn decimal_literal_parts(expr: &ast::Expr) -> Option<(&str, bool)> {
    match expr {
        ast::Expr::Decimal { raw, .. } => Some((raw, false)),
        ast::Expr::Unary {
            op: UnOp::Neg,
            value,
            ..
        } => match value.as_ref() {
            ast::Expr::Decimal { raw, .. } => Some((raw, true)),
            _ => None,
        },
        _ => None,
    }
}

fn decimal_width_hint(ty: &Ty) -> Option<DecimalWidth> {
    match ty {
        Ty::DecimalFixed { width, .. } => Some(*width),
        Ty::Result(ok, _) => decimal_width_hint(ok),
        _ => None,
    }
}

fn needs_context(expr: &ast::Expr) -> bool {
    match expr {
        ast::Expr::Int { .. } | ast::Expr::Decimal { .. } => true,
        ast::Expr::Unary { value, .. } => needs_context(value),
        ast::Expr::Binary { lhs, rhs, .. } => needs_context(lhs) && needs_context(rhs),
        ast::Expr::List { items, .. } => items.iter().any(needs_context),
        ast::Expr::Dict { entries, .. } => entries
            .iter()
            .any(|(key, value)| needs_context(key) || needs_context(value)),
        ast::Expr::Call { callee, args, .. } => {
            let sugar = matches!(
                callee.as_ref(),
                ast::Expr::Ident { name, .. }
                    if matches!(name.as_str(), "Some" | "Ok" | "Err")
            );
            sugar
                && match args {
                    ast::Args::Empty => false,
                    ast::Args::Positional(items) => items.iter().any(needs_context),
                    ast::Args::Named(items) => items.iter().any(|a| needs_context(&a.value)),
                }
        }
        _ => false,
    }
}

impl<'a> Checker<'a> {
    fn new(program: &'a Program, module: ModuleId) -> Self {
        Self {
            program,
            source: &program.modules[module].source,
            module,
            diags: Vec::new(),
            vars: HashMap::new(),
            next_var: 0,
            scopes: Vec::new(),
            fn_generics: Vec::new(),
            ret: Ty::Unit,
            in_test: false,
            in_lambda: false,
            in_package_binding: false,
            in_spec: false,
            lambda_floor: None,
            loop_depth: 0,
            types: HashMap::new(),
            refs: Refs::default(),
        }
    }

    fn has_std_package(&self, package: &str) -> bool {
        self.program.modules[self.module]
            .imports
            .iter()
            .any(|import| self.program.std_package_name(import.module) == Some(package))
    }

    // ------------------------------------------------------------- utilities

    fn diag(&mut self, span: Span, message: impl Into<String>) {
        let loc = line_col_at(self.source, span.start);
        self.diags
            .push(Diagnostic::error(message, span, loc.line, loc.col));
    }

    fn fresh(&mut self) -> Ty {
        let id = self.next_var;
        self.next_var += 1;
        Ty::Var(id)
    }

    fn resolve_deep(&self, ty: &Ty) -> Ty {
        match ty {
            Ty::Var(id) => match self.vars.get(id) {
                Some(bound) => self.resolve_deep(&bound.clone()),
                None => ty.clone(),
            },
            Ty::List(inner) => Ty::list(self.resolve_deep(inner)),
            Ty::Set(inner) => Ty::set(self.resolve_deep(inner)),
            Ty::Dict(value) => Ty::dict(self.resolve_deep(value)),
            Ty::Option(inner) => Ty::option(self.resolve_deep(inner)),
            Ty::Map(key, value) => Ty::map(self.resolve_deep(key), self.resolve_deep(value)),
            Ty::Result(ok, err) => Ty::result(self.resolve_deep(ok), self.resolve_deep(err)),
            Ty::Fn(params, ret) => Ty::function(
                params
                    .iter()
                    .map(|param| self.resolve_deep(param))
                    .collect(),
                self.resolve_deep(ret),
            ),
            Ty::FnPtr(params, ret) => Ty::fn_ptr(
                params
                    .iter()
                    .map(|param| self.resolve_deep(param))
                    .collect(),
                self.resolve_deep(ret),
            ),
            Ty::Named(name, args) => Ty::Named(
                name.clone(),
                args.iter().map(|arg| self.resolve_deep(arg)).collect(),
            ),
            other => other.clone(),
        }
    }

    fn display_ty(&self, ty: &Ty) -> String {
        self.resolve_deep(ty).to_string()
    }

    /// Declare a ghost-only binding (`out`, `self`, or a structural field in an
    /// invariant). It is immutable and lives in the current scope; hover/ref
    /// entries point at the token when it occurs in the checked expression.
    fn declare_spec_binding(&mut self, name: &str, ty: Ty, search: Span) {
        let span = self.name_span(search, name).unwrap_or(search);
        let recorded = self.resolve_deep(&ty);
        self.types.insert((span.start, span.end), recorded);
        self.refs.insert(self.module, span, (self.module, span));
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(
                name.to_string(),
                VarInfo {
                    ty,
                    mutable: false,
                    span,
                },
            );
        }
    }

    fn check_predicate(&mut self, expr: &ast::Expr, span: Span, context: &str) {
        let ty = self.check_expr(expr, Some(&Ty::Bool));
        self.expect(span, &Ty::Bool, &ty, context);
    }

    fn check_loop_clauses(&mut self, invariant: Option<&ast::Expr>, decreases: Option<&ast::Expr>) {
        let previous = self.in_spec;
        self.in_spec = true;
        if let Some(invariant) = invariant {
            self.check_predicate(invariant, invariant.span(), " in this loop `invariant`");
        }
        if let Some(decreases) = decreases {
            let ty = self.check_expr(decreases, None);
            let resolved = self.resolve_deep(&ty);
            if !resolved.is_error() && !is_int_like_type(&resolved) {
                let shown = self.display_ty(&resolved);
                self.diag(
                    decreases.span(),
                    format!("`decreases` measure must be an integer, found `{shown}`"),
                );
            }
        }
        self.in_spec = previous;
    }

    fn prelude_ty(&self, name: &str) -> Ty {
        let module = self.program.prelude().unwrap_or(usize::MAX);
        Ty::Named(
            TypeName {
                module,
                name: name.to_string(),
            },
            Vec::new(),
        )
    }

    fn num_error_ty(&self) -> Ty {
        self.prelude_ty("NumError")
    }

    fn rounding_ty(&self) -> Ty {
        self.prelude_ty("Rounding")
    }

    fn numeric_operand(&mut self, ty: &Ty, span: Span, context: &str) -> Option<(Ty, bool)> {
        let resolved = self.resolve_deep(ty);
        if resolved.is_error() {
            return None;
        }
        let (base, wrapped) = match resolved {
            Ty::Result(ok, err) => {
                let err = self.resolve_deep(&err);
                let expected = self.num_error_ty();
                if !matches!(err, Ty::Error) && err != expected {
                    self.diag(
                        span,
                        format!(
                            "{context} has a Result error type `{err}`; numeric arithmetic requires `NumError`"
                        ),
                    );
                    return None;
                }
                (*ok, true)
            }
            other => (other, false),
        };
        let base = self.resolve_deep(&base);
        if base.is_error() {
            return None;
        }
        if !matches!(
            base,
            Ty::Int | Ty::Fixed(_) | Ty::Decimal | Ty::DecimalFixed { .. }
        ) {
            self.diag(
                span,
                format!(
                    "{context} needs `Int`, `Decimal`, `Decimal<S, W>`, or a fixed-width integer, found `{base}`"
                ),
            );
            return None;
        }
        Some((base, wrapped))
    }

    fn comparison_operand(&mut self, ty: &Ty, span: Span) -> Option<(Ty, bool)> {
        let resolved = self.resolve_deep(ty);
        if resolved.is_error() {
            return None;
        }
        match resolved {
            Ty::Result(ok, err) => {
                let err = self.resolve_deep(&err);
                let expected = self.num_error_ty();
                if !matches!(err, Ty::Error) && err != expected {
                    self.diag(
                        span,
                        "Result operand must be handled with ? or match before comparison"
                            .to_string(),
                    );
                    return None;
                }
                let base = self.resolve_deep(&ok);
                if base.is_error() {
                    return None;
                }
                Some((base, true))
            }
            other => Some((other, false)),
        }
    }

    /// In ghost/spec contexts, checked arithmetic is lowered as a predicate
    /// over the unwrapped result. Keep ordinary code strict.
    fn unwrap_spec_result(&mut self, ty: Ty) -> Ty {
        let resolved = self.resolve_deep(&ty);
        if self.in_spec {
            if let Ty::Result(ok, err) = resolved.clone() {
                let err = self.resolve_deep(&err);
                if err.is_error() || err == self.num_error_ty() {
                    return self.resolve_deep(&ok);
                }
            }
        }
        resolved
    }

    /// Strip a `Result<T, NumError>` to `T` when selecting a literal's target.
    fn literal_target(&self, expected: Option<&Ty>) -> Option<Ty> {
        let mut current = expected?.clone();
        loop {
            match self.resolve_deep(&current) {
                Ty::Result(ok, err) => {
                    let err = self.resolve_deep(&err);
                    if matches!(err, Ty::Error) || err == self.num_error_ty() {
                        current = *ok;
                    } else {
                        return None;
                    }
                }
                Ty::Fixed(kind) => return Some(Ty::Fixed(kind)),
                Ty::Int => return Some(Ty::Int),
                Ty::Decimal => return Some(Ty::Int),
                _ => return None,
            }
        }
    }

    fn check_int_literal(
        &mut self,
        raw: &str,
        negative: bool,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let target = match self.literal_target(expected) {
            Some(target) => target,
            None => Ty::Fixed(FixedInt::I64),
        };
        if let Ty::Fixed(kind) = target {
            if let Err(message) = kind.parse_literal(raw, negative) {
                self.diag(span, message);
            }
            return Ty::Fixed(kind);
        }
        // Legacy `Int` literal handling (including decimal widening).
        let ok = parse_integer_magnitude(raw).is_ok_and(|magnitude| {
            if negative {
                magnitude <= (i64::MAX as u128) + 1
            } else {
                magnitude <= i64::MAX as u128
            }
        });
        if !ok {
            self.diag(
                span,
                "integer literal does not fit in `Int` (i64)".to_string(),
            );
        }
        Ty::Int
    }

    fn decimal_expected_target(&self, expected: Option<&Ty>) -> Option<Ty> {
        let mut current = expected?.clone();
        loop {
            match self.resolve_deep(&current) {
                Ty::Result(ok, err) => {
                    let err = self.resolve_deep(&err);
                    if matches!(err, Ty::Error) || err == self.num_error_ty() {
                        current = *ok;
                    } else {
                        return None;
                    }
                }
                Ty::DecimalFixed { .. } | Ty::Decimal => return Some(self.resolve_deep(&current)),
                _ => return None,
            }
        }
    }

    fn option_decimal_fixed_target(&self, expected: Option<&Ty>) -> Option<(u8, DecimalWidth)> {
        let mut current = expected?.clone();
        loop {
            match self.resolve_deep(&current) {
                Ty::Option(inner) => current = *inner,
                Ty::DecimalFixed { scale, width } => return Some((scale, width)),
                _ => return None,
            }
        }
    }

    fn fixed_decimal_target(&self, expected: Option<&Ty>) -> Option<(u8, DecimalWidth)> {
        match self.decimal_expected_target(expected) {
            Some(Ty::DecimalFixed { scale, width }) => Some((scale, width)),
            _ => None,
        }
    }

    fn check_decimal_literal(
        &mut self,
        raw: &str,
        negative: bool,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        match self.decimal_expected_target(expected) {
            Some(Ty::DecimalFixed { scale, width }) => {
                if let Err(message) = parse_decimal_literal_for(raw, negative, scale, width) {
                    self.diag(span, message);
                }
                Ty::DecimalFixed { scale, width }
            }
            Some(Ty::Decimal) => {
                if let Err(message) = parse_signed_decimal_literal(raw, negative) {
                    self.diag(span, message);
                }
                Ty::Decimal
            }
            _ => match parse_signed_decimal_literal(raw, negative) {
                Ok(literal) => Ty::decimal_fixed(literal.scale, DecimalWidth::I128),
                Err(message) => {
                    self.diag(span, message);
                    Ty::decimal_fixed(0, DecimalWidth::I128)
                }
            },
        }
    }

    fn check_decimal_literal_width(&mut self, expr: &ast::Expr, width: Option<DecimalWidth>) -> Ty {
        let expected = decimal_literal_parts(expr)
            .and_then(|(raw, negative)| parse_signed_decimal_literal(raw, negative).ok())
            .map(|literal| Ty::decimal_fixed(literal.scale, width.unwrap_or(DecimalWidth::I128)));
        self.check_expr(expr, expected.as_ref())
    }

    fn is_int_literal_expr(expr: &ast::Expr) -> bool {
        matches!(expr, ast::Expr::Int { .. })
            || matches!(
                expr,
                ast::Expr::Unary {
                    op: UnOp::Neg,
                    value,
                    ..
                } if matches!(value.as_ref(), ast::Expr::Int { .. })
            )
    }

    fn is_numeric_literal_expr(expr: &ast::Expr) -> bool {
        Self::is_int_literal_expr(expr) || is_decimal_literal_expr(expr)
    }

    /// Check two operands, letting a bare integer literal take its type from
    /// the other operand instead of falling back to the default `I64`.
    fn check_pair_expr(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        expected: Option<&Ty>,
    ) -> (Ty, Ty) {
        let l_lit = Self::is_numeric_literal_expr(lhs);
        let r_lit = Self::is_numeric_literal_expr(rhs);
        if l_lit && r_lit {
            let expected = expected.cloned();
            let left = self.check_expr(lhs, expected.as_ref());
            let right = self.check_expr(rhs, expected.as_ref());
            (left, right)
        } else if l_lit {
            let right = self.check_expr(rhs, None);
            let left = self.check_expr(lhs, Some(&right));
            (left, right)
        } else if r_lit {
            let left = self.check_expr(lhs, None);
            let right = self.check_expr(rhs, Some(&left));
            (left, right)
        } else {
            let l_needs = needs_context(lhs);
            let r_needs = needs_context(rhs);
            if !l_needs && r_needs {
                let left = self.check_expr(lhs, None);
                let right = self.check_expr(rhs, Some(&left));
                (left, right)
            } else if l_needs && !r_needs {
                let right = self.check_expr(rhs, None);
                let left = self.check_expr(lhs, Some(&right));
                (left, right)
            } else {
                let left = self.check_expr(lhs, expected);
                let right_expected = self.resolve_deep(&left);
                if right_expected.is_var() {
                    let right = self.check_expr(rhs, expected);
                    (left, right)
                } else {
                    let right = self.check_expr(rhs, Some(&left));
                    (left, right)
                }
            }
        }
    }

    /// Multiplication combines scales, so a decimal literal keeps its own
    /// written scale while borrowing only the other operand's coefficient width.
    fn check_pair_expr_mul(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        expected: Option<&Ty>,
        expected_width: Option<DecimalWidth>,
    ) -> (Ty, Ty) {
        let l_dec = decimal_literal_parts(lhs).is_some();
        let r_dec = decimal_literal_parts(rhs).is_some();
        if l_dec && r_dec {
            let width = expected
                .and_then(|ty| decimal_width_hint(&self.resolve_deep(ty)))
                .or(expected_width);
            let left = self.check_decimal_literal_width(lhs, width);
            let right = self.check_decimal_literal_width(rhs, width);
            (left, right)
        } else if l_dec && !r_dec {
            let right = self.check_expr(rhs, expected);
            let width = decimal_width_hint(&self.resolve_deep(&right)).or(expected_width);
            let left = self.check_decimal_literal_width(lhs, width);
            (left, right)
        } else if r_dec && !l_dec {
            let left = self.check_expr(lhs, expected);
            let width = decimal_width_hint(&self.resolve_deep(&left)).or(expected_width);
            let right = self.check_decimal_literal_width(rhs, width);
            (left, right)
        } else {
            self.check_pair_expr(lhs, rhs, expected)
        }
    }

    fn int_widens_to_decimal(&self, actual: &Ty, expected: &Ty) -> bool {
        matches!(
            (self.resolve_deep(expected), self.resolve_deep(actual)),
            (Ty::Decimal, Ty::Int)
        )
    }

    fn unify(&mut self, left: &Ty, right: &Ty) -> bool {
        let left = self.resolve_deep(left);
        let right = self.resolve_deep(right);
        match (&left, &right) {
            (Ty::Error, _) | (_, Ty::Error) => true,
            (Ty::Var(a), Ty::Var(b)) if a == b => true,
            (Ty::Var(id), _) => {
                self.vars.insert(*id, right.clone());
                true
            }
            (_, Ty::Var(id)) => {
                self.vars.insert(*id, left.clone());
                true
            }
            (Ty::Int, Ty::Int)
            | (Ty::Decimal, Ty::Decimal)
            | (Ty::JsonNumber, Ty::JsonNumber)
            | (Ty::Bool, Ty::Bool)
            | (Ty::Str, Ty::Str)
            | (Ty::Bytes, Ty::Bytes)
            | (Ty::Unit, Ty::Unit) => true,
            (Ty::Text(a), Ty::Text(b)) => a == b,
            (Ty::Str, Ty::Text(TextType::Utf8)) | (Ty::Text(TextType::Utf8), Ty::Str) => true,
            (Ty::Fixed(a), Ty::Fixed(b)) => a == b,
            (
                Ty::DecimalFixed {
                    scale: sa,
                    width: wa,
                },
                Ty::DecimalFixed {
                    scale: sb,
                    width: wb,
                },
            ) => sa == sb && wa == wb,
            (Ty::Generic(a), Ty::Generic(b)) => a == b,
            (Ty::List(a), Ty::List(b))
            | (Ty::Set(a), Ty::Set(b))
            | (Ty::Option(a), Ty::Option(b))
            | (Ty::Dict(a), Ty::Dict(b)) => self.unify(a, b),
            (Ty::Array(a, da), Ty::Array(b, db)) => da == db && self.unify(a, b),
            (Ty::Map(a1, a2), Ty::Map(b1, b2)) | (Ty::Result(a1, a2), Ty::Result(b1, b2)) => {
                self.unify(a1, b1) && self.unify(a2, b2)
            }
            (Ty::Fn(a1, a2), Ty::Fn(b1, b2)) | (Ty::FnPtr(a1, a2), Ty::FnPtr(b1, b2)) => {
                a1.len() == b1.len()
                    && a1.iter().zip(b1).all(|(x, y)| self.unify(x, y))
                    && self.unify(a2, b2)
            }
            (Ty::Named(a1, a2), Ty::Named(b1, b2)) => {
                a1 == b1 && a2.len() == b2.len() && a2.iter().zip(b2).all(|(x, y)| self.unify(x, y))
            }
            (Ty::Handle(a), Ty::Handle(b)) => a == b,
            _ => false,
        }
    }

    /// A declared `embed` field allows exactly its instantiated field type:
    /// `D` (with `embed f: B`) is assignable to `B`, and to nothing else. No
    /// transitivity, no covariance, no structural inference.
    fn embed_widening(&self, actual: &Ty, expected: &Ty) -> bool {
        // Widening into an inferred type variable would require the lowering
        // pass to reproduce inference before it can insert the projection.
        // Keep that case out of the language: generic parameters do not widen.
        if matches!(expected, Ty::Var(_)) {
            return false;
        }
        let actual = self.resolve_deep(actual);
        let expected = self.resolve_deep(expected);
        match self.program.embed_target(&actual) {
            Some((_, target)) => target == expected,
            None => false,
        }
    }

    fn expect(&mut self, span: Span, expected: &Ty, actual: &Ty, context: &str) {
        // A thin contract pointer can always be wrapped into a closure: the
        // wrapper captures the pointer and takes no environment of its own.
        // The reverse is not implicit; only a direct top-level `fn` reference
        // becomes an `FnPtr` (checked at that expression).
        let wraps_into_closure = matches!(
            (self.resolve_deep(expected), self.resolve_deep(actual)),
            (Ty::Fn(_, _), Ty::FnPtr(_, _))
        );
        if !self.unify(expected, actual)
            && !self.embed_widening(actual, expected)
            && !wraps_into_closure
            && !self.int_widens_to_decimal(actual, expected)
        {
            let expected = self.display_ty(expected);
            let actual = self.display_ty(actual);
            self.diag(
                span,
                format!("expected `{expected}`{context}, found `{actual}`"),
            );
        }
    }

    /// Strict equality for assertions, where widening would compare two host
    /// values of different record types.
    fn expect_same(&mut self, span: Span, left: &Ty, right: &Ty, context: &str) {
        if !self.unify(left, right) {
            let left = self.display_ty(left);
            let right = self.display_ty(right);
            self.diag(span, format!("expected `{left}`{context}, found `{right}`"));
        }
    }

    /// A type containing a closure, contract function pointer, or opaque handle
    /// has no `Eq`, `Ord`, or `Display`, so those operations are rejected
    /// statically.
    fn type_contains_fnptr(&self, ty: &Ty) -> bool {
        let mut seen = HashSet::new();
        type_contains_non_comparable(self.program, ty, &mut seen)
    }

    fn container_holds_function(&self, ty: &Ty) -> bool {
        let closure = |ty: &Ty| matches!(ty, Ty::Fn(_, _));
        // `FnPtr` is contract data, so `Option<FnPtr>`, `Result<FnPtr, E>`,
        // and `FnPtr[N]` are legal. Collections and generic arguments still
        // cannot hold either kind of function.
        let any_fn = |ty: &Ty| matches!(ty, Ty::Fn(_, _) | Ty::FnPtr(_, _));
        match ty {
            Ty::List(inner) | Ty::Set(inner) | Ty::Dict(inner) => any_fn(inner),
            Ty::Option(inner) => closure(inner),
            Ty::Map(key, value) => any_fn(key) || any_fn(value),
            Ty::Result(key, value) => closure(key) || closure(value),
            Ty::Named(_, args) => args.iter().any(any_fn),
            _ => false,
        }
    }

    fn lookup_var(&self, name: &str) -> Option<&VarInfo> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    fn declare(&mut self, name: &str, ty: Ty, mutable: bool, span: Span) {
        let duplicate = self
            .scopes
            .last()
            .is_some_and(|scope| scope.contains_key(name));
        if duplicate {
            self.diag(span, format!("`{name}` is already declared in this scope"));
            return;
        }
        // Editors hover the declaration itself; expression spans cover uses.
        let name_span = self.name_span(span, name).unwrap_or(span);
        let recorded = self.resolve_deep(&ty);
        self.types
            .insert((name_span.start, name_span.end), recorded);
        // A declaration is also a reference to itself, so tooling can resolve
        // it even when the local is never read.
        self.refs
            .insert(self.module, name_span, (self.module, name_span));
        let scope = self.scopes.last_mut().expect("a scope is always open");
        scope.insert(
            name.to_string(),
            VarInfo {
                ty,
                mutable,
                span: name_span,
            },
        );
    }

    /// Declare a local introduced in a body (`let`, a pattern, a `for`, or a
    /// lambda parameter). Function parameters are named-checked when their
    /// declaration is resolved.
    fn declare_local(&mut self, name: &str, ty: Ty, mutable: bool, span: Span) {
        if !is_snake_case(name) {
            let name_span = self.name_span(span, name).unwrap_or(span);
            self.diag(name_span, format!("variable `{name}` must be `snake_case`"));
        }
        self.declare(name, ty, mutable, span);
    }

    /// Look up a struct visible from this module: local first, then a
    /// destructured import, then the prelude. A `package.Type` qualifier is
    /// handled by the caller.
    fn struct_ref(&self, name: &str) -> Option<(&'a StructInfo, TypeName)> {
        let program = self.program;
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
            if let Some((owner, decl)) =
                find_public_struct(program, self.module, module, &target_name)
            {
                return Some((
                    decl,
                    TypeName {
                        module: owner,
                        name: decl.name.clone(),
                    },
                ));
            }
        }
        // Std-owned structs live in the compiler core prelude.
        if let Some((pkg, item)) = std_imported_item(program, self.module, name) {
            if crate::std_catalog::has_type(pkg, &item) {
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
            if let Some(module) = program.prelude() {
                if let Some((owner, decl)) = find_public_struct(program, self.module, module, name)
                {
                    return Some((
                        decl,
                        TypeName {
                            module: owner,
                            name: decl.name.clone(),
                        },
                    ));
                }
            }
        }
        None
    }

    fn handle_ref(&self, name: &str) -> Option<&'a HandleInfo> {
        let program = self.program;
        if let Some(decl) = program.find_handle(self.module, name) {
            return Some(decl);
        }
        if let Some((module, target_name)) = destructured_import(program, self.module, name) {
            if let Some((_, decl)) = find_public_handle(program, self.module, module, &target_name)
            {
                return Some(decl);
            }
        }
        if let Some(module) = program.prelude() {
            if let Some((_, decl)) = find_public_handle(program, self.module, module, name) {
                return Some(decl);
            }
        }
        None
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
            if let Some((owner, decl)) =
                find_public_enum(program, self.module, module, &target_name)
            {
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
            if crate::std_catalog::has_type(pkg, &item) {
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
            if let Some(module) = program.prelude() {
                if let Some((owner, decl)) = find_public_enum(program, self.module, module, name) {
                    return Some((
                        decl,
                        TypeName {
                            module: owner,
                            name: decl.name.clone(),
                        },
                    ));
                }
            }
        }
        None
    }

    /// Package-level function visible from this module, with the module that
    /// declares it (needed for generic substitution and lowering).
    fn fn_ref(&self, name: &str) -> Option<(ModuleId, &'a FnInfo)> {
        let program = self.program;
        if let Some(decl) = program.find_fn(self.module, name) {
            return Some((self.module, decl));
        }
        if let Some((module, target_name)) = destructured_import(program, self.module, name) {
            if let Some((owner, decl)) = find_public_fn(program, self.module, module, &target_name)
            {
                return Some((owner, decl));
            }
        }
        if self.in_spec {
            if let Some(decl) = program.find_ghost_fn(self.module, name) {
                return Some((self.module, decl));
            }
            if let Some((module, target_name)) = destructured_import(program, self.module, name) {
                if let Some((owner, decl)) =
                    find_public_ghost_fn(program, self.module, module, &target_name)
                {
                    return Some((owner, decl));
                }
            }
        }
        None
    }

    fn binding_ref(&self, name: &str) -> Option<(ModuleId, &'a BindingInfo)> {
        let program = self.program;
        if let Some(decl) = program.find_binding(self.module, name) {
            return Some((self.module, decl));
        }
        if let Some((module, target_name)) = destructured_import(program, self.module, name) {
            if let Some((owner, decl)) =
                find_public_binding(program, self.module, module, &target_name)
            {
                return Some((owner, decl));
            }
        }
        None
    }

    /// Module bound to a package qualifier (`money` from `import money …`).
    fn package_ref(&self, name: &str) -> Option<ModuleId> {
        qualifier_module(self.program, self.module, name)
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
                let subst: Subst = decl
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

    // ------------------------------------------------------------ statements

    fn check_block(&mut self, block: &ast::Block, expected_last: Option<&Ty>) -> Ty {
        self.scopes.push(HashMap::new());
        let count = block.stmts.len();
        let mut last = None;

        for (index, stmt) in block.stmts.iter().enumerate() {
            let is_last = index + 1 == count;
            match stmt {
                ast::Stmt::Let {
                    mutable,
                    name,
                    ty,
                    value,
                    span,
                } => {
                    let declared = match ty {
                        Some(ty) => {
                            let declared = crate::check::resolve_type(
                                self.program,
                                self.module,
                                &self.fn_generics,
                                ty,
                                false,
                                true,
                                &mut self.diags,
                                &mut self.refs,
                            );
                            let value_ty = self.check_expr(value, Some(&declared));
                            self.expect(value.span(), &declared, &value_ty, " in this binding");
                            declared
                        }
                        None => self.check_expr(value, None),
                    };
                    self.declare_local(name, declared, *mutable, *span);
                    last = None;
                }
                ast::Stmt::Assign { name, value, span } => {
                    match self.lookup_var(name) {
                        Some(info) => {
                            if !info.mutable {
                                self.diag(
                                    *span,
                                    format!("`{name}` is immutable; declare it with `:=`"),
                                );
                            } else {
                                let ty = info.ty.clone();
                                let value_ty = self.check_expr(value, Some(&ty));
                                self.expect(value.span(), &ty, &value_ty, " in this assignment");
                            }
                        }
                        None => {
                            if self.binding_ref(name).is_some() {
                                self.diag(
                                    *span,
                                    format!("`{name}` is immutable; package-level bindings cannot be assigned"),
                                );
                            } else {
                                self.diag(*span, format!("unknown variable `{name}`"));
                            }
                        }
                    }
                    last = None;
                }
                ast::Stmt::LetDestructure {
                    mutable,
                    path,
                    fields,
                    value,
                    span,
                } => {
                    let value_ty = self.check_expr(value, None);
                    let value_ty = self.resolve_deep(&value_ty);
                    match &value_ty {
                        Ty::Named(type_name, args) => {
                            let Some(decl) = self.program.struct_of(type_name) else {
                                self.diag(*span, "destructuring needs a struct value".to_string());
                                return Ty::Error;
                            };
                            let decl = decl.clone();
                            let type_name = type_name.clone();
                            let args = args.clone();
                            self.check_struct_pattern_path(path, &type_name, *span);
                            let subst: Subst = decl
                                .generics
                                .iter()
                                .cloned()
                                .zip(args.iter().cloned())
                                .collect();
                            self.check_destructure_fields(
                                &type_name, &subst, fields, *mutable, *span,
                            );
                        }
                        Ty::Error => {}
                        other => {
                            let shown = self.display_ty(other);
                            self.diag(
                                *span,
                                format!("destructuring needs a struct value, found `{shown}`"),
                            );
                        }
                    }
                    last = None;
                }
                ast::Stmt::Break { span } => {
                    if self.loop_depth == 0 {
                        self.diag(*span, "`break` is only valid inside a loop");
                    }
                    last = None;
                }
                ast::Stmt::Continue { span } => {
                    if self.loop_depth == 0 {
                        self.diag(*span, "`continue` is only valid inside a loop");
                    }
                    last = None;
                }
                ast::Stmt::Return { value, span } => {
                    match value {
                        Some(value) => {
                            let ret = self.ret.clone();
                            let value_ty = self.check_expr(value, Some(&ret));
                            self.expect(value.span(), &ret, &value_ty, " in this `return`");
                        }
                        None => {
                            if !self.unify(&self.ret.clone(), &Ty::Unit) {
                                let ret = self.display_ty(&self.ret.clone());
                                self.diag(*span, format!("`return` needs a value of type `{ret}`"));
                            }
                        }
                    }
                    last = None;
                }
                ast::Stmt::For {
                    var,
                    iter,
                    invariant,
                    decreases,
                    body,
                    span,
                } => {
                    let iter_ty = self.check_expr(iter, None);
                    // Loop invariants are spec expressions; `for` element
                    // bindings are intentionally not in scope in the invariant.
                    self.check_loop_clauses(invariant.as_ref(), decreases.as_ref());
                    // `for` walks a List's elements, a Set's elements, a Map's keys,
                    // or a Dict's keys.
                    let element = match self.resolve_deep(&iter_ty) {
                        Ty::List(inner) => Some(*inner),
                        Ty::Map(key, _) => Some(*key),
                        Ty::Dict(_) => Some(Ty::Text(TextType::Utf8)),
                        Ty::Set(inner) => Some(*inner),
                        Ty::Error => None,
                        other => {
                            let other = self.display_ty(&other);
                            self.diag(
                                iter.span(),
                                format!(
                                    "`for` needs a `List`, `Set`, `Map`, or `Dict`, found `{other}`"
                                ),
                            );
                            None
                        }
                    };
                    if let Some(element) = element {
                        self.scopes.push(HashMap::new());
                        self.declare_local(var, element, false, *span);
                        self.loop_depth += 1;
                        let body_ty = self.check_block(body, None);
                        self.loop_depth -= 1;
                        if !self.unify(&body_ty, &Ty::Unit) {
                            let body_ty = self.display_ty(&body_ty);
                            self.diag(
                                body.span,
                                format!("a loop body must not produce a value, found `{body_ty}`"),
                            );
                        }
                        self.scopes.pop();
                    }
                    last = None;
                }
                ast::Stmt::While {
                    cond,
                    invariant,
                    decreases,
                    body,
                    ..
                } => {
                    let cond_ty = self.check_expr(cond, Some(&Ty::Bool));
                    self.expect(cond.span(), &Ty::Bool, &cond_ty, " in a `while` condition");
                    self.check_loop_clauses(invariant.as_ref(), decreases.as_ref());
                    self.loop_depth += 1;
                    let body_ty = self.check_block(body, None);
                    self.loop_depth -= 1;
                    if !self.unify(&body_ty, &Ty::Unit) {
                        let body_ty = self.display_ty(&body_ty);
                        self.diag(
                            body.span,
                            format!("a loop body must not produce a value, found `{body_ty}`"),
                        );
                    }
                    last = None;
                }
                ast::Stmt::Expr(expr) => {
                    let expected = if is_last { expected_last } else { None };
                    last = Some(self.check_expr(expr, expected));
                }
            }
        }

        self.scopes.pop();
        if block_diverges(block) {
            return expected_last.cloned().unwrap_or(Ty::Unit);
        }
        last.unwrap_or(Ty::Unit)
    }

    // ----------------------------------------------------------- expressions

    fn check_expr(&mut self, expr: &ast::Expr, expected: Option<&Ty>) -> Ty {
        let ty = self.check_expr_shallow(expr, expected);
        // Bind any inference variables to the expected type before recording,
        // so the IR (and therefore the emitters) never sees `?` placeholders
        // that were actually resolved by the surrounding context.
        if let Some(expected) = expected {
            let expected = expected.clone();
            let _ = self.unify(&expected, &ty);
        }
        let expected_is_error = expected.is_some_and(|ty| contains_error(&self.resolve_deep(ty)));
        let resolved = self.resolve_deep(&ty);
        // Only report where a container is introduced. Reads, `if`, and
        // `match` reuse a type the inner expression already reported.
        let introduces_container = matches!(
            expr,
            ast::Expr::List { .. }
                | ast::Expr::Dict { .. }
                | ast::Expr::Call { .. }
                | ast::Expr::Jsx(_)
        );
        if introduces_container && !expected_is_error && self.container_holds_function(&resolved) {
            let message = if matches!(&resolved, Ty::Named(..)) {
                "a nominal type cannot hold a function type argument"
            } else {
                "a function cannot be stored inside a collection or `Option`/`Result`"
            };
            self.diag(expr.span(), message.to_string());
        }
        self.record_type(expr, &ty);
        ty
    }

    /// Checking is done per function, but an expression can be recorded before
    /// inference settles it: `map.empty().insert(k, v)` records the empty map
    /// while its key and value are still variables. Resolve every recorded type
    /// with the final bindings so the IR never sees a stale `Var`.
    fn finish(self) -> (Vec<Diagnostic>, HashMap<(usize, usize), Ty>, Refs) {
        let Checker {
            mut diags,
            source,
            vars,
            types,
            refs,
            ..
        } = self;
        let resolved: HashMap<(usize, usize), Ty> = types
            .into_iter()
            .map(|(span, ty)| (span, resolve_vars(&vars, &ty)))
            .collect();
        // A variable that never got bound means inference ran out of clues
        // (`let m = map.empty()`); say so here instead of emitting an
        // `unknown` type that only the host compiler rejects.
        let mut reported: Vec<usize> = Vec::new();
        for ((start, _), ty) in &resolved {
            if !mentions_any_var(ty) || reported.contains(start) {
                continue;
            }
            reported.push(*start);
            let loc = line_col_at(source, *start);
            diags.push(Diagnostic::error(
                "cannot infer this type; annotate the binding".to_string(),
                Span::new(*start, *start),
                loc.line,
                loc.col,
            ));
        }
        (diags, resolved, refs)
    }

    /// Find the first occurrence of `name` inside `span`, on a word boundary.
    fn name_span(&self, span: Span, name: &str) -> Option<Span> {
        let text = self.source.get(span.start..span.end)?;
        let mut from = 0;
        while let Some(index) = text[from..].find(name) {
            let start = from + index;
            let end = start + name.len();
            let before = text[..start].chars().next_back();
            let after = text[end..].chars().next();
            let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '_');
            if boundary(before) && boundary(after) {
                return Some(Span::new(span.start + start, span.start + end));
            }
            from = end;
        }
        None
    }

    fn record_type_token(
        &mut self,
        span: Span,
        name: &str,
        type_name: &TypeName,
        declaration: Span,
    ) {
        let token = self.name_token(span, name);
        self.refs
            .insert(self.module, token, (type_name.module, declaration));
    }

    /// Span of `name` as written in `span`: the last path segment before any
    /// argument list, so references point at the token rather than the whole
    /// expression (`Shape.Circle(1)` -> `Circle`).
    fn name_token(&self, span: Span, name: &str) -> Span {
        let text = self.source.get(span.start..span.end).unwrap_or_default();
        let head = text.split('(').next().unwrap_or(text);
        let start = head.rfind(name).unwrap_or(0);
        Span::new(span.start + start, span.start + start + name.len())
    }

    fn record_type(&mut self, expr: &ast::Expr, ty: &Ty) {
        let span = expr.span();
        let resolved = self.resolve_deep(ty);
        self.types.insert((span.start, span.end), resolved);
    }

    fn check_expr_shallow(&mut self, expr: &ast::Expr, expected: Option<&Ty>) -> Ty {
        match expr {
            ast::Expr::Int { raw, span } => self.check_int_literal(raw, false, *span, expected),
            ast::Expr::Decimal { raw, span } => {
                self.check_decimal_literal(raw, false, *span, expected)
            }
            ast::Expr::Str { .. } => Ty::Text(TextType::Utf8),
            ast::Expr::Bytes { .. } => Ty::Bytes,
            ast::Expr::Bool { .. } => Ty::Bool,
            ast::Expr::NoneLit { .. } => match expected.map(|ty| self.resolve_deep(ty)) {
                Some(Ty::Option(inner)) => Ty::option(*inner),
                // `return None` inside a lambda is checked against the lambda's
                // own, still unbound result variable; bind it to `Option<_>`.
                // Any other unbound variable is a generic argument waiting for
                // an annotation, and guessing here turns one error into several.
                Some(Ty::Var(id))
                    if self.in_lambda
                        && matches!(self.resolve_deep(&self.ret), Ty::Var(ret) if ret == id) =>
                {
                    Ty::option(self.fresh())
                }
                Some(other) => {
                    let other = other.to_string();
                    self.diag(expr.span(), format!("expected `{other}`, found `None`"));
                    Ty::Error
                }
                None => Ty::option(self.fresh()),
            },
            ast::Expr::Ident { name, span } => match self.lookup_var(name).cloned() {
                Some(info) => {
                    self.refs
                        .insert(self.module, *span, (self.module, info.span));
                    // Captures are snapshotted at lambda creation by lowering.
                    self.resolve_deep(&info.ty)
                }

                None => {
                    if let Some((module, binding)) = self.binding_ref(name) {
                        self.refs.insert(self.module, *span, (module, binding.span));
                        binding.ty.clone()
                    } else if let Some((module, decl)) = self.fn_ref(name) {
                        self.refs.insert(self.module, *span, (module, decl.span));
                        if !decl.generics.is_empty() {
                            self.diag(
                                *span,
                                format!(
                                    "`{name}` is generic; wrap it in a lambda to use it as a value"
                                ),
                            );
                            Ty::Error
                        } else {
                            let params: Vec<Ty> =
                                decl.params.iter().map(|(_, ty, _)| ty.clone()).collect();
                            let wants_ptr = matches!(
                                expected.map(|ty| self.resolve_deep(ty)),
                                Some(Ty::FnPtr(_, _))
                            );
                            if wants_ptr {
                                if !decl.is_api {
                                    self.diag(
                                        *span,
                                        format!(
                                            "`{name}` cannot be used as a contract function pointer; declare it `api {name} :: ...`"
                                        ),
                                    );
                                    Ty::Error
                                } else {
                                    Ty::fn_ptr(params, decl.ret.clone())
                                }
                            } else {
                                Ty::function(params, decl.ret.clone())
                            }
                        }
                    } else {
                        let message = if name == "handle" && self.in_package_binding {
                            "unknown variable `handle`; if you meant an opaque handle, write `api Name :: handle`".to_string()
                        } else {
                            format!("unknown variable `{name}`")
                        };
                        self.diag(*span, message);
                        Ty::Error
                    }
                }
            },
            ast::Expr::List { items, span } => self.check_list(items, *span, expected),
            ast::Expr::Dict { entries, span } => self.check_dict(entries, *span, expected),
            ast::Expr::Index { base, index, span } => self.check_index(base, index, *span),
            ast::Expr::Call { callee, args, span } => {
                self.check_call(callee, args, *span, expected)
            }
            ast::Expr::Field { base, name, span } => self.check_field(base, name, *span),
            ast::Expr::Try { value, span } => self.check_try(value, *span),
            ast::Expr::Template { exprs, .. } => {
                for inner in exprs {
                    let inner_ty = self.check_expr(inner, None);
                    self.require_value(inner.span(), &inner_ty);
                    let resolved = self.resolve_deep(&inner_ty);
                    if contains_function(&resolved) || self.type_contains_fnptr(&resolved) {
                        self.diag(
                            inner.span(),
                            "a value containing a function or opaque handle cannot be interpolated"
                                .to_string(),
                        );
                    }
                }
                Ty::Text(TextType::Utf8)
            }
            ast::Expr::TaggedTemplate {
                tag, exprs, span, ..
            } => self.check_tagged(tag, exprs, *span),
            ast::Expr::Jsx(element) => self.check_jsx(element),
            ast::Expr::Lambda { params, body, span } => {
                self.check_closure(params, body, *span, expected)
            }
            ast::Expr::If {
                cond,
                then_block,
                else_branch,
                span,
            } => self.check_if(cond, then_block, else_branch.as_ref(), *span, expected),
            ast::Expr::Match {
                scrutinee,
                arms,
                span,
            } => self.check_match(scrutinee, arms, *span, expected),
            ast::Expr::Binary { op, lhs, rhs, span } => {
                self.check_binary(*op, lhs, rhs, *span, expected)
            }
            ast::Expr::Unary { op, value, span } => self.check_unary(*op, value, *span, expected),
        }
    }

    fn check_list(&mut self, items: &[ast::Expr], span: Span, expected: Option<&Ty>) -> Ty {
        if let Some(Ty::Array(element, dims)) = expected.map(|ty| self.resolve_deep(ty)) {
            if items.len() != dims[0] as usize {
                self.diag(
                    span,
                    format!(
                        "this array has {} element(s); its type fixes the length at {}",
                        items.len(),
                        dims[0]
                    ),
                );
            }
            let item_expected = if dims.len() == 1 {
                (*element).clone()
            } else {
                Ty::Array(element.clone(), dims[1..].to_vec())
            };
            for item in items {
                let item_ty = self.check_expr(item, Some(&item_expected));
                self.expect(
                    item.span(),
                    &item_expected,
                    &item_ty,
                    " in this array element",
                );
            }
            return Ty::Array(element, dims);
        }
        if let Some(Ty::List(element)) = expected.map(|ty| self.resolve_deep(ty)) {
            for item in items {
                let item_ty = self.check_expr(item, Some(element.as_ref()));
                self.expect(
                    item.span(),
                    element.as_ref(),
                    &item_ty,
                    " in this list element",
                );
            }
            return Ty::list(*element);
        }
        if items.is_empty() {
            self.diag(
                span,
                "cannot infer the element type of an empty list; annotate the binding".to_string(),
            );
            return Ty::Error;
        }
        let mut element = self.check_expr(&items[0], None);
        for item in &items[1..] {
            let item_ty = self.check_expr(item, Some(&element));
            let element_res = self.resolve_deep(&element);
            let item_res = self.resolve_deep(&item_ty);
            if matches!(
                (&element_res, &item_res),
                (Ty::Int, Ty::Decimal) | (Ty::Decimal, Ty::Int)
            ) {
                element = Ty::Decimal;
            } else {
                self.expect(item.span(), &element, &item_ty, " in this list element");
            }
        }
        Ty::list(element)
    }

    fn check_dict(
        &mut self,
        entries: &[(ast::Expr, ast::Expr)],
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        if let Some(Ty::Dict(value)) = expected.map(|ty| self.resolve_deep(ty)) {
            for (key, entry) in entries {
                let key_ty = self.check_expr(key, Some(&Ty::Text(TextType::Utf8)));
                self.expect(
                    key.span(),
                    &Ty::Text(TextType::Utf8),
                    &key_ty,
                    " as a dict key",
                );
                let entry_ty = self.check_expr(entry, Some(value.as_ref()));
                self.expect(
                    entry.span(),
                    value.as_ref(),
                    &entry_ty,
                    " in this dict value",
                );
            }
            return Ty::dict(*value);
        }
        if entries.is_empty() {
            self.diag(
                span,
                "cannot infer the value type of an empty dict; annotate the binding".to_string(),
            );
            return Ty::Error;
        }
        for (key, _) in entries {
            let key_ty = self.check_expr(key, Some(&Ty::Text(TextType::Utf8)));
            self.expect(
                key.span(),
                &Ty::Text(TextType::Utf8),
                &key_ty,
                " as a dict key",
            );
        }
        let mut value = self.check_expr(&entries[0].1, None);
        for (_, entry) in &entries[1..] {
            let entry_ty = self.check_expr(entry, Some(&value));
            let value_res = self.resolve_deep(&value);
            let entry_res = self.resolve_deep(&entry_ty);
            if matches!(
                (&value_res, &entry_res),
                (Ty::Int, Ty::Decimal) | (Ty::Decimal, Ty::Int)
            ) {
                value = Ty::Decimal;
            } else {
                self.expect(entry.span(), &value, &entry_ty, " in this dict value");
            }
        }
        Ty::dict(value)
    }

    fn check_index(&mut self, base: &ast::Expr, index: &ast::Expr, span: Span) -> Ty {
        let base_ty = self.check_expr(base, None);
        let base_ty = self.resolve_deep(&base_ty);
        let (expected, element) = match &base_ty {
            Ty::List(inner) => (Ty::Fixed(FixedInt::U64), *inner.clone()),
            Ty::Array(inner, dims) => {
                let element = if dims.len() == 1 {
                    *inner.clone()
                } else {
                    Ty::Array(inner.clone(), dims[1..].to_vec())
                };
                (Ty::Fixed(FixedInt::U64), element)
            }
            Ty::Text(kind) => (Ty::Fixed(FixedInt::U64), Ty::Text(*kind)),
            Ty::Map(key, value) => (*key.clone(), *value.clone()),
            Ty::Dict(value) => (Ty::Text(TextType::Utf8), *value.clone()),
            Ty::Error => return Ty::Error,
            other => {
                self.diag(span, format!("`{other}` cannot be indexed"));
                return Ty::Error;
            }
        };
        let index_ty = self.check_expr(index, Some(&expected));
        self.expect_same(index.span(), &expected, &index_ty, " as an index");
        Ty::option(element)
    }

    fn check_binary(
        &mut self,
        op: BinOp,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let operand_hint = expected.and_then(|ty| {
            let resolved = self.resolve_deep(ty);
            match resolved {
                Ty::Result(ok, _) => {
                    let ok = self.resolve_deep(&ok);
                    if matches!(op, BinOp::Mul) && matches!(ok, Ty::DecimalFixed { .. }) {
                        None
                    } else {
                        Some(ok)
                    }
                }
                Ty::Fixed(_) | Ty::Int | Ty::Decimal => Some(resolved),
                Ty::DecimalFixed { .. } if !matches!(op, BinOp::Mul) => Some(resolved),
                _ => None,
            }
        });
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                let mul_width_hint = if matches!(op, BinOp::Mul) {
                    match self.decimal_expected_target(expected) {
                        Some(Ty::DecimalFixed { width, .. }) => Some(width),
                        _ => None,
                    }
                } else {
                    None
                };
                let (left_raw, right_raw) = if matches!(op, BinOp::Mul) {
                    self.check_pair_expr_mul(lhs, rhs, operand_hint.as_ref(), mul_width_hint)
                } else {
                    self.check_pair_expr(lhs, rhs, operand_hint.as_ref())
                };
                let left = self.resolve_deep(&left_raw);
                let right = self.resolve_deep(&right_raw);
                let Some((left_base, left_wrapped)) =
                    self.numeric_operand(&left, lhs.span(), "arithmetic")
                else {
                    return Ty::Error;
                };
                let Some((right_base, right_wrapped)) =
                    self.numeric_operand(&right, rhs.span(), "arithmetic")
                else {
                    return Ty::Error;
                };
                let error = self.num_error_ty();
                match (&left_base, &right_base) {
                    (Ty::Fixed(a), Ty::Fixed(b)) => {
                        let _ = (left_wrapped, right_wrapped);
                        if a == b {
                            Ty::result(Ty::Fixed(*a), error)
                        } else {
                            self.diag(
                                span,
                                format!(
                                    "arithmetic needs both sides to have the same fixed-width type, found `{}` and `{}`",
                                    a.name(),
                                    b.name()
                                ),
                            );
                            Ty::Error
                        }
                    }
                    (Ty::Fixed(_), _) | (_, Ty::Fixed(_)) => {
                        let left_name = self.display_ty(&left);
                        let right_name = self.display_ty(&right);
                        self.diag(
                            span,
                            format!(
                                "no implicit conversion between `{left_name}` and `{right_name}`; convert explicitly"
                            ),
                        );
                        Ty::Error
                    }
                    (
                        Ty::DecimalFixed {
                            scale: ls,
                            width: lw,
                        },
                        Ty::DecimalFixed {
                            scale: rs,
                            width: rw,
                        },
                    ) => {
                        if lw != rw {
                            self.diag(
                                span,
                                format!(
                                    "arithmetic needs both sides to have the same Decimal width, found `{}` and `{}`",
                                    lw.name(),
                                    rw.name()
                                ),
                            );
                            return Ty::Error;
                        }
                        let width = *lw;
                        if matches!(op, BinOp::Mul) {
                            let scale = *ls as u16 + *rs as u16;
                            if scale > 28 {
                                self.diag(
                                    span,
                                    "Decimal multiplication scale exceeds 28".to_string(),
                                );
                                return Ty::Error;
                            }
                            Ty::result(Ty::decimal_fixed(scale as u8, width), error)
                        } else if *ls != *rs {
                            self.diag(
                                span,
                                format!(
                                    "arithmetic needs both sides to have the same Decimal scale, found `{}` and `{}`",
                                    ls, rs
                                ),
                            );
                            Ty::Error
                        } else {
                            Ty::result(Ty::decimal_fixed(*ls, width), error)
                        }
                    }
                    (Ty::DecimalFixed { .. }, _) | (_, Ty::DecimalFixed { .. }) => {
                        let left_name = self.display_ty(&left);
                        let right_name = self.display_ty(&right);
                        self.diag(
                            span,
                            format!(
                                "no implicit conversion between `{left_name}` and `{right_name}`; convert explicitly"
                            ),
                        );
                        Ty::Error
                    }
                    (Ty::Int, Ty::Int) => {
                        let _ = (left_wrapped, right_wrapped);
                        Ty::result(Ty::Int, error)
                    }
                    _ => {
                        let _ = (left_wrapped, right_wrapped);
                        Ty::result(Ty::Decimal, error)
                    }
                }
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
                let (left_raw, right_raw) = self.check_pair_expr(lhs, rhs, operand_hint.as_ref());
                let left = self.resolve_deep(&left_raw);
                let right = self.resolve_deep(&right_raw);
                let name = match op {
                    BinOp::BitAnd => "&",
                    BinOp::BitOr => "|",
                    _ => "^",
                };
                match (&left, &right) {
                    (Ty::Fixed(a), Ty::Fixed(b)) if a == b => Ty::Fixed(*a),
                    (Ty::Fixed(a), Ty::Fixed(b)) => {
                        self.diag(
                            span,
                            format!(
                                "`{name}` needs both sides to have the same fixed-width type, found `{}` and `{}`",
                                a.name(),
                                b.name()
                            ),
                        );
                        Ty::Error
                    }
                    _ => {
                        let shown_left = self.display_ty(&left);
                        let shown_right = self.display_ty(&right);
                        self.diag(
                            span,
                            format!(
                                "`{name}` needs fixed-width integers, found `{shown_left}` and `{shown_right}`"
                            ),
                        );
                        Ty::Error
                    }
                }
            }
            BinOp::Shl | BinOp::Shr => {
                let left_raw = self.check_expr(lhs, operand_hint.as_ref());
                let left = self.resolve_deep(&left_raw);
                let shift_ty = Ty::Fixed(FixedInt::U64);
                let right_raw = self.check_expr(rhs, Some(&shift_ty));
                let right = self.resolve_deep(&right_raw);
                if let Ty::Fixed(kind) = left {
                    self.expect(rhs.span(), &shift_ty, &right, " as a shift count");
                    Ty::Fixed(kind)
                } else {
                    let shown = self.display_ty(&left);
                    self.diag(
                        span,
                        format!("shift needs a fixed-width integer on the left, found `{shown}`"),
                    );
                    Ty::Error
                }
            }
            BinOp::Eq | BinOp::Ne => {
                let (left_raw, right_raw) = self.check_pair_expr(lhs, rhs, None);
                let (left, left_wrapped, right, right_wrapped) = if self.in_spec {
                    (
                        self.unwrap_spec_result(left_raw),
                        false,
                        self.unwrap_spec_result(right_raw),
                        false,
                    )
                } else {
                    let Some((left, left_wrapped)) = self.comparison_operand(&left_raw, lhs.span())
                    else {
                        return Ty::Error;
                    };
                    let Some((right, right_wrapped)) =
                        self.comparison_operand(&right_raw, rhs.span())
                    else {
                        return Ty::Error;
                    };
                    (left, left_wrapped, right, right_wrapped)
                };
                if matches!(left, Ty::Result(_, _)) || matches!(right, Ty::Result(_, _)) {
                    self.diag(
                        span,
                        "Result operand must be handled with ? or match before comparison"
                            .to_string(),
                    );
                    return Ty::Bool;
                }
                if contains_function(&left)
                    || contains_function(&right)
                    || self.type_contains_fnptr(&left)
                    || self.type_contains_fnptr(&right)
                {
                    self.diag(
                        span,
                        "values containing a function or opaque handle cannot be compared"
                            .to_string(),
                    );
                    return Ty::Bool;
                }
                let numeric_mix = matches!(
                    (&left, &right),
                    (Ty::Int, Ty::Decimal) | (Ty::Decimal, Ty::Int)
                );
                if !numeric_mix && !self.unify(&left, &right) {
                    self.diag(
                        span,
                        format!(
                            "cannot compare `{}` with `{}`",
                            self.display_ty(&left),
                            self.display_ty(&right)
                        ),
                    );
                }
                if left_wrapped || right_wrapped {
                    let error = self.num_error_ty();
                    Ty::result(Ty::Bool, error)
                } else {
                    Ty::Bool
                }
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let (left_raw, right_raw) = self.check_pair_expr(lhs, rhs, None);
                let (left, left_wrapped, right, right_wrapped) = if self.in_spec {
                    (
                        self.unwrap_spec_result(left_raw),
                        false,
                        self.unwrap_spec_result(right_raw),
                        false,
                    )
                } else {
                    let Some((left, left_wrapped)) = self.comparison_operand(&left_raw, lhs.span())
                    else {
                        return Ty::Error;
                    };
                    let Some((right, right_wrapped)) =
                        self.comparison_operand(&right_raw, rhs.span())
                    else {
                        return Ty::Error;
                    };
                    (left, left_wrapped, right, right_wrapped)
                };
                if matches!(left, Ty::Result(_, _)) || matches!(right, Ty::Result(_, _)) {
                    self.diag(
                        span,
                        "Result operand must be handled with ? or match before comparison"
                            .to_string(),
                    );
                    return Ty::Bool;
                }
                if contains_function(&left)
                    || contains_function(&right)
                    || self.type_contains_fnptr(&left)
                    || self.type_contains_fnptr(&right)
                {
                    self.diag(
                        span,
                        "values containing a function or opaque handle cannot be ordered"
                            .to_string(),
                    );
                    return Ty::Bool;
                }
                let comparable = matches!(
                    left,
                    Ty::Int
                        | Ty::Fixed(_)
                        | Ty::Decimal
                        | Ty::DecimalFixed { .. }
                        | Ty::JsonNumber
                        | Ty::Str
                        | Ty::Text(_)
                        | Ty::Bytes
                ) && matches!(
                    right,
                    Ty::Int
                        | Ty::Fixed(_)
                        | Ty::Decimal
                        | Ty::DecimalFixed { .. }
                        | Ty::JsonNumber
                        | Ty::Str
                        | Ty::Text(_)
                        | Ty::Bytes
                );
                let numeric_mix = matches!(
                    (&left, &right),
                    (Ty::Int, Ty::Decimal) | (Ty::Decimal, Ty::Int)
                );
                if !comparable || (!numeric_mix && !self.unify(&left, &right)) {
                    self.diag(
                        span,
                        format!(
                            "comparison needs both sides to be the same fixed-width integer, Decimal<S, W>, text, or Bytes, found `{}` and `{}`",
                            self.display_ty(&left),
                            self.display_ty(&right)
                        ),
                    );
                }
                if left_wrapped || right_wrapped {
                    let error = self.num_error_ty();
                    Ty::result(Ty::Bool, error)
                } else {
                    Ty::Bool
                }
            }
            BinOp::And | BinOp::Or => {
                let left_raw = self.check_expr(lhs, Some(&Ty::Bool));
                let right_raw = self.check_expr(rhs, Some(&Ty::Bool));
                let left = self.resolve_deep(&left_raw);
                let right = self.resolve_deep(&right_raw);
                self.expect(
                    lhs.span(),
                    &Ty::Bool,
                    &left,
                    " on the left of this operator",
                );
                self.expect(
                    rhs.span(),
                    &Ty::Bool,
                    &right,
                    " on the right of this operator",
                );
                Ty::Bool
            }
        }
    }

    fn check_unary(
        &mut self,
        op: UnOp,
        value: &ast::Expr,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        if matches!(op, UnOp::Neg) {
            match value {
                ast::Expr::Int {
                    raw,
                    span: lit_span,
                } => {
                    let target = self.check_int_literal(raw, true, *lit_span, expected);
                    self.record_type(value, &target);
                    return target;
                }
                ast::Expr::Decimal {
                    raw,
                    span: lit_span,
                } => {
                    let target = self.check_decimal_literal(raw, true, *lit_span, expected);
                    self.record_type(value, &target);
                    return target;
                }
                _ => {}
            }
        }
        if matches!(op, UnOp::BitNot) {
            let ty = self.check_expr(value, expected);
            let resolved = self.resolve_deep(&ty);
            return match resolved {
                Ty::Fixed(kind) => Ty::Fixed(kind),
                other => {
                    let shown = self.display_ty(&other);
                    self.diag(
                        span,
                        format!("`~` needs a fixed-width integer, found `{shown}`"),
                    );
                    Ty::Error
                }
            };
        }
        let ty = self.check_expr(value, None);
        let resolved = self.resolve_deep(&ty);
        match op {
            UnOp::Not => {
                self.expect(span, &Ty::Bool, &resolved, " after `!`");
                Ty::Bool
            }
            UnOp::Neg => {
                let Some((base, wrapped)) = self.numeric_operand(&resolved, value.span(), "`-`")
                else {
                    return Ty::Error;
                };
                let error = self.num_error_ty();
                let _ = wrapped;
                match base {
                    Ty::Int => Ty::result(Ty::Int, error),
                    Ty::Fixed(kind) => Ty::result(Ty::Fixed(kind), error),
                    Ty::Decimal => Ty::result(Ty::Decimal, error),
                    Ty::DecimalFixed { scale, width } => {
                        Ty::result(Ty::decimal_fixed(scale, width), error)
                    }
                    _ => Ty::Error,
                }
            }
            UnOp::BitNot => unreachable!(),
        }
    }

    fn check_if(
        &mut self,
        cond: &ast::Expr,
        then_block: &ast::Block,
        else_branch: Option<&ast::ElseBranch>,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let cond_ty = self.check_expr(cond, Some(&Ty::Bool));
        self.expect(cond.span(), &Ty::Bool, &cond_ty, " in an `if` condition");
        let then_diverges = block_diverges(then_block);
        let then_ty = self.check_block(then_block, expected);

        match else_branch {
            None => {
                if then_diverges {
                    // The branch leaves, but the condition may still be false.
                    return Ty::Unit;
                }
                if !self.unify(&then_ty, &Ty::Unit) {
                    let then_ty = self.display_ty(&then_ty);
                    self.diag(
                        span,
                        format!("this `if` produces `{then_ty}` but has no `else` branch"),
                    );
                }
                Ty::Unit
            }
            Some(ast::ElseBranch::Block(block)) => {
                let else_diverges = block_diverges(block);
                let else_expected = expected.cloned().or_else(|| {
                    (!then_diverges && !matches!(then_ty, Ty::Unit | Ty::Error))
                        .then(|| then_ty.clone())
                });
                let else_ty = self.check_block(block, else_expected.as_ref());
                self.combine_branches(
                    block.span,
                    then_ty,
                    then_diverges,
                    else_ty,
                    else_diverges,
                    expected,
                )
            }
            Some(ast::ElseBranch::If(nested)) => {
                let else_diverges = expr_diverges(nested);
                let else_expected = expected.cloned().or_else(|| {
                    (!then_diverges && !matches!(then_ty, Ty::Unit | Ty::Error))
                        .then(|| then_ty.clone())
                });
                let else_ty = self.check_expr(nested, else_expected.as_ref());
                self.combine_branches(
                    nested.span(),
                    then_ty,
                    then_diverges,
                    else_ty,
                    else_diverges,
                    expected,
                )
            }
        }
    }

    /// Type an `if`/`else` from its branches. A branch that never produces a
    /// value (it ends in `return`) does not constrain the result.
    fn combine_branches(
        &mut self,
        span: Span,
        then_ty: Ty,
        then_diverges: bool,
        else_ty: Ty,
        else_diverges: bool,
        expected: Option<&Ty>,
    ) -> Ty {
        let widen_expected = |checker: &Self, ty: Ty| -> Ty {
            if let Some(expected) = expected {
                if matches!(
                    (checker.resolve_deep(expected), checker.resolve_deep(&ty)),
                    (Ty::Decimal, Ty::Int)
                ) {
                    return Ty::Decimal;
                }
            }
            ty
        };
        match (then_diverges, else_diverges) {
            (true, true) => expected.cloned().unwrap_or(Ty::Unit),
            (true, false) => widen_expected(self, else_ty),
            (false, true) => widen_expected(self, then_ty),
            (false, false) => {
                let then_resolved = self.resolve_deep(&then_ty);
                let else_resolved = self.resolve_deep(&else_ty);
                if matches!(
                    (&then_resolved, &else_resolved),
                    (Ty::Int, Ty::Decimal) | (Ty::Decimal, Ty::Int)
                ) {
                    return Ty::Decimal;
                }
                self.expect_same(span, &then_ty, &else_ty, " in this `else` branch");
                widen_expected(self, then_ty)
            }
        }
    }

    fn check_try(&mut self, value: &ast::Expr, span: Span) -> Ty {
        let ret_expected = match self.resolve_deep(&self.ret.clone()) {
            Ty::Option(_) | Ty::Result(_, _) => Some(self.resolve_deep(&self.ret.clone())),
            _ => None,
        };
        let inner = self.check_expr(value, ret_expected.as_ref());
        match self.resolve_deep(&inner) {
            Ty::Option(inner_ty) => {
                let ret = self.resolve_deep(&self.ret.clone());
                match ret {
                    Ty::Option(_) => *inner_ty,
                    Ty::Var(id) => {
                        // A lambda without an annotated return type: `?` fixes it.
                        let fresh = self.fresh();
                        self.vars.insert(id, Ty::option(fresh));
                        *inner_ty
                    }
                    _ => {
                        self.diag(
                            span,
                            "`?` on an `Option` needs the enclosing method to return `Option`",
                        );
                        Ty::Error
                    }
                }
            }
            Ty::Result(ok, err) => {
                let ret = self.resolve_deep(&self.ret.clone());
                match ret {
                    Ty::Var(id) => {
                        let ok_fresh = self.fresh();
                        self.vars.insert(id, Ty::result(ok_fresh, (*err).clone()));
                        *ok
                    }
                    Ty::Result(_, ret_err) => {
                        self.expect_same(span, &ret_err, &err, " as the error type of this method");
                        *ok
                    }
                    _ => {
                        self.diag(
                            span,
                            "`?` on a `Result` needs the enclosing method to return `Result`",
                        );
                        Ty::Error
                    }
                }
            }
            Ty::Error => Ty::Error,
            other => {
                let other = other.to_string();
                self.diag(
                    span,
                    format!("`?` needs an `Option` or `Result`, found `{other}`"),
                );
                Ty::Error
            }
        }
    }

    fn constructors_of(&self, ty: &Ty) -> Option<Vec<(String, Vec<Ty>)>> {
        match self.resolve_deep(ty) {
            Ty::Bool => Some(vec![
                ("true".to_string(), Vec::new()),
                ("false".to_string(), Vec::new()),
            ]),
            Ty::Option(inner) => Some(vec![
                ("Some".to_string(), vec![*inner]),
                ("None".to_string(), Vec::new()),
            ]),
            Ty::Result(ok, err) => Some(vec![
                ("Ok".to_string(), vec![*ok]),
                ("Err".to_string(), vec![*err]),
            ]),
            Ty::Named(name, args) => {
                if let Some(decl) = self.program.struct_of(&name) {
                    let subst: Subst = decl
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    let payload = decl
                        .fields
                        .iter()
                        .map(|field| substitute(&field.ty, &subst))
                        .collect();
                    return Some(vec![("__struct".to_string(), payload)]);
                }
                if let Some(decl) = self.program.enum_of(&name) {
                    let subst: Subst = decl
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    let variants = decl
                        .variants
                        .iter()
                        .map(|variant| {
                            (
                                variant.name.clone(),
                                variant
                                    .payload
                                    .iter()
                                    .map(|payload| substitute(payload, &subst))
                                    .collect(),
                            )
                        })
                        .collect();
                    return Some(variants);
                }
                None
            }
            _ => None,
        }
    }

    fn normalize_patterns(&self, pattern: &Pattern, ty: &Ty) -> Vec<ExPat> {
        match pattern {
            Pattern::Wildcard { .. } => vec![ExPat::Wild],
            Pattern::NoneLit { .. } => vec![ExPat::Ctor("None".to_string(), Vec::new())],
            Pattern::Literal { value, .. } => match value.as_ref() {
                ast::Expr::Bool { value, .. } => {
                    vec![ExPat::Ctor(value.to_string(), Vec::new())]
                }
                _ => vec![ExPat::Ctor(
                    format!(
                        "__lit:{}",
                        literal_pattern_key(value, &self.resolve_deep(ty)).unwrap_or_default()
                    ),
                    Vec::new(),
                )],
            },
            Pattern::Or { patterns, .. } => patterns
                .iter()
                .flat_map(|inner| self.normalize_patterns(inner, ty))
                .collect(),
            Pattern::Struct { fields, .. } => {
                let Some(ctors) = self.constructors_of(ty) else {
                    return vec![ExPat::Wild];
                };
                let Some((_, payload)) = ctors.first() else {
                    return vec![ExPat::Wild];
                };
                let mut rows = vec![Vec::new()];
                for (index, field_ty) in payload.iter().enumerate() {
                    let field_name = match self.resolve_deep(ty) {
                        Ty::Named(name, _) => self
                            .program
                            .struct_of(&name)
                            .and_then(|decl| decl.fields.get(index))
                            .map(|field| field.name.clone()),
                        _ => None,
                    };
                    let subpatterns = field_name
                        .and_then(|field_name| {
                            fields
                                .iter()
                                .find(|(name, _)| *name == field_name)
                                .map(|(_, pattern)| pattern)
                        })
                        .map(|pattern| self.normalize_patterns(pattern, field_ty))
                        .unwrap_or_else(|| vec![ExPat::Wild]);
                    let mut next = Vec::new();
                    for row in &rows {
                        for pat in &subpatterns {
                            let mut extended = row.clone();
                            extended.push(pat.clone());
                            next.push(extended);
                        }
                    }
                    rows = next;
                }
                rows.into_iter()
                    .map(|args| ExPat::Ctor("__struct".to_string(), args))
                    .collect()
            }
            Pattern::Variant { path, args, .. } => {
                let name = path.last().cloned().unwrap_or_default();
                let Some(ctors) = self.constructors_of(ty) else {
                    return vec![ExPat::Wild];
                };
                let Some((_, payload)) = ctors.iter().find(|(variant, _)| *variant == name) else {
                    if path.len() == 1 && args.is_empty() {
                        return vec![ExPat::Wild];
                    }
                    return vec![ExPat::Wild];
                };
                let mut rows = vec![Vec::new()];
                for (index, payload_ty) in payload.iter().enumerate() {
                    let subpatterns = args
                        .get(index)
                        .map(|pattern| self.normalize_patterns(pattern, payload_ty))
                        .unwrap_or_else(|| vec![ExPat::Wild]);
                    let mut next = Vec::new();
                    for row in &rows {
                        for pat in &subpatterns {
                            let mut extended = row.clone();
                            extended.push(pat.clone());
                            next.push(extended);
                        }
                    }
                    rows = next;
                }
                rows.into_iter()
                    .map(|args| ExPat::Ctor(name.clone(), args))
                    .collect()
            }
        }
    }

    fn exhaustive_rows(&self, patterns: &[Pattern], types: &[Ty]) -> bool {
        if types.is_empty() {
            return !patterns.is_empty();
        }
        let rows: Vec<Vec<ExPat>> = patterns
            .iter()
            .flat_map(|pattern| {
                self.normalize_patterns(pattern, &types[0])
                    .into_iter()
                    .map(|head| vec![head])
                    .collect::<Vec<_>>()
            })
            .collect();
        let mut rows: Vec<Vec<ExPat>> = rows;
        for row in &mut rows {
            // Single-column rows only here; nested columns are built when
            // specializing constructors below.
            while row.len() < types.len() {
                row.push(ExPat::Wild);
            }
        }
        self.exhaustive_matrix(&rows, types, 0)
    }

    fn exhaustive_matrix(&self, rows: &[Vec<ExPat>], types: &[Ty], depth: usize) -> bool {
        if depth > 256 {
            return false;
        }
        if rows
            .iter()
            .any(|row| row.iter().all(|pat| matches!(pat, ExPat::Wild)))
        {
            return true;
        }
        let Some((first_ty, rest_types)) = types.split_first() else {
            return !rows.is_empty();
        };
        let Some(ctors) = self.constructors_of(first_ty) else {
            let narrowed: Vec<Vec<ExPat>> = rows
                .iter()
                .filter_map(|row| {
                    let (head, tail) = row.split_first()?;
                    if matches!(head, ExPat::Wild) {
                        Some(tail.to_vec())
                    } else {
                        None
                    }
                })
                .collect();
            if narrowed.is_empty() {
                return false;
            }
            return self.exhaustive_matrix(&narrowed, rest_types, depth + 1);
        };
        for (name, payload) in &ctors {
            let mut specialized: Vec<Vec<ExPat>> = Vec::new();
            for row in rows {
                let Some((head, tail)) = row.split_first() else {
                    continue;
                };
                match head {
                    ExPat::Wild => {
                        let mut new_row = vec![ExPat::Wild; payload.len()];
                        new_row.extend_from_slice(tail);
                        specialized.push(new_row);
                    }
                    ExPat::Ctor(ctor, args) if ctor == name => {
                        let mut new_row = args.clone();
                        while new_row.len() < payload.len() {
                            new_row.push(ExPat::Wild);
                        }
                        new_row.truncate(payload.len());
                        new_row.extend_from_slice(tail);
                        specialized.push(new_row);
                    }
                    _ => {}
                }
            }
            let mut next_types = payload.clone();
            next_types.extend_from_slice(rest_types);
            if !self.exhaustive_matrix(&specialized, &next_types, depth + 1) {
                return false;
            }
        }
        true
    }

    fn check_match(
        &mut self,
        scrutinee: &ast::Expr,
        arms: &[ast::MatchArm],
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let scrutinee_ty = self.check_expr(scrutinee, None);
        let scrutinee_ty = self.resolve_deep(&scrutinee_ty);

        let variants = self.variants_of(&scrutinee_ty);
        if variants.is_none() {
            // A struct can still be matched with field patterns, and a scalar
            // with literal patterns; anything else has nothing to dispatch on.
            let has_literal = arms
                .iter()
                .any(|arm| pattern_contains_literal(&arm.pattern));
            let structural = (matches!(scrutinee_ty, Ty::Named(..))
                && arms.iter().all(|arm| {
                    matches!(
                        arm.pattern,
                        Pattern::Struct { .. } | Pattern::Variant { .. } | Pattern::Wildcard { .. }
                    )
                }))
                || has_literal;
            if !structural {
                let shown = self.display_ty(&scrutinee_ty);
                self.diag(
                    span,
                    format!("`match` needs an enum value, found `{shown}`"),
                );
                return Ty::Error;
            }
        }
        let mut unguarded_patterns: Vec<Pattern> = Vec::new();
        let mut result: Option<Ty> = None;
        let mut seen_literals: HashMap<String, Span> = HashMap::new();
        let mut saw_irrefutable = false;

        for arm in arms {
            for (literal, literal_span) in literal_pattern_alternatives(&arm.pattern) {
                if let Some(key) = literal_pattern_key(literal, &scrutinee_ty) {
                    if let std::collections::hash_map::Entry::Vacant(entry) =
                        seen_literals.entry(key)
                    {
                        entry.insert(literal_span);
                    } else {
                        self.diag(
                            literal_span,
                            "duplicate literal pattern in this `match`".to_string(),
                        );
                    }
                }
                if saw_irrefutable {
                    self.diag(
                        literal_span,
                        "match arm is unreachable after an earlier irrefutable pattern".to_string(),
                    );
                }
            }
            // A guarded arm cannot close the match: the guard may be false.
            let mut ignored_covered: Vec<String> = Vec::new();
            let mut bindings = Vec::new();
            let irrefutable = self.bind_pattern(
                &arm.pattern,
                &scrutinee_ty,
                &mut bindings,
                &mut ignored_covered,
            );
            if arm.guard.is_none() {
                if irrefutable {
                    saw_irrefutable = true;
                }
                unguarded_patterns.push(arm.pattern.clone());
            }

            self.scopes.push(HashMap::new());
            for (name, ty) in bindings {
                self.declare_local(&name, ty, false, arm.pattern.span());
            }
            if let Some(guard) = &arm.guard {
                let guard_ty = self.check_expr(guard, Some(&Ty::Bool));
                self.expect(guard.span(), &Ty::Bool, &guard_ty, " in a match guard");
            }
            let body_diverges = match &arm.body {
                MatchBody::Expr(expr) => expr_diverges(expr),
                MatchBody::Block(block) => block_diverges(block),
            };
            let arm_expected = result.clone().or_else(|| expected.cloned());
            let body_ty = match &arm.body {
                MatchBody::Expr(expr) => self.check_expr(expr, arm_expected.as_ref()),
                MatchBody::Block(block) => self.check_block(block, arm_expected.as_ref()),
            };
            self.scopes.pop();

            if body_diverges {
                continue;
            }
            let widen_expected = |checker: &Self, ty: Ty| -> Ty {
                if let Some(expected) = expected {
                    if matches!(
                        (checker.resolve_deep(expected), checker.resolve_deep(&ty)),
                        (Ty::Decimal, Ty::Int)
                    ) {
                        return Ty::Decimal;
                    }
                }
                ty
            };
            match &result {
                None => result = Some(widen_expected(self, body_ty)),
                Some(existing) => {
                    let existing = existing.clone();
                    let existing_resolved = self.resolve_deep(&existing);
                    let body_resolved = self.resolve_deep(&body_ty);
                    if matches!(
                        (&existing_resolved, &body_resolved),
                        (Ty::Int, Ty::Decimal) | (Ty::Decimal, Ty::Int)
                    ) {
                        result = Some(Ty::Decimal);
                    } else {
                        self.expect_same(
                            arm.pattern.span(),
                            &existing,
                            &body_ty,
                            " in this match arm",
                        );
                        result = Some(widen_expected(self, existing));
                    }
                }
            }
        }

        if !scrutinee_ty.is_error() {
            let rows =
                self.exhaustive_rows(&unguarded_patterns, std::slice::from_ref(&scrutinee_ty));
            if !rows {
                self.diag(span, "`match` is not exhaustive".to_string());
            }
        }

        result.unwrap_or_else(|| expected.cloned().unwrap_or(Ty::Unit))
    }

    fn check_literal_pattern(&mut self, expr: &ast::Expr, ty: &Ty, span: Span) {
        let resolved = self.resolve_deep(ty);
        if resolved.is_error() {
            return;
        }
        let mismatch = |checker: &mut Self, expected: &str| {
            let shown = checker.display_ty(&resolved);
            checker.diag(
                span,
                format!("literal pattern of type `{expected}` cannot match `{shown}`"),
            );
        };
        match expr {
            ast::Expr::Bool { .. } => {
                if !matches!(resolved, Ty::Bool) {
                    mismatch(self, "Bool");
                }
            }
            ast::Expr::Int { raw, .. } => match resolved {
                Ty::Fixed(kind) => {
                    if let Err(message) = kind.parse_literal(raw, false) {
                        self.diag(span, message);
                    }
                }
                _ => mismatch(self, "fixed-width integer"),
            },
            ast::Expr::Unary {
                op: UnOp::Neg,
                value,
                ..
            } => match value.as_ref() {
                ast::Expr::Int { raw, .. } => match resolved {
                    Ty::Fixed(kind) => {
                        if let Err(message) = kind.parse_literal(raw, true) {
                            self.diag(span, message);
                        }
                    }
                    _ => mismatch(self, "fixed-width integer"),
                },
                ast::Expr::Decimal { raw, .. } => match resolved {
                    Ty::DecimalFixed { scale, width } => {
                        if let Err(message) = parse_decimal_literal_for(raw, true, scale, width) {
                            self.diag(span, message);
                        }
                    }
                    Ty::Decimal => {
                        if let Err(message) = parse_signed_decimal_literal(raw, true) {
                            self.diag(span, message);
                        }
                    }
                    _ => mismatch(self, "Decimal"),
                },
                _ => self.diag(span, "expected a literal pattern".to_string()),
            },
            ast::Expr::Decimal { raw, .. } => match resolved {
                Ty::DecimalFixed { scale, width } => {
                    if let Err(message) = parse_decimal_literal_for(raw, false, scale, width) {
                        self.diag(span, message);
                    }
                }
                Ty::Decimal => {
                    if let Err(message) = parse_signed_decimal_literal(raw, false) {
                        self.diag(span, message);
                    }
                }
                _ => mismatch(self, "Decimal"),
            },
            ast::Expr::Str { .. } => {
                if !matches!(resolved, Ty::Text(TextType::Utf8) | Ty::Str) {
                    mismatch(self, "Utf8");
                }
            }
            ast::Expr::Bytes { .. } => {
                if !matches!(resolved, Ty::Bytes) {
                    mismatch(self, "Bytes");
                }
            }
            _ => self.diag(span, "expected a literal pattern".to_string()),
        }
    }

    /// Bind a pattern, returning true when it is a catch-all.
    fn bind_pattern(
        &mut self,
        pattern: &Pattern,
        ty: &Ty,
        bindings: &mut Vec<(String, Ty)>,
        covered: &mut Vec<String>,
    ) -> bool {
        match pattern {
            Pattern::Wildcard { .. } => true,
            Pattern::Struct { path, fields, span } => {
                let Ty::Named(type_name, args) = self.resolve_deep(ty) else {
                    let shown = self.display_ty(ty);
                    self.diag(
                        *span,
                        format!("a struct pattern needs a struct value, found `{shown}`"),
                    );
                    return false;
                };
                let Some(decl) = self.program.struct_of(&type_name).cloned() else {
                    self.diag(*span, format!("`{}` is not a struct", type_name.name));
                    return false;
                };
                self.check_struct_pattern_path(path, &type_name, *span);
                let subst: Subst = decl
                    .generics
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect();
                let mut irrefutable = true;
                for (field, pattern) in fields {
                    let Some(declared) = decl.fields.iter().find(|f| f.name == *field) else {
                        self.diag(
                            *span,
                            format!("`{}` has no field `{field}`", type_name.name),
                        );
                        continue;
                    };
                    let field_ty = substitute(&declared.ty, &subst);
                    if !self.bind_pattern(pattern, &field_ty, bindings, covered) {
                        irrefutable = false;
                    }
                }
                irrefutable
            }
            Pattern::Or { patterns, span } => {
                // Every alternative must bind the same names with the same types,
                // because the arm's body is shared.
                let mut shared: Option<Vec<(String, Ty)>> = None;
                let mut catch_all = false;
                for alternative in patterns {
                    let mut alternative_bindings = Vec::new();
                    if self.bind_pattern(alternative, ty, &mut alternative_bindings, covered) {
                        catch_all = true;
                    }
                    match &shared {
                        None => shared = Some(alternative_bindings),
                        Some(first) => {
                            let same = first.len() == alternative_bindings.len()
                                && first.iter().all(|(name, first_ty)| {
                                    alternative_bindings.iter().any(|(other, other_ty)| {
                                        other == name && other_ty == first_ty
                                    })
                                });
                            if !same {
                                self.diag(
                                    *span,
                                    "every or-pattern alternative must bind the same names"
                                        .to_string(),
                                );
                            }
                        }
                    }
                }
                bindings.extend(shared.unwrap_or_default());
                catch_all
            }
            Pattern::NoneLit { .. } => {
                covered.push("None".to_string());
                false
            }
            Pattern::Literal { value, span } => {
                self.check_literal_pattern(value, ty, *span);
                false
            }
            Pattern::Variant { path, args, span } => {
                let name = path.last().cloned().unwrap_or_default();
                // `Role.Admin` and `pkg.Role.Admin` are accepted, but a prefix
                // must name the enum being matched instead of being ignored.
                self.check_pattern_prefix(path, ty, *span);
                let variants = self.variants_of(ty);
                let found = variants
                    .as_ref()
                    .and_then(|variants| variants.iter().find(|(variant, _)| *variant == name));

                if let Some((_, payload)) = found {
                    let resolved = self.resolve_deep(ty);
                    let target = match &resolved {
                        Ty::Named(type_name, _) => {
                            self.program.enum_of(type_name).and_then(|decl| {
                                decl.variants
                                    .iter()
                                    .find(|variant| variant.name == name)
                                    .map(|variant| (type_name.module, variant.span))
                            })
                        }
                        _ => None,
                    };
                    if let Some(target) = target {
                        self.refs
                            .insert(self.module, self.name_token(*span, &name), target);
                    }
                    covered.push(name.clone());
                    if payload.len() != args.len() {
                        self.diag(
                            *span,
                            format!(
                                "variant `{name}` expects {} value(s), found {}",
                                payload.len(),
                                args.len()
                            ),
                        );
                    }
                    // A payload is matched on its own: a wildcard there says the
                    // arm accepts any payload of this variant, not that the arm
                    // covers the other variants. Its own coverage list is
                    // therefore discarded, and the arm never closes the match.
                    let mut payload_covered: Vec<String> = Vec::new();
                    for (pattern, payload_ty) in args.iter().zip(payload.iter()) {
                        self.bind_pattern(pattern, payload_ty, bindings, &mut payload_covered);
                    }
                    false
                } else if path.len() == 1 && args.is_empty() {
                    // A bare name inside a pattern binds the matched value.
                    bindings.push((name, ty.clone()));
                    true
                } else {
                    self.diag(*span, format!("unknown variant `{name}`"));
                    false
                }
            }
        }
    }

    fn check_struct_pattern_path(&mut self, path: &[String], type_name: &TypeName, span: Span) {
        let matches = match path {
            [name] => self
                .struct_ref(name)
                .is_some_and(|(_, resolved)| resolved == *type_name),
            [package, name] => match self.package_ref(package) {
                Some(module) => self
                    .qualified_struct(module, name)
                    .is_some_and(|(_, resolved)| resolved == *type_name),
                None => {
                    self.diag(span, format!("unknown package `{package}`"));
                    return;
                }
            },
            _ => {
                self.diag(
                    span,
                    "struct pattern paths have at most two segments: `package.Struct`".to_string(),
                );
                return;
            }
        };
        if matches {
            if let Some(decl) = self.program.struct_of(type_name) {
                let index = path.len().saturating_sub(1);
                if let Some(token) = path_segment_token(self.source, span, path, index) {
                    self.refs
                        .insert(self.module, token, (type_name.module, decl.span));
                }
            }
        }
        if !matches {
            let written = path.join(".");
            self.diag(
                span,
                format!(
                    "`{written}` does not name the matched struct `{}`",
                    type_name.name
                ),
            );
        }
    }

    fn check_destructure_fields(
        &mut self,
        type_name: &TypeName,
        subst: &Subst,
        fields: &[ast::DestructureField],
        mutable: bool,
        span: Span,
    ) {
        let Some(decl) = self.program.struct_of(type_name).cloned() else {
            self.diag(span, format!("`{}` is not a struct", type_name.name));
            return;
        };
        let mut seen: Vec<String> = Vec::new();
        for field in fields {
            let (field_name, field_span) = match field {
                ast::DestructureField::Binding { field, span, .. } => (field.as_str(), *span),
                ast::DestructureField::Nested { field, span, .. } => (field.as_str(), *span),
            };
            let Some(declared) = decl.fields.iter().find(|f| f.name == field_name) else {
                self.diag(
                    field_span,
                    format!("`{}` has no field `{field_name}`", type_name.name),
                );
                continue;
            };
            if seen.iter().any(|name| name == field_name) {
                self.diag(
                    field_span,
                    format!("field `{field_name}` is destructured twice"),
                );
            } else {
                seen.push(field_name.to_string());
            }
            let field_ty = substitute(&declared.ty, subst);
            match field {
                ast::DestructureField::Binding { alias, .. } => {
                    let binding = alias.clone().unwrap_or_else(|| field_name.to_string());
                    self.declare_local(&binding, field_ty, mutable, field_span);
                }
                ast::DestructureField::Nested {
                    path,
                    fields: nested,
                    span: nested_span,
                    ..
                } => {
                    let resolved = self.resolve_deep(&field_ty);
                    match resolved {
                        Ty::Named(nested_name, nested_args) => {
                            if self.program.struct_of(&nested_name).is_none() {
                                self.diag(
                                    *nested_span,
                                    format!(
                                        "nested destructuring field `{field_name}` is not a struct"
                                    ),
                                );
                                continue;
                            }
                            self.check_nested_destructure_path(
                                path,
                                &nested_name,
                                field_name,
                                *nested_span,
                            );
                            let nested_decl = self.program.struct_of(&nested_name).cloned();
                            let nested_subst: Subst = nested_decl
                                .map(|decl| {
                                    decl.generics
                                        .iter()
                                        .cloned()
                                        .zip(nested_args.iter().cloned())
                                        .collect()
                                })
                                .unwrap_or_default();
                            self.check_destructure_fields(
                                &nested_name,
                                &nested_subst,
                                nested,
                                mutable,
                                *nested_span,
                            );
                        }
                        Ty::Error => {}
                        other => {
                            let shown = self.display_ty(&other);
                            self.diag(
                                *nested_span,
                                format!(
                                    "nested destructuring field `{field_name}` must be a struct, found `{shown}`"
                                ),
                            );
                        }
                    }
                }
            }
        }
    }

    fn check_nested_destructure_path(
        &mut self,
        path: &[String],
        expected: &TypeName,
        field_name: &str,
        span: Span,
    ) {
        let written = path.join(".");
        let Some((last, qualifier)) = path.split_last() else {
            return;
        };
        if path.len() > 2 {
            self.diag(
                span,
                format!(
                    "nested destructuring path `{written}` has too many segments; write `Type` or `package.Type`"
                ),
            );
            return;
        }
        if last != &expected.name {
            self.diag(
                span,
                format!(
                    "nested destructuring type `{written}` does not match field `{field_name}` of type `{}`",
                    expected.name
                ),
            );
            return;
        }
        if let Some(package) = qualifier.first() {
            match self.package_ref(package) {
                Some(module) if module == expected.module => {}
                Some(_) => {
                    let expected_name = self
                        .program
                        .modules
                        .get(expected.module)
                        .map(|module| format!("{}.{}", module.name, expected.name))
                        .unwrap_or_else(|| expected.name.clone());
                    self.diag(
                        span,
                        format!(
                            "nested destructuring type `{written}` does not match field `{field_name}` of type `{expected_name}`"
                        ),
                    );
                }
                None => self.diag(span, format!("unknown package `{package}`")),
            }
        }
    }

    fn check_pattern_prefix(&mut self, path: &[String], ty: &Ty, span: Span) {
        if path.len() < 2 {
            return;
        }
        if path.len() > 3 {
            self.diag(
                span,
                "pattern paths have at most three segments: `package.Enum.Variant`".to_string(),
            );
            return;
        }
        let Some(Ty::Named(type_name, _)) = Some(ty.clone()) else {
            return;
        };
        let matches = if path.len() == 3 {
            match self.package_ref(&path[0]) {
                Some(module) => self
                    .qualified_enum(module, &path[1])
                    .is_some_and(|(_, tn)| tn == type_name),
                None => {
                    self.diag(span, format!("unknown package `{}`", path[0]));
                    return;
                }
            }
        } else {
            self.enum_ref(&path[0])
                .is_some_and(|(_, resolved)| resolved == type_name)
        };
        if matches {
            if let Some(decl) = self.program.enum_of(&type_name) {
                let index = if path.len() == 3 { 1 } else { 0 };
                if let Some(token) = path_segment_token(self.source, span, path, index) {
                    self.refs
                        .insert(self.module, token, (type_name.module, decl.span));
                }
            }
        }
        if !matches {
            let written = path[..path.len() - 1].join(".");
            self.diag(
                span,
                format!(
                    "`{written}` does not name the matched enum `{}`",
                    type_name.name
                ),
            );
        }
    }

    /// An exported enum reachable through a package qualifier, following
    /// explicit re-exports.
    fn qualified_struct(&self, module: ModuleId, name: &str) -> Option<(StructInfo, TypeName)> {
        if let Some(pkg) = self.program.std_package_name(module) {
            if crate::std_catalog::has_type(pkg, name) {
                if let Some(prelude) = self.program.prelude() {
                    if let Some(decl) = self.program.find_struct(prelude, name) {
                        return Some((
                            decl.clone(),
                            TypeName {
                                module: prelude,
                                name: name.to_string(),
                            },
                        ));
                    }
                }
            }
            return None;
        }
        if let Some((pkg, item)) = std_origin(self.program, self.module, module, name) {
            if crate::std_catalog::has_type(pkg, &item) {
                if let Some(prelude) = self.program.prelude() {
                    if let Some(decl) = self.program.find_struct(prelude, &item) {
                        return Some((
                            decl.clone(),
                            TypeName {
                                module: prelude,
                                name: item,
                            },
                        ));
                    }
                }
            }
        }
        let (owner, decl) = find_public_struct(self.program, self.module, module, name)?;
        Some((
            decl.clone(),
            TypeName {
                module: owner,
                name: decl.name.clone(),
            },
        ))
    }

    fn qualified_enum(&self, module: ModuleId, name: &str) -> Option<(EnumInfo, TypeName)> {
        if let Some(pkg) = self.program.std_package_name(module) {
            if crate::std_catalog::has_type(pkg, name) {
                if let Some(prelude) = self.program.prelude() {
                    if let Some(decl) = self.program.find_enum(prelude, name) {
                        return Some((
                            decl.clone(),
                            TypeName {
                                module: prelude,
                                name: name.to_string(),
                            },
                        ));
                    }
                }
            }
            return None;
        }
        if let Some((pkg, item)) = std_origin(self.program, self.module, module, name) {
            if crate::std_catalog::has_type(pkg, &item) {
                if let Some(prelude) = self.program.prelude() {
                    if let Some(decl) = self.program.find_enum(prelude, &item) {
                        return Some((
                            decl.clone(),
                            TypeName {
                                module: prelude,
                                name: item,
                            },
                        ));
                    }
                }
            }
        }
        let (owner, decl) = find_public_enum(self.program, self.module, module, name)?;
        Some((
            decl.clone(),
            TypeName {
                module: owner,
                name: decl.name.clone(),
            },
        ))
    }

    fn check_field(&mut self, base: &ast::Expr, name: &str, span: Span) -> Ty {
        // `pkg.Enum.Variant`: the parser already builds a nested field, so this
        // is only a resolution step.
        if let ast::Expr::Field {
            base: inner,
            name: enum_name,
            span: enum_span,
        } = base
        {
            if let ast::Expr::Ident { name: owner, .. } = &**inner {
                if self.lookup_var(owner).is_none() {
                    if let Some(module) = self.package_ref(owner) {
                        if let Some((decl, type_name)) = self.qualified_enum(module, enum_name) {
                            self.record_type_token(*enum_span, enum_name, &type_name, decl.span);
                            return self.enum_value(&decl, type_name, name, span);
                        }
                    }
                }
            }
        }

        if let ast::Expr::Ident {
            name: owner,
            span: owner_span,
        } = base
        {
            if let Some((decl, type_name)) = self.enum_ref(owner) {
                let target = (type_name.module, decl.span);
                let decl = decl.clone();
                self.refs.insert(self.module, *owner_span, target);
                return self.enum_value(&decl, type_name, name, span);
            }
            // A local binding wins over a package qualifier of the same name.
            if self.lookup_var(owner).is_none() {
                if let Some(module) = self.package_ref(owner) {
                    return self.package_member(module, name, span);
                }
            }
            if self.struct_ref(owner).is_some() {
                self.diag(
                    *owner_span,
                    format!(
                        "`{owner}.{name}` is not a value; construct `{owner}` with named arguments"
                    ),
                );
                return Ty::Error;
            }
        }

        let base_ty = self.check_expr(base, None);
        let base_ty = self.resolve_deep(&base_ty);
        match &base_ty {
            Ty::Named(type_name, args) => {
                if let Some(decl) = self.program.struct_of(type_name) {
                    let decl = decl.clone();
                    let subst: Subst = decl
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    if let Some(field) = decl.fields.iter().find(|field| field.name == name) {
                        // `p.field`: remember the field token so rename can reach
                        // the declaration and every use, not just this access.
                        let name_span = self.name_token(span, name);
                        self.refs
                            .insert(self.module, name_span, (type_name.module, field.span));
                        return self.resolve_deep(&substitute(&field.ty, &subst));
                    }
                    self.diag(span, format!("`{}` has no field `{name}`", decl.name));
                    return Ty::Error;
                }
                if let Some(decl) = self.program.enum_of(type_name) {
                    let decl = decl.clone();
                    self.diag(
                        span,
                        format!(
                            "`{}` is an enum; use `{}.<Variant>` to build a value",
                            decl.name, decl.name
                        ),
                    );
                    return Ty::Error;
                }
                let shown = base_ty.to_string();
                self.diag(span, format!("`{shown}` has no fields"));
                Ty::Error
            }
            Ty::Error => Ty::Error,
            other => {
                let shown = other.to_string();
                self.diag(
                    span,
                    format!("`{shown}` has no fields; only struct values have fields"),
                );
                Ty::Error
            }
        }
    }

    /// `package.name` in value position: only exported bindings are values.
    fn package_member(&mut self, module: ModuleId, name: &str, span: Span) -> Ty {
        let package = self.program.modules[module].name.clone();

        if let Some((_, binding)) = find_public_binding(self.program, self.module, module, name) {
            return self.resolve_deep(&binding.ty.clone());
        }
        if self.program.find_binding(module, name).is_some() {
            self.diag(
                span,
                format!("`{name}` is private to package `{package}`; add it to the package's `expose` block"),
            );
            return Ty::Error;
        }
        if find_public_fn(self.program, self.module, module, name).is_some()
            || self.program.find_fn(module, name).is_some()
        {
            self.diag(
                span,
                format!("`{name}` is a function in `{package}`; call it with parentheses"),
            );
            return Ty::Error;
        }
        if find_public_struct(self.program, self.module, module, name).is_some()
            || find_public_enum(self.program, self.module, module, name).is_some()
            || find_public_handle(self.program, self.module, module, name).is_some()
            || self.program.find_struct(module, name).is_some()
            || self.program.find_enum(module, name).is_some()
            || self.program.find_handle(module, name).is_some()
        {
            self.diag(
                span,
                format!("`{name}` is a type in `{package}`, not a value"),
            );
            return Ty::Error;
        }
        self.diag(span, format!("package `{package}` has no `{name}`"));
        Ty::Error
    }

    fn enum_value(
        &mut self,
        decl: &EnumInfo,
        type_name: TypeName,
        variant_name: &str,
        span: Span,
    ) -> Ty {
        let Some(variant) = decl.variants.iter().find(|v| v.name == variant_name) else {
            self.diag(
                span,
                format!("enum `{}` has no variant `{variant_name}`", decl.name),
            );
            return Ty::Error;
        };
        self.refs.insert(
            self.module,
            self.name_token(span, variant_name),
            (type_name.module, variant.span),
        );
        if !variant.payload.is_empty() {
            self.diag(
                span,
                format!(
                    "variant `{}.{}` needs {} argument(s); call it with parentheses",
                    decl.name,
                    variant.name,
                    variant.payload.len()
                ),
            );
            return Ty::Error;
        }
        let args = decl.generics.iter().map(|_| self.fresh()).collect();
        Ty::Named(type_name, args)
    }

    fn check_call(
        &mut self,
        callee: &ast::Expr,
        args: &ast::Args,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        match callee {
            ast::Expr::Ident {
                name,
                span: name_span,
            } => {
                if let Some((decl, type_name)) = self.struct_ref(name) {
                    let target = (type_name.module, decl.span);
                    let decl = decl.clone();
                    self.refs.insert(self.module, *name_span, target);
                    return self.construct_struct(&decl, type_name, args, span, expected);
                }
                if let Some(decl) = self.handle_ref(name) {
                    let message = format!(
                        "`{}` is an opaque handle; it can only come from the host boundary",
                        decl.name
                    );
                    self.diag(span, message);
                    return Ty::Error;
                }
                match name.as_str() {
                    "Some" => {
                        let items = match self.positional(args, span, "Some") {
                            Some(items) => items,
                            None => return Ty::Error,
                        };
                        if items.len() != 1 {
                            self.diag(span, "`Some` takes exactly one value".to_string());
                            return Ty::Error;
                        }
                        let inner_expected =
                            expected
                                .map(|ty| self.resolve_deep(ty))
                                .and_then(|ty| match ty {
                                    Ty::Option(inner) => Some(*inner),
                                    _ => None,
                                });
                        let inner = self.check_expr(items[0], inner_expected.as_ref());
                        return Ty::option(inner);
                    }
                    "Ok" | "Err" => {
                        let items = match self.positional(args, span, name) {
                            Some(items) => items,
                            None => return Ty::Error,
                        };
                        if items.len() != 1 {
                            self.diag(span, format!("`{name}` takes exactly one value"));
                            return Ty::Error;
                        }
                        let expected_result =
                            expected
                                .map(|ty| self.resolve_deep(ty))
                                .and_then(|ty| match ty {
                                    Ty::Result(ok, err) => Some((*ok, *err)),
                                    _ => None,
                                });
                        let inner_expected = expected_result.as_ref().map(|(ok, err)| {
                            if name == "Ok" {
                                ok.clone()
                            } else {
                                err.clone()
                            }
                        });
                        let inner = self.check_expr(items[0], inner_expected.as_ref());
                        return if name == "Ok" {
                            let err = expected_result
                                .map(|(_, err)| err)
                                .unwrap_or_else(|| self.fresh());
                            Ty::result(inner, err)
                        } else {
                            let ok = expected_result
                                .map(|(ok, _)| ok)
                                .unwrap_or_else(|| self.fresh());
                            Ty::result(ok, inner)
                        };
                    }
                    _ => {}
                }
                if let Some(info) = self.lookup_var(name).cloned() {
                    self.refs
                        .insert(self.module, *name_span, (self.module, info.span));
                    let ty = info.ty;
                    // Lowering needs the callee expression's type to choose
                    // between a closure call and a thin-pointer call.
                    self.record_type(callee, &ty);
                    return self.call_value(&ty, args, span);
                }
                if let Some((module, decl)) = self.fn_ref(name) {
                    self.refs
                        .insert(self.module, *name_span, (module, decl.span));
                    let decl = decl.clone();
                    return self.call_fn(module, &decl, args, span, name, expected);
                }
                if let Some((module, binding)) = self.binding_ref(name) {
                    self.refs
                        .insert(self.module, *name_span, (module, binding.span));
                    let ty = binding.ty.clone();
                    self.record_type(callee, &ty);
                    return self.call_value(&ty, args, span);
                }
                if let Some((pkg, item)) = std_imported_item(self.program, self.module, name) {
                    if crate::std_catalog::has_function(pkg, &item) {
                        return self.call_std_namespace(pkg, &item, args, span, expected);
                    }
                }
                self.diag(span, format!("unknown function or type `{name}`"));
                Ty::Error
            }
            ast::Expr::Field {
                base,
                name,
                span: field_span,
            } => {
                let _ = field_span;
                // `pkg.Enum.Variant(...)`
                if let ast::Expr::Field {
                    base: inner,
                    name: enum_name,
                    span: enum_span,
                } = &**base
                {
                    if let ast::Expr::Ident { name: owner, .. } = &**inner {
                        if self.lookup_var(owner).is_none() {
                            if let Some(module) = self.package_ref(owner) {
                                if let Some((decl, type_name)) =
                                    self.qualified_enum(module, enum_name)
                                {
                                    self.record_type_token(
                                        *enum_span, enum_name, &type_name, decl.span,
                                    );
                                    return self.construct_variant(
                                        &decl, type_name, name, args, span, expected,
                                    );
                                }
                            }
                        }
                    }
                }
                if let ast::Expr::Ident {
                    name: owner,
                    span: owner_span,
                } = &**base
                {
                    // A local value keeps the qualifier branch out of the way, so
                    // `x.method()` still reaches receiver-call resolution below.
                    let mut namespace_owner: &str = "";
                    if self.lookup_var(owner).is_none() {
                        if let Some(module) = self.package_ref(owner) {
                            if let Some(pkg) = self.program.std_package_name(module) {
                                namespace_owner = pkg;
                            } else {
                                return self
                                    .call_package_member(module, name, args, span, expected);
                            }
                        }
                    }
                    if namespace_owner.is_empty() {
                        if let Some((decl, type_name)) = self.enum_ref(owner) {
                            let target = (type_name.module, decl.span);
                            let decl = decl.clone();
                            self.refs.insert(self.module, *owner_span, target);
                            return self
                                .construct_variant(&decl, type_name, name, args, span, expected);
                        }
                    }
                    if !namespace_owner.is_empty() {
                        return self.call_std_namespace(
                            namespace_owner,
                            name,
                            args,
                            span,
                            expected,
                        );
                    }
                    if self.struct_ref(owner).is_some() {
                        self.diag(
                            *owner_span,
                            format!("`{owner}.{name}` is not a function; `{owner}` is a struct"),
                        );
                        return Ty::Error;
                    }
                    if self.lookup_var(owner).is_none() && self.binding_ref(owner).is_none() {
                        self.diag(*owner_span, format!("unknown type or value `{owner}`"));
                        return Ty::Error;
                    }
                }
                let _ = field_span;
                let receiver_ty = self.check_expr(base, None);
                // A function-typed field is called like a function value:
                // `handler.run(x)`, not as a receiver method.
                if let Ty::Named(type_name, type_args) = self.resolve_deep(&receiver_ty) {
                    if let Some(decl) = self.program.struct_of(&type_name).cloned() {
                        let subst: HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(type_args.iter().cloned())
                            .collect();
                        if let Some(field) = decl.fields.iter().find(|field| field.name == *name) {
                            let field_ty = substitute(&field.ty, &subst);
                            if matches!(field_ty, Ty::Fn(..) | Ty::FnPtr(..)) {
                                // `check_expr` records the field expression's
                                // type, which lowering needs to pick the call
                                // representation (thin pointer vs closure).
                                let callee_ty = self.check_expr(callee, None);
                                return self.call_value(&callee_ty, args, span);
                            }
                        }
                    }
                }
                self.call_method(&receiver_ty, name, args, span, expected)
            }
            _ => {
                // `((x) => x)(1)` — the callee is any expression.
                let callee_ty = self.check_expr(callee, None);
                self.call_value(&callee_ty, args, span)
            }
        }
    }

    /// Apply a value of function type.
    fn call_value(&mut self, callee_ty: &Ty, args: &ast::Args, span: Span) -> Ty {
        let callee_ty = self.resolve_deep(callee_ty);
        let (params, ret) = match callee_ty {
            Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => (params, *ret),
            other => {
                let shown = self.display_ty(&other);
                self.diag(span, format!("`{shown}` is not a function"));
                return Ty::Error;
            }
        };
        let Some(items) = self.positional(args, span, "this call") else {
            return Ty::Error;
        };
        if items.len() != params.len() {
            self.diag(
                span,
                format!(
                    "this function expects {} argument(s), found {}",
                    params.len(),
                    items.len()
                ),
            );
            return Ty::Error;
        }
        for (item, expected) in items.iter().zip(params.iter()) {
            let ty = self.check_expr(item, Some(expected));
            self.expect(item.span(), expected, &ty, " in this argument");
        }
        ret
    }

    fn positional<'e>(
        &mut self,
        args: &'e ast::Args,
        span: Span,
        context: &str,
    ) -> Option<Vec<&'e ast::Expr>> {
        match args {
            ast::Args::Empty => Some(Vec::new()),
            ast::Args::Positional(items) => Some(items.iter().collect()),
            ast::Args::Named(_) => {
                self.diag(span, format!("`{context}` takes positional arguments only"));
                None
            }
        }
    }

    fn construct_struct(
        &mut self,
        decl: &StructInfo,
        type_name: TypeName,
        args: &ast::Args,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let ast::Args::Named(named) = args else {
            self.diag(
                span,
                format!(
                    "constructing `{}` requires named arguments, e.g. `{}(field: value)`",
                    decl.name, decl.name
                ),
            );
            return Ty::Error;
        };

        let expected_args: Option<Vec<Ty>> =
            expected
                .map(|ty| self.resolve_deep(ty))
                .and_then(|ty| match ty {
                    Ty::Named(name, args)
                        if name == type_name && args.len() == decl.generics.len() =>
                    {
                        Some(args)
                    }
                    _ => None,
                });
        let subst: Subst = decl
            .generics
            .iter()
            .cloned()
            .enumerate()
            .map(|(index, generic)| {
                let ty = expected_args
                    .as_ref()
                    .and_then(|args| args.get(index).cloned())
                    .unwrap_or_else(|| self.fresh());
                (generic, ty)
            })
            .collect();

        for (index, arg) in named.iter().enumerate() {
            if named[..index].iter().any(|other| other.name == arg.name) {
                self.diag(
                    arg.span,
                    format!("field `{}` is provided more than once", arg.name),
                );
            }
        }

        for field in &decl.fields {
            match named.iter().find(|arg| arg.name == field.name) {
                Some(arg) => {
                    let field_ty = substitute(&field.ty, &subst);
                    let value_ty = self.check_expr(&arg.value, Some(&field_ty));
                    self.expect(
                        arg.value.span(),
                        &field_ty,
                        &value_ty,
                        &format!(" for field `{}`", field.name),
                    );
                }
                None => self.diag(
                    span,
                    format!(
                        "missing field `{}` when constructing `{}`",
                        field.name, decl.name
                    ),
                ),
            }
        }

        for arg in named {
            if !decl.fields.iter().any(|field| field.name == arg.name) {
                self.diag(
                    arg.span,
                    format!("`{}` has no field `{}`", decl.name, arg.name),
                );
            }
        }

        self.instantiate_named(&type_name, &decl.generics, &subst, span)
    }

    fn instantiate_named(
        &mut self,
        type_name: &TypeName,
        generics: &[String],
        subst: &Subst,
        span: Span,
    ) -> Ty {
        let mut args = Vec::new();
        for generic in generics {
            let ty = subst
                .get(generic)
                .map(|ty| self.resolve_deep(ty))
                .unwrap_or(Ty::Error);
            if ty.is_var() {
                self.diag(
                    span,
                    format!(
                        "cannot infer type parameter `{generic}` of `{}`",
                        type_name.name
                    ),
                );
                args.push(Ty::Error);
            } else {
                args.push(ty);
            }
        }
        Ty::Named(type_name.clone(), args)
    }

    fn construct_variant(
        &mut self,
        decl: &EnumInfo,
        type_name: TypeName,
        variant_name: &str,
        args: &ast::Args,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let Some(variant) = decl.variants.iter().find(|v| v.name == variant_name) else {
            self.diag(
                span,
                format!("enum `{}` has no variant `{variant_name}`", decl.name),
            );
            return Ty::Error;
        };

        self.refs.insert(
            self.module,
            self.name_token(span, variant_name),
            (type_name.module, variant.span),
        );

        let expected_args: Option<Vec<Ty>> =
            expected
                .map(|ty| self.resolve_deep(ty))
                .and_then(|ty| match ty {
                    Ty::Named(name, args)
                        if name == type_name && args.len() == decl.generics.len() =>
                    {
                        Some(args)
                    }
                    _ => None,
                });
        let subst: Subst = decl
            .generics
            .iter()
            .cloned()
            .enumerate()
            .map(|(index, generic)| {
                let ty = expected_args
                    .as_ref()
                    .and_then(|args| args.get(index).cloned())
                    .unwrap_or_else(|| self.fresh());
                (generic, ty)
            })
            .collect();
        let Some(items) = self.positional(args, span, variant_name) else {
            return Ty::Error;
        };
        if items.len() != variant.payload.len() {
            self.diag(
                span,
                format!(
                    "variant `{}.{}` expects {} value(s), found {}",
                    decl.name,
                    variant.name,
                    variant.payload.len(),
                    items.len()
                ),
            );
            return Ty::Error;
        }
        for (item, payload_ty) in items.iter().zip(variant.payload.iter()) {
            let expected = substitute(payload_ty, &subst);
            let actual = self.check_expr(item, Some(&expected));
            self.expect(item.span(), &expected, &actual, " in this enum variant");
        }

        self.instantiate_named(&type_name, &decl.generics, &subst, span)
    }

    /// Call a package-level function with positional arguments.
    fn call_fn(
        &mut self,
        _module: ModuleId,
        decl: &FnInfo,
        args: &ast::Args,
        span: Span,
        display: &str,
        expected: Option<&Ty>,
    ) -> Ty {
        let Some(items) = self.positional(args, span, display) else {
            return Ty::Error;
        };
        if items.len() != decl.params.len() {
            self.diag(
                span,
                format!(
                    "`{display}` expects {} argument(s), found {}",
                    decl.params.len(),
                    items.len()
                ),
            );
            return Ty::Error;
        }

        let subst: Subst = decl
            .generics
            .iter()
            .cloned()
            .map(|generic| (generic, self.fresh()))
            .collect();
        if let Some(expected) = expected {
            let expected = self.resolve_deep(expected);
            if !expected.is_var() && !expected.is_error() {
                let ret_ty = substitute(&decl.ret, &subst);
                let _ = self.unify(&ret_ty, &expected);
            }
        }

        for (item, (param_name, param_ty, _)) in items.iter().zip(decl.params.iter()) {
            let expected = substitute(param_ty, &subst);
            let actual = self.check_expr(item, Some(&expected));
            self.expect(
                item.span(),
                &expected,
                &actual,
                &format!(" for `{param_name}`"),
            );
        }

        self.resolve_deep(&substitute(&decl.ret, &subst))
    }

    /// `package.name(...)`: a function call, a call through an exported binding
    /// of function type, or struct construction when the member is a type.
    fn call_package_member(
        &mut self,
        module: ModuleId,
        name: &str,
        args: &ast::Args,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let package = self.program.modules[module].name.clone();

        if let Some((owner, decl)) = find_public_fn(self.program, self.module, module, name) {
            let decl = decl.clone();
            let name_span = self.name_token(span, name);
            self.refs.insert(self.module, name_span, (owner, decl.span));
            return self.call_fn(
                owner,
                &decl,
                args,
                span,
                &format!("{package}.{name}"),
                expected,
            );
        }
        if self.in_spec {
            if let Some((owner, decl)) =
                find_public_ghost_fn(self.program, self.module, module, name)
            {
                let decl = decl.clone();
                return self.call_fn(
                    owner,
                    &decl,
                    args,
                    span,
                    &format!("{package}.{name}"),
                    expected,
                );
            }
        }
        if self.program.find_fn(module, name).is_some() {
            self.diag(
                span,
                format!("`{name}` is private to package `{package}`; add it to the package's `expose` block"),
            );
            return Ty::Error;
        }

        if let Some((_, binding)) = find_public_binding(self.program, self.module, module, name) {
            let ty = binding.ty.clone();
            return self.call_value(&ty, args, span);
        }
        if self.program.find_binding(module, name).is_some() {
            self.diag(
                span,
                format!("`{name}` is private to package `{package}`; add it to the package's `expose` block"),
            );
            return Ty::Error;
        }

        if let Some((_, decl)) = find_public_handle(self.program, self.module, module, name) {
            self.diag(
                span,
                format!(
                    "`{}` is an opaque handle; it can only come from the host boundary",
                    decl.name
                ),
            );
            return Ty::Error;
        }
        if self.program.find_handle(module, name).is_some() {
            self.diag(
                span,
                format!("`{name}` is private to package `{package}`; add it to the package's `expose` block"),
            );
            return Ty::Error;
        }

        if let Some((owner, decl)) = find_public_struct(self.program, self.module, module, name) {
            let decl = decl.clone();
            let type_name = TypeName {
                module: owner,
                name: decl.name.clone(),
            };
            self.refs.insert(
                self.module,
                self.name_token(span, name),
                (type_name.module, decl.span),
            );
            return self.construct_struct(&decl, type_name, args, span, expected);
        }
        if self.program.find_struct(module, name).is_some() {
            self.diag(
                span,
                format!("`{name}` is private to package `{package}`; add it to the package's `expose` block"),
            );
            return Ty::Error;
        }

        if find_public_enum(self.program, self.module, module, name).is_some()
            || self.program.find_enum(module, name).is_some()
        {
            self.diag(
                span,
                format!("`{name}` is an enum; construct a variant, e.g. `{name}.Some(...)`"),
            );
            return Ty::Error;
        }

        self.diag(span, format!("package `{package}` has no `{name}`"));
        Ty::Error
    }

    /// Receiver sugar: `p.f(args)` for `fn f(p: Point, …)` declared in the
    /// package that owns `Point`.
    fn call_receiver_fn(
        &mut self,
        decl: &FnInfo,
        subst: &Subst,
        args: &ast::Args,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        if let Some(expected) = expected {
            let expected = self.resolve_deep(expected);
            if !expected.is_var() && !expected.is_error() {
                let ret_ty = substitute(&decl.ret, subst);
                let _ = self.unify(&ret_ty, &expected);
            }
        }
        let Some(items) = self.positional(args, span, &decl.name) else {
            return Ty::Error;
        };
        if items.len() + 1 != decl.params.len() {
            self.diag(
                span,
                format!(
                    "`{}` expects {} argument(s) plus the receiver, found {}",
                    decl.name,
                    decl.params.len() - 1,
                    items.len()
                ),
            );
            return Ty::Error;
        }

        for (item, (param_name, param_ty, _)) in items.iter().zip(decl.params.iter().skip(1)) {
            let expected = substitute(param_ty, subst);
            let actual = self.check_expr(item, Some(&expected));
            self.expect(
                item.span(),
                &expected,
                &actual,
                &format!(" for `{param_name}`"),
            );
        }

        self.resolve_deep(&substitute(&decl.ret, subst))
    }

    /// The substitution that makes `decl` a receiver function for `receiver`.
    ///
    /// The first parameter has to name the receiver's type, and its generics are
    /// instantiated fresh before unifying, so `fn show(b: Box<Int>)` does not
    /// answer `Box<Str>.show()` while `fn swap<X, Y>(p: Couple<Y, X>)` still
    /// binds `X` and `Y` from the receiver. Generics that only appear later are
    /// left fresh for the argument check to bind.
    fn receiver_subst(
        &mut self,
        decl: &FnInfo,
        receiver: &Ty,
        type_name: &TypeName,
    ) -> Option<Subst> {
        let subst: Subst = decl
            .generics
            .iter()
            .cloned()
            .map(|generic| (generic, self.fresh()))
            .collect();
        let (_, param_ty, _) = decl.params.first()?;
        let head = self.resolve_deep(&substitute(param_ty, &subst));
        // A declaration whose first parameter failed to resolve is already
        // reported once; do not add a second "has no function" error on top.
        if head.is_error() {
            return Some(subst);
        }
        match &head {
            Ty::Named(name, _) if name == type_name => {}
            _ => return None,
        }
        self.unify(&head, receiver).then_some(subst)
    }

    /// Dispatch a call to a function or constructor exported by a `std` package.
    fn call_std_namespace(
        &mut self,
        owner: &str,
        name: &str,
        args: &ast::Args,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        match owner {
            owner_pkg if !owner_pkg.is_empty() && crate::std_catalog::has_type(owner_pkg, name) => {
                let Some(prelude) = self.program.prelude() else {
                    self.diag(span, "the core prelude is missing");
                    return Ty::Error;
                };
                if let Some(decl) = self.program.find_struct(prelude, name).cloned() {
                    let type_name = TypeName {
                        module: prelude,
                        name: decl.name.clone(),
                    };
                    let token = self.name_token(span, name);
                    self.refs.insert(self.module, token, (prelude, decl.span));
                    return self.construct_struct(&decl, type_name, args, span, expected);
                }
                if self.program.find_enum(prelude, name).is_some() {
                    self.diag(
                        span,
                        format!(
                            "`{name}` is an enum; construct a variant, e.g. `{name}.Some(...)`"
                        ),
                    );
                    return Ty::Error;
                }
                self.diag(span, format!("`{owner_pkg}.{name}` is not constructible"));
                return Ty::Error;
            }
            "map" if name == "from" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(span, "`map.from` expects 1 argument");
                    return Ty::Error;
                }
                let Some(prelude) = self.program.prelude() else {
                    self.diag(span, "the `value` prelude is missing");
                    return Ty::Error;
                };
                let (key_ty, value_ty) = match expected.map(|ty| self.resolve_deep(ty)) {
                    Some(Ty::Map(key, value)) => (*key, *value),
                    _ => (self.fresh(), self.fresh()),
                };
                let entry_ty = Ty::Named(
                    TypeName {
                        module: prelude,
                        name: "Entry".to_string(),
                    },
                    vec![key_ty, value_ty],
                );
                let list = Ty::list(entry_ty);
                let arg_ty = self.check_expr(items[0], Some(&list));
                let arg_ty = self.resolve_deep(&arg_ty);
                if let Ty::List(inner) = &arg_ty {
                    if let Ty::Named(name, args) = inner.as_ref() {
                        if name.module == prelude && name.name == "Entry" && args.len() == 2 {
                            if self.type_contains_fnptr(&args[0]) {
                                self.diag(
                                            items[0].span(),
                                            "`Map` keys must support `Eq` and `Ord`; keys cannot contain a function or opaque handle"
                                                .to_string(),
                                        );
                                return Ty::Error;
                            }
                            return Ty::map(args[0].clone(), args[1].clone());
                        }
                    }
                }
                if !arg_ty.is_error() {
                    let found = self.display_ty(&arg_ty);
                    self.diag(
                        items[0].span(),
                        format!("`map.from` expects `List<Entry<K, V>>`, found `{found}`"),
                    );
                }
                return Ty::Error;
            }
            "map" | "set" | "dict" if name == "empty" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if !items.is_empty() {
                    self.diag(span, format!("`{owner}.empty` takes no arguments"));
                    return Ty::Error;
                }
                let expected = expected.map(|ty| self.resolve_deep(ty));
                if owner == "map" {
                    if let Some(Ty::Map(key, value)) = expected {
                        if self.type_contains_fnptr(&key) {
                            self.diag(
                                        span,
                                        "`Map` keys must support `Eq` and `Ord`; keys cannot contain a function or opaque handle"
                                            .to_string(),
                                    );
                            return Ty::Error;
                        }
                        return Ty::map(*key, *value);
                    }
                    return Ty::map(self.fresh(), self.fresh());
                }
                if owner == "dict" {
                    if let Some(Ty::Dict(value)) = expected {
                        return Ty::dict(*value);
                    }
                    return Ty::dict(self.fresh());
                }
                if let Some(Ty::Set(inner)) = expected {
                    if self.type_contains_fnptr(&inner) {
                        self.diag(
                                    span,
                                    "`Set` elements must support `Eq` and `Ord`; elements cannot contain a function or opaque handle"
                                        .to_string(),
                                );
                        return Ty::Error;
                    }
                    return Ty::set(*inner);
                }
                return Ty::set(self.fresh());
            }
            "ord" => {
                if !matches!(name, "cmp" | "lt" | "le" | "gt" | "ge") {
                    self.diag(span, format!("`ord` has no function `{name}`"));
                    return Ty::Error;
                }
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 2 {
                    self.diag(span, format!("`ord.{name}` expects 2 arguments"));
                    return Ty::Error;
                }
                let Some(prelude) = self.program.prelude() else {
                    self.diag(span, "the `value` prelude is missing");
                    return Ty::Error;
                };
                let (left, right) = self.check_pair_expr(items[0], items[1], None);
                let left_res = self.resolve_deep(&left);
                let right_res = self.resolve_deep(&right);
                if matches!(&left_res, Ty::Result(_, _)) || matches!(&right_res, Ty::Result(_, _)) {
                    self.diag(
                        span,
                        "Result operand must be handled with ? or match before comparison"
                            .to_string(),
                    );
                    return if name == "cmp" {
                        Ty::Named(
                            TypeName {
                                module: prelude,
                                name: "Ordering".to_string(),
                            },
                            Vec::new(),
                        )
                    } else {
                        Ty::Bool
                    };
                }
                if contains_function(&left_res)
                    || contains_function(&right_res)
                    || self.type_contains_fnptr(&left_res)
                    || self.type_contains_fnptr(&right_res)
                {
                    self.diag(
                        span,
                        "values containing a function or opaque handle cannot be ordered"
                            .to_string(),
                    );
                    return Ty::Error;
                }
                let numeric_mix = matches!(
                    (&left_res, &right_res),
                    (Ty::Int, Ty::Decimal) | (Ty::Decimal, Ty::Int)
                );
                if name == "cmp" {
                    if !numeric_mix {
                        self.expect_same(items[1].span(), &left, &right, " in `ord.cmp`");
                    }
                    return Ty::Named(
                        TypeName {
                            module: prelude,
                            name: "Ordering".to_string(),
                        },
                        Vec::new(),
                    );
                }
                let comparable = matches!(
                    left_res,
                    Ty::Int
                        | Ty::Fixed(_)
                        | Ty::Decimal
                        | Ty::DecimalFixed { .. }
                        | Ty::JsonNumber
                        | Ty::Str
                        | Ty::Text(_)
                        | Ty::Bytes
                ) && matches!(
                    right_res,
                    Ty::Int
                        | Ty::Fixed(_)
                        | Ty::Decimal
                        | Ty::DecimalFixed { .. }
                        | Ty::JsonNumber
                        | Ty::Str
                        | Ty::Text(_)
                        | Ty::Bytes
                );
                if !comparable || (!numeric_mix && !self.unify(&left, &right)) {
                    self.diag(
                                span,
                                format!(
                                    "`ord.{name}` needs both sides to be the same fixed-width integer, Decimal<S, W>, text, or Bytes, found `{}` and `{}`",
                                    self.display_ty(&left),
                                    self.display_ty(&right)
                                ),
                            );
                }
                return Ty::Bool;
            }
            "eq" => return self.call_eq_namespace(name, args, span),
            "int" => return self.call_int_namespace(name, args, span, expected),
            "expect" => return self.call_expect(name, args, span),
            "display" => return self.call_display(name, args, span, expected),
            "utf8" | "ascii" | "utf16" | "utf32" | "list" | "map" | "dict" | "set" | "array"
            | "option" | "result" => {
                return self.call_builtin_namespace(owner, name, args, span, expected);
            }
            "bytes" => return self.call_bytes_namespace(name, args, span, expected),
            "decimal" => return self.call_decimal_namespace(name, args, span, expected),
            "json" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                let Some(prelude) = self.program.prelude() else {
                    self.diag(span, "the `value` prelude is missing");
                    return Ty::Error;
                };
                let value_ty = Ty::Named(
                    TypeName {
                        module: prelude,
                        name: "Value".to_string(),
                    },
                    Vec::new(),
                );
                match name {
                    "parse" => {
                        if items.len() != 1 {
                            self.diag(span, "`json.parse` expects 1 argument");
                            return Ty::Error;
                        }
                        let arg = self.check_expr(items[0], Some(&Ty::Text(TextType::Utf8)));
                        self.expect(
                            items[0].span(),
                            &Ty::Text(TextType::Utf8),
                            &arg,
                            " in `json.parse`",
                        );
                        return Ty::result(value_ty, Ty::Text(TextType::Utf8));
                    }
                    "pretty" => {
                        if items.len() != 2 {
                            self.diag(span, "`json.pretty` expects 2 arguments");
                            return Ty::Error;
                        }
                        let arg = self.check_expr(items[0], Some(&value_ty));
                        self.expect(items[0].span(), &value_ty, &arg, " in `json.pretty`");
                        let indent_ty = Ty::Fixed(FixedInt::U64);
                        let indent = self.check_expr(items[1], Some(&indent_ty));
                        self.expect(items[1].span(), &indent_ty, &indent, " in `json.pretty`");
                        return Ty::Text(TextType::Utf8);
                    }
                    "stringify" => {
                        if items.len() != 1 {
                            self.diag(span, "`json.stringify` expects 1 argument");
                            return Ty::Error;
                        }
                        let arg = self.check_expr(items[0], Some(&value_ty));
                        self.expect(items[0].span(), &value_ty, &arg, " in `json.stringify`");
                        return Ty::Text(TextType::Utf8);
                    }
                    "number" => {
                        if items.len() != 1 {
                            self.diag(span, "`json.number` expects 1 argument");
                            return Ty::Error;
                        }
                        let arg = self.check_expr(items[0], Some(&Ty::Text(TextType::Utf8)));
                        self.expect(
                            items[0].span(),
                            &Ty::Text(TextType::Utf8),
                            &arg,
                            " in `json.number`",
                        );
                        return Ty::option(Ty::JsonNumber);
                    }
                    _ => {
                        self.diag(span, format!("`json` has no function `{name}`"));
                        return Ty::Error;
                    }
                }
            }
            "hex" | "base64" => {
                if !matches!(name, "encode" | "decode") {
                    self.diag(span, format!("`{owner}` has no function `{name}`"));
                    return Ty::Error;
                }
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(
                        span,
                        format!("`{owner}.{name}` expects 1 argument, found {}", items.len()),
                    );
                    return Ty::Error;
                }
                if name == "encode" {
                    let ty = self.check_expr(items[0], Some(&Ty::Bytes));
                    self.expect(
                        items[0].span(),
                        &Ty::Bytes,
                        &ty,
                        &format!(" in `{owner}.encode`"),
                    );
                    return Ty::Text(TextType::Utf8);
                } else {
                    let text = Ty::Text(TextType::Utf8);
                    let ty = self.check_expr(items[0], Some(&text));
                    self.expect(
                        items[0].span(),
                        &text,
                        &ty,
                        &format!(" in `{owner}.decode`"),
                    );
                    return Ty::option(Ty::Bytes);
                }
            }
            _ => {}
        }
        Ty::Error
    }

    fn call_method(
        &mut self,
        receiver: &Ty,
        name: &str,
        args: &ast::Args,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let receiver_ty = self.resolve_deep(receiver);
        if let Some(candidates) = crate::std_catalog::receiver_method_packages(&receiver_ty, name) {
            let shown = self.display_ty(&receiver_ty);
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
                            "`{shown}` has no method `{name}` in this package; `{name}` comes from std package `{}`; add {choices} to this package",
                            candidates.join("` or `")
                        ),
                    );
                    return Ty::Error;
                }
                [_single] => {
                    let Some(items) = self.positional(args, span, name) else {
                        return Ty::Error;
                    };
                    if !items.is_empty() {
                        self.diag(
                            span,
                            format!(
                                "`{shown}.{name}` expects 0 argument(s), found {}",
                                items.len()
                            ),
                        );
                        return Ty::Error;
                    }
                    return if name == "encode" {
                        Ty::Text(TextType::Utf8)
                    } else {
                        Ty::option(Ty::Bytes)
                    };
                }
                _ => {
                    self.diag(
                        span,
                        format!(
                            "`{shown}.{name}()` is ambiguous: both std packages `hex` and `base64` are imported; keep exactly one of them to use receiver sugar"
                        ),
                    );
                    return Ty::Error;
                }
            }
        }
        if let Some(home) = crate::std_catalog::home_package(&receiver_ty) {
            let is_core_conversion = match &receiver_ty {
                Ty::Fixed(_) | Ty::Int => name
                    .strip_prefix("to_")
                    .or_else(|| name.strip_prefix("try_to_"))
                    .and_then(FixedInt::from_name)
                    .is_some(),
                Ty::Text(_) | Ty::Str => matches!(
                    name,
                    "to_ascii"
                        | "to_utf8"
                        | "to_utf16"
                        | "to_utf32"
                        | "to_bytes"
                        | "to_bytes_le"
                        | "to_bytes_be"
                ),
                Ty::Bytes => matches!(
                    name,
                    "to_utf8"
                        | "to_ascii"
                        | "to_utf16_le"
                        | "to_utf16_be"
                        | "to_utf32_le"
                        | "to_utf32_be"
                ),
                _ => false,
            };
            if name != "to_string" && !is_core_conversion && !self.has_std_package(home) {
                let shown = self.display_ty(&receiver_ty);
                self.diag(
                    span,
                    format!(
                        "`{shown}` has no method `{name}` in this package; `{name}` comes from std package `{home}`; add `{home} :: use \"std\"` to this package"
                    ),
                );
                return Ty::Error;
            }
        }
        if name == "fold" && expected.is_some() {
            if let Ty::List(element) = &receiver_ty {
                let element = (**element).clone();
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 2 {
                    self.diag(span, "`List.fold` expects 2 arguments".to_string());
                    return Ty::Error;
                }
                let accumulator = self.check_expr(items[0], expected);
                let Some(result) =
                    self.check_lambda(items[1], &[accumulator.clone(), element], "fold")
                else {
                    return Ty::Error;
                };
                self.expect_same(
                    items[1].span(),
                    &accumulator,
                    &result,
                    " as the `fold` result",
                );
                return accumulator;
            }
        }

        // Receiver function declared in the package that owns the type. Like a
        // plain call, it is only visible outside its package when exported.
        // The receiver must unify with the first parameter, generics included:
        // matching the name alone lets `Box<Str>` call `fn show(b: Box<Int>)`.
        let mut receiver_fn: Option<(FnInfo, Subst)> = None;
        if let Ty::Named(type_name, _) = &receiver_ty {
            if let Some(decl) = self.program.find_fn(type_name.module, name) {
                let decl = decl.clone();
                let visible = visible_to(self.program, type_name.module, name, self.module);
                if visible {
                    if let Some(subst) = self.receiver_subst(&decl, &receiver_ty, type_name) {
                        receiver_fn = Some((decl, subst));
                    }
                }
            }
        }

        if receiver_fn.is_none() {
            if let Ty::Named(type_name, _) = &receiver_ty {
                let hidden = self.program.find_fn(type_name.module, name).cloned();
                let hidden = hidden.filter(|decl| {
                    !visible_to(self.program, type_name.module, &decl.name, self.module)
                });
                let hidden = match hidden {
                    Some(decl)
                        if self
                            .receiver_subst(&decl, &receiver_ty, type_name)
                            .is_some() =>
                    {
                        Some(decl)
                    }
                    _ => None,
                };
                if let Some(decl) = hidden {
                    let package = self.program.modules[type_name.module].name.clone();
                    self.diag(
                        span,
                        format!(
                            "`{}` is private to package `{package}`; add it to the package's `expose` block",
                            decl.name
                        ),
                    );
                    return Ty::Error;
                }
            }
        }

        if name == "to_string" && receiver_fn.is_none() {
            let Some(items) = self.positional(args, span, name) else {
                return Ty::Error;
            };
            if !items.is_empty() {
                self.diag(
                    span,
                    format!("`to_string` expects 0 argument(s), found {}", items.len()),
                );
                return Ty::Error;
            }
            if matches!(&receiver_ty, Ty::Unit) {
                self.diag(span, "`Unit` has no value to convert to `Utf8`");
                return Ty::Error;
            }
            if contains_function(&receiver_ty) || self.type_contains_fnptr(&receiver_ty) {
                self.diag(
                    span,
                    "a value containing a function or opaque handle cannot be converted to `Utf8`",
                );
                return Ty::Error;
            }
            if !self.has_std_package("display") {
                self.diag(
                    span,
                    "`to_string` comes from std package `display`; add `display :: use \"std\"` to this package",
                );
                return Ty::Error;
            }
            return Ty::Text(TextType::Utf8);
        }

        if let Some((decl, subst)) = receiver_fn {
            return self.call_receiver_fn(&decl, &subst, args, span, expected);
        }

        if let Ty::Named(type_name, _) = &receiver_ty {
            if type_name.is_builtin() {
                let shown = self.display_ty(&receiver_ty);
                self.diag(span, format!("`{shown}` has no methods"));
                return Ty::Error;
            }
            let shown = self.display_ty(&receiver_ty);
            self.diag(span, format!("`{shown}` has no function `{name}`"));
            return Ty::Error;
        }

        self.builtin_method(&receiver_ty, name, args, span, expected)
    }

    fn require_value(&mut self, span: Span, ty: &Ty) {
        if matches!(self.resolve_deep(ty), Ty::Unit) {
            self.diag(
                span,
                "this expression has type `Unit`, which cannot be interpolated",
            );
        }
    }

    fn check_tagged(&mut self, tag: &ast::Expr, exprs: &[ast::Expr], span: Span) -> Ty {
        let (display, func) = match tag {
            ast::Expr::Ident { name, .. } => match self.fn_ref(name) {
                Some((_, decl)) => (name.clone(), decl.clone()),
                None => {
                    self.diag(span, format!("unknown function `{name}` for this tag"));
                    return Ty::Error;
                }
            },
            ast::Expr::Field { base, name, .. } => {
                let ast::Expr::Ident { name: owner, .. } = base.as_ref() else {
                    self.diag(
                        span,
                        "a tagged template tag must name a package-level function",
                    );
                    return Ty::Error;
                };
                let Some(module) = self.package_ref(owner) else {
                    self.diag(span, format!("unknown package `{owner}` for this tag"));
                    return Ty::Error;
                };
                if let Some((_, decl)) = find_public_fn(self.program, self.module, module, name) {
                    (format!("{owner}.{name}"), decl.clone())
                } else if self.program.find_fn(module, name).is_some() {
                    self.diag(
                        span,
                        format!("`{owner}.{name}` is private to package `{owner}`; add it to the package's `expose` block"),
                    );
                    return Ty::Error;
                } else {
                    self.diag(span, format!("`{owner}.{name}` is not a function"));
                    return Ty::Error;
                }
            }
            _ => {
                self.diag(
                    span,
                    "a tagged template tag must name a package-level function",
                );
                return Ty::Error;
            }
        };

        if func.params.len() != 2 {
            self.diag(
                span,
                format!(
                    "a tagged template needs `(List<Str>, List<T>)`, but `{display}` takes {} parameter(s)",
                    func.params.len()
                ),
            );
            return Ty::Error;
        }
        self.expect(
            span,
            &Ty::list(Ty::Text(TextType::Utf8)),
            &func.params[0].1.clone(),
            " in the tag signature",
        );
        let value_list_ty = self.resolve_deep(&func.params[1].1);
        let Ty::List(element) = value_list_ty else {
            let shown = self.display_ty(&func.params[1].1);
            self.diag(
                span,
                format!("the second parameter of `{display}` must be `List<T>`, found `{shown}`"),
            );
            return Ty::Error;
        };
        self.require_value(span, &element);
        for inner in exprs {
            let actual = self.check_expr(inner, Some(&element));
            self.expect_same(
                inner.span(),
                &element,
                &actual,
                " in this tagged template value",
            );
        }
        self.resolve_deep(&func.ret)
    }

    /// A JSX tag names a struct, locally or through a package qualifier.
    fn jsx_struct(&self, path: &[String]) -> Option<(StructInfo, TypeName)> {
        match path {
            [name] => self
                .struct_ref(name)
                .map(|(decl, type_name)| (decl.clone(), type_name)),
            [package, name] => {
                let module = self.package_ref(package)?;
                self.qualified_struct(module, name)
            }
            _ => None,
        }
    }

    fn check_jsx(&mut self, element: &ast::JsxElement) -> Ty {
        let written = element.path.join(".");
        let Some((class, type_name)) = self.jsx_struct(&element.path) else {
            self.diag(element.span, format!("unknown struct `{written}` in JSX"));
            return Ty::Error;
        };
        let class = class.clone();

        let subst: Subst = class
            .generics
            .iter()
            .cloned()
            .map(|generic| (generic, self.fresh()))
            .collect();

        let mut provided: Vec<String> = Vec::new();

        for attr in &element.attrs {
            let Some(field) = class.fields.iter().find(|field| field.name == attr.name) else {
                self.diag(
                    attr.span,
                    format!("`{}` has no field `{}`", class.name, attr.name),
                );
                continue;
            };
            if attr.name == "children" {
                self.diag(
                    attr.span,
                    "`children` is provided by JSX child elements, not as an attribute".to_string(),
                );
                continue;
            }
            if provided.iter().any(|name| name == &attr.name) {
                self.diag(
                    attr.span,
                    format!("field `{}` is provided more than once", attr.name),
                );
            }
            provided.push(attr.name.clone());
            let field_ty = substitute(&field.ty, &subst);
            let (value_ty, value_span) = match &attr.value {
                ast::JsxAttrValue::Str(_) => (Ty::Text(TextType::Utf8), attr.span),
                ast::JsxAttrValue::Expr(expr) => {
                    (self.check_expr(expr, Some(&field_ty)), expr.span())
                }
            };
            self.expect(
                value_span,
                &field_ty,
                &value_ty,
                &format!(" for attribute `{}`", attr.name),
            );
        }

        let children_field = class.fields.iter().find(|field| field.name == "children");
        let children_element_ty = children_field.map(|field| {
            let field_ty = substitute(&field.ty, &subst);
            match self.resolve_deep(&field_ty) {
                Ty::List(inner) => *inner,
                Ty::Error => Ty::Error,
                other => {
                    let shown = other.to_string();
                    self.diag(
                        element.span,
                        format!(
                            "`children` of `{}` must be a `List<...>`, found `{shown}`",
                            class.name
                        ),
                    );
                    Ty::Error
                }
            }
        });

        if element.children.is_empty() {
            // `children` is part of the constructor, so it must be supplied even
            // when empty; an empty list only satisfies an actual `List` field.
            if children_field.is_some() {
                provided.push("children".to_string());
            }
        } else {
            let Some(_field) = children_field else {
                self.diag(
                    element.span,
                    format!(
                        "`{}` has children but declares no `children` field",
                        class.name
                    ),
                );
                return Ty::Error;
            };
            let element_ty = children_element_ty.unwrap_or(Ty::Error);
            for child in &element.children {
                match child {
                    ast::JsxChild::Element(nested) => {
                        let ty = self.check_jsx(nested);
                        let resolved = self.resolve_deep(&ty);
                        self.types
                            .insert((nested.span.start, nested.span.end), resolved.clone());
                        self.expect(nested.span, &element_ty, &ty, " as a JSX child");
                    }
                    ast::JsxChild::Text(_) => {
                        self.expect(
                            element.span,
                            &element_ty,
                            &Ty::Text(TextType::Utf8),
                            " for JSX text children",
                        );
                    }
                    ast::JsxChild::Expr(expr) => {
                        let ty = self.check_expr(expr, Some(&element_ty));
                        self.expect(expr.span(), &element_ty, &ty, " as a JSX child");
                    }
                }
            }
            provided.push("children".to_string());
        }

        for field in &class.fields {
            if !provided.iter().any(|name| name == &field.name) {
                self.diag(
                    element.span,
                    format!(
                        "missing field `{}` when constructing `{}`",
                        field.name, class.name
                    ),
                );
            }
        }

        self.instantiate_named(&type_name, &class.generics, &subst, element.span)
    }

    // -------------------------------------------------------------- builtins

    fn call_builtin_namespace(
        &mut self,
        owner: &str,
        name: &str,
        args: &ast::Args,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let context = format!("{owner}.{name}");
        let Some(items) = self.positional(args, span, &context) else {
            return Ty::Error;
        };
        if items.is_empty() {
            self.diag(
                span,
                format!("`{context}` expects a receiver as its first argument"),
            );
            return Ty::Error;
        }
        let receiver_expected = match owner {
            "utf8" => Some(Ty::Text(TextType::Utf8)),
            "ascii" => Some(Ty::Text(TextType::Ascii)),
            "utf16" => Some(Ty::Text(TextType::Utf16)),
            "utf32" => Some(Ty::Text(TextType::Utf32)),
            _ => None,
        };
        let receiver_ty = self.check_expr(items[0], receiver_expected.as_ref());
        let receiver_ty = self.resolve_deep(&receiver_ty);
        let matches_namespace = matches!(
            (owner, &receiver_ty),
            ("utf8", Ty::Text(TextType::Utf8))
                | ("ascii", Ty::Text(TextType::Ascii))
                | ("utf16", Ty::Text(TextType::Utf16))
                | ("utf32", Ty::Text(TextType::Utf32))
                | ("list", Ty::List(_))
                | ("map", Ty::Map(_, _))
                | ("dict", Ty::Dict(_))
                | ("set", Ty::Set(_))
                | ("array", Ty::Array(_, _))
                | ("option", Ty::Option(_))
                | ("result", Ty::Result(_, _))
                | ("bytes", Ty::Bytes)
        );
        if !matches_namespace {
            let expected = match owner {
                "utf8" => "`Utf8`",
                "ascii" => "`Ascii`",
                "utf16" => "`Utf16`",
                "utf32" => "`Utf32`",
                "list" => "`List<T>`",
                "map" => "`Map<K, V>`",
                "dict" => "`Dict<V>`",
                "set" => "`Set<T>`",
                "array" => "array",
                "option" => "`Option<T>`",
                "result" => "`Result<T, E>`",
                "bytes" => "`Bytes`",
                _ => "matching type",
            };
            let shown = self.display_ty(&receiver_ty);
            self.diag(
                items[0].span(),
                format!("`{context}` needs {expected} as its first argument, found `{shown}`"),
            );
            return Ty::Error;
        }
        let rest: Vec<ast::Expr> = items[1..].iter().map(|item| (*item).clone()).collect();
        let rest_args = if rest.is_empty() {
            ast::Args::Empty
        } else {
            ast::Args::Positional(rest)
        };
        self.builtin_method(&receiver_ty, name, &rest_args, span, expected)
    }

    fn call_eq_namespace(&mut self, name: &str, args: &ast::Args, span: Span) -> Ty {
        if !matches!(name, "eq" | "ne") {
            self.diag(span, format!("`eq` has no function `{name}`"));
            return Ty::Error;
        }
        let Some(items) = self.positional(args, span, name) else {
            return Ty::Error;
        };
        if items.len() != 2 {
            self.diag(span, format!("`eq.{name}` expects 2 arguments"));
            return Ty::Error;
        }
        let (left, right) = self.check_pair_expr(items[0], items[1], None);
        let left_res = self.resolve_deep(&left);
        let right_res = self.resolve_deep(&right);
        if matches!(&left_res, Ty::Result(_, _)) || matches!(&right_res, Ty::Result(_, _)) {
            self.diag(
                span,
                "Result operand must be handled with ? or match before comparison".to_string(),
            );
            return Ty::Bool;
        }
        if contains_function(&left_res)
            || contains_function(&right_res)
            || self.type_contains_fnptr(&left_res)
            || self.type_contains_fnptr(&right_res)
        {
            self.diag(
                span,
                "values containing a function or opaque handle cannot be compared".to_string(),
            );
            return Ty::Bool;
        }
        let numeric_mix = matches!(
            (&left_res, &right_res),
            (Ty::Int, Ty::Decimal) | (Ty::Decimal, Ty::Int)
        );
        if !numeric_mix && !self.unify(&left, &right) {
            self.diag(
                span,
                format!(
                    "cannot compare `{}` with `{}`",
                    self.display_ty(&left),
                    self.display_ty(&right)
                ),
            );
        }
        Ty::Bool
    }

    fn call_int_namespace(
        &mut self,
        name: &str,
        args: &ast::Args,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let Some(items) = self.positional(args, span, name) else {
            return Ty::Error;
        };
        let expected_fixed = self
            .literal_target(expected)
            .filter(|ty| matches!(ty, Ty::Fixed(_)));
        let check_count = |checker: &mut Self, count: usize| -> bool {
            if items.len() != count {
                checker.diag(
                    span,
                    format!(
                        "`int.{name}` expects {count} argument(s), found {}",
                        items.len()
                    ),
                );
                return false;
            }
            true
        };
        let fixed_arg =
            |checker: &mut Self, item: &ast::Expr, hint: Option<&Ty>, which: &str| -> Option<Ty> {
                let ty = checker.check_expr(item, hint);
                let (base, _wrapped) =
                    checker.numeric_operand(&ty, item.span(), &format!("`int.{name}` {which}"))?;
                if !matches!(base, Ty::Fixed(_)) {
                    checker.diag(
                        item.span(),
                        format!("`int.{name}` needs a fixed-width integer, found `{base}`"),
                    );
                    return None;
                }
                Some(base)
            };
        match name {
            "add" | "sub" | "mul" | "div" | "rem" => {
                if !check_count(self, 2) {
                    return Ty::Error;
                }
                let left_lit = Self::is_int_literal_expr(items[0]);
                let right_lit = Self::is_int_literal_expr(items[1]);
                let (first, second) = if left_lit && right_lit {
                    let hint = expected_fixed.as_ref();
                    let Some(first) = fixed_arg(self, items[0], hint, "left argument") else {
                        return Ty::Error;
                    };
                    let Some(second) = fixed_arg(self, items[1], hint, "right argument") else {
                        return Ty::Error;
                    };
                    (first, second)
                } else if left_lit {
                    let Some(second) = fixed_arg(self, items[1], None, "right argument") else {
                        return Ty::Error;
                    };
                    let Some(first) = fixed_arg(self, items[0], Some(&second), "left argument")
                    else {
                        return Ty::Error;
                    };
                    (first, second)
                } else {
                    let Some(first) = fixed_arg(self, items[0], None, "left argument") else {
                        return Ty::Error;
                    };
                    let Some(second) = fixed_arg(self, items[1], Some(&first), "right argument")
                    else {
                        return Ty::Error;
                    };
                    (first, second)
                };
                if first != second {
                    self.diag(
                        span,
                        format!(
                            "`int.{name}` needs both operands to have the same fixed-width type, found `{first}` and `{second}`"
                        ),
                    );
                    return Ty::Error;
                }
                Ty::result(first, self.num_error_ty())
            }
            "neg" | "abs" => {
                if !check_count(self, 1) {
                    return Ty::Error;
                }
                let Some(base) = fixed_arg(self, items[0], expected_fixed.as_ref(), "argument")
                else {
                    return Ty::Error;
                };
                Ty::result(base, self.num_error_ty())
            }
            _ => {
                self.diag(span, format!("`int` has no function `{name}`"));
                Ty::Error
            }
        }
    }

    fn call_decimal_namespace(
        &mut self,
        name: &str,
        args: &ast::Args,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let Some(items) = self.positional(args, span, name) else {
            return Ty::Error;
        };
        let error = self.num_error_ty();
        let check_args = |checker: &mut Self, count: usize| -> bool {
            if items.len() != count {
                checker.diag(
                    span,
                    format!(
                        "`decimal.{name}` expects {count} argument(s), found {}",
                        items.len()
                    ),
                );
                return false;
            }
            true
        };
        let plain_rounding = |checker: &mut Self, item: &ast::Expr| -> bool {
            let expected = checker.rounding_ty();
            let ty = checker.check_expr(item, Some(&expected));
            let before = checker.diags.len();
            checker.expect(item.span(), &expected, &ty, " in `decimal` rounding mode");
            checker.diags.len() == before
        };
        let fixed_target = self.fixed_decimal_target(expected);
        let expected_decimal = fixed_target.map(|(scale, width)| Ty::decimal_fixed(scale, width));
        let validate_decimal = |checker: &mut Self,
                                item: &ast::Expr,
                                ty: Ty,
                                which: &str|
         -> Option<(Ty, bool)> {
            let (base, wrapped) =
                checker.numeric_operand(&ty, item.span(), &format!("`decimal.{name}` {which}"))?;
            if !matches!(base, Ty::DecimalFixed { .. }) {
                checker.diag(
                    item.span(),
                    format!("`decimal.{name}` {which} needs `Decimal<S, W>`, found `{base}`"),
                );
                return None;
            }
            Some((base, wrapped))
        };
        let check_fixed_arg = |checker: &mut Self,
                               item: &ast::Expr,
                               which: &str,
                               hint: Option<&Ty>|
         -> Option<(Ty, bool)> {
            let ty = checker.check_expr(item, hint);
            validate_decimal(checker, item, ty, which)
        };
        let check_literal_width = |checker: &mut Self,
                                   item: &ast::Expr,
                                   width: Option<DecimalWidth>,
                                   which: &str|
         -> Option<(Ty, bool)> {
            let ty = checker.check_decimal_literal_width(item, width);
            validate_decimal(checker, item, ty, which)
        };
        if name == "from_json_number" {
            if !check_args(self, 1) {
                return Ty::Error;
            }
            let Some((scale, width)) = self.option_decimal_fixed_target(expected) else {
                self.diag(
                    span,
                    "`decimal.from_json_number` needs a contextual `Option<Decimal<S, W>>` target"
                        .to_string(),
                );
                return Ty::Error;
            };
            let ty = self.check_expr(items[0], Some(&Ty::JsonNumber));
            self.expect(
                items[0].span(),
                &Ty::JsonNumber,
                &ty,
                " in `decimal.from_json_number`",
            );
            return Ty::option(Ty::decimal_fixed(scale, width));
        }
        if let Some(rest) = name.strip_prefix("from_") {
            if let Some(from) = FixedInt::from_name(rest) {
                if !check_args(self, 1) {
                    return Ty::Error;
                }
                let Some((scale, width)) = fixed_target else {
                    self.diag(
                        span,
                        format!("`decimal.{name}` needs a contextual `Decimal<S, W>` target"),
                    );
                    return Ty::Error;
                };
                let target = Ty::decimal_fixed(scale, width);
                let param = Ty::Fixed(from);
                let ty = self.check_expr(items[0], Some(&param));
                self.expect(
                    items[0].span(),
                    &param,
                    &ty,
                    &format!(" in `decimal.{name}`"),
                );
                return Ty::result(target, error);
            }
        }
        match name {
            "add" | "sub" | "mul" | "div" | "rem" => {
                if !check_args(self, 2) {
                    return Ty::Error;
                }
                let left_lit = decimal_literal_parts(items[0]).is_some();
                let right_lit = decimal_literal_parts(items[1]).is_some();
                let resolve_operands = |checker: &mut Self| -> Option<(Ty, Ty)> {
                    let (left, right) = if name == "mul" {
                        if left_lit && right_lit {
                            let width = fixed_target.map(|(_, width)| width);
                            (
                                check_literal_width(checker, items[0], width, "left argument")?.0,
                                check_literal_width(checker, items[1], width, "right argument")?.0,
                            )
                        } else if left_lit {
                            let right =
                                check_fixed_arg(checker, items[1], "right argument", None)?.0;
                            let width = decimal_width_hint(&right)
                                .or_else(|| fixed_target.map(|(_, width)| width));
                            let left =
                                check_literal_width(checker, items[0], width, "left argument")?.0;
                            (left, right)
                        } else if right_lit {
                            let left = check_fixed_arg(checker, items[0], "left argument", None)?.0;
                            let width = decimal_width_hint(&left)
                                .or_else(|| fixed_target.map(|(_, width)| width));
                            let right =
                                check_literal_width(checker, items[1], width, "right argument")?.0;
                            (left, right)
                        } else {
                            (
                                check_fixed_arg(checker, items[0], "left argument", None)?.0,
                                check_fixed_arg(checker, items[1], "right argument", None)?.0,
                            )
                        }
                    } else if left_lit && right_lit {
                        (
                            check_fixed_arg(
                                checker,
                                items[0],
                                "left argument",
                                expected_decimal.as_ref(),
                            )?
                            .0,
                            check_fixed_arg(
                                checker,
                                items[1],
                                "right argument",
                                expected_decimal.as_ref(),
                            )?
                            .0,
                        )
                    } else if left_lit {
                        let right = check_fixed_arg(checker, items[1], "right argument", None)?.0;
                        let left =
                            check_fixed_arg(checker, items[0], "left argument", Some(&right))?.0;
                        (left, right)
                    } else if right_lit {
                        let left = check_fixed_arg(checker, items[0], "left argument", None)?.0;
                        let right =
                            check_fixed_arg(checker, items[1], "right argument", Some(&left))?.0;
                        (left, right)
                    } else {
                        (
                            check_fixed_arg(checker, items[0], "left argument", None)?.0,
                            check_fixed_arg(checker, items[1], "right argument", None)?.0,
                        )
                    };
                    Some((left, right))
                };
                let Some((left_base, right_base)) = resolve_operands(self) else {
                    return Ty::Error;
                };
                let (
                    Ty::DecimalFixed {
                        scale: ls,
                        width: lw,
                    },
                    Ty::DecimalFixed {
                        scale: rs,
                        width: rw,
                    },
                ) = (&left_base, &right_base)
                else {
                    return Ty::Error;
                };
                if lw != rw {
                    self.diag(
                        span,
                        format!(
                            "`decimal.{name}` needs both operands to have the same Decimal width, found `{}` and `{}`",
                            lw.name(),
                            rw.name()
                        ),
                    );
                    return Ty::Error;
                }
                if name == "mul" {
                    let total = *ls as u16 + *rs as u16;
                    if total > 28 {
                        self.diag(span, "Decimal multiplication scale exceeds 28".to_string());
                        return Ty::Error;
                    }
                    return Ty::result(Ty::decimal_fixed(total as u8, *lw), error);
                }
                if ls != rs {
                    self.diag(
                        span,
                        format!(
                            "`decimal.{name}` needs both operands to have the same Decimal scale, found `{ls}` and `{rs}`"
                        ),
                    );
                    return Ty::Error;
                }
                Ty::result(Ty::decimal_fixed(*ls, *lw), error)
            }
            "neg" | "abs" => {
                if !check_args(self, 1) {
                    return Ty::Error;
                }
                let Some((base, _)) =
                    check_fixed_arg(self, items[0], "argument", expected_decimal.as_ref())
                else {
                    return Ty::Error;
                };
                if let Ty::DecimalFixed { scale, width } = base {
                    Ty::result(Ty::decimal_fixed(scale, width), error)
                } else {
                    Ty::Error
                }
            }
            "round" => {
                if !check_args(self, 2) {
                    return Ty::Error;
                }
                let Some((scale, width)) = fixed_target else {
                    self.diag(
                        span,
                        "`decimal.round` needs a contextual `Decimal<S, W>` target".to_string(),
                    );
                    return Ty::Error;
                };
                let Some((base, _)) = check_fixed_arg(self, items[0], "value", None) else {
                    return Ty::Error;
                };
                if !matches!(base, Ty::DecimalFixed { .. }) || !plain_rounding(self, items[1]) {
                    return Ty::Error;
                }
                Ty::result(Ty::decimal_fixed(scale, width), error)
            }
            "add_round" | "sub_round" | "mul_round" | "div_round" => {
                if !check_args(self, 3) {
                    return Ty::Error;
                }
                let Some((scale, width)) = fixed_target else {
                    self.diag(
                        span,
                        format!("`decimal.{name}` needs a contextual `Decimal<S, W>` target"),
                    );
                    return Ty::Error;
                };
                let left_lit = decimal_literal_parts(items[0]).is_some();
                let right_lit = decimal_literal_parts(items[1]).is_some();
                let check_operand = |checker: &mut Self,
                                     item: &ast::Expr,
                                     which: &str,
                                     width_hint: Option<DecimalWidth>|
                 -> Option<(Ty, bool)> {
                    let ty = if decimal_literal_parts(item).is_some() {
                        checker.check_decimal_literal_width(item, width_hint)
                    } else {
                        checker.check_expr(item, None)
                    };
                    let (base, wrapped) = checker.numeric_operand(
                        &ty,
                        item.span(),
                        &format!("`decimal.{name}` {which}"),
                    )?;
                    if !matches!(base, Ty::DecimalFixed { .. }) {
                        checker.diag(
                            item.span(),
                            format!(
                                "`decimal.{name}` {which} needs `Decimal<S, W>`, found `{base}`"
                            ),
                        );
                        return None;
                    }
                    Some((base, wrapped))
                };
                let (left_base, right_base) = if left_lit && !right_lit {
                    let Some((right_base, _)) =
                        check_operand(self, items[1], "right argument", None)
                    else {
                        return Ty::Error;
                    };
                    let width_hint = decimal_width_hint(&right_base);
                    let Some((left_base, _)) =
                        check_operand(self, items[0], "left argument", width_hint)
                    else {
                        return Ty::Error;
                    };
                    (left_base, right_base)
                } else if right_lit && !left_lit {
                    let Some((left_base, _)) = check_operand(self, items[0], "left argument", None)
                    else {
                        return Ty::Error;
                    };
                    let width_hint = decimal_width_hint(&left_base);
                    let Some((right_base, _)) =
                        check_operand(self, items[1], "right argument", width_hint)
                    else {
                        return Ty::Error;
                    };
                    (left_base, right_base)
                } else {
                    let Some((left_base, _)) = check_operand(self, items[0], "left argument", None)
                    else {
                        return Ty::Error;
                    };
                    let Some((right_base, _)) =
                        check_operand(self, items[1], "right argument", None)
                    else {
                        return Ty::Error;
                    };
                    (left_base, right_base)
                };
                let (Ty::DecimalFixed { width: lw, .. }, Ty::DecimalFixed { width: rw, .. }) =
                    (&left_base, &right_base)
                else {
                    return Ty::Error;
                };
                if lw != rw {
                    self.diag(
                        span,
                        format!(
                            "`decimal.{name}` needs both operands to have the same Decimal width, found `{}` and `{}`",
                            lw.name(),
                            rw.name()
                        ),
                    );
                    return Ty::Error;
                }
                if !plain_rounding(self, items[2]) {
                    return Ty::Error;
                }
                Ty::result(Ty::decimal_fixed(scale, width), error)
            }
            _ => {
                self.diag(span, format!("`decimal` has no function `{name}`"));
                Ty::Error
            }
        }
    }

    /// Canonical `bytes.*` calls that do not take a `Bytes` receiver:
    /// `bytes.empty()` and `bytes.from_str(s)`. The other operations route
    /// through `call_builtin_namespace` so receiver sugar shares one checker.
    fn call_bytes_namespace(
        &mut self,
        name: &str,
        args: &ast::Args,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        match name {
            "empty" => {
                let Some(items) = self.positional(args, span, "bytes.empty") else {
                    return Ty::Error;
                };
                if !items.is_empty() {
                    self.diag(
                        span,
                        format!("`bytes.empty` expects 0 arguments, found {}", items.len()),
                    );
                }
                Ty::Bytes
            }
            "from_utf8" | "from_ascii" | "from_utf16_le" | "from_utf16_be" | "from_utf32_le"
            | "from_utf32_be" => {
                let Some(items) = self.positional(args, span, &format!("bytes.{name}")) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(
                        span,
                        format!("`bytes.{name}` expects 1 argument, found {}", items.len()),
                    );
                    return Ty::Error;
                }
                let source = match name {
                    "from_utf8" => Ty::Text(TextType::Utf8),
                    "from_ascii" => Ty::Text(TextType::Ascii),
                    "from_utf16_le" | "from_utf16_be" => Ty::Text(TextType::Utf16),
                    _ => Ty::Text(TextType::Utf32),
                };
                let ty = self.check_expr(items[0], Some(&source));
                self.expect(
                    items[0].span(),
                    &source,
                    &ty,
                    &format!(" in `bytes.{name}`"),
                );
                Ty::Bytes
            }
            _ => self.call_builtin_namespace("bytes", name, args, span, expected),
        }
    }

    /// Canonical `display.to_string(value)`.
    fn call_display(
        &mut self,
        name: &str,
        args: &ast::Args,
        span: Span,
        _expected: Option<&Ty>,
    ) -> Ty {
        if name != "to_string" {
            self.diag(span, format!("`display` has no function `{name}`"));
            return Ty::Error;
        }
        let Some(items) = self.positional(args, span, "display.to_string") else {
            return Ty::Error;
        };
        if items.len() != 1 {
            self.diag(
                span,
                format!(
                    "`display.to_string` expects 1 argument, found {}",
                    items.len()
                ),
            );
            return Ty::Error;
        }
        let ty = self.check_expr(items[0], None);
        let ty = self.resolve_deep(&ty);
        if matches!(&ty, Ty::Unit) {
            self.diag(span, "`Unit` has no value to convert to `Utf8`");
            return Ty::Error;
        }
        if contains_function(&ty) || self.type_contains_fnptr(&ty) {
            self.diag(
                span,
                "a value containing a function or opaque handle cannot be converted to `Utf8`",
            );
            return Ty::Error;
        }
        Ty::Text(TextType::Utf8)
    }

    fn call_expect(&mut self, name: &str, args: &ast::Args, span: Span) -> Ty {
        if !self.in_test {
            self.diag(span, "`expect` is only available inside a `test` block");
            return Ty::Error;
        }
        let Some(items) = self.positional(args, span, name) else {
            return Ty::Error;
        };
        match name {
            "eq" | "not_equal" => {
                if items.len() != 2 {
                    self.diag(span, format!("`expect.{name}` expects 2 arguments"));
                    return Ty::Error;
                }
                let (left_raw, right_raw) = self.check_pair_expr(items[0], items[1], None);
                let unwrap_num_result = |checker: &Self, ty: &Ty| -> Option<Ty> {
                    let resolved = checker.resolve_deep(ty);
                    if let Ty::Result(ok, err) = resolved {
                        let err = checker.resolve_deep(&err);
                        if err == checker.num_error_ty() {
                            return Some(*ok);
                        }
                    }
                    None
                };
                let left_unwrapped = unwrap_num_result(self, &left_raw);
                let right_unwrapped = unwrap_num_result(self, &right_raw);
                let both_results = left_unwrapped.is_some() && right_unwrapped.is_some();
                let left = if both_results {
                    left_raw.clone()
                } else {
                    left_unwrapped.unwrap_or_else(|| left_raw.clone())
                };
                let right = if both_results {
                    right_raw.clone()
                } else {
                    right_unwrapped.unwrap_or_else(|| right_raw.clone())
                };
                let left_resolved = self.resolve_deep(&left);
                let right_resolved = self.resolve_deep(&right);
                if contains_function(&left_resolved)
                    || contains_function(&right_resolved)
                    || self.type_contains_fnptr(&left_resolved)
                    || self.type_contains_fnptr(&right_resolved)
                {
                    self.diag(
                        span,
                        "values containing a function or opaque handle cannot be compared"
                            .to_string(),
                    );
                    return Ty::Error;
                }
                let numeric_mix = matches!(
                    (&left_resolved, &right_resolved),
                    (Ty::Int, Ty::Decimal) | (Ty::Decimal, Ty::Int)
                );
                if !numeric_mix {
                    self.expect_same(items[1].span(), &left, &right, " in this assertion");
                }
                Ty::Unit
            }
            "true" | "false" => {
                if items.len() != 1 {
                    self.diag(span, format!("`expect.{name}` expects 1 argument"));
                    return Ty::Error;
                }
                let ty = self.check_expr(items[0], Some(&Ty::Bool));
                self.expect(items[0].span(), &Ty::Bool, &ty, " in this assertion");
                Ty::Unit
            }
            "contains" => {
                if items.len() != 2 {
                    self.diag(span, "`expect.contains` expects 2 arguments");
                    return Ty::Error;
                }
                let haystack = self.check_expr(items[0], None);
                let haystack = self.resolve_deep(&haystack);
                let needle_expected = match &haystack {
                    Ty::Text(TextType::Utf8) => Ty::Text(TextType::Utf8),
                    Ty::List(element) | Ty::Set(element) => *(*element).clone(),
                    Ty::Map(key, _) => *(*key).clone(),
                    Ty::Dict(_) => Ty::Text(TextType::Utf8),
                    Ty::Error => return Ty::Error,
                    other => {
                        let shown = self.display_ty(other);
                        self.diag(
                            items[0].span(),
                            format!(
                                "`expect.contains` needs a List, Utf8, Map, Dict, or Set haystack, found `{shown}`"
                            ),
                        );
                        return Ty::Error;
                    }
                };
                if self.type_contains_fnptr(&needle_expected) {
                    self.diag(
                        items[1].span(),
                        "values containing a function or opaque handle cannot be compared"
                            .to_string(),
                    );
                    return Ty::Error;
                }
                let ty = self.check_expr(items[1], Some(&needle_expected));
                self.expect(
                    items[1].span(),
                    &needle_expected,
                    &ty,
                    " as the `expect.contains` needle",
                );
                Ty::Unit
            }
            "some" | "none" | "ok" | "err" => {
                if items.len() != 1 {
                    self.diag(span, format!("`expect.{name}` expects 1 argument"));
                    return Ty::Error;
                }
                let ty = self.check_expr(items[0], None);
                let resolved = self.resolve_deep(&ty);
                let expected = match name {
                    "some" | "none" => "Option",
                    _ => "Result",
                };
                match &resolved {
                    Ty::Option(_) if matches!(name, "some" | "none") => {}
                    Ty::Result(_, _) if matches!(name, "ok" | "err") => {}
                    Ty::Error => {}
                    other => {
                        let shown = self.display_ty(other);
                        self.diag(
                            items[0].span(),
                            format!("`expect.{name}` needs an `{expected}` value, found `{shown}`"),
                        );
                    }
                }
                Ty::Unit
            }
            _ => {
                self.diag(span, format!("`expect` has no function `{name}`"));
                Ty::Error
            }
        }
    }

    fn text_method(
        &mut self,
        kind: TextType,
        name: &str,
        args: &ast::Args,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let this = Ty::Text(kind);
        let Some(items) = self.positional(args, span, name) else {
            return Ty::Error;
        };
        let require_arity = |checker: &mut Self, count: usize| -> bool {
            if items.len() != count {
                checker.diag(
                    span,
                    format!(
                        "`{}.{name}` expects {count} argument(s), found {}",
                        kind.name(),
                        items.len()
                    ),
                );
                return false;
            }
            true
        };
        // Explicit conversions: `x.to_ascii()`, `x.to_utf8()`, ...
        if let Some(rest) = name.strip_prefix("to_") {
            if let Some(target) = match rest {
                "ascii" => Some(TextType::Ascii),
                "utf8" => Some(TextType::Utf8),
                "utf16" => Some(TextType::Utf16),
                "utf32" => Some(TextType::Utf32),
                _ => None,
            } {
                if require_arity(self, 0) {
                    return Ty::option(Ty::Text(target));
                }
                return Ty::Error;
            }
            if matches!(rest, "bytes" | "bytes_le" | "bytes_be") {
                if matches!(kind, TextType::Utf16 | TextType::Utf32) && rest == "bytes" {
                    self.diag(
                        span,
                        format!(
                            "`{}.to_bytes` requires explicit endianness: use `to_bytes_le` or `to_bytes_be`",
                            kind.name()
                        ),
                    );
                    return Ty::Error;
                }
                if require_arity(self, 0) {
                    return Ty::option(Ty::Bytes);
                }
                return Ty::Error;
            }
        }
        if kind == TextType::Utf8 {
            // Full text operations on Utf8 mirror legacy `str.*`, but use the
            // canonical `U64` count/index type and return `Utf8`.
            let arity = match name {
                "len" | "trim" | "trim_indent" | "lower" | "upper" | "chars" => 0,
                "parse_int" | "parse_decimal" | "parse" | "parse_bool" => 0,
                "byte_len" | "utf16_len" | "lines" => 0,
                "find" | "repeat" => 1,
                "split" | "starts_with" | "ends_with" | "contains" => 1,
                "replace" | "slice" => 2,
                "get" => 1,
                _ => {
                    self.diag(span, format!("`Utf8` has no method `{name}`"));
                    return Ty::Error;
                }
            };
            if items.len() != arity {
                self.diag(
                    span,
                    format!(
                        "`Utf8.{name}` expects {arity} argument(s), found {}",
                        items.len()
                    ),
                );
                return Ty::Error;
            }
            match name {
                "find" => {
                    let ty = self.check_expr(items[0], Some(&this));
                    self.expect(items[0].span(), &this, &ty, " in `Utf8.find`");
                    Ty::option(Ty::Fixed(FixedInt::U64))
                }
                "repeat" => {
                    let count_ty = Ty::Fixed(FixedInt::U64);
                    let ty = self.check_expr(items[0], Some(&count_ty));
                    self.expect(items[0].span(), &count_ty, &ty, " in `Utf8.repeat`");
                    this
                }
                "split" | "starts_with" | "ends_with" | "contains" => {
                    for item in &items {
                        let ty = self.check_expr(item, Some(&this));
                        self.expect(item.span(), &this, &ty, &format!(" in `Utf8.{name}`"));
                    }
                    if name == "split" {
                        Ty::list(this)
                    } else {
                        Ty::Bool
                    }
                }
                "replace" => {
                    for item in &items {
                        let ty = self.check_expr(item, Some(&this));
                        self.expect(item.span(), &this, &ty, " in `Utf8.replace`");
                    }
                    this
                }
                "slice" => {
                    let index_ty = Ty::Fixed(FixedInt::U64);
                    for item in &items {
                        let ty = self.check_expr(item, Some(&index_ty));
                        self.expect(item.span(), &index_ty, &ty, " in `Utf8.slice`");
                    }
                    this
                }
                "get" => {
                    let index_ty = Ty::Fixed(FixedInt::U64);
                    let ty = self.check_expr(items[0], Some(&index_ty));
                    self.expect(items[0].span(), &index_ty, &ty, " in `Utf8.get`");
                    Ty::option(Ty::Fixed(FixedInt::U32))
                }
                "len" | "byte_len" | "utf16_len" => Ty::Fixed(FixedInt::U64),
                "chars" | "lines" => Ty::list(this),
                "parse_int" => Ty::option(Ty::Fixed(FixedInt::I64)),
                "parse_bool" => Ty::option(Ty::Bool),
                "parse" => {
                    let target = expected
                        .map(|ty| self.resolve_deep(ty))
                        .and_then(|ty| match ty {
                            Ty::Option(inner) => match self.resolve_deep(&inner) {
                                Ty::Fixed(kind) => Some(kind),
                                _ => None,
                            },
                            _ => None,
                        });
                    match target {
                        Some(kind) => Ty::option(Ty::Fixed(kind)),
                        None => {
                            self.diag(
                                span,
                                "`Utf8.parse` needs a contextual fixed-width integer `Option<T>` target"
                                    .to_string(),
                            );
                            Ty::Error
                        }
                    }
                }
                "parse_decimal" => {
                    if let Some((scale, width)) = self.option_decimal_fixed_target(expected) {
                        Ty::option(Ty::decimal_fixed(scale, width))
                    } else {
                        self.diag(
                            span,
                            "`Utf8.parse_decimal` needs a contextual `Option<Decimal<S, W>>` target"
                                .to_string(),
                        );
                        Ty::Error
                    }
                }
                _ => this,
            }
        } else {
            // Ascii/Utf16/Utf32 expose unit-level operations and conversions.
            let arity = match name {
                "len" | "chars" => 0,
                "get" => 1,
                "slice" => 2,
                _ => {
                    self.diag(span, format!("`{}` has no method `{name}`", kind.name()));
                    return Ty::Error;
                }
            };
            if items.len() != arity {
                self.diag(
                    span,
                    format!(
                        "`{}.{name}` expects {arity} argument(s), found {}",
                        kind.name(),
                        items.len()
                    ),
                );
                return Ty::Error;
            }
            match name {
                "len" => Ty::Fixed(FixedInt::U64),
                "chars" => Ty::list(this),
                "get" => {
                    let index_ty = Ty::Fixed(FixedInt::U64);
                    let ty = self.check_expr(items[0], Some(&index_ty));
                    self.expect(
                        items[0].span(),
                        &index_ty,
                        &ty,
                        &format!(" in `{}.get`", kind.name()),
                    );
                    Ty::option(kind.unit_ty())
                }
                "slice" => {
                    let index_ty = Ty::Fixed(FixedInt::U64);
                    for item in &items {
                        let ty = self.check_expr(item, Some(&index_ty));
                        self.expect(
                            item.span(),
                            &index_ty,
                            &ty,
                            &format!(" in `{}.slice`", kind.name()),
                        );
                    }
                    this
                }
                _ => Ty::Error,
            }
        }
    }

    fn builtin_method(
        &mut self,
        receiver: &Ty,
        name: &str,
        args: &ast::Args,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let receiver = self.resolve_deep(receiver);

        match &receiver {
            Ty::Str => {
                let arity = match name {
                    "len" => 0,
                    "trim" | "trim_indent" | "lower" | "upper" | "chars" => 0,
                    "parse_int" | "parse_decimal" => 0,
                    "split" | "starts_with" | "ends_with" | "contains" => 1,
                    "replace" | "slice" => 2,
                    _ => {
                        self.diag(span, format!("`Str` has no method `{name}`"));
                        return Ty::Error;
                    }
                };
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != arity {
                    self.diag(
                        span,
                        format!(
                            "`Str.{name}` expects {arity} argument(s), found {}",
                            items.len()
                        ),
                    );
                    return Ty::Error;
                }
                match name {
                    "split" | "starts_with" | "ends_with" | "contains" => {
                        for item in &items {
                            let ty = self.check_expr(item, Some(&Ty::Str));
                            self.expect(item.span(), &Ty::Str, &ty, &format!(" in `Str.{name}`"));
                        }
                        if name == "split" {
                            Ty::list(Ty::Str)
                        } else {
                            Ty::Bool
                        }
                    }
                    "replace" => {
                        for item in &items {
                            let ty = self.check_expr(item, Some(&Ty::Str));
                            self.expect(item.span(), &Ty::Str, &ty, " in `Str.replace`");
                        }
                        Ty::Str
                    }
                    "slice" => {
                        for item in &items {
                            let ty = self.check_expr(item, Some(&Ty::Int));
                            self.expect(item.span(), &Ty::Int, &ty, " in `Str.slice`");
                        }
                        Ty::Str
                    }
                    "len" => Ty::Int,
                    "chars" => Ty::list(Ty::Str),
                    "parse_int" => Ty::option(Ty::Int),
                    "parse_decimal" => Ty::option(Ty::Decimal),
                    _ => Ty::Str,
                }
            }
            Ty::Bytes => {
                if let Some((is_get, bits, signed, _little)) = parse_endian_helper(name) {
                    let Some(fixed) = fixed_int_for(bits, signed) else {
                        return Ty::Error;
                    };
                    let arity = if is_get { 1 } else { 2 };
                    let Some(items) = self.positional(args, span, name) else {
                        return Ty::Error;
                    };
                    if items.len() != arity {
                        self.diag(
                            span,
                            format!(
                                "`Bytes.{name}` expects {arity} argument(s), found {}",
                                items.len()
                            ),
                        );
                        return Ty::Error;
                    }
                    let offset_ty = Ty::Fixed(FixedInt::U64);
                    let offset = self.check_expr(items[0], Some(&offset_ty));
                    self.expect(
                        items[0].span(),
                        &offset_ty,
                        &offset,
                        &format!(" in `Bytes.{name}`"),
                    );
                    if is_get {
                        return Ty::option(Ty::Fixed(fixed));
                    }
                    let value_ty = Ty::Fixed(fixed);
                    let value = self.check_expr(items[1], Some(&value_ty));
                    self.expect(
                        items[1].span(),
                        &value_ty,
                        &value,
                        &format!(" in `Bytes.{name}`"),
                    );
                    return Ty::option(Ty::Bytes);
                }
                let text_conversion = matches!(
                    name,
                    "to_utf8"
                        | "to_ascii"
                        | "to_utf16_le"
                        | "to_utf16_be"
                        | "to_utf32_le"
                        | "to_utf32_be"
                );
                let arity = match name {
                    "len" => 0,
                    "get" | "concat" => 1,
                    "slice" => 2,
                    _ if text_conversion => 0,
                    _ => {
                        self.diag(span, format!("`Bytes` has no method `{name}`"));
                        return Ty::Error;
                    }
                };
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != arity {
                    self.diag(
                        span,
                        format!(
                            "`Bytes.{name}` expects {arity} argument(s), found {}",
                            items.len()
                        ),
                    );
                    return Ty::Error;
                }
                match name {
                    "len" => Ty::Fixed(FixedInt::U64),
                    "get" => {
                        let index_ty = Ty::Fixed(FixedInt::U64);
                        let ty = self.check_expr(items[0], Some(&index_ty));
                        self.expect(items[0].span(), &index_ty, &ty, " in `Bytes.get`");
                        Ty::option(Ty::Fixed(FixedInt::U8))
                    }
                    "slice" => {
                        let index_ty = Ty::Fixed(FixedInt::U64);
                        for item in &items {
                            let ty = self.check_expr(item, Some(&index_ty));
                            self.expect(item.span(), &index_ty, &ty, " in `Bytes.slice`");
                        }
                        Ty::Bytes
                    }
                    "concat" => {
                        let ty = self.check_expr(items[0], Some(&Ty::Bytes));
                        self.expect(items[0].span(), &Ty::Bytes, &ty, " in `Bytes.concat`");
                        Ty::Bytes
                    }
                    "to_utf8" => Ty::option(Ty::Text(TextType::Utf8)),
                    "to_ascii" => Ty::option(Ty::Text(TextType::Ascii)),
                    "to_utf16_le" | "to_utf16_be" => Ty::option(Ty::Text(TextType::Utf16)),
                    "to_utf32_le" | "to_utf32_be" => Ty::option(Ty::Text(TextType::Utf32)),
                    _ => Ty::Error,
                }
            }
            Ty::Text(kind) => self.text_method(*kind, name, args, span, expected),
            Ty::List(element) => self.list_method(element, name, args, span, expected),
            Ty::Array(inner, dims) => {
                if name == "len" {
                    self.require_arity(args, span, 0, name);
                    Ty::Fixed(FixedInt::U64)
                } else if name == "get" {
                    let Some(items) = self.positional(args, span, name) else {
                        return Ty::Error;
                    };
                    if items.len() != 1 {
                        self.diag(span, "`Array.get` expects 1 argument".to_string());
                        return Ty::Error;
                    }
                    let index_ty = Ty::Fixed(FixedInt::U64);
                    let index = self.check_expr(items[0], Some(&index_ty));
                    self.expect(items[0].span(), &index_ty, &index, " in `Array.get`");
                    let element = if dims.len() == 1 {
                        *inner.clone()
                    } else {
                        Ty::Array(inner.clone(), dims[1..].to_vec())
                    };
                    Ty::option(element)
                } else {
                    self.diag(span, format!("an array has no method `{name}`"));
                    Ty::Error
                }
            }
            Ty::Set(element) => {
                let arity = match name {
                    "len" => 0,
                    "insert" | "remove" | "contains" => 1,
                    "union" | "intersect" | "difference" => 1,
                    "is_subset" | "is_superset" | "symmetric_difference" => 1,
                    _ => {
                        self.diag(span, format!("`Set` has no method `{name}`"));
                        return Ty::Error;
                    }
                };
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != arity {
                    self.diag(
                        span,
                        format!(
                            "`Set.{name}` expects {arity} argument(s), found {}",
                            items.len()
                        ),
                    );
                    return Ty::Error;
                }
                if name == "len" {
                    return Ty::Fixed(FixedInt::U64);
                }
                if self.type_contains_fnptr(element) {
                    self.diag(
                        span,
                        "`Set` elements must support `Eq` and `Ord`; elements cannot contain a function or opaque handle"
                            .to_string(),
                    );
                    return Ty::Error;
                }
                let set_ty = Ty::set(*element.clone());
                let expected = if matches!(
                    name,
                    "union"
                        | "intersect"
                        | "difference"
                        | "is_subset"
                        | "is_superset"
                        | "symmetric_difference"
                ) {
                    set_ty.clone()
                } else {
                    *element.clone()
                };
                for item in &items {
                    let ty = self.check_expr(item, Some(&expected));
                    self.expect(item.span(), &expected, &ty, &format!(" in `Set.{name}`"));
                }
                let resolved_element = self.resolve_deep(element);
                if self.type_contains_fnptr(&resolved_element) {
                    self.diag(
                        span,
                        "`Set` elements must support `Eq` and `Ord`; elements cannot contain a function or opaque handle"
                            .to_string(),
                    );
                    return Ty::Error;
                }
                if matches!(name, "contains" | "is_subset" | "is_superset") {
                    Ty::Bool
                } else {
                    set_ty
                }
            }
            Ty::Map(key, value) => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                let expected: Vec<Ty> = match name {
                    "len" | "keys" | "values" | "entries" => vec![],
                    "get" | "remove" | "contains_key" => vec![*key.clone()],
                    "insert" => vec![*key.clone(), *value.clone()],
                    _ => {
                        self.diag(span, format!("`Map` has no method `{name}`"));
                        return Ty::Error;
                    }
                };
                if matches!(name, "get" | "remove" | "contains_key" | "insert")
                    && self.type_contains_fnptr(key)
                {
                    self.diag(
                        span,
                        "`Map` keys must support `Eq` and `Ord`; keys cannot contain a function or opaque handle"
                            .to_string(),
                    );
                    return Ty::Error;
                }
                if items.len() != expected.len() {
                    self.diag(
                        span,
                        format!(
                            "`Map.{name}` expects {} argument(s), found {}",
                            expected.len(),
                            items.len()
                        ),
                    );
                    return Ty::Error;
                }
                for (item, expected) in items.iter().zip(expected.iter()) {
                    let ty = self.check_expr(item, Some(expected));
                    self.expect(item.span(), expected, &ty, &format!(" in `Map.{name}`"));
                }
                if matches!(name, "get" | "remove" | "contains_key" | "insert") {
                    let resolved_key = self.resolve_deep(key);
                    if self.type_contains_fnptr(&resolved_key) {
                        self.diag(
                            span,
                            "`Map` keys must support `Eq` and `Ord`; keys cannot contain a function or opaque handle"
                                .to_string(),
                        );
                        return Ty::Error;
                    }
                }
                match name {
                    "len" => Ty::Fixed(FixedInt::U64),
                    "get" => Ty::option(*value.clone()),
                    "insert" | "remove" => Ty::map(*key.clone(), *value.clone()),
                    "keys" => Ty::list(*key.clone()),
                    "values" => Ty::list(*value.clone()),
                    "entries" => {
                        let Some(prelude) = self.program.prelude() else {
                            return Ty::Error;
                        };
                        Ty::list(pair_ty(prelude, *key.clone(), *value.clone()))
                    }
                    "contains_key" => Ty::Bool,
                    _ => Ty::Error,
                }
            }
            Ty::Dict(value) => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                let expected: Vec<Ty> = match name {
                    "len" | "keys" | "values" | "entries" => vec![],
                    "get" | "remove" | "contains_key" => vec![Ty::Text(TextType::Utf8)],
                    "insert" => vec![Ty::Text(TextType::Utf8), *value.clone()],
                    _ => {
                        self.diag(span, format!("`Dict` has no method `{name}`"));
                        return Ty::Error;
                    }
                };
                if items.len() != expected.len() {
                    self.diag(
                        span,
                        format!(
                            "`Dict.{name}` expects {} argument(s), found {}",
                            expected.len(),
                            items.len()
                        ),
                    );
                    return Ty::Error;
                }
                for (item, expected) in items.iter().zip(expected.iter()) {
                    let ty = self.check_expr(item, Some(expected));
                    self.expect(item.span(), expected, &ty, &format!(" in `Dict.{name}`"));
                }
                match name {
                    "len" => Ty::Fixed(FixedInt::U64),
                    "get" => Ty::option(*value.clone()),
                    "insert" | "remove" => Ty::dict(*value.clone()),
                    "keys" => Ty::list(Ty::Text(TextType::Utf8)),
                    "values" => Ty::list(*value.clone()),
                    "entries" => {
                        let Some(prelude) = self.program.prelude() else {
                            return Ty::Error;
                        };
                        Ty::list(pair_ty(prelude, Ty::Text(TextType::Utf8), *value.clone()))
                    }
                    "contains_key" => Ty::Bool,
                    _ => Ty::Error,
                }
            }
            Ty::Option(inner) => {
                let inner = *inner.clone();
                match name {
                    "is_some" | "is_none" => {
                        self.require_arity(args, span, 0, name);
                        Ty::Bool
                    }
                    "unwrap_or" => {
                        let Some(items) = self.positional(args, span, name) else {
                            return Ty::Error;
                        };
                        if items.len() != 1 {
                            self.diag(span, "`Option.unwrap_or` expects 1 argument".to_string());
                            return Ty::Error;
                        }
                        let ty = self.check_expr(items[0], Some(&inner));
                        self.expect(items[0].span(), &inner, &ty, " in `unwrap_or`");
                        inner
                    }
                    "map" => {
                        let Some(items) = self.positional(args, span, name) else {
                            return Ty::Error;
                        };
                        if items.len() != 1 {
                            self.diag(span, "`Option.map` expects 1 argument".to_string());
                            return Ty::Error;
                        }
                        let Some(result) = self.check_lambda(items[0], &[inner], "map") else {
                            return Ty::Error;
                        };
                        Ty::option(result)
                    }
                    "and_then" => {
                        let Some(items) = self.positional(args, span, name) else {
                            return Ty::Error;
                        };
                        if items.len() != 1 {
                            self.diag(span, "`Option.and_then` expects 1 argument".to_string());
                            return Ty::Error;
                        }
                        let Some(result) = self.check_lambda(items[0], &[inner], "and_then") else {
                            return Ty::Error;
                        };
                        match self.resolve_deep(&result) {
                            Ty::Option(_) => result,
                            other => {
                                let shown = other.to_string();
                                self.diag(
                                    items[0].span(),
                                    format!("`and_then` needs a lambda returning `Option`, found `{shown}`"),
                                );
                                Ty::Error
                            }
                        }
                    }
                    "ok_or" => {
                        let Some(items) = self.positional(args, span, name) else {
                            return Ty::Error;
                        };
                        if items.len() != 1 {
                            self.diag(span, "`Option.ok_or` expects 1 argument".to_string());
                            return Ty::Error;
                        }
                        let result_expected =
                            expected
                                .map(|ty| self.resolve_deep(ty))
                                .and_then(|ty| match ty {
                                    Ty::Result(ok, err) if self.resolve_deep(&ok) == inner => {
                                        Some(*err)
                                    }
                                    _ => None,
                                });
                        let err_ty = self.check_expr(items[0], result_expected.as_ref());
                        Ty::result(inner, err_ty)
                    }
                    "filter" => {
                        let Some(items) = self.positional(args, span, name) else {
                            return Ty::Error;
                        };
                        if items.len() != 1 {
                            self.diag(span, "`Option.filter` expects 1 argument".to_string());
                            return Ty::Error;
                        }
                        let Some(result) =
                            self.check_lambda(items[0], std::slice::from_ref(&inner), "filter")
                        else {
                            return Ty::Error;
                        };
                        let result = self.resolve_deep(&result);
                        if !matches!(result, Ty::Bool) {
                            let shown = self.display_ty(&result);
                            self.diag(
                                items[0].span(),
                                format!(
                                    "`filter` needs a lambda returning `Bool`, found `{shown}`"
                                ),
                            );
                        }
                        Ty::option(inner)
                    }
                    "or_else" => {
                        let Some(items) = self.positional(args, span, name) else {
                            return Ty::Error;
                        };
                        if items.len() != 1 {
                            self.diag(span, "`Option.or_else` expects 1 argument".to_string());
                            return Ty::Error;
                        }
                        let Some(result) = self.check_lambda(items[0], &[], "or_else") else {
                            return Ty::Error;
                        };
                        match self.resolve_deep(&result) {
                            Ty::Option(got) => {
                                if !self.unify(&inner, &got) {
                                    let expected = self.display_ty(&Ty::option(inner.clone()));
                                    let actual = self.display_ty(&Ty::option(*got));
                                    self.diag(
                                        items[0].span(),
                                        format!(
                                            "`or_else` needs a lambda returning `{expected}`, found `{actual}`"
                                        ),
                                    );
                                }
                                Ty::option(inner)
                            }
                            other => {
                                let shown = self.display_ty(&other);
                                self.diag(
                                    items[0].span(),
                                    format!(
                                        "`or_else` needs a lambda returning `Option`, found `{shown}`"
                                    ),
                                );
                                Ty::Error
                            }
                        }
                    }
                    _ => {
                        self.diag(span, format!("`Option` has no method `{name}`"));
                        Ty::Error
                    }
                }
            }
            Ty::Result(ok, err) => {
                let ok = *ok.clone();
                let err = *err.clone();
                match name {
                    "is_ok" | "is_err" => {
                        self.require_arity(args, span, 0, name);
                        Ty::Bool
                    }
                    "unwrap_or" => {
                        let Some(items) = self.positional(args, span, name) else {
                            return Ty::Error;
                        };
                        if items.len() != 1 {
                            self.diag(span, "`Result.unwrap_or` expects 1 argument".to_string());
                            return Ty::Error;
                        }
                        let ty = self.check_expr(items[0], Some(&ok));
                        self.expect(items[0].span(), &ok, &ty, " in `unwrap_or`");
                        ok
                    }
                    "map" => {
                        let Some(items) = self.positional(args, span, name) else {
                            return Ty::Error;
                        };
                        if items.len() != 1 {
                            self.diag(span, "`Result.map` expects 1 argument".to_string());
                            return Ty::Error;
                        }
                        let Some(result) = self.check_lambda(items[0], &[ok], "map") else {
                            return Ty::Error;
                        };
                        Ty::result(result, err)
                    }
                    "map_err" => {
                        let Some(items) = self.positional(args, span, name) else {
                            return Ty::Error;
                        };
                        if items.len() != 1 {
                            self.diag(span, "`Result.map_err` expects 1 argument".to_string());
                            return Ty::Error;
                        }
                        let Some(result) = self.check_lambda(items[0], &[err], "map_err") else {
                            return Ty::Error;
                        };
                        Ty::result(ok, result)
                    }
                    "and_then" => {
                        let Some(items) = self.positional(args, span, name) else {
                            return Ty::Error;
                        };
                        if items.len() != 1 {
                            self.diag(span, "`Result.and_then` expects 1 argument".to_string());
                            return Ty::Error;
                        }
                        let Some(result) = self.check_lambda(items[0], &[ok], "and_then") else {
                            return Ty::Error;
                        };
                        match self.resolve_deep(&result) {
                            Ty::Result(_, _) => result,
                            other => {
                                let shown = other.to_string();
                                self.diag(
                                    items[0].span(),
                                    format!("`and_then` needs a lambda returning `Result`, found `{shown}`"),
                                );
                                Ty::Error
                            }
                        }
                    }
                    "or_else" => {
                        let Some(items) = self.positional(args, span, name) else {
                            return Ty::Error;
                        };
                        if items.len() != 1 {
                            self.diag(span, "`Result.or_else` expects 1 argument".to_string());
                            return Ty::Error;
                        }
                        let Some(result) = self.check_lambda(items[0], &[err], "or_else") else {
                            return Ty::Error;
                        };
                        match self.resolve_deep(&result) {
                            Ty::Result(got_ok, got_err) => {
                                if !self.unify(&ok, &got_ok) {
                                    let expected = self.display_ty(&ok);
                                    let actual = self.display_ty(&got_ok);
                                    self.diag(
                                        items[0].span(),
                                        format!(
                                            "`or_else` needs a lambda returning `Result<{expected}, _>`, found `Result<{actual}, _>`"
                                        ),
                                    );
                                }
                                Ty::result(ok.clone(), *got_err)
                            }
                            other => {
                                let shown = self.display_ty(&other);
                                self.diag(
                                    items[0].span(),
                                    format!(
                                        "`or_else` needs a lambda returning `Result`, found `{shown}`"
                                    ),
                                );
                                Ty::Error
                            }
                        }
                    }
                    "unwrap_or_else" => {
                        let Some(items) = self.positional(args, span, name) else {
                            return Ty::Error;
                        };
                        if items.len() != 1 {
                            self.diag(
                                span,
                                "`Result.unwrap_or_else` expects 1 argument".to_string(),
                            );
                            return Ty::Error;
                        }
                        let Some(result) = self.check_lambda(
                            items[0],
                            std::slice::from_ref(&err),
                            "unwrap_or_else",
                        ) else {
                            return Ty::Error;
                        };
                        let resolved = self.resolve_deep(&result);
                        if !self.unify(&ok, &resolved) {
                            let shown = self.display_ty(&resolved);
                            self.diag(
                                items[0].span(),
                                format!(
                                    "`unwrap_or_else` needs a lambda returning `{ok}`, found `{shown}`"
                                ),
                            );
                        }
                        ok
                    }
                    _ => {
                        self.diag(span, format!("`Result` has no method `{name}`"));
                        Ty::Error
                    }
                }
            }
            Ty::Fixed(kind) => {
                let (try_, target) = if let Some(rest) = name.strip_prefix("try_to_") {
                    (true, FixedInt::from_name(rest))
                } else if let Some(rest) = name.strip_prefix("to_") {
                    (false, FixedInt::from_name(rest))
                } else {
                    (false, None)
                };
                let Some(target) = target else {
                    self.diag(span, format!("`{}` has no method `{name}`", kind.name()));
                    return Ty::Error;
                };
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if !items.is_empty() {
                    self.diag(
                        span,
                        format!("`{name}` expects 0 argument(s), found {}", items.len()),
                    );
                    return Ty::Error;
                }
                if try_ {
                    Ty::option(Ty::Fixed(target))
                } else {
                    Ty::Fixed(target)
                }
            }
            Ty::JsonNumber => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if matches!(name, "to_decimal" | "parse_decimal") {
                    if !items.is_empty() {
                        self.diag(
                            span,
                            format!(
                                "`JsonNumber.{name}` expects 0 argument(s), found {}",
                                items.len()
                            ),
                        );
                        return Ty::Error;
                    }
                    if let Some((scale, width)) = self.option_decimal_fixed_target(expected) {
                        Ty::option(Ty::decimal_fixed(scale, width))
                    } else {
                        self.diag(
                            span,
                            format!(
                                "`JsonNumber.{name}` needs a contextual `Option<Decimal<S, W>>` target"
                            ),
                        );
                        Ty::Error
                    }
                } else {
                    self.diag(span, format!("`JsonNumber` has no method `{name}`"));
                    Ty::Error
                }
            }
            Ty::Error => Ty::Error,
            other => {
                let shown = other.to_string();
                self.diag(span, format!("`{shown}` has no methods"));
                Ty::Error
            }
        }
    }

    fn require_arity(&mut self, args: &ast::Args, span: Span, arity: usize, name: &str) {
        if let Some(items) = self.positional(args, span, name) {
            if items.len() != arity {
                self.diag(
                    span,
                    format!(
                        "`{name}` expects {arity} argument(s), found {}",
                        items.len()
                    ),
                );
            }
        }
    }

    fn list_method(
        &mut self,
        element: &Ty,
        name: &str,
        args: &ast::Args,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let element = element.clone();
        let list_ty = Ty::list(element.clone());

        match name {
            "len" => {
                self.require_arity(args, span, 0, name);
                Ty::Fixed(FixedInt::U64)
            }
            "get" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(span, "`List.get` expects 1 argument".to_string());
                    return Ty::Error;
                }
                let index_ty = Ty::Fixed(FixedInt::U64);
                let ty = self.check_expr(items[0], Some(&index_ty));
                self.expect(items[0].span(), &index_ty, &ty, " in `List.get`");
                Ty::option(element)
            }
            "push" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(span, "`List.push` expects 1 argument".to_string());
                    return Ty::Error;
                }
                let ty = self.check_expr(items[0], Some(&element));
                self.expect(items[0].span(), &element, &ty, " in `List.push`");
                list_ty
            }
            "pop" => {
                self.require_arity(args, span, 0, name);
                Ty::option(element)
            }
            "map" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(span, "`List.map` expects 1 argument".to_string());
                    return Ty::Error;
                }
                let Some(result) = self.check_lambda(items[0], &[element], "map") else {
                    return Ty::Error;
                };
                Ty::list(result)
            }
            "filter" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(span, "`List.filter` expects 1 argument".to_string());
                    return Ty::Error;
                }
                let Some(result) =
                    self.check_lambda(items[0], std::slice::from_ref(&element), "filter")
                else {
                    return Ty::Error;
                };
                self.expect(
                    items[0].span(),
                    &Ty::Bool,
                    &result,
                    " as the `filter` predicate",
                );
                list_ty
            }
            "fold" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 2 {
                    self.diag(span, "`List.fold` expects 2 arguments".to_string());
                    return Ty::Error;
                }
                let accumulator = self.check_expr(items[0], expected);
                let Some(result) =
                    self.check_lambda(items[1], &[accumulator.clone(), element], "fold")
                else {
                    return Ty::Error;
                };
                self.expect_same(
                    items[1].span(),
                    &accumulator,
                    &result,
                    " as the `fold` result",
                );
                accumulator
            }
            "any" | "all" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(span, format!("`List.{name}` expects 1 argument"));
                    return Ty::Error;
                }
                let Some(result) = self.check_lambda(items[0], &[element], name) else {
                    return Ty::Error;
                };
                self.expect(
                    items[0].span(),
                    &Ty::Bool,
                    &result,
                    &format!(" as the `{name}` predicate"),
                );
                Ty::Bool
            }
            "sort" => {
                self.require_arity(args, span, 0, name);
                if self.type_contains_fnptr(&element) {
                    self.diag(
                        span,
                        "values containing a function or opaque handle cannot be ordered"
                            .to_string(),
                    );
                    return Ty::Error;
                }
                list_ty
            }
            "reverse" => {
                self.require_arity(args, span, 0, name);
                list_ty
            }
            "enumerate" => {
                self.require_arity(args, span, 0, name);
                let Some(prelude) = self.program.prelude() else {
                    self.diag(span, "the `value` prelude is missing");
                    return Ty::Error;
                };
                Ty::list(pair_ty(prelude, Ty::Fixed(FixedInt::U64), element.clone()))
            }
            "zip" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(span, "`List.zip` expects 1 argument".to_string());
                    return Ty::Error;
                }
                let other = self.check_expr(items[0], None);
                let other = self.resolve_deep(&other);
                let Ty::List(other_element) = other else {
                    let shown = self.display_ty(&other);
                    self.diag(
                        items[0].span(),
                        format!("`List.zip` needs a `List`, found `{shown}`"),
                    );
                    return Ty::Error;
                };
                let Some(prelude) = self.program.prelude() else {
                    self.diag(span, "the `value` prelude is missing");
                    return Ty::Error;
                };
                Ty::list(pair_ty(prelude, element.clone(), *other_element))
            }
            "sort_by" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(span, "`List.sort_by` expects 1 argument".to_string());
                    return Ty::Error;
                }
                let Some(key_ty) = self.check_lambda(items[0], &[element], name) else {
                    return Ty::Error;
                };
                if contains_function(&key_ty) || self.type_contains_fnptr(&key_ty) {
                    self.diag(
                        items[0].span(),
                        "`List.sort_by` needs an orderable key, not a function or opaque handle"
                            .to_string(),
                    );
                }
                list_ty
            }
            "concat" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(span, "`List.concat` expects 1 argument".to_string());
                    return Ty::Error;
                }
                let ty = self.check_expr(items[0], Some(&list_ty));
                self.expect(items[0].span(), &list_ty, &ty, " in `List.concat`");
                list_ty
            }
            "contains" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(span, "`List.contains` expects 1 argument".to_string());
                    return Ty::Error;
                }
                if self.type_contains_fnptr(&element) {
                    self.diag(
                        span,
                        "values containing a function or opaque handle cannot be compared"
                            .to_string(),
                    );
                    return Ty::Error;
                }
                let ty = self.check_expr(items[0], Some(&element));
                self.expect(items[0].span(), &element, &ty, " in `List.contains`");
                Ty::Bool
            }
            "index_of" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(span, "`List.index_of` expects 1 argument".to_string());
                    return Ty::Error;
                }
                if self.type_contains_fnptr(&element) {
                    self.diag(
                        span,
                        "values containing a function or opaque handle cannot be compared"
                            .to_string(),
                    );
                    return Ty::Error;
                }
                let ty = self.check_expr(items[0], Some(&element));
                self.expect(items[0].span(), &element, &ty, " in `List.index_of`");
                Ty::option(Ty::Fixed(FixedInt::U64))
            }
            "join" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(span, "`List.join` expects 1 argument".to_string());
                    return Ty::Error;
                }
                let text_ty = match &element {
                    Ty::Text(TextType::Utf8) => Ty::Text(TextType::Utf8),
                    _ => {
                        let shown = self.display_ty(&element);
                        self.diag(
                            span,
                            format!("`List.join` needs `List<Utf8>`, found `List<{shown}>`"),
                        );
                        return Ty::Error;
                    }
                };
                let ty = self.check_expr(items[0], Some(&text_ty));
                self.expect(items[0].span(), &text_ty, &ty, " in `List.join`");
                text_ty
            }
            "slice" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 2 {
                    self.diag(span, "`List.slice` expects 2 arguments".to_string());
                    return Ty::Error;
                }
                let index_ty = Ty::Fixed(FixedInt::U64);
                for item in &items {
                    let ty = self.check_expr(item, Some(&index_ty));
                    self.expect(item.span(), &index_ty, &ty, " in `List.slice`");
                }
                list_ty
            }
            "take" | "drop" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(span, format!("`List.{name}` expects 1 argument"));
                    return Ty::Error;
                }
                let index_ty = Ty::Fixed(FixedInt::U64);
                let ty = self.check_expr(items[0], Some(&index_ty));
                self.expect(
                    items[0].span(),
                    &index_ty,
                    &ty,
                    &format!(" in `List.{name}`"),
                );
                list_ty
            }
            "flat_map" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if items.len() != 1 {
                    self.diag(span, "`List.flat_map` expects 1 argument".to_string());
                    return Ty::Error;
                }
                let Some(result) = self.check_lambda(items[0], &[element], "flat_map") else {
                    return Ty::Error;
                };
                let resolved = self.resolve_deep(&result);
                match resolved {
                    Ty::List(inner) => Ty::list(*inner),
                    Ty::Error => Ty::Error,
                    other => {
                        let shown = self.display_ty(&other);
                        self.diag(
                            items[0].span(),
                            format!(
                                "`List.flat_map` needs a lambda returning `List<_>`, found `{shown}`"
                            ),
                        );
                        Ty::Error
                    }
                }
            }
            "unique" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if !items.is_empty() {
                    self.diag(span, "`List.unique` expects 0 arguments".to_string());
                    return Ty::Error;
                }
                if self.type_contains_fnptr(&element) {
                    self.diag(
                        span,
                        "values containing a function or opaque handle cannot be compared"
                            .to_string(),
                    );
                    return Ty::Error;
                }
                list_ty
            }
            "min" | "max" => {
                let Some(items) = self.positional(args, span, name) else {
                    return Ty::Error;
                };
                if !items.is_empty() {
                    self.diag(span, format!("`List.{name}` expects 0 arguments"));
                    return Ty::Error;
                }
                if self.type_contains_fnptr(&element) {
                    self.diag(
                        span,
                        "values containing a function or opaque handle cannot be ordered"
                            .to_string(),
                    );
                    return Ty::Error;
                }
                Ty::option(element)
            }
            _ => {
                self.diag(span, format!("`List` has no method `{name}`"));
                Ty::Error
            }
        }
    }

    /// A lambda used as a value: parameter types come from annotations or from
    /// the expected function type.
    fn check_closure(
        &mut self,
        params: &[ast::LambdaParam],
        body: &ast::LambdaBody,
        span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let expected_fn = expected
            .map(|ty| self.resolve_deep(ty))
            .and_then(|ty| match ty {
                Ty::Fn(params, ret) => Some((params, *ret)),
                _ => None,
            });
        let mut param_tys = Vec::new();
        for (index, param) in params.iter().enumerate() {
            let declared = match (&param.ty, &expected_fn) {
                (Some(annotation), _) => resolve_type(
                    self.program,
                    self.module,
                    &self.fn_generics,
                    annotation,
                    false,
                    true,
                    &mut self.diags,
                    &mut self.refs,
                ),
                (None, Some((expected_params, _))) => {
                    expected_params.get(index).cloned().unwrap_or(Ty::Error)
                }
                (None, None) => {
                    self.diag(
                        param.span,
                        "cannot infer this lambda parameter; annotate it".to_string(),
                    );
                    Ty::Error
                }
            };
            param_tys.push(declared);
        }
        let ret = match &expected_fn {
            Some((_, ret)) => ret.clone(),
            None => self.fresh(),
        };

        self.scopes.push(HashMap::new());
        for (param, ty) in params.iter().zip(param_tys.iter()) {
            self.declare_local(&param.name, ty.clone(), false, param.span);
        }
        let previous_ret = std::mem::replace(&mut self.ret, ret.clone());
        let previous_floor = self
            .lambda_floor
            .replace(self.scopes.len().saturating_sub(1));
        let previous_in = self.in_lambda;
        self.in_lambda = true;
        let previous_loop_depth = std::mem::replace(&mut self.loop_depth, 0);
        let body_ty = match body {
            ast::LambdaBody::Expr(expr) => self.check_expr(expr, Some(&ret)),
            ast::LambdaBody::Block(block) => self.check_block(block, Some(&ret)),
        };
        self.loop_depth = previous_loop_depth;
        self.in_lambda = previous_in;
        self.lambda_floor = previous_floor;
        self.ret = previous_ret;
        self.scopes.pop();
        self.expect(span, &ret, &body_ty, " as the lambda result");
        let ret = self.resolve_deep(&ret);
        Ty::function(param_tys, ret)
    }

    fn check_lambda(&mut self, expr: &ast::Expr, params: &[Ty], context: &str) -> Option<Ty> {
        let ast::Expr::Lambda {
            params: names,
            body,
            span,
        } = expr
        else {
            self.diag(
                expr.span(),
                format!("`{context}` needs a lambda argument, e.g. `(x) => ...`"),
            );
            return None;
        };
        if names.len() != params.len() {
            self.diag(
                *span,
                format!(
                    "`{context}` lambda expects {} parameter(s), found {}",
                    params.len(),
                    names.len()
                ),
            );
            return None;
        }
        self.scopes.push(HashMap::new());
        for (param, ty) in names.iter().zip(params.iter()) {
            self.declare_local(&param.name, ty.clone(), false, param.span);
        }
        let previous = self.in_lambda;
        self.in_lambda = true;
        // A builtin lambda has its own result type. Without this swap, `?` and
        // `return` inside `xs.map((x) => …)` were checked against the
        // enclosing function and either passed wrongly or named the wrong type.
        let ret = self.fresh();
        let previous_ret = std::mem::replace(&mut self.ret, ret.clone());
        let previous_loop_depth = std::mem::replace(&mut self.loop_depth, 0);
        let body_ty = match body {
            LambdaBody::Expr(expr) => self.check_expr(expr, Some(&ret)),
            LambdaBody::Block(block) => self.check_block(block, Some(&ret)),
        };
        self.loop_depth = previous_loop_depth;
        self.ret = previous_ret;
        self.in_lambda = previous;
        // Record the body type when it does not unify: recording the unbound
        // result variable would let `finish` report "cannot infer this type" on
        // top of the real error.
        let result = if self.unify(&ret, &body_ty) {
            self.resolve_deep(&ret)
        } else {
            let resolved = self.resolve_deep(&body_ty);
            let expected = self.display_ty(&self.resolve_deep(&ret));
            let actual = self.display_ty(&resolved);
            self.diag(
                *span,
                format!("expected `{expected}` as the lambda result, found `{actual}`"),
            );
            resolved
        };
        self.record_type(expr, &result);
        self.scopes.pop();
        Some(result)
    }
}

fn destructure_binding_names(fields: &[ast::DestructureField], out: &mut Vec<String>) {
    for field in fields {
        match field {
            ast::DestructureField::Binding { field, alias, .. } => {
                out.push(alias.clone().unwrap_or_else(|| field.clone()));
            }
            ast::DestructureField::Nested { fields, .. } => {
                destructure_binding_names(fields, out);
            }
        }
    }
}

fn pattern_contains_literal(pattern: &Pattern) -> bool {
    match pattern {
        Pattern::Literal { .. } => true,
        Pattern::Or { patterns, .. } => patterns.iter().any(pattern_contains_literal),
        Pattern::Struct { fields, .. } => fields
            .iter()
            .any(|(_, pattern)| pattern_contains_literal(pattern)),
        Pattern::Variant { args, .. } => args.iter().any(pattern_contains_literal),
        Pattern::Wildcard { .. } | Pattern::NoneLit { .. } => false,
    }
}

fn literal_pattern_alternatives(pattern: &Pattern) -> Vec<(&ast::Expr, Span)> {
    match pattern {
        Pattern::Literal { value, span } => vec![(value.as_ref(), *span)],
        Pattern::Or { patterns, .. } => patterns
            .iter()
            .flat_map(literal_pattern_alternatives)
            .collect(),
        _ => Vec::new(),
    }
}

/// Canonical duplicate key for a literal pattern under a known scrutinee type.
fn literal_pattern_key(expr: &ast::Expr, ty: &Ty) -> Option<String> {
    let resolved = match ty {
        Ty::Var(_) => return None,
        other => other,
    };
    match expr {
        ast::Expr::Bool { value, .. } => Some(format!("bool:{value}")),
        ast::Expr::Str { value, .. } => Some(format!("str:{value}")),
        ast::Expr::Bytes { value, .. } => Some(format!("bytes:{value:?}")),
        ast::Expr::Int { raw, .. } => match resolved {
            Ty::Fixed(kind) => kind
                .parse_literal(raw, false)
                .ok()
                .map(|bits| format!("fixed:{}:{bits}", kind.name())),
            _ => parse_integer_magnitude(raw)
                .ok()
                .map(|value| format!("int:{value}")),
        },
        ast::Expr::Decimal { raw, .. } => match resolved {
            Ty::DecimalFixed { scale, width } => {
                parse_decimal_literal_for(raw, false, *scale, *width)
                    .ok()
                    .map(|lit| format!("dec:{scale}:{:?}:{}", width.name(), lit.coef))
            }
            Ty::Decimal => parse_signed_decimal_literal(raw, false)
                .ok()
                .map(|lit| format!("dec::{}:{}", lit.scale, lit.coef)),
            _ => parse_signed_decimal_literal(raw, false)
                .ok()
                .map(|lit| format!("dec::{}:{}", lit.scale, lit.coef)),
        },
        ast::Expr::Unary {
            op: UnOp::Neg,
            value,
            ..
        } => match value.as_ref() {
            ast::Expr::Int { raw, .. } => match resolved {
                Ty::Fixed(kind) => kind
                    .parse_literal(raw, true)
                    .ok()
                    .map(|bits| format!("fixed:{}:{bits}", kind.name())),
                _ => parse_integer_magnitude(raw)
                    .ok()
                    .and_then(|magnitude| (magnitude as i128).checked_neg())
                    .map(|value| format!("int:{value}")),
            },
            ast::Expr::Decimal { raw, .. } => match resolved {
                Ty::DecimalFixed { scale, width } => {
                    parse_decimal_literal_for(raw, true, *scale, *width)
                        .ok()
                        .map(|lit| format!("dec:{scale}:{:?}:{}", width.name(), lit.coef))
                }
                _ => parse_signed_decimal_literal(raw, true)
                    .ok()
                    .map(|lit| format!("dec::{}:{}", lit.scale, lit.coef)),
            },
            _ => None,
        },
        _ => None,
    }
}
