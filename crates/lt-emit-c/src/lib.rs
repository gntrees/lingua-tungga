//! C11 emitter.
//!
//! Contract types (`api`) are plain C aggregates. Everything else uses the
//! same value semantics, with containers backed by the generated runtime.
//!
//! Code layout is flat: `lt_api.h` holds every type and function declaration,
//! `lt_gen.c` holds every definition. Package headers are thin wrappers so a
//! consumer can include one package at a time.

mod abi;
mod emit;
mod json;
mod meta;
mod runner;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use lt_hir::types::substitute;
use lt_hir::{FixedInt, ModuleId, TextType, Ty};
use lt_ir::*;

use crate::emit::Tail;

pub const RUNTIME_H: &str = include_str!("../../../runtimes/c/runtime.h");
pub const RUNTIME_CORE_H: &str = include_str!("../../../runtimes/c/core.h");
pub const RUNTIME_FIXED_H: &str = include_str!("../../../runtimes/c/fixed.h");
pub const RUNTIME_FIXED_C: &str = include_str!("../../../runtimes/c/fixed.c");
pub const RUNTIME_LIST_H: &str = include_str!("../../../runtimes/c/list.h");
pub const RUNTIME_UTF8_H: &str = include_str!("../../../runtimes/c/utf8.h");
pub const RUNTIME_BYTES_H: &str = include_str!("../../../runtimes/c/bytes.h");
pub const RUNTIME_BYTES_C: &str = include_str!("../../../runtimes/c/bytes.c");
pub const RUNTIME_DECIMAL_H: &str = include_str!("../../../runtimes/c/decimal.h");
pub const RUNTIME_DECIMAL_C: &str = include_str!("../../../runtimes/c/decimal.c");
pub const RUNTIME_JSON_NUMBER_H: &str = include_str!("../../../runtimes/c/json_number.h");
pub const RUNTIME_JSON_NUMBER_C: &str = include_str!("../../../runtimes/c/json_number.c");
pub const RUNTIME_DISPLAY_H: &str = include_str!("../../../runtimes/c/display.h");
pub const RUNTIME_MAP_H: &str = include_str!("../../../runtimes/c/map.h");
pub const RUNTIME_DICT_H: &str = include_str!("../../../runtimes/c/dict.h");
pub const RUNTIME_SET_H: &str = include_str!("../../../runtimes/c/set.h");
pub const RUNTIME_EXPECT_H: &str = include_str!("../../../runtimes/c/expect.h");
pub const RUNTIME_C: &str = include_str!("../../../runtimes/c/runtime.c");

#[derive(Debug, Clone)]
pub struct EmittedFile {
    pub path: PathBuf,
    pub contents: String,
}

/* --- names ------------------------------------------------------------- */

pub fn c_ident(name: &str) -> String {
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
    const KW_PREFIX: &str = "_lt_kw_";
    let needs_keyword_escape = out.starts_with(KW_PREFIX)
        || matches!(
            out.as_str(),
            "auto"
                | "break"
                | "case"
                | "char"
                | "const"
                | "continue"
                | "default"
                | "do"
                | "double"
                | "else"
                | "enum"
                | "extern"
                | "float"
                | "for"
                | "goto"
                | "if"
                | "inline"
                | "int"
                | "long"
                | "register"
                | "restrict"
                | "return"
                | "short"
                | "signed"
                | "sizeof"
                | "static"
                | "struct"
                | "switch"
                | "typedef"
                | "union"
                | "unsigned"
                | "void"
                | "volatile"
                | "while"
                | "bool"
                | "true"
                | "false"
                | "NULL"
        );
    if needs_keyword_escape {
        out = format!("{KW_PREFIX}{out}");
    }
    out
}

/// Escape underscores in one symbol component so joining components with a
/// single `_` stays injective (`foo` + `bar_baz` vs `foo_bar` + `baz`).
pub fn escape_component(part: &str) -> String {
    c_ident(part).replace('_', "__")
}

/// Emit-visible C package name for an output module name: dependency
/// modules use the encoded `__lt_dep_...` package, root/nested modules use
/// their last path segment.
pub fn package_name_of(name: &str) -> String {
    if let Some(rest) = name.strip_prefix("_deps/") {
        let encoded = rest
            .split('/')
            .map(|segment| segment.replace('_', "__"))
            .collect::<Vec<_>>()
            .join("_0_");
        return format!("__lt_dep_{encoded}");
    }
    name.rsplit('/').next().unwrap_or(name).to_string()
}

pub(crate) fn package_name(module: &IrModule) -> String {
    package_name_of(&module.name)
}

pub(crate) fn package_of(program: &IrProgram, module: ModuleId) -> String {
    program
        .modules
        .iter()
        .find(|m| m.id == module)
        .map(package_name)
        .unwrap_or_else(|| format!("m{module}"))
}

pub fn named_base(package: &str, name: &str, is_api: bool) -> String {
    if is_api {
        format!("{}_{}", escape_component(package), escape_component(name))
    } else {
        format!(
            "Lt_{}_{}",
            escape_component(package),
            escape_component(name)
        )
    }
}

pub fn function_base(package: &str, name: &str, is_api: bool) -> String {
    if is_api {
        format!("{}_{}", escape_component(package), escape_component(name))
    } else {
        format!(
            "Lt_{}_{}",
            escape_component(package),
            escape_component(name)
        )
    }
}

pub fn binding_base(package: &str, name: &str) -> String {
    named_base(package, name, false)
}

pub fn local(name: &str) -> String {
    format!("l_{}", c_ident(name))
}

pub fn field(name: &str) -> String {
    c_ident(name)
}

pub(crate) fn c_string(value: &str) -> String {
    let mut out = String::from("\"");
    for byte in value.as_bytes() {
        match *byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            b'?' => out.push_str("\\?"),
            0x20..=0x7e => out.push(*byte as char),
            other => out.push_str(&format!("\\{:03o}", other)),
        }
    }
    out.push('"');
    out
}

pub(crate) fn int_literal(value: i64) -> String {
    if value == i64::MIN {
        "INT64_MIN".to_string()
    } else {
        format!("INT64_C({value})")
    }
}

pub(crate) fn c_fixed_type(kind: FixedInt) -> &'static str {
    match kind {
        FixedInt::U8 => "uint8_t",
        FixedInt::U16 => "uint16_t",
        FixedInt::U32 => "uint32_t",
        FixedInt::U64 => "uint64_t",
        FixedInt::I8 => "int8_t",
        FixedInt::I16 => "int16_t",
        FixedInt::I32 => "int32_t",
        FixedInt::I64 => "int64_t",
        FixedInt::I128 => "lt_i128",
        FixedInt::U128 => "lt_u128",
    }
}

pub(crate) fn c_text_type(kind: TextType) -> &'static str {
    match kind {
        TextType::Ascii => "lt_ascii",
        TextType::Utf8 => "lt_utf8",
        TextType::Utf16 => "lt_utf16",
        TextType::Utf32 => "lt_utf32",
    }
}

pub(crate) fn c_text_name(kind: TextType) -> &'static str {
    match kind {
        TextType::Ascii => "ascii",
        TextType::Utf8 => "utf8",
        TextType::Utf16 => "utf16",
        TextType::Utf32 => "utf32",
    }
}

pub(crate) fn c_fixed_name(kind: FixedInt) -> String {
    kind.name().to_lowercase()
}

pub(crate) fn test_function(index: usize, title: &str) -> String {
    let mut out = format!("test_{index}");
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push('_');
            out.push(ch.to_ascii_lowercase());
        }
    }
    out
}

/* --- type registry ----------------------------------------------------- */

#[derive(Debug, Clone)]
pub(crate) enum NodeKind {
    Struct {
        fields: Vec<(String, Ty)>,
    },
    Enum {
        variants: Vec<(String, Vec<Ty>)>,
    },
    Array {
        /// Innermost element.
        elem: Ty,
        /// Full dimensions, outermost first.
        dims: Vec<u64>,
    },
    Option(Ty),
    Result(Ty, Ty),
    Closure {
        params: Vec<Ty>,
        ret: Ty,
    },
    FnPtr {
        params: Vec<Ty>,
        ret: Ty,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct NodeDef {
    pub name: String,
    pub kind: NodeKind,
    /// The type this node was created from, used by meta generation.
    pub ty: Ty,
}

#[derive(Debug, Clone)]
pub(crate) struct FnInstance {
    pub module: ModuleId,
    pub function: IrFn,
    pub subst: HashMap<String, Ty>,
    pub name: String,
}

pub(crate) struct Ctx<'a> {
    pub program: &'a IrProgram,
    pub nodes: Vec<NodeDef>,
    pub node_index: HashMap<String, usize>,
    pub protos: Vec<String>,
    pub proto_set: HashSet<String>,
    pub instances: Vec<FnInstance>,
    pub done_instances: HashSet<String>,
    pub drained_instances: usize,
    /// Current generic substitution while emitting an instance.
    pub subst: HashMap<String, Ty>,
    pub current_module: ModuleId,
    pub current_ret: Ty,
    pub meta_decls: Vec<String>,
    pub meta_defs: String,
    pub meta_done: HashSet<String>,
    pub body: String,
    pub globals: String,
    pub used_temps: BTreeSet<String>,
    pub lambdas: usize,
    /// Local variable types for generic inference while emitting a body.
    pub var_types: HashMap<String, Ty>,
    /// Local variable name -> C expression (captures differ from locals).
    pub var_exprs: HashMap<String, String>,
    /// Static adaptors and lambda environment structs for `lt_gen.c`.
    pub aux_protos: Vec<String>,
    pub aux_defs: Vec<String>,
    /// Lambda function definitions, already included in `body` for the
    /// library; kept separately so a usage example can carry its own copy.
    pub lambda_defs: Vec<String>,
    pub json_used: bool,
    pub json_value_ty: Option<Ty>,
    pub json_result_ty: Option<Ty>,
    pub with_tests: bool,
    /// Locals already declared in the usage `main`, so tests share one scope
    /// without colliding on `l_x`.
    pub usage_locals: Option<HashSet<String>>,
    /// The usage example prints a displayed value through `lt_print_utf8`.
    pub force_text: bool,
    /// Emit the isolated ABI implementation model: all Option/Result values
    /// (including Option<handle> and Option<fnptr>) are explicit tagged
    /// structs, and internal function symbols use an implementation prefix.
    pub abi_mode: bool,
    /// Emit metadata callbacks needed by the standalone host runner harness.
    pub for_call: bool,
}

impl<'a> Ctx<'a> {
    fn new(program: &'a IrProgram, with_tests: bool) -> Self {
        Ctx {
            program,
            nodes: Vec::new(),
            node_index: HashMap::new(),
            protos: Vec::new(),
            proto_set: HashSet::new(),
            instances: Vec::new(),
            done_instances: HashSet::new(),
            drained_instances: 0,
            subst: HashMap::new(),
            current_module: 0,
            current_ret: Ty::Unit,
            meta_decls: Vec::new(),
            meta_defs: String::new(),
            meta_done: HashSet::new(),
            body: String::new(),
            globals: String::new(),
            used_temps: BTreeSet::new(),
            lambdas: 0,
            var_types: HashMap::new(),
            var_exprs: HashMap::new(),
            aux_protos: Vec::new(),
            aux_defs: Vec::new(),
            lambda_defs: Vec::new(),
            json_used: false,
            json_value_ty: None,
            json_result_ty: None,
            with_tests,
            usage_locals: None,
            force_text: false,
            abi_mode: false,
            for_call: false,
        }
    }

    pub(crate) fn new_for_call(program: &'a IrProgram) -> Self {
        let mut ctx = Self::new(program, false);
        ctx.for_call = true;
        ctx
    }

    pub(crate) fn new_abi(program: &'a IrProgram, with_tests: bool) -> Self {
        let mut ctx = Self::new(program, with_tests);
        ctx.abi_mode = true;
        ctx
    }

    /// Generate the Eq/Cmp callbacks the host runner needs to build `Map`
    /// and `Set` values from JSON. Normal package emission leaves these to
    /// the places that construct the container; a runner builds them directly.
    pub(crate) fn ensure_call_meta(&mut self) {
        let modules: Vec<usize> = self.program.modules.iter().map(|m| m.id).collect();
        let mut roots: Vec<Ty> = Vec::new();
        for module_id in modules {
            let Some(module) = self.find_module(module_id) else {
                continue;
            };
            for function in &module.functions {
                if function.generics.is_empty() {
                    for param in &function.params {
                        roots.push(param.ty.clone());
                    }
                    roots.push(function.ret.clone());
                }
            }
            for binding in &module.bindings {
                roots.push(binding.ty.clone());
            }
            for refine in &module.refines {
                roots.push(refine.base.clone());
            }
        }
        let mut seen = HashSet::new();
        for ty in roots {
            self.walk_call_meta(&ty, &HashMap::new(), &mut seen);
        }
    }

    fn walk_call_meta(&mut self, ty: &Ty, subst: &HashMap<String, Ty>, seen: &mut HashSet<String>) {
        use crate::meta::MetaKind;

        let ty = substitute(ty, subst);
        if matches!(
            ty,
            Ty::Generic(_) | Ty::Var(_) | Ty::Error | Ty::Fn(..) | Ty::FnPtr(..) | Ty::Handle(_)
        ) {
            return;
        }
        let key = self.mangle(&ty);
        if !seen.insert(key) {
            return;
        }
        match &ty {
            Ty::Set(inner) => {
                self.callback_name(inner, MetaKind::Cmp);
                self.walk_call_meta(inner, &HashMap::new(), seen);
            }
            Ty::Map(key_ty, value_ty) => {
                self.callback_name(key_ty, MetaKind::Eq);
                self.callback_name(key_ty, MetaKind::Cmp);
                self.walk_call_meta(key_ty, &HashMap::new(), seen);
                self.walk_call_meta(value_ty, &HashMap::new(), seen);
            }
            Ty::List(inner) | Ty::Dict(inner) | Ty::Option(inner) | Ty::Array(inner, _) => {
                self.walk_call_meta(inner, &HashMap::new(), seen);
            }
            Ty::Result(ok, err) => {
                self.walk_call_meta(ok, &HashMap::new(), seen);
                self.walk_call_meta(err, &HashMap::new(), seen);
            }
            Ty::Named(name, args) => {
                for arg in args {
                    self.walk_call_meta(arg, &HashMap::new(), seen);
                }
                let struct_decl = self.find_struct(name.module, &name.name).cloned();
                let enum_decl = self.find_enum(name.module, &name.name).cloned();
                if let Some(decl) = struct_decl {
                    if decl.generics.len() == args.len() {
                        let map: HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        for field in &decl.fields {
                            self.walk_call_meta(&field.ty, &map, seen);
                        }
                    }
                } else if let Some(decl) = enum_decl {
                    if decl.generics.len() == args.len() {
                        let map: HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        for variant in &decl.variants {
                            for payload in &variant.payload {
                                self.walk_call_meta(payload, &map, seen);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// A prelude built-in enum exposed through a stable runtime enum name.
    pub(crate) fn abi_prelude_enum_ctype(&self, ty: &Ty) -> Option<&'static str> {
        if !self.abi_mode {
            return None;
        }
        let Ty::Named(name, _) = ty else {
            return None;
        };
        let module = self.program.modules.iter().find(|m| m.id == name.module)?;
        if module.name != "value" {
            return None;
        }
        match name.name.as_str() {
            "NumError" => Some("lt_num_error"),
            "Rounding" => Some("lt_rounding"),
            "Ordering" => Some("lt_ordering"),
            _ => None,
        }
    }

    pub(crate) fn nullable_fnptr(&self, ty: &Ty) -> bool {
        !self.abi_mode && crate::emit::nullable_fnptr(ty)
    }

    pub(crate) fn abi_impl_symbol(&self, base: String) -> String {
        if self.abi_mode {
            format!("LtAbiImpl_{base}")
        } else {
            base
        }
    }

    /// Namespace a generated C identifier for the isolated ABI artifacts.
    /// Native C output keeps its existing names unchanged.
    pub(crate) fn abi_symbol(&self, base: String) -> String {
        if self.abi_mode {
            format!("lt_abi_{base}")
        } else {
            base
        }
    }

    /// C name for a generated named type or handle: `lt_abi_<pkg>_<Name>` in
    /// ABI mode, unchanged for the native C target.
    pub(crate) fn named_base(&self, package: &str, name: &str, is_api: bool) -> String {
        self.abi_symbol(named_base(package, name, is_api))
    }

    /// Public ABI wrapper procedure name, e.g. `lt_abi_p_id`.
    pub(crate) fn public_function_base(&self, package: &str, name: &str) -> String {
        self.abi_symbol(function_base(package, name, true))
    }

    /// Generated metadata helper name (`LtEq_*`, `LtCmp_*`, `LtDisp_*`) or
    /// container callback (`LtEqCb_*`, ...). ABI helpers use `LtAbi*` so they
    /// do not collide with the native `lt_gen.c` helpers.
    pub(crate) fn meta_symbol(&self, tag: &str, mangle: &str) -> String {
        let prefix = if self.abi_mode { "LtAbi" } else { "Lt" };
        format!("{prefix}{tag}_{mangle}")
    }

    /// File-local helper (lambda, adaptor, environment) name.
    pub(crate) fn helper_symbol(&self, tag: &str, id: usize) -> String {
        let prefix = if self.abi_mode { "LtAbi" } else { "Lt" };
        format!("{prefix}{tag}_{id}")
    }

    /// Name a fresh local in the usage `main`. The example keeps every test in
    /// one scope, so a repeated source name gets a suffix instead of a nested
    /// block.
    pub(crate) fn declare_local(&mut self, name: &str) -> String {
        let base = local(name);
        let Some(used) = self.usage_locals.as_mut() else {
            return base;
        };
        let mut candidate = base.clone();
        let mut index = 2usize;
        while used.contains(&candidate) {
            candidate = format!("{base}_{index}");
            index += 1;
        }
        used.insert(candidate.clone());
        candidate
    }

    pub(crate) fn resolve(&self, ty: &Ty) -> Ty {
        self.resolve_depth(ty, 0)
    }

    fn resolve_depth(&self, ty: &Ty, depth: usize) -> Ty {
        if depth > 64 {
            return ty.clone();
        }
        match ty {
            Ty::Generic(name) => match self.subst.get(name) {
                Some(value) => value.clone(),
                None => ty.clone(),
            },
            Ty::List(inner) => Ty::List(Box::new(self.resolve_depth(inner, depth + 1))),
            Ty::Dict(inner) => Ty::Dict(Box::new(self.resolve_depth(inner, depth + 1))),
            Ty::Map(key, value) => Ty::Map(
                Box::new(self.resolve_depth(key, depth + 1)),
                Box::new(self.resolve_depth(value, depth + 1)),
            ),
            Ty::Set(inner) => Ty::Set(Box::new(self.resolve_depth(inner, depth + 1))),
            Ty::Array(inner, dims) => {
                Ty::Array(Box::new(self.resolve_depth(inner, depth + 1)), dims.clone())
            }
            Ty::Option(inner) => Ty::Option(Box::new(self.resolve_depth(inner, depth + 1))),
            Ty::Result(ok, err) => Ty::Result(
                Box::new(self.resolve_depth(ok, depth + 1)),
                Box::new(self.resolve_depth(err, depth + 1)),
            ),
            Ty::Fn(params, ret) => Ty::Fn(
                params
                    .iter()
                    .map(|p| self.resolve_depth(p, depth + 1))
                    .collect(),
                Box::new(self.resolve_depth(ret, depth + 1)),
            ),
            Ty::FnPtr(params, ret) => Ty::FnPtr(
                params
                    .iter()
                    .map(|p| self.resolve_depth(p, depth + 1))
                    .collect(),
                Box::new(self.resolve_depth(ret, depth + 1)),
            ),
            Ty::Named(name, args) => Ty::Named(
                name.clone(),
                args.iter()
                    .map(|a| self.resolve_depth(a, depth + 1))
                    .collect(),
            ),
            _ => ty.clone(),
        }
    }

    pub(crate) fn find_module(&self, module: ModuleId) -> Option<&'a IrModule> {
        self.program.modules.iter().find(|m| m.id == module)
    }

    pub(crate) fn find_struct(&self, module: ModuleId, name: &str) -> Option<&'a IrStruct> {
        self.find_module(module)?
            .structs
            .iter()
            .find(|s| s.name == name)
    }

    pub(crate) fn find_enum(&self, module: ModuleId, name: &str) -> Option<&'a IrEnum> {
        self.find_module(module)?
            .enums
            .iter()
            .find(|e| e.name == name)
    }

    pub(crate) fn find_fn(&self, module: ModuleId, name: &str) -> Option<&'a IrFn> {
        self.find_module(module)?
            .functions
            .iter()
            .find(|f| f.name == name)
    }

    /// C type name for a resolved type. Registers structural nodes and named
    /// instantiations as a side effect.
    pub(crate) fn type_ref(&mut self, ty: &Ty) -> String {
        let ty = self.resolve(ty);
        match &ty {
            Ty::Handle(name) => {
                if self.abi_mode {
                    let package = package_of(self.program, name.module);
                    self.named_base(&package, &name.name, true)
                } else {
                    "void *".to_string()
                }
            }
            Ty::Int | Ty::Decimal | Ty::Str => {
                unreachable!("legacy C type is not produced by the language surface")
            }
            Ty::Fixed(kind) => c_fixed_type(*kind).to_string(),
            Ty::DecimalFixed { scale, width } => {
                format!("lt_decimal_{}_{}", scale, width.name().to_lowercase())
            }
            Ty::JsonNumber => "lt_json_number".to_string(),
            Ty::Bool => "bool".to_string(),
            Ty::Text(kind) => c_text_type(*kind).to_string(),
            Ty::Bytes => "lt_bytes".to_string(),
            Ty::Unit => "uint8_t".to_string(),
            Ty::List(_) => "lt_list".to_string(),
            Ty::Map(_, _) => "lt_map".to_string(),
            Ty::Set(_) => "lt_set".to_string(),
            Ty::Dict(_) => "lt_dict".to_string(),
            Ty::Fn(_, _) => {
                let name = self.closure_name(&ty);
                self.ensure_node(&ty, name);
                self.node_name(&ty).unwrap_or_else(|| "void *".to_string())
            }
            Ty::FnPtr(_, _) => {
                let name = self.fnptr_name(&ty);
                self.ensure_node(&ty, name);
                self.node_name(&ty).unwrap_or_else(|| "void *".to_string())
            }
            Ty::Array(_, _) => {
                let name = self.structural_name(&ty);
                self.ensure_node(&ty, name);
                self.node_name(&ty).unwrap_or_else(|| "void *".to_string())
            }
            Ty::Option(inner)
                if !self.abi_mode
                    && (matches!(**inner, Ty::FnPtr(..)) || matches!(**inner, Ty::Handle(..))) =>
            {
                // A nullable contract pointer is just the pointer; `NULL` is
                // `None`. This matches the Rust null niche.
                self.type_ref(inner.as_ref())
            }
            Ty::Option(_) | Ty::Result(_, _) => {
                let name = self.structural_name(&ty);
                self.ensure_node(&ty, name);
                self.node_name(&ty).unwrap_or_else(|| "void *".to_string())
            }
            Ty::Named(name, args) => {
                if let Some(ctype) = self.abi_prelude_enum_ctype(&ty) {
                    return ctype.to_string();
                }
                let generic = self
                    .find_struct(name.module, &name.name)
                    .map(|decl| !decl.generics.is_empty())
                    .or_else(|| {
                        self.find_enum(name.module, &name.name)
                            .map(|decl| !decl.generics.is_empty())
                    })
                    .unwrap_or(false);
                if !args.is_empty() || !generic {
                    let cname = if args.is_empty() {
                        let package = package_of(self.program, name.module);
                        let is_api = self
                            .find_struct(name.module, &name.name)
                            .map(|decl| decl.is_api)
                            .or_else(|| {
                                self.find_enum(name.module, &name.name)
                                    .map(|decl| decl.is_api)
                            })
                            .unwrap_or(false);
                        self.named_base(&package, &name.name, is_api)
                    } else {
                        self.named_instance_name(name, args)
                    };
                    self.ensure_named(name, args, cname);
                }
                self.node_name(&ty).unwrap_or_else(|| {
                    let package = package_of(self.program, name.module);
                    let is_api = self
                        .find_struct(name.module, &name.name)
                        .map(|decl| decl.is_api)
                        .or_else(|| {
                            self.find_enum(name.module, &name.name)
                                .map(|decl| decl.is_api)
                        })
                        .unwrap_or(false);
                    self.named_base(&package, &name.name, is_api)
                })
            }
            Ty::Generic(name) => c_ident(name),
            Ty::Var(_) | Ty::Error => "void *".to_string(),
        }
    }

    /// Function/lambda/closure return type: `Unit` stays `void`, unlike the
    /// uint8_t storage placeholder used for Unit fields, params and payloads.
    pub(crate) fn ret_type(&mut self, ty: &Ty) -> String {
        if matches!(self.resolve(ty), Ty::Unit) {
            "void".to_string()
        } else {
            self.type_ref(ty)
        }
    }

    pub(crate) fn node_name(&self, ty: &Ty) -> Option<String> {
        let key = self.type_key(ty);
        self.node_index
            .get(&key)
            .map(|index| self.nodes[*index].name.clone())
    }

    fn type_key(&self, ty: &Ty) -> String {
        self.mangle(&self.resolve(ty))
    }

    pub(crate) fn structural_name(&self, ty: &Ty) -> String {
        if self.abi_mode {
            format!("lt_abi_{}", self.mangle(ty))
        } else {
            format!("Lt_{}", self.mangle(ty))
        }
    }

    fn named_instance_name(&self, name: &lt_hir::TypeName, args: &[Ty]) -> String {
        let package = package_of(self.program, name.module);
        let is_api = self
            .find_struct(name.module, &name.name)
            .map(|decl| decl.is_api)
            .or_else(|| {
                self.find_enum(name.module, &name.name)
                    .map(|decl| decl.is_api)
            })
            .unwrap_or(false);
        let mut out = self.named_base(&package, &name.name, is_api);
        for arg in args {
            out.push('_');
            out.push_str(&self.mangle(arg));
        }
        out
    }

    pub(crate) fn mangle(&self, ty: &Ty) -> String {
        match ty {
            Ty::Handle(name) => {
                if self.abi_mode {
                    let package = package_of(self.program, name.module);
                    format!(
                        "h_{}_{}",
                        escape_component(&package),
                        escape_component(&name.name)
                    )
                } else {
                    format!("h_{}_{}", name.module, name.name)
                }
            }
            Ty::Int | Ty::Decimal | Ty::Str => {
                unreachable!("legacy C type is not produced by the language surface")
            }
            Ty::Fixed(kind) => c_fixed_name(*kind),
            Ty::DecimalFixed { scale, width } => {
                format!("dfx{}_{}", scale, width.name().to_lowercase())
            }
            Ty::JsonNumber => "jn".to_string(),
            Ty::Bool => "b".to_string(),
            Ty::Text(kind) => match kind {
                TextType::Ascii => "asc",
                TextType::Utf8 => "utf8",
                TextType::Utf16 => "utf16",
                TextType::Utf32 => "utf32",
            }
            .to_string(),
            Ty::Bytes => "by".to_string(),
            Ty::Unit => "u".to_string(),
            Ty::List(inner) => format!("l_{}", self.mangle(inner)),
            Ty::Map(key, value) => format!("m_{}_{}", self.mangle(key), self.mangle(value)),
            Ty::Set(inner) => format!("st_{}", self.mangle(inner)),
            Ty::Dict(inner) => format!("d_{}", self.mangle(inner)),
            Ty::Array(inner, dims) => {
                let mut out = format!("a_{}", self.mangle(inner));
                for dim in dims {
                    out.push('_');
                    out.push_str(&dim.to_string());
                }
                out
            }
            Ty::Option(inner) => format!("o_{}", self.mangle(inner)),
            Ty::Result(ok, err) => format!("r_{}_{}", self.mangle(ok), self.mangle(err)),
            Ty::Fn(params, ret) => {
                let mut out = String::from("fn_");
                for param in params {
                    out.push_str(&self.mangle(param));
                    out.push('_');
                }
                out.push_str(&self.mangle(ret));
                out
            }
            Ty::FnPtr(params, ret) => {
                let mut out = String::from("fp_");
                for param in params {
                    out.push_str(&self.mangle(param));
                    out.push('_');
                }
                out.push_str(&self.mangle(ret));
                out
            }
            Ty::Named(name, args) => {
                let package = package_of(self.program, name.module);
                let mut out = format!(
                    "n_{}_{}",
                    escape_component(&package),
                    escape_component(&name.name)
                );
                for arg in args {
                    out.push('_');
                    out.push_str(&self.mangle(arg));
                }
                out
            }
            Ty::Generic(name) => format!("g_{}", c_ident(name)),
            Ty::Var(_) => "v".to_string(),
            Ty::Error => "e".to_string(),
        }
    }

    fn closure_name(&self, ty: &Ty) -> String {
        self.structural_name(ty)
    }

    fn fnptr_name(&self, ty: &Ty) -> String {
        self.structural_name(ty)
    }

    fn ensure_node(&mut self, ty: &Ty, name: String) {
        let key = self.mangle(ty);
        if self.node_index.contains_key(&key) {
            return;
        }
        let kind = match ty {
            Ty::Array(inner, dims) => {
                // Ensure the shorter array level exists first so the field type
                // is a complete wrapper.
                if dims.len() > 1 {
                    let sub = Ty::Array(inner.clone(), dims[1..].to_vec());
                    let _ = self.type_ref(&sub);
                } else {
                    let _ = self.type_ref(inner);
                }
                NodeKind::Array {
                    elem: (**inner).clone(),
                    dims: dims.clone(),
                }
            }
            Ty::Option(inner) => {
                let _ = self.type_ref(inner);
                NodeKind::Option((**inner).clone())
            }
            Ty::Result(ok, err) => {
                let _ = self.type_ref(ok);
                let _ = self.type_ref(err);
                NodeKind::Result((**ok).clone(), (**err).clone())
            }
            Ty::Fn(params, ret) => {
                for param in params {
                    let _ = self.type_ref(param);
                }
                let _ = self.type_ref(ret);
                NodeKind::Closure {
                    params: params.clone(),
                    ret: (**ret).clone(),
                }
            }
            Ty::FnPtr(params, ret) => {
                for param in params {
                    let _ = self.type_ref(param);
                }
                let _ = self.type_ref(ret);
                NodeKind::FnPtr {
                    params: params.clone(),
                    ret: (**ret).clone(),
                }
            }
            _ => return,
        };
        let index = self.nodes.len();
        self.nodes.push(NodeDef {
            name,
            kind,
            ty: ty.clone(),
        });
        self.node_index.insert(key, index);
    }

    fn ensure_named(&mut self, name: &lt_hir::TypeName, args: &[Ty], cname: String) {
        if self
            .abi_prelude_enum_ctype(&Ty::Named(name.clone(), args.to_vec()))
            .is_some()
        {
            return;
        }
        let resolved_args: Vec<Ty> = args.iter().map(|a| self.resolve(a)).collect();
        let key = self.mangle(&Ty::Named(name.clone(), resolved_args.clone()));
        if self.node_index.contains_key(&key) {
            return;
        }
        let subst: HashMap<String, Ty> =
            if let Some(decl) = self.find_struct(name.module, &name.name) {
                decl.generics
                    .iter()
                    .cloned()
                    .zip(resolved_args.clone())
                    .collect()
            } else if let Some(decl) = self.find_enum(name.module, &name.name) {
                decl.generics
                    .iter()
                    .cloned()
                    .zip(resolved_args.clone())
                    .collect()
            } else {
                HashMap::new()
            };
        // Fields/payloads are resolved with the instantiation's substitution.
        let saved = std::mem::take(&mut self.subst);
        for (key, value) in &subst {
            self.subst.insert(key.clone(), value.clone());
        }
        let kind = if let Some(decl) = self.find_struct(name.module, &name.name) {
            let fields = decl
                .fields
                .iter()
                .map(|f| (f.name.clone(), self.resolve(&f.ty)))
                .collect();
            Some(NodeKind::Struct { fields })
        } else {
            self.find_enum(name.module, &name.name).map(|decl| {
                let variants = decl
                    .variants
                    .iter()
                    .map(|v| {
                        (
                            v.name.clone(),
                            v.payload.iter().map(|p| self.resolve(p)).collect(),
                        )
                    })
                    .collect();
                NodeKind::Enum { variants }
            })
        };
        self.subst = saved;
        let Some(kind) = kind else {
            return;
        };
        let index = self.nodes.len();
        self.nodes.push(NodeDef {
            name: cname,
            kind: kind.clone(),
            ty: Ty::Named(name.clone(), resolved_args),
        });
        self.node_index.insert(key, index);
        // Register dependencies after the node exists, so repeated references
        // terminate.
        match kind {
            NodeKind::Struct { fields } => {
                for (_, ty) in fields {
                    let _ = self.type_ref(&ty);
                }
            }
            NodeKind::Enum { variants } => {
                for (_, payload) in variants {
                    for ty in payload {
                        let _ = self.type_ref(&ty);
                    }
                }
            }
            _ => {}
        }
    }

    /* --- function instances ------------------------------------------- */

    pub(crate) fn function_symbol(&self, module: ModuleId, function: &IrFn) -> String {
        let base = function_base(
            &package_of(self.program, module),
            &function.name,
            function.is_api,
        );
        self.abi_impl_symbol(base)
    }

    pub(crate) fn fn_symbol(&mut self, module: ModuleId, name: &str, args: &[IrExpr]) -> String {
        let m = &self.program.modules[module];
        let generated_api = m
            .refines
            .iter()
            .find(|r| runtime_check_name(&r.name) == name)
            .map(|r| r.is_api)
            .or_else(|| {
                m.structs
                    .iter()
                    .find(|s| s.invariant.is_some() && runtime_check_name(&s.name) == name)
                    .map(|s| s.is_api)
            })
            .or_else(|| {
                m.enums
                    .iter()
                    .find(|e| e.invariant.is_some() && runtime_check_name(&e.name) == name)
                    .map(|e| e.is_api)
            });
        if let Some(is_api) = generated_api {
            let base = function_base(&package_of(self.program, module), name, is_api);
            return self.abi_impl_symbol(base);
        }
        let Some(function) = self.find_fn(module, name) else {
            let base = function_base(&package_of(self.program, module), name, false);
            return self.abi_impl_symbol(base);
        };
        if function.generics.is_empty() {
            return self.function_symbol(module, function);
        }
        let mut subst: HashMap<String, Ty> = HashMap::new();
        for (param, arg) in function.params.iter().zip(args.iter()) {
            let actual = self.resolve(&self.expr_ty(arg));
            self.unify(&param.ty, &actual, &mut subst);
        }
        let type_args: Vec<Ty> = function
            .generics
            .iter()
            .map(|g| subst.get(g).cloned().unwrap_or(Ty::Error))
            .collect();
        self.instance_symbol(module, name, &type_args, function)
    }

    pub(crate) fn instance_symbol(
        &mut self,
        module: ModuleId,
        name: &str,
        type_args: &[Ty],
        function: &IrFn,
    ) -> String {
        let package = package_of(self.program, module);
        let mut symbol = function_base(&package, name, function.is_api);
        if self.abi_mode {
            symbol = format!("LtAbiImpl_{symbol}");
        }
        let mut key = symbol.clone();
        for arg in type_args {
            symbol.push_str("__");
            symbol.push_str(&self.mangle(arg));
            key.push_str("__");
            key.push_str(&self.mangle(arg));
        }
        if !self.done_instances.contains(&key) {
            self.done_instances.insert(key.clone());
            let subst: HashMap<String, Ty> = function
                .generics
                .iter()
                .cloned()
                .zip(type_args.iter().cloned())
                .collect();
            self.instances.push(FnInstance {
                module,
                function: function.clone(),
                subst,
                name: symbol.clone(),
            });
            let _ = key;
        }
        symbol
    }

    pub(crate) fn unify(&self, declared: &Ty, actual: &Ty, subst: &mut HashMap<String, Ty>) {
        let actual = self.resolve(actual);
        match (declared, &actual) {
            (Ty::Generic(name), _) => {
                subst.entry(name.clone()).or_insert(actual.clone());
            }
            (Ty::List(a), Ty::List(b))
            | (Ty::Set(a), Ty::Set(b))
            | (Ty::Option(a), Ty::Option(b))
            | (Ty::Dict(a), Ty::Dict(b)) => self.unify(a, b, subst),
            (Ty::Map(ak, av), Ty::Map(bk, bv)) | (Ty::Result(ak, av), Ty::Result(bk, bv)) => {
                self.unify(ak, bk, subst);
                self.unify(av, bv, subst);
            }
            (Ty::Array(a, da), Ty::Array(b, db)) if da == db => self.unify(a, b, subst),
            (Ty::Fn(ap, ar), Ty::Fn(bp, br)) | (Ty::FnPtr(ap, ar), Ty::FnPtr(bp, br))
                if ap.len() == bp.len() =>
            {
                for (a, b) in ap.iter().zip(bp.iter()) {
                    self.unify(a, b, subst);
                }
                self.unify(ar, br, subst);
            }
            (Ty::Named(a, aa), Ty::Named(b, ba)) if a == b && aa.len() == ba.len() => {
                for (a, b) in aa.iter().zip(ba.iter()) {
                    self.unify(a, b, subst);
                }
            }
            _ => {}
        }
    }

    /// Best-effort static type of an expression, used for generic inference.
    pub(crate) fn expr_ty(&self, expr: &IrExpr) -> Ty {
        match expr {
            IrExpr::Int(_) => Ty::Int,
            IrExpr::FixedInt { ty, .. } => Ty::Fixed(*ty),
            IrExpr::Decimal(_) => Ty::Decimal,
            IrExpr::DecimalFixed { ty, .. } => ty.clone(),
            IrExpr::Str { ty, .. } | IrExpr::Bytes { ty, .. } => ty.clone(),
            IrExpr::Bool(_) => Ty::Bool,
            IrExpr::Var(name) => self.var_ty(name).unwrap_or(Ty::Error),
            IrExpr::Lambda { params, ret, .. } => Ty::Fn(
                params.iter().map(|p| self.resolve(&p.ty)).collect(),
                Box::new(self.resolve(ret)),
            ),
            IrExpr::Template { ty, .. } => ty.clone(),
            IrExpr::Expect { .. } | IrExpr::Print { .. } => Ty::Unit,
            other => expr_ty_field(other),
        }
    }

    pub(crate) fn var_ty(&self, name: &str) -> Option<Ty> {
        self.var_types.get(name).cloned()
    }
}

pub(crate) fn expr_ty_field(expr: &IrExpr) -> Ty {
    match expr {
        IrExpr::FixedInt { ty, .. } => Ty::Fixed(*ty),
        IrExpr::DecimalFixed { ty, .. } => ty.clone(),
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
        _ => Ty::Error,
    }
}

/* --- files ------------------------------------------------------------- */

/// Per-domain runtime file plan, derived from `lt_ir::used_domains` plus the
/// dependencies between domains.
#[derive(Clone, Copy)]
pub(crate) struct RuntimePlan {
    pub fixed: bool,
    pub text: bool,
    pub decimal: bool,
    pub json_number: bool,
    pub bytes: bool,
    pub list: bool,
    pub map: bool,
    pub dict: bool,
    pub set: bool,
    pub expect: bool,
    pub json: bool,
}

impl<'a> Ctx<'a> {
    pub(crate) fn runtime_plan(&self) -> RuntimePlan {
        let domains = lt_ir::used_domains(self.program);
        let prelude = lt_ir::prelude_is_referenced(self.program);
        let json = self.json_value_ty.is_some();
        let decimal = domains.decimal || domains.num;
        RuntimePlan {
            fixed: domains.fixed || decimal || prelude || json,
            text: domains.text
                || domains.str_
                || domains.dict
                || domains.json
                || prelude
                || json
                || self.force_text,
            decimal,
            json_number: domains.json_number || domains.json || prelude || json,
            bytes: domains.bytes,
            list: domains.list || domains.json || prelude || json,
            map: domains.map,
            dict: domains.dict || domains.json || prelude || json,
            set: domains.set,
            expect: domains.expect || self.with_tests,
            json,
        }
    }

    pub(crate) fn runtime_header(&self, plan: &RuntimePlan) -> String {
        let mut includes = String::new();
        if plan.fixed {
            includes.push_str("#include \"lt_fixed.h\"\n");
        }
        if plan.list {
            includes.push_str("#include \"lt_list.h\"\n");
        }
        if plan.map {
            includes.push_str("#include \"lt_map.h\"\n");
        }
        if plan.dict {
            includes.push_str("#include \"lt_dict.h\"\n");
        }
        if plan.set {
            includes.push_str("#include \"lt_set.h\"\n");
        }
        if plan.text {
            includes.push_str("#include \"lt_utf8.h\"\n");
        }
        includes.push_str("#include \"lt_display.h\"\n");
        if plan.expect {
            includes.push_str("#include \"lt_expect.h\"\n");
        }
        if plan.bytes {
            includes.push_str("#include \"lt_bytes.h\"\n");
        }
        if plan.decimal {
            includes.push_str("#include \"lt_decimal.h\"\n");
        }
        if plan.json_number {
            includes.push_str("#include \"lt_json_number.h\"\n");
        }
        RUNTIME_H.replace("// __LT_DOMAIN_INCLUDES__\n", &includes)
    }
}

/// Exact target type spelling for a contract item in the context of `module`.
pub fn native_contract_type(program: &IrProgram, module: &IrModule, ty: &lt_hir::Ty) -> String {
    let mut ctx = Ctx::new(program, false);
    ctx.current_module = module.id;
    ctx.type_ref(ty)
}

pub fn emit_package(program: &IrProgram) -> Vec<EmittedFile> {
    emit_package_with_sources(program, false, &[])
}

pub fn emit_package_with_tests(program: &IrProgram) -> Vec<EmittedFile> {
    emit_package_with_sources(program, true, &[])
}

/// Emit package files (including the Makefile) with extra plugin `.c` files
/// (paths relative to the target output root) compiled into `liblt.a`.
pub fn emit_package_with_sources(
    program: &IrProgram,
    with_tests: bool,
    extra_sources: &[String],
) -> Vec<EmittedFile> {
    let mut ctx = Ctx::new(program, with_tests);
    ctx.build();
    ctx.package_files_with_sources(extra_sources)
}

impl<'a> Ctx<'a> {
    /// The library files for the built program. `emit_usage` renders its
    /// example first, so the display helpers it registers are part of this
    /// same `lt_api.h`/`lt_gen.c` pair.
    pub(crate) fn package_files_with_sources(
        &mut self,
        extra_sources: &[String],
    ) -> Vec<EmittedFile> {
        let json_file = self.json_file();
        let plan = self.runtime_plan();
        let abi_files = if abi::has_abi(self.program) {
            Some(abi::emit_abi_files(self.program))
        } else {
            None
        };
        let mut files = vec![
            EmittedFile {
                path: PathBuf::from("lt_runtime.h"),
                contents: self.runtime_header(&plan),
            },
            EmittedFile {
                path: PathBuf::from("lt_core.h"),
                contents: RUNTIME_CORE_H.to_string(),
            },
            EmittedFile {
                path: PathBuf::from("lt_display.h"),
                contents: RUNTIME_DISPLAY_H.to_string(),
            },
            EmittedFile {
                path: PathBuf::from("lt_runtime.c"),
                contents: RUNTIME_C.to_string(),
            },
            EmittedFile {
                path: PathBuf::from("lt_api.h"),
                contents: self.api_header(),
            },
            EmittedFile {
                path: PathBuf::from("lt_gen.c"),
                contents: self.gen_source(),
            },
            EmittedFile {
                path: PathBuf::from("Makefile"),
                contents: self.makefile_with_sources(extra_sources, abi_files.is_some()),
            },
        ];
        if let Some(abi_files) = abi_files {
            files.extend(abi_files);
        }
        if plan.fixed {
            files.push(EmittedFile {
                path: PathBuf::from("lt_fixed.h"),
                contents: RUNTIME_FIXED_H.to_string(),
            });
            files.push(EmittedFile {
                path: PathBuf::from("lt_fixed.c"),
                contents: RUNTIME_FIXED_C.to_string(),
            });
        }
        if plan.text {
            files.push(EmittedFile {
                path: PathBuf::from("lt_utf8.h"),
                contents: RUNTIME_UTF8_H.to_string(),
            });
        }
        if plan.decimal {
            files.push(EmittedFile {
                path: PathBuf::from("lt_decimal.h"),
                contents: RUNTIME_DECIMAL_H.to_string(),
            });
            files.push(EmittedFile {
                path: PathBuf::from("lt_decimal.c"),
                contents: RUNTIME_DECIMAL_C.to_string(),
            });
        }
        if plan.json_number {
            files.push(EmittedFile {
                path: PathBuf::from("lt_json_number.h"),
                contents: RUNTIME_JSON_NUMBER_H.to_string(),
            });
            files.push(EmittedFile {
                path: PathBuf::from("lt_json_number.c"),
                contents: RUNTIME_JSON_NUMBER_C.to_string(),
            });
        }
        if plan.bytes {
            files.push(EmittedFile {
                path: PathBuf::from("lt_bytes.h"),
                contents: RUNTIME_BYTES_H.to_string(),
            });
            files.push(EmittedFile {
                path: PathBuf::from("lt_bytes.c"),
                contents: RUNTIME_BYTES_C.to_string(),
            });
        }
        if plan.list {
            files.push(EmittedFile {
                path: PathBuf::from("lt_list.h"),
                contents: RUNTIME_LIST_H.to_string(),
            });
        }
        if plan.map {
            files.push(EmittedFile {
                path: PathBuf::from("lt_map.h"),
                contents: RUNTIME_MAP_H.to_string(),
            });
        }
        if plan.dict {
            files.push(EmittedFile {
                path: PathBuf::from("lt_dict.h"),
                contents: RUNTIME_DICT_H.to_string(),
            });
        }
        if plan.set {
            files.push(EmittedFile {
                path: PathBuf::from("lt_set.h"),
                contents: RUNTIME_SET_H.to_string(),
            });
        }
        if plan.expect {
            files.push(EmittedFile {
                path: PathBuf::from("lt_expect.h"),
                contents: RUNTIME_EXPECT_H.to_string(),
            });
        }
        if let Some(file) = json_file {
            files.push(file);
        }
        for module in &self.program.modules {
            if module.is_stdlib {
                continue;
            }
            let package = package_name(module);
            let mut header = String::new();
            header.push_str("/* Generated by Lingua Tungga. Do not edit by hand. */\n");
            header.push_str(&format!(
                "#ifndef LT_PKG_{}_H\n#define LT_PKG_{}_H\n#include \"lt_api.h\"\n#endif\n",
                c_ident(&package).to_uppercase(),
                c_ident(&package).to_uppercase()
            ));
            files.push(EmittedFile {
                path: PathBuf::from(format!("gen/{}/{}.h", module.name, package)),
                contents: header,
            });
        }
        if self.with_tests {
            files.extend(emit_tests(self.program));
        }
        files
    }
}

pub fn emit_tests(program: &IrProgram) -> Vec<EmittedFile> {
    let mut out = String::from(
        "/* Generated by Lingua Tungga. */\n#include <stdio.h>\n#include \"lt_api.h\"\n\n",
    );
    let mut calls = String::new();
    for module in &program.modules {
        if !module.is_root {
            continue;
        }
        let package = package_name(module);
        for (index, test) in module.tests.iter().enumerate() {
            let name = format!(
                "{}_{}",
                c_ident(&package),
                test_function(index, &test.title)
            );
            out.push_str(&format!("void {name}(void);\n"));
            calls.push_str(&format!("    {name}();\n"));
        }
    }
    out.push_str("\nint main(void) {\n");
    out.push_str(&calls);
    out.push_str("    int failures = lt_test_failures();\n");
    out.push_str("    if (failures != 0) {\n        fprintf(stderr, \"%d test(s) failed\\n\", failures);\n        return 1;\n    }\n    return 0;\n}\n");
    vec![EmittedFile {
        path: PathBuf::from("tests.c"),
        contents: out,
    }]
}

/// The function name a generated static helper defines.
fn def_name(def: &str) -> Option<String> {
    let first = def.lines().next()?;
    if let Some(rest) = first.strip_prefix("struct ") {
        return rest
            .split(|ch: char| ch.is_whitespace() || ch == '{')
            .find(|part| !part.is_empty())
            .map(str::to_string);
    }
    let open = first.find('(')?;
    first[..open]
        .split(|ch: char| ch.is_whitespace() || ch == '*')
        .rfind(|part| !part.is_empty())
        .map(str::to_string)
}

/// Whether `code` mentions `name` as a whole identifier.
fn mentions_ident(code: &str, name: &str) -> bool {
    let boundary = |ch: Option<char>| ch.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
    code.match_indices(name).any(|(index, _)| {
        let before = code[..index].chars().next_back();
        let after = code[index + name.len()..].chars().next();
        boundary(before) && boundary(after)
    })
}

/// The generated helpers a usage body reaches, following calls between them.
fn usage_defs(aux_defs: &[String], lambda_defs: &[String], body: &str) -> HashSet<String> {
    let all: Vec<(String, &String)> = aux_defs
        .iter()
        .chain(lambda_defs.iter())
        .filter_map(|def| def_name(def).map(|name| (name, def)))
        .collect();
    let mut needed: HashSet<String> = all
        .iter()
        .filter(|(name, _)| mentions_ident(body, name))
        .map(|(name, _)| name.clone())
        .collect();
    loop {
        let mut grew = false;
        for (name, def) in &all {
            if !needed.contains(name) {
                continue;
            }
            for (other, _) in &all {
                if other != name && !needed.contains(other) && mentions_ident(def, other) {
                    needed.insert(other.clone());
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
    needed
}

pub fn emit_usage(program: &IrProgram) -> Vec<EmittedFile> {
    emit_usage_with_sources(program, true, &[])
}

/// Like [`emit_usage`], but package files omit test bodies and `tests.c`.
pub fn emit_usage_without_tests(program: &IrProgram) -> Vec<EmittedFile> {
    emit_usage_with_sources(program, false, &[])
}

/// [`emit_usage`] with plugin `.c` sources (output-root-relative) threaded into
/// the package files rendered from the same built context.
pub fn emit_usage_with_sources(
    program: &IrProgram,
    with_tests: bool,
    extra_sources: &[String],
) -> Vec<EmittedFile> {
    let mut ctx = Ctx::new(program, with_tests);
    ctx.build();
    let package_body_len = ctx.body.len();
    let package_aux_defs = ctx.aux_defs.len();
    let package_aux_protos = ctx.aux_protos.len();

    let mut usage_files = Vec::new();
    for module in &program.modules {
        if !module.is_root {
            continue;
        }
        let Some(block) = lt_ir::usage_block(module) else {
            continue;
        };
        ctx.current_module = module.id;
        ctx.current_ret = Ty::Unit;
        ctx.var_types.clear();
        ctx.var_exprs.clear();
        ctx.used_temps.clear();

        ctx.usage_locals = Some(HashSet::new());
        let mut body = String::new();
        let mut offset = 0;
        for test in &module.tests {
            let end = (offset + test.body.stmts.len()).min(block.stmts.len());
            if offset >= end {
                continue;
            }
            let test_block = IrBlock {
                stmts: block.stmts[offset..end].to_vec(),
                ty: Ty::Unit,
            };
            offset = end;
            for line in ctx.block_lines(&test_block, 1, Tail::Plain) {
                body.push_str(&line);
                body.push('\n');
            }
        }
        ctx.usage_locals = None;
        // Lambdas lower to file-static helpers in `lt_gen.c`; the example gets
        // its own copies, but only the ones its body actually calls.
        let defs = usage_defs(&ctx.aux_defs, &ctx.lambda_defs, &body);
        let mut helpers = String::new();
        for proto in &ctx.aux_protos {
            if let Some(name) = def_name(proto) {
                if defs.contains(&name) {
                    helpers.push_str(proto);
                    helpers.push('\n');
                }
            }
        }
        for def in &ctx.lambda_defs {
            let Some(name) = def_name(def) else { continue };
            if !defs.contains(&name) {
                continue;
            }
            if let Some(first) = def.lines().next() {
                helpers.push_str(first.trim_end_matches(" {"));
                helpers.push_str(";\n");
            }
        }
        let mut defs_out = String::new();
        for def in ctx.aux_defs.iter().chain(ctx.lambda_defs.iter()) {
            let Some(name) = def_name(def) else { continue };
            if defs.contains(&name) {
                defs_out.push_str(def);
            }
        }
        let needs_stdio =
            body.contains("printf(") || helpers.contains("printf(") || defs_out.contains("printf(");
        let mut out = String::new();
        if needs_stdio {
            out.push_str("#include <stdio.h>\n");
        }
        out.push_str("#include \"lt_api.h\"\n");
        if !helpers.is_empty() {
            out.push('\n');
            out.push_str(&helpers);
        }
        out.push_str(&defs_out);
        out.push_str("\nint main(void) {\n");
        out.push_str(&body);
        out.push_str("    return 0;\n}\n");
        if body.contains("lt_print_utf8(")
            || helpers.contains("lt_print_utf8(")
            || defs_out.contains("lt_print_utf8(")
        {
            ctx.force_text = true;
        }
        usage_files.push(EmittedFile {
            path: PathBuf::from(format!("usage/{}.c", module.name)),
            contents: out,
        });
    }

    ctx.body.truncate(package_body_len);
    ctx.aux_defs.truncate(package_aux_defs);
    ctx.aux_protos.truncate(package_aux_protos);
    let mut files = ctx.package_files_with_sources(extra_sources);
    files.extend(usage_files);
    files
}

/// Emit the library package with every declaration reachable by the host
/// runner harness (private call targets included). All C declarations are
/// emitted with external linkage and declared in `lt_api.h`, so private items
/// are already callable; extra metadata callbacks are generated for container
/// element types used by runner decoding.
pub fn emit_package_for_call(program: &IrProgram) -> Vec<EmittedFile> {
    emit_package_for_call_with_sources(program, &[])
}

/// Like [`emit_package_for_call`], threading native provider `.c` sources into
/// the emitted Makefile so a kept `--target c` build stays rebuildable.
pub fn emit_package_for_call_with_sources(
    program: &IrProgram,
    native_c_sources: &[String],
) -> Vec<EmittedFile> {
    let mut ctx = Ctx::new_for_call(program);
    ctx.build();
    ctx.package_files_with_sources(native_c_sources)
}

pub use runner::emit_runner;
