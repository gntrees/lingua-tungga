//! Go emitter: renders the typed IR as Go 1.22+.

use std::collections::{BTreeSet, HashMap, HashSet};

use lt_hir::types::substitute;
use lt_hir::{fixed_int_for, BoundaryMode, FixedInt, ModuleId, TextType, Ty, TypeName};
use lt_ir::*;

const RESERVED: &[&str] = &[
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "type",
    "var",
];

/// Go's predeclared identifiers: a local with one of these names shadows the
/// builtin the runtime or generated code calls (`len`, `string`, `any`, ...).
const PREDECLARED: &[&str] = &[
    "any",
    "append",
    "bool",
    "byte",
    "cap",
    "clear",
    "close",
    "comparable",
    "complex",
    "complex64",
    "complex128",
    "copy",
    "delete",
    "error",
    "false",
    "float32",
    "float64",
    "imag",
    "int",
    "int8",
    "int16",
    "int32",
    "int64",
    "iota",
    "len",
    "make",
    "max",
    "min",
    "new",
    "nil",
    "panic",
    "print",
    "println",
    "real",
    "recover",
    "rune",
    "string",
    "true",
    "uint",
    "uint8",
    "uint16",
    "uint32",
    "uint64",
    "uintptr",
];
fn escaping_underscores_needed(name: &str) -> bool {
    name.starts_with('_') || name.ends_with('_') || name.contains("__")
}

fn escaped_underscores(name: &str) -> String {
    name.replace('_', "__")
}

pub fn export_name(name: &str) -> String {
    if escaping_underscores_needed(name) {
        return format!("LtEsc_{}", escaped_underscores(name));
    }
    let mut out = String::new();
    let mut upper = true;
    for ch in name.chars() {
        if ch == '_' {
            upper = true;
        } else if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        out.push('X');
    }
    out
}

/// How many nested `if`s a pattern needs (the body sits that much deeper).
fn irrefutable(pattern: &IrPattern) -> bool {
    match pattern {
        IrPattern::Wildcard | IrPattern::Binding { .. } => true,
        IrPattern::Struct { fields, .. } => {
            fields.iter().all(|(_, _, pattern)| irrefutable(pattern))
        }
        IrPattern::Variant { .. } | IrPattern::Literal { .. } => false,
    }
}

fn pattern_depth(pattern: &IrPattern) -> usize {
    match pattern {
        IrPattern::Variant { args, .. } => args.iter().map(pattern_depth).max().unwrap_or(0) + 1,
        IrPattern::Struct { fields, .. } => fields
            .iter()
            .map(|(_, _, pattern)| pattern_depth(pattern))
            .max()
            .unwrap_or(0),
        IrPattern::Literal { .. } | IrPattern::Wildcard | IrPattern::Binding { .. } => 0,
    }
}

/// Names the emitter itself introduces at package scope. A user declaration
/// with one of these names would shadow the runtime import (`lt`) or turn a
/// plain function into Go's special `init`.
const GENERATED: &[&str] = &["init", "lt"];

/// Generated import names: the runtime and `fmt` aliases plus cross-package
/// module aliases `m<id>`. A user declaration with one of these names would
/// shadow the import it uses.
fn is_generated_import_name(name: &str) -> bool {
    name == "fmt"
        || name
            .strip_prefix('m')
            .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|ch| ch.is_ascii_digit()))
}

pub fn local_name(name: &str) -> String {
    // A single leading underscore is already distinguished by the forced
    // uppercase suffix below (`_price` -> `Price_`). Escape only the shapes
    // that otherwise collapse (trailing or repeated underscores).
    if name.ends_with('_') || name.contains("__") {
        return format!("ltEsc_{}", escaped_underscores(name));
    }
    let mut out = String::new();
    let mut upper = false;
    for ch in name.chars() {
        if ch == '_' {
            upper = true;
        } else if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        out.push('_');
    }
    // `_price` becomes `Price`, which would shadow the type of the same name.
    if out.starts_with(|ch: char| ch.is_uppercase()) {
        out.push('_');
    }
    if RESERVED.contains(&out.as_str())
        || PREDECLARED.contains(&out.as_str())
        || GENERATED.contains(&out.as_str())
        || is_generated_import_name(&out)
        || out == "self"
    {
        out.push('_');
    }
    out
}

/// An exported `UPPER_SNAKE_CASE` package binding becomes PascalCase
/// (`MAX_AMOUNT` -> `MaxAmount`, never `MAXAMOUNT`).
pub fn binding_export_name(name: &str) -> String {
    let mut out = String::new();
    let mut upper = true;
    for ch in name.chars() {
        if ch == '_' {
            upper = true;
        } else if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.extend(ch.to_lowercase());
        }
    }
    if out.is_empty() {
        out.push('X');
    }
    if !out.starts_with(|ch: char| ch.is_ascii_uppercase()) {
        out.insert(0, 'X');
    }
    out
}

/// A private `UPPER_SNAKE_CASE` package binding becomes lowerCamelCase
/// (`MAX_AMOUNT` -> `maxAmount`), escaped like any other local name.
pub fn private_binding_name(name: &str) -> String {
    let exported = binding_export_name(name);
    let mut chars = exported.chars();
    let first = chars.next().unwrap_or('X').to_ascii_lowercase();
    let mut out = String::new();
    out.push(first);
    out.push_str(chars.as_str());
    if RESERVED.contains(&out.as_str())
        || PREDECLARED.contains(&out.as_str())
        || GENERATED.contains(&out.as_str())
        || is_generated_import_name(&out)
        || out == "self"
    {
        out.push('_');
    }
    out
}

/// A struct field is exported, but must not collide with the generated
/// comparison/display methods of the same Go type.
pub fn field_name(name: &str) -> String {
    let out = export_name(name);
    match out.as_str() {
        "LtEq" | "LtCmp" | "LtDisplay" | "String" => format!("{out}_"),
        _ => out,
    }
}

pub fn test_name(title: &str) -> String {
    let mut out = String::from("Test");
    let mut upper = true;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            if upper {
                out.extend(ch.to_uppercase());
                upper = false;
            } else {
                out.push(ch);
            }
        } else {
            upper = true;
        }
    }
    if out == "Test" {
        out.push('X');
    }
    out
}

pub(crate) fn package_name(module_name: &str) -> String {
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
    if RESERVED.contains(&out.as_str()) || out == "main" {
        out.push('_');
    }
    // Go reserves the `_test` suffix for external test packages; a real package
    // named `foo_test` collides with its own external tests.
    if out.ends_with("_test") {
        out.push_str("_pkg");
    }
    out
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
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

pub(crate) fn go_text_kind(kind: TextType) -> &'static str {
    match kind {
        TextType::Ascii => "ascii",
        TextType::Utf8 => "utf8",
        TextType::Utf16 => "utf16",
        TextType::Utf32 => "utf32",
    }
}

fn go_text_kind_from_ty(ty: &Ty) -> &'static str {
    match ty {
        Ty::Text(kind) => go_text_kind(*kind),
        _ => "utf8",
    }
}

fn go_endian_name(endian: Option<bool>) -> &'static str {
    match endian {
        Some(true) => "le",
        Some(false) => "be",
        None => "",
    }
}

fn go_text_function_for_name(kind: &str, suffix: &str) -> String {
    let prefix = match kind {
        "ascii" => "Ascii",
        "utf16" => "Utf16",
        "utf32" => "Utf32",
        _ => "Utf8",
    };
    format!("{prefix}{suffix}")
}

fn indent(level: usize) -> String {
    "\t".repeat(level)
}

/// The arm body and guard that a pattern binding is visible in.
struct ArmScope<'a> {
    body: &'a IrBlock,
    guard: Option<&'a IrExpr>,
}

impl ArmScope<'_> {
    fn uses(&self, name: &str) -> bool {
        block_reads_name(self.body, name)
            || self.guard.is_some_and(|guard| expr_reads_name(guard, name))
    }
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
        generated: BTreeSet::new(),
        scopes: Vec::new(),
        ty_scopes: Vec::new(),
        taken: Vec::new(),
        reserved: BTreeSet::new(),
        used: BTreeSet::new(),
        usage_mode: false,
        bridge_names: HashMap::new(),
    };

    for binding in &module.bindings {
        let target = emitter.binding_target(module.id, &binding.name);
        emitter.reserved.insert(target);
    }
    for function in &module.functions {
        let target = emitter.fn_target(module.id, &function.name);
        emitter.reserved.insert(target);
        if function.is_native {
            emitter
                .reserved
                .insert(module.native_fn_impl_name(&function.name));
        }
    }
    for binding in &module.bindings {
        if binding.is_native {
            emitter
                .reserved
                .insert(module.native_binding_impl_name(&binding.name));
        }
    }
    for refine in &module.refines {
        let target = emitter.check_target(module.id, &refine.name, refine.is_export, refine.is_api);
        emitter.reserved.insert(target);
    }
    for strukt in &module.structs {
        if strukt.invariant.is_some() {
            let target =
                emitter.check_target(module.id, &strukt.name, strukt.is_export, strukt.is_api);
            emitter.reserved.insert(target);
        }
    }
    for enumeration in &module.enums {
        if enumeration.invariant.is_some() {
            let target = emitter.check_target(
                module.id,
                &enumeration.name,
                enumeration.is_export,
                enumeration.is_api,
            );
            emitter.reserved.insert(target);
        }
    }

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
    for binding in &module.bindings {
        body.push_str(&emitter.binding_decl(binding));
        body.push('\n');
    }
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
    trim_end(emitter.header(&body))
}

/// Exact target type spelling for a contract item in the context of `module`.
pub fn native_contract_type(program: &IrProgram, module: &IrModule, ty: &Ty) -> String {
    let mut emitter = Emitter {
        program,
        module,
        generated: BTreeSet::new(),
        scopes: Vec::new(),
        ty_scopes: Vec::new(),
        taken: Vec::new(),
        reserved: BTreeSet::new(),
        used: BTreeSet::new(),
        usage_mode: false,
        bridge_names: HashMap::new(),
    };
    emitter.type_ref(ty)
}

pub fn emit_tests(program: &IrProgram, module: &IrModule) -> Option<String> {
    if module.tests.is_empty() {
        return None;
    }

    let mut emitter = Emitter {
        program,
        module,
        generated: BTreeSet::new(),
        scopes: Vec::new(),
        ty_scopes: Vec::new(),
        taken: Vec::new(),
        reserved: BTreeSet::new(),
        used: BTreeSet::new(),
        usage_mode: false,
        bridge_names: HashMap::new(),
    };

    for binding in &module.bindings {
        let target = emitter.binding_target(module.id, &binding.name);
        emitter.reserved.insert(target);
    }
    for function in &module.functions {
        let target = emitter.fn_target(module.id, &function.name);
        emitter.reserved.insert(target);
    }
    // `t *testing.T` is a real parameter in every emitted test function.
    emitter.reserved.insert("t".to_string());

    let mut body = String::new();
    for test in &module.tests {
        emitter.generated.clear();
        body.push_str(&format!(
            "func {}(t *testing.T) {{\n",
            test_name(&test.title)
        ));
        let lines = emitter.block_lines(&test.body, 1, &Tail::Plain);
        if lines.is_empty() {
            body.push_str("\t_ = t\n");
        }
        for line in lines {
            body.push_str(&line);
            body.push('\n');
        }
        body.push_str("}\n\n");
    }

    let mut out = String::new();
    out.push_str("// Generated by Lingua Tungga. Do not edit by hand.\n");
    out.push_str(&format!("package {}\n\n", package_name(&module.name)));
    // gofmt sorts the second import group by path; "testing" stays alone.
    let mut imports: Vec<(String, String)> = Vec::new();
    if mentions_ident(&body, "fmt.") {
        imports.push(("fmt".to_string(), "\t\"fmt\"\n".to_string()));
    }
    if mentions_ident(&body, "lt.") {
        imports.push((
            "linguatungga/lt".to_string(),
            "\tlt \"linguatungga/lt\"\n".to_string(),
        ));
    }
    for id in &emitter.used {
        let path = format!("linguatungga/gen/{}", program.names[*id]);
        imports.push((path.clone(), format!("\tm{} \"{path}\"\n", id)));
    }
    imports.sort_by(|a, b| a.0.cmp(&b.0));
    out.push_str("import (\n");
    out.push_str("\t\"testing\"\n\n");
    for (_, line) in &imports {
        out.push_str(line);
    }
    out.push_str(")\n\n");
    out.push_str(&body);
    Some(trim_end(out))
}

/// Emit a runnable `main` package that calls this module from Go, plus the
/// bridge file that makes private helpers reachable from it.
pub fn emit_usage(program: &IrProgram, module: &IrModule) -> Option<(String, String)> {
    let block = lt_ir::usage_block(module)?;
    // An import alias and a local binding cannot share a name: the binding
    // would shadow the module a later call still uses.
    let mut reserved: BTreeSet<String> = (0..program.modules.len())
        .map(|id| usage_module_alias(program, id))
        .collect();
    reserved.insert("contract".to_string());
    reserved.insert("fmt".to_string());
    reserved.insert("lt".to_string());

    let mut emitter = Emitter {
        program,
        module,
        generated: BTreeSet::new(),
        scopes: Vec::new(),
        ty_scopes: Vec::new(),
        taken: Vec::new(),
        reserved,
        used: BTreeSet::new(),
        usage_mode: true,
        bridge_names: HashMap::new(),
    };
    emitter.bridge_names = emitter.usage_bridge_names();

    // Every test block runs in order inside `main`; `declare` keeps the
    // emitted names unique, so no per-test functions or titles are needed.
    let mut body = String::new();
    for line in emitter.block_lines(&block, 1, &Tail::Plain) {
        body.push_str(&line);
        body.push('\n');
    }

    let mut out = String::new();
    out.push_str("package main\n\n");
    let mut imports: Vec<(String, String)> = Vec::new();
    if mentions_ident(&body, "contract.") {
        imports.push((
            "linguatungga/gen/contract".to_string(),
            "\t\"linguatungga/gen/contract\"\n".to_string(),
        ));
    }
    if mentions_ident(&body, "fmt.") {
        imports.push(("fmt".to_string(), "\t\"fmt\"\n".to_string()));
    }
    if mentions_ident(&body, "lt.") {
        imports.push((
            "linguatungga/lt".to_string(),
            "\tlt \"linguatungga/lt\"\n".to_string(),
        ));
    }
    for id in &emitter.used {
        let path = format!("linguatungga/gen/{}", program.names[*id]);
        let alias = usage_module_alias(program, *id);
        let line = if alias == package_name(&program.names[*id]) {
            format!("\t\"{path}\"\n")
        } else {
            format!("\t{alias} \"{path}\"\n")
        };
        imports.push((path, line));
    }
    imports.sort_by(|a, b| a.0.cmp(&b.0));
    if !imports.is_empty() {
        out.push_str("import (\n");
        for (_, line) in &imports {
            out.push_str(line);
        }
        out.push_str(")\n\n");
    }
    out.push_str("func main() {\n");
    out.push_str(&body);
    out.push_str("}\n");

    // Only bridge private helpers the example actually calls; the rest would
    // leak usage-only scaffolding into the package's public surface.
    emitter
        .bridge_names
        .retain(|_, bridged| body.contains(bridged.as_str()));
    // The bridge lives inside the package it describes: render its own type
    // references unqualified and import other modules by id, not by usage
    // alias.
    emitter.usage_mode = false;
    let bridge = emitter.usage_bridge_file();
    Some((bridge, trim_end(out)))
}

/// Import name a usage example gives one module: the shortest trailing path
/// segment that no other module shares, in Go's lower-case style. Calls then
/// read `export_fn.Lt_ExportFnGreet(...)` instead of `m0.Lt_ExportFnGreet`.
fn usage_module_alias(program: &IrProgram, module: ModuleId) -> String {
    let segments: Vec<&str> = program.names[module].split('/').collect();
    for depth in 1..=segments.len() {
        let candidate = go_alias(&segments[segments.len() - depth..]);
        // `main` is the example's entry point; the runtime, math, `fmt`, and
        // contract imports own their names too.
        let taken = candidate == "main"
            || candidate == "lt"
            || candidate == "fmt"
            || candidate == "contract"
            || program.names.iter().enumerate().any(|(other, name)| {
                if other == module {
                    return false;
                }
                let other_segments: Vec<&str> = name.split('/').collect();
                let start = other_segments.len().saturating_sub(depth);
                go_alias(&other_segments[start..]) == candidate
            });
        if !taken {
            return candidate;
        }
    }
    // Only reachable for two paths `go_alias` maps to one name; the id keeps
    // the import distinct.
    format!("{}{module}", go_alias(&segments))
}

fn go_alias(segments: &[&str]) -> String {
    let raw = segments.join("_");
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
        out.insert(0, 'p');
    }
    if RESERVED.contains(&out.as_str()) {
        out.push('_');
    }
    out
}

struct DispDescriptorState {
    seen: HashMap<TypeName, Vec<(Vec<Ty>, usize)>>,
    next_named: usize,
}

/// Allow one argument-changing instantiation of an active generic type so its
/// own typed payloads (for example `K<List<U8>>`) render correctly, then stop
/// further same-name expansion to keep descriptors bounded.
const MAX_ACTIVE_NAMED_INSTANTIATIONS: usize = 2;

impl DispDescriptorState {
    fn active_index(&self, name: &TypeName, args: &[Ty]) -> Option<usize> {
        self.seen
            .get(name)?
            .iter()
            .find_map(|(active_args, index)| (active_args.as_slice() == args).then_some(*index))
    }

    fn active_count(&self, name: &TypeName) -> usize {
        self.seen.get(name).map_or(0, Vec::len)
    }

    fn enter(&mut self, name: &TypeName, args: &[Ty]) -> usize {
        let index = self.next_named;
        self.next_named += 1;
        self.seen
            .entry(name.clone())
            .or_default()
            .push((args.to_vec(), index));
        index
    }

    fn leave(&mut self, name: &TypeName) {
        if let Some(entries) = self.seen.get_mut(name) {
            entries.pop();
            if entries.is_empty() {
                self.seen.remove(name);
            }
        }
    }
}

/// Readable base word for a generated local. Call sites keep short codes;
/// emitted Go reads like hand-written code.
fn temp_base(prefix: &str) -> &str {
    match prefix {
        "if" => "if_value",
        "k" => "key",
        "match" => "match_value",
        "matched" => "matched",
        "try" => "try_value",
        "v" => "value",
        "and" => "and_value",
        "or" => "or_value",
        other => other,
    }
}

struct Emitter<'a> {
    program: &'a IrProgram,
    module: &'a IrModule,
    /// Generated helper locals used in the current function, so a source
    /// binding declared later never takes the same spelling.
    generated: BTreeSet<String>,
    /// Source binding to emitted name, one map per Go block scope.
    scopes: Vec<HashMap<String, String>>,
    /// Source binding to its type, one map per Go block scope. A usage example
    /// needs it to know which shape a value is written in.
    ty_scopes: Vec<HashMap<String, Ty>>,
    /// Emitted names already bound in each scope. A source name declared again
    /// in the same scope gets a suffix instead of a second `:=`.
    taken: Vec<BTreeSet<String>>,
    /// Names a usage example's imports own; a local binding gets a suffix
    /// instead of shadowing a module the example still calls.
    reserved: BTreeSet<String>,
    used: BTreeSet<ModuleId>,
    /// Rendering the runnable usage example (not package or test output).
    usage_mode: bool,
    /// Private package-level functions/bindings under an exported name so the
    /// generated `usage` program can reach them through the module import.
    bridge_names: HashMap<String, String>,
}

/// A stable label for a module: its package name, plus the module id only when
/// two packages share a name. Helper type names must not depend on build order.
pub fn module_label(program: &IrProgram, module: ModuleId) -> String {
    let package = program.modules[module]
        .name
        .rsplit('/')
        .next()
        .unwrap_or(&program.modules[module].name);
    let base = export_name(package);
    let collisions = program
        .modules
        .iter()
        .filter(|other| export_name(other.name.rsplit('/').next().unwrap_or(&other.name)) == base)
        .count();
    if collisions > 1 {
        format!("{base}{module}")
    } else {
        base
    }
}

impl<'a> Emitter<'a> {
    /// `export` without `api` keeps the symbol reachable from Go but out of
    /// the contract namespace; the manifest never names it.
    fn mangle_export(&self, module: ModuleId, name: &str) -> String {
        format!(
            "Lt_{}{}",
            module_label(self.program, module),
            export_name(name)
        )
    }

    fn struct_info(&self, module: ModuleId, name: &str) -> Option<&IrStruct> {
        self.program.modules[module]
            .structs
            .iter()
            .find(|decl| decl.name == name)
    }

    fn enum_info(&self, module: ModuleId, name: &str) -> Option<&IrEnum> {
        self.program.modules[module]
            .enums
            .iter()
            .find(|decl| decl.name == name)
    }

    /// The runtime-side name of a struct: export name for `api`, mangled for
    /// `export` without `api`, source name otherwise.
    fn struct_target(&self, module: ModuleId, name: &str) -> String {
        match self.struct_info(module, name) {
            Some(decl) if decl.is_api => export_name(name),
            Some(decl) if decl.is_export => self.mangle_export(module, name),
            _ => name.to_string(),
        }
    }

    fn variant_target(&self, module: ModuleId, enum_name: &str, variant: &str) -> String {
        match self.enum_info(module, enum_name) {
            Some(decl) if decl.is_export && !decl.is_api => format!(
                "Lt_{}{}{}",
                module_label(self.program, module),
                export_name(enum_name),
                export_name(variant)
            ),
            _ => export_name(&format!("{enum_name}_{variant}")),
        }
    }

    fn binding_target(&self, module: ModuleId, name: &str) -> String {
        match self.program.modules[module]
            .bindings
            .iter()
            .find(|decl| decl.name == name)
        {
            Some(decl) if decl.is_export => binding_export_name(name),
            _ => {
                if module == self.module.id {
                    if let Some(bridge) = self.bridge_names.get(name) {
                        return bridge.clone();
                    }
                }
                private_binding_name(name)
            }
        }
    }

    /// The Go identifier an LT-internal reference resolves to: api functions
    /// use their runtime implementation, never the public wrapper. A usage
    /// example is outside the package, so it can only call the public wrapper.
    fn fn_target(&self, module: ModuleId, name: &str) -> String {
        let m = &self.program.modules[module];
        if let Some(r) = m
            .refines
            .iter()
            .find(|r| runtime_check_name(&r.name) == name)
        {
            return self.check_target(module, &r.name, r.is_export, r.is_api);
        }
        if let Some(s) = m
            .structs
            .iter()
            .find(|s| s.invariant.is_some() && runtime_check_name(&s.name) == name)
        {
            return self.check_target(module, &s.name, s.is_export, s.is_api);
        }
        if let Some(e) = m
            .enums
            .iter()
            .find(|e| e.invariant.is_some() && runtime_check_name(&e.name) == name)
        {
            return self.check_target(module, &e.name, e.is_export, e.is_api);
        }
        match m.functions.iter().find(|decl| decl.name == name) {
            Some(decl) if decl.is_api => export_name(name),
            Some(decl) if decl.is_export => self.mangle_export(module, name),
            _ => {
                if module == self.module.id {
                    if let Some(bridge) = self.bridge_names.get(name) {
                        return bridge.clone();
                    }
                }
                local_name(name)
            }
        }
    }

    fn check_target(
        &self,
        module: ModuleId,
        type_name: &str,
        is_export: bool,
        is_api: bool,
    ) -> String {
        let raw = runtime_check_name(type_name);
        if is_api {
            export_name(&raw)
        } else if is_export {
            self.mangle_export(module, &raw)
        } else {
            local_name(&raw)
        }
    }
}

impl<'a> Emitter<'a> {
    fn header(&self, body: &str) -> String {
        let mut out = String::new();
        out.push_str("// Generated by Lingua Tungga. Do not edit by hand.\n");
        out.push_str(&format!("package {}\n\n", package_name(&self.module.name)));
        // gofmt sorts a single import block by path.
        let mut imports: Vec<(String, String)> = Vec::new();
        if mentions_ident(body, "fmt.") {
            imports.push(("fmt".to_string(), "\t\"fmt\"\n".to_string()));
        }
        if mentions_ident(body, "lt.") {
            imports.push((
                "linguatungga/lt".to_string(),
                "\tlt \"linguatungga/lt\"\n".to_string(),
            ));
        }
        for id in &self.used {
            let path = format!("linguatungga/gen/{}", self.program.names[*id]);
            imports.push((path.clone(), format!("\tm{} \"{path}\"\n", id)));
        }
        if !imports.is_empty() {
            imports.sort_by(|a, b| a.0.cmp(&b.0));
            out.push_str("import (\n");
            for (_, line) in &imports {
                out.push_str(line);
            }
            out.push_str(")\n\n");
        }
        out.push_str(body);
        out
    }

    fn temp(&mut self, prefix: &str) -> String {
        let base = local_name(temp_base(prefix));
        let mut candidate = base.clone();
        let mut index = 2usize;
        loop {
            let available = !self.reserved.contains(&candidate)
                && !self.generated.contains(&candidate)
                && !self.taken.iter().any(|scope| scope.contains(&candidate));
            if available {
                break;
            }
            candidate = format!("{base}_{index}");
            index += 1;
        }
        self.generated.insert(candidate.clone());
        candidate
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
        self.ty_scopes.push(HashMap::new());
        self.taken.push(BTreeSet::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
        self.ty_scopes.pop();
        self.taken.pop();
    }

    /// The type a source binding was declared with, if it is still in scope.
    fn binding_ty(&self, name: &str) -> Option<Ty> {
        for scope in self.ty_scopes.iter().rev() {
            if let Some(ty) = scope.get(name) {
                return Some(ty.clone());
            }
        }
        None
    }

    /// Record the type a fresh binding was declared with, so a later `match`
    /// can tell which shape its scrutinee is written in.
    fn remember_ty(&mut self, name: &str, ty: &Ty) {
        if let Some(scope) = self.ty_scopes.last_mut() {
            scope.insert(name.to_string(), ty.clone());
        }
    }

    /// Reserve a unique local for `name` in the current block. Reserved names
    /// are package-level targets (and, in a usage example, imported module
    /// aliases); a local must not shadow one, so append `_` until it is free.
    /// Within one scope, a second binding of the same spelling gets `_2`, `_3`,
    /// ...
    fn declare(&mut self, name: &str) -> String {
        let base = local_name(name);
        let reserved = &self.reserved;
        let generated = &self.generated;
        let taken = self
            .taken
            .last_mut()
            .expect("a declaration needs an enclosing scope");
        let mut candidate = base;
        while reserved.contains(&candidate) || generated.contains(&candidate) {
            candidate.push('_');
        }
        if taken.contains(&candidate) {
            let root = candidate.clone();
            let mut index = 2;
            loop {
                candidate = format!("{root}_{index}");
                if !reserved.contains(&candidate)
                    && !generated.contains(&candidate)
                    && !taken.contains(&candidate)
                {
                    break;
                }
                index += 1;
            }
        }
        taken.insert(candidate.clone());
        self.scopes
            .last_mut()
            .expect("a declaration needs an enclosing scope")
            .insert(name.to_string(), candidate.clone());
        candidate
    }

    /// The innermost emitted name for a source binding, falling back to an
    /// escaped conversion for names outside any tracked scope.
    fn resolve(&self, name: &str) -> String {
        for scope in self.scopes.iter().rev() {
            if let Some(mapped) = scope.get(name) {
                return mapped.clone();
            }
        }
        let mut candidate = local_name(name);
        while self.reserved.contains(&candidate) {
            candidate.push('_');
        }
        candidate
    }

    fn use_module(&mut self, module: ModuleId) {
        if module != self.module.id || self.usage_mode {
            self.used.insert(module);
        }
    }

    fn is_local(&self, module: ModuleId) -> bool {
        module == self.module.id && !self.usage_mode
    }

    /// Name the emitted program uses to reach `module`. Package and test output
    /// keep the numeric alias; a usage example names the import after the
    /// module, so a reader sees `export_fn.Lt_ExportFnGreet`.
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

    /// Whether a Go value of `ty` implements `fmt.Stringer` in the test tree,
    /// so `fmt.Println` renders it the way LT display does. A plain or runtime
    /// record does; a native array or a host pointer does not.
    fn has_stringer(&self, ty: &Ty) -> bool {
        matches!(
            ty,
            Ty::Int
                | Ty::Fixed(_)
                | Ty::Bool
                | Ty::Str
                | Ty::Text(_)
                | Ty::DecimalFixed { .. }
                | Ty::JsonNumber
                | Ty::Named(..)
                | Ty::Option(_)
                | Ty::Result(_, _)
        )
    }

    fn native_key(&self, ty: &Ty) -> bool {
        matches!(
            ty,
            Ty::Int
                | Ty::Fixed(_)
                | Ty::Bool
                | Ty::Str
                | Ty::JsonNumber
                | Ty::Text(TextType::Ascii | TextType::Utf8)
        )
    }

    fn ty_contains_handle(&self, ty: &Ty, seen: &mut HashSet<TypeName>) -> bool {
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
                        let subst: HashMap<String, Ty> = decl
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
                        let subst: HashMap<String, Ty> = decl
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
        self.ty_needs_copy_in(ty, &mut HashSet::new())
    }

    fn ty_needs_copy_in(&self, ty: &Ty, seen: &mut HashSet<TypeName>) -> bool {
        match ty {
            Ty::Bytes
            | Ty::List(_)
            | Ty::Map(_, _)
            | Ty::Dict(_)
            | Ty::Set(_)
            | Ty::Array(_, _) => true,
            Ty::Option(inner) => self.ty_needs_copy_in(inner, seen),
            Ty::Result(ok, err) => {
                self.ty_needs_copy_in(ok, seen) || self.ty_needs_copy_in(err, seen)
            }
            Ty::Named(name, args) => {
                if self.ty_contains_handle(ty, &mut HashSet::new()) {
                    return false;
                }
                if !seen.insert(name.clone()) {
                    return false;
                }
                let mut result = false;
                if let Some(module) = self.program.modules.iter().find(|m| m.id == name.module) {
                    if let Some(decl) = module.structs.iter().find(|s| s.name == name.name) {
                        let subst: HashMap<String, Ty> = decl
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
                        let subst: HashMap<String, Ty> = decl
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
                seen.remove(name);
                result
            }
            Ty::Text(TextType::Utf16) | Ty::Text(TextType::Utf32) => true,
            Ty::Int
            | Ty::Fixed(_)
            | Ty::Decimal
            | Ty::DecimalFixed { .. }
            | Ty::JsonNumber
            | Ty::Bool
            | Ty::Str
            | Ty::Text(TextType::Ascii | TextType::Utf8)
            | Ty::Unit
            | Ty::Handle(_)
            | Ty::Fn(_, _)
            | Ty::FnPtr(_, _)
            | Ty::Generic(_)
            | Ty::Var(_)
            | Ty::Error => false,
        }
    }

    fn copy_expr(&self, ty: &Ty, code: &str) -> String {
        if self.ty_needs_copy(ty) {
            format!("lt.Copy({code})")
        } else {
            code.to_string()
        }
    }

    /// Whether a type contains a `List<U8>` whose Go `[]byte` representation
    /// would otherwise be mistaken for `Bytes` by dynamic display.
    fn needs_typed_display(&self, ty: &Ty) -> bool {
        self.needs_typed_display_in(ty, &mut HashSet::new())
    }

    fn needs_typed_display_in(&self, ty: &Ty, seen: &mut HashSet<TypeName>) -> bool {
        match ty {
            Ty::List(inner) => {
                matches!(inner.as_ref(), Ty::Fixed(FixedInt::U8))
                    || self.needs_typed_display_in(inner, seen)
            }
            Ty::Array(inner, _) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
                self.needs_typed_display_in(inner, seen)
            }
            Ty::Map(key, value) | Ty::Result(key, value) => {
                self.needs_typed_display_in(key, seen) || self.needs_typed_display_in(value, seen)
            }
            Ty::Named(name, args) => {
                if !seen.insert(name.clone()) {
                    return false;
                }
                let mut result = false;
                if let Some(module) = self.program.modules.iter().find(|m| m.id == name.module) {
                    if let Some(decl) = module.structs.iter().find(|s| s.name == name.name) {
                        let subst: HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        result = decl.fields.iter().any(|field| {
                            let field_ty = substitute(&field.ty, &subst);
                            self.needs_typed_display_in(&field_ty, seen)
                        });
                    } else if let Some(decl) = module.enums.iter().find(|e| e.name == name.name) {
                        let subst: HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        result = decl.variants.iter().any(|variant| {
                            variant.payload.iter().any(|payload| {
                                let payload_ty = substitute(payload, &subst);
                                self.needs_typed_display_in(&payload_ty, seen)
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

    fn disp_descriptor(&self, ty: &Ty) -> String {
        let mut state = DispDescriptorState {
            seen: HashMap::new(),
            next_named: 0,
        };
        self.disp_descriptor_in(ty, &mut state)
    }

    fn disp_descriptor_in(&self, ty: &Ty, state: &mut DispDescriptorState) -> String {
        match ty {
            Ty::Bytes => "b".to_string(),
            Ty::List(inner) => format!("l{}", self.disp_descriptor_in(inner, state)),
            Ty::Array(inner, dims) => {
                let mut out = self.disp_descriptor_in(inner, state);
                for _ in dims {
                    out = format!("a{out}");
                }
                out
            }
            Ty::Set(inner) => format!("s{}", self.disp_descriptor_in(inner, state)),
            Ty::Map(key, value) => format!(
                "m{}{}",
                self.disp_descriptor_in(key, state),
                self.disp_descriptor_in(value, state)
            ),
            Ty::Dict(value) => format!("d{}", self.disp_descriptor_in(value, state)),
            Ty::Option(inner) => format!("o{}", self.disp_descriptor_in(inner, state)),
            Ty::Result(ok, err) => format!(
                "r{}{}",
                self.disp_descriptor_in(ok, state),
                self.disp_descriptor_in(err, state)
            ),
            Ty::Named(name, args) => {
                let Some(module) = self.program.modules.iter().find(|m| m.id == name.module) else {
                    return "p".to_string();
                };
                if let Some(decl) = module.structs.iter().find(|s| s.name == name.name) {
                    let has_override = module.functions.iter().any(|function| {
                        function.name == "to_string"
                            && function.is_receiver
                            && matches!(
                                function.params.first().map(|param| &param.ty),
                                Some(Ty::Named(owner, _))
                                    if owner.module == name.module && owner.name == name.name
                            )
                    });
                    if has_override {
                        return "p".to_string();
                    }
                    if let Some(index) = state.active_index(name, args) {
                        return format!("#{index}:");
                    }
                    if state.active_count(name) >= MAX_ACTIVE_NAMED_INSTANTIATIONS {
                        return "p".to_string();
                    }
                    state.enter(name, args);
                    let subst: HashMap<String, Ty> = decl
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    let mut out = format!("t{}:{}", decl.name.len(), decl.name);
                    out.push_str(&format!("{}:", decl.fields.len()));
                    for field in &decl.fields {
                        out.push_str(&format!("{}:{}", field.name.len(), field.name));
                        let field_ty = substitute(&field.ty, &subst);
                        out.push_str(&self.disp_descriptor_in(&field_ty, state));
                    }
                    state.leave(name);
                    return out;
                }
                let Some(decl) = module.enums.iter().find(|e| e.name == name.name) else {
                    return "p".to_string();
                };
                if let Some(index) = state.active_index(name, args) {
                    return format!("#{index}:");
                }
                if state.active_count(name) >= MAX_ACTIVE_NAMED_INSTANTIATIONS {
                    return "p".to_string();
                }
                state.enter(name, args);
                let subst: HashMap<String, Ty> = decl
                    .generics
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect();
                let mut out = format!("e{}:", decl.variants.len());
                for variant in &decl.variants {
                    out.push_str(&format!("{}:{}", variant.name.len(), variant.name));
                    out.push_str(&format!("{}:", variant.payload.len()));
                    for payload in &variant.payload {
                        let payload_ty = substitute(payload, &subst);
                        out.push_str(&self.disp_descriptor_in(&payload_ty, state));
                    }
                }
                state.leave(name);
                out
            }
            _ => "p".to_string(),
        }
    }

    fn typed_disp(&self, ty: &Ty, code: &str) -> String {
        format!("lt.DispDesc({code}, {})", quote(&self.disp_descriptor(ty)))
    }

    fn is_enum(&self, module: ModuleId, name: &str) -> bool {
        self.program.modules[module]
            .enums
            .iter()
            .any(|decl| decl.name == name)
    }

    fn prelude_id(&self) -> ModuleId {
        program_prelude(self.program)
    }

    /// Exported aliases for this module's private functions and bindings, so
    /// the generated usage program can reach them through a dot import.
    fn usage_bridge_names(&self) -> HashMap<String, String> {
        let module = self.module.id;
        let mut declared = HashSet::new();
        for function in &self.module.functions {
            declared.insert(self.fn_target(module, &function.name));
            if function.is_api {
                declared.insert(export_name(&function.name));
            }
        }
        for binding in &self.module.bindings {
            declared.insert(self.binding_target(module, &binding.name));
        }
        for strukt in &self.module.structs {
            declared.insert(self.struct_target(module, &strukt.name));
            if strukt.is_api {
                declared.insert(export_name(&strukt.name));
            }
        }
        for enumeration in &self.module.enums {
            for variant in &enumeration.variants {
                declared.insert(self.variant_target(module, &enumeration.name, &variant.name));
            }
            if enumeration.is_api {
                declared.insert(export_name(&enumeration.name));
            }
        }

        let mut names = HashMap::new();
        for function in self
            .module
            .functions
            .iter()
            .filter(|function| !function.is_export && !function.is_api)
        {
            let mut candidate = format!("LtUsage{}", export_name(&function.name));
            while declared.contains(&candidate) || names.values().any(|used| used == &candidate) {
                candidate.push('_');
            }
            names.insert(function.name.clone(), candidate);
        }
        for binding in self
            .module
            .bindings
            .iter()
            .filter(|binding| !binding.is_export)
        {
            let mut candidate = format!("LtUsage{}", binding_export_name(&binding.name));
            while declared.contains(&candidate) || names.values().any(|used| used == &candidate) {
                candidate.push('_');
            }
            names.insert(binding.name.clone(), candidate);
        }
        names
    }

    fn usage_bridge_decl(&mut self, name: &str) -> String {
        let Some(bridge) = self.bridge_names.get(name).cloned() else {
            return String::new();
        };
        if let Some(function) = self
            .module
            .functions
            .iter()
            .find(|function| function.name == name)
            .cloned()
        {
            let target = local_name(name);
            if function.generics.is_empty() {
                return format!("var {bridge} = {target}\n\n");
            }
            let decl_generics = format!("[{} any]", function.generics.join(", "));
            let use_generics = format!("[{}]", function.generics.join(", "));
            let params: Vec<String> = function
                .params
                .iter()
                .map(|param| format!("{} {}", local_name(&param.name), self.type_ref(&param.ty)))
                .collect();
            let args: Vec<String> = function
                .params
                .iter()
                .map(|param| local_name(&param.name))
                .collect();
            let ret = self.ret_type(&function.ret);
            let mut out = format!(
                "func {bridge}{decl_generics}({}){} {{\n",
                params.join(", "),
                render_return(&ret)
            );
            if matches!(function.ret, Ty::Unit) {
                out.push_str(&format!("\t{target}{use_generics}({})\n", args.join(", ")));
            } else {
                out.push_str(&format!(
                    "\treturn {target}{use_generics}({})\n",
                    args.join(", ")
                ));
            }
            out.push_str("}\n\n");
            return out;
        }
        if self
            .module
            .bindings
            .iter()
            .any(|binding| binding.name == name)
        {
            let target = private_binding_name(name);
            return format!("var {bridge} = {target}\n\n");
        }
        String::new()
    }

    fn usage_bridge_file(&mut self) -> String {
        if self.bridge_names.is_empty() {
            return String::new();
        }
        let functions: Vec<String> = self
            .module
            .functions
            .iter()
            .map(|function| function.name.clone())
            .collect();
        let bindings: Vec<String> = self
            .module
            .bindings
            .iter()
            .map(|binding| binding.name.clone())
            .collect();
        let main_used = std::mem::take(&mut self.used);
        let mut body = String::new();
        for name in functions.iter().chain(bindings.iter()) {
            body.push_str(&self.usage_bridge_decl(name));
        }
        if body.is_empty() {
            self.used = main_used;
            return String::new();
        }
        // The bridge file lives in the package it describes and has its own
        // imports; do not leak imports used only by the runnable example.
        let out = self.header(&body);
        self.used = main_used;
        trim_end(out)
    }

    fn type_ref(&mut self, ty: &Ty) -> String {
        match ty {
            Ty::Int => "int64".to_string(),
            Ty::Fixed(kind) => go_fixed_type(*kind),
            Ty::Decimal => "lt.Decimal".to_string(),
            Ty::DecimalFixed { scale, width } => {
                format!("lt.Decimal{}{}", scale, width.name())
            }
            Ty::JsonNumber => "lt.JsonNumber".to_string(),
            Ty::Bool => "bool".to_string(),
            Ty::Str => "string".to_string(),
            Ty::Text(TextType::Ascii) => "lt.Ascii".to_string(),
            Ty::Text(TextType::Utf8) => "lt.Utf8".to_string(),
            Ty::Text(TextType::Utf16) => "lt.Utf16".to_string(),
            Ty::Text(TextType::Utf32) => "lt.Utf32".to_string(),
            Ty::Bytes => "[]byte".to_string(),
            Ty::Unit => "struct{}".to_string(),
            Ty::List(inner) => format!("[]{}", self.type_ref(inner)),
            Ty::Array(inner, dims) => {
                let mut text = self.type_ref(inner);
                for length in dims.iter().rev() {
                    text = format!("[{length}]{text}");
                }
                text
            }
            Ty::Set(inner) => {
                let inner_ref = self.type_ref(inner);
                if self.native_key(inner) {
                    format!("map[{inner_ref}]struct{{}}")
                } else {
                    format!("lt.Set[{inner_ref}]")
                }
            }
            Ty::Map(key, value) => {
                let key_ref = self.type_ref(key);
                let value_ref = self.type_ref(value);
                if self.native_key(key) {
                    format!("map[{key_ref}]{value_ref}")
                } else {
                    format!("lt.Map[{key_ref}, {value_ref}]")
                }
            }
            Ty::Dict(value) => format!("lt.Dict[{}]", self.type_ref(value)),
            Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
                let rendered: Vec<String> =
                    params.iter().map(|param| self.type_ref(param)).collect();
                let ret = self.ret_type(ret);
                format!("func({}){}", rendered.join(", "), render_return(&ret))
            }
            Ty::Option(_) | Ty::Result(_, _) => "lt.Variant".to_string(),
            Ty::Handle(_) => "any".to_string(),
            Ty::Named(name, args) => {
                if self.is_enum(name.module, &name.name) {
                    return "lt.Variant".to_string();
                }
                self.use_module(name.module);
                let local = self.struct_target(name.module, &name.name);
                let base = self.qualify(name.module, &local);
                if args.is_empty() {
                    base
                } else {
                    let rendered: Vec<String> = args.iter().map(|arg| self.type_ref(arg)).collect();
                    format!("{base}[{}]", rendered.join(", "))
                }
            }
            Ty::Generic(name) => name.clone(),
            Ty::Var(_) | Ty::Error => "any".to_string(),
        }
    }

    fn ret_type(&mut self, ty: &Ty) -> String {
        if matches!(ty, Ty::Unit) {
            String::new()
        } else {
            self.type_ref(ty)
        }
    }

    fn variant_ref(&mut self, module: ModuleId, enum_name: &str, variant: &str) -> String {
        self.use_module(module);
        let local = self.variant_target(module, enum_name, variant);
        self.qualify(module, &local)
    }

    fn predicate_operand_ty(lhs: &IrPredicate, rhs: &IrPredicate) -> Option<Ty> {
        lhs.ty().or_else(|| rhs.ty()).cloned().or({
            if matches!(lhs, IrPredicate::Bool(_)) || matches!(rhs, IrPredicate::Bool(_)) {
                Some(Ty::Bool)
            } else {
                None
            }
        })
    }

    fn check_predicate_code(
        &mut self,
        predicate: &IrPredicate,
        vars: &HashMap<String, String>,
    ) -> Result<String, String> {
        match predicate {
            IrPredicate::Bool(value) => Ok(if *value { "true" } else { "false" }.to_string()),
            IrPredicate::Int { raw, ty } => match ty {
                Ty::Fixed(kind) => {
                    let bits = kind
                        .parse_literal(raw, false)
                        .map_err(|error| format!("invalid integer literal `{raw}`: {error}"))?;
                    Ok(go_fixed_literal(*kind, bits))
                }
                Ty::Int => Ok(format!("int64({raw})")),
                Ty::Error | Ty::Var(_) | Ty::Generic(_) => Ok(raw.clone()),
                other => Err(format!("unsupported integer predicate type `{other}`")),
            },
            IrPredicate::Str { value, ty } => match ty {
                Ty::Text(TextType::Ascii) => Ok(format!("lt.Ascii({})", quote(value))),
                Ty::Text(TextType::Utf8) => Ok(format!("lt.Utf8({})", quote(value))),
                Ty::Str => Ok(quote(value)),
                Ty::Text(TextType::Utf16 | TextType::Utf32) | Ty::Bytes => Err(format!(
                    "unsupported string literal type `{ty}` in predicate"
                )),
                _ => Err(format!(
                    "unsupported string literal type `{ty}` in predicate"
                )),
            },
            IrPredicate::Var { name, .. } => {
                Ok(vars.get(name).cloned().unwrap_or_else(|| local_name(name)))
            }
            IrPredicate::Field { base, name, .. } => {
                let base = self.check_predicate_code(base, vars)?;
                Ok(format!("{base}.{}", field_name(name)))
            }
            IrPredicate::Variant {
                module,
                enum_name,
                variant,
                ..
            } => {
                let payload_len = self
                    .enum_info(*module, enum_name)
                    .and_then(|decl| decl.variants.iter().find(|item| item.name == *variant))
                    .map(|item| item.payload.len());
                match payload_len {
                    Some(0) => Ok(self.variant_ref(*module, enum_name, variant)),
                    Some(_) => Err(format!("variant `{enum_name}.{variant}` carries a payload")),
                    None => Err(format!("unknown enum variant `{enum_name}.{variant}`")),
                }
            }
            IrPredicate::Unary { op, value, .. } => {
                if matches!(op, UnOp::Neg) {
                    if let IrPredicate::Int { raw, ty } = value.as_ref() {
                        match ty {
                            Ty::Fixed(kind) => {
                                if kind.bits() > 64 {
                                    return Err(format!(
                                        "negation of `{kind:?}` is not supported in a predicate"
                                    ));
                                }
                                let bits = kind.parse_literal(raw, true).map_err(|error| {
                                    format!("invalid integer literal `-{raw}`: {error}")
                                })?;
                                return Ok(go_fixed_literal(*kind, bits));
                            }
                            Ty::Int => {
                                let value = lt_hir::parse_integer_magnitude(raw)
                                    .ok()
                                    .and_then(|magnitude| {
                                        if magnitude == (i64::MAX as u128) + 1 {
                                            Some(i64::MIN)
                                        } else if magnitude <= i64::MAX as u128 {
                                            Some(-(magnitude as i64))
                                        } else {
                                            None
                                        }
                                    })
                                    .ok_or_else(|| format!("invalid integer literal `-{raw}`"))?;
                                return Ok(if value == i64::MIN {
                                    "int64(-9223372036854775808)".to_string()
                                } else {
                                    format!("int64({value})")
                                });
                            }
                            _ => {}
                        }
                    }
                }
                let operand = value.ty().cloned();
                let rendered = self.check_predicate_code(value, vars)?;
                match op {
                    UnOp::Not => Ok(format!("(!({rendered}))")),
                    UnOp::Neg => {
                        if let Some(Ty::Fixed(kind)) = &operand {
                            if kind.bits() > 64 {
                                return Err(format!(
                                    "negation of `{kind:?}` is not supported in a predicate"
                                ));
                            }
                        }
                        Ok(format!("(-({rendered}))"))
                    }
                }
            }
            IrPredicate::Binary { op, lhs, rhs, ty } => {
                let left = self.check_predicate_code(lhs, vars)?;
                let right = self.check_predicate_code(rhs, vars)?;
                let operand = Self::predicate_operand_ty(lhs, rhs);
                let code = match op {
                    BinOp::And => format!("({left} && {right})"),
                    BinOp::Or => format!("({left} || {right})"),
                    BinOp::Eq | BinOp::Ne => {
                        if go_scalar_eq(&operand) {
                            let symbol = if matches!(op, BinOp::Eq) { "==" } else { "!=" };
                            format!("({left} {symbol} {right})")
                        } else if matches!(op, BinOp::Eq) {
                            format!("lt.Eq({left}, {right})")
                        } else {
                            format!("!lt.Eq({left}, {right})")
                        }
                    }
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        if matches!(operand, Some(Ty::Bool)) {
                            return Err(
                                "ordering on `Bool` is not supported in a predicate".to_string()
                            );
                        }
                        if go_scalar_order(&operand) {
                            let symbol = match op {
                                BinOp::Lt => "<",
                                BinOp::Le => "<=",
                                BinOp::Gt => ">",
                                _ => ">=",
                            };
                            format!("({left} {symbol} {right})")
                        } else {
                            let symbol = match op {
                                BinOp::Lt => "< 0",
                                BinOp::Le => "<= 0",
                                BinOp::Gt => "> 0",
                                _ => ">= 0",
                            };
                            format!("(lt.Cmp({left}, {right}) {symbol})")
                        }
                    }
                    BinOp::Add | BinOp::Sub | BinOp::Mul => {
                        let arith_ty = operand.as_ref().unwrap_or(ty);
                        match arith_ty {
                            Ty::Fixed(kind) if kind.bits() > 64 => {
                                return Err(format!(
                                    "arithmetic on `{}` is not supported in a predicate",
                                    kind.name()
                                ));
                            }
                            Ty::Int | Ty::Fixed(_) | Ty::Error | Ty::Var(_) | Ty::Generic(_) => {}
                            other => {
                                return Err(format!(
                                    "unsupported arithmetic type `{other}` in predicate"
                                ));
                            }
                        }
                        let symbol = match op {
                            BinOp::Add => "+",
                            BinOp::Sub => "-",
                            _ => "*",
                        };
                        format!("({left} {symbol} {right})")
                    }
                    BinOp::Div | BinOp::Rem => {
                        return Err(
                            "division/remainder is not supported in a predicate".to_string()
                        );
                    }
                };
                Ok(code)
            }
            IrPredicate::Unsupported { reason } => Err(reason.clone()),
        }
    }

    fn refine_check_decl(&mut self, refine: &IrRefine) -> String {
        let module = self.module.id;
        let name = self.check_target(module, &refine.name, refine.is_export, refine.is_api);
        let param_ty = self.type_ref(&refine.base);
        let ret_ty = self.type_ref(&Ty::Option(Box::new(refine.base.clone())));
        let mut out = format!("func {name}(n {param_ty}) {ret_ty} {{\n");
        let mut vars = HashMap::new();
        vars.insert("self".to_string(), "n".to_string());
        match self.check_predicate_code(&refine.predicate, &vars) {
            Ok(cond) => {
                out.push_str(&format!(
                    "\tif {cond} {{\n\t\treturn lt.Some(n)\n\t}}\n\treturn lt.None()\n"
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
                    "\t// Unsupported refine predicate for `{}`: {}; refusing to construct.\n\treturn lt.None()\n",
                    refine.name,
                    reason.replace(['\n', '\r'], " ")
                ));
            }
        }
        out.push('}');
        out
    }

    fn struct_invariant_check_decl(&mut self, strukt: &IrStruct) -> String {
        let module = self.module.id;
        let name = self.check_target(module, &strukt.name, strukt.is_export, strukt.is_api);
        let decl_generics = if strukt.generics.is_empty() {
            String::new()
        } else {
            format!("[{} any]", strukt.generics.join(", "))
        };
        let use_generics = if strukt.generics.is_empty() {
            String::new()
        } else {
            format!("[{}]", strukt.generics.join(", "))
        };
        let named_ty = Ty::Named(
            TypeName {
                module,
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
        let mut used = Vec::new();
        for field in &strukt.fields {
            let mut local = local_name(&field.name);
            while used.contains(&local) {
                local.push('_');
            }
            used.push(local.clone());
            let ty = self.type_ref(&field.ty);
            params.push(format!("{local} {ty}"));
            fields.push((field.name.clone(), local));
        }
        let mut self_local = "selfValue".to_string();
        while used.contains(&self_local) {
            self_local.push('_');
        }
        let target = self.struct_target(module, &strukt.name);
        let constructor = format!("New{target}{use_generics}");
        let constructed = if fields.is_empty() {
            format!("{constructor}()")
        } else {
            let args: Vec<&str> = fields.iter().map(|(_, local)| local.as_str()).collect();
            format!("{constructor}({})", args.join(", "))
        };
        let mut vars = HashMap::new();
        for (source, local) in &fields {
            vars.insert(source.clone(), local.clone());
        }
        vars.insert("self".to_string(), self_local.clone());
        let mut out = format!(
            "func {name}{decl_generics}({}) {ret_ty} {{\n",
            params.join(", ")
        );
        match self.check_predicate_code(
            strukt
                .invariant
                .as_ref()
                .expect("struct invariant checked by caller"),
            &vars,
        ) {
            Ok(cond) => {
                out.push_str(&format!(
                    "\t{self_local} := {constructed}\n\tif {cond} {{\n\t\treturn lt.Some({self_local})\n\t}}\n\treturn lt.None()\n"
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
                    "\t// Unsupported struct invariant for `{}`: {}; refusing to construct.\n\treturn lt.None()\n",
                    strukt.name,
                    reason.replace(['\n', '\r'], " ")
                ));
            }
        }
        out.push('}');
        out
    }

    fn enum_invariant_check_decl(&mut self, enumeration: &IrEnum) -> String {
        let module = self.module.id;
        let name = self.check_target(
            module,
            &enumeration.name,
            enumeration.is_export,
            enumeration.is_api,
        );
        let decl_generics = if enumeration.generics.is_empty() {
            String::new()
        } else {
            format!("[{} any]", enumeration.generics.join(", "))
        };
        let named_ty = Ty::Named(
            TypeName {
                module,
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
        let mut out = format!("func {name}{decl_generics}(value {param_ty}) {ret_ty} {{\n");
        let mut vars = HashMap::new();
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
                    "\tif {cond} {{\n\t\treturn lt.Some(value)\n\t}}\n\treturn lt.None()\n"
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
                    "\t// Unsupported enum invariant for `{}`: {}; refusing to construct.\n\treturn lt.None()\n",
                    enumeration.name,
                    reason.replace(['\n', '\r'], " ")
                ));
            }
        }
        out.push('}');
        out
    }

    fn cast(&mut self, ty: &Ty, expr: &str) -> String {
        let target = self.type_ref(ty);
        format!("{}.({})", expr, target)
    }

    /// The type of a value, when the expression carries one.
    fn expr_ty(&self, expr: &IrExpr) -> Option<Ty> {
        match expr {
            IrExpr::Int(_) => Some(Ty::Int),
            IrExpr::FixedInt { ty, .. } => Some(Ty::Fixed(*ty)),
            IrExpr::Decimal(_) => Some(Ty::Decimal),
            IrExpr::DecimalFixed { ty, .. } => Some(ty.clone()),
            IrExpr::Str { ty, .. } | IrExpr::Bytes { ty, .. } => Some(ty.clone()),
            IrExpr::Bool(_) => Some(Ty::Bool),
            IrExpr::Var(name) => self.binding_ty(name),
            IrExpr::FnCall { ty, .. }
            | IrExpr::FnRef { ty, .. }
            | IrExpr::Builtin { ty, .. }
            | IrExpr::List { ty, .. }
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
            | IrExpr::ToStr { out: ty, .. }
            | IrExpr::Try { ty, .. }
            | IrExpr::If { ty, .. }
            | IrExpr::Match { ty, .. }
            | IrExpr::Bin { ty, .. }
            | IrExpr::Un { ty, .. } => Some(ty.clone()),
            IrExpr::Template { ty, .. } => Some(ty.clone()),
            IrExpr::Print { .. } | IrExpr::Expect { .. } | IrExpr::Lambda { .. } => None,
        }
    }

    // --------------------------------------------------------------- decls

    fn enum_decl(&mut self, decl: &IrEnum) -> String {
        let mut out = String::new();
        let decl_generics = if decl.generics.is_empty() {
            String::new()
        } else {
            format!("[{} any]", decl.generics.join(", "))
        };
        for (order, variant) in decl.variants.iter().enumerate() {
            let name = self.variant_target(self.module.id, &decl.name, &variant.name);
            if variant.payload.is_empty() {
                out.push_str(&format!(
                    "var {name} = lt.Variant{{Tag: {}, Order: {order}, Type: {}, Package: {}}}\n\n",
                    quote(&variant.name),
                    quote(&decl.name),
                    quote(&self.module.name)
                ));
            } else {
                let params: Vec<String> = variant
                    .payload
                    .iter()
                    .enumerate()
                    .map(|(index, ty)| format!("value{index} {}", self.type_ref(ty)))
                    .collect();
                let values: Vec<String> = (0..variant.payload.len())
                    .map(|index| format!("value{index}"))
                    .collect();
                out.push_str(&format!(
                    "func {name}{decl_generics}({}) lt.Variant {{\n\treturn lt.Variant{{Tag: {}, Order: {order}, Type: {}, Package: {}, Values: []any{{{}}}}}\n}}\n\n",
                    params.join(", "),
                    quote(&variant.name),
                    quote(&decl.name),
                    quote(&self.module.name),
                    values.join(", ")
                ));
            }
        }
        let override_target = self
            .module
            .functions
            .iter()
            .find(|function| {
                function.name == "to_string"
                    && function.is_receiver
                    && matches!(
                        function.params.first().map(|param| &param.ty),
                        Some(Ty::Named(owner, _)) if owner.name == decl.name
                    )
            })
            .map(|function| self.fn_target(self.module.id, &function.name));
        if let Some(target) = override_target {
            out.push_str(&format!(
                "var _ = func() bool {{\n\tlt.RegisterDisplay({}, {}, func(v lt.Variant) string {{ return string({target}(v)) }})\n\treturn true\n}}()\n\n",
                quote(&self.module.name),
                quote(&decl.name)
            ));
        }
        // Each variant is followed by a blank line, but the declaration itself
        // should end with exactly one newline; `emit_module` adds the separator.
        while out.ends_with("\n\n") {
            out.pop();
        }
        out
    }

    /// An opaque handle is any host value, exposed under its contract name as
    /// an alias so consumers can spell the type.
    fn handle_decl(&mut self, handle: &IrHandle) -> String {
        format!("type {} = any\n", export_name(&handle.name))
    }

    /// Render a struct declaration; its `LtEq`/`LtCmp`/`LtDisplay`/`String`
    /// methods are skipped for structs whose fields hold function pointers.
    fn struct_decl(&mut self, class: &IrStruct) -> String {
        let internal = self.struct_target(self.module.id, &class.name);
        let mut out = self.internal_struct_decl(class, &internal);
        while out.ends_with('\n') {
            out.pop();
        }
        out.push('\n');
        out
    }

    fn ty_has_fnptr(&self, ty: &Ty) -> bool {
        let mut seen = HashSet::new();
        self.ty_has_fnptr_in(ty, &mut seen)
    }

    fn ty_has_fnptr_in(&self, ty: &Ty, seen: &mut HashSet<TypeName>) -> bool {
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

    /// The runtime-side struct: fields use the LT runtime types (`lt.Variant`,
    /// `lt.List`, …). Public consumers never see this type for an `api` struct.
    fn internal_struct_decl(&mut self, class: &IrStruct, name: &str) -> String {
        let mut out = String::new();
        let decl_generics = if class.generics.is_empty() {
            String::new()
        } else {
            format!("[{} any]", class.generics.join(", "))
        };
        let use_generics = if class.generics.is_empty() {
            String::new()
        } else {
            format!("[{}]", class.generics.join(", "))
        };
        // gofmt aligns consecutive struct fields. Generate the same column so
        // `gofmt -l` stays empty for arbitrary field names.
        let field_names: Vec<String> = class
            .fields
            .iter()
            .map(|field| field_name(&field.name))
            .collect();
        let field_types: Vec<String> = class
            .fields
            .iter()
            .map(|field| self.type_ref(&field.ty))
            .collect();
        let width = field_names.iter().map(String::len).max().unwrap_or(0);

        out.push_str(&format!("type {name}{decl_generics} struct {{\n"));
        for (field, ty) in field_names.iter().zip(&field_types) {
            out.push_str(&format!(
                "\t{field}{}{ty}\n",
                " ".repeat(width - field.len() + 1)
            ));
        }
        out.push_str("}\n\n");

        let params: Vec<String> = class
            .fields
            .iter()
            .map(|field| {
                let ty = self.type_ref(&field.ty);
                format!("{} {}", local_name(&field.name), ty)
            })
            .collect();
        out.push_str(&format!(
            "func New{name}{decl_generics}({}) {name}{use_generics} {{\n",
            params.join(", ")
        ));
        if class.fields.is_empty() {
            // gofmt keeps a zero-field literal on one line.
            out.push_str(&format!("\treturn {name}{use_generics}{{}}\n"));
        } else {
            out.push_str(&format!("\treturn {name}{use_generics}{{\n"));
            let key_width = field_names
                .iter()
                .map(|name| name.len() + 1)
                .max()
                .unwrap_or(0);
            for field in &class.fields {
                let field_ident = field_name(&field.name);
                out.push_str(&format!(
                    "\t\t{field_ident}:{}{},\n",
                    " ".repeat(key_width - field_ident.len() - 1 + 1),
                    local_name(&field.name)
                ));
            }
            out.push_str("\t}\n");
        }
        out.push_str("}\n\n");

        if class
            .fields
            .iter()
            .any(|field| self.ty_has_fnptr(&field.ty))
        {
            return out;
        }

        let overrides_display = self.module.functions.iter().any(|function| {
            function.name == "to_string"
                && function.is_receiver
                && matches!(function.params.first().map(|p| &p.ty), Some(Ty::Named(owner, _)) if owner.name == class.name)
        });

        let receiver = format!("self {name}{use_generics}");
        out.push_str(&format!("func ({receiver}) LtEq(other any) bool {{\n"));
        if class.fields.is_empty() {
            out.push_str(&format!("\t_, ok := other.({name}{use_generics})\n"));
            out.push_str("\treturn ok\n");
        } else {
            out.push_str(&format!("\tpeer, ok := other.({name}{use_generics})\n"));
            out.push_str("\tif !ok {\n\t\treturn false\n\t}\n");
            let checks: Vec<String> = class
                .fields
                .iter()
                .map(|field| {
                    format!(
                        "lt.Eq(self.{}, peer.{})",
                        field_name(&field.name),
                        field_name(&field.name)
                    )
                })
                .collect();
            out.push_str(&format!("\treturn {}\n", checks.join(" &&\n\t\t")));
        }
        out.push_str("}\n\n");

        out.push_str(&format!("func ({receiver}) LtCmp(other any) int {{\n"));
        if class.fields.is_empty() {
            out.push_str("\treturn 0\n");
        } else {
            out.push_str(&format!("\tpeer, ok := other.({name}{use_generics})\n"));
            out.push_str("\tif !ok {\n\t\treturn 0\n\t}\n");
            for field in &class.fields {
                let field_ident = field_name(&field.name);
                out.push_str(&format!(
                    "\tif step := lt.Cmp(self.{field_ident}, peer.{field_ident}); step != 0 {{\n\t\treturn step\n\t}}\n"
                ));
            }
            out.push_str("\treturn 0\n");
        }
        out.push_str("}\n\n");

        out.push_str(&format!("func ({receiver}) LtDisplay() string {{\n"));
        if overrides_display {
            let target = self.fn_target(self.module.id, "to_string");
            out.push_str(&format!("\treturn string({target}(self))\n"));
        } else if class.fields.is_empty() {
            out.push_str(&format!("\treturn {}\n", quote(&class.name)));
        } else {
            let mut expression = quote(&format!("{}(", class.name));
            for (index, field) in class.fields.iter().enumerate() {
                if index > 0 {
                    expression.push_str(" + \", \"");
                }
                let access = format!("self.{}", field_name(&field.name));
                let shown = if self.needs_typed_display(&field.ty) {
                    self.typed_disp(&field.ty, &access)
                } else {
                    format!("lt.Disp({access})")
                };
                expression.push_str(&format!(
                    " + {} + {shown}",
                    quote(&format!("{}: ", field.name))
                ));
            }
            expression.push_str(" + \")\"");
            out.push_str(&format!("\treturn {expression}\n"));
        }
        out.push_str("}\n\n");
        out.push_str(&format!(
            "func ({receiver}) String() string {{\n\treturn self.LtDisplay()\n}}\n"
        ));
        out
    }

    /// Render a function declaration.
    fn fn_decl(&mut self, function: &IrFn) -> String {
        self.internal_fn_decl(function)
    }

    /// Whether values crossing the Go api boundary need type-directed validation.
    fn ty_needs_validation(&self, ty: &Ty, seen: &mut HashSet<TypeName>) -> bool {
        match ty {
            Ty::Str | Ty::Decimal | Ty::DecimalFixed { .. } | Ty::JsonNumber | Ty::Text(_) => true,
            Ty::Int
            | Ty::Fixed(_)
            | Ty::Bool
            | Ty::Bytes
            | Ty::Unit
            | Ty::Handle(_)
            | Ty::Fn(_, _)
            | Ty::FnPtr(_, _)
            | Ty::Error
            | Ty::Var(_) => false,
            Ty::Generic(_) => true,
            Ty::Dict(_) => true,
            Ty::Array(inner, _) | Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) => {
                self.ty_needs_validation(inner, seen)
            }
            Ty::Map(key, value) | Ty::Result(key, value) => {
                self.ty_needs_validation(key, seen) || self.ty_needs_validation(value, seen)
            }
            Ty::Named(name, args) => {
                if !seen.insert(name.clone()) {
                    return false;
                }
                let mut result = false;
                if let Some(module) = self.program.modules.iter().find(|m| m.id == name.module) {
                    if let Some(decl) = module.structs.iter().find(|s| s.name == name.name) {
                        let subst: HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        result = decl.fields.iter().any(|field| {
                            let field_ty = substitute(&field.ty, &subst);
                            self.ty_needs_validation(&field_ty, seen)
                        });
                    } else if let Some(decl) = module.enums.iter().find(|e| e.name == name.name) {
                        let subst: HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        result = decl.variants.iter().any(|variant| {
                            variant.payload.iter().any(|payload| {
                                let payload_ty = substitute(payload, &subst);
                                self.ty_needs_validation(&payload_ty, seen)
                            })
                        });
                    }
                }
                seen.remove(name);
                result
            }
        }
    }

    fn emit_validation(&mut self, lines: &mut Vec<String>, ty: &Ty, expr: &str, level: usize) {
        if !self.ty_needs_validation(ty, &mut HashSet::new()) {
            return;
        }
        let pad = indent(level);
        match ty {
            Ty::Str => lines.push(format!("{pad}lt.ValidateStr({expr})")),
            Ty::Text(kind) => lines.push(format!(
                "{pad}lt.Validate{}({expr})",
                match kind {
                    TextType::Ascii => "Ascii",
                    TextType::Utf8 => "Utf8",
                    TextType::Utf16 => "Utf16",
                    TextType::Utf32 => "Utf32",
                }
            )),
            Ty::Decimal => lines.push(format!("{pad}lt.ValidateDecimal({expr})")),
            Ty::DecimalFixed { scale, width } => lines.push(format!(
                "{pad}lt.ValidateDecimal{}{}({expr})",
                scale,
                width.name()
            )),
            Ty::JsonNumber => lines.push(format!("{pad}lt.ValidateJsonNumber({expr})")),
            Ty::Int
            | Ty::Fixed(_)
            | Ty::Bool
            | Ty::Bytes
            | Ty::Unit
            | Ty::Handle(_)
            | Ty::Fn(_, _)
            | Ty::FnPtr(_, _)
            | Ty::Var(_)
            | Ty::Error => {}
            Ty::Generic(_) => lines.push(format!("{pad}lt.ValidateAny({expr})")),
            Ty::Array(inner, dims) => {
                let loop_var = self.temp("v");
                lines.push(format!("{pad}for _, {loop_var} := range {expr} {{"));
                let inner_ty = if dims.len() > 1 {
                    Ty::Array(inner.clone(), dims[1..].to_vec())
                } else {
                    (**inner).clone()
                };
                self.emit_validation(lines, &inner_ty, &loop_var, level + 1);
                lines.push(format!("{pad}}}"));
            }
            Ty::List(inner) => {
                let loop_var = self.temp("v");
                lines.push(format!("{pad}for _, {loop_var} := range {expr} {{"));
                self.emit_validation(lines, inner, &loop_var, level + 1);
                lines.push(format!("{pad}}}"));
            }
            Ty::Set(inner) => {
                let tmp = self.temp("v");
                let loop_var = self.temp("v");
                lines.push(format!("{pad}{tmp} := {expr}"));
                if self.native_key(inner) {
                    lines.push(format!("{pad}for {loop_var} := range {tmp} {{"));
                } else {
                    lines.push(format!("{pad}for _, {loop_var} := range {tmp}.Items {{"));
                }
                self.emit_validation(lines, inner, &loop_var, level + 1);
                lines.push(format!("{pad}}}"));
            }
            Ty::Map(key, value) => {
                let tmp = self.temp("v");
                lines.push(format!("{pad}{tmp} := {expr}"));
                if self.native_key(key) {
                    let key_needs = self.ty_needs_validation(key, &mut HashSet::new());
                    let value_needs = self.ty_needs_validation(value, &mut HashSet::new());
                    if key_needs && value_needs {
                        let key_var = self.temp("k");
                        let value_var = self.temp("v");
                        lines.push(format!("{pad}for {key_var}, {value_var} := range {tmp} {{"));
                        self.emit_validation(lines, key, &key_var, level + 1);
                        self.emit_validation(lines, value, &value_var, level + 1);
                    } else if key_needs {
                        let key_var = self.temp("k");
                        lines.push(format!("{pad}for {key_var} := range {tmp} {{"));
                        self.emit_validation(lines, key, &key_var, level + 1);
                    } else if value_needs {
                        let value_var = self.temp("v");
                        lines.push(format!("{pad}for _, {value_var} := range {tmp} {{"));
                        self.emit_validation(lines, value, &value_var, level + 1);
                    }
                } else {
                    let entry = self.temp("v");
                    lines.push(format!("{pad}for _, {entry} := range {tmp}.Entries {{"));
                    self.emit_validation(lines, key, &format!("{entry}.Key"), level + 1);
                    self.emit_validation(lines, value, &format!("{entry}.Value"), level + 1);
                }
                lines.push(format!("{pad}}}"));
            }
            Ty::Dict(value) => {
                let tmp = self.temp("v");
                let entry = self.temp("v");
                lines.push(format!("{pad}{tmp} := {expr}"));
                lines.push(format!("{pad}for _, {entry} := range {tmp}.Entries {{"));
                lines.push(format!("{pad}\tlt.ValidateUtf8({entry}.Key)"));
                self.emit_validation(lines, value, &format!("{entry}.Value"), level + 1);
                lines.push(format!("{pad}}}"));
            }
            Ty::Option(inner) => {
                let tmp = self.temp("v");
                lines.push(format!("{pad}{tmp} := {expr}"));
                lines.push(format!("{pad}if {tmp}.Tag == \"some\" {{"));
                if self.ty_needs_validation(inner, &mut HashSet::new()) {
                    let pay = self.temp("v");
                    let pay_ty = self.type_ref(inner);
                    lines.push(format!("{pad}\t{pay} := {tmp}.Values[0].({pay_ty})"));
                    self.emit_validation(lines, inner, &pay, level + 1);
                }
                lines.push(format!("{pad}}}"));
            }
            Ty::Result(ok, err) => {
                let tmp = self.temp("v");
                lines.push(format!("{pad}{tmp} := {expr}"));
                lines.push(format!("{pad}if {tmp}.Tag == \"ok\" {{"));
                if self.ty_needs_validation(ok, &mut HashSet::new()) {
                    let pay = self.temp("v");
                    let pay_ty = self.type_ref(ok);
                    lines.push(format!("{pad}\t{pay} := {tmp}.Values[0].({pay_ty})"));
                    self.emit_validation(lines, ok, &pay, level + 1);
                }
                lines.push(format!("{pad}}} else {{"));
                if self.ty_needs_validation(err, &mut HashSet::new()) {
                    let pay = self.temp("v");
                    let pay_ty = self.type_ref(err);
                    lines.push(format!("{pad}\t{pay} := {tmp}.Values[0].({pay_ty})"));
                    self.emit_validation(lines, err, &pay, level + 1);
                }
                lines.push(format!("{pad}}}"));
            }
            Ty::Named(name, args) => {
                if let Some(module) = self.program.modules.iter().find(|m| m.id == name.module) {
                    if let Some(decl) = module.structs.iter().find(|s| s.name == name.name) {
                        let subst: HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        let fields: Vec<(String, Ty)> = decl
                            .fields
                            .iter()
                            .map(|field| (field.name.clone(), substitute(&field.ty, &subst)))
                            .collect();
                        let tmp = self.temp("v");
                        lines.push(format!("{pad}{tmp} := {expr}"));
                        for (field_nm, field_ty) in fields {
                            let access = format!("{tmp}.{}", field_name(&field_nm));
                            self.emit_validation(lines, &field_ty, &access, level);
                        }
                    } else if let Some(decl) = module.enums.iter().find(|e| e.name == name.name) {
                        let subst: HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        let variants: Vec<(String, Vec<Ty>)> = decl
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
                        let tmp = self.temp("v");
                        lines.push(format!("{pad}{tmp} := {expr}"));
                        lines.push(format!("{pad}switch {tmp}.Tag {{"));
                        for (variant, payload) in variants {
                            if payload.is_empty()
                                || !payload
                                    .iter()
                                    .any(|ty| self.ty_needs_validation(ty, &mut HashSet::new()))
                            {
                                continue;
                            }
                            lines.push(format!("{pad}case {}:", quote(&variant)));
                            for (index, payload_ty) in payload.iter().enumerate() {
                                if self.ty_needs_validation(payload_ty, &mut HashSet::new()) {
                                    let pay = self.temp("v");
                                    let pay_c = self.type_ref(payload_ty);
                                    lines.push(format!(
                                        "{pad}\t{pay} := {tmp}.Values[{index}].({pay_c})"
                                    ));
                                    self.emit_validation(lines, payload_ty, &pay, level + 1);
                                }
                            }
                        }
                        lines.push(format!("{pad}}}"));
                    }
                }
            }
        }
    }

    fn internal_fn_decl(&mut self, function: &IrFn) -> String {
        self.generated.clear();
        self.push_scope();
        for param in &function.params {
            self.declare(&param.name);
            self.remember_ty(&param.name, &param.ty);
        }
        let params: Vec<String> = function
            .params
            .iter()
            .map(|param| {
                let ty = self.type_ref(&param.ty);
                format!("{} {}", self.resolve(&param.name), ty)
            })
            .collect();
        let ret = self.ret_type(&function.ret);
        let name = if function.is_api {
            export_name(&function.name)
        } else if function.is_export {
            self.mangle_export(self.module.id, &function.name)
        } else {
            local_name(&function.name)
        };
        let decl_generics = if function.generics.is_empty() {
            String::new()
        } else {
            format!("[{} any]", function.generics.join(", "))
        };
        let mut out = format!(
            "func {}{}({}){} {{\n",
            name,
            decl_generics,
            params.join(", "),
            render_return(&ret)
        );
        if function.is_api {
            if function.boundary == BoundaryMode::Convert {
                for param in &function.params {
                    let name = self.resolve(&param.name);
                    if !matches!(
                        param.ty,
                        Ty::Unit | Ty::Fn(_, _) | Ty::FnPtr(_, _) | Ty::Handle(_)
                    ) {
                        out.push_str(&format!("\t{name} = lt.Boundary({name}, \"convert\")\n"));
                    }
                }
            } else {
                let mut validation_lines = Vec::new();
                for param in &function.params {
                    let name = self.resolve(&param.name);
                    self.emit_validation(&mut validation_lines, &param.ty, &name, 1);
                }
                for line in validation_lines {
                    out.push_str(&line);
                    out.push('\n');
                }
            }
            for param in &function.params {
                if self.ty_needs_copy(&param.ty) {
                    let name = self.resolve(&param.name);
                    out.push_str(&format!("\t{name} = lt.Copy({name})\n"));
                }
            }
        }
        let tail = if matches!(function.ret, Ty::Unit) {
            Tail::Plain
        } else {
            Tail::Return
        };
        let lines = self.block_lines_in_scope(&function.body, 1, &tail);
        self.pop_scope();
        for line in lines {
            out.push_str(&line);
            out.push('\n');
        }
        out.push_str("}\n");
        out
    }

    fn binding_decl(&mut self, binding: &IrBinding) -> String {
        self.generated.clear();
        let frag = self.expr(&binding.value, 0);
        let name = self.binding_target(self.module.id, &binding.name);
        let unit = matches!(binding.ty, Ty::Unit);
        let ty = if unit {
            "struct{}".to_string()
        } else {
            self.type_ref(&binding.ty)
        };
        let mut out = String::new();
        if !unit && frag.prelude.is_empty() {
            out.push_str(&format!("var {name} {ty} = {}\n", frag.code));
            return out;
        }
        // Statements (an `if`/`match`/`?` value) are not allowed at package
        // scope; an immediately-invoked function keeps them.
        out.push_str(&format!("var {name} {ty} = func() {ty} {{\n"));
        if unit {
            for line in self.expr_statement_lines(&binding.value, 1) {
                out.push_str(&line);
                out.push('\n');
            }
            out.push_str("\treturn struct{}{}\n");
        } else {
            for line in frag.prelude {
                out.push_str(&line);
                out.push('\n');
            }
            out.push_str(&format!("\treturn {}\n", frag.code));
        }
        out.push_str("}()\n");
        out
    }

    // ------------------------------------------------------------ statements

    fn block_lines(&mut self, block: &IrBlock, level: usize, tail: &Tail) -> Vec<String> {
        self.push_scope();
        let lines = self.block_lines_in_scope(block, level, tail);
        self.pop_scope();
        lines
    }

    /// Emit a block into the already-open scope, so parameters and the body
    /// share one Go block scope (Go forbids redeclaring a parameter in the
    /// function body).
    fn block_lines_in_scope(&mut self, block: &IrBlock, level: usize, tail: &Tail) -> Vec<String> {
        let mut lines = Vec::new();
        let count = block.stmts.len();
        for (index, stmt) in block.stmts.iter().enumerate() {
            let is_last = index + 1 == count;
            let stmt_tail = if is_last { tail.clone() } else { Tail::Plain };
            let let_used = match stmt {
                IrStmt::Let { name, .. } => block_uses_after(block, index, name),
                _ => false,
            };
            lines.extend(self.stmt(stmt, level, &stmt_tail, let_used));
        }
        lines
    }

    fn stmt(&mut self, stmt: &IrStmt, level: usize, tail: &Tail, let_used: bool) -> Vec<String> {
        let pad = indent(level);
        match stmt {
            IrStmt::Break => vec![format!("{pad}break")],
            IrStmt::Continue => vec![format!("{pad}continue")],
            IrStmt::Let {
                name, ty, value, ..
            } => {
                if matches!(ty, Ty::Unit) {
                    // Go has no Unit value: the initializer is a statement.
                    return self.expr_statement_lines(value, level);
                }
                let frag = self.expr(value, level);
                let local = self.declare(name);
                self.remember_ty(name, ty);
                let mut lines = frag.prelude;
                lines.push(format!("{pad}{} := {}", local, frag.code));
                if !let_used {
                    lines.push(format!("{pad}_ = {}", local));
                }
                lines
            }
            IrStmt::Assign { name, value } => {
                let frag = self.expr(value, level);
                let mut lines = frag.prelude;
                lines.push(format!("{pad}{} = {}", self.resolve(name), frag.code));
                lines
            }
            IrStmt::Return(value) => {
                let mut lines = Vec::new();
                match value {
                    Some(value) if unit_expr(value) => {
                        lines.extend(self.expr_statement_lines(value, level));
                        lines.push(format!("{pad}return"));
                    }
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
                var, iter, body, ..
            } => {
                self.push_scope();
                let element = match self.expr_ty(iter) {
                    Some(Ty::List(inner)) | Some(Ty::Set(inner)) => *inner,
                    Some(Ty::Map(key, _)) => *key,
                    Some(Ty::Dict(key)) => *key,
                    _ => Ty::Error,
                };
                let frag = self.expr(iter, level);
                let local = self.declare(var);
                self.remember_ty(var, &element);
                let mut lines = frag.prelude;
                lines.push(format!("{pad}for _, {} := range {} {{", local, frag.code));
                if !block_reads_name(body, var) {
                    lines.push(format!("{}_ = {}", indent(level + 1), local));
                }
                lines.extend(self.block_lines(body, level + 1, &Tail::Plain));
                lines.push(format!("{pad}}}"));
                self.pop_scope();
                lines
            }
            IrStmt::While { cond, body } => {
                let frag = self.expr(cond, level + 1);
                let mut lines = Vec::new();
                if frag.prelude.is_empty() {
                    lines.push(format!("{pad}for {} {{", unwrap_condition(&frag.code)));
                } else {
                    // The condition may need statements (an `if`/`?` in it);
                    // they belong inside the loop so it is re-evaluated.
                    lines.push(format!("{pad}for {{"));
                    lines.extend(frag.prelude);
                    lines.push(format!("{}if !({}) {{", indent(level + 1), frag.code));
                    lines.push(format!("{}break", indent(level + 2)));
                    lines.push(format!("{}}}", indent(level + 1)));
                }
                lines.extend(self.block_lines(body, level + 1, &Tail::Plain));
                lines.push(format!("{pad}}}"));
                lines
            }
            IrStmt::Expr(expr) => match expr {
                IrExpr::If { .. } => self.if_stmt(expr, level, tail),
                IrExpr::Match { .. } => self.match_stmt(expr, level, tail),
                other => {
                    let is_call = matches!(
                        other,
                        IrExpr::FnCall { .. }
                            | IrExpr::CallValue { .. }
                            | IrExpr::Builtin { .. }
                            | IrExpr::Expect { .. }
                            | IrExpr::Print { .. }
                    );
                    let frag = self.expr(other, level);
                    let mut lines = frag.prelude;
                    match tail {
                        Tail::Plain => {
                            if is_call {
                                lines.push(format!("{pad}{}", frag.code));
                            } else {
                                lines.push(format!("{pad}_ = {}", frag.code));
                            }
                        }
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

    /// Emit an expression in statement position. `if`/`match` need their
    /// statement forms; a Unit call is a bare statement.
    fn expr_statement_lines(&mut self, expr: &IrExpr, level: usize) -> Vec<String> {
        self.block_lines(
            &IrBlock {
                stmts: vec![IrStmt::Expr(expr.clone())],
                ty: Ty::Unit,
            },
            level,
            &Tail::Plain,
        )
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
        lines.push(format!(
            "{}if {} {{",
            indent(level),
            unwrap_condition(&cond_frag.code)
        ));
        lines.extend(self.block_lines(then_block, level + 1, tail));

        let mut depth = level;
        let mut closes: Vec<usize> = Vec::new();
        let mut current = else_branch;
        loop {
            let pad = indent(depth);
            match current {
                None => {
                    lines.push(format!("{pad}}}"));
                    break;
                }
                Some(IrElse::Block(block)) => {
                    lines.push(format!("{pad}}} else {{"));
                    lines.extend(self.block_lines(block, depth + 1, tail));
                    lines.push(format!("{pad}}}"));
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
                            lines.push(format!(
                                "{pad}}} else if {} {{",
                                unwrap_condition(&cond_frag.code)
                            ));
                        } else {
                            // Go has no place for statements between `else` and
                            // `if`: open an else block and put the else-if in it.
                            lines.push(format!("{pad}}} else {{"));
                            lines.extend(cond_frag.prelude);
                            depth += 1;
                            closes.push(depth);
                            lines.push(format!(
                                "{}if {} {{",
                                indent(depth),
                                unwrap_condition(&cond_frag.code)
                            ));
                        }
                        lines.extend(self.block_lines(then_block, depth + 1, tail));
                        current = else_branch;
                    } else {
                        lines.push(format!("{pad}}}"));
                        break;
                    }
                }
            }
        }
        for d in closes.iter().rev() {
            lines.push(format!("{}}}", indent(d - 1)));
        }
        lines
    }

    fn match_stmt(&mut self, expr: &IrExpr, level: usize, tail: &Tail) -> Vec<String> {
        let IrExpr::Match {
            scrutinee, arms, ..
        } = expr
        else {
            unreachable!("match_stmt expects `match`")
        };
        if !arms.is_empty()
            && arms
                .iter()
                .all(|arm| arm.guard.is_none() && arm.pattern.is_simple_arm())
        {
            let pad = indent(level);
            let scrutinee_frag = self.expr(scrutinee, level);
            let binding = self.temp("match");
            let mut lines = scrutinee_frag.prelude;
            lines.push(format!("{pad}{binding} := {}", scrutinee_frag.code));
            let mut opened = false;
            for (index, arm) in arms.iter().enumerate() {
                let last = index + 1 == arms.len();
                let irrefutable =
                    matches!(arm.pattern, IrPattern::Binding { .. } | IrPattern::Wildcard);
                let bare = irrefutable || last;
                self.push_scope();
                let scope = ArmScope {
                    body: &arm.body,
                    guard: arm.guard.as_ref(),
                };
                let body_level;
                if bare {
                    if opened {
                        lines.push(format!("{pad}}} else {{"));
                    } else {
                        lines.push(format!("{pad}{{"));
                    }
                    body_level = level + 1;
                } else {
                    let IrPattern::Variant { variant, .. } = &arm.pattern else {
                        unreachable!("simple match arm must be a variant")
                    };
                    let condition = format!("{binding}.Tag == {}", quote(variant));
                    if opened {
                        lines.push(format!("{pad}}} else if {condition} {{"));
                    } else {
                        lines.push(format!("{pad}if {condition} {{"));
                    }
                    opened = true;
                    body_level = level + 1;
                }
                let body_pad = indent(body_level);
                match &arm.pattern {
                    IrPattern::Variant { args, .. } => {
                        for (arg_index, arg) in args.iter().enumerate() {
                            if let IrPattern::Binding { name, ty } = arg {
                                if scope.uses(name) {
                                    // The payload type is deliberately not
                                    // remembered here: the fallback path renders
                                    // the body before it knows payload types, and
                                    // both paths must produce identical values.
                                    let local = self.declare(name);
                                    let value = format!("{binding}.Values[{arg_index}]");
                                    let cast = self.cast(ty, &value);
                                    lines.push(format!("{body_pad}{local} := {cast}"));
                                }
                            }
                        }
                    }
                    IrPattern::Binding { name, ty } => {
                        if scope.uses(name) {
                            // The fallback path remembers this binding's type
                            // before it renders the body, so the compact path
                            // must do the same: a catch-all over an enum with a
                            // `List<U8>` payload renders through the typed
                            // display in both paths.
                            let local = self.declare(name);
                            self.remember_ty(name, ty);
                            lines.push(format!("{body_pad}{local} := {binding}"));
                        }
                    }
                    IrPattern::Wildcard => {}
                    IrPattern::Struct { .. } | IrPattern::Literal { .. } => {
                        unreachable!("simple match arm cannot be a struct or literal")
                    }
                }
                lines.extend(self.block_lines(&arm.body, body_level, tail));
                self.pop_scope();
                if bare {
                    lines.push(format!("{pad}}}"));
                    break;
                }
            }
            return lines;
        }
        let pad = indent(level);
        let scrutinee_frag = self.expr(scrutinee, level);
        let binding = self.temp("match");
        let done = self.temp("matched");
        let mut lines = scrutinee_frag.prelude;
        lines.push(format!("{pad}{binding} := {}", scrutinee_frag.code));
        // `switch` cannot fall through on a nested mismatch or a false guard, so
        // arms are ifs guarded by a "still looking for a match" flag.
        lines.push(format!("{pad}{done} := false"));
        let mut catch_all = false;
        for arm in arms {
            self.push_scope();
            let args = match &arm.pattern {
                IrPattern::Variant { args, .. } => args.as_slice(),
                _ => &[],
            };
            let depth = args.iter().map(pattern_depth).max().unwrap_or(0);
            let guard_level = level + 1 + depth;
            let body_level = guard_level + usize::from(arm.guard.is_some());
            match &arm.pattern {
                IrPattern::Variant { variant, .. } => {
                    let condition = format!("{binding}.Tag == {}", quote(variant));
                    lines.push(format!("{pad}if !{done} && {condition} {{"));
                    let mut core = self.block_lines(&arm.body, body_level, tail);
                    if !matches!(tail, Tail::Return) {
                        core.push(format!("{}{done} = true", indent(body_level)));
                    }
                    if let Some(guard) = &arm.guard {
                        let frag = self.expr(guard, guard_level);
                        let mut wrapped = frag.prelude;
                        wrapped.push(format!("{}if {} {{", indent(guard_level), frag.code));
                        wrapped.extend(core);
                        wrapped.push(format!("{}}}", indent(guard_level)));
                        core = wrapped;
                    }
                    let scope = ArmScope {
                        body: &arm.body,
                        guard: arm.guard.as_ref(),
                    };
                    let mut inner = core;
                    for index in (0..args.len()).rev() {
                        inner = self.pattern_block(
                            &args[index],
                            &format!("{binding}.Values[{index}]"),
                            level + 1,
                            &scope,
                            inner,
                        );
                    }
                    lines.extend(inner);
                    lines.push(format!("{pad}}}"));
                }
                IrPattern::Struct { fields, .. } => {
                    // A guard can reject an otherwise irrefutable arm, so the
                    // fallback must stay for the next arm.
                    catch_all |= arm.guard.is_none()
                        && fields.iter().all(|(_, _, pattern)| irrefutable(pattern));
                    lines.push(format!("{pad}if !{done} {{"));
                    let guard_level = level + 1;
                    let body_level = guard_level + usize::from(arm.guard.is_some());
                    let mut core = self.block_lines(&arm.body, body_level, tail);
                    if !matches!(tail, Tail::Return) {
                        core.push(format!("{}{done} = true", indent(body_level)));
                    }
                    if let Some(guard) = &arm.guard {
                        let frag = self.expr(guard, guard_level);
                        let mut wrapped = frag.prelude;
                        wrapped.push(format!("{}if {} {{", indent(guard_level), frag.code));
                        wrapped.extend(core);
                        wrapped.push(format!("{}}}", indent(guard_level)));
                        core = wrapped;
                    }
                    let scope = ArmScope {
                        body: &arm.body,
                        guard: arm.guard.as_ref(),
                    };
                    let mut inner = core;
                    for (name, _field_ty, pattern) in fields.iter().rev() {
                        inner = self.pattern_block_at(
                            pattern,
                            &format!("{binding}.{}", field_name(name)),
                            level + 1,
                            &scope,
                            inner,
                            false,
                        );
                    }
                    lines.extend(inner);
                    lines.push(format!("{pad}}}"));
                }
                IrPattern::Binding { name, ty } => {
                    catch_all |= arm.guard.is_none();
                    lines.push(format!("{pad}if !{done} {{"));
                    let local = self.declare(name);
                    self.remember_ty(name, ty);
                    lines.push(format!("{}{} := {}", indent(level + 1), local, binding));
                    let scope = ArmScope {
                        body: &arm.body,
                        guard: arm.guard.as_ref(),
                    };
                    if !scope.uses(name) {
                        lines.push(format!("{}_ = {}", indent(level + 1), local));
                    }
                    if let Some(guard) = &arm.guard {
                        let frag = self.expr(guard, level + 2);
                        lines.extend(frag.prelude);
                        lines.push(format!("{}if {} {{", indent(level + 2), frag.code));
                        lines.extend(self.block_lines(&arm.body, level + 3, tail));
                        if !matches!(tail, Tail::Return) {
                            lines.push(format!("{}{done} = true", indent(level + 3)));
                        }
                        lines.push(format!("{}}}", indent(level + 2)));
                    } else {
                        lines.extend(self.block_lines(&arm.body, level + 2, tail));
                        if !matches!(tail, Tail::Return) {
                            lines.push(format!("{}{done} = true", indent(level + 2)));
                        }
                    }
                    lines.push(format!("{pad}}}"));
                }
                IrPattern::Literal { value: lit, ty } => {
                    let lit_frag = self.expr(lit, level);
                    let code = if go_scalar_eq(&Some(ty.clone())) {
                        format!("({binding} == {})", lit_frag.code)
                    } else {
                        format!("lt.Eq({binding}, {})", lit_frag.code)
                    };
                    lines.push(format!("{pad}if !{done} && {code} {{"));
                    lines.extend(
                        lit_frag
                            .prelude
                            .into_iter()
                            .map(|line| format!("{}{line}", indent(level + 1))),
                    );
                    if let Some(guard) = &arm.guard {
                        let frag = self.expr(guard, level + 2);
                        lines.extend(frag.prelude);
                        lines.push(format!("{}if {} {{", indent(level + 2), frag.code));
                        lines.extend(self.block_lines(&arm.body, level + 3, tail));
                        if !matches!(tail, Tail::Return) {
                            lines.push(format!("{}{done} = true", indent(level + 3)));
                        }
                        lines.push(format!("{}}}", indent(level + 2)));
                    } else {
                        lines.extend(self.block_lines(&arm.body, level + 2, tail));
                        if !matches!(tail, Tail::Return) {
                            lines.push(format!("{}{done} = true", indent(level + 2)));
                        }
                    }
                    lines.push(format!("{pad}}}"));
                }
                IrPattern::Wildcard => {
                    catch_all |= arm.guard.is_none();
                    lines.push(format!("{pad}if !{done} {{"));
                    if let Some(guard) = &arm.guard {
                        let frag = self.expr(guard, level + 2);
                        lines.extend(frag.prelude);
                        lines.push(format!("{}if {} {{", indent(level + 2), frag.code));
                        lines.extend(self.block_lines(&arm.body, level + 3, tail));
                        if !matches!(tail, Tail::Return) {
                            lines.push(format!("{}{done} = true", indent(level + 3)));
                        }
                        lines.push(format!("{}}}", indent(level + 2)));
                    } else {
                        lines.extend(self.block_lines(&arm.body, level + 2, tail));
                        if !matches!(tail, Tail::Return) {
                            lines.push(format!("{}{done} = true", indent(level + 2)));
                        }
                    }
                    lines.push(format!("{pad}}}"));
                }
            }
            self.pop_scope();
        }

        if !catch_all {
            lines.push(format!("{pad}if !{done} {{"));
            lines.push(format!("{}panic(\"unreachable\")", indent(level + 1)));
            lines.push(format!("{pad}}}"));
        }
        if matches!(tail, Tail::Return) {
            lines.push(format!("{pad}panic(\"unreachable\")"));
        }

        lines
    }

    /// Lines that bind and run `core` when the nested pattern matches; when it
    /// does not, the enclosing `case` falls through to the next clause.
    fn pattern_block(
        &mut self,
        pattern: &IrPattern,
        value: &str,
        level: usize,
        scope: &ArmScope<'_>,
        core: Vec<String>,
    ) -> Vec<String> {
        self.pattern_block_at(pattern, value, level, scope, core, true)
    }

    fn pattern_block_at(
        &mut self,
        pattern: &IrPattern,
        value: &str,
        level: usize,
        scope: &ArmScope<'_>,
        core: Vec<String>,
        from_any: bool,
    ) -> Vec<String> {
        let pad = indent(level);
        match pattern {
            IrPattern::Wildcard => core,
            IrPattern::Binding { name, ty } => {
                let cast = if from_any {
                    self.cast(ty, value)
                } else {
                    value.to_string()
                };
                let local = self.declare(name);
                self.remember_ty(name, ty);
                let mut lines = vec![format!("{pad}{local} := {cast}")];
                if !scope.uses(name) {
                    lines.push(format!("{pad}_ = {local}"));
                }
                lines.extend(core);
                lines
            }
            IrPattern::Struct { ty, fields } => {
                // A payload is stored as `any`, so a struct inside one needs the
                // cast before its fields can be read.
                let base = if from_any {
                    self.cast(ty, value)
                } else {
                    value.to_string()
                };
                let mut inner = core;
                for (name, _field_ty, pattern) in fields.iter().rev() {
                    inner = self.pattern_block_at(
                        pattern,
                        &format!("{base}.{}", field_name(name)),
                        level,
                        scope,
                        inner,
                        false,
                    );
                }
                inner
            }
            IrPattern::Variant { variant, args, .. } => {
                // A payload is stored as `any`, so a nested variant needs the cast
                // before `.Tag`/`.Values` can be read.
                let scrutinee = if from_any {
                    format!("{value}.(lt.Variant)")
                } else {
                    value.to_string()
                };
                let mut lines = vec![format!("{pad}if {scrutinee}.Tag == {} {{", quote(variant))];
                let mut inner = core;
                for index in (0..args.len()).rev() {
                    inner = self.pattern_block_at(
                        &args[index],
                        &format!("{scrutinee}.Values[{index}]"),
                        level + 1,
                        scope,
                        inner,
                        true,
                    );
                }
                lines.extend(inner);
                lines.push(format!("{pad}}}"));
                lines
            }
            IrPattern::Literal { value: lit, ty } => {
                let lit_frag = self.expr(lit, level);
                let scrutinee = if from_any {
                    self.cast(ty, value)
                } else {
                    value.to_string()
                };
                let code = if go_scalar_eq(&Some(ty.clone())) {
                    format!("({scrutinee} == {})", lit_frag.code)
                } else {
                    format!("lt.Eq({scrutinee}, {})", lit_frag.code)
                };
                let mut lines = vec![format!("{pad}if {code} {{")];
                lines.extend(
                    lit_frag
                        .prelude
                        .into_iter()
                        .map(|line| format!("{}{line}", indent(level + 1))),
                );
                lines.extend(core);
                lines.push(format!("{pad}}}"));
                lines
            }
        }
    }

    // ---------------------------------------------------------- expressions

    fn expr(&mut self, expr: &IrExpr, level: usize) -> Frag {
        match expr {
            IrExpr::Int(value) => Frag {
                prelude: Vec::new(),
                // Explicit conversion: an untyped constant would infer `int`
                // inside generic constructors such as `lt.Some(1)`.
                code: format!("int64({value})"),
            },
            IrExpr::FixedInt { ty, bits } => Frag {
                prelude: Vec::new(),
                code: go_fixed_literal(*ty, *bits),
            },
            IrExpr::Decimal(value) => {
                let bits = value.coef as u128;
                let lo = bits as u64;
                let hi = (bits >> 64) as u64 as i64;
                Frag {
                    prelude: Vec::new(),
                    code: format!(
                        "lt.Decimal{{Lo: 0x{lo:x}, Hi: {hi}, Scale: {}}}",
                        value.scale
                    ),
                }
            }
            IrExpr::DecimalFixed { value, ty } => {
                let (scale, width) = match ty {
                    Ty::DecimalFixed { scale, width } => (*scale, *width),
                    _ => (0, lt_hir::DecimalWidth::I128),
                };
                let name = format!("lt.Decimal{}{}", scale, width.name());
                let code = match width {
                    lt_hir::DecimalWidth::I64 => {
                        format!("{name}(int64({}))", value.coef)
                    }
                    lt_hir::DecimalWidth::I128 => {
                        let bits = value.coef as u128;
                        let lo = bits as u64;
                        let hi = (bits >> 64) as u64;
                        format!("{name}(lt.I128FromBits(0x{hi:016x}, 0x{lo:016x}))")
                    }
                };
                Frag {
                    prelude: Vec::new(),
                    code,
                }
            }
            IrExpr::WrapFnPtr { value, .. } => self.expr(value, level),
            IrExpr::FnRef { module, name, .. } => {
                let callee = self.fn_target(*module, name);
                self.use_module(*module);
                let code = self.qualify(*module, &callee);
                Frag {
                    prelude: Vec::new(),
                    code,
                }
            }
            IrExpr::Str { value, ty } => Frag {
                prelude: Vec::new(),
                code: match ty {
                    Ty::Text(TextType::Ascii) => format!("lt.Ascii({})", quote(value)),
                    Ty::Text(TextType::Utf8) => format!("lt.Utf8({})", quote(value)),
                    Ty::Text(TextType::Utf16) => "lt.Utf16(nil)".to_string(),
                    Ty::Text(TextType::Utf32) => "lt.Utf32(nil)".to_string(),
                    _ => quote(value),
                },
            },
            IrExpr::Bytes { value, .. } => Frag {
                prelude: Vec::new(),
                code: if value.is_empty() {
                    "[]byte{}".to_string()
                } else {
                    format!(
                        "[]byte{{{}}}",
                        value
                            .iter()
                            .map(|byte| format!("0x{byte:02x}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                },
            },
            IrExpr::Bool(value) => Frag {
                prelude: Vec::new(),
                code: value.to_string(),
            },
            IrExpr::Var(name) => Frag {
                prelude: Vec::new(),
                code: self.resolve(name),
            },
            IrExpr::BindingRef { module, name, ty } => {
                let target = self.binding_target(*module, name);
                self.use_module(*module);
                let code = self.qualify(*module, &target);
                let ty = ty.clone();
                let code = self.copy_expr(&ty, &code);
                Frag {
                    prelude: Vec::new(),
                    code,
                }
            }
            IrExpr::List { items, ty } => {
                // A container always holds runtime values, so a plain element
                // (only possible in a usage example) is converted back.
                let mut prelude = Vec::new();
                let rendered: Vec<String> = items
                    .iter()
                    .map(|item| {
                        let frag = self.expr(item, level);
                        prelude.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                let code = match ty {
                    Ty::List(inner) => {
                        let element = self.type_ref(inner);
                        format!("[]{element}{{{}}}", rendered.join(", "))
                    }
                    Ty::Array(inner, dims) => {
                        let element = if dims.len() == 1 {
                            (**inner).clone()
                        } else {
                            Ty::Array(inner.clone(), dims[1..].to_vec())
                        };
                        let element = self.type_ref(&element);
                        format!("[{0}]{element}{{{1}}}", dims[0], rendered.join(", "))
                    }
                    _ => format!("[]any{{{}}}", rendered.join(", ")),
                };
                Frag { prelude, code }
            }
            IrExpr::MapFrom {
                entries,
                key_ty,
                value_ty,
                prelude,
                ty,
            } => {
                self.use_module(*prelude);
                let frag = self.expr(entries, level);
                let key = self.type_ref(key_ty);
                let value = self.type_ref(value_ty);
                let entry = self.struct_target(*prelude, "Entry");
                let entry = self.qualify(*prelude, &entry);
                let call = match ty {
                    Ty::Map(k, _) if self.native_key(k) => "lt.NativeMapFrom",
                    _ => "lt.MapFrom",
                };
                Frag {
                    prelude: frag.prelude,
                    code: format!(
                        "{call}[{key}, {value}, {entry}[{key}, {value}]]({}, func(entry {entry}[{key}, {value}]) {key} {{ return entry.Key }}, func(entry {entry}[{key}, {value}]) {value} {{ return entry.Value }})",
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
                    let v = |name: &str| {
                        let target = self.variant_target(*prelude, "Value", name);
                        self.qualify(*prelude, &target)
                    };
                    format!(
                        "lt.JSONParse({}, lt.ValueFactory{{Null: {}, Bool: {}, Int: {}, Number: {}, Str: {}, Array: {}, Object: {}}})",
                        rendered.join(", "),
                        v("Null"),
                        v("Bool"),
                        v("Int"),
                        v("Number"),
                        v("Str"),
                        v("Array"),
                        v("Object")
                    )
                } else if *pretty {
                    format!("lt.JSONPretty({}, {})", rendered[0], rendered[1])
                } else {
                    format!("lt.JSONStringify({})", rendered.join(", "))
                };
                Frag {
                    prelude: prelude_lines,
                    code,
                }
            }
            IrExpr::DictLit { entries, ty } => {
                let value = match ty {
                    Ty::Dict(value) => self.type_ref(value),
                    _ => "any".to_string(),
                };
                let mut prelude = Vec::new();
                let rendered: Vec<String> = entries
                    .iter()
                    .map(|(key, value)| {
                        let key_frag = self.expr(key, level);
                        prelude.extend(key_frag.prelude);
                        let value_frag = self.expr(value, level);
                        prelude.extend(value_frag.prelude);
                        format!("{{Key: {}, Value: {}}}", key_frag.code, value_frag.code)
                    })
                    .collect();
                Frag {
                    prelude,
                    code: format!(
                        "lt.NewDict([]lt.DictEntry[{value}]{{{}}})",
                        rendered.join(", ")
                    ),
                }
            }
            IrExpr::EmptyCollection { ty } => {
                let code = match ty {
                    Ty::Bytes => "lt.BytesEmpty()".to_string(),
                    Ty::List(inner) => {
                        let inner_ref = self.type_ref(inner);
                        format!("[]{inner_ref}{{}}")
                    }
                    Ty::Dict(value) => {
                        let value_ref = self.type_ref(value);
                        format!("lt.NewDict([]lt.DictEntry[{value_ref}]{{}})")
                    }
                    Ty::Map(key, value) => {
                        let key_ref = self.type_ref(key);
                        let value_ref = self.type_ref(value);
                        if self.native_key(key) {
                            format!("map[{key_ref}]{value_ref}{{}}")
                        } else {
                            format!("lt.NewMap[{key_ref}, {value_ref}]()")
                        }
                    }
                    Ty::Set(inner) => {
                        let inner_ref = self.type_ref(inner);
                        if self.native_key(inner) {
                            format!("map[{inner_ref}]struct{{}}{{}}")
                        } else {
                            format!("lt.NewSet[{inner_ref}]()")
                        }
                    }
                    _ => "[]any{}".to_string(),
                };
                Frag {
                    prelude: Vec::new(),
                    code,
                }
            }
            IrExpr::Field { base, name, ty: _ }
            | IrExpr::Upcast {
                value: base,
                field: name,
                ty: _,
            } => {
                let frag = self.expr(base, level);
                let code = format!("{}.{}", frag.code, field_name(name));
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
                let constructor = format!("New{}", self.struct_target(*module, strukt));
                // An argument may erase a type parameter (`Option<T>`), so the
                // instantiation is spelled out.
                let type_args = match ty {
                    Ty::Named(_, type_args)
                        if !type_args.is_empty()
                            && !type_args
                                .iter()
                                .any(|arg| matches!(arg, Ty::Var(_) | Ty::Error)) =>
                    {
                        let rendered: Vec<String> =
                            type_args.iter().map(|arg| self.type_ref(arg)).collect();
                        format!("[{}]", rendered.join(", "))
                    }
                    _ => String::new(),
                };
                self.use_module(*module);
                let reference = self.qualify(*module, &constructor);
                let mut prelude = Vec::new();
                let rendered: Vec<String> = args
                    .iter()
                    .map(|(_, value)| {
                        let frag = self.expr(value, level);
                        prelude.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                Frag {
                    prelude,
                    code: format!("{reference}{type_args}({})", rendered.join(", ")),
                }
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
                let code = match target {
                    VariantRef::Option => {
                        if variant == "Some" {
                            format!("lt.Some({})", rendered.join(", "))
                        } else {
                            "lt.None()".to_string()
                        }
                    }
                    VariantRef::Result => {
                        if variant == "Ok" {
                            format!("lt.Ok({})", rendered.join(", "))
                        } else {
                            format!("lt.Err({})", rendered.join(", "))
                        }
                    }
                    VariantRef::Enum { module, name } => {
                        let reference = self.variant_ref(*module, name, variant);
                        if rendered.is_empty() {
                            reference
                        } else {
                            // Go cannot infer type arguments when the payload erases
                            // a type parameter (Option/Result/nested enums), so pass
                            // the enum's resolved arguments explicitly.
                            let type_args = match ty {
                                Ty::Named(_, args) if !args.is_empty() => {
                                    let rendered: Vec<String> =
                                        args.iter().map(|arg| self.type_ref(arg)).collect();
                                    format!("[{}]", rendered.join(", "))
                                }
                                _ => String::new(),
                            };
                            format!("{reference}{type_args}({})", rendered.join(", "))
                        }
                    }
                };
                Frag { prelude, code }
            }
            IrExpr::FnCall {
                module,
                name,
                args,
                type_args,
                ty,
                impl_name,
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
                if let Some(symbol) = impl_name {
                    let code = format!("{symbol}({})", rendered.join(", "));
                    let code = if matches!(ty, Ty::Unit) {
                        unit_value_expr(&code)
                    } else {
                        code
                    };
                    return Frag { prelude, code };
                }
                let callee = self.fn_target(*module, name);
                self.use_module(*module);
                let target = self.qualify(*module, &callee);
                let type_args = if type_args.is_empty() || type_args.iter().any(unresolved_ty) {
                    String::new()
                } else {
                    let rendered: Vec<String> =
                        type_args.iter().map(|arg| self.type_ref(arg)).collect();
                    format!("[{}]", rendered.join(", "))
                };
                let call = format!("{target}{type_args}({})", rendered.join(", "));
                let code = if matches!(ty, Ty::Unit) {
                    unit_value_expr(&call)
                } else {
                    call
                };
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
                let receiver_ty = recv_ty.clone();
                let result_ty = ty.clone();
                let code = self.builtin(*kind, &recv.code, &receiver_ty, &result_ty, &rendered);
                let code = if matches!(ty, Ty::Unit) {
                    unit_value_expr(&code)
                } else {
                    code
                };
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
                    // Evaluate both arguments once, left to right, so the
                    // needle is not repeated by the condition and message.
                    let pad = indent(level);
                    let hay = self.temp("hay");
                    let needle = self.temp("needle");
                    prelude.push(format!("{pad}{hay} := {}", rendered[0]));
                    prelude.push(format!("{pad}{needle} := {}", rendered[1]));
                    let cond = match &hay_ty {
                        Ty::Text(_) => format!("lt.Utf8Contains({hay}, {needle})"),
                        Ty::List(_) => format!("lt.ListContains({hay}, {needle})"),
                        Ty::Set(inner) => {
                            if self.native_key(inner) {
                                format!("lt.SetContains({hay}, {needle})")
                            } else {
                                format!("{hay}.Contains({needle})")
                            }
                        }
                        Ty::Map(key, _) => {
                            if self.native_key(key) {
                                format!("lt.MapContainsKey({hay}, {needle})")
                            } else {
                                format!("{hay}.ContainsKey({needle})")
                            }
                        }
                        Ty::Dict(_) => format!("{hay}.ContainsKey({needle})"),
                        _ => "false".to_string(),
                    };
                    return Frag {
                        prelude,
                        code: format!("lt.ExpectContains({cond}, {needle})"),
                    };
                }
                let function = match name.as_str() {
                    "eq" | "equal" => "ExpectEqual",
                    "not_equal" => "ExpectNotEqual",
                    "true" => "ExpectTrue",
                    "false" => "ExpectFalse",
                    "some" => "ExpectSome",
                    "none" => "ExpectNone",
                    "ok" => "ExpectOk",
                    "err" => "ExpectErr",
                    other => other,
                };
                Frag {
                    prelude,
                    code: format!("lt.{function}({})", rendered.join(", ")),
                }
            }
            IrExpr::Print { value } => {
                let frag = self.expr(value, level);
                // Plain values implement `fmt.Stringer`, so the language's own
                // printer renders them.
                let code = match self.expr_ty(value) {
                    Some(ty) if self.needs_typed_display(&ty) => {
                        format!("fmt.Println({})", self.typed_disp(&ty, &frag.code))
                    }
                    Some(ty) if self.has_stringer(&ty) => {
                        format!("fmt.Println({})", frag.code)
                    }
                    _ => format!("lt.Print({})", frag.code),
                };
                Frag {
                    prelude: frag.prelude,
                    code,
                }
            }
            IrExpr::ToStr { value, out, .. } => {
                let frag = self.expr(value, level);
                let code = match self.expr_ty(value) {
                    Some(ty) if self.needs_typed_display(&ty) => self.typed_disp(&ty, &frag.code),
                    Some(ty) if self.has_stringer(&ty) => {
                        format!("fmt.Sprint({})", frag.code)
                    }
                    _ => format!("lt.Disp({})", frag.code),
                };
                let code = match out {
                    Ty::Text(TextType::Utf8) => format!("lt.Utf8({code})"),
                    Ty::Text(TextType::Ascii) => format!("lt.Ascii({code})"),
                    _ => code,
                };
                Frag {
                    prelude: frag.prelude,
                    code,
                }
            }
            IrExpr::Template { parts, exprs, ty } => {
                let mut prelude = Vec::new();
                let mut code = quote(parts.first().map(String::as_str).unwrap_or(""));
                for (index, inner) in exprs.iter().enumerate() {
                    let frag = self.expr(inner, level);
                    prelude.extend(frag.prelude);
                    let inner_ty = self.expr_ty(inner);
                    if let Some(ty) = inner_ty.as_ref().filter(|ty| self.needs_typed_display(ty)) {
                        code.push_str(&format!(" + {}", self.typed_disp(ty, &frag.code)));
                    } else if inner_ty.as_ref().is_some_and(|ty| self.has_stringer(ty)) {
                        code.push_str(&format!(" + fmt.Sprint({})", frag.code));
                    } else {
                        code.push_str(&format!(" + lt.Disp({})", frag.code));
                    }
                    if let Some(part) = parts.get(index + 1) {
                        if !part.is_empty() {
                            code.push_str(&format!(" + {}", quote(part)));
                        }
                    }
                }
                let code = match ty {
                    Ty::Text(TextType::Utf8) => format!("lt.Utf8({code})"),
                    Ty::Text(TextType::Ascii) => format!("lt.Ascii({code})"),
                    _ => code,
                };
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
                let error_tag = match source_ty {
                    Ty::Option(_) => "none",
                    _ => "err",
                };
                prelude.push(format!("{pad}{temp} := {}", frag.code));
                prelude.push(format!("{pad}if {temp}.Tag == {} {{", quote(error_tag)));
                prelude.push(format!("{}return {temp}", indent(level + 1)));
                prelude.push(format!("{pad}}}"));
                let inner = self.cast(ty, &format!("{temp}.Values[0]"));
                Frag {
                    prelude,
                    code: inner,
                }
            }
            IrExpr::If { ty, .. } => {
                let target = self.temp("if");
                let pad = indent(level);
                let declared = self.type_ref(ty);
                let mut prelude = vec![format!("{pad}var {target} {declared}")];
                prelude.extend(self.if_stmt(expr, level, &Tail::Assign(target.clone())));
                Frag {
                    prelude,
                    code: target,
                }
            }
            IrExpr::Match { ty, .. } => {
                let target = self.temp("match");
                let pad = indent(level);
                let declared = self.type_ref(ty);
                let mut prelude = vec![format!("{pad}var {target} {declared}")];
                prelude.extend(self.match_stmt(expr, level, &Tail::Assign(target.clone())));
                Frag {
                    prelude,
                    code: target,
                }
            }
            IrExpr::Bin {
                op,
                lhs,
                rhs,
                ty: _,
            } => {
                // Comparisons report a Bool result; the scalar rules depend on
                // the operand type.
                let operand_ty = self.expr_ty(lhs);
                // `&&`/`||` short-circuit: the right operand's prelude must not
                // run when the left side already decides the result.
                if matches!(op, BinOp::And | BinOp::Or) {
                    let left = self.expr(lhs, level);
                    let right = self.expr(rhs, level + 1);
                    if right.prelude.is_empty() {
                        let mut prelude = left.prelude;
                        prelude.extend(right.prelude);
                        let code = match op {
                            BinOp::And => format!("({} && {})", left.code, right.code),
                            _ => format!("({} || {})", left.code, right.code),
                        };
                        return Frag { prelude, code };
                    }
                    let is_and = matches!(op, BinOp::And);
                    let temp = self.temp(if is_and { "and" } else { "or" });
                    let pad = indent(level);
                    let inner = indent(level + 1);
                    let mut prelude = left.prelude;
                    if is_and {
                        prelude.push(format!("{pad}{temp} := false"));
                        prelude.push(format!("{pad}if {} {{", unwrap_condition(&left.code)));
                    } else {
                        prelude.push(format!("{pad}{temp} := {}", left.code));
                        prelude.push(format!("{pad}if !{temp} {{"));
                    }
                    prelude.extend(right.prelude);
                    prelude.push(format!("{inner}{temp} = {}", right.code));
                    prelude.push(format!("{pad}}}"));
                    return Frag {
                        prelude,
                        code: temp,
                    };
                }
                let left = self.expr(lhs, level);
                let right = self.expr(rhs, level);
                let mut prelude = left.prelude;
                prelude.extend(right.prelude);
                let code = match op {
                    BinOp::Add => format!("({} + {})", left.code, right.code),
                    BinOp::Sub => format!("({} - {})", left.code, right.code),
                    BinOp::Mul => format!("({} * {})", left.code, right.code),
                    BinOp::Div => format!("({} / {})", left.code, right.code),
                    BinOp::Rem => format!("({} % {})", left.code, right.code),
                    // A scalar compares natively; a record still needs the
                    // structural `lt.Eq`.
                    BinOp::Eq if go_scalar_eq(&operand_ty) => {
                        format!("({} == {})", left.code, right.code)
                    }
                    BinOp::Ne if go_scalar_eq(&operand_ty) => {
                        format!("({} != {})", left.code, right.code)
                    }
                    BinOp::Eq => format!("lt.Eq({}, {})", left.code, right.code),
                    BinOp::Ne => format!("!lt.Eq({}, {})", left.code, right.code),
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
                        if go_scalar_order(&operand_ty) =>
                    {
                        let symbol = match op {
                            BinOp::Lt => "<",
                            BinOp::Le => "<=",
                            BinOp::Gt => ">",
                            _ => ">=",
                        };
                        format!(
                            "({left} {symbol} {right})",
                            left = left.code,
                            right = right.code
                        )
                    }
                    BinOp::Lt => format!("(lt.Cmp({}, {}) < 0)", left.code, right.code),
                    BinOp::Le => format!("(lt.Cmp({}, {}) <= 0)", left.code, right.code),
                    BinOp::Gt => format!("(lt.Cmp({}, {}) > 0)", left.code, right.code),
                    BinOp::Ge => format!("(lt.Cmp({}, {}) >= 0)", left.code, right.code),
                    BinOp::And => format!("({} && {})", left.code, right.code),
                    BinOp::Or => format!("({} || {})", left.code, right.code),
                };
                Frag { prelude, code }
            }
            IrExpr::Un { op, value, .. } => {
                let frag = self.expr(value, level);
                let code = match op {
                    UnOp::Not => format!("(!{})", frag.code),
                    UnOp::Neg => format!("(-{})", frag.code),
                };
                Frag {
                    prelude: frag.prelude,
                    code,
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
                let less = self.variant_target(*prelude, "Ordering", "Less");
                let less = self.qualify(*prelude, &less);
                let equal = self.variant_target(*prelude, "Ordering", "Equal");
                let equal = self.qualify(*prelude, &equal);
                let greater = self.variant_target(*prelude, "Ordering", "Greater");
                let greater = self.qualify(*prelude, &greater);
                Frag {
                    prelude: prelude_lines,
                    code: format!(
                        "lt.OrderingOf(lt.Cmp({}, {}), {less}, {equal}, {greater})",
                        left_frag.code, right_frag.code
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
                let call = format!("{}({})", callee_frag.code, rendered.join(", "));
                let code = if matches!(ty, Ty::Unit) {
                    unit_value_expr(&call)
                } else {
                    call
                };
                Frag { prelude, code }
            }
            IrExpr::Lambda { params, ret, body } => {
                self.push_scope();
                for param in params {
                    self.declare(&param.name);
                    self.remember_ty(&param.name, &param.ty);
                }
                let body = body.clone();
                let rendered: Vec<String> = params
                    .iter()
                    .map(|param| {
                        let ty = self.type_ref(&param.ty);
                        format!("{} {}", self.resolve(&param.name), ty)
                    })
                    .collect();
                let unit_ret = matches!(ret, Ty::Unit);
                let ret = self.ret_type(ret);
                let mut out = format!("func({}){} {{", rendered.join(", "), render_return(&ret));
                match &body {
                    IrLambdaBody::Expr(expr) => {
                        let lines = if unit_ret {
                            self.expr_statement_lines(expr, level + 1)
                        } else {
                            let frag = self.expr(expr, level + 1);
                            let mut lines = frag.prelude;
                            lines.push(format!("{}return {}", indent(level + 1), frag.code));
                            lines
                        };
                        for line in lines {
                            out.push('\n');
                            out.push_str(&line);
                        }
                        out.push('\n');
                        out.push_str(&indent(level));
                        out.push('}');
                    }
                    IrLambdaBody::Block(block) => {
                        let tail = if unit_ret { Tail::Plain } else { Tail::Return };
                        for line in self.block_lines_in_scope(block, level + 1, &tail) {
                            out.push('\n');
                            out.push_str(&line);
                        }
                        out.push('\n');
                        out.push_str(&indent(level));
                        out.push('}');
                    }
                }
                self.pop_scope();
                Frag {
                    prelude: Vec::new(),
                    code: out,
                }
            }
        }
    }

    /// Emit a call to the runtime helper for `kind`.
    fn builtin(
        &mut self,
        kind: Builtin,
        recv: &str,
        recv_ty: &Ty,
        result_ty: &Ty,
        args: &[String],
    ) -> String {
        let method = |name: &str| format!("{recv}.{}({})", name, args.join(", "));
        let option_inner = || match recv_ty {
            Ty::Option(inner) => (**inner).clone(),
            _ => Ty::Error,
        };
        let option_result = || match result_ty {
            Ty::Option(inner) => (**inner).clone(),
            _ => Ty::Error,
        };
        let result_ok = || match recv_ty {
            Ty::Result(ok, _) => (**ok).clone(),
            _ => Ty::Error,
        };
        let result_err = || match recv_ty {
            Ty::Result(_, err) => (**err).clone(),
            _ => Ty::Error,
        };
        let result_mapped = || match result_ty {
            Ty::Result(ok, _) => (**ok).clone(),
            _ => Ty::Error,
        };
        let result_mapped_err = || match result_ty {
            Ty::Result(_, err) => (**err).clone(),
            _ => Ty::Error,
        };
        let list_element = || match recv_ty {
            Ty::List(inner) => (**inner).clone(),
            _ => Ty::Error,
        };
        let list_mapped = || match result_ty {
            Ty::List(inner) => (**inner).clone(),
            _ => Ty::Error,
        };
        let map_native = match recv_ty {
            Ty::Map(key, _) => self.native_key(key),
            _ => false,
        };
        let set_native = match recv_ty {
            Ty::Set(inner) => self.native_key(inner),
            _ => false,
        };

        match kind {
            Builtin::FixedAdd(k) => go_fixed_arith("Add", k, recv, &args.join(", ")),
            Builtin::FixedSub(k) => go_fixed_arith("Sub", k, recv, &args.join(", ")),
            Builtin::FixedMul(k) => go_fixed_arith("Mul", k, recv, &args.join(", ")),
            Builtin::FixedDiv(k) => go_fixed_arith("Div", k, recv, &args.join(", ")),
            Builtin::FixedRem(k) => go_fixed_arith("Rem", k, recv, &args.join(", ")),
            Builtin::FixedNeg(k) => go_fixed_neg(k, recv),
            Builtin::FixedBitAnd(k) => go_fixed_bit("And", k, recv, &args.join(", ")),
            Builtin::FixedBitOr(k) => go_fixed_bit("Or", k, recv, &args.join(", ")),
            Builtin::FixedBitXor(k) => go_fixed_bit("Xor", k, recv, &args.join(", ")),
            Builtin::FixedBitNot(k) => go_fixed_bit_not(k, recv),
            Builtin::FixedShl(k) => go_fixed_shift("Shl", k, recv, &args.join(", ")),
            Builtin::FixedShr(k) => go_fixed_shift("Shr", k, recv, &args.join(", ")),
            Builtin::FixedTo { from, to } => go_fixed_to(recv, from, to),
            Builtin::FixedTryTo { from, to } => go_fixed_try_to(recv, from, to),
            Builtin::BytesGetEndian {
                bits,
                signed,
                little,
            } => {
                let target = fixed_int_for(bits, signed).unwrap_or(FixedInt::U8);
                let offset = args.first().cloned().unwrap_or_default();
                if target.bits() <= 64 {
                    let kind = if signed {
                        "BytesGetSigned"
                    } else {
                        "BytesGetUnsigned"
                    };
                    format!(
                        "lt.{kind}[{}]({recv}, uint64({offset}), {}, {little})",
                        go_fixed_type(target),
                        bits
                    )
                } else if signed {
                    format!("lt.BytesGetI128({recv}, uint64({offset}), {little})")
                } else {
                    format!("lt.BytesGetU128({recv}, uint64({offset}), {little})")
                }
            }
            Builtin::BytesPutEndian {
                bits,
                signed,
                little,
            } => {
                let target = fixed_int_for(bits, signed).unwrap_or(FixedInt::U8);
                let offset = args.first().cloned().unwrap_or_default();
                let value = args.get(1).cloned().unwrap_or_default();
                if target.bits() <= 64 {
                    let kind = if signed {
                        "BytesPutSigned"
                    } else {
                        "BytesPutUnsigned"
                    };
                    format!(
                        "lt.{kind}[{}]({recv}, uint64({offset}), {value}, {}, {little})",
                        go_fixed_type(target),
                        bits
                    )
                } else if signed {
                    format!("lt.BytesPutI128({recv}, uint64({offset}), {value}, {little})")
                } else {
                    format!("lt.BytesPutU128({recv}, uint64({offset}), {value}, {little})")
                }
            }
            Builtin::BytesFromStr => format!("lt.BytesFromStr({recv})"),
            Builtin::BytesToStr => format!("lt.BytesToStr({recv})"),
            Builtin::BytesLen => format!("lt.BytesLen({recv})"),
            Builtin::BytesGet => format!("lt.BytesGet({recv}, {})", args.join(", ")),
            Builtin::BytesSlice => format!("lt.BytesSlice({recv}, {})", args.join(", ")),
            Builtin::BytesConcat => format!("lt.BytesConcat({recv}, {})", args.join(", ")),
            Builtin::TextLen => {
                let kind = go_text_kind_from_ty(recv_ty);
                format!("lt.{}({recv})", go_text_function_for_name(kind, "Len"))
            }
            Builtin::TextSlice => {
                let kind = go_text_kind_from_ty(recv_ty);
                format!(
                    "lt.{}({recv}, {})",
                    go_text_function_for_name(kind, "Slice"),
                    args.join(", ")
                )
            }
            Builtin::TextGet => {
                let kind = go_text_kind_from_ty(recv_ty);
                format!(
                    "lt.{}({recv}, {})",
                    go_text_function_for_name(kind, "Get"),
                    args.join(", ")
                )
            }
            Builtin::TextChars => {
                let kind = go_text_kind_from_ty(recv_ty);
                format!("lt.{}({recv})", go_text_function_for_name(kind, "Chars"))
            }
            Builtin::TextIndex => {
                let kind = go_text_kind_from_ty(recv_ty);
                format!(
                    "lt.{}({recv}, {})",
                    go_text_function_for_name(kind, "Index"),
                    args.join(", ")
                )
            }
            Builtin::TextConvert { from, to } => format!(
                "lt.TextConvert({}, {}, {recv})",
                quote(go_text_kind(from)),
                quote(go_text_kind(to))
            ),
            Builtin::TextToBytes {
                from,
                endian,
                optional,
            } => {
                let function = if optional {
                    "TextToBytes"
                } else {
                    "TextToBytesRaw"
                };
                format!(
                    "lt.{function}({}, {}, {recv})",
                    quote(go_text_kind(from)),
                    quote(go_endian_name(endian))
                )
            }
            Builtin::BytesToText { to, endian } => format!(
                "lt.BytesToText({}, {}, {recv})",
                quote(go_text_kind(to)),
                quote(go_endian_name(endian))
            ),
            Builtin::LegacyStrToUtf8 => format!("lt.Utf8({recv})"),
            Builtin::Utf8ToLegacyStr => format!("string({recv})"),
            Builtin::StrLen => {
                if matches!(recv_ty, Ty::Text(_)) {
                    format!("lt.Utf8Len({recv})")
                } else {
                    format!("lt.StrLen({recv})")
                }
            }
            Builtin::StrChar => {
                if matches!(recv_ty, Ty::Text(_)) {
                    format!("lt.Utf8Index({recv}, {})", args.join(", "))
                } else {
                    format!("lt.StrChar({recv}, {})", args.join(", "))
                }
            }
            Builtin::SetItems => {
                if set_native {
                    format!("lt.SetItems({recv})")
                } else {
                    format!("{recv}.Items")
                }
            }
            Builtin::StrTrim => {
                if matches!(recv_ty, Ty::Text(_)) {
                    format!("lt.Utf8Trim({recv})")
                } else {
                    format!("lt.StrTrim({recv})")
                }
            }
            Builtin::StrTrimIndent => {
                if matches!(recv_ty, Ty::Text(_)) {
                    format!("lt.Utf8TrimIndent({recv})")
                } else {
                    format!("lt.StrTrimIndent({recv})")
                }
            }
            Builtin::StrLower => {
                if matches!(recv_ty, Ty::Text(_)) {
                    format!("lt.Utf8Lower({recv})")
                } else {
                    format!("lt.StrLower({recv})")
                }
            }
            Builtin::StrUpper => {
                if matches!(recv_ty, Ty::Text(_)) {
                    format!("lt.Utf8Upper({recv})")
                } else {
                    format!("lt.StrUpper({recv})")
                }
            }
            Builtin::StrSplit => {
                if matches!(recv_ty, Ty::Text(_)) {
                    format!("lt.Utf8Split({recv}, {})", args.join(", "))
                } else {
                    format!("lt.StrSplit({recv}, {})", args.join(", "))
                }
            }
            Builtin::StrStartsWith => {
                if matches!(recv_ty, Ty::Text(_)) {
                    format!("lt.Utf8StartsWith({recv}, {})", args.join(", "))
                } else {
                    format!("lt.StrStartsWith({recv}, {})", args.join(", "))
                }
            }
            Builtin::StrEndsWith => {
                if matches!(recv_ty, Ty::Text(_)) {
                    format!("lt.Utf8EndsWith({recv}, {})", args.join(", "))
                } else {
                    format!("lt.StrEndsWith({recv}, {})", args.join(", "))
                }
            }
            Builtin::StrContains => {
                if matches!(recv_ty, Ty::Text(_)) {
                    format!("lt.Utf8Contains({recv}, {})", args.join(", "))
                } else {
                    format!("lt.StrContains({recv}, {})", args.join(", "))
                }
            }
            Builtin::StrReplace => {
                if matches!(recv_ty, Ty::Text(_)) {
                    format!("lt.Utf8Replace({recv}, {})", args.join(", "))
                } else {
                    format!("lt.StrReplace({recv}, {})", args.join(", "))
                }
            }
            Builtin::StrSlice => {
                if matches!(recv_ty, Ty::Text(_)) {
                    format!("lt.Utf8Slice({recv}, {})", args.join(", "))
                } else {
                    format!("lt.StrSlice({recv}, {})", args.join(", "))
                }
            }
            Builtin::StrChars => {
                if matches!(recv_ty, Ty::Text(_)) {
                    format!("lt.Utf8Chars({recv})")
                } else {
                    format!("lt.StrChars({recv})")
                }
            }
            Builtin::StrParseInt => {
                if matches!(recv_ty, Ty::Text(_)) {
                    format!("lt.Utf8ParseInt({recv})")
                } else {
                    format!("lt.StrParseInt({recv})")
                }
            }
            Builtin::StrParseDecimal => {
                if matches!(recv_ty, Ty::Text(_)) {
                    if let Ty::Option(inner) = result_ty {
                        if let Ty::DecimalFixed { scale, width } = inner.as_ref() {
                            let call = format!(
                                "lt.DecimalFixedParse(string({recv}), {scale}, {})",
                                width.bits()
                            );
                            return go_decimal_wrap(result_ty, &call);
                        }
                    }
                }
                format!("lt.DecimalParse(string({recv}))")
            }
            Builtin::StrParseBool => format!("lt.Utf8ParseBool({recv})"),
            Builtin::StrParseFixed(kind) => format!(
                "lt.Utf8ParseFixed({recv}, {}, {})",
                kind.bits(),
                if kind.signed() { "true" } else { "false" }
            ),
            Builtin::HexEncode => format!("lt.HexEncode({recv})"),
            Builtin::HexDecode => format!("lt.HexDecode({recv})"),
            Builtin::Base64Encode => format!("lt.Base64Encode({recv})"),
            Builtin::Base64Decode => format!("lt.Base64Decode({recv})"),
            Builtin::StrByteLen => format!("lt.Utf8ByteLen({recv})"),
            Builtin::StrUtf16Len => format!("lt.Utf8Utf16Len({recv})"),
            Builtin::StrFind => format!("lt.Utf8Find({recv}, {})", args.join(", ")),
            Builtin::StrLines => format!("lt.Utf8Lines({recv})"),
            Builtin::StrRepeat => format!("lt.Utf8Repeat({recv}, {})", args.join(", ")),
            Builtin::FixedAbs(k) => go_fixed_abs(k, recv),
            Builtin::IntAdd => format!("lt.IntAdd({recv}, {})", args.join(", ")),
            Builtin::IntSub => format!("lt.IntSub({recv}, {})", args.join(", ")),
            Builtin::IntMul => format!("lt.IntMul({recv}, {})", args.join(", ")),
            Builtin::IntDiv => format!("lt.IntDiv({recv}, {})", args.join(", ")),
            Builtin::IntRem => format!("lt.IntRem({recv}, {})", args.join(", ")),
            Builtin::IntNeg => format!("lt.IntNeg({recv})"),
            Builtin::DecimalFromInt => format!("lt.DecimalFromInt({recv})"),
            Builtin::DecimalToInt => format!("lt.DecimalToInt({recv})"),
            Builtin::DecimalScale => format!("lt.DecimalScale({recv})"),
            Builtin::DecimalAdd => format!("lt.DecimalAdd({recv}, {})", args.join(", ")),
            Builtin::DecimalSub => format!("lt.DecimalSub({recv}, {})", args.join(", ")),
            Builtin::DecimalMul => format!("lt.DecimalMul({recv}, {})", args.join(", ")),
            Builtin::DecimalDiv => format!("lt.DecimalDiv({recv}, {})", args.join(", ")),
            Builtin::DecimalRem => format!("lt.DecimalRem({recv}, {})", args.join(", ")),
            Builtin::DecimalNeg => format!("lt.DecimalNeg({recv})"),
            Builtin::DecimalAbs => format!("lt.DecimalAbs({recv})"),
            Builtin::DecimalRound => format!("lt.DecimalRound({recv}, {})", args.join(", ")),
            Builtin::DecimalAddRound => format!("lt.DecimalAddRound({recv}, {})", args.join(", ")),
            Builtin::DecimalSubRound => format!("lt.DecimalSubRound({recv}, {})", args.join(", ")),
            Builtin::DecimalMulRound => format!("lt.DecimalMulRound({recv}, {})", args.join(", ")),
            Builtin::DecimalDivRound => format!("lt.DecimalDivRound({recv}, {})", args.join(", ")),
            Builtin::DecimalFixedFromInt { scale, width, from } => {
                let source = match (from.bits() <= 64, from.signed()) {
                    (true, true) => format!("lt.I128FromInt64(int64({recv}))"),
                    (true, false) => format!("lt.I128FromUint64(uint64({recv}))"),
                    (false, true) => format!("lt.I128({recv})"),
                    (false, false) => format!("lt.U128ToI128(lt.U128({recv}))"),
                };
                let call = format!(
                    "lt.DecimalFixedFromInt({source}, {}, {scale}, {})",
                    from.signed(),
                    width.bits()
                );
                go_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedFromJsonNumber { scale, width } => {
                let call = format!(
                    "lt.DecimalFixedParse(string({recv}), {scale}, {})",
                    width.bits()
                );
                go_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedAdd { width, .. } => {
                let call = format!(
                    "lt.DecimalFixedAdd({}, {}, {})",
                    go_decimal_coeff(recv_ty, recv),
                    go_decimal_coeff(recv_ty, args.first().map(String::as_str).unwrap_or("")),
                    width.bits()
                );
                go_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedSub { width, .. } => {
                let call = format!(
                    "lt.DecimalFixedSub({}, {}, {})",
                    go_decimal_coeff(recv_ty, recv),
                    go_decimal_coeff(recv_ty, args.first().map(String::as_str).unwrap_or("")),
                    width.bits()
                );
                go_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedMul { width, .. } => {
                let call = format!(
                    "lt.DecimalFixedMul({}, {}, {})",
                    go_decimal_coeff(recv_ty, recv),
                    go_decimal_coeff(recv_ty, args.first().map(String::as_str).unwrap_or("")),
                    width.bits()
                );
                go_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedDiv { scale, width } => {
                let call = format!(
                    "lt.DecimalFixedDiv({}, {}, {scale}, {})",
                    go_decimal_coeff(recv_ty, recv),
                    go_decimal_coeff(recv_ty, args.first().map(String::as_str).unwrap_or("")),
                    width.bits()
                );
                go_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedRem { width, .. } => {
                let call = format!(
                    "lt.DecimalFixedRem({}, {}, {})",
                    go_decimal_coeff(recv_ty, recv),
                    go_decimal_coeff(recv_ty, args.first().map(String::as_str).unwrap_or("")),
                    width.bits()
                );
                go_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedNeg { width, .. } => {
                let call = format!(
                    "lt.DecimalFixedNeg({}, {})",
                    go_decimal_coeff(recv_ty, recv),
                    width.bits()
                );
                go_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedAbs { width, .. } => {
                let call = format!(
                    "lt.DecimalFixedAbs({}, {})",
                    go_decimal_coeff(recv_ty, recv),
                    width.bits()
                );
                go_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedRound {
                from_scale,
                to_scale,
                to_width,
                ..
            } => {
                let call = format!(
                    "lt.DecimalFixedRound({}, {from_scale}, {to_scale}, {}, {})",
                    go_decimal_coeff(recv_ty, recv),
                    to_width.bits(),
                    args.first()
                        .map(String::as_str)
                        .unwrap_or("lt.RoundingHalfEven")
                );
                go_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedAddRound {
                s1,
                s2,
                to_scale,
                to_width,
                ..
            } => {
                let call = format!(
                    "lt.DecimalFixedAddRound({}, {}, {s1}, {s2}, {to_scale}, {}, {})",
                    go_decimal_coeff(recv_ty, recv),
                    go_decimal_coeff(recv_ty, args.first().map(String::as_str).unwrap_or("")),
                    to_width.bits(),
                    args.get(1)
                        .map(String::as_str)
                        .unwrap_or("lt.RoundingHalfEven")
                );
                go_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedSubRound {
                s1,
                s2,
                to_scale,
                to_width,
                ..
            } => {
                let call = format!(
                    "lt.DecimalFixedSubRound({}, {}, {s1}, {s2}, {to_scale}, {}, {})",
                    go_decimal_coeff(recv_ty, recv),
                    go_decimal_coeff(recv_ty, args.first().map(String::as_str).unwrap_or("")),
                    to_width.bits(),
                    args.get(1)
                        .map(String::as_str)
                        .unwrap_or("lt.RoundingHalfEven")
                );
                go_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedMulRound {
                s1,
                s2,
                to_scale,
                to_width,
                ..
            } => {
                let call = format!(
                    "lt.DecimalFixedMulRound({}, {}, {s1}, {s2}, {to_scale}, {}, {})",
                    go_decimal_coeff(recv_ty, recv),
                    go_decimal_coeff(recv_ty, args.first().map(String::as_str).unwrap_or("")),
                    to_width.bits(),
                    args.get(1)
                        .map(String::as_str)
                        .unwrap_or("lt.RoundingHalfEven")
                );
                go_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedDivRound {
                s1,
                s2,
                to_scale,
                to_width,
                ..
            } => {
                let call = format!(
                    "lt.DecimalFixedDivRound({}, {}, {s1}, {s2}, {to_scale}, {}, {})",
                    go_decimal_coeff(recv_ty, recv),
                    go_decimal_coeff(recv_ty, args.first().map(String::as_str).unwrap_or("")),
                    to_width.bits(),
                    args.get(1)
                        .map(String::as_str)
                        .unwrap_or("lt.RoundingHalfEven")
                );
                go_decimal_wrap(result_ty, &call)
            }
            Builtin::JsonNumber => "lt.JsonNumberParse(string".to_string() + &format!("({recv}))"),
            Builtin::ListLen => format!("lt.ListLen({recv})"),
            Builtin::ArrayLen => format!("uint64(len({recv}))"),
            Builtin::ArrayGet => format!("lt.ArrayGet({recv}, {})", args.join(", ")),
            Builtin::ListGet => format!("lt.ListGet({recv}, {})", args.join(", ")),
            Builtin::ListPush => format!("lt.ListPush({recv}, {})", args.join(", ")),
            Builtin::ListPushMut => format!("lt.ListPushMut({recv}, {})", args.join(", ")),
            Builtin::ListPop => format!("lt.ListPop({recv})"),
            Builtin::ListMap => {
                let from = self.type_ref(&list_element());
                let to = self.type_ref(&list_mapped());
                format!("lt.MapList[{from}, {to}]({recv}, {})", args.join(", "))
            }
            Builtin::ListFilter => format!("lt.ListFilter({recv}, {})", args.join(", ")),
            Builtin::ListFold => {
                let element = self.type_ref(&list_element());
                let accumulator = self.type_ref(result_ty);
                format!(
                    "lt.FoldList[{element}, {accumulator}]({recv}, {})",
                    args.join(", ")
                )
            }
            Builtin::ListAny => format!("lt.ListAny({recv}, {})", args.join(", ")),
            Builtin::ListAll => format!("lt.ListAll({recv}, {})", args.join(", ")),
            Builtin::ListSort => format!("lt.ListSort({recv})"),
            Builtin::ListSortBy => format!("lt.SortBy({recv}, {})", args.join(", ")),
            Builtin::ListEnumerate => {
                let prelude = self.prelude_id();
                self.use_module(prelude);
                let (_, second) = pair_types(result_ty).unwrap_or((Ty::Error, Ty::Error));
                let second = self.type_ref(&second);
                let pair = self.struct_target(prelude, "Pair");
                let pair = self.qualify(prelude, &pair);
                format!(
                    "lt.ListEnumerate({recv}, func(index uint64, value {second}) {pair}[uint64, {second}] {{ return {pair}[uint64, {second}]{{First: index, Second: value}} }})"
                )
            }
            Builtin::ListZip => {
                let prelude = self.prelude_id();
                self.use_module(prelude);
                let (first, second) = pair_types(result_ty).unwrap_or((Ty::Error, Ty::Error));
                let first = self.type_ref(&first);
                let second = self.type_ref(&second);
                let pair = self.struct_target(prelude, "Pair");
                let pair = self.qualify(prelude, &pair);
                format!(
                    "lt.ListZip({recv}, {}, func(first {first}, second {second}) {pair}[{first}, {second}] {{ return {pair}[{first}, {second}]{{First: first, Second: second}} }})",
                    args.join(", ")
                )
            }
            Builtin::MapEntries | Builtin::DictEntries => {
                let prelude = self.prelude_id();
                self.use_module(prelude);
                let (first, second) = pair_types(result_ty).unwrap_or((Ty::Error, Ty::Error));
                let first = self.type_ref(&first);
                let second = self.type_ref(&second);
                let pair = self.struct_target(prelude, "Pair");
                let pair = self.qualify(prelude, &pair);
                let call = if matches!(kind, Builtin::DictEntries) {
                    "lt.DictEntries"
                } else if map_native {
                    "lt.NativeMapEntries"
                } else {
                    "lt.MapEntries"
                };
                format!(
                    "{call}({recv}, func(key {first}, value {second}) {pair}[{first}, {second}] {{ return {pair}[{first}, {second}]{{First: key, Second: value}} }})"
                )
            }
            Builtin::ListReverse => format!("lt.ListReverse({recv})"),
            Builtin::ListConcat => format!("lt.ListConcat({recv}, {})", args.join(", ")),
            Builtin::ListSlice => format!("lt.ListSlice({recv}, {})", args.join(", ")),
            Builtin::ListTake => format!("lt.ListTake({recv}, {})", args.join(", ")),
            Builtin::ListDrop => format!("lt.ListDrop({recv}, {})", args.join(", ")),
            Builtin::ListFlatMap => {
                let from = self.type_ref(&list_element());
                let to = self.type_ref(&list_mapped());
                format!("lt.ListFlatMap[{from}, {to}]({recv}, {})", args.join(", "))
            }
            Builtin::ListUnique => format!("lt.ListUnique({recv})"),
            Builtin::ListMin => format!("lt.ListMin({recv})"),
            Builtin::ListMax => format!("lt.ListMax({recv})"),
            Builtin::ListContains => format!("lt.ListContains({recv}, {})", args.join(", ")),
            Builtin::ListIndexOf => format!("lt.ListIndexOf({recv}, {})", args.join(", ")),
            Builtin::ListJoin => {
                let elem_ty = match recv_ty {
                    Ty::List(inner) => inner.as_ref().clone(),
                    _ => Ty::Error,
                };
                if matches!(elem_ty, Ty::Text(_)) {
                    format!("lt.JoinUtf8List({recv}, {})", args.join(", "))
                } else {
                    format!("lt.JoinList({recv}, {})", args.join(", "))
                }
            }
            Builtin::SetLen => {
                if set_native {
                    format!("lt.SetLen({recv})")
                } else {
                    format!("{recv}.Len()")
                }
            }
            Builtin::SetInsert => {
                if set_native {
                    format!("lt.SetInsert({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.Insert({})", args.join(", "))
                }
            }
            Builtin::SetRemove => {
                if set_native {
                    format!("lt.SetRemove({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.Remove({})", args.join(", "))
                }
            }
            Builtin::SetContains => {
                if set_native {
                    format!("lt.SetContains({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.Contains({})", args.join(", "))
                }
            }
            Builtin::SetUnion => {
                if set_native {
                    format!("lt.SetUnion({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.Union({})", args.join(", "))
                }
            }
            Builtin::SetIntersect => {
                if set_native {
                    format!("lt.SetIntersect({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.Intersect({})", args.join(", "))
                }
            }
            Builtin::SetDifference => {
                if set_native {
                    format!("lt.SetDifference({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.Difference({})", args.join(", "))
                }
            }
            Builtin::SetIsSubset => {
                if set_native {
                    format!("lt.SetIsSubset({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.IsSubset({})", args.join(", "))
                }
            }
            Builtin::SetIsSuperset => {
                if set_native {
                    format!("lt.SetIsSuperset({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.IsSuperset({})", args.join(", "))
                }
            }
            Builtin::SetSymmetricDifference => {
                if set_native {
                    format!("lt.SetSymmetricDifference({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.SymmetricDifference({})", args.join(", "))
                }
            }
            Builtin::MapLen => {
                if map_native {
                    format!("lt.MapLen({recv})")
                } else {
                    format!("{recv}.Len()")
                }
            }
            Builtin::MapGet => {
                if map_native {
                    format!("lt.MapGet({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.Get({})", args.join(", "))
                }
            }
            Builtin::MapInsert => {
                if map_native {
                    format!("lt.MapInsert({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.Insert({})", args.join(", "))
                }
            }
            Builtin::MapInsertMut => {
                if map_native {
                    format!("lt.MapInsertMut({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.Insert({})", args.join(", "))
                }
            }
            Builtin::MapRemove => {
                if map_native {
                    format!("lt.MapRemove({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.Remove({})", args.join(", "))
                }
            }
            Builtin::MapRemoveMut => {
                if map_native {
                    format!("lt.MapRemoveMut({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.Remove({})", args.join(", "))
                }
            }
            Builtin::MapKeys => {
                if map_native {
                    format!("lt.MapKeys({recv})")
                } else {
                    format!("{recv}.Keys()")
                }
            }
            Builtin::MapValues => {
                if map_native {
                    format!("lt.MapValues({recv})")
                } else {
                    format!("{recv}.Values()")
                }
            }
            Builtin::MapContainsKey => {
                if map_native {
                    format!("lt.MapContainsKey({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.ContainsKey({})", args.join(", "))
                }
            }
            Builtin::DictLen => format!("{recv}.Len()"),
            Builtin::DictGet => method("Get"),
            Builtin::DictInsert => method("Insert"),
            Builtin::DictInsertMut => method("InsertMut"),
            Builtin::DictRemove => method("Remove"),
            Builtin::DictRemoveMut => method("RemoveMut"),
            Builtin::DictKeys => format!("{recv}.Keys()"),
            Builtin::DictValues => format!("{recv}.Values()"),
            Builtin::DictContainsKey => method("ContainsKey"),
            // A plain `Option`/`Result` is a tag plus typed fields, so a
            // consumer works on it directly instead of the runtime helpers.
            Builtin::OptionIsSome => format!("lt.OptIsSome({recv})"),
            Builtin::OptionIsNone => format!("lt.OptIsNone({recv})"),
            Builtin::OptionUnwrapOr => {
                let ty = self.type_ref(&option_inner());
                format!("lt.OptUnwrapOr[{ty}]({recv}, {})", args.join(", "))
            }
            Builtin::OptionMap => {
                let from = self.type_ref(&option_inner());
                let to = self.type_ref(&option_result());
                format!("lt.OptMap[{from}, {to}]({recv}, {})", args.join(", "))
            }
            Builtin::OptionAndThen => {
                let from = self.type_ref(&option_inner());
                let to = self.type_ref(&option_result());
                format!("lt.OptAndThen[{from}, {to}]({recv}, {})", args.join(", "))
            }
            Builtin::OptionOkOr => {
                let from = self.type_ref(&option_inner());
                let err = self.type_ref(&result_mapped_err());
                format!("lt.OptOkOr[{from}, {err}]({recv}, {})", args.join(", "))
            }
            Builtin::OptionFilter => {
                let from = self.type_ref(&option_inner());
                format!("lt.OptFilter[{from}]({recv}, {})", args.join(", "))
            }
            Builtin::OptionOrElse => {
                let from = self.type_ref(&option_inner());
                format!("lt.OptOrElse[{from}]({recv}, {})", args.join(", "))
            }
            Builtin::ResultIsOk => format!("lt.ResIsOk({recv})"),
            Builtin::ResultIsErr => format!("lt.ResIsErr({recv})"),
            Builtin::ResultUnwrapOr => {
                let ok = self.type_ref(&result_ok());
                let err = self.type_ref(&result_err());
                format!("lt.ResUnwrapOr[{ok}, {err}]({recv}, {})", args.join(", "))
            }
            Builtin::ResultMap => {
                let ok = self.type_ref(&result_ok());
                let mapped = self.type_ref(&result_mapped());
                let err = self.type_ref(&result_err());
                format!(
                    "lt.ResMap[{ok}, {mapped}, {err}]({recv}, {})",
                    args.join(", ")
                )
            }
            Builtin::ResultMapErr => {
                let ok = self.type_ref(&result_ok());
                let err = self.type_ref(&result_err());
                let mapped = self.type_ref(&result_mapped_err());
                format!(
                    "lt.ResMapErr[{ok}, {err}, {mapped}]({recv}, {})",
                    args.join(", ")
                )
            }
            Builtin::ResultAndThen => {
                let ok = self.type_ref(&result_ok());
                let mapped = self.type_ref(&result_mapped());
                let err = self.type_ref(&result_err());
                format!(
                    "lt.ResAndThen[{ok}, {mapped}, {err}]({recv}, {})",
                    args.join(", ")
                )
            }
            Builtin::ResultOrElse => {
                let ok = self.type_ref(&result_ok());
                let err = self.type_ref(&result_err());
                let out_err = self.type_ref(&result_mapped_err());
                format!(
                    "lt.ResOrElse[{ok}, {err}, {out_err}]({recv}, {})",
                    args.join(", ")
                )
            }
            Builtin::ResultUnwrapOrElse => {
                let ok = self.type_ref(result_ty);
                let err = self.type_ref(&result_err());
                format!(
                    "lt.ResUnwrapOrElse[{ok}, {err}]({recv}, {})",
                    args.join(", ")
                )
            }
        }
    }
}

fn render_return(ret: &str) -> String {
    if ret.is_empty() {
        String::new()
    } else {
        format!(" {ret}")
    }
}

/// Does the pattern bind `name` for the arm body/guard?
fn pattern_binds(pattern: &IrPattern, name: &str) -> bool {
    match pattern {
        IrPattern::Binding { name: bound, .. } => bound == name,
        IrPattern::Struct { fields, .. } => fields
            .iter()
            .any(|(_, _, pattern)| pattern_binds(pattern, name)),
        IrPattern::Variant { args, .. } => args.iter().any(|arg| pattern_binds(arg, name)),
        IrPattern::Literal { .. } | IrPattern::Wildcard => false,
    }
}

/// Is `name` read in `block` from an enclosing scope (not shadowed first)?
fn block_reads_name(block: &IrBlock, name: &str) -> bool {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Let {
                name: declared,
                value,
                ..
            } => {
                if expr_reads_name(value, name) {
                    return true;
                }
                // The declaration shadows the outer name for the rest of the
                // block, so later reads cannot refer to it.
                if declared == name {
                    return false;
                }
            }
            IrStmt::For {
                var, iter, body, ..
            } => {
                if expr_reads_name(iter, name) {
                    return true;
                }
                if var != name && block_reads_name(body, name) {
                    return true;
                }
            }
            IrStmt::While { cond, body } => {
                if expr_reads_name(cond, name) || block_reads_name(body, name) {
                    return true;
                }
            }
            IrStmt::Break | IrStmt::Continue => {}
            other => {
                if stmt_reads_name(other, name) {
                    return true;
                }
            }
        }
    }
    false
}

/// Does a declaration at `index` in `block` see a read of its name in the rest
/// of the block? A later declaration in the same block shadows it.
fn block_uses_after(block: &IrBlock, index: usize, name: &str) -> bool {
    for stmt in &block.stmts[index + 1..] {
        match stmt {
            IrStmt::Let {
                name: declared,
                value,
                ..
            } => {
                if expr_reads_name(value, name) {
                    return true;
                }
                if declared == name {
                    return false;
                }
            }
            IrStmt::For {
                var, iter, body, ..
            } => {
                if expr_reads_name(iter, name) {
                    return true;
                }
                if var != name && block_reads_name(body, name) {
                    return true;
                }
            }
            other => {
                if stmt_reads_name(other, name) {
                    return true;
                }
            }
        }
    }
    false
}

fn stmt_reads_name(stmt: &IrStmt, name: &str) -> bool {
    match stmt {
        IrStmt::Let { value, .. } | IrStmt::Assign { value, .. } => expr_reads_name(value, name),
        IrStmt::Return(Some(value)) => expr_reads_name(value, name),
        IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => false,
        IrStmt::For {
            var, iter, body, ..
        } => expr_reads_name(iter, name) || (var != name && block_reads_name(body, name)),
        IrStmt::While { cond, body } => expr_reads_name(cond, name) || block_reads_name(body, name),
        IrStmt::Expr(expr) => expr_reads_name(expr, name),
    }
}

fn expr_reads_name(expr: &IrExpr, name: &str) -> bool {
    match expr {
        IrExpr::Var(found) => found == name,
        IrExpr::FnRef { .. } | IrExpr::BindingRef { .. } => false,
        IrExpr::WrapFnPtr { value, .. }
        | IrExpr::Upcast { value, .. }
        | IrExpr::ToStr { value, .. }
        | IrExpr::Try { value, .. }
        | IrExpr::Un { value, .. } => expr_reads_name(value, name),
        IrExpr::Field { base, .. } => expr_reads_name(base, name),
        IrExpr::List { items, .. } => items.iter().any(|item| expr_reads_name(item, name)),
        IrExpr::DictLit { entries, .. } => entries
            .iter()
            .any(|(key, value)| expr_reads_name(key, name) || expr_reads_name(value, name)),
        IrExpr::MapFrom { entries, .. } => expr_reads_name(entries, name),
        IrExpr::OrdCmp { left, right, .. }
        | IrExpr::Bin {
            lhs: left,
            rhs: right,
            ..
        } => expr_reads_name(left, name) || expr_reads_name(right, name),
        IrExpr::CallValue { callee, args, .. } => {
            expr_reads_name(callee, name) || args.iter().any(|arg| expr_reads_name(arg, name))
        }
        IrExpr::Json { args, .. }
        | IrExpr::NewVariant { args, .. }
        | IrExpr::FnCall { args, .. }
        | IrExpr::Expect { args, .. } => args.iter().any(|arg| expr_reads_name(arg, name)),
        IrExpr::StructNew { args, .. } => {
            args.iter().any(|(_, value)| expr_reads_name(value, name))
        }
        IrExpr::Builtin { receiver, args, .. } => {
            expr_reads_name(receiver, name) || args.iter().any(|arg| expr_reads_name(arg, name))
        }
        IrExpr::Print { value } => expr_reads_name(value, name),
        IrExpr::Template { exprs, .. } => exprs.iter().any(|expr| expr_reads_name(expr, name)),
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            expr_reads_name(cond, name)
                || block_reads_name(then_block, name)
                || match else_branch {
                    Some(IrElse::Block(block)) => block_reads_name(block, name),
                    Some(IrElse::If(inner)) => expr_reads_name(inner, name),
                    None => false,
                }
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            expr_reads_name(scrutinee, name)
                || arms.iter().any(|arm| {
                    !pattern_binds(&arm.pattern, name)
                        && (arm
                            .guard
                            .as_ref()
                            .is_some_and(|guard| expr_reads_name(guard, name))
                            || block_reads_name(&arm.body, name))
                })
        }
        IrExpr::Lambda { params, body, .. } => {
            if params.iter().any(|param| param.name == name) {
                return false;
            }
            match body {
                IrLambdaBody::Expr(expr) => expr_reads_name(expr, name),
                IrLambdaBody::Block(block) => block_reads_name(block, name),
            }
        }
        IrExpr::Int(_)
        | IrExpr::FixedInt { .. }
        | IrExpr::Decimal(_)
        | IrExpr::DecimalFixed { .. }
        | IrExpr::Str { .. }
        | IrExpr::Bytes { .. }
        | IrExpr::Bool(_)
        | IrExpr::EmptyCollection { .. } => false,
    }
}

/// gofmt drops a redundant outer parenthesis pair in `if`/`for` conditions.
/// Only strip it when the opening paren matches the final closing paren, so
/// `(a) && (b)` is left alone.
fn unit_value_expr(call: &str) -> String {
    format!("func() struct{{}} {{ {call}; return struct{{}}{{}} }}()")
}

/// Does the expression evaluate to `Unit`? Go has no Unit value, so its use
/// as a value (`return f()`, `let x = f()`, a lambda body) is rewritten.
/// Is the type still tied to inference or an unresolved parameter? Type
/// arguments are then left to Go's own inference.
fn unresolved_ty(ty: &Ty) -> bool {
    match ty {
        Ty::Var(_) | Ty::Error => true,
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            unresolved_ty(inner)
        }
        Ty::Array(inner, _) => unresolved_ty(inner),
        Ty::Map(key, value) | Ty::Result(key, value) => unresolved_ty(key) || unresolved_ty(value),
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
            params.iter().any(unresolved_ty) || unresolved_ty(ret)
        }
        Ty::Named(_, args) => args.iter().any(unresolved_ty),
        Ty::Handle(_)
        | Ty::Int
        | Ty::Fixed(_)
        | Ty::Decimal
        | Ty::DecimalFixed { .. }
        | Ty::JsonNumber
        | Ty::Bool
        | Ty::Str
        | Ty::Text(_)
        | Ty::Bytes
        | Ty::Generic(_)
        | Ty::Unit => false,
    }
}

fn unit_expr(expr: &IrExpr) -> bool {
    match expr {
        IrExpr::BindingRef { ty, .. }
        | IrExpr::Field { ty, .. }
        | IrExpr::Upcast { ty, .. }
        | IrExpr::WrapFnPtr { ty, .. }
        | IrExpr::StructNew { ty, .. }
        | IrExpr::NewVariant { ty, .. }
        | IrExpr::FnCall { ty, .. }
        | IrExpr::Builtin { ty, .. }
        | IrExpr::ToStr { out: ty, .. }
        | IrExpr::Try { ty, .. }
        | IrExpr::If { ty, .. }
        | IrExpr::Match { ty, .. }
        | IrExpr::Bin { ty, .. }
        | IrExpr::Un { ty, .. }
        | IrExpr::List { ty, .. }
        | IrExpr::DictLit { ty, .. }
        | IrExpr::MapFrom { ty, .. }
        | IrExpr::OrdCmp { ty, .. }
        | IrExpr::CallValue { ty, .. }
        | IrExpr::Json { ty, .. }
        | IrExpr::EmptyCollection { ty }
        | IrExpr::FnRef { ty, .. } => matches!(ty, Ty::Unit),
        IrExpr::Lambda { ret, .. } => matches!(ret, Ty::Unit),
        IrExpr::Print { .. } => true,
        _ => false,
    }
}

/// Does generated Go reference `prefix` outside string and rune literals? A
/// string that happens to read `lt.` must not pull in an import.
fn mentions_ident(body: &str, prefix: &str) -> bool {
    let mut in_str = false;
    let mut in_rune = false;
    let mut chars = body.char_indices();
    while let Some((index, ch)) = chars.next() {
        match ch {
            '\\' if in_str || in_rune => {
                chars.next();
            }
            '"' if !in_rune => in_str = !in_str,
            '\'' if !in_str => in_rune = !in_rune,
            _ if !in_str && !in_rune && body[index..].starts_with(prefix) => {
                let before = body[..index].chars().next_back();
                let boundary = before.is_none_or(|c| !c.is_alphanumeric() && c != '_' && c != '.');
                if boundary {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn unwrap_condition(code: &str) -> String {
    let trimmed = code.trim();
    if !trimmed.starts_with('(') || !trimmed.ends_with(')') {
        return trimmed.to_string();
    }
    let mut depth = 0usize;
    for (index, ch) in trimmed.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && index + 1 != trimmed.len() {
                    return trimmed.to_string();
                }
            }
            _ => {}
        }
    }
    trimmed[1..trimmed.len() - 1].trim().to_string()
}

/// gofmt ends a file with exactly one newline and no trailing blank line.
fn trim_end(mut out: String) -> String {
    while out.ends_with('\n') {
        out.pop();
    }
    out.push('\n');
    out
}

fn pair_types(ty: &Ty) -> Option<(Ty, Ty)> {
    let Ty::List(inner) = ty else { return None };
    let Ty::Named(name, args) = inner.as_ref() else {
        return None;
    };
    if name.name != "Pair" || args.len() != 2 {
        return None;
    }
    Some((args[0].clone(), args[1].clone()))
}

fn go_decimal_coeff(ty: &Ty, code: &str) -> String {
    match ty {
        Ty::DecimalFixed {
            width: lt_hir::DecimalWidth::I64,
            ..
        } => format!("lt.I128FromInt64(int64({code}))"),
        _ => format!("lt.I128({code})"),
    }
}

fn go_decimal_wrap(result_ty: &Ty, call: &str) -> String {
    let ok_ty = match result_ty {
        Ty::Result(ok, _) | Ty::Option(ok) => ok.as_ref(),
        other => other,
    };
    match ok_ty {
        Ty::DecimalFixed { scale, width } => {
            let target = format!("lt.Decimal{}{}", scale, width.name());
            let body = if width.bits() == 64 {
                format!("lt.DecimalFixedWrap({call}, func(value lt.I128) {target} {{ return {target}(int64(value.Lo)) }})")
            } else {
                format!("lt.DecimalFixedWrap({call}, func(value lt.I128) {target} {{ return {target}(value) }})")
            };
            body
        }
        _ => call.to_string(),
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

pub(crate) fn go_fixed_type(kind: FixedInt) -> String {
    match kind {
        FixedInt::U8 => "uint8",
        FixedInt::U16 => "uint16",
        FixedInt::U32 => "uint32",
        FixedInt::U64 => "uint64",
        FixedInt::I8 => "int8",
        FixedInt::I16 => "int16",
        FixedInt::I32 => "int32",
        FixedInt::I64 => "int64",
        FixedInt::I128 => "lt.I128",
        FixedInt::U128 => "lt.U128",
    }
    .to_string()
}

fn go_fixed_literal(kind: FixedInt, bits: u128) -> String {
    match kind {
        FixedInt::I128 => {
            let lo = (bits & 0xffff_ffff_ffff_ffff) as u64;
            let hi = ((bits >> 64) & 0xffff_ffff_ffff_ffff) as u64;
            format!("lt.I128FromBits(0x{hi:016x}, 0x{lo:016x})")
        }
        FixedInt::U128 => {
            let lo = (bits & 0xffff_ffff_ffff_ffff) as u64;
            let hi = ((bits >> 64) & 0xffff_ffff_ffff_ffff) as u64;
            format!("lt.U128FromBits(0x{hi:016x}, 0x{lo:016x})")
        }
        _ => {
            let ty = go_fixed_type(kind);
            if kind.signed() {
                format!("{ty}({})", kind.to_i128(bits))
            } else {
                format!("{ty}({})", bits & kind.mask())
            }
        }
    }
}

fn go_fixed_arith(op: &str, kind: FixedInt, recv: &str, arg: &str) -> String {
    if kind.bits() <= 64 {
        let sign = if kind.signed() { "Signed" } else { "Unsigned" };
        format!("lt.Fixed{op}{sign}({recv}, {arg}, {})", kind.bits())
    } else {
        let prefix = if kind.signed() { "I128" } else { "U128" };
        format!("lt.{prefix}{op}({recv}, {arg})")
    }
}

fn go_fixed_neg(kind: FixedInt, recv: &str) -> String {
    if kind.bits() <= 64 {
        let sign = if kind.signed() { "Signed" } else { "Unsigned" };
        format!("lt.FixedNeg{sign}({recv}, {})", kind.bits())
    } else {
        let prefix = if kind.signed() { "I128" } else { "U128" };
        format!("lt.{prefix}Neg({recv})")
    }
}

fn go_fixed_abs(kind: FixedInt, recv: &str) -> String {
    if kind.bits() <= 64 {
        let sign = if kind.signed() { "Signed" } else { "Unsigned" };
        format!("lt.FixedAbs{sign}({recv}, {})", kind.bits())
    } else {
        let prefix = if kind.signed() { "I128" } else { "U128" };
        format!("lt.{prefix}Abs({recv})")
    }
}

fn go_fixed_bit(op: &str, kind: FixedInt, recv: &str, arg: &str) -> String {
    if kind.bits() <= 64 {
        let symbol = match op {
            "And" => "&",
            "Or" => "|",
            _ => "^",
        };
        format!("(({recv}) {symbol} ({arg}))")
    } else {
        let prefix = if kind.signed() { "I128" } else { "U128" };
        format!("lt.{prefix}Bit{op}({recv}, {arg})")
    }
}

fn go_fixed_bit_not(kind: FixedInt, recv: &str) -> String {
    if kind.bits() <= 64 {
        format!("(^{recv})")
    } else {
        let prefix = if kind.signed() { "I128" } else { "U128" };
        format!("lt.{prefix}BitNot({recv})")
    }
}

fn go_fixed_shift(op: &str, kind: FixedInt, recv: &str, arg: &str) -> String {
    if kind.bits() <= 64 {
        let symbol = if op == "Shl" { "<<" } else { ">>" };
        format!("(({recv}) {symbol} (uint64({arg}) % {}))", kind.bits())
    } else {
        let prefix = if kind.signed() { "I128" } else { "U128" };
        format!("lt.{prefix}{op}({recv}, uint64({arg}))")
    }
}

fn go_fixed_to(recv: &str, from: FixedInt, to: FixedInt) -> String {
    let target = go_fixed_type(to);
    if to.bits() <= 64 {
        if from.bits() <= 64 {
            format!("{target}({recv})")
        } else {
            format!("{target}(({recv}).Lo)")
        }
    } else if from.bits() <= 64 {
        let prefix = if to.signed() { "I128" } else { "U128" };
        if from.signed() {
            format!("lt.{prefix}FromInt64(int64({recv}))")
        } else {
            format!("lt.{prefix}FromUint64(uint64({recv}))")
        }
    } else if from == to {
        format!("({recv})")
    } else {
        match to {
            FixedInt::I128 => format!("lt.U128ToI128({recv})"),
            _ => format!("lt.I128ToU128({recv})"),
        }
    }
}

fn go_fixed_try_to(recv: &str, from: FixedInt, to: FixedInt) -> String {
    if to.bits() <= 64 {
        let target = go_fixed_type(to);
        if from.bits() <= 64 {
            let fn_name = match (from.signed(), to.signed()) {
                (true, true) => "FixedTrySignedToSigned",
                (true, false) => "FixedTrySignedToUnsigned",
                (false, true) => "FixedTryUnsignedToSigned",
                (false, false) => "FixedTryUnsignedToUnsigned",
            };
            let source = if from.signed() {
                format!("int64({recv})")
            } else {
                format!("uint64({recv})")
            };
            format!("lt.{fn_name}[{target}]({source}, {})", to.bits())
        } else {
            let fn_name = if from.signed() { "I128" } else { "U128" };
            let kind = if to.signed() { "Signed" } else { "Unsigned" };
            format!("lt.{fn_name}TryTo{kind}[{target}]({recv}, {})", to.bits())
        }
    } else if from.bits() <= 64 {
        let target_signed = to.signed();
        match (target_signed, from.signed()) {
            (true, true) => format!("lt.I128TryFromInt64(int64({recv}))"),
            (true, false) => format!("lt.I128TryFromUint64(uint64({recv}))"),
            (false, true) => format!("lt.U128TryFromInt64(int64({recv}))"),
            (false, false) => format!("lt.U128TryFromUint64(uint64({recv}))"),
        }
    } else if from == to {
        format!("lt.Some[{}]({recv})", go_fixed_type(to))
    } else {
        match to {
            FixedInt::I128 => format!("lt.U128TryToI128({recv})"),
            _ => format!("lt.I128TryToU128({recv})"),
        }
    }
}

fn go_scalar_eq(operand: &Option<Ty>) -> bool {
    matches!(
        operand,
        Some(Ty::Int | Ty::Bool | Ty::Str | Ty::Fixed(_))
            | Some(Ty::Text(TextType::Ascii | TextType::Utf8))
    )
}

fn go_scalar_order(operand: &Option<Ty>) -> bool {
    match operand {
        Some(Ty::Int | Ty::Bool | Ty::Str) => true,
        Some(Ty::Text(TextType::Ascii | TextType::Utf8)) => true,
        Some(Ty::Fixed(kind)) => kind.bits() <= 64,
        _ => false,
    }
}

// ---------------------------------------------------------------- call bridges

/// Exported bridge names used by `emit_package_for_call` so the separate
/// runner package can reach private call targets without changing the normal
/// emitted package surface.
pub(crate) struct CallBridgeNames {
    pub(crate) fn_names: HashMap<usize, String>,
    pub(crate) binding_names: HashMap<usize, String>,
    pub(crate) struct_names: HashMap<usize, String>,
}

fn module_base_name(module_name: &str) -> &str {
    module_name.rsplit('/').next().unwrap_or(module_name)
}

pub(crate) fn call_bridge_names(program: &IrProgram, module: &IrModule) -> CallBridgeNames {
    let emitter = Emitter {
        program,
        module,
        generated: BTreeSet::new(),
        scopes: Vec::new(),
        ty_scopes: Vec::new(),
        taken: Vec::new(),
        reserved: BTreeSet::new(),
        used: BTreeSet::new(),
        usage_mode: false,
        bridge_names: HashMap::new(),
    };
    let mut declared = HashSet::new();
    for handle in &module.handles {
        declared.insert(export_name(&handle.name));
    }
    for enumeration in &module.enums {
        for variant in &enumeration.variants {
            declared.insert(emitter.variant_target(module.id, &enumeration.name, &variant.name));
        }
        if enumeration.invariant.is_some() {
            declared.insert(emitter.check_target(
                module.id,
                &enumeration.name,
                enumeration.is_export,
                enumeration.is_api,
            ));
        }
    }
    for strukt in &module.structs {
        declared.insert(emitter.struct_target(module.id, &strukt.name));
        if strukt.invariant.is_some() {
            declared.insert(emitter.check_target(
                module.id,
                &strukt.name,
                strukt.is_export,
                strukt.is_api,
            ));
        }
    }
    for binding in &module.bindings {
        declared.insert(emitter.binding_target(module.id, &binding.name));
        if binding.is_native {
            declared.insert(module.native_binding_impl_name(&binding.name));
        }
    }
    for function in &module.functions {
        declared.insert(emitter.fn_target(module.id, &function.name));
        if function.is_native {
            declared.insert(module.native_fn_impl_name(&function.name));
        }
    }
    for refine in &module.refines {
        declared.insert(emitter.check_target(
            module.id,
            &refine.name,
            refine.is_export,
            refine.is_api,
        ));
    }

    fn fresh(candidate: String, declared: &mut HashSet<String>) -> String {
        let mut out = candidate;
        while declared.contains(&out) {
            out.push('_');
        }
        declared.insert(out.clone());
        out
    }

    let mut fn_names = HashMap::new();
    for (index, function) in module.functions.iter().enumerate() {
        if !function.is_export && !function.is_api && function.generics.is_empty() {
            let name = fresh(format!("LtCallFn{index}"), &mut declared);
            fn_names.insert(index, name);
        }
    }
    let mut binding_names = HashMap::new();
    for (index, binding) in module.bindings.iter().enumerate() {
        if !binding.is_export {
            let name = fresh(format!("LtCallBind{index}"), &mut declared);
            binding_names.insert(index, name);
        }
    }
    let mut struct_names = HashMap::new();
    for (index, strukt) in module.structs.iter().enumerate() {
        if !strukt.is_export && strukt.generics.is_empty() {
            let name = fresh(format!("LtCallStruct{index}"), &mut declared);
            struct_names.insert(index, name);
        }
    }
    CallBridgeNames {
        fn_names,
        binding_names,
        struct_names,
    }
}

/// Emit the package-local bridge file that exports private call targets.
pub(crate) fn call_bridge_file(program: &IrProgram, module: &IrModule) -> Option<(String, String)> {
    let names = call_bridge_names(program, module);
    let mut body = String::new();
    for (index, function) in module.functions.iter().enumerate() {
        if let Some(alias) = names.fn_names.get(&index) {
            body.push_str(&format!("var {alias} = {}\n", local_name(&function.name)));
        }
    }
    for (index, binding) in module.bindings.iter().enumerate() {
        if let Some(alias) = names.binding_names.get(&index) {
            body.push_str(&format!(
                "var {alias} = {}\n",
                private_binding_name(&binding.name)
            ));
        }
    }
    for (index, strukt) in module.structs.iter().enumerate() {
        if let Some(alias) = names.struct_names.get(&index) {
            body.push_str(&format!("type {alias} = {}\n", strukt.name));
        }
    }
    if body.is_empty() {
        return None;
    }
    let path = format!(
        "gen/{}/{}_call_bridge.go",
        module.name,
        module_base_name(&module.name)
    );
    let contents = format!(
        "// Generated by Lingua Tungga. Do not edit by hand.\npackage {}\n\n{}",
        package_name(&module.name),
        body
    );
    Some((path, contents))
}

pub(crate) fn call_fn_symbol(
    program: &IrProgram,
    module: &IrModule,
    index: usize,
) -> Result<String, String> {
    let function = module.functions.get(index).ok_or_else(|| {
        format!(
            "function index {index} is out of range in module `{}`",
            module.name
        )
    })?;
    if !function.generics.is_empty() {
        return Err(format!(
            "cannot call generic function `{}`: generic functions are not supported by `lt call`",
            function.name
        ));
    }
    if function.is_api {
        Ok(export_name(&function.name))
    } else if function.is_export {
        Ok(format!(
            "Lt_{}{}",
            module_label(program, module.id),
            export_name(&function.name)
        ))
    } else {
        let names = call_bridge_names(program, module);
        names.fn_names.get(&index).cloned().ok_or_else(|| {
            format!(
                "private function `{}` in module `{}` is not reachable from the host runner",
                function.name, module.name
            )
        })
    }
}

pub(crate) fn call_binding_symbol(
    program: &IrProgram,
    module: &IrModule,
    index: usize,
) -> Result<String, String> {
    let binding = module.bindings.get(index).ok_or_else(|| {
        format!(
            "binding index {index} is out of range in module `{}`",
            module.name
        )
    })?;
    if binding.is_export {
        Ok(binding_export_name(&binding.name))
    } else {
        let names = call_bridge_names(program, module);
        names.binding_names.get(&index).cloned().ok_or_else(|| {
            format!(
                "private binding `{}` in module `{}` is not reachable from the host runner",
                binding.name, module.name
            )
        })
    }
}

pub(crate) fn call_struct_symbol(
    program: &IrProgram,
    module: &IrModule,
    name: &str,
) -> Result<String, String> {
    let (index, decl) = module
        .structs
        .iter()
        .enumerate()
        .find(|(_, decl)| decl.name == name)
        .ok_or_else(|| {
            format!(
                "cannot resolve struct type `{name}` in module `{}`",
                module.name
            )
        })?;
    if decl.is_api {
        Ok(export_name(name))
    } else if decl.is_export {
        Ok(format!(
            "Lt_{}{}",
            module_label(program, module.id),
            export_name(name)
        ))
    } else if !decl.generics.is_empty() {
        Err(format!(
            "private generic struct `{name}` in module `{}` is not reachable from the host runner",
            module.name
        ))
    } else {
        let names = call_bridge_names(program, module);
        names.struct_names.get(&index).cloned().ok_or_else(|| {
            format!(
                "private struct `{name}` in module `{}` is not reachable from the host runner",
                module.name
            )
        })
    }
}
