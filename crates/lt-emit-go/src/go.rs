//! Go emitter: renders the typed IR as Go 1.22+.

use std::collections::{BTreeSet, HashMap, HashSet};

use lt_hir::{ModuleId, Ty, TypeName};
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
fn export_name(name: &str) -> String {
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
        IrPattern::Variant { .. } => false,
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
        _ => 0,
    }
}

/// Names the emitter itself introduces at package scope. A user declaration
/// with one of these names would shadow the runtime import (`lt`) or turn a
/// plain function into Go's special `init`.
const GENERATED: &[&str] = &["init", "lt"];

fn local_name(name: &str) -> String {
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
    {
        out.push('_');
    }
    out
}

/// A struct field is exported, but must not collide with the generated
/// comparison/display methods of the same Go type.
fn field_name(name: &str) -> String {
    let out = export_name(name);
    match out.as_str() {
        "LtEq" | "LtCmp" | "LtDisplay" => format!("{out}_"),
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

fn package_name(module_name: &str) -> String {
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
        temps: 0,
        scopes: Vec::new(),
        ty_scopes: Vec::new(),
        taken: Vec::new(),
        reserved: BTreeSet::new(),
        used: BTreeSet::new(),
        uses_math: false,
        usage_mode: false,
        bridge_names: HashMap::new(),
        api_extra: String::new(),
        api_extra_names: HashSet::new(),
        plain_helpers: HashSet::new(),
    };

    let mut body = String::new();
    for decl in &module.enums {
        body.push_str(&emitter.enum_decl(decl));
        body.push('\n');
    }
    for strukt in &module.structs {
        if strukt.is_handle {
            continue;
        }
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
    for (owner, ty) in collect_api_helpers(program) {
        if owner != module.id {
            continue;
        }
        let decl = emitter.api_helper_decl(&ty);
        if !decl.is_empty() {
            body.push_str(&decl);
        }
    }
    body.push_str(&emitter.api_extra);

    trim_end(emitter.header(&body))
}

pub fn emit_tests(program: &IrProgram, module: &IrModule) -> Option<String> {
    if module.tests.is_empty() {
        return None;
    }

    let mut emitter = Emitter {
        program,
        module,
        temps: 0,
        scopes: Vec::new(),
        ty_scopes: Vec::new(),
        taken: Vec::new(),
        reserved: BTreeSet::new(),
        used: BTreeSet::new(),
        uses_math: false,
        usage_mode: false,
        bridge_names: HashMap::new(),
        api_extra: String::new(),
        api_extra_names: HashSet::new(),
        plain_helpers: HashSet::new(),
    };

    let mut body = String::new();
    for test in &module.tests {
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
    reserved.insert("math".to_string());

    let mut emitter = Emitter {
        program,
        module,
        temps: 0,
        scopes: Vec::new(),
        ty_scopes: Vec::new(),
        taken: Vec::new(),
        reserved,
        used: BTreeSet::new(),
        uses_math: false,
        usage_mode: true,
        bridge_names: HashMap::new(),
        api_extra: String::new(),
        api_extra_names: HashSet::new(),
        plain_helpers: HashSet::new(),
    };
    emitter.bridge_names = emitter.usage_bridge_names();
    // A usage example may only name a plain `Option`/`Result` type when the
    // program actually declares one for that instantiation.
    emitter.plain_helpers = collect_api_helpers(program)
        .into_iter()
        .map(|(owner, ty)| format!("{owner}:{}", mangle_ty(program, &ty)))
        .collect();

    // Every test block runs in order inside `main`; `declare` keeps the
    // emitted names unique, so no per-test functions or titles are needed.
    let mut body = String::new();
    for line in emitter.block_lines(&block, 1, &Tail::Plain) {
        body.push_str(&line);
        body.push('\n');
    }

    let mut out = String::new();
    out.push_str("// Generated by Lingua Tungga. Do not edit by hand.\n");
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
    if emitter.uses_math || mentions_ident(&body, "math.") {
        imports.push(("math".to_string(), "\t\"math\"\n".to_string()));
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
            || candidate == "math"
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

struct Emitter<'a> {
    program: &'a IrProgram,
    module: &'a IrModule,
    temps: usize,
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
    uses_math: bool,
    /// Rendering the runnable usage example (not package or test output).
    usage_mode: bool,
    /// Private package-level functions/bindings under an exported name so the
    /// generated `usage` program can reach them through the module import.
    bridge_names: HashMap<String, String>,
    /// Public api helpers generated while rendering (array conversions).
    api_extra: String,
    api_extra_names: HashSet<String>,
    /// `owner:mangled` of every `Option`/`Result` instantiation whose plain
    /// host type the program declares, i.e. the ones a usage example can name.
    plain_helpers: HashSet<String>,
}

/// A stable label for a module: its package name, plus the module id only when
/// two packages share a name. Helper type names must not depend on build order.
fn module_label(program: &IrProgram, module: ModuleId) -> String {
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

/// Go type name fragment for an api helper (`OptInt`, `ResShopBookStr`, …).
fn mangle_ty(program: &IrProgram, ty: &Ty) -> String {
    match ty {
        Ty::Int => "Int".to_string(),
        Ty::Float => "Float".to_string(),
        Ty::Bool => "Bool".to_string(),
        Ty::Str => "Str".to_string(),
        Ty::Unit => "Unit".to_string(),
        Ty::Array(inner, dims) => {
            let dims: Vec<String> = dims.iter().map(u64::to_string).collect();
            format!("Arr{}{}", dims.join("_"), mangle_ty(program, inner))
        }
        Ty::Option(inner) => format!("Opt{}", mangle_ty(program, inner)),
        Ty::Result(ok, err) => format!("Res{}_{}", mangle_ty(program, ok), mangle_ty(program, err)),
        Ty::Named(name, _) => format!(
            "{}{}",
            module_label(program, name.module),
            export_name(&name.name)
        ),
        // Distinct instantiations must not share one helper type: a function
        // or handle payload is erased to `any` in the runtime representation.
        Ty::Fn(params, ret) => format!(
            "Fn{}_{}",
            params
                .iter()
                .map(|param| mangle_ty(program, param))
                .collect::<Vec<_>>()
                .join("_"),
            mangle_ty(program, ret)
        ),
        Ty::FnPtr(params, ret) => format!(
            "FnPtr{}_{}",
            params
                .iter()
                .map(|param| mangle_ty(program, param))
                .collect::<Vec<_>>()
                .join("_"),
            mangle_ty(program, ret)
        ),
        Ty::Handle(name) => format!(
            "H{}{}",
            module_label(program, name.module),
            export_name(&name.name)
        ),
        Ty::List(inner) => format!("List{}", mangle_ty(program, inner)),
        Ty::Set(inner) => format!("Set{}", mangle_ty(program, inner)),
        Ty::Map(key, value) => format!(
            "Map{}_{}",
            mangle_ty(program, key),
            mangle_ty(program, value)
        ),
        Ty::Dict(value) => format!("Dict{}", mangle_ty(program, value)),
        Ty::Generic(name) => export_name(name),
        Ty::Var(_) | Ty::Error => "Any".to_string(),
    }
}

/// `Eq`/`Ord`/`Display` for a plain api type, expressed through the runtime
/// value it converts to. A plain value is a host value like any other, so a
/// consumer that prints it needs the same interface the runtime type has.
fn plain_value_methods(name: &str, from: &str) -> String {
    format!(
        "func (v {name}) LtEq(other any) bool {{\n\tpeer, ok := other.({name})\n\treturn ok && lt.Eq({from}(v), {from}(peer))\n}}\n\nfunc (v {name}) LtCmp(other any) int {{\n\tpeer, ok := other.({name})\n\tif !ok {{\n\t\treturn 0\n\t}}\n\treturn lt.Cmp({from}(v), {from}(peer))\n}}\n\nfunc (v {name}) LtDisplay() string {{\n\treturn lt.Disp({from}(v))\n}}\n\nfunc (v {name}) String() string {{\n\treturn v.LtDisplay()\n}}\n\n"
    )
}

/// The field a plain `api enum` stores its `index`-th payload of `variant` in.
/// A single payload keeps the variant's own name; several are numbered.
fn public_variant_field(variant: &IrVariant, index: usize) -> String {
    let base = export_name(&variant.name);
    let mut field = if variant.payload.len() == 1 {
        base
    } else {
        format!("{base}{index}")
    };
    // `Tag` already names the discriminant.
    if field == "Tag" {
        field.push_str("Value");
    }
    field
}

/// The module that owns the plain host type for an api-instantiated helper:
/// the leftmost named type, else the prelude (where `Option<Int>` lives once).
fn api_owner(program: &IrProgram, ty: &Ty) -> ModuleId {
    match ty {
        Ty::Named(name, _) => name.module,
        Ty::Array(inner, _) | Ty::Option(inner) => api_owner(program, inner),
        Ty::Result(ok, err) => {
            let left = api_owner(program, ok);
            if left != program_prelude(program) {
                left
            } else {
                api_owner(program, err)
            }
        }
        _ => program_prelude(program),
    }
}

fn api_needs_conversion(ty: &Ty) -> bool {
    match ty {
        Ty::Option(_) | Ty::Result(_, _) | Ty::Named(_, _) => true,
        Ty::Array(inner, _) => api_needs_conversion(inner),
        _ => false,
    }
}

/// True when an api helper is owned by the prelude, so the prelude package must
/// be emitted even if no runtime expression references it.
pub fn api_references_prelude(program: &IrProgram) -> bool {
    let prelude = program_prelude(program);
    collect_api_helpers(program)
        .iter()
        .any(|(owner, _)| *owner == prelude)
}

/// Every `Option`/`Result` instantiation that appears in an api position, with
/// the module that must define its plain host type.
fn collect_api_helpers(program: &IrProgram) -> Vec<(ModuleId, Ty)> {
    fn walk(
        program: &IrProgram,
        ty: &Ty,
        out: &mut Vec<(ModuleId, Ty)>,
        seen: &mut HashSet<String>,
    ) {
        match ty {
            Ty::Option(_) | Ty::Result(_, _) => {
                let owner = api_owner(program, ty);
                let key = format!("{owner}:{}", mangle_ty(program, ty));
                if seen.insert(key) {
                    out.push((owner, ty.clone()));
                }
                match ty {
                    Ty::Option(inner) => walk(program, inner, out, seen),
                    Ty::Result(ok, err) => {
                        walk(program, ok, out, seen);
                        walk(program, err, out, seen);
                    }
                    _ => {}
                }
            }
            Ty::Array(inner, _) => walk(program, inner, out, seen),
            _ => {}
        }
    }

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for module in &program.modules {
        for strukt in &module.structs {
            if !strukt.is_api {
                continue;
            }
            for field in &strukt.fields {
                walk(program, &field.ty, &mut out, &mut seen);
            }
        }
        for enumeration in &module.enums {
            if !enumeration.is_api {
                continue;
            }
            for variant in &enumeration.variants {
                for payload in &variant.payload {
                    walk(program, payload, &mut out, &mut seen);
                }
            }
        }
        for function in &module.functions {
            if !function.is_api {
                continue;
            }
            for param in &function.params {
                walk(program, &param.ty, &mut out, &mut seen);
            }
            walk(program, &function.ret, &mut out, &mut seen);
        }
    }
    out.sort_by_key(|(owner, ty)| (*owner, mangle_ty(program, ty)));
    out
}

impl<'a> Emitter<'a> {
    /// Whether a usage example writes values of `ty` in the plain api shape
    /// (`Price`, `LtOptInt`) instead of the runtime one (`PriceImpl`,
    /// `lt.Variant`). Only the api contract is reachable from another package,
    /// so a value is plain exactly when that shape exists for its type.
    fn is_plain(&self, ty: &Ty) -> bool {
        if !self.api_usage() {
            return false;
        }
        match ty {
            Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::Unit | Ty::Handle(_) => true,
            Ty::FnPtr(params, ret) => {
                params.iter().all(|param| self.is_plain(param)) && self.is_plain(ret)
            }
            Ty::Array(inner, _) => self.is_plain(inner),
            Ty::Option(inner) => self.is_plain(inner) && self.plain_helper(ty),
            Ty::Result(ok, err) => self.is_plain(ok) && self.is_plain(err) && self.plain_helper(ty),
            Ty::Named(name, args) => {
                self.is_api_type(name) && args.iter().all(|arg| self.is_plain(arg))
            }
            _ => false,
        }
    }

    /// A usage example leans on the plain contract shape only when its own
    /// module declares api surface. A module without it has nothing to line up
    /// with, so its example keeps the runtime shape it always had.
    fn api_usage(&self) -> bool {
        self.usage_mode
            && (self.module.functions.iter().any(|decl| decl.is_api)
                || self.module.structs.iter().any(|decl| decl.is_api)
                || self.module.enums.iter().any(|decl| decl.is_api))
    }

    /// Rewrite a value into the runtime shape, converting a plain one back.
    fn runtime_code(&mut self, ty: &Ty, code: &str) -> String {
        if self.is_plain(ty) {
            self.convert_from_public(ty, code)
        } else {
            code.to_string()
        }
    }

    /// Rewrite a runtime value into the plain shape of `ty`.
    fn plain_code(&mut self, ty: &Ty, code: &str) -> String {
        if self.is_plain(ty) {
            self.convert_to_public(ty, code)
        } else {
            code.to_string()
        }
    }

    fn is_api_type(&self, name: &TypeName) -> bool {
        let module = &self.program.modules[name.module];
        module
            .structs
            .iter()
            .any(|decl| decl.name == name.name && decl.is_api)
            || module
                .enums
                .iter()
                .any(|decl| decl.name == name.name && decl.is_api)
    }

    /// The program declares a plain host type for this instantiation because
    /// an api signature uses it too.
    fn plain_helper(&self, ty: &Ty) -> bool {
        let key = format!(
            "{}:{}",
            api_owner(self.program, ty),
            mangle_ty(self.program, ty)
        );
        self.plain_helpers.contains(&key)
    }

    /// Whether a plain value of `ty` can carry `Eq`/`Ord`/`Display`. A thin
    /// function pointer and an opaque handle cannot, exactly like in the
    /// runtime shape.
    fn plain_value_ty(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Handle(_) | Ty::Fn(_, _) | Ty::FnPtr(_, _) => false,
            Ty::Array(inner, _) => self.plain_value_ty(inner),
            Ty::Option(inner) => self.plain_value_ty(inner),
            Ty::Result(ok, err) => self.plain_value_ty(ok) && self.plain_value_ty(err),
            Ty::Named(name, _) => {
                if let Some(decl) = self.struct_info(name.module, &name.name) {
                    decl.fields
                        .iter()
                        .all(|field| self.plain_value_ty(&field.ty))
                } else if let Some(decl) = self.enum_info(name.module, &name.name) {
                    decl.variants
                        .iter()
                        .all(|variant| variant.payload.iter().all(|ty| self.plain_value_ty(ty)))
                } else {
                    false
                }
            }
            _ => true,
        }
    }

    /// `export` without `api` keeps the symbol reachable from Go but out of the
    /// contract namespace; the manifest never names it.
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

    /// The runtime-side name of a struct: `XImpl` for api, mangled for
    /// `export` without api, source name otherwise. A usage example only sees
    /// the contract, so it names the plain struct.
    fn struct_target(&self, module: ModuleId, name: &str) -> String {
        match self.struct_info(module, name) {
            Some(decl) if decl.is_api && self.usage_mode => export_name(name),
            Some(decl) if decl.is_api => format!("{}Impl", export_name(name)),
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

    /// The Go identifier an LT-internal reference resolves to: api functions
    /// use their runtime implementation, never the public wrapper. A usage
    /// example is outside the package, so it can only call the public wrapper.
    fn fn_target(&self, module: ModuleId, name: &str) -> String {
        match self.program.modules[module]
            .functions
            .iter()
            .find(|decl| decl.name == name)
        {
            Some(decl) if decl.is_api && self.usage_mode => export_name(name),
            Some(decl) if decl.is_api => {
                format!("{}Impl", export_name(name))
            }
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

    /// Reference to a generated plain `Option`/`Result` type, qualified when
    /// it lives in another module.
    fn api_helper_ref(&mut self, ty: &Ty) -> String {
        let owner = api_owner(self.program, ty);
        self.use_module(owner);
        let name = format!("Lt{}", mangle_ty(self.program, ty));
        self.qualify(owner, &name)
    }

    fn api_conversion(&mut self, ty: &Ty, to_public: bool) -> String {
        let (owner, base) = match ty {
            Ty::Named(name, _) => (name.module, export_name(&name.name)),
            _ => (api_owner(self.program, ty), mangle_ty(self.program, ty)),
        };
        self.use_module(owner);
        let prefix = if to_public { "LtTo" } else { "LtFrom" };
        let name = format!("{prefix}{base}");
        self.qualify(owner, &name)
    }

    fn public_type(&mut self, ty: &Ty) -> String {
        match ty {
            Ty::Int => "int64".to_string(),
            Ty::Float => "float64".to_string(),
            Ty::Bool => "bool".to_string(),
            Ty::Str => "string".to_string(),
            Ty::Unit => "struct{}".to_string(),
            Ty::Array(inner, dims) => {
                let mut text = self.public_type(inner);
                for length in dims.iter().rev() {
                    text = format!("[{length}]{text}");
                }
                text
            }
            Ty::Option(_) | Ty::Result(_, _) => self.api_helper_ref(ty),
            Ty::Named(name, _) => {
                self.use_module(name.module);
                let base = export_name(&name.name);
                self.qualify(name.module, &base)
            }
            // Erased host types and thin pointers keep one spelling; spelling it
            // here keeps `type_ref` from calling back into this function.
            Ty::Handle(_) => "any".to_string(),
            Ty::FnPtr(params, ret) => {
                let rendered: Vec<String> =
                    params.iter().map(|param| self.public_type(param)).collect();
                format!("func({}) {}", rendered.join(", "), self.public_type(ret))
            }
            other => self.type_ref(other),
        }
    }

    fn public_zero(&mut self, ty: &Ty) -> String {
        match ty {
            Ty::Int => "0".to_string(),
            Ty::Float => "0".to_string(),
            Ty::Bool => "false".to_string(),
            Ty::Str => "\"\"".to_string(),
            Ty::Unit => "struct{}{}".to_string(),
            // Erased host types have no composite literal.
            Ty::Handle(_) | Ty::Fn(_, _) | Ty::FnPtr(_, _) => "nil".to_string(),
            _ => format!("{}{{}}", self.public_type(ty)),
        }
    }

    fn convert_to_public(&mut self, ty: &Ty, expr: &str) -> String {
        if !api_needs_conversion(ty) {
            return expr.to_string();
        }
        match ty {
            Ty::Array(_, _) => {
                let function = self.array_conversion(ty, true);
                format!("{function}({expr})")
            }
            _ => {
                let function = self.api_conversion(ty, true);
                format!("{function}({expr})")
            }
        }
    }

    fn convert_from_public(&mut self, ty: &Ty, expr: &str) -> String {
        if !api_needs_conversion(ty) {
            return expr.to_string();
        }
        match ty {
            Ty::Array(_, _) => {
                let function = self.array_conversion(ty, false);
                format!("{function}({expr})")
            }
            _ => {
                let function = self.api_conversion(ty, false);
                format!("{function}({expr})")
            }
        }
    }

    fn array_conversion(&mut self, ty: &Ty, to_public: bool) -> String {
        let name = format!(
            "Lt{}{}",
            if to_public { "To" } else { "From" },
            mangle_ty(self.program, ty)
        );
        if !self.api_extra_names.insert(name.clone()) {
            return name;
        }
        let Ty::Array(inner, dims) = ty else {
            return name;
        };
        let element = if dims.len() == 1 {
            (**inner).clone()
        } else {
            Ty::Array(inner.clone(), dims[1..].to_vec())
        };
        let public_ty = self.public_type(ty);
        let internal_ty = self.type_ref(ty);
        let (param, result, assigned) = if to_public {
            (
                internal_ty,
                public_ty.clone(),
                self.convert_to_public(&element, "v[i]"),
            )
        } else {
            (
                public_ty.clone(),
                internal_ty,
                self.convert_from_public(&element, "v[i]"),
            )
        };
        let body = format!(
            "func {name}(v {param}) {result} {{\n\tvar out {result}\n\tfor i := range v {{\n\t\tout[i] = {assigned}\n\t}}\n\treturn out\n}}\n\n"
        );
        self.api_extra.push_str(&body);
        name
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
        if self.uses_math || mentions_ident(body, "math.") {
            imports.push(("math".to_string(), "\t\"math\"\n".to_string()));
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
        self.temps += 1;
        format!("__{prefix}{}", self.temps)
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

    /// Reserve a unique local for `name` in the current block. Only a usage
    /// example flattens several test bodies into one function, so only there
    /// can two unrelated bindings want the same spelling.
    fn declare(&mut self, name: &str) -> String {
        if !self.usage_mode {
            return local_name(name);
        }
        let base = local_name(name);
        let reserved = &self.reserved;
        let taken = self
            .taken
            .last_mut()
            .expect("a declaration needs an enclosing scope");
        let mut candidate = base.clone();
        let mut index = 2;
        while taken.contains(&candidate) || reserved.contains(&candidate) {
            candidate = format!("{base}_{index}");
            index += 1;
        }
        taken.insert(candidate.clone());
        self.scopes
            .last_mut()
            .expect("a declaration needs an enclosing scope")
            .insert(name.to_string(), candidate.clone());
        candidate
    }

    /// The innermost emitted name for a source binding, falling back to the
    /// plain conversion for parameters and names outside any tracked scope.
    fn resolve(&self, name: &str) -> String {
        for scope in self.scopes.iter().rev() {
            if let Some(mapped) = scope.get(name) {
                return mapped.clone();
            }
        }
        local_name(name)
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
    /// record does; a native array, a float, or a host pointer does not.
    fn has_stringer(&self, ty: &Ty) -> bool {
        matches!(
            ty,
            Ty::Int
                | Ty::Bool
                | Ty::Str
                | Ty::Named(..)
                | Ty::Option(_)
                | Ty::Result(_, _)
                | Ty::List(_)
                | Ty::Set(_)
                | Ty::Map(_, _)
                | Ty::Dict(_)
        )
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
        let private = self
            .module
            .functions
            .iter()
            .filter(|function| !function.is_export && !function.is_api)
            .map(|function| function.name.as_str())
            .chain(
                self.module
                    .bindings
                    .iter()
                    .filter(|binding| !binding.is_export)
                    .map(|binding| binding.name.as_str()),
            );
        for name in private {
            let mut candidate = format!("LtUsage{}", export_name(name));
            while declared.contains(&candidate) || names.values().any(|used| used == &candidate) {
                candidate.push('_');
            }
            names.insert(name.to_string(), candidate);
        }
        names
    }

    fn usage_bridge_decl(&mut self, name: &str) -> String {
        let Some(bridge) = self.bridge_names.get(name).cloned() else {
            return String::new();
        };
        let target = local_name(name);
        if let Some(function) = self
            .module
            .functions
            .iter()
            .find(|function| function.name == name)
            .cloned()
        {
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
        let mut body = String::new();
        for name in functions.iter().chain(bindings.iter()) {
            body.push_str(&self.usage_bridge_decl(name));
        }
        if body.is_empty() {
            return String::new();
        }
        // The bridge file lives in the package it describes, so importing that
        // package would be a cycle.
        let self_used = self.used.remove(&self.module.id);
        let out = self.header(&body);
        if self_used {
            self.used.insert(self.module.id);
        }
        trim_end(out)
    }

    fn type_ref(&mut self, ty: &Ty) -> String {
        if self.is_plain(ty) {
            return self.public_type(ty);
        }
        match ty {
            Ty::Int => "int64".to_string(),
            Ty::Float => "float64".to_string(),
            Ty::Bool => "bool".to_string(),
            Ty::Str => "string".to_string(),
            Ty::Unit => "".to_string(),
            Ty::List(inner) => format!("lt.List[{}]", self.type_ref(inner)),
            Ty::Array(inner, dims) => {
                let mut text = self.type_ref(inner);
                for length in dims.iter().rev() {
                    text = format!("[{length}]{text}");
                }
                text
            }
            Ty::Set(inner) => format!("lt.Set[{}]", self.type_ref(inner)),
            Ty::Map(key, value) => {
                format!("lt.Map[{}, {}]", self.type_ref(key), self.type_ref(value))
            }
            Ty::Dict(value) => format!("lt.Dict[{}]", self.type_ref(value)),
            Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
                let rendered: Vec<String> =
                    params.iter().map(|param| self.type_ref(param)).collect();
                format!("func({}) {}", rendered.join(", "), self.type_ref(ret))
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

    fn cast(&mut self, ty: &Ty, expr: &str) -> String {
        let target = self.type_ref(ty);
        format!("{}.({})", expr, target)
    }

    /// How a usage example writes a variant in the plain api shape: a plain
    /// `Option`/`Result` literal, or the generated public constructor of an
    /// `api enum`.
    fn plain_variant(
        &mut self,
        target: &VariantRef,
        variant: &str,
        ty: &Ty,
        rendered: &[String],
    ) -> String {
        match target {
            VariantRef::Option => {
                let helper = self.api_helper_ref(ty);
                if variant == "Some" {
                    format!("{helper}{{Tag: {helper}Some, Value: {}}}", rendered[0])
                } else {
                    format!("{helper}{{}}")
                }
            }
            VariantRef::Result => {
                let helper = self.api_helper_ref(ty);
                if variant == "Ok" {
                    format!("{helper}{{Tag: {helper}Ok, Ok: {}}}", rendered[0])
                } else {
                    // Tag 0 is the error case, so the plain zero value is enough.
                    format!("{helper}{{Err: {}}}", rendered[0])
                }
            }
            VariantRef::Enum { module, name } => {
                self.use_module(*module);
                let constructor = format!("New{}{}", export_name(name), export_name(variant));
                let reference = self.qualify(*module, &constructor);
                format!("{reference}({})", rendered.join(", "))
            }
        }
    }

    /// The condition an arm needs to select `variant` on a plain value.
    fn plain_tag_condition(&mut self, binding: &str, ty: &Ty, variant: &str) -> String {
        let (tag, positive) = match ty {
            Ty::Option(_) => (
                format!("{}Some", self.api_helper_ref(ty)),
                variant == "some",
            ),
            Ty::Result(_, _) => (format!("{}Ok", self.api_helper_ref(ty)), variant == "ok"),
            Ty::Named(name, _) => {
                self.use_module(name.module);
                let tag = format!("{}{}Tag", export_name(&name.name), export_name(variant));
                let tag = self.qualify(name.module, &tag);
                (tag, true)
            }
            _ => return format!("{binding}.Tag == {}", quote(variant)),
        };
        if positive {
            format!("{binding}.Tag == {tag}")
        } else {
            format!("{binding}.Tag != {tag}")
        }
    }

    /// The field a plain value stores its `index`-th payload in, with the type
    /// that field has.
    fn plain_payload(
        &self,
        binding: &str,
        ty: &Ty,
        variant: &str,
        index: usize,
    ) -> Option<(String, Ty)> {
        match ty {
            Ty::Option(inner) => Some((format!("{binding}.Value"), (**inner).clone())),
            Ty::Result(ok, err) => {
                if variant == "ok" {
                    Some((format!("{binding}.Ok"), (**ok).clone()))
                } else {
                    Some((format!("{binding}.Err"), (**err).clone()))
                }
            }
            Ty::Named(name, _) => {
                let decl = self.enum_info(name.module, &name.name)?.clone();
                let decl_variant = decl.variants.iter().find(|item| item.name == variant)?;
                let payload = decl_variant.payload.get(index)?.clone();
                let field = public_variant_field(decl_variant, index);
                Some((format!("{binding}.{field}"), payload))
            }
            _ => None,
        }
    }

    /// The type of a value, when the expression carries one. Only the plain
    /// shape question asks for it, so an unknown type stays runtime-shaped.
    fn expr_ty(&self, expr: &IrExpr) -> Option<Ty> {
        match expr {
            IrExpr::Int(_) => Some(Ty::Int),
            IrExpr::Float(_) => Some(Ty::Float),
            IrExpr::Str(_) => Some(Ty::Str),
            IrExpr::Bool(_) => Some(Ty::Bool),
            IrExpr::Var(name) => self.binding_ty(name),
            IrExpr::FnCall { ty, .. }
            | IrExpr::FnRef { ty, .. }
            | IrExpr::Builtin { ty, .. }
            | IrExpr::Math { ty, .. }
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
            | IrExpr::ToStr { ty, .. }
            | IrExpr::Try { ty, .. }
            | IrExpr::If { ty, .. }
            | IrExpr::Match { ty, .. }
            | IrExpr::Bin { ty, .. }
            | IrExpr::Un { ty, .. } => Some(ty.clone()),
            IrExpr::Print { .. }
            | IrExpr::Template { .. }
            | IrExpr::Expect { .. }
            | IrExpr::Lambda { .. } => None,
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
                    "var {name} = lt.Variant{{Tag: {}, Order: {order}, Type: {}}}\n\n",
                    quote(&variant.name),
                    quote(&decl.name)
                ));
            } else {
                let params: Vec<String> = variant
                    .payload
                    .iter()
                    .enumerate()
                    .map(|(index, ty)| format!("_{index} {}", self.type_ref(ty)))
                    .collect();
                let values: Vec<String> = (0..variant.payload.len())
                    .map(|index| format!("_{index}"))
                    .collect();
                out.push_str(&format!(
                    "func {name}{decl_generics}({}) lt.Variant {{\n\treturn lt.Variant{{Tag: {}, Order: {order}, Type: {}, Values: []any{{{}}}}}\n}}\n\n",
                    params.join(", "),
                    quote(&variant.name),
                    quote(&decl.name),
                    values.join(", ")
                ));
            }
        }
        if decl.is_api {
            while out.ends_with("\n\n") {
                out.pop();
            }
            out.push('\n');
            out.push_str(&self.public_enum_decl(decl));
        }
        // Each variant is followed by a blank line, but the declaration itself
        // should end with exactly one newline; `emit_module` adds the separator.
        while out.ends_with("\n\n") {
            out.pop();
        }
        out
    }

    /// The plain contract enum: a tag plus one typed field per variant payload.
    fn public_enum_decl(&mut self, decl: &IrEnum) -> String {
        let name = export_name(&decl.name);
        let tags: Vec<String> = decl
            .variants
            .iter()
            .enumerate()
            .map(|(order, variant)| {
                format!("{name}{}Tag uint8 = {order}", export_name(&variant.name))
            })
            .collect();

        let mut fields: Vec<(String, String)> = Vec::new();
        for variant in &decl.variants {
            for (index, ty) in variant.payload.iter().enumerate() {
                let field = public_variant_field(variant, index);
                fields.push((field, self.public_type(ty)));
            }
        }
        let width = fields
            .iter()
            .map(|(field, _)| field.len())
            .chain(std::iter::once("Tag".len()))
            .max()
            .unwrap_or(0);

        let mut out = String::new();
        out.push_str(&format!("type {name} struct {{\n"));
        out.push_str(&format!("\tTag{}uint8\n", " ".repeat(width - 3 + 1)));
        for (field, ty) in &fields {
            out.push_str(&format!(
                "\t{field}{}{ty}\n",
                " ".repeat(width - field.len() + 1)
            ));
        }
        out.push_str("}\n\n");

        if !tags.is_empty() {
            let width = tags
                .iter()
                .map(|tag| tag.split(" uint8").next().unwrap_or(tag).len())
                .max()
                .unwrap_or(0);
            out.push_str("const (\n");
            for tag in &tags {
                let (name, rest) = tag.split_once(" uint8").unwrap_or((tag, ""));
                out.push_str(&format!(
                    "\t{name}{} uint8{rest}\n",
                    " ".repeat(width - name.len())
                ));
            }
            out.push_str(")\n\n");
        }

        for variant in &decl.variants {
            let base = export_name(&variant.name);
            let params: Vec<String> = variant
                .payload
                .iter()
                .enumerate()
                .map(|(index, ty)| {
                    let ty = self.public_type(ty);
                    format!("_{index} {ty}")
                })
                .collect();
            if variant.payload.is_empty() {
                out.push_str(&format!(
                    "func New{name}{base}() {name} {{ return {name}{{Tag: {name}{base}Tag}} }}\n\n"
                ));
            } else {
                let mut literal = format!("Tag: {name}{base}Tag");
                for index in 0..variant.payload.len() {
                    let field = public_variant_field(variant, index);
                    literal.push_str(&format!(", {field}: _{index}"));
                }
                out.push_str(&format!(
                    "func New{name}{base}({}) {name} {{ return {name}{{{literal}}} }}\n\n",
                    params.join(", ")
                ));
            }
        }

        out.push_str(&format!("func LtTo{name}(v lt.Variant) {name} {{\n"));
        out.push_str("\tswitch v.Tag {\n");
        for (order, variant) in decl.variants.iter().enumerate() {
            let base = export_name(&variant.name);
            out.push_str(&format!("\tcase {}:\n", quote(&variant.name)));
            let mut literal = format!("Tag: {name}{base}Tag");
            for (index, ty) in variant.payload.iter().enumerate() {
                let field = public_variant_field(variant, index);
                let internal = self.type_ref(ty);
                let value = self.convert_to_public(ty, &format!("v.Values[{index}].({internal})"));
                literal.push_str(&format!(", {field}: {value}"));
            }
            out.push_str(&format!("\t\treturn {name}{{{literal}}}\n"));
            let _ = order;
        }
        out.push_str("\t}\n");
        out.push_str(&format!("\treturn {name}{{}}\n"));
        out.push_str("}\n\n");

        out.push_str(&format!("func LtFrom{name}(v {name}) lt.Variant {{\n"));
        out.push_str("\tswitch v.Tag {\n");
        for (order, variant) in decl.variants.iter().enumerate() {
            let base = export_name(&variant.name);
            out.push_str(&format!("\tcase {name}{base}Tag:\n"));
            let values: Vec<String> = variant
                .payload
                .iter()
                .enumerate()
                .map(|(index, ty)| {
                    let field = public_variant_field(variant, index);
                    self.convert_from_public(ty, &format!("v.{field}"))
                })
                .collect();
            out.push_str(&format!(
                "\t\treturn lt.Variant{{Tag: {}, Order: {order}, Type: {}, Values: []any{{{}}}}}\n",
                quote(&variant.name),
                quote(&decl.name),
                values.join(", ")
            ));
        }
        out.push_str("\t}\n");
        out.push_str("\treturn lt.Variant{}\n");
        out.push_str("}\n\n");

        if decl
            .variants
            .iter()
            .all(|variant| variant.payload.iter().all(|ty| self.plain_value_ty(ty)))
        {
            out.push_str(&plain_value_methods(&name, &format!("LtFrom{name}")));
        }
        out
    }

    fn struct_decl(&mut self, class: &IrStruct) -> String {
        let internal = self.struct_target(self.module.id, &class.name);
        let mut out = self.internal_struct_decl(class, &internal);
        if class.is_api {
            while out.ends_with("\n\n") {
                out.pop();
            }
            out.push('\n');
            out.push_str(&self.public_struct_decl(class));
        }
        out
    }

    fn ty_has_fnptr(&self, ty: &Ty) -> bool {
        let mut seen = HashSet::new();
        self.ty_has_fnptr_in(ty, &mut seen)
    }

    fn ty_has_fnptr_in(&self, ty: &Ty, seen: &mut HashSet<TypeName>) -> bool {
        match ty {
            Ty::FnPtr(_, _) => true,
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
            out.push_str(&format!("\treturn {target}(self)\n"));
        } else if class.fields.is_empty() {
            out.push_str(&format!("\treturn {}\n", quote(&class.name)));
        } else {
            let mut expression = quote(&format!("{}(", class.name));
            for (index, field) in class.fields.iter().enumerate() {
                if index > 0 {
                    expression.push_str(" + \", \"");
                }
                expression.push_str(&format!(
                    " + {} + lt.Disp(self.{})",
                    quote(&format!("{}: ", field.name)),
                    field_name(&field.name)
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

    /// Plain `Option`/`Result` types shared by every api signature that uses
    /// the same instantiation.
    fn api_helper_decl(&mut self, ty: &Ty) -> String {
        let name = format!("Lt{}", mangle_ty(self.program, ty));
        let mangled = mangle_ty(self.program, ty);
        let plain = self.plain_value_ty(ty);
        match ty {
            Ty::Option(inner) => {
                let value = self.public_type(inner);
                let internal = self.type_ref(inner);
                let to = self.convert_to_public(inner, &format!("v.Values[0].({internal})"));
                let from = self.convert_from_public(inner, "v.Value");
                let mut out = format!(
                    "type {name} struct {{\n\tTag   uint8\n\tValue {value}\n}}\n\nconst {name}Some uint8 = 1\n\nfunc LtTo{mangled}(v lt.Variant) {name} {{\n\tif v.Tag == \"some\" {{\n\t\treturn {name}{{Tag: {name}Some, Value: {to}}}\n\t}}\n\treturn {name}{{}}\n}}\n\nfunc LtFrom{mangled}(v {name}) lt.Variant {{\n\tif v.Tag == {name}Some {{\n\t\treturn lt.Some({from})\n\t}}\n\treturn lt.None()\n}}\n\n"
                );
                if plain {
                    out.push_str(&plain_value_methods(&name, &format!("LtFrom{mangled}")));
                }
                out
            }
            Ty::Result(ok, err) => {
                let ok_public = self.public_type(ok);
                let err_public = self.public_type(err);
                let ok_internal = self.type_ref(ok);
                let err_internal = self.type_ref(err);
                let to_ok = self.convert_to_public(ok, &format!("v.Values[0].({ok_internal})"));
                let to_err = self.convert_to_public(err, &format!("v.Values[0].({err_internal})"));
                let from_ok = self.convert_from_public(ok, "v.Ok");
                let from_err = self.convert_from_public(err, "v.Err");
                let zero_ok = self.public_zero(ok);
                let zero_err = self.public_zero(err);
                let mut out = format!(
                    "type {name} struct {{\n\tTag uint8\n\tOk  {ok_public}\n\tErr {err_public}\n}}\n\nconst {name}Ok uint8 = 1\n\nfunc LtTo{mangled}(v lt.Variant) {name} {{\n\tif v.Tag == \"ok\" {{\n\t\treturn {name}{{Tag: {name}Ok, Ok: {to_ok}, Err: {zero_err}}}\n\t}}\n\treturn {name}{{Tag: 0, Ok: {zero_ok}, Err: {to_err}}}\n}}\n\nfunc LtFrom{mangled}(v {name}) lt.Variant {{\n\tif v.Tag == {name}Ok {{\n\t\treturn lt.Ok({from_ok})\n\t}}\n\treturn lt.Err({from_err})\n}}\n\n"
                );
                if plain {
                    out.push_str(&plain_value_methods(&name, &format!("LtFrom{mangled}")));
                }
                out
            }
            _ => String::new(),
        }
    }

    /// The plain contract struct: every field is a host or generated plain
    /// type. `LtTo*`/`LtFrom*` convert to and from the runtime representation.
    fn public_struct_decl(&mut self, class: &IrStruct) -> String {
        let public = export_name(&class.name);
        let internal = format!("{public}Impl");
        let field_names: Vec<String> = class
            .fields
            .iter()
            .map(|field| field_name(&field.name))
            .collect();
        let field_types: Vec<String> = class
            .fields
            .iter()
            .map(|field| self.public_type(&field.ty))
            .collect();
        let width = field_names.iter().map(String::len).max().unwrap_or(0);

        let mut out = String::new();
        out.push_str(&format!("type {public} struct {{\n"));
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
            .zip(&field_types)
            .map(|(field, ty)| format!("{} {ty}", local_name(&field.name)))
            .collect();
        out.push_str(&format!(
            "func New{public}({}) {public} {{\n",
            params.join(", ")
        ));
        if class.fields.is_empty() {
            out.push_str(&format!("\treturn {public}{{}}\n"));
        } else {
            out.push_str(&format!("\treturn {public}{{\n"));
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

        // A plain struct is what a consumer holds, so it needs the value
        // methods the runtime type has; the conversion keeps one implementation.
        if class
            .fields
            .iter()
            .all(|field| self.plain_value_ty(&field.ty))
        {
            out.push_str(&plain_value_methods(&public, &format!("LtFrom{public}")));
        }

        let conversions: Vec<(String, String)> = class
            .fields
            .iter()
            .map(|field| {
                let name = field_name(&field.name);
                (
                    self.convert_to_public(&field.ty, &format!("v.{name}")),
                    self.convert_from_public(&field.ty, &format!("v.{name}")),
                )
            })
            .collect();

        out.push_str(&format!("func LtTo{public}(v {internal}) {public} {{\n"));
        if class.fields.is_empty() {
            out.push_str(&format!("\treturn {public}{{}}\n"));
        } else {
            let key_width = class
                .fields
                .iter()
                .map(|field| field_name(&field.name).len())
                .max()
                .unwrap_or(0);
            out.push_str(&format!("\treturn {public}{{\n"));
            for (field, (to, _)) in class.fields.iter().zip(&conversions) {
                let name = field_name(&field.name);
                out.push_str(&format!(
                    "\t\t{name}:{} {to},\n",
                    " ".repeat(key_width.saturating_sub(name.len()))
                ));
            }
            out.push_str("\t}\n");
        }
        out.push_str("}\n\n");

        out.push_str(&format!("func LtFrom{public}(v {public}) {internal} {{\n"));
        if class.fields.is_empty() {
            out.push_str(&format!("\treturn {internal}{{}}\n"));
        } else {
            let key_width = class
                .fields
                .iter()
                .map(|field| field_name(&field.name).len())
                .max()
                .unwrap_or(0);
            out.push_str(&format!("\treturn {internal}{{\n"));
            for (field, (_, from)) in class.fields.iter().zip(&conversions) {
                let name = field_name(&field.name);
                out.push_str(&format!(
                    "\t\t{name}:{} {from},\n",
                    " ".repeat(key_width.saturating_sub(name.len()))
                ));
            }
            out.push_str("\t}\n");
        }
        out.push_str("}\n");
        out
    }

    fn fn_decl(&mut self, function: &IrFn) -> String {
        if !function.is_api {
            return self.internal_fn_decl(function);
        }
        let mut out = self.internal_fn_decl(function);
        out.push_str(&self.public_fn_decl(function));
        out
    }

    /// The contract wrapper: plain parameters and result, converted around the
    /// runtime implementation. LT-internal calls skip this wrapper and use the
    /// `*Impl` function directly.
    fn public_fn_decl(&mut self, function: &IrFn) -> String {
        let name = export_name(&function.name);
        let impl_name = format!("{name}Impl");
        let params: Vec<String> = function
            .params
            .iter()
            .map(|param| {
                let ty = self.public_type(&param.ty);
                format!("{} {ty}", local_name(&param.name))
            })
            .collect();
        let ret = self.public_type(&function.ret);
        let args: Vec<String> = function
            .params
            .iter()
            .map(|param| self.convert_from_public(&param.ty, &local_name(&param.name)))
            .collect();
        let call = format!("{impl_name}({})", args.join(", "));

        let mut out = format!("func {name}({})", params.join(", "));
        if !matches!(function.ret, Ty::Unit) {
            out.push(' ');
            out.push_str(&ret);
        }
        out.push_str(" {\n");
        if matches!(function.ret, Ty::Unit) {
            out.push_str(&format!("\t{call}\n"));
        } else {
            let converted = self.convert_to_public(&function.ret, &call);
            out.push_str(&format!("\treturn {converted}\n"));
        }
        out.push_str("}\n");
        out
    }

    fn internal_fn_decl(&mut self, function: &IrFn) -> String {
        let params: Vec<String> = function
            .params
            .iter()
            .map(|param| {
                let ty = self.type_ref(&param.ty);
                format!("{} {}", local_name(&param.name), ty)
            })
            .collect();
        let ret = self.ret_type(&function.ret);
        let name = if function.is_api {
            format!("{}Impl", export_name(&function.name))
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
        let tail = if matches!(function.ret, Ty::Unit) {
            Tail::Plain
        } else {
            Tail::Return
        };
        self.ty_scopes.push(HashMap::new());
        for param in &function.params {
            self.remember_ty(&param.name, &param.ty);
        }
        let lines = self.block_lines(&function.body, 1, &tail);
        self.ty_scopes.pop();
        for line in lines {
            out.push_str(&line);
            out.push('\n');
        }
        out.push_str("}\n");
        out
    }

    fn binding_decl(&mut self, binding: &IrBinding) -> String {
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
        self.pop_scope();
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
                lines.push(format!(
                    "{pad}for _, {} := range {}.Items {{",
                    local, frag.code
                ));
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
                            | IrExpr::Math { .. }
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
        let pad = indent(level);
        let scrutinee_frag = self.expr(scrutinee, level);
        let binding = self.temp("match");
        let done = self.temp("matched");
        let mut lines = scrutinee_frag.prelude;
        lines.push(format!("{pad}{binding} := {}", scrutinee_frag.code));
        // `switch` cannot fall through on a nested mismatch or a false guard, so
        // arms are ifs guarded by a "still looking for a match" flag.
        lines.push(format!("{pad}{done} := false"));
        // A usage example may be matching a plain api value, whose tags are
        // typed constants instead of the runtime's string tags.
        let plain = self.expr_ty(scrutinee).filter(|ty| self.is_plain(ty));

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
                    let condition = match &plain {
                        Some(ty) => self.plain_tag_condition(&binding, ty, variant),
                        None => format!("{binding}.Tag == {}", quote(variant)),
                    };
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
                        inner = match &plain {
                            Some(ty) => {
                                let (value, payload_ty) = self
                                    .plain_payload(&binding, ty, variant, index)
                                    .expect("a plain variant payload");
                                self.pattern_block_at(
                                    &args[index],
                                    &value,
                                    Some(&payload_ty),
                                    level + 1,
                                    &scope,
                                    inner,
                                    false,
                                )
                            }
                            None => self.pattern_block(
                                &args[index],
                                &format!("{binding}.Values[{index}]"),
                                level + 1,
                                &scope,
                                inner,
                            ),
                        };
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
                    for (name, field_ty, pattern) in fields.iter().rev() {
                        inner = self.pattern_block_at(
                            pattern,
                            &format!("{binding}.{}", field_name(name)),
                            Some(field_ty),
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
        self.pattern_block_at(pattern, value, None, level, scope, core, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn pattern_block_at(
        &mut self,
        pattern: &IrPattern,
        value: &str,
        value_ty: Option<&Ty>,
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
                for (name, field_ty, pattern) in fields.iter().rev() {
                    inner = self.pattern_block_at(
                        pattern,
                        &format!("{base}.{}", field_name(name)),
                        Some(field_ty),
                        level,
                        scope,
                        inner,
                        false,
                    );
                }
                inner
            }
            IrPattern::Variant { variant, args } => {
                let plain = value_ty.filter(|ty| self.is_plain(ty));
                if let Some(ty) = plain {
                    let condition = self.plain_tag_condition(value, ty, variant);
                    let mut lines = vec![format!("{pad}if {condition} {{")];
                    let mut inner = core;
                    for index in (0..args.len()).rev() {
                        let (payload, payload_ty) = self
                            .plain_payload(value, ty, variant, index)
                            .expect("a plain variant payload");
                        inner = self.pattern_block_at(
                            &args[index],
                            &payload,
                            Some(&payload_ty),
                            level + 1,
                            scope,
                            inner,
                            false,
                        );
                    }
                    lines.extend(inner);
                    lines.push(format!("{pad}}}"));
                    return lines;
                }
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
                        None,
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
            IrExpr::Float(value) => Frag {
                prelude: Vec::new(),
                code: format_float(*value),
            },
            IrExpr::Str(value) => Frag {
                prelude: Vec::new(),
                code: quote(value),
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
                let code = self.plain_code(&ty, &code);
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
                        format!("lt.NewList([]{}{{{}}})", element, rendered.join(", "))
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
                ..
            } => {
                self.use_module(*prelude);
                let frag = self.expr(entries, level);
                let key = self.type_ref(key_ty);
                let value = self.type_ref(value_ty);
                let entry = self.struct_target(*prelude, "Entry");
                let entry = self.qualify(*prelude, &entry);
                Frag {
                    prelude: frag.prelude,
                    code: format!(
                        "lt.MapFrom[{key}, {value}, {entry}[{key}, {value}]]({}, func(__entry {entry}[{key}, {value}]) {key} {{ return __entry.Key }}, func(__entry {entry}[{key}, {value}]) {value} {{ return __entry.Value }})",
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
                        "lt.JSONParse({}, lt.ValueFactory{{Null: {}, Bool: {}, Int: {}, Float: {}, Str: {}, Array: {}, Object: {}}})",
                        rendered.join(", "),
                        v("Null"),
                        v("Bool"),
                        v("Int"),
                        v("Float"),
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
                    Ty::Map(key, value) => format!(
                        "lt.NewMap[{}, {}]()",
                        self.type_ref(key),
                        self.type_ref(value)
                    ),
                    Ty::Set(inner) => format!("lt.NewSet[{}]()", self.type_ref(inner)),
                    _ => "lt.NewList([]any{})".to_string(),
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
                let base_plain = self.expr_ty(base).is_some_and(|ty| self.is_plain(&ty));
                let frag = self.expr(base, level);
                let mut code = format!("{}.{}", frag.code, field_name(name));
                if !base_plain {
                    let ty = ty.clone();
                    code = self.plain_code(&ty, &code);
                }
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
                let code = if self.is_plain(ty) {
                    self.plain_variant(target, variant, ty, &rendered)
                } else {
                    match target {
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
            } => {
                // A usage example may call an api wrapper or a runtime
                // implementation; each expects its own shape for every argument.
                let callee_fn = self.program.modules[*module]
                    .functions
                    .iter()
                    .find(|decl| decl.name == *name)
                    .cloned();
                let api = callee_fn.as_ref().is_some_and(|decl| decl.is_api);
                let params: Vec<Ty> = callee_fn
                    .as_ref()
                    .map(|decl| decl.params.iter().map(|param| param.ty.clone()).collect())
                    .unwrap_or_default();
                let mut prelude = Vec::new();
                let rendered: Vec<String> = args
                    .iter()
                    .enumerate()
                    .map(|(index, arg)| {
                        let frag = self.expr(arg, level);
                        prelude.extend(frag.prelude);
                        // A plain argument is already what an api wrapper
                        // takes; a runtime implementation needs the other shape.
                        match params.get(index) {
                            Some(param) if !api => self.runtime_code(param, &frag.code),
                            _ => frag.code,
                        }
                    })
                    .collect();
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
                let call = if api {
                    call
                } else {
                    let ret = ty.clone();
                    self.plain_code(&ret, &call)
                };
                Frag {
                    prelude,
                    code: call,
                }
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
                // A builtin works on the runtime shape; a usage example may hold
                // the plain one, so convert across the boundary.
                let recv_code = if self.is_plain(&receiver_ty) && !plain_handled(*kind) {
                    self.convert_from_public(&receiver_ty, &recv.code)
                } else {
                    recv.code
                };
                let code = self.builtin(*kind, &recv_code, &receiver_ty, &result_ty, &rendered);
                let code = if self.is_plain(&result_ty) && !plain_handled(*kind) {
                    self.convert_to_public(&result_ty, &code)
                } else {
                    code
                };
                Frag { prelude, code }
            }
            IrExpr::Math { name, args, .. } => {
                let mut prelude = Vec::new();
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        let frag = self.expr(arg, level);
                        prelude.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                self.uses_math = true;
                let code = match name.as_str() {
                    "pi" => "math.Pi".to_string(),
                    "min" => format!("math.Min({})", rendered.join(", ")),
                    "max" => format!("math.Max({})", rendered.join(", ")),
                    other => format!("math.{}({})", export_name(other), rendered.join(", ")),
                };
                Frag { prelude, code }
            }
            IrExpr::Expect { name, args, .. } => {
                let mut prelude = Vec::new();
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        let frag = self.expr(arg, level);
                        prelude.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                let function = match name.as_str() {
                    "eq" | "equal" => "ExpectEqual",
                    "not_equal" => "ExpectNotEqual",
                    "true" => "ExpectTrue",
                    "false" => "ExpectFalse",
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
                // printer renders them; only Float has no native spelling.
                let code = match self.expr_ty(value) {
                    Some(ty) if self.has_stringer(&ty) => {
                        format!("fmt.Println({})", frag.code)
                    }
                    Some(Ty::Float) if self.usage_mode => {
                        format!("fmt.Println(contract.DispFloat({}))", frag.code)
                    }
                    _ => format!("lt.Print({})", frag.code),
                };
                Frag {
                    prelude: frag.prelude,
                    code,
                }
            }
            IrExpr::ToStr { value, .. } => {
                let frag = self.expr(value, level);
                let code = match self.expr_ty(value) {
                    Some(ty) if self.has_stringer(&ty) => {
                        format!("fmt.Sprint({})", frag.code)
                    }
                    _ => format!("lt.Disp({})", frag.code),
                };
                Frag {
                    prelude: frag.prelude,
                    code,
                }
            }
            IrExpr::Template { parts, exprs } => {
                let mut prelude = Vec::new();
                let mut code = quote(parts.first().map(String::as_str).unwrap_or(""));
                for (index, inner) in exprs.iter().enumerate() {
                    let frag = self.expr(inner, level);
                    prelude.extend(frag.prelude);
                    let stringer = self.expr_ty(inner).is_some_and(|ty| self.has_stringer(&ty));
                    if stringer {
                        code.push_str(&format!(" + fmt.Sprint({})", frag.code));
                    } else if matches!(self.expr_ty(inner), Some(Ty::Float)) && self.usage_mode {
                        code.push_str(&format!(" + contract.DispFloat({})", frag.code));
                    } else {
                        code.push_str(&format!(" + lt.Disp({})", frag.code));
                    }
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
                if self.is_plain(source_ty) {
                    // The plain shape has typed fields and typed tags, so `?`
                    // reads them directly.
                    let helper = self.api_helper_ref(source_ty);
                    prelude.push(format!("{pad}{temp} := {}", frag.code));
                    return match source_ty {
                        Ty::Option(_) => {
                            prelude.push(format!("{pad}if {temp}.Tag != {helper}Some {{"));
                            prelude.push(format!("{}return {helper}{{}}", indent(level + 1)));
                            prelude.push(format!("{pad}}}"));
                            Frag {
                                prelude,
                                code: format!("{temp}.Value"),
                            }
                        }
                        _ => {
                            prelude.push(format!("{pad}if {temp}.Tag != {helper}Ok {{"));
                            prelude.push(format!("{}return {temp}", indent(level + 1)));
                            prelude.push(format!("{pad}}}"));
                            Frag {
                                prelude,
                                code: format!("{temp}.Ok"),
                            }
                        }
                    };
                }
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
            IrExpr::Bin { op, lhs, rhs, ty } => {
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
                    BinOp::Div => {
                        if matches!(ty, Ty::Float) {
                            format!("lt.FDiv({}, {})", left.code, right.code)
                        } else {
                            format!("({} / {})", left.code, right.code)
                        }
                    }
                    BinOp::Rem => {
                        if matches!(ty, Ty::Float) {
                            format!("math.Mod({}, {})", left.code, right.code)
                        } else {
                            format!("({} % {})", left.code, right.code)
                        }
                    }
                    // A scalar compares natively; a record still needs the
                    // structural `lt.Eq`.
                    BinOp::Eq
                        if matches!(operand_ty, Some(Ty::Int | Ty::Bool | Ty::Str | Ty::Float)) =>
                    {
                        format!("({} == {})", left.code, right.code)
                    }
                    BinOp::Ne
                        if matches!(operand_ty, Some(Ty::Int | Ty::Bool | Ty::Str | Ty::Float)) =>
                    {
                        format!("({} != {})", left.code, right.code)
                    }
                    BinOp::Eq => format!("lt.Eq({}, {})", left.code, right.code),
                    BinOp::Ne => format!("!lt.Eq({}, {})", left.code, right.code),
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
                        if matches!(operand_ty, Some(Ty::Int | Ty::Bool | Ty::Str | Ty::Float)) =>
                    {
                        let symbol = match op {
                            BinOp::Lt => "<",
                            BinOp::Le => "<=",
                            BinOp::Gt => ">",
                            _ => ">=",
                        };
                        format!("({} {symbol} {})", left.code, right.code)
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
            IrExpr::CallValue { callee, args, .. } => {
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
                Frag {
                    prelude,
                    code: format!("{}({})", callee_frag.code, rendered.join(", ")),
                }
            }
            IrExpr::Lambda { params, ret, body } => {
                self.ty_scopes.push(HashMap::new());
                for param in params {
                    self.remember_ty(&param.name, &param.ty);
                }
                let body = body.clone();
                let rendered: Vec<String> = params
                    .iter()
                    .map(|param| {
                        let ty = self.type_ref(&param.ty);
                        format!("{} {}", local_name(&param.name), ty)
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
                        for line in self.block_lines(block, level + 1, &tail) {
                            out.push('\n');
                            out.push_str(&line);
                        }
                        out.push('\n');
                        out.push_str(&indent(level));
                        out.push('}');
                    }
                }
                self.ty_scopes.pop();
                Frag {
                    prelude: Vec::new(),
                    code: out,
                }
            }
        }
    }

    /// The plain `Option`/`Result` builtins: a tag plus typed fields.
    fn plain_builtin(
        &mut self,
        kind: Builtin,
        recv: &str,
        recv_ty: &Ty,
        result_ty: &Ty,
        args: &str,
    ) -> String {
        let option_inner = match recv_ty {
            Ty::Option(inner) => (**inner).clone(),
            _ => Ty::Error,
        };
        let ok = match recv_ty {
            Ty::Result(ok, _) => (**ok).clone(),
            _ => Ty::Error,
        };
        let err = match recv_ty {
            Ty::Result(_, err) => (**err).clone(),
            _ => Ty::Error,
        };
        let value = match recv_ty {
            Ty::Option(_) => self.type_ref(&option_inner),
            _ => self.type_ref(&ok),
        };
        let helper = self.api_helper_ref(recv_ty);
        let out = self.api_helper_ref(result_ty);
        let out_ok = match result_ty {
            Ty::Result(_, _) => self.api_helper_ref(result_ty),
            _ => out.clone(),
        };
        match kind {
            Builtin::OptionIsSome => format!("({recv}).Tag == {helper}Some"),
            Builtin::OptionIsNone => format!("({recv}).Tag != {helper}Some"),
            Builtin::ResultIsOk => format!("({recv}).Tag == {helper}Ok"),
            Builtin::ResultIsErr => format!("({recv}).Tag != {helper}Ok"),
            Builtin::OptionUnwrap => format!(
                "func() {value} {{ __v := {recv}; if __v.Tag != {helper}Some {{ panic(\"unwrap on None\") }}; return __v.Value }}()"
            ),
            Builtin::OptionUnwrapOr => format!(
                "func() {value} {{ __v := {recv}; if __v.Tag == {helper}Some {{ return __v.Value }}; return {args} }}()"
            ),
            Builtin::ResultUnwrap => {
                let err = self.type_ref(&err);
                format!(
                    "func() {value} {{ __v := {recv}; if __v.Tag != {helper}Ok {{ panic(\"unwrap on Err: \" + lt.Disp(__v.Err)) }}; return __v.Ok }}()"
                )
                .replace("{err}", &err)
            }
            Builtin::ResultUnwrapOr => format!(
                "func() {value} {{ __v := {recv}; if __v.Tag == {helper}Ok {{ return __v.Ok }}; return {args} }}()"
            ),
            Builtin::OptionMap | Builtin::OptionAndThen => format!(
                "func() {out} {{ __v := {recv}; if __v.Tag == {helper}Some {{ return {args}(__v.Value) }}; return {out}{{}} }}()"
            ),
            Builtin::ResultMap | Builtin::ResultAndThen => format!(
                "func() {out} {{ __v := {recv}; if __v.Tag == {helper}Ok {{ return {out}{{Tag: {out}Ok, Ok: {args}(__v.Ok)}} }}; return {out}{{Err: __v.Err}} }}()"
            ),
            Builtin::ResultMapErr => format!(
                "func() {out_ok} {{ __v := {recv}; if __v.Tag == {helper}Ok {{ return {out_ok}{{Tag: {out_ok}Ok, Ok: __v.Ok}} }}; return {out_ok}{{Err: {args}(__v.Err)}} }}()"
            ),
            _ => format!("({recv})"),
        }
    }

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

        match kind {
            Builtin::StrLen => format!("lt.StrLen({recv})"),
            Builtin::StrChar => format!("lt.StrChar({recv}, {})", args.join(", ")),
            Builtin::SetItems => format!("lt.NewList({recv}.Items)"),
            Builtin::StrTrim => format!("lt.StrTrim({recv})"),
            Builtin::StrTrimIndent => format!("lt.StrTrimIndent({recv})"),
            Builtin::StrLower => format!("lt.StrLower({recv})"),
            Builtin::StrUpper => format!("lt.StrUpper({recv})"),
            Builtin::StrSplit => format!("lt.StrSplit({recv}, {})", args.join(", ")),
            Builtin::StrStartsWith => format!("lt.StrStartsWith({recv}, {})", args.join(", ")),
            Builtin::StrEndsWith => format!("lt.StrEndsWith({recv}, {})", args.join(", ")),
            Builtin::StrContains => format!("lt.StrContains({recv}, {})", args.join(", ")),
            Builtin::StrReplace => format!("lt.StrReplace({recv}, {})", args.join(", ")),
            Builtin::StrSlice => format!("lt.StrSlice({recv}, {})", args.join(", ")),
            Builtin::StrChars => format!("lt.StrChars({recv})"),
            Builtin::StrParseInt => format!("lt.StrParseInt({recv})"),
            Builtin::StrParseFloat => format!("lt.StrParseFloat({recv})"),
            Builtin::ListLen => format!("{recv}.Len()"),
            Builtin::ArrayLen => format!("int64(len({recv}))"),
            Builtin::ArrayGet => format!("lt.ArrayGet({recv}, {})", args.join(", ")),
            Builtin::ListGet => method("Get"),
            Builtin::ListPush => method("Push"),
            Builtin::ListPop => format!("{recv}.Pop()"),
            Builtin::ListMap => {
                let from = self.type_ref(&list_element());
                let to = self.type_ref(&list_mapped());
                format!("lt.MapList[{from}, {to}]({recv}, {})", args.join(", "))
            }
            Builtin::ListFilter => method("Filter"),
            Builtin::ListFold => {
                let element = self.type_ref(&list_element());
                let accumulator = self.type_ref(result_ty);
                format!(
                    "lt.FoldList[{element}, {accumulator}]({recv}, {})",
                    args.join(", ")
                )
            }
            Builtin::ListAny => method("Any"),
            Builtin::ListAll => method("All"),
            Builtin::ListSort => format!("{recv}.Sort()"),
            Builtin::ListSortBy => format!("lt.SortBy({recv}, {})", args.join(", ")),
            Builtin::ListEnumerate => {
                let prelude = self.prelude_id();
                self.use_module(prelude);
                let (_, second) = pair_types(result_ty).unwrap_or((Ty::Error, Ty::Error));
                let second = self.type_ref(&second);
                let pair = self.struct_target(prelude, "Pair");
                let pair = self.qualify(prelude, &pair);
                format!(
                    "lt.ListEnumerate({recv}, func(__i int64, __v {second}) {pair}[int64, {second}] {{ return {pair}[int64, {second}]{{First: __i, Second: __v}} }})"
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
                    "lt.ListZip({recv}, {}, func(__a {first}, __b {second}) {pair}[{first}, {second}] {{ return {pair}[{first}, {second}]{{First: __a, Second: __b}} }})",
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
                let call = if matches!(kind, Builtin::MapEntries) {
                    "lt.MapEntries"
                } else {
                    "lt.DictEntries"
                };
                format!(
                    "{call}({recv}, func(__k {first}, __v {second}) {pair}[{first}, {second}] {{ return {pair}[{first}, {second}]{{First: __k, Second: __v}} }})"
                )
            }
            Builtin::ListReverse => format!("{recv}.Reverse()"),
            Builtin::ListConcat => method("Concat"),
            Builtin::ListContains => method("Contains"),
            Builtin::ListIndexOf => method("IndexOf"),
            Builtin::ListJoin => format!("lt.JoinList({recv}, {})", args.join(", ")),
            Builtin::SetLen => format!("{recv}.Len()"),
            Builtin::SetInsert => method("Insert"),
            Builtin::SetRemove => method("Remove"),
            Builtin::SetContains => method("Contains"),
            Builtin::SetUnion => method("Union"),
            Builtin::SetIntersect => method("Intersect"),
            Builtin::SetDifference => method("Difference"),
            Builtin::MapLen => format!("{recv}.Len()"),
            Builtin::MapGet => method("Get"),
            Builtin::MapInsert => method("Insert"),
            Builtin::MapRemove => method("Remove"),
            Builtin::MapKeys => format!("{recv}.Keys()"),
            Builtin::MapValues => format!("{recv}.Values()"),
            Builtin::MapContainsKey => method("ContainsKey"),
            Builtin::DictLen => format!("{recv}.Len()"),
            Builtin::DictGet => method("Get"),
            Builtin::DictInsert => method("Insert"),
            Builtin::DictRemove => method("Remove"),
            Builtin::DictKeys => format!("{recv}.Keys()"),
            Builtin::DictValues => format!("{recv}.Values()"),
            Builtin::DictContainsKey => method("ContainsKey"),
            // A plain `Option`/`Result` is a tag plus typed fields, so a
            // consumer works on it directly instead of the runtime helpers.
            Builtin::OptionIsSome
            | Builtin::OptionIsNone
            | Builtin::OptionUnwrap
            | Builtin::OptionUnwrapOr
            | Builtin::OptionMap
            | Builtin::OptionAndThen
            | Builtin::ResultIsOk
            | Builtin::ResultIsErr
            | Builtin::ResultUnwrap
            | Builtin::ResultUnwrapOr
            | Builtin::ResultMap
            | Builtin::ResultMapErr
            | Builtin::ResultAndThen
                if self.is_plain(recv_ty) =>
            {
                self.plain_builtin(kind, recv, recv_ty, result_ty, &args.join(", "))
            }
            Builtin::OptionIsSome => format!("lt.OptIsSome({recv})"),
            Builtin::OptionIsNone => format!("lt.OptIsNone({recv})"),
            Builtin::OptionUnwrap => {
                let ty = self.type_ref(&option_inner());
                format!("lt.OptUnwrap[{ty}]({recv})")
            }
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
            Builtin::ResultIsOk => format!("lt.ResIsOk({recv})"),
            Builtin::ResultIsErr => format!("lt.ResIsErr({recv})"),
            Builtin::ResultUnwrap => {
                let ok = self.type_ref(&result_ok());
                let err = self.type_ref(&result_err());
                format!("lt.ResUnwrap[{ok}, {err}]({recv})")
            }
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
        }
    }
}

/// Builtins whose plain `Option`/`Result` shape is handled directly.
fn plain_handled(kind: Builtin) -> bool {
    matches!(
        kind,
        Builtin::OptionIsSome
            | Builtin::OptionIsNone
            | Builtin::OptionUnwrap
            | Builtin::OptionUnwrapOr
            | Builtin::OptionMap
            | Builtin::OptionAndThen
            | Builtin::ResultIsOk
            | Builtin::ResultIsErr
            | Builtin::ResultUnwrap
            | Builtin::ResultUnwrapOr
            | Builtin::ResultMap
            | Builtin::ResultMapErr
            | Builtin::ResultAndThen
    )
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
        IrPattern::Wildcard => false,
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
        | IrExpr::Math { args, .. }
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
        | IrExpr::Float(_)
        | IrExpr::Str(_)
        | IrExpr::Bool(_)
        | IrExpr::EmptyCollection { .. } => false,
    }
}

/// gofmt drops a redundant outer parenthesis pair in `if`/`for` conditions.
/// Only strip it when the opening paren matches the final closing paren, so
/// `(a) && (b)` is left alone.
/// Does the expression evaluate to `Unit`? Go has no Unit value, so its use
/// as a value (`return f()`, `let x = f()`, a lambda body) is rewritten.
/// Is the type still tied to inference or an unresolved parameter? Type
/// arguments are then left to Go's own inference.
fn unresolved_ty(ty: &Ty) -> bool {
    match ty {
        Ty::Var(_) | Ty::Error | Ty::Generic(_) => true,
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            unresolved_ty(inner)
        }
        Ty::Array(inner, _) => unresolved_ty(inner),
        Ty::Map(key, value) | Ty::Result(key, value) => unresolved_ty(key) || unresolved_ty(value),
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
            params.iter().any(unresolved_ty) || unresolved_ty(ret)
        }
        Ty::Named(_, args) => args.iter().any(unresolved_ty),
        Ty::Handle(_) | Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::Unit => false,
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
        | IrExpr::Math { ty, .. }
        | IrExpr::ToStr { ty, .. }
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

fn format_float(value: f64) -> String {
    if value.is_nan() {
        return "math.NaN()".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 {
            "math.Inf(1)".to_string()
        } else {
            "math.Inf(-1)".to_string()
        };
    }
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format!("{value:?}")
    }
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

fn program_prelude(program: &IrProgram) -> ModuleId {
    program
        .modules
        .iter()
        .find(|module| module.name == "value")
        .map(|module| module.id)
        .unwrap_or(0)
}
