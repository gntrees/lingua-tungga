//! Rust emitter.
//!
//! Both `api` and non-`api` declarations use idiomatic Rust: structs/enums
//! with derives, `String`, `Vec`, `BTreeMap`, `BTreeSet`, `Option`, `Result`,
//! and `Rc<dyn Fn>`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use lt_hir::types::substitute;
use lt_hir::{fixed_int_for, DecimalWidth, FixedInt, ModuleId, TextType, Ty, TypeName};
use lt_ir::*;

mod runner;

pub const RUNTIME_CORE: &str = include_str!("../../../runtimes/rs/core.rs");
pub const RUNTIME_ARRAY: &str = include_str!("../../../runtimes/rs/array.rs");
pub const RUNTIME_LIST: &str = include_str!("../../../runtimes/rs/list.rs");
pub const RUNTIME_OPTION: &str = include_str!("../../../runtimes/rs/option.rs");
pub const RUNTIME_RESULT: &str = include_str!("../../../runtimes/rs/result.rs");
pub const RUNTIME_MAP: &str = include_str!("../../../runtimes/rs/map.rs");
pub const RUNTIME_SET: &str = include_str!("../../../runtimes/rs/set.rs");
pub const RUNTIME_BYTES: &str = include_str!("../../../runtimes/rs/bytes.rs");
pub const RUNTIME_UTF8: &str = include_str!("../../../runtimes/rs/utf8.rs");
pub const RUNTIME_DICT: &str = include_str!("../../../runtimes/rs/dict.rs");
pub const RUNTIME_DECIMAL: &str = include_str!("../../../runtimes/rs/decimal.rs");
pub const RUNTIME_JSON_NUMBER: &str = include_str!("../../../runtimes/rs/json_number.rs");
pub const RUNTIME_FIXED: &str = include_str!("../../../runtimes/rs/fixed.rs");

#[derive(Debug, Clone)]
pub struct EmittedFile {
    pub path: PathBuf,
    pub contents: String,
}

pub fn emit_package(program: &IrProgram) -> Vec<EmittedFile> {
    emit_package_with(program, false)
}

pub fn emit_package_with_tests(program: &IrProgram) -> Vec<EmittedFile> {
    emit_package_with(program, true)
}

fn emit_package_with(program: &IrProgram, with_tests: bool) -> Vec<EmittedFile> {
    let mut emitter = Emitter {
        program,
        current: 0,
        vars: std::collections::HashMap::new(),
        helper_names: HashSet::new(),
        wrapped: collect_wrapped(program),
        lambda_depth: 0,
        with_tests,
        usage_mode: false,
        fn_generics: HashSet::new(),
        fn_bounds: HashMap::new(),
        function_bounds: HashMap::new(),
        bound_seen: Vec::new(),
    };
    emitter.run()
}

/// Exact target type spelling for a contract item in the context of `module`.
pub fn native_contract_type(program: &IrProgram, module: &IrModule, ty: &Ty) -> String {
    let emitter = Emitter {
        program,
        current: module.id,
        vars: std::collections::HashMap::new(),
        helper_names: HashSet::new(),
        wrapped: HashMap::new(),
        lambda_depth: 0,
        with_tests: false,
        usage_mode: false,
        fn_generics: HashSet::new(),
        fn_bounds: HashMap::new(),
        function_bounds: HashMap::new(),
        bound_seen: Vec::new(),
    };
    emitter.ty(ty)
}

pub fn emit_usage(program: &IrProgram) -> Vec<EmittedFile> {
    let mut files = std::vec::Vec::new();
    let mut used_names = HashSet::new();
    for module in &program.modules {
        if !module.is_root {
            continue;
        }
        let Some(block) = lt_ir::usage_block(module) else {
            continue;
        };
        let mut emitter = Emitter {
            program,
            current: module.id,
            vars: std::collections::HashMap::new(),
            helper_names: HashSet::new(),
            wrapped: collect_wrapped(program),
            lambda_depth: 0,
            with_tests: false,
            usage_mode: true,
            fn_generics: HashSet::new(),
            fn_bounds: HashMap::new(),
            function_bounds: HashMap::new(),
            bound_seen: Vec::new(),
        };
        // The example is a separate crate, but the body was generated with
        // library paths (`crate::…`). Glob imports put those roots in scope, so
        // strip the qualifier; quoted strings keep their text.
        let body = strip_crate_paths(&emitter.block_return(&block));
        let package = package_name(module);
        let mut name = module.name.replace('/', "_");
        if !used_names.insert(name.clone()) {
            name = format!("{name}_{}", module.id);
        }
        let _ = package;
        let mut out = std::string::String::new();
        // Bring only the modules the example actually names into scope:
        // its own package items are glob-imported, while cross-package paths
        // use the module names re-exported by the crate root.
        let own = package_name(module);
        let mut uses_other_module = false;
        for other in &program.modules {
            if other.id != module.id {
                let name = package_name(other);
                if body.contains(&format!("{name}::")) {
                    uses_other_module = true;
                    break;
                }
            }
        }
        if uses_other_module {
            out.push_str("use lingua_tungga_out::*;\n");
        }
        if body.contains(&format!("{own}::")) || module_has_referenced_item(module, &body) {
            out.push_str(&format!("use lingua_tungga_out::{own}::*;\n"));
        }
        if body.contains(".lt_disp()") {
            out.push_str("use lingua_tungga_out::lt::LtDisp;\n");
        }
        if body.contains("lt::") {
            out.push_str("use lingua_tungga_out::lt;\n");
        }
        out.push('\n');
        out.push_str("fn main() {\n");
        out.push_str(&body);
        out.push_str("}\n");
        files.push(EmittedFile {
            path: PathBuf::from(format!("examples/{name}.rs")),
            contents: out,
        });
    }
    files
}

/* --- names ------------------------------------------------------------- */

fn sanitize(name: &str) -> String {
    let mut out = std::string::String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

fn is_keyword(name: &str) -> bool {
    matches!(
        name,
        "as" | "break"
            | "const"
            | "continue"
            | "crate"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
            | "async"
            | "await"
            | "dyn"
            | "abstract"
            | "become"
            | "box"
            | "do"
            | "final"
            | "macro"
            | "override"
            | "priv"
            | "typeof"
            | "unsized"
            | "virtual"
            | "yield"
            | "try"
    )
}

fn ident(name: &str) -> String {
    let name = sanitize(name);
    if matches!(name.as_str(), "self" | "Self" | "super" | "crate") {
        return format!("{name}_");
    }
    // Injective escape for user names sharing a special-name escape prefix:
    // `self` emits `self_`, `self_` emits `self__`, and so on.
    if ["self_", "Self_", "super_", "crate_"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
    {
        return format!("{name}_");
    }
    if !is_keyword(&name) {
        return name;
    }
    format!("r#{name}")
}

fn type_ident(name: &str) -> String {
    let name = ident(name);
    if name.is_empty() {
        "Type".to_string()
    } else {
        name
    }
}

fn module_has_referenced_item(module: &IrModule, body: &str) -> bool {
    module
        .functions
        .iter()
        .any(|f| body.contains(&ident(&f.name)))
        || module
            .bindings
            .iter()
            .any(|b| body.contains(&ident(&format!("bind_{}", b.name))))
        || module
            .structs
            .iter()
            .any(|s| body.contains(&type_ident(&s.name)))
        || module
            .enums
            .iter()
            .any(|e| body.contains(&type_ident(&e.name)))
        || module
            .refines
            .iter()
            .any(|r| body.contains(&ident(&lt_hir::runtime_check_name(&r.name))))
        || module.structs.iter().any(|s| {
            s.invariant.is_some() && body.contains(&ident(&lt_hir::runtime_check_name(&s.name)))
        })
        || module.enums.iter().any(|e| {
            e.invariant.is_some() && body.contains(&ident(&lt_hir::runtime_check_name(&e.name)))
        })
}

/// Emit-visible Rust package/module identifier for an output module name.
pub fn package_ident(name: &str) -> String {
    let raw = if let Some(rest) = name.strip_prefix("_deps/") {
        let encoded = rest
            .split('/')
            .map(|segment| segment.replace('_', "__"))
            .collect::<Vec<_>>()
            .join("_0_");
        format!("__lt_dep_{encoded}")
    } else {
        name.rsplit('/').next().unwrap_or(name).to_string()
    };
    let id = ident(&raw);
    if id == "lt" {
        "__lt_pkg_lt".to_string()
    } else if id.starts_with("__lt_pkg_") {
        format!("__lt_pkg_{id}")
    } else {
        id
    }
}

fn package_name(module: &IrModule) -> String {
    package_ident(&module.name)
}

fn package_of(program: &IrProgram, module: ModuleId) -> String {
    program
        .modules
        .iter()
        .find(|m| m.id == module)
        .map(package_name)
        .unwrap_or_else(|| format!("m{module}"))
}

/// Normalize an output-root-relative plugin entry into a path relative to
/// `src/lib.rs` for `include!` inside the emitted module.
fn native_include_path(entry: &str) -> String {
    let normalized = entry.replace('\\', "/");
    let mut parts = Vec::new();
    for part in normalized.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    if parts.first().copied() == Some("src") {
        parts.remove(0);
    }
    parts.join("/")
}

/// Drop the library-only `crate::` qualifier from an example body. Quoted
/// strings are left alone: a test may legitimately print `crate::` text.
fn strip_crate_paths(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_string = false;
    let mut escaped = false;
    let mut skip = 0usize;
    let mut previous: Option<char> = None;
    for (index, ch) in text.char_indices() {
        if skip > 0 {
            skip -= 1;
            previous = Some(ch);
            continue;
        }
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            previous = Some(ch);
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
            previous = Some(ch);
            continue;
        }
        let boundary = !previous.is_some_and(|prev| prev.is_alphanumeric() || prev == '_');
        if boundary && text[index..].starts_with("crate::") {
            skip = 6;
            previous = Some(':');
            continue;
        }
        out.push(ch);
        previous = Some(ch);
    }
    out
}

fn rust_string(value: &str) -> String {
    format!("{value:?}")
}

fn int_literal(value: i64) -> String {
    if value == i64::MIN {
        "i64::MIN".to_string()
    } else {
        format!("{value}i64")
    }
}

pub(crate) fn rs_text_name(kind: TextType) -> &'static str {
    match kind {
        TextType::Ascii => "ascii",
        TextType::Utf8 => "utf8",
        TextType::Utf16 => "utf16",
        TextType::Utf32 => "utf32",
    }
}

fn fixed_module(kind: FixedInt) -> String {
    kind.name().to_lowercase()
}

fn fixed_literal(kind: FixedInt, bits: u128) -> String {
    let suffix = fixed_module(kind);
    if kind.signed() {
        let value = kind.to_i128(bits);
        if kind == FixedInt::I128 && value == i128::MIN {
            "i128::MIN".to_string()
        } else if kind == FixedInt::I64 && value == i64::MIN as i128 {
            "i64::MIN".to_string()
        } else {
            format!("{value}{suffix}")
        }
    } else {
        format!("{}{suffix}", bits & kind.mask())
    }
}

impl<'a> Emitter<'a> {}

/* --- emitter ----------------------------------------------------------- */

struct Emitter<'a> {
    program: &'a IrProgram,
    current: ModuleId,
    vars: std::collections::HashMap<String, Ty>,
    /// Generated helper locals already used in the current function, so inline
    /// expressions never reuse a name a source binding can shadow.
    helper_names: HashSet<String>,
    /// Capture snapshots assigned inside a lambda, per module. Those are
    /// stored in `Rc<RefCell<T>>` so a `Fn` closure can write them.
    wrapped: HashMap<ModuleId, HashSet<String>>,
    /// Nesting depth of the lambda currently being emitted.
    lambda_depth: usize,
    with_tests: bool,
    /// Rendering the runnable usage example (not the package or its tests).
    usage_mode: bool,
    /// Type parameters of the function whose body is being emitted.
    fn_generics: HashSet<String>,
    /// Traits required by those type parameters, accumulated from lowered IR.
    fn_bounds: HashMap<String, BTreeSet<String>>,
    /// Per-module function bounds, indexed by `module.functions` order.
    function_bounds: HashMap<(ModuleId, usize), HashMap<String, BTreeSet<String>>>,
    /// Active (module, type, args, trait kind) stack during structural bound walks.
    bound_seen: Vec<(ModuleId, String, Vec<Ty>, u8)>,
}

impl<'a> Emitter<'a> {
    fn prelude_id(&self) -> Option<ModuleId> {
        self.program
            .modules
            .iter()
            .find(|module| module.is_prelude)
            .map(|module| module.id)
    }

    fn add_generic_bound(&mut self, generic: &str, bound: &str) {
        if self.fn_generics.contains(generic) {
            self.fn_bounds
                .entry(generic.to_string())
                .or_default()
                .insert(bound.to_string());
        }
    }

    fn require_ty_bound(&mut self, ty: &Ty, bound: &str) {
        if self.fn_generics.is_empty() {
            return;
        }
        match bound {
            "std::clone::Clone" => self.require_clone_ty(ty),
            "crate::lt::LtDisp" => self.require_disp_ty(ty),
            "std::cmp::PartialEq" => self.require_partial_eq_ty(ty),
            "std::cmp::Eq" => self.require_eq_ty(ty),
            "std::cmp::PartialOrd" => self.require_partial_ord_ty(ty),
            "std::cmp::Ord" => self.require_ord_ty(ty),
            "crate::lt::LtValidate" => self.require_validate_ty(ty),
            "crate::lt::LtBoundary" => self.require_boundary_ty(ty),
            other => {
                let mut names = HashSet::new();
                collect_generic_names(ty, &mut names);
                for name in names {
                    self.add_generic_bound(&name, other);
                }
            }
        }
    }

    fn bound_seen_enter(&mut self, kind: u8, name: &TypeName, _args: &[Ty]) -> bool {
        let key = (name.module, name.name.clone(), Vec::new(), kind);
        if self.bound_seen.contains(&key) {
            return false;
        }
        self.bound_seen.push(key);
        true
    }

    fn bound_members(&self, name: &TypeName, args: &[Ty]) -> Option<Vec<Ty>> {
        let module = self.program.modules.iter().find(|m| m.id == name.module)?;
        if let Some(strukt) = module.structs.iter().find(|s| s.name == name.name) {
            let subst: HashMap<String, Ty> = strukt
                .generics
                .iter()
                .cloned()
                .zip(args.iter().cloned())
                .collect();
            Some(
                strukt
                    .fields
                    .iter()
                    .map(|field| substitute(&field.ty, &subst))
                    .collect(),
            )
        } else {
            let enumeration = module.enums.iter().find(|e| e.name == name.name)?;
            let subst: HashMap<String, Ty> = enumeration
                .generics
                .iter()
                .cloned()
                .zip(args.iter().cloned())
                .collect();
            Some(
                enumeration
                    .variants
                    .iter()
                    .flat_map(|variant| {
                        variant
                            .payload
                            .iter()
                            .map(|payload| substitute(payload, &subst))
                    })
                    .collect(),
            )
        }
    }

    fn require_validate_ty(&mut self, ty: &Ty) {
        match ty {
            Ty::Generic(name) => self.add_generic_bound(name, "crate::lt::LtValidate"),
            Ty::List(inner) | Ty::Option(inner) | Ty::Dict(inner) | Ty::Array(inner, _) => {
                self.require_validate_ty(inner)
            }
            Ty::Result(ok, err) => {
                self.require_validate_ty(ok);
                self.require_validate_ty(err);
            }
            Ty::Map(key, value) => {
                self.require_validate_ty(key);
                self.require_ord_ty(key);
                self.require_validate_ty(value);
            }
            Ty::Set(inner) => {
                self.require_validate_ty(inner);
                self.require_ord_ty(inner);
            }
            Ty::Named(name, args) => {
                for arg in args {
                    self.require_validate_ty(arg);
                }
                if !self.bound_seen_enter(5, name, args) {
                    return;
                }
                if let Some(members) = self.bound_members(name, args) {
                    for member in members {
                        self.require_validate_ty(&member);
                    }
                }
                self.bound_seen.pop();
            }
            _ => {}
        }
    }

    fn require_boundary_ty(&mut self, ty: &Ty) {
        match ty {
            Ty::Generic(name) => self.add_generic_bound(name, "crate::lt::LtBoundary"),
            Ty::List(inner) | Ty::Option(inner) | Ty::Dict(inner) | Ty::Array(inner, _) => {
                self.require_boundary_ty(inner)
            }
            Ty::Result(ok, err) => {
                self.require_boundary_ty(ok);
                self.require_boundary_ty(err);
            }
            Ty::Map(key, value) => {
                self.require_boundary_ty(key);
                self.require_ord_ty(key);
                self.require_boundary_ty(value);
            }
            Ty::Set(inner) => {
                self.require_boundary_ty(inner);
                self.require_ord_ty(inner);
            }
            Ty::Named(name, args) => {
                for arg in args {
                    self.require_boundary_ty(arg);
                }
                if !self.bound_seen_enter(6, name, args) {
                    return;
                }
                if let Some(members) = self.bound_members(name, args) {
                    for member in members {
                        self.require_boundary_ty(&member);
                    }
                }
                self.bound_seen.pop();
            }
            _ => {}
        }
    }

    fn require_clone_ty(&mut self, ty: &Ty) {
        match ty {
            Ty::Generic(name) => self.add_generic_bound(name, "std::clone::Clone"),
            Ty::List(inner)
            | Ty::Set(inner)
            | Ty::Option(inner)
            | Ty::Dict(inner)
            | Ty::Array(inner, _) => self.require_clone_ty(inner),
            Ty::Map(key, value) | Ty::Result(key, value) => {
                self.require_clone_ty(key);
                self.require_clone_ty(value);
            }
            Ty::Named(_, args) => {
                for arg in args {
                    self.require_clone_ty(arg);
                }
            }
            _ => {}
        }
    }

    fn require_disp_ty(&mut self, ty: &Ty) {
        self.require_disp_ty_seen(ty, &mut Vec::new())
    }

    fn require_disp_ty_seen(&mut self, ty: &Ty, seen: &mut Vec<(ModuleId, String)>) {
        match ty {
            Ty::Generic(name) => self.add_generic_bound(name, "crate::lt::LtDisp"),
            Ty::List(inner) | Ty::Option(inner) | Ty::Dict(inner) | Ty::Array(inner, _) => {
                self.require_disp_ty_seen(inner, seen)
            }
            Ty::Result(ok, err) => {
                self.require_disp_ty_seen(ok, seen);
                self.require_disp_ty_seen(err, seen);
            }
            Ty::Map(key, value) => {
                self.require_disp_ty_seen(key, seen);
                self.require_ord_ty(key);
                self.require_disp_ty_seen(value, seen);
            }
            Ty::Set(inner) => {
                self.require_disp_ty_seen(inner, seen);
                self.require_ord_ty(inner);
            }
            Ty::Named(name, args) => {
                for arg in args {
                    self.require_disp_ty_seen(arg, seen);
                }
                let key = (name.module, name.name.clone());
                if seen.contains(&key) {
                    return;
                }
                seen.push(key);
                let Some(module) = self.program.modules.iter().find(|m| m.id == name.module) else {
                    seen.pop();
                    return;
                };
                let mut pending: Vec<(Ty, String)> = Vec::new();
                if let Some(strukt) = module.structs.iter().find(|s| s.name == name.name) {
                    if let Some((index, mapping)) =
                        self.display_override_info(module, &strukt.name, &strukt.generics)
                    {
                        for arg in args {
                            pending.push((arg.clone(), "std::clone::Clone".to_string()));
                        }
                        if let Some(fn_bounds) =
                            self.function_bounds.get(&(name.module, index)).cloned()
                        {
                            for (function_generic, traits) in fn_bounds {
                                let Some(decl_generic) = mapping.get(&function_generic) else {
                                    continue;
                                };
                                let Some(position) =
                                    strukt.generics.iter().position(|g| g == decl_generic)
                                else {
                                    continue;
                                };
                                let Some(actual) = args.get(position) else {
                                    continue;
                                };
                                for trait_bound in traits {
                                    pending.push((actual.clone(), trait_bound));
                                }
                            }
                        }
                    } else {
                        let subst: HashMap<String, Ty> = strukt
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        for field in &strukt.fields {
                            let field_ty = substitute(&field.ty, &subst);
                            self.require_disp_ty_seen(&field_ty, seen);
                        }
                    }
                } else if let Some(enumeration) = module.enums.iter().find(|e| e.name == name.name)
                {
                    if let Some((index, mapping)) =
                        self.display_override_info(module, &enumeration.name, &enumeration.generics)
                    {
                        for arg in args {
                            pending.push((arg.clone(), "std::clone::Clone".to_string()));
                        }
                        if let Some(fn_bounds) =
                            self.function_bounds.get(&(name.module, index)).cloned()
                        {
                            for (function_generic, traits) in fn_bounds {
                                let Some(decl_generic) = mapping.get(&function_generic) else {
                                    continue;
                                };
                                let Some(position) =
                                    enumeration.generics.iter().position(|g| g == decl_generic)
                                else {
                                    continue;
                                };
                                let Some(actual) = args.get(position) else {
                                    continue;
                                };
                                for trait_bound in traits {
                                    pending.push((actual.clone(), trait_bound));
                                }
                            }
                        }
                    } else {
                        let subst: HashMap<String, Ty> = enumeration
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        for variant in &enumeration.variants {
                            for payload in &variant.payload {
                                let payload_ty = substitute(payload, &subst);
                                self.require_disp_ty_seen(&payload_ty, seen);
                            }
                        }
                    }
                }
                for (actual, trait_bound) in pending {
                    self.require_ty_bound(&actual, &trait_bound);
                }
                seen.pop();
            }
            _ => {}
        }
    }

    fn require_partial_eq_ty(&mut self, ty: &Ty) {
        match ty {
            Ty::Generic(name) => self.add_generic_bound(name, "std::cmp::PartialEq"),
            Ty::Set(inner) => self.require_ord_ty(inner),
            Ty::List(inner) | Ty::Option(inner) | Ty::Dict(inner) | Ty::Array(inner, _) => {
                self.require_partial_eq_ty(inner)
            }
            Ty::Map(key, value) | Ty::Result(key, value) => {
                self.require_partial_eq_ty(key);
                self.require_partial_eq_ty(value);
            }
            Ty::Named(name, args) => {
                for arg in args {
                    self.require_partial_eq_ty(arg);
                }
                if !self.bound_seen_enter(1, name, args) {
                    return;
                }
                if let Some(members) = self.bound_members(name, args) {
                    for member in members {
                        self.require_partial_eq_ty(&member);
                    }
                }
                self.bound_seen.pop();
            }
            _ => {}
        }
    }

    fn require_eq_ty(&mut self, ty: &Ty) {
        match ty {
            Ty::Generic(name) => self.add_generic_bound(name, "std::cmp::Eq"),
            Ty::Set(inner) => self.require_ord_ty(inner),
            Ty::List(inner) | Ty::Option(inner) | Ty::Dict(inner) | Ty::Array(inner, _) => {
                self.require_eq_ty(inner)
            }
            Ty::Map(key, value) | Ty::Result(key, value) => {
                self.require_eq_ty(key);
                self.require_eq_ty(value);
            }
            Ty::Named(name, args) => {
                for arg in args {
                    self.require_eq_ty(arg);
                }
                if !self.bound_seen_enter(2, name, args) {
                    return;
                }
                if let Some(members) = self.bound_members(name, args) {
                    for member in members {
                        self.require_eq_ty(&member);
                    }
                }
                self.bound_seen.pop();
            }
            _ => {}
        }
    }

    fn require_partial_ord_ty(&mut self, ty: &Ty) {
        match ty {
            Ty::Generic(name) => self.add_generic_bound(name, "std::cmp::PartialOrd"),
            Ty::Set(inner) => self.require_ord_ty(inner),
            Ty::Dict(inner) => {
                self.require_ord_ty(inner);
                self.require_clone_ty(inner);
            }
            Ty::List(inner) | Ty::Option(inner) | Ty::Array(inner, _) => {
                self.require_partial_ord_ty(inner)
            }
            Ty::Result(key, value) => {
                self.require_partial_ord_ty(key);
                self.require_partial_ord_ty(value);
            }
            Ty::Map(key, value) => {
                self.require_ord_ty(key);
                self.require_partial_ord_ty(value);
            }
            Ty::Named(name, args) => {
                for arg in args {
                    self.require_partial_ord_ty(arg);
                    self.require_eq_ty(arg);
                }
                if !self.bound_seen_enter(3, name, args) {
                    return;
                }
                if let Some(members) = self.bound_members(name, args) {
                    for member in members {
                        self.require_partial_ord_ty(&member);
                        self.require_eq_ty(&member);
                    }
                }
                self.bound_seen.pop();
            }
            _ => {}
        }
    }

    fn require_ord_ty(&mut self, ty: &Ty) {
        match ty {
            Ty::Generic(name) => self.add_generic_bound(name, "std::cmp::Ord"),
            Ty::Dict(inner) => {
                self.require_ord_ty(inner);
                self.require_clone_ty(inner);
            }
            Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Array(inner, _) => {
                self.require_ord_ty(inner)
            }
            Ty::Result(key, value) => {
                self.require_ord_ty(key);
                self.require_ord_ty(value);
            }
            Ty::Map(key, value) => {
                self.require_ord_ty(key);
                self.require_ord_ty(value);
            }
            Ty::Named(name, args) => {
                for arg in args {
                    self.require_partial_ord_ty(arg);
                    self.require_eq_ty(arg);
                }
                if !self.bound_seen_enter(4, name, args) {
                    return;
                }
                if let Some(members) = self.bound_members(name, args) {
                    for member in members {
                        self.require_ord_ty(&member);
                    }
                }
                self.bound_seen.pop();
            }
            _ => {}
        }
    }

    fn function_generics(&self, generics: &[String]) -> String {
        if generics.is_empty() {
            return String::new();
        }
        format!(
            "<{}>",
            generics
                .iter()
                .map(|generic| {
                    let bounds = self.fn_bounds.get(generic);
                    match bounds {
                        Some(bounds) if !bounds.is_empty() => format!(
                            "{}: {}",
                            ident(generic),
                            bounds.iter().cloned().collect::<Vec<_>>().join(" + ")
                        ),
                        _ => ident(generic),
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        )
    }

    fn has_specialized_display_override(&self, module: &IrModule) -> bool {
        module.functions.iter().any(|function| {
            if function.name != "to_string" || !function.is_receiver || function.params.len() != 1 {
                return false;
            }
            let Ty::Named(owner, _) = &function.params[0].ty else {
                return false;
            };
            if owner.module != module.id {
                return false;
            }
            let generics = module
                .structs
                .iter()
                .find(|decl| decl.name == owner.name)
                .map(|decl| decl.generics.as_slice())
                .or_else(|| {
                    module
                        .enums
                        .iter()
                        .find(|decl| decl.name == owner.name)
                        .map(|decl| decl.generics.as_slice())
                });
            matches!(generics, Some(generics) if !generics.is_empty())
                && self
                    .display_override_info(module, &owner.name, generics.unwrap_or(&[]))
                    .is_none()
        })
    }

    /// A receiver `to_string` override that applies uniformly to the whole
    /// declaration, with a map from the override's generic parameters to the
    /// declaration's generic parameters.
    fn display_override_info(
        &self,
        module: &IrModule,
        type_name: &str,
        decl_generics: &[String],
    ) -> Option<(usize, HashMap<String, String>)> {
        for (index, function) in module.functions.iter().enumerate() {
            if function.name != "to_string" || !function.is_receiver || function.params.len() != 1 {
                continue;
            }
            let Ty::Named(owner, args) = &function.params[0].ty else {
                continue;
            };
            if owner.module != module.id
                || owner.name != type_name
                || args.len() != decl_generics.len()
            {
                continue;
            }
            if decl_generics.is_empty() {
                if args.is_empty() && function.generics.is_empty() {
                    return Some((index, HashMap::new()));
                }
                continue;
            }
            if function.generics.len() != args.len() {
                continue;
            }
            let mut mapping = HashMap::new();
            let mut seen = HashSet::new();
            let mut universal = true;
            for (position, arg) in args.iter().enumerate() {
                let Ty::Generic(generic) = arg else {
                    universal = false;
                    break;
                };
                if !function.generics.contains(generic) || !seen.insert(generic.clone()) {
                    universal = false;
                    break;
                }
                mapping.insert(generic.clone(), decl_generics[position].clone());
            }
            if universal && seen.len() == decl_generics.len() {
                return Some((index, mapping));
            }
        }
        None
    }

    fn override_display_bounds(
        &self,
        module_id: ModuleId,
        function_index: usize,
        mapping: &HashMap<String, String>,
        decl_generics: &[String],
    ) -> String {
        if decl_generics.is_empty() {
            return String::new();
        }
        let mut bounds: HashMap<String, BTreeSet<String>> = decl_generics
            .iter()
            .map(|generic| (generic.clone(), BTreeSet::new()))
            .collect();
        for generic in decl_generics {
            bounds
                .entry(generic.clone())
                .or_default()
                .insert("std::clone::Clone".to_string());
        }
        if let Some(fn_bounds) = self.function_bounds.get(&(module_id, function_index)) {
            for (function_generic, traits) in fn_bounds {
                let Some(decl_generic) = mapping.get(function_generic) else {
                    continue;
                };
                for bound in traits {
                    bounds
                        .entry(decl_generic.clone())
                        .or_default()
                        .insert(bound.clone());
                }
            }
        }
        format!(
            "<{}>",
            decl_generics
                .iter()
                .map(|generic| {
                    let traits = bounds
                        .get(generic)
                        .map(|set| set.iter().cloned().collect::<Vec<_>>().join(" + "))
                        .unwrap_or_default();
                    format!("{}: {traits}", ident(generic))
                })
                .collect::<Vec<_>>()
                .join(", ")
        )
    }

    fn collect_function_bounds(&mut self) {
        let program = self.program;
        for _ in 0..64 {
            let before = self.function_bounds.clone();
            for module in &program.modules {
                for (index, function) in module.functions.iter().enumerate() {
                    let _ = self.function(module, function, index);
                }
            }
            if self.function_bounds == before {
                break;
            }
        }
        self.fn_generics.clear();
        self.fn_bounds.clear();
        self.vars.clear();
    }

    fn apply_callee_bounds(
        &mut self,
        module: ModuleId,
        name: &str,
        type_args: &[Ty],
        result_ty: &Ty,
    ) {
        if self.fn_generics.is_empty() {
            return;
        }
        let Some(module_ref) = self.program.modules.iter().find(|m| m.id == module) else {
            return;
        };
        let Some((index, function)) = module_ref
            .functions
            .iter()
            .enumerate()
            .find(|(_, function)| function.name == name)
        else {
            return;
        };
        let generics = function.generics.clone();
        if generics.is_empty() || type_args.len() != generics.len() {
            return;
        }
        let Some(bounds_map) = self.function_bounds.get(&(module, index)).cloned() else {
            return;
        };
        let mut subst: HashMap<String, Ty> = HashMap::new();
        for (generic, actual) in generics.iter().zip(type_args.iter()) {
            if !matches!(actual, Ty::Error | Ty::Var(_)) {
                subst.insert(generic.clone(), actual.clone());
            }
        }
        let missing = generics.iter().any(|generic| !subst.contains_key(generic));
        if missing {
            let mut fallback = subst.clone();
            if match_generic_pattern(&function.ret, result_ty, &generics, &mut fallback) {
                for (generic, actual) in fallback {
                    subst.entry(generic).or_insert(actual);
                }
            }
        }
        let mut pending = Vec::new();
        for (generic, traits) in bounds_map {
            let Some(actual) = subst.get(&generic).cloned() else {
                continue;
            };
            for trait_bound in traits {
                pending.push((actual.clone(), trait_bound));
            }
        }
        for (actual, trait_bound) in pending {
            self.require_ty_bound(&actual, &trait_bound);
        }
    }

    fn apply_fnref_bounds(&mut self, module: ModuleId, name: &str, ty: &Ty) {
        if self.fn_generics.is_empty() {
            return;
        }
        let Ty::Fn(actual_params, actual_ret) = ty else {
            return;
        };
        let Some(module_ref) = self.program.modules.iter().find(|m| m.id == module) else {
            return;
        };
        let Some((index, function)) = module_ref
            .functions
            .iter()
            .enumerate()
            .find(|(_, function)| function.name == name)
        else {
            return;
        };
        let generics = function.generics.clone();
        if generics.is_empty() || actual_params.len() != function.params.len() {
            return;
        }
        let declared_params: Vec<Ty> = function.params.iter().map(|p| p.ty.clone()).collect();
        let declared_ret = function.ret.clone();
        let Some(bounds_map) = self.function_bounds.get(&(module, index)).cloned() else {
            return;
        };
        let mut subst = HashMap::new();
        for (declared, actual) in declared_params.iter().zip(actual_params.iter()) {
            if !match_generic_pattern(declared, actual, &generics, &mut subst) {
                return;
            }
        }
        if !match_generic_pattern(&declared_ret, actual_ret, &generics, &mut subst) {
            return;
        }
        let mut pending = Vec::new();
        for (generic, traits) in bounds_map {
            let Some(actual) = subst.get(&generic).cloned() else {
                continue;
            };
            for trait_bound in traits {
                pending.push((actual.clone(), trait_bound));
            }
        }
        for (actual, trait_bound) in pending {
            self.require_ty_bound(&actual, &trait_bound);
        }
    }

    fn run(&mut self) -> Vec<EmittedFile> {
        let mut out = std::string::String::new();
        out.push_str("// Generated by Lingua Tungga. Do not edit by hand.\n");
        out.push_str("#![allow(dead_code, non_camel_case_types, non_snake_case, unused_mut, unused_variables, unused_imports, unused_parens, unreachable_patterns, unused_assignments, non_shorthand_field_patterns, improper_ctypes, improper_ctypes_definitions, clippy::all)]\n\n");
        out.push_str("pub mod lt {\n");
        for (name, source) in [
            ("core", RUNTIME_CORE),
            ("array", RUNTIME_ARRAY),
            ("list", RUNTIME_LIST),
            ("option", RUNTIME_OPTION),
            ("result", RUNTIME_RESULT),
            ("map", RUNTIME_MAP),
            ("set", RUNTIME_SET),
            ("bytes", RUNTIME_BYTES),
            ("utf8", RUNTIME_UTF8),
            ("dict", RUNTIME_DICT),
            ("decimal", RUNTIME_DECIMAL),
            ("json_number", RUNTIME_JSON_NUMBER),
            ("fixed", RUNTIME_FIXED),
        ] {
            out.push_str(&format!("pub mod {name} {{\n{source}\n}}\n"));
        }
        out.push_str("pub use core::{LtBoundary, LtDisp, LtValidate};\n");
        out.push_str("pub use decimal::*;\n");
        out.push_str("pub use json_number::*;\n");

        out.push_str("pub use dict::LtDict;\n");
        out.push_str(
            "pub use bytes::{Bytes, bytes_concat, bytes_disp, bytes_empty, bytes_from_str, bytes_get, bytes_get_endian, bytes_len, bytes_put_endian, bytes_slice};\n",
        );
        out.push_str("pub use utf8::*;\n");
        out.push_str("}\n\n");
        self.collect_function_bounds();
        for module in &self.program.modules {
            if module.is_stdlib {
                continue;
            }
            self.current = module.id;
            out.push_str(&self.module(module));
        }
        let files = vec![
            EmittedFile {
                path: PathBuf::from("Cargo.toml"),
                contents: cargo_toml(),
            },
            EmittedFile {
                path: PathBuf::from("src/lib.rs"),
                contents: out,
            },
        ];
        files
    }

    /* --- modules ------------------------------------------------------- */

    fn module(&mut self, module: &IrModule) -> String {
        let mut out = std::string::String::new();
        let name = package_name(module);
        out.push_str(&format!("pub mod {name} {{\n"));
        out.push_str("    use crate::lt::LtDisp as _;\n\n");
        if let Some(entry) = &module.native_impl_entry {
            let path = native_include_path(entry);
            out.push_str(&format!("    include!({});\n\n", rust_string(&path)));
        }
        if self.has_specialized_display_override(module) {
            out.push_str("    compile_error!(\"specialized generic to_string overrides are not supported for the Rust target\");\n\n");
        }
        // Functions are emitted first so display overrides know the bounds
        // their generic signatures need; output order is unchanged below.
        let mut functions_out = String::new();
        for (index, function) in module.functions.iter().enumerate() {
            functions_out.push_str(&self.function(module, function, index));
        }
        self.current = module.id;
        self.vars.clear();
        for handle in &module.handles {
            out.push_str(&self.handle_decl(handle));
        }
        for strukt in &module.structs {
            out.push_str(&self.struct_decl(module, strukt));
        }
        for enumeration in &module.enums {
            out.push_str(&self.enum_decl(module, enumeration));
        }
        for strukt in &module.structs {
            out.push_str(&self.struct_impls(module, strukt));
        }
        for enumeration in &module.enums {
            out.push_str(&self.enum_impls(module, enumeration));
        }
        for strukt in &module.structs {
            out.push_str(&self.validation_impl_struct(strukt));
        }
        for enumeration in &module.enums {
            out.push_str(&self.validation_impl_enum(enumeration));
        }
        for strukt in &module.structs {
            out.push_str(&self.boundary_impl_struct(strukt));
        }
        for enumeration in &module.enums {
            out.push_str(&self.boundary_impl_enum(enumeration));
        }
        for (index, binding) in module.bindings.iter().enumerate() {
            out.push_str(&self.binding(module, binding, index));
        }
        out.push_str(&functions_out);
        self.current = module.id;
        out.push_str(&self.runtime_checks(module));
        if module.is_prelude {
            out.push_str(&self.json_module());
        }
        if self.with_tests && module.is_root && !module.tests.is_empty() {
            out.push_str(&self.tests_module(module));
        }
        out.push_str("}\n\n");
        out
    }

    /* --- type references ----------------------------------------------- */

    /// Whether a binding holds a Rust `Copy` value. The clone on `Var` is only
    /// needed for non-Copy host values.
    fn is_copy_ty(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Int
            | Ty::Fixed(_)
            | Ty::Decimal
            | Ty::DecimalFixed { .. }
            | Ty::Bool
            | Ty::Unit
            | Ty::FnPtr(..)
            | Ty::Handle(_) => true,
            Ty::Array(inner, _) | Ty::Option(inner) => self.is_copy_ty(inner),
            Ty::Result(ok, err) => self.is_copy_ty(ok) && self.is_copy_ty(err),
            _ => false,
        }
    }

    fn ty_has_fnptr(&self, ty: &Ty) -> bool {
        let mut seen = std::collections::HashSet::new();
        self.ty_has_fnptr_in(ty, &mut seen)
    }

    fn ty_has_fnptr_in(&self, ty: &Ty, seen: &mut std::collections::HashSet<TypeName>) -> bool {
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

    fn type_ctor(&self, ty: &Ty) -> String {
        match ty {
            Ty::Named(name, _) => {
                if self.prelude_id() == Some(name.module)
                    && matches!(name.name.as_str(), "NumError" | "Rounding")
                {
                    return format!("crate::lt::{}", type_ident(&name.name));
                }
                let module = if name.module == self.current {
                    std::string::String::new()
                } else {
                    format!("crate::{}::", package_of(self.program, name.module))
                };
                format!("{module}{}", type_ident(&name.name))
            }
            _ => self.ty(ty),
        }
    }

    fn ty(&self, ty: &Ty) -> String {
        match ty {
            Ty::Handle(_) => "*mut core::ffi::c_void".to_string(),
            Ty::Int => "i64".to_string(),
            Ty::Fixed(kind) => kind.name().to_lowercase(),
            Ty::Decimal => "crate::lt::DecimalDynamic".to_string(),
            Ty::DecimalFixed { scale, width } => {
                let storage = match width {
                    DecimalWidth::I64 => "i64",
                    DecimalWidth::I128 => "i128",
                };
                format!("crate::lt::Decimal<{scale}, {storage}>")
            }
            Ty::JsonNumber => "crate::lt::JsonNumber".to_string(),
            Ty::Bool => "bool".to_string(),
            Ty::Str => "std::string::String".to_string(),
            Ty::Text(TextType::Ascii) => "crate::lt::Ascii".to_string(),
            Ty::Text(TextType::Utf8) => "crate::lt::Utf8".to_string(),
            Ty::Text(TextType::Utf16) => "crate::lt::Utf16".to_string(),
            Ty::Text(TextType::Utf32) => "crate::lt::Utf32".to_string(),
            Ty::Bytes => "crate::lt::Bytes".to_string(),
            Ty::Unit => "()".to_string(),
            Ty::List(inner) => format!("std::vec::Vec<{}>", self.ty(inner)),
            Ty::Map(key, value) => format!(
                "std::collections::BTreeMap<{}, {}>",
                self.ty(key),
                self.ty(value)
            ),
            Ty::Set(inner) => format!("std::collections::BTreeSet<{}>", self.ty(inner)),
            Ty::Dict(value) => format!("crate::lt::LtDict<{}>", self.ty(value)),
            Ty::Array(inner, dims) => {
                let mut out = self.ty(inner);
                for dim in dims.iter().rev() {
                    out = format!("[{out}; {dim}]");
                }
                out
            }
            Ty::Option(inner) => format!("Option<{}>", self.ty(inner)),
            Ty::Result(ok, err) => {
                format!("Result<{}, {}>", self.ty(ok), self.ty(err))
            }
            Ty::Fn(params, ret) => {
                let args = params
                    .iter()
                    .map(|p| self.ty(p))
                    .collect::<std::vec::Vec<_>>()
                    .join(", ");
                format!("std::rc::Rc<dyn std::ops::Fn({args}) -> {}>", self.ty(ret))
            }
            Ty::FnPtr(params, ret) => {
                let args = params
                    .iter()
                    .map(|p| self.ty(p))
                    .collect::<std::vec::Vec<_>>()
                    .join(", ");
                format!("fn({args}) -> {}", self.ty(ret))
            }
            Ty::Named(name, args) => {
                if self.prelude_id() == Some(name.module)
                    && matches!(name.name.as_str(), "NumError" | "Rounding")
                {
                    return format!("crate::lt::{}", type_ident(&name.name));
                }
                let module = if name.module == self.current {
                    std::string::String::new()
                } else {
                    format!("crate::{}::", package_of(self.program, name.module))
                };
                let root = format!("{module}{}", type_ident(&name.name));
                if args.is_empty() {
                    root
                } else {
                    let args = args
                        .iter()
                        .map(|a| self.ty(a))
                        .collect::<std::vec::Vec<_>>()
                        .join(", ");
                    format!("{root}<{args}>")
                }
            }
            Ty::Generic(name) => ident(name),
            Ty::Var(_) | Ty::Error => "()".to_string(),
        }
    }

    fn generics(&self, generics: &[String]) -> String {
        if generics.is_empty() {
            std::string::String::new()
        } else {
            format!(
                "<{}>",
                generics
                    .iter()
                    .map(|g| ident(g))
                    .collect::<std::vec::Vec<_>>()
                    .join(", ")
            )
        }
    }

    fn bounds_prefix(
        &self,
        generics: &[String],
        bounds: &HashMap<String, BTreeSet<String>>,
    ) -> String {
        if generics.is_empty() {
            return String::new();
        }
        format!(
            "<{}>",
            generics
                .iter()
                .map(|generic| {
                    let traits = bounds
                        .get(generic)
                        .map(|set| set.iter().cloned().collect::<Vec<_>>().join(" + "))
                        .unwrap_or_default();
                    if traits.is_empty() {
                        ident(generic)
                    } else {
                        format!("{}: {traits}", ident(generic))
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        )
    }

    /// Compute structural trait bounds for `generics` over `types` without
    /// disturbing the current function's bound collection.
    fn structural_bounds(
        &mut self,
        generics: &[String],
        types: &[Ty],
        required: &[&str],
    ) -> String {
        if generics.is_empty() {
            return String::new();
        }
        let saved_generics =
            std::mem::replace(&mut self.fn_generics, generics.iter().cloned().collect());
        let saved_bounds = std::mem::take(&mut self.fn_bounds);
        for ty in types {
            for bound in required {
                self.require_ty_bound(ty, bound);
            }
        }
        let bounds = std::mem::replace(&mut self.fn_bounds, saved_bounds);
        self.fn_generics = saved_generics;
        self.bounds_prefix(generics, &bounds)
    }

    /* --- idiomatic declarations --------------------------------------- */

    fn handle_decl(&self, handle: &IrHandle) -> String {
        format!(
            "    pub type {} = *mut core::ffi::c_void;\n\n",
            type_ident(&handle.name)
        )
    }

    fn struct_decl(&self, _module: &IrModule, strukt: &IrStruct) -> String {
        let generics = self.generics(&strukt.generics);
        let derives = if strukt.fields.iter().any(|f| self.ty_has_fnptr(&f.ty)) {
            "    #[derive(Clone, Debug)]\n"
        } else {
            "    #[derive(Clone, PartialEq, Debug)]\n"
        };
        let mut out = std::string::String::from(derives);
        out.push_str(&format!(
            "    pub struct {}{generics} {{\n",
            type_ident(&strukt.name)
        ));
        for f in &strukt.fields {
            out.push_str(&format!(
                "        pub {}: {},\n",
                ident(&f.name),
                self.ty(&f.ty)
            ));
        }
        out.push_str("    }\n\n");
        out
    }

    fn enum_decl(&self, _module: &IrModule, enumeration: &IrEnum) -> String {
        let generics = self.generics(&enumeration.generics);
        let derives = if enumeration
            .variants
            .iter()
            .any(|v| v.payload.iter().any(|p| self.ty_has_fnptr(p)))
        {
            "    #[derive(Clone, Debug)]\n"
        } else {
            "    #[derive(Clone, PartialEq, Debug)]\n"
        };
        let mut out = std::string::String::from(derives);
        out.push_str(&format!(
            "    pub enum {}{generics} {{\n",
            type_ident(&enumeration.name)
        ));
        for variant in &enumeration.variants {
            if variant.payload.is_empty() {
                out.push_str(&format!("        {},\n", type_ident(&variant.name)));
            } else {
                let payload = variant
                    .payload
                    .iter()
                    .map(|p| self.ty(p))
                    .collect::<std::vec::Vec<_>>()
                    .join(", ");
                out.push_str(&format!(
                    "        {}({payload}),\n",
                    type_ident(&variant.name)
                ));
            }
        }
        out.push_str("    }\n\n");
        out
    }

    fn struct_impls(&mut self, module: &IrModule, strukt: &IrStruct) -> String {
        if strukt.fields.iter().any(|f| self.ty_has_fnptr(&f.ty)) {
            return std::string::String::new();
        }
        let name = type_ident(&strukt.name);
        let generics = self.generics(&strukt.generics);
        let override_info = self.display_override_info(module, &strukt.name, &strukt.generics);
        let field_types: Vec<Ty> = strukt.fields.iter().map(|f| f.ty.clone()).collect();
        let disp_bounds = match &override_info {
            Some((index, mapping)) => {
                self.override_display_bounds(module.id, *index, mapping, &strukt.generics)
            }
            None => self.structural_bounds(&strukt.generics, &field_types, &["crate::lt::LtDisp"]),
        };
        let eq_bounds = self.structural_bounds(&strukt.generics, &field_types, &["std::cmp::Eq"]);
        let cmp_bounds = self.structural_bounds(&strukt.generics, &field_types, &["std::cmp::Ord"]);
        let mut out = std::string::String::new();

        if override_info.is_some() {
            let target = self.fn_target(module.id, "to_string");
            out.push_str(&format!(
                "    impl{disp_bounds} crate::lt::LtDisp for {name}{generics} {{\n        fn lt_disp(&self) -> std::string::String {{\n            {target}(self.clone()).0\n        }}\n    }}\n\n"
            ));
        } else {
            out.push_str(&format!(
                "    impl{disp_bounds} crate::lt::LtDisp for {name}{generics} {{\n        fn lt_disp(&self) -> std::string::String {{\n            let mut out = std::string::String::new();\n            out.push_str({});\n",
                rust_string(&format!("{name}("))
            ));
            for (index, f) in strukt.fields.iter().enumerate() {
                if index > 0 {
                    out.push_str("            out.push_str(\", \");\n");
                }
                let field_expr = format!("self.{}.lt_disp()", ident(&f.name));
                out.push_str(&format!(
                    "            out.push_str({});\n            out.push_str(&{});\n",
                    rust_string(&format!("{}: ", f.name)),
                    field_expr
                ));
            }
            out.push_str("            out.push(')');\n            out\n        }\n    }\n\n");
        }

        out.push_str(&format!(
            "    impl{disp_bounds} core::fmt::Display for {name}{generics} {{\n        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{ f.write_str(&self.lt_disp()) }}\n    }}\n\n"
        ));
        out.push_str(&format!(
            "    impl{eq_bounds} Eq for {name}{generics} {{}}\n\n"
        ));
        out.push_str(&format!(
            "    impl{cmp_bounds} PartialOrd for {name}{generics} {{\n        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {{ Some(self.cmp(other)) }}\n    }}\n\n"
        ));
        out.push_str(&format!(
            "    impl{cmp_bounds} Ord for {name}{generics} {{\n        fn cmp(&self, other: &Self) -> std::cmp::Ordering {{\n"
        ));
        for f in &strukt.fields {
            let cmp = self.cmp_expr(
                &f.ty,
                &format!("self.{}", ident(&f.name)),
                &format!("other.{}", ident(&f.name)),
            );
            out.push_str(&format!(
                "            let step = {cmp};\n            if step != std::cmp::Ordering::Equal {{ return step; }}\n"
            ));
        }
        out.push_str("            std::cmp::Ordering::Equal\n        }\n    }\n\n");
        out
    }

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
                if let Some(module) = self.program.modules.iter().find(|m| m.id == name.module) {
                    if let Some(decl) = module.structs.iter().find(|s| s.name == name.name) {
                        let subst: HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        let result = decl.fields.iter().any(|field| {
                            let field_ty = substitute(&field.ty, &subst);
                            self.ty_needs_validation(&field_ty, seen)
                        });
                        seen.remove(name);
                        return result;
                    }
                    if let Some(decl) = module.enums.iter().find(|e| e.name == name.name) {
                        let subst: HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        let result = decl.variants.iter().any(|variant| {
                            variant.payload.iter().any(|payload| {
                                let payload_ty = substitute(payload, &subst);
                                self.ty_needs_validation(&payload_ty, seen)
                            })
                        });
                        seen.remove(name);
                        return result;
                    }
                }
                seen.remove(name);
                false
            }
        }
    }

    fn validation_impl_struct(&mut self, strukt: &IrStruct) -> String {
        let needed: Vec<(String, bool)> = strukt
            .fields
            .iter()
            .map(|field| {
                (
                    field.name.clone(),
                    self.ty_needs_validation(&field.ty, &mut HashSet::new()),
                )
            })
            .collect();
        let name = type_ident(&strukt.name);
        let generics = self.generics(&strukt.generics);
        if !needed.iter().any(|(_, needs)| *needs) {
            return format!(
                "    impl{generics} crate::lt::LtValidate for {name}{generics} {{\n        fn lt_validate(&self) {{}}\n    }}\n\n"
            );
        }
        let field_types: Vec<Ty> = strukt.fields.iter().map(|f| f.ty.clone()).collect();
        let bounds =
            self.structural_bounds(&strukt.generics, &field_types, &["crate::lt::LtValidate"]);
        let mut out = format!(
            "    impl{bounds} crate::lt::LtValidate for {name}{generics} {{\n        fn lt_validate(&self) {{\n"
        );
        for (field_name, needs) in needed {
            if needs {
                out.push_str(&format!(
                    "            crate::lt::LtValidate::lt_validate(&self.{});\n",
                    ident(&field_name)
                ));
            }
        }
        out.push_str("        }\n    }\n\n");
        out
    }

    fn validation_impl_enum(&mut self, enumeration: &IrEnum) -> String {
        let mut any_needed = false;
        for variant in &enumeration.variants {
            for payload in &variant.payload {
                if self.ty_needs_validation(payload, &mut HashSet::new()) {
                    any_needed = true;
                    break;
                }
            }
            if any_needed {
                break;
            }
        }
        let name = type_ident(&enumeration.name);
        let generics = self.generics(&enumeration.generics);
        if !any_needed {
            return format!(
                "    impl{generics} crate::lt::LtValidate for {name}{generics} {{\n        fn lt_validate(&self) {{}}\n    }}\n\n"
            );
        }
        let payload_types: Vec<Ty> = enumeration
            .variants
            .iter()
            .flat_map(|variant| variant.payload.iter().cloned())
            .collect();
        let bounds = self.structural_bounds(
            &enumeration.generics,
            &payload_types,
            &["crate::lt::LtValidate"],
        );
        let mut out = format!(
            "    impl{bounds} crate::lt::LtValidate for {name}{generics} {{\n        fn lt_validate(&self) {{\n            match self {{\n"
        );
        for variant in &enumeration.variants {
            if variant.payload.is_empty() {
                out.push_str(&format!(
                    "                {name}::{} => {{}}\n",
                    type_ident(&variant.name)
                ));
            } else {
                let needs: Vec<bool> = variant
                    .payload
                    .iter()
                    .map(|ty| self.ty_needs_validation(ty, &mut HashSet::new()))
                    .collect();
                if !needs.iter().any(|needed| *needed) {
                    out.push_str(&format!(
                        "                {name}::{}(..) => {{}}\n",
                        type_ident(&variant.name)
                    ));
                    continue;
                }
                let binds: Vec<String> = (0..variant.payload.len())
                    .map(|index| format!("v{index}"))
                    .collect();
                out.push_str(&format!(
                    "                {name}::{}({}) => {{\n",
                    type_ident(&variant.name),
                    binds.join(", ")
                ));
                for (bind, needed) in binds.iter().zip(needs) {
                    if needed {
                        out.push_str(&format!(
                            "                    crate::lt::LtValidate::lt_validate({bind});\n"
                        ));
                    }
                }
                out.push_str("                }\n");
            }
        }
        out.push_str("            }\n        }\n    }\n\n");
        out
    }

    fn boundary_impl_struct(&mut self, strukt: &IrStruct) -> String {
        let name = type_ident(&strukt.name);
        let generics = self.generics(&strukt.generics);
        let field_types: Vec<Ty> = strukt.fields.iter().map(|f| f.ty.clone()).collect();
        let bounds =
            self.structural_bounds(&strukt.generics, &field_types, &["crate::lt::LtBoundary"]);
        let mut out = format!(
            "    impl{bounds} crate::lt::LtBoundary for {name}{generics} {{\n        fn lt_boundary(self) -> Self {{\n"
        );
        if strukt.fields.is_empty() {
            out.push_str("            self\n");
        } else {
            out.push_str("            Self {\n");
            for fld in &strukt.fields {
                let id = ident(&fld.name);
                out.push_str(&format!(
                    "                {id}: crate::lt::LtBoundary::lt_boundary(self.{id}),\n"
                ));
            }
            out.push_str("            }\n");
        }
        out.push_str("        }\n    }\n\n");
        out
    }

    fn boundary_impl_enum(&mut self, enumeration: &IrEnum) -> String {
        let name = type_ident(&enumeration.name);
        let generics = self.generics(&enumeration.generics);
        let payload_types: Vec<Ty> = enumeration
            .variants
            .iter()
            .flat_map(|variant| variant.payload.iter().cloned())
            .collect();
        let bounds = self.structural_bounds(
            &enumeration.generics,
            &payload_types,
            &["crate::lt::LtBoundary"],
        );
        let mut out = format!(
            "    impl{bounds} crate::lt::LtBoundary for {name}{generics} {{\n        fn lt_boundary(self) -> Self {{\n            match self {{\n"
        );
        for variant in &enumeration.variants {
            let vname = type_ident(&variant.name);
            if variant.payload.is_empty() {
                out.push_str(&format!(
                    "                {name}::{vname} => {name}::{vname},\n"
                ));
            } else {
                let binds: Vec<String> = (0..variant.payload.len())
                    .map(|index| format!("v{index}"))
                    .collect();
                let converted: Vec<String> = binds
                    .iter()
                    .map(|b| format!("crate::lt::LtBoundary::lt_boundary({b})"))
                    .collect();
                out.push_str(&format!(
                    "                {name}::{vname}({}) => {name}::{vname}({}),\n",
                    binds.join(", "),
                    converted.join(", ")
                ));
            }
        }
        out.push_str("            }\n        }\n    }\n\n");
        out
    }

    fn enum_impls(&mut self, module: &IrModule, enumeration: &IrEnum) -> String {
        if enumeration
            .variants
            .iter()
            .any(|v| v.payload.iter().any(|p| self.ty_has_fnptr(p)))
        {
            return std::string::String::new();
        }
        let name = type_ident(&enumeration.name);
        let generics = self.generics(&enumeration.generics);
        let override_info =
            self.display_override_info(module, &enumeration.name, &enumeration.generics);
        let payload_types: Vec<Ty> = enumeration
            .variants
            .iter()
            .flat_map(|variant| variant.payload.iter().cloned())
            .collect();
        let disp_bounds = match &override_info {
            Some((index, mapping)) => {
                self.override_display_bounds(module.id, *index, mapping, &enumeration.generics)
            }
            None => self.structural_bounds(
                &enumeration.generics,
                &payload_types,
                &["crate::lt::LtDisp"],
            ),
        };
        let eq_bounds =
            self.structural_bounds(&enumeration.generics, &payload_types, &["std::cmp::Eq"]);
        let cmp_bounds =
            self.structural_bounds(&enumeration.generics, &payload_types, &["std::cmp::Ord"]);
        let mut out = std::string::String::new();

        if override_info.is_some() {
            let target = self.fn_target(module.id, "to_string");
            out.push_str(&format!(
                "    impl{disp_bounds} crate::lt::LtDisp for {name}{generics} {{\n        fn lt_disp(&self) -> std::string::String {{\n            {target}(self.clone()).0\n        }}\n    }}\n\n"
            ));
            out.push_str(&format!(
                "    impl{disp_bounds} core::fmt::Display for {name}{generics} {{\n        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{ f.write_str(&self.lt_disp()) }}\n    }}\n\n"
            ));
            out.push_str(&format!(
                "    impl{eq_bounds} Eq for {name}{generics} {{}}\n\n"
            ));
            out.push_str(&format!(
                "    impl{cmp_bounds} PartialOrd for {name}{generics} {{\n        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {{ Some(self.cmp(other)) }}\n    }}\n\n"
            ));
            out.push_str(&format!(
                "    impl{cmp_bounds} Ord for {name}{generics} {{\n        fn cmp(&self, other: &Self) -> std::cmp::Ordering {{\n            let rank = |value: &Self| -> usize {{ match value {{\n"
            ));
            for (index, variant) in enumeration.variants.iter().enumerate() {
                if variant.payload.is_empty() {
                    out.push_str(&format!(
                        "                    {name}::{} => {index},\n",
                        type_ident(&variant.name)
                    ));
                } else {
                    out.push_str(&format!(
                        "                    {name}::{}(..) => {index},\n",
                        type_ident(&variant.name)
                    ));
                }
            }
            out.push_str("            } };\n            let step = rank(self).cmp(&rank(other));\n            if step != std::cmp::Ordering::Equal { return step; }\n            match (self, other) {\n");
            for variant in &enumeration.variants {
                if variant.payload.is_empty() {
                    continue;
                }
                let binds_a: Vec<String> = (0..variant.payload.len())
                    .map(|i| format!("a{i}"))
                    .collect();
                let binds_b: Vec<String> = (0..variant.payload.len())
                    .map(|i| format!("b{i}"))
                    .collect();
                let body = variant
                    .payload
                    .iter()
                    .enumerate()
                    .map(|(i, ty)| {
                        format!(
                            "{{ let step = {}; if step != std::cmp::Ordering::Equal {{ return step; }} }}",
                            self.cmp_expr(ty, &format!("a{i}"), &format!("b{i}"))
                        )
                    })
                    .collect::<std::vec::Vec<_>>()
                    .join(" ");
                out.push_str(&format!(
                    "                ({name}::{}({}), {name}::{}({})) => {{ {body} std::cmp::Ordering::Equal }}\n",
                    type_ident(&variant.name),
                    binds_a.join(", "),
                    type_ident(&variant.name),
                    binds_b.join(", ")
                ));
            }
            out.push_str(
                "                _ => std::cmp::Ordering::Equal,\n            }\n        }\n    }\n\n",
            );
            return out;
        }

        out.push_str(&format!(
            "    impl{disp_bounds} crate::lt::LtDisp for {name}{generics} {{\n        fn lt_disp(&self) -> std::string::String {{\n            match self {{\n"
        ));
        for variant in &enumeration.variants {
            if variant.payload.is_empty() {
                out.push_str(&format!(
                    "                {name}::{} => {}.to_string(),\n",
                    type_ident(&variant.name),
                    rust_string(&format!("{name}.{}", variant.name))
                ));
            } else {
                let binds: Vec<String> = (0..variant.payload.len())
                    .map(|i| format!("v{i}"))
                    .collect();
                let placeholders = vec!["{}"; variant.payload.len()].join(", ");
                let rendered_payloads = binds
                    .iter()
                    .zip(variant.payload.iter())
                    .map(|(b, _ty)| format!("{b}.lt_disp()"))
                    .collect::<std::vec::Vec<_>>()
                    .join(", ");
                out.push_str(&format!(
                    "                {name}::{}({}) => format!({}, {}),\n",
                    type_ident(&variant.name),
                    binds.join(", "),
                    rust_string(&format!("{name}.{}({placeholders})", variant.name)),
                    rendered_payloads
                ));
            }
        }
        out.push_str("            }\n        }\n    }\n\n");

        out.push_str(&format!(
            "    impl{disp_bounds} core::fmt::Display for {name}{generics} {{\n        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{ f.write_str(&self.lt_disp()) }}\n    }}\n\n"
        ));
        out.push_str(&format!(
            "    impl{eq_bounds} Eq for {name}{generics} {{}}\n\n"
        ));
        out.push_str(&format!(
            "    impl{cmp_bounds} PartialOrd for {name}{generics} {{\n        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {{ Some(self.cmp(other)) }}\n    }}\n\n"
        ));
        out.push_str(&format!(
            "    impl{cmp_bounds} Ord for {name}{generics} {{\n        fn cmp(&self, other: &Self) -> std::cmp::Ordering {{\n            let rank = |value: &Self| -> usize {{ match value {{\n"
        ));
        for (index, variant) in enumeration.variants.iter().enumerate() {
            if variant.payload.is_empty() {
                out.push_str(&format!(
                    "                    {name}::{} => {index},\n",
                    type_ident(&variant.name)
                ));
            } else {
                out.push_str(&format!(
                    "                    {name}::{}(..) => {index},\n",
                    type_ident(&variant.name)
                ));
            }
        }
        out.push_str("            } };\n            let step = rank(self).cmp(&rank(other));\n            if step != std::cmp::Ordering::Equal { return step; }\n            match (self, other) {\n");
        for variant in &enumeration.variants {
            if variant.payload.is_empty() {
                continue;
            }
            let binds_a: Vec<String> = (0..variant.payload.len())
                .map(|i| format!("a{i}"))
                .collect();
            let binds_b: Vec<String> = (0..variant.payload.len())
                .map(|i| format!("b{i}"))
                .collect();
            let body = variant
                .payload
                .iter()
                .enumerate()
                .map(|(i, ty)| {
                    format!(
                        "{{ let step = {}; if step != std::cmp::Ordering::Equal {{ return step; }} }}",
                        self.cmp_expr(ty, &format!("a{i}"), &format!("b{i}"))
                    )
                })
                .collect::<std::vec::Vec<_>>()
                .join(" ");
            out.push_str(&format!(
                "                ({name}::{}({}), {name}::{}({})) => {{ {body} std::cmp::Ordering::Equal }}\n",
                type_ident(&variant.name),
                binds_a.join(", "),
                type_ident(&variant.name),
                binds_b.join(", ")
            ));
        }
        out.push_str(
            "                _ => std::cmp::Ordering::Equal,\n            }\n        }\n    }\n\n",
        );
        out
    }

    fn cmp_expr(&self, ty: &Ty, left: &str, right: &str) -> String {
        match ty {
            Ty::Int
            | Ty::Fixed(_)
            | Ty::DecimalFixed { .. }
            | Ty::JsonNumber
            | Ty::Bool
            | Ty::Str
            | Ty::Text(_)
            | Ty::Bytes => {
                format!("{left}.cmp(&{right})")
            }
            _ => format!("{left}.partial_cmp(&{right}).unwrap_or(std::cmp::Ordering::Equal)"),
        }
    }

    /* --- bindings, functions, tests ------------------------------------ */

    fn binding(&mut self, _module: &IrModule, binding: &IrBinding, _index: usize) -> String {
        let name = format!("bind_{}", ident(&binding.name));
        let ret = self.ty(&binding.ty);
        let body = self.expr(&binding.value);
        format!("    pub fn {name}() -> {ret} {{\n        {body}\n    }}\n\n")
    }

    fn function(&mut self, module: &IrModule, function: &IrFn, index: usize) -> String {
        self.current = module.id;
        self.vars.clear();
        self.helper_names.clear();
        for param in &function.params {
            self.vars.insert(param.name.clone(), param.ty.clone());
        }
        self.fn_generics = function.generics.iter().cloned().collect();
        self.fn_bounds.clear();
        for generic in &function.generics {
            self.fn_bounds.entry(generic.clone()).or_default();
        }
        let mut validates_param = false;
        if function.is_api {
            if function.boundary == lt_hir::BoundaryMode::Convert {
                validates_param = true;
            } else {
                for param in &function.params {
                    if !matches!(param.ty, Ty::Error | Ty::Var(_))
                        && self.ty_needs_validation(&param.ty, &mut HashSet::new())
                    {
                        validates_param = true;
                    }
                }
            }
        }
        if function.is_api && validates_param && !function.generics.is_empty() {
            let bound = if function.boundary == lt_hir::BoundaryMode::Convert {
                "crate::lt::LtBoundary"
            } else {
                "crate::lt::LtValidate"
            };
            for param in &function.params {
                if matches!(param.ty, Ty::Error | Ty::Var(_)) {
                    continue;
                }
                if function.boundary != lt_hir::BoundaryMode::Convert
                    && !self.ty_needs_validation(&param.ty, &mut HashSet::new())
                {
                    continue;
                }
                self.require_ty_bound(&param.ty, bound);
            }
        }
        let name = ident(&function.name);
        let ret = self.ty(&function.ret);
        let params = function
            .params
            .iter()
            .map(|p| format!("{}: {}", ident(&p.name), self.ty(&p.ty)))
            .collect::<std::vec::Vec<_>>()
            .join(", ");
        let mut out = std::string::String::new();
        if function.is_api {
            if function.boundary == lt_hir::BoundaryMode::Convert {
                for param in &function.params {
                    if !matches!(param.ty, Ty::Error | Ty::Var(_)) {
                        let id = ident(&param.name);
                        out.push_str(&format!(
                            "    let {id} = crate::lt::LtBoundary::lt_boundary({id});\n"
                        ));
                    }
                }
            } else {
                for param in &function.params {
                    if !matches!(param.ty, Ty::Error | Ty::Var(_))
                        && self.ty_needs_validation(&param.ty, &mut HashSet::new())
                    {
                        out.push_str(&format!(
                            "    crate::lt::LtValidate::lt_validate(&{});\n",
                            ident(&param.name)
                        ));
                    }
                }
            }
        }
        out.push_str(&self.block_return(&function.body));
        let generics = self.function_generics(&function.generics);
        let result = format!("    pub fn {name}{generics}({params}) -> {ret} {{\n{out}    }}\n\n");
        let bounds = std::mem::take(&mut self.fn_bounds);
        self.function_bounds.insert((module.id, index), bounds);
        self.fn_generics.clear();
        result
    }

    /* --- runtime check constructors ----------------------------------- */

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
        &self,
        predicate: &IrPredicate,
        vars: &HashMap<String, String>,
    ) -> Result<String, String> {
        match predicate {
            IrPredicate::Bool(value) => Ok(if *value { "true" } else { "false" }.to_string()),
            IrPredicate::Int { raw, ty } => {
                let (digits, negative) = match raw.strip_prefix('-') {
                    Some(rest) => (rest, true),
                    None => (raw.as_str(), false),
                };
                match ty {
                    Ty::Fixed(kind) => {
                        let bits = kind
                            .parse_literal(digits, negative)
                            .map_err(|error| format!("invalid integer literal `{raw}`: {error}"))?;
                        Ok(fixed_literal(*kind, bits))
                    }
                    Ty::Int => {
                        let value = lt_hir::parse_integer_magnitude(raw)
                            .ok()
                            .and_then(|magnitude| i64::try_from(magnitude).ok())
                            .ok_or_else(|| format!("invalid integer literal `{raw}`"))?;
                        Ok(int_literal(value))
                    }
                    Ty::Error | Ty::Var(_) | Ty::Generic(_) => Ok(raw.clone()),
                    other => Err(format!("unsupported integer predicate type `{other}`")),
                }
            }
            IrPredicate::Str { value, ty } => match ty {
                Ty::Text(TextType::Ascii) => Ok(format!(
                    "crate::lt::Ascii(std::string::String::from({}))",
                    rust_string(value)
                )),
                Ty::Text(TextType::Utf8) => Ok(format!(
                    "crate::lt::Utf8(std::string::String::from({}))",
                    rust_string(value)
                )),
                Ty::Text(TextType::Utf16) => {
                    let units: std::vec::Vec<String> = value
                        .encode_utf16()
                        .map(|unit| format!("{unit}u16"))
                        .collect();
                    Ok(format!("crate::lt::Utf16(std::vec![{}])", units.join(", ")))
                }
                Ty::Text(TextType::Utf32) => {
                    let chars: std::vec::Vec<String> =
                        value.chars().map(|ch| format!("{ch:?}")).collect();
                    Ok(format!("crate::lt::Utf32(std::vec![{}])", chars.join(", ")))
                }
                Ty::Str => Ok(format!("std::string::String::from({})", rust_string(value))),
                _ => Err(format!(
                    "unsupported string literal type `{ty}` in predicate"
                )),
            },
            IrPredicate::Var { name, .. } => {
                Ok(vars.get(name).cloned().unwrap_or_else(|| ident(name)))
            }
            IrPredicate::Field { base, name, .. } => {
                let base = self.check_predicate_code(base, vars)?;
                Ok(format!("{}.{}", self.paren(base), ident(name)))
            }
            IrPredicate::Variant {
                module,
                enum_name,
                variant,
                ..
            } => {
                let payload = self
                    .program
                    .modules
                    .iter()
                    .find(|item| item.id == *module)
                    .and_then(|item| item.enums.iter().find(|decl| decl.name == *enum_name))
                    .and_then(|decl| decl.variants.iter().find(|item| item.name == *variant))
                    .map(|item| item.payload.len())
                    .ok_or_else(|| format!("unknown enum variant `{enum_name}.{variant}`"))?;
                if payload != 0 {
                    return Err(format!("variant `{enum_name}.{variant}` carries a payload"));
                }
                if self.prelude_id() == Some(*module)
                    && matches!(enum_name.as_str(), "NumError" | "Rounding")
                {
                    Ok(format!(
                        "crate::lt::{}::{}",
                        type_ident(enum_name),
                        type_ident(variant)
                    ))
                } else {
                    let prefix = self.module_prefix(*module);
                    Ok(format!(
                        "{prefix}{}::{}",
                        type_ident(enum_name),
                        type_ident(variant)
                    ))
                }
            }
            IrPredicate::Unary { op, value, .. } => {
                if matches!(op, UnOp::Neg) {
                    if let IrPredicate::Int { raw, ty } = value.as_ref() {
                        return match ty {
                            Ty::Fixed(kind) => {
                                let bits = kind.parse_literal(raw, true).map_err(|error| {
                                    format!("invalid integer literal `-{raw}`: {error}")
                                })?;
                                Ok(fixed_literal(*kind, bits))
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
                                Ok(int_literal(value))
                            }
                            Ty::Error | Ty::Var(_) | Ty::Generic(_) => Ok(format!("(-({raw}))")),
                            other => Err(format!("unsupported integer predicate type `{other}`")),
                        };
                    }
                }
                let operand = value.ty().cloned();
                let rendered = self.check_predicate_code(value, vars)?;
                match op {
                    UnOp::Not => Ok(format!("(!({rendered}))")),
                    UnOp::Neg => {
                        if matches!(operand, Some(Ty::Int)) {
                            Ok(format!("({rendered}).wrapping_neg()"))
                        } else {
                            Ok(format!("(-({rendered}))"))
                        }
                    }
                }
            }
            IrPredicate::Binary { op, lhs, rhs, .. } => {
                let left = self.check_predicate_code(lhs, vars)?;
                let right = self.check_predicate_code(rhs, vars)?;
                let operand = Self::predicate_operand_ty(lhs, rhs).unwrap_or(Ty::Error);
                Ok(self.binary(*op, &left, &right, &operand))
            }
            IrPredicate::Unsupported { reason } => Err(reason.clone()),
        }
    }

    fn runtime_checks(&self, module: &IrModule) -> String {
        let mut out = std::string::String::new();
        for refine in &module.refines {
            out.push_str(&self.refine_check_decl(refine));
        }
        for strukt in &module.structs {
            if let Some(invariant) = &strukt.invariant {
                out.push_str(&self.struct_invariant_check_decl(module, strukt, invariant));
            }
        }
        for enumeration in &module.enums {
            if let Some(invariant) = &enumeration.invariant {
                out.push_str(&self.enum_invariant_check_decl(module, enumeration, invariant));
            }
        }
        out
    }

    fn refine_check_decl(&self, refine: &IrRefine) -> String {
        let name = ident(&runtime_check_name(&refine.name));
        let param_ty = self.ty(&refine.base);
        let ret_ty = self.ty(&Ty::Option(Box::new(refine.base.clone())));
        let mut out = format!("    pub fn {name}(n: {param_ty}) -> {ret_ty} {{\n");
        let mut vars = HashMap::new();
        vars.insert("self".to_string(), "n".to_string());
        match self.check_predicate_code(&refine.predicate, &vars) {
            Ok(cond) => {
                out.push_str(&format!(
                    "        if {cond} {{\n            Some(n)\n        }} else {{\n            None\n        }}\n"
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
                    "        let _ = n;\n        // Unsupported refine predicate for `{}`: {}; refusing to construct.\n        None\n",
                    refine.name,
                    reason.replace(['\n', '\r'], " ")
                ));
            }
        }
        out.push_str("    }\n\n");
        out
    }

    fn struct_invariant_check_decl(
        &self,
        module: &IrModule,
        strukt: &IrStruct,
        invariant: &IrPredicate,
    ) -> String {
        let name = ident(&runtime_check_name(&strukt.name));
        let generics = self.generics(&strukt.generics);
        let named_ty = Ty::Named(
            TypeName {
                module: module.id,
                name: strukt.name.clone(),
            },
            strukt
                .generics
                .iter()
                .map(|generic| Ty::Generic(generic.clone()))
                .collect(),
        );
        let ret_ty = self.ty(&Ty::Option(Box::new(named_ty)));
        let mut params = Vec::new();
        let mut used = Vec::new();
        let mut initializers = Vec::new();
        let mut vars = HashMap::new();
        for field in &strukt.fields {
            let mut param = ident(&field.name);
            while used.contains(&param) {
                param.push('_');
            }
            used.push(param.clone());
            let ty = self.ty(&field.ty);
            params.push(format!("{param}: {ty}"));
            initializers.push(format!("{}: {param}", ident(&field.name)));
        }
        let mut self_local = "self_value".to_string();
        while used.contains(&self_local) {
            self_local.push('_');
        }
        vars.insert("self".to_string(), self_local.clone());
        for field in &strukt.fields {
            vars.insert(
                field.name.clone(),
                format!("{}.{}", self_local, ident(&field.name)),
            );
        }
        let type_name = type_ident(&strukt.name);
        let constructed = if initializers.is_empty() {
            format!("{type_name} {{}}")
        } else {
            format!("{type_name} {{ {} }}", initializers.join(", "))
        };
        let mut out = format!(
            "    pub fn {name}{generics}({}) -> {ret_ty} {{\n",
            params.join(", ")
        );
        match self.check_predicate_code(invariant, &vars) {
            Ok(cond) => {
                out.push_str(&format!(
                    "        let {self_local} = {constructed};\n        if {cond} {{\n            Some({self_local})\n        }} else {{\n            None\n        }}\n"
                ));
            }
            Err(reason) => {
                if strukt.is_api || strukt.is_export {
                    panic!(
                        "unsupported predicate for public invariant struct `{}`: {reason}",
                        strukt.name
                    );
                }
                if !used.is_empty() {
                    out.push_str(&format!("        let _ = ({});\n", used.join(", ")));
                }
                out.push_str(&format!(
                    "        // Unsupported struct invariant for `{}`: {}; refusing to construct.\n        None\n",
                    strukt.name,
                    reason.replace(['\n', '\r'], " ")
                ));
            }
        }
        out.push_str("    }\n\n");
        out
    }

    fn enum_invariant_check_decl(
        &self,
        module: &IrModule,
        enumeration: &IrEnum,
        invariant: &IrPredicate,
    ) -> String {
        let name = ident(&runtime_check_name(&enumeration.name));
        let generics = self.generics(&enumeration.generics);
        let named_ty = Ty::Named(
            TypeName {
                module: module.id,
                name: enumeration.name.clone(),
            },
            enumeration
                .generics
                .iter()
                .map(|generic| Ty::Generic(generic.clone()))
                .collect(),
        );
        let param_ty = self.ty(&named_ty);
        let ret_ty = self.ty(&Ty::Option(Box::new(named_ty)));
        let mut out = format!("    pub fn {name}{generics}(value: {param_ty}) -> {ret_ty} {{\n");
        let mut vars = HashMap::new();
        vars.insert("self".to_string(), "value".to_string());
        match self.check_predicate_code(invariant, &vars) {
            Ok(cond) => {
                out.push_str(&format!(
                    "        if {cond} {{\n            Some(value)\n        }} else {{\n            None\n        }}\n"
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
                    "        let _ = value;\n        // Unsupported enum invariant for `{}`: {}; refusing to construct.\n        None\n",
                    enumeration.name,
                    reason.replace(['\n', '\r'], " ")
                ));
            }
        }
        out.push_str("    }\n\n");
        out
    }

    fn tests_module(&mut self, module: &IrModule) -> String {
        let mut out = std::string::String::from("    #[cfg(test)]\n    mod tests {\n        use super::*;\n        use crate::lt::LtDisp as _;\n\n");
        for (index, test) in module.tests.iter().enumerate() {
            self.current = module.id;
            out.push_str(&format!("        #[test]\n        fn test_{index}() {{\n"));
            out.push_str(&self.block_return(&test.body));
            out.push_str("        }\n\n");
        }
        out.push_str("    }\n\n");
        out
    }

    /* --- statements ---------------------------------------------------- */

    fn block_return(&mut self, block: &IrBlock) -> String {
        let mut out = std::string::String::new();
        let count = block.stmts.len();
        for (index, stmt) in block.stmts.iter().enumerate() {
            let last = index + 1 == count;
            out.push_str(&self.stmt(stmt, last));
        }
        if block.stmts.is_empty() && !matches!(block.ty, Ty::Unit) {
            out.push_str("        unreachable!()\n");
        }
        out
    }

    fn block_expr(&mut self, block: &IrBlock) -> String {
        let saved_vars = self.vars.clone();
        let mut out = std::string::String::from("{\n");
        let count = block.stmts.len();
        for (index, stmt) in block.stmts.iter().enumerate() {
            let last = index + 1 == count;
            if last {
                if let IrStmt::Expr(expr) = stmt {
                    if !matches!(block.ty, Ty::Unit) && !is_void_expr(expr) {
                        let code = self.expr(expr);
                        out.push_str(&format!("        {code}\n"));
                        continue;
                    }
                }
            }
            out.push_str(&self.stmt(stmt, false));
        }
        self.vars = saved_vars;
        out.push('}');
        out
    }

    fn stmt(&mut self, stmt: &IrStmt, last: bool) -> String {
        match stmt {
            IrStmt::Let {
                name,
                ty,
                mutable,
                value,
            } => {
                let value = self.expr(value);
                self.vars.insert(name.clone(), ty.clone());
                let keyword = if *mutable { "let mut" } else { "let" };
                if self.wraps_capture(name) {
                    format!(
                        "        {keyword} {}: std::rc::Rc<std::cell::RefCell<{}>> = std::rc::Rc::new(std::cell::RefCell::new({value}));\n",
                        ident(name),
                        self.ty(ty)
                    )
                } else {
                    format!(
                        "        {keyword} {}: {} = {value};\n",
                        ident(name),
                        self.ty(ty)
                    )
                }
            }
            IrStmt::Assign { name, value } => {
                let value = self.expr(value);
                if self.is_wrapped(name) {
                    let assigned = self.helper_local("assigned_value");
                    format!(
                        "        {{ let {assigned} = {value}; *{}.borrow_mut() = {assigned}; }}\n",
                        ident(name)
                    )
                } else {
                    format!("        {} = {value};\n", ident(name))
                }
            }
            IrStmt::Return(value) => match value {
                Some(value) => {
                    let value = self.expr(value);
                    format!("        return {value};\n")
                }
                None => "        return;\n".to_string(),
            },
            IrStmt::Break => "        break;\n".to_string(),
            IrStmt::Continue => "        continue;\n".to_string(),
            IrStmt::Expr(expr) => {
                let code = self.expr(expr);
                if last && !matches!(self.expr_ty(expr), Ty::Unit) && !is_void_expr(expr) {
                    format!("        return {code};\n")
                } else if is_void_expr(expr) || matches!(self.expr_ty(expr), Ty::Unit) {
                    format!("        {code};\n")
                } else {
                    format!("        let _ = {code};\n")
                }
            }
            IrStmt::For {
                var,
                ty,
                iter,
                body,
                ..
            } => {
                let source = self.for_source(iter);
                let saved_vars = self.vars.clone();
                self.vars.insert(var.clone(), ty.clone());
                let mut out = format!("        for {} in {source} {{\n", ident(var));
                out.push_str(&self.block_inner(body));
                out.push_str("        }\n");
                self.vars = saved_vars;
                out
            }
            IrStmt::While { cond, body } => {
                let cond = self.expr(cond);
                let saved_vars = self.vars.clone();
                let mut out = format!("        while {cond} {{\n");
                out.push_str(&self.block_inner(body));
                out.push_str("        }\n");
                self.vars = saved_vars;
                out
            }
        }
    }

    fn block_inner(&mut self, block: &IrBlock) -> String {
        let saved_vars = self.vars.clone();
        let mut out = std::string::String::new();
        for stmt in &block.stmts {
            out.push_str(&self.stmt(stmt, false));
        }
        self.vars = saved_vars;
        out
    }

    fn for_source(&mut self, iter: &IrExpr) -> String {
        let ty = self.expr_ty(iter);
        let code = self.expr(iter);
        match ty {
            Ty::List(_) | Ty::Set(_) | Ty::Array(..) => format!("({code}).iter().cloned()"),
            Ty::Map(_, _) => format!("({code}).keys().cloned()"),
            Ty::Dict(_) => format!("({code}).keys()"),
            Ty::Str => format!("({code}).chars().map(std::string::String::from)"),
            _ => format!("({code}).iter().cloned()"),
        }
    }

    /* --- expressions --------------------------------------------------- */

    fn expr_ty(&self, expr: &IrExpr) -> Ty {
        match expr {
            IrExpr::Int(_) => Ty::Int,
            IrExpr::FixedInt { ty, .. } => Ty::Fixed(*ty),
            IrExpr::Decimal(_) => Ty::Decimal,
            IrExpr::Str { ty, .. } | IrExpr::Bytes { ty, .. } => ty.clone(),
            IrExpr::Bool(_) => Ty::Bool,
            IrExpr::Var(name) => self.vars.get(name).cloned().unwrap_or(Ty::Error),
            IrExpr::Template { ty, .. } => ty.clone(),
            IrExpr::Expect { .. } | IrExpr::Print { .. } => Ty::Unit,
            other => expr_ty_field(other),
        }
    }

    fn expr(&mut self, expr: &IrExpr) -> String {
        match expr {
            IrExpr::Int(value) => int_literal(*value),
            IrExpr::FixedInt { ty, bits } => fixed_literal(*ty, *bits),
            IrExpr::Decimal(value) => {
                let coef = if value.coef == i128::MIN {
                    "i128::MIN".to_string()
                } else {
                    format!("{}i128", value.coef)
                };
                format!("crate::lt::DecimalDynamic::new({coef}, {})", value.scale)
            }
            IrExpr::DecimalFixed { value, ty } => {
                let (scale, width) = match ty {
                    Ty::DecimalFixed { scale, width } => (*scale, *width),
                    _ => (0, DecimalWidth::I128),
                };
                let (storage, suffix) = match width {
                    DecimalWidth::I64 => ("i64", "i64"),
                    DecimalWidth::I128 => ("i128", "i128"),
                };
                let min = match width {
                    DecimalWidth::I64 => i64::MIN as i128,
                    DecimalWidth::I128 => i128::MIN,
                };
                let max = match width {
                    DecimalWidth::I64 => i64::MAX as i128,
                    DecimalWidth::I128 => i128::MAX,
                };
                let rendered = if value.coef == min {
                    format!("{storage}::MIN")
                } else if value.coef == max {
                    format!("{storage}::MAX")
                } else {
                    format!("{}{}", value.coef, suffix)
                };
                format!("crate::lt::Decimal::<{scale}, {storage}>({rendered})")
            }
            IrExpr::Str { value, ty } => match ty {
                Ty::Text(TextType::Ascii) => {
                    format!(
                        "crate::lt::Ascii(std::string::String::from({}))",
                        rust_string(value)
                    )
                }
                Ty::Text(TextType::Utf8) => {
                    format!(
                        "crate::lt::Utf8(std::string::String::from({}))",
                        rust_string(value)
                    )
                }
                Ty::Text(TextType::Utf16) => "crate::lt::Utf16(std::vec::Vec::new())".to_string(),
                Ty::Text(TextType::Utf32) => "crate::lt::Utf32(std::vec::Vec::new())".to_string(),
                _ => format!("std::string::String::from({})", rust_string(value)),
            },
            IrExpr::Bytes { value, .. } => {
                if value.is_empty() {
                    "crate::lt::Bytes(std::vec::Vec::new())".to_string()
                } else {
                    format!(
                        "crate::lt::Bytes(std::vec![{}])",
                        value
                            .iter()
                            .map(|byte| format!("0x{byte:02x}u8"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            }
            IrExpr::Bool(value) => value.to_string(),
            IrExpr::Var(name) => {
                let code = ident(name);
                if self.is_wrapped(name) {
                    if let Some(ty) = self.vars.get(name).cloned() {
                        self.require_ty_bound(&ty, "std::clone::Clone");
                    }
                    return format!("{code}.borrow().clone()");
                }
                match self.vars.get(name).cloned() {
                    None => code,
                    Some(Ty::Error) => code,
                    Some(ty) if self.is_copy_ty(&ty) => code,
                    Some(ty) => {
                        self.require_ty_bound(&ty, "std::clone::Clone");
                        format!("{code}.clone()")
                    }
                }
            }
            IrExpr::BindingRef { module, name, .. } => {
                let prefix = self.module_prefix(*module);
                format!("{prefix}bind_{}()", ident(name))
            }
            IrExpr::List { items, ty } => self.list_literal(items, ty),
            IrExpr::DictLit { entries, .. } => {
                let mut out =
                    std::string::String::from("{ let mut dict = crate::lt::LtDict::new(); ");
                for (key, value) in entries {
                    let key_code = self.expr(key);
                    let value_code = self.expr(value);
                    out.push_str(&format!("dict = dict.insert({key_code}, {value_code}); "));
                }
                out.push_str("dict }");
                out
            }
            IrExpr::EmptyCollection { ty } => match ty {
                Ty::Bytes => "crate::lt::bytes_empty()".to_string(),
                Ty::Map(_, _) => "std::collections::BTreeMap::new()".to_string(),
                Ty::Set(_) => "std::collections::BTreeSet::new()".to_string(),
                Ty::Dict(_) => "crate::lt::LtDict::new()".to_string(),
                Ty::List(_) => "std::vec::Vec::new()".to_string(),
                _ => "std::vec::Vec::new()".to_string(),
            },
            IrExpr::MapFrom {
                entries, key_ty, ..
            } => {
                self.require_ty_bound(key_ty, "std::cmp::Ord");
                let source = self.expr(entries);
                let entry_ty = match self.expr_ty(entries) {
                    Ty::List(inner) => inner.as_ref().clone(),
                    _ => Ty::Error,
                };
                let (first, second) = entry_fields(&entry_ty);
                format!(
                    "{{ let mut map = std::collections::BTreeMap::new(); for entry in {source} {{ map.insert(entry.{}, entry.{}); }} map }}",
                    ident(&first),
                    ident(&second)
                )
            }
            IrExpr::StructNew {
                module,
                strukt,
                args,
                ty: _,
            } => {
                let prefix = self.module_prefix(*module);
                let name = format!("{prefix}{}", type_ident(strukt));
                let fields = args
                    .iter()
                    .map(|(field_name, value)| {
                        let code = self.expr(value);
                        format!("{}: {}", ident(field_name), self.usage_arg(value, code))
                    })
                    .collect::<std::vec::Vec<_>>()
                    .join(", ");
                format!("{name} {{ {fields} }}")
            }
            IrExpr::NewVariant {
                target,
                variant,
                args,
                ty,
            } => self.new_variant(target, variant, args, ty),
            IrExpr::Field { base, name, .. } => {
                let code = self.expr(base);
                format!("{}.{}", self.paren(code.to_string()), ident(name))
            }
            IrExpr::Upcast { value, field, .. } => {
                let code = self.expr(value);
                format!("{}.{}", self.paren(code.to_string()), ident(field))
            }
            IrExpr::FnCall {
                module,
                name,
                args,
                ty,
                type_args,
                impl_name,
            } => {
                let rendered = args
                    .iter()
                    .map(|arg| {
                        let code = self.expr(arg);
                        self.usage_arg(arg, code)
                    })
                    .collect::<std::vec::Vec<_>>()
                    .join(", ");
                if let Some(symbol) = impl_name {
                    format!("self::{symbol}({rendered})")
                } else {
                    let call_ty = ty.clone();
                    self.apply_callee_bounds(*module, name, type_args, &call_ty);
                    let target = self.fn_target(*module, name);
                    format!("{target}({rendered})")
                }
            }
            IrExpr::FnRef { module, name, ty } => {
                self.apply_fnref_bounds(*module, name, ty);
                let target = self.fn_target(*module, name);
                if matches!(ty, Ty::FnPtr(_, _)) {
                    target
                } else {
                    format!("std::rc::Rc::new({target})")
                }
            }
            // A lambda is emitted in the shape of the body that created it, so
            // its parameter and result types already match the call site.
            IrExpr::CallValue { callee, args, .. } => {
                // The lowerer wraps match guards with capture preludes in an
                // immediately-invoked zero-argument lambda. Rust closures are
                // emitted as `move`, which would move non-Copy guard inputs
                // into the closure; inline a simple prelude+return guard as a
                // block expression instead.
                if let IrExpr::Lambda {
                    params,
                    body: IrLambdaBody::Block(block),
                    ..
                } = callee.as_ref()
                {
                    if params.is_empty()
                        && args.is_empty()
                        && block.stmts.len() >= 2
                        && block.stmts[..block.stmts.len() - 1]
                            .iter()
                            .all(|stmt| matches!(stmt, IrStmt::Let { .. }))
                    {
                        if let Some(IrStmt::Return(Some(value))) = block.stmts.last() {
                            let saved = self.vars.clone();
                            let mut out = std::string::String::from("{\n");
                            for stmt in &block.stmts[..block.stmts.len() - 1] {
                                out.push_str(&self.stmt(stmt, false));
                            }
                            let value = self.expr(value);
                            out.push_str(&format!("        {value}\n"));
                            self.vars = saved;
                            out.push('}');
                            return out;
                        }
                    }
                }
                let callee = self.expr(callee);
                let rendered = args
                    .iter()
                    .map(|arg| self.expr(arg))
                    .collect::<std::vec::Vec<_>>()
                    .join(", ");
                format!("({callee})({rendered})")
            }
            IrExpr::WrapFnPtr { value, ty } => {
                let value = self.expr(value);
                let target = self.ty(ty);
                let params = match ty {
                    Ty::Fn(params, _) => params,
                    _ => return format!("std::rc::Rc::new({value}) as {target}"),
                };
                let mut names: Vec<String> = Vec::with_capacity(params.len());
                for index in 0..params.len() {
                    names.push(self.helper_local(&format!("arg{index}")));
                }
                format!(
                    "std::rc::Rc::new(move |{}| ({value})({})) as {target}",
                    names.join(", "),
                    names.join(", ")
                )
            }
            IrExpr::Lambda { params, body, .. } => self.lambda(params, body),
            IrExpr::Bin {
                op,
                lhs,
                rhs,
                ty: _,
            } => {
                let actual = self.expr_ty(lhs);
                match op {
                    BinOp::Eq | BinOp::Ne => self.require_ty_bound(&actual, "std::cmp::PartialEq"),
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        self.require_ty_bound(&actual, "std::cmp::PartialOrd");
                        self.require_ty_bound(&actual, "std::cmp::Eq");
                    }
                    _ => {}
                }
                let left = self.expr(lhs);
                let right = self.expr(rhs);
                self.binary(*op, &left, &right, &actual)
            }
            IrExpr::Un { op, value, ty: _ } => {
                let operand_ty = self.expr_ty(value);
                let value = self.expr(value);
                match op {
                    UnOp::Not => format!("(!({value}))"),
                    UnOp::Neg => {
                        if matches!(operand_ty, Ty::Int) {
                            format!("({value}).wrapping_neg()")
                        } else {
                            format!("(-({value}))")
                        }
                    }
                }
            }
            IrExpr::Builtin {
                kind,
                receiver,
                recv_ty,
                args,
                ty,
            } => {
                let arg_tys: Vec<Ty> = args.iter().map(|arg| self.expr_ty(arg)).collect();
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        let code = self.expr(arg);
                        self.usage_arg(arg, code)
                    })
                    .collect();
                self.require_builtin_bounds(*kind, recv_ty, ty, &arg_tys);
                self.builtin(*kind, receiver, recv_ty, &rendered, ty)
            }
            IrExpr::Expect { name, args, tys } => {
                let rendered: Vec<String> = args.iter().map(|arg| self.expr(arg)).collect();
                if name == "contains" {
                    let hay_ty = tys.first().cloned().unwrap_or(Ty::Error);
                    let needle_ty = tys.get(1).cloned().unwrap_or(Ty::Error);
                    let hay = self.helper_local("haystack");
                    let needle = self.helper_local("needle");
                    let cond = match &hay_ty {
                        Ty::Text(_) => format!("crate::lt::utf8_contains(&({hay}), &({needle}))"),
                        Ty::List(_) => format!("({hay}).contains(&({needle}))"),
                        Ty::Set(_) => format!("({hay}).contains(&({needle}))"),
                        Ty::Map(_, _) => format!("({hay}).contains_key(&({needle}))"),
                        Ty::Dict(_) => format!("({hay}).get(&({needle})).is_some()"),
                        _ => "false".to_string(),
                    };
                    let disp = self.display_code(&needle_ty, &needle);
                    return format!(
                        "{{ let {hay} = {}; let {needle} = {}; if !({cond}) {{ panic!(\"assertion failed: expected container to contain {{}}\", {disp}); }} }}",
                        rendered[0], rendered[1]
                    );
                }
                match name.as_str() {
                    "true" => format!("assert!({})", rendered[0]),
                    "false" => format!("assert!(!({}))", rendered[0]),
                    "eq" => format!("assert_eq!({}, {})", rendered[0], rendered[1]),
                    "not_equal" => format!("assert_ne!({}, {})", rendered[0], rendered[1]),
                    "some" | "none" | "ok" | "err" => {
                        let (method, expected) = match name.as_str() {
                            "some" => ("is_some", "Some(_)"),
                            "none" => ("is_none", "None"),
                            "ok" => ("is_ok", "Ok(_)"),
                            _ => ("is_err", "Err(_)"),
                        };
                        let ty = tys.first().cloned().unwrap_or(Ty::Error);
                        let shown = self.display_code(&ty, "value");
                        format!(
                            "{{ let value = &({}); if !value.{method}() {{ panic!(\"assertion failed: expected {expected}, got {{}}\", {shown}); }} }}",
                            rendered[0]
                        )
                    }
                    other => format!("panic!(\"unknown expect {other}\")"),
                }
            }
            IrExpr::Print { value } => {
                // A value with a native `Display` prints with the language's own
                // `println!`; only the types without one fall back to `lt_disp`.
                let value_ty = self.expr_ty(value);
                let code = self.expr(value);
                let shown = self.display_code(&value_ty, &code);
                format!("println!(\"{{}}\", {shown})")
            }
            IrExpr::ToStr { value, out, .. } => {
                let value_ty = self.expr_ty(value);
                let rendered = self.expr(value);
                let shown = self.display_code(&value_ty, &rendered);
                match out {
                    Ty::Text(TextType::Utf8) => format!("crate::lt::Utf8({shown})"),
                    Ty::Text(TextType::Ascii) => format!("crate::lt::Ascii({shown})"),
                    _ => shown,
                }
            }
            IrExpr::Template { parts, exprs, ty } => {
                let text = self.helper_local("text_value");
                let mut out = format!("{{ let mut {text} = std::string::String::new(); ");
                for (index, part) in parts.iter().enumerate() {
                    if !part.is_empty() {
                        out.push_str(&format!("{text}.push_str({}); ", rust_string(part)));
                    }
                    if let Some(inner) = exprs.get(index) {
                        let inner_ty = self.expr_ty(inner);
                        let value = self.expr(inner);
                        let shown = self.display_code(&inner_ty, &value);
                        out.push_str(&format!("{text}.push_str(&{shown}); "));
                    }
                }
                match ty {
                    Ty::Text(TextType::Utf8) => {
                        out.push_str(&format!("crate::lt::Utf8({text}) }}"))
                    }
                    Ty::Text(TextType::Ascii) => {
                        out.push_str(&format!("crate::lt::Ascii({text}) }}"))
                    }
                    _ => out.push_str(&format!("{text} }}")),
                }
                out
            }
            IrExpr::Try {
                value, source_ty, ..
            } => {
                let value = self.expr(value);
                match source_ty {
                    Ty::Option(_) => {
                        format!("match {value} {{ Some(value) => value, None => return None }}")
                    }
                    Ty::Result(_, _) => format!(
                        "match {value} {{ Ok(value) => value, Err(error) => return Err(error) }}"
                    ),
                    _ => value,
                }
            }
            IrExpr::If {
                cond,
                then_block,
                else_branch,
                ..
            } => {
                let cond = self.expr(cond);
                let then = self.block_expr(then_block);
                match else_branch {
                    None => format!("if {cond} {then}"),
                    Some(IrElse::Block(block)) => {
                        format!("if {cond} {then} else {}", self.block_expr(block))
                    }
                    Some(IrElse::If(inner)) => {
                        format!("if {cond} {then} else {}", self.expr(inner))
                    }
                }
            }
            IrExpr::Match {
                scrutinee, arms, ..
            } => {
                let scrut_ty = self.expr_ty(scrutinee);
                let scrutinee = self.expr(scrutinee);
                let mut out = format!("match {scrutinee} {{\n");
                for arm in arms {
                    let saved_vars = self.vars.clone();
                    self.declare_pattern_bindings(&arm.pattern);
                    let (pattern, mut conditions) =
                        self.pattern_with_guards(&arm.pattern, &scrut_ty);
                    if let Some(extra) = arm.guard.as_ref().map(|guard| self.expr(guard)) {
                        conditions.push(format!("({extra})"));
                    }
                    let guard = if conditions.is_empty() {
                        String::new()
                    } else {
                        format!(" if {}", conditions.join(" && "))
                    };
                    let inline = match arm.body.stmts.as_slice() {
                        [IrStmt::Expr(expr)]
                            if is_void_expr(expr) || matches!(self.expr_ty(expr), Ty::Unit) =>
                        {
                            Some(self.expr(expr))
                        }
                        _ => None,
                    };
                    if let Some(body) = inline {
                        out.push_str(&format!("            {pattern}{guard} => {body},\n"));
                    } else {
                        let body = self.block_expr(&arm.body);
                        out.push_str(&format!("            {pattern}{guard} => {body},\n"));
                    }
                    self.vars = saved_vars;
                }
                out.push_str("        }");
                out
            }
            IrExpr::OrdCmp {
                left, right, ty, ..
            } => {
                let operand_ty = self.expr_ty(left);
                self.require_ty_bound(&operand_ty, "std::cmp::PartialOrd");
                self.require_ty_bound(&operand_ty, "std::cmp::Eq");
                let left = self.expr(left);
                let right = self.expr(right);
                let cmp = self.cmp_expr(&operand_ty, &left, &right);
                format!(
                    "match {cmp} {{ std::cmp::Ordering::Less => {}, std::cmp::Ordering::Equal => {}, std::cmp::Ordering::Greater => {} }}",
                    self.ordering_path(ty, "Less"),
                    self.ordering_path(ty, "Equal"),
                    self.ordering_path(ty, "Greater")
                )
            }
            IrExpr::Json {
                parse,
                args,
                prelude,
                ty: _,
                pretty: _,
            } => {
                let rendered: Vec<String> = args.iter().map(|arg| self.expr(arg)).collect();
                let prefix = self.module_prefix(*prelude);
                if *parse {
                    let first = if matches!(self.expr_ty(&args[0]), Ty::Str) {
                        format!("({}).as_str()", rendered[0])
                    } else {
                        format!("({}).0.as_str()", rendered[0])
                    };
                    format!("{prefix}json_parse({first})")
                } else if rendered.len() > 1 {
                    format!("{prefix}json_pretty(&{}, {})", rendered[0], rendered[1])
                } else {
                    format!("{prefix}json_stringify(&{})", rendered[0])
                }
            }
        }
    }

    /// A parenthesized `Bin`/`Un` expression used as a call argument needs no
    /// outer parentheses; Rust warns `unused_parens` there.
    fn usage_arg(&self, arg: &IrExpr, code: String) -> String {
        if self.usage_mode && matches!(arg, IrExpr::Bin { .. } | IrExpr::Un { .. }) {
            strip_outer_parens(&code)
        } else {
            code
        }
    }

    fn paren(&self, value: String) -> String {
        if value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '.')
        {
            value
        } else {
            format!("({value})")
        }
    }

    fn module_prefix(&self, module: ModuleId) -> String {
        if module == self.current {
            std::string::String::new()
        } else {
            format!("crate::{}::", package_of(self.program, module))
        }
    }

    /// Path to a function. `api` functions are emitted once at the crate root
    /// under their stable `<package>_<name>` symbol, not inside their module.
    fn fn_target(&self, module: ModuleId, name: &str) -> String {
        format!("{}{}", self.module_prefix(module), ident(name))
    }

    fn ordering_path(&self, ty: &Ty, variant: &str) -> String {
        match ty {
            Ty::Named(name, _) => {
                let prefix = self.module_prefix(name.module);
                if prefix.is_empty() {
                    format!("{}::{variant}", type_ident(&name.name))
                } else {
                    format!("{prefix}{}::{variant}", type_ident(&name.name))
                }
            }
            _ => format!("std::cmp::Ordering::{variant}"),
        }
    }

    fn list_literal(&mut self, items: &[IrExpr], ty: &Ty) -> String {
        let rendered: Vec<String> = items.iter().map(|item| self.expr(item)).collect();
        match ty {
            Ty::Array(..) => format!("[{}]", rendered.join(", ")),
            _ => format!("vec![{}]", rendered.join(", ")),
        }
    }

    fn new_variant(
        &mut self,
        target: &VariantRef,
        variant: &str,
        args: &[IrExpr],
        _ty: &Ty,
    ) -> String {
        let rendered: Vec<String> = args
            .iter()
            .map(|arg| {
                let code = self.expr(arg);
                self.usage_arg(arg, code)
            })
            .collect();
        match target {
            VariantRef::Option => {
                if variant == "Some" || variant == "some" {
                    format!("Some({})", rendered[0])
                } else {
                    "None".to_string()
                }
            }
            VariantRef::Result => {
                if variant == "Ok" || variant == "ok" {
                    format!("Ok({})", rendered[0])
                } else {
                    format!("Err({})", rendered[0])
                }
            }
            VariantRef::Enum { module, name } => {
                if self.prelude_id() == Some(*module)
                    && matches!(name.as_str(), "NumError" | "Rounding")
                {
                    return if rendered.is_empty() {
                        format!("crate::lt::{}::{}", type_ident(name), type_ident(variant))
                    } else {
                        format!(
                            "crate::lt::{}::{}({})",
                            type_ident(name),
                            type_ident(variant),
                            rendered.join(", ")
                        )
                    };
                }
                let prefix = self.module_prefix(*module);
                if rendered.is_empty() {
                    format!("{prefix}{}::{}", type_ident(name), type_ident(variant))
                } else {
                    format!(
                        "{prefix}{}::{}({})",
                        type_ident(name),
                        type_ident(variant),
                        rendered.join(", ")
                    )
                }
            }
        }
    }

    fn display_code(&mut self, ty: &Ty, code: &str) -> String {
        self.require_ty_bound(ty, "crate::lt::LtDisp");
        match ty {
            Ty::Bytes
            | Ty::Int
            | Ty::Fixed(_)
            | Ty::DecimalFixed { .. }
            | Ty::JsonNumber
            | Ty::Bool
            | Ty::Str
            | Ty::Text(_)
            | Ty::Named(..) => {
                format!("{}.to_string()", self.paren(code.to_string()))
            }
            _ => format!("{}.lt_disp()", self.paren(code.to_string())),
        }
    }

    fn require_builtin_bounds(
        &mut self,
        kind: Builtin,
        recv_ty: &Ty,
        result_ty: &Ty,
        arg_tys: &[Ty],
    ) {
        let _ = result_ty;
        use Builtin::*;
        match kind {
            ListPush | ListPop | ListMap | ListFilter | ListFold | ListAny | ListAll
            | ListEnumerate | ListReverse | ListConcat | ListSlice | ListTake | ListDrop
            | ListFlatMap | ListGet => {
                self.require_ty_bound(recv_ty, "std::clone::Clone");
            }
            ListUnique => {
                self.require_ty_bound(recv_ty, "std::clone::Clone");
                self.require_ty_bound(recv_ty, "std::cmp::PartialEq");
            }
            ListMin | ListMax => {
                self.require_ty_bound(recv_ty, "std::clone::Clone");
                self.require_ty_bound(recv_ty, "std::cmp::PartialOrd");
            }
            ArrayGet => {
                if let Ty::Array(inner, _) = recv_ty {
                    self.require_ty_bound(inner, "std::clone::Clone");
                }
            }
            ListSort => {
                self.require_ty_bound(recv_ty, "std::clone::Clone");
                self.require_ty_bound(recv_ty, "std::cmp::PartialOrd");
                self.require_ty_bound(recv_ty, "std::cmp::Eq");
            }
            ListSortBy => {
                self.require_ty_bound(recv_ty, "std::clone::Clone");
                if let Some(key_ty) = arg_tys.first() {
                    let key_ty = match key_ty {
                        Ty::Fn(_, ret) | Ty::FnPtr(_, ret) => ret.as_ref(),
                        other => other,
                    };
                    self.require_ty_bound(key_ty, "std::cmp::PartialOrd");
                    self.require_ty_bound(key_ty, "std::cmp::Eq");
                }
            }
            ListZip => {
                self.require_ty_bound(recv_ty, "std::clone::Clone");
                if let Some(other_ty) = arg_tys.first() {
                    self.require_ty_bound(other_ty, "std::clone::Clone");
                }
            }
            ListContains | ListIndexOf => {
                self.require_ty_bound(recv_ty, "std::cmp::PartialEq");
            }
            ListJoin => {
                self.require_ty_bound(recv_ty, "crate::lt::LtDisp");
            }
            MapGet | MapInsert | MapRemove | MapContainsKey | MapKeys | MapValues | MapEntries => {
                if let Ty::Map(key, _) = recv_ty {
                    self.require_ty_bound(key, "std::cmp::Ord");
                }
                self.require_ty_bound(recv_ty, "std::clone::Clone");
            }
            DictGet | DictInsert | DictRemove | DictKeys | DictValues | DictEntries
            | DictContainsKey => {
                self.require_ty_bound(recv_ty, "std::clone::Clone");
            }
            SetInsert
            | SetRemove
            | SetContains
            | SetUnion
            | SetIntersect
            | SetDifference
            | SetIsSubset
            | SetIsSuperset
            | SetSymmetricDifference
            | SetItems => {
                if let Ty::Set(inner) = recv_ty {
                    self.require_ty_bound(inner, "std::cmp::Ord");
                }
                self.require_ty_bound(recv_ty, "std::clone::Clone");
            }
            _ => {}
        }
    }

    fn builtin(
        &mut self,
        kind: Builtin,
        receiver: &IrExpr,
        recv_ty: &Ty,
        rendered: &[String],
        result_ty: &Ty,
    ) -> String {
        // A `*Mut` builtin consumes a uniquely owned local, so the receiver is
        // moved instead of cloned; a read-only builtin only borrows it, so a
        // plain local is used without cloning the whole collection.
        let recv = if let IrExpr::Var(name) = receiver {
            if self.is_wrapped(name) {
                self.require_ty_bound(recv_ty, "std::clone::Clone");
                format!("({}).borrow().clone()", ident(name))
            } else if kind.is_mut() || kind.borrows_receiver() {
                ident(name)
            } else {
                self.expr(receiver)
            }
        } else {
            self.expr(receiver)
        };
        let arg = |index: usize| rendered.get(index).cloned().unwrap_or_default();
        self.builtin_code(kind, &recv, recv_ty, result_ty, arg)
    }

    fn builtin_code(
        &mut self,
        kind: Builtin,
        recv: &str,
        recv_ty: &Ty,
        result_ty: &Ty,
        arg: impl Fn(usize) -> String,
    ) -> String {
        let utf8_receiver = matches!(recv_ty, Ty::Text(_));
        let text_kind = match recv_ty {
            Ty::Text(kind) => rs_text_name(*kind),
            _ => "utf8",
        };
        match kind {
            Builtin::BytesFromStr => format!("crate::lt::bytes_from_str(&({recv}))"),
            Builtin::BytesToStr => format!("crate::lt::bytes_to_str(&({recv}))"),
            Builtin::BytesLen => format!("crate::lt::bytes_len(&({recv}))"),
            Builtin::BytesGet => format!("crate::lt::bytes_get(&({recv}), {})", arg(0)),
            Builtin::BytesSlice => {
                format!("crate::lt::bytes_slice(&({recv}), {}, {})", arg(0), arg(1))
            }
            Builtin::BytesConcat => {
                format!("crate::lt::bytes_concat(&({recv}), &({}))", arg(0))
            }
            Builtin::TextLen => format!("crate::lt::{}_len(&({recv}))", text_kind),
            Builtin::TextSlice => format!(
                "crate::lt::{}_slice(&({recv}), {}, {})",
                text_kind,
                arg(0),
                arg(1)
            ),
            Builtin::TextGet => format!("crate::lt::{}_get(&({recv}), {})", text_kind, arg(0)),
            Builtin::TextChars => format!("crate::lt::{}_chars(&({recv}))", text_kind),
            Builtin::TextIndex => format!("crate::lt::{}_index(&({recv}), {})", text_kind, arg(0)),
            Builtin::TextConvert { from, to } => format!(
                "crate::lt::{}_to_{}(&({recv}))",
                rs_text_name(from),
                rs_text_name(to)
            ),
            Builtin::TextToBytes {
                from,
                endian,
                optional,
            } => {
                let suffix = match (from, endian) {
                    (TextType::Ascii, _) | (TextType::Utf8, _) => {
                        format!("{}_to_bytes", rs_text_name(from))
                    }
                    (TextType::Utf16, Some(true)) => "utf16_to_bytes_le".to_string(),
                    (TextType::Utf16, _) => "utf16_to_bytes_be".to_string(),
                    (TextType::Utf32, Some(true)) => "utf32_to_bytes_le".to_string(),
                    (TextType::Utf32, _) => "utf32_to_bytes_be".to_string(),
                };
                if optional {
                    format!("crate::lt::{suffix}(&({recv}))")
                } else {
                    let raw = match from {
                        TextType::Ascii => "ascii_bytes_raw",
                        TextType::Utf8 => "utf8_bytes_raw",
                        TextType::Utf16 if matches!(endian, Some(true)) => "utf16_bytes_le_raw",
                        TextType::Utf16 => "utf16_bytes_be_raw",
                        TextType::Utf32 if matches!(endian, Some(true)) => "utf32_bytes_le_raw",
                        TextType::Utf32 => "utf32_bytes_be_raw",
                    };
                    format!("crate::lt::{raw}(&({recv}))")
                }
            }
            Builtin::BytesToText { to, endian } => {
                let function = match (to, endian) {
                    (TextType::Ascii, _) => "bytes_to_ascii".to_string(),
                    (TextType::Utf8, _) => "bytes_to_utf8".to_string(),
                    (TextType::Utf16, Some(true)) => "bytes_to_utf16_le".to_string(),
                    (TextType::Utf16, _) => "bytes_to_utf16_be".to_string(),
                    (TextType::Utf32, Some(true)) => "bytes_to_utf32_le".to_string(),
                    (TextType::Utf32, _) => "bytes_to_utf32_be".to_string(),
                };
                format!("crate::lt::{function}(&({recv}))")
            }
            Builtin::LegacyStrToUtf8 => format!("crate::lt::Utf8({recv})"),
            Builtin::Utf8ToLegacyStr => format!("({recv}).0"),
            Builtin::StrLen => {
                if utf8_receiver {
                    format!("crate::lt::utf8_len(&({recv}))")
                } else {
                    format!("(({recv}).chars().count() as i64)")
                }
            }
            Builtin::StrChar => {
                if utf8_receiver {
                    format!("crate::lt::utf8_index(&({recv}), {})", arg(0))
                } else {
                    format!("crate::lt::str_char_at(&({recv}), {})", arg(0))
                }
            }
            Builtin::StrTrim => {
                if utf8_receiver {
                    format!("crate::lt::utf8_trim(&({recv}))")
                } else {
                    format!("({recv}).trim().to_string()")
                }
            }
            Builtin::StrTrimIndent => {
                if utf8_receiver {
                    format!("crate::lt::utf8_trim_indent(&({recv}))")
                } else {
                    format!("crate::lt::str_trim_indent(&{recv})")
                }
            }
            Builtin::StrLower => {
                if utf8_receiver {
                    format!("crate::lt::utf8_lower(&({recv}))")
                } else {
                    format!("({recv}).to_lowercase()")
                }
            }
            Builtin::StrUpper => {
                if utf8_receiver {
                    format!("crate::lt::utf8_upper(&({recv}))")
                } else {
                    format!("({recv}).to_uppercase()")
                }
            }
            Builtin::StrSplit => {
                if utf8_receiver {
                    format!("crate::lt::utf8_split(&({recv}), &({}))", arg(0))
                } else {
                    format!("crate::lt::str_split(&{recv}, &{})", arg(0))
                }
            }
            Builtin::StrStartsWith => {
                if utf8_receiver {
                    format!("crate::lt::utf8_starts_with(&({recv}), &({}))", arg(0))
                } else {
                    format!("({recv}).starts_with(&{})", arg(0))
                }
            }
            Builtin::StrEndsWith => {
                if utf8_receiver {
                    format!("crate::lt::utf8_ends_with(&({recv}), &({}))", arg(0))
                } else {
                    format!("({recv}).ends_with(&{})", arg(0))
                }
            }
            Builtin::StrContains => {
                if utf8_receiver {
                    format!("crate::lt::utf8_contains(&({recv}), &({}))", arg(0))
                } else {
                    format!("({recv}).contains(&{})", arg(0))
                }
            }
            Builtin::StrReplace => {
                if utf8_receiver {
                    format!(
                        "crate::lt::utf8_replace(&({recv}), &({}), &({}))",
                        arg(0),
                        arg(1)
                    )
                } else {
                    format!("({recv}).replace(&{}, &{})", arg(0), arg(1))
                }
            }
            Builtin::StrSlice => {
                if utf8_receiver {
                    format!("crate::lt::utf8_slice(&({recv}), {}, {})", arg(0), arg(1))
                } else {
                    format!("crate::lt::str_slice(&{recv}, {}, {})", arg(0), arg(1))
                }
            }
            Builtin::StrChars => {
                if utf8_receiver {
                    format!("crate::lt::utf8_chars(&({recv}))")
                } else {
                    format!("({recv}).chars().map(std::string::String::from).collect::<std::vec::Vec<_>>()")
                }
            }
            Builtin::StrParseInt => {
                if utf8_receiver {
                    format!("crate::lt::utf8_parse_int(&({recv}))")
                } else {
                    format!("crate::lt::parse_i64(&{recv})")
                }
            }
            Builtin::StrParseDecimal => {
                if utf8_receiver {
                    if let Ty::Option(inner) = result_ty {
                        if let Ty::DecimalFixed { scale, width } = inner.as_ref() {
                            let call = format!(
                                "crate::lt::decimal_fixed_parse(&({recv}).0, {scale}, {})",
                                width.bits()
                            );
                            return rs_decimal_wrap(result_ty, &call);
                        }
                    }
                    format!("crate::lt::decimal_parse(&({recv}).0)")
                } else {
                    format!("crate::lt::decimal_parse(&({recv}))")
                }
            }
            Builtin::StrParseBool => format!("crate::lt::utf8_parse_bool(&({recv}))"),
            Builtin::StrParseFixed(kind) => {
                let ty = fixed_module(kind);
                if kind.signed() {
                    format!(
                        "crate::lt::utf8_parse_i128(&({recv}), {}).map(|v| v as {ty})",
                        kind.bits()
                    )
                } else {
                    format!(
                        "crate::lt::utf8_parse_u128(&({recv}), {}).map(|v| v as {ty})",
                        kind.bits()
                    )
                }
            }
            Builtin::HexEncode => format!("crate::lt::hex_encode(&({recv}))"),
            Builtin::HexDecode => format!("crate::lt::hex_decode(&({recv}))"),
            Builtin::Base64Encode => format!("crate::lt::base64_encode(&({recv}))"),
            Builtin::Base64Decode => format!("crate::lt::base64_decode(&({recv}))"),
            Builtin::StrByteLen => format!("crate::lt::utf8_byte_len(&({recv}))"),
            Builtin::StrUtf16Len => format!("crate::lt::utf8_utf16_len(&({recv}))"),
            Builtin::StrFind => format!("crate::lt::utf8_find(&({recv}), &({}))", arg(0)),
            Builtin::StrLines => format!("crate::lt::utf8_lines(&({recv}))"),
            Builtin::StrRepeat => format!("crate::lt::utf8_repeat(&({recv}), {})", arg(0)),
            Builtin::IntAdd => format!("crate::lt::int_add({recv}, {})", arg(0)),
            Builtin::IntSub => format!("crate::lt::int_sub({recv}, {})", arg(0)),
            Builtin::IntMul => format!("crate::lt::int_mul({recv}, {})", arg(0)),
            Builtin::IntDiv => format!("crate::lt::int_div({recv}, {})", arg(0)),
            Builtin::IntRem => format!("crate::lt::int_rem({recv}, {})", arg(0)),
            Builtin::IntNeg => format!("crate::lt::int_neg({recv})"),
            Builtin::FixedAdd(k) => format!(
                "crate::lt::fixed::{}::add({recv}, {})",
                fixed_module(k),
                arg(0)
            ),
            Builtin::FixedSub(k) => format!(
                "crate::lt::fixed::{}::sub({recv}, {})",
                fixed_module(k),
                arg(0)
            ),
            Builtin::FixedMul(k) => format!(
                "crate::lt::fixed::{}::mul({recv}, {})",
                fixed_module(k),
                arg(0)
            ),
            Builtin::FixedDiv(k) => format!(
                "crate::lt::fixed::{}::div({recv}, {})",
                fixed_module(k),
                arg(0)
            ),
            Builtin::FixedRem(k) => format!(
                "crate::lt::fixed::{}::rem({recv}, {})",
                fixed_module(k),
                arg(0)
            ),
            Builtin::FixedNeg(k) => format!("crate::lt::fixed::{}::neg({recv})", fixed_module(k)),
            Builtin::FixedAbs(k) => format!("crate::lt::fixed::{}::abs({recv})", fixed_module(k)),
            Builtin::FixedBitAnd(k) => format!(
                "crate::lt::fixed::{}::bit_and({recv}, {})",
                fixed_module(k),
                arg(0)
            ),
            Builtin::FixedBitOr(k) => format!(
                "crate::lt::fixed::{}::bit_or({recv}, {})",
                fixed_module(k),
                arg(0)
            ),
            Builtin::FixedBitXor(k) => format!(
                "crate::lt::fixed::{}::bit_xor({recv}, {})",
                fixed_module(k),
                arg(0)
            ),
            Builtin::FixedBitNot(k) => {
                format!("crate::lt::fixed::{}::bit_not({recv})", fixed_module(k))
            }
            Builtin::FixedShl(k) => format!(
                "crate::lt::fixed::{}::shl({recv}, {})",
                fixed_module(k),
                arg(0)
            ),
            Builtin::FixedShr(k) => format!(
                "crate::lt::fixed::{}::shr({recv}, {})",
                fixed_module(k),
                arg(0)
            ),
            Builtin::FixedTo { to, .. } => format!("(({recv}) as {})", fixed_module(to)),
            Builtin::FixedTryTo { to, .. } => {
                format!("<{}>::try_from({recv}).ok()", fixed_module(to))
            }
            Builtin::BytesGetEndian {
                bits,
                signed,
                little,
            } => {
                let target = fixed_int_for(bits, signed)
                    .map(fixed_module)
                    .unwrap_or_else(|| "u8".to_string());
                format!(
                    "crate::lt::bytes_get_endian::<{target}>(&({recv}), {}, {little})",
                    arg(0)
                )
            }
            Builtin::BytesPutEndian {
                bits,
                signed,
                little,
            } => {
                let target = fixed_int_for(bits, signed)
                    .map(fixed_module)
                    .unwrap_or_else(|| "u8".to_string());
                format!(
                    "crate::lt::bytes_put_endian::<{target}>(&({recv}), {}, {}, {little})",
                    arg(0),
                    arg(1)
                )
            }
            Builtin::DecimalFromInt => format!("crate::lt::decimal_from_int({recv})"),
            Builtin::DecimalToInt => format!("crate::lt::decimal_to_int({recv})"),
            Builtin::DecimalScale => format!("crate::lt::decimal_scale({recv})"),
            Builtin::DecimalAdd => {
                format!("crate::lt::decimal_add({recv}, {})", arg(0))
            }
            Builtin::DecimalSub => {
                format!("crate::lt::decimal_sub({recv}, {})", arg(0))
            }
            Builtin::DecimalMul => {
                format!("crate::lt::decimal_mul({recv}, {})", arg(0))
            }
            Builtin::DecimalDiv => {
                format!("crate::lt::decimal_div({recv}, {})", arg(0))
            }
            Builtin::DecimalRem => {
                format!("crate::lt::decimal_rem({recv}, {})", arg(0))
            }
            Builtin::DecimalNeg => format!("crate::lt::decimal_neg({recv})"),
            Builtin::DecimalAbs => format!("crate::lt::decimal_abs({recv})"),
            Builtin::DecimalRound => {
                format!("crate::lt::decimal_round({recv}, {}, {})", arg(0), arg(1))
            }
            Builtin::DecimalAddRound => format!(
                "crate::lt::decimal_add_round({recv}, {}, {}, {})",
                arg(0),
                arg(1),
                arg(2)
            ),
            Builtin::DecimalSubRound => format!(
                "crate::lt::decimal_sub_round({recv}, {}, {}, {})",
                arg(0),
                arg(1),
                arg(2)
            ),
            Builtin::DecimalMulRound => format!(
                "crate::lt::decimal_mul_round({recv}, {}, {}, {})",
                arg(0),
                arg(1),
                arg(2)
            ),
            Builtin::DecimalDivRound => format!(
                "crate::lt::decimal_div_round({recv}, {}, {}, {})",
                arg(0),
                arg(1),
                arg(2)
            ),
            Builtin::DecimalFixedFromInt { scale, width, from } => {
                let call = if from == FixedInt::U128 {
                    format!(
                        "crate::lt::decimal_fixed_from_u128(({recv}) as u128, {scale}, {})",
                        width.bits()
                    )
                } else {
                    format!(
                        "crate::lt::decimal_fixed_from_int(({recv}) as i128, {scale}, {})",
                        width.bits()
                    )
                };
                rs_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedFromJsonNumber { scale, width } => {
                let call = format!(
                    "crate::lt::decimal_fixed_parse(&({recv}).0, {scale}, {})",
                    width.bits()
                );
                rs_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedAdd { width, .. } => {
                let call = format!(
                    "crate::lt::decimal_fixed_add(({recv}).0 as i128, ({}).0 as i128, {})",
                    arg(0),
                    width.bits()
                );
                rs_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedSub { width, .. } => {
                let call = format!(
                    "crate::lt::decimal_fixed_sub(({recv}).0 as i128, ({}).0 as i128, {})",
                    arg(0),
                    width.bits()
                );
                rs_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedMul { width, .. } => {
                let call = format!(
                    "crate::lt::decimal_fixed_mul(({recv}).0 as i128, ({}).0 as i128, {})",
                    arg(0),
                    width.bits()
                );
                rs_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedDiv { scale, width } => {
                let call = format!(
                    "crate::lt::decimal_fixed_div(({recv}).0 as i128, ({}).0 as i128, {scale}, {})",
                    arg(0),
                    width.bits()
                );
                rs_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedRem { width, .. } => {
                let call = format!(
                    "crate::lt::decimal_fixed_rem(({recv}).0 as i128, ({}).0 as i128, {})",
                    arg(0),
                    width.bits()
                );
                rs_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedNeg { width, .. } => {
                let call = format!(
                    "crate::lt::decimal_fixed_neg(({recv}).0 as i128, {})",
                    width.bits()
                );
                rs_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedAbs { width, .. } => {
                let call = format!(
                    "crate::lt::decimal_fixed_abs(({recv}).0 as i128, {})",
                    width.bits()
                );
                rs_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedRound {
                from_scale,
                to_scale,
                to_width,
                ..
            } => {
                let call = format!(
                    "crate::lt::decimal_fixed_round(({recv}).0 as i128, {from_scale}, {to_scale}, {}, {})",
                    to_width.bits(),
                    arg(0)
                );
                rs_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedAddRound {
                s1,
                s2,
                to_scale,
                to_width,
                ..
            } => {
                let call = format!(
                    "crate::lt::decimal_fixed_add_round(({recv}).0 as i128, ({}).0 as i128, {s1}, {s2}, {to_scale}, {}, {})",
                    arg(0),
                    to_width.bits(),
                    arg(1)
                );
                rs_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedSubRound {
                s1,
                s2,
                to_scale,
                to_width,
                ..
            } => {
                let call = format!(
                    "crate::lt::decimal_fixed_sub_round(({recv}).0 as i128, ({}).0 as i128, {s1}, {s2}, {to_scale}, {}, {})",
                    arg(0),
                    to_width.bits(),
                    arg(1)
                );
                rs_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedMulRound {
                s1,
                s2,
                to_scale,
                to_width,
                ..
            } => {
                let call = format!(
                    "crate::lt::decimal_fixed_mul_round(({recv}).0 as i128, ({}).0 as i128, {s1}, {s2}, {to_scale}, {}, {})",
                    arg(0),
                    to_width.bits(),
                    arg(1)
                );
                rs_decimal_wrap(result_ty, &call)
            }
            Builtin::DecimalFixedDivRound {
                s1,
                s2,
                to_scale,
                to_width,
                ..
            } => {
                let call = format!(
                    "crate::lt::decimal_fixed_div_round(({recv}).0 as i128, ({}).0 as i128, {s1}, {s2}, {to_scale}, {}, {})",
                    arg(0),
                    to_width.bits(),
                    arg(1)
                );
                rs_decimal_wrap(result_ty, &call)
            }
            Builtin::JsonNumber => format!("crate::lt::json_number_parse(&({recv}).0)"),
            Builtin::ListLen => format!("(({recv}).len() as u64)"),
            Builtin::ArrayLen => format!("(({recv}).len() as u64)"),
            Builtin::ListGet => format!("({recv}).get({} as usize).cloned()", arg(0)),
            Builtin::ArrayGet => {
                format!("({recv}).get({} as usize).cloned()", arg(0))
            }
            Builtin::ListPush => {
                let list_value = self.helper_local("list_value");
                format!("{{ let mut {list_value} = ({recv}).clone(); {list_value}.push({}); {list_value} }}", arg(0))
            }
            Builtin::ListPushMut => {
                let list_value = self.helper_local("list_value");
                format!(
                    "{{ let mut {list_value} = {recv}; {list_value}.push({}); {list_value} }}",
                    arg(0)
                )
            }
            Builtin::ListPop => format!("({recv}).last().cloned()"),
            Builtin::ListMap => {
                let callback = self.helper_local("callback");
                let item = self.helper_local("item");
                format!(
                    "{{ let {callback} = {}; ({recv}).iter().cloned().map(|{item}| {callback}({item})).collect::<std::vec::Vec<_>>() }}",
                    arg(0)
                )
            }
            Builtin::ListFilter => {
                let callback = self.helper_local("callback");
                let item = self.helper_local("item");
                format!(
                    "{{ let {callback} = {}; ({recv}).iter().cloned().filter(|{item}| {callback}({item}.clone())).collect::<std::vec::Vec<_>>() }}",
                    arg(0)
                )
            }
            Builtin::ListFold => {
                let callback = self.helper_local("callback");
                let accumulator = self.helper_local("accumulator");
                let item = self.helper_local("item");
                format!(
                    "{{ let {callback} = {}; ({recv}).iter().cloned().fold({}, |{accumulator}, {item}| {callback}({accumulator}, {item})) }}",
                    arg(1), arg(0)
                )
            }
            Builtin::ListAny => {
                let callback = self.helper_local("callback");
                let item = self.helper_local("item");
                format!(
                    "{{ let {callback} = {}; ({recv}).iter().cloned().any(|{item}| {callback}({item})) }}",
                    arg(0)
                )
            }
            Builtin::ListAll => {
                let callback = self.helper_local("callback");
                let item = self.helper_local("item");
                format!(
                    "{{ let {callback} = {}; ({recv}).iter().cloned().all(|{item}| {callback}({item})) }}",
                    arg(0)
                )
            }
            Builtin::ListSort => {
                let list_value = self.helper_local("list_value");
                format!(
                    "{{ let mut {list_value} = ({recv}).clone(); {list_value}.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)); {list_value} }}"
                )
            }
            Builtin::ListSortBy => {
                let callback = self.helper_local("callback");
                let list_value = self.helper_local("list_value");
                format!(
                    "{{ let {callback} = {}; let mut {list_value} = ({recv}).clone(); {list_value}.sort_by(|a, b| {callback}(a.clone()).partial_cmp(&{callback}(b.clone())).unwrap_or(std::cmp::Ordering::Equal)); {list_value} }}",
                    arg(0)
                )
            }
            Builtin::ListEnumerate => {
                let entry = list_elem(result_ty);
                let entry_ty = self.type_ctor(&entry);
                let (first, second) = entry_fields(&entry);
                format!(
                    "({recv}).iter().cloned().enumerate().map(|(i, x)| {entry_ty} {{ {}: i as u64, {}: x }}).collect::<std::vec::Vec<_>>()",
                    ident(&first),
                    ident(&second)
                )
            }
            Builtin::ListZip => {
                let entry = list_elem(result_ty);
                let entry_ty = self.type_ctor(&entry);
                let (first, second) = entry_fields(&entry);
                format!(
                    "({recv}).iter().cloned().zip(({}).iter().cloned()).map(|(a, b)| {entry_ty} {{ {}: a, {}: b }}).collect::<std::vec::Vec<_>>()",
                    arg(0),
                    ident(&first),
                    ident(&second)
                )
            }
            Builtin::ListReverse => {
                format!("({recv}).iter().rev().cloned().collect::<std::vec::Vec<_>>()")
            }
            Builtin::ListConcat => {
                let list_value = self.helper_local("list_value");
                format!("{{ let mut {list_value} = ({recv}).clone(); {list_value}.extend({}); {list_value} }}", arg(0))
            }
            Builtin::ListSlice => {
                let items = self.helper_local("items");
                let length = self.helper_local("len");
                let start = self.helper_local("start");
                let end = self.helper_local("end");
                format!(
                    "{{ let {items} = &({recv}); let {length} = {items}.len() as u64; let {start} = ({arg0}).min({length}) as usize; let {end} = ({arg1}).min({length}) as usize; if {start} > {end} {{ std::vec::Vec::new() }} else {{ {items}[{start}..{end}].to_vec() }} }}",
                    arg0 = arg(0),
                    arg1 = arg(1)
                )
            }
            Builtin::ListTake => {
                let items = self.helper_local("items");
                let count = self.helper_local("count");
                format!(
                    "{{ let {items} = &({recv}); let {count} = ({}).min({items}.len() as u64) as usize; {items}[..{count}].to_vec() }}",
                    arg(0)
                )
            }
            Builtin::ListDrop => {
                let items = self.helper_local("items");
                let count = self.helper_local("count");
                format!(
                    "{{ let {items} = &({recv}); let {count} = ({}).min({items}.len() as u64) as usize; {items}[{count}..].to_vec() }}",
                    arg(0)
                )
            }
            Builtin::ListFlatMap => {
                let callback = self.helper_local("callback");
                let items = self.helper_local("items");
                let item = self.helper_local("item");
                let out = self.helper_local("out");
                format!(
                    "{{ let {callback} = {}; let {items} = &({recv}); let mut {out} = std::vec::Vec::new(); for {item} in {items}.iter().cloned() {{ {out}.extend({callback}({item})); }} {out} }}",
                    arg(0)
                )
            }
            Builtin::ListUnique => {
                let items = self.helper_local("items");
                let item = self.helper_local("item");
                let seen = self.helper_local("seen");
                let out = self.helper_local("out");
                format!(
                    "{{ let {items} = &({recv}); let mut {out} = std::vec::Vec::new(); for {item} in {items}.iter().cloned() {{ if !{out}.iter().any(|{seen}| *{seen} == {item}) {{ {out}.push({item}); }} }} {out} }}"
                )
            }
            Builtin::ListMin => {
                let items = self.helper_local("items");
                let index = self.helper_local("index");
                let best = self.helper_local("best");
                format!(
                    "{{ let {items} = &({recv}); if {items}.is_empty() {{ None }} else {{ let mut {best} = 0usize; for {index} in 1..{items}.len() {{ if {items}[{index}] < {items}[{best}] {{ {best} = {index}; }} }} Some({items}[{best}].clone()) }} }}"
                )
            }
            Builtin::ListMax => {
                let items = self.helper_local("items");
                let index = self.helper_local("index");
                let best = self.helper_local("best");
                format!(
                    "{{ let {items} = &({recv}); if {items}.is_empty() {{ None }} else {{ let mut {best} = 0usize; for {index} in 1..{items}.len() {{ if {items}[{index}] > {items}[{best}] {{ {best} = {index}; }} }} Some({items}[{best}].clone()) }} }}"
                )
            }
            Builtin::ListContains => format!("({recv}).contains(&{})", arg(0)),
            Builtin::ListIndexOf => {
                let item = self.helper_local("item");
                format!(
                    "({recv}).iter().position(|{item}| *{item} == {}).map(|index| index as u64)",
                    arg(0)
                )
            }
            Builtin::ListJoin => {
                let elem_ty = match recv_ty {
                    Ty::List(inner) => inner.as_ref().clone(),
                    _ => Ty::Error,
                };
                if matches!(elem_ty, Ty::Text(_)) {
                    format!("crate::lt::utf8_join(&({recv}), &({}))", arg(0))
                } else {
                    let item = self.helper_local("item");
                    format!(
                        "({recv}).iter().map(|{item}| {item}.lt_disp()).collect::<std::vec::Vec<_>>().join(&{})",
                        arg(0)
                    )
                }
            }
            Builtin::MapLen | Builtin::DictLen | Builtin::SetLen => {
                format!("(({recv}).len() as u64)")
            }
            Builtin::MapGet => format!("({recv}).get(&{}).cloned()", arg(0)),
            Builtin::DictGet => format!("({recv}).get_cloned(&{})", arg(0)),
            Builtin::MapInsert => {
                let map_value = self.helper_local("map_value");
                format!(
                    "{{ let mut {map_value} = ({recv}).clone(); {map_value}.insert({}, {}); {map_value} }}",
                    arg(0), arg(1)
                )
            }
            Builtin::MapInsertMut => {
                let map_value = self.helper_local("map_value");
                format!(
                    "{{ let mut {map_value} = {recv}; {map_value}.insert({}, {}); {map_value} }}",
                    arg(0),
                    arg(1)
                )
            }
            Builtin::DictInsert => {
                let dict_value = self.helper_local("dict_value");
                format!(
                    "{{ let mut {dict_value} = ({recv}).clone(); {dict_value} = {dict_value}.insert({}, {}); {dict_value} }}",
                    arg(0), arg(1)
                )
            }
            Builtin::DictInsertMut => {
                let dict_value = self.helper_local("dict_value");
                format!(
                    "{{ let {dict_value} = {recv}; {dict_value}.insert({}, {}) }}",
                    arg(0),
                    arg(1)
                )
            }
            Builtin::MapRemove => {
                let map_value = self.helper_local("map_value");
                format!("{{ let mut {map_value} = ({recv}).clone(); {map_value}.remove(&{}); {map_value} }}", arg(0))
            }
            Builtin::MapRemoveMut => {
                let map_value = self.helper_local("map_value");
                format!(
                    "{{ let mut {map_value} = {recv}; {map_value}.remove(&{}); {map_value} }}",
                    arg(0)
                )
            }
            Builtin::DictRemove => {
                let dict_value = self.helper_local("dict_value");
                format!("{{ let mut {dict_value} = ({recv}).clone(); {dict_value} = {dict_value}.remove(&{}); {dict_value} }}", arg(0))
            }
            Builtin::DictRemoveMut => {
                let dict_value = self.helper_local("dict_value");
                format!(
                    "{{ let {dict_value} = {recv}; {dict_value}.remove(&{}) }}",
                    arg(0)
                )
            }
            Builtin::MapKeys => format!("({recv}).keys().cloned().collect::<std::vec::Vec<_>>()"),
            Builtin::MapValues => {
                format!("({recv}).values().cloned().collect::<std::vec::Vec<_>>()")
            }
            Builtin::DictKeys => format!("({recv}).keys()"),
            Builtin::DictValues => format!("({recv}).values()"),
            Builtin::MapContainsKey => format!("({recv}).contains_key(&{})", arg(0)),
            Builtin::DictContainsKey => format!("({recv}).get(&{}).is_some()", arg(0)),
            Builtin::SetInsert => {
                let set_value = self.helper_local("set_value");
                format!("{{ let mut {set_value} = ({recv}).clone(); {set_value}.insert({}); {set_value} }}", arg(0))
            }
            Builtin::SetRemove => {
                let set_value = self.helper_local("set_value");
                format!("{{ let mut {set_value} = ({recv}).clone(); {set_value}.remove(&{}); {set_value} }}", arg(0))
            }
            Builtin::SetContains => format!("({recv}).contains(&{})", arg(0)),
            Builtin::SetUnion => {
                format!(
                    "({recv}).union(&{}).cloned().collect::<std::collections::BTreeSet<_>>()",
                    arg(0)
                )
            }
            Builtin::SetIntersect => {
                format!("({recv}).intersection(&{}).cloned().collect::<std::collections::BTreeSet<_>>()", arg(0))
            }
            Builtin::SetDifference => {
                format!(
                    "({recv}).difference(&{}).cloned().collect::<std::collections::BTreeSet<_>>()",
                    arg(0)
                )
            }
            Builtin::SetIsSubset => format!("({recv}).is_subset(&{})", arg(0)),
            Builtin::SetIsSuperset => format!("({recv}).is_superset(&{})", arg(0)),
            Builtin::SetSymmetricDifference => format!(
                "({recv}).symmetric_difference(&{}).cloned().collect::<std::collections::BTreeSet<_>>()",
                arg(0)
            ),
            Builtin::SetItems => format!("({recv}).iter().cloned().collect::<std::vec::Vec<_>>()"),
            Builtin::MapEntries | Builtin::DictEntries => {
                let entry = list_elem(result_ty);
                let entry_ty = self.type_ctor(&entry);
                let (first, second) = entry_fields(&entry);
                if matches!(kind, Builtin::DictEntries) {
                    format!(
                        "({recv}).entries.iter().map(|(k, v)| {entry_ty} {{ {}: k.clone(), {}: v.clone() }}).collect::<std::vec::Vec<_>>()",
                        ident(&first),
                        ident(&second)
                    )
                } else {
                    format!(
                        "({recv}).iter().map(|(k, v)| {entry_ty} {{ {}: k.clone(), {}: v.clone() }}).collect::<std::vec::Vec<_>>()",
                        ident(&first),
                        ident(&second)
                    )
                }
            }
            Builtin::OptionIsSome => {
                format!("({recv}).is_some()")
            }
            Builtin::OptionIsNone => {
                format!("({recv}).is_none()")
            }
            Builtin::OptionUnwrapOr => {
                format!("({recv}).unwrap_or({})", arg(0))
            }
            Builtin::OptionMap => {
                let callback = self.helper_local("callback");
                let item = self.helper_local("item");
                format!(
                    "{{ let {callback} = {}; ({recv}).map(|{item}| {callback}({item})) }}",
                    arg(0)
                )
            }
            Builtin::OptionAndThen => {
                let callback = self.helper_local("callback");
                let item = self.helper_local("item");
                format!(
                    "{{ let {callback} = {}; ({recv}).and_then(|{item}| {callback}({item})) }}",
                    arg(0)
                )
            }
            Builtin::OptionOkOr => format!("({recv}).ok_or({})", arg(0)),
            Builtin::OptionFilter => {
                let callback = self.helper_local("callback");
                let item = self.helper_local("item");
                let inner = match recv_ty {
                    Ty::Option(inner) => (**inner).clone(),
                    _ => Ty::Error,
                };
                self.require_ty_bound(&inner, "std::clone::Clone");
                format!(
                    "{{ let {callback} = {}; ({recv}).filter(|{item}| {callback}(({item}).clone())) }}",
                    arg(0)
                )
            }
            Builtin::OptionOrElse => {
                let callback = self.helper_local("callback");
                format!("{{ let {callback} = {}; ({recv}).or_else(|| {callback}()) }}", arg(0))
            }
            Builtin::ResultIsOk => {
                format!("({recv}).is_ok()")
            }
            Builtin::ResultIsErr => {
                format!("({recv}).is_err()")
            }
            Builtin::ResultUnwrapOr => {
                format!("({recv}).unwrap_or({})", arg(0))
            }
            Builtin::ResultMap => {
                let callback = self.helper_local("callback");
                let item = self.helper_local("item");
                format!(
                    "{{ let {callback} = {}; ({recv}).map(|{item}| {callback}({item})) }}",
                    arg(0)
                )
            }
            Builtin::ResultMapErr => {
                let callback = self.helper_local("callback");
                let error_value = self.helper_local("error_value");
                format!(
                    "{{ let {callback} = {}; ({recv}).map_err(|{error_value}| {callback}({error_value})) }}",
                    arg(0)
                )
            }
            Builtin::ResultAndThen => {
                let callback = self.helper_local("callback");
                let item = self.helper_local("item");
                format!(
                    "{{ let {callback} = {}; ({recv}).and_then(|{item}| {callback}({item})) }}",
                    arg(0)
                )
            }
            Builtin::ResultOrElse => {
                let callback = self.helper_local("callback");
                let item = self.helper_local("item");
                format!(
                    "{{ let {callback} = {}; ({recv}).or_else(|{item}| {callback}({item})) }}",
                    arg(0)
                )
            }
            Builtin::ResultUnwrapOrElse => {
                let callback = self.helper_local("callback");
                let item = self.helper_local("item");
                format!(
                    "{{ let {callback} = {}; ({recv}).unwrap_or_else(|{item}| {callback}({item})) }}",
                    arg(0)
                )
            }
        }
    }

    fn binary(&self, op: BinOp, left: &str, right: &str, ty: &Ty) -> String {
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                if matches!(ty, Ty::Int) {
                    let method = match op {
                        BinOp::Add => "wrapping_add",
                        BinOp::Sub => "wrapping_sub",
                        BinOp::Mul => "wrapping_mul",
                        BinOp::Div => "wrapping_div",
                        _ => "wrapping_rem",
                    };
                    return format!("({left}).{method}({right})");
                }
                let symbol = match op {
                    BinOp::Add => "+",
                    BinOp::Sub => "-",
                    BinOp::Mul => "*",
                    BinOp::Div => "/",
                    _ => "%",
                };
                format!("({left} {symbol} {right})")
            }
            BinOp::Eq => format!("({left} == {right})"),
            BinOp::Ne => format!("({left} != {right})"),
            BinOp::Lt => format!("({left} < {right})"),
            BinOp::Le => format!("({left} <= {right})"),
            BinOp::Gt => format!("({left} > {right})"),
            BinOp::Ge => format!("({left} >= {right})"),
            BinOp::And => format!("({left} && {right})"),
            BinOp::Or => format!("({left} || {right})"),
        }
    }

    /// Allocate a readable local for an inline helper block, avoiding source
    /// names in scope and earlier helpers in the same function.
    fn helper_local(&mut self, base: &str) -> String {
        let mut candidate = base.to_string();
        let mut suffix = 2usize;
        while self.vars.contains_key(&candidate)
            || self.helper_names.contains(&candidate)
            || self.module_name_taken(&candidate)
        {
            candidate = format!("{base}_{suffix}");
            suffix += 1;
        }
        self.helper_names.insert(candidate.clone());
        candidate
    }

    /// Whether a module-level declaration already uses `name`, so an inline
    /// helper must not shadow it.
    fn module_name_taken(&self, name: &str) -> bool {
        let Some(module) = self.program.modules.get(self.current) else {
            return false;
        };
        module
            .functions
            .iter()
            .any(|function| ident(&function.name) == name)
            || module
                .bindings
                .iter()
                .any(|binding| format!("bind_{}", ident(&binding.name)) == name)
            || module
                .structs
                .iter()
                .any(|strukt| type_ident(&strukt.name) == name)
            || module
                .enums
                .iter()
                .any(|enumeration| type_ident(&enumeration.name) == name)
    }

    /// True when `name` is a capture snapshot that some lambda assigns.
    fn is_wrapped(&self, name: &str) -> bool {
        self.wrapped
            .get(&self.current)
            .is_some_and(|names| names.contains(name))
            && self.vars.contains_key(name)
    }

    /// Whether this `let` declares a capture snapshot that must be wrapped.
    fn wraps_capture(&self, name: &str) -> bool {
        self.wrapped
            .get(&self.current)
            .is_some_and(|names| names.contains(name))
    }

    fn lambda(&mut self, params: &[IrParam], body: &IrLambdaBody) -> String {
        let rendered = params
            .iter()
            .map(|param| format!("{}: {}", ident(&param.name), self.ty(&param.ty)))
            .collect::<std::vec::Vec<_>>()
            .join(", ");
        // A nested closure must not move a wrapped snapshot out of the
        // enclosing `Fn` closure's environment: clone the `Rc` first.
        let clones = if self.lambda_depth > 0 {
            let mut names: Vec<String> = body_refs(body)
                .into_iter()
                .filter(|name| self.is_wrapped(name))
                .collect();
            names.sort();
            names
        } else {
            std::vec::Vec::new()
        };
        let saved = self.vars.clone();
        for param in params {
            self.vars.insert(param.name.clone(), param.ty.clone());
        }
        self.lambda_depth += 1;
        let result = match body {
            IrLambdaBody::Expr(expr) => {
                let value = self.expr(expr);
                format!("std::rc::Rc::new(move |{rendered}| {value})")
            }
            IrLambdaBody::Block(block) => {
                let body = self.block_expr(block);
                format!("std::rc::Rc::new(move |{rendered}| {body})")
            }
        };
        self.lambda_depth -= 1;
        self.vars = saved;
        if clones.is_empty() {
            result
        } else {
            let mut prelude = std::string::String::from("{ ");
            for name in clones {
                prelude.push_str(&format!(
                    "let {} = std::rc::Rc::clone(&{}); ",
                    ident(&name),
                    ident(&name)
                ));
            }
            format!("{prelude}{result} }}")
        }
    }

    fn declare_pattern_bindings(&mut self, pattern: &IrPattern) {
        match pattern {
            IrPattern::Binding { name, ty } => {
                self.vars.insert(name.clone(), ty.clone());
            }
            IrPattern::Struct { fields, .. } => {
                for (_, _, child) in fields {
                    self.declare_pattern_bindings(child);
                }
            }
            IrPattern::Variant { args, .. } => {
                for child in args {
                    self.declare_pattern_bindings(child);
                }
            }
            IrPattern::Wildcard | IrPattern::Literal { .. } => {}
        }
    }

    /// Render an arm pattern and collect structural guard conditions for
    /// literal patterns Rust cannot express directly (Utf8, Bytes, Decimal,
    /// JsonNumber). Non-primitive literals bind a helper local in the pattern
    /// and compare it in the guard; bindings and nesting stay intact.
    fn pattern_with_guards(&mut self, pattern: &IrPattern, ty: &Ty) -> (String, Vec<String>) {
        match pattern {
            IrPattern::Wildcard => ("_".to_string(), Vec::new()),
            IrPattern::Literal { value, .. } => match value {
                IrExpr::Bool(value) => (value.to_string(), Vec::new()),
                IrExpr::Int(value) => (int_literal(*value), Vec::new()),
                IrExpr::FixedInt { ty, bits } => (fixed_literal(*ty, *bits), Vec::new()),
                _ => {
                    let local = self.helper_local("lit");
                    let lit_code = self.expr(value);
                    (local.clone(), vec![format!("({local} == {lit_code})")])
                }
            },
            IrPattern::Binding { name, ty } => {
                self.vars.insert(name.clone(), ty.clone());
                (ident(name), Vec::new())
            }
            IrPattern::Struct {
                ty: struct_ty,
                fields,
            } => {
                let name = self.ty(struct_ty);
                let prefix = name;
                let mut rendered = Vec::new();
                let mut guards = Vec::new();
                for (field_name, field_ty, child) in fields {
                    let (child_pattern, child_guards) = self.pattern_with_guards(child, field_ty);
                    rendered.push(format!("{}: {}", ident(field_name), child_pattern));
                    guards.extend(child_guards);
                }
                let mut rendered = rendered.join(", ");
                let total = match struct_ty {
                    Ty::Named(name, _) => self
                        .program
                        .modules
                        .iter()
                        .find(|m| m.id == name.module)
                        .and_then(|m| m.structs.iter().find(|s| s.name == name.name))
                        .map(|s| s.fields.len())
                        .unwrap_or(fields.len()),
                    _ => fields.len(),
                };
                if fields.len() < total {
                    if !rendered.is_empty() {
                        rendered.push_str(", ");
                    }
                    rendered.push_str("..");
                }
                (format!("{prefix} {{ {rendered} }}"), guards)
            }
            IrPattern::Variant { variant, args, .. } => match ty {
                Ty::Option(_) => {
                    if variant == "Some" || variant == "some" {
                        let (inner, guards) = self.pattern_with_guards(&args[0], &option_inner(ty));
                        (format!("Some({inner})"), guards)
                    } else {
                        ("None".to_string(), Vec::new())
                    }
                }
                Ty::Result(_, _) => {
                    if variant == "Ok" || variant == "ok" {
                        let (inner, guards) = self.pattern_with_guards(&args[0], &result_ok(ty));
                        (format!("Ok({inner})"), guards)
                    } else {
                        let (inner, guards) = self.pattern_with_guards(&args[0], &result_err(ty));
                        (format!("Err({inner})"), guards)
                    }
                }
                Ty::Named(name, _) => {
                    if self.prelude_id() == Some(name.module)
                        && matches!(name.name.as_str(), "NumError" | "Rounding")
                    {
                        return (
                            format!(
                                "crate::lt::{}::{}",
                                type_ident(&name.name),
                                type_ident(variant)
                            ),
                            Vec::new(),
                        );
                    }
                    let (_, payload) = self.variant_info(ty, variant);
                    let prefix = self.module_prefix(name.module);
                    let path = if prefix.is_empty() {
                        format!("{}::{}", type_ident(&name.name), type_ident(variant))
                    } else {
                        format!(
                            "{prefix}{}::{}",
                            type_ident(&name.name),
                            type_ident(variant)
                        )
                    };
                    if payload.is_empty() {
                        (path, Vec::new())
                    } else {
                        let mut rendered = Vec::new();
                        let mut guards = Vec::new();
                        for (index, child) in args.iter().enumerate() {
                            let payload_ty = payload.get(index).unwrap_or(&Ty::Error);
                            let (child_pattern, child_guards) =
                                self.pattern_with_guards(child, payload_ty);
                            rendered.push(child_pattern);
                            guards.extend(child_guards);
                        }
                        (format!("{path}({})", rendered.join(", ")), guards)
                    }
                }
                _ => ("_".to_string(), Vec::new()),
            },
        }
    }

    fn variant_info(&self, ty: &Ty, variant: &str) -> (usize, Vec<Ty>) {
        match ty {
            Ty::Option(inner) => {
                if variant == "Some" || variant == "some" {
                    (1, vec![inner.as_ref().clone()])
                } else {
                    (0, std::vec::Vec::new())
                }
            }
            Ty::Result(ok, err) => {
                if variant == "Ok" || variant == "ok" {
                    (0, vec![ok.as_ref().clone()])
                } else {
                    (1, vec![err.as_ref().clone()])
                }
            }
            Ty::Named(name, args) => self
                .program
                .modules
                .iter()
                .find(|m| m.id == name.module)
                .and_then(|m| m.enums.iter().find(|e| e.name == name.name))
                .and_then(|decl| {
                    let subst: HashMap<String, Ty> = decl
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    decl.variants
                        .iter()
                        .position(|v| v.name == variant)
                        .map(|index| {
                            let payload = decl.variants[index]
                                .payload
                                .iter()
                                .map(|payload| substitute(payload, &subst))
                                .collect();
                            (index, payload)
                        })
                })
                .unwrap_or((0, std::vec::Vec::new())),
            _ => (0, std::vec::Vec::new()),
        }
    }

    /* --- API root ------------------------------------------------------ */

    fn json_module(&mut self) -> String {
        JSON_MODULE.to_string()
    }
}

fn cargo_toml() -> String {
    "[package]\nname = \"lingua_tungga_out\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[lib]\npath = \"src/lib.rs\"\ncrate-type = [\"rlib\"]\n[workspace]\n".to_string()
}

fn entry_fields(ty: &Ty) -> (String, String) {
    match ty {
        Ty::Named(name, _) if name.name == "Entry" => ("key".to_string(), "value".to_string()),
        _ => ("first".to_string(), "second".to_string()),
    }
}

fn option_inner(ty: &Ty) -> Ty {
    match ty {
        Ty::Option(inner) => inner.as_ref().clone(),
        _ => Ty::Error,
    }
}

/// Capture snapshots that a lambda body writes, per module. The snapshot is
/// declared in the enclosing function, so the write set spans both the lambda
/// and any nested lambda sharing the same snapshot.
fn collect_wrapped(program: &IrProgram) -> HashMap<ModuleId, HashSet<String>> {
    let mut out = HashMap::new();
    for module in &program.modules {
        let snapshots: HashSet<String> = module.capture_snapshots.iter().cloned().collect();
        let mut captures = HashSet::new();
        let mut refs = HashSet::new();
        for function in &module.functions {
            walk_block(&function.body, 0, &snapshots, &mut captures, &mut refs);
        }
        for test in &module.tests {
            walk_block(&test.body, 0, &snapshots, &mut captures, &mut refs);
        }
        for binding in &module.bindings {
            walk_expr(&binding.value, 0, &snapshots, &mut captures, &mut refs);
        }
        out.insert(module.id, captures);
    }
    out
}

fn walk_block(
    block: &IrBlock,
    depth: usize,
    snapshots: &HashSet<String>,
    captures: &mut HashSet<String>,
    refs: &mut HashSet<String>,
) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Let { value, .. } => walk_expr(value, depth, snapshots, captures, refs),
            IrStmt::Assign { name, value } => {
                refs.insert(name.clone());
                if depth > 0 && snapshots.contains(name) {
                    captures.insert(name.clone());
                }
                walk_expr(value, depth, snapshots, captures, refs);
            }
            IrStmt::Return(Some(value)) => walk_expr(value, depth, snapshots, captures, refs),
            IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => {}
            IrStmt::For { iter, body, .. } => {
                walk_expr(iter, depth, snapshots, captures, refs);
                walk_block(body, depth, snapshots, captures, refs);
            }
            IrStmt::While { cond, body } => {
                walk_expr(cond, depth, snapshots, captures, refs);
                walk_block(body, depth, snapshots, captures, refs);
            }
            IrStmt::Expr(expr) => walk_expr(expr, depth, snapshots, captures, refs),
        }
    }
}

fn walk_expr(
    expr: &IrExpr,
    depth: usize,
    snapshots: &HashSet<String>,
    captures: &mut HashSet<String>,
    refs: &mut HashSet<String>,
) {
    match expr {
        IrExpr::Var(name) => {
            refs.insert(name.clone());
        }
        IrExpr::List { items, .. } => {
            for item in items {
                walk_expr(item, depth, snapshots, captures, refs);
            }
        }
        IrExpr::DictLit { entries, .. } => {
            for (key, value) in entries {
                walk_expr(key, depth, snapshots, captures, refs);
                walk_expr(value, depth, snapshots, captures, refs);
            }
        }
        IrExpr::OrdCmp { left, right, .. } => {
            walk_expr(left, depth, snapshots, captures, refs);
            walk_expr(right, depth, snapshots, captures, refs);
        }
        IrExpr::CallValue { callee, args, .. } => {
            walk_expr(callee, depth, snapshots, captures, refs);
            for arg in args {
                walk_expr(arg, depth, snapshots, captures, refs);
            }
        }
        IrExpr::MapFrom { entries, .. } => walk_expr(entries, depth, snapshots, captures, refs),
        IrExpr::Json { args, .. } => {
            for arg in args {
                walk_expr(arg, depth, snapshots, captures, refs);
            }
        }
        IrExpr::Field { base, .. } => walk_expr(base, depth, snapshots, captures, refs),
        IrExpr::Upcast { value, .. } | IrExpr::WrapFnPtr { value, .. } => {
            walk_expr(value, depth, snapshots, captures, refs)
        }
        IrExpr::StructNew { args, .. } => {
            for (_, value) in args {
                walk_expr(value, depth, snapshots, captures, refs);
            }
        }
        IrExpr::NewVariant { args, .. } => {
            for arg in args {
                walk_expr(arg, depth, snapshots, captures, refs);
            }
        }
        IrExpr::FnCall { args, .. } => {
            for arg in args {
                walk_expr(arg, depth, snapshots, captures, refs);
            }
        }
        IrExpr::Builtin { receiver, args, .. } => {
            walk_expr(receiver, depth, snapshots, captures, refs);
            for arg in args {
                walk_expr(arg, depth, snapshots, captures, refs);
            }
        }
        IrExpr::Expect { args, .. } => {
            for arg in args {
                walk_expr(arg, depth, snapshots, captures, refs);
            }
        }
        IrExpr::Print { value } | IrExpr::ToStr { value, .. } => {
            walk_expr(value, depth, snapshots, captures, refs)
        }
        IrExpr::Template { exprs, .. } => {
            for expr in exprs {
                walk_expr(expr, depth, snapshots, captures, refs);
            }
        }
        IrExpr::Try { value, .. } => walk_expr(value, depth, snapshots, captures, refs),
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            walk_expr(cond, depth, snapshots, captures, refs);
            walk_block(then_block, depth, snapshots, captures, refs);
            match else_branch {
                Some(IrElse::Block(block)) => walk_block(block, depth, snapshots, captures, refs),
                Some(IrElse::If(expr)) => walk_expr(expr, depth, snapshots, captures, refs),
                None => {}
            }
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            walk_expr(scrutinee, depth, snapshots, captures, refs);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    walk_expr(guard, depth, snapshots, captures, refs);
                }
                walk_block(&arm.body, depth, snapshots, captures, refs);
            }
        }
        IrExpr::Bin { lhs, rhs, .. } => {
            walk_expr(lhs, depth, snapshots, captures, refs);
            walk_expr(rhs, depth, snapshots, captures, refs);
        }
        IrExpr::Un { value, .. } => walk_expr(value, depth, snapshots, captures, refs),
        IrExpr::Lambda { body, .. } => match body {
            IrLambdaBody::Expr(expr) => walk_expr(expr, depth + 1, snapshots, captures, refs),
            IrLambdaBody::Block(block) => walk_block(block, depth + 1, snapshots, captures, refs),
        },
        IrExpr::Int(_)
        | IrExpr::FixedInt { .. }
        | IrExpr::Decimal(_)
        | IrExpr::DecimalFixed { .. }
        | IrExpr::Str { .. }
        | IrExpr::Bytes { .. }
        | IrExpr::Bool(_)
        | IrExpr::EmptyCollection { .. }
        | IrExpr::BindingRef { .. }
        | IrExpr::FnRef { .. } => {}
    }
}

fn match_generic_pattern(
    declared: &Ty,
    actual: &Ty,
    generics: &[String],
    subst: &mut HashMap<String, Ty>,
) -> bool {
    match (declared, actual) {
        (Ty::Generic(generic), actual) if generics.iter().any(|name| name == generic) => {
            match subst.get(generic) {
                Some(bound) => bound == actual,
                None => {
                    subst.insert(generic.clone(), actual.clone());
                    true
                }
            }
        }
        (Ty::List(a), Ty::List(b))
        | (Ty::Set(a), Ty::Set(b))
        | (Ty::Option(a), Ty::Option(b))
        | (Ty::Dict(a), Ty::Dict(b)) => match_generic_pattern(a, b, generics, subst),
        (Ty::Map(ak, av), Ty::Map(bk, bv)) | (Ty::Result(ak, av), Ty::Result(bk, bv)) => {
            match_generic_pattern(ak, bk, generics, subst)
                && match_generic_pattern(av, bv, generics, subst)
        }
        (Ty::Array(a, da), Ty::Array(b, db)) if da == db => {
            match_generic_pattern(a, b, generics, subst)
        }
        (Ty::Fn(ap, ar), Ty::Fn(bp, br)) | (Ty::FnPtr(ap, ar), Ty::FnPtr(bp, br)) => {
            ap.len() == bp.len()
                && ap
                    .iter()
                    .zip(bp.iter())
                    .all(|(a, b)| match_generic_pattern(a, b, generics, subst))
                && match_generic_pattern(ar, br, generics, subst)
        }
        (Ty::Named(a, aa), Ty::Named(b, ba)) if a == b && aa.len() == ba.len() => aa
            .iter()
            .zip(ba.iter())
            .all(|(a, b)| match_generic_pattern(a, b, generics, subst)),
        _ => declared == actual,
    }
}

/// Names a lambda body mentions, nested lambdas included.
fn body_refs(body: &IrLambdaBody) -> HashSet<String> {
    let mut refs = HashSet::new();
    let mut ignored = HashSet::new();
    let snapshots = HashSet::new();
    match body {
        IrLambdaBody::Expr(expr) => walk_expr(expr, 0, &snapshots, &mut ignored, &mut refs),
        IrLambdaBody::Block(block) => walk_block(block, 0, &snapshots, &mut ignored, &mut refs),
    }
    refs
}

fn result_ok(ty: &Ty) -> Ty {
    match ty {
        Ty::Result(ok, _) => ok.as_ref().clone(),
        _ => Ty::Error,
    }
}

fn result_err(ty: &Ty) -> Ty {
    match ty {
        Ty::Result(_, err) => err.as_ref().clone(),
        _ => Ty::Error,
    }
}

fn collect_generic_names(ty: &Ty, out: &mut HashSet<String>) {
    match ty {
        Ty::Generic(name) => {
            out.insert(name.clone());
        }
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            collect_generic_names(inner, out)
        }
        Ty::Map(key, value) | Ty::Result(key, value) => {
            collect_generic_names(key, out);
            collect_generic_names(value, out);
        }
        Ty::Array(inner, _) => collect_generic_names(inner, out),
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
            for param in params {
                collect_generic_names(param, out);
            }
            collect_generic_names(ret, out);
        }
        Ty::Named(_, args) => {
            for arg in args {
                collect_generic_names(arg, out);
            }
        }
        _ => {}
    }
}

fn rs_decimal_wrap(result_ty: &Ty, call: &str) -> String {
    let ok_ty = match result_ty {
        Ty::Result(ok, _) | Ty::Option(ok) => ok.as_ref(),
        other => other,
    };
    match ok_ty {
        Ty::DecimalFixed { scale, width } => match width {
            DecimalWidth::I64 => {
                format!("({call}).map(|value| crate::lt::Decimal::<{scale}, i64>(value as i64))")
            }
            DecimalWidth::I128 => {
                format!("({call}).map(|value| crate::lt::Decimal::<{scale}, i128>(value))")
            }
        },
        _ => call.to_string(),
    }
}

fn list_elem(ty: &Ty) -> Ty {
    match ty {
        Ty::List(inner) => inner.as_ref().clone(),
        _ => Ty::Error,
    }
}

fn is_void_expr(expr: &IrExpr) -> bool {
    matches!(expr, IrExpr::Expect { .. } | IrExpr::Print { .. })
}

fn expr_ty_field(expr: &IrExpr) -> Ty {
    match expr {
        IrExpr::Int(_) => Ty::Int,
        IrExpr::FixedInt { ty, .. } => Ty::Fixed(*ty),
        IrExpr::Decimal(_) => Ty::Decimal,
        IrExpr::DecimalFixed { ty, .. } => ty.clone(),
        IrExpr::Str { ty, .. } | IrExpr::Bytes { ty, .. } => ty.clone(),
        IrExpr::Bool(_) => Ty::Bool,
        IrExpr::Var(_) => Ty::Error,
        IrExpr::ToStr { out, .. } => out.clone(),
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
        | IrExpr::Un { ty, .. } => ty.clone(),
        IrExpr::Lambda { params, ret, .. } => Ty::Fn(
            params.iter().map(|param| param.ty.clone()).collect(),
            Box::new(ret.clone()),
        ),
        IrExpr::Template { ty, .. } => ty.clone(),
        IrExpr::Expect { .. } | IrExpr::Print { .. } => Ty::Unit,
    }
}

/// Remove one layer of parentheses around a whole expression.
fn strip_outer_parens(code: &str) -> String {
    let bytes = code.as_bytes();
    if bytes.first() != Some(&b'(') || bytes.last() != Some(&b')') {
        return code.to_string();
    }
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in code.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && index + 1 != code.len() {
                    return code.to_string();
                }
            }
            _ => {}
        }
    }
    if depth == 0 && code.len() >= 2 {
        code[1..code.len() - 1].to_string()
    } else {
        code.to_string()
    }
}

const JSON_MODULE: &str = r#"
    pub fn json_parse(text: &str) -> Result<Value, crate::lt::Utf8> {
        let mut parser = JsonParser { bytes: text.as_bytes(), pos: 0 };
        let value = parser.value(0).map_err(|message| crate::lt::Utf8(message))?;
        parser.ws();
        if parser.pos != parser.bytes.len() {
            return parser
                .fail::<Value>("trailing characters")
                .map_err(|message| crate::lt::Utf8(message));
        }
        Ok(value)
    }

    pub fn json_stringify(value: &Value) -> crate::lt::Utf8 {
        let mut out = std::string::String::new();
        emit_json(&mut out, value, 0, 0, false);
        crate::lt::Utf8(out)
    }

    pub fn json_pretty(value: &Value, indent: u64) -> crate::lt::Utf8 {
        let mut out = std::string::String::new();
        emit_json(&mut out, value, 0, indent as usize, true);
        crate::lt::Utf8(out)
    }

    struct JsonParser<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl<'a> JsonParser<'a> {
        fn fail<T>(&self, message: &str) -> Result<T, String> {
            Err(format!("{message} at offset {}", self.pos))
        }

        fn ws(&mut self) {
            while self.pos < self.bytes.len() {
                match self.bytes[self.pos] {
                    b' ' | b'\t' | b'\n' | b'\r' => self.pos += 1,
                    _ => break,
                }
            }
        }

        fn take(&mut self) -> Result<u8, String> {
            if self.pos >= self.bytes.len() {
                return self.fail("unexpected end of input");
            }
            let byte = self.bytes[self.pos];
            self.pos += 1;
            Ok(byte)
        }

        fn expect(&mut self, expected: u8) -> Result<(), String> {
            let actual = self.take()?;
            if actual != expected {
                return self.fail(&format!("expected `{}`", expected as char));
            }
            Ok(())
        }

        fn literal(&mut self, text: &[u8]) -> bool {
            if self.bytes[self.pos..].starts_with(text) {
                self.pos += text.len();
                true
            } else {
                false
            }
        }

        fn string(&mut self) -> Result<String, String> {
            self.expect(b'"')?;
            let mut out = std::string::String::new();
            loop {
                let byte = self.take()?;
                match byte {
                    b'"' => return Ok(out),
                    b'\\' => {
                        let escape = self.take()?;
                        match escape {
                            b'"' => out.push('"'),
                            b'\\' => out.push('\\'),
                            b'/' => out.push('/'),
                            b'b' => out.push('\u{8}'),
                            b'f' => out.push('\u{c}'),
                            b'n' => out.push('\n'),
                            b'r' => out.push('\r'),
                            b't' => out.push('\t'),
                            b'u' => {
                                let mut code = self.hex4()?;
                                if (0xD800..=0xDBFF).contains(&code) {
                                    if !self.bytes[self.pos..].starts_with(b"\\u") {
                                        return self.fail("unpaired surrogate");
                                    }
                                    self.pos += 2;
                                    let low = self.hex4()?;
                                    if !(0xDC00..=0xDFFF).contains(&low) {
                                        return self.fail("unpaired surrogate");
                                    }
                                    code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                } else if (0xDC00..=0xDFFF).contains(&code) {
                                    return self.fail("unpaired surrogate");
                                }
                                    if let Some(ch) = char::from_u32(code) {
                                    out.push(ch);
                                }
                            }
                            _ => return self.fail("invalid escape"),
                        }
                    }
                    0x00..=0x1f => return self.fail("control character in a string"),
                    _ => {
                        let start = self.pos - 1;
                        let width = utf8_width(byte);
                        let end = (start + width).min(self.bytes.len());
                        let text = std::str::from_utf8(&self.bytes[start..end])
                            .map_err(|_| format!("invalid json at offset {}", self.pos))?;
                        out.push_str(text);
                        self.pos = end;
                    }
                }
            }
        }

        fn hex4(&mut self) -> Result<u32, String> {
            let start = self.pos;
            if start + 4 > self.bytes.len() {
                return self.fail("invalid escape");
            }
            let mut value = 0u32;
            for index in 0..4 {
                let byte = self.bytes[start + index];
                value <<= 4;
                value |= match byte {
                    b'0'..=b'9' => (byte - b'0') as u32,
                    b'a'..=b'f' => (byte - b'a' + 10) as u32,
                    b'A'..=b'F' => (byte - b'A' + 10) as u32,
                    _ => return self.fail("invalid escape"),
                };
            }
            self.pos = start + 4;
            Ok(value)
        }

        fn number(&mut self) -> Result<Value, String> {
            let start = self.pos;
            if self.bytes.get(self.pos) == Some(&b'-') {
                self.pos += 1;
            }
            let digits_start = self.pos;
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == digits_start {
                self.pos = start;
                return self.fail("invalid number");
            }
            let mut plain = true;
            if self.bytes.get(self.pos) == Some(&b'.') {
                plain = false;
                self.pos += 1;
                let frac_start = self.pos;
                while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
                if self.pos == frac_start {
                    self.pos = start;
                    return self.fail("invalid number");
                }
            }
            if matches!(self.bytes.get(self.pos), Some(b'e') | Some(b'E')) {
                plain = false;
                self.pos += 1;
                if matches!(self.bytes.get(self.pos), Some(b'+') | Some(b'-')) {
                    self.pos += 1;
                }
                let exp_start = self.pos;
                while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
                if self.pos == exp_start {
                    self.pos = start;
                    return self.fail("invalid number");
                }
            }
            let raw = std::str::from_utf8(&self.bytes[start..self.pos]).unwrap_or("");
            if !valid_json_number(raw) {
                self.pos = start;
                return self.fail("invalid number");
            }
            if plain {
                if let Ok(value) = raw.parse::<i64>() {
                    return Ok(Value::Int(value));
                }
            }
            Ok(Value::Number(crate::lt::JsonNumber(raw.to_string())))
        }

        fn value(&mut self, depth: usize) -> Result<Value, String> {
            if depth > 128 {
                return self.fail("nesting is too deep");
            }
            self.ws();
            let byte = match self.bytes.get(self.pos) {
                Some(byte) => *byte,
                None => return self.fail("unexpected end of input"),
            };
            match byte {
                b'{' => self.object(depth),
                b'[' => self.array(depth),
                b'"' => self.string().map(|text| Value::Str(crate::lt::Utf8(text))),
                b'-' | b'0'..=b'9' => self.number(),
                _ => {
                    if self.literal(b"true") {
                        Ok(Value::Bool(true))
                    } else if self.literal(b"false") {
                        Ok(Value::Bool(false))
                    } else if self.literal(b"null") {
                        Ok(Value::Null)
                    } else {
                        self.fail("expected a value")
                    }
                }
            }
        }

        fn object(&mut self, depth: usize) -> Result<Value, String> {
            self.expect(b'{')?;
            let mut fields = crate::lt::LtDict::new();
            self.ws();
            if self.bytes.get(self.pos) == Some(&b'}') {
                self.pos += 1;
                return Ok(Value::Object(fields));
            }
            loop {
                self.ws();
                if self.bytes.get(self.pos) != Some(&b'"') {
                    return self.fail("expected a key");
                }
                let key = self.string()?;
                self.ws();
                self.expect(b':')?;
                let value = self.value(depth + 1)?;
                fields = fields.insert(crate::lt::Utf8(key), value);
                self.ws();
                match self.take()? {
                    b'}' => return Ok(Value::Object(fields)),
                    b',' => {}
                    _ => return self.fail("expected `,` or `}`"),
                }
            }
        }

        fn array(&mut self, depth: usize) -> Result<Value, String> {
            self.expect(b'[')?;
            let mut items = std::vec::Vec::new();
            self.ws();
            if self.bytes.get(self.pos) == Some(&b']') {
                self.pos += 1;
                return Ok(Value::Array(items));
            }
            loop {
                items.push(self.value(depth + 1)?);
                self.ws();
                match self.take()? {
                    b']' => return Ok(Value::Array(items)),
                    b',' => {}
                    _ => return self.fail("expected `,` or `]`"),
                }
            }
        }
    }

    fn valid_json_number(raw: &str) -> bool {
        let bytes = raw.as_bytes();
        let len = bytes.len();
        let mut index = 0;
        if index < len && bytes[index] == b'-' {
            index += 1;
        }
        if index >= len {
            return false;
        }
        if bytes[index] == b'0' {
            index += 1;
            if index < len && bytes[index].is_ascii_digit() {
                return false;
            }
        } else if matches!(bytes[index], b'1'..=b'9') {
            index += 1;
            while index < len && bytes[index].is_ascii_digit() {
                index += 1;
            }
        } else {
            return false;
        }
        if index < len && bytes[index] == b'.' {
            index += 1;
            let frac_start = index;
            while index < len && bytes[index].is_ascii_digit() {
                index += 1;
            }
            if index == frac_start {
                return false;
            }
        }
        if index < len && matches!(bytes[index], b'e' | b'E') {
            index += 1;
            if index < len && matches!(bytes[index], b'+' | b'-') {
                index += 1;
            }
            let exp_start = index;
            while index < len && bytes[index].is_ascii_digit() {
                index += 1;
            }
            if index == exp_start {
                return false;
            }
        }
        index == len
    }

    fn utf8_width(byte: u8) -> usize {
        if byte < 0x80 { 1 } else if byte >> 5 == 0b110 { 2 } else if byte >> 4 == 0b1110 { 3 } else { 4 }
    }

    fn emit_json(out: &mut String, value: &Value, depth: usize, indent: usize, pretty: bool) {
        match value {
            Value::Null => out.push_str("null"),
            Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Value::Int(value) => out.push_str(&value.to_string()),
            Value::Number(value) => out.push_str(&value.0),
            Value::Str(value) => escape_json(out, &value.0),
            Value::Array(items) => {
                out.push('[');
                if !items.is_empty() {
                    if pretty { out.push('\n'); indent_json(out, (depth + 1) * indent); }
                    for (index, item) in items.iter().enumerate() {
                        if index > 0 {
                            out.push(',');
                            if pretty { out.push('\n'); indent_json(out, (depth + 1) * indent); }
                        }
                        emit_json(out, item, depth + 1, indent, pretty);
                    }
                    if pretty { out.push('\n'); indent_json(out, depth * indent); }
                }
                out.push(']');
            }
            Value::Object(fields) => {
                out.push('{');
                if !fields.entries.is_empty() {
                    if pretty { out.push('\n'); indent_json(out, (depth + 1) * indent); }
                    for (index, (key, value)) in fields.entries.iter().enumerate() {
                        if index > 0 {
                            out.push(',');
                            if pretty { out.push('\n'); indent_json(out, (depth + 1) * indent); }
                        }
                        escape_json(out, &key.0);
                        out.push(':');
                        if pretty { out.push(' '); }
                        emit_json(out, value, depth + 1, indent, pretty);
                    }
                    if pretty { out.push('\n'); indent_json(out, depth * indent); }
                }
                out.push('}');
            }
        }
    }

    fn indent_json(out: &mut String, count: usize) {
        for _ in 0..count { out.push(' '); }
    }

    fn escape_json(out: &mut String, value: &str) {
        out.push('"');
        for ch in value.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\u{8}' => out.push_str("\\b"),
                '\u{c}' => out.push_str("\\f"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        }
        out.push('"');
    }
"#;

/// Emit the library package with every declaration reachable by the host
/// runner harness (private call targets included). The Rust emitter already
/// emits every package item as `pub`, so the normal package output is the
/// callable surface; only the addition of the runner harness differs.
pub fn emit_package_for_call(program: &IrProgram) -> Vec<EmittedFile> {
    emit_package(program)
}

/// Emit the host runner harness for `lt call --target rs`.
pub fn emit_runner(
    program: &IrProgram,
    module: usize,
    target: lt_ir::RunnerTarget,
) -> Result<EmittedFile, String> {
    runner::emit_runner(program, module, target)
}

#[cfg(test)]
mod tests {
    use super::strip_crate_paths;

    #[test]
    fn strip_crate_paths_respects_identifier_boundaries() {
        assert_eq!(strip_crate_paths("crate::foo(1)"), "foo(1)");
        assert_eq!(strip_crate_paths("mycrate::foo(1)"), "mycrate::foo(1)");
        assert_eq!(
            strip_crate_paths("crate::foo + mycrate::bar + crate::baz"),
            "foo + mycrate::bar + baz"
        );
        assert_eq!(
            strip_crate_paths("\"crate::foo mycrate::bar\""),
            "\"crate::foo mycrate::bar\""
        );
    }
}
