//! Rust emitter.
//!
//! Non-`api` declarations use idiomatic Rust: structs/enums with derives, `Vec`,
//! `BTreeMap`, `BTreeSet`, `Option`, `Result`, and `Box<dyn Fn>`. `api`
//! declarations use the C-compatible shape (`#[repr(C)]`, explicit tag+union)
//! so a plain C caller can link the generated staticlib.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use lt_hir::{ModuleId, Ty, TypeName};
use lt_ir::*;

pub const RUNTIME: &str = include_str!("../../../runtimes/rs/lt.rs");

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
        plain: false,
        vars: std::collections::HashMap::new(),
        var_plain: std::collections::HashMap::new(),
        wrapped: collect_wrapped(program),
        lambda_depth: 0,
        plain_match_depth: 0,
        with_tests,
        usage_mode: false,
    };
    emitter.run()
}

pub fn emit_usage(program: &IrProgram) -> Vec<EmittedFile> {
    let mut files = Vec::new();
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
            plain: false,
            vars: std::collections::HashMap::new(),
            var_plain: std::collections::HashMap::new(),
            wrapped: collect_wrapped(program),
            lambda_depth: 0,
            plain_match_depth: 0,
            with_tests: false,
            usage_mode: true,
        };
        // The example is a separate crate, but the body was generated with
        // library paths (`crate::…`). Glob imports put those roots in scope, so
        // strip the qualifier; quoted strings keep their text.
        let body = strip_crate_paths(&emitter.block_return(&block, false));
        let package = ident(&package_name(module));
        let mut name = module.name.replace('/', "_");
        if !used_names.insert(name.clone()) {
            name = format!("{name}_{}", module.id);
        }
        let _ = package;
        let mut out = String::new();
        // The example imports the contract crate: the plain api items live at
        // its root. Everything else is pulled in only when the body uses it.
        out.push_str("use lingua_tungga_out::*;\n");
        if body.contains(".lt_disp()") {
            out.push_str("use lingua_tungga_out::lt::LtDisp;\n");
        }
        let mut collections: Vec<&str> = Vec::new();
        if body.contains("BTreeMap") {
            collections.push("BTreeMap");
        }
        if body.contains("BTreeSet") {
            collections.push("BTreeSet");
        }
        match collections.as_slice() {
            [] => {}
            [only] => out.push_str(&format!("use std::collections::{only};\n")),
            many => out.push_str(&format!("use std::collections::{{{}}};\n", many.join(", "))),
        }
        if body.contains("CmpOrdering") {
            out.push_str("use std::cmp::Ordering as CmpOrdering;\n");
        }
        if body.contains("Rc<") || body.contains("Rc::") {
            out.push_str("use std::rc::Rc;\n");
        }
        if body.contains("RefCell<") {
            out.push_str("use std::cell::RefCell;\n");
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
    let mut out = String::new();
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
    if !is_keyword(&name) {
        return name;
    }
    if matches!(name.as_str(), "self" | "Self" | "super" | "crate") {
        format!("{name}_")
    } else {
        format!("r#{name}")
    }
}

fn type_ident(name: &str) -> String {
    let name = sanitize(name);
    if name.is_empty() {
        "Type".to_string()
    } else {
        name
    }
}

fn package_name(module: &IrModule) -> String {
    module
        .name
        .rsplit('/')
        .next()
        .unwrap_or(&module.name)
        .to_string()
}

fn package_of(program: &IrProgram, module: ModuleId) -> String {
    program
        .modules
        .iter()
        .find(|m| m.id == module)
        .map(package_name)
        .unwrap_or_else(|| format!("m{module}"))
}

/// Drop the library-only `crate::` qualifier from an example body. Quoted
/// strings are left alone: a test may legitimately print `crate::` text.
fn strip_crate_paths(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_string = false;
    let mut escaped = false;
    let mut skip = 0usize;
    for (index, ch) in text.char_indices() {
        if skip > 0 {
            skip -= 1;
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
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
            continue;
        }
        if text[index..].starts_with("crate::") {
            skip = 6;
            continue;
        }
        out.push(ch);
    }
    out
}

fn rust_string(value: &str) -> String {
    format!("{value:?}")
}

/// Whether an expression's shape comes from where its value is stored rather
/// than from the context, so it cannot adapt to an api call on its own.
fn shape_fixed(expr: &IrExpr) -> bool {
    matches!(
        expr,
        IrExpr::Var(_)
            | IrExpr::BindingRef { .. }
            | IrExpr::Field { .. }
            | IrExpr::Upcast { .. }
            | IrExpr::Builtin { .. }
            | IrExpr::CallValue { .. }
            | IrExpr::Json { .. }
            | IrExpr::ToStr { .. }
            | IrExpr::Try { .. }
            | IrExpr::If { .. }
            | IrExpr::Match { .. }
    )
}

/// The field a plain api enum variant stores its `index`-th payload in.
fn index_name(index: usize) -> String {
    format!("_v{index}")
}

/// The `format!` call that renders a plain enum variant with a payload.
fn render_plain_display(label: &str, variant: &IrVariant) -> String {
    let placeholders = vec!["{}"; variant.payload.len()].join(", ");
    let args: Vec<String> = (0..variant.payload.len())
        .map(|index| format!("v{index}.lt_disp()"))
        .collect();
    format!(
        "format!({}, {})",
        rust_string(&format!("{label}.{}({placeholders})", variant.name)),
        args.join(", ")
    )
}

fn float_literal(value: f64) -> String {
    if value.is_nan() {
        "f64::NAN".to_string()
    } else if value.is_infinite() {
        if value > 0.0 {
            "f64::INFINITY".to_string()
        } else {
            "f64::NEG_INFINITY".to_string()
        }
    } else {
        let text = format!("{value:?}");
        if text.contains('.') || text.contains('e') || text.contains('E') {
            format!("{text}f64")
        } else {
            format!("{text}.0f64")
        }
    }
}

fn int_literal(value: i64) -> String {
    if value == i64::MIN {
        "i64::MIN".to_string()
    } else {
        format!("{value}i64")
    }
}

impl<'a> Emitter<'a> {
    fn mangle_ty(&self, ty: &Ty) -> String {
        match ty {
            Ty::Handle(name) => format!("h_{}_{}", name.module, name.name),
            Ty::Int => "i".to_string(),
            Ty::Float => "f".to_string(),
            Ty::Bool => "b".to_string(),
            Ty::Str => "s".to_string(),
            Ty::Unit => "u".to_string(),
            Ty::List(inner) => format!("l_{}", self.mangle_ty(inner)),
            Ty::Map(key, value) => format!("m_{}_{}", self.mangle_ty(key), self.mangle_ty(value)),
            Ty::Set(inner) => format!("st_{}", self.mangle_ty(inner)),
            Ty::Dict(inner) => format!("d_{}", self.mangle_ty(inner)),
            Ty::Array(inner, dims) => {
                let mut out = format!("a_{}", self.mangle_ty(inner));
                for dim in dims {
                    out.push('_');
                    out.push_str(&dim.to_string());
                }
                out
            }
            Ty::Option(inner) => format!("o_{}", self.mangle_ty(inner)),
            Ty::Result(ok, err) => format!("r_{}_{}", self.mangle_ty(ok), self.mangle_ty(err)),
            Ty::Fn(params, ret) => {
                let mut out = String::from("fn_");
                for param in params {
                    out.push_str(&self.mangle_ty(param));
                    out.push('_');
                }
                out.push_str(&self.mangle_ty(ret));
                out
            }
            Ty::FnPtr(params, ret) => {
                let mut out = String::from("fp_");
                for param in params {
                    out.push_str(&self.mangle_ty(param));
                    out.push('_');
                }
                out.push_str(&self.mangle_ty(ret));
                out
            }
            Ty::Named(name, args) => {
                let package = package_of(self.program, name.module);
                let mut out = format!("n_{}_{}", sanitize(&package), sanitize(&name.name));
                for arg in args {
                    out.push('_');
                    out.push_str(&self.mangle_ty(arg));
                }
                out
            }
            Ty::Generic(name) => format!("g_{}", sanitize(name)),
            Ty::Var(_) => "v".to_string(),
            Ty::Error => "e".to_string(),
        }
    }
}

/* --- emitter ----------------------------------------------------------- */

struct Emitter<'a> {
    program: &'a IrProgram,
    current: ModuleId,
    plain: bool,
    vars: std::collections::HashMap<String, Ty>,
    /// Whether each binding holds the plain api shape, so an expression's
    /// shape follows the value it was given.
    var_plain: std::collections::HashMap<String, bool>,
    /// Capture snapshots assigned inside a lambda, per module. Those are
    /// stored in `Rc<RefCell<T>>` so a `Fn` closure can write them.
    wrapped: HashMap<ModuleId, HashSet<String>>,
    /// Nesting depth of the lambda currently being emitted.
    lambda_depth: usize,
    plain_match_depth: usize,
    with_tests: bool,
    /// Rendering the runnable usage example (not the package or its tests).
    usage_mode: bool,
}

impl<'a> Emitter<'a> {
    fn run(&mut self) -> Vec<EmittedFile> {
        let mut out = String::new();
        out.push_str("// Generated by Lingua Tungga. Do not edit by hand.\n");
        out.push_str("#![allow(dead_code, non_camel_case_types, non_snake_case, unused_mut, unused_variables, unused_imports, unused_parens, unreachable_patterns, unused_assignments, non_shorthand_field_patterns, improper_ctypes, improper_ctypes_definitions, clippy::all)]\n\n");
        out.push_str("pub mod lt {\n");
        out.push_str(RUNTIME);
        out.push_str("\n}\n\n");
        // Float display has no idiomatic native spelling, so the contract exposes
        // it at the crate root where the example already imports from.
        out.push_str("pub fn lt_disp_f64(value: f64) -> String { lt::disp_f64(value) }\n\n");
        out.push_str(&self.api_root());
        for module in &self.program.modules {
            self.current = module.id;
            out.push_str(&self.module(module));
        }
        let has_api = self.program.modules.iter().any(|m| {
            m.structs.iter().any(|s| s.is_api)
                || m.enums.iter().any(|e| e.is_api)
                || m.functions.iter().any(|f| f.is_api)
        });
        let mut files = vec![EmittedFile {
            path: PathBuf::from("Cargo.toml"),
            contents: cargo_toml(has_api),
        }];
        files.push(EmittedFile {
            path: PathBuf::from("src/lib.rs"),
            contents: out,
        });
        if has_api {
            files.push(EmittedFile {
                path: PathBuf::from("lt_api.h"),
                contents: self.api_header(),
            });
        }
        files
    }

    /* --- modules ------------------------------------------------------- */

    fn module(&mut self, module: &IrModule) -> String {
        let mut out = String::new();
        let name = ident(&package_name(module));
        out.push_str(&format!("pub mod {name} {{\n"));
        out.push_str("    use crate::lt::{LtDict, LtDisp};\n");
        out.push_str("    use std::cmp::Ordering as CmpOrdering;\n");
        out.push_str("    use std::collections::{BTreeMap, BTreeSet};\n\n");
        for strukt in &module.structs {
            if !strukt.is_api {
                out.push_str(&self.struct_decl(module, strukt));
            }
        }
        for enumeration in &module.enums {
            if !enumeration.is_api {
                out.push_str(&self.enum_decl(module, enumeration));
            }
        }
        for strukt in &module.structs {
            if !strukt.is_api {
                out.push_str(&self.struct_impls(module, strukt));
            }
        }
        for enumeration in &module.enums {
            if !enumeration.is_api {
                out.push_str(&self.enum_impls(module, enumeration));
            }
        }
        for (index, binding) in module.bindings.iter().enumerate() {
            out.push_str(&self.binding(module, binding, index));
        }
        for function in &module.functions {
            if !function.is_api {
                out.push_str(&self.function(module, function, false));
            }
        }
        if module.name == "value" {
            out.push_str(&self.json_module());
        }
        if self.with_tests && module.is_root && !module.tests.is_empty() {
            out.push_str(&self.tests_module(module));
        }
        out.push_str("}\n\n");
        out
    }

    /* --- type references ----------------------------------------------- */

    fn is_api_named(&self, name: &TypeName) -> bool {
        self.program
            .modules
            .iter()
            .find(|m| m.id == name.module)
            .map(|m| {
                m.structs
                    .iter()
                    .find(|s| s.name == name.name)
                    .map(|s| s.is_api)
                    .or_else(|| {
                        m.enums
                            .iter()
                            .find(|e| e.name == name.name)
                            .map(|e| e.is_api)
                    })
                    .unwrap_or(false)
            })
            .unwrap_or(false)
    }

    fn fn_is_api(&self, module: ModuleId, name: &str) -> bool {
        self.program
            .modules
            .iter()
            .find(|m| m.id == module)
            .and_then(|m| m.functions.iter().find(|f| f.name == name))
            .map(|f| f.is_api)
            .unwrap_or(false)
    }

    fn is_handle_named(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Handle(_) => true,
            Ty::Named(name, _) => self
                .program
                .modules
                .iter()
                .find(|m| m.id == name.module)
                .and_then(|m| m.structs.iter().find(|s| s.name == name.name))
                .map(|s| s.is_handle)
                .unwrap_or(false),
            _ => false,
        }
    }

    /// Whether a type has a plain contract shape, i.e. it can appear in an api
    /// signature. Only such a value crosses between the native and plain shape;
    /// a host collection or a plain Rust enum never does.
    fn type_is_api_shape(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::Unit | Ty::Handle(_) => true,
            Ty::FnPtr(..) => true,
            Ty::Array(inner, _) => self.type_is_api_shape(inner),
            Ty::Option(inner) => self.type_is_api_shape(inner),
            Ty::Result(ok, err) => self.type_is_api_shape(ok) && self.type_is_api_shape(err),
            Ty::Named(name, _) => self.is_api_named(name),
            _ => false,
        }
    }

    /// Whether a binding holds a Rust `Copy` value in the shape it was emitted
    /// with. The clone on `Var` is only needed for non-Copy host values.
    fn is_copy_ty(&self, ty: &Ty, plain: bool) -> bool {
        match ty {
            Ty::Int | Ty::Float | Ty::Bool | Ty::Unit | Ty::FnPtr(..) | Ty::Handle(_) => true,
            Ty::Str => plain,
            Ty::Array(inner, _) => {
                if plain {
                    true
                } else {
                    self.is_copy_ty(inner, false)
                }
            }
            Ty::Option(_) | Ty::Result(_, _) => {
                if plain {
                    true
                } else {
                    match ty {
                        Ty::Option(inner) => self.is_copy_ty(inner, false),
                        Ty::Result(ok, err) => {
                            self.is_copy_ty(ok, false) && self.is_copy_ty(err, false)
                        }
                        _ => false,
                    }
                }
            }
            Ty::Named(name, _) => plain && self.is_api_named(name),
            _ => false,
        }
    }

    /// Whether an expression is evaluated in the C-ABI ("plain") shape even
    /// when its surrounding function is ordinary Rust. Test and usage bodies
    /// call `api` functions and construct `api` values, so those expressions
    /// must use plain types and plain string literals.
    fn expr_is_plain_api(&self, expr: &IrExpr) -> bool {
        // A record that can appear in an api signature is always plain; a
        // container follows the expression that produced it.
        if let Ty::Named(name, _) = self.expr_ty(expr) {
            return self.is_api_named(&name);
        }
        match expr {
            // `Str` follows the body it is written in, so a literal is native
            // until it is handed to an api call; an api result is plain.
            IrExpr::FnCall { module, name, .. } | IrExpr::FnRef { module, name, .. } => {
                self.fn_is_api(*module, name)
            }
            IrExpr::StructNew { module, strukt, .. } => self.is_api_named(&TypeName {
                module: *module,
                name: strukt.clone(),
            }),
            IrExpr::NewVariant {
                target: VariantRef::Enum { module, name },
                ..
            } => self.is_api_named(&TypeName {
                module: *module,
                name: name.clone(),
            }),
            IrExpr::Field { base, .. } | IrExpr::Upcast { value: base, .. } => {
                self.expr_is_plain_api(base)
            }
            IrExpr::Var(name) => self.var_plain.get(name).copied().unwrap_or(false),
            IrExpr::BindingRef { module, name, .. } => self
                .program
                .modules
                .iter()
                .find(|m| m.id == *module)
                .and_then(|m| m.bindings.iter().find(|b| b.name == *name))
                .map(|b| self.type_is_api_shape(&b.ty) && !matches!(b.ty, Ty::Str | Ty::Array(..)))
                .unwrap_or(false),
            IrExpr::Builtin { receiver, .. }
            | IrExpr::ToStr {
                value: receiver, ..
            } => self.expr_is_plain_api(receiver),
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
                if self.is_api_named(name) {
                    format!("crate::{}", self.plain_name(ty))
                } else {
                    // An api body is emitted at the crate root.
                    let module = if name.module == self.current && !self.plain {
                        String::new()
                    } else {
                        format!("crate::{}::", ident(&package_of(self.program, name.module)))
                    };
                    format!("{module}{}", type_ident(&name.name))
                }
            }
            _ => self.ty(ty, false),
        }
    }

    fn plain_name(&self, ty: &Ty) -> String {
        match ty {
            Ty::Named(name, _) => {
                format!(
                    "{}_{}",
                    sanitize(&package_of(self.program, name.module)),
                    type_ident(&name.name)
                )
            }
            Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::Unit => self.ty(ty, false),
            Ty::Array(..) | Ty::Option(_) | Ty::Result(_, _) => {
                format!("Lt_{}", self.mangle_ty(ty))
            }
            Ty::FnPtr(..) => format!("Lt_{}", self.mangle_ty(ty)),
            _ => "()".to_string(),
        }
    }

    fn ty(&self, ty: &Ty, plain: bool) -> String {
        match ty {
            Ty::Handle(_) => "*mut core::ffi::c_void".to_string(),
            Ty::Int => "i64".to_string(),
            Ty::Float => "f64".to_string(),
            Ty::Bool => "bool".to_string(),
            Ty::Str => {
                if plain {
                    "crate::LtStr".to_string()
                } else {
                    "String".to_string()
                }
            }
            Ty::Unit => "()".to_string(),
            // A collection never appears in an api signature, so it always
            // holds native elements; only the api-shaped values convert.
            Ty::List(inner) => format!("Vec<{}>", self.ty(inner, false)),
            Ty::Map(key, value) => format!(
                "BTreeMap<{}, {}>",
                self.ty(key, false),
                self.ty(value, false)
            ),
            Ty::Set(inner) => format!("BTreeSet<{}>", self.ty(inner, false)),
            Ty::Dict(value) => format!("crate::lt::LtDict<{}>", self.ty(value, false)),
            Ty::Array(inner, dims) => {
                if plain {
                    format!("crate::{}", self.plain_name(ty))
                } else {
                    let mut out = self.ty(inner, plain);
                    for dim in dims.iter().rev() {
                        out = format!("[{out}; {dim}]");
                    }
                    out
                }
            }
            Ty::Option(inner)
                if matches!(**inner, Ty::FnPtr(..)) || self.is_handle_named(inner) =>
            {
                format!("Option<{}>", self.ty(inner, plain))
            }
            Ty::Option(inner) => {
                if plain {
                    format!("crate::{}", self.plain_name(ty))
                } else {
                    format!("Option<{}>", self.ty(inner, plain))
                }
            }
            Ty::Result(ok, err) => {
                if plain {
                    format!("crate::{}", self.plain_name(ty))
                } else {
                    format!("Result<{}, {}>", self.ty(ok, plain), self.ty(err, plain))
                }
            }
            Ty::Fn(params, ret) => {
                let args = params
                    .iter()
                    .map(|p| self.ty(p, plain))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("Box<dyn Fn({args}) -> {}>", self.ty(ret, plain))
            }
            Ty::FnPtr(params, ret) => {
                let args = params
                    .iter()
                    .map(|p| self.ty(p, plain))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("extern \"C\" fn({args}) -> {}", self.ty(ret, plain))
            }
            Ty::Named(name, args) => {
                let root = if self.is_api_named(name) {
                    format!("crate::{}", self.plain_name(ty))
                } else {
                    // An api body is emitted at the crate root.
                    let module = if name.module == self.current && !plain && !self.plain {
                        String::new()
                    } else {
                        format!("crate::{}::", ident(&package_of(self.program, name.module)))
                    };
                    format!("{module}{}", type_ident(&name.name))
                };
                if args.is_empty() {
                    root
                } else {
                    let args = args
                        .iter()
                        .map(|a| self.ty(a, plain))
                        .collect::<Vec<_>>()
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
            String::new()
        } else {
            format!(
                "<{}>",
                generics
                    .iter()
                    .map(|g| ident(g))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    }

    fn bounds(&self, generics: &[String], trait_name: &str) -> String {
        if generics.is_empty() {
            String::new()
        } else {
            format!(
                "<{}>",
                generics
                    .iter()
                    .map(|g| format!("{}: {}", ident(g), trait_name))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    }

    /* --- idiomatic declarations --------------------------------------- */

    fn struct_decl(&self, _module: &IrModule, strukt: &IrStruct) -> String {
        let generics = self.generics(&strukt.generics);
        let derives = if strukt.fields.iter().any(|f| self.ty_has_fnptr(&f.ty)) {
            "    #[derive(Clone, Debug)]\n"
        } else {
            "    #[derive(Clone, PartialEq, Debug)]\n"
        };
        let mut out = String::from(derives);
        out.push_str(&format!(
            "    pub struct {}{generics} {{\n",
            type_ident(&strukt.name)
        ));
        for f in &strukt.fields {
            out.push_str(&format!(
                "        pub {}: {},\n",
                ident(&f.name),
                self.ty(&f.ty, false)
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
        let mut out = String::from(derives);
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
                    .map(|p| self.ty(p, false))
                    .collect::<Vec<_>>()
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

    fn struct_impls(&self, module: &IrModule, strukt: &IrStruct) -> String {
        if strukt.fields.iter().any(|f| self.ty_has_fnptr(&f.ty)) {
            return String::new();
        }
        let name = type_ident(&strukt.name);
        let generics = self.generics(&strukt.generics);
        let disp_bounds = self.bounds(&strukt.generics, "LtDisp");
        let cmp_bounds = self.bounds(&strukt.generics, "PartialOrd + Eq");
        let eq_bounds = self.bounds(&strukt.generics, "Eq");
        let mut out = String::new();

        let display_override = strukt.generics.is_empty()
            && module.functions.iter().any(|function| {
                function.name == "to_string"
                    && function.is_receiver
                    && matches!(
                        function.params.first().map(|param| &param.ty),
                        Some(Ty::Named(owner, _)) if owner.name == strukt.name
                    )
            });
        if display_override {
            let target = self.fn_target(module.id, "to_string");
            out.push_str(&format!(
                "    impl{disp_bounds} LtDisp for {name}{generics} {{\n        fn lt_disp(&self) -> String {{\n            {target}(self.clone())\n        }}\n    }}\n\n"
            ));
        } else {
            out.push_str(&format!(
                "    impl{disp_bounds} LtDisp for {name}{generics} {{\n        fn lt_disp(&self) -> String {{\n            let mut out = String::new();\n            out.push_str({});\n",
                rust_string(&format!("{name}("))
            ));
            for (index, f) in strukt.fields.iter().enumerate() {
                if index > 0 {
                    out.push_str("            out.push_str(\", \");\n");
                }
                out.push_str(&format!(
                    "            out.push_str({});\n            out.push_str(&self.{}.lt_disp());\n",
                    rust_string(&format!("{}: ", f.name)),
                    ident(&f.name)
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
            "    impl{cmp_bounds} PartialOrd for {name}{generics} {{\n        fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {{ Some(self.cmp(other)) }}\n    }}\n\n"
        ));
        out.push_str(&format!(
            "    impl{cmp_bounds} Ord for {name}{generics} {{\n        fn cmp(&self, other: &Self) -> CmpOrdering {{\n"
        ));
        for f in &strukt.fields {
            let cmp = self.cmp_expr(
                &f.ty,
                &format!("self.{}", ident(&f.name)),
                &format!("other.{}", ident(&f.name)),
            );
            out.push_str(&format!(
                "            let step = {cmp};\n            if step != CmpOrdering::Equal {{ return step; }}\n"
            ));
        }
        out.push_str("            CmpOrdering::Equal\n        }\n    }\n\n");
        out
    }

    fn enum_impls(&self, _module: &IrModule, enumeration: &IrEnum) -> String {
        if enumeration
            .variants
            .iter()
            .any(|v| v.payload.iter().any(|p| self.ty_has_fnptr(p)))
        {
            return String::new();
        }
        let name = type_ident(&enumeration.name);
        let generics = self.generics(&enumeration.generics);
        let disp_bounds = self.bounds(&enumeration.generics, "LtDisp");
        let cmp_bounds = self.bounds(&enumeration.generics, "PartialOrd + Eq");
        let eq_bounds = self.bounds(&enumeration.generics, "Eq");
        let mut out = String::new();

        out.push_str(&format!(
            "    impl{disp_bounds} LtDisp for {name}{generics} {{\n        fn lt_disp(&self) -> String {{\n            match self {{\n"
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
                out.push_str(&format!(
                    "                {name}::{}({}) => format!({}, {}),\n",
                    type_ident(&variant.name),
                    binds.join(", "),
                    rust_string(&format!("{name}.{}({placeholders})", variant.name)),
                    binds
                        .iter()
                        .map(|b| format!("{b}.lt_disp()"))
                        .collect::<Vec<_>>()
                        .join(", ")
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
            "    impl{cmp_bounds} PartialOrd for {name}{generics} {{\n        fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {{ Some(self.cmp(other)) }}\n    }}\n\n"
        ));
        out.push_str(&format!(
            "    impl{cmp_bounds} Ord for {name}{generics} {{\n        fn cmp(&self, other: &Self) -> CmpOrdering {{\n            let rank = |value: &Self| -> usize {{ match value {{\n"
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
        out.push_str("            } };\n            let step = rank(self).cmp(&rank(other));\n            if step != CmpOrdering::Equal { return step; }\n            match (self, other) {\n");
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
                        "{{ let step = {}; if step != CmpOrdering::Equal {{ return step; }} }}",
                        self.cmp_expr(ty, &format!("a{i}"), &format!("b{i}"))
                    )
                })
                .collect::<Vec<_>>()
                .join(" ");
            out.push_str(&format!(
                "                ({name}::{}({}), {name}::{}({})) => {{ {body} CmpOrdering::Equal }}\n",
                type_ident(&variant.name),
                binds_a.join(", "),
                type_ident(&variant.name),
                binds_b.join(", ")
            ));
        }
        out.push_str(
            "                _ => CmpOrdering::Equal,\n            }\n        }\n    }\n\n",
        );
        out
    }

    fn cmp_expr(&self, ty: &Ty, left: &str, right: &str) -> String {
        match ty {
            Ty::Int | Ty::Bool | Ty::Str => format!("{left}.cmp(&{right})"),
            Ty::Float => format!("{left}.partial_cmp(&{right}).unwrap_or(CmpOrdering::Equal)"),
            _ => format!("{left}.partial_cmp(&{right}).unwrap_or(CmpOrdering::Equal)"),
        }
    }

    /* --- bindings, functions, tests ------------------------------------ */

    fn binding(&mut self, _module: &IrModule, binding: &IrBinding, _index: usize) -> String {
        let name = format!("bind_{}", ident(&binding.name));
        let ret = self.ty(&binding.ty, false);
        let body = self.expr(&binding.value, false);
        format!("    pub fn {name}() -> {ret} {{\n        {body}\n    }}\n\n")
    }

    fn function(&mut self, module: &IrModule, function: &IrFn, api: bool) -> String {
        self.current = module.id;
        self.plain = api;
        self.vars.clear();
        self.var_plain.clear();
        for param in &function.params {
            self.vars.insert(param.name.clone(), param.ty.clone());
            self.var_plain.insert(param.name.clone(), api);
        }
        let mut out = String::new();
        let name = if api {
            format!(
                "{}_{}",
                sanitize(&package_of(self.program, module.id)),
                ident(&function.name)
            )
        } else {
            ident(&function.name)
        };
        let generics = self.generics(&function.generics);
        let ret = self.ty(&function.ret, api);
        let params = function
            .params
            .iter()
            .map(|p| format!("{}: {}", ident(&p.name), self.ty(&p.ty, api)))
            .collect::<Vec<_>>()
            .join(", ");
        if api {
            out.push_str("    #[no_mangle]\n    pub extern \"C\" ");
        } else {
            out.push_str("    pub ");
        }
        out.push_str(&format!("fn {name}{generics}({params}) -> {ret} {{\n"));
        out.push_str(&self.block_return(&function.body, api));
        out.push_str("    }\n\n");
        self.plain = false;
        out
    }

    fn tests_module(&mut self, module: &IrModule) -> String {
        let mut out = String::from("    #[cfg(test)]\n    mod tests {\n        use super::*;\n        use crate::lt::LtDisp;\n\n");
        for (index, test) in module.tests.iter().enumerate() {
            self.current = module.id;
            self.plain = false;
            out.push_str(&format!("        #[test]\n        fn test_{index}() {{\n"));
            out.push_str(&self.block_return(&test.body, false));
            out.push_str("        }\n\n");
        }
        out.push_str("    }\n\n");
        out
    }

    /* --- statements ---------------------------------------------------- */

    fn block_return(&mut self, block: &IrBlock, plain: bool) -> String {
        let mut out = String::new();
        let count = block.stmts.len();
        for (index, stmt) in block.stmts.iter().enumerate() {
            let last = index + 1 == count;
            out.push_str(&self.stmt(stmt, last, plain));
        }
        if block.stmts.is_empty() && !matches!(block.ty, Ty::Unit) {
            out.push_str("        unreachable!()\n");
        }
        out
    }

    fn block_expr(&mut self, block: &IrBlock, plain: bool) -> String {
        let mut out = String::from("{\n");
        let count = block.stmts.len();
        for (index, stmt) in block.stmts.iter().enumerate() {
            let last = index + 1 == count;
            if last {
                if let IrStmt::Expr(expr) = stmt {
                    if !matches!(block.ty, Ty::Unit) && !is_void_expr(expr) {
                        let code = self.expr(expr, plain);
                        out.push_str(&format!("        {code}\n"));
                        continue;
                    }
                }
            }
            out.push_str(&self.stmt(stmt, false, plain));
        }
        out.push('}');
        out
    }

    fn stmt(&mut self, stmt: &IrStmt, last: bool, plain: bool) -> String {
        match stmt {
            IrStmt::Let {
                name,
                ty,
                mutable,
                value,
            } => {
                // An api-shaped value keeps the plain shape even when the
                // surrounding statement is native.
                let plain = plain || self.expr_is_plain_api(value);
                let value = self.expr(value, plain);
                self.vars.insert(name.clone(), ty.clone());
                self.var_plain.insert(name.clone(), plain);
                let keyword = if *mutable { "let mut" } else { "let" };
                if self.wraps_capture(name, ty) {
                    format!(
                        "        {keyword} {}: std::rc::Rc<std::cell::RefCell<{}>> = std::rc::Rc::new(std::cell::RefCell::new({value}));\n",
                        ident(name),
                        self.ty(ty, plain)
                    )
                } else {
                    format!(
                        "        {keyword} {}: {} = {value};\n",
                        ident(name),
                        self.ty(ty, plain)
                    )
                }
            }
            IrStmt::Assign { name, value } => {
                let value = self.expr(value, plain);
                if self.is_wrapped(name) {
                    format!(
                        "        {{ let __lt_assign = {value}; *{}.borrow_mut() = __lt_assign; }}\n",
                        ident(name)
                    )
                } else {
                    format!("        {} = {value};\n", ident(name))
                }
            }
            IrStmt::Return(value) => match value {
                Some(value) => {
                    let value = self.expr(value, plain);
                    format!("        return {value};\n")
                }
                None => "        return;\n".to_string(),
            },
            IrStmt::Break => "        break;\n".to_string(),
            IrStmt::Continue => "        continue;\n".to_string(),
            IrStmt::Expr(expr) => {
                let code = self.expr(expr, plain);
                if last && !matches!(self.expr_ty(expr), Ty::Unit) && !is_void_expr(expr) {
                    format!("        return {code};\n")
                } else if is_void_expr(expr) {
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
                let source = self.for_source(iter, plain);
                self.vars.insert(var.clone(), ty.clone());
                self.var_plain.insert(var.clone(), plain);
                let mut out = format!("        for {} in {source} {{\n", ident(var));
                out.push_str(&self.block_inner(body, plain));
                out.push_str("        }\n");
                out
            }
            IrStmt::While { cond, body } => {
                let cond = self.expr(cond, plain);
                let mut out = format!("        while {cond} {{\n");
                out.push_str(&self.block_inner(body, plain));
                out.push_str("        }\n");
                out
            }
        }
    }

    fn block_inner(&mut self, block: &IrBlock, plain: bool) -> String {
        let mut out = String::new();
        for stmt in &block.stmts {
            out.push_str(&self.stmt(stmt, false, plain));
        }
        out
    }

    fn for_source(&mut self, iter: &IrExpr, plain: bool) -> String {
        let ty = self.expr_ty(iter);
        let code = self.expr(iter, plain);
        match ty {
            Ty::List(_) | Ty::Set(_) | Ty::Array(..) => format!("({code}).iter().cloned()"),
            Ty::Map(_, _) => format!("({code}).keys().cloned()"),
            Ty::Dict(_) => format!("({code}).keys()"),
            Ty::Str => {
                if plain {
                    format!("({code}).as_str().chars().map(|c| crate::LtStr::from_string(c.to_string()))")
                } else {
                    format!("({code}).chars().map(String::from)")
                }
            }
            _ => format!("({code}).iter().cloned()"),
        }
    }

    /* --- expressions --------------------------------------------------- */

    fn expr_ty(&self, expr: &IrExpr) -> Ty {
        match expr {
            IrExpr::Int(_) => Ty::Int,
            IrExpr::Float(_) => Ty::Float,
            IrExpr::Str(_) => Ty::Str,
            IrExpr::Bool(_) => Ty::Bool,
            IrExpr::Var(name) => self.vars.get(name).cloned().unwrap_or(Ty::Error),
            IrExpr::Template { .. } => Ty::Str,
            IrExpr::Expect { .. } | IrExpr::Print { .. } => Ty::Unit,
            other => expr_ty_field(other),
        }
    }

    fn expr(&mut self, expr: &IrExpr, plain: bool) -> String {
        match expr {
            IrExpr::Int(value) => int_literal(*value),
            IrExpr::Float(value) => float_literal(*value),
            IrExpr::Str(value) => {
                // A plain string is built from a Rust literal, not from raw
                // pointer and length fields.
                if plain {
                    format!("crate::lt_str({})", rust_string(value))
                } else {
                    format!("String::from({})", rust_string(value))
                }
            }
            IrExpr::Bool(value) => value.to_string(),
            IrExpr::Var(name) => {
                let code = ident(name);
                if self.is_wrapped(name) {
                    return format!("{code}.borrow().clone()");
                }
                let plain = self.var_plain.get(name).copied().unwrap_or(false);
                match self.vars.get(name) {
                    Some(Ty::Fn(_, _)) | None => code,
                    Some(Ty::Error) => code,
                    Some(ty) if contains_generic(ty) => code,
                    Some(ty) if self.is_copy_ty(ty, plain) => code,
                    Some(_) => format!("{code}.clone()"),
                }
            }
            IrExpr::BindingRef { module, name, ty } => {
                let prefix = self.module_prefix(*module);
                let call = format!("{prefix}bind_{}()", ident(name));
                if plain {
                    let ty = ty.clone();
                    self.plain_of(&ty, &call)
                } else {
                    call
                }
            }
            IrExpr::List { items, ty } => self.list_literal(items, ty, plain),
            IrExpr::DictLit { entries, ty } => {
                let value_ty = match ty {
                    Ty::Dict(inner) => (**inner).clone(),
                    _ => Ty::Error,
                };
                let mut out = String::from("{ let mut dict = crate::lt::LtDict::new(); ");
                for (key, value) in entries {
                    let key_code = self.expr(key, false);
                    let value_code = self.expr(value, false);
                    let k = self.native_of(&Ty::Str, &key_code);
                    let v = self.native_of(&value_ty, &value_code);
                    out.push_str(&format!("dict = dict.insert({k}, {v}); "));
                }
                out.push_str("dict }");
                out
            }
            IrExpr::EmptyCollection { ty } => match ty {
                Ty::Map(_, _) => "BTreeMap::new()".to_string(),
                Ty::Set(_) => "BTreeSet::new()".to_string(),
                Ty::Dict(_) => "crate::lt::LtDict::new()".to_string(),
                Ty::List(_) => "Vec::new()".to_string(),
                _ => "Vec::new()".to_string(),
            },
            IrExpr::MapFrom { entries, .. } => {
                let source = self.expr(entries, plain);
                let entry_ty = match self.expr_ty(entries) {
                    Ty::List(inner) => inner.as_ref().clone(),
                    _ => Ty::Error,
                };
                let (first, second) = entry_fields(&entry_ty);
                format!(
                    "{{ let mut map = BTreeMap::new(); for entry in {source} {{ map.insert(entry.{}, entry.{}); }} map }}",
                    ident(&first),
                    ident(&second)
                )
            }
            IrExpr::StructNew {
                module,
                strukt,
                args,
                ty,
            } => {
                let is_api = self.is_api_named(&TypeName {
                    module: *module,
                    name: strukt.clone(),
                });
                let name = if is_api {
                    format!("crate::{}", self.plain_name(ty))
                } else {
                    let prefix = self.module_prefix(*module);
                    format!("{prefix}{}", type_ident(strukt))
                };
                let fields = args
                    .iter()
                    .map(|(field_name, value)| {
                        // A non-api struct keeps its native field types even in
                        // an api body.
                        let code = self.expr(value, is_api);
                        format!("{}: {}", ident(field_name), self.usage_arg(value, code))
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{name} {{ {fields} }}")
            }
            IrExpr::NewVariant {
                target,
                variant,
                args,
                ty,
            } => self.new_variant(target, variant, args, ty, plain),
            IrExpr::Field { base, name, ty } => {
                // A non-api struct keeps native field types, so an api body
                // converts the field it reads.
                let base_plain = self.expr_is_plain_api(base);
                let code = self.expr(base, plain);
                let access = format!("{}.{}", self.paren(code), ident(name));
                if plain && !base_plain {
                    let ty = ty.clone();
                    self.plain_of(&ty, &access)
                } else {
                    access
                }
            }
            IrExpr::Upcast { value, field, ty } => {
                let base_plain = self.expr_is_plain_api(value);
                let code = self.expr(value, plain);
                let access = format!("{}.{}", self.paren(code), ident(field));
                if plain && !base_plain {
                    let ty = ty.clone();
                    self.plain_of(&ty, &access)
                } else {
                    access
                }
            }
            IrExpr::FnCall {
                module,
                name,
                args,
                ty,
                type_args: _,
            } => {
                let target = self.fn_target(*module, name);
                let api = self.fn_is_api(*module, name);
                let arg_plain = plain || api;
                let params = self.fn_params(*module, name);
                let rendered = args
                    .iter()
                    .enumerate()
                    .map(|(index, arg)| {
                        // A literal adapts to the callee; a stored value keeps
                        // the shape it was produced with and is converted.
                        let arg_plain = if shape_fixed(arg) {
                            self.expr_is_plain_api(arg)
                        } else {
                            arg_plain
                        };
                        let code = self.expr(arg, arg_plain);
                        let code = match params.get(index) {
                            Some(param) if api && !arg_plain => self.plain_of(param, &code),
                            Some(param) if !api && arg_plain => self.native_of(param, &code),
                            _ => code,
                        };
                        self.usage_arg(arg, code)
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let call = format!("{target}({rendered})");
                if plain && !api {
                    let ty = ty.clone();
                    self.plain_of(&ty, &call)
                } else {
                    call
                }
            }
            IrExpr::FnRef { module, name, ty } => {
                let target = self.fn_target(*module, name);
                if matches!(ty, Ty::FnPtr(_, _)) {
                    target
                } else {
                    format!("Box::new({target})")
                }
            }
            // A lambda is emitted in the shape of the body that created it, so
            // its parameter and result types already match the call site.
            IrExpr::CallValue { callee, args, .. } => {
                let callee = self.expr(callee, plain);
                let rendered = args
                    .iter()
                    .map(|arg| self.expr(arg, plain))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("({callee})({rendered})")
            }
            IrExpr::WrapFnPtr { value, ty } => {
                let value = self.expr(value, plain);
                let target = self.ty(ty, plain);
                let params = match ty {
                    Ty::Fn(params, _) => params,
                    _ => return format!("Box::new({value}) as {target}"),
                };
                let names: Vec<String> = (0..params.len())
                    .map(|index| format!("__a{index}"))
                    .collect();
                format!(
                    "Box::new(move |{}| ({value})({})) as {target}",
                    names.join(", "),
                    names.join(", ")
                )
            }
            IrExpr::Lambda { params, body, .. } => self.lambda(params, body, plain),
            IrExpr::Bin {
                op,
                lhs,
                rhs,
                ty: _,
            } => {
                let actual = self.expr_ty(lhs);
                let left = self.expr(lhs, plain);
                let right = self.expr(rhs, plain);
                self.binary(*op, &left, &right, &actual)
            }
            IrExpr::Un { op, value, ty: _ } => {
                let operand_ty = self.expr_ty(value);
                let value = self.expr(value, plain);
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
                // A builtin on an api-shaped receiver works on the plain shape
                // even when the surrounding statement is native; its arguments
                // are host values either way.
                let recv_plain = plain || self.expr_is_plain_api(receiver);
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        // A closure follows the body it is written in: a plain
                        // combinator takes a plain closure.
                        if matches!(arg, IrExpr::Lambda { .. }) {
                            return self.expr(arg, plain);
                        }
                        let own = if shape_fixed(arg) {
                            self.expr_is_plain_api(arg)
                        } else {
                            false
                        };
                        let code = self.expr(arg, own);
                        let arg_ty = self.expr_ty(arg);
                        let code = self.native_of(&arg_ty, &code);
                        self.usage_arg(arg, code)
                    })
                    .collect();
                self.builtin(*kind, receiver, recv_ty, &rendered, ty, recv_plain)
            }
            IrExpr::Math { name, args, .. } => {
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        let code = self.expr(arg, plain);
                        self.usage_arg(arg, code)
                    })
                    .collect();
                match name.as_str() {
                    "pi" => "std::f64::consts::PI".to_string(),
                    "abs" => format!("({}).abs()", rendered[0]),
                    "floor" => format!("({}).floor()", rendered[0]),
                    "ceil" => format!("({}).ceil()", rendered[0]),
                    "round" => format!("({}).round()", rendered[0]),
                    "sqrt" => format!("({}).sqrt()", rendered[0]),
                    "pow" => format!("({}).powf({})", rendered[0], rendered[1]),
                    "min" => format!("({}).min({})", rendered[0], rendered[1]),
                    "max" => format!("({}).max({})", rendered[0], rendered[1]),
                    _ => "0.0".to_string(),
                }
            }
            IrExpr::Expect { name, args, .. } => {
                let plain_args = plain || args.iter().any(|arg| self.expr_is_plain_api(arg));
                let rendered: Vec<String> =
                    args.iter().map(|arg| self.expr(arg, plain_args)).collect();
                match name.as_str() {
                    "true" => format!("assert!({})", rendered[0]),
                    "false" => format!("assert!(!({}))", rendered[0]),
                    "eq" if plain_args => {
                        format!("assert!(({}) == ({}))", rendered[0], rendered[1])
                    }
                    "eq" => format!("assert_eq!({}, {})", rendered[0], rendered[1]),
                    "not_equal" if plain_args => {
                        format!("assert!(({}) != ({}))", rendered[0], rendered[1])
                    }
                    "not_equal" => format!("assert_ne!({}, {})", rendered[0], rendered[1]),
                    other => format!("panic!(\"unknown expect {other}\")"),
                }
            }
            IrExpr::Print { value } => {
                // A value with a native `Display` prints with the language's own
                // `println!`; only the types without one fall back to `lt_disp`.
                let code = self.expr(value, plain);
                if matches!(self.expr_ty(value), Ty::Float) {
                    return format!("println!(\"{{}}\", lt_disp_f64({code}))");
                }
                if self.expr_has_display(value) {
                    format!("println!(\"{{}}\", {code})")
                } else {
                    format!("println!(\"{{}}\", {}.lt_disp())", self.paren(code))
                }
            }
            IrExpr::ToStr { value, .. } => {
                let rendered = self.expr(value, plain);
                // `Display` renders the same text as `LtDisp`, so a value that
                // has it uses the prelude's `to_string`.
                let code = if self.expr_has_display(value) {
                    format!("{}.to_string()", self.paren(rendered))
                } else {
                    format!("{}.lt_disp()", self.paren(rendered))
                };
                if plain {
                    format!("crate::LtStr::from_string({code})")
                } else {
                    code
                }
            }
            IrExpr::Template { parts, exprs } => {
                let mut out = String::from("{ let mut __text = String::new(); ");
                for (index, part) in parts.iter().enumerate() {
                    if !part.is_empty() {
                        out.push_str(&format!("__text.push_str({}); ", rust_string(part)));
                    }
                    if let Some(inner) = exprs.get(index) {
                        let value = self.expr(inner, plain);
                        if self.expr_has_display(inner) {
                            out.push_str(&format!(
                                "__text.push_str(&{}.to_string()); ",
                                self.paren(value)
                            ));
                        } else {
                            out.push_str(&format!(
                                "__text.push_str(&{}.lt_disp()); ",
                                self.paren(value)
                            ));
                        }
                    }
                }
                if plain {
                    out.push_str("crate::LtStr::from_string(__text) }");
                } else {
                    out.push_str("__text }");
                }
                out
            }
            IrExpr::Try {
                value, source_ty, ..
            } => {
                let value = self.expr(value, plain);
                if plain {
                    match source_ty {
                        Ty::Option(inner)
                            if matches!(**inner, Ty::FnPtr(..)) || self.is_handle_named(inner) =>
                        {
                            format!(
                                "match {value} {{ Some(__value) => __value, None => return None }}"
                            )
                        }
                        Ty::Option(inner) => {
                            let option = format!("crate::{}", self.plain_name(source_ty));
                            let zero = self.zero_plain(inner);
                            format!(
                                "{{ let __v = {value}; if __v.tag == 0 {{ return {option} {{ tag: 0, _pad: [0; 7], value: {zero} }}; }} __v.value }}"
                            )
                        }
                        Ty::Result(ok, _) => {
                            let result = format!("crate::{}", self.plain_name(source_ty));
                            let zero = self.zero_plain(ok);
                            format!(
                                "{{ let __v = {value}; if __v.tag == 1 {{ return {result} {{ tag: 1, ok: {zero}, err: __v.err }}; }} __v.ok }}"
                            )
                        }
                        _ => value,
                    }
                } else {
                    match source_ty {
                        Ty::Option(_) => format!(
                            "match {value} {{ Some(__value) => __value, None => return None }}"
                        ),
                        Ty::Result(_, _) => format!(
                            "match {value} {{ Ok(__value) => __value, Err(__error) => return Err(__error) }}"
                        ),
                        _ => value,
                    }
                }
            }
            IrExpr::If {
                cond,
                then_block,
                else_branch,
                ..
            } => {
                let cond = self.expr(cond, plain);
                let then = self.block_expr(then_block, plain);
                match else_branch {
                    None => format!("if {cond} {then}"),
                    Some(IrElse::Block(block)) => {
                        format!("if {cond} {then} else {}", self.block_expr(block, plain))
                    }
                    Some(IrElse::If(inner)) => {
                        format!("if {cond} {then} else {}", self.expr(inner, plain))
                    }
                }
            }
            IrExpr::Match {
                scrutinee, arms, ..
            } => {
                let scrut_ty = self.expr_ty(scrutinee);
                let plain_match = plain && self.needs_plain_match(&scrut_ty);
                if plain_match {
                    return self.plain_match(scrutinee, arms, &scrut_ty, plain);
                }
                // A native match inside an api body keeps native arms, so the
                // arm bindings stay native; the result is converted once.
                let scrutinee = self.expr(scrutinee, plain);
                let mut out = format!("match {scrutinee} {{\n");
                for arm in arms {
                    let pattern = self.pattern(&arm.pattern, &scrut_ty, false);
                    let guard = arm
                        .guard
                        .as_ref()
                        .map(|guard| format!(" if {}", self.expr(guard, false)))
                        .unwrap_or_default();
                    let body = self.block_expr(&arm.body, false);
                    out.push_str(&format!("            {pattern}{guard} => {body},\n"));
                }
                out.push_str("        }");
                if plain {
                    let ty = match expr {
                        IrExpr::Match { ty, .. } => ty.clone(),
                        _ => Ty::Unit,
                    };
                    return self.plain_of(&ty, &out);
                }
                out
            }
            IrExpr::OrdCmp {
                left, right, ty, ..
            } => {
                let operand_ty = self.expr_ty(left);
                let left = self.expr(left, plain);
                let right = self.expr(right, plain);
                let cmp = self.cmp_expr(&operand_ty, &left, &right);
                format!(
                    "match {cmp} {{ CmpOrdering::Less => {}, CmpOrdering::Equal => {}, CmpOrdering::Greater => {} }}",
                    self.ordering_path(ty, "Less"),
                    self.ordering_path(ty, "Equal"),
                    self.ordering_path(ty, "Greater")
                )
            }
            IrExpr::Json {
                parse,
                args,
                prelude,
                ty,
                pretty: _,
            } => {
                let rendered: Vec<String> = args.iter().map(|arg| self.expr(arg, plain)).collect();
                let prefix = self.module_prefix(*prelude);
                let call = if *parse {
                    format!("{prefix}json_parse({}.as_str())", rendered[0])
                } else if rendered.len() > 1 {
                    format!("{prefix}json_pretty(&{}, {})", rendered[0], rendered[1])
                } else {
                    format!("{prefix}json_stringify(&{})", rendered[0])
                };
                if plain {
                    let ty = ty.clone();
                    self.plain_of(&ty, &call)
                } else {
                    call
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
        // `self.plain` marks an api body, which is emitted at the crate root.
        if module == self.current && !self.plain {
            String::new()
        } else {
            format!("crate::{}::", ident(&package_of(self.program, module)))
        }
    }

    /// Path to a function. `api` functions are emitted once at the crate root
    /// under their stable `<package>_<name>` symbol, not inside their module.
    fn fn_target(&self, module: ModuleId, name: &str) -> String {
        if let Some(decl) = self
            .program
            .modules
            .iter()
            .find(|m| m.id == module)
            .and_then(|m| m.functions.iter().find(|f| f.name == name))
        {
            if decl.is_api {
                return format!(
                    "crate::{}_{}",
                    sanitize(&package_of(self.program, module)),
                    ident(name)
                );
            }
            if self.plain {
                return format!(
                    "crate::{}::{}",
                    ident(&package_of(self.program, module)),
                    ident(name)
                );
            }
        }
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

    fn list_literal(&mut self, items: &[IrExpr], ty: &Ty, plain: bool) -> String {
        // A list holds native values; a fixed array follows the api shape.
        let element_plain = plain && matches!(ty, Ty::Array(..));
        let element_ty = match ty {
            Ty::List(inner) | Ty::Set(inner) => (**inner).clone(),
            Ty::Array(inner, dims) => {
                if dims.len() == 1 {
                    (**inner).clone()
                } else {
                    Ty::Array(inner.clone(), dims[1..].to_vec())
                }
            }
            _ => Ty::Error,
        };
        let rendered: Vec<String> = items
            .iter()
            .map(|item| {
                let own = if shape_fixed(item) {
                    self.expr_is_plain_api(item)
                } else {
                    element_plain
                };
                let code = self.expr(item, own);
                if own == element_plain {
                    code
                } else {
                    self.native_of(&element_ty, &code)
                }
            })
            .collect();
        match ty {
            Ty::Array(..) => {
                if plain {
                    format!(
                        "crate::{} {{ v: [{}] }}",
                        self.plain_name(ty),
                        rendered.join(", ")
                    )
                } else {
                    format!("[{}]", rendered.join(", "))
                }
            }
            _ => format!("vec![{}]", rendered.join(", ")),
        }
    }

    fn new_variant(
        &mut self,
        target: &VariantRef,
        variant: &str,
        args: &[IrExpr],
        ty: &Ty,
        plain: bool,
    ) -> String {
        // A plain enum has the C-ABI shape only when it is the api contract;
        // an ordinary one is the same Rust type in both shapes.
        let api_enum = match target {
            VariantRef::Enum { module, name } => self.is_api_named(&TypeName {
                module: *module,
                name: name.clone(),
            }),
            _ => true,
        };
        if plain && api_enum {
            return self.plain_variant(target, variant, args, ty, plain);
        }
        if api_enum {
            if let VariantRef::Enum { .. } = target {
                return self.plain_variant(target, variant, args, ty, true);
            }
        }
        let payload_plain = !matches!(target, VariantRef::Enum { .. }) || api_enum;
        let rendered: Vec<String> = args
            .iter()
            .map(|arg| {
                let own = if payload_plain || shape_fixed(arg) {
                    self.expr_is_plain_api(arg)
                } else {
                    false
                };
                let code = self.expr(arg, own);
                let code = if payload_plain {
                    code
                } else {
                    // A non-api enum keeps its native payload types.
                    let ty = self.expr_ty(arg);
                    self.native_of(&ty, &code)
                };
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

    fn plain_variant(
        &mut self,
        target: &VariantRef,
        variant: &str,
        args: &[IrExpr],
        ty: &Ty,
        plain: bool,
    ) -> String {
        let rendered: Vec<String> = args.iter().map(|arg| self.expr(arg, plain)).collect();
        let name = format!("crate::{}", self.plain_name(ty));
        match target {
            VariantRef::Option
                if matches!(option_inner(ty), Ty::FnPtr(..))
                    || self.is_handle_named(&option_inner(ty)) =>
            {
                if variant == "Some" || variant == "some" {
                    format!("Some({})", rendered[0])
                } else {
                    "None".to_string()
                }
            }
            VariantRef::Option => {
                if variant == "Some" || variant == "some" {
                    format!("{name}::some({})", rendered[0])
                } else {
                    format!("{name}::none()")
                }
            }
            VariantRef::Result => {
                if variant == "Ok" || variant == "ok" {
                    format!("{name}::ok({})", rendered[0])
                } else {
                    format!("{name}::err({})", rendered[0])
                }
            }
            VariantRef::Enum { .. } => {
                // The generated constructor reads like the idiomatic variant.
                let plain_name = format!("crate::{}", self.plain_name(ty));
                format!(
                    "{plain_name}::{}({})",
                    type_ident(variant),
                    rendered.join(", ")
                )
            }
        }
    }

    /// Whether a value has a native `Display`, so a usage example can print it
    /// with `println!("{}", value)` instead of the runtime's `lt_disp`.
    fn expr_has_display(&self, expr: &IrExpr) -> bool {
        match self.expr_ty(expr) {
            Ty::Int | Ty::Bool | Ty::Str => true,
            // An `api` record and an ordinary struct/enum are the same Rust
            // type, and both carry `Display`.
            Ty::Named(..) => true,
            Ty::Option(_) | Ty::Result(_, _) => {
                self.expr_is_plain_api(expr) && self.plain_supports_traits(&self.expr_ty(expr))
            }
            _ => false,
        }
    }

    fn fn_params(&self, module: ModuleId, name: &str) -> Vec<Ty> {
        self.program.modules[module]
            .functions
            .iter()
            .find(|decl| decl.name == name)
            .map(|decl| decl.params.iter().map(|param| param.ty.clone()).collect())
            .unwrap_or_default()
    }

    /// An `Option`/`Result` of a thin function pointer or a handle is already
    /// the native host type, so it needs no conversion.
    fn plain_is_native(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Handle(_) | Ty::Fn(_, _) | Ty::FnPtr(..) => true,
            Ty::Option(inner) => matches!(**inner, Ty::FnPtr(..)) || self.is_handle_named(inner),
            _ => false,
        }
    }

    /// Wrap a native value so it can be used in an api body, which works on the
    /// plain contract shape.
    fn plain_of(&self, ty: &Ty, code: &str) -> String {
        if self.plain_is_native(ty) || !self.type_is_api_shape(ty) {
            return code.to_string();
        }
        match ty {
            Ty::Str => format!("crate::LtStr::from_string({code})"),
            Ty::Option(_) | Ty::Result(_, _) | Ty::Array(..) => {
                format!("crate::{}::from_native({code})", self.plain_name(ty))
            }
            _ => code.to_string(),
        }
    }

    /// Unwrap a plain value for native code.
    fn native_of(&self, ty: &Ty, code: &str) -> String {
        if self.plain_is_native(ty) || !self.type_is_api_shape(ty) {
            return code.to_string();
        }
        match ty {
            Ty::Str => format!("({code}).as_str().to_string()"),
            Ty::Option(_) | Ty::Result(_, _) | Ty::Array(..) => format!("({code}).to_native()"),
            _ => code.to_string(),
        }
    }

    fn zero_plain(&self, ty: &Ty) -> String {
        match ty {
            Ty::Handle(_) => "std::ptr::null_mut()".to_string(),
            Ty::Int => "0i64".to_string(),
            Ty::Float => "0.0f64".to_string(),
            Ty::Bool => "false".to_string(),
            Ty::Str => "crate::LtStr { ptr: std::ptr::null(), len: 0 }".to_string(),
            Ty::FnPtr(..) => "unsafe { std::mem::zeroed() }".to_string(),
            Ty::Named(..) | Ty::Array(..) | Ty::Option(_) | Ty::Result(_, _) => {
                format!("unsafe {{ std::mem::zeroed::<{}>() }}", self.ty(ty, true))
            }
            _ => "()".to_string(),
        }
    }

    fn builtin(
        &mut self,
        kind: Builtin,
        receiver: &IrExpr,
        recv_ty: &Ty,
        rendered: &[String],
        result_ty: &Ty,
        plain: bool,
    ) -> String {
        let recv = self.expr(receiver, plain);
        let arg = |index: usize| rendered.get(index).cloned().unwrap_or_default();
        let code = self.builtin_code(kind, receiver, &recv, recv_ty, result_ty, plain, arg);
        // A host collection returns a native value (an `Option` lookup or a
        // joined string); an api body needs the plain one.
        let native_result = matches!(
            kind,
            Builtin::StrParseInt
                | Builtin::StrParseFloat
                | Builtin::StrChar
                | Builtin::ListGet
                | Builtin::ListPop
                | Builtin::MapGet
                | Builtin::DictGet
                | Builtin::ListJoin
        );
        if plain && native_result {
            let ty = result_ty.clone();
            self.plain_of(&ty, &code)
        } else {
            code
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn builtin_code(
        &mut self,
        kind: Builtin,
        receiver: &IrExpr,
        recv: &str,
        recv_ty: &Ty,
        result_ty: &Ty,
        plain: bool,
        arg: impl Fn(usize) -> String,
    ) -> String {
        match kind {
            Builtin::StrLen => {
                if plain {
                    format!("(({recv}).as_str().chars().count() as i64)")
                } else {
                    format!("(({recv}).chars().count() as i64)")
                }
            }
            Builtin::StrTrim => {
                if plain {
                    format!("crate::LtStr::from_string(({recv}).as_str().trim().to_string())")
                } else {
                    format!("({recv}).trim().to_string()")
                }
            }
            Builtin::StrTrimIndent => {
                if plain {
                    format!("crate::LtStr::from_string(crate::lt::str_trim_indent(&({recv}).as_str()))")
                } else {
                    format!("crate::lt::str_trim_indent(&{recv})")
                }
            }
            Builtin::StrLower => {
                if plain {
                    format!("crate::LtStr::from_string(({recv}).as_str().to_lowercase())")
                } else {
                    format!("({recv}).to_lowercase()")
                }
            }
            Builtin::StrUpper => {
                if plain {
                    format!("crate::LtStr::from_string(({recv}).as_str().to_uppercase())")
                } else {
                    format!("({recv}).to_uppercase()")
                }
            }
            Builtin::StrSplit => {
                if plain {
                    format!(
                        "(({recv}).as_str().split(({}).as_str()).map(|s| crate::LtStr::from_string(s.to_string())).collect::<Vec<_>>())",
                        arg(0)
                    )
                } else {
                    format!("crate::lt::str_split(&{recv}, &{})", arg(0))
                }
            }
            Builtin::StrStartsWith => {
                if plain {
                    format!("({recv}).as_str().starts_with(({}).as_str())", arg(0))
                } else {
                    format!("({recv}).starts_with(&{})", arg(0))
                }
            }
            Builtin::StrEndsWith => {
                if plain {
                    format!("({recv}).as_str().ends_with(({}).as_str())", arg(0))
                } else {
                    format!("({recv}).ends_with(&{})", arg(0))
                }
            }
            Builtin::StrContains => {
                if plain {
                    format!("({recv}).as_str().contains(({}).as_str())", arg(0))
                } else {
                    format!("({recv}).contains(&{})", arg(0))
                }
            }
            Builtin::StrReplace => {
                if plain {
                    format!(
                        "crate::LtStr::from_string(({recv}).as_str().replace(({}).as_str(), ({}).as_str()))",
                        arg(0),
                        arg(1)
                    )
                } else {
                    format!("({recv}).replace(&{}, &{})", arg(0), arg(1))
                }
            }
            Builtin::StrSlice => {
                if plain {
                    format!(
                        "crate::LtStr::from_string(crate::lt::str_slice(&({recv}).as_str(), {}, {}))",
                        arg(0),
                        arg(1)
                    )
                } else {
                    format!("crate::lt::str_slice(&{recv}, {}, {})", arg(0), arg(1))
                }
            }
            Builtin::StrChars => {
                if plain {
                    format!("({recv}).as_str().chars().map(|c| crate::LtStr::from_string(c.to_string())).collect::<Vec<_>>()")
                } else {
                    format!("({recv}).chars().map(String::from).collect::<Vec<_>>()")
                }
            }
            Builtin::StrParseInt => {
                if plain {
                    format!("crate::lt::parse_i64(&({recv}).as_str())")
                } else {
                    format!("crate::lt::parse_i64(&{recv})")
                }
            }
            Builtin::StrParseFloat => {
                if plain {
                    format!("crate::lt::parse_f64(&({recv}).as_str())")
                } else {
                    format!("crate::lt::parse_f64(&{recv})")
                }
            }
            Builtin::StrChar => format!("crate::lt::str_char_at(&{recv}, {})", arg(0)),
            Builtin::ListLen => format!("(({recv}).len() as i64)"),
            Builtin::ArrayLen => {
                let plain_recv = plain || self.expr_is_plain_api(receiver);
                if plain_recv {
                    format!("(({recv}).v.len() as i64)")
                } else {
                    format!("(({recv}).len() as i64)")
                }
            }
            Builtin::ListGet => format!(
                "{{ let mut __v = {recv}; let __i = {}; if __i >= 0 && (__i as usize) < __v.len() {{ Some(__v.swap_remove(__i as usize)) }} else {{ None }} }}",
                arg(0)
            ),
            Builtin::ArrayGet => {
                if plain {
                    let option = format!("crate::{}", self.plain_name(result_ty));
                    let inner = option_inner(result_ty);
                    let zero = self.zero_plain(&inner);
                    format!(
                        "{{ let __v = {recv}; if {} >= 0 && ({} as usize) < __v.v.len() {{ {option} {{ tag: 1, _pad: [0; 7], value: __v.v[{} as usize] }} }} else {{ {option} {{ tag: 0, _pad: [0; 7], value: {zero} }} }} }}",
                        arg(0), arg(0), arg(0)
                    )
                } else {
                    format!(
                        "{{ let __v = {recv}; let __i = {}; if __i >= 0 && (__i as usize) < __v.len() {{ __v.into_iter().nth(__i as usize) }} else {{ None }} }}",
                        arg(0)
                    )
                }
            }
            Builtin::ListPush => format!("{{ let mut __v = ({recv}).clone(); __v.push({}); __v }}", arg(0)),
            Builtin::ListPop => format!("{{ let mut __v = ({recv}).clone(); __v.pop() }}"),
            Builtin::ListMap => format!(
                "{{ let __f = {}; ({recv}).iter().cloned().map(|__x| __f(__x)).collect::<Vec<_>>() }}",
                arg(0)
            ),
            Builtin::ListFilter => format!(
                "{{ let __f = {}; ({recv}).iter().cloned().filter(|__x| __f(__x.clone())).collect::<Vec<_>>() }}",
                arg(0)
            ),
            Builtin::ListFold => format!(
                "{{ let __f = {}; ({recv}).iter().cloned().fold({}, |__a, __x| __f(__a, __x)) }}",
                arg(1), arg(0)
            ),
            Builtin::ListAny => format!(
                "{{ let __f = {}; ({recv}).iter().cloned().any(|__x| __f(__x)) }}",
                arg(0)
            ),
            Builtin::ListAll => format!(
                "{{ let __f = {}; ({recv}).iter().cloned().all(|__x| __f(__x)) }}",
                arg(0)
            ),
            Builtin::ListSort => format!(
                "{{ let mut __v = ({recv}).clone(); __v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(CmpOrdering::Equal)); __v }}"
            ),
            Builtin::ListSortBy => format!(
                "{{ let __f = {}; let mut __v = ({recv}).clone(); __v.sort_by(|a, b| __f(a.clone()).partial_cmp(&__f(b.clone())).unwrap_or(CmpOrdering::Equal)); __v }}",
                arg(0)
            ),
            Builtin::ListEnumerate => {
                let entry = list_elem(result_ty);
                let entry_ty = self.type_ctor(&entry);
                let (first, second) = entry_fields(&entry);
                format!(
                    "({recv}).iter().cloned().enumerate().map(|(i, x)| {entry_ty} {{ {}: i as i64, {}: x }}).collect::<Vec<_>>()",
                    ident(&first),
                    ident(&second)
                )
            }
            Builtin::ListZip => {
                let entry = list_elem(result_ty);
                let entry_ty = self.type_ctor(&entry);
                let (first, second) = entry_fields(&entry);
                format!(
                    "({recv}).iter().cloned().zip(({}).iter().cloned()).map(|(a, b)| {entry_ty} {{ {}: a, {}: b }}).collect::<Vec<_>>()",
                    arg(0),
                    ident(&first),
                    ident(&second)
                )
            }
            Builtin::ListReverse => format!("({recv}).iter().rev().cloned().collect::<Vec<_>>()"),
            Builtin::ListConcat => format!("{{ let mut __v = ({recv}).clone(); __v.extend({}); __v }}", arg(0)),
            Builtin::ListContains => format!("({recv}).contains(&{})", arg(0)),
            Builtin::ListIndexOf => format!(
                "({recv}).iter().position(|__x| *__x == {}).map(|index| index as i64)",
                arg(0)
            ),
            Builtin::ListJoin => format!(
                "({recv}).iter().map(|__x| __x.lt_disp()).collect::<Vec<_>>().join(&{})",
                arg(0)
            ),
            Builtin::MapLen | Builtin::DictLen | Builtin::SetLen => {
                format!("(({recv}).len() as i64)")
            }
            Builtin::MapGet => format!("{{ let mut __m = {recv}; __m.remove(&{}) }}", arg(0)),
            Builtin::DictGet => format!("{{ let mut __d = {recv}; __d.take(&{}) }}", arg(0)),
            Builtin::MapInsert => format!(
                "{{ let mut __m = ({recv}).clone(); __m.insert({}, {}); __m }}",
                arg(0), arg(1)
            ),
            Builtin::DictInsert => format!(
                "{{ let mut __d = ({recv}).clone(); __d = __d.insert({}, {}); __d }}",
                arg(0), arg(1)
            ),
            Builtin::MapRemove => format!("{{ let mut __m = ({recv}).clone(); __m.remove(&{}); __m }}", arg(0)),
            Builtin::DictRemove => format!("{{ let mut __d = ({recv}).clone(); __d = __d.remove(&{}); __d }}", arg(0)),
            Builtin::MapKeys => format!("({recv}).keys().cloned().collect::<Vec<_>>()"),
            Builtin::MapValues => format!("({recv}).values().cloned().collect::<Vec<_>>()"),
            Builtin::DictKeys => format!("({recv}).keys()"),
            Builtin::DictValues => format!("({recv}).values()"),
            Builtin::MapContainsKey => format!("({recv}).contains_key(&{})", arg(0)),
            Builtin::DictContainsKey => format!("({recv}).get(&{}).is_some()", arg(0)),
            Builtin::SetInsert => format!("{{ let mut __s = ({recv}).clone(); __s.insert({}); __s }}", arg(0)),
            Builtin::SetRemove => format!("{{ let mut __s = ({recv}).clone(); __s.remove(&{}); __s }}", arg(0)),
            Builtin::SetContains => format!("({recv}).contains(&{})", arg(0)),
            Builtin::SetUnion => {
                format!("({recv}).union(&{}).cloned().collect::<BTreeSet<_>>()", arg(0))
            }
            Builtin::SetIntersect => {
                format!("({recv}).intersection(&{}).cloned().collect::<BTreeSet<_>>()", arg(0))
            }
            Builtin::SetDifference => {
                format!("({recv}).difference(&{}).cloned().collect::<BTreeSet<_>>()", arg(0))
            }
            Builtin::SetItems => format!("({recv}).iter().cloned().collect::<Vec<_>>()"),
            Builtin::MapEntries | Builtin::DictEntries => {
                let entry = list_elem(result_ty);
                let entry_ty = self.type_ctor(&entry);
                let (first, second) = entry_fields(&entry);
                if matches!(kind, Builtin::DictEntries) {
                    format!(
                        "({recv}).entries.iter().map(|(k, v)| {entry_ty} {{ {}: k.clone(), {}: v.clone() }}).collect::<Vec<_>>()",
                        ident(&first),
                        ident(&second)
                    )
                } else {
                    format!(
                        "({recv}).iter().map(|(k, v)| {entry_ty} {{ {}: k.clone(), {}: v.clone() }}).collect::<Vec<_>>()",
                        ident(&first),
                        ident(&second)
                    )
                }
            }
            Builtin::OptionIsSome => {
                if plain && !matches!(option_inner(recv_ty), Ty::FnPtr(..)) {
                    format!("(({recv}).tag == 1)")
                } else {
                    format!("({recv}).is_some()")
                }
            }
            Builtin::OptionIsNone => {
                if plain && !matches!(option_inner(recv_ty), Ty::FnPtr(..)) {
                    format!("(({recv}).tag == 0)")
                } else {
                    format!("({recv}).is_none()")
                }
            }
            Builtin::OptionUnwrap => {
                if plain && !matches!(option_inner(recv_ty), Ty::FnPtr(..)) {
                    format!("{{ let __v = {recv}; if __v.tag == 0 {{ panic!(\"unwrap on None\") }} __v.value }}")
                } else {
                    format!("({recv}).unwrap()")
                }
            }
            Builtin::OptionUnwrapOr => {
                if plain && !matches!(option_inner(recv_ty), Ty::FnPtr(..)) {
                    format!("{{ let __v = {recv}; if __v.tag == 1 {{ __v.value }} else {{ {} }} }}", arg(0))
                } else {
                    format!("({recv}).unwrap_or({})", arg(0))
                }
            }
            Builtin::OptionMap => {
                if plain && !matches!(option_inner(recv_ty), Ty::FnPtr(..)) {
                    let option = format!("crate::{}", self.plain_name(result_ty));
                    let zero = self.zero_plain(&option_inner(result_ty));
                    format!(
                        "{{ let __f = {}; let __v = {recv}; if __v.tag == 1 {{ {option} {{ tag: 1, _pad: [0; 7], value: __f(__v.value) }} }} else {{ {option} {{ tag: 0, _pad: [0; 7], value: {zero} }} }} }}",
                        arg(0)
                    )
                } else {
                    format!(
                        "{{ let __f = {}; ({recv}).map(|__x| __f(__x)) }}",
                        arg(0)
                    )
                }
            }
            Builtin::OptionAndThen => {
                if plain && !matches!(option_inner(recv_ty), Ty::FnPtr(..)) {
                    let option = format!("crate::{}", self.plain_name(result_ty));
                    let zero = self.zero_plain(&option_inner(result_ty));
                    format!(
                        "{{ let __f = {}; let __v = {recv}; if __v.tag == 1 {{ __f(__v.value) }} else {{ {option} {{ tag: 0, _pad: [0; 7], value: {zero} }} }} }}",
                        arg(0)
                    )
                } else {
                    format!(
                        "{{ let __f = {}; ({recv}).and_then(|__x| __f(__x)) }}",
                        arg(0)
                    )
                }
            }
            Builtin::ResultIsOk => {
                if plain {
                    format!("(({recv}).tag == 0)")
                } else {
                    format!("({recv}).is_ok()")
                }
            }
            Builtin::ResultIsErr => {
                if plain {
                    format!("(({recv}).tag == 1)")
                } else {
                    format!("({recv}).is_err()")
                }
            }
            Builtin::ResultUnwrap => {
                if plain {
                    format!("{{ let __v = {recv}; if __v.tag == 1 {{ panic!(\"unwrap on Err\") }} __v.ok }}")
                } else {
                    format!("({recv}).unwrap()")
                }
            }
            Builtin::ResultUnwrapOr => {
                if plain {
                    format!("{{ let __v = {recv}; if __v.tag == 0 {{ __v.ok }} else {{ {} }} }}", arg(0))
                } else {
                    format!("({recv}).unwrap_or({})", arg(0))
                }
            }
            Builtin::ResultMap => {
                if plain {
                    let result = format!("crate::{}", self.plain_name(result_ty));
                    let ok_zero = self.zero_plain(&result_ok(result_ty));
                    let err_zero = self.zero_plain(&result_err(result_ty));
                    format!(
                        "{{ let __f = {}; let __v = {recv}; if __v.tag == 0 {{ {result} {{ tag: 0, ok: __f(__v.ok), err: {err_zero} }} }} else {{ {result} {{ tag: 1, ok: {ok_zero}, err: __v.err }} }} }}",
                        arg(0)
                    )
                } else {
                    format!(
                        "{{ let __f = {}; ({recv}).map(|__x| __f(__x)) }}",
                        arg(0)
                    )
                }
            }
            Builtin::ResultMapErr => {
                if plain {
                    let result = format!("crate::{}", self.plain_name(result_ty));
                    let ok_zero = self.zero_plain(&result_ok(result_ty));
                    let err_zero = self.zero_plain(&result_err(result_ty));
                    format!(
                        "{{ let __f = {}; let __v = {recv}; if __v.tag == 0 {{ {result} {{ tag: 0, ok: __v.ok, err: {err_zero} }} }} else {{ {result} {{ tag: 1, ok: {ok_zero}, err: __f(__v.err) }} }} }}",
                        arg(0)
                    )
                } else {
                    format!(
                        "{{ let __f = {}; ({recv}).map_err(|__e| __f(__e)) }}",
                        arg(0)
                    )
                }
            }
            Builtin::ResultAndThen => {
                if plain {
                    let result = format!("crate::{}", self.plain_name(result_ty));
                    let ok_zero = self.zero_plain(&result_ok(result_ty));
                    format!(
                        "{{ let __f = {}; let __v = {recv}; if __v.tag == 0 {{ __f(__v.ok) }} else {{ {result} {{ tag: 1, ok: {ok_zero}, err: __v.err }} }} }}",
                        arg(0)
                    )
                } else {
                    format!(
                        "{{ let __f = {}; ({recv}).and_then(|__x| __f(__x)) }}",
                        arg(0)
                    )
                }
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

    /// True when `name` is a capture snapshot that some lambda assigns.
    fn is_wrapped(&self, name: &str) -> bool {
        self.wrapped
            .get(&self.current)
            .is_some_and(|names| names.contains(name))
            && self.vars.get(name).is_some_and(|ty| !contains_fn_trait(ty))
    }

    /// Whether this `let` declares a capture snapshot that must be wrapped.
    fn wraps_capture(&self, name: &str, ty: &Ty) -> bool {
        !contains_fn_trait(ty)
            && self
                .wrapped
                .get(&self.current)
                .is_some_and(|names| names.contains(name))
    }

    fn lambda(&mut self, params: &[IrParam], body: &IrLambdaBody, plain: bool) -> String {
        let rendered = params
            .iter()
            .map(|param| format!("{}: {}", ident(&param.name), self.ty(&param.ty, plain)))
            .collect::<Vec<_>>()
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
            Vec::new()
        };
        let saved = self.vars.clone();
        let saved_plain = self.var_plain.clone();
        for param in params {
            self.vars.insert(param.name.clone(), param.ty.clone());
            self.var_plain.insert(param.name.clone(), plain);
        }
        self.lambda_depth += 1;
        let result = match body {
            IrLambdaBody::Expr(expr) => {
                let value = self.expr(expr, plain);
                format!("Box::new(move |{rendered}| {value})")
            }
            IrLambdaBody::Block(block) => {
                let body = self.block_expr(block, plain);
                format!("Box::new(move |{rendered}| {body})")
            }
        };
        self.lambda_depth -= 1;
        self.vars = saved;
        self.var_plain = saved_plain;
        if clones.is_empty() {
            result
        } else {
            let mut prelude = String::from("{ ");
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

    fn pattern(&mut self, pattern: &IrPattern, ty: &Ty, plain: bool) -> String {
        match pattern {
            IrPattern::Wildcard => "_".to_string(),
            IrPattern::Binding { name, ty } => {
                self.vars.insert(name.clone(), ty.clone());
                self.var_plain.insert(name.clone(), plain);
                ident(name)
            }
            IrPattern::Struct {
                ty: struct_ty,
                fields,
            } => {
                let name = self.ty(struct_ty, plain);
                let prefix = name;
                let mut rendered = fields
                    .iter()
                    .map(|(field_name, field_ty, child)| {
                        format!(
                            "{}: {}",
                            ident(field_name),
                            self.pattern(child, field_ty, plain)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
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
                format!("{prefix} {{ {rendered} }}")
            }
            IrPattern::Variant { variant, args } => match ty {
                Ty::Option(_) => {
                    if variant == "Some" || variant == "some" {
                        format!("Some({})", self.pattern(&args[0], &option_inner(ty), plain))
                    } else {
                        "None".to_string()
                    }
                }
                Ty::Result(_, _) => {
                    if variant == "Ok" || variant == "ok" {
                        format!("Ok({})", self.pattern(&args[0], &result_ok(ty), plain))
                    } else {
                        format!("Err({})", self.pattern(&args[0], &result_err(ty), plain))
                    }
                }
                Ty::Named(name, _) => {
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
                        path
                    } else {
                        let rendered = args
                            .iter()
                            .enumerate()
                            .map(|(index, child)| {
                                self.pattern(child, payload.get(index).unwrap_or(&Ty::Error), plain)
                            })
                            .collect::<Vec<_>>()
                            .join(", ");
                        format!("{path}({rendered})")
                    }
                }
                _ => "_".to_string(),
            },
        }
    }

    /// A `match` in an `api fn` body sees the C-ABI shape: an `api enum` is a
    /// tag-plus-union struct, and `Option`/`Result` over one is a plain struct.
    /// Rust patterns cannot destructure those, so compile the arms to tag
    /// checks plus `let` bindings instead of a native `match`.
    fn needs_plain_match(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Named(name, _) => {
                self.is_api_named(name)
                    && self
                        .program
                        .modules
                        .iter()
                        .find(|m| m.id == name.module)
                        .map(|m| m.enums.iter().any(|e| e.name == name.name))
                        .unwrap_or(false)
            }
            Ty::Option(inner) => !(matches!(**inner, Ty::FnPtr(..)) || self.is_handle_named(inner)),
            Ty::Result(ok, err) => self.type_is_api_shape(ok) && self.type_is_api_shape(err),
            _ => false,
        }
    }

    fn plain_match(
        &mut self,
        scrutinee: &IrExpr,
        arms: &[IrArm],
        scrut_ty: &Ty,
        plain: bool,
    ) -> String {
        let scrutinee = self.expr(scrutinee, plain);
        let label = format!("'__lt_match{}", self.plain_match_depth);
        self.plain_match_depth += 1;
        let mut out =
            format!("{{\n            let __scrut = {scrutinee};\n            {label}: {{\n");
        for arm in arms {
            let mut conds = Vec::new();
            let mut lets = Vec::new();
            self.plain_pattern(&arm.pattern, scrut_ty, "__scrut", &mut conds, &mut lets);
            let cond = if conds.is_empty() {
                "true".to_string()
            } else {
                conds.join(" && ")
            };
            let guard = arm.guard.as_ref().map(|guard| self.expr(guard, plain));
            let body = self.block_expr(&arm.body, plain);
            out.push_str(&format!("                if {cond} {{\n"));
            for line in &lets {
                out.push_str("                    ");
                out.push_str(line);
                out.push('\n');
            }
            match guard {
                Some(guard) => out.push_str(&format!(
                    "                    if {guard} {{\n                        break {label} ({body});\n                    }}\n"
                )),
                None => out.push_str(&format!(
                    "                    break {label} ({body});\n"
                )),
            }
            out.push_str("                }\n");
        }
        out.push_str("                unreachable!()\n            }\n        }");
        self.plain_match_depth -= 1;
        out
    }

    fn plain_pattern(
        &mut self,
        pattern: &IrPattern,
        ty: &Ty,
        expr: &str,
        conds: &mut Vec<String>,
        lets: &mut Vec<String>,
    ) {
        match pattern {
            IrPattern::Wildcard => {}
            IrPattern::Binding { name, ty } => {
                self.vars.insert(name.clone(), ty.clone());
                self.var_plain.insert(name.clone(), true);
                if name != "_" {
                    lets.push(format!("let {} = {expr};", ident(name)));
                }
            }
            IrPattern::Struct { fields, .. } => {
                for (field_name, field_ty, child) in fields {
                    let child_expr = format!("({expr}).{}", ident(field_name));
                    self.plain_pattern(child, field_ty, &child_expr, conds, lets);
                }
            }
            IrPattern::Variant { variant, args } => match ty {
                Ty::Named(..) => {
                    let (index, payload) = self.variant_info(ty, variant);
                    conds.push(format!("({expr}).tag == {index}"));
                    let union = format!("unsafe {{ ({expr}).u.{} }}", type_ident(variant));
                    if payload.len() == 1 {
                        if let Some(child) = args.first() {
                            self.plain_pattern(child, &payload[0], &union, conds, lets);
                        }
                    } else {
                        for (index, child) in args.iter().enumerate() {
                            let field = format!("({union})._v{index}");
                            self.plain_pattern(
                                child,
                                payload.get(index).unwrap_or(&Ty::Error),
                                &field,
                                conds,
                                lets,
                            );
                        }
                    }
                }
                Ty::Option(inner)
                    if matches!(**inner, Ty::FnPtr(..)) || self.is_handle_named(inner) =>
                {
                    if variant == "Some" || variant == "some" {
                        conds.push(format!("({expr}).is_some()"));
                        if let Some(child) = args.first() {
                            let value = format!("({expr}).unwrap()");
                            self.plain_pattern(child, inner, &value, conds, lets);
                        }
                    } else {
                        conds.push(format!("({expr}).is_none()"));
                    }
                }
                Ty::Option(inner) => {
                    if variant == "Some" || variant == "some" {
                        conds.push(format!("({expr}).tag == 1"));
                        if let Some(child) = args.first() {
                            let value = format!("({expr}).value");
                            self.plain_pattern(child, inner, &value, conds, lets);
                        }
                    } else {
                        conds.push(format!("({expr}).tag == 0"));
                    }
                }
                Ty::Result(ok, err) => {
                    if variant == "Ok" || variant == "ok" {
                        conds.push(format!("({expr}).tag == 0"));
                        if let Some(child) = args.first() {
                            let value = format!("({expr}).ok");
                            self.plain_pattern(child, ok, &value, conds, lets);
                        }
                    } else {
                        conds.push(format!("({expr}).tag == 1"));
                        if let Some(child) = args.first() {
                            let value = format!("({expr}).err");
                            self.plain_pattern(child, err, &value, conds, lets);
                        }
                    }
                }
                _ => {}
            },
        }
    }

    fn variant_info(&self, ty: &Ty, variant: &str) -> (usize, Vec<Ty>) {
        match ty {
            Ty::Option(inner) => {
                if variant == "Some" || variant == "some" {
                    (1, vec![inner.as_ref().clone()])
                } else {
                    (0, Vec::new())
                }
            }
            Ty::Result(ok, err) => {
                if variant == "Ok" || variant == "ok" {
                    (0, vec![ok.as_ref().clone()])
                } else {
                    (1, vec![err.as_ref().clone()])
                }
            }
            Ty::Named(name, _) => self
                .program
                .modules
                .iter()
                .find(|m| m.id == name.module)
                .and_then(|m| m.enums.iter().find(|e| e.name == name.name))
                .and_then(|decl| {
                    decl.variants
                        .iter()
                        .position(|v| v.name == variant)
                        .map(|index| (index, decl.variants[index].payload.clone()))
                })
                .unwrap_or((0, Vec::new())),
            _ => (0, Vec::new()),
        }
    }

    /* --- API root ------------------------------------------------------ */

    fn api_root(&mut self) -> String {
        let mut out = String::new();
        let mut api_structs = Vec::new();
        let mut api_enums = Vec::new();
        let mut api_fns = Vec::new();
        for module in &self.program.modules {
            for strukt in &module.structs {
                if strukt.is_api {
                    api_structs.push((module.id, strukt.clone()));
                }
            }
            for enumeration in &module.enums {
                if enumeration.is_api {
                    api_enums.push((module.id, enumeration.clone()));
                }
            }
            for function in &module.functions {
                if function.is_api {
                    api_fns.push((module.id, function.clone()));
                }
            }
        }
        if api_structs.is_empty() && api_enums.is_empty() && api_fns.is_empty() {
            return out;
        }
        out.push_str("    /* --- api contract (C ABI) --- */\n");
        out.push_str("    use crate::lt::LtDisp;\n");
        out.push_str("    use std::cmp::Ordering as CmpOrdering;\n");
        out.push_str("    use std::collections::{BTreeMap, BTreeSet};\n\n");
        out.push_str("    #[repr(C)]\n    #[derive(Clone, Copy)]\n    pub struct LtStr { pub ptr: *const u8, pub len: usize }\n\n");
        out.push_str(
            "    impl LtStr {\n        pub fn as_str(&self) -> &str { unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.ptr, self.len)) } }\n        pub fn from_string(value: String) -> LtStr {\n            let bytes = value.into_bytes().into_boxed_slice();\n            let ptr = bytes.as_ptr();\n            let len = bytes.len();\n            std::mem::forget(bytes);\n            LtStr { ptr, len }\n        }\n    }\n    impl From<&str> for LtStr { fn from(value: &str) -> Self { LtStr::from_string(value.to_string()) } }
    impl PartialEq for LtStr { fn eq(&self, other: &Self) -> bool { self.as_str() == other.as_str() } }\n    impl Eq for LtStr {}\n    impl PartialOrd for LtStr { fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(other)) } }\n    impl Ord for LtStr { fn cmp(&self, other: &Self) -> std::cmp::Ordering { self.as_str().cmp(other.as_str()) } }\n    impl std::fmt::Display for LtStr { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.as_str()) } }\n    impl crate::lt::LtDisp for LtStr { fn lt_disp(&self) -> String { self.as_str().to_string() } }\n\n",
        );
        out.push_str(
            "    impl core::fmt::Debug for LtStr { fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result { f.write_str(self.as_str()) } }\n\n",
        );
        out.push_str(
            "    pub fn lt_str(value: &'static str) -> LtStr {\n        LtStr { ptr: value.as_ptr(), len: value.len() }\n    }\n\n",
        );
        out.push_str("    #[no_mangle]\n    pub extern \"C\" fn lt_arena_reset() {}\n\n");
        for (module, strukt) in &api_structs {
            if strukt.is_handle {
                continue;
            }
            self.current = *module;
            let name = format!(
                "{}_{}",
                sanitize(&package_of(self.program, *module)),
                type_ident(&strukt.name)
            );
            out.push_str(&format!(
                "    #[repr(C)]\n    #[derive(Clone, Copy)]\n    pub struct {name} {{\n"
            ));
            for f in &strukt.fields {
                out.push_str(&format!(
                    "        pub {}: {},\n",
                    ident(&f.name),
                    self.ty(&f.ty, true)
                ));
            }
            out.push_str("    }\n\n");
            if strukt
                .fields
                .iter()
                .all(|field| self.plain_supports_traits(&field.ty))
            {
                let impls = self.plain_struct_impls(*module, &name, strukt);
                out.push_str(&impls);
            }
        }
        for (module, enumeration) in &api_enums {
            self.current = *module;
            let name = format!(
                "{}_{}",
                sanitize(&package_of(self.program, *module)),
                type_ident(&enumeration.name)
            );
            out.push_str(&format!(
                "    #[repr(C)]\n    #[derive(Clone, Copy)]\n    pub union {name}U {{\n"
            ));
            for variant in &enumeration.variants {
                if variant.payload.len() == 1 {
                    out.push_str(&format!(
                        "        pub {}: {},\n",
                        type_ident(&variant.name),
                        self.ty(&variant.payload[0], true)
                    ));
                } else if variant.payload.len() > 1 {
                    out.push_str(&format!(
                        "        pub {}: {name}{},\n",
                        type_ident(&variant.name),
                        type_ident(&variant.name)
                    ));
                }
            }
            out.push_str("        pub _dummy: u8,\n");
            out.push_str("    }\n");
            out.push_str(&format!(
                "    #[repr(C)]\n    #[derive(Clone, Copy)]\n    pub struct {name} {{ pub tag: u8, pub u: {name}U }}\n\n"
            ));
            if enumeration.variants.iter().all(|variant| {
                variant
                    .payload
                    .iter()
                    .all(|ty| self.plain_supports_traits(ty))
            }) {
                let impls = self.plain_enum_impls(&name, enumeration);
                out.push_str(&impls);
            }
            for variant in &enumeration.variants {
                if variant.payload.len() > 1 {
                    let fields = variant
                        .payload
                        .iter()
                        .enumerate()
                        .map(|(index, ty)| format!("pub _v{index}: {}", self.ty(ty, true)))
                        .collect::<Vec<_>>()
                        .join(", ");
                    out.push_str(&format!(
                        "    #[repr(C)]\n    #[derive(Clone, Copy)]\n    pub struct {name}{} {{ {fields} }}\n\n",
                        type_ident(&variant.name)
                    ));
                }
            }
        }
        let mut emitted = std::collections::HashSet::new();
        for (module, strukt) in &api_structs {
            if strukt.is_handle {
                continue;
            }
            self.current = *module;
            for field in &strukt.fields {
                self.emit_plain_support(&field.ty, &mut out, &mut emitted);
            }
        }
        for (module, enumeration) in &api_enums {
            self.current = *module;
            for variant in &enumeration.variants {
                for ty in &variant.payload {
                    self.emit_plain_support(ty, &mut out, &mut emitted);
                }
            }
        }
        for (module, function) in &api_fns {
            self.current = *module;
            for param in &function.params {
                self.emit_plain_support(&param.ty, &mut out, &mut emitted);
            }
            self.emit_plain_support(&function.ret, &mut out, &mut emitted);
            // An `api` body may build a plain type the signature never names
            // (indexing `Int[2][2]` yields `Option<Int[2]>`), so walk the body.
            let mut body_types = Vec::new();
            collect_block_types(&function.body, &mut body_types);
            for ty in &body_types {
                // Only a type that can appear in the contract has a plain shape;
                // a `Result<Value, Str>` from `json.parse` stays native.
                if self.type_is_api_shape(ty) {
                    self.emit_plain_support(ty, &mut out, &mut emitted);
                }
            }
        }
        for (module, function) in &api_fns {
            self.current = *module;
            out.push_str(
                &self.function(
                    self.program
                        .modules
                        .iter()
                        .find(|m| m.id == *module)
                        .unwrap(),
                    function,
                    true,
                ),
            );
        }
        out
    }

    /// `PartialEq`/`Ord`/`Display` for a plain api struct, read field by field.
    fn plain_struct_impls(&self, module: ModuleId, name: &str, strukt: &IrStruct) -> String {
        let mut out = String::new();
        let checks: Vec<String> = strukt
            .fields
            .iter()
            .map(|field| format!("self.{0} == other.{0}", ident(&field.name)))
            .collect();
        let eq_body = if checks.is_empty() {
            "true".to_string()
        } else {
            checks.join("\n            && ")
        };
        out.push_str(&format!(
            "    impl PartialEq for {name} {{\n        fn eq(&self, other: &Self) -> bool {{\n            {eq_body}\n        }}\n    }}\n\n"
        ));
        out.push_str(&format!("    impl Eq for {name} {{}}\n\n"));
        out.push_str(&format!(
            "    impl core::fmt::Debug for {name} {{\n        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{ f.write_str(&self.lt_disp()) }}\n    }}\n\n"
        ));
        out.push_str(&format!(
            "    impl PartialOrd for {name} {{\n        fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {{ Some(self.cmp(other)) }}\n    }}\n\n"
        ));
        out.push_str(&format!(
            "    impl Ord for {name} {{\n        fn cmp(&self, other: &Self) -> CmpOrdering {{\n"
        ));
        for field in &strukt.fields {
            let cmp = self.cmp_expr(
                &field.ty,
                &format!("self.{}", ident(&field.name)),
                &format!("other.{}", ident(&field.name)),
            );
            out.push_str(&format!(
                "            let step = {cmp};\n            if step != CmpOrdering::Equal {{ return step; }}\n"
            ));
        }
        out.push_str("            CmpOrdering::Equal\n        }\n    }\n\n");

        // A user `to_string` wins over the structural rendering.
        let override_display = self.program.modules[module]
            .functions
            .iter()
            .any(|function| {
                function.name == "to_string"
                    && function.is_receiver
                    && matches!(
                        function.params.first().map(|param| &param.ty),
                        Some(Ty::Named(owner, _)) if owner.name == strukt.name
                    )
            });
        if override_display {
            let target = self.fn_target(module, "to_string");
            // An `api` override returns the plain `Str`, the other the host one.
            let api_override = self.fn_is_api(module, "to_string");
            let call = if api_override {
                self.native_of(&Ty::Str, &format!("{target}(self.clone())"))
            } else {
                format!("{target}(self.clone())")
            };
            out.push_str(&format!(
                "    impl LtDisp for {name} {{\n        fn lt_disp(&self) -> String {{\n            {call}\n        }}\n    }}\n\n    impl core::fmt::Display for {name} {{\n        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{ f.write_str(&self.lt_disp()) }}\n    }}\n\n"
            ));
            return out;
        }

        let label = format!("{}(", type_ident(&strukt.name));
        out.push_str(&format!(
            "    impl LtDisp for {name} {{\n        fn lt_disp(&self) -> String {{\n            let mut out = String::new();\n            out.push_str({});\n",
            rust_string(&label)
        ));
        for (index, field) in strukt.fields.iter().enumerate() {
            if index > 0 {
                out.push_str("            out.push_str(\", \");\n");
            }
            out.push_str(&format!(
                "            out.push_str({});\n            out.push_str(&self.{}.lt_disp());\n",
                rust_string(&format!("{}: ", field.name)),
                ident(&field.name)
            ));
        }
        out.push_str("            out.push(')');\n            out\n        }\n    }\n\n");
        out.push_str(&format!(
            "    impl core::fmt::Display for {name} {{\n        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{ f.write_str(&self.lt_disp()) }}\n    }}\n\n"
        ));
        out
    }

    /// The same for a plain api enum: a tag plus a union payload.
    fn plain_enum_impls(&self, name: &str, decl: &IrEnum) -> String {
        let mut out = String::new();
        let variant_ty = |variant: &IrVariant, index: usize, side: &str| {
            if variant.payload.len() == 1 {
                format!("unsafe {{ {side}.u.{} }}", type_ident(&variant.name))
            } else {
                format!(
                    "unsafe {{ {side}.u.{}.{} }}",
                    type_ident(&variant.name),
                    index_name(index)
                )
            }
        };

        out.push_str(&format!(
            "    impl PartialEq for {name} {{\n        fn eq(&self, other: &Self) -> bool {{\n            if self.tag != other.tag {{ return false; }}\n            match self.tag {{\n"
        ));
        for (order, variant) in decl.variants.iter().enumerate() {
            if variant.payload.is_empty() {
                out.push_str(&format!("                {order} => true,\n"));
                continue;
            }
            let mut body = String::new();
            let mut checks = Vec::new();
            for index in 0..variant.payload.len() {
                let left = variant_ty(variant, index, "self");
                let right = variant_ty(variant, index, "other");
                body.push_str(&format!("let a{index} = {left}; let b{index} = {right}; "));
                checks.push(format!("a{index} == b{index}"));
            }
            out.push_str(&format!(
                "                {order} => {{ {body}{} }},\n",
                checks.join(" && ")
            ));
        }
        out.push_str("                _ => true,\n            }\n        }\n    }\n\n");
        out.push_str(&format!("    impl Eq for {name} {{}}\n\n"));
        out.push_str(&format!(
            "    impl core::fmt::Debug for {name} {{\n        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{ f.write_str(&self.lt_disp()) }}\n    }}\n\n"
        ));
        out.push_str(&format!(
            "    impl PartialOrd for {name} {{\n        fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {{ Some(self.cmp(other)) }}\n    }}\n\n"
        ));
        out.push_str(&format!(
            "    impl Ord for {name} {{\n        fn cmp(&self, other: &Self) -> CmpOrdering {{\n            if self.tag != other.tag {{ return self.tag.cmp(&other.tag); }}\n            match self.tag {{\n"
        ));
        for (order, variant) in decl.variants.iter().enumerate() {
            if variant.payload.is_empty() {
                continue;
            }
            let mut body = String::new();
            for (index, ty) in variant.payload.iter().enumerate() {
                let left = variant_ty(variant, index, "self");
                let right = variant_ty(variant, index, "other");
                body.push_str(&format!("let a{index} = {left}; let b{index} = {right}; "));
                body.push_str(&format!(
                    "let step = {}; if step != CmpOrdering::Equal {{ return step; }} ",
                    self.cmp_expr(ty, &format!("a{index}"), &format!("b{index}"))
                ));
            }
            out.push_str(&format!(
                "                {order} => {{ {body}CmpOrdering::Equal }}\n"
            ));
        }
        out.push_str(
            "                _ => CmpOrdering::Equal,\n            }\n        }\n    }\n\n",
        );

        // Plain constructors keep the call sites readable: `Color::Green()`.
        out.push_str(&format!("    impl {name} {{\n"));
        for (order, variant) in decl.variants.iter().enumerate() {
            let variant_ident = type_ident(&variant.name);
            if variant.payload.is_empty() {
                out.push_str(&format!(
                    "        pub fn {variant_ident}() -> Self {{ {name} {{ tag: {order}, u: {name}U {{ _dummy: 0 }} }} }}\n"
                ));
                continue;
            }
            let params: Vec<String> = variant
                .payload
                .iter()
                .enumerate()
                .map(|(index, ty)| format!("v{index}: {}", self.ty(ty, true)))
                .collect();
            let values: Vec<String> = (0..variant.payload.len())
                .map(|index| format!("v{index}"))
                .collect();
            let body = if variant.payload.len() == 1 {
                format!("{variant_ident}: {}", values[0])
            } else {
                let fields: Vec<String> = values
                    .iter()
                    .enumerate()
                    .map(|(index, value)| format!("_v{index}: {value}"))
                    .collect();
                format!(
                    "{variant_ident}: {name}{variant_ident} {{ {} }}",
                    fields.join(", ")
                )
            };
            out.push_str(&format!(
                "        pub fn {variant_ident}({}) -> Self {{ {name} {{ tag: {order}, u: {name}U {{ {body} }} }} }}\n",
                params.join(", ")
            ));
        }
        out.push_str("    }\n\n");

        out.push_str(&format!(
            "    impl LtDisp for {name} {{\n        fn lt_disp(&self) -> String {{\n            match self.tag {{\n"
        ));
        let label = type_ident(&decl.name);
        for (order, variant) in decl.variants.iter().enumerate() {
            if variant.payload.is_empty() {
                out.push_str(&format!(
                    "                {order} => {}.to_string(),\n",
                    rust_string(&format!("{label}.{}", variant.name))
                ));
                continue;
            }
            let binds: Vec<String> = (0..variant.payload.len())
                .map(|index| format!("let v{index} = {}; ", variant_ty(variant, index, "self")))
                .collect();
            out.push_str(&format!(
                "                {order} => {{ {}{} }},\n",
                binds.join(""),
                render_plain_display(&label, variant)
            ));
        }
        out.push_str("                _ => ");
        out.push_str(&format!("{}.to_string(),\n", rust_string(&label)));
        out.push_str("            }\n        }\n    }\n\n");
        out.push_str(&format!(
            "    impl core::fmt::Display for {name} {{\n        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{ f.write_str(&self.lt_disp()) }}\n    }}\n\n"
        ));
        out
    }

    /// Whether a plain value can carry `PartialEq`/`Ord`/`Display`. A thin
    /// function pointer and a handle cannot, and a plain array has no
    /// generated value methods.
    fn plain_supports_traits(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::Unit => true,
            Ty::Array(inner, _) => self.plain_supports_traits(inner),
            Ty::Option(inner) => self.plain_supports_traits(inner),
            Ty::Result(ok, err) => {
                self.plain_supports_traits(ok) && self.plain_supports_traits(err)
            }
            Ty::Named(name, _) => {
                if let Some(decl) = self.api_struct_decl(name) {
                    decl.fields
                        .iter()
                        .all(|field| self.plain_supports_traits(&field.ty))
                } else if let Some(decl) = self.api_enum_decl(name) {
                    decl.variants.iter().all(|variant| {
                        variant
                            .payload
                            .iter()
                            .all(|ty| self.plain_supports_traits(ty))
                    })
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn api_struct_decl(&self, name: &TypeName) -> Option<&IrStruct> {
        self.program.modules[name.module]
            .structs
            .iter()
            .find(|decl| decl.name == name.name && decl.is_api)
    }

    fn api_enum_decl(&self, name: &TypeName) -> Option<&IrEnum> {
        self.program.modules[name.module]
            .enums
            .iter()
            .find(|decl| decl.name == name.name && decl.is_api)
    }

    fn emit_plain_support(
        &mut self,
        ty: &Ty,
        out: &mut String,
        emitted: &mut std::collections::HashSet<String>,
    ) {
        match ty {
            Ty::Array(inner, dims) => {
                if dims.len() > 1 {
                    self.emit_plain_support(
                        &Ty::Array(inner.clone(), dims[1..].to_vec()),
                        out,
                        emitted,
                    );
                } else {
                    self.emit_plain_support(inner, out, emitted);
                }
                let name = self.plain_name(ty);
                if !emitted.insert(name.clone()) {
                    return;
                }
                let field_ty = if dims.len() > 1 {
                    self.plain_name(&Ty::Array(inner.clone(), dims[1..].to_vec()))
                } else {
                    self.ty(inner, true)
                };
                out.push_str(&format!(
                    "    #[repr(C)]\n    #[derive(Clone, Copy)]\n    pub struct {name} {{ pub v: [{field_ty}; {}] }}\n\n",
                    dims[0]
                ));
                // Arrays convert element by element: the count is part of the
                // type, so the body is unrolled and needs no length check.
                let native = self.ty(ty, false);
                let plain_element = if dims.len() > 1 {
                    Ty::Array(inner.clone(), dims[1..].to_vec())
                } else {
                    (**inner).clone()
                };
                let to_plain: Vec<String> = (0..dims[0] as usize)
                    .map(|index| self.plain_of(&plain_element, &format!("value[{index}]")))
                    .collect();
                let to_native: Vec<String> = (0..dims[0] as usize)
                    .map(|index| self.native_of(&plain_element, &format!("self.v[{index}]")))
                    .collect();
                out.push_str(&format!(
                    "    impl {name} {{\n        pub fn from_native(value: {native}) -> Self {{ {name} {{ v: [{}] }} }}\n        pub fn to_native(self) -> {native} {{ [{}] }}\n    }}\n\n",
                    to_plain.join(", "),
                    to_native.join(", ")
                ));
                if self.plain_supports_traits(&plain_element) {
                    let mut cmp = String::new();
                    for index in 0..dims[0] as usize {
                        let step = self.cmp_expr(
                            &plain_element,
                            &format!("self.v[{index}]"),
                            &format!("other.v[{index}]"),
                        );
                        cmp.push_str(&format!(
                            "            let step = {step};\n            if step != CmpOrdering::Equal {{ return step; }}\n"
                        ));
                    }
                    let mut disp = String::from(
                        "            let mut out = String::new();\n            out.push_str(\"Array(\");\n",
                    );
                    for index in 0..dims[0] as usize {
                        if index > 0 {
                            disp.push_str("            out.push_str(\", \");\n");
                        }
                        disp.push_str(&format!(
                            "            out.push_str(&self.v[{index}].lt_disp());\n"
                        ));
                    }
                    disp.push_str("            out.push(')');\n            out\n");
                    out.push_str(&format!(
                        "    impl PartialEq for {name} {{\n        fn eq(&self, other: &Self) -> bool {{ self.v == other.v }}\n    }}\n\n    impl Eq for {name} {{}}\n\n    impl core::fmt::Debug for {name} {{\n        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{ f.write_str(&self.lt_disp()) }}\n    }}\n\n    impl PartialOrd for {name} {{\n        fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {{ Some(self.cmp(other)) }}\n    }}\n\n    impl Ord for {name} {{\n        fn cmp(&self, other: &Self) -> CmpOrdering {{\n{cmp}            CmpOrdering::Equal\n        }}\n    }}\n\n    impl LtDisp for {name} {{\n        fn lt_disp(&self) -> String {{\n{disp}        }}\n    }}\n\n    impl core::fmt::Display for {name} {{\n        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{ f.write_str(&self.lt_disp()) }}\n    }}\n\n"
                    ));
                }
            }
            Ty::Option(inner) => {
                self.emit_plain_support(inner, out, emitted);
                let name = self.plain_name(ty);
                if !emitted.insert(name.clone()) {
                    return;
                }
                let plain_inner = self.ty(inner, true);
                let native_inner = self.ty(inner, false);
                let zero = self.zero_plain(inner);
                let to_plain = self.plain_of(inner, "v");
                let to_native = self.native_of(inner, "self.value");
                out.push_str(&format!(
                    "    #[repr(C)]\n    #[derive(Clone, Copy)]\n    pub struct {name} {{ pub tag: u8, pub _pad: [u8; 7], pub value: {plain_inner} }}\n\n"
                ));
                // `Option<fn>`/`Option<handle>` are already the native host
                // type, so they get no plain constructors.
                if !self.plain_is_native(ty) {
                    out.push_str(&format!(
                        "    impl {name} {{\n        pub fn some(value: {plain_inner}) -> Self {{ {name} {{ tag: 1, _pad: [0; 7], value }} }}\n        pub fn none() -> Self {{ {name} {{ tag: 0, _pad: [0; 7], value: {zero} }} }}\n        pub fn from_native(value: Option<{native_inner}>) -> Self {{\n            match value {{\n                None => {name}::none(),\n                Some(v) => {name}::some({to_plain}),\n            }}\n        }}\n        pub fn to_native(self) -> Option<{native_inner}> {{\n            if self.tag == 1 {{ Some({to_native}) }} else {{ None }}\n        }}\n    }}\n\n"
                    ));
                }
                if self.plain_supports_traits(inner) {
                    out.push_str(&format!(
                        "    impl PartialEq for {name} {{\n        fn eq(&self, other: &Self) -> bool {{\n            self.tag == other.tag && (self.tag == 0 || self.value == other.value)\n        }}\n    }}\n    impl Eq for {name} {{}}\n    impl PartialOrd for {name} {{\n        fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {{ Some(self.cmp(other)) }}\n    }}\n    impl Ord for {name} {{\n        fn cmp(&self, other: &Self) -> CmpOrdering {{\n            match self.tag.cmp(&other.tag) {{\n                CmpOrdering::Equal => {{\n                    let step = self.value.partial_cmp(&other.value).unwrap_or(CmpOrdering::Equal);\n                    step\n                }}\n                step => step,\n            }}\n        }}\n    }}\n    impl core::fmt::Debug for {name} {{\n        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{\n            if self.tag == 0 {{ f.write_str(\"None\") }} else {{ f.debug_tuple(\"Some\").field(&self.value).finish() }}\n        }}\n    }}\n    impl LtDisp for {name} {{\n        fn lt_disp(&self) -> String {{\n            if self.tag == 0 {{ \"None\".to_string() }} else {{ format!(\"Some({{}})\", self.value.lt_disp()) }}\n        }}\n    }}\n    impl core::fmt::Display for {name} {{\n        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{ f.write_str(&self.lt_disp()) }}\n    }}\n\n"
                    ));
                }
            }
            Ty::Result(ok, err) => {
                self.emit_plain_support(ok, out, emitted);
                self.emit_plain_support(err, out, emitted);
                let name = self.plain_name(ty);
                if !emitted.insert(name.clone()) {
                    return;
                }
                let plain_ok = self.ty(ok, true);
                let plain_err = self.ty(err, true);
                let native_ok = self.ty(ok, false);
                let native_err = self.ty(err, false);
                let zero_ok = self.zero_plain(ok);
                let zero_err = self.zero_plain(err);
                let to_plain_ok = self.plain_of(ok, "v");
                let to_plain_err = self.plain_of(err, "e");
                let to_native_ok = self.native_of(ok, "self.ok");
                let to_native_err = self.native_of(err, "self.err");
                out.push_str(&format!(
                    "    #[repr(C)]\n    #[derive(Clone, Copy)]\n    pub struct {name} {{ pub tag: u8, pub ok: {plain_ok}, pub err: {plain_err} }}\n\n"
                ));
                out.push_str(&format!(
                    "    impl {name} {{\n        pub fn ok(value: {plain_ok}) -> Self {{ {name} {{ tag: 0, ok: value, err: {zero_err} }} }}\n        pub fn err(value: {plain_err}) -> Self {{ {name} {{ tag: 1, ok: {zero_ok}, err: value }} }}\n        pub fn from_native(value: Result<{native_ok}, {native_err}>) -> Self {{\n            match value {{\n                Ok(v) => {name}::ok({to_plain_ok}),\n                Err(e) => {name}::err({to_plain_err}),\n            }}\n        }}\n        pub fn to_native(self) -> Result<{native_ok}, {native_err}> {{\n            if self.tag == 0 {{ Ok({to_native_ok}) }} else {{ Err({to_native_err}) }}\n        }}\n    }}\n\n"
                ));
                if self.plain_supports_traits(ok) && self.plain_supports_traits(err) {
                    out.push_str(&format!(
                        "    impl PartialEq for {name} {{\n        fn eq(&self, other: &Self) -> bool {{\n            self.tag == other.tag && (if self.tag == 0 {{ self.ok == other.ok }} else {{ self.err == other.err }})\n        }}\n    }}\n    impl Eq for {name} {{}}\n    impl core::fmt::Debug for {name} {{\n        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{ f.write_str(&self.lt_disp()) }}\n    }}\n    impl PartialOrd for {name} {{\n        fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {{ Some(self.cmp(other)) }}\n    }}\n    impl Ord for {name} {{\n        fn cmp(&self, other: &Self) -> CmpOrdering {{\n            match self.tag.cmp(&other.tag) {{\n                CmpOrdering::Equal => {{\n                    if self.tag == 0 {{\n                        self.ok.partial_cmp(&other.ok).unwrap_or(CmpOrdering::Equal)\n                    }} else {{\n                        self.err.partial_cmp(&other.err).unwrap_or(CmpOrdering::Equal)\n                    }}\n                }}\n                step => step,\n            }}\n        }}\n    }}\n    impl LtDisp for {name} {{\n        fn lt_disp(&self) -> String {{\n            if self.tag == 0 {{ format!(\"Ok({{}})\", self.ok.lt_disp()) }} else {{ format!(\"Err({{}})\", self.err.lt_disp()) }}\n        }}\n    }}\n    impl core::fmt::Display for {name} {{\n        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{ f.write_str(&self.lt_disp()) }}\n    }}\n\n"
                    ));
                }
            }
            Ty::FnPtr(params, ret) => {
                for param in params {
                    self.emit_plain_support(param, out, emitted);
                }
                self.emit_plain_support(ret, out, emitted);
            }
            Ty::Named(name, _) => {
                let _ = name;
            }
            _ => {}
        }
    }

    fn api_dependency_order(
        &self,
        structs: &[(ModuleId, IrStruct)],
        enums: &[(ModuleId, IrEnum)],
    ) -> Vec<(usize, bool)> {
        let mut index = std::collections::HashMap::new();
        for (i, (module, strukt)) in structs.iter().enumerate() {
            index.insert(
                TypeName {
                    module: *module,
                    name: strukt.name.clone(),
                },
                i,
            );
        }
        for (i, (module, enumeration)) in enums.iter().enumerate() {
            index.insert(
                TypeName {
                    module: *module,
                    name: enumeration.name.clone(),
                },
                structs.len() + i,
            );
        }
        let mut deps = vec![Vec::new(); structs.len() + enums.len()];
        for (i, (_, strukt)) in structs.iter().enumerate() {
            for field in &strukt.fields {
                self.collect_api_deps(&field.ty, &index, &mut deps[i]);
            }
        }
        for (i, (_, enumeration)) in enums.iter().enumerate() {
            let node = structs.len() + i;
            for variant in &enumeration.variants {
                for ty in &variant.payload {
                    self.collect_api_deps(ty, &index, &mut deps[node]);
                }
            }
        }
        let mut order = Vec::new();
        let mut state = vec![0u8; deps.len()];
        for node in 0..deps.len() {
            self.visit_api_node(node, &deps, &mut state, &mut order);
        }
        order
            .into_iter()
            .map(|node| {
                if node < structs.len() {
                    (node, true)
                } else {
                    (node - structs.len(), false)
                }
            })
            .collect()
    }

    fn collect_api_deps(
        &self,
        ty: &Ty,
        index: &std::collections::HashMap<TypeName, usize>,
        out: &mut Vec<usize>,
    ) {
        match ty {
            Ty::Named(name, args) => {
                if let Some(node) = index.get(name) {
                    if !out.contains(node) {
                        out.push(*node);
                    }
                }
                for arg in args {
                    self.collect_api_deps(arg, index, out);
                }
            }
            Ty::Option(inner)
            | Ty::Array(inner, _)
            | Ty::List(inner)
            | Ty::Set(inner)
            | Ty::Dict(inner) => self.collect_api_deps(inner, index, out),
            Ty::Result(ok, err) | Ty::Map(ok, err) => {
                self.collect_api_deps(ok, index, out);
                self.collect_api_deps(err, index, out);
            }
            // A function pointer is a pointer; its parameter/result types do
            // not need a complete definition at the field.
            _ => {}
        }
    }

    fn visit_api_node(
        &self,
        node: usize,
        deps: &[Vec<usize>],
        state: &mut [u8],
        order: &mut Vec<usize>,
    ) {
        if state[node] != 0 {
            return;
        }
        state[node] = 1;
        for dep in &deps[node] {
            if state[*dep] == 0 {
                self.visit_api_node(*dep, deps, state, order);
            }
        }
        state[node] = 2;
        order.push(node);
    }

    fn api_header(&mut self) -> String {
        let mut out = String::from(
            "/* Generated by Lingua Tungga. Do not edit by hand. */\n#ifndef LT_API_H\n#define LT_API_H\n\n#include <stddef.h>\n#include <stdint.h>\n#include <stdbool.h>\n\ntypedef struct { const char *ptr; size_t len; } LtStr;
typedef LtStr lt_str;\n#define LT_STR(text) ((lt_str){ (text), sizeof(text) - 1 })\n\n",
        );
        let mut structs = Vec::new();
        let mut enums = Vec::new();
        let mut functions = Vec::new();
        for module in &self.program.modules {
            for strukt in &module.structs {
                if strukt.is_api {
                    structs.push((module.id, strukt.clone()));
                }
            }
            for enumeration in &module.enums {
                if enumeration.is_api {
                    enums.push((module.id, enumeration.clone()));
                }
            }
            for function in &module.functions {
                if function.is_api {
                    functions.push((module.id, function.clone()));
                }
            }
        }
        let mut emitted = std::collections::HashSet::new();
        for (module, strukt) in &structs {
            if strukt.is_handle {
                continue;
            }
            self.current = *module;
            let name = self.plain_name(&Ty::Named(
                TypeName {
                    module: *module,
                    name: strukt.name.clone(),
                },
                Vec::new(),
            ));
            out.push_str(&format!("typedef struct {name} {name};\n"));
        }
        for (module, enumeration) in &enums {
            self.current = *module;
            let name = self.plain_name(&Ty::Named(
                TypeName {
                    module: *module,
                    name: enumeration.name.clone(),
                },
                Vec::new(),
            ));
            out.push_str(&format!("typedef struct {name} {name};\n"));
        }
        out.push('\n');
        for (module, strukt) in &structs {
            if strukt.is_handle {
                continue;
            }
            self.current = *module;
            for field in &strukt.fields {
                self.header_support_pre(&field.ty, &mut out, &mut emitted);
            }
        }
        for (module, enumeration) in &enums {
            self.current = *module;
            for variant in &enumeration.variants {
                for ty in &variant.payload {
                    self.header_support_pre(ty, &mut out, &mut emitted);
                }
            }
        }
        for (index, is_struct) in self.api_dependency_order(&structs, &enums) {
            if is_struct {
                let (module, strukt) = &structs[index];
                if strukt.is_handle {
                    continue;
                }
                self.current = *module;
                let name = self.plain_name(&Ty::Named(
                    TypeName {
                        module: *module,
                        name: strukt.name.clone(),
                    },
                    Vec::new(),
                ));
                out.push_str(&format!("struct {name} {{\n"));
                for f in &strukt.fields {
                    out.push_str(&format!("    {} {};\n", self.c_ty(&f.ty), ident(&f.name)));
                }
                out.push_str("};\n\n");
            } else {
                let (module, enumeration) = &enums[index];
                self.current = *module;
                let name = self.plain_name(&Ty::Named(
                    TypeName {
                        module: *module,
                        name: enumeration.name.clone(),
                    },
                    Vec::new(),
                ));
                out.push_str(&format!(
                    "struct {name} {{\n    uint8_t tag;\n    union {{\n"
                ));
                for variant in &enumeration.variants {
                    if variant.payload.len() == 1 {
                        out.push_str(&format!(
                            "        {} {};\n",
                            self.c_ty(&variant.payload[0]),
                            type_ident(&variant.name)
                        ));
                    } else if variant.payload.len() > 1 {
                        out.push_str("        struct { ");
                        for (index, ty) in variant.payload.iter().enumerate() {
                            out.push_str(&format!("{} _v{index}; ", self.c_ty(ty)));
                        }
                        out.push_str(&format!("}} {};\n", type_ident(&variant.name)));
                    }
                }
                out.push_str("    } u;\n};\n\n");
            }
        }
        for (module, function) in &functions {
            self.current = *module;
            for param in &function.params {
                self.header_support(&param.ty, &mut out, &mut emitted);
            }
            self.header_support(&function.ret, &mut out, &mut emitted);
            let name = format!(
                "{}_{}",
                sanitize(&package_of(self.program, *module)),
                ident(&function.name)
            );
            let params = function
                .params
                .iter()
                .map(|p| format!("{} {}", self.c_ty(&p.ty), ident(&p.name)))
                .collect::<Vec<_>>();
            let params = if params.is_empty() {
                "void".to_string()
            } else {
                params.join(", ")
            };
            out.push_str(&format!("{} {name}({params});\n", self.c_ty(&function.ret)));
        }
        out.push_str("\nvoid lt_arena_reset(void);\n\n#endif\n");
        out
    }

    fn header_support(
        &mut self,
        ty: &Ty,
        out: &mut String,
        emitted: &mut std::collections::HashSet<String>,
    ) {
        match ty {
            Ty::Array(inner, dims) => {
                if dims.len() > 1 {
                    self.header_support(
                        &Ty::Array(inner.clone(), dims[1..].to_vec()),
                        out,
                        emitted,
                    );
                } else {
                    self.header_support(inner, out, emitted);
                }
                let name = self.plain_name(ty);
                if emitted.insert(name.clone()) {
                    let field_ty = if dims.len() > 1 {
                        self.plain_name(&Ty::Array(inner.clone(), dims[1..].to_vec()))
                    } else {
                        self.c_ty(inner)
                    };
                    out.push_str(&format!(
                        "typedef struct {{ {field_ty} v[{}]; }} {name};\n\n",
                        dims[0]
                    ));
                }
            }
            Ty::Option(inner) if matches!(**inner, Ty::FnPtr(..)) => {
                self.header_support(inner, out, emitted);
            }
            Ty::Option(inner) => {
                self.header_support(inner, out, emitted);
                let name = self.plain_name(ty);
                if emitted.insert(name.clone()) {
                    out.push_str(&format!(
                        "typedef struct {{ uint8_t tag; uint8_t _pad[7]; {} value; }} {name};\n\n",
                        self.c_ty(inner)
                    ));
                }
            }
            Ty::Result(ok, err) => {
                self.header_support(ok, out, emitted);
                self.header_support(err, out, emitted);
                let name = self.plain_name(ty);
                if emitted.insert(name.clone()) {
                    out.push_str(&format!(
                        "typedef struct {{ uint8_t tag; {} ok; {} err; }} {name};\n\n",
                        self.c_ty(ok),
                        self.c_ty(err)
                    ));
                }
            }
            Ty::FnPtr(params, ret) => {
                for param in params {
                    self.header_support(param, out, emitted);
                }
                self.header_support(ret, out, emitted);
                let name = self.plain_name(ty);
                if emitted.insert(name.clone()) {
                    let ret_ty = self.c_ty(ret);
                    let args = if params.is_empty() {
                        "void".to_string()
                    } else {
                        params
                            .iter()
                            .map(|param| self.c_ty(param))
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    out.push_str(&format!("typedef {ret_ty} (*{name})({args});\n\n"));
                }
            }
            _ => {}
        }
    }

    fn header_support_pre(
        &mut self,
        ty: &Ty,
        out: &mut String,
        emitted: &mut std::collections::HashSet<String>,
    ) {
        self.header_support(ty, out, emitted);
    }

    fn c_ty(&self, ty: &Ty) -> String {
        match ty {
            Ty::Int => "int64_t".to_string(),
            Ty::Float => "double".to_string(),
            Ty::Bool => "bool".to_string(),
            Ty::Str => "LtStr".to_string(),
            Ty::Unit => "void".to_string(),
            Ty::Option(inner) if matches!(**inner, Ty::FnPtr(..)) => self.c_ty(inner),
            Ty::Named(..) | Ty::Array(..) | Ty::Option(_) | Ty::Result(_, _) => self.plain_name(ty),
            Ty::FnPtr(..) => self.plain_name(ty),
            _ => "void *".to_string(),
        }
    }

    fn json_module(&mut self) -> String {
        JSON_MODULE.to_string()
    }
}

fn cargo_toml(has_api: bool) -> String {
    let crate_type = if has_api {
        "crate-type = [\"staticlib\", \"cdylib\", \"rlib\"]\n"
    } else {
        "crate-type = [\"rlib\"]\n"
    };
    format!(
        "[package]\nname = \"lingua_tungga_out\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[lib]\npath = \"src/lib.rs\"\n{crate_type}\n[workspace]\n"
    )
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

/// A lowering-generated capture snapshot, `__captureN`.
fn is_capture_snapshot(name: &str) -> bool {
    name.strip_prefix("__capture")
        .is_some_and(|suffix| !suffix.is_empty() && suffix.chars().all(|ch| ch.is_ascii_digit()))
}

/// Function values (`Box<dyn Fn>`) are not `Clone`, so a snapshot of one
/// cannot be read back out of a `RefCell` by value.
fn contains_fn_trait(ty: &Ty) -> bool {
    match ty {
        Ty::Fn(_, _) => true,
        Ty::FnPtr(params, ret) => params.iter().any(contains_fn_trait) || contains_fn_trait(ret),
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            contains_fn_trait(inner)
        }
        Ty::Array(inner, _) => contains_fn_trait(inner),
        Ty::Map(key, value) | Ty::Result(key, value) => {
            contains_fn_trait(key) || contains_fn_trait(value)
        }
        Ty::Named(_, args) => args.iter().any(contains_fn_trait),
        _ => false,
    }
}

/// Capture snapshots that a lambda body writes, per module. The snapshot is
/// declared in the enclosing function, so the write set spans both the lambda
/// and any nested lambda sharing the same snapshot.
fn collect_wrapped(program: &IrProgram) -> HashMap<ModuleId, HashSet<String>> {
    let mut out = HashMap::new();
    for module in &program.modules {
        let mut captures = HashSet::new();
        let mut refs = HashSet::new();
        for function in &module.functions {
            walk_block(&function.body, 0, &mut captures, &mut refs);
        }
        for test in &module.tests {
            walk_block(&test.body, 0, &mut captures, &mut refs);
        }
        for binding in &module.bindings {
            walk_expr(&binding.value, 0, &mut captures, &mut refs);
        }
        out.insert(module.id, captures);
    }
    out
}

fn walk_block(
    block: &IrBlock,
    depth: usize,
    captures: &mut HashSet<String>,
    refs: &mut HashSet<String>,
) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Let { value, .. } => walk_expr(value, depth, captures, refs),
            IrStmt::Assign { name, value } => {
                refs.insert(name.clone());
                if depth > 0 && is_capture_snapshot(name) {
                    captures.insert(name.clone());
                }
                walk_expr(value, depth, captures, refs);
            }
            IrStmt::Return(Some(value)) => walk_expr(value, depth, captures, refs),
            IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => {}
            IrStmt::For { iter, body, .. } => {
                walk_expr(iter, depth, captures, refs);
                walk_block(body, depth, captures, refs);
            }
            IrStmt::While { cond, body } => {
                walk_expr(cond, depth, captures, refs);
                walk_block(body, depth, captures, refs);
            }
            IrStmt::Expr(expr) => walk_expr(expr, depth, captures, refs),
        }
    }
}

fn walk_expr(
    expr: &IrExpr,
    depth: usize,
    captures: &mut HashSet<String>,
    refs: &mut HashSet<String>,
) {
    match expr {
        IrExpr::Var(name) => {
            refs.insert(name.clone());
        }
        IrExpr::List { items, .. } => {
            for item in items {
                walk_expr(item, depth, captures, refs);
            }
        }
        IrExpr::DictLit { entries, .. } => {
            for (key, value) in entries {
                walk_expr(key, depth, captures, refs);
                walk_expr(value, depth, captures, refs);
            }
        }
        IrExpr::OrdCmp { left, right, .. } => {
            walk_expr(left, depth, captures, refs);
            walk_expr(right, depth, captures, refs);
        }
        IrExpr::CallValue { callee, args, .. } => {
            walk_expr(callee, depth, captures, refs);
            for arg in args {
                walk_expr(arg, depth, captures, refs);
            }
        }
        IrExpr::MapFrom { entries, .. } => walk_expr(entries, depth, captures, refs),
        IrExpr::Json { args, .. } => {
            for arg in args {
                walk_expr(arg, depth, captures, refs);
            }
        }
        IrExpr::Field { base, .. } => walk_expr(base, depth, captures, refs),
        IrExpr::Upcast { value, .. } | IrExpr::WrapFnPtr { value, .. } => {
            walk_expr(value, depth, captures, refs)
        }
        IrExpr::StructNew { args, .. } => {
            for (_, value) in args {
                walk_expr(value, depth, captures, refs);
            }
        }
        IrExpr::NewVariant { args, .. } => {
            for arg in args {
                walk_expr(arg, depth, captures, refs);
            }
        }
        IrExpr::FnCall { args, .. } => {
            for arg in args {
                walk_expr(arg, depth, captures, refs);
            }
        }
        IrExpr::Builtin { receiver, args, .. } => {
            walk_expr(receiver, depth, captures, refs);
            for arg in args {
                walk_expr(arg, depth, captures, refs);
            }
        }
        IrExpr::Math { args, .. } => {
            for arg in args {
                walk_expr(arg, depth, captures, refs);
            }
        }
        IrExpr::Expect { args, .. } => {
            for arg in args {
                walk_expr(arg, depth, captures, refs);
            }
        }
        IrExpr::Print { value } | IrExpr::ToStr { value, .. } => {
            walk_expr(value, depth, captures, refs)
        }
        IrExpr::Template { exprs, .. } => {
            for expr in exprs {
                walk_expr(expr, depth, captures, refs);
            }
        }
        IrExpr::Try { value, .. } => walk_expr(value, depth, captures, refs),
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            walk_expr(cond, depth, captures, refs);
            walk_block(then_block, depth, captures, refs);
            match else_branch {
                Some(IrElse::Block(block)) => walk_block(block, depth, captures, refs),
                Some(IrElse::If(expr)) => walk_expr(expr, depth, captures, refs),
                None => {}
            }
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            walk_expr(scrutinee, depth, captures, refs);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    walk_expr(guard, depth, captures, refs);
                }
                walk_block(&arm.body, depth, captures, refs);
            }
        }
        IrExpr::Bin { lhs, rhs, .. } => {
            walk_expr(lhs, depth, captures, refs);
            walk_expr(rhs, depth, captures, refs);
        }
        IrExpr::Un { value, .. } => walk_expr(value, depth, captures, refs),
        IrExpr::Lambda { body, .. } => match body {
            IrLambdaBody::Expr(expr) => walk_expr(expr, depth + 1, captures, refs),
            IrLambdaBody::Block(block) => walk_block(block, depth + 1, captures, refs),
        },
        IrExpr::Int(_)
        | IrExpr::Float(_)
        | IrExpr::Str(_)
        | IrExpr::Bool(_)
        | IrExpr::EmptyCollection { .. }
        | IrExpr::BindingRef { .. }
        | IrExpr::FnRef { .. } => {}
    }
}

/// Names a lambda body mentions, nested lambdas included.
fn body_refs(body: &IrLambdaBody) -> HashSet<String> {
    let mut refs = HashSet::new();
    let mut ignored = HashSet::new();
    match body {
        IrLambdaBody::Expr(expr) => walk_expr(expr, 0, &mut ignored, &mut refs),
        IrLambdaBody::Block(block) => walk_block(block, 0, &mut ignored, &mut refs),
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

fn contains_generic(ty: &Ty) -> bool {
    match ty {
        Ty::Generic(_) => true,
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            contains_generic(inner)
        }
        Ty::Map(key, value) | Ty::Result(key, value) => {
            contains_generic(key) || contains_generic(value)
        }
        Ty::Array(inner, _) => contains_generic(inner),
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
            params.iter().any(contains_generic) || contains_generic(ret)
        }
        Ty::Named(_, args) => args.iter().any(contains_generic),
        _ => false,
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

/// Every type a body carries, so a plain helper type that only an `api`
/// function body mentions is emitted next to the contract types.
fn collect_block_types(block: &IrBlock, out: &mut Vec<Ty>) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Let { ty, value, .. } => {
                out.push(ty.clone());
                collect_expr_types(value, out);
            }
            IrStmt::Assign { value, .. } => collect_expr_types(value, out),
            IrStmt::Return(Some(value)) | IrStmt::Expr(value) => collect_expr_types(value, out),
            IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => {}
            IrStmt::For { ty, iter, body, .. } => {
                out.push(ty.clone());
                collect_expr_types(iter, out);
                collect_block_types(body, out);
            }
            IrStmt::While { cond, body } => {
                collect_expr_types(cond, out);
                collect_block_types(body, out);
            }
        }
    }
}

fn collect_pattern_types(pattern: &IrPattern, out: &mut Vec<Ty>) {
    match pattern {
        IrPattern::Wildcard => {}
        IrPattern::Binding { ty, .. } => out.push(ty.clone()),
        IrPattern::Struct { ty, fields } => {
            out.push(ty.clone());
            for (_, field_ty, inner) in fields {
                out.push(field_ty.clone());
                collect_pattern_types(inner, out);
            }
        }
        IrPattern::Variant { args, .. } => {
            for arg in args {
                collect_pattern_types(arg, out);
            }
        }
    }
}

fn collect_expr_types(expr: &IrExpr, out: &mut Vec<Ty>) {
    let ty = expr_ty_field(expr);
    if !matches!(ty, Ty::Error | Ty::Unit) {
        out.push(ty);
    }
    match expr {
        IrExpr::List { items, .. } => {
            for item in items {
                collect_expr_types(item, out);
            }
        }
        IrExpr::DictLit { entries, .. } => {
            for (key, value) in entries {
                collect_expr_types(key, out);
                collect_expr_types(value, out);
            }
        }
        IrExpr::OrdCmp { left, right, .. }
        | IrExpr::Bin {
            lhs: left,
            rhs: right,
            ..
        } => {
            collect_expr_types(left, out);
            collect_expr_types(right, out);
        }
        IrExpr::CallValue { callee, args, .. } => {
            collect_expr_types(callee, out);
            for arg in args {
                collect_expr_types(arg, out);
            }
        }
        IrExpr::MapFrom { entries, .. } => collect_expr_types(entries, out),
        IrExpr::Json { args, .. }
        | IrExpr::NewVariant { args, .. }
        | IrExpr::FnCall { args, .. }
        | IrExpr::Math { args, .. }
        | IrExpr::Expect { args, .. }
        | IrExpr::Template { exprs: args, .. } => {
            for arg in args {
                collect_expr_types(arg, out);
            }
        }
        IrExpr::Field { base, .. } => collect_expr_types(base, out),
        IrExpr::Upcast { value, .. }
        | IrExpr::WrapFnPtr { value, .. }
        | IrExpr::Print { value }
        | IrExpr::ToStr { value, .. }
        | IrExpr::Try { value, .. }
        | IrExpr::Un { value, .. } => collect_expr_types(value, out),
        IrExpr::StructNew { args, .. } => {
            for (_, value) in args {
                collect_expr_types(value, out);
            }
        }
        IrExpr::Builtin { receiver, args, .. } => {
            collect_expr_types(receiver, out);
            for arg in args {
                collect_expr_types(arg, out);
            }
        }
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            collect_expr_types(cond, out);
            collect_block_types(then_block, out);
            match else_branch {
                Some(IrElse::Block(block)) => collect_block_types(block, out),
                Some(IrElse::If(expr)) => collect_expr_types(expr, out),
                None => {}
            }
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_types(scrutinee, out);
            for arm in arms {
                collect_pattern_types(&arm.pattern, out);
                if let Some(guard) = &arm.guard {
                    collect_expr_types(guard, out);
                }
                collect_block_types(&arm.body, out);
            }
        }
        IrExpr::Lambda { params, body, .. } => {
            for param in params {
                out.push(param.ty.clone());
            }
            match body {
                IrLambdaBody::Expr(expr) => collect_expr_types(expr, out),
                IrLambdaBody::Block(block) => collect_block_types(block, out),
            }
        }
        IrExpr::Int(_)
        | IrExpr::Float(_)
        | IrExpr::Str(_)
        | IrExpr::Bool(_)
        | IrExpr::Var(_)
        | IrExpr::EmptyCollection { .. }
        | IrExpr::BindingRef { .. }
        | IrExpr::FnRef { .. } => {}
    }
}

fn expr_ty_field(expr: &IrExpr) -> Ty {
    match expr {
        IrExpr::Int(_) => Ty::Int,
        IrExpr::Float(_) => Ty::Float,
        IrExpr::Str(_) => Ty::Str,
        IrExpr::Bool(_) => Ty::Bool,
        IrExpr::Var(_) => Ty::Error,
        IrExpr::ToStr { .. } => Ty::Str,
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
        | IrExpr::Math { ty, .. }
        | IrExpr::Try { ty, .. }
        | IrExpr::If { ty, .. }
        | IrExpr::Match { ty, .. }
        | IrExpr::Bin { ty, .. }
        | IrExpr::Un { ty, .. } => ty.clone(),
        IrExpr::Lambda { ret, .. } => ret.clone(),
        IrExpr::Template { .. } => Ty::Str,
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
    pub fn json_parse(text: &str) -> Result<Value, String> {
        let mut parser = JsonParser { bytes: text.as_bytes(), pos: 0 };
        let value = parser.value(0)?;
        parser.ws();
        if parser.pos != parser.bytes.len() {
            return parser.fail("trailing characters");
        }
        Ok(value)
    }

    pub fn json_stringify(value: &Value) -> String {
        let mut out = String::new();
        emit_json(&mut out, value, 0, 0, false);
        out
    }

    pub fn json_pretty(value: &Value, indent: i64) -> String {
        let mut out = String::new();
        emit_json(&mut out, value, 0, indent.max(0) as usize, true);
        out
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
            let mut out = String::new();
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
                                if (0xD800..=0xDBFF).contains(&code)
                                    && self.bytes[self.pos..].starts_with(b"\\u")
                                {
                                    self.pos += 2;
                                    let low = self.hex4()?;
                                    code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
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
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            let mut integral = true;
            if self.bytes.get(self.pos) == Some(&b'.') {
                integral = false;
                self.pos += 1;
                while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            if matches!(self.bytes.get(self.pos), Some(b'e') | Some(b'E')) {
                integral = false;
                self.pos += 1;
                if matches!(self.bytes.get(self.pos), Some(b'+') | Some(b'-')) {
                    self.pos += 1;
                }
                while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            let raw = std::str::from_utf8(&self.bytes[start..self.pos]).unwrap_or("");
            if !valid_json_number(raw) {
                self.pos = start;
                return self.fail("invalid number");
            }
            if integral {
                match raw.parse::<i64>() {
                    Ok(value) => Ok(Value::Int(value)),
                    Err(_) => raw
                        .parse::<f64>()
                        .map(Value::Float)
                        .map_err(|_| format!("invalid number at offset {start}")),
                }
            } else {
                raw.parse::<f64>()
                    .map(Value::Float)
                    .map_err(|_| format!("invalid number at offset {start}"))
            }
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
                b'"' => self.string().map(Value::Str),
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
                fields = fields.insert(key, value);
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
            let mut items = Vec::new();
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
            if index >= len || !bytes[index].is_ascii_digit() {
                return false;
            }
            while index < len && bytes[index].is_ascii_digit() {
                index += 1;
            }
        }
        if index < len && (bytes[index] == b'e' || bytes[index] == b'E') {
            index += 1;
            if index < len && (bytes[index] == b'+' || bytes[index] == b'-') {
                index += 1;
            }
            if index >= len || !bytes[index].is_ascii_digit() {
                return false;
            }
            while index < len && bytes[index].is_ascii_digit() {
                index += 1;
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
            Value::Float(value) => out.push_str(&crate::lt::disp_f64(*value)),
            Value::Str(value) => escape_json(out, value),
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
                        escape_json(out, key);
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
