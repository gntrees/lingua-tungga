//! C ABI artefacts: public `lt_abi.h`, isolated implementation `lt_abi.c`,
//! and deterministic `lt_abi_layout.json` describing the LP64 layout.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use lt_hir::types::substitute as substitute_ty;
use lt_hir::{DecimalWidth, FixedInt, TextType, Ty, TypeName};
use lt_ir::*;

use crate::{c_ident, c_text_name, field, package_of, Ctx, EmittedFile, NodeDef, NodeKind};

pub(crate) fn has_abi(program: &IrProgram) -> bool {
    program.modules.iter().any(|module| {
        module.structs.iter().any(|item| item.is_abi)
            || module.enums.iter().any(|item| item.is_abi)
            || module.handles.iter().any(|item| item.is_abi)
            || module.functions.iter().any(|item| item.is_abi)
    })
}

pub(crate) fn emit_abi_files(program: &IrProgram) -> Vec<EmittedFile> {
    let mut ctx = Ctx::new_abi(program, false);
    ctx.build();
    let abi_json = ctx.json_source("LtAbiJson", "");
    let reach = Reach::compute(&ctx);
    let header = build_header(&ctx, &reach);
    let source = build_source(&ctx, &reach, abi_json.as_deref());
    let layout = build_layout(&ctx, &reach);
    vec![
        EmittedFile {
            path: PathBuf::from("lt_abi.h"),
            contents: header,
        },
        EmittedFile {
            path: PathBuf::from("lt_abi.c"),
            contents: source,
        },
        EmittedFile {
            path: PathBuf::from("lt_abi_layout.json"),
            contents: layout,
        },
    ]
}

/* --- reachability ------------------------------------------------------ */

#[derive(Default)]
struct BaseUsed {
    i128: bool,
    u128: bool,
    ascii: bool,
    utf8: bool,
    utf16: bool,
    utf32: bool,
    bytes: bool,
    decimal: bool,
    json_number: bool,
    decimal_fixed: BTreeSet<(u8, String)>,
    num_error: bool,
    rounding: bool,
    ordering: bool,
    list: bool,
    map: bool,
    set: bool,
    dict: bool,
}

#[derive(Default)]
struct Reach {
    /// `Ctx::mangle` keys for structural and named nodes in the public header.
    nodes: BTreeSet<String>,
    handles: BTreeSet<(usize, String)>,
    named_seen: HashSet<String>,
    base: BaseUsed,
}

impl Reach {
    fn compute(ctx: &Ctx) -> Self {
        let mut reach = Reach::default();
        for module in &ctx.program.modules {
            for strukt in &module.structs {
                if strukt.is_abi {
                    let ty = Ty::Named(
                        TypeName {
                            module: module.id,
                            name: strukt.name.clone(),
                        },
                        Vec::new(),
                    );
                    collect_ty(ctx, &ty, &mut reach);
                }
            }
            for enumeration in &module.enums {
                if enumeration.is_abi {
                    let ty = Ty::Named(
                        TypeName {
                            module: module.id,
                            name: enumeration.name.clone(),
                        },
                        Vec::new(),
                    );
                    collect_ty(ctx, &ty, &mut reach);
                }
            }
            for handle in &module.handles {
                if handle.is_abi {
                    reach.handles.insert((module.id, handle.name.clone()));
                }
            }
            for function in &module.functions {
                if function.is_abi {
                    for param in &function.params {
                        collect_ty(ctx, &param.ty, &mut reach);
                    }
                    collect_ty(ctx, &function.ret, &mut reach);
                }
            }
        }
        reach
    }
}

fn collect_ty(ctx: &Ctx, ty: &Ty, reach: &mut Reach) {
    let ty = ctx.resolve(ty);
    match &ty {
        Ty::Fixed(FixedInt::I128) => reach.base.i128 = true,
        Ty::Fixed(FixedInt::U128) => reach.base.u128 = true,
        Ty::Fixed(_) => {}
        Ty::Decimal => reach.base.decimal = true,
        Ty::DecimalFixed { scale, width } => {
            reach
                .base
                .decimal_fixed
                .insert((*scale, width.name().to_lowercase()));
            if matches!(width, DecimalWidth::I128) {
                reach.base.i128 = true;
            }
        }
        Ty::JsonNumber => reach.base.json_number = true,
        Ty::Bool => {}
        Ty::Text(kind) => match kind {
            TextType::Ascii => reach.base.ascii = true,
            TextType::Utf8 => reach.base.utf8 = true,
            TextType::Utf16 => reach.base.utf16 = true,
            TextType::Utf32 => reach.base.utf32 = true,
        },
        Ty::Bytes => reach.base.bytes = true,
        Ty::Unit => {}
        Ty::Handle(name) => {
            reach.handles.insert((name.module, name.name.clone()));
        }
        Ty::List(inner) => {
            reach.base.list = true;
            collect_ty(ctx, inner, reach);
        }
        Ty::Map(key, value) => {
            reach.base.map = true;
            collect_ty(ctx, key, reach);
            collect_ty(ctx, value, reach);
        }
        Ty::Set(inner) => {
            reach.base.set = true;
            collect_ty(ctx, inner, reach);
        }
        Ty::Dict(inner) => {
            reach.base.dict = true;
            reach.base.utf8 = true;
            collect_ty(ctx, inner, reach);
        }
        Ty::Array(inner, dims) => {
            add_node(ctx, &ty, reach);
            let sub = if dims.len() > 1 {
                Ty::Array(inner.clone(), dims[1..].to_vec())
            } else {
                (**inner).clone()
            };
            collect_ty(ctx, &sub, reach);
        }
        Ty::Option(inner) => {
            add_node(ctx, &ty, reach);
            collect_ty(ctx, inner, reach);
        }
        Ty::Result(ok, err) => {
            add_node(ctx, &ty, reach);
            collect_ty(ctx, ok, reach);
            collect_ty(ctx, err, reach);
        }
        Ty::FnPtr(params, ret) | Ty::Fn(params, ret) => {
            add_node(ctx, &ty, reach);
            for param in params {
                collect_ty(ctx, param, reach);
            }
            collect_ty(ctx, ret, reach);
        }
        Ty::Named(name, args) => {
            if let Some(ctype) = ctx.abi_prelude_enum_ctype(&ty) {
                match ctype {
                    "lt_num_error" => reach.base.num_error = true,
                    "lt_rounding" => reach.base.rounding = true,
                    "lt_ordering" => reach.base.ordering = true,
                    _ => {}
                }
                return;
            }
            let key = ctx.mangle(&ty);
            if !reach.named_seen.insert(key.clone()) {
                return;
            }
            add_node(ctx, &ty, reach);
            for arg in args {
                collect_ty(ctx, arg, reach);
            }
            if let Some(decl) = ctx.find_struct(name.module, &name.name) {
                let subst: HashMap<String, Ty> = decl
                    .generics
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect();
                for item in &decl.fields {
                    let ft = substitute_ty(&item.ty, &subst);
                    collect_ty(ctx, &ft, reach);
                }
            } else if let Some(decl) = ctx.find_enum(name.module, &name.name) {
                let subst: HashMap<String, Ty> = decl
                    .generics
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect();
                for variant in &decl.variants {
                    for payload in &variant.payload {
                        let pt = substitute_ty(payload, &subst);
                        collect_ty(ctx, &pt, reach);
                    }
                }
            }
        }
        Ty::Int | Ty::Str | Ty::Generic(_) | Ty::Var(_) | Ty::Error => {}
    }
}

fn add_node(ctx: &Ctx, ty: &Ty, reach: &mut Reach) {
    let key = ctx.mangle(ty);
    if ctx.node_index.contains_key(&key) {
        reach.nodes.insert(key);
    }
}

/* --- header ------------------------------------------------------------ */

fn shared_type_defs(base: &BaseUsed) -> String {
    let mut out = String::new();
    if base.i128 {
        out.push_str(
            "#ifndef LT_SHARED_I128\n#define LT_SHARED_I128\ntypedef struct {\n    uint64_t lo;\n    uint64_t hi;\n} lt_i128;\n#endif\n\n",
        );
    }
    if base.u128 {
        out.push_str(
            "#ifndef LT_SHARED_U128\n#define LT_SHARED_U128\ntypedef struct {\n    uint64_t lo;\n    uint64_t hi;\n} lt_u128;\n#endif\n\n",
        );
    }
    let text = [
        (base.ascii, "LT_SHARED_ASCII", "lt_ascii", "uint8_t"),
        (base.utf8, "LT_SHARED_UTF8", "lt_utf8", "uint8_t"),
        (base.utf16, "LT_SHARED_UTF16", "lt_utf16", "uint16_t"),
        (base.utf32, "LT_SHARED_UTF32", "lt_utf32", "uint32_t"),
    ];
    for (used, guard, name, unit) in text {
        if used {
            out.push_str(&format!(
                "#ifndef {guard}\n#define {guard}\ntypedef struct {{\n    const {unit} *data;\n    size_t len;\n}} {name};\n#endif\n\n"
            ));
        }
    }
    if base.bytes {
        out.push_str("#ifndef LT_SHARED_BYTES\n#define LT_SHARED_BYTES\ntypedef struct {\n    const uint8_t *data;\n    size_t len;\n} lt_bytes;\n#endif\n\n");
    }
    if base.decimal {
        out.push_str("#ifndef LT_SHARED_DECIMAL\n#define LT_SHARED_DECIMAL\ntypedef struct {\n    uint64_t lo;\n    int64_t hi;\n    uint8_t scale;\n} lt_decimal;\n#endif\n\n");
    }
    if base.num_error {
        out.push_str("#ifndef LT_SHARED_NUM_ERROR\n#define LT_SHARED_NUM_ERROR\ntypedef enum {\n    LT_NUM_DIVISION_BY_ZERO,\n    LT_NUM_OVERFLOW,\n    LT_NUM_SCALE_OVERFLOW,\n    LT_NUM_NON_TERMINATING\n} lt_num_error;\n#endif\n\n");
    }
    if base.rounding {
        out.push_str("#ifndef LT_SHARED_ROUNDING\n#define LT_SHARED_ROUNDING\ntypedef enum {\n    LT_ROUND_HALF_EVEN,\n    LT_ROUND_HALF_UP,\n    LT_ROUND_TRUNC,\n    LT_ROUND_FLOOR,\n    LT_ROUND_CEIL\n} lt_rounding;\n#endif\n\n");
    }
    if base.ordering {
        out.push_str("#ifndef LT_SHARED_ORDERING\n#define LT_SHARED_ORDERING\ntypedef enum {\n    LT_ORDERING_LESS,\n    LT_ORDERING_EQUAL,\n    LT_ORDERING_GREATER\n} lt_ordering;\n#endif\n\n");
    }
    if base.json_number {
        out.push_str("#ifndef LT_SHARED_JSON_NUMBER\n#define LT_SHARED_JSON_NUMBER\ntypedef struct {\n    const uint8_t *data;\n    size_t len;\n} lt_json_number;\n#endif\n\n");
    }
    if !base.decimal_fixed.is_empty() {
        if !base.i128 {
            out.push_str("#ifndef LT_SHARED_I128\n#define LT_SHARED_I128\ntypedef struct {\n    uint64_t lo;\n    uint64_t hi;\n} lt_i128;\n#endif\n\n");
        }
        out.push_str("#ifndef LT_DECIMAL_TYPEDEFS_DEFINED\n#define LT_DECIMAL_TYPEDEFS_DEFINED\n");
        for scale in 0..=28u8 {
            out.push_str(&format!(
                "typedef struct {{ int64_t coef; }} lt_decimal_{scale}_i64;\n"
            ));
            out.push_str(&format!(
                "typedef struct {{ lt_i128 coef; }} lt_decimal_{scale}_i128;\n"
            ));
        }
        out.push_str("#endif\n\n");
    }
    if base.list {
        out.push_str("#ifndef LT_SHARED_LIST\n#define LT_SHARED_LIST\ntypedef struct {\n    unsigned char *data;\n    size_t len;\n    size_t cap;\n    size_t elem_size;\n} lt_list;\n#endif\n\n");
    }
    if base.map {
        out.push_str("#ifndef LT_SHARED_MAP\n#define LT_SHARED_MAP\ntypedef struct {\n    unsigned char *keys;\n    unsigned char *vals;\n    size_t len;\n    size_t ksize;\n    size_t vsize;\n    bool (*eq)(const void *, const void *);\n    int (*cmp)(const void *, const void *);\n    size_t cap;\n} lt_map;\n#endif\n\n");
    }
    if base.dict {
        out.push_str("#ifndef LT_SHARED_DICT\n#define LT_SHARED_DICT\ntypedef struct {\n    lt_utf8 *keys;\n    unsigned char *vals;\n    size_t len;\n    size_t vsize;\n    size_t cap;\n} lt_dict;\n#endif\n\n");
    }
    if base.set {
        out.push_str("#ifndef LT_SHARED_SET\n#define LT_SHARED_SET\ntypedef struct {\n    unsigned char *data;\n    size_t len;\n    size_t elem_size;\n    int (*cmp)(const void *, const void *);\n} lt_set;\n#endif\n\n");
    }
    out
}

fn build_header(ctx: &Ctx, reach: &Reach) -> String {
    let mut out = String::new();
    out.push_str("/* Generated by Lingua Tungga. Do not edit by hand. */\n");
    out.push_str("#ifndef LT_ABI_H\n#define LT_ABI_H\n\n");
    out.push_str("#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n\n");
    out.push_str("#define LT_ABI_VERSION 1u\n");
    out.push_str("uint32_t lt_abi_version(void);\n\n");
    out.push_str("typedef int32_t lt_status;\n");
    out.push_str("#define LT_ABI_OK ((lt_status)0)\n");
    out.push_str("#define LT_ABI_NONE ((lt_status)1)\n");
    out.push_str("#define LT_ABI_ERR ((lt_status)1)\n");
    out.push_str("#define LT_ABI_ERR_INVALID_UTF8 ((lt_status)-1)\n");
    out.push_str("#define LT_ABI_ERR_INVALID_ASCII ((lt_status)-2)\n");
    out.push_str("#define LT_ABI_ERR_INVALID_UTF16 ((lt_status)-3)\n");
    out.push_str("#define LT_ABI_ERR_INVALID_UTF32 ((lt_status)-4)\n");
    out.push_str("#define LT_ABI_ERR_INVALID_JSON_NUMBER ((lt_status)-5)\n");
    out.push_str("#define LT_ABI_ERR_INVALID_BOOL ((lt_status)-6)\n");
    out.push_str("#define LT_ABI_ERR_INVALID_TAG ((lt_status)-7)\n");
    out.push_str("#define LT_ABI_ERR_INVALID_POINTER ((lt_status)-8)\n");
    out.push_str("#define LT_ABI_ERR_INVALID_DECIMAL ((lt_status)-9)\n");
    out.push_str("#define LT_ABI_ERR_INVALID_HANDLE ((lt_status)-10)\n");
    out.push_str("#define LT_ABI_ERR_INVALID_FNPTR ((lt_status)-11)\n");
    out.push_str("#define LT_ABI_ERR_OUT_OF_MEMORY ((lt_status)-12)\n\n");
    out.push_str("typedef struct lt_ctx lt_ctx;\n");
    out.push_str("lt_ctx *lt_ctx_new(void);\n");
    out.push_str("void lt_ctx_reset(lt_ctx *ctx);\n");
    out.push_str("void lt_ctx_free(lt_ctx *ctx);\n\n");
    out.push_str(&shared_type_defs(&reach.base));

    let mut emitted_handles = BTreeSet::new();
    for module in &ctx.program.modules {
        let package = package_of(ctx.program, module.id);
        for handle in &module.handles {
            if reach.handles.contains(&(module.id, handle.name.clone())) {
                let name = ctx.named_base(&package, &handle.name, true);
                if emitted_handles.insert(name.clone()) {
                    out.push_str(&format!("typedef void * {name};\n"));
                }
            }
        }
    }
    if !emitted_handles.is_empty() {
        out.push('\n');
    }

    let ordered = ctx.ordered_nodes();
    let public_nodes: Vec<NodeDef> = ordered
        .into_iter()
        .filter(|node| reach.nodes.contains(&ctx.mangle(&node.ty)))
        .collect();
    for node in &public_nodes {
        if matches!(node.kind, NodeKind::FnPtr { .. }) {
            continue;
        }
        out.push_str(&format!("typedef struct {} {};\n", node.name, node.name));
    }
    out.push('\n');
    for node in &public_nodes {
        out.push_str(&ctx.node_definition(node));
    }
    out.push('\n');
    let mut any_fn = false;
    for module in &ctx.program.modules {
        for function in &module.functions {
            if !function.is_abi {
                continue;
            }
            let lowered = lower_fn(ctx, module.id, function);
            out.push_str(&lowered.signature());
            out.push_str(";\n");
            any_fn = true;
        }
    }
    if any_fn {
        out.push('\n');
    }
    out.push_str("#endif\n");
    out
}

/* --- lowered public signatures ---------------------------------------- */

#[derive(Clone)]
enum RetKind {
    Unit,
    Direct(Ty),
    Option(Ty),
    Result(Ty, Ty),
}

struct LoweredFn {
    public_name: String,
    impl_symbol: String,
    params: Vec<ParamInfo>,
    ret_kind: RetKind,
    has_ctx: bool,
    public_ret: String,
    public_params: Vec<String>,
}

struct ParamInfo {
    ty: Ty,
    local: String,
}

impl LoweredFn {
    fn signature(&self) -> String {
        let params = if self.public_params.is_empty() {
            "void".to_string()
        } else {
            self.public_params.join(", ")
        };
        format!("{} {}({params})", self.public_ret, self.public_name)
    }
}

fn lower_fn(ctx: &Ctx, module: usize, function: &IrFn) -> LoweredFn {
    let package = package_of(ctx.program, module);
    let public_name = ctx.public_function_base(&package, &function.name);
    let impl_symbol = ctx.function_symbol(module, function);
    let mut params = Vec::new();
    let mut public_params = Vec::new();
    for param in &function.params {
        let ty = ctx.resolve(&param.ty);
        let ctype = ctx.type_name_no_register(&ty);
        let local = format!("l_{}", c_ident(&param.name));
        public_params.push(format!("{ctype} {local}"));
        params.push(ParamInfo { ty, local });
    }
    let ret_ty = ctx.resolve(&function.ret);
    let ret_kind = match &ret_ty {
        Ty::Option(inner) => RetKind::Option((**inner).clone()),
        Ty::Result(ok, err) => RetKind::Result((**ok).clone(), (**err).clone()),
        Ty::Unit => RetKind::Unit,
        other => RetKind::Direct(other.clone()),
    };
    let dynamic = match &ret_kind {
        RetKind::Unit => false,
        RetKind::Direct(ty) => ty_is_dynamic(ctx, ty),
        RetKind::Option(inner) => ty_is_dynamic(ctx, inner),
        RetKind::Result(ok, err) => ty_is_dynamic(ctx, ok) || ty_is_dynamic(ctx, err),
    };
    let has_ctx = dynamic;
    let public_ret = "lt_status".to_string();
    if let RetKind::Direct(ty) = &ret_kind {
        let c = ctx.type_name_no_register(ty);
        public_params.push(format!("{c} *out"));
    }
    match &ret_kind {
        RetKind::Option(inner) => {
            if !matches!(inner, Ty::Unit) {
                let c = ctx.type_name_no_register(inner);
                public_params.push(format!("{c} *out"));
            }
        }
        RetKind::Result(ok, err) => {
            if !matches!(ok, Ty::Unit) {
                let c = ctx.type_name_no_register(ok);
                public_params.push(format!("{c} *out_ok"));
            }
            if !matches!(err, Ty::Unit) {
                let c = ctx.type_name_no_register(err);
                public_params.push(format!("{c} *out_err"));
            }
        }
        _ => {}
    }
    if has_ctx {
        public_params.push("lt_ctx *ctx".to_string());
    }
    LoweredFn {
        public_name,
        impl_symbol,
        params,
        ret_kind,
        has_ctx,
        public_ret,
        public_params,
    }
}

fn ty_is_dynamic(ctx: &Ctx, ty: &Ty) -> bool {
    let mut seen = HashSet::new();
    ty_is_dynamic_inner(ctx, ty, &mut seen)
}

fn ty_is_dynamic_inner(ctx: &Ctx, ty: &Ty, seen: &mut HashSet<String>) -> bool {
    let ty = ctx.resolve(ty);
    match &ty {
        Ty::Text(_)
        | Ty::Bytes
        | Ty::JsonNumber
        | Ty::List(_)
        | Ty::Map(_, _)
        | Ty::Set(_)
        | Ty::Dict(_) => true,
        Ty::Option(inner) | Ty::Array(inner, _) => ty_is_dynamic_inner(ctx, inner, seen),
        Ty::Result(ok, err) => {
            ty_is_dynamic_inner(ctx, ok, seen) || ty_is_dynamic_inner(ctx, err, seen)
        }
        Ty::Named(name, args) => {
            if ctx.abi_prelude_enum_ctype(&ty).is_some() {
                return false;
            }
            let key = ctx.mangle(&ty);
            if !seen.insert(key.clone()) {
                return false;
            }
            let result = if let Some(node) = ctx
                .node_index
                .get(&key)
                .and_then(|index| ctx.nodes.get(*index))
            {
                match &node.kind {
                    NodeKind::Struct { fields } => fields
                        .iter()
                        .any(|(_, fty)| ty_is_dynamic_inner(ctx, fty, seen)),
                    NodeKind::Enum { variants } => variants.iter().any(|(_, payload)| {
                        payload
                            .iter()
                            .any(|pty| ty_is_dynamic_inner(ctx, pty, seen))
                    }),
                    _ => false,
                }
            } else if let Some(decl) = ctx.find_struct(name.module, &name.name) {
                let subst: HashMap<String, Ty> = decl
                    .generics
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect();
                decl.fields
                    .iter()
                    .any(|item| ty_is_dynamic_inner(ctx, &substitute_ty(&item.ty, &subst), seen))
            } else if let Some(decl) = ctx.find_enum(name.module, &name.name) {
                let subst: HashMap<String, Ty> = decl
                    .generics
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect();
                decl.variants.iter().any(|variant| {
                    variant.payload.iter().any(|payload| {
                        ty_is_dynamic_inner(ctx, &substitute_ty(payload, &subst), seen)
                    })
                })
            } else {
                false
            };
            seen.remove(&key);
            result
        }
        _ => false,
    }
}

/* --- validators -------------------------------------------------------- */

struct Validators<'c, 'p> {
    ctx: &'c Ctx<'p>,
    types: BTreeMap<String, Ty>,
    order: Vec<String>,
}

impl<'c, 'p> Validators<'c, 'p> {
    fn new(ctx: &'c Ctx<'p>) -> Self {
        Validators {
            ctx,
            types: BTreeMap::new(),
            order: Vec::new(),
        }
    }

    fn ensure(&mut self, ty: &Ty) {
        let ty = self.ctx.resolve(ty);
        let key = self.ctx.mangle(&ty);
        if self.types.contains_key(&key) {
            return;
        }
        self.types.insert(key.clone(), ty.clone());
        self.order.push(key);
        match &ty {
            Ty::Option(inner) => {
                if !matches!(self.ctx.resolve(inner), Ty::Unit) {
                    self.ensure(inner);
                }
            }
            Ty::Array(inner, dims) => {
                let sub = if dims.len() > 1 {
                    Ty::Array(inner.clone(), dims[1..].to_vec())
                } else {
                    (**inner).clone()
                };
                self.ensure(&sub);
            }
            Ty::Result(ok, err) => {
                if !matches!(self.ctx.resolve(ok), Ty::Unit) {
                    self.ensure(ok);
                }
                if !matches!(self.ctx.resolve(err), Ty::Unit) {
                    self.ensure(err);
                }
            }
            Ty::Named(name, args) => {
                if self.ctx.abi_prelude_enum_ctype(&ty).is_some() {
                    return;
                }
                for arg in args {
                    self.ensure(arg);
                }
                let key = self.ctx.mangle(&ty);
                if let Some(node) = self
                    .ctx
                    .node_index
                    .get(&key)
                    .and_then(|index| self.ctx.nodes.get(*index))
                {
                    match &node.kind {
                        NodeKind::Struct { fields } => {
                            for (_, fty) in fields {
                                let fty = fty.clone();
                                self.ensure(&fty);
                            }
                        }
                        NodeKind::Enum { variants } => {
                            for (_, payload) in variants {
                                for pty in payload {
                                    let pty = pty.clone();
                                    self.ensure(&pty);
                                }
                            }
                        }
                        _ => {}
                    }
                } else if let Some(decl) = self.ctx.find_struct(name.module, &name.name) {
                    let subst: HashMap<String, Ty> = decl
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    for item in &decl.fields {
                        let ft = substitute_ty(&item.ty, &subst);
                        self.ensure(&ft);
                    }
                } else if let Some(decl) = self.ctx.find_enum(name.module, &name.name) {
                    let subst: HashMap<String, Ty> = decl
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    for variant in &decl.variants {
                        for payload in &variant.payload {
                            let pt = substitute_ty(payload, &subst);
                            self.ensure(&pt);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn fn_name(&self, ty: &Ty) -> String {
        let ty = self.ctx.resolve(ty);
        format!("lt_abi_check_{}", self.ctx.mangle(&ty))
    }

    fn emit(&self) -> String {
        let mut out = String::new();
        for key in &self.order {
            let ty = &self.types[key];
            let ctype = self.ctx.type_name_no_register(ty);
            let name = self.fn_name(ty);
            out.push_str(&format!("static lt_status {name}({ctype} *value);\n"));
        }
        out.push('\n');
        for key in &self.order {
            let ty = &self.types[key];
            let ctype = self.ctx.type_name_no_register(ty);
            let name = self.fn_name(ty);
            out.push_str(&format!("static lt_status {name}({ctype} *value) {{\n"));
            out.push_str(&self.body(ty));
            out.push_str("}\n\n");
        }
        out
    }

    fn body(&self, ty: &Ty) -> String {
        let ctx = self.ctx;
        let ty = ctx.resolve(ty);
        match &ty {
            Ty::Fixed(_) | Ty::DecimalFixed { .. } | Ty::Unit | Ty::Int | Ty::Decimal | Ty::Str
            | Ty::Generic(_) | Ty::Var(_) | Ty::Error => {
                "    (void)value;\n    return LT_ABI_OK;\n".to_string()
            }
            Ty::Bool => {
                "    if (*(const unsigned char *)value > 1) return LT_ABI_ERR_INVALID_BOOL;\n    return LT_ABI_OK;\n".to_string()
            }
            Ty::Text(kind) => {
                let (err, check) = match kind {
                    TextType::Ascii => ("LT_ABI_ERR_INVALID_ASCII", "lt_ascii_valid"),
                    TextType::Utf8 => ("LT_ABI_ERR_INVALID_UTF8", "lt_utf8_valid"),
                    TextType::Utf16 => ("LT_ABI_ERR_INVALID_UTF16", "lt_utf16_valid"),
                    TextType::Utf32 => ("LT_ABI_ERR_INVALID_UTF32", "lt_utf32_valid"),
                };
                let _ = c_text_name(*kind);
                format!("    if (value->len != 0 && value->data == NULL) return LT_ABI_ERR_INVALID_POINTER;\n    if (!{check}(*value)) return {err};\n    return LT_ABI_OK;\n")
            }
            Ty::JsonNumber => {
                "    if (value->len != 0 && value->data == NULL) return LT_ABI_ERR_INVALID_POINTER;\n    if (!lt_json_number_valid(value->data, value->len)) return LT_ABI_ERR_INVALID_JSON_NUMBER;\n    return LT_ABI_OK;\n".to_string()
            }
            Ty::Bytes => {
                "    if (value->len != 0 && value->data == NULL) return LT_ABI_ERR_INVALID_POINTER;\n    return LT_ABI_OK;\n".to_string()
            }
            Ty::Handle(_) => {
                "    if (*value == NULL) return LT_ABI_ERR_INVALID_HANDLE;\n    return LT_ABI_OK;\n".to_string()
            }
            Ty::FnPtr(_, _) => {
                "    if (*value == NULL) return LT_ABI_ERR_INVALID_FNPTR;\n    return LT_ABI_OK;\n".to_string()
            }
            Ty::Option(inner) => {
                if matches!(ctx.resolve(inner), Ty::Unit) {
                    return "    if (value->tag > 1) return LT_ABI_ERR_INVALID_TAG;\n    return LT_ABI_OK;\n".to_string();
                }
                let dep = self.fn_name(inner);
                format!("    if (value->tag > 1) return LT_ABI_ERR_INVALID_TAG;\n    if (value->tag == 1) {{\n        lt_status status = {dep}(&value->value);\n        if (status != LT_ABI_OK) return status;\n    }}\n    return LT_ABI_OK;\n")
            }
            Ty::Result(ok, err) => {
                let ok_unit = matches!(ctx.resolve(ok), Ty::Unit);
                let err_unit = matches!(ctx.resolve(err), Ty::Unit);
                if ok_unit && err_unit {
                    return "    if (value->tag > 1) return LT_ABI_ERR_INVALID_TAG;\n    return LT_ABI_OK;\n".to_string();
                }
                let mut out = String::from("    if (value->tag > 1) return LT_ABI_ERR_INVALID_TAG;\n");
                if ok_unit {
                    out.push_str("    if (value->tag == 0) return LT_ABI_OK;\n");
                } else {
                    let dep_ok = self.fn_name(ok);
                    out.push_str(&format!("    if (value->tag == 0) {{\n        lt_status status = {dep_ok}(&value->ok);\n        if (status != LT_ABI_OK) return status;\n        return LT_ABI_OK;\n    }}\n"));
                }
                if err_unit {
                    out.push_str("    return LT_ABI_OK;\n");
                } else {
                    let dep_err = self.fn_name(err);
                    out.push_str(&format!("    {{\n        lt_status status = {dep_err}(&value->err);\n        if (status != LT_ABI_OK) return status;\n    }}\n    return LT_ABI_OK;\n"));
                }
                out
            }
            Ty::Array(inner, dims) => {
                let count = dims.first().copied().unwrap_or(0);
                let inner_ty = if dims.len() > 1 {
                    Ty::Array(inner.clone(), dims[1..].to_vec())
                } else {
                    (**inner).clone()
                };
                let dep = self.fn_name(&inner_ty);
                format!("    for (size_t i = 0; i < {count}; i++) {{\n        lt_status status = {dep}(&value->v[i]);\n        if (status != LT_ABI_OK) return status;\n    }}\n    return LT_ABI_OK;\n")
            }
            Ty::Named(name, args) => {
                if let Some(ctype) = ctx.abi_prelude_enum_ctype(&ty) {
                    let count = match ctype {
                        "lt_num_error" => 4,
                        "lt_rounding" => 5,
                        "lt_ordering" => 3,
                        _ => ctx
                            .find_enum(name.module, &name.name)
                            .map(|decl| decl.variants.len())
                            .unwrap_or(0),
                    };
                    return format!("    {{ int raw = (int)(*value); if (raw < 0 || raw >= {count}) return LT_ABI_ERR_INVALID_TAG; }}\n    return LT_ABI_OK;\n");
                }
                let key = ctx.mangle(&ty);
                let node = ctx
                    .node_index
                    .get(&key)
                    .and_then(|index| ctx.nodes.get(*index));
                if let Some(node) = node {
                    match &node.kind {
                        NodeKind::Struct { fields } => {
                            let mut out = String::new();
                            if fields.is_empty() {
                                out.push_str("    (void)value;\n");
                            }
                            for (fname, fty) in fields {
                                let dep = self.fn_name(fty);
                                out.push_str(&format!("    {{\n        lt_status status = {dep}(&value->{});\n        if (status != LT_ABI_OK) return status;\n    }}\n", field(fname)));
                            }
                            out.push_str("    return LT_ABI_OK;\n");
                            return out;
                        }
                        NodeKind::Enum { variants } => {
                            if variants.iter().all(|(_, payload)| payload.is_empty()) {
                                return format!("    if (value->tag >= {}) return LT_ABI_ERR_INVALID_TAG;\n    return LT_ABI_OK;\n", variants.len());
                            }
                            let mut out = String::from("    switch ((int)value->tag) {\n");
                            for (index, (variant, payload)) in variants.iter().enumerate() {
                                out.push_str(&format!("    case {index}: {{\n"));
                                for (pos, pty) in payload.iter().enumerate() {
                                    let dep = self.fn_name(pty);
                                    let access = if payload.len() <= 1 {
                                        format!("value->u.{}", field(variant))
                                    } else {
                                        format!("value->u.{}.value{pos}", field(variant))
                                    };
                                    out.push_str(&format!("        {{\n            lt_status status = {dep}(&{access});\n            if (status != LT_ABI_OK) return status;\n        }}\n"));
                                }
                                out.push_str("        break;\n    }\n");
                            }
                            out.push_str("    default:\n        return LT_ABI_ERR_INVALID_TAG;\n    }\n    return LT_ABI_OK;\n");
                            return out;
                        }
                        NodeKind::Closure { .. } => {
                            return "    if (value->fn == NULL) return LT_ABI_ERR_INVALID_FNPTR;\n    return LT_ABI_OK;\n".to_string();
                        }
                        _ => {}
                    }
                }
                let _ = args;
                "    (void)value;\n    return LT_ABI_OK;\n".to_string()
            }
            Ty::List(_) => {
                "    if (value->len != 0 && value->data == NULL) return LT_ABI_ERR_INVALID_POINTER;\n    return LT_ABI_OK;\n".to_string()
            }
            Ty::Map(_, _) => {
                "    if (value->len != 0 && (value->keys == NULL || value->vals == NULL)) return LT_ABI_ERR_INVALID_POINTER;\n    return LT_ABI_OK;\n".to_string()
            }
            Ty::Set(_) => {
                "    if (value->len != 0 && value->data == NULL) return LT_ABI_ERR_INVALID_POINTER;\n    return LT_ABI_OK;\n".to_string()
            }
            Ty::Dict(_) => {
                "    if (value->len != 0 && (value->keys == NULL || value->vals == NULL)) return LT_ABI_ERR_INVALID_POINTER;\n    return LT_ABI_OK;\n".to_string()
            }
            Ty::Fn(_, _) => {
                "    if (value->fn == NULL) return LT_ABI_ERR_INVALID_FNPTR;\n    return LT_ABI_OK;\n".to_string()
            }
        }
    }
}

/* --- source ------------------------------------------------------------ */

fn build_source(ctx: &Ctx, reach: &Reach, abi_json: Option<&str>) -> String {
    let mut out = String::new();
    out.push_str("/* Generated by Lingua Tungga. Do not edit by hand. */\n");
    out.push_str("#include \"lt_abi.h\"\n");
    out.push_str("#include \"lt_runtime.h\"\n");
    out.push_str(
        "#include <errno.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n\n",
    );

    let mut public_handles = BTreeSet::new();
    for module in &ctx.program.modules {
        let package = package_of(ctx.program, module.id);
        for handle in &module.handles {
            if reach.handles.contains(&(module.id, handle.name.clone())) {
                public_handles.insert(ctx.named_base(&package, &handle.name, true));
            }
        }
    }
    for module in &ctx.program.modules {
        let package = package_of(ctx.program, module.id);
        for handle in &module.handles {
            let name = ctx.named_base(&package, &handle.name, true);
            if !public_handles.contains(&name) {
                out.push_str(&format!("typedef void * {name};\n"));
            }
        }
    }

    let ordered = ctx.ordered_nodes();
    let internal_nodes: Vec<NodeDef> = ordered
        .into_iter()
        .filter(|node| !reach.nodes.contains(&ctx.mangle(&node.ty)))
        .collect();
    for node in &internal_nodes {
        if matches!(node.kind, NodeKind::FnPtr { .. }) {
            continue;
        }
        out.push_str(&format!("typedef struct {} {};\n", node.name, node.name));
    }
    if !internal_nodes.is_empty() {
        out.push('\n');
        for node in &internal_nodes {
            out.push_str(&ctx.node_definition(node));
        }
        out.push('\n');
    }

    for decl in &ctx.meta_decls {
        out.push_str(decl);
        out.push('\n');
    }
    for proto in &ctx.protos {
        out.push_str(proto);
        out.push('\n');
    }
    out.push('\n');
    out.push_str(&ctx.globals);
    for def in &ctx.aux_defs {
        out.push_str(def);
    }
    for proto in &ctx.aux_protos {
        out.push_str(proto);
        out.push('\n');
    }
    out.push_str(&ctx.meta_defs);
    out.push_str(&ctx.body);
    out.push('\n');

    out.push_str(CTX_RUNTIME);

    let mut validators = Validators::new(ctx);
    let mut lowered_fns = Vec::new();
    for module in &ctx.program.modules {
        for function in &module.functions {
            if !function.is_abi {
                continue;
            }
            let lowered = lower_fn(ctx, module.id, function);
            for param in &lowered.params {
                validators.ensure(&param.ty);
            }
            lowered_fns.push((module.id, function.clone(), lowered));
        }
    }
    out.push_str(&validators.emit());
    for (module, function, lowered) in &lowered_fns {
        out.push_str(&wrapper_source(
            ctx,
            *module,
            function,
            lowered,
            &validators,
        ));
    }
    if let Some(json) = abi_json {
        out.push('\n');
        out.push_str(json);
    }
    out
}

const CTX_RUNTIME: &str = r#"/* --- public ABI context and version ----------------------------------- */

struct lt_ctx {
    void *arena;
};

uint32_t lt_abi_version(void) {
    return LT_ABI_VERSION;
}

lt_ctx *lt_ctx_new(void) {
    lt_ctx *ctx = (lt_ctx *)malloc(sizeof(*ctx));
    if (ctx == NULL) return NULL;
    ctx->arena = NULL;
    return ctx;
}

void lt_ctx_reset(lt_ctx *ctx) {
    if (ctx == NULL) return;
    void *saved = lt_arena_exchange(ctx->arena);
    lt_arena_reset();
    ctx->arena = NULL;
    (void)lt_arena_exchange(saved);
}

void lt_ctx_free(lt_ctx *ctx) {
    if (ctx == NULL) return;
    lt_ctx_reset(ctx);
    free(ctx);
}
"#;

fn wrapper_source(
    ctx: &Ctx,
    _module: usize,
    function: &IrFn,
    lowered: &LoweredFn,
    validators: &Validators,
) -> String {
    let mut out = String::new();
    out.push_str(&lowered.signature());
    out.push_str(" {\n");
    let sig = lowered;

    if sig.has_ctx {
        out.push_str("    if (ctx == NULL) return LT_ABI_ERR_INVALID_POINTER;\n");
    }
    match &sig.ret_kind {
        RetKind::Direct(_) => {
            out.push_str("    if (out == NULL) return LT_ABI_ERR_INVALID_POINTER;\n");
        }
        RetKind::Option(inner) if !matches!(inner, Ty::Unit) => {
            out.push_str("    if (out == NULL) return LT_ABI_ERR_INVALID_POINTER;\n");
        }
        RetKind::Result(ok, err) => {
            if !matches!(ok, Ty::Unit) {
                out.push_str("    if (out_ok == NULL) return LT_ABI_ERR_INVALID_POINTER;\n");
            }
            if !matches!(err, Ty::Unit) {
                out.push_str("    if (out_err == NULL) return LT_ABI_ERR_INVALID_POINTER;\n");
            }
        }
        _ => {}
    }
    if !sig.params.is_empty() {
        out.push_str("    lt_status check;\n");
        for param in &sig.params {
            let check = validators.fn_name(&param.ty);
            out.push_str(&format!(
                "    check = {check}(&{});\n    if (check != LT_ABI_OK) return check;\n",
                param.local
            ));
        }
    }
    let args = sig
        .params
        .iter()
        .map(|param| param.local.clone())
        .collect::<Vec<_>>()
        .join(", ");
    let call = format!("{}({args})", sig.impl_symbol);
    let ret_ty = ctx.resolve(&function.ret);
    let internal_ret = ctx.type_name_no_register(&ret_ty);
    let needs_value = !matches!(sig.ret_kind, RetKind::Unit);
    if sig.has_ctx {
        out.push_str("    void *saved = lt_arena_exchange(ctx->arena);\n");
        out.push_str("    jmp_buf oom_env;\n");
        out.push_str("    jmp_buf *saved_oom = lt_alloc_set_jmp(&oom_env);\n");
        out.push_str("    if (setjmp(oom_env) != 0) {\n");
        out.push_str("        ctx->arena = lt_arena_exchange(saved);\n");
        out.push_str("        (void)lt_alloc_set_jmp(saved_oom);\n");
        out.push_str("        return LT_ABI_ERR_OUT_OF_MEMORY;\n");
        out.push_str("    }\n");
        if needs_value {
            out.push_str(&format!("    {internal_ret} result = {call};\n"));
        } else {
            out.push_str(&format!("    {call};\n"));
        }
        out.push_str("    ctx->arena = lt_arena_exchange(saved);\n");
        out.push_str("    (void)lt_alloc_set_jmp(saved_oom);\n");
    } else {
        out.push_str("    void *saved = lt_arena_exchange(NULL);\n");
        out.push_str("    jmp_buf oom_env;\n");
        out.push_str("    jmp_buf *saved_oom = lt_alloc_set_jmp(&oom_env);\n");
        out.push_str("    if (setjmp(oom_env) != 0) {\n");
        out.push_str("        lt_arena_reset();\n");
        out.push_str("        (void)lt_arena_exchange(saved);\n");
        out.push_str("        (void)lt_alloc_set_jmp(saved_oom);\n");
        out.push_str("        return LT_ABI_ERR_OUT_OF_MEMORY;\n");
        out.push_str("    }\n");
        if needs_value {
            out.push_str(&format!("    {internal_ret} result = {call};\n"));
        } else {
            out.push_str(&format!("    {call};\n"));
        }
        out.push_str("    lt_arena_reset();\n    (void)lt_arena_exchange(saved);\n    (void)lt_alloc_set_jmp(saved_oom);\n");
    }
    match &sig.ret_kind {
        RetKind::Unit => out.push_str("    return LT_ABI_OK;\n"),
        RetKind::Direct(_) => out.push_str("    *out = result;\n    return LT_ABI_OK;\n"),
        RetKind::Option(inner) => {
            out.push_str("    if (result.tag == 0) return LT_ABI_NONE;\n");
            if !matches!(inner, Ty::Unit) {
                out.push_str("    *out = result.value;\n");
            }
            out.push_str("    return LT_ABI_OK;\n");
        }
        RetKind::Result(ok, err) => {
            out.push_str("    if (result.tag == 0) {\n");
            if !matches!(ok, Ty::Unit) {
                out.push_str("        *out_ok = result.ok;\n");
            }
            out.push_str("        return LT_ABI_OK;\n    }\n");
            if !matches!(err, Ty::Unit) {
                out.push_str("    *out_err = result.err;\n");
            }
            out.push_str("    return LT_ABI_ERR;\n");
        }
    }
    out.push_str("}\n\n");
    out
}

/* --- layout JSON ------------------------------------------------------- */

#[derive(Clone, Copy)]
struct Layout {
    size: u64,
    align: u64,
}

fn align_up(value: u64, align: u64) -> u64 {
    if align <= 1 {
        return value;
    }
    value.div_ceil(align) * align
}

struct LayoutCtx<'c, 'p> {
    ctx: &'c Ctx<'p>,
    memo: HashMap<String, Layout>,
}

impl<'c, 'p> LayoutCtx<'c, 'p> {
    fn new(ctx: &'c Ctx<'p>) -> Self {
        LayoutCtx {
            ctx,
            memo: HashMap::new(),
        }
    }

    fn layout_ty(&mut self, ty: &Ty) -> Layout {
        let ty = self.ctx.resolve(ty);
        let key = self.ctx.mangle(&ty);
        if let Some(layout) = self.memo.get(&key) {
            return *layout;
        }
        let layout = match &ty {
            Ty::Fixed(kind) => match kind {
                FixedInt::U8 | FixedInt::I8 => Layout { size: 1, align: 1 },
                FixedInt::U16 | FixedInt::I16 => Layout { size: 2, align: 2 },
                FixedInt::U32 | FixedInt::I32 => Layout { size: 4, align: 4 },
                FixedInt::U64 | FixedInt::I64 => Layout { size: 8, align: 8 },
                FixedInt::I128 | FixedInt::U128 => Layout { size: 16, align: 8 },
            },
            Ty::Bool => Layout { size: 1, align: 1 },
            Ty::Unit => Layout { size: 0, align: 1 },
            Ty::DecimalFixed { width, .. } => match width {
                DecimalWidth::I64 => Layout { size: 8, align: 8 },
                DecimalWidth::I128 => Layout { size: 16, align: 8 },
            },
            Ty::Decimal => Layout { size: 24, align: 8 },
            Ty::JsonNumber | Ty::Text(_) | Ty::Bytes => Layout { size: 16, align: 8 },
            Ty::Handle(_) | Ty::FnPtr(_, _) => Layout { size: 8, align: 8 },
            Ty::List(_) => Layout { size: 32, align: 8 },
            Ty::Map(_, _) => Layout { size: 64, align: 8 },
            Ty::Dict(_) => Layout { size: 40, align: 8 },
            Ty::Set(_) => Layout { size: 32, align: 8 },
            Ty::Option(inner) => {
                if matches!(self.ctx.resolve(inner), Ty::Unit) {
                    Layout { size: 1, align: 1 }
                } else {
                    let inner = self.layout_ty(inner);
                    let value_offset = align_up(8, inner.align);
                    let size = align_up(value_offset + inner.size, inner.align.max(1));
                    Layout {
                        size,
                        align: inner.align.max(1),
                    }
                }
            }
            Ty::Result(ok, err) => {
                let ok_unit = matches!(self.ctx.resolve(ok), Ty::Unit);
                let err_unit = matches!(self.ctx.resolve(err), Ty::Unit);
                if ok_unit && err_unit {
                    return *self.memo.entry(key).or_insert(Layout { size: 1, align: 1 });
                }
                let ok = if ok_unit {
                    Layout { size: 0, align: 1 }
                } else {
                    self.layout_ty(ok)
                };
                let err = if err_unit {
                    Layout { size: 0, align: 1 }
                } else {
                    self.layout_ty(err)
                };
                let ok_offset = align_up(1, ok.align);
                let end_ok = ok_offset + ok.size;
                let err_offset = align_up(end_ok, err.align);
                let end = if err_unit {
                    end_ok
                } else {
                    err_offset + err.size
                };
                let align = if ok_unit && err_unit {
                    1
                } else if ok_unit {
                    err.align
                } else if err_unit {
                    ok.align
                } else {
                    ok.align.max(err.align)
                }
                .max(1);
                Layout {
                    size: align_up(end, align),
                    align,
                }
            }
            Ty::Array(inner, dims) => {
                let count = dims.first().copied().unwrap_or(0);
                let sub = if dims.len() > 1 {
                    Ty::Array(inner.clone(), dims[1..].to_vec())
                } else {
                    (**inner).clone()
                };
                let inner = self.layout_ty(&sub);
                Layout {
                    size: inner.size * count,
                    align: inner.align,
                }
            }
            Ty::Fn(_, _) => Layout { size: 16, align: 8 },
            Ty::Named(name, args) => {
                if self.ctx.abi_prelude_enum_ctype(&ty).is_some() {
                    let _ = (name, args);
                    Layout { size: 4, align: 4 }
                } else if let Some(node) = self
                    .ctx
                    .node_index
                    .get(&key)
                    .and_then(|index| self.ctx.nodes.get(*index))
                {
                    match &node.kind {
                        NodeKind::Struct { fields } => self.layout_fields(fields).0,
                        NodeKind::Enum { variants } => self.layout_enum(variants).0,
                        _ => Layout { size: 0, align: 1 },
                    }
                } else {
                    Layout { size: 0, align: 1 }
                }
            }
            _ => Layout { size: 0, align: 1 },
        };
        self.memo.insert(key, layout);
        layout
    }

    fn layout_fields(&mut self, fields: &[(String, Ty)]) -> (Layout, Vec<(String, String, u64)>) {
        if fields.is_empty() {
            return (Layout { size: 1, align: 1 }, Vec::new());
        }
        let mut offset = 0u64;
        let mut max_align = 1u64;
        let mut out = Vec::new();
        for (name, ty) in fields {
            let l = self.layout_ty(ty);
            let off = align_up(offset, l.align);
            let ctype = self.ctx.type_name_no_register(ty);
            out.push((field(name), ctype, off));
            offset = off + l.size;
            max_align = max_align.max(l.align);
        }
        (
            Layout {
                size: align_up(offset, max_align),
                align: max_align,
            },
            out,
        )
    }

    fn layout_payload_types(
        &mut self,
        variant: &str,
        payload: &[Ty],
    ) -> (Layout, Vec<(String, String, u64)>) {
        if payload.is_empty() {
            return (Layout { size: 0, align: 1 }, Vec::new());
        }
        let fields: Vec<(String, Ty)> = payload
            .iter()
            .enumerate()
            .map(|(index, ty)| (format!("value{index}"), ty.clone()))
            .collect();
        let (layout, fields) = self.layout_fields(&fields);
        if payload.len() == 1 {
            // A one-field payload is accessed through its type directly, named
            // after the variant, not through a nested `value0` field.
            let ctype = self.ctx.type_name_no_register(&payload[0]);
            return (layout, vec![(field(variant), ctype, 0)]);
        }
        (layout, fields)
    }

    #[allow(clippy::type_complexity)]
    fn layout_enum(
        &mut self,
        variants: &[(String, Vec<Ty>)],
    ) -> (Layout, Vec<(String, Vec<(String, String, u64)>)>) {
        let mut variant_fields = Vec::new();
        if variants.iter().all(|(_, payload)| payload.is_empty()) {
            for (name, _) in variants {
                variant_fields.push((name.clone(), Vec::new()));
            }
            return (Layout { size: 1, align: 1 }, variant_fields);
        }
        let mut union_align = 1u64;
        let mut union_size = 0u64;
        let mut payload_layouts = Vec::new();
        for (name, payload) in variants {
            if payload.is_empty() {
                variant_fields.push((name.clone(), Vec::new()));
                payload_layouts.push((name.clone(), Layout { size: 0, align: 1 }));
                continue;
            }
            let (layout, fields) = self.layout_payload_types(name, payload);
            union_align = union_align.max(layout.align);
            union_size = union_size.max(layout.size);
            payload_layouts.push((name.clone(), layout));
            variant_fields.push((name.clone(), fields));
        }
        let union_size = align_up(union_size, union_align);
        let union_offset = align_up(1, union_align);
        let align = union_align.max(1);
        let size = align_up(union_offset + union_size, align);
        let _ = payload_layouts;
        (Layout { size, align }, variant_fields)
    }
}

fn build_layout(ctx: &Ctx, reach: &Reach) -> String {
    use std::fmt::Write as _;

    let mut lc = LayoutCtx::new(ctx);
    let mut entries: BTreeMap<String, String> = BTreeMap::new();

    let ordered = ctx.ordered_nodes();
    for node in ordered {
        if !reach.nodes.contains(&ctx.mangle(&node.ty)) {
            continue;
        }
        let name = node.name.clone();
        let mut fields_json = String::from("[]");
        let mut variants_json = String::from("[]");
        let (layout, kind) = match &node.kind {
            NodeKind::Struct { fields } => {
                let (layout, fields) = lc.layout_fields(fields);
                let mut items = Vec::new();
                for (fname, ftype, offset) in &fields {
                    items.push(format!(
                        "{{\"name\": {}, \"type\": {}, \"offset\": {offset}}}",
                        json_string(fname),
                        json_string(ftype)
                    ));
                }
                fields_json = format!("[{}]", items.join(", "));
                (layout, "struct")
            }
            NodeKind::Enum { variants } => {
                let (layout, variant_fields) = lc.layout_enum(variants);
                let mut items = Vec::new();
                let union_offset = if variants.iter().all(|(_, p)| p.is_empty()) {
                    0
                } else {
                    // Recompute union offset from tag + alignment.
                    let mut union_align = 1u64;
                    for (variant_name, payload) in variants {
                        if !payload.is_empty() {
                            let l = lc.layout_payload_types(variant_name, payload).0;
                            union_align = union_align.max(l.align);
                        }
                    }
                    align_up(1, union_align)
                };
                for (index, (vname, vfields)) in variant_fields.iter().enumerate() {
                    let mut payload_parts = Vec::new();
                    for (fname, ftype, offset) in vfields {
                        payload_parts.push(format!(
                            "{{\"name\": {}, \"type\": {}, \"offset\": {}}}",
                            json_string(fname),
                            json_string(ftype),
                            union_offset + *offset
                        ));
                    }
                    let payload = if payload_parts.is_empty() {
                        String::new()
                    } else {
                        format!(", \"payload\": [{}]", payload_parts.join(", "))
                    };
                    items.push(format!(
                        "{{\"name\": {}, \"tag\": {index}{payload}}}",
                        json_string(vname)
                    ));
                }
                variants_json = format!("[{}]", items.join(", "));
                fields_json =
                    "[{\"name\": \"tag\", \"type\": \"uint8_t\", \"offset\": 0}]".to_string();
                (layout, "enum")
            }
            NodeKind::Option(inner) => {
                if matches!(ctx.resolve(inner), Ty::Unit) {
                    fields_json =
                        "[{\"name\": \"tag\", \"type\": \"uint8_t\", \"offset\": 0}]".to_string();
                    (Layout { size: 1, align: 1 }, "option")
                } else {
                    let inner_layout = lc.layout_ty(inner);
                    let value_offset = align_up(8, inner_layout.align);
                    let size =
                        align_up(value_offset + inner_layout.size, inner_layout.align.max(1));
                    let align = inner_layout.align.max(1);
                    let ctype = ctx.type_name_no_register(inner);
                    fields_json = format!(
                        "[{{\"name\": \"tag\", \"type\": \"uint8_t\", \"offset\": 0}}, {{\"name\": \"value\", \"type\": {}, \"offset\": {value_offset}}}]",
                        json_string(&ctype)
                    );
                    (Layout { size, align }, "option")
                }
            }
            NodeKind::Result(ok, err) => {
                let ok_unit = matches!(ctx.resolve(ok), Ty::Unit);
                let err_unit = matches!(ctx.resolve(err), Ty::Unit);
                let ok_layout = if ok_unit {
                    Layout { size: 0, align: 1 }
                } else {
                    lc.layout_ty(ok)
                };
                let err_layout = if err_unit {
                    Layout { size: 0, align: 1 }
                } else {
                    lc.layout_ty(err)
                };
                let ok_offset = align_up(1, ok_layout.align);
                let end_ok = ok_offset + ok_layout.size;
                let err_offset = align_up(end_ok, err_layout.align);
                let end = if err_unit {
                    end_ok
                } else {
                    err_offset + err_layout.size
                };
                let align = if ok_unit && err_unit {
                    1
                } else if ok_unit {
                    err_layout.align
                } else if err_unit {
                    ok_layout.align
                } else {
                    ok_layout.align.max(err_layout.align)
                }
                .max(1);
                let size = align_up(end, align);
                let mut fields =
                    vec!["{\"name\": \"tag\", \"type\": \"uint8_t\", \"offset\": 0}".to_string()];
                if !ok_unit {
                    let ok_c = ctx.type_name_no_register(ok);
                    fields.push(format!(
                        "{{\"name\": \"ok\", \"type\": {}, \"offset\": {ok_offset}}}",
                        json_string(&ok_c)
                    ));
                }
                if !err_unit {
                    let err_c = ctx.type_name_no_register(err);
                    fields.push(format!(
                        "{{\"name\": \"err\", \"type\": {}, \"offset\": {err_offset}}}",
                        json_string(&err_c)
                    ));
                }
                fields_json = format!("[{}]", fields.join(", "));
                (Layout { size, align }, "result")
            }
            NodeKind::Array { elem, dims } => {
                let count = dims.first().copied().unwrap_or(0);
                let inner_ty = if dims.len() > 1 {
                    Ty::Array(Box::new(elem.clone()), dims[1..].to_vec())
                } else {
                    elem.clone()
                };
                let inner_layout = lc.layout_ty(&inner_ty);
                let size = inner_layout.size * count;
                let align = inner_layout.align;
                let ctype = ctx.type_name_no_register(&inner_ty);
                fields_json = format!(
                    "[{{\"name\": \"v\", \"type\": {}, \"offset\": 0, \"count\": {count}}}]",
                    json_string(&ctype)
                );
                (Layout { size, align }, "array")
            }
            NodeKind::FnPtr { params, ret } => {
                let _ = (params, ret);
                (Layout { size: 8, align: 8 }, "fnptr")
            }
            NodeKind::Closure { .. } => (Layout { size: 16, align: 8 }, "closure"),
        };
        let mut body = String::new();
        let _ = writeln!(body, "    {{");
        let _ = writeln!(body, "      \"name\": {},", json_string(&name));
        let _ = writeln!(body, "      \"kind\": {},", json_string(kind));
        let _ = writeln!(body, "      \"size\": {},", layout.size);
        let _ = writeln!(body, "      \"align\": {},", layout.align);
        let _ = writeln!(body, "      \"fields\": {},", fields_json);
        let _ = writeln!(body, "      \"variants\": {}", variants_json);
        let _ = write!(body, "    }}");
        entries.insert(name, body);
    }

    // Handles.
    for module in &ctx.program.modules {
        let package = package_of(ctx.program, module.id);
        for handle in &module.handles {
            if reach.handles.contains(&(module.id, handle.name.clone())) {
                let name = ctx.named_base(&package, &handle.name, true);
                let body = format!(
                    "    {{\n      \"name\": {},\n      \"kind\": \"handle\",\n      \"size\": 8,\n      \"align\": 8,\n      \"fields\": [],\n      \"variants\": []\n    }}",
                    json_string(&name)
                );
                entries.insert(name, body);
            }
        }
    }

    // Built-in enums.
    let builtin_enums = [
        (
            reach.base.num_error,
            "lt_num_error",
            "NumError",
            &[
                "DivisionByZero",
                "Overflow",
                "ScaleOverflow",
                "NonTerminating",
            ][..],
        ),
        (
            reach.base.rounding,
            "lt_rounding",
            "Rounding",
            &["HalfEven", "HalfUp", "Trunc", "Floor", "Ceil"][..],
        ),
        (
            reach.base.ordering,
            "lt_ordering",
            "Ordering",
            &["Less", "Equal", "Greater"][..],
        ),
    ];
    for (used, cname, source, variants) in builtin_enums {
        if !used {
            continue;
        }
        let _ = source;
        let mut items = Vec::new();
        for (index, variant) in variants.iter().enumerate() {
            items.push(format!(
                "{{\"name\": {}, \"tag\": {index}}}",
                json_string(variant)
            ));
        }
        let body = format!(
            "    {{\n      \"name\": {},\n      \"kind\": \"enum\",\n      \"size\": 4,\n      \"align\": 4,\n      \"fields\": [],\n      \"variants\": [{}]\n    }}",
            json_string(cname),
            items.join(", ")
        );
        entries.insert(cname.to_string(), body);
    }

    // Reachable decimal fixed types.
    for (scale, width) in &reach.base.decimal_fixed {
        let name = format!("lt_decimal_{scale}_{width}");
        let is_i128 = width == "i128";
        let (size, align, coef) = if is_i128 {
            (16, 8, "lt_i128")
        } else {
            (8, 8, "int64_t")
        };
        let body = format!(
            "    {{\n      \"name\": {},\n      \"kind\": \"decimal\",\n      \"size\": {size},\n      \"align\": {align},\n      \"fields\": [{{\"name\": \"coef\", \"type\": {}, \"offset\": 0}}],\n      \"variants\": []\n    }}",
            json_string(&name),
            json_string(coef)
        );
        entries.insert(name, body);
    }

    let mut out = String::new();
    out.push_str("{\n");
    out.push_str("  \"abi_version\": 1,\n");
    out.push_str("  \"assumption\": \"LP64: 64-bit pointers and size_t, 32-bit int/enum, max alignment 8\",\n");
    out.push_str("  \"types\": [\n");
    let bodies: Vec<String> = entries.into_values().collect();
    for (index, body) in bodies.iter().enumerate() {
        out.push_str(body);
        if index + 1 != bodies.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("  ]\n}\n");
    out
}

fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
