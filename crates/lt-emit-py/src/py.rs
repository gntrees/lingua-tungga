//! Python emitter: renders the typed IR as Python 3.11+.

use std::collections::BTreeSet;

use lt_hir::types::substitute;
use lt_hir::{BoundaryMode, FixedInt, ModuleId, TextType, Ty, TypeName};
use lt_ir::*;

const RESERVED: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield", "match", "case", "self",
];

/// The name the runtime module is imported under. A private package-level
/// declaration whose generated name would equal this one is renamed instead.
const RUNTIME_ALIAS: &str = "_lt";

/// Fixed import alias for a native package's plugin-provided implementation.
const NATIVE_IMPL_ALIAS: &str = "__lt_native_impl";

pub fn snake(name: &str) -> String {
    let mut out = String::new();
    for (index, ch) in name.chars().enumerate() {
        if ch.is_uppercase() {
            if index > 0 && !out.ends_with('_') {
                out.push('_');
            }
            out.extend(ch.to_lowercase());
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        out.push('_');
    }
    if RESERVED.contains(&out.as_str()) {
        out.push('_');
    }
    out
}

/// Package-level binding names keep their `UPPER_SNAKE_CASE` spelling instead
/// of going through `snake()`; export/private prefixes still apply.
fn binding_base(name: &str) -> String {
    if RESERVED.contains(&name) {
        format!("{name}_")
    } else {
        name.to_string()
    }
}

fn binding_name(package_slug: &str, name: &str, is_export: bool) -> String {
    let base = binding_base(name);
    if is_export {
        format!("_lt_{package_slug}_{base}")
    } else {
        format!("_{base}")
    }
}

/// Package-level functions and bindings that shadow a Python builtin, so type
/// annotations in the same module must be qualified (`builtins.int`).
fn module_shadowed(module: &IrModule) -> BTreeSet<String> {
    const PRIMITIVES: [&str; 8] = [
        "int", "bool", "str", "bytes", "list", "dict", "set", "object",
    ];
    let mut out = BTreeSet::new();
    let mut consider = |name: String| {
        if PRIMITIVES.contains(&name.as_str()) {
            out.insert(name);
        }
    };
    for function in &module.functions {
        consider(if function.is_api {
            snake(&function.name)
        } else if function.is_export {
            format!("_lt_{}_{}", module.name, snake(&function.name))
        } else {
            format!("_{}", snake(&function.name))
        });
    }
    let slug = module.name.rsplit('/').next().unwrap_or(&module.name);
    for binding in &module.bindings {
        consider(binding_name(slug, &binding.name, binding.is_export));
    }
    out
}

pub fn test_name(title: &str) -> String {
    let mut out = String::new();
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    format!("test_{}", out.trim_matches('_'))
}

pub fn member(name: &str) -> String {
    let mut out = snake(name);
    // Preserve the distinction between `class` (escaped to `class_`) and a
    // source name that already ends in an underscore (`class_` -> `class__`).
    if name.ends_with('_') {
        out.push('_');
    }
    if RESERVED.contains(&out.as_str()) {
        out.push('_');
    }
    out
}

/// Names a generated struct class already uses for a method. A field with one
/// of these names gets a trailing `_` so the instance attribute cannot shadow
/// the method.
const STRUCT_MEMBERS: &[&str] = &["lt_cmp", "to_display", "__str__"];

pub fn field_member(name: &str) -> String {
    let out = member(name);
    if STRUCT_MEMBERS.contains(&out.as_str()) {
        format!("{out}_")
    } else {
        out
    }
}

/// The top-level Python name a package function or binding is emitted under.
fn top_name(package_slug: &str, name: &str, is_export: bool, is_api: bool) -> String {
    if is_api {
        snake(name)
    } else if is_export {
        format!("_lt_{package_slug}_{}", snake(name))
    } else {
        format!("_{}", snake(name))
    }
}

/// Last path segment of a module name, sanitized for use in generated names.
pub(crate) fn package_slug_of(name: &str) -> String {
    name.rsplit('/')
        .next()
        .unwrap_or("")
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect()
}

fn module_by_id(program: &IrProgram, module: ModuleId) -> Option<&IrModule> {
    program
        .modules
        .iter()
        .find(|candidate| candidate.id == module)
        .or_else(|| program.modules.get(module))
}

/// A private top-level name must not overwrite `import lt_runtime as _lt`.
fn private_name_of(program: &IrProgram, module: ModuleId, name: &str) -> String {
    let mut candidate = format!("_{}", snake(name));
    if candidate != RUNTIME_ALIAS {
        return candidate;
    }
    let Some(module_ref) = module_by_id(program, module) else {
        return candidate;
    };
    let slug = package_slug_of(&module_ref.name);
    let mut suffix = 2;
    loop {
        candidate = format!("{RUNTIME_ALIAS}_{suffix}");
        let taken = module_ref.functions.iter().any(|f| {
            f.name != name && top_name(&slug, &f.name, f.is_export, f.is_api) == candidate
        }) || module_ref
            .bindings
            .iter()
            .any(|b| b.name != name && binding_name(&slug, &b.name, b.is_export) == candidate);
        if !taken {
            return candidate;
        }
        suffix += 1;
    }
}

/// The exact top-level Python symbol a source-level function or binding emits
/// under. Shared by the emitter and the `lt call --target py` runner.
fn is_import_alias(name: &str) -> bool {
    name == RUNTIME_ALIAS
        || name == NATIVE_IMPL_ALIAS
        || name
            .strip_prefix('m')
            .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|ch| ch.is_ascii_digit()))
}

pub(crate) fn value_symbol(
    program: &IrProgram,
    module: ModuleId,
    name: &str,
    is_export: bool,
    is_api: bool,
) -> String {
    let mut candidate = if is_api || is_export {
        let slug = module_by_id(program, module)
            .map(|module| package_slug_of(&module.name))
            .unwrap_or_default();
        top_name(&slug, name, is_export, is_api)
    } else {
        private_name_of(program, module, name)
    };
    if is_import_alias(&candidate) {
        let base = candidate.clone();
        let module_ref = module_by_id(program, module);
        let slug = module_ref
            .map(|module| package_slug_of(&module.name))
            .unwrap_or_default();
        let mut suffix = 2usize;
        loop {
            candidate = format!("{base}_{suffix}");
            let taken = module_ref.is_some_and(|module| {
                module.functions.iter().any(|f| {
                    f.name != name && top_name(&slug, &f.name, f.is_export, f.is_api) == candidate
                }) || module.bindings.iter().any(|b| {
                    b.name != name && binding_name(&slug, &b.name, b.is_export) == candidate
                }) || module
                    .structs
                    .iter()
                    .any(|decl| type_symbol(program, module.id, &decl.name) == candidate)
                    || module
                        .enums
                        .iter()
                        .any(|decl| type_symbol(program, module.id, &decl.name) == candidate)
                    || module
                        .handles
                        .iter()
                        .any(|handle| type_symbol(program, module.id, &handle.name) == candidate)
            });
            if !is_import_alias(&candidate) && !taken {
                break;
            }
            suffix += 1;
        }
    }
    candidate
}

pub(crate) fn function_symbol(program: &IrProgram, module: &IrModule, function: &IrFn) -> String {
    value_symbol(
        program,
        module.id,
        &function.name,
        function.is_export,
        function.is_api,
    )
}

pub(crate) fn binding_symbol(module: &IrModule, binding: &IrBinding) -> String {
    binding_name(
        &package_slug_of(&module.name),
        &binding.name,
        binding.is_export,
    )
}

/// The exact Python class name a struct or enum declaration emits under.
pub(crate) fn type_symbol(program: &IrProgram, module: ModuleId, name: &str) -> String {
    let Some(module_ref) = module_by_id(program, module) else {
        return name.to_string();
    };
    let decl = module_ref
        .structs
        .iter()
        .find(|decl| decl.name == name)
        .map(|decl| (decl.is_export, decl.is_api))
        .or_else(|| {
            module_ref
                .enums
                .iter()
                .find(|decl| decl.name == name)
                .map(|decl| (decl.is_export, decl.is_api))
        });
    match decl {
        Some((_, true)) | None => name.to_string(),
        Some((true, false)) => format!("_lt_{}_{}", package_slug_of(&module_ref.name), name),
        Some((false, false)) => name.to_string(),
    }
}

/// `NumError` and `Rounding` are emitted in the runtime module rather than the
/// prelude package so all generated modules share one class identity.
pub(crate) fn is_prelude_runtime_enum(program: &IrProgram, name: &TypeName) -> bool {
    module_by_id(program, name.module).is_some_and(|module| module.is_prelude)
        && matches!(name.name.as_str(), "NumError" | "Rounding")
}

/// Names already taken on the generated enum class (`tag`/`values`/`order` are
/// dataclass fields, `to_display` is a method). A variant with one of these
/// names gets a trailing `_` so it does not shadow them.
const ENUM_MEMBERS: &[&str] = &["tag", "values", "order", "to_display", "__str__"];

pub fn variant_member(name: &str) -> String {
    let out = member(name);
    if ENUM_MEMBERS.contains(&out.as_str()) {
        format!("{out}_")
    } else {
        out
    }
}

fn quote(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Nested `if` levels a pattern needs (the body sits that much deeper).
fn irrefutable(pattern: &IrPattern) -> bool {
    match pattern {
        IrPattern::Wildcard | IrPattern::Binding { .. } => true,
        IrPattern::Struct { fields, .. } => {
            fields.iter().all(|(_, _, pattern)| irrefutable(pattern))
        }
        IrPattern::Variant { .. } | IrPattern::Literal { .. } => false,
    }
}

/// How many indent levels a pattern's blocks add. Blocks chain, so this is a
/// sum, not a max: `Holder { kind: Kind.K1, n }` nests one `if` for `kind` and
/// then binds `n` inside it.
fn pattern_depth(pattern: &IrPattern) -> usize {
    match pattern {
        IrPattern::Variant { args, .. } => 1 + args.iter().map(pattern_depth).sum::<usize>(),
        IrPattern::Struct { fields, .. } => fields
            .iter()
            .map(|(_, _, pattern)| pattern_depth(pattern))
            .sum(),
        IrPattern::Literal { .. } => 1,
        IrPattern::Wildcard | IrPattern::Binding { .. } => 0,
    }
}

fn walk_expr_blocks(expr: &IrExpr, on_block: &mut dyn FnMut(&IrBlock)) {
    match expr {
        IrExpr::List { items, .. }
        | IrExpr::Json { args: items, .. }
        | IrExpr::NewVariant { args: items, .. }
        | IrExpr::FnCall { args: items, .. }
        | IrExpr::Expect { args: items, .. }
        | IrExpr::Template { exprs: items, .. } => {
            for item in items {
                walk_expr_blocks(item, on_block);
            }
        }
        IrExpr::DictLit { entries, .. } => {
            for (key, value) in entries {
                walk_expr_blocks(key, on_block);
                walk_expr_blocks(value, on_block);
            }
        }
        IrExpr::OrdCmp { left, right, .. }
        | IrExpr::Bin {
            lhs: left,
            rhs: right,
            ..
        } => {
            walk_expr_blocks(left, on_block);
            walk_expr_blocks(right, on_block);
        }
        IrExpr::CallValue { callee, args, .. } => {
            walk_expr_blocks(callee, on_block);
            for arg in args {
                walk_expr_blocks(arg, on_block);
            }
        }
        IrExpr::MapFrom { entries, .. } => walk_expr_blocks(entries, on_block),
        IrExpr::Field { base, .. }
        | IrExpr::Upcast { value: base, .. }
        | IrExpr::WrapFnPtr { value: base, .. }
        | IrExpr::Print { value: base }
        | IrExpr::ToStr { value: base, .. }
        | IrExpr::Try { value: base, .. }
        | IrExpr::Un { value: base, .. } => walk_expr_blocks(base, on_block),
        IrExpr::StructNew { args, .. } => {
            for (_, value) in args {
                walk_expr_blocks(value, on_block);
            }
        }
        IrExpr::Builtin { receiver, args, .. } => {
            walk_expr_blocks(receiver, on_block);
            for arg in args {
                walk_expr_blocks(arg, on_block);
            }
        }
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            walk_expr_blocks(cond, on_block);
            on_block(then_block);
            match else_branch {
                Some(IrElse::Block(block)) => on_block(block),
                Some(IrElse::If(expr)) => walk_expr_blocks(expr, on_block),
                None => {}
            }
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            walk_expr_blocks(scrutinee, on_block);
            for arm in arms {
                on_block(&arm.body);
                if let Some(guard) = &arm.guard {
                    walk_expr_blocks(guard, on_block);
                }
            }
        }
        // Nested lambdas have their own nonlocal/declaration analysis.
        IrExpr::Lambda { .. } => {}
        _ => {}
    }
}

/// Names assigned by `Assign` statements in the block, including assignments
/// in `if`/`match` expression blocks, ignoring nested lambdas.
fn assigned_names(block: &IrBlock, out: &mut Vec<String>) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Assign { name, .. } => out.push(name.clone()),
            IrStmt::Let { value, .. } | IrStmt::Return(Some(value)) | IrStmt::Expr(value) => {
                walk_expr_blocks(value, &mut |inner| assigned_names(inner, out));
            }
            IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => {}
            IrStmt::For { iter, body, .. } => {
                walk_expr_blocks(iter, &mut |inner| assigned_names(inner, out));
                assigned_names(body, out);
            }
            IrStmt::While { cond, body } => {
                walk_expr_blocks(cond, &mut |inner| assigned_names(inner, out));
                assigned_names(body, out);
            }
        }
    }
}

/// Names bound by `let`/`for` at this function level, including expression
/// blocks, ignoring nested lambdas.
fn declared_names(block: &IrBlock, out: &mut Vec<String>) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Let { name, value, .. } => {
                out.push(name.clone());
                walk_expr_blocks(value, &mut |inner| declared_names(inner, out));
            }
            IrStmt::Assign { value, .. } | IrStmt::Return(Some(value)) | IrStmt::Expr(value) => {
                walk_expr_blocks(value, &mut |inner| declared_names(inner, out));
            }
            IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => {}
            IrStmt::For {
                var, iter, body, ..
            } => {
                out.push(var.clone());
                walk_expr_blocks(iter, &mut |inner| declared_names(inner, out));
                declared_names(body, out);
            }
            IrStmt::While { cond, body } => {
                walk_expr_blocks(cond, &mut |inner| declared_names(inner, out));
                declared_names(body, out);
            }
        }
    }
}

fn pattern_bindings(pattern: &IrPattern) -> Vec<(String, Ty)> {
    match pattern {
        IrPattern::Binding { name, ty } => vec![(name.clone(), ty.clone())],
        IrPattern::Variant { args, .. } => args.iter().flat_map(pattern_bindings).collect(),
        IrPattern::Struct { fields, .. } => fields
            .iter()
            .flat_map(|(_, _, pattern)| pattern_bindings(pattern))
            .collect(),
        IrPattern::Wildcard | IrPattern::Literal { .. } => Vec::new(),
    }
}

pub(crate) fn py_text_kind(kind: TextType) -> &'static str {
    match kind {
        TextType::Ascii => "ascii",
        TextType::Utf8 => "utf8",
        TextType::Utf16 => "utf16",
        TextType::Utf32 => "utf32",
    }
}

fn py_text_kind_from_ty(ty: &Ty) -> &'static str {
    match ty {
        Ty::Text(kind) => py_text_kind(*kind),
        _ => "utf8",
    }
}

fn py_endian_name(endian: Option<bool>) -> &'static str {
    match endian {
        Some(true) => "le",
        Some(false) => "be",
        None => "",
    }
}

/// A Python expression describing a concrete type, used to select receiver
/// `to_string` overrides by exact instantiation at runtime.
fn py_type_key_in(ty: &Ty, generics: Option<&[String]>) -> String {
    if let (Ty::Generic(name), Some(generics)) = (ty, generics) {
        if let Some(index) = generics.iter().position(|generic| generic == name) {
            return format!("[\"$var\", {index}]");
        }
    }
    match ty {
        Ty::Int => "[\"int\"]".to_string(),
        Ty::Fixed(kind) => format!("[\"fixed\", {}]", quote(kind.name())),
        Ty::Decimal => "[\"decimal\"]".to_string(),
        Ty::DecimalFixed { scale, width } => {
            format!("[\"decimal_fixed\", {scale}, {}]", width.bits())
        }
        Ty::JsonNumber => "[\"json_number\"]".to_string(),
        Ty::Bool => "[\"bool\"]".to_string(),
        Ty::Str => "[\"str\"]".to_string(),
        Ty::Text(kind) => format!("[\"text\", {}]", quote(py_text_kind(*kind))),
        Ty::Bytes => "[\"bytes\"]".to_string(),
        Ty::Unit => "[\"unit\"]".to_string(),
        Ty::List(inner) => format!("[\"list\", {}]", py_type_key_in(inner, generics)),
        Ty::Dict(value) => format!("[\"dict\", {}]", py_type_key_in(value, generics)),
        Ty::Map(key, value) => format!(
            "[\"map\", {}, {}]",
            py_type_key_in(key, generics),
            py_type_key_in(value, generics)
        ),
        Ty::Set(inner) => format!("[\"set\", {}]", py_type_key_in(inner, generics)),
        Ty::Array(inner, dims) => format!(
            "[\"array\", {}, [{}]]",
            py_type_key_in(inner, generics),
            dims.iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Ty::Option(inner) => format!("[\"option\", {}]", py_type_key_in(inner, generics)),
        Ty::Result(ok, err) => format!(
            "[\"result\", {}, {}]",
            py_type_key_in(ok, generics),
            py_type_key_in(err, generics)
        ),
        Ty::Fn(params, ret) => format!(
            "[\"fn\", [{}], {}]",
            params
                .iter()
                .map(|param| py_type_key_in(param, generics))
                .collect::<Vec<_>>()
                .join(", "),
            py_type_key_in(ret, generics)
        ),
        Ty::FnPtr(params, ret) => format!(
            "[\"fnptr\", [{}], {}]",
            params
                .iter()
                .map(|param| py_type_key_in(param, generics))
                .collect::<Vec<_>>()
                .join(", "),
            py_type_key_in(ret, generics)
        ),
        Ty::Named(name, args) => format!(
            "[\"named\", {}, {}, [{}]]",
            name.module,
            quote(&name.name),
            args.iter()
                .map(|arg| py_type_key_in(arg, generics))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Ty::Handle(name) => format!("[\"handle\", {}, {}]", name.module, quote(&name.name)),
        Ty::Generic(name) => format!("[\"generic\", {}]", quote(name)),
        Ty::Var(index) => format!("[\"var\", {index}]"),
        Ty::Error => "[\"error\"]".to_string(),
    }
}

fn py_type_key(ty: &Ty) -> String {
    py_type_key_in(ty, None)
}

fn py_type_pattern(ty: &Ty, generics: &[String]) -> String {
    py_type_key_in(ty, Some(generics))
}

fn indent(level: usize) -> String {
    "    ".repeat(level)
}

fn native_impl_import(module: &IrModule, entry: &str) -> String {
    let normalized = entry.replace('\\', "/");
    let trimmed = normalized.strip_suffix(".py").unwrap_or(&normalized);
    let (dir, stem) = match trimmed.rsplit_once('/') {
        Some((dir, stem)) => (dir, stem),
        None => ("", trimmed),
    };
    let module_dir = match module.name.rsplit_once('/') {
        Some((dir, _)) => format!("gen/{dir}"),
        None => "gen".to_string(),
    };
    let from_parts: Vec<&str> = if module_dir.is_empty() {
        Vec::new()
    } else {
        module_dir.split('/').collect()
    };
    let to_parts: Vec<&str> = if dir.is_empty() {
        Vec::new()
    } else {
        dir.split('/').collect()
    };
    let mut common = 0;
    while common < from_parts.len()
        && common < to_parts.len()
        && from_parts[common] == to_parts[common]
    {
        common += 1;
    }
    let dots = ".".repeat(from_parts.len() - common + 1);
    let remaining = to_parts[common..].join(".");
    format!("from {dots}{remaining} import {stem} as {NATIVE_IMPL_ALIAS}")
}

/// Exact target type spelling for a native package contract in `module`'s
/// context, including cross-module `m<id>` qualifiers used by emitted wrappers.
pub fn native_contract_type(program: &IrProgram, module: &IrModule, ty: &Ty) -> String {
    let mut emitter = Emitter {
        program,
        module,
        used: BTreeSet::new(),
        tests_mode: false,
        usage_mode: false,
        aliases: Vec::new(),
        declared: std::collections::BTreeSet::new(),
        reserved: BTreeSet::new(),
        shadowed: module_shadowed(module),
        vars: std::collections::HashMap::new(),
    };
    emitter.type_ref(ty)
}

#[derive(Clone)]
enum Tail {
    Plain,
    Return,
    Assign(String),
}

struct Frag {
    prelude: Vec<String>,
    code: String,
}

pub fn emit_module(program: &IrProgram, module: &IrModule) -> String {
    let mut emitter = Emitter {
        program,
        module,
        used: BTreeSet::new(),
        tests_mode: false,
        usage_mode: false,
        aliases: Vec::new(),
        declared: std::collections::BTreeSet::new(),
        reserved: BTreeSet::new(),
        shadowed: module_shadowed(module),
        vars: std::collections::HashMap::new(),
    };
    emitter.reserve_module_names();

    let mut body = String::new();
    for handle in &module.handles {
        body.push_str(&emitter.handle_decl(handle));
        body.push('\n');
    }
    for decl in &module.enums {
        body.push_str(&emitter.enum_decl(decl));
        body.push('\n');
    }
    for strukt in &module.structs {
        body.push_str(&emitter.struct_decl(strukt));
        body.push('\n');
    }
    // Import the plugin implementation after the compiler-emitted types so a
    // plugin that imports those types at module import time does not observe a
    // half-initialized wrapper module; functions/bindings follow and may call
    // the alias.
    if let Some(entry) = &module.native_impl_entry {
        body.push_str(&native_impl_import(module, entry));
        body.push_str("\n\n");
    }
    // A binding may call a function or read another binding; emit functions
    // first and bindings in dependency order (the checker forbids cycles).
    for function in &module.functions {
        body.push_str(&emitter.fn_decl(function));
        body.push('\n');
    }
    for refine in &module.refines {
        body.push_str(&emitter.refine_check_decl(refine));
        body.push('\n');
    }
    for strukt in &module.structs {
        if strukt.invariant.is_some() {
            body.push_str(&emitter.struct_invariant_check_decl(strukt));
            body.push('\n');
        }
    }
    for enumeration in &module.enums {
        if enumeration.invariant.is_some() {
            body.push_str(&emitter.enum_invariant_check_decl(enumeration));
            body.push('\n');
        }
    }
    emitter.declared.clear();
    emitter.vars.clear();
    for binding in &module.bindings {
        body.push_str(&emitter.binding_decl(binding));
        body.push('\n');
    }

    emitter.header(program, &body)
}

pub fn emit_tests(program: &IrProgram, module: &IrModule) -> Option<String> {
    if module.tests.is_empty() {
        return None;
    }

    let mut emitter = Emitter {
        program,
        module,
        used: BTreeSet::new(),
        tests_mode: true,
        usage_mode: false,
        aliases: Vec::new(),
        declared: std::collections::BTreeSet::new(),
        reserved: BTreeSet::new(),
        shadowed: module_shadowed(module),
        vars: std::collections::HashMap::new(),
    };
    emitter.reserve_module_names();

    let mut body = String::new();
    for test in &module.tests {
        let test_name = test_name(&test.title);
        body.push_str(&format!("def {test_name}() -> None:\n"));
        emitter.declared.clear();
        emitter.vars.clear();
        let lines = emitter.block_lines(&test.body, 1, &Tail::Plain);
        if lines.is_empty() {
            body.push_str("    pass\n");
        }
        for line in lines {
            body.push_str(&line);
            body.push('\n');
        }
        body.push('\n');
    }

    let mut header = String::new();
    header.push_str("# Generated by Lingua Tungga. Do not edit by hand.\n");
    header.push_str("from __future__ import annotations\n\n");
    if body.contains("builtins.") {
        header.push_str("import builtins\n");
    }
    header.push_str("import lt_runtime as _lt\n");
    header.push_str("from typing import Any, Callable\n");
    for id in &emitter.used {
        header.push_str(&format!(
            "import gen.{} as m{}\n",
            program.names[*id].replace('/', "."),
            id
        ));
    }
    header.push('\n');
    Some(header + &body)
}

/// Emit a runnable program that imports this module and shows how to call it.
pub fn emit_usage(program: &IrProgram, module: &IrModule) -> Option<String> {
    let block = lt_ir::usage_block(module)?;
    // An import alias and a local binding cannot share a name: the binding
    // would shadow the module a later call still uses.
    let reserved: BTreeSet<String> = (0..program.modules.len())
        .map(|id| usage_module_alias(program, id))
        .chain(
            [
                "contract",
                "print",
                "str",
                "builtins",
                RUNTIME_ALIAS,
                NATIVE_IMPL_ALIAS,
            ]
            .into_iter()
            .map(str::to_string),
        )
        .collect();

    let mut emitter = Emitter {
        program,
        module,
        used: BTreeSet::new(),
        tests_mode: true,
        usage_mode: true,
        aliases: Vec::new(),
        declared: std::collections::BTreeSet::new(),
        reserved,
        shadowed: module_shadowed(module),
        vars: std::collections::HashMap::new(),
    };

    // Every test block runs in order inside `main`; `declare` keeps the
    // emitted names unique, so no per-test functions or titles are needed.
    let mut body = String::new();
    for line in emitter.block_lines(&block, 1, &Tail::Plain) {
        body.push_str(&line);
        body.push('\n');
    }

    // A usage example annotates only names imported above it, so it needs no
    // postponed annotations; a generated module does (self-referential enums).
    let mut header = String::new();
    if body.contains("builtins.") {
        header.push_str("import builtins\n");
    }
    if body.contains("contract.") {
        header.push_str("import lt_runtime.contract as contract\n");
    }
    if body.contains("_lt.") {
        header.push_str("import lt_runtime as _lt\n");
    }
    for id in &emitter.used {
        header.push_str(&format!(
            "import gen.{} as {}\n",
            program.names[*id].replace('/', "."),
            usage_module_alias(program, *id)
        ));
    }
    header.push_str("from typing import Any, Callable\n");
    if !header.is_empty() {
        header.push('\n');
    }

    let mut main = String::from("def main() -> None:\n");
    if body.is_empty() {
        main.push_str("    pass\n");
    }
    main.push_str(&body);
    main.push('\n');
    main.push_str("if __name__ == \"__main__\":\n    main()\n");
    Some(header + &main)
}

/// The static type an expression carries in the IR, for the variants that
/// carry one.
fn expr_ty_field(expr: &IrExpr) -> Option<Ty> {
    match expr {
        IrExpr::List { ty, .. }
        | IrExpr::DictLit { ty, .. }
        | IrExpr::OrdCmp { ty, .. }
        | IrExpr::CallValue { ty, .. }
        | IrExpr::MapFrom { ty, .. }
        | IrExpr::Json { ty, .. }
        | IrExpr::EmptyCollection { ty }
        | IrExpr::BindingRef { ty, .. }
        | IrExpr::Field { ty, .. }
        | IrExpr::Upcast { ty, .. }
        | IrExpr::WrapFnPtr { ty, .. }
        | IrExpr::StructNew { ty, .. }
        | IrExpr::NewVariant { ty, .. }
        | IrExpr::FnCall { ty, .. }
        | IrExpr::FnRef { ty, .. }
        | IrExpr::Builtin { ty, .. }
        | IrExpr::Try { ty, .. }
        | IrExpr::If { ty, .. }
        | IrExpr::Match { ty, .. }
        | IrExpr::Bin { ty, .. }
        | IrExpr::Un { ty, .. } => Some(ty.clone()),
        IrExpr::Decimal(_) => Some(Ty::Decimal),
        IrExpr::DecimalFixed { ty, .. } => Some(ty.clone()),
        IrExpr::Lambda { ret, .. } => Some(ret.clone()),
        _ => None,
    }
}

/// Import name a usage example gives one module: the shortest trailing path
/// segment that no other module shares, in snake_case. Calls then read
/// `export_fn._lt_export_fn_greet(...)` instead of `m0._lt_export_fn_greet`.
fn usage_module_alias(program: &IrProgram, module: ModuleId) -> String {
    let segments: Vec<&str> = program.names[module].split('/').collect();
    for depth in 1..=segments.len() {
        let candidate = snake(&segments[segments.len() - depth..].join("_"));
        // `main` is the example's entry point and `_lt` the runtime import.
        // `contract` is the contract module import the example may use.
        let taken = candidate == "main"
            || candidate == RUNTIME_ALIAS
            || candidate == "contract"
            || program.names.iter().enumerate().any(|(other, name)| {
                if other == module {
                    return false;
                }
                let other_segments: Vec<&str> = name.split('/').collect();
                let start = other_segments.len().saturating_sub(depth);
                snake(&other_segments[start..].join("_")) == candidate
            });
        if !taken {
            return candidate;
        }
    }
    // Only reachable for two paths `snake` maps to one name; the id keeps the
    // import distinct.
    format!("{}{module}", snake(&segments.join("_")))
}

struct Emitter<'a> {
    program: &'a IrProgram,
    module: &'a IrModule,
    used: BTreeSet<ModuleId>,
    tests_mode: bool,
    /// Rendering the runnable usage example (not package or test output).
    usage_mode: bool,
    /// Renames for `match` pattern bindings. Python has no block scope, so two
    /// arms binding the same name would collide (`mypy --strict` rejects the
    /// redefinition). Each arm gets its own map, pushed while its body is
    /// emitted.
    aliases: Vec<std::collections::HashMap<String, String>>,
    /// Every local name bound so far in the function being emitted. Python has
    /// function scope only, so a `let` in one branch and another `let` with the
    /// same name in a sibling branch would be a redefinition.
    declared: std::collections::BTreeSet<String>,
    /// Names a usage example's imports own; a local binding gets a suffix
    /// instead of shadowing a module the example still calls.
    reserved: BTreeSet<String>,
    /// Builtin type names shadowed by method names in the class being emitted.
    /// Inside that class body `int` would resolve to the method, so primitive
    /// annotations have to be written `builtins.int`.
    shadowed: BTreeSet<String>,
    /// Static type of each local, so a usage example can print a value the way
    /// the target language does.
    vars: std::collections::HashMap<String, Ty>,
}

impl<'a> Emitter<'a> {
    fn header(&self, program: &IrProgram, body: &str) -> String {
        let mut out = String::new();
        out.push_str("# Generated by Lingua Tungga. Do not edit by hand.\n");
        out.push_str("from __future__ import annotations\n\n");
        if body.contains("builtins.") {
            out.push_str("import builtins\n");
        }
        out.push_str("import lt_runtime as _lt\n");
        out.push_str("from dataclasses import dataclass\n");
        for id in &self.used {
            out.push_str(&format!(
                "import gen.{} as m{}\n",
                program.names[*id].replace('/', "."),
                id
            ));
        }
        out.push_str("from typing import Any, Callable");
        if body.contains(": ClassVar[") {
            out.push_str(", ClassVar");
        }
        out.push_str("\n\n");
        out.push_str(body);
        out
    }

    /// Reserve a readable local name for a generated temporary. The base word
    /// is used as-is when no local or reserved name owns it; otherwise a
    /// numeric suffix keeps every temporary distinct.
    fn temp(&mut self, prefix: &str) -> String {
        let base = match prefix {
            "i" => "index",
            "v" => "value",
            "arr" => "array_value",
            "set" => "set_value",
            "map" => "map_value",
            "dict" => "dict_value",
            "k" => "key",
            "vals" => "values",
            "f" => "field_value",
            "lambda" => "closure",
            "if" => "if_value",
            "match" => "match_value",
            "matched" => "matched",
            "try" => "try_value",
            "and" => "and_value",
            "or" => "or_value",
            other => other,
        };
        debug_assert!(!base.starts_with('_'));
        let mut suffix = 1usize;
        loop {
            let candidate = if suffix == 1 {
                base.to_string()
            } else {
                format!("{base}_{suffix}")
            };
            if !self.reserved.contains(&candidate) && self.declared.insert(candidate.clone()) {
                return candidate;
            }
            suffix += 1;
        }
    }

    /// Resolve a source name through the active `match` arm maps, innermost
    /// first.
    /// Reserve a unique local name for `name` in the current function.
    fn declare(&mut self, name: &str) -> String {
        let base = member(name);
        if !self.reserved.contains(&base) && self.declared.insert(base.clone()) {
            return base;
        }
        let mut suffix = 2;
        loop {
            let candidate = format!("{base}_{suffix}");
            if !self.reserved.contains(&candidate) && self.declared.insert(candidate.clone()) {
                return candidate;
            }
            suffix += 1;
        }
    }

    /// Bind `name` in the innermost block scope to a fresh unique local.
    fn bind_local(&mut self, name: &str) -> String {
        let local = self.declare(name);
        if let Some(scope) = self.aliases.last_mut() {
            scope.insert(name.to_string(), local.clone());
        }
        local
    }

    fn alias(&self, name: &str) -> String {
        for scope in self.aliases.iter().rev() {
            if let Some(renamed) = scope.get(name) {
                return renamed.clone();
            }
        }
        member(name)
    }

    fn use_module(&mut self, module: ModuleId) {
        if module != self.module.id || self.tests_mode {
            self.used.insert(module);
        }
    }

    fn is_local(&self, module: ModuleId) -> bool {
        module == self.module.id && !self.tests_mode
    }

    /// Name the emitted program uses to reach `module`. Package and test output
    /// keep the numeric alias; a usage example names the import after the
    /// module, so a reader sees `export_fn._lt_export_fn_greet`.
    fn module_qualifier(&self, module: ModuleId) -> String {
        if self.usage_mode {
            usage_module_alias(self.program, module)
        } else {
            format!("m{module}")
        }
    }

    fn qualify(&self, module: ModuleId, name: &str) -> String {
        if self.is_local(module) {
            name.to_string()
        } else {
            format!("{}.{}", self.module_qualifier(module), name)
        }
    }

    fn primitive(&self, name: &str) -> String {
        if self.shadowed.contains(name) {
            format!("builtins.{name}")
        } else {
            name.to_string()
        }
    }

    /// Python erases generic parameters on structs, so a bare `Pair` would make
    /// mypy infer `Any` inside the lambda. Fall back to `Any` explicitly.
    fn annotation(&mut self, ty: &Ty) -> String {
        if bare_generic(ty) {
            "Any".to_string()
        } else {
            self.type_ref(ty)
        }
    }

    fn prelude_id(&self) -> ModuleId {
        program_prelude(self.program)
    }

    /// Static type of an expression, when it is known locally.
    fn expr_ty(&self, expr: &IrExpr) -> Option<Ty> {
        match expr {
            IrExpr::Int(_) => Some(Ty::Int),
            IrExpr::FixedInt { ty, .. } => Some(Ty::Fixed(*ty)),
            IrExpr::Decimal(_) => Some(Ty::Decimal),
            IrExpr::DecimalFixed { ty, .. } => Some(ty.clone()),
            IrExpr::Str { ty, .. } | IrExpr::Bytes { ty, .. } => Some(ty.clone()),
            IrExpr::Bool(_) => Some(Ty::Bool),
            IrExpr::Var(name) => self.vars.get(name).cloned(),
            IrExpr::Template { ty, .. } => Some(ty.clone()),
            IrExpr::ToStr { out, .. } => Some(out.clone()),
            IrExpr::Expect { .. } | IrExpr::Print { .. } => None,
            other => expr_ty_field(other),
        }
    }

    /// Render a value the way the target language's own `print`/`str` would.
    /// Anything without a native spelling keeps the runtime's `disp`.
    fn display_expr(&self, value: &IrExpr, code: &str) -> String {
        match self.expr_ty(value) {
            Some(Ty::Bool) => format!("(\"true\" if {code} else \"false\")"),
            Some(Ty::Int | Ty::Fixed(_) | Ty::Str | Ty::Text(_) | Ty::Named(..)) => {
                format!("builtins.str({code})")
            }
            Some(
                ty @ (Ty::Array(..)
                | Ty::Option(_)
                | Ty::Result(_, _)
                | Ty::List(_)
                | Ty::Set(_)
                | Ty::Map(_, _)
                | Ty::Dict(_)),
            ) => {
                format!("_lt.disp_desc({code}, {})", self.descriptor(&ty))
            }
            Some(Ty::DecimalFixed { scale, .. }) => {
                format!("_lt.decimal_fixed_display({code}, {scale})")
            }
            Some(Ty::JsonNumber) => format!("_lt.json_number_display({code})"),
            Some(Ty::Bytes | Ty::Decimal) => format!("_lt.disp({code})"),
            _ => format!("_lt.disp({code})"),
        }
    }

    fn native_key(&self, ty: &Ty) -> bool {
        matches!(
            ty,
            Ty::Int | Ty::Fixed(_) | Ty::Bool | Ty::Str | Ty::Text(_) | Ty::Bytes | Ty::JsonNumber
        )
    }

    fn tuple_literal(items: &[String]) -> String {
        match items.len() {
            0 => "()".to_string(),
            1 => format!("({},)", items[0]),
            _ => format!("({})", items.join(", ")),
        }
    }

    fn descriptor(&self, ty: &Ty) -> String {
        self.descriptor_in(ty, &mut std::collections::HashSet::new())
    }

    fn descriptor_in(
        &self,
        ty: &Ty,
        seen: &mut std::collections::HashSet<lt_hir::TypeName>,
    ) -> String {
        match ty {
            Ty::Int | Ty::Fixed(_) => "(\"int\",)".to_string(),
            Ty::Decimal => "(\"decimal\",)".to_string(),
            Ty::DecimalFixed { scale, width } => {
                format!("(\"decimal_fixed\", {scale}, {})", width.bits())
            }
            Ty::JsonNumber => "(\"json_number\",)".to_string(),
            Ty::Bool => "(\"bool\",)".to_string(),
            Ty::Str | Ty::Text(_) => "(\"str\",)".to_string(),
            Ty::Bytes => "(\"bytes\",)".to_string(),
            Ty::Unit => "(\"unit\",)".to_string(),
            Ty::Handle(_) => "(\"handle\",)".to_string(),
            Ty::List(inner) => format!("(\"list\", {})", self.descriptor_in(inner, seen)),
            Ty::Array(inner, _) => format!("(\"array\", {})", self.descriptor_in(inner, seen)),
            Ty::Set(inner) => format!("(\"set\", {})", self.descriptor_in(inner, seen)),
            Ty::Map(key, value) => format!(
                "(\"map\", {}, {})",
                self.descriptor_in(key, seen),
                self.descriptor_in(value, seen)
            ),
            Ty::Dict(value) => format!("(\"dict\", {})", self.descriptor_in(value, seen)),
            Ty::Option(inner) => format!("(\"option\", {})", self.descriptor_in(inner, seen)),
            Ty::Result(ok, err) => format!(
                "(\"result\", {}, {})",
                self.descriptor_in(ok, seen),
                self.descriptor_in(err, seen)
            ),
            Ty::Named(name, args) => {
                let safe = !self.ty_contains_handle(ty, &mut std::collections::HashSet::new());
                if safe {
                    return "(\"named\", True)".to_string();
                }
                if !seen.insert(name.clone()) {
                    return "(\"named\", False)".to_string();
                }
                let mut rendered = "(\"named\", False)".to_string();
                if let Some(module) = self.program.modules.iter().find(|m| m.id == name.module) {
                    if let Some(decl) = module.structs.iter().find(|s| s.name == name.name) {
                        let subst: std::collections::HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        let field_descs: Vec<String> = decl
                            .fields
                            .iter()
                            .map(|field| self.descriptor_in(&substitute(&field.ty, &subst), seen))
                            .collect();
                        rendered =
                            format!("(\"named_struct\", {})", Self::tuple_literal(&field_descs));
                    } else if let Some(decl) = module.enums.iter().find(|e| e.name == name.name) {
                        let subst: std::collections::HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        let variants: Vec<String> = decl
                            .variants
                            .iter()
                            .map(|variant| {
                                let payload_descs: Vec<String> = variant
                                    .payload
                                    .iter()
                                    .map(|payload| {
                                        self.descriptor_in(&substitute(payload, &subst), seen)
                                    })
                                    .collect();
                                format!(
                                    "({}, {})",
                                    quote(&variant.name),
                                    Self::tuple_literal(&payload_descs)
                                )
                            })
                            .collect();
                        rendered = format!("(\"named_enum\", {})", Self::tuple_literal(&variants));
                    }
                }
                seen.remove(name);
                rendered
            }
            Ty::Fn(..) | Ty::FnPtr(..) | Ty::Generic(_) | Ty::Var(_) | Ty::Error => {
                "(\"opaque\",)".to_string()
            }
        }
    }

    fn pair_value(&self, pair_ref: &str, pair_ty: &Ty, first: &str, second: &str) -> String {
        let base = format!("{pair_ref}(first={first}, second={second})");
        let Ty::Named(_, args) = pair_ty else {
            return base;
        };
        if args.len() != 2 {
            return base;
        }
        let helper = if self.usage_mode {
            "contract.with_desc"
        } else {
            "_lt.with_desc"
        };
        let code = format!(
            "{helper}({base}, ({}, {}))",
            self.descriptor(&args[0]),
            self.descriptor(&args[1])
        );
        format!(
            "_lt.with_type({code}, [{}, {}])",
            py_type_key(&args[0]),
            py_type_key(&args[1])
        )
    }

    fn list_pair_ty(result_ty: &Ty) -> Ty {
        match result_ty {
            Ty::List(inner) => (**inner).clone(),
            _ => Ty::Error,
        }
    }

    fn struct_field_descs(&self, module: ModuleId, name: &str, args: &[Ty]) -> Vec<String> {
        if args.is_empty() {
            return Vec::new();
        }
        let Some(target) = self.program.modules.iter().find(|m| m.id == module) else {
            return Vec::new();
        };
        let Some(decl) = target.structs.iter().find(|s| s.name == name) else {
            return Vec::new();
        };
        let subst: std::collections::HashMap<String, Ty> = decl
            .generics
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        decl.fields
            .iter()
            .map(|field| self.descriptor(&substitute(&field.ty, &subst)))
            .collect()
    }

    fn enum_variant_descs(
        &self,
        module: ModuleId,
        name: &str,
        variant: &str,
        args: &[Ty],
    ) -> Vec<String> {
        if args.is_empty() {
            return Vec::new();
        }
        let Some(target) = self.program.modules.iter().find(|m| m.id == module) else {
            return Vec::new();
        };
        let Some(decl) = target.enums.iter().find(|e| e.name == name) else {
            return Vec::new();
        };
        let Some(variant) = decl.variants.iter().find(|v| v.name == variant) else {
            return Vec::new();
        };
        let subst: std::collections::HashMap<String, Ty> = decl
            .generics
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        variant
            .payload
            .iter()
            .map(|payload| self.descriptor(&substitute(payload, &subst)))
            .collect()
    }

    fn ty_contains_handle(
        &self,
        ty: &Ty,
        seen: &mut std::collections::HashSet<lt_hir::TypeName>,
    ) -> bool {
        match ty {
            Ty::Handle(_) => true,
            Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
                self.ty_contains_handle(inner, seen)
            }
            Ty::Array(inner, _) => self.ty_contains_handle(inner, seen),
            Ty::Map(key, value) | Ty::Result(key, value) => {
                self.ty_contains_handle(key, seen) || self.ty_contains_handle(value, seen)
            }
            Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
                params
                    .iter()
                    .any(|param| self.ty_contains_handle(param, seen))
                    || self.ty_contains_handle(ret, seen)
            }
            Ty::Named(name, args) => {
                if !seen.insert(name.clone()) {
                    return false;
                }
                let mut result = false;
                if let Some(module) = self.program.modules.iter().find(|m| m.id == name.module) {
                    if let Some(decl) = module.structs.iter().find(|s| s.name == name.name) {
                        let subst: std::collections::HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        result = decl.fields.iter().any(|field| {
                            let field_ty = substitute(&field.ty, &subst);
                            self.ty_contains_handle(&field_ty, seen)
                        });
                    } else if let Some(decl) = module.enums.iter().find(|e| e.name == name.name) {
                        let subst: std::collections::HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        result = decl.variants.iter().any(|variant| {
                            variant.payload.iter().any(|payload| {
                                let payload_ty = substitute(payload, &subst);
                                self.ty_contains_handle(&payload_ty, seen)
                            })
                        });
                    }
                }
                seen.remove(name);
                result
            }
            _ => false,
        }
    }

    fn ty_needs_copy(&self, ty: &Ty) -> bool {
        self.ty_needs_copy_in(ty, &mut std::collections::HashSet::new())
    }

    fn ty_needs_copy_in(&self, ty: &Ty, seen: &mut std::collections::HashSet<String>) -> bool {
        match ty {
            Ty::List(_) | Ty::Dict(_) | Ty::Map(_, _) | Ty::Set(_) => true,
            Ty::Array(inner, _) => self.ty_needs_copy_in(inner, seen),
            Ty::Option(inner) => self.ty_needs_copy_in(inner, seen),
            Ty::Result(ok, err) => {
                self.ty_needs_copy_in(ok, seen) || self.ty_needs_copy_in(err, seen)
            }
            Ty::Named(name, args) => {
                let key = py_type_key(ty);
                if !seen.insert(key.clone()) {
                    return false;
                }
                let mut result = false;
                if let Some(module) = self.program.modules.iter().find(|m| m.id == name.module) {
                    if let Some(decl) = module.structs.iter().find(|s| s.name == name.name) {
                        let subst: std::collections::HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        result = decl.fields.iter().any(|field| {
                            let field_ty = substitute(&field.ty, &subst);
                            self.ty_needs_copy_in(&field_ty, seen)
                        });
                    } else if let Some(decl) = module.enums.iter().find(|e| e.name == name.name) {
                        let subst: std::collections::HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        result = decl.variants.iter().any(|variant| {
                            variant.payload.iter().any(|payload| {
                                let payload_ty = substitute(payload, &subst);
                                self.ty_needs_copy_in(&payload_ty, seen)
                            })
                        });
                    }
                }
                seen.remove(&key);
                result
            }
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
            | Ty::Handle(_)
            | Ty::Fn(_, _)
            | Ty::FnPtr(_, _)
            | Ty::Generic(_)
            | Ty::Var(_)
            | Ty::Error => false,
        }
    }

    fn ty_has_boundary_op_in(
        &self,
        ty: &Ty,
        seen: &mut std::collections::HashSet<lt_hir::TypeName>,
    ) -> bool {
        match ty {
            Ty::Fixed(_)
            | Ty::Text(_)
            | Ty::DecimalFixed { .. }
            | Ty::JsonNumber
            | Ty::Generic(_) => true,
            Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
                self.ty_has_boundary_op_in(inner, seen)
            }
            Ty::Array(inner, _) => self.ty_has_boundary_op_in(inner, seen),
            Ty::Map(key, value) | Ty::Result(key, value) => {
                self.ty_has_boundary_op_in(key, seen) || self.ty_has_boundary_op_in(value, seen)
            }
            Ty::Named(name, args) => {
                if !seen.insert(name.clone()) {
                    return false;
                }
                let mut result = false;
                if let Some(module) = self.program.modules.iter().find(|m| m.id == name.module) {
                    if let Some(decl) = module.structs.iter().find(|s| s.name == name.name) {
                        let subst: std::collections::HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        result = decl.fields.iter().any(|field| {
                            let field_ty = substitute(&field.ty, &subst);
                            self.ty_has_boundary_op_in(&field_ty, seen)
                        });
                    } else if let Some(decl) = module.enums.iter().find(|e| e.name == name.name) {
                        let subst: std::collections::HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        result = decl.variants.iter().any(|variant| {
                            variant.payload.iter().any(|payload| {
                                let payload_ty = substitute(payload, &subst);
                                self.ty_has_boundary_op_in(&payload_ty, seen)
                            })
                        });
                    }
                }
                seen.remove(name);
                result
            }
            Ty::Bool
            | Ty::Bytes
            | Ty::Unit
            | Ty::Handle(_)
            | Ty::Fn(_, _)
            | Ty::FnPtr(_, _)
            | Ty::Int
            | Ty::Decimal
            | Ty::Str
            | Ty::Var(_)
            | Ty::Error => false,
        }
    }

    fn ty_has_boundary_op(&self, ty: &Ty) -> bool {
        self.ty_has_boundary_op_in(ty, &mut std::collections::HashSet::new())
    }

    /// Whether an `api` parameter must be copied before trap/convert boundary
    /// logic. Containers keep their existing value-isolation copy; named
    /// records, enums, options and results also need a copy whenever their
    /// leaves can be rewritten, since boundary emission updates their fields.
    fn ty_needs_boundary_copy(&self, ty: &Ty) -> bool {
        match ty {
            Ty::List(_) | Ty::Map(_, _) | Ty::Dict(_) | Ty::Set(_) => true,
            Ty::Array(_, _) | Ty::Option(_) | Ty::Result(_, _) | Ty::Named(..) => {
                self.ty_needs_copy(ty) || self.ty_has_boundary_op(ty)
            }
            _ => false,
        }
    }

    fn copy_expr(&self, ty: &Ty, code: &str) -> String {
        if self.ty_needs_copy(ty) {
            format!("_lt.copy_desc({code}, {})", self.descriptor(ty))
        } else {
            code.to_string()
        }
    }

    fn boundary_copy_expr(&self, ty: &Ty, code: &str) -> String {
        format!("_lt.copy_desc({code}, {})", self.descriptor(ty))
    }

    fn type_ref(&mut self, ty: &Ty) -> String {
        match ty {
            Ty::Int | Ty::Fixed(_) => self.primitive("int"),
            Ty::Decimal => "_lt.Decimal".to_string(),
            Ty::DecimalFixed { .. } => self.primitive("int"),
            Ty::JsonNumber => "_lt.JsonNumber".to_string(),
            Ty::Bool => self.primitive("bool"),
            Ty::Str => self.primitive("str"),
            Ty::Text(TextType::Utf16) => "_lt.Utf16".to_string(),
            Ty::Text(_) => self.primitive("str"),
            Ty::Bytes => self.primitive("bytes"),
            Ty::Unit => "None".to_string(),
            Ty::List(inner) => {
                let inner_ref = self.type_ref(inner);
                format!("{}[{inner_ref}]", self.primitive("list"))
            }
            Ty::Array(inner, dims) => {
                let mut text = self.type_ref(inner);
                for _ in dims {
                    text = format!("tuple[{text}, ...]");
                }
                text
            }
            Ty::Set(inner) => {
                let inner_ref = self.type_ref(inner);
                if self.native_key(inner) {
                    format!("{}[{inner_ref}]", self.primitive("set"))
                } else {
                    format!("_lt.LSet[{inner_ref}]")
                }
            }
            Ty::Map(key, value) => {
                let key_ref = self.type_ref(key);
                let value_ref = self.type_ref(value);
                if self.native_key(key) {
                    format!("{}[{key_ref}, {value_ref}]", self.primitive("dict"))
                } else {
                    format!("_lt.LMap[{key_ref}, {value_ref}]")
                }
            }
            Ty::Dict(value) => {
                let value_ref = self.type_ref(value);
                format!(
                    "{}[{}, {value_ref}]",
                    self.primitive("dict"),
                    self.primitive("str")
                )
            }
            Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
                let rendered: Vec<String> =
                    params.iter().map(|param| self.type_ref(param)).collect();
                format!(
                    "Callable[[{}], {}]",
                    rendered.join(", "),
                    self.type_ref(ret)
                )
            }
            Ty::Option(inner) => {
                let module = if self.usage_mode { "contract" } else { "_lt" };
                format!("{module}.Opt[{}]", self.type_ref(inner))
            }
            Ty::Result(ok, err) => {
                let module = if self.usage_mode { "contract" } else { "_lt" };
                format!(
                    "{module}.Res[{}, {}]",
                    self.type_ref(ok),
                    self.type_ref(err)
                )
            }
            Ty::Handle(_) => "object".to_string(),
            Ty::Named(name, _) => {
                if name.module == self.prelude_id()
                    && matches!(name.name.as_str(), "NumError" | "Rounding")
                {
                    return format!("_lt.{}", name.name);
                }
                self.use_module(name.module);
                let target = self.type_target(name.module, &name.name);
                self.qualify(name.module, &target)
            }
            Ty::Generic(_) | Ty::Var(_) | Ty::Error => "Any".to_string(),
        }
    }

    fn package_slug(&self, module: ModuleId) -> String {
        module_by_id(self.program, module)
            .map(|module| package_slug_of(&module.name))
            .unwrap_or_default()
    }

    fn value_name(&self, module: ModuleId, name: &str, is_export: bool, is_api: bool) -> String {
        value_symbol(self.program, module, name, is_export, is_api)
    }

    fn value_target(&self, module: ModuleId, name: &str) -> String {
        let m = &self.program.modules[module];
        if let Some(decl) = m.functions.iter().find(|decl| decl.name == name) {
            return self.value_name(module, name, decl.is_export, decl.is_api);
        }
        if let Some(r) = m
            .refines
            .iter()
            .find(|r| runtime_check_name(&r.name) == name)
        {
            return self.value_name(module, name, r.is_export, r.is_api);
        }
        if let Some(s) = m
            .structs
            .iter()
            .find(|s| s.invariant.is_some() && runtime_check_name(&s.name) == name)
        {
            return self.value_name(module, name, s.is_export, s.is_api);
        }
        if let Some(e) = m
            .enums
            .iter()
            .find(|e| e.invariant.is_some() && runtime_check_name(&e.name) == name)
        {
            return self.value_name(module, name, e.is_export, e.is_api);
        }
        self.value_name(module, name, false, false)
    }

    fn binding_name(&self, module: ModuleId, name: &str) -> String {
        let exported = self.program.modules[module]
            .bindings
            .iter()
            .any(|decl| decl.name == name && decl.is_export);
        binding_name(&self.package_slug(module), name, exported)
    }

    fn type_target(&self, module: ModuleId, name: &str) -> String {
        type_symbol(self.program, module, name)
    }

    /// Reserve every module-level emitted value and type name so generated
    /// temporaries inside functions cannot shadow package declarations.
    fn reserve_module_names(&mut self) {
        let module = self.module;
        let id = module.id;
        let mut names = Vec::new();
        for function in &module.functions {
            names.push(self.value_name(id, &function.name, function.is_export, function.is_api));
        }
        for refine in &module.refines {
            names.push(self.value_name(
                id,
                &runtime_check_name(&refine.name),
                refine.is_export,
                refine.is_api,
            ));
        }
        for strukt in &module.structs {
            if strukt.invariant.is_some() {
                names.push(self.value_name(
                    id,
                    &runtime_check_name(&strukt.name),
                    strukt.is_export,
                    strukt.is_api,
                ));
            }
        }
        for enumeration in &module.enums {
            if enumeration.invariant.is_some() {
                names.push(self.value_name(
                    id,
                    &runtime_check_name(&enumeration.name),
                    enumeration.is_export,
                    enumeration.is_api,
                ));
            }
        }
        for binding in &module.bindings {
            names.push(self.binding_name(id, &binding.name));
        }
        for strukt in &module.structs {
            names.push(self.type_target(id, &strukt.name));
        }
        for enumeration in &module.enums {
            names.push(self.type_target(id, &enumeration.name));
        }
        for handle in &module.handles {
            names.push(self.type_target(id, &handle.name));
        }
        names.push(NATIVE_IMPL_ALIAS.to_string());
        self.reserved.extend(names);
        self.reserve_import_aliases();
    }

    fn reserve_import_aliases(&mut self) {
        self.reserved.insert(RUNTIME_ALIAS.to_string());
        self.reserved.insert(NATIVE_IMPL_ALIAS.to_string());
        for id in 0..self.program.modules.len() {
            self.reserved.insert(format!("m{id}"));
        }
    }

    fn struct_ref(&mut self, module: ModuleId, name: &str) -> String {
        self.use_module(module);
        let target = self.type_target(module, name);
        self.qualify(module, &target)
    }

    fn variant_ref(&mut self, module: ModuleId, enum_name: &str, variant: &str) -> String {
        if module == self.prelude_id() && matches!(enum_name, "NumError" | "Rounding") {
            return format!("_lt.{}.{}", enum_name, variant_member(variant));
        }
        self.use_module(module);
        let local = format!(
            "{}.{}",
            self.type_target(module, enum_name),
            variant_member(variant)
        );
        self.qualify(module, &local)
    }

    // --------------------------------------------------------------- decls

    /// Attach concrete type-argument metadata to a named value crossing a
    /// generic call/field boundary.
    fn with_named_type_metadata(&self, ty: &Ty, code: String) -> String {
        let Ty::Named(type_name, args) = ty else {
            return code;
        };
        if args.is_empty() || args.iter().any(has_unresolved_generic) {
            return code;
        }
        let keys: Vec<String> = args.iter().map(py_type_key).collect();
        let mut code = code;
        if let Some(module) = self
            .program
            .modules
            .iter()
            .find(|m| m.id == type_name.module)
        {
            if module
                .structs
                .iter()
                .any(|decl| decl.name == type_name.name)
            {
                let descs = self.struct_field_descs(type_name.module, &type_name.name, args);
                if !descs.is_empty() {
                    let helper = if self.usage_mode {
                        "contract.with_desc"
                    } else {
                        "_lt.with_desc"
                    };
                    code = format!("{helper}({code}, ({},))", descs.join(", "));
                }
            }
        }
        format!("_lt.with_type({code}, [{}])", keys.join(", "))
    }

    /// The receiver `to_string` override for a declaration, plus a condition
    /// when a specialized receiver only applies to exact type arguments.
    fn display_override(
        &self,
        module: ModuleId,
        owner: &str,
        generics: &[String],
    ) -> Option<(String, Option<String>)> {
        let module_decl = self.program.modules.iter().find(|m| m.id == module)?;
        let function = module_decl.functions.iter().find(|function| {
            function.name == "to_string"
                && function.is_receiver
                && matches!(
                    function.params.first().map(|param| &param.ty),
                    Some(Ty::Named(name, _)) if name.module == module && name.name == owner
                )
        })?;
        let Ty::Named(_, args) = &function.params.first()?.ty else {
            return None;
        };
        let target = self.value_target(module, "to_string");
        let mut bound = std::collections::BTreeSet::new();
        let universal = args.len() == generics.len()
            && args.iter().all(|arg| match arg {
                Ty::Generic(name) => function
                    .generics
                    .iter()
                    .position(|generic| generic == name)
                    .is_some_and(|index| bound.insert(index)),
                _ => false,
            });
        if universal {
            return Some((target, None));
        }
        let patterns: Vec<String> = args
            .iter()
            .map(|arg| py_type_pattern(arg, &function.generics))
            .collect();
        Some((
            target,
            Some(format!(
                "_lt.match_type(getattr(self, \"_lt_type\", None), [{}])",
                patterns.join(", ")
            )),
        ))
    }

    fn enum_decl(&mut self, decl: &IrEnum) -> String {
        let shadow_names: Vec<String> = decl
            .variants
            .iter()
            .map(|variant| variant_member(&variant.name))
            .filter(|name| {
                matches!(
                    name.as_str(),
                    "int" | "bool" | "str" | "bytes" | "list" | "dict" | "set" | "object"
                )
            })
            .collect();
        for name in &shadow_names {
            self.shadowed.insert(name.clone());
        }
        let mut out = String::new();
        let target = self.type_target(self.module.id, &decl.name);
        out.push_str("@dataclass(frozen=True)\n");
        out.push_str(&format!("class {target}:\n"));
        out.push_str("    tag: str\n    values: tuple[Any, ...]\n    order: int\n");
        // Nullary variants are singletons, not factories: a `ClassVar` keeps
        // `Shape.Point` a value while payload variants are static methods.
        for variant in decl.variants.iter().filter(|v| v.payload.is_empty()) {
            out.push_str(&format!(
                "    {}: ClassVar[{target}]\n",
                variant_member(&variant.name)
            ));
        }
        out.push('\n');

        // Display stays structural unless a receiver `to_string` override exists.
        let display_ret = self.primitive("str");
        let override_display = self.display_override(self.module.id, &decl.name, &decl.generics);
        out.push_str(&format!("    def to_display(self) -> {display_ret}:\n"));
        if let Some((target, condition)) = &override_display {
            if let Some(condition) = condition {
                out.push_str(&format!(
                    "        if {condition}:\n            return {target}(self)\n"
                ));
            } else {
                out.push_str(&format!("        return {target}(self)\n"));
            }
        }
        if override_display
            .as_ref()
            .is_none_or(|(_, condition)| condition.is_some())
        {
            if !decl.generics.is_empty() {
                out.push_str("        descs = getattr(self, \"_lt_descs\", None)\n");
            }
            for variant in &decl.variants {
                out.push_str(&format!(
                    "        if self.tag == {}:\n",
                    quote(&variant.name)
                ));
                if variant.payload.is_empty() {
                    out.push_str(&format!(
                        "            return {}\n",
                        quote(&format!("{}.{}", decl.name, variant.name))
                    ));
                } else {
                    let mut expression = quote(&format!("{}.{}(", decl.name, variant.name));
                    for (index, payload_ty) in variant.payload.iter().enumerate() {
                        if index > 0 {
                            expression.push_str(" + \", \"");
                        }
                        let desc = self.descriptor(payload_ty);
                        let desc = if decl.generics.is_empty() {
                            desc
                        } else {
                            format!("(descs[{index}] if descs is not None else {desc})")
                        };
                        expression
                            .push_str(&format!(" + _lt.disp_desc(self.values[{index}], {desc})"));
                    }
                    expression.push_str(" + \")\"");
                    out.push_str(&format!("            return {}\n", expression));
                }
            }
            out.push_str("        raise AssertionError(\"unreachable\")\n");
        }
        out.push_str(&format!(
            "\n    def __str__(self) -> {display_ret}:\n        return self.to_display()\n"
        ));

        // One namespace per enum: `Shape.rect(...)` instead of a module-level
        // `shape_rect(...)`, so every variant lives on the enum itself.
        for (order, variant) in decl.variants.iter().enumerate() {
            if variant.payload.is_empty() {
                continue;
            }
            let name = variant_member(&variant.name);
            let params: Vec<String> = variant
                .payload
                .iter()
                .enumerate()
                .map(|(index, ty)| format!("value{index}: {}", self.type_ref(ty)))
                .collect();
            let values: Vec<String> = (0..variant.payload.len())
                .map(|index| format!("value{index}"))
                .collect();
            out.push_str("\n    @staticmethod\n");
            out.push_str(&format!(
                "    def {name}({}) -> {target}:\n        return {target}({}, ({},), {order})\n",
                params.join(", "),
                quote(&variant.name),
                values.join(", ")
            ));
        }

        for (order, variant) in decl.variants.iter().enumerate() {
            if !variant.payload.is_empty() {
                continue;
            }
            out.push_str(&format!(
                "\n{target}.{} = {target}({}, (), {order})\n",
                variant_member(&variant.name),
                quote(&variant.name)
            ));
        }
        for name in &shadow_names {
            self.shadowed.remove(name);
        }
        out
    }

    fn ty_has_fnptr(&self, ty: &Ty) -> bool {
        let mut seen = std::collections::HashSet::new();
        self.ty_has_fnptr_in(ty, &mut seen)
    }

    fn ty_has_fnptr_in(
        &self,
        ty: &Ty,
        seen: &mut std::collections::HashSet<lt_hir::TypeName>,
    ) -> bool {
        match ty {
            Ty::FnPtr(_, _) | Ty::Handle(_) => true,
            Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
                self.ty_has_fnptr_in(inner, seen)
            }
            Ty::Array(inner, _) => self.ty_has_fnptr_in(inner, seen),
            Ty::Map(key, value) | Ty::Result(key, value) => {
                self.ty_has_fnptr_in(key, seen) || self.ty_has_fnptr_in(value, seen)
            }
            Ty::Fn(params, ret) => {
                params.iter().any(|param| self.ty_has_fnptr_in(param, seen))
                    || self.ty_has_fnptr_in(ret, seen)
            }
            Ty::Named(name, args) => {
                if args.iter().any(|arg| self.ty_has_fnptr_in(arg, seen)) {
                    return true;
                }
                if !seen.insert(name.clone()) {
                    return false;
                }
                if let Some(module) = self.program.modules.iter().find(|m| m.id == name.module) {
                    if let Some(strukt) = module.structs.iter().find(|s| s.name == name.name) {
                        return strukt
                            .fields
                            .iter()
                            .any(|field| self.ty_has_fnptr_in(&field.ty, seen));
                    }
                    if let Some(enumeration) = module.enums.iter().find(|e| e.name == name.name) {
                        return enumeration.variants.iter().any(|variant| {
                            variant
                                .payload
                                .iter()
                                .any(|payload| self.ty_has_fnptr_in(payload, seen))
                        });
                    }
                }
                false
            }
            _ => false,
        }
    }

    fn handle_decl(&mut self, handle: &IrHandle) -> String {
        let target = self.type_target(self.module.id, &handle.name);
        format!("{target} = object\n")
    }

    fn struct_decl(&mut self, class: &IrStruct) -> String {
        let mut out = String::new();
        let target = self.type_target(self.module.id, &class.name);
        out.push_str("@dataclass(frozen=True)\n");
        out.push_str(&format!("class {target}:\n"));

        if !class.fields.is_empty() {
            for field in &class.fields {
                let ty = self.type_ref(&field.ty);
                out.push_str(&format!("    {}: {}\n", field_member(&field.name), ty));
            }
            out.push('\n');
        } else {
            out.push_str("    pass\n\n");
        }

        if class
            .fields
            .iter()
            .any(|field| self.ty_has_fnptr(&field.ty))
        {
            return out;
        }

        let override_display = self.display_override(self.module.id, &class.name, &class.generics);

        let cmp_ret = self.primitive("int");
        out.push_str(&format!(
            "    def lt_cmp(self, other: \"{target}\") -> {cmp_ret}:\n"
        ));
        for field in &class.fields {
            let name = field_member(&field.name);
            out.push_str(&format!(
                "        step = _lt.cmp(self.{name}, other.{name})\n        if step != 0:\n            return step\n"
            ));
        }
        out.push_str("        return 0\n\n");

        let display_ret = self.primitive("str");
        out.push_str(&format!("    def to_display(self) -> {display_ret}:\n"));
        if let Some((target, condition)) = &override_display {
            if let Some(condition) = condition {
                out.push_str(&format!(
                    "        if {condition}:\n            return {target}(self)\n"
                ));
            } else {
                out.push_str(&format!("        return {target}(self)\n"));
            }
        }
        if override_display
            .as_ref()
            .is_none_or(|(_, condition)| condition.is_some())
        {
            if class.fields.is_empty() {
                out.push_str(&format!("        return {}\n", quote(&class.name)));
            } else {
                if !class.generics.is_empty() {
                    out.push_str("        descs = getattr(self, \"_lt_descs\", None)\n");
                }
                let mut expression = quote(&format!("{}(", class.name));
                for (index, field) in class.fields.iter().enumerate() {
                    if index > 0 {
                        expression.push_str(" + \", \"");
                    }
                    let desc = self.descriptor(&field.ty);
                    let desc = if class.generics.is_empty() {
                        desc
                    } else {
                        format!("(descs[{index}] if descs is not None else {desc})")
                    };
                    expression.push_str(&format!(
                        " + {} + _lt.disp_desc(self.{}, {desc})",
                        quote(&format!("{}: ", field.name)),
                        field_member(&field.name)
                    ));
                }
                expression.push_str(" + \")\"");
                out.push_str(&format!("        return {}\n", expression));
            }
        }
        out.push_str(&format!(
            "\n    def __str__(self) -> {display_ret}:\n        return self.to_display()\n"
        ));

        out
    }

    fn emit_boundary(
        &mut self,
        lines: &mut Vec<String>,
        ty: &Ty,
        target: &str,
        mode: BoundaryMode,
        level: usize,
        stack: &mut Vec<lt_hir::TypeName>,
    ) {
        let pad = "    ".repeat(level);
        match ty {
            Ty::Fixed(kind) => {
                let signed = if kind.signed() { "True" } else { "False" };
                lines.push(format!(
                    "{pad}{target} = _lt.boundary_fixed({target}, {}, {signed}, \"{}\")",
                    kind.bits(),
                    mode.name()
                ));
            }
            Ty::Text(kind) => {
                lines.push(format!(
                    "{pad}{target} = _lt.boundary_text(\"{}\", {target}, \"{}\")",
                    py_text_kind(*kind),
                    mode.name()
                ));
            }
            Ty::DecimalFixed { width, .. } => {
                lines.push(format!(
                    "{pad}{target} = _lt.boundary_decimal_fixed({target}, {}, \"{}\")",
                    width.bits(),
                    mode.name()
                ));
            }
            Ty::JsonNumber => {
                lines.push(format!("{pad}_lt.validate_json_number({target})"));
            }
            Ty::Generic(_) => {
                lines.push(format!("{pad}_lt.validate_any({target})"));
            }
            Ty::Bool
            | Ty::Bytes
            | Ty::Unit
            | Ty::Handle(_)
            | Ty::Fn(_, _)
            | Ty::FnPtr(_, _)
            | Ty::Int
            | Ty::Decimal
            | Ty::Str
            | Ty::Var(_)
            | Ty::Error => {}
            Ty::List(inner) => {
                let idx = self.temp("i");
                let item = self.temp("v");
                let mut body = Vec::new();
                self.emit_boundary(&mut body, inner, &item, mode, level + 1, stack);
                if !body.is_empty() {
                    lines.push(format!(
                        "{pad}for {idx} in builtins.range(builtins.len({target})):"
                    ));
                    lines.push(format!("{pad}    {item} = {target}[{idx}]"));
                    lines.extend(body);
                    lines.push(format!("{pad}    {target}[{idx}] = {item}"));
                }
            }
            Ty::Array(inner, dims) => {
                let tmp = self.temp("arr");
                let idx = self.temp("i");
                let item = self.temp("v");
                let elem_ty = if dims.len() > 1 {
                    Ty::Array(inner.clone(), dims[1..].to_vec())
                } else {
                    (**inner).clone()
                };
                let mut body = Vec::new();
                self.emit_boundary(&mut body, &elem_ty, &item, mode, level + 1, stack);
                if !body.is_empty() {
                    lines.push(format!("{pad}{tmp} = builtins.list({target})"));
                    lines.push(format!(
                        "{pad}for {idx} in builtins.range(builtins.len({tmp})):"
                    ));
                    lines.push(format!("{pad}    {item} = {tmp}[{idx}]"));
                    lines.extend(body);
                    lines.push(format!("{pad}    {tmp}[{idx}] = {item}"));
                    lines.push(format!("{pad}{target} = builtins.tuple({tmp})"));
                }
            }
            Ty::Set(inner) => {
                let tmp = self.temp("set");
                let item = self.temp("v");
                let mut body = Vec::new();
                self.emit_boundary(&mut body, inner, &item, mode, level + 1, stack);
                if !body.is_empty() {
                    if self.native_key(inner) {
                        lines.push(format!("{pad}{tmp} = builtins.set()"));
                        lines.push(format!("{pad}for {item} in {target}:"));
                        lines.extend(body);
                        lines.push(format!("{pad}    {tmp}.add({item})"));
                        lines.push(format!("{pad}{target} = {tmp}"));
                    } else {
                        lines.push(format!("{pad}{tmp} = []"));
                        lines.push(format!("{pad}for {item} in {target}.items:"));
                        lines.extend(body);
                        lines.push(format!("{pad}    {tmp}.append({item})"));
                        lines.push(format!(
                            "{pad}{target} = builtins.type({target}).create({tmp})"
                        ));
                    }
                }
            }
            Ty::Map(key, value) => {
                let tmp = self.temp("map");
                let k = self.temp("k");
                let v = self.temp("v");
                let mut body = Vec::new();
                self.emit_boundary(&mut body, key, &k, mode, level + 1, stack);
                self.emit_boundary(&mut body, value, &v, mode, level + 1, stack);
                if !body.is_empty() {
                    if self.native_key(key) {
                        lines.push(format!("{pad}{tmp} = {{}}"));
                        lines.push(format!("{pad}for {k}, {v} in {target}.items():"));
                        lines.extend(body);
                        lines.push(format!("{pad}    {tmp}[{k}] = {v}"));
                    } else {
                        lines.push(format!("{pad}{tmp} = []"));
                        lines.push(format!("{pad}for {k}, {v} in {target}.entries:"));
                        lines.extend(body);
                        lines.push(format!("{pad}    {tmp}.append(({k}, {v}))"));
                        lines.push(format!(
                            "{pad}{tmp} = builtins.type({target}).create({tmp})"
                        ));
                    }
                    lines.push(format!("{pad}{target} = {tmp}"));
                }
            }
            Ty::Dict(value) => {
                let tmp = self.temp("dict");
                let k = self.temp("k");
                let v = self.temp("v");
                let mut body = Vec::new();
                self.emit_boundary(
                    &mut body,
                    &Ty::Text(TextType::Utf8),
                    &k,
                    mode,
                    level + 1,
                    stack,
                );
                self.emit_boundary(&mut body, value, &v, mode, level + 1, stack);
                if !body.is_empty() {
                    lines.push(format!("{pad}{tmp} = {{}}"));
                    lines.push(format!("{pad}for {k}, {v} in {target}.items():"));
                    lines.extend(body);
                    lines.push(format!("{pad}    {tmp}[{k}] = {v}"));
                    lines.push(format!("{pad}{target} = {tmp}"));
                }
            }
            Ty::Option(inner) => {
                let tmp = self.temp("vals");
                let item = self.temp("v");
                let mut body = Vec::new();
                self.emit_boundary(&mut body, inner, &item, mode, level + 1, stack);
                if !body.is_empty() {
                    lines.push(format!("{pad}if {target}.tag == \"some\":"));
                    lines.push(format!("{pad}    {tmp} = builtins.list({target}.values)"));
                    lines.push(format!("{pad}    {item} = {tmp}[0]"));
                    lines.extend(body);
                    lines.push(format!("{pad}    {tmp}[0] = {item}"));
                    lines.push(format!(
                        "{pad}    builtins.object.__setattr__({target}, \"values\", builtins.tuple({tmp}))"
                    ));
                }
            }
            Ty::Result(ok, err) => {
                let tmp = self.temp("vals");
                let item = self.temp("v");
                let mut ok_body = Vec::new();
                let mut err_body = Vec::new();
                self.emit_boundary(&mut ok_body, ok, &item, mode, level + 1, stack);
                self.emit_boundary(&mut err_body, err, &item, mode, level + 1, stack);
                if !ok_body.is_empty() {
                    lines.push(format!("{pad}if {target}.tag == \"ok\":"));
                    lines.push(format!("{pad}    {tmp} = builtins.list({target}.values)"));
                    lines.push(format!("{pad}    {item} = {tmp}[0]"));
                    lines.extend(ok_body);
                    lines.push(format!("{pad}    {tmp}[0] = {item}"));
                    lines.push(format!(
                        "{pad}    builtins.object.__setattr__({target}, \"values\", builtins.tuple({tmp}))"
                    ));
                }
                if !err_body.is_empty() {
                    lines.push(format!("{pad}if {target}.tag == \"err\":"));
                    lines.push(format!("{pad}    {tmp} = builtins.list({target}.values)"));
                    lines.push(format!("{pad}    {item} = {tmp}[0]"));
                    lines.extend(err_body);
                    lines.push(format!("{pad}    {tmp}[0] = {item}"));
                    lines.push(format!(
                        "{pad}    builtins.object.__setattr__({target}, \"values\", builtins.tuple({tmp}))"
                    ));
                }
            }
            Ty::Named(name, args) => {
                if stack.contains(name) {
                    return;
                }
                stack.push(name.clone());
                if let Some(module) = self
                    .program
                    .modules
                    .iter()
                    .find(|m| m.id == name.module)
                    .cloned()
                {
                    if let Some(decl) = module.structs.iter().find(|s| s.name == name.name).cloned()
                    {
                        let subst: std::collections::HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        for field in &decl.fields {
                            let field_ty = substitute(&field.ty, &subst);
                            let item = self.temp("f");
                            let member_name = field_member(&field.name);
                            lines.push(format!(
                                "{pad}{item} = getattr({target}, \"{member_name}\")"
                            ));
                            let mut body = Vec::new();
                            self.emit_boundary(&mut body, &field_ty, &item, mode, level, stack);
                            lines.extend(body);
                            lines.push(format!(
                                "{pad}object.__setattr__({target}, \"{member_name}\", {item})"
                            ));
                        }
                    } else if let Some(decl) =
                        module.enums.iter().find(|e| e.name == name.name).cloned()
                    {
                        let subst: std::collections::HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        for variant in &decl.variants {
                            let payload: Vec<Ty> = variant
                                .payload
                                .iter()
                                .map(|p| substitute(p, &subst))
                                .collect();
                            if payload.is_empty() {
                                continue;
                            }
                            let mut body = Vec::new();
                            let vals = self.temp("vals");
                            body.push(format!("{pad}    {vals} = builtins.list({target}.values)"));
                            for (index, payload_ty) in payload.iter().enumerate() {
                                let item = self.temp("v");
                                body.push(format!("{pad}    {item} = {vals}[{index}]"));
                                self.emit_boundary(
                                    &mut body,
                                    payload_ty,
                                    &item,
                                    mode,
                                    level + 1,
                                    stack,
                                );
                                body.push(format!("{pad}    {vals}[{index}] = {item}"));
                            }
                            body.push(format!(
                                "{pad}    builtins.object.__setattr__({target}, \"values\", builtins.tuple({vals}))"
                            ));
                            if body.len() > 1 {
                                lines
                                    .push(format!("{pad}if {target}.tag == \"{}\":", variant.name));
                                lines.extend(body);
                            }
                        }
                    }
                }
                stack.pop();
            }
        }
    }

    fn check_predicate_code(
        &mut self,
        predicate: &IrPredicate,
        vars: &std::collections::HashMap<String, String>,
    ) -> Result<String, String> {
        match predicate {
            IrPredicate::Bool(value) => Ok(if *value { "True" } else { "False" }.to_string()),
            IrPredicate::Int { raw, .. } => Ok(raw.clone()),
            IrPredicate::Str { value, .. } => Ok(quote(value)),
            IrPredicate::Var { name, .. } => {
                Ok(vars.get(name).cloned().unwrap_or_else(|| member(name)))
            }
            IrPredicate::Field { base, name, .. } => {
                let base = self.check_predicate_code(base, vars)?;
                Ok(format!("{base}.{}", field_member(name)))
            }
            IrPredicate::Variant {
                module,
                enum_name,
                variant,
                ..
            } => Ok(self.variant_ref(*module, enum_name, variant)),
            IrPredicate::Unary { op, value, .. } => {
                let value = self.check_predicate_code(value, vars)?;
                match op {
                    UnOp::Not => Ok(format!("(not ({value}))")),
                    UnOp::Neg => Ok(format!("(-({value}))")),
                }
            }
            IrPredicate::Binary { op, lhs, rhs, ty } => {
                let left = self.check_predicate_code(lhs, vars)?;
                let right = self.check_predicate_code(rhs, vars)?;
                let operand = lhs.ty().or_else(|| rhs.ty()).cloned();
                Ok(self.binary(*op, &left, &right, ty, operand.as_ref()))
            }
            IrPredicate::Unsupported { reason } => Err(reason.clone()),
        }
    }

    fn refine_check_decl(&mut self, refine: &IrRefine) -> String {
        let name = self.value_name(
            self.module.id,
            &runtime_check_name(&refine.name),
            refine.is_export,
            refine.is_api,
        );
        let param_ty = self.type_ref(&refine.base);
        let ret_ty = self.type_ref(&Ty::Option(Box::new(refine.base.clone())));
        let mut out = format!("def {name}(n: {param_ty}) -> {ret_ty}:\n");
        let mut vars = std::collections::HashMap::new();
        vars.insert("self".to_string(), "n".to_string());
        match self.check_predicate_code(&refine.predicate, &vars) {
            Ok(cond) => {
                out.push_str(&format!(
                    "    if {cond}:\n        return _lt.Some(n)\n    return _lt.None_()\n"
                ));
            }
            Err(reason) => {
                if refine.is_api || refine.is_export {
                    panic!(
                        "unsupported predicate for public refinement `{}`: {reason}",
                        refine.name
                    );
                }
                out.push_str(&format!(
                    "    # Unsupported refine predicate for `{}`: {}; refusing to construct.\n    return _lt.None_()\n",
                    refine.name,
                    reason.replace('\n', " ")
                ));
            }
        }
        out
    }

    fn struct_invariant_check_decl(&mut self, strukt: &IrStruct) -> String {
        let name = self.value_name(
            self.module.id,
            &runtime_check_name(&strukt.name),
            strukt.is_export,
            strukt.is_api,
        );
        let named_ty = Ty::Named(
            lt_hir::TypeName {
                module: self.module.id,
                name: strukt.name.clone(),
            },
            strukt
                .generics
                .iter()
                .map(|generic| Ty::Generic(generic.clone()))
                .collect(),
        );
        let ret_ty = self.type_ref(&Ty::Option(Box::new(named_ty)));
        let mut params = Vec::new();
        let mut fields = Vec::new();
        for field in &strukt.fields {
            let ty = self.type_ref(&field.ty);
            let local = field_member(&field.name);
            params.push(format!("{local}: {ty}"));
            fields.push((field.name.clone(), local));
        }
        let mut self_local = "self_value".to_string();
        while fields.iter().any(|(_, local)| local == &self_local) {
            self_local.push('_');
        }
        let class_ref = self.struct_ref(self.module.id, &strukt.name);
        let constructed = format!(
            "{class_ref}({})",
            fields
                .iter()
                .map(|(_, local)| local.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let mut out = format!("def {name}({}) -> {ret_ty}:\n", params.join(", "));
        let mut vars = std::collections::HashMap::new();
        vars.insert("self".to_string(), self_local.clone());
        for (source, local) in &fields {
            vars.insert(source.clone(), local.clone());
        }
        match self.check_predicate_code(
            strukt
                .invariant
                .as_ref()
                .expect("struct invariant checked by caller"),
            &vars,
        ) {
            Ok(cond) => {
                out.push_str(&format!(
                    "    {self_local} = {constructed}\n    if {cond}:\n        return _lt.Some({self_local})\n    return _lt.None_()\n"
                ));
            }
            Err(reason) => {
                if strukt.is_api || strukt.is_export {
                    panic!(
                        "unsupported predicate for public invariant struct `{}`: {reason}",
                        strukt.name
                    );
                }
                out.push_str(&format!(
                    "    # Unsupported struct invariant for `{}`: {}; refusing to construct.\n    return _lt.None_()\n",
                    strukt.name,
                    reason.replace('\n', " ")
                ));
            }
        }
        out
    }

    fn enum_invariant_check_decl(&mut self, enumeration: &IrEnum) -> String {
        let name = self.value_name(
            self.module.id,
            &runtime_check_name(&enumeration.name),
            enumeration.is_export,
            enumeration.is_api,
        );
        let named_ty = Ty::Named(
            lt_hir::TypeName {
                module: self.module.id,
                name: enumeration.name.clone(),
            },
            enumeration
                .generics
                .iter()
                .map(|generic| Ty::Generic(generic.clone()))
                .collect(),
        );
        let param_ty = self.type_ref(&named_ty);
        let ret_ty = self.type_ref(&Ty::Option(Box::new(named_ty)));
        let mut out = format!("def {name}(value: {param_ty}) -> {ret_ty}:\n");
        let mut vars = std::collections::HashMap::new();
        vars.insert("self".to_string(), "value".to_string());
        match self.check_predicate_code(
            enumeration
                .invariant
                .as_ref()
                .expect("enum invariant checked by caller"),
            &vars,
        ) {
            Ok(cond) => {
                out.push_str(&format!(
                    "    if {cond}:\n        return _lt.Some(value)\n    return _lt.None_()\n"
                ));
            }
            Err(reason) => {
                if enumeration.is_api || enumeration.is_export {
                    panic!(
                        "unsupported predicate for public invariant enum `{}`: {reason}",
                        enumeration.name
                    );
                }
                out.push_str(&format!(
                    "    # Unsupported enum invariant for `{}`: {}; refusing to construct.\n    return _lt.None_()\n",
                    enumeration.name,
                    reason.replace('\n', " ")
                ));
            }
        }
        out
    }

    fn fn_decl(&mut self, function: &IrFn) -> String {
        self.declared.clear();
        self.vars.clear();
        for param in &function.params {
            self.declared.insert(member(&param.name));
            self.vars.insert(param.name.clone(), param.ty.clone());
        }
        let params: Vec<String> = function
            .params
            .iter()
            .map(|param| {
                let ty = self.type_ref(&param.ty);
                format!("{}: {}", member(&param.name), ty)
            })
            .collect();
        let ret = self.type_ref(&function.ret);
        let name = self.value_name(
            self.module.id,
            &function.name,
            function.is_export,
            function.is_api,
        );
        let mut out = format!("def {name}({}) -> {ret}:\n", params.join(", "));
        if function.is_api {
            let mut validation_lines = Vec::new();
            for param in &function.params {
                let local = member(&param.name);
                if self.ty_needs_boundary_copy(&param.ty) {
                    let copied = self.boundary_copy_expr(&param.ty, &local);
                    validation_lines.push(format!("    {local} = {copied}"));
                }
                if function.boundary != BoundaryMode::Convert {
                    let mut stack = Vec::new();
                    self.emit_boundary(
                        &mut validation_lines,
                        &param.ty,
                        &local,
                        BoundaryMode::Trap,
                        1,
                        &mut stack,
                    );
                }
            }
            if function.boundary == BoundaryMode::Convert {
                for param in &function.params {
                    let local = member(&param.name);
                    let mut stack = Vec::new();
                    self.emit_boundary(
                        &mut validation_lines,
                        &param.ty,
                        &local,
                        BoundaryMode::Convert,
                        1,
                        &mut stack,
                    );
                }
            }
            for line in validation_lines {
                out.push_str(&line);
                out.push('\n');
            }
        }
        let tail = if matches!(function.ret, Ty::Unit) {
            Tail::Plain
        } else {
            Tail::Return
        };
        let lines = self.block_lines(&function.body, 1, &tail);
        if lines.is_empty() {
            out.push_str("    pass\n");
        }
        for line in lines {
            out.push_str(&line);
            out.push('\n');
        }
        out
    }

    fn binding_decl(&mut self, binding: &IrBinding) -> String {
        let frag = self.expr(&binding.value, 0);
        let mut out = String::new();
        for line in frag.prelude {
            out.push_str(&line);
            out.push('\n');
        }
        let name = self.binding_name(self.module.id, &binding.name);
        out.push_str(&format!("{name} = {}\n", frag.code));
        out
    }

    // ------------------------------------------------------------ statements

    fn block_lines(&mut self, block: &IrBlock, level: usize, tail: &Tail) -> Vec<String> {
        let saved_vars = self.vars.clone();
        self.aliases.push(std::collections::HashMap::new());
        let mut lines = Vec::new();
        let count = block.stmts.len();
        for (index, stmt) in block.stmts.iter().enumerate() {
            let is_last = index + 1 == count;
            let stmt_tail = if is_last { tail.clone() } else { Tail::Plain };
            lines.extend(self.stmt(stmt, level, &stmt_tail));
        }
        self.aliases.pop();
        self.vars = saved_vars;
        lines
    }

    fn stmt(&mut self, stmt: &IrStmt, level: usize, tail: &Tail) -> Vec<String> {
        let pad = indent(level);
        match stmt {
            IrStmt::Break => vec![format!("{pad}break")],
            IrStmt::Continue => vec![format!("{pad}continue")],
            IrStmt::Let {
                name, ty, value, ..
            } => {
                let frag = self.expr(value, level);
                let declared = self.type_ref(ty);
                self.vars.insert(name.clone(), ty.clone());
                let local = self.bind_local(name);
                let value = self.with_named_type_metadata(ty, frag.code);
                let mut lines = frag.prelude;
                lines.push(format!("{pad}{local}: {declared} = {value}"));
                lines
            }
            IrStmt::Assign { name, value } => {
                let frag = self.expr(value, level);
                let local = self.alias(name);
                let mut lines = frag.prelude;
                lines.push(format!("{pad}{local} = {}", frag.code));
                lines
            }
            IrStmt::Return(value) => {
                let mut lines = Vec::new();
                match value {
                    Some(value) => {
                        let frag = self.expr(value, level);
                        lines.extend(frag.prelude);
                        lines.push(format!("{pad}return {}", frag.code));
                    }
                    None => lines.push(format!("{pad}return")),
                }
                lines
            }
            IrStmt::For {
                var,
                ty,
                iter,
                body,
                ..
            } => {
                let saved_vars = self.vars.clone();
                let frag = self.expr(iter, level);
                let mut lines = frag.prelude;
                self.vars.insert(var.clone(), ty.clone());
                let local = self.declare(var);
                self.aliases.push(std::collections::HashMap::new());
                if let Some(scope) = self.aliases.last_mut() {
                    scope.insert(var.clone(), local.clone());
                }
                lines.push(format!("{pad}for {local} in {}:", frag.code));
                let retagged = self.with_named_type_metadata(ty, local.clone());
                if retagged != local {
                    lines.push(format!("{}{} = {}", indent(level + 1), local, retagged));
                }
                lines.extend(self.indented_block(body, level + 1, &Tail::Plain));
                self.aliases.pop();
                self.vars = saved_vars;
                lines
            }
            IrStmt::While { cond, body } => {
                let frag = self.expr(cond, level + 1);
                let mut lines = Vec::new();
                if frag.prelude.is_empty() {
                    lines.push(format!("{pad}while {}:", frag.code));
                } else {
                    // The condition may need statements; they belong inside
                    // the loop so it is re-evaluated.
                    lines.push(format!("{pad}while True:"));
                    lines.extend(frag.prelude);
                    lines.push(format!("{}if not ({}):", indent(level + 1), frag.code));
                    lines.push(format!("{}break", indent(level + 2)));
                }
                lines.extend(self.indented_block(body, level + 1, &Tail::Plain));
                lines
            }
            IrStmt::Expr(expr) => match expr {
                IrExpr::If { .. } => self.if_stmt(expr, level, tail),
                IrExpr::Match { .. } => self.match_stmt(expr, level, tail),
                other => {
                    let frag = self.expr(other, level);
                    let mut lines = frag.prelude;
                    match tail {
                        Tail::Plain => lines.push(format!("{pad}{}", frag.code)),
                        Tail::Return => lines.push(format!("{pad}return {}", frag.code)),
                        Tail::Assign(target) => {
                            lines.push(format!("{pad}{target} = {}", frag.code))
                        }
                    }
                    lines
                }
            },
        }
    }

    /// Body lines for a compound statement, with `pass` when empty.
    fn indented_block(&mut self, block: &IrBlock, level: usize, tail: &Tail) -> Vec<String> {
        let lines = self.block_lines(block, level, tail);
        if lines.is_empty() {
            vec![format!("{}pass", indent(level))]
        } else {
            lines
        }
    }

    fn if_stmt(&mut self, expr: &IrExpr, level: usize, tail: &Tail) -> Vec<String> {
        let IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } = expr
        else {
            unreachable!("if_stmt expects `if`")
        };
        let cond_frag = self.expr(cond, level);
        let mut lines = cond_frag.prelude;
        lines.push(format!("{}if {}:", indent(level), cond_frag.code));
        lines.extend(self.indented_block(then_block, level + 1, tail));

        let mut depth = level;
        let mut current = else_branch;
        loop {
            let pad = indent(depth);
            match current {
                None => break,
                Some(IrElse::Block(block)) => {
                    lines.push(format!("{pad}else:"));
                    lines.extend(self.indented_block(block, depth + 1, tail));
                    break;
                }
                Some(IrElse::If(nested)) => {
                    if let IrExpr::If {
                        cond,
                        then_block,
                        else_branch,
                        ..
                    } = nested.as_ref()
                    {
                        let cond_frag = self.expr(cond, depth + 1);
                        if cond_frag.prelude.is_empty() {
                            lines.push(format!("{pad}elif {}:", cond_frag.code));
                        } else {
                            // Statements cannot sit between `else:` and `if`;
                            // open the else suite and nest the if in it.
                            lines.push(format!("{pad}else:"));
                            lines.extend(cond_frag.prelude);
                            depth += 1;
                            lines.push(format!("{}if {}:", indent(depth), cond_frag.code));
                        }
                        lines.extend(self.indented_block(then_block, depth + 1, tail));
                        current = else_branch;
                    } else {
                        break;
                    }
                }
            }
        }
        lines
    }

    fn match_stmt(&mut self, expr: &IrExpr, level: usize, tail: &Tail) -> Vec<String> {
        let IrExpr::Match {
            scrutinee, arms, ..
        } = expr
        else {
            unreachable!("match_stmt expects a `match`")
        };
        let pad = indent(level);
        if !arms.is_empty()
            && arms
                .iter()
                .all(|arm| arm.guard.is_none() && arm.pattern.is_simple_arm())
        {
            let scrutinee_frag = self.expr(scrutinee, level);
            let binding = self.temp("match");
            let mut lines = scrutinee_frag.prelude;
            lines.push(format!("{pad}{binding} = {}", scrutinee_frag.code));

            let mut opened = false;
            for (arm_index, arm) in arms.iter().enumerate() {
                let last = arm_index + 1 == arms.len();
                let irrefutable = matches!(
                    &arm.pattern,
                    IrPattern::Binding { .. } | IrPattern::Wildcard
                );
                let saved_vars = self.vars.clone();
                for (name, ty) in pattern_bindings(&arm.pattern) {
                    self.vars.insert(name, ty);
                }
                let mut scope = std::collections::HashMap::new();
                for (name, _) in pattern_bindings(&arm.pattern) {
                    scope.insert(name.clone(), self.declare(&name));
                }

                let use_else = irrefutable || last;
                let body_level = if use_else && !opened {
                    level
                } else {
                    level + 1
                };

                self.aliases.push(scope.clone());
                let mut core = self.block_lines(&arm.body, body_level, tail);
                self.aliases.pop();
                if core.is_empty() {
                    core.push(format!("{}pass", indent(body_level)));
                }

                let inner = match &arm.pattern {
                    IrPattern::Variant { args, .. } => {
                        let mut inner = core;
                        for index in (0..args.len()).rev() {
                            inner = self.pattern_block(
                                &args[index],
                                &format!("{binding}.values[{index}]"),
                                body_level,
                                &scope,
                                inner,
                            );
                        }
                        inner
                    }
                    other => self.pattern_block(other, &binding, body_level, &scope, core),
                };

                if use_else {
                    if opened {
                        lines.push(format!("{pad}else:"));
                    }
                    lines.extend(inner);
                } else {
                    let IrPattern::Variant { variant, .. } = &arm.pattern else {
                        unreachable!("non-irrefutable simple arm must be a variant")
                    };
                    let keyword = if opened { "elif" } else { "if" };
                    lines.push(format!(
                        "{pad}{keyword} {binding}.tag == {}:",
                        quote(variant)
                    ));
                    lines.extend(inner);
                    opened = true;
                }

                self.vars = saved_vars;
                if irrefutable {
                    break;
                }
            }
            return lines;
        }

        let scrutinee_frag = self.expr(scrutinee, level);
        let binding = self.temp("match");
        let done = self.temp("matched");
        let mut lines = scrutinee_frag.prelude;
        lines.push(format!("{pad}{binding} = {}", scrutinee_frag.code));
        // Nested patterns need a "keep trying the next arm" flag: `elif` cannot
        // fall through when an inner pattern fails.
        lines.push(format!("{pad}{done} = False"));

        let mut catch_all = false;
        for arm in arms {
            let saved_vars = self.vars.clone();
            for (name, ty) in pattern_bindings(&arm.pattern) {
                self.vars.insert(name, ty);
            }
            // Variant arms add one `if` per payload level that `args` does not
            // count; a struct arm's depth is already the nesting inside it.
            let depth = match &arm.pattern {
                IrPattern::Variant { args, .. } => args.iter().map(pattern_depth).sum::<usize>(),
                other => pattern_depth(other),
            };
            let guard_level = level + 1 + depth;
            let body_level = guard_level + usize::from(arm.guard.is_some());
            match &arm.pattern {
                IrPattern::Variant { variant, args, .. } => {
                    lines.push(format!(
                        "{pad}if not {done} and {binding}.tag == {}:",
                        quote(variant)
                    ));
                    let mut scope = std::collections::HashMap::new();
                    for (name, _) in pattern_bindings(&arm.pattern) {
                        scope.insert(name.clone(), self.declare(&name));
                    }
                    self.aliases.push(scope.clone());
                    let guard_frag = arm
                        .guard
                        .as_ref()
                        .map(|guard| self.expr(guard, guard_level));
                    let mut core = self.block_lines(&arm.body, body_level, tail);
                    self.aliases.pop();
                    if core.is_empty() {
                        core.push(format!("{}pass", indent(body_level)));
                    }
                    core.push(format!("{}{} = True", indent(body_level), done));
                    if let Some(frag) = guard_frag {
                        let mut wrapped = frag.prelude;
                        wrapped.push(format!("{}if {}:", indent(guard_level), frag.code));
                        wrapped.extend(core);
                        core = wrapped;
                    }
                    let mut inner = core;
                    // A pattern nests inside the ones written before it, so a
                    // later argument sits deeper by the depth of everything to
                    // its left.
                    let depths: Vec<usize> = args.iter().map(pattern_depth).collect();
                    let mut before: usize = depths.iter().sum();
                    for index in (0..args.len()).rev() {
                        before -= depths[index];
                        inner = self.pattern_block(
                            &args[index],
                            &format!("{binding}.values[{index}]"),
                            level + 1 + before,
                            &scope,
                            inner,
                        );
                    }
                    lines.extend(inner);
                }
                IrPattern::Struct { fields, .. } => {
                    catch_all = arm.guard.is_none()
                        && fields.iter().all(|(_, _, pattern)| irrefutable(pattern));
                    lines.push(format!("{pad}if not {done}:"));
                    let mut scope = std::collections::HashMap::new();
                    for (name, _) in pattern_bindings(&arm.pattern) {
                        scope.insert(name.clone(), self.declare(&name));
                    }
                    // A field pattern can nest a variant, which adds an `if`
                    // level; the body must sit inside all of them.
                    let guard_level = level + 1 + depth;
                    let body_level = guard_level + usize::from(arm.guard.is_some());
                    self.aliases.push(scope.clone());
                    let guard_frag = arm
                        .guard
                        .as_ref()
                        .map(|guard| self.expr(guard, guard_level));
                    let mut core = self.block_lines(&arm.body, body_level, tail);
                    self.aliases.pop();
                    if core.is_empty() {
                        core.push(format!("{}pass", indent(body_level)));
                    }
                    core.push(format!("{}{} = True", indent(body_level), done));
                    if let Some(frag) = guard_frag {
                        let mut wrapped = frag.prelude;
                        wrapped.push(format!("{}if {}:", indent(guard_level), frag.code));
                        wrapped.extend(core);
                        core = wrapped;
                    }
                    let mut inner = core;
                    let depths: Vec<usize> = fields
                        .iter()
                        .map(|(_, _, pattern)| pattern_depth(pattern))
                        .collect();
                    let mut before: usize = depths.iter().sum();
                    for (index, (name, _, pattern)) in fields.iter().enumerate().rev() {
                        before -= depths[index];
                        inner = self.pattern_block(
                            pattern,
                            &format!("{binding}.{}", field_member(name)),
                            level + 1 + before,
                            &scope,
                            inner,
                        );
                    }
                    lines.extend(inner);
                }
                IrPattern::Literal { value: lit, ty } => {
                    let lit_frag = self.expr(lit, level);
                    let equal = if matches!(
                        ty,
                        Ty::Int
                            | Ty::Fixed(_)
                            | Ty::Bool
                            | Ty::Str
                            | Ty::Text(_)
                            | Ty::DecimalFixed { .. }
                            | Ty::JsonNumber
                    ) {
                        format!("{binding} == {}", lit_frag.code)
                    } else {
                        format!("_lt.eq({binding}, {})", lit_frag.code)
                    };
                    lines.push(format!("{pad}if not {done} and {equal}:"));
                    lines.extend(
                        lit_frag
                            .prelude
                            .into_iter()
                            .map(|line| format!("{}{line}", indent(level + 1))),
                    );
                    if let Some(guard) = &arm.guard {
                        let frag = self.expr(guard, level + 1);
                        lines.extend(frag.prelude);
                        lines.push(format!("{}if {}:", indent(level + 1), frag.code));
                        lines.extend(self.indented_block(&arm.body, level + 2, tail));
                        lines.push(format!("{}{} = True", indent(level + 2), done));
                    } else {
                        lines.extend(self.indented_block(&arm.body, level + 1, tail));
                        lines.push(format!("{}{} = True", indent(level + 1), done));
                    }
                }
                IrPattern::Binding { name, ty } => {
                    catch_all = arm.guard.is_none();
                    let declared = self.type_ref(ty);
                    lines.push(format!("{pad}if not {done}:"));
                    let local = self.declare(name);
                    let mut scope = std::collections::HashMap::new();
                    scope.insert(name.clone(), local.clone());
                    let bound = self.with_named_type_metadata(ty, binding.to_string());
                    let bind = format!("{}{}: {} = {bound}", indent(level + 1), local, declared);
                    if let Some(guard) = &arm.guard {
                        lines.push(bind);
                        self.aliases.push(scope);
                        let frag = self.expr(guard, level + 1);
                        let body = self.block_lines(&arm.body, level + 2, tail);
                        self.aliases.pop();
                        lines.extend(frag.prelude);
                        lines.push(format!("{}if {}:", indent(level + 1), frag.code));
                        lines.extend(body);
                        lines.push(format!("{}{} = True", indent(level + 2), done));
                    } else {
                        lines.push(bind);
                        self.aliases.push(scope);
                        lines.extend(self.block_lines(&arm.body, level + 1, tail));
                        self.aliases.pop();
                        lines.push(format!("{}{} = True", indent(level + 1), done));
                    }
                }
                IrPattern::Wildcard => {
                    catch_all = arm.guard.is_none();
                    lines.push(format!("{pad}if not {done}:"));
                    if let Some(guard) = &arm.guard {
                        let frag = self.expr(guard, level + 1);
                        lines.extend(frag.prelude);
                        lines.push(format!("{}if {}:", indent(level + 1), frag.code));
                        lines.extend(self.indented_block(&arm.body, level + 2, tail));
                        lines.push(format!("{}{} = True", indent(level + 2), done));
                    } else {
                        lines.extend(self.indented_block(&arm.body, level + 1, tail));
                        lines.push(format!("{}{} = True", indent(level + 1), done));
                    }
                }
            }
            self.vars = saved_vars;
        }

        if !catch_all {
            lines.push(format!("{pad}if not {done}:"));
            lines.push(format!(
                "{}raise AssertionError(\"unreachable\")",
                indent(level + 1)
            ));
        }
        if matches!(tail, Tail::Return) {
            // Every arm returned, so this is unreachable; it is here only so the
            // checker sees a terminating statement.
            lines.push(format!("{pad}raise AssertionError(\"unreachable\")"));
        }

        lines
    }

    /// Lines that bind and run `core` when the nested pattern matches; when it
    /// does not, the arm's flag stays false and the next arm is tried.
    fn pattern_block(
        &mut self,
        pattern: &IrPattern,
        value: &str,
        level: usize,
        scope: &std::collections::HashMap<String, String>,
        core: Vec<String>,
    ) -> Vec<String> {
        let pad = indent(level);
        match pattern {
            IrPattern::Wildcard => core,
            IrPattern::Binding { name, ty } => {
                let declared = self.type_ref(ty);
                let local = scope.get(name).cloned().unwrap_or_else(|| member(name));
                let bound = self.with_named_type_metadata(ty, value.to_string());
                let mut lines = vec![format!("{pad}{local}: {declared} = {bound}")];
                lines.extend(core);
                lines
            }
            IrPattern::Struct { fields, .. } => {
                let depths: Vec<usize> = fields
                    .iter()
                    .map(|(_, _, pattern)| pattern_depth(pattern))
                    .collect();
                let mut inner = core;
                let mut before: usize = depths.iter().sum();
                for (index, (name, _, pattern)) in fields.iter().enumerate().rev() {
                    before -= depths[index];
                    inner = self.pattern_block(
                        pattern,
                        &format!("{value}.{}", field_member(name)),
                        level + before,
                        scope,
                        inner,
                    );
                }
                inner
            }
            IrPattern::Variant { variant, args, .. } => {
                let mut lines = vec![format!("{pad}if {value}.tag == {}:", quote(variant))];
                let depths: Vec<usize> = args.iter().map(pattern_depth).collect();
                let mut inner = core;
                let mut before: usize = depths.iter().sum();
                for index in (0..args.len()).rev() {
                    before -= depths[index];
                    inner = self.pattern_block(
                        &args[index],
                        &format!("{value}.values[{index}]"),
                        level + 1 + before,
                        scope,
                        inner,
                    );
                }
                if inner.is_empty() {
                    lines.push(format!("{}pass", indent(level + 1)));
                }
                lines.extend(inner);
                lines
            }
            IrPattern::Literal { value: lit, ty } => {
                let lit_frag = self.expr(lit, level);
                let equal = if matches!(
                    ty,
                    Ty::Int
                        | Ty::Fixed(_)
                        | Ty::Bool
                        | Ty::Str
                        | Ty::Text(_)
                        | Ty::DecimalFixed { .. }
                        | Ty::JsonNumber
                ) {
                    format!("{value} == {}", lit_frag.code)
                } else {
                    format!("_lt.eq({value}, {})", lit_frag.code)
                };
                let mut lines = vec![format!("{pad}if {equal}:")];
                if core.is_empty() {
                    lines.push(format!("{}pass", indent(level + 1)));
                }
                lines.extend(core);
                lines
            }
        }
    }

    // ---------------------------------------------------------- expressions

    fn expr(&mut self, expr: &IrExpr, level: usize) -> Frag {
        match expr {
            IrExpr::Int(value) => Frag {
                prelude: Vec::new(),
                code: value.to_string(),
            },
            IrExpr::FixedInt { ty, bits } => Frag {
                prelude: Vec::new(),
                code: fixed_value_text(*ty, *bits),
            },
            IrExpr::Decimal(value) => Frag {
                prelude: Vec::new(),
                code: format!("_lt.Decimal({}, {})", value.coef, value.scale),
            },
            IrExpr::DecimalFixed { value, .. } => Frag {
                prelude: Vec::new(),
                code: value.coef.to_string(),
            },
            IrExpr::WrapFnPtr { value, .. } => self.expr(value, level),
            IrExpr::FnRef { module, name, .. } => {
                let local = *module == self.module.id && !self.tests_mode;
                let callee = self.value_target(*module, name);
                let code = if local {
                    callee
                } else {
                    self.use_module(*module);
                    self.qualify(*module, &callee)
                };
                Frag {
                    prelude: Vec::new(),
                    code,
                }
            }
            IrExpr::Str { value, .. } => Frag {
                prelude: Vec::new(),
                code: quote(value),
            },
            IrExpr::Bytes { value, .. } => Frag {
                prelude: Vec::new(),
                code: if value.is_empty() {
                    "b\"\"".to_string()
                } else {
                    let mut text = String::from("b\"");
                    for byte in value {
                        text.push_str(&format!("\\x{byte:02x}"));
                    }
                    text.push('"');
                    text
                },
            },
            IrExpr::Bool(value) => Frag {
                prelude: Vec::new(),
                code: if *value { "True" } else { "False" }.to_string(),
            },
            IrExpr::Var(name) => Frag {
                prelude: Vec::new(),
                code: self.alias(name),
            },
            IrExpr::BindingRef { module, name, ty } => {
                let target = self.binding_name(*module, name);
                let code = if *module == self.module.id && !self.tests_mode {
                    target
                } else {
                    self.use_module(*module);
                    self.qualify(*module, &target)
                };
                let code = self.copy_expr(ty, &code);
                Frag {
                    prelude: Vec::new(),
                    code,
                }
            }
            IrExpr::List { items, ty } => {
                let mut prelude = Vec::new();
                let rendered: Vec<String> = items
                    .iter()
                    .map(|item| {
                        let frag = self.expr(item, level);
                        prelude.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                let tuple = if rendered.len() == 1 {
                    format!("({},)", rendered[0])
                } else {
                    format!("({})", rendered.join(", "))
                };
                let code = if matches!(ty, Ty::Array(_, _)) {
                    tuple
                } else {
                    format!("[{}]", rendered.join(", "))
                };
                Frag { prelude, code }
            }
            IrExpr::Lambda { params, ret, body } => {
                let saved_vars = self.vars.clone();
                let name = self.temp("lambda");
                let saved_declared = std::mem::take(&mut self.declared);
                let mut param_names = Vec::with_capacity(params.len());
                for param in params {
                    self.vars.insert(param.name.clone(), param.ty.clone());
                    param_names.push(self.declare(&param.name));
                }
                let rendered: Vec<String> = params
                    .iter()
                    .zip(&param_names)
                    .map(|(param, local)| format!("{local}: {}", self.annotation(&param.ty)))
                    .collect();
                let any_param = params.iter().any(|param| bare_generic(&param.ty));
                let ret_ty = if any_param {
                    "Any".to_string()
                } else {
                    self.annotation(ret)
                };
                let mut prelude = vec![format!(
                    "{}def {name}({}) -> {ret_ty}:",
                    indent(level),
                    rendered.join(", ")
                )];
                if let IrLambdaBody::Block(block) = body {
                    // A snapshot of an outer binding lives in the enclosing
                    // function; writing it here needs `nonlocal` (Python
                    // otherwise rebinds it as a local of this lambda).
                    let param_sources: Vec<String> =
                        params.iter().map(|param| param.name.clone()).collect();
                    let mut assigned = Vec::new();
                    assigned_names(block, &mut assigned);
                    let mut local = Vec::new();
                    declared_names(block, &mut local);
                    let renames: Vec<String> = assigned
                        .into_iter()
                        .filter(|name| !param_sources.contains(name) && !local.contains(name))
                        .map(|name| self.alias(&name))
                        .collect();
                    if !renames.is_empty() {
                        prelude.push(format!(
                            "{}nonlocal {}",
                            indent(level + 1),
                            renames.join(", ")
                        ));
                    }
                }
                // A parameter shadows any `match` arm binding of the same name;
                // without this scope the body would resolve to the outer name.
                let mut scope = std::collections::HashMap::new();
                for (param, local) in params.iter().zip(&param_names) {
                    scope.insert(param.name.clone(), local.clone());
                }
                self.aliases.push(scope);
                let inner = match body {
                    IrLambdaBody::Expr(expr) => {
                        let frag = self.expr(expr, level + 1);
                        prelude.extend(frag.prelude);
                        vec![format!("{}return {}", indent(level + 1), frag.code)]
                    }
                    IrLambdaBody::Block(block) => self.block_lines(block, level + 1, &Tail::Return),
                };
                self.aliases.pop();
                self.declared = saved_declared;
                self.vars = saved_vars;
                if inner.is_empty() {
                    prelude.push(format!("{}pass", indent(level + 1)));
                }
                prelude.extend(inner);
                Frag {
                    prelude,
                    code: name,
                }
            }
            IrExpr::OrdCmp {
                left,
                right,
                prelude,
                ..
            } => {
                self.use_module(*prelude);
                let left_frag = self.expr(left, level);
                let mut prelude_lines = left_frag.prelude;
                let right_frag = self.expr(right, level);
                prelude_lines.extend(right_frag.prelude);
                let ordering = self.type_target(*prelude, "Ordering");
                let ordering = self.qualify(*prelude, &ordering);
                Frag {
                    prelude: prelude_lines,
                    code: format!(
                        "_lt.ordering(_lt.cmp({}, {}), {ordering}.{}, {ordering}.{}, {ordering}.{})",
                        left_frag.code,
                        right_frag.code,
                        variant_member("Less"),
                        variant_member("Equal"),
                        variant_member("Greater")
                    ),
                }
            }
            IrExpr::CallValue { callee, args, ty } => {
                let callee_frag = self.expr(callee, level);
                let mut prelude = callee_frag.prelude;
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        let frag = self.expr(arg, level);
                        prelude.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                let code = self.with_named_type_metadata(
                    ty,
                    format!("{}({})", callee_frag.code, rendered.join(", ")),
                );
                Frag { prelude, code }
            }
            IrExpr::MapFrom {
                entries,
                prelude,
                ty,
                ..
            } => {
                self.use_module(*prelude);
                let frag = self.expr(entries, level);
                let call = match ty {
                    Ty::Map(key, _) if self.native_key(key) => "_lt.native_map_from",
                    _ => "_lt.map_from",
                };
                Frag {
                    prelude: frag.prelude,
                    code: format!(
                        "{call}({}, lambda entry: entry.key, lambda entry: entry.value)",
                        frag.code
                    ),
                }
            }
            IrExpr::Json {
                parse,
                pretty,
                args,
                prelude,
                ..
            } => {
                let mut prelude_lines = Vec::new();
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        let frag = self.expr(arg, level);
                        prelude_lines.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                let code = if *parse {
                    self.use_module(*prelude);
                    let value = self.type_target(*prelude, "Value");
                    let value_ref = self.qualify(*prelude, &value);
                    format!("_lt.json_parse({}, {value_ref})", rendered.join(", "))
                } else if *pretty {
                    format!("_lt.json_pretty({}, {})", rendered[0], rendered[1])
                } else {
                    format!("_lt.json_stringify({})", rendered.join(", "))
                };
                Frag {
                    prelude: prelude_lines,
                    code,
                }
            }
            IrExpr::DictLit { entries, .. } => {
                let mut prelude = Vec::new();
                let rendered: Vec<String> = entries
                    .iter()
                    .map(|(key, value)| {
                        let key_frag = self.expr(key, level);
                        prelude.extend(key_frag.prelude);
                        let value_frag = self.expr(value, level);
                        prelude.extend(value_frag.prelude);
                        format!("({}, {})", key_frag.code, value_frag.code)
                    })
                    .collect();
                Frag {
                    prelude,
                    code: format!("_lt.dict_of([{}])", rendered.join(", ")),
                }
            }
            IrExpr::EmptyCollection { ty } => {
                let code = match ty {
                    Ty::Bytes => "_lt.bytes_empty()".to_string(),
                    Ty::List(_) => "[]".to_string(),
                    Ty::Dict(_) => "_lt.dict_empty()".to_string(),
                    Ty::Map(key, value) if self.native_key(key) => "{}".to_string(),
                    Ty::Map(key, value) => {
                        let key_ref = self.type_ref(key);
                        let value_ref = self.type_ref(value);
                        format!("_lt.LMap[{key_ref}, {value_ref}](())")
                    }
                    Ty::Set(inner) if self.native_key(inner) => "builtins.set()".to_string(),
                    Ty::Set(inner) => {
                        let inner_ref = self.type_ref(inner);
                        format!("_lt.LSet[{inner_ref}](())")
                    }
                    _ => "[]".to_string(),
                };
                Frag {
                    prelude: Vec::new(),
                    code,
                }
            }
            IrExpr::Field { base, name, ty }
            | IrExpr::Upcast {
                value: base,
                field: name,
                ty,
            } => {
                let frag = self.expr(base, level);
                let code = self.copy_expr(ty, &format!("{}.{}", frag.code, field_member(name)));
                let code = self.with_named_type_metadata(ty, code);
                Frag {
                    prelude: frag.prelude,
                    code,
                }
            }
            IrExpr::StructNew {
                module,
                strukt,
                args,
                ty,
            } => {
                let class_ref = self.struct_ref(*module, strukt);
                let mut prelude = Vec::new();
                let fields: Vec<String> = args
                    .iter()
                    .map(|(name, value)| {
                        let frag = self.expr(value, level);
                        prelude.extend(frag.prelude);
                        format!("{}={}", field_member(name), frag.code)
                    })
                    .collect();
                let mut code = format!("{class_ref}({})", fields.join(", "));
                if let Ty::Named(_, type_args) = ty {
                    let descs = self.struct_field_descs(*module, strukt, type_args);
                    if !descs.is_empty() {
                        let helper = if self.usage_mode {
                            "contract.with_desc"
                        } else {
                            "_lt.with_desc"
                        };
                        code = format!("{helper}({code}, ({},))", descs.join(", "));
                    }
                    if !type_args.is_empty() && !type_args.iter().any(has_unresolved_generic) {
                        let keys: Vec<String> = type_args.iter().map(py_type_key).collect();
                        code = format!("_lt.with_type({code}, [{}])", keys.join(", "));
                    }
                }
                Frag { prelude, code }
            }
            IrExpr::NewVariant {
                target,
                variant,
                args,
                ty,
            } => {
                let mut prelude = Vec::new();
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        let frag = self.expr(arg, level);
                        prelude.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                let module = if self.usage_mode { "contract" } else { "_lt" };
                let (some, none, ok, err) = if self.usage_mode {
                    ("some", "none", "ok", "err")
                } else {
                    ("Some", "None_", "Ok", "Err")
                };
                let kind_desc = self.descriptor(ty);
                let code = match target {
                    VariantRef::Option => {
                        if variant == "Some" {
                            format!("{module}.{some}({}, {kind_desc})", rendered.join(", "))
                        } else {
                            format!("{module}.{none}({kind_desc})")
                        }
                    }
                    VariantRef::Result => {
                        if variant == "Ok" {
                            format!("{module}.{ok}({}, {kind_desc})", rendered.join(", "))
                        } else {
                            format!("{module}.{err}({}, {kind_desc})", rendered.join(", "))
                        }
                    }
                    VariantRef::Enum { module, name } => {
                        let reference = self.variant_ref(*module, name, variant);
                        let base = if rendered.is_empty() {
                            reference
                        } else {
                            format!("{reference}({})", rendered.join(", "))
                        };
                        let typed = if let Ty::Named(_, type_args) = ty {
                            let descs = self.enum_variant_descs(*module, name, variant, type_args);
                            let mut code = if !descs.is_empty() {
                                let helper = if self.usage_mode {
                                    "contract.with_desc"
                                } else {
                                    "_lt.with_desc"
                                };
                                format!("{helper}({base}, ({},))", descs.join(", "))
                            } else {
                                base
                            };
                            if !type_args.is_empty()
                                && (rendered.is_empty()
                                    || !type_args.iter().any(has_unresolved_generic))
                            {
                                let keys: Vec<String> = type_args.iter().map(py_type_key).collect();
                                code = if rendered.is_empty() {
                                    format!("_lt.with_type({code}, [{}], True)", keys.join(", "))
                                } else {
                                    format!("_lt.with_type({code}, [{}])", keys.join(", "))
                                };
                            }
                            code
                        } else {
                            base
                        };
                        typed
                    }
                };
                Frag { prelude, code }
            }
            IrExpr::FnCall {
                module,
                name,
                args,
                ty,
                impl_name,
                ..
            } => {
                let mut prelude = Vec::new();
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        let frag = self.expr(arg, level);
                        prelude.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                let call = if let Some(impl_name) = impl_name {
                    format!("{NATIVE_IMPL_ALIAS}.{impl_name}({})", rendered.join(", "))
                } else {
                    let local = *module == self.module.id && !self.tests_mode;
                    let callee = self.value_target(*module, name);
                    let target = if local {
                        callee
                    } else {
                        self.use_module(*module);
                        self.qualify(*module, &callee)
                    };
                    format!("{target}({})", rendered.join(", "))
                };
                let code = self.with_named_type_metadata(ty, call);
                Frag { prelude, code }
            }
            IrExpr::Builtin {
                kind,
                receiver,
                recv_ty,
                args,
                ty,
            } => {
                let recv = self.expr(receiver, level);
                let mut prelude = recv.prelude;
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        let frag = self.expr(arg, level);
                        prelude.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                let built = self.builtin(*kind, &recv.code, recv_ty, &rendered, ty);
                let code = self.with_named_type_metadata(ty, built);
                Frag { prelude, code }
            }
            IrExpr::Expect { name, args, tys } => {
                let mut prelude = Vec::new();
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        let frag = self.expr(arg, level);
                        prelude.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                if name == "contains" {
                    let hay_ty = tys.first().cloned().unwrap_or(Ty::Error);
                    let pad = indent(level);
                    let hay = self.temp("hay");
                    let needle = self.temp("needle");
                    prelude.push(format!("{pad}{hay} = {}", rendered[0]));
                    prelude.push(format!("{pad}{needle} = {}", rendered[1]));
                    let cond = match &hay_ty {
                        Ty::Text(_) => format!("_lt.utf8_contains({hay}, {needle})"),
                        Ty::List(_) => format!("_lt.list_contains({hay}, {needle})"),
                        Ty::Set(inner) => {
                            if self.native_key(inner) {
                                format!("_lt.set_contains({hay}, {needle})")
                            } else {
                                format!("{hay}.contains({needle})")
                            }
                        }
                        Ty::Map(key, _) => {
                            if self.native_key(key) {
                                format!("_lt.map_contains_key({hay}, {needle})")
                            } else {
                                format!("{hay}.contains_key({needle})")
                            }
                        }
                        Ty::Dict(_) => format!("_lt.dict_contains_key({hay}, {needle})"),
                        _ => "False".to_string(),
                    };
                    return Frag {
                        prelude,
                        code: format!("_lt.expect_contains({cond}, {needle})"),
                    };
                }
                let function = match name.as_str() {
                    "eq" | "equal" => "expect_equal",
                    "not_equal" => "expect_not_equal",
                    "true" => "expect_true",
                    "false" => "expect_false",
                    "some" => "expect_some",
                    "none" => "expect_none",
                    "ok" => "expect_ok",
                    "err" => "expect_err",
                    other => other,
                };
                Frag {
                    prelude,
                    code: format!("_lt.{function}({})", rendered.join(", ")),
                }
            }
            IrExpr::Print { value } => {
                let frag = self.expr(value, level);
                // `print` itself calls `str`, so a value with a native spelling
                // goes in as is; a bool must still render as `true`/`false`.
                let code = match self.expr_ty(value) {
                    Some(Ty::Bool) => {
                        format!("builtins.print(\"true\" if {} else \"false\")", frag.code)
                    }
                    Some(
                        Ty::Int
                        | Ty::Fixed(_)
                        | Ty::Decimal
                        | Ty::DecimalFixed { .. }
                        | Ty::JsonNumber
                        | Ty::Str
                        | Ty::Text(_)
                        | Ty::Named(..)
                        | Ty::Array(..)
                        | Ty::Bytes
                        | Ty::Option(_)
                        | Ty::Result(_, _)
                        | Ty::List(_)
                        | Ty::Set(_)
                        | Ty::Map(_, _)
                        | Ty::Dict(_),
                    ) => {
                        let shown = self.display_expr(value, &frag.code);
                        format!("builtins.print({shown})")
                    }
                    Some(Ty::Unit) | Some(Ty::Fn(..)) | Some(Ty::FnPtr(..))
                    | Some(Ty::Handle(_)) | Some(Ty::Generic(_)) | Some(Ty::Var(_))
                    | Some(Ty::Error) | None => {
                        format!("_lt.print_value({})", frag.code)
                    }
                };
                Frag {
                    prelude: frag.prelude,
                    code,
                }
            }
            IrExpr::ToStr { value, .. } => {
                let frag = self.expr(value, level);
                let shown = self.display_expr(value, &frag.code);
                Frag {
                    prelude: frag.prelude,
                    code: shown,
                }
            }
            IrExpr::Template { parts, exprs, .. } => {
                let mut prelude = Vec::new();
                let mut code = quote(parts.first().map(String::as_str).unwrap_or(""));
                for (index, inner) in exprs.iter().enumerate() {
                    let frag = self.expr(inner, level);
                    prelude.extend(frag.prelude);
                    let shown = self.display_expr(inner, &frag.code);
                    code.push_str(&format!(" + {shown}"));
                    if let Some(part) = parts.get(index + 1) {
                        if !part.is_empty() {
                            code.push_str(&format!(" + {}", quote(part)));
                        }
                    }
                }
                Frag { prelude, code }
            }
            IrExpr::Try {
                value,
                source_ty,
                ty,
            } => {
                let frag = self.expr(value, level);
                let mut prelude = frag.prelude;
                let temp = self.temp("try");
                let pad = indent(level);
                let option = matches!(source_ty, Ty::Option(_));
                let error_tag = if option { "none" } else { "err" };
                prelude.push(format!("{pad}{temp} = {}", frag.code));
                prelude.push(format!("{pad}if {temp}.tag == {}:", quote(error_tag)));
                if option {
                    // The function may return `Opt` of another element type;
                    // `None` carries no value, so return the shared empty one.
                    prelude.push(format!("{}return _lt.None_()", indent(level + 1)));
                } else {
                    prelude.push(format!(
                        "{}return _lt.Err({temp}.values[0])",
                        indent(level + 1)
                    ));
                }
                let code = self.with_named_type_metadata(ty, format!("{temp}.values[0]"));
                Frag { prelude, code }
            }
            IrExpr::If { ty, .. } => {
                if matches!(ty, Ty::Unit) {
                    // An empty branch emits `pass`, so there is no value to
                    // assign; Unit is `None` and needs no temp.
                    return Frag {
                        prelude: self.if_stmt(expr, level, &Tail::Plain),
                        code: "None".to_string(),
                    };
                }
                let target = self.temp("if");
                let pad = indent(level);
                let declared = self.type_ref(ty);
                let mut prelude = vec![format!("{pad}{target}: {declared}")];
                prelude.extend(self.if_stmt(expr, level, &Tail::Assign(target.clone())));
                Frag {
                    prelude,
                    code: target,
                }
            }
            IrExpr::Match { ty, .. } => {
                if matches!(ty, Ty::Unit) {
                    return Frag {
                        prelude: self.match_stmt(expr, level, &Tail::Plain),
                        code: "None".to_string(),
                    };
                }
                let target = self.temp("match");
                let pad = indent(level);
                let declared = self.type_ref(ty);
                let mut prelude = vec![format!("{pad}{target}: {declared}")];
                prelude.extend(self.match_stmt(expr, level, &Tail::Assign(target.clone())));
                Frag {
                    prelude,
                    code: target,
                }
            }
            IrExpr::Bin { op, lhs, rhs, ty } => {
                // Comparisons report a Bool result; the scalar rule depends on
                // the operand type.
                let operand_ty = self.expr_ty(lhs);
                if matches!(op, BinOp::And | BinOp::Or) {
                    let left = self.expr(lhs, level);
                    let right = self.expr(rhs, level + 1);
                    if right.prelude.is_empty() {
                        let mut prelude = left.prelude;
                        prelude.extend(right.prelude);
                        let code =
                            self.binary(*op, &left.code, &right.code, ty, operand_ty.as_ref());
                        return Frag { prelude, code };
                    }
                    let is_and = matches!(op, BinOp::And);
                    let temp = self.temp(if is_and { "and" } else { "or" });
                    let pad = indent(level);
                    let inner = indent(level + 1);
                    let mut prelude = left.prelude;
                    if is_and {
                        prelude.push(format!("{pad}{temp} = False"));
                        prelude.push(format!("{pad}if {}:", left.code));
                    } else {
                        prelude.push(format!("{pad}{temp} = {}", left.code));
                        prelude.push(format!("{pad}if not {temp}:"));
                    }
                    prelude.extend(right.prelude);
                    prelude.push(format!("{inner}{temp} = {}", right.code));
                    return Frag {
                        prelude,
                        code: temp,
                    };
                }
                let left = self.expr(lhs, level);
                let right = self.expr(rhs, level);
                let mut prelude = left.prelude;
                prelude.extend(right.prelude);
                let code = self.binary(*op, &left.code, &right.code, ty, operand_ty.as_ref());
                Frag { prelude, code }
            }
            IrExpr::Un { op, value, ty } => {
                // A negative Int literal is folded at compile time.
                if matches!(op, UnOp::Neg) && matches!(ty, Ty::Int) {
                    if let IrExpr::Int(literal) = value.as_ref() {
                        return Frag {
                            prelude: Vec::new(),
                            code: literal.wrapping_neg().to_string(),
                        };
                    }
                }
                let frag = self.expr(value, level);
                let code = match (op, ty) {
                    (UnOp::Not, _) => format!("(not ({}))", frag.code),
                    (UnOp::Neg, Ty::Int) => format!("_lt.ineg({})", frag.code),
                    (UnOp::Neg, _) => format!("(-{})", frag.code),
                };
                Frag {
                    prelude: frag.prelude,
                    code,
                }
            }
        }
    }

    fn binary(
        &mut self,
        op: BinOp,
        left: &str,
        right: &str,
        ty: &Ty,
        operand: Option<&Ty>,
    ) -> String {
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                let symbol = match op {
                    BinOp::Add => "+",
                    BinOp::Sub => "-",
                    BinOp::Mul => "*",
                    BinOp::Div => "/",
                    _ => "%",
                };
                if matches!(ty, Ty::Int) {
                    let function = match op {
                        BinOp::Add => "iadd",
                        BinOp::Sub => "isub",
                        BinOp::Mul => "imul",
                        BinOp::Div => "idiv",
                        _ => "irem",
                    };
                    format!("_lt.{function}({left}, {right})")
                } else {
                    format!("({left} {symbol} {right})")
                }
            }
            // A scalar compares natively; only a record/container needs the
            // structural `eq`.
            BinOp::Eq
                if matches!(
                    operand,
                    Some(
                        Ty::Int
                            | Ty::Fixed(_)
                            | Ty::Bool
                            | Ty::Str
                            | Ty::Text(_)
                            | Ty::DecimalFixed { .. }
                            | Ty::JsonNumber
                    )
                ) =>
            {
                format!("({left} == {right})")
            }
            BinOp::Ne
                if matches!(
                    operand,
                    Some(
                        Ty::Int
                            | Ty::Fixed(_)
                            | Ty::Bool
                            | Ty::Str
                            | Ty::Text(_)
                            | Ty::DecimalFixed { .. }
                            | Ty::JsonNumber
                    )
                ) =>
            {
                format!("({left} != {right})")
            }
            BinOp::Eq => format!("_lt.eq({left}, {right})"),
            BinOp::Ne => format!("(not _lt.eq({left}, {right}))"),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let symbol = match op {
                    BinOp::Lt => "<",
                    BinOp::Le => "<=",
                    BinOp::Gt => ">",
                    _ => ">=",
                };
                if matches!(
                    operand,
                    Some(
                        Ty::Int
                            | Ty::Fixed(_)
                            | Ty::Bool
                            | Ty::Str
                            | Ty::Text(_)
                            | Ty::Bytes
                            | Ty::DecimalFixed { .. }
                            | Ty::JsonNumber
                    )
                ) {
                    format!("({left} {symbol} {right})")
                } else {
                    format!("(_lt.cmp({left}, {right}) {symbol} 0)")
                }
            }
            BinOp::And => format!("({left} and {right})"),
            BinOp::Or => format!("({left} or {right})"),
        }
    }

    fn builtin(
        &mut self,
        kind: Builtin,
        recv: &str,
        recv_ty: &Ty,
        args: &[String],
        result_ty: &Ty,
    ) -> String {
        let map_native = match recv_ty {
            Ty::Map(key, _) => self.native_key(key),
            _ => false,
        };
        let set_native = match recv_ty {
            Ty::Set(inner) => self.native_key(inner),
            _ => false,
        };
        let utf8_receiver = matches!(recv_ty, Ty::Text(_));
        match kind {
            Builtin::FixedAdd(k) => format!(
                "_lt.fixed_add({recv}, {}, {})",
                args.join(", "),
                fixed_meta(k)
            ),
            Builtin::FixedSub(k) => format!(
                "_lt.fixed_sub({recv}, {}, {})",
                args.join(", "),
                fixed_meta(k)
            ),
            Builtin::FixedMul(k) => format!(
                "_lt.fixed_mul({recv}, {}, {})",
                args.join(", "),
                fixed_meta(k)
            ),
            Builtin::FixedDiv(k) => format!(
                "_lt.fixed_div({recv}, {}, {})",
                args.join(", "),
                fixed_meta(k)
            ),
            Builtin::FixedRem(k) => format!(
                "_lt.fixed_rem({recv}, {}, {})",
                args.join(", "),
                fixed_meta(k)
            ),
            Builtin::FixedNeg(k) => format!("_lt.fixed_neg({recv}, {})", fixed_meta(k)),
            Builtin::FixedBitAnd(k) => format!(
                "_lt.fixed_bit_and({recv}, {}, {})",
                args.join(", "),
                fixed_meta(k)
            ),
            Builtin::FixedBitOr(k) => format!(
                "_lt.fixed_bit_or({recv}, {}, {})",
                args.join(", "),
                fixed_meta(k)
            ),
            Builtin::FixedBitXor(k) => format!(
                "_lt.fixed_bit_xor({recv}, {}, {})",
                args.join(", "),
                fixed_meta(k)
            ),
            Builtin::FixedBitNot(k) => format!("_lt.fixed_bit_not({recv}, {})", fixed_meta(k)),
            Builtin::FixedShl(k) => format!(
                "_lt.fixed_shl({recv}, {}, {})",
                args.join(", "),
                fixed_meta(k)
            ),
            Builtin::FixedShr(k) => format!(
                "_lt.fixed_shr({recv}, {}, {})",
                args.join(", "),
                fixed_meta(k)
            ),
            Builtin::FixedTo { from, to } => format!(
                "_lt.fixed_to({recv}, {}, {}, {}, {})",
                from.bits(),
                py_bool(from.signed()),
                to.bits(),
                py_bool(to.signed())
            ),
            Builtin::FixedTryTo { from, to } => format!(
                "_lt.fixed_try_to({recv}, {}, {}, {}, {})",
                from.bits(),
                py_bool(from.signed()),
                to.bits(),
                py_bool(to.signed())
            ),
            Builtin::BytesGetEndian {
                bits,
                signed,
                little,
            } => format!(
                "_lt.bytes_get_int({recv}, {}, {}, {}, {})",
                args.join(", "),
                bits,
                py_bool(signed),
                py_bool(little)
            ),
            Builtin::BytesPutEndian {
                bits,
                signed,
                little,
            } => format!(
                "_lt.bytes_put_int({recv}, {}, {}, {}, {})",
                args.join(", "),
                bits,
                py_bool(signed),
                py_bool(little)
            ),
            Builtin::BytesFromStr => format!("_lt.bytes_from_str({recv})"),
            Builtin::BytesToStr => format!("_lt.bytes_to_str({recv})"),
            Builtin::BytesLen => format!("_lt.bytes_len({recv})"),
            Builtin::BytesGet => format!("_lt.bytes_get({recv}, {})", args.join(", ")),
            Builtin::BytesSlice => format!("_lt.bytes_slice({recv}, {})", args.join(", ")),
            Builtin::BytesConcat => format!("_lt.bytes_concat({recv}, {})", args.join(", ")),
            Builtin::TextLen => format!(
                "_lt.text_len(\"{}\", {recv})",
                py_text_kind_from_ty(recv_ty)
            ),
            Builtin::TextSlice => format!(
                "_lt.text_slice(\"{}\", {recv}, {})",
                py_text_kind_from_ty(recv_ty),
                args.join(", ")
            ),
            Builtin::TextGet => format!(
                "_lt.text_get(\"{}\", {recv}, {})",
                py_text_kind_from_ty(recv_ty),
                args.join(", ")
            ),
            Builtin::TextChars => format!(
                "_lt.text_chars(\"{}\", {recv})",
                py_text_kind_from_ty(recv_ty)
            ),
            Builtin::TextIndex => format!(
                "_lt.text_index(\"{}\", {recv}, {})",
                py_text_kind_from_ty(recv_ty),
                args.join(", ")
            ),
            Builtin::TextConvert { from, to } => format!(
                "_lt.text_convert(\"{}\", \"{}\", {recv})",
                py_text_kind(from),
                py_text_kind(to)
            ),
            Builtin::TextToBytes {
                from,
                endian,
                optional,
            } => {
                let function = if optional {
                    "text_to_bytes_option"
                } else {
                    "text_to_bytes"
                };
                format!(
                    "_lt.{function}(\"{}\", \"{}\", {recv})",
                    py_text_kind(from),
                    py_endian_name(endian)
                )
            }
            Builtin::BytesToText { to, endian } => format!(
                "_lt.bytes_to_text(\"{}\", \"{}\", {recv})",
                py_text_kind(to),
                py_endian_name(endian)
            ),
            Builtin::LegacyStrToUtf8 | Builtin::Utf8ToLegacyStr => format!("({recv})"),
            Builtin::StrLen => {
                if utf8_receiver {
                    format!("_lt.utf8_len({recv})")
                } else {
                    format!("_lt.str_len({recv})")
                }
            }
            Builtin::StrChar => {
                if utf8_receiver {
                    format!("_lt.text_index(\"utf8\", {recv}, {})", args.join(", "))
                } else {
                    format!("_lt.str_char({recv}, {})", args.join(", "))
                }
            }
            Builtin::SetItems => {
                if set_native {
                    format!("_lt.set_items({recv})")
                } else {
                    let list = self.primitive("list");
                    format!("{list}({recv}.items)")
                }
            }
            Builtin::StrTrim => {
                if utf8_receiver {
                    format!("_lt.utf8_trim({recv})")
                } else {
                    format!("{recv}.strip()")
                }
            }
            Builtin::StrTrimIndent => {
                if utf8_receiver {
                    format!("_lt.utf8_trim_indent({recv})")
                } else {
                    format!("_lt.str_trim_indent({recv})")
                }
            }
            Builtin::StrLower => {
                if utf8_receiver {
                    format!("_lt.utf8_lower({recv})")
                } else {
                    format!("{recv}.lower()")
                }
            }
            Builtin::StrUpper => {
                if utf8_receiver {
                    format!("_lt.utf8_upper({recv})")
                } else {
                    format!("{recv}.upper()")
                }
            }
            Builtin::StrSplit => {
                if utf8_receiver {
                    format!("_lt.utf8_split({recv}, {})", args.join(", "))
                } else {
                    format!("_lt.str_split({recv}, {})", args.join(", "))
                }
            }
            Builtin::StrStartsWith => {
                if utf8_receiver {
                    format!("_lt.utf8_starts_with({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.startswith({})", args.join(", "))
                }
            }
            Builtin::StrEndsWith => {
                if utf8_receiver {
                    format!("_lt.utf8_ends_with({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.endswith({})", args.join(", "))
                }
            }
            Builtin::StrContains => {
                if utf8_receiver {
                    format!("_lt.utf8_contains({recv}, {})", args.join(", "))
                } else {
                    format!("({} in {recv})", args.join(", "))
                }
            }
            Builtin::StrReplace => {
                if utf8_receiver {
                    format!("_lt.utf8_replace({recv}, {})", args.join(", "))
                } else {
                    format!("_lt.str_replace({recv}, {})", args.join(", "))
                }
            }
            Builtin::StrSlice => {
                if utf8_receiver {
                    format!("_lt.utf8_slice({recv}, {})", args.join(", "))
                } else {
                    format!("_lt.str_slice({recv}, {})", args.join(", "))
                }
            }
            Builtin::StrChars => {
                if utf8_receiver {
                    format!("_lt.utf8_chars({recv})")
                } else {
                    format!("_lt.str_chars({recv})")
                }
            }
            Builtin::StrParseInt => {
                if utf8_receiver {
                    format!("_lt.utf8_parse_int({recv})")
                } else {
                    format!("_lt.str_parse_int({recv})")
                }
            }
            Builtin::StrParseDecimal => {
                if utf8_receiver {
                    if let Ty::Option(inner) = result_ty {
                        if let Ty::DecimalFixed { scale, width } = inner.as_ref() {
                            return format!(
                                "_lt.decimal_fixed_parse({recv}, {scale}, {})",
                                width.bits()
                            );
                        }
                    }
                }
                format!("_lt.decimal_parse({recv})")
            }
            Builtin::StrParseBool => format!("_lt.utf8_parse_bool({recv})"),
            Builtin::StrParseFixed(kind) => format!(
                "_lt.utf8_parse_fixed({recv}, {}, {})",
                kind.bits(),
                if kind.signed() { "True" } else { "False" }
            ),
            Builtin::HexEncode => format!("_lt.hex_encode({recv})"),
            Builtin::HexDecode => format!("_lt.hex_decode({recv})"),
            Builtin::Base64Encode => format!("_lt.base64_encode({recv})"),
            Builtin::Base64Decode => format!("_lt.base64_decode({recv})"),
            Builtin::StrByteLen => format!("_lt.utf8_byte_len({recv})"),
            Builtin::StrUtf16Len => format!("_lt.utf8_utf16_len({recv})"),
            Builtin::StrFind => format!("_lt.utf8_find({recv}, {})", args.join(", ")),
            Builtin::StrLines => format!("_lt.utf8_lines({recv})"),
            Builtin::StrRepeat => format!("_lt.utf8_repeat({recv}, {})", args.join(", ")),
            Builtin::FixedAbs(k) => format!("_lt.fixed_abs({recv}, {})", fixed_meta(k)),
            Builtin::IntAdd => format!("_lt.int_add({recv}, {})", args.join(", ")),
            Builtin::IntSub => format!("_lt.int_sub({recv}, {})", args.join(", ")),
            Builtin::IntMul => format!("_lt.int_mul({recv}, {})", args.join(", ")),
            Builtin::IntDiv => format!("_lt.int_div({recv}, {})", args.join(", ")),
            Builtin::IntRem => format!("_lt.int_rem({recv}, {})", args.join(", ")),
            Builtin::IntNeg => format!("_lt.int_neg({recv})"),
            Builtin::DecimalFromInt => format!("_lt.decimal_from_int({recv})"),
            Builtin::DecimalToInt => format!("_lt.decimal_to_int({recv})"),
            Builtin::DecimalScale => format!("_lt.decimal_scale({recv})"),
            Builtin::DecimalAdd => format!("_lt.decimal_add({recv}, {})", args.join(", ")),
            Builtin::DecimalSub => format!("_lt.decimal_sub({recv}, {})", args.join(", ")),
            Builtin::DecimalMul => format!("_lt.decimal_mul({recv}, {})", args.join(", ")),
            Builtin::DecimalDiv => format!("_lt.decimal_div({recv}, {})", args.join(", ")),
            Builtin::DecimalRem => format!("_lt.decimal_rem({recv}, {})", args.join(", ")),
            Builtin::DecimalNeg => format!("_lt.decimal_neg({recv})"),
            Builtin::DecimalAbs => format!("_lt.decimal_abs({recv})"),
            Builtin::DecimalRound => format!("_lt.decimal_round({recv}, {})", args.join(", ")),
            Builtin::DecimalAddRound => {
                format!("_lt.decimal_add_round({recv}, {})", args.join(", "))
            }
            Builtin::DecimalSubRound => {
                format!("_lt.decimal_sub_round({recv}, {})", args.join(", "))
            }
            Builtin::DecimalMulRound => {
                format!("_lt.decimal_mul_round({recv}, {})", args.join(", "))
            }
            Builtin::DecimalDivRound => {
                format!("_lt.decimal_div_round({recv}, {})", args.join(", "))
            }
            Builtin::DecimalFixedFromInt { scale, width, .. } => format!(
                "_lt.decimal_fixed_from_int({recv}, {scale}, {})",
                width.bits()
            ),
            Builtin::DecimalFixedFromJsonNumber { scale, width } => {
                format!("_lt.decimal_fixed_parse({recv}, {scale}, {})", width.bits())
            }
            Builtin::DecimalFixedAdd { width, .. } => format!(
                "_lt.decimal_fixed_add({recv}, {}, {})",
                args.first().cloned().unwrap_or_default(),
                width.bits()
            ),
            Builtin::DecimalFixedSub { width, .. } => format!(
                "_lt.decimal_fixed_sub({recv}, {}, {})",
                args.first().cloned().unwrap_or_default(),
                width.bits()
            ),
            Builtin::DecimalFixedMul { width, .. } => format!(
                "_lt.decimal_fixed_mul({recv}, {}, {})",
                args.first().cloned().unwrap_or_default(),
                width.bits()
            ),
            Builtin::DecimalFixedDiv { scale, width } => format!(
                "_lt.decimal_fixed_div({recv}, {}, {scale}, {})",
                args.first().cloned().unwrap_or_default(),
                width.bits()
            ),
            Builtin::DecimalFixedRem { width, .. } => format!(
                "_lt.decimal_fixed_rem({recv}, {}, {})",
                args.first().cloned().unwrap_or_default(),
                width.bits()
            ),
            Builtin::DecimalFixedNeg { width, .. } => {
                format!("_lt.decimal_fixed_neg({recv}, {})", width.bits())
            }
            Builtin::DecimalFixedAbs { width, .. } => {
                format!("_lt.decimal_fixed_abs({recv}, {})", width.bits())
            }
            Builtin::DecimalFixedRound {
                from_scale,
                to_scale,
                to_width,
                ..
            } => format!(
                "_lt.decimal_fixed_round({recv}, {from_scale}, {to_scale}, {}, {})",
                to_width.bits(),
                args.first().cloned().unwrap_or_default()
            ),
            Builtin::DecimalFixedAddRound {
                s1,
                s2,
                to_scale,
                to_width,
                ..
            } => format!(
                "_lt.decimal_fixed_add_round({recv}, {}, {s1}, {s2}, {to_scale}, {}, {})",
                args.first().cloned().unwrap_or_default(),
                to_width.bits(),
                args.get(1).cloned().unwrap_or_default()
            ),
            Builtin::DecimalFixedSubRound {
                s1,
                s2,
                to_scale,
                to_width,
                ..
            } => format!(
                "_lt.decimal_fixed_sub_round({recv}, {}, {s1}, {s2}, {to_scale}, {}, {})",
                args.first().cloned().unwrap_or_default(),
                to_width.bits(),
                args.get(1).cloned().unwrap_or_default()
            ),
            Builtin::DecimalFixedMulRound {
                s1,
                s2,
                to_scale,
                to_width,
                ..
            } => format!(
                "_lt.decimal_fixed_mul_round({recv}, {}, {s1}, {s2}, {to_scale}, {}, {})",
                args.first().cloned().unwrap_or_default(),
                to_width.bits(),
                args.get(1).cloned().unwrap_or_default()
            ),
            Builtin::DecimalFixedDivRound {
                s1,
                s2,
                to_scale,
                to_width,
                ..
            } => format!(
                "_lt.decimal_fixed_div_round({recv}, {}, {s1}, {s2}, {to_scale}, {}, {})",
                args.first().cloned().unwrap_or_default(),
                to_width.bits(),
                args.get(1).cloned().unwrap_or_default()
            ),
            Builtin::JsonNumber => format!("_lt.json_number_parse({recv})"),
            Builtin::ListLen => format!("_lt.list_len({recv})"),
            Builtin::ArrayLen => format!("builtins.len({recv})"),
            Builtin::ArrayGet => format!("_lt.array_get({recv}, {})", args.join(", ")),
            Builtin::ListGet => format!("_lt.list_get({recv}, {})", args.join(", ")),
            Builtin::ListPush => format!("_lt.list_push({recv}, {})", args.join(", ")),
            Builtin::ListPushMut => format!("_lt.list_push_mut({recv}, {})", args.join(", ")),
            Builtin::ListPop => format!("_lt.list_pop({recv})"),
            Builtin::ListMap => format!("_lt.list_map({recv}, {})", args.join(", ")),
            Builtin::ListFilter => format!("_lt.list_filter({recv}, {})", args.join(", ")),
            Builtin::ListFold => format!("_lt.list_fold({recv}, {})", args.join(", ")),
            Builtin::ListAny => format!("_lt.list_any({recv}, {})", args.join(", ")),
            Builtin::ListAll => format!("_lt.list_all({recv}, {})", args.join(", ")),
            Builtin::ListSort => format!("_lt.list_sort({recv})"),
            Builtin::ListSortBy => format!("_lt.list_sort_by({recv}, {})", args.join(", ")),
            Builtin::ListEnumerate => {
                let prelude = self.prelude_id();
                self.use_module(prelude);
                let pair = self.type_target(prelude, "Pair");
                let pair_ref = self.qualify(prelude, &pair);
                let pair_ty = Self::list_pair_ty(result_ty);
                let index = self.temp("i");
                let value = self.temp("v");
                let pair_expr = self.pair_value(&pair_ref, &pair_ty, &index, &value);
                format!("_lt.list_enumerate({recv}, lambda {index}, {value}: {pair_expr})")
            }
            Builtin::ListZip => {
                let prelude = self.prelude_id();
                self.use_module(prelude);
                let pair = self.type_target(prelude, "Pair");
                let pair_ref = self.qualify(prelude, &pair);
                let pair_ty = Self::list_pair_ty(result_ty);
                let first = self.temp("i");
                let second = self.temp("v");
                let pair_expr = self.pair_value(&pair_ref, &pair_ty, &first, &second);
                format!(
                    "_lt.list_zip({recv}, {}, lambda {first}, {second}: {pair_expr})",
                    args.join(", ")
                )
            }
            Builtin::MapEntries | Builtin::DictEntries => {
                let prelude = self.prelude_id();
                self.use_module(prelude);
                let pair = self.type_target(prelude, "Pair");
                let pair_ref = self.qualify(prelude, &pair);
                let pair_ty = Self::list_pair_ty(result_ty);
                let key = self.temp("k");
                let value = self.temp("v");
                let pair_expr = self.pair_value(&pair_ref, &pair_ty, &key, &value);
                if matches!(kind, Builtin::DictEntries) {
                    format!("_lt.dict_entries({recv}, lambda {key}, {value}: {pair_expr})")
                } else if map_native {
                    format!("_lt.map_entries({recv}, lambda {key}, {value}: {pair_expr})")
                } else {
                    format!("{recv}.entries_pairs(lambda {key}, {value}: {pair_expr})")
                }
            }
            Builtin::ListReverse => format!("_lt.list_reverse({recv})"),
            Builtin::ListConcat => format!("_lt.list_concat({recv}, {})", args.join(", ")),
            Builtin::ListSlice => format!("_lt.list_slice({recv}, {})", args.join(", ")),
            Builtin::ListTake => format!("_lt.list_take({recv}, {})", args.join(", ")),
            Builtin::ListDrop => format!("_lt.list_drop({recv}, {})", args.join(", ")),
            Builtin::ListFlatMap => format!("_lt.list_flat_map({recv}, {})", args.join(", ")),
            Builtin::ListUnique => format!("_lt.list_unique({recv})"),
            Builtin::ListMin => format!("_lt.list_min({recv})"),
            Builtin::ListMax => format!("_lt.list_max({recv})"),
            Builtin::ListContains => format!("_lt.list_contains({recv}, {})", args.join(", ")),
            Builtin::ListIndexOf => format!("_lt.list_index_of({recv}, {})", args.join(", ")),
            Builtin::ListJoin => format!("_lt.list_join({recv}, {})", args.join(", ")),
            Builtin::SetLen => {
                if set_native {
                    format!("_lt.set_len({recv})")
                } else {
                    format!("{recv}.len()")
                }
            }
            Builtin::SetInsert => {
                if set_native {
                    format!("_lt.set_insert({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.insert({})", args.join(", "))
                }
            }
            Builtin::SetRemove => {
                if set_native {
                    format!("_lt.set_remove({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.remove({})", args.join(", "))
                }
            }
            Builtin::SetContains => {
                if set_native {
                    format!("_lt.set_contains({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.contains({})", args.join(", "))
                }
            }
            Builtin::SetUnion => {
                if set_native {
                    format!("_lt.set_union({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.union({})", args.join(", "))
                }
            }
            Builtin::SetIntersect => {
                if set_native {
                    format!("_lt.set_intersect({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.intersect({})", args.join(", "))
                }
            }
            Builtin::SetDifference => {
                if set_native {
                    format!("_lt.set_difference({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.difference({})", args.join(", "))
                }
            }
            Builtin::SetIsSubset => {
                if set_native {
                    format!("_lt.set_is_subset({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.is_subset({})", args.join(", "))
                }
            }
            Builtin::SetIsSuperset => {
                if set_native {
                    format!("_lt.set_is_superset({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.is_superset({})", args.join(", "))
                }
            }
            Builtin::SetSymmetricDifference => {
                if set_native {
                    format!("_lt.set_symmetric_difference({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.symmetric_difference({})", args.join(", "))
                }
            }
            Builtin::MapLen => {
                if map_native {
                    format!("_lt.map_len({recv})")
                } else {
                    format!("{recv}.len()")
                }
            }
            Builtin::MapGet => {
                if map_native {
                    format!("_lt.map_get({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.get({})", args.join(", "))
                }
            }
            Builtin::MapInsert => {
                if map_native {
                    format!("_lt.map_insert({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.insert({})", args.join(", "))
                }
            }
            Builtin::MapInsertMut => {
                if map_native {
                    format!("_lt.map_insert_mut({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.insert_mut({})", args.join(", "))
                }
            }
            Builtin::MapRemove => {
                if map_native {
                    format!("_lt.map_remove({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.remove({})", args.join(", "))
                }
            }
            Builtin::MapRemoveMut => {
                if map_native {
                    format!("_lt.map_remove_mut({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.remove_mut({})", args.join(", "))
                }
            }
            Builtin::MapKeys => {
                if map_native {
                    format!("_lt.map_keys({recv})")
                } else {
                    format!("{recv}.keys()")
                }
            }
            Builtin::MapValues => {
                if map_native {
                    format!("_lt.map_values({recv})")
                } else {
                    format!("{recv}.values()")
                }
            }
            Builtin::MapContainsKey => {
                if map_native {
                    format!("_lt.map_contains_key({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.contains_key({})", args.join(", "))
                }
            }
            Builtin::DictLen => format!("_lt.dict_len({recv})"),
            Builtin::DictGet => format!("_lt.dict_get({recv}, {})", args.join(", ")),
            Builtin::DictInsert => format!("_lt.dict_insert({recv}, {})", args.join(", ")),
            Builtin::DictInsertMut => format!("_lt.dict_insert_mut({recv}, {})", args.join(", ")),
            Builtin::DictRemove => format!("_lt.dict_remove({recv}, {})", args.join(", ")),
            Builtin::DictRemoveMut => format!("_lt.dict_remove_mut({recv}, {})", args.join(", ")),
            Builtin::DictKeys => format!("_lt.dict_keys({recv})"),
            Builtin::DictValues => format!("_lt.dict_values({recv})"),
            Builtin::DictContainsKey => {
                format!("_lt.dict_contains_key({recv}, {})", args.join(", "))
            }
            Builtin::OptionIsSome => format!("_lt.opt_is_some({recv})"),
            Builtin::OptionIsNone => format!("_lt.opt_is_none({recv})"),
            Builtin::OptionUnwrapOr => format!("_lt.opt_unwrap_or({recv}, {})", args.join(", ")),
            Builtin::OptionMap => format!("_lt.opt_map({recv}, {})", args.join(", ")),
            Builtin::OptionAndThen => format!("_lt.opt_and_then({recv}, {})", args.join(", ")),
            Builtin::OptionOkOr => format!("_lt.opt_ok_or({recv}, {})", args.join(", ")),
            Builtin::OptionFilter => format!("_lt.opt_filter({recv}, {})", args.join(", ")),
            Builtin::OptionOrElse => format!("_lt.opt_or_else({recv}, {})", args.join(", ")),
            Builtin::ResultIsOk => format!("_lt.res_is_ok({recv})"),
            Builtin::ResultIsErr => format!("_lt.res_is_err({recv})"),
            Builtin::ResultUnwrapOr => format!("_lt.res_unwrap_or({recv}, {})", args.join(", ")),
            Builtin::ResultMap => format!("_lt.res_map({recv}, {})", args.join(", ")),
            Builtin::ResultMapErr => format!("_lt.res_map_err({recv}, {})", args.join(", ")),
            Builtin::ResultAndThen => format!("_lt.res_and_then({recv}, {})", args.join(", ")),
            Builtin::ResultOrElse => format!("_lt.res_or_else({recv}, {})", args.join(", ")),
            Builtin::ResultUnwrapOrElse => {
                format!("_lt.res_unwrap_or_else({recv}, {})", args.join(", "))
            }
        }
    }
}

fn program_prelude(program: &IrProgram) -> ModuleId {
    program
        .modules
        .iter()
        .find(|module| module.is_prelude)
        .map(|module| module.id)
        .unwrap_or(0)
}

fn bare_generic(ty: &Ty) -> bool {
    match ty {
        Ty::Named(_, args) => !args.is_empty(),
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            bare_generic(inner)
        }
        Ty::Map(key, value) | Ty::Result(key, value) => bare_generic(key) || bare_generic(value),
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
            params.iter().any(bare_generic) || bare_generic(ret)
        }
        _ => false,
    }
}

fn has_unresolved_generic(ty: &Ty) -> bool {
    match ty {
        Ty::Generic(_) | Ty::Var(_) => true,
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            has_unresolved_generic(inner)
        }
        Ty::Array(inner, _) => has_unresolved_generic(inner),
        Ty::Map(key, value) | Ty::Result(key, value) => {
            has_unresolved_generic(key) || has_unresolved_generic(value)
        }
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
            params.iter().any(has_unresolved_generic) || has_unresolved_generic(ret)
        }
        Ty::Named(_, args) => args.iter().any(has_unresolved_generic),
        _ => false,
    }
}

fn py_bool(value: bool) -> &'static str {
    if value {
        "True"
    } else {
        "False"
    }
}

fn fixed_meta(kind: FixedInt) -> String {
    format!("{}, {}", kind.bits(), py_bool(kind.signed()))
}

fn fixed_value_text(kind: FixedInt, bits: u128) -> String {
    if kind.signed() {
        kind.to_i128(bits).to_string()
    } else {
        (bits & kind.mask()).to_string()
    }
}
