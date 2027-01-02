//! TypeScript emitter: renders the typed IR as strict-mode TypeScript.

use std::collections::BTreeSet;

use lt_hir::types::substitute;
use lt_hir::{fixed_int_for, BoundaryMode, FixedInt, ModuleId, TextType, Ty, TypeName};
use lt_ir::*;

const RESERVED: &[&str] = &[
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "new",
    "null",
    "return",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
    "let",
    "static",
    "await",
    "implements",
    "interface",
    "package",
    "private",
    "protected",
    "public",
    "constructor",
    "eval",
    "arguments",
];

/// Convert a `snake_case` source name to `camelCase`, keeping the mapping
/// injective: a single interior underscore before a letter marks the case
/// boundary and disappears, every other underscore (leading, trailing, doubled,
/// or before a digit) is preserved, and escapes end in `$`, which no source
/// name can contain. `lt` is escaped because it is the runtime import.
pub fn camel(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] != '_' {
            out.push(chars[index]);
            index += 1;
            continue;
        }
        let start = index;
        while index < chars.len() && chars[index] == '_' {
            index += 1;
        }
        if index - start == 1 && start > 0 {
            if let Some(next) = chars.get(index) {
                if next.is_ascii_lowercase() {
                    out.extend(next.to_uppercase());
                    index += 1;
                    continue;
                }
            }
        }
        for _ in start..index {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push('_');
    }
    if RESERVED.contains(&out.as_str()) || out == "lt" {
        out.push('$');
    }
    out
}

pub fn field_name(name: &str) -> String {
    let out = camel(name);
    if matches!(
        out.as_str(),
        "toString" | "__lt_eq" | "__lt_cmp" | "__lt_to_string"
    ) {
        format!("{out}$")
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
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{{{:x}}}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// How many nested `if`s a pattern needs (the body sits that much deeper).
fn pattern_depth(pattern: &IrPattern) -> usize {
    match pattern {
        IrPattern::Variant { args, .. } => args.iter().map(pattern_depth).max().unwrap_or(0) + 1,
        _ => 0,
    }
}

fn indent(level: usize) -> String {
    "  ".repeat(level)
}

pub(crate) fn module_import_path(from: &str, to: &str) -> String {
    let from_parts: Vec<&str> = from.split('/').collect();
    let to_parts: Vec<&str> = to.split('/').collect();
    let from_dir = &from_parts[..from_parts.len().saturating_sub(1)];
    let to_dir = &to_parts[..to_parts.len().saturating_sub(1)];

    let mut common = 0;
    while common < from_dir.len() && common < to_dir.len() && from_dir[common] == to_dir[common] {
        common += 1;
    }

    let mut out = String::from("./");
    for _ in common..from_dir.len() {
        out.push_str("../");
    }
    for segment in &to_dir[common..] {
        out.push_str(segment);
        out.push('/');
    }
    out.push_str(to_parts.last().copied().unwrap_or("index"));
    out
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
        IrExpr::Lambda { ret, .. } => Some(ret.clone()),
        _ => None,
    }
}

pub(crate) fn text_kind_name(kind: TextType) -> &'static str {
    match kind {
        TextType::Ascii => "ascii",
        TextType::Utf8 => "utf8",
        TextType::Utf16 => "utf16",
        TextType::Utf32 => "utf32",
    }
}

fn text_kind_name_from_ty(ty: &Ty) -> &'static str {
    match ty {
        Ty::Text(kind) => text_kind_name(*kind),
        _ => "utf8",
    }
}

fn endian_name(endian: Option<bool>) -> &'static str {
    match endian {
        Some(true) => "le",
        Some(false) => "be",
        None => "",
    }
}

const NATIVE_IMPL_ALIAS: &str = "__lt_native_impl";

fn runtime_path(module_name: &str) -> String {
    let depth = module_name.matches('/').count();
    format!("{}_lingua_rt/index", "../".repeat(depth + 1))
}

fn native_impl_import(module: &IrModule, entry: &str) -> String {
    let normalized = entry.replace('\\', "/");
    let stem = normalized.strip_suffix(".ts").unwrap_or(&normalized);
    module_import_path(&format!("src/{}", module.name), stem)
}

/// Exact target type spelling for a native package contract in `module`'s
/// context, including cross-module `m<id>` qualifiers used by emitted wrappers.
pub fn native_contract_type(program: &IrProgram, module: &IrModule, ty: &Ty) -> String {
    let mut emitter = Emitter {
        program,
        module,
        generated: BTreeSet::new(),
        scopes: Vec::new(),
        taken: Vec::new(),
        reserved: BTreeSet::new(),
        used: BTreeSet::new(),
        tests_mode: false,
        usage_mode: false,
        visibility: Visibility::Package,
        vars: std::collections::HashMap::new(),
        var_scopes: Vec::new(),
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

/// Which declarations carry `export` in the emitted module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    /// `lt build`: only declarations with `export` leave the module. Private
    /// declarations stay module-local, so no consumer can name them.
    Package,
    /// `lt test`: every declaration is exported. Generated test files live in
    /// another module and may call private declarations, which the language
    /// allows. This output is a test artifact, never the publishable package.
    Test,
}

pub fn emit_module(program: &IrProgram, module: &IrModule, visibility: Visibility) -> String {
    let mut emitter = Emitter {
        program,
        module,
        generated: BTreeSet::new(),
        scopes: Vec::new(),
        taken: Vec::new(),
        reserved: BTreeSet::new(),
        used: BTreeSet::new(),
        tests_mode: false,
        usage_mode: false,
        visibility,
        vars: std::collections::HashMap::new(),
        var_scopes: Vec::new(),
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
    emitter.generated.clear();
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

    let used: Vec<ModuleId> = emitter.used.iter().copied().collect();
    let mut header = String::from("// Generated by Lingua Tungga. Do not edit by hand.\n");
    header.push_str(&format!(
        "import * as lt from \"{}\";\n",
        runtime_path(&module.name)
    ));
    if let Some(entry) = &module.native_impl_entry {
        header.push_str(&format!(
            "import * as {NATIVE_IMPL_ALIAS} from \"{}\";\n",
            native_impl_import(module, entry)
        ));
    }
    for id in used {
        header.push_str(&format!(
            "import * as m{} from \"{}\";\n",
            id,
            module_import_path(&module.name, &program.names[id])
        ));
    }
    header.push('\n');
    header.push_str(&body);
    header
}

/// Emit the `vitest` file for one module, if it declares test classes.
pub fn emit_tests(program: &IrProgram, module: &IrModule) -> Option<String> {
    if module.tests.is_empty() {
        return None;
    }

    let mut emitter = Emitter {
        program,
        module,
        generated: BTreeSet::new(),
        scopes: Vec::new(),
        taken: Vec::new(),
        reserved: BTreeSet::new(),
        used: BTreeSet::new(),
        tests_mode: true,
        usage_mode: false,
        visibility: Visibility::Test,
        vars: std::collections::HashMap::new(),
        var_scopes: Vec::new(),
    };
    emitter.reserve_module_names();

    let mut body = String::new();
    for (index, test) in module.tests.iter().enumerate() {
        if index > 0 {
            body.push('\n');
        }
        let label = test.title.replace('_', " ");
        emitter.generated.clear();
        body.push_str(&format!("it({}, () => {{\n", quote(&label)));
        emitter.push_scope();
        for line in emitter.block_lines(&test.body, 1, &Tail::Plain) {
            body.push_str(&line);
            body.push('\n');
        }
        emitter.pop_scope();
        body.push_str("});\n");
    }

    let depth = module.name.matches('/').count() + 1;
    let used: Vec<ModuleId> = emitter.used.iter().copied().collect();
    let mut header = String::from("// Generated by Lingua Tungga. Do not edit by hand.\n");
    header.push_str("import { describe, it } from \"vitest\";\n");
    header.push_str(&format!(
        "import * as lt from \"{}_lingua_rt\";\n",
        "../".repeat(depth)
    ));
    for id in used {
        header.push_str(&format!(
            "import * as m{} from \"{}src/{}\";\n",
            id,
            "../".repeat(depth),
            program.names[id]
        ));
    }
    header.push('\n');
    header.push_str(&body);
    Some(header)
}

/// Emit a runnable program that imports this module and shows how to call it.
pub fn emit_usage(program: &IrProgram, module: &IrModule) -> Option<String> {
    let mut emitter = Emitter {
        program,
        module,
        generated: BTreeSet::new(),
        scopes: Vec::new(),
        taken: Vec::new(),
        // An import alias and a local binding cannot share a name: the binding
        // would shadow the module a later call still uses.
        reserved: (0..program.modules.len())
            .map(|id| usage_module_alias(program, id))
            .chain(
                ["contract", "console", "String", "BigInt", "Error"]
                    .into_iter()
                    .map(str::to_string),
            )
            .collect(),
        used: BTreeSet::new(),
        tests_mode: true,
        usage_mode: true,
        visibility: Visibility::Test,
        vars: std::collections::HashMap::new(),
        var_scopes: Vec::new(),
    };

    // Every test block runs in order inside `main`; source bindings stay
    // unique through `declare`, so no per-test braces or titles are needed.
    let block = lt_ir::usage_block(module)?;
    let mut body = String::new();
    emitter.generated.clear();
    emitter.push_scope();
    for line in emitter.block_lines(&block, 1, &Tail::Plain) {
        body.push_str(&line);
        body.push('\n');
    }
    emitter.pop_scope();

    let mut out = String::new();
    if body.contains("lt.") {
        out.push_str(&format!(
            "import * as lt from \"{}\";\n",
            runtime_path(&module.name)
        ));
    }
    if body.contains("contract.") {
        let mut path = module_import_path(&module.name, "_lingua_contract");
        // `./../x` is the same import as `../x`; keep the short spelling.
        if path.starts_with("./../") {
            path = path[2..].to_string();
        }
        out.push_str(&format!("import * as contract from \"{path}\";\n"));
    }
    for id in &emitter.used {
        out.push_str(&format!(
            "import * as {} from \"{}\";\n",
            usage_module_alias(program, *id),
            module_import_path(&module.name, &program.names[*id])
        ));
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str("function main(): void {\n");
    out.push_str(&body);
    out.push_str("}\n\nmain();\n");
    Some(out)
}

/// Import name a usage example gives one module: the shortest trailing path
/// segment that no other module shares, in camelCase. Calls then read
/// `exportFn._lt_export_fn_greet(...)` instead of `m0._lt_export_fn_greet(...)`.
fn usage_module_alias(program: &IrProgram, module: ModuleId) -> String {
    let segments: Vec<&str> = program.names[module].split('/').collect();
    for depth in 1..=segments.len() {
        let candidate = camel(&segments[segments.len() - depth..].join("_"));
        // `main` is the example's own entry point; `contract` is the contract
        // module import, and `console` is the native print target.
        let taken = candidate == "main"
            || candidate == "contract"
            || candidate == "console"
            || program.names.iter().enumerate().any(|(other, name)| {
                if other == module {
                    return false;
                }
                let other_segments: Vec<&str> = name.split('/').collect();
                let start = other_segments.len().saturating_sub(depth);
                camel(&other_segments[start..].join("_")) == candidate
            });
        if !taken {
            return candidate;
        }
    }
    // Only reachable for two paths `camel` maps to one name; the id keeps the
    // import distinct.
    let full = camel(&program.names[module].replace('/', "_"));
    format!("{full}{module}")
}

pub(crate) fn package_slug_of(module_name: &str) -> String {
    module_name
        .rsplit('/')
        .next()
        .unwrap_or("")
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect()
}

pub(crate) fn value_symbol(module: &IrModule, name: &str, is_export: bool, is_api: bool) -> String {
    if is_api {
        camel(name)
    } else if is_export {
        format!("_lt_{}_{}", package_slug_of(&module.name), camel(name))
    } else {
        format!("_{}", camel(name))
    }
}

pub(crate) fn binding_symbol(module: &IrModule, binding: &IrBinding) -> String {
    value_symbol(module, &binding.name, binding.is_export, false)
}

pub(crate) fn function_symbol(module: &IrModule, function: &IrFn) -> String {
    let base = value_symbol(module, &function.name, function.is_export, function.is_api);
    let overloaded = module
        .functions
        .iter()
        .filter(|candidate| candidate.name == function.name)
        .count()
        > 1;
    if !overloaded {
        return base;
    }
    let receiver = function
        .params
        .first()
        .and_then(|param| match &param.ty {
            Ty::Named(name, _) => Some(name.name.clone()),
            _ => None,
        })
        .unwrap_or_else(|| "overload".to_string());
    format!("{base}__{receiver}")
}

pub(crate) fn type_symbol(program: &IrProgram, module: ModuleId, name: &str) -> String {
    let decl = program.modules.get(module).and_then(|module| {
        module
            .structs
            .iter()
            .find(|decl| decl.name == name)
            .map(|decl| (decl.is_export, decl.is_api))
            .or_else(|| {
                module
                    .enums
                    .iter()
                    .find(|decl| decl.name == name)
                    .map(|decl| (decl.is_export, decl.is_api))
            })
    });
    match decl {
        Some((_, true)) | None => name.to_string(),
        Some((true, false)) => {
            let slug = program
                .modules
                .get(module)
                .map(|module| package_slug_of(&module.name))
                .unwrap_or_default();
            format!("_lt_{}_{}", slug, name)
        }
        Some((false, false)) => name.to_string(),
    }
}

pub(crate) fn is_prelude_runtime_enum(program: &IrProgram, name: &TypeName) -> bool {
    program
        .modules
        .iter()
        .find(|module| module.id == name.module)
        .is_some_and(|module| module.is_prelude)
        && matches!(name.name.as_str(), "NumError" | "Rounding")
}

struct Emitter<'a> {
    program: &'a IrProgram,
    module: &'a IrModule,
    /// Generated locals allocated in the function/binding/test block/usage
    /// main currently being emitted. Suffixes start over after each one.
    generated: BTreeSet<String>,
    scopes: Vec<std::collections::BTreeMap<String, String>>,
    /// Emitted names already bound in each scope. A source name declared again
    /// in the same scope must not take back the spelling the earlier binding
    /// used, even though the map now points that name at the new binding.
    taken: Vec<std::collections::BTreeSet<String>>,
    /// Names a usage example's imports own; a local binding gets a suffix
    /// instead of shadowing a module the example still calls.
    reserved: BTreeSet<String>,
    used: BTreeSet<ModuleId>,
    tests_mode: bool,
    /// Rendering the runnable usage example (not package or test output).
    usage_mode: bool,
    visibility: Visibility,
    /// Static type of each local, so a usage example prints the way the target
    /// language does.
    vars: std::collections::HashMap<String, Ty>,
    var_scopes: Vec<std::collections::HashMap<String, Ty>>,
}

impl<'a> Emitter<'a> {
    // ------------------------------------------------------------- helpers

    fn export_prefix(&self, is_export: bool, is_api: bool) -> &'static str {
        if is_export || is_api || self.visibility == Visibility::Test {
            "export "
        } else {
            ""
        }
    }

    /// Allocate a readable camelCase generated local. The bare word is used
    /// when it is free; `_2`, `_3`, ... keep it distinct from imports, source
    /// bindings, and earlier generated names.
    fn temp(&mut self, kind: &str) -> String {
        let base = match kind {
            "bc" => "boundaryValue",
            "i" => "index",
            "s" => "setValue",
            "v" => "value",
            "sout" => "setOutput",
            "m" => "mapValue",
            "k" => "key",
            "mout" => "mapOutput",
            "d" => "dictValue",
            "obj" => "objectValue",
            "match" => "matchValue",
            "matched" => "matched",
            "try" => "tryValue",
            "if" => "ifValue",
            "and" => "andValue",
            "or" => "orValue",
            other => other,
        };
        let mut candidate = base.to_string();
        let mut suffix = 2;
        loop {
            let reserved = self.reserved.contains(&candidate)
                || matches!(candidate.as_str(), "lt" | "describe" | "it");
            let taken = self.taken.iter().any(|scope| scope.contains(&candidate));
            if !reserved && !taken && !self.generated.contains(&candidate) {
                break;
            }
            candidate = format!("{base}_{suffix}");
            suffix += 1;
        }
        self.generated.insert(candidate.clone());
        candidate
    }

    fn push_scope(&mut self) {
        self.var_scopes.push(self.vars.clone());
        self.scopes.push(std::collections::BTreeMap::new());
        self.taken.push(std::collections::BTreeSet::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
        self.taken.pop();
        if let Some(vars) = self.var_scopes.pop() {
            self.vars = vars;
        }
    }

    /// Bind a source name in the innermost scope. A name already bound there
    /// (a parameter shadowed by a `let`) gets a fresh suffix, and later reads
    /// resolve to the new binding.
    fn declare(&mut self, name: &str) -> String {
        let base = camel(name);
        let mut candidate = base.clone();
        let mut index = 2;
        let reserved = &self.reserved;
        let generated = &self.generated;
        let taken = self
            .taken
            .last_mut()
            .expect("a declaration needs an enclosing scope");
        while taken.contains(&candidate)
            || reserved.contains(&candidate)
            || generated.contains(&candidate)
        {
            candidate = format!("{base}_{index}");
            index += 1;
        }
        taken.insert(candidate.clone());
        let scope = self
            .scopes
            .last_mut()
            .expect("a declaration needs an enclosing scope");
        scope.insert(name.to_string(), candidate.clone());
        candidate
    }

    /// The innermost emitted name for a source binding, falling back to the
    /// plain conversion for module-level and unrecognised names.
    fn resolve(&self, name: &str) -> String {
        for scope in self.scopes.iter().rev() {
            if let Some(mapped) = scope.get(name) {
                return mapped.clone();
            }
        }
        camel(name)
    }

    fn declare_pattern(&mut self, pattern: &IrPattern) {
        match pattern {
            IrPattern::Binding { name, ty } => {
                self.declare(name);
                self.vars.insert(name.clone(), ty.clone());
            }
            IrPattern::Variant { args, .. } => {
                for arg in args {
                    self.declare_pattern(arg);
                }
            }
            IrPattern::Struct { fields, .. } => {
                for (_, _, field) in fields {
                    self.declare_pattern(field);
                }
            }
            IrPattern::Literal { .. } | IrPattern::Wildcard => {}
        }
    }

    /// `api` keeps the stable name; `export` without `api` leaves the contract
    /// namespace but stays reachable from generated test files.
    fn value_name(&self, module: ModuleId, name: &str, is_export: bool, is_api: bool) -> String {
        value_symbol(&self.program.modules[module], name, is_export, is_api)
    }

    fn value_target(&self, module: ModuleId, name: &str) -> String {
        let m = &self.program.modules[module];
        if let Some(decl) = m.functions.iter().find(|decl| decl.name == name) {
            return function_symbol(m, decl);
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

    fn function_call_target(&self, module: ModuleId, name: &str, args: &[IrExpr]) -> String {
        let m = &self.program.modules[module];
        let candidates: Vec<&IrFn> = m
            .functions
            .iter()
            .filter(|function| function.name == name)
            .collect();
        if candidates.len() == 1 {
            return function_symbol(m, candidates[0]);
        }
        if candidates.len() > 1 {
            if let Some(Ty::Named(actual, _)) = args.first().and_then(|arg| self.expr_ty(arg)) {
                if let Some(found) = candidates.iter().find(|function| {
                    matches!(
                        function.params.first().map(|param| &param.ty),
                        Some(Ty::Named(receiver, _))
                            if receiver.module == actual.module && receiver.name == actual.name
                    )
                }) {
                    return function_symbol(m, found);
                }
            }
            let by_arity: Vec<&&IrFn> = candidates
                .iter()
                .filter(|function| function.params.len() == args.len())
                .collect();
            if by_arity.len() == 1 {
                return function_symbol(m, by_arity[0]);
            }
            return function_symbol(m, candidates[0]);
        }
        // Generated check helpers and refined declarations are not in
        // `m.functions` in every emitter path; fall through to the legacy
        // resolver for those names.
        self.value_target(module, name)
    }

    /// Reserve every module-level emitted value and type name so a generated
    /// temporary inside any function cannot shadow a package declaration.
    fn reserve_module_names(&mut self) {
        let module = self.module;
        let id = module.id;
        let mut names = Vec::new();
        for function in &module.functions {
            names.push(function_symbol(module, function));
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
            names.push(self.value_name(id, &binding.name, binding.is_export, false));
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
        for id in 0..self.program.modules.len() {
            names.push(format!("m{id}"));
        }
        self.reserved.extend(names);
    }

    fn type_target(&self, module: ModuleId, name: &str) -> String {
        type_symbol(self.program, module, name)
    }

    fn binding_exported(&self, module: ModuleId, name: &str) -> bool {
        self.program.modules[module]
            .bindings
            .iter()
            .any(|b| b.name == name && b.is_export)
    }

    fn use_module(&mut self, module: ModuleId) {
        if module != self.module.id || self.tests_mode {
            self.used.insert(module);
        }
    }

    /// Is this module rendered with local names (not through an `mN` alias)?
    fn is_local(&self, module: ModuleId) -> bool {
        module == self.module.id && !self.tests_mode
    }

    /// Name the emitted program uses to reach `module`. Package output keeps the
    /// numeric alias; a usage example names the import after the module so a
    /// reader sees `exportFn.greet`, not `m0._lt_export_fn_greet`.
    fn module_qualifier(&self, module: ModuleId) -> String {
        if self.usage_mode {
            usage_module_alias(self.program, module)
        } else {
            format!("m{module}")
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

    /// Whether `String(value)` renders an LT value the way `disp` does. Everything
    /// with a `toString` (records, enum values, runtime containers, Option/Result)
    /// does; a fixed array or an unknown type still needs the runtime.
    fn has_to_string(&self, ty: &Ty) -> bool {
        matches!(
            ty,
            Ty::Int
                | Ty::Fixed(_)
                | Ty::Str
                | Ty::Text(_)
                | Ty::Bool
                | Ty::Named(..)
                | Ty::Option(_)
                | Ty::Result(_, _)
        )
    }

    fn disp_code(&self, ty: Option<&Ty>, code: &str) -> String {
        if let Some(ty) = ty {
            if self.ty_needs_display_desc(ty) {
                let mut seen = std::collections::HashSet::new();
                let desc = self.display_descriptor(ty, &mut seen);
                return format!("lt.dispDesc({code}, {desc})");
            }
        }
        match ty {
            Some(Ty::DecimalFixed { scale, .. }) => {
                format!("lt.decimalFixedDisp({code}, {scale})")
            }
            Some(Ty::JsonNumber) => format!("lt.jsonNumberDisplay({code})"),
            Some(ty) if self.has_to_string(ty) => format!("lt.strOf({code})"),
            _ => format!("lt.disp({code})"),
        }
    }

    fn ty_needs_display_desc(&self, ty: &Ty) -> bool {
        fn has_special(ty: &Ty) -> bool {
            match ty {
                Ty::DecimalFixed { .. } | Ty::JsonNumber => true,
                Ty::List(inner)
                | Ty::Set(inner)
                | Ty::Option(inner)
                | Ty::Dict(inner)
                | Ty::Array(inner, _) => has_special(inner),
                Ty::Map(key, value) | Ty::Result(key, value) => {
                    has_special(key) || has_special(value)
                }
                Ty::Named(_, args) => args.iter().any(has_special),
                _ => false,
            }
        }
        match ty {
            Ty::List(_)
            | Ty::Set(_)
            | Ty::Option(_)
            | Ty::Result(_, _)
            | Ty::Map(_, _)
            | Ty::Dict(_)
            | Ty::Array(_, _)
            | Ty::Named(_, _) => has_special(ty),
            _ => false,
        }
    }

    fn display_descriptor(
        &self,
        ty: &Ty,
        seen: &mut std::collections::HashSet<TypeName>,
    ) -> String {
        match ty {
            Ty::DecimalFixed { scale, .. } => format!("[\"decimal_fixed\", {scale}]"),
            Ty::JsonNumber => "[\"json_number\"]".to_string(),
            Ty::List(inner) => format!("[\"list\", {}]", self.display_descriptor(inner, seen)),
            Ty::Array(inner, _) => format!("[\"array\", {}]", self.display_descriptor(inner, seen)),
            Ty::Set(inner) => format!("[\"set\", {}]", self.display_descriptor(inner, seen)),
            Ty::Option(inner) => format!("[\"option\", {}]", self.display_descriptor(inner, seen)),
            Ty::Result(ok, err) => format!(
                "[\"result\", {}, {}]",
                self.display_descriptor(ok, seen),
                self.display_descriptor(err, seen)
            ),
            Ty::Map(key, value) => format!(
                "[\"map\", {}, {}]",
                self.display_descriptor(key, seen),
                self.display_descriptor(value, seen)
            ),
            Ty::Dict(value) => format!("[\"dict\", {}]", self.display_descriptor(value, seen)),
            Ty::Named(name, args) => {
                if !seen.insert(name.clone()) {
                    return "[\"auto\"]".to_string();
                }
                let desc = if let Some(module) =
                    self.program.modules.iter().find(|m| m.id == name.module)
                {
                    if let Some(strukt) = module.structs.iter().find(|s| s.name == name.name) {
                        let subst: std::collections::HashMap<String, Ty> = strukt
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        let fields: Vec<String> = strukt
                            .fields
                            .iter()
                            .map(|field| {
                                format!(
                                    "[{}, {}, {}]",
                                    quote(&field_name(&field.name)),
                                    quote(&field.name),
                                    self.display_descriptor(&substitute(&field.ty, &subst), seen)
                                )
                            })
                            .collect();
                        format!(
                            "[\"struct\", {}, [{}]]",
                            quote(&strukt.name),
                            fields.join(", ")
                        )
                    } else if let Some(enumeration) =
                        module.enums.iter().find(|e| e.name == name.name)
                    {
                        let subst: std::collections::HashMap<String, Ty> = enumeration
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        let variants: Vec<String> = enumeration
                            .variants
                            .iter()
                            .map(|variant| {
                                let payloads: Vec<String> = variant
                                    .payload
                                    .iter()
                                    .map(|payload| {
                                        self.display_descriptor(&substitute(payload, &subst), seen)
                                    })
                                    .collect();
                                format!("{}: [{}]", quote(&variant.name), payloads.join(", "))
                            })
                            .collect();
                        format!(
                            "[\"enum\", {}, {{{}}}]",
                            quote(&enumeration.name),
                            variants.join(", ")
                        )
                    } else {
                        "[\"auto\"]".to_string()
                    }
                } else {
                    "[\"auto\"]".to_string()
                };
                seen.remove(name);
                desc
            }
            _ => "[\"auto\"]".to_string(),
        }
    }

    fn native_key(&self, ty: &Ty) -> bool {
        matches!(
            ty,
            Ty::Int | Ty::Fixed(_) | Ty::Bool | Ty::Str | Ty::Text(_) | Ty::JsonNumber
        )
    }

    fn list_ref(&mut self, inner: &Ty) -> String {
        let rendered = self.type_ref(inner);
        let element = if rendered.contains("=>") || rendered.contains(' ') || rendered.contains('[')
        {
            format!("({rendered})")
        } else {
            rendered
        };
        format!("readonly {element}[]")
    }

    fn type_ref(&mut self, ty: &Ty) -> String {
        match ty {
            Ty::Int => "bigint".to_string(),
            Ty::Fixed(kind) => {
                if kind.bits() <= 32 {
                    "number".to_string()
                } else {
                    "bigint".to_string()
                }
            }
            Ty::Decimal => "lt.Decimal".to_string(),
            Ty::DecimalFixed { .. } => "bigint".to_string(),
            Ty::JsonNumber => "lt.JsonNumber".to_string(),
            Ty::Bool => "boolean".to_string(),
            Ty::Str | Ty::Text(_) => "string".to_string(),
            Ty::Bytes => "lt.Bytes".to_string(),
            // Unit is the "no value" type; `void` is the TypeScript spelling
            // that both declarations and function values agree on.
            Ty::Unit => "void".to_string(),
            Ty::List(inner) => self.list_ref(inner),
            Ty::Array(inner, dims) => {
                let mut text = self.type_ref(inner);
                for _ in dims {
                    text = format!("lt.RoArray<{text}>");
                }
                text
            }
            Ty::Set(inner) => {
                if self.native_key(inner) {
                    format!("lt.NativeSet<{}>", self.type_ref(inner))
                } else {
                    format!("lt.LSet<{}>", self.type_ref(inner))
                }
            }
            Ty::Option(inner) => {
                let module = if self.usage_mode { "contract" } else { "lt" };
                format!("{module}.Opt<{}>", self.type_ref(inner))
            }
            Ty::Map(key, value) => {
                let key_ref = self.type_ref(key);
                let value_ref = self.type_ref(value);
                if self.native_key(key) {
                    format!("lt.NativeMap<{key_ref}, {value_ref}>")
                } else {
                    format!("lt.LMap<{key_ref}, {value_ref}>")
                }
            }
            Ty::Dict(value) => format!("lt.NativeMap<string, {}>", self.type_ref(value)),
            Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
                let rendered: Vec<String> = params
                    .iter()
                    .enumerate()
                    .map(|(index, param)| format!("param{index}: {}", self.type_ref(param)))
                    .collect();
                format!("({}) => {}", rendered.join(", "), self.type_ref(ret))
            }
            Ty::Result(ok, err) => {
                let module = if self.usage_mode { "contract" } else { "lt" };
                format!(
                    "{module}.Res<{}, {}>",
                    self.type_ref(ok),
                    self.type_ref(err)
                )
            }
            Ty::Handle(_) => "unknown".to_string(),
            Ty::Named(name, args) => {
                if name.module == self.prelude_id()
                    && matches!(name.name.as_str(), "NumError" | "Rounding")
                {
                    return format!("lt.{}", name.name);
                }
                self.use_module(name.module);
                let target = self.type_target(name.module, &name.name);
                let base = if self.is_local(name.module) {
                    target
                } else {
                    format!("{}.{}", self.module_qualifier(name.module), target)
                };
                if args.is_empty() {
                    base
                } else {
                    let rendered: Vec<String> = args.iter().map(|arg| self.type_ref(arg)).collect();
                    format!("{base}<{}>", rendered.join(", "))
                }
            }
            Ty::Generic(name) => name.clone(),
            Ty::Var(_) | Ty::Error => "unknown".to_string(),
        }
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

    fn ty_needs_copy_in(
        &self,
        ty: &Ty,
        seen: &mut std::collections::HashSet<lt_hir::TypeName>,
    ) -> bool {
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
                if self.ty_contains_handle(ty, &mut std::collections::HashSet::new()) {
                    return false;
                }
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
                seen.remove(name);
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
            | Ty::Unit
            | Ty::Handle(_)
            | Ty::Fn(_, _)
            | Ty::FnPtr(_, _)
            | Ty::Generic(_)
            | Ty::Var(_)
            | Ty::Error => false,
        }
    }

    fn copy_value(&mut self, ty: &Ty, code: &str) -> String {
        if !self.ty_needs_copy(ty) {
            return code.to_string();
        }
        match ty {
            Ty::Bytes => format!("lt.bytesCopy({code})"),
            Ty::List(inner) => {
                let inner_copy = self.copy_value(inner, "value");
                format!("lt.listCopy({code}, (value) => {inner_copy})")
            }
            Ty::Array(inner, dims) => {
                let element = if dims.len() > 1 {
                    Ty::Array(inner.clone(), dims[1..].to_vec())
                } else {
                    (**inner).clone()
                };
                let element_copy = self.copy_value(&element, "value");
                format!("lt.arrayCopy({code}, (value) => {element_copy})")
            }
            Ty::Dict(value) => {
                let value_copy = self.copy_value(value, "value");
                format!("lt.dictCopy({code}, (value) => {value_copy})")
            }
            Ty::Map(key, value) => {
                let key_copy = self.copy_value(key, "key");
                let value_copy = self.copy_value(value, "value");
                format!("lt.mapCopy({code}, (key, value) => [{key_copy}, {value_copy}] as const)")
            }
            Ty::Set(inner) => {
                let inner_copy = self.copy_value(inner, "value");
                format!("lt.setCopy({code}, (value) => {inner_copy})")
            }
            Ty::Option(inner) => {
                let inner_copy = self.copy_value(inner, "value");
                format!("lt.optCopy({code}, (value) => {inner_copy})")
            }
            Ty::Result(ok, err) => {
                let ok_copy = self.copy_value(ok, "value");
                let err_copy = self.copy_value(err, "error");
                format!("lt.resCopy({code}, (value) => {ok_copy}, (error) => {err_copy})")
            }
            Ty::Named(..) => format!("lt.copyValue({code})"),
            _ => code.to_string(),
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
    /// logic. Container copies preserve value isolation; named records, enums,
    /// options and results also need a copy whenever their leaves can be
    /// rewritten, because boundary emission updates their fields in place.
    fn ty_needs_boundary_copy(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Bytes | Ty::List(_) | Ty::Map(_, _) | Ty::Dict(_) | Ty::Set(_) | Ty::Array(..) => {
                true
            }
            Ty::Option(_) | Ty::Result(_, _) | Ty::Named(..) => {
                self.ty_needs_copy(ty) || self.ty_has_boundary_op(ty)
            }
            _ => false,
        }
    }

    fn boundary_copy_value(&mut self, ty: &Ty, code: &str) -> String {
        let mut seen = std::collections::HashSet::new();
        self.boundary_copy_value_in(ty, code, &mut seen)
    }

    fn boundary_copy_value_in(
        &mut self,
        ty: &Ty,
        code: &str,
        seen: &mut std::collections::HashSet<lt_hir::TypeName>,
    ) -> String {
        match ty {
            Ty::Bytes => format!("lt.bytesCopy({code})"),
            Ty::List(inner) => {
                let inner_copy = self.boundary_copy_value_in(inner, "value", seen);
                format!("lt.listCopy({code}, (value) => {inner_copy})")
            }
            Ty::Array(inner, dims) => {
                let element = if dims.len() > 1 {
                    Ty::Array(inner.clone(), dims[1..].to_vec())
                } else {
                    (**inner).clone()
                };
                let element_copy = self.boundary_copy_value_in(&element, "value", seen);
                format!("lt.arrayCopy({code}, (value) => {element_copy})")
            }
            Ty::Dict(value) => {
                let value_copy = self.boundary_copy_value_in(value, "value", seen);
                format!("lt.dictCopy({code}, (value) => {value_copy})")
            }
            Ty::Map(key, value) => {
                let key_copy = self.boundary_copy_value_in(key, "key", seen);
                let value_copy = self.boundary_copy_value_in(value, "value", seen);
                format!("lt.mapCopy({code}, (key, value) => [{key_copy}, {value_copy}] as const)")
            }
            Ty::Set(inner) => {
                let inner_copy = self.boundary_copy_value_in(inner, "value", seen);
                format!("lt.setCopy({code}, (value) => {inner_copy})")
            }
            Ty::Option(inner) => {
                let inner_copy = self.boundary_copy_value_in(inner, "value", seen);
                format!("lt.optCopy({code}, (value) => {inner_copy})")
            }
            Ty::Result(ok, err) => {
                let ok_copy = self.boundary_copy_value_in(ok, "value", seen);
                let err_copy = self.boundary_copy_value_in(err, "error", seen);
                format!("lt.resCopy({code}, (value) => {ok_copy}, (error) => {err_copy})")
            }
            Ty::Named(name, args) => self.boundary_copy_named(name, args, ty, code, seen),
            _ => code.to_string(),
        }
    }

    fn boundary_copy_named(
        &mut self,
        name: &lt_hir::TypeName,
        args: &[Ty],
        ty: &Ty,
        code: &str,
        seen: &mut std::collections::HashSet<lt_hir::TypeName>,
    ) -> String {
        if !seen.insert(name.clone()) {
            return code.to_string();
        }
        let module = self
            .program
            .modules
            .iter()
            .find(|m| m.id == name.module)
            .cloned();
        let mut result = code.to_string();
        if let Some(module) = module {
            if let Some(decl) = module.structs.iter().find(|s| s.name == name.name) {
                if decl.fields.is_empty() {
                    let class_ref = self.struct_ref(name.module, &name.name);
                    result = format!("new {class_ref}()");
                } else {
                    let binding = self.temp("bc");
                    let annotation = self.type_ref(ty);
                    let subst: std::collections::HashMap<String, Ty> = decl
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    let fields: Vec<String> = decl
                        .fields
                        .iter()
                        .map(|field| {
                            let field_ty = substitute(&field.ty, &subst);
                            let access = format!("{binding}.{}", field_name(&field.name));
                            let copied = self.boundary_copy_value_in(&field_ty, &access, seen);
                            format!("{}: {copied}", field_name(&field.name))
                        })
                        .collect();
                    let class_ref = self.struct_ref(name.module, &name.name);
                    result = format!(
                        "(({binding}: {annotation}) => new {class_ref}({{ {} }}))({code})",
                        fields.join(", ")
                    );
                }
            } else if let Some(decl) = module.enums.iter().find(|e| e.name == name.name) {
                let binding = self.temp("bc");
                let annotation = self.type_ref(ty);
                let subst: std::collections::HashMap<String, Ty> = decl
                    .generics
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect();
                let mut expression = binding.clone();
                for variant in decl.variants.iter().rev() {
                    let payload: Vec<Ty> = variant
                        .payload
                        .iter()
                        .map(|payload| substitute(payload, &subst))
                        .collect();
                    let branch = if payload.is_empty() {
                        binding.clone()
                    } else {
                        let rendered: Vec<String> = payload
                            .iter()
                            .enumerate()
                            .map(|(index, payload_ty)| {
                                let access = format!("{binding}.values[{index}]");
                                self.boundary_copy_value_in(payload_ty, &access, seen)
                            })
                            .collect();
                        let reference = self.variant_ref(name.module, &name.name, &variant.name);
                        format!("{reference}({})", rendered.join(", "))
                    };
                    expression = format!(
                        "{binding}.tag === {} ? {branch} : {expression}",
                        quote(&variant.name)
                    );
                }
                result = format!("(({binding}: {annotation}) => {expression})({code})");
            }
        }
        seen.remove(name);
        result
    }

    fn return_type(&mut self, ty: &Ty) -> String {
        if matches!(ty, Ty::Unit) {
            "void".to_string()
        } else {
            self.type_ref(ty)
        }
    }

    fn struct_ref(&mut self, module: ModuleId, name: &str) -> String {
        self.use_module(module);
        let target = self.type_target(module, name);
        if self.is_local(module) {
            target
        } else {
            format!("{}.{}", self.module_qualifier(module), target)
        }
    }

    fn variant_ref(&mut self, module: ModuleId, enum_name: &str, variant: &str) -> String {
        if module == self.prelude_id() && matches!(enum_name, "NumError" | "Rounding") {
            return format!("lt.{enum_name}.{variant}");
        }
        self.use_module(module);
        let local = format!("{}.{variant}", self.type_target(module, enum_name));
        if self.is_local(module) {
            local
        } else {
            format!("{}.{}", self.module_qualifier(module), local)
        }
    }

    fn generics<T: AsRef<str>>(names: &[T]) -> String {
        if names.is_empty() {
            String::new()
        } else {
            format!(
                "<{}>",
                names
                    .iter()
                    .map(AsRef::as_ref)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    }

    // --------------------------------------------------------------- decls

    fn enum_decl(&mut self, decl: &IrEnum) -> String {
        let mut out = String::new();
        let generic_names: Vec<String> = decl.generics.clone();
        let generics = Self::generics(&generic_names);
        let target = self.type_target(self.module.id, &decl.name);
        let applied = if generic_names.is_empty() {
            target.clone()
        } else {
            format!("{}<{}>", target, generic_names.join(", "))
        };

        // An enum with no variants has no values, so its type is `never`; an
        // empty union would not parse.
        if decl.variants.is_empty() {
            let prefix = self.export_prefix(decl.is_export, decl.is_api);
            return format!(
                "{prefix}type {target}{generics} = never;\n\n{prefix}const {target} = {{}} as const;\n"
            );
        }

        let override_display = self.module.functions.iter().any(|function| {
            function.name == "to_string"
                && function.is_receiver
                && matches!(
                    function.params.first().map(|param| &param.ty),
                    Some(Ty::Named(owner, _)) if owner.name == decl.name
                )
        });
        let override_target = if override_display {
            self.module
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
                .map(|function| function_symbol(self.module, function))
        } else {
            None
        };
        // Ordering and display are structural unless a receiver `to_string`
        // override exists, in which case the table delegates to it. The brand
        // names the owning enum so erased equality/ordering can tell apart
        // different enum types that happen to share a variant tag.
        let brand = quote(&format!(
            "{}::{}",
            self.program.names[self.module.id], decl.name
        ));
        out.push_str(&format!("const {target}_variant = {{\n"));
        for (order, variant) in decl.variants.iter().enumerate() {
            if let Some(target_fn) = &override_target {
                let _ = variant;
                out.push_str(&format!(
                    "  {}: {{ order: {order}, brand: {brand}, display: (value: any) => {target_fn}(value) }},\n",
                    variant.name
                ));
            } else if variant.payload.is_empty() {
                out.push_str(&format!(
                    "  {}: {{ order: {order}, brand: {brand}, display: () => {} }},\n",
                    variant.name,
                    quote(&format!("{}.{}", decl.name, variant.name))
                ));
            } else {
                let pieces: Vec<String> = (0..variant.payload.len())
                    .map(|index| {
                        let shown = self.disp_code(
                            variant.payload.get(index),
                            &format!("value.values[{index}]"),
                        );
                        format!("${{{shown}}}")
                    })
                    .collect();
                out.push_str(&format!(
                    "  {}: {{ order: {order}, brand: {brand}, display: (value: any) => `{}.{}({})` }},\n",
                    variant.name,
                    decl.name,
                    variant.name,
                    pieces.join(", ")
                ));
            }
        }
        out.push_str("} as const;\n\n");

        out.push_str(&format!(
            "{}type {target}{generics} =\n",
            self.export_prefix(decl.is_export, decl.is_api)
        ));
        for variant in &decl.variants {
            let payload: Vec<String> = variant.payload.iter().map(|ty| self.type_ref(ty)).collect();
            out.push_str(&format!(
                "  | {{ readonly tag: {}; readonly values: readonly [{}]; readonly __lt_meta: lt.VariantMeta; toString(): string }}\n",
                quote(&variant.name),
                payload.join(", ")
            ));
        }
        out.push('\n');

        // One namespace per enum: `Shape.Circle(...)` instead of a module-level
        // `Shape_Circle(...)`, so every variant lives on the enum itself.
        out.push_str(&format!(
            "{}const {target} = {{\n",
            self.export_prefix(decl.is_export, decl.is_api)
        ));
        for variant in &decl.variants {
            if variant.payload.is_empty() {
                // A nullary variant carries no value, so it cannot be generic:
                // `const X<T>` is illegal in TypeScript. `never` is assignable to
                // every instantiation, so one value serves them all.
                let value_ty = if generic_names.is_empty() {
                    applied.clone()
                } else {
                    // `never` fits every parameter; a generic enum may declare
                    // more than one.
                    let never_args = vec!["never"; generic_names.len()].join(", ");
                    format!("{target}<{never_args}>")
                };
                out.push_str(&format!(
                    "  {}: {{ tag: {}, values: [], __lt_meta: {}_variant.{}, toString(): string {{ return this.__lt_meta.display(this); }} }} as {value_ty},\n",
                    variant.name,
                    quote(&variant.name),
                    target,
                    variant.name
                ));
            } else {
                let params: Vec<String> = variant
                    .payload
                    .iter()
                    .enumerate()
                    .map(|(index, ty)| format!("value{index}: {}", self.type_ref(ty)))
                    .collect();
                let values: Vec<String> = (0..variant.payload.len())
                    .map(|index| format!("value{index}"))
                    .collect();
                out.push_str(&format!(
                    "  {}: {generics}({}): {applied} => ({{ tag: {}, values: [{}], __lt_meta: {}_variant.{}, toString(): string {{ return this.__lt_meta.display(this); }} }}),\n",
                    variant.name,
                    params.join(", "),
                    quote(&variant.name),
                    values.join(", "),
                    target,
                    variant.name
                ));
            }
        }
        out.push_str("} as const;\n");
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
        format!(
            "{}type {target} = unknown;\n",
            self.export_prefix(handle.is_export, false)
        )
    }

    fn struct_decl(&mut self, class: &IrStruct) -> String {
        let generic_names = class.generics.clone();
        let generics = Self::generics(&generic_names);
        let target = self.type_target(self.module.id, &class.name);
        let mut out = format!(
            "{}class {target}{generics} {{\n",
            self.export_prefix(class.is_export, class.is_api)
        );

        for field in &class.fields {
            out.push_str(&format!(
                "  readonly {}: {};\n",
                field_name(&field.name),
                self.type_ref(&field.ty)
            ));
        }

        if !class.fields.is_empty() {
            let fields: Vec<String> = class
                .fields
                .iter()
                .map(|field| format!("{}: {}", field_name(&field.name), self.type_ref(&field.ty)))
                .collect();
            out.push_str(&format!(
                "\n  constructor(fields: {{ {} }}) {{\n",
                fields.join("; ")
            ));
            for field in &class.fields {
                let name = field_name(&field.name);
                out.push_str(&format!("    this.{name} = fields.{name};\n"));
            }
            out.push_str("  }\n");
        }

        if class
            .fields
            .iter()
            .any(|field| self.ty_has_fnptr(&field.ty))
        {
            out.push_str("}\n");
            return out;
        }

        let overrides_display = self.module.functions.iter().any(|function| {
            function.name == "to_string"
                && function.is_receiver
                && matches!(function.params.first().map(|p| &p.ty), Some(Ty::Named(name, _)) if name.name == class.name)
        });

        out.push_str("\n  __lt_eq(other: unknown): boolean {\n");
        out.push_str(&format!(
            "    if (!(other instanceof {target})) return false;\n"
        ));
        if class.fields.is_empty() {
            out.push_str("    return true;\n");
        } else {
            let checks: Vec<String> = class
                .fields
                .iter()
                .map(|field| {
                    let name = field_name(&field.name);
                    let cast = if class.generics.is_empty() {
                        target.clone()
                    } else {
                        format!(
                            "{}<{}>",
                            target,
                            vec!["any"; class.generics.len()].join(", ")
                        )
                    };
                    format!("lt.eq(this.{name}, (other as {cast}).{name})")
                })
                .collect();
            out.push_str(&format!("    return {};\n", checks.join(" && ")));
        }
        out.push_str("  }\n");

        out.push_str("\n  __lt_cmp(other: unknown): number {\n");
        let cast = if class.generics.is_empty() {
            target.clone()
        } else {
            format!(
                "{}<{}>",
                target,
                vec!["any"; class.generics.len()].join(", ")
            )
        };
        out.push_str(&format!(
            "    if (!(other instanceof {target})) return 0;\n"
        ));
        out.push_str(&format!("    const peer = other as {cast};\n"));
        for field in &class.fields {
            let name = field_name(&field.name);
            out.push_str(&format!(
                "    const {}Result = lt.cmp(this.{name}, peer.{name});\n",
                name
            ));
            out.push_str(&format!(
                "    if ({}Result !== 0) return {}Result;\n",
                name, name
            ));
        }
        out.push_str("    return 0;\n  }\n");

        out.push_str("\n  __lt_to_string(): string {\n");
        if overrides_display {
            let target = self
                .module
                .functions
                .iter()
                .find(|function| {
                    function.name == "to_string"
                        && function.is_receiver
                        && matches!(
                            function.params.first().map(|p| &p.ty),
                            Some(Ty::Named(name, _)) if name.name == class.name
                        )
                })
                .map(|function| function_symbol(self.module, function))
                .unwrap_or_else(|| self.value_target(self.module.id, "to_string"));
            out.push_str(&format!("    return {target}(this);\n"));
        } else if class.fields.is_empty() {
            out.push_str(&format!("    return {};\n", quote(&class.name)));
        } else {
            let pieces: Vec<String> = class
                .fields
                .iter()
                .map(|field| {
                    let access = format!("this.{}", field_name(&field.name));
                    let shown = self.disp_code(Some(&field.ty), &access);
                    format!("{}: ${{{shown}}}", field.name)
                })
                .collect();
            out.push_str(&format!(
                "    return `{}({})`;\n",
                class.name,
                pieces.join(", ")
            ));
        }
        out.push_str("  }\n\n  toString(): string {\n    return this.__lt_to_string();\n  }\n");

        out.push_str("}\n");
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
        let pad = "  ".repeat(level);
        match ty {
            Ty::Fixed(kind) => {
                let signed = kind.signed();
                lines.push(format!(
                    "{pad}{target} = lt.boundaryFixed({target}, {}, {signed}, \"{}\");",
                    kind.bits(),
                    mode.name()
                ));
            }
            Ty::Text(kind) => {
                lines.push(format!(
                    "{pad}{target} = lt.boundaryText(\"{}\", {target}, \"{}\");",
                    text_kind_name(*kind),
                    mode.name()
                ));
            }
            Ty::DecimalFixed { width, .. } => {
                lines.push(format!(
                    "{pad}{target} = lt.boundaryDecimal({target}, {}, \"{}\");",
                    width.bits(),
                    mode.name()
                ));
            }
            Ty::JsonNumber => {
                lines.push(format!("{pad}lt.validateJsonNumber({target});"));
            }
            Ty::Generic(_) => {
                lines.push(format!("{pad}lt.validateAny({target});"));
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
                let elem = format!("({target} as any)[{idx}]");
                let mut body = Vec::new();
                self.emit_boundary(&mut body, inner, &elem, mode, level + 1, stack);
                if !body.is_empty() {
                    lines.push(format!(
                        "{pad}for (let {idx} = 0; {idx} < {target}.length; {idx}++) {{"
                    ));
                    lines.extend(body);
                    lines.push(format!("{pad}}}"));
                }
            }
            Ty::Array(inner, dims) => {
                let idx = self.temp("i");
                let elem_ty = if dims.len() > 1 {
                    Ty::Array(inner.clone(), dims[1..].to_vec())
                } else {
                    (**inner).clone()
                };
                let elem = format!("({target} as any)[{idx}]");
                let mut body = Vec::new();
                self.emit_boundary(&mut body, &elem_ty, &elem, mode, level + 1, stack);
                let length = dims.first().copied().unwrap_or(0);
                if !body.is_empty() {
                    lines.push(format!(
                        "{pad}for (let {idx} = 0; {idx} < {length}; {idx}++) {{"
                    ));
                    lines.extend(body);
                    lines.push(format!("{pad}}}"));
                }
            }
            Ty::Set(inner) => {
                let tmp = self.temp("s");
                let item = self.temp("v");
                let out = self.temp("sout");
                let mut body = Vec::new();
                self.emit_boundary(&mut body, inner, &item, mode, level + 1, stack);
                if !body.is_empty() {
                    let entry = self.temp("entry");
                    if self.native_key(inner) {
                        lines.push(format!("{pad}const {tmp} = [...{target}];"));
                        lines.push(format!("{pad}{target}.clear();"));
                        lines.push(format!("{pad}for (const {entry} of {tmp}) {{"));
                        lines.push(format!("{pad}  let {item} = {entry};"));
                        lines.extend(body);
                        lines.push(format!("{pad}  {target}.add({item});"));
                        lines.push(format!("{pad}}}"));
                    } else {
                        lines.push(format!("{pad}const {tmp} = {target}.items;"));
                        lines.push(format!("{pad}const {out}: unknown[] = [];"));
                        lines.push(format!("{pad}for (const {entry} of {tmp}) {{"));
                        lines.push(format!("{pad}  let {item} = {entry};"));
                        lines.extend(body);
                        lines.push(format!("{pad}  {out}.push({item});"));
                        lines.push(format!("{pad}}}"));
                        lines.push(format!("{pad}{target} = new lt.LSet({out} as any);"));
                    }
                }
            }
            Ty::Map(key, value) => {
                let tmp = self.temp("m");
                let k = self.temp("k");
                let v = self.temp("v");
                let mut body = Vec::new();
                self.emit_boundary(&mut body, key, &k, mode, level + 1, stack);
                self.emit_boundary(&mut body, value, &v, mode, level + 1, stack);
                if !body.is_empty() {
                    if self.native_key(key) {
                        let entry_key = self.temp("entryKey");
                        let entry_value = self.temp("entryValue");
                        lines.push(format!("{pad}const {tmp} = [...{target}.entries()];"));
                        lines.push(format!("{pad}{target}.clear();"));
                        lines.push(format!(
                            "{pad}for (const [{entry_key}, {entry_value}] of {tmp}) {{"
                        ));
                        lines.push(format!("{pad}  let {k} = {entry_key};"));
                        lines.push(format!("{pad}  let {v} = {entry_value};"));
                        lines.extend(body);
                        lines.push(format!("{pad}  {target}.set({k}, {v});"));
                        lines.push(format!("{pad}}}"));
                    } else {
                        let out = self.temp("mout");
                        let idx = self.temp("i");
                        lines.push(format!("{pad}const {tmp} = {target}.entries;"));
                        lines.push(format!("{pad}const {out}: unknown[] = [];"));
                        lines.push(format!(
                            "{pad}for (let {idx} = 0; {idx} < {tmp}.length; {idx}++) {{"
                        ));
                        lines.push(format!("{pad}  let {k} = {tmp}[{idx}][0];"));
                        lines.push(format!("{pad}  let {v} = {tmp}[{idx}][1];"));
                        lines.extend(body);
                        lines.push(format!("{pad}  {out}.push([{k}, {v}] as const);"));
                        lines.push(format!("{pad}}}"));
                        lines.push(format!("{pad}{target} = new lt.LMap({out} as any);"));
                    }
                }
            }
            Ty::Dict(value) => {
                let tmp = self.temp("d");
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
                    let entry_key = self.temp("entryKey");
                    let entry_value = self.temp("entryValue");
                    lines.push(format!("{pad}const {tmp} = [...{target}.entries()];"));
                    lines.push(format!("{pad}{target}.clear();"));
                    lines.push(format!(
                        "{pad}for (const [{entry_key}, {entry_value}] of {tmp}) {{"
                    ));
                    lines.push(format!("{pad}  let {k} = {entry_key};"));
                    lines.push(format!("{pad}  let {v} = {entry_value};"));
                    lines.extend(body);
                    lines.push(format!("{pad}  {target}.set({k}, {v});"));
                    lines.push(format!("{pad}}}"));
                }
            }
            Ty::Option(inner) => {
                let mut body = Vec::new();
                self.emit_boundary(
                    &mut body,
                    inner,
                    &format!("({target} as any).values[0]"),
                    mode,
                    level + 1,
                    stack,
                );
                if !body.is_empty() {
                    lines.push(format!("{pad}if ({target}.tag === \"some\") {{"));
                    lines.extend(body);
                    lines.push(format!("{pad}}}"));
                }
            }
            Ty::Result(ok, err) => {
                let mut ok_body = Vec::new();
                let mut err_body = Vec::new();
                self.emit_boundary(
                    &mut ok_body,
                    ok,
                    &format!("({target} as any).values[0]"),
                    mode,
                    level + 1,
                    stack,
                );
                self.emit_boundary(
                    &mut err_body,
                    err,
                    &format!("({target} as any).values[0]"),
                    mode,
                    level + 1,
                    stack,
                );
                if !ok_body.is_empty() {
                    lines.push(format!("{pad}if ({target}.tag === \"ok\") {{"));
                    lines.extend(ok_body);
                    lines.push(format!("{pad}}}"));
                }
                if !err_body.is_empty() {
                    lines.push(format!("{pad}if ({target}.tag === \"err\") {{"));
                    lines.extend(err_body);
                    lines.push(format!("{pad}}}"));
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
                        let obj = self.temp("obj");
                        let mut body = Vec::new();
                        lines.push(format!("{pad}const {obj} = {target};"));
                        for field in &decl.fields {
                            let field_ty = substitute(&field.ty, &subst);
                            let lvalue = format!("({obj} as any).{}", field_name(&field.name));
                            self.emit_boundary(&mut body, &field_ty, &lvalue, mode, level, stack);
                        }
                        lines.extend(body);
                    } else if let Some(decl) =
                        module.enums.iter().find(|e| e.name == name.name).cloned()
                    {
                        let subst: std::collections::HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        let tags: Vec<String> =
                            decl.variants.iter().map(|v| v.name.clone()).collect();
                        let mut has_any = false;
                        let mut cases = Vec::new();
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
                            for (index, payload_ty) in payload.iter().enumerate() {
                                self.emit_boundary(
                                    &mut body,
                                    payload_ty,
                                    &format!("({target} as any).values[{index}]"),
                                    mode,
                                    level + 2,
                                    stack,
                                );
                            }
                            if !body.is_empty() {
                                has_any = true;
                                cases.push(format!("{pad}  case {}: {{", quote(&variant.name)));
                                cases.extend(body);
                                cases.push(format!("{pad}    break;"));
                                cases.push(format!("{pad}  }}"));
                            }
                        }
                        let _ = tags;
                        if has_any {
                            lines.push(format!("{pad}switch ({target}.tag) {{"));
                            lines.extend(cases);
                            lines.push(format!("{pad}}}"));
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
            IrPredicate::Bool(value) => Ok(if *value { "true" } else { "false" }.to_string()),
            IrPredicate::Int { raw, ty } => {
                let bigint =
                    matches!(ty, Ty::Int) || matches!(ty, Ty::Fixed(kind) if kind.bits() > 32);
                Ok(if bigint {
                    format!("{raw}n")
                } else {
                    raw.clone()
                })
            }
            IrPredicate::Str { value, .. } => Ok(quote(value)),
            IrPredicate::Var { name, .. } => {
                Ok(vars.get(name).cloned().unwrap_or_else(|| camel(name)))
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
            } => Ok(self.variant_ref(*module, enum_name, variant)),
            IrPredicate::Unary { op, value, .. } => {
                let value = self.check_predicate_code(value, vars)?;
                match op {
                    UnOp::Not => Ok(format!("!({value})")),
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
        let prefix = self.export_prefix(refine.is_export, refine.is_api);
        let mut out = String::new();
        let param_ty = self.type_ref(&refine.base);
        let ret_ty = self.type_ref(&Ty::Option(Box::new(refine.base.clone())));
        out.push_str(&format!(
            "{prefix}function {name}(n: {param_ty}): {ret_ty} {{\n"
        ));
        let mut vars = std::collections::HashMap::new();
        vars.insert("self".to_string(), "n".to_string());
        match self.check_predicate_code(&refine.predicate, &vars) {
            Ok(cond) => {
                out.push_str(&format!(
                    "  if ({cond}) {{\n    return lt.Some(n);\n  }}\n  return lt.None();\n"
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
                    "  // Unsupported refine predicate for `{}`: {}; refusing to construct.\n  return lt.None();\n",
                    refine.name,
                    reason.replace('\n', " ")
                ));
            }
        }
        out.push_str("}\n");
        out
    }

    fn struct_invariant_check_decl(&mut self, strukt: &IrStruct) -> String {
        let name = self.value_name(
            self.module.id,
            &runtime_check_name(&strukt.name),
            strukt.is_export,
            strukt.is_api,
        );
        let prefix = self.export_prefix(strukt.is_export, strukt.is_api);
        let generics = Self::generics(&strukt.generics);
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
            let local = field_name(&field.name);
            params.push(format!("{local}: {ty}"));
            fields.push((field.name.clone(), local));
        }
        let mut self_local = "selfValue".to_string();
        while fields.iter().any(|(_, local)| local == &self_local) {
            self_local.push('_');
        }
        let class_ref = self.struct_ref(self.module.id, &strukt.name);
        let constructed = if fields.is_empty() {
            format!("new {class_ref}()")
        } else {
            let rendered: Vec<String> = fields
                .iter()
                .map(|(source, local)| format!("{}: {local}", field_name(source)))
                .collect();
            format!("new {class_ref}({{ {} }})", rendered.join(", "))
        };
        let mut out = format!(
            "{prefix}function {name}{generics}({}): {ret_ty} {{\n",
            params.join(", ")
        );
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
                    "  const {self_local} = {constructed};\n  if ({cond}) {{\n    return lt.Some({self_local});\n  }}\n  return lt.None();\n"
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
                    "  // Unsupported struct invariant for `{}`: {}; refusing to construct.\n  return lt.None();\n",
                    strukt.name,
                    reason.replace('\n', " ")
                ));
            }
        }
        out.push_str("}\n");
        out
    }

    fn enum_invariant_check_decl(&mut self, enumeration: &IrEnum) -> String {
        let name = self.value_name(
            self.module.id,
            &runtime_check_name(&enumeration.name),
            enumeration.is_export,
            enumeration.is_api,
        );
        let prefix = self.export_prefix(enumeration.is_export, enumeration.is_api);
        let generics = Self::generics(&enumeration.generics);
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
        let mut out =
            format!("{prefix}function {name}{generics}(value: {param_ty}): {ret_ty} {{\n");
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
                    "  if ({cond}) {{\n    return lt.Some(value);\n  }}\n  return lt.None();\n"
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
                    "  // Unsupported enum invariant for `{}`: {}; refusing to construct.\n  return lt.None();\n",
                    enumeration.name,
                    reason.replace('\n', " ")
                ));
            }
        }
        out.push_str("}\n");
        out
    }

    fn fn_decl(&mut self, function: &IrFn) -> String {
        self.generated.clear();
        self.push_scope();
        let mut params: Vec<String> = Vec::new();
        let mut validation_lines: Vec<String> = Vec::new();
        for param in &function.params {
            let name = self.declare(&param.name);
            let ty = self.type_ref(&param.ty);
            self.vars.insert(param.name.clone(), param.ty.clone());
            if function.is_api {
                if self.ty_needs_boundary_copy(&param.ty) {
                    let copied = self.boundary_copy_value(&param.ty, &name);
                    validation_lines.push(format!("  {name} = {copied};"));
                }
                if function.boundary != BoundaryMode::Convert {
                    let mut stack = Vec::new();
                    self.emit_boundary(
                        &mut validation_lines,
                        &param.ty,
                        &name,
                        BoundaryMode::Trap,
                        1,
                        &mut stack,
                    );
                }
            }
            params.push(format!("{name}: {ty}"));
        }
        if function.is_api && function.boundary == BoundaryMode::Convert {
            for param in &function.params {
                let name = self.resolve(&param.name);
                let mut stack = Vec::new();
                self.emit_boundary(
                    &mut validation_lines,
                    &param.ty,
                    &name,
                    BoundaryMode::Convert,
                    1,
                    &mut stack,
                );
            }
        }
        let ret = self.return_type(&function.ret);
        let name = function_symbol(self.module, function);
        let generics = Self::generics(&function.generics);
        let mut out = String::new();
        out.push_str(&format!(
            "{}function {}{}({}): {ret} {{\n",
            self.export_prefix(function.is_export, function.is_api),
            name,
            generics,
            params.join(", ")
        ));
        for line in validation_lines {
            out.push_str(&line);
            out.push('\n');
        }
        let tail = if matches!(function.ret, Ty::Unit) {
            Tail::Plain
        } else {
            Tail::Return
        };
        for line in self.block_lines(&function.body, 1, &tail) {
            out.push_str(&line);
            out.push('\n');
        }
        self.pop_scope();
        out.push_str("}\n");
        out
    }

    fn binding_decl(&mut self, binding: &IrBinding) -> String {
        let frag = self.expr(&binding.value, 0);
        let name = binding_symbol(self.module, binding);
        let mut out = String::new();
        for line in frag.prelude {
            out.push_str(&line);
            out.push('\n');
        }
        out.push_str(&format!(
            "{}const {}: {} = {};\n",
            self.export_prefix(binding.is_export, false),
            name,
            self.type_ref(&binding.ty),
            frag.code
        ));
        out
    }

    // ------------------------------------------------------------ statements

    fn block_lines(&mut self, block: &IrBlock, level: usize, tail: &Tail) -> Vec<String> {
        let mut lines = Vec::new();
        let count = block.stmts.len();
        for (index, stmt) in block.stmts.iter().enumerate() {
            let is_last = index + 1 == count;
            let stmt_tail = if is_last { tail.clone() } else { Tail::Plain };
            lines.extend(self.stmt(stmt, level, &stmt_tail));
        }
        lines
    }

    fn stmt(&mut self, stmt: &IrStmt, level: usize, tail: &Tail) -> Vec<String> {
        let pad = indent(level);
        match stmt {
            IrStmt::Break => vec![format!("{pad}break;")],
            IrStmt::Continue => vec![format!("{pad}continue;")],
            IrStmt::Let {
                name,
                ty,
                mutable,
                value,
            } => {
                let frag = self.expr(value, level);
                self.vars.insert(name.clone(), ty.clone());
                let mut lines = frag.prelude;
                let keyword = if *mutable { "let" } else { "const" };
                let target = self.declare(name);
                lines.push(format!(
                    "{pad}{keyword} {target}: {} = {};",
                    self.type_ref(ty),
                    frag.code
                ));
                lines
            }
            IrStmt::Assign { name, value } => {
                let frag = self.expr(value, level);
                let mut lines = frag.prelude;
                lines.push(format!("{pad}{} = {};", self.resolve(name), frag.code));
                lines
            }
            IrStmt::Return(value) => {
                let mut lines = Vec::new();
                match value {
                    Some(value) => {
                        let frag = self.expr(value, level);
                        lines.extend(frag.prelude);
                        lines.push(format!("{pad}return {};", frag.code));
                    }
                    None => lines.push(format!("{pad}return;")),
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
                let frag = self.expr(iter, level);
                self.vars.insert(var.clone(), ty.clone());
                let mut lines = frag.prelude;
                self.push_scope();
                let var = self.declare(var);
                lines.push(format!("{pad}for (const {var} of {}) {{", frag.code));
                lines.extend(self.block_lines(body, level + 1, &Tail::Plain));
                self.pop_scope();
                lines.push(format!("{pad}}}"));
                lines
            }
            IrStmt::While { cond, body } => {
                let frag = self.expr(cond, level + 1);
                let mut lines = Vec::new();
                if frag.prelude.is_empty() {
                    lines.push(format!("{pad}while ({}) {{", frag.code));
                } else {
                    // The condition may need statements; they belong inside
                    // the loop so it is re-evaluated.
                    lines.push(format!("{pad}while (true) {{"));
                    lines.extend(frag.prelude);
                    lines.push(format!("{}if (!({})) {{", indent(level + 1), frag.code));
                    lines.push(format!("{}break;", indent(level + 2)));
                    lines.push(format!("{}}}", indent(level + 1)));
                }
                self.push_scope();
                lines.extend(self.block_lines(body, level + 1, &Tail::Plain));
                self.pop_scope();
                lines.push(format!("{pad}}}"));
                lines
            }
            IrStmt::Expr(expr) => match expr {
                IrExpr::If { .. } => self.if_stmt(expr, level, tail),
                IrExpr::Match { .. } => self.match_stmt(expr, level, tail),
                other => {
                    let frag = self.expr(other, level);
                    let mut lines = frag.prelude;
                    match tail {
                        Tail::Plain => lines.push(format!("{pad}{};", frag.code)),
                        Tail::Return => lines.push(format!("{pad}return {};", frag.code)),
                        Tail::Assign(target) => {
                            lines.push(format!("{pad}{target} = {};", frag.code))
                        }
                    }
                    lines
                }
            },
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
            unreachable!("if_stmt expects an `if`")
        };
        let cond_frag = self.expr(cond, level);
        let mut lines = cond_frag.prelude;
        lines.push(format!("{}if ({}) {{", indent(level), cond_frag.code));
        self.push_scope();
        lines.extend(self.block_lines(then_block, level + 1, tail));
        self.pop_scope();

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
                    self.push_scope();
                    lines.extend(self.block_lines(block, depth + 1, tail));
                    self.pop_scope();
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
                            lines.push(format!("{pad}}} else if ({}) {{", cond_frag.code));
                        } else {
                            // Statements cannot sit between `else` and `if`;
                            // open an else block and nest the `if` in it.
                            lines.push(format!("{pad}}} else {{"));
                            lines.extend(cond_frag.prelude);
                            depth += 1;
                            closes.push(depth);
                            lines.push(format!("{}if ({}) {{", indent(depth), cond_frag.code));
                        }
                        self.push_scope();
                        lines.extend(self.block_lines(then_block, depth + 1, tail));
                        self.pop_scope();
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
        let simple = !arms.is_empty()
            && arms
                .iter()
                .all(|arm| arm.guard.is_none() && arm.pattern.is_simple_arm());
        if simple {
            let mut lines = scrutinee_frag.prelude;
            lines.push(format!("{pad}const {binding} = {};", scrutinee_frag.code));
            let mut opened = false;
            for (index, arm) in arms.iter().enumerate() {
                let last = index + 1 == arms.len();
                let irrefutable =
                    matches!(arm.pattern, IrPattern::Binding { .. } | IrPattern::Wildcard);
                let with_test = matches!(arm.pattern, IrPattern::Variant { .. }) && !last;
                let direct = !with_test && !opened;
                let body_level;
                if with_test {
                    let IrPattern::Variant { variant, .. } = &arm.pattern else {
                        unreachable!("only a variant arm carries a tag test")
                    };
                    let test = format!("{binding}.tag === {}", quote(variant));
                    if opened {
                        lines.push(format!("{pad}}} else if ({test}) {{"));
                    } else {
                        lines.push(format!("{pad}if ({test}) {{"));
                        opened = true;
                    }
                    body_level = level + 1;
                } else if opened {
                    lines.push(format!("{pad}}} else {{"));
                    body_level = level + 1;
                } else {
                    lines.push(format!("{pad}{{"));
                    body_level = level + 1;
                }
                self.push_scope();
                let saved_vars = self.vars.clone();
                self.declare_pattern(&arm.pattern);
                let pattern_names = self
                    .scopes
                    .last()
                    .expect("a pattern needs an enclosing scope")
                    .clone();
                let mut inner = self.block_lines(&arm.body, body_level, tail);
                match &arm.pattern {
                    IrPattern::Variant { args, .. } => {
                        for arg_index in (0..args.len()).rev() {
                            inner = self.pattern_block(
                                &args[arg_index],
                                &format!("{binding}.values[{arg_index}]"),
                                body_level,
                                &pattern_names,
                                inner,
                            );
                        }
                    }
                    IrPattern::Binding { .. } | IrPattern::Wildcard => {
                        inner = self.pattern_block(
                            &arm.pattern,
                            &binding,
                            body_level,
                            &pattern_names,
                            inner,
                        );
                    }
                    IrPattern::Struct { .. } | IrPattern::Literal { .. } => {
                        unreachable!("a simple match arm cannot be a struct or literal")
                    }
                }
                lines.extend(inner);
                if direct {
                    lines.push(format!("{pad}}}"));
                }
                self.vars = saved_vars;
                self.pop_scope();
                if irrefutable && !last {
                    break;
                }
            }
            if opened {
                lines.push(format!("{pad}}}"));
            }
            return lines;
        }
        let done = self.temp("matched");
        let mut lines = scrutinee_frag.prelude;
        lines.push(format!("{pad}const {binding} = {};", scrutinee_frag.code));
        // Arms are tried in order behind a "matched" flag. A `switch` cannot
        // express this: a guard-false arm would fall through into a case with
        // a different tag and run the wrong body.
        lines.push(format!("{pad}let {done} = false;"));
        let needs_done = !matches!(tail, Tail::Return);

        for arm in arms {
            let depth = pattern_depth(&arm.pattern);
            let guard_level = level + 1 + usize::from(arm.guard.is_some());
            let body_level = guard_level + depth;
            self.push_scope();
            let saved_vars = self.vars.clone();
            // Register every binding before the guard and body so their reads
            // resolve to the same (possibly renamed) declarations. Snapshot the
            // declared spellings before the body can shadow a binding with a
            // `let` of the same source name.
            self.declare_pattern(&arm.pattern);
            let pattern_names = self
                .scopes
                .last()
                .expect("a pattern needs an enclosing scope")
                .clone();
            // Resolve the guard before generating the arm body: a body `let`
            // with the same source name shadows the pattern binding in the
            // scope map even though it is declared inside the guarded block.
            let guard_frag = arm
                .guard
                .as_ref()
                .map(|guard| self.expr(guard, guard_level - 1));
            let mut core = self.block_lines(&arm.body, body_level, tail);
            if needs_done {
                core.push(format!("{}{done} = true;", indent(body_level)));
            }
            if let Some(frag) = guard_frag {
                let mut wrapped = frag.prelude;
                wrapped.push(format!("{}if ({}) {{", indent(guard_level), frag.code));
                wrapped.extend(core);
                wrapped.push(format!("{}}}", indent(guard_level)));
                core = wrapped;
            }
            let mut inner = core;
            match &arm.pattern {
                IrPattern::Variant { args, .. } => {
                    for index in (0..args.len()).rev() {
                        inner = self.pattern_block(
                            &args[index],
                            &format!("{binding}.values[{index}]"),
                            level + 1,
                            &pattern_names,
                            inner,
                        );
                    }
                }
                IrPattern::Struct { .. } => {
                    inner = self.pattern_block(
                        &arm.pattern,
                        &binding,
                        level + 1,
                        &pattern_names,
                        inner,
                    );
                }
                IrPattern::Binding { .. } | IrPattern::Wildcard | IrPattern::Literal { .. } => {}
            }
            let condition = match &arm.pattern {
                IrPattern::Variant { variant, .. } => {
                    format!("!{done} && {binding}.tag === {}", quote(variant))
                }
                IrPattern::Literal { value: lit, ty } => {
                    let lit_code = self.expr(lit, level).code;
                    let equal = if matches!(
                        ty,
                        Ty::Bool
                            | Ty::Int
                            | Ty::Fixed(_)
                            | Ty::DecimalFixed { .. }
                            | Ty::JsonNumber
                            | Ty::Str
                            | Ty::Text(_)
                    ) {
                        format!("{binding} === {lit_code}")
                    } else {
                        format!("lt.eq({binding}, {lit_code})")
                    };
                    format!("!{done} && {equal}")
                }
                _ => format!("!{done}"),
            };
            lines.push(format!("{pad}if ({condition}) {{"));
            if let IrPattern::Binding { name, ty } = &arm.pattern {
                self.vars.insert(name.clone(), ty.clone());
                let declared = pattern_names
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| camel(name));
                lines.push(format!(
                    "{}const {}: {} = {binding};",
                    indent(level + 1),
                    declared,
                    self.type_ref(ty)
                ));
            }
            lines.extend(inner);
            lines.push(format!("{pad}}}"));
            self.vars = saved_vars;
            self.pop_scope();
        }

        lines.push(format!("{pad}if (!{done}) {{"));
        // A usage example is its own program and has no runtime import for
        // this, so it throws natively; a package routes through the runtime so a
        // user type named `Error` cannot shadow it.
        let boom = if self.usage_mode {
            "throw new Error(\"unreachable\");"
        } else {
            "lt.unreachable();"
        };
        lines.push(format!("{}{boom}", indent(level + 1)));
        lines.push(format!("{pad}}}"));
        if matches!(tail, Tail::Return) {
            lines.push(format!("{pad}{boom}"));
        }
        lines
    }

    /// Lines that run `core` when `pattern` matches, and do nothing (so the
    /// enclosing `switch` falls through) otherwise.
    fn pattern_block(
        &mut self,
        pattern: &IrPattern,
        value: &str,
        level: usize,
        pattern_names: &std::collections::BTreeMap<String, String>,
        core: Vec<String>,
    ) -> Vec<String> {
        let pad = indent(level);
        match pattern {
            IrPattern::Wildcard => core,
            IrPattern::Binding { name, ty } => {
                self.vars.insert(name.clone(), ty.clone());
                let declared = pattern_names
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| camel(name));
                let mut lines = vec![format!(
                    "{pad}const {}: {} = {value};",
                    declared,
                    self.type_ref(ty)
                )];
                lines.extend(core);
                lines
            }
            IrPattern::Struct { fields, .. } => {
                let mut inner = core;
                for (name, _, pattern) in fields.iter().rev() {
                    inner = self.pattern_block(
                        pattern,
                        &format!("{value}.{}", field_name(name)),
                        level,
                        pattern_names,
                        inner,
                    );
                }
                inner
            }
            IrPattern::Variant { variant, args, .. } => {
                let mut lines = vec![format!("{pad}if ({value}.tag === {}) {{", quote(variant))];
                let mut inner = core;
                for index in (0..args.len()).rev() {
                    inner = self.pattern_block(
                        &args[index],
                        &format!("{value}.values[{index}]"),
                        level + 1,
                        pattern_names,
                        inner,
                    );
                }
                lines.extend(inner);
                lines.push(format!("{pad}}}"));
                lines
            }
            IrPattern::Literal { value: lit, ty } => {
                let lit_code = self.expr(lit, level).code;
                let equal = if matches!(
                    ty,
                    Ty::Bool
                        | Ty::Int
                        | Ty::Fixed(_)
                        | Ty::DecimalFixed { .. }
                        | Ty::JsonNumber
                        | Ty::Str
                        | Ty::Text(_)
                ) {
                    format!("{value} === {lit_code}")
                } else {
                    format!("lt.eq({value}, {lit_code})")
                };
                let mut lines = vec![format!("{pad}if ({equal}) {{")];
                lines.extend(core);
                lines.push(format!("{pad}}}"));
                lines
            }
        }
    }

    // ----------------------------------------------------------- expressions

    fn expr(&mut self, expr: &IrExpr, level: usize) -> Frag {
        match expr {
            IrExpr::Int(value) => Frag {
                prelude: Vec::new(),
                code: format!("{value}n"),
            },
            IrExpr::FixedInt { ty, bits } => Frag {
                prelude: Vec::new(),
                code: ts_fixed_literal(*ty, *bits),
            },
            IrExpr::Decimal(value) => Frag {
                prelude: Vec::new(),
                code: format!("new lt.Decimal({}n, {})", value.coef, value.scale),
            },
            IrExpr::DecimalFixed { value, .. } => Frag {
                prelude: Vec::new(),
                code: format!("({}n)", value.coef),
            },
            IrExpr::WrapFnPtr { value, .. } => self.expr(value, level),
            IrExpr::FnRef { module, name, .. } => {
                let callee = self.value_target(*module, name);
                let code = if *module == self.module.id && !self.tests_mode {
                    callee
                } else {
                    self.use_module(*module);
                    format!("{}.{callee}", self.module_qualifier(*module))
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
                    "new Uint8Array()".to_string()
                } else {
                    format!(
                        "new Uint8Array([{}])",
                        value
                            .iter()
                            .map(|byte| byte.to_string())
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
                let exported = self.binding_exported(*module, name);
                let rendered = self.value_name(*module, name, exported, false);
                let code = if *module == self.module.id && !self.tests_mode {
                    rendered
                } else {
                    self.use_module(*module);
                    format!("{}.{}", self.module_qualifier(*module), rendered)
                };
                let code = self.copy_value(ty, &code);
                Frag {
                    prelude: Vec::new(),
                    code,
                }
            }
            IrExpr::List { items, ty } => {
                let is_array = matches!(ty, Ty::Array(_, _));
                let mut prelude = Vec::new();
                let rendered: Vec<String> = items
                    .iter()
                    .map(|item| {
                        let frag = self.expr(item, level);
                        prelude.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                let code = if is_array {
                    format!("[{}]", rendered.join(", "))
                } else {
                    format!("lt.list([{}])", rendered.join(", "))
                };
                Frag { prelude, code }
            }
            IrExpr::Lambda { params, ret, body } => {
                self.push_scope();
                let mut rendered: Vec<String> = Vec::new();
                for param in params {
                    let name = self.declare(&param.name);
                    let ty = self.type_ref(&param.ty);
                    self.vars.insert(param.name.clone(), param.ty.clone());
                    rendered.push(format!("{name}: {ty}"));
                }
                let ret_ty = self.type_ref(ret);
                let code = match body {
                    IrLambdaBody::Expr(expr) => {
                        let frag = self.expr(expr, level + 1);
                        if frag.prelude.is_empty() {
                            format!("({}): {ret_ty} => {}", rendered.join(", "), frag.code)
                        } else {
                            let mut lines = frag.prelude;
                            lines.push(format!("return {};", frag.code));
                            format!(
                                "({}): {ret_ty} => {{\n{}\n{}}}",
                                rendered.join(", "),
                                lines.join("\n"),
                                indent(level)
                            )
                        }
                    }
                    IrLambdaBody::Block(block) => {
                        let lines = self.block_lines(block, level + 1, &Tail::Return);
                        format!(
                            "({}): {ret_ty} => {{\n{}\n{}}}",
                            rendered.join(", "),
                            lines.join("\n"),
                            indent(level)
                        )
                    }
                };
                self.pop_scope();
                Frag {
                    prelude: Vec::new(),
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
                let ordering = self.type_target(*prelude, "Ordering");
                let module = self.module_qualifier(*prelude);
                Frag {
                    prelude: prelude_lines,
                    code: format!(
                        "lt.ordering(lt.cmp({}, {}), {module}.{ordering})",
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
                    code: format!("({})({})", callee_frag.code, rendered.join(", ")),
                }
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
                let entry_name = self.type_target(*prelude, "Entry");
                let entry = format!(
                    "{}.{entry_name}<{key}, {value}>",
                    self.module_qualifier(*prelude)
                );
                let call = match ty {
                    Ty::Map(k, _) if self.native_key(k) => "lt.nativeMapFrom",
                    _ => "lt.mapFrom",
                };
                Frag {
                    prelude: frag.prelude,
                    code: format!(
                        "{call}<{key}, {value}, {entry}>({}, (entry) => entry.key, (entry) => entry.value)",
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
                    let module = self.module_qualifier(*prelude);
                    format!("lt.jsonParse({}, {module}.{value})", rendered.join(", "))
                } else if *pretty {
                    format!("lt.jsonPretty({}, {})", rendered[0], rendered[1])
                } else {
                    format!("lt.jsonStringify({})", rendered.join(", "))
                };
                Frag {
                    prelude: prelude_lines,
                    code,
                }
            }
            IrExpr::DictLit { entries, ty } => {
                let value = match ty {
                    Ty::Dict(value) => self.type_ref(value),
                    _ => "unknown".to_string(),
                };
                let mut prelude = Vec::new();
                let rendered: Vec<String> = entries
                    .iter()
                    .map(|(key, value)| {
                        let key_frag = self.expr(key, level);
                        prelude.extend(key_frag.prelude);
                        let value_frag = self.expr(value, level);
                        prelude.extend(value_frag.prelude);
                        format!("[{} as const, {}] as const", key_frag.code, value_frag.code)
                    })
                    .collect();
                Frag {
                    prelude,
                    code: format!("lt.dictOf<{value}>([{}])", rendered.join(", ")),
                }
            }
            IrExpr::EmptyCollection { ty } => {
                let code = match ty {
                    Ty::Bytes => "lt.bytesEmpty()".to_string(),
                    Ty::List(_) => "lt.list<unknown>([])".to_string(),
                    Ty::Dict(_) => "lt.dictEmpty()".to_string(),
                    Ty::Map(key, value) => {
                        let key_ref = self.type_ref(key);
                        let value_ref = self.type_ref(value);
                        if self.native_key(key) {
                            format!("lt.mapEmpty<{key_ref}, {value_ref}>()")
                        } else {
                            format!("lt.LMap.empty<{key_ref}, {value_ref}>()")
                        }
                    }
                    Ty::Set(inner) => {
                        let inner_ref = self.type_ref(inner);
                        if self.native_key(inner) {
                            format!("lt.setEmpty<{inner_ref}>()")
                        } else {
                            format!("new lt.LSet<{inner_ref}>([])")
                        }
                    }
                    _ => "lt.list<unknown>([])".to_string(),
                };
                Frag {
                    prelude: Vec::new(),
                    code,
                }
            }
            IrExpr::Field { base, name, ty: _ } => {
                let frag = self.expr(base, level);
                let code = format!("{}.{}", frag.code, field_name(name));
                Frag {
                    prelude: frag.prelude,
                    code,
                }
            }
            IrExpr::Upcast {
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
                ..
            } => {
                let class_ref = self.struct_ref(*module, strukt);
                let mut prelude = Vec::new();
                let fields: Vec<String> = args
                    .iter()
                    .map(|(name, value)| {
                        let frag = self.expr(value, level);
                        prelude.extend(frag.prelude);
                        format!("{}: {}", field_name(name), frag.code)
                    })
                    .collect();
                Frag {
                    prelude,
                    code: format!("new {class_ref}({{ {} }})", fields.join(", ")),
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
                let module = if self.usage_mode { "contract" } else { "lt" };
                let code = match target {
                    VariantRef::Option => {
                        if variant == "Some" {
                            format!("{module}.Some({})", rendered.join(", "))
                        } else {
                            format!("{module}.None()")
                        }
                    }
                    VariantRef::Result => {
                        if variant == "Ok" {
                            format!("{module}.Ok({})", rendered.join(", "))
                        } else {
                            format!("{module}.Err({})", rendered.join(", "))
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
                module,
                name,
                args,
                ty: _,
                impl_name,
                ..
            } => {
                let callee = self.function_call_target(*module, name, args);
                let mut prelude = Vec::new();
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        let frag = self.expr(arg, level);
                        prelude.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                let code = if let Some(impl_name) = impl_name {
                    format!("{NATIVE_IMPL_ALIAS}.{impl_name}({})", rendered.join(", "))
                } else {
                    let target = if *module == self.module.id && !self.tests_mode {
                        callee
                    } else {
                        self.use_module(*module);
                        format!("{}.{}", self.module_qualifier(*module), callee)
                    };
                    format!("{target}({})", rendered.join(", "))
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
                let code = self.builtin(*kind, &recv.code, recv_ty, &rendered, ty);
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
                    prelude.push(format!("{pad}const {hay} = {};", rendered[0]));
                    prelude.push(format!("{pad}const {needle} = {};", rendered[1]));
                    let cond = match &hay_ty {
                        Ty::Text(_) => format!("lt.utf8Contains({hay}, {needle})"),
                        Ty::List(_) => format!("lt.listContains({hay}, {needle})"),
                        Ty::Set(_) => format!("lt.setContains({hay}, {needle})"),
                        Ty::Map(_, _) => format!("lt.mapContainsKey({hay}, {needle})"),
                        Ty::Dict(_) => format!("lt.dictContainsKey({hay}, {needle})"),
                        _ => "false".to_string(),
                    };
                    return Frag {
                        prelude,
                        code: format!("lt.expectContains({cond}, {needle})"),
                    };
                }
                let function = match name.as_str() {
                    "eq" | "equal" => "expectEqual",
                    "not_equal" => "expectNotEqual",
                    "true" => "expectTrue",
                    "false" => "expectFalse",
                    "some" => "expectSome",
                    "none" => "expectNone",
                    "ok" => "expectOk",
                    "err" => "expectErr",
                    other => other,
                };
                Frag {
                    prelude,
                    code: format!("lt.{function}({})", rendered.join(", ")),
                }
            }
            IrExpr::Print { value } => {
                let frag = self.expr(value, level);
                let ty = self.expr_ty(value);
                let code = match ty.as_ref() {
                    Some(ty) if self.has_to_string(ty) => {
                        format!("lt.consoleLog(lt.strOf({}))", frag.code)
                    }
                    _ => format!("lt.print({})", self.disp_code(ty.as_ref(), &frag.code)),
                };
                Frag {
                    prelude: frag.prelude,
                    code,
                }
            }
            IrExpr::ToStr { value, .. } => {
                let frag = self.expr(value, level);
                let ty = self.expr_ty(value);
                let code = self.disp_code(ty.as_ref(), &frag.code);
                Frag {
                    prelude: frag.prelude,
                    code,
                }
            }
            IrExpr::Template { parts, exprs, .. } => {
                let mut prelude = Vec::new();
                let mut code = quote(parts.first().map(String::as_str).unwrap_or(""));
                for (index, inner) in exprs.iter().enumerate() {
                    let frag = self.expr(inner, level);
                    prelude.extend(frag.prelude);
                    let inner_ty = self.expr_ty(inner);
                    let shown = self.disp_code(inner_ty.as_ref(), &frag.code);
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
                value, source_ty, ..
            } => {
                let frag = self.expr(value, level);
                let mut prelude = frag.prelude;
                let temp = self.temp("try");
                let pad = indent(level);
                let error_tag = match source_ty {
                    Ty::Option(_) => "none",
                    _ => "err",
                };
                prelude.push(format!("{pad}const {temp} = {};", frag.code));
                if error_tag == "err" {
                    let runtime = if self.usage_mode { "contract" } else { "lt" };
                    prelude.push(format!(
                        "{pad}if ({temp}.tag === \"err\") return {runtime}.Err({temp}.values[0] as any);"
                    ));
                } else {
                    prelude.push(format!(
                        "{pad}if ({temp}.tag === {}) return {temp};",
                        quote(error_tag)
                    ));
                }
                Frag {
                    prelude,
                    code: format!("{temp}.values[0]"),
                }
            }
            IrExpr::If { ty, .. } => {
                let target = self.temp("if");
                let pad = indent(level);
                // The arm chain ends in a throw, so tsc cannot prove the
                // assignment; the definite-assignment assertion states it.
                let mut prelude = vec![format!("{pad}let {target}!: {};", self.type_ref(ty))];
                prelude.extend(self.if_stmt(expr, level, &Tail::Assign(target.clone())));
                Frag {
                    prelude,
                    code: target,
                }
            }
            IrExpr::Match { ty, .. } => {
                let target = self.temp("match");
                let pad = indent(level);
                let mut prelude = vec![format!("{pad}let {target}!: {};", self.type_ref(ty))];
                prelude.extend(self.match_stmt(expr, level, &Tail::Assign(target.clone())));
                Frag {
                    prelude,
                    code: target,
                }
            }
            IrExpr::Bin { op, lhs, rhs, ty } => {
                // Comparisons report a Bool result; the numeric/string rules
                // depend on the operand type instead.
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
                        prelude.push(format!("{pad}let {temp} = false;"));
                        prelude.push(format!("{pad}if ({}) {{", left.code));
                    } else {
                        prelude.push(format!("{pad}let {temp} = {};", left.code));
                        prelude.push(format!("{pad}if (!{temp}) {{"));
                    }
                    prelude.extend(right.prelude);
                    prelude.push(format!("{inner}{temp} = {};", right.code));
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
                let code = self.binary(*op, &left.code, &right.code, ty, operand_ty.as_ref());
                Frag { prelude, code }
            }
            IrExpr::Un { op, value, ty } => {
                // A negative Int literal is folded at compile time, so it needs
                // no runtime helper.
                if matches!(op, UnOp::Neg) && matches!(ty, Ty::Int) {
                    if let IrExpr::Int(literal) = value.as_ref() {
                        return Frag {
                            prelude: Vec::new(),
                            code: format!("{}n", literal.wrapping_neg()),
                        };
                    }
                }
                let frag = self.expr(value, level);
                let code = match (op, ty) {
                    (UnOp::Not, _) => format!("!({})", frag.code),
                    (UnOp::Neg, Ty::Int) => format!("lt.ineg({})", frag.code),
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
                    format!("lt.{function}({left}, {right})")
                } else {
                    format!("({left} {symbol} {right})")
                }
            }
            // A scalar compares natively: exact Int/Bool/Str equality matches
            // LT. A string order
            // still needs `order`, which compares code points instead of UTF-16
            // code units, and a record compares structurally.
            // A `boolean` cast keeps TypeScript from rejecting a literal
            // comparison such as `true === false` as having no overlap.
            BinOp::Eq if matches!(operand, Some(Ty::Bool)) => {
                format!("((({left}) as boolean) === (({right}) as boolean))")
            }
            BinOp::Ne if matches!(operand, Some(Ty::Bool)) => {
                format!("((({left}) as boolean) !== (({right}) as boolean))")
            }
            BinOp::Eq
                if matches!(
                    operand,
                    Some(
                        Ty::Int
                            | Ty::Fixed(_)
                            | Ty::DecimalFixed { .. }
                            | Ty::Str
                            | Ty::Text(_)
                            | Ty::JsonNumber
                    )
                ) =>
            {
                format!("({left} === {right})")
            }
            BinOp::Ne
                if matches!(
                    operand,
                    Some(
                        Ty::Int
                            | Ty::Fixed(_)
                            | Ty::DecimalFixed { .. }
                            | Ty::Str
                            | Ty::Text(_)
                            | Ty::JsonNumber
                    )
                ) =>
            {
                format!("({left} !== {right})")
            }
            BinOp::Eq => format!("lt.eq({left}, {right})"),
            BinOp::Ne => format!("!lt.eq({left}, {right})"),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
                if matches!(
                    operand,
                    Some(Ty::Int | Ty::Fixed(_) | Ty::DecimalFixed { .. })
                ) =>
            {
                let symbol = match op {
                    BinOp::Lt => "<",
                    BinOp::Le => "<=",
                    BinOp::Gt => ">",
                    _ => ">=",
                };
                format!("({left} {symbol} {right})")
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let symbol = match op {
                    BinOp::Lt => "<",
                    BinOp::Le => "<=",
                    BinOp::Gt => ">",
                    _ => ">=",
                };
                if matches!(
                    operand,
                    Some(Ty::Int | Ty::Bool | Ty::Str | Ty::Text(_) | Ty::Bytes)
                ) {
                    format!("(lt.order({left}, {right}) {symbol} 0)")
                } else {
                    format!("(lt.cmp({left}, {right}) {symbol} 0)")
                }
            }
            BinOp::And => format!("({left} && {right})"),
            BinOp::Or => format!("({left} || {right})"),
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
        let utf8_receiver = matches!(recv_ty, Ty::Text(_));
        let text_kind = text_kind_name_from_ty(recv_ty);
        match kind {
            Builtin::FixedAdd(k) => {
                format!("lt.{}", ts_fixed_bin("fixedAdd", k, recv, &args.join(", ")))
            }
            Builtin::FixedSub(k) => {
                format!("lt.{}", ts_fixed_bin("fixedSub", k, recv, &args.join(", ")))
            }
            Builtin::FixedMul(k) => {
                format!("lt.{}", ts_fixed_bin("fixedMul", k, recv, &args.join(", ")))
            }
            Builtin::FixedDiv(k) => {
                format!("lt.{}", ts_fixed_bin("fixedDiv", k, recv, &args.join(", ")))
            }
            Builtin::FixedRem(k) => {
                format!("lt.{}", ts_fixed_bin("fixedRem", k, recv, &args.join(", ")))
            }
            Builtin::FixedNeg(k) => format!("lt.{}", ts_fixed_un("fixedNeg", k, recv)),
            Builtin::FixedBitAnd(k) => format!(
                "lt.{}",
                ts_fixed_bin("fixedBitAnd", k, recv, &args.join(", "))
            ),
            Builtin::FixedBitOr(k) => format!(
                "lt.{}",
                ts_fixed_bin("fixedBitOr", k, recv, &args.join(", "))
            ),
            Builtin::FixedBitXor(k) => format!(
                "lt.{}",
                ts_fixed_bin("fixedBitXor", k, recv, &args.join(", "))
            ),
            Builtin::FixedBitNot(k) => format!("lt.{}", ts_fixed_un("fixedBitNot", k, recv)),
            Builtin::FixedShl(k) => {
                format!("lt.{}", ts_fixed_bin("fixedShl", k, recv, &args.join(", ")))
            }
            Builtin::FixedShr(k) => {
                format!("lt.{}", ts_fixed_bin("fixedShr", k, recv, &args.join(", ")))
            }
            Builtin::FixedTo { from, to } => format!(
                "lt.{}({recv}, {}, {}, {}, {})",
                ts_to_name("fixedTo", from, to),
                from.bits(),
                from.signed(),
                to.bits(),
                to.signed()
            ),
            Builtin::FixedTryTo { from, to } => format!(
                "lt.{}({recv}, {}, {}, {}, {})",
                ts_to_name("fixedTryTo", from, to),
                from.bits(),
                from.signed(),
                to.bits(),
                to.signed()
            ),
            Builtin::BytesGetEndian {
                bits,
                signed,
                little,
            } => {
                let target = fixed_int_for(bits, signed).unwrap_or(FixedInt::U8);
                let suffix = if target.bits() <= 32 { "Small" } else { "Big" };
                format!(
                    "lt.bytesGetEndian{suffix}({recv}, {}, {}, {}, {little})",
                    args.first().cloned().unwrap_or_default(),
                    bits,
                    signed
                )
            }
            Builtin::BytesPutEndian {
                bits,
                signed,
                little,
            } => format!(
                "lt.bytesPutEndian({recv}, {}, {}, {}, {}, {little})",
                args.first().cloned().unwrap_or_default(),
                args.get(1).cloned().unwrap_or_default(),
                bits,
                signed
            ),
            Builtin::BytesFromStr => format!("lt.bytesFromStr({recv})"),
            Builtin::BytesToStr => format!("lt.bytesToStr({recv})"),
            Builtin::BytesLen => format!("lt.bytesLen({recv})"),
            Builtin::BytesGet => format!("lt.bytesGet({recv}, {})", args.join(", ")),
            Builtin::BytesSlice => format!("lt.bytesSlice({recv}, {})", args.join(", ")),
            Builtin::BytesConcat => format!("lt.bytesConcat({recv}, {})", args.join(", ")),
            Builtin::TextLen => format!("lt.textLen(\"{text_kind}\", {recv})"),
            Builtin::TextSlice => {
                format!("lt.textSlice(\"{text_kind}\", {recv}, {})", args.join(", "))
            }
            Builtin::TextGet => format!("lt.textGet(\"{text_kind}\", {recv}, {})", args.join(", ")),
            Builtin::TextChars => format!("lt.textChars(\"{text_kind}\", {recv})"),
            Builtin::TextIndex => {
                format!("lt.textIndex(\"{text_kind}\", {recv}, {})", args.join(", "))
            }
            Builtin::TextConvert { from, to } => format!(
                "lt.textConvert(\"{}\", \"{}\", {recv})",
                text_kind_name(from),
                text_kind_name(to)
            ),
            Builtin::TextToBytes {
                from,
                endian,
                optional,
            } => {
                let function = if optional {
                    "textToBytesOption"
                } else {
                    "textToBytes"
                };
                format!(
                    "lt.{function}(\"{}\", \"{}\", {recv})",
                    text_kind_name(from),
                    endian_name(endian)
                )
            }
            Builtin::BytesToText { to, endian } => format!(
                "lt.bytesToText(\"{}\", \"{}\", {recv})",
                text_kind_name(to),
                endian_name(endian)
            ),
            Builtin::LegacyStrToUtf8 | Builtin::Utf8ToLegacyStr => format!("({recv})"),
            Builtin::StrLen => {
                if utf8_receiver {
                    format!("lt.utf8Len({recv})")
                } else {
                    format!("lt.strLen({recv})")
                }
            }
            Builtin::StrChar => {
                if utf8_receiver {
                    format!("lt.textIndex(\"utf8\", {recv}, {})", args.join(", "))
                } else {
                    format!("lt.strChar({recv}, {})", args.join(", "))
                }
            }
            Builtin::SetItems => format!("lt.setItems({recv})"),
            Builtin::StrTrim => {
                if utf8_receiver {
                    format!("lt.utf8Trim({recv})")
                } else {
                    format!("{recv}.trim()")
                }
            }
            Builtin::StrTrimIndent => {
                if utf8_receiver {
                    format!("lt.utf8TrimIndent({recv})")
                } else {
                    format!("lt.strTrimIndent({recv})")
                }
            }
            Builtin::StrLower => {
                if utf8_receiver {
                    format!("lt.utf8Lower({recv})")
                } else {
                    format!("{recv}.toLowerCase()")
                }
            }
            Builtin::StrUpper => {
                if utf8_receiver {
                    format!("lt.utf8Upper({recv})")
                } else {
                    format!("{recv}.toUpperCase()")
                }
            }
            Builtin::StrSplit => {
                if utf8_receiver {
                    format!("lt.utf8Split({recv}, {})", args.join(", "))
                } else {
                    format!("lt.strSplit({recv}, {})", args.join(", "))
                }
            }
            Builtin::StrStartsWith => {
                if utf8_receiver {
                    format!("lt.utf8StartsWith({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.startsWith({})", args.join(", "))
                }
            }
            Builtin::StrEndsWith => {
                if utf8_receiver {
                    format!("lt.utf8EndsWith({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.endsWith({})", args.join(", "))
                }
            }
            Builtin::StrContains => {
                if utf8_receiver {
                    format!("lt.utf8Contains({recv}, {})", args.join(", "))
                } else {
                    format!("{recv}.includes({})", args.join(", "))
                }
            }
            Builtin::StrReplace => {
                if utf8_receiver {
                    format!("lt.utf8Replace({recv}, {})", args.join(", "))
                } else {
                    format!("lt.strReplace({recv}, {})", args.join(", "))
                }
            }
            Builtin::StrSlice => {
                if utf8_receiver {
                    format!("lt.utf8Slice({recv}, {})", args.join(", "))
                } else {
                    format!("lt.strSlice({recv}, {})", args.join(", "))
                }
            }
            Builtin::StrChars => {
                if utf8_receiver {
                    format!("lt.utf8Chars({recv})")
                } else {
                    format!("lt.strChars({recv})")
                }
            }
            Builtin::StrParseInt => {
                if utf8_receiver {
                    format!("lt.utf8ParseInt({recv})")
                } else {
                    format!("lt.strParseInt({recv})")
                }
            }
            Builtin::StrParseDecimal => {
                if let Ty::Option(inner) = result_ty {
                    if let Ty::DecimalFixed { scale, width } = inner.as_ref() {
                        return format!("lt.decimalFixedParse({recv}, {scale}, {})", width.bits());
                    }
                }
                format!("lt.decimalParse({recv})")
            }
            Builtin::StrParseBool => format!("lt.utf8ParseBool({recv})"),
            Builtin::StrParseFixed(kind) => format!(
                "lt.utf8ParseFixed({recv}, {}, {})",
                kind.bits(),
                kind.signed()
            ),
            Builtin::HexEncode => format!("lt.hexEncode({recv})"),
            Builtin::HexDecode => format!("lt.hexDecode({recv})"),
            Builtin::Base64Encode => format!("lt.base64Encode({recv})"),
            Builtin::Base64Decode => format!("lt.base64Decode({recv})"),
            Builtin::StrByteLen => format!("lt.utf8ByteLen({recv})"),
            Builtin::StrUtf16Len => format!("lt.utf8Utf16Len({recv})"),
            Builtin::StrFind => format!("lt.utf8Find({recv}, {})", args.join(", ")),
            Builtin::StrLines => format!("lt.utf8Lines({recv})"),
            Builtin::StrRepeat => format!("lt.utf8Repeat({recv}, {})", args.join(", ")),
            Builtin::FixedAbs(k) => format!("lt.{}", ts_fixed_un("fixedAbs", k, recv)),
            Builtin::IntAdd => format!("lt.intAdd({recv}, {})", args.join(", ")),
            Builtin::IntSub => format!("lt.intSub({recv}, {})", args.join(", ")),
            Builtin::IntMul => format!("lt.intMul({recv}, {})", args.join(", ")),
            Builtin::IntDiv => format!("lt.intDiv({recv}, {})", args.join(", ")),
            Builtin::IntRem => format!("lt.intRem({recv}, {})", args.join(", ")),
            Builtin::IntNeg => format!("lt.intNeg({recv})"),
            Builtin::DecimalFromInt => format!("lt.decimalFromInt({recv})"),
            Builtin::DecimalToInt => format!("lt.decimalToInt({recv})"),
            Builtin::DecimalScale => format!("lt.decimalScale({recv})"),
            Builtin::DecimalAdd => format!("lt.decimalAdd({recv}, {})", args.join(", ")),
            Builtin::DecimalSub => format!("lt.decimalSub({recv}, {})", args.join(", ")),
            Builtin::DecimalMul => format!("lt.decimalMul({recv}, {})", args.join(", ")),
            Builtin::DecimalDiv => format!("lt.decimalDiv({recv}, {})", args.join(", ")),
            Builtin::DecimalRem => format!("lt.decimalRem({recv}, {})", args.join(", ")),
            Builtin::DecimalNeg => format!("lt.decimalNeg({recv})"),
            Builtin::DecimalAbs => format!("lt.decimalAbs({recv})"),
            Builtin::DecimalRound => format!("lt.decimalRound({recv}, {})", args.join(", ")),
            Builtin::DecimalAddRound => {
                format!("lt.decimalAddRound({recv}, {})", args.join(", "))
            }
            Builtin::DecimalSubRound => {
                format!("lt.decimalSubRound({recv}, {})", args.join(", "))
            }
            Builtin::DecimalMulRound => {
                format!("lt.decimalMulRound({recv}, {})", args.join(", "))
            }
            Builtin::DecimalDivRound => {
                format!("lt.decimalDivRound({recv}, {})", args.join(", "))
            }
            Builtin::DecimalFixedFromInt { scale, width, .. } => format!(
                "lt.decimalFixedFromInt(lt.bigIntOf({recv}), {scale}, {})",
                width.bits()
            ),
            Builtin::DecimalFixedFromJsonNumber { scale, width } => format!(
                "lt.decimalFixedParse(lt.strOf({recv}), {scale}, {})",
                width.bits()
            ),
            Builtin::DecimalFixedAdd { width, .. } => format!(
                "lt.decimalFixedAdd({recv}, {}, {})",
                args.first().cloned().unwrap_or_default(),
                width.bits()
            ),
            Builtin::DecimalFixedSub { width, .. } => format!(
                "lt.decimalFixedSub({recv}, {}, {})",
                args.first().cloned().unwrap_or_default(),
                width.bits()
            ),
            Builtin::DecimalFixedMul { width, .. } => format!(
                "lt.decimalFixedMul({recv}, {}, {})",
                args.first().cloned().unwrap_or_default(),
                width.bits()
            ),
            Builtin::DecimalFixedDiv { scale, width } => format!(
                "lt.decimalFixedDiv({recv}, {}, {scale}, {})",
                args.first().cloned().unwrap_or_default(),
                width.bits()
            ),
            Builtin::DecimalFixedRem { width, .. } => format!(
                "lt.decimalFixedRem({recv}, {}, {})",
                args.first().cloned().unwrap_or_default(),
                width.bits()
            ),
            Builtin::DecimalFixedNeg { width, .. } => {
                format!("lt.decimalFixedNeg({recv}, {})", width.bits())
            }
            Builtin::DecimalFixedAbs { width, .. } => {
                format!("lt.decimalFixedAbs({recv}, {})", width.bits())
            }
            Builtin::DecimalFixedRound {
                from_scale,
                to_scale,
                to_width,
                ..
            } => format!(
                "lt.decimalFixedRound({recv}, {from_scale}, {to_scale}, {}, {})",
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
                "lt.decimalFixedAddRound({recv}, {}, {s1}, {s2}, {to_scale}, {}, {})",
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
                "lt.decimalFixedSubRound({recv}, {}, {s1}, {s2}, {to_scale}, {}, {})",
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
                "lt.decimalFixedMulRound({recv}, {}, {s1}, {s2}, {to_scale}, {}, {})",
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
                "lt.decimalFixedDivRound({recv}, {}, {s1}, {s2}, {to_scale}, {}, {})",
                args.first().cloned().unwrap_or_default(),
                to_width.bits(),
                args.get(1).cloned().unwrap_or_default()
            ),
            Builtin::JsonNumber => format!("lt.jsonNumberParse({recv})"),
            Builtin::ListLen => format!("lt.listLen({recv})"),
            Builtin::ArrayLen => format!("lt.intOf({recv}.length)"),
            Builtin::ArrayGet => format!("lt.arrayGet({recv}, {})", args.join(", ")),
            Builtin::ListGet => format!("lt.listGet({recv}, {})", args.join(", ")),
            Builtin::ListPush => format!("lt.listPush({recv}, {})", args.join(", ")),
            Builtin::ListPushMut => format!("lt.listPushMut({recv}, {})", args.join(", ")),
            Builtin::ListPop => format!("lt.listPop({recv})"),
            Builtin::ListMap => format!("lt.listMap({recv}, {})", args.join(", ")),
            Builtin::ListFilter => format!("lt.listFilter({recv}, {})", args.join(", ")),
            Builtin::ListFold => format!("lt.listFold({recv}, {})", args.join(", ")),
            Builtin::ListAny => format!("lt.listAny({recv}, {})", args.join(", ")),
            Builtin::ListAll => format!("lt.listAll({recv}, {})", args.join(", ")),
            Builtin::ListSort => format!("lt.listSort({recv})"),
            Builtin::ListSortBy => format!("lt.listSortBy({recv}, {})", args.join(", ")),
            Builtin::ListEnumerate => {
                let prelude = self.prelude_id();
                self.use_module(prelude);
                let pair = self.type_target(prelude, "Pair");
                let module = self.module_qualifier(prelude);
                format!(
                    "lt.listEnumerate({recv}, (index, value) => new {module}.{pair}({{ first: index, second: value }}))"
                )
            }
            Builtin::ListZip => {
                let prelude = self.prelude_id();
                self.use_module(prelude);
                let pair = self.type_target(prelude, "Pair");
                let module = self.module_qualifier(prelude);
                format!(
                    "lt.listZip({recv}, {}, (first, second) => new {module}.{pair}({{ first: first, second: second }}))",
                    args.join(", ")
                )
            }
            Builtin::MapEntries | Builtin::DictEntries => {
                let prelude = self.prelude_id();
                self.use_module(prelude);
                let pair = self.type_target(prelude, "Pair");
                let call = if matches!(kind, Builtin::MapEntries) {
                    "lt.mapEntries"
                } else {
                    "lt.dictEntries"
                };
                let module = self.module_qualifier(prelude);
                format!(
                    "{call}({recv}, (key, value) => new {module}.{pair}({{ first: key, second: value }}))"
                )
            }
            Builtin::ListReverse => format!("lt.listReverse({recv})"),
            Builtin::ListConcat => format!("lt.listConcat({recv}, {})", args.join(", ")),
            Builtin::ListSlice => format!("lt.listSlice({recv}, {})", args.join(", ")),
            Builtin::ListTake => format!("lt.listTake({recv}, {})", args.join(", ")),
            Builtin::ListDrop => format!("lt.listDrop({recv}, {})", args.join(", ")),
            Builtin::ListFlatMap => format!("lt.listFlatMap({recv}, {})", args.join(", ")),
            Builtin::ListUnique => format!("lt.listUnique({recv})"),
            Builtin::ListMin => format!("lt.listMin({recv})"),
            Builtin::ListMax => format!("lt.listMax({recv})"),
            Builtin::ListContains => format!("lt.listContains({recv}, {})", args.join(", ")),
            Builtin::ListIndexOf => format!("lt.listIndexOf({recv}, {})", args.join(", ")),
            Builtin::ListJoin => format!("lt.listJoin({recv}, {})", args.join(", ")),
            Builtin::SetLen => format!("lt.setLen({recv})"),
            Builtin::SetInsert => format!("lt.setInsert({recv}, {})", args.join(", ")),
            Builtin::SetRemove => format!("lt.setRemove({recv}, {})", args.join(", ")),
            Builtin::SetContains => format!("lt.setContains({recv}, {})", args.join(", ")),
            Builtin::SetUnion => format!("lt.setUnion({recv}, {})", args.join(", ")),
            Builtin::SetIntersect => format!("lt.setIntersect({recv}, {})", args.join(", ")),
            Builtin::SetDifference => format!("lt.setDifference({recv}, {})", args.join(", ")),
            Builtin::SetIsSubset => format!("lt.setIsSubset({recv}, {})", args.join(", ")),
            Builtin::SetIsSuperset => format!("lt.setIsSuperset({recv}, {})", args.join(", ")),
            Builtin::SetSymmetricDifference => {
                format!("lt.setSymmetricDifference({recv}, {})", args.join(", "))
            }
            Builtin::MapLen => format!("lt.mapLen({recv})"),
            Builtin::MapGet => format!("lt.mapGet({recv}, {})", args.join(", ")),
            Builtin::MapInsert => format!("lt.mapInsert({recv}, {})", args.join(", ")),
            Builtin::MapInsertMut => format!("lt.mapInsertMut({recv}, {})", args.join(", ")),
            Builtin::MapRemove => format!("lt.mapRemove({recv}, {})", args.join(", ")),
            Builtin::MapRemoveMut => format!("lt.mapRemoveMut({recv}, {})", args.join(", ")),
            Builtin::MapKeys => format!("lt.mapKeys({recv})"),
            Builtin::MapValues => format!("lt.mapValues({recv})"),
            Builtin::MapContainsKey => format!("lt.mapContainsKey({recv}, {})", args.join(", ")),
            Builtin::DictLen => format!("lt.dictLen({recv})"),
            Builtin::DictGet => format!("lt.dictGet({recv}, {})", args.join(", ")),
            Builtin::DictInsert => format!("lt.dictInsert({recv}, {})", args.join(", ")),
            Builtin::DictInsertMut => format!("lt.dictInsertMut({recv}, {})", args.join(", ")),
            Builtin::DictRemove => format!("lt.dictRemove({recv}, {})", args.join(", ")),
            Builtin::DictRemoveMut => format!("lt.dictRemoveMut({recv}, {})", args.join(", ")),
            Builtin::DictKeys => format!("lt.dictKeys({recv})"),
            Builtin::DictValues => format!("lt.dictValues({recv})"),
            Builtin::DictContainsKey => format!("lt.dictContainsKey({recv}, {})", args.join(", ")),
            Builtin::OptionIsSome => format!("lt.optIsSome({recv})"),
            Builtin::OptionIsNone => format!("lt.optIsNone({recv})"),
            Builtin::OptionUnwrapOr => format!("lt.optUnwrapOr({recv}, {})", args.join(", ")),
            Builtin::OptionMap => format!("lt.optMap({recv}, {})", args.join(", ")),
            Builtin::OptionAndThen => format!("lt.optAndThen({recv}, {})", args.join(", ")),
            Builtin::OptionOkOr => format!("lt.optOkOr({recv}, {})", args.join(", ")),
            Builtin::OptionFilter => format!("lt.optFilter({recv}, {})", args.join(", ")),
            Builtin::OptionOrElse => format!("lt.optOrElse({recv}, {})", args.join(", ")),
            Builtin::ResultIsOk => format!("lt.resIsOk({recv})"),
            Builtin::ResultIsErr => format!("lt.resIsErr({recv})"),
            Builtin::ResultUnwrapOr => format!("lt.resUnwrapOr({recv}, {})", args.join(", ")),
            Builtin::ResultMap => format!("lt.resMap({recv}, {})", args.join(", ")),
            Builtin::ResultMapErr => format!("lt.resMapErr({recv}, {})", args.join(", ")),
            Builtin::ResultAndThen => format!("lt.resAndThen({recv}, {})", args.join(", ")),
            Builtin::ResultOrElse => format!("lt.resOrElse({recv}, {})", args.join(", ")),
            Builtin::ResultUnwrapOrElse => {
                format!("lt.resUnwrapOrElse({recv}, {})", args.join(", "))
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

fn ts_fixed_bin(name: &str, kind: FixedInt, recv: &str, arg: &str) -> String {
    let suffix = if kind.bits() <= 32 { "Small" } else { "Big" };
    format!(
        "{name}{suffix}({}, {}, {recv}, {arg})",
        kind.bits(),
        kind.signed()
    )
}

fn ts_fixed_un(name: &str, kind: FixedInt, recv: &str) -> String {
    let suffix = if kind.bits() <= 32 { "Small" } else { "Big" };
    format!("{name}{suffix}({}, {}, {recv})", kind.bits(), kind.signed())
}

fn ts_to_name(base: &str, from: FixedInt, to: FixedInt) -> String {
    let from_suffix = if from.bits() <= 32 { "Small" } else { "Big" };
    let to_suffix = if to.bits() <= 32 { "Small" } else { "Big" };
    format!("{base}{from_suffix}{to_suffix}")
}

fn ts_fixed_literal(kind: FixedInt, bits: u128) -> String {
    if kind.bits() <= 32 {
        let value = if kind.signed() {
            kind.to_i128(bits) as f64
        } else {
            (bits & kind.mask()) as f64
        };
        format!("{value}")
    } else if kind.signed() {
        let value = kind.to_i128(bits);
        format!("{value}n")
    } else {
        format!("{}n", bits & kind.mask())
    }
}
