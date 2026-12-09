//! Python emitter: renders the typed IR as Python 3.11+.

use std::collections::BTreeSet;

use lt_hir::{ModuleId, Ty};
use lt_ir::*;

const RESERVED: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield", "match", "case",
];

/// The name the runtime module is imported under. A private package-level
/// declaration whose generated name would equal this one is renamed instead.
const RUNTIME_ALIAS: &str = "_lt";

fn snake(name: &str) -> String {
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

/// Turn a free-form test title into a readable Python function name for a
/// usage example. Titles are human text, so anything outside `[a-z0-9_]`
/// becomes a separator.
fn usage_unit_name(title: &str, index: usize, used: &mut BTreeSet<String>) -> String {
    let mut base = String::new();
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            base.push(ch.to_ascii_lowercase());
        } else if !base.ends_with('_') {
            base.push('_');
        }
    }
    let base = base.trim_matches('_');
    let mut candidate = if base.is_empty() {
        format!("example_{}", index + 1)
    } else if base.starts_with(|ch: char| ch.is_ascii_digit()) {
        format!("example_{base}")
    } else {
        base.to_string()
    };
    if RESERVED.contains(&candidate.as_str()) {
        candidate.push('_');
    }
    while !used.insert(candidate.clone()) {
        candidate.push('_');
    }
    candidate
}

/// Turn a free-form test title into a valid Python function name.
/// Package-level functions and bindings that shadow a Python builtin, so type
/// annotations in the same module must be qualified (`builtins.int`).
fn module_shadowed(module: &IrModule) -> BTreeSet<String> {
    const PRIMITIVES: [&str; 8] = [
        "int", "float", "bool", "str", "list", "dict", "set", "object",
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
    for binding in &module.bindings {
        consider(if binding.is_export {
            format!("_lt_{}_{}", module.name, snake(&binding.name))
        } else {
            format!("_{}", snake(&binding.name))
        });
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

fn member(name: &str) -> String {
    let mut out = snake(name);
    if RESERVED.contains(&out.as_str()) {
        out.push('_');
    }
    out
}

/// Names a generated struct class already uses for a method. A field with one
/// of these names gets a trailing `_` so the instance attribute cannot shadow
/// the method.
const STRUCT_MEMBERS: &[&str] = &["lt_cmp", "to_display"];

fn field_member(name: &str) -> String {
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

/// Names already taken on the generated enum class (`tag`/`values`/`order` are
/// dataclass fields, `to_display` is a method). A variant with one of these
/// names gets a trailing `_` so it does not shadow them.
const ENUM_MEMBERS: &[&str] = &["tag", "values", "order", "to_display"];

fn variant_member(name: &str) -> String {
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
        IrPattern::Variant { .. } => false,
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
        _ => 0,
    }
}

/// Every name a pattern binds, in source order.
/// Names assigned by `Assign` statements in the block, ignoring nested lambdas.
fn assigned_names(block: &IrBlock, out: &mut Vec<String>) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Assign { name, .. } => out.push(name.clone()),
            IrStmt::For { body, .. } | IrStmt::While { body, .. } => assigned_names(body, out),
            _ => {}
        }
    }
}

/// Names bound by `let`/`for` at this function level, ignoring nested lambdas.
fn declared_names(block: &IrBlock, out: &mut Vec<String>) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Let { name, .. } => out.push(name.clone()),
            IrStmt::For { var, body, .. } => {
                out.push(var.clone());
                declared_names(body, out);
            }
            IrStmt::While { body, .. } => declared_names(body, out),
            _ => {}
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
        IrPattern::Wildcard => Vec::new(),
    }
}

fn indent(level: usize) -> String {
    "    ".repeat(level)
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
        tests_mode: false,
        usage_mode: false,
        uses_math: false,
        aliases: Vec::new(),
        declared: std::collections::BTreeSet::new(),
        shadowed: module_shadowed(module),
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
    // A binding may call a function or read another binding; emit functions
    // first and bindings in dependency order (the checker forbids cycles).
    for function in &module.functions {
        body.push_str(&emitter.fn_decl(function));
        body.push('\n');
    }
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
        temps: 0,
        used: BTreeSet::new(),
        tests_mode: true,
        usage_mode: false,
        uses_math: false,
        aliases: Vec::new(),
        declared: std::collections::BTreeSet::new(),
        shadowed: module_shadowed(module),
    };

    let mut body = String::new();
    for test in &module.tests {
        let test_name = test_name(&test.title);
        body.push_str(&format!("def {test_name}() -> None:\n"));
        emitter.declared.clear();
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
    if emitter.uses_math {
        header.push_str("import math as _lt_math\n");
    }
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

    let mut emitter = Emitter {
        program,
        module,
        temps: 0,
        used: BTreeSet::new(),
        tests_mode: true,
        usage_mode: true,
        uses_math: false,
        aliases: Vec::new(),
        declared: std::collections::BTreeSet::new(),
        shadowed: module_shadowed(module),
    };

    let mut body = String::new();
    let mut offset = 0;
    // A test title may equal an imported alias; renaming the unit keeps the
    // alias visible inside the example.
    let mut unit_names: BTreeSet<String> = BTreeSet::new();
    unit_names.insert("main".to_string());
    for function in module
        .functions
        .iter()
        .filter(|decl| decl.is_export && !decl.is_api)
    {
        unit_names.insert(snake(&function.name));
    }
    for binding in module.bindings.iter().filter(|decl| decl.is_export) {
        unit_names.insert(snake(&binding.name));
    }
    for strukt in module
        .structs
        .iter()
        .filter(|decl| decl.is_export && !decl.is_api)
    {
        unit_names.insert(strukt.name.clone());
    }
    for enumeration in module
        .enums
        .iter()
        .filter(|decl| decl.is_export && !decl.is_api)
    {
        unit_names.insert(enumeration.name.clone());
    }
    let mut units: Vec<String> = Vec::new();
    for (index, test) in module.tests.iter().enumerate() {
        let end = (offset + test.body.stmts.len()).min(block.stmts.len());
        let test_block = IrBlock {
            stmts: block.stmts[offset..end].to_vec(),
            ty: Ty::Unit,
        };
        offset = end;
        let unit = usage_unit_name(&test.title, index, &mut unit_names);
        body.push_str(&format!("# {}\n", test.title.replace('\n', " ")));
        body.push_str(&format!("def {unit}() -> None:\n"));
        units.push(unit);
        emitter.declared.clear();
        let lines = emitter.block_lines(&test_block, 1, &Tail::Plain);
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
    if emitter.uses_math {
        header.push_str("import math as _lt_math\n");
    }
    if body.contains("builtins.") {
        header.push_str("import builtins\n");
    }
    header.push_str("import sys\nfrom pathlib import Path\n\n");
    header.push_str("sys.path.insert(0, str(Path(__file__).resolve().parent.parent))\n\n");
    header.push_str("import lt_runtime as _lt\n");
    for id in &emitter.used {
        if *id == module.id && !body.contains(&format!("m{id}.")) {
            continue;
        }
        header.push_str(&format!(
            "import gen.{} as m{}\n",
            program.names[*id].replace('/', "."),
            id
        ));
    }
    let slug = emitter.package_slug(module.id);
    let module_path = module.name.replace('/', ".");
    let mut aliases = String::new();
    for function in module
        .functions
        .iter()
        .filter(|decl| decl.is_export && !decl.is_api)
    {
        aliases.push_str(&format!(
            "from gen.{module_path} import {} as {}\n",
            top_name(&slug, &function.name, true, false),
            snake(&function.name)
        ));
    }
    for binding in module.bindings.iter().filter(|decl| decl.is_export) {
        aliases.push_str(&format!(
            "from gen.{module_path} import {} as {}\n",
            top_name(&slug, &binding.name, true, false),
            snake(&binding.name)
        ));
    }
    for strukt in module
        .structs
        .iter()
        .filter(|decl| decl.is_export && !decl.is_api)
    {
        let old = format!("_lt_{slug}_{}", strukt.name);
        aliases.push_str(&format!(
            "from gen.{module_path} import {old} as {}\n",
            strukt.name
        ));
    }
    for enumeration in module
        .enums
        .iter()
        .filter(|decl| decl.is_export && !decl.is_api)
    {
        let old = format!("_lt_{slug}_{}", enumeration.name);
        aliases.push_str(&format!(
            "from gen.{module_path} import {old} as {}\n",
            enumeration.name
        ));
    }
    if !aliases.is_empty() {
        header.push_str(&aliases);
    }
    header.push('\n');

    let mut main = String::from("def main() -> None:\n");
    for unit in &units {
        main.push_str(&format!("    {unit}()\n"));
    }
    main.push('\n');
    main.push_str("if __name__ == \"__main__\":\n    main()\n");
    Some(header + &body + &main)
}

struct Emitter<'a> {
    program: &'a IrProgram,
    module: &'a IrModule,
    temps: usize,
    used: BTreeSet<ModuleId>,
    tests_mode: bool,
    /// Rendering the runnable usage example (not package or test output).
    usage_mode: bool,
    uses_math: bool,
    /// Renames for `match` pattern bindings. Python has no block scope, so two
    /// arms binding the same name would collide (`mypy --strict` rejects the
    /// redefinition). Each arm gets its own map, pushed while its body is
    /// emitted.
    aliases: Vec<std::collections::HashMap<String, String>>,
    /// Every local name bound so far in the function being emitted. Python has
    /// function scope only, so a `let` in one branch and another `let` with the
    /// same name in a sibling branch would be a redefinition.
    declared: std::collections::BTreeSet<String>,
    /// Builtin type names shadowed by method names in the class being emitted.
    /// Inside that class body `int` would resolve to the method, so primitive
    /// annotations have to be written `builtins.int`.
    shadowed: BTreeSet<String>,
}

impl<'a> Emitter<'a> {
    fn header(&self, program: &IrProgram, body: &str) -> String {
        let mut out = String::new();
        out.push_str("# Generated by Lingua Tungga. Do not edit by hand.\n");
        out.push_str("from __future__ import annotations\n\n");
        if self.uses_math {
            out.push_str("import math as _lt_math\n");
        }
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

    fn temp(&mut self, prefix: &str) -> String {
        self.temps += 1;
        format!("__{prefix}{}", self.temps)
    }

    /// Resolve a source name through the active `match` arm maps, innermost
    /// first.
    /// Reserve a unique local name for `name` in the current function.
    fn declare(&mut self, name: &str) -> String {
        let base = member(name);
        if self.declared.insert(base.clone()) {
            return base;
        }
        let mut suffix = 2;
        loop {
            let candidate = format!("{base}_{suffix}");
            if self.declared.insert(candidate.clone()) {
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

    fn usage_value_local(&self, module: ModuleId, name: &str) -> bool {
        if !self.usage_mode || module != self.module.id {
            return false;
        }
        self.program.modules[module]
            .functions
            .iter()
            .find(|decl| decl.name == name)
            .map(|decl| decl.is_export && !decl.is_api)
            .or_else(|| {
                self.program.modules[module]
                    .bindings
                    .iter()
                    .find(|decl| decl.name == name)
                    .map(|decl| decl.is_export)
            })
            .unwrap_or(false)
    }

    fn usage_type_local(&self, module: ModuleId, name: &str) -> bool {
        if !self.usage_mode || module != self.module.id {
            return false;
        }
        let decl = self.program.modules[module]
            .structs
            .iter()
            .find(|decl| decl.name == name)
            .map(|decl| (decl.is_export, decl.is_api))
            .or_else(|| {
                self.program.modules[module]
                    .enums
                    .iter()
                    .find(|decl| decl.name == name)
                    .map(|decl| (decl.is_export, decl.is_api))
            });
        matches!(decl, Some((true, false)))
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

    fn type_ref(&mut self, ty: &Ty) -> String {
        match ty {
            Ty::Int => self.primitive("int"),
            Ty::Float => self.primitive("float"),
            Ty::Bool => self.primitive("bool"),
            Ty::Str => self.primitive("str"),
            Ty::Unit => "None".to_string(),
            Ty::List(inner) => format!("_lt.LList[{}]", self.type_ref(inner)),
            Ty::Array(inner, dims) => {
                let mut text = self.type_ref(inner);
                for _ in dims {
                    text = format!("tuple[{text}, ...]");
                }
                text
            }
            Ty::Set(inner) => format!("_lt.LSet[{}]", self.type_ref(inner)),
            Ty::Map(key, value) => {
                format!("_lt.LMap[{}, {}]", self.type_ref(key), self.type_ref(value))
            }
            Ty::Dict(value) => format!("_lt.LDict[{}]", self.type_ref(value)),
            Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
                let rendered: Vec<String> =
                    params.iter().map(|param| self.type_ref(param)).collect();
                format!(
                    "Callable[[{}], {}]",
                    rendered.join(", "),
                    self.type_ref(ret)
                )
            }
            Ty::Option(inner) => format!("_lt.Opt[{}]", self.type_ref(inner)),
            Ty::Result(ok, err) => {
                format!("_lt.Res[{}, {}]", self.type_ref(ok), self.type_ref(err))
            }
            Ty::Handle(_) => "object".to_string(),
            Ty::Named(name, _) => {
                self.use_module(name.module);
                let target = self.type_target(name.module, &name.name);
                if self.is_local(name.module) || self.usage_type_local(name.module, &name.name) {
                    target
                } else {
                    format!("m{}.{}", name.module, target)
                }
            }
            Ty::Generic(_) | Ty::Var(_) | Ty::Error => "Any".to_string(),
        }
    }

    fn package_slug(&self, module: ModuleId) -> String {
        self.program.modules[module]
            .name
            .rsplit('/')
            .next()
            .unwrap_or("")
            .chars()
            .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
            .collect()
    }

    fn value_name(&self, module: ModuleId, name: &str, is_export: bool, is_api: bool) -> String {
        if is_export && !is_api && self.usage_mode && module == self.module.id {
            snake(name)
        } else if is_api || is_export {
            top_name(&self.package_slug(module), name, is_export, is_api)
        } else {
            self.private_name(module, name)
        }
    }

    /// A private top-level name must not overwrite `import lt_runtime as _lt`.
    fn private_name(&self, module: ModuleId, name: &str) -> String {
        let mut candidate = format!("_{}", snake(name));
        if candidate != RUNTIME_ALIAS {
            return candidate;
        }
        let slug = self.package_slug(module);
        let mut suffix = 2;
        loop {
            candidate = format!("{RUNTIME_ALIAS}_{suffix}");
            let taken = self.program.modules[module].functions.iter().any(|f| {
                f.name != name && top_name(&slug, &f.name, f.is_export, f.is_api) == candidate
            }) || self.program.modules[module].bindings.iter().any(|b| {
                b.name != name && top_name(&slug, &b.name, b.is_export, false) == candidate
            });
            if !taken {
                return candidate;
            }
            suffix += 1;
        }
    }

    fn value_target(&self, module: ModuleId, name: &str) -> String {
        match self.program.modules[module]
            .functions
            .iter()
            .find(|decl| decl.name == name)
        {
            Some(decl) => self.value_name(module, name, decl.is_export, decl.is_api),
            None => self.value_name(module, name, false, false),
        }
    }

    fn type_target(&self, module: ModuleId, name: &str) -> String {
        let decl = self.program.modules[module]
            .structs
            .iter()
            .find(|decl| decl.name == name)
            .map(|decl| (decl.is_export, decl.is_api))
            .or_else(|| {
                self.program.modules[module]
                    .enums
                    .iter()
                    .find(|decl| decl.name == name)
                    .map(|decl| (decl.is_export, decl.is_api))
            });
        match decl {
            Some((_, true)) | None => name.to_string(),
            Some((true, false)) if self.usage_mode && module == self.module.id => name.to_string(),
            Some((true, false)) => format!("_lt_{}_{}", self.package_slug(module), name),
            Some((false, false)) => name.to_string(),
        }
    }

    fn struct_ref(&mut self, module: ModuleId, name: &str) -> String {
        self.use_module(module);
        let target = self.type_target(module, name);
        if self.is_local(module) || self.usage_type_local(module, name) {
            target
        } else {
            format!("m{}.{}", module, target)
        }
    }

    fn variant_ref(&mut self, module: ModuleId, enum_name: &str, variant: &str) -> String {
        self.use_module(module);
        let local = format!(
            "{}.{}",
            self.type_target(module, enum_name),
            variant_member(variant)
        );
        if self.is_local(module) || self.usage_type_local(module, enum_name) {
            local
        } else {
            format!("m{}.{}", module, local)
        }
    }

    // --------------------------------------------------------------- decls

    fn enum_decl(&mut self, decl: &IrEnum) -> String {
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

        // Display stays structural: the type name is known statically, so the
        // method carries the whole rendering and no module-level helper exists.
        let display_ret = self.primitive("str");
        out.push_str(&format!("    def to_display(self) -> {display_ret}:\n"));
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
                for index in 0..variant.payload.len() {
                    if index > 0 {
                        expression.push_str(" + \", \"");
                    }
                    expression.push_str(&format!(" + _lt.disp(self.values[{index}])"));
                }
                expression.push_str(" + \")\"");
                out.push_str(&format!("            return {}\n", expression));
            }
        }
        out.push_str("        raise AssertionError(\"unreachable\")\n");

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
                .map(|(index, ty)| format!("_{index}: {}", self.type_ref(ty)))
                .collect();
            let values: Vec<String> = (0..variant.payload.len())
                .map(|index| format!("_{index}"))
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

        let overrides_display = self.module.functions.iter().any(|function| {
            function.name == "to_string"
                && function.is_receiver
                && matches!(function.params.first().map(|p| &p.ty), Some(Ty::Named(name, _)) if name.name == class.name)
        });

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
        if overrides_display {
            let target = self.value_target(self.module.id, "to_string");
            out.push_str(&format!("        return {target}(self)\n"));
        } else if class.fields.is_empty() {
            out.push_str(&format!("        return {}\n", quote(&class.name)));
        } else {
            let mut expression = quote(&format!("{}(", class.name));
            for (index, field) in class.fields.iter().enumerate() {
                if index > 0 {
                    expression.push_str(" + \", \"");
                }
                expression.push_str(&format!(
                    " + {} + _lt.disp(self.{})",
                    quote(&format!("{}: ", field.name)),
                    field_member(&field.name)
                ));
            }
            expression.push_str(" + \")\"");
            out.push_str(&format!("        return {}\n", expression));
        }

        out
    }

    fn fn_decl(&mut self, function: &IrFn) -> String {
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
        let tail = if matches!(function.ret, Ty::Unit) {
            Tail::Plain
        } else {
            Tail::Return
        };
        self.declared.clear();
        for param in &function.params {
            self.declared.insert(member(&param.name));
        }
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
        let name = if binding.is_export {
            format!(
                "_lt_{}_{}",
                self.package_slug(self.module.id),
                snake(&binding.name)
            )
        } else {
            self.private_name(self.module.id, &binding.name)
        };
        out.push_str(&format!("{name} = {}\n", frag.code));
        out
    }

    // ------------------------------------------------------------ statements

    fn block_lines(&mut self, block: &IrBlock, level: usize, tail: &Tail) -> Vec<String> {
        self.aliases.push(std::collections::HashMap::new());
        let mut lines = Vec::new();
        let count = block.stmts.len();
        for (index, stmt) in block.stmts.iter().enumerate() {
            let is_last = index + 1 == count;
            let stmt_tail = if is_last { tail.clone() } else { Tail::Plain };
            lines.extend(self.stmt(stmt, level, &stmt_tail));
        }
        self.aliases.pop();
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
                let local = self.bind_local(name);
                let mut lines = frag.prelude;
                lines.push(format!("{pad}{local}: {declared} = {}", frag.code));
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
                var, iter, body, ..
            } => {
                let frag = self.expr(iter, level);
                let mut lines = frag.prelude;
                let local = self.declare(var);
                self.aliases.push(std::collections::HashMap::new());
                if let Some(scope) = self.aliases.last_mut() {
                    scope.insert(var.clone(), local.clone());
                }
                lines.push(format!("{pad}for {local} in {}.items:", frag.code));
                lines.extend(self.indented_block(body, level + 1, &Tail::Plain));
                self.aliases.pop();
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
            // Variant arms add one `if` per payload level that `args` does not
            // count; a struct arm's depth is already the nesting inside it.
            let depth = match &arm.pattern {
                IrPattern::Variant { args, .. } => args.iter().map(pattern_depth).sum::<usize>(),
                other => pattern_depth(other),
            };
            let guard_level = level + 1 + depth;
            let body_level = guard_level + usize::from(arm.guard.is_some());
            match &arm.pattern {
                IrPattern::Variant { variant, args } => {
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
                IrPattern::Binding { name, ty } => {
                    catch_all = arm.guard.is_none();
                    let declared = self.type_ref(ty);
                    lines.push(format!("{pad}if not {done}:"));
                    let local = self.declare(name);
                    let mut scope = std::collections::HashMap::new();
                    scope.insert(name.clone(), local.clone());
                    let bind = format!("{}{}: {} = {binding}", indent(level + 1), local, declared);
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
                let mut lines = vec![format!("{pad}{local}: {declared} = {value}")];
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
            IrPattern::Variant { variant, args } => {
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
        }
    }

    // ---------------------------------------------------------- expressions

    fn expr(&mut self, expr: &IrExpr, level: usize) -> Frag {
        match expr {
            IrExpr::Int(value) => Frag {
                prelude: Vec::new(),
                code: value.to_string(),
            },
            IrExpr::WrapFnPtr { value, .. } => self.expr(value, level),
            IrExpr::FnRef { module, name, .. } => {
                let local = *module == self.module.id && !self.tests_mode;
                let callee = self.value_target(*module, name);
                let code = if local || self.usage_value_local(*module, name) {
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
                code: if *value { "True" } else { "False" }.to_string(),
            },
            IrExpr::Var(name) => Frag {
                prelude: Vec::new(),
                code: self.alias(name),
            },
            IrExpr::BindingRef { module, name, .. } => {
                let code = if self.usage_value_local(*module, name) {
                    self.value_name(*module, name, true, false)
                } else if *module == self.module.id && !self.tests_mode {
                    if self
                        .module
                        .bindings
                        .iter()
                        .any(|b| b.name == *name && b.is_export)
                    {
                        format!("_lt_{}_{}", self.package_slug(self.module.id), snake(name))
                    } else {
                        self.private_name(self.module.id, name)
                    }
                } else {
                    self.use_module(*module);
                    let exported = self.program.modules[*module]
                        .bindings
                        .iter()
                        .any(|b| b.name == *name && b.is_export);
                    let name = if exported {
                        format!("_lt_{}_{}", self.package_slug(*module), snake(name))
                    } else {
                        self.private_name(*module, name)
                    };
                    format!("m{}.{}", module, name)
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
                let tuple = if rendered.len() == 1 {
                    format!("({},)", rendered[0])
                } else {
                    format!("({})", rendered.join(", "))
                };
                let code = if matches!(ty, Ty::Array(_, _)) {
                    tuple
                } else {
                    format!("_lt.LList({tuple})")
                };
                Frag { prelude, code }
            }
            IrExpr::Lambda { params, ret, body } => {
                let name = self.temp("lambda");
                let param_names: Vec<String> =
                    params.iter().map(|param| member(&param.name)).collect();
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
                    let params: Vec<String> = param_names.clone();
                    let mut assigned = Vec::new();
                    assigned_names(block, &mut assigned);
                    let mut local = Vec::new();
                    declared_names(block, &mut local);
                    let renames: Vec<String> = assigned
                        .into_iter()
                        .map(|name| member(&name))
                        .filter(|name| !params.contains(name) && !local.contains(name))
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
                Frag {
                    prelude: prelude_lines,
                    code: format!(
                        "_lt.ordering(_lt.cmp({}, {}), m{}.{ordering}.{}, m{}.{ordering}.{}, m{}.{ordering}.{})",
                        left_frag.code,
                        right_frag.code,
                        prelude,
                        variant_member("Less"),
                        prelude,
                        variant_member("Equal"),
                        prelude,
                        variant_member("Greater")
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
            IrExpr::MapFrom {
                entries, prelude, ..
            } => {
                self.use_module(*prelude);
                let frag = self.expr(entries, level);
                Frag {
                    prelude: frag.prelude,
                    code: format!(
                        "_lt.map_from({}, lambda __entry: __entry.key, lambda __entry: __entry.value)",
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
                    format!(
                        "_lt.json_parse({}, m{prelude}.{value})",
                        rendered.join(", ")
                    )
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
                let tuple = if rendered.len() == 1 {
                    format!("({},)", rendered[0])
                } else {
                    format!("({})", rendered.join(", "))
                };
                Frag {
                    prelude,
                    code: format!("_lt.LDict.of({tuple})"),
                }
            }
            IrExpr::EmptyCollection { ty } => {
                let code = match ty {
                    Ty::Map(_, _) => "_lt.LMap.empty()".to_string(),
                    Ty::Set(_) => "_lt.LSet.empty()".to_string(),
                    _ => "_lt.LList(())".to_string(),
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
                    code: format!("{}.{}", frag.code, field_member(name)),
                }
            }
            IrExpr::StructNew {
                module,
                strukt,
                args,
                ..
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
                Frag {
                    prelude,
                    code: format!("{class_ref}({})", fields.join(", ")),
                }
            }
            IrExpr::NewVariant {
                target,
                variant,
                args,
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
                let code = match target {
                    VariantRef::Option => {
                        if variant == "Some" {
                            format!("_lt.Some({})", rendered.join(", "))
                        } else {
                            "_lt.None_()".to_string()
                        }
                    }
                    VariantRef::Result => {
                        if variant == "Ok" {
                            format!("_lt.Ok({})", rendered.join(", "))
                        } else {
                            format!("_lt.Err({})", rendered.join(", "))
                        }
                    }
                    VariantRef::Enum { module, name } => {
                        let reference = self.variant_ref(*module, name, variant);
                        if rendered.is_empty() {
                            reference
                        } else {
                            format!("{reference}({})", rendered.join(", "))
                        }
                    }
                };
                Frag { prelude, code }
            }
            IrExpr::FnCall {
                module, name, args, ..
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
                let local = *module == self.module.id && !self.tests_mode;
                let callee = self.value_target(*module, name);
                let target = if local || self.usage_value_local(*module, name) {
                    callee
                } else {
                    self.use_module(*module);
                    format!("m{}.{}", module, callee)
                };
                Frag {
                    prelude,
                    code: format!("{target}({})", rendered.join(", ")),
                }
            }
            IrExpr::Builtin {
                kind,
                receiver,
                args,
                ..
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
                Frag {
                    prelude,
                    code: self.builtin(*kind, &recv.code, &rendered),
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
                    "pi" => "_lt_math.pi".to_string(),
                    // IEEE functions: keep the result a Float and return NaN
                    // (or Inf) where Python's `math` raises.
                    "floor" | "ceil" | "round" | "sqrt" | "pow" => {
                        format!("_lt.math_{name}({})", rendered.join(", "))
                    }
                    // A local or parameter may shadow these builtins, so the
                    // generated call always goes through the module.
                    "abs" | "min" | "max" => format!("builtins.{name}({})", rendered.join(", ")),
                    other => format!("_lt_math.{other}({})", rendered.join(", ")),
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
                    "eq" | "equal" => "expect_equal",
                    "not_equal" => "expect_not_equal",
                    "true" => "expect_true",
                    "false" => "expect_false",
                    other => other,
                };
                Frag {
                    prelude,
                    code: format!("_lt.{function}({})", rendered.join(", ")),
                }
            }
            IrExpr::Print { value } => {
                let frag = self.expr(value, level);
                Frag {
                    prelude: frag.prelude,
                    code: format!("_lt.print_value({})", frag.code),
                }
            }
            IrExpr::ToStr { value, .. } => {
                let frag = self.expr(value, level);
                Frag {
                    prelude: frag.prelude,
                    code: format!("_lt.disp({})", frag.code),
                }
            }
            IrExpr::Template { parts, exprs } => {
                let mut prelude = Vec::new();
                let mut code = quote(parts.first().map(String::as_str).unwrap_or(""));
                for (index, inner) in exprs.iter().enumerate() {
                    let frag = self.expr(inner, level);
                    prelude.extend(frag.prelude);
                    code.push_str(&format!(" + _lt.disp({})", frag.code));
                    if let Some(part) = parts.get(index + 1) {
                        if !part.is_empty() {
                            code.push_str(&format!(" + {}", quote(part)));
                        }
                    }
                }
                Frag { prelude, code }
            }
            IrExpr::Try {
                value, source_ty, ..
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
                    prelude.push(format!("{}return {temp}", indent(level + 1)));
                }
                Frag {
                    prelude,
                    code: format!("{temp}.values[0]"),
                }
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
                if matches!(op, BinOp::And | BinOp::Or) {
                    let left = self.expr(lhs, level);
                    let right = self.expr(rhs, level + 1);
                    if right.prelude.is_empty() {
                        let mut prelude = left.prelude;
                        prelude.extend(right.prelude);
                        let code = self.binary(*op, &left.code, &right.code, ty);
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
                let code = self.binary(*op, &left.code, &right.code, ty);
                Frag { prelude, code }
            }
            IrExpr::Un { op, value, ty } => {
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

    fn binary(&mut self, op: BinOp, left: &str, right: &str, ty: &Ty) -> String {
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
                } else if matches!(op, BinOp::Div) {
                    format!("_lt.fdiv({left}, {right})")
                } else if matches!(op, BinOp::Rem) {
                    // IEEE remainder (sign of the dividend), not Python's
                    // floored `%`; a zero divisor is NaN, not an exception.
                    format!("_lt.frem({left}, {right})")
                } else {
                    format!("({left} {symbol} {right})")
                }
            }
            BinOp::Eq => format!("_lt.eq({left}, {right})"),
            BinOp::Ne => format!("(not _lt.eq({left}, {right}))"),
            BinOp::Lt => format!("({left} < {right})"),
            BinOp::Le => format!("({left} <= {right})"),
            BinOp::Gt => format!("({left} > {right})"),
            BinOp::Ge => format!("({left} >= {right})"),
            BinOp::And => format!("({left} and {right})"),
            BinOp::Or => format!("({left} or {right})"),
        }
    }

    fn builtin(&mut self, kind: Builtin, recv: &str, args: &[String]) -> String {
        let call = |name: &str| format!("{recv}.{name}({})", args.join(", "));
        match kind {
            Builtin::StrLen => format!("_lt.str_len({recv})"),
            Builtin::StrChar => format!("_lt.str_char({recv}, {})", args.join(", ")),
            Builtin::SetItems => format!("_lt.LList({recv}.items)"),
            Builtin::StrTrim => format!("{recv}.strip()"),
            Builtin::StrTrimIndent => format!("_lt.str_trim_indent({recv})"),
            Builtin::StrLower => format!("{recv}.lower()"),
            Builtin::StrUpper => format!("{recv}.upper()"),
            Builtin::StrSplit => format!("_lt.str_split({recv}, {})", args.join(", ")),
            Builtin::StrStartsWith => format!("{recv}.startswith({})", args.join(", ")),
            Builtin::StrEndsWith => format!("{recv}.endswith({})", args.join(", ")),
            Builtin::StrContains => format!("({} in {recv})", args.join(", ")),
            Builtin::StrReplace => format!("_lt.str_replace({recv}, {})", args.join(", ")),
            Builtin::StrSlice => format!("_lt.str_slice({recv}, {})", args.join(", ")),
            Builtin::StrChars => format!("_lt.str_chars({recv})"),
            Builtin::StrParseInt => format!("_lt.str_parse_int({recv})"),
            Builtin::StrParseFloat => format!("_lt.str_parse_float({recv})"),
            Builtin::ListLen => format!("{recv}.len()"),
            Builtin::ArrayLen => format!("builtins.len({recv})"),
            Builtin::ArrayGet => format!("_lt.array_get({recv}, {})", args.join(", ")),
            Builtin::ListGet => call("get"),
            Builtin::ListPush => call("push"),
            Builtin::ListPop => format!("{recv}.pop()"),
            Builtin::ListMap => call("map"),
            Builtin::ListFilter => call("filter"),
            Builtin::ListFold => call("fold"),
            Builtin::ListAny => call("any"),
            Builtin::ListAll => call("all"),
            Builtin::ListSort => format!("{recv}.sort()"),
            Builtin::ListSortBy => format!("{recv}.sort_by({})", args.join(", ")),
            Builtin::ListEnumerate => {
                let prelude = self.prelude_id();
                self.use_module(prelude);
                let pair = self.type_target(prelude, "Pair");
                format!(
                    "{recv}.enumerate(lambda __i, __v: m{prelude}.{pair}(first=__i, second=__v))"
                )
            }
            Builtin::ListZip => {
                let prelude = self.prelude_id();
                self.use_module(prelude);
                let pair = self.type_target(prelude, "Pair");
                format!(
                    "{recv}.zip({}, lambda __a, __b: m{prelude}.{pair}(first=__a, second=__b))",
                    args.join(", ")
                )
            }
            Builtin::MapEntries | Builtin::DictEntries => {
                let prelude = self.prelude_id();
                self.use_module(prelude);
                let pair = self.type_target(prelude, "Pair");
                format!(
                    "{recv}.entries_pairs(lambda __k, __v: m{prelude}.{pair}(first=__k, second=__v))"
                )
            }
            Builtin::ListReverse => format!("{recv}.reverse()"),
            Builtin::ListConcat => call("concat"),
            Builtin::ListContains => call("contains"),
            Builtin::ListIndexOf => format!("{recv}.index_of({})", args.join(", ")),
            Builtin::ListJoin => call("join"),
            Builtin::SetLen => format!("{recv}.len()"),
            Builtin::SetInsert => call("insert"),
            Builtin::SetRemove => call("remove"),
            Builtin::SetContains => call("contains"),
            Builtin::SetUnion => call("union"),
            Builtin::SetIntersect => call("intersect"),
            Builtin::SetDifference => call("difference"),
            Builtin::MapLen => format!("{recv}.len()"),
            Builtin::MapGet => call("get"),
            Builtin::MapInsert => call("insert"),
            Builtin::MapRemove => call("remove"),
            Builtin::MapKeys => format!("{recv}.keys()"),
            Builtin::MapValues => format!("{recv}.values()"),
            Builtin::MapContainsKey => format!("{recv}.contains_key({})", args.join(", ")),
            Builtin::DictLen => format!("{recv}.len()"),
            Builtin::DictGet => call("get"),
            Builtin::DictInsert => call("insert"),
            Builtin::DictRemove => call("remove"),
            Builtin::DictKeys => format!("{recv}.keys()"),
            Builtin::DictValues => format!("{recv}.values()"),
            Builtin::DictContainsKey => format!("{recv}.contains_key({})", args.join(", ")),
            Builtin::OptionIsSome => format!("_lt.opt_is_some({recv})"),
            Builtin::OptionIsNone => format!("_lt.opt_is_none({recv})"),
            Builtin::OptionUnwrap => format!("_lt.opt_unwrap({recv})"),
            Builtin::OptionUnwrapOr => format!("_lt.opt_unwrap_or({recv}, {})", args.join(", ")),
            Builtin::OptionMap => format!("_lt.opt_map({recv}, {})", args.join(", ")),
            Builtin::OptionAndThen => format!("_lt.opt_and_then({recv}, {})", args.join(", ")),
            Builtin::ResultIsOk => format!("_lt.res_is_ok({recv})"),
            Builtin::ResultIsErr => format!("_lt.res_is_err({recv})"),
            Builtin::ResultUnwrap => format!("_lt.res_unwrap({recv})"),
            Builtin::ResultUnwrapOr => format!("_lt.res_unwrap_or({recv}, {})", args.join(", ")),
            Builtin::ResultMap => format!("_lt.res_map({recv}, {})", args.join(", ")),
            Builtin::ResultMapErr => format!("_lt.res_map_err({recv}, {})", args.join(", ")),
            Builtin::ResultAndThen => format!("_lt.res_and_then({recv}, {})", args.join(", ")),
        }
    }
}

fn format_float(value: f64) -> String {
    if value.is_nan() {
        return "float(\"nan\")".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 {
            "float(\"inf\")".to_string()
        } else {
            "float(\"-inf\")".to_string()
        };
    }
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format!("{value:?}")
    }
}

fn program_prelude(program: &IrProgram) -> ModuleId {
    program
        .modules
        .iter()
        .find(|module| module.name == "value")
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
