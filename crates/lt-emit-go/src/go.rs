//! Go emitter: renders the typed IR as Go 1.22+.

use std::cell::Cell;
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
        used: BTreeSet::new(),
        uses_math: false,
        bridge_names: HashMap::new(),
        uses_self: Cell::new(false),
        api_extra: String::new(),
        api_extra_names: HashSet::new(),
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
        used: BTreeSet::new(),
        uses_math: false,
        bridge_names: HashMap::new(),
        uses_self: Cell::new(false),
        api_extra: String::new(),
        api_extra_names: HashSet::new(),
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

    let mut emitter = Emitter {
        program,
        module,
        temps: 0,
        used: BTreeSet::new(),
        uses_math: false,
        bridge_names: HashMap::new(),
        uses_self: Cell::new(false),
        api_extra: String::new(),
        api_extra_names: HashSet::new(),
    };
    emitter.bridge_names = emitter.usage_bridge_names();
    emitter.uses_self.set(false);

    let mut calls = String::new();
    let mut funcs = String::new();
    let mut unit_names: HashSet<String> = ["main", "lt", "math"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let mut offset = 0;
    for (index, test) in module.tests.iter().enumerate() {
        let end = (offset + test.body.stmts.len()).min(block.stmts.len());
        let test_block = IrBlock {
            stmts: block.stmts[offset..end].to_vec(),
            ty: Ty::Unit,
        };
        offset = end;
        let unit = usage_unit_name(&test.title, index, &mut unit_names);
        funcs.push_str(&format!("func {unit}() {{\n"));
        for line in emitter.block_lines(&test_block, 1, &Tail::Plain) {
            funcs.push_str(&line);
            funcs.push('\n');
        }
        funcs.push_str("}\n\n");
        calls.push_str(&format!("\t{unit}()\n"));
    }

    let aliases = usage_aliases(program, module, &unit_names);
    for (old, new) in &aliases.replacements {
        calls = replace_ident(&calls, old, new);
        funcs = replace_ident(&funcs, old, new);
    }
    let body = format!("{funcs}{calls}");
    if !aliases.declarations.is_empty() {
        emitter.uses_self.set(true);
    }
    emitter
        .uses_self
        .set(emitter.uses_self.get() || body.contains("LtUsage"));

    let mut out = String::new();
    out.push_str("// Generated by Lingua Tungga. Do not edit by hand.\n");
    out.push_str("package main\n\n");
    let mut imports: Vec<(String, String)> = Vec::new();
    if mentions_ident(&body, "lt.") {
        imports.push((
            "linguatungga/lt".to_string(),
            "\tlt \"linguatungga/lt\"\n".to_string(),
        ));
    }
    if emitter.uses_math || mentions_ident(&body, "math.") {
        imports.push(("math".to_string(), "\t\"math\"\n".to_string()));
    }
    if emitter.uses_self.get() {
        let self_path = format!("linguatungga/gen/{}", module.name);
        imports.push((self_path.clone(), format!("\t. \"{self_path}\"\n")));
    }
    for id in &emitter.used {
        let path = format!("linguatungga/gen/{}", program.names[*id]);
        imports.push((path.clone(), format!("\tm{} \"{path}\"\n", id)));
    }
    imports.sort_by(|a, b| a.0.cmp(&b.0));
    if !imports.is_empty() {
        out.push_str("import (\n");
        for (_, line) in &imports {
            out.push_str(line);
        }
        out.push_str(")\n\n");
    }
    if !aliases.declarations.is_empty() {
        out.push_str(&aliases.declarations);
        out.push('\n');
    }
    out.push_str("func main() {\n");
    out.push_str(&calls);
    out.push_str("}\n\n");
    out.push_str(&funcs);

    // Only bridge private helpers the example actually calls; the rest would
    // leak usage-only scaffolding into the package's public surface.
    emitter
        .bridge_names
        .retain(|_, bridged| body.contains(bridged.as_str()));
    let bridge = emitter.usage_bridge_file();
    Some((bridge, trim_end(out)))
}

struct UsageAliases {
    declarations: String,
    /// `(mangled, readable)`, longest first so `NewX` is replaced before `X`.
    replacements: Vec<(String, String)>,
}

/// Readable names for the usage program. The package ABI keeps its documented
/// mangled names; only the example binds them to source-like identifiers.
fn usage_aliases(
    program: &IrProgram,
    module: &IrModule,
    reserved: &HashSet<String>,
) -> UsageAliases {
    let mut declarations = String::new();
    let mut replacements: Vec<(String, String)> = Vec::new();
    let mut taken: HashSet<String> = reserved.clone();
    taken.insert("main".to_string());
    taken.insert("lt".to_string());
    taken.insert("math".to_string());
    let label = module_label(program, module.id);
    let unique = |name: String, taken: &mut HashSet<String>| {
        let mut candidate = name;
        while !taken.insert(candidate.clone()) {
            candidate.push('_');
        }
        candidate
    };

    for function in &module.functions {
        if !function.is_export || function.is_api || !function.generics.is_empty() {
            continue;
        }
        let old = format!("Lt_{}{}", label, export_name(&function.name));
        let new = unique(lower_camel(&function.name), &mut taken);
        declarations.push_str(&format!("var {new} = {old}\n"));
        replacements.push((old, new));
    }
    for binding in &module.bindings {
        if !binding.is_export {
            continue;
        }
        let old = format!("Lt_{}{}", label, export_name(&binding.name));
        let new = unique(lower_camel(&binding.name), &mut taken);
        declarations.push_str(&format!("var {new} = {old}\n"));
        replacements.push((old, new));
    }
    for strukt in &module.structs {
        if !strukt.is_export || strukt.is_api {
            continue;
        }
        let old = format!("Lt_{}{}", label, export_name(&strukt.name));
        let new = unique(export_name(&strukt.name), &mut taken);
        if strukt.generics.is_empty() {
            declarations.push_str(&format!("type {new} = {old}\n"));
            replacements.push((old, new));
            let ctor_old = format!("New{}", replacements.last().unwrap().0);
            let ctor_new = unique(format!("new{}", export_name(&strukt.name)), &mut taken);
            declarations.push_str(&format!("var {ctor_new} = {ctor_old}\n"));
            replacements.push((ctor_old, ctor_new));
        }
    }
    for enumeration in &module.enums {
        if !enumeration.is_export || enumeration.is_api || !enumeration.generics.is_empty() {
            continue;
        }
        for variant in &enumeration.variants {
            let old = format!(
                "Lt_{}{}{}",
                label,
                export_name(&enumeration.name),
                export_name(&variant.name)
            );
            let new = unique(
                lower_camel(&format!("{}_{}", enumeration.name, variant.name)),
                &mut taken,
            );
            declarations.push_str(&format!("var {new} = {old}\n"));
            replacements.push((old, new));
        }
    }
    replacements.sort_by_key(|(old, _)| std::cmp::Reverse(old.len()));
    UsageAliases {
        declarations,
        replacements,
    }
}

fn lower_camel(name: &str) -> String {
    let pascal = export_name(name);
    let mut chars = pascal.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn usage_unit_name(title: &str, index: usize, used: &mut HashSet<String>) -> String {
    let mut out = String::new();
    let mut upper = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            if out.is_empty() {
                out.push(ch.to_ascii_lowercase());
            } else if upper {
                out.extend(ch.to_uppercase());
            } else {
                out.push(ch);
            }
            upper = false;
        } else {
            upper = true;
        }
    }
    if out.is_empty() || out.starts_with(|ch: char| ch.is_ascii_digit()) {
        out = format!("example{}", index + 1);
    }
    while !used.insert(out.clone()) {
        out.push('_');
    }
    out
}

fn replace_ident(text: &str, old: &str, new: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(position) = rest.find(old) {
        let before = rest[..position].chars().next_back();
        let after = rest[position + old.len()..].chars().next();
        let blocked_before =
            |ch: Option<char>| ch.is_some_and(|ch| ch.is_alphanumeric() || ch == '_' || ch == '.');
        let blocked_after =
            |ch: Option<char>| ch.is_some_and(|ch| ch.is_alphanumeric() || ch == '_');
        if blocked_before(before) || blocked_after(after) {
            let keep = position + old.len();
            out.push_str(&rest[..keep]);
            rest = &rest[keep..];
        } else {
            out.push_str(&rest[..position]);
            out.push_str(new);
            rest = &rest[position + old.len()..];
        }
    }
    out.push_str(rest);
    out
}

struct Emitter<'a> {
    program: &'a IrProgram,
    module: &'a IrModule,
    temps: usize,
    used: BTreeSet<ModuleId>,
    uses_math: bool,
    /// Private package-level functions/bindings under an exported name so the
    /// generated `usage` program can reach them through a dot import.
    bridge_names: HashMap<String, String>,
    /// Did rendering mention a symbol from this module? Decides the self import
    /// in the usage program.
    uses_self: Cell<bool>,
    /// Public api helpers generated while rendering (array conversions).
    api_extra: String,
    api_extra_names: HashSet<String>,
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

    /// Records that generated code mentions a symbol from this module.
    fn note_self(&self) {
        if self.is_local(self.module.id) {
            self.uses_self.set(true);
        }
    }

    /// The runtime-side name of a struct: `XImpl` for api, mangled for
    /// `export` without api, source name otherwise.
    fn struct_target(&self, module: ModuleId, name: &str) -> String {
        if module == self.module.id {
            self.note_self();
        }
        match self.struct_info(module, name) {
            Some(decl) if decl.is_api => format!("{}Impl", export_name(name)),
            Some(decl) if decl.is_export => self.mangle_export(module, name),
            _ => name.to_string(),
        }
    }

    fn variant_target(&self, module: ModuleId, enum_name: &str, variant: &str) -> String {
        if module == self.module.id {
            self.note_self();
        }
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
            Some(decl) if decl.is_export => {
                if module == self.module.id {
                    self.note_self();
                }
                self.mangle_export(module, name)
            }
            _ => {
                if module == self.module.id {
                    self.note_self();
                    if let Some(bridge) = self.bridge_names.get(name) {
                        return bridge.clone();
                    }
                }
                local_name(name)
            }
        }
    }

    /// The Go identifier an LT-internal reference resolves to: api functions
    /// use their runtime implementation, never the public wrapper.
    fn fn_target(&self, module: ModuleId, name: &str) -> String {
        match self.program.modules[module]
            .functions
            .iter()
            .find(|decl| decl.name == name)
        {
            Some(decl) if decl.is_api => {
                if module == self.module.id {
                    self.note_self();
                }
                format!("{}Impl", export_name(name))
            }
            Some(decl) if decl.is_export => {
                if module == self.module.id {
                    self.note_self();
                }
                self.mangle_export(module, name)
            }
            _ => {
                if module == self.module.id {
                    self.note_self();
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
        if owner == self.module.id {
            self.note_self();
            name
        } else {
            format!("m{owner}.{name}")
        }
    }

    fn api_conversion(&mut self, ty: &Ty, to_public: bool) -> String {
        let (owner, base) = match ty {
            Ty::Named(name, _) => (name.module, export_name(&name.name)),
            _ => (api_owner(self.program, ty), mangle_ty(self.program, ty)),
        };
        self.use_module(owner);
        let prefix = if to_public { "LtTo" } else { "LtFrom" };
        let name = format!("{prefix}{base}");
        if owner == self.module.id {
            name
        } else {
            format!("m{owner}.{name}")
        }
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
                if name.module == self.module.id {
                    base
                } else {
                    format!("m{}.{}", name.module, base)
                }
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

    fn use_module(&mut self, module: ModuleId) {
        if module != self.module.id {
            self.used.insert(module);
        }
    }

    fn is_local(&self, module: ModuleId) -> bool {
        module == self.module.id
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
        trim_end(self.header(&body))
    }

    fn type_ref(&mut self, ty: &Ty) -> String {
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
                let base = if self.is_local(name.module) {
                    local
                } else {
                    format!("m{}.{}", name.module, local)
                };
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
        if self.is_local(module) {
            local
        } else {
            format!("m{}.{}", module, local)
        }
    }

    fn cast(&mut self, ty: &Ty, expr: &str) -> String {
        let target = self.type_ref(ty);
        format!("{}.({})", expr, target)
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
            let base = export_name(&variant.name);
            for (index, ty) in variant.payload.iter().enumerate() {
                let mut field = if variant.payload.len() == 1 {
                    base.clone()
                } else {
                    format!("{base}{index}")
                };
                if field == "Tag" {
                    field.push_str("Value");
                }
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
                    let field = if variant.payload.len() == 1 {
                        base.clone()
                    } else {
                        format!("{base}{index}")
                    };
                    let field = if field == "Tag" {
                        format!("{field}Value")
                    } else {
                        field
                    };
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
                let field = if variant.payload.len() == 1 {
                    base.clone()
                } else {
                    format!("{base}{index}")
                };
                let field = if field == "Tag" {
                    format!("{field}Value")
                } else {
                    field
                };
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
                    let field = if variant.payload.len() == 1 {
                        base.clone()
                    } else {
                        format!("{base}{index}")
                    };
                    let field = if field == "Tag" {
                        format!("{field}Value")
                    } else {
                        field
                    };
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
        out.push_str("}\n");
        out
    }

    /// Plain `Option`/`Result` types shared by every api signature that uses
    /// the same instantiation.
    fn api_helper_decl(&mut self, ty: &Ty) -> String {
        let name = format!("Lt{}", mangle_ty(self.program, ty));
        let mangled = mangle_ty(self.program, ty);
        match ty {
            Ty::Option(inner) => {
                let value = self.public_type(inner);
                let internal = self.type_ref(inner);
                let to = self.convert_to_public(inner, &format!("v.Values[0].({internal})"));
                let from = self.convert_from_public(inner, "v.Value");
                format!(
                    "type {name} struct {{\n\tTag   uint8\n\tValue {value}\n}}\n\nconst {name}Some uint8 = 1\n\nfunc LtTo{mangled}(v lt.Variant) {name} {{\n\tif v.Tag == \"some\" {{\n\t\treturn {name}{{Tag: {name}Some, Value: {to}}}\n\t}}\n\treturn {name}{{}}\n}}\n\nfunc LtFrom{mangled}(v {name}) lt.Variant {{\n\tif v.Tag == {name}Some {{\n\t\treturn lt.Some({from})\n\t}}\n\treturn lt.None()\n}}\n\n"
                )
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
                format!(
                    "type {name} struct {{\n\tTag uint8\n\tOk  {ok_public}\n\tErr {err_public}\n}}\n\nconst {name}Ok uint8 = 1\n\nfunc LtTo{mangled}(v lt.Variant) {name} {{\n\tif v.Tag == \"ok\" {{\n\t\treturn {name}{{Tag: {name}Ok, Ok: {to_ok}, Err: {zero_err}}}\n\t}}\n\treturn {name}{{Tag: 0, Ok: {zero_ok}, Err: {to_err}}}\n}}\n\nfunc LtFrom{mangled}(v {name}) lt.Variant {{\n\tif v.Tag == {name}Ok {{\n\t\treturn lt.Ok({from_ok})\n\t}}\n\treturn lt.Err({from_err})\n}}\n\n"
                )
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
        let lines = self.block_lines(&function.body, 1, &tail);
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
                let local = local_name(name);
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
                lines.push(format!("{pad}{} = {}", local_name(name), frag.code));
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
                let frag = self.expr(iter, level);
                let mut lines = frag.prelude;
                lines.push(format!(
                    "{pad}for _, {} := range {}.Items {{",
                    local_name(var),
                    frag.code
                ));
                if !block_reads_name(body, var) {
                    lines.push(format!("{}_ = {}", indent(level + 1), local_name(var)));
                }
                lines.extend(self.block_lines(body, level + 1, &Tail::Plain));
                lines.push(format!("{pad}}}"));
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

        let mut catch_all = false;
        for arm in arms {
            let args = match &arm.pattern {
                IrPattern::Variant { args, .. } => args.as_slice(),
                _ => &[],
            };
            let depth = args.iter().map(pattern_depth).max().unwrap_or(0);
            let guard_level = level + 1 + depth;
            let body_level = guard_level + usize::from(arm.guard.is_some());
            match &arm.pattern {
                IrPattern::Variant { variant, .. } => {
                    lines.push(format!(
                        "{pad}if !{done} && {binding}.Tag == {} {{",
                        quote(variant)
                    ));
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
                    for (name, _, pattern) in fields.iter().rev() {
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
                IrPattern::Binding { name, .. } => {
                    catch_all |= arm.guard.is_none();
                    lines.push(format!("{pad}if !{done} {{"));
                    let local = local_name(name);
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
                let local = local_name(name);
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
                for (name, _, pattern) in fields.iter().rev() {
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
            IrPattern::Variant { variant, args } => {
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
                let code = if *module == self.module.id {
                    callee
                } else {
                    self.use_module(*module);
                    format!("m{module}.{callee}")
                };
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
                code: local_name(name),
            },
            IrExpr::BindingRef { module, name, .. } => {
                let target = self.binding_target(*module, name);
                let code = if *module == self.module.id {
                    target
                } else {
                    self.use_module(*module);
                    format!("m{}.{}", module, target)
                };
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
                Frag {
                    prelude: frag.prelude,
                    code: format!(
                        "lt.MapFrom[{key}, {value}, m{prelude}.{entry}[{key}, {value}]]({}, func(__entry m{prelude}.{entry}[{key}, {value}]) {key} {{ return __entry.Key }}, func(__entry m{prelude}.{entry}[{key}, {value}]) {value} {{ return __entry.Value }})",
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
                    let v = |name: &str| self.variant_target(*prelude, "Value", name);
                    format!(
                        "lt.JSONParse({}, lt.ValueFactory{{Null: m{}.{}, Bool: m{}.{}, Int: m{}.{}, Float: m{}.{}, Str: m{}.{}, Array: m{}.{}, Object: m{}.{}}})",
                        rendered.join(", "),
                        prelude, v("Null"),
                        prelude, v("Bool"),
                        prelude, v("Int"),
                        prelude, v("Float"),
                        prelude, v("Str"),
                        prelude, v("Array"),
                        prelude, v("Object")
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
            IrExpr::Field { base, name, .. }
            | IrExpr::Upcast {
                value: base,
                field: name,
                ..
            } => {
                let frag = self.expr(base, level);
                Frag {
                    prelude: frag.prelude,
                    code: format!("{}.{}", frag.code, field_name(name)),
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
                let reference = if self.is_local(*module) {
                    constructor
                } else {
                    self.use_module(*module);
                    format!("m{}.{}", module, constructor)
                };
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
                let local = *module == self.module.id;
                let callee = self.fn_target(*module, name);
                let target = if local {
                    callee
                } else {
                    self.use_module(*module);
                    format!("m{}.{}", module, callee)
                };
                let type_args = if type_args.is_empty() || type_args.iter().any(unresolved_ty) {
                    String::new()
                } else {
                    let rendered: Vec<String> =
                        type_args.iter().map(|arg| self.type_ref(arg)).collect();
                    format!("[{}]", rendered.join(", "))
                };
                Frag {
                    prelude,
                    code: format!("{target}{type_args}({})", rendered.join(", ")),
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
                Frag {
                    prelude,
                    code: self.builtin(*kind, &recv.code, &receiver_ty, &result_ty, &rendered),
                }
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
                Frag {
                    prelude: frag.prelude,
                    code: format!("lt.Print({})", frag.code),
                }
            }
            IrExpr::ToStr { value, .. } => {
                let frag = self.expr(value, level);
                Frag {
                    prelude: frag.prelude,
                    code: format!("lt.Disp({})", frag.code),
                }
            }
            IrExpr::Template { parts, exprs } => {
                let mut prelude = Vec::new();
                let mut code = quote(parts.first().map(String::as_str).unwrap_or(""));
                for (index, inner) in exprs.iter().enumerate() {
                    let frag = self.expr(inner, level);
                    prelude.extend(frag.prelude);
                    code.push_str(&format!(" + lt.Disp({})", frag.code));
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
                    BinOp::Eq => format!("lt.Eq({}, {})", left.code, right.code),
                    BinOp::Ne => format!("!lt.Eq({}, {})", left.code, right.code),
                    BinOp::Lt => format!("({} < {})", left.code, right.code),
                    BinOp::Le => format!("({} <= {})", left.code, right.code),
                    BinOp::Gt => format!("({} > {})", left.code, right.code),
                    BinOp::Ge => format!("({} >= {})", left.code, right.code),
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
                let equal = self.variant_target(*prelude, "Ordering", "Equal");
                let greater = self.variant_target(*prelude, "Ordering", "Greater");
                Frag {
                    prelude: prelude_lines,
                    code: format!(
                        "lt.OrderingOf(lt.Cmp({}, {}), m{}.{less}, m{}.{equal}, m{}.{greater})",
                        left_frag.code, right_frag.code, prelude, prelude, prelude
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
                match body {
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
                Frag {
                    prelude: Vec::new(),
                    code: out,
                }
            }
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
                format!(
                    "lt.ListEnumerate({recv}, func(__i int64, __v {second}) m{prelude}.{pair}[int64, {second}] {{ return m{prelude}.{pair}[int64, {second}]{{First: __i, Second: __v}} }})"
                )
            }
            Builtin::ListZip => {
                let prelude = self.prelude_id();
                self.use_module(prelude);
                let (first, second) = pair_types(result_ty).unwrap_or((Ty::Error, Ty::Error));
                let first = self.type_ref(&first);
                let second = self.type_ref(&second);
                let pair = self.struct_target(prelude, "Pair");
                format!(
                    "lt.ListZip({recv}, {}, func(__a {first}, __b {second}) m{prelude}.{pair}[{first}, {second}] {{ return m{prelude}.{pair}[{first}, {second}]{{First: __a, Second: __b}} }})",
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
                let call = if matches!(kind, Builtin::MapEntries) {
                    "lt.MapEntries"
                } else {
                    "lt.DictEntries"
                };
                format!(
                    "{call}({recv}, func(__k {first}, __v {second}) m{prelude}.{pair}[{first}, {second}] {{ return m{prelude}.{pair}[{first}, {second}]{{First: __k, Second: __v}} }})"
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
