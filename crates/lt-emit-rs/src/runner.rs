//! Standalone Rust runner generation for `lt call --target rs`.

use std::collections::HashMap;

use lt_hir::types::substitute;
use lt_hir::{DecimalWidth, Ty, TypeName};
use lt_ir::{IrEnum, IrModule, IrProgram, IrStruct, RunnerTarget};

use crate::{ident, package_name, type_ident, EmittedFile};

pub const RUNNER_PATH: &str = "examples/lt_runner.rs";

fn q(value: &str) -> String {
    format!("{value:?}")
}

fn generic_subst(
    generics: &[String],
    args: &[Ty],
    name: &TypeName,
) -> Result<HashMap<String, Ty>, String> {
    if generics.len() != args.len() {
        return Err(format!(
            "type `{name}` expects {} type argument(s), got {}",
            generics.len(),
            args.len()
        ));
    }
    let mut subst = HashMap::new();
    for (generic, arg) in generics.iter().zip(args.iter()) {
        subst.insert(generic.clone(), arg.clone());
    }
    Ok(subst)
}

fn encodes_null(ty: &Ty) -> bool {
    matches!(ty, Ty::Option(_) | Ty::Unit)
}

pub fn emit_runner(
    program: &IrProgram,
    module: usize,
    target: RunnerTarget,
) -> Result<EmittedFile, String> {
    let module_ref = program
        .modules
        .iter()
        .find(|candidate| candidate.id == module)
        .or_else(|| program.modules.get(module))
        .ok_or_else(|| format!("module index {module} is out of range"))?;

    let package_ident = package_name(module_ref);
    let (params, ret_ty, call_expr) = match target {
        RunnerTarget::Function(index) => {
            let function = module_ref.functions.get(index).ok_or_else(|| {
                format!(
                    "function index {index} is out of range in module `{}`",
                    module_ref.name
                )
            })?;
            if !function.generics.is_empty() {
                return Err(format!(
                    "cannot call generic function `{}`: generic functions are not supported by `lt call`",
                    function.name
                ));
            }
            let params: Vec<(String, Ty)> = function
                .params
                .iter()
                .map(|param| (param.name.clone(), param.ty.clone()))
                .collect();
            let symbol = ident(&function.name);
            let args: Vec<String> = params
                .iter()
                .enumerate()
                .map(|(index, _)| format!("__arg{index}"))
                .collect();
            let call = format!(
                "lingua_tungga_out::{package_ident}::{symbol}({})",
                args.join(", ")
            );
            (params, function.ret.clone(), call)
        }
        RunnerTarget::Binding(index) => {
            let binding = module_ref.bindings.get(index).ok_or_else(|| {
                format!(
                    "binding index {index} is out of range in module `{}`",
                    module_ref.name
                )
            })?;
            let symbol = format!("bind_{}", ident(&binding.name));
            let call = format!("lingua_tungga_out::{package_ident}::{symbol}()");
            (Vec::new(), binding.ty.clone(), call)
        }
    };

    let mut codegen = RunnerCodegen {
        program,
        dec_ids: HashMap::new(),
        dec_defs: Vec::new(),
        enc_ids: HashMap::new(),
        enc_defs: Vec::new(),
    };

    let mut visiting = HashMap::new();
    for (_, ty) in &params {
        codegen.ensure_supported(ty, &mut visiting)?;
    }
    codegen.ensure_supported(&ret_ty, &mut visiting)?;

    let mut param_refs = Vec::new();
    for (name, ty) in &params {
        param_refs.push((name.clone(), codegen.dec_ref(ty)?));
    }
    let ret_ref = codegen.enc_ref(&ret_ty)?;

    let param_names: Vec<String> = params.iter().map(|(name, _)| q(name)).collect();
    let mut run_body = String::new();
    run_body.push_str("    let mut __raw = String::new();\n");
    run_body.push_str("    std::io::Read::read_to_string(&mut std::io::stdin(), &mut __raw)\n");
    run_body
        .push_str("        .map_err(|__error| format!(\"cannot read stdin: {}\", __error))?;\n");
    run_body.push_str("    let __root = __j_parse(&__raw)?;\n");
    run_body.push_str(&format!(
        "    __j_args(&__root, \"$\", &[{}])?;\n",
        param_names.join(", ")
    ));
    for (index, (name, dec_fn)) in param_refs.iter().enumerate() {
        run_body.push_str(&format!(
            "    let __value{index} = __j_obj_field(&__root, {}, \"$\")?;\n",
            q(name)
        ));
        run_body.push_str(&format!(
            "    let __arg{index} = {}(__value{index}, &format!(\"{{}}.{{}}\", \"$\", {}))?;\n",
            dec_fn,
            q(name)
        ));
    }
    run_body.push_str(&format!("    let __result = {call_expr};\n"));
    run_body.push_str(&format!("    let __out = {ret_ref}(&__result, \"$\")?;\n"));
    run_body.push_str("    println!(\"{}\", __j_write(&__out));\n");
    run_body.push_str("    Ok(())\n");

    let mut contents = String::new();
    contents.push_str("// Generated by Lingua Tungga. Do not edit by hand.\n");
    contents.push_str("#![allow(dead_code, non_camel_case_types, non_snake_case, unused_mut, unused_variables, unused_imports, unused_parens, unreachable_patterns, unused_assignments, non_shorthand_field_patterns, clippy::all)]\n\n");
    contents.push_str(RUNNER_PRELUDE);
    contents.push('\n');
    for def in &codegen.dec_defs {
        contents.push_str(def);
        contents.push('\n');
    }
    for def in &codegen.enc_defs {
        contents.push_str(def);
        contents.push('\n');
    }
    contents.push_str("fn __run() -> Result<(), String> {\n");
    contents.push_str(&run_body);
    contents.push_str("}\n\n");
    contents.push_str("fn main() {\n");
    contents.push_str("    if let Err(__error) = __run() {\n");
    contents.push_str("        eprintln!(\"lt: {}\", __error);\n");
    contents.push_str("        std::process::exit(1);\n");
    contents.push_str("    }\n");
    contents.push_str("}\n");

    Ok(EmittedFile {
        path: std::path::PathBuf::from(RUNNER_PATH),
        contents,
    })
}

struct RunnerCodegen<'a> {
    program: &'a IrProgram,
    dec_ids: HashMap<String, usize>,
    dec_defs: Vec<String>,
    enc_ids: HashMap<String, usize>,
    enc_defs: Vec<String>,
}

impl<'a> RunnerCodegen<'a> {
    fn module(&self, id: usize) -> Result<&'a IrModule, String> {
        self.program
            .modules
            .iter()
            .find(|module| module.id == id)
            .or_else(|| self.program.modules.get(id))
            .ok_or_else(|| format!("cannot resolve module index {id} in program IR"))
    }

    fn is_prelude_pair(&self, name: &TypeName) -> bool {
        name.name == "Pair"
            && self
                .program
                .modules
                .iter()
                .find(|module| module.id == name.module)
                .is_some_and(|module| module.is_prelude)
    }

    fn is_prelude_runtime_enum(&self, name: &TypeName) -> bool {
        self.program
            .modules
            .iter()
            .find(|module| module.id == name.module)
            .is_some_and(|module| module.is_prelude)
            && matches!(name.name.as_str(), "NumError" | "Rounding")
    }

    fn lookup_struct(
        &self,
        name: &TypeName,
        args: &[Ty],
    ) -> Result<(&'a IrStruct, HashMap<String, Ty>), String> {
        let module = self.module(name.module)?;
        let decl = module
            .structs
            .iter()
            .find(|decl| decl.name == name.name)
            .ok_or_else(|| format!("cannot resolve struct type `{name}` in program IR"))?;
        let subst = generic_subst(&decl.generics, args, name)?;
        Ok((decl, subst))
    }

    fn lookup_enum(
        &self,
        name: &TypeName,
        args: &[Ty],
    ) -> Result<(&'a IrEnum, HashMap<String, Ty>), String> {
        let module = self.module(name.module)?;
        let decl = module
            .enums
            .iter()
            .find(|decl| decl.name == name.name)
            .ok_or_else(|| format!("cannot resolve enum type `{name}` in program IR"))?;
        let subst = generic_subst(&decl.generics, args, name)?;
        Ok((decl, subst))
    }

    fn ensure_supported(
        &self,
        ty: &Ty,
        visiting: &mut HashMap<(usize, String), Vec<Ty>>,
    ) -> Result<(), String> {
        match ty {
            Ty::Fn(..) | Ty::FnPtr(..) => Err(format!(
                "function value type `{ty}` is not compatible with `lt call`"
            )),
            Ty::Handle(name) => Err(format!(
                "handle type `handle({})` is not compatible with `lt call`",
                name.name
            )),
            Ty::Generic(name) => Err(format!(
                "unresolved generic type parameter `{name}` is not compatible with `lt call`"
            )),
            Ty::Var(_) | Ty::Error => Err(format!("type `{ty}` is not representable by `lt call`")),
            Ty::List(inner)
            | Ty::Set(inner)
            | Ty::Option(inner)
            | Ty::Dict(inner)
            | Ty::Array(inner, _) => self.ensure_supported(inner, visiting),
            Ty::Map(key, value) | Ty::Result(key, value) => {
                self.ensure_supported(key, visiting)?;
                self.ensure_supported(value, visiting)
            }
            Ty::Named(name, args) => {
                if self.is_prelude_pair(name) {
                    if args.len() != 2 {
                        return Err(format!("Pair expects 2 type arguments, got {}", args.len()));
                    }
                    for arg in args {
                        self.ensure_supported(arg, visiting)?;
                    }
                    return Ok(());
                }
                if self.is_prelude_runtime_enum(name) {
                    return Ok(());
                }
                let key = (name.module, name.name.clone());
                if let Some(previous) = visiting.get(&key) {
                    if previous == args {
                        return Ok(());
                    }
                    return Err(format!(
                        "recursive type `{name}` with changing type arguments is not compatible with `lt call`"
                    ));
                }
                visiting.insert(key.clone(), args.to_vec());
                let result = if let Ok((decl, subst)) = self.lookup_struct(name, args) {
                    let mut outcome = Ok(());
                    for field in &decl.fields {
                        let field_ty = substitute(&field.ty, &subst);
                        if let Err(error) = self.ensure_supported(&field_ty, visiting) {
                            outcome = Err(error);
                            break;
                        }
                    }
                    outcome
                } else if let Ok((decl, subst)) = self.lookup_enum(name, args) {
                    let mut outcome = Ok(());
                    'variants: for variant in &decl.variants {
                        for payload in &variant.payload {
                            let payload_ty = substitute(payload, &subst);
                            if let Err(error) = self.ensure_supported(&payload_ty, visiting) {
                                outcome = Err(error);
                                break 'variants;
                            }
                        }
                    }
                    outcome
                } else {
                    Err(format!("cannot resolve named type `{name}` in program IR"))
                };
                visiting.remove(&key);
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
            | Ty::Unit => Ok(()),
        }
    }

    fn module_path(&self, module_id: usize) -> Result<String, String> {
        let module = self.module(module_id)?;
        Ok(format!("lingua_tungga_out::{}", package_name(module)))
    }

    fn named_base_path(&self, name: &TypeName) -> Result<String, String> {
        if self.is_prelude_runtime_enum(name) {
            return Ok(format!("lingua_tungga_out::lt::{}", type_ident(&name.name)));
        }
        Ok(format!(
            "{}::{}",
            self.module_path(name.module)?,
            type_ident(&name.name)
        ))
    }

    fn ty_spelling(&self, ty: &Ty) -> Result<String, String> {
        match ty {
            Ty::Unit => Ok("()".to_string()),
            Ty::Bool => Ok("bool".to_string()),
            Ty::Int => Ok("i64".to_string()),
            Ty::Fixed(kind) => Ok(kind.name().to_lowercase()),
            Ty::Decimal => Ok("lingua_tungga_out::lt::DecimalDynamic".to_string()),
            Ty::DecimalFixed { scale, width } => {
                let storage = match width {
                    DecimalWidth::I64 => "i64",
                    DecimalWidth::I128 => "i128",
                };
                Ok(format!(
                    "lingua_tungga_out::lt::Decimal<{scale}, {storage}>"
                ))
            }
            Ty::JsonNumber => Ok("lingua_tungga_out::lt::JsonNumber".to_string()),
            Ty::Str => Ok("std::string::String".to_string()),
            Ty::Text(lt_hir::TextType::Ascii) => Ok("lingua_tungga_out::lt::Ascii".to_string()),
            Ty::Text(lt_hir::TextType::Utf8) => Ok("lingua_tungga_out::lt::Utf8".to_string()),
            Ty::Text(lt_hir::TextType::Utf16) => Ok("lingua_tungga_out::lt::Utf16".to_string()),
            Ty::Text(lt_hir::TextType::Utf32) => Ok("lingua_tungga_out::lt::Utf32".to_string()),
            Ty::Bytes => Ok("lingua_tungga_out::lt::Bytes".to_string()),
            Ty::List(inner) => Ok(format!("std::vec::Vec<{}>", self.ty_spelling(inner)?)),
            Ty::Map(key, value) => Ok(format!(
                "std::collections::BTreeMap<{}, {}>",
                self.ty_spelling(key)?,
                self.ty_spelling(value)?
            )),
            Ty::Set(inner) => Ok(format!(
                "std::collections::BTreeSet<{}>",
                self.ty_spelling(inner)?
            )),
            Ty::Dict(value) => Ok(format!(
                "lingua_tungga_out::lt::LtDict<{}>",
                self.ty_spelling(value)?
            )),
            Ty::Array(inner, dims) => {
                let mut text = self.ty_spelling(inner)?;
                for dim in dims.iter().rev() {
                    text = format!("[{text}; {dim}]");
                }
                Ok(text)
            }
            Ty::Option(inner) => Ok(format!("std::option::Option<{}>", self.ty_spelling(inner)?)),
            Ty::Result(ok, err) => Ok(format!(
                "std::result::Result<{}, {}>",
                self.ty_spelling(ok)?,
                self.ty_spelling(err)?
            )),
            Ty::Named(name, args) => {
                let base = self.named_base_path(name)?;
                if args.is_empty() {
                    Ok(base)
                } else {
                    let rendered: Vec<String> = args
                        .iter()
                        .map(|arg| self.ty_spelling(arg))
                        .collect::<Result<_, _>>()?;
                    Ok(format!("{base}<{}>", rendered.join(", ")))
                }
            }
            Ty::Fn(..) | Ty::FnPtr(..) => Err(format!(
                "function value type `{ty}` is not compatible with `lt call`"
            )),
            Ty::Handle(name) => Err(format!(
                "handle type `handle({})` is not compatible with `lt call`",
                name.name
            )),
            Ty::Generic(name) => Err(format!(
                "unresolved generic type parameter `{name}` is not compatible with `lt call`"
            )),
            Ty::Var(_) | Ty::Error => Err(format!("type `{ty}` is not representable by `lt call`")),
        }
    }

    fn dec_ref(&mut self, ty: &Ty) -> Result<String, String> {
        let key = format!("{ty:?}");
        if let Some(id) = self.dec_ids.get(&key) {
            return Ok(format!("__ldec{id}"));
        }
        let id = self.dec_defs.len();
        self.dec_ids.insert(key, id);
        self.dec_defs.push(String::new());
        let ty_rs = self.ty_spelling(ty)?;
        let body = self.build_dec(ty)?;
        self.dec_defs[id] =
            format!("fn __ldec{id}(v: &__JVal, p: &str) -> Result<{ty_rs}, String> {{\n{body}}}\n");
        Ok(format!("__ldec{id}"))
    }

    fn enc_ref(&mut self, ty: &Ty) -> Result<String, String> {
        let key = format!("{ty:?}");
        if let Some(id) = self.enc_ids.get(&key) {
            return Ok(format!("__lenc{id}"));
        }
        let id = self.enc_defs.len();
        self.enc_ids.insert(key, id);
        self.enc_defs.push(String::new());
        let ty_rs = self.ty_spelling(ty)?;
        let body = self.build_enc(ty)?;
        self.enc_defs[id] =
            format!("fn __lenc{id}(v: &{ty_rs}, p: &str) -> Result<__JVal, String> {{\n{body}}}\n");
        Ok(format!("__lenc{id}"))
    }

    fn build_dec(&mut self, ty: &Ty) -> Result<String, String> {
        let mut lines: Vec<String> = Vec::new();
        match ty {
            Ty::Unit => {
                lines.push("    if !matches!(v, __JVal::Null) {".into());
                lines
                    .push("        return Err(format!(\"{}: expected null for Unit\", p));".into());
                lines.push("    }".into());
                lines.push("    Ok(())".into());
            }
            Ty::Bool => {
                lines.push("    match v {".into());
                lines.push("        __JVal::Bool(__value) => Ok(*__value),".into());
                lines.push("        _ => Err(format!(\"{}: expected boolean\", p)),".into());
                lines.push("    }".into());
            }
            Ty::Int => {
                lines.push("    Ok(__j_dec_i64(v, p)?)".into());
            }
            Ty::Fixed(kind) => {
                let rust_ty = kind.name().to_lowercase();
                if kind.signed() {
                    lines.push(format!(
                        "    Ok(__j_dec_i128(v, p, {}, {})? as {rust_ty})",
                        kind.bits(),
                        q(kind.name())
                    ));
                } else {
                    lines.push(format!(
                        "    Ok(__j_dec_u128(v, p, {}, {})? as {rust_ty})",
                        kind.bits(),
                        q(kind.name())
                    ));
                }
            }
            Ty::Decimal => {
                lines.push("    let __text = __j_text_number(v, p)?;".into());
                lines.push("    match lingua_tungga_out::lt::decimal_parse_raw(&__text) {".into());
                lines.push("        Some(__value) => Ok(__value),".into());
                lines.push(
                    "        None => Err(format!(\"{}: invalid decimal `{}`\", p, __text)),".into(),
                );
                lines.push("    }".into());
            }
            Ty::DecimalFixed { scale, width } => {
                let bits = width.bits();
                let storage = match width {
                    DecimalWidth::I64 => "i64",
                    DecimalWidth::I128 => "i128",
                };
                let value_expr = match width {
                    DecimalWidth::I64 => "__coef as i64",
                    DecimalWidth::I128 => "__coef",
                };
                lines.push("    let __text = __j_text_number(v, p)?;".into());
                lines.push(format!(
                    "    match lingua_tungga_out::lt::decimal_fixed_parse(&__text, {scale}, {bits}) {{"
                ));
                lines.push(format!(
                    "        Some(__coef) => Ok(lingua_tungga_out::lt::Decimal::<{scale}, {storage}>::new({value_expr})),"
                ));
                lines.push(format!(
                    "        None => Err(format!(\"{{}}: invalid decimal for `Decimal<{scale}, {}>`\", p)),",
                    width.name()
                ));
                lines.push("    }".into());
            }
            Ty::JsonNumber => {
                lines.push("    let __text = __j_text_number(v, p)?;".into());
                lines.push("    if !lingua_tungga_out::lt::json_number_valid(&__text) {".into());
                lines.push("        return Err(format!(\"{}: invalid JsonNumber\", p));".into());
                lines.push("    }".into());
                lines.push("    Ok(lingua_tungga_out::lt::JsonNumber(__text))".into());
            }
            Ty::Str => {
                lines.push("    Ok(__j_str(v, p)?.to_string())".into());
            }
            Ty::Text(kind) => match kind {
                lt_hir::TextType::Ascii => {
                    lines.push("    let __text = __j_str(v, p)?;".into());
                    lines.push("    if !__text.is_ascii() {".into());
                    lines.push(
                        "        return Err(format!(\"{}: string is not valid ASCII\", p));".into(),
                    );
                    lines.push("    }".into());
                    lines.push("    Ok(lingua_tungga_out::lt::Ascii(__text.to_string()))".into());
                }
                lt_hir::TextType::Utf8 => {
                    lines.push(
                        "    Ok(lingua_tungga_out::lt::Utf8(__j_str(v, p)?.to_string()))".into(),
                    );
                }
                lt_hir::TextType::Utf16 => {
                    lines.push("    let __text = __j_str(v, p)?;".into());
                    lines.push(
                        "    Ok(lingua_tungga_out::lt::Utf16(__j_utf16_encode(__text)))".into(),
                    );
                }
                lt_hir::TextType::Utf32 => {
                    lines.push("    let __text = __j_str(v, p)?;".into());
                    lines.push(
                        "    Ok(lingua_tungga_out::lt::Utf32(__text.chars().collect()))".into(),
                    );
                }
            },
            Ty::Bytes => {
                lines.push("    let __items = __j_arr(v, p)?;".into());
                lines
                    .push("    let mut __out: Vec<u8> = Vec::with_capacity(__items.len());".into());
                lines.push("    for (__i, __item) in __items.iter().enumerate() {".into());
                lines.push(
                    "        __out.push(__j_dec_byte(__item, &format!(\"{}[{}]\", p, __i))?);"
                        .into(),
                );
                lines.push("    }".into());
                lines.push("    Ok(lingua_tungga_out::lt::Bytes(__out))".into());
            }
            Ty::List(inner) => {
                let inner_fn = self.dec_ref(inner)?;
                lines.push("    let __items = __j_arr(v, p)?;".into());
                lines.push("    let mut __out = Vec::with_capacity(__items.len());".into());
                lines.push("    for (__i, __item) in __items.iter().enumerate() {".into());
                lines.push(format!(
                    "        __out.push({inner_fn}(__item, &format!(\"{{}}[{{}}]\", p, __i))?);"
                ));
                lines.push("    }".into());
                lines.push("    Ok(__out)".into());
            }
            Ty::Array(inner, dims) => {
                if dims.is_empty() {
                    let inner_fn = self.dec_ref(inner)?;
                    lines.push(format!("    {inner_fn}(v, p)"));
                } else {
                    let first_dim = dims[0];
                    let row_ty = if dims.len() == 1 {
                        inner.as_ref().clone()
                    } else {
                        Ty::Array(inner.clone(), dims[1..].to_vec())
                    };
                    let row_fn = self.dec_ref(&row_ty)?;
                    let row_ty_rs = self.ty_spelling(&row_ty)?;
                    let full_ty_rs = self.ty_spelling(ty)?;
                    lines.push("    let __items = __j_arr(v, p)?;".into());
                    lines.push(format!("    if __items.len() != {first_dim} {{"));
                    lines.push(format!(
                        "        return Err(format!(\"{{}}: expected array of length {first_dim}, got {{}}\", p, __items.len()));"
                    ));
                    lines.push("    }".into());
                    lines.push(format!(
                        "    let mut __out: Vec<{row_ty_rs}> = Vec::with_capacity(__items.len());"
                    ));
                    lines.push("    for (__i, __item) in __items.iter().enumerate() {".into());
                    lines.push(format!(
                        "        __out.push({row_fn}(__item, &format!(\"{{}}[{{}}]\", p, __i))?);"
                    ));
                    lines.push("    }".into());
                    lines.push(format!(
                        "    let __arr: {full_ty_rs} = match __out.try_into() {{"
                    ));
                    lines.push("        Ok(__arr) => __arr,".into());
                    lines.push(format!(
                        "        Err(_) => return Err(format!(\"{{}}: expected array of length {first_dim}\", p)),"
                    ));
                    lines.push("    };".into());
                    lines.push("    Ok(__arr)".into());
                }
            }
            Ty::Set(inner) => {
                let inner_fn = self.dec_ref(inner)?;
                lines.push("    let __items = __j_arr(v, p)?;".into());
                lines.push("    let mut __out = std::collections::BTreeSet::new();".into());
                lines.push("    for (__i, __item) in __items.iter().enumerate() {".into());
                lines.push(format!(
                    "        __out.insert({inner_fn}(__item, &format!(\"{{}}[{{}}]\", p, __i))?);"
                ));
                lines.push("    }".into());
                lines.push("    Ok(__out)".into());
            }
            Ty::Map(key_ty, value_ty) => {
                let key_fn = self.dec_ref(key_ty)?;
                let value_fn = self.dec_ref(value_ty)?;
                lines.push("    let __entries = __j_arr(v, p)?;".into());
                lines.push("    let mut __out = std::collections::BTreeMap::new();".into());
                lines.push("    for (__i, __entry) in __entries.iter().enumerate() {".into());
                lines.push("        let __entry_path = format!(\"{}[{}]\", p, __i);".into());
                lines.push("        let __pair = __j_arr(__entry, &__entry_path)?;".into());
                lines.push("        if __pair.len() != 2 {".into());
                lines.push(
                    "            return Err(format!(\"{}: map entry must be a 2-element array\", __entry_path));"
                        .into(),
                );
                lines.push("        }".into());
                lines.push(format!(
                    "        let __key = {key_fn}(&__pair[0], &format!(\"{{}}[0]\", __entry_path))?;"
                ));
                lines.push(format!(
                    "        let __value = {value_fn}(&__pair[1], &format!(\"{{}}[1]\", __entry_path))?;"
                ));
                lines.push("        __out.insert(__key, __value);".into());
                lines.push("    }".into());
                lines.push("    Ok(__out)".into());
            }
            Ty::Dict(value_ty) => {
                let value_fn = self.dec_ref(value_ty)?;
                lines.push("    let __entries = __j_obj_entries(v, p)?;".into());
                lines.push("    let mut __out = lingua_tungga_out::lt::LtDict::new();".into());
                lines.push("    for (__key, __value) in __entries.iter() {".into());
                lines.push("        let __value_path = format!(\"{}.{}\", p, __key);".into());
                lines.push(format!(
                    "        __out = __out.insert(lingua_tungga_out::lt::Utf8(__key.clone()), {value_fn}(__value, &__value_path)?);"
                ));
                lines.push("    }".into());
                lines.push("    Ok(__out)".into());
            }
            Ty::Option(inner) => {
                let inner_fn = self.dec_ref(inner)?;
                lines.push("    if matches!(v, __JVal::Null) {".into());
                lines.push("        return Ok(None);".into());
                lines.push("    }".into());
                if encodes_null(inner) {
                    let inner_rs = self.ty_spelling(inner)?;
                    lines.push("    let __obj = __j_obj(v, p)?;".into());
                    lines.push("    if __obj.len() != 1 || __obj[0].0 != \"some\" {".into());
                    lines.push(format!(
                        "        return Err(format!(\"{{}}: Option<{inner_rs}> Some value must be encoded as an object with key `some`\", p));"
                    ));
                    lines.push("    }".into());
                    lines.push(format!(
                        "    let __inner = {inner_fn}(&__obj[0].1, &format!(\"{{}}.some\", p))?;"
                    ));
                    lines.push("    Ok(Some(__inner))".into());
                } else {
                    lines.push(format!("    let __inner = {inner_fn}(v, p)?;"));
                    lines.push("    Ok(Some(__inner))".into());
                }
            }
            Ty::Result(ok_ty, err_ty) => {
                let ok_fn = self.dec_ref(ok_ty)?;
                let err_fn = self.dec_ref(err_ty)?;
                lines.push("    let __obj = __j_obj(v, p)?;".into());
                lines.push("    if __obj.len() != 1 {".into());
                lines.push(
                    "        return Err(format!(\"{}: Result must be encoded as `{{\\\"ok\\\": value}}` or `{{\\\"err\\\": value}}`\", p));"
                        .into(),
                );
                lines.push("    }".into());
                lines.push("    let __key = __obj[0].0.as_str();".into());
                lines.push("    let __payload = &__obj[0].1;".into());
                lines.push("    match __key {".into());
                lines.push("        \"ok\" => {".into());
                lines.push(format!(
                    "            let __ok = {ok_fn}(__payload, &format!(\"{{}}.ok\", p))?;"
                ));
                lines.push("            Ok(Ok(__ok))".into());
                lines.push("        }".into());
                lines.push("        \"err\" => {".into());
                lines.push(format!(
                    "            let __err = {err_fn}(__payload, &format!(\"{{}}.err\", p))?;"
                ));
                lines.push("            Ok(Err(__err))".into());
                lines.push("        }".into());
                lines.push("        __other => Err(format!(\"{}: unknown Result wrapper `{}`\", p, __other)),".into());
                lines.push("    }".into());
            }
            Ty::Named(name, args) => {
                if self.is_prelude_pair(name) {
                    if args.len() != 2 {
                        return Err(format!("Pair expects 2 type arguments, got {}", args.len()));
                    }
                    let (decl, _) = self.lookup_struct(name, args)?;
                    let first_fn = self.dec_ref(&args[0])?;
                    let second_fn = self.dec_ref(&args[1])?;
                    let type_path = self.named_base_path(name)?;
                    let field0 = decl
                        .fields
                        .first()
                        .map(|field| ident(&field.name))
                        .unwrap_or_else(|| "first".to_string());
                    let field1 = decl
                        .fields
                        .get(1)
                        .map(|field| ident(&field.name))
                        .unwrap_or_else(|| "second".to_string());
                    lines.push("    let __items = __j_arr(v, p)?;".into());
                    lines.push("    if __items.len() != 2 {".into());
                    lines.push(
                        "        return Err(format!(\"{}: Pair must be a 2-element array\", p));"
                            .into(),
                    );
                    lines.push("    }".into());
                    lines.push(format!(
                        "    let __first = {first_fn}(&__items[0], &format!(\"{{}}[0]\", p))?;"
                    ));
                    lines.push(format!(
                        "    let __second = {second_fn}(&__items[1], &format!(\"{{}}[1]\", p))?;"
                    ));
                    lines.push(format!(
                        "    Ok({type_path} {{ {field0}: __first, {field1}: __second }})"
                    ));
                } else if let Ok((decl, subst)) = self.lookup_struct(name, args) {
                    let type_path = self.named_base_path(name)?;
                    let mut specs: Vec<(String, String, String)> = Vec::new();
                    for field in &decl.fields {
                        let field_ty = substitute(&field.ty, &subst);
                        let dec_fn = self.dec_ref(&field_ty)?;
                        specs.push((field.name.clone(), ident(&field.name), dec_fn));
                    }
                    let allowed: Vec<String> =
                        specs.iter().map(|(source, _, _)| q(source)).collect();
                    lines.push(format!(
                        "    let __fields = __j_struct_fields(v, p, &[{}])?;",
                        allowed.join(", ")
                    ));
                    if specs.is_empty() {
                        lines.push(format!("    Ok({type_path} {{}})"));
                    } else {
                        let parts: Vec<String> = specs
                            .iter()
                            .enumerate()
                            .map(|(index, (source, rust_field, dec_fn))| {
                                format!(
                                    "{rust_field}: {dec_fn}(&__fields[{index}], &format!(\"{{}}.{{}}\", p, {}))?",
                                    q(source)
                                )
                            })
                            .collect();
                        lines.push(format!("    Ok({type_path} {{ {} }})", parts.join(", ")));
                    }
                } else if let Ok((decl, subst)) = self.lookup_enum(name, args) {
                    let type_path = self.named_base_path(name)?;
                    let mut variants: Vec<(String, String, Vec<String>)> = Vec::new();
                    for variant in &decl.variants {
                        let mut refs = Vec::new();
                        for payload in &variant.payload {
                            let payload_ty = substitute(payload, &subst);
                            refs.push(self.dec_ref(&payload_ty)?);
                        }
                        variants.push((variant.name.clone(), type_ident(&variant.name), refs));
                    }
                    lines.push("    match v {".into());
                    lines.push("        __JVal::Str(__variant) => {".into());
                    lines.push("            match __variant.as_str() {".into());
                    for (variant, variant_rust, refs) in &variants {
                        if refs.is_empty() {
                            lines.push(format!(
                                "                {} => Ok({type_path}::{variant_rust}),",
                                q(variant)
                            ));
                        } else {
                            lines.push(format!(
                                "                {} => Err(format!(\"{{}}: variant `{}` expects {} payload value(s)\", p)),",
                                q(variant),
                                variant,
                                refs.len()
                            ));
                        }
                    }
                    lines.push(format!(
                        "                __other => Err(format!(\"{{}}: unknown variant `{{}}` for enum `{}`\", p, __other)),",
                        decl.name
                    ));
                    lines.push("            }".into());
                    lines.push("        }".into());
                    lines.push("        __JVal::Obj(__entries) => {".into());
                    lines.push(
                        "            if __entries.len() != 1 { return Err(format!(\"{}: enum object must contain exactly one variant key\", p)); }"
                            .into(),
                    );
                    lines.push("            let __name = __entries[0].0.as_str();".into());
                    lines.push("            let __payload = &__entries[0].1;".into());
                    lines.push("            match __name {".into());
                    for (variant, variant_rust, refs) in &variants {
                        if refs.is_empty() {
                            lines.push(format!(
                                "                {} => Err(format!(\"{{}}: variant `{}` has no payload; encode it as a string\", p)),",
                                q(variant),
                                variant
                            ));
                        } else if refs.len() == 1 {
                            lines.push(format!("                {} => {{", q(variant)));
                            lines.push(format!(
                                "                    let __value0 = {}(__payload, &format!(\"{{}}.{}\", p))?;",
                                refs[0], variant
                            ));
                            lines.push(format!(
                                "                    Ok({type_path}::{variant_rust}(__value0))"
                            ));
                            lines.push("                }".into());
                        } else {
                            lines.push(format!("                {} => {{", q(variant)));
                            lines.push(format!(
                                "                    let __variant_path = format!(\"{{}}.{}\", p);",
                                variant
                            ));
                            lines.push(
                                "                    let __items = __j_arr(__payload, &__variant_path)?;"
                                    .into(),
                            );
                            lines.push(format!(
                                "                    if __items.len() != {} {{",
                                refs.len()
                            ));
                            lines.push(format!(
                                "                        return Err(format!(\"{{}}: variant `{variant}` expects {} payload values\", __variant_path));",
                                refs.len()
                            ));
                            lines.push("                    }".into());
                            for (index, dec_fn) in refs.iter().enumerate() {
                                lines.push(format!(
                                    "                    let __value{index} = {dec_fn}(&__items[{index}], &format!(\"{{}}[{index}]\", __variant_path))?;"
                                ));
                            }
                            let args_join = (0..refs.len())
                                .map(|index| format!("__value{index}"))
                                .collect::<Vec<_>>()
                                .join(", ");
                            lines.push(format!(
                                "                    Ok({type_path}::{variant_rust}({args_join}))"
                            ));
                            lines.push("                }".into());
                        }
                    }
                    lines.push(format!(
                        "                __other => Err(format!(\"{{}}: unknown variant `{{}}` for enum `{}`\", p, __other)),",
                        decl.name
                    ));
                    lines.push("            }".into());
                    lines.push("        }".into());
                    lines.push(
                        "        _ => Err(format!(\"{}: expected enum variant string or object\", p)),"
                            .into(),
                    );
                    lines.push("    }".into());
                } else {
                    return Err(format!("cannot resolve named type `{name}` in program IR"));
                }
            }
            Ty::Fn(..) | Ty::FnPtr(..) => {
                return Err(format!(
                    "function value type `{ty}` is not compatible with `lt call`"
                ));
            }
            Ty::Handle(name) => {
                return Err(format!(
                    "handle type `handle({})` is not compatible with `lt call`",
                    name.name
                ));
            }
            Ty::Generic(name) => {
                return Err(format!(
                    "unresolved generic type parameter `{name}` is not compatible with `lt call`"
                ));
            }
            Ty::Var(_) | Ty::Error => {
                return Err(format!("type `{ty}` is not representable by `lt call`"));
            }
        }
        Ok(lines.join("\n") + "\n")
    }

    fn build_enc(&mut self, ty: &Ty) -> Result<String, String> {
        let mut lines: Vec<String> = Vec::new();
        match ty {
            Ty::Unit => {
                lines.push("    let _ = v;".into());
                lines.push("    Ok(__JVal::Null)".into());
            }
            Ty::Bool => {
                lines.push("    Ok(__JVal::Bool(*v))".into());
            }
            Ty::Int | Ty::Fixed(_) => {
                lines.push("    Ok(__JVal::Str(v.to_string()))".into());
            }
            Ty::Decimal => {
                lines.push("    if !v.validate() {".into());
                lines.push("        return Err(format!(\"{}: invalid Decimal\", p));".into());
                lines.push("    }".into());
                lines.push("    Ok(__JVal::Str(v.to_string()))".into());
            }
            Ty::DecimalFixed { .. } => {
                lines.push("    Ok(__JVal::Str(v.to_string()))".into());
            }
            Ty::JsonNumber => {
                lines.push("    if !lingua_tungga_out::lt::json_number_valid(&v.0) {".into());
                lines.push("        return Err(format!(\"{}: invalid JsonNumber\", p));".into());
                lines.push("    }".into());
                lines.push("    Ok(__JVal::Num(v.0.clone()))".into());
            }
            Ty::Str => {
                lines.push("    Ok(__JVal::Str(v.clone()))".into());
            }
            Ty::Text(kind) => match kind {
                lt_hir::TextType::Ascii | lt_hir::TextType::Utf8 => {
                    lines.push("    Ok(__JVal::Str(v.0.clone()))".into());
                }
                lt_hir::TextType::Utf16 => {
                    lines.push("    Ok(__JVal::Str(__j_utf16_decode(&v.0)))".into());
                }
                lt_hir::TextType::Utf32 => {
                    lines.push("    Ok(__JVal::Str(v.0.iter().collect::<String>()))".into());
                }
            },
            Ty::Bytes => {
                lines.push("    let mut __out = Vec::with_capacity(v.0.len());".into());
                lines.push("    for __item in v.0.iter() {".into());
                lines.push("        __out.push(__JVal::Num(__item.to_string()));".into());
                lines.push("    }".into());
                lines.push("    Ok(__JVal::Arr(__out))".into());
            }
            Ty::List(inner) => {
                let inner_fn = self.enc_ref(inner)?;
                lines.push("    let mut __out = Vec::with_capacity(v.len());".into());
                lines.push("    for (__i, __item) in v.iter().enumerate() {".into());
                lines.push(format!(
                    "        __out.push({inner_fn}(__item, &format!(\"{{}}[{{}}]\", p, __i))?);"
                ));
                lines.push("    }".into());
                lines.push("    Ok(__JVal::Arr(__out))".into());
            }
            Ty::Array(inner, dims) => {
                if dims.is_empty() {
                    let inner_fn = self.enc_ref(inner)?;
                    lines.push(format!("    {inner_fn}(v, p)"));
                } else {
                    let row_ty = if dims.len() == 1 {
                        inner.as_ref().clone()
                    } else {
                        Ty::Array(inner.clone(), dims[1..].to_vec())
                    };
                    let row_fn = self.enc_ref(&row_ty)?;
                    lines.push("    let mut __out = Vec::with_capacity(v.len());".into());
                    lines.push("    for (__i, __item) in v.iter().enumerate() {".into());
                    lines.push(format!(
                        "        __out.push({row_fn}(__item, &format!(\"{{}}[{{}}]\", p, __i))?);"
                    ));
                    lines.push("    }".into());
                    lines.push("    Ok(__JVal::Arr(__out))".into());
                }
            }
            Ty::Set(inner) => {
                let inner_fn = self.enc_ref(inner)?;
                lines.push("    let mut __out = Vec::with_capacity(v.len());".into());
                lines.push("    for (__i, __item) in v.iter().enumerate() {".into());
                lines.push(format!(
                    "        __out.push({inner_fn}(__item, &format!(\"{{}}[{{}}]\", p, __i))?);"
                ));
                lines.push("    }".into());
                lines.push("    Ok(__JVal::Arr(__out))".into());
            }
            Ty::Map(key_ty, value_ty) => {
                let key_fn = self.enc_ref(key_ty)?;
                let value_fn = self.enc_ref(value_ty)?;
                lines.push("    let mut __out = Vec::with_capacity(v.len());".into());
                lines.push("    for (__i, (__key, __value)) in v.iter().enumerate() {".into());
                lines.push("        let __entry_path = format!(\"{}[{}]\", p, __i);".into());
                lines.push(format!(
                    "        let __key = {key_fn}(__key, &format!(\"{{}}[0]\", __entry_path))?;"
                ));
                lines.push(format!(
                    "        let __value = {value_fn}(__value, &format!(\"{{}}[1]\", __entry_path))?;"
                ));
                lines.push("        __out.push(__JVal::Arr(vec![__key, __value]));".into());
                lines.push("    }".into());
                lines.push("    Ok(__JVal::Arr(__out))".into());
            }
            Ty::Dict(value_ty) => {
                let value_fn = self.enc_ref(value_ty)?;
                lines.push("    let mut __out = Vec::with_capacity(v.entries.len());".into());
                lines.push("    for (__key, __value) in v.entries.iter() {".into());
                lines.push("        let __value_path = format!(\"{}.{}\", p, __key.0);".into());
                lines.push(format!(
                    "        __out.push((__key.0.clone(), {value_fn}(__value, &__value_path)?));"
                ));
                lines.push("    }".into());
                lines.push("    Ok(__JVal::Obj(__out))".into());
            }
            Ty::Option(inner) => {
                let inner_fn = self.enc_ref(inner)?;
                lines.push("    match v {".into());
                lines.push("        None => Ok(__JVal::Null),".into());
                lines.push("        Some(__inner) => {".into());
                lines.push(format!(
                    "            let __encoded = {inner_fn}(__inner, p)?;"
                ));
                if encodes_null(inner) {
                    lines.push(
                        "            Ok(__JVal::Obj(vec![(\"some\".to_string(), __encoded)]))"
                            .into(),
                    );
                } else {
                    lines.push("            Ok(__encoded)".into());
                }
                lines.push("        }".into());
                lines.push("    }".into());
            }
            Ty::Result(ok_ty, err_ty) => {
                let ok_fn = self.enc_ref(ok_ty)?;
                let err_fn = self.enc_ref(err_ty)?;
                lines.push("    match v {".into());
                lines.push("        Ok(__inner) => {".into());
                lines.push(format!(
                    "            let __encoded = {ok_fn}(__inner, &format!(\"{{}}.ok\", p))?;"
                ));
                lines.push(
                    "            Ok(__JVal::Obj(vec![(\"ok\".to_string(), __encoded)]))".into(),
                );
                lines.push("        }".into());
                lines.push("        Err(__inner) => {".into());
                lines.push(format!(
                    "            let __encoded = {err_fn}(__inner, &format!(\"{{}}.err\", p))?;"
                ));
                lines.push(
                    "            Ok(__JVal::Obj(vec![(\"err\".to_string(), __encoded)]))".into(),
                );
                lines.push("        }".into());
                lines.push("    }".into());
            }
            Ty::Named(name, args) => {
                if self.is_prelude_pair(name) {
                    if args.len() != 2 {
                        return Err(format!("Pair expects 2 type arguments, got {}", args.len()));
                    }
                    let (decl, _) = self.lookup_struct(name, args)?;
                    let first_fn = self.enc_ref(&args[0])?;
                    let second_fn = self.enc_ref(&args[1])?;
                    let field0 = decl
                        .fields
                        .first()
                        .map(|field| ident(&field.name))
                        .unwrap_or_else(|| "first".to_string());
                    let field1 = decl
                        .fields
                        .get(1)
                        .map(|field| ident(&field.name))
                        .unwrap_or_else(|| "second".to_string());
                    lines.push("    Ok(__JVal::Arr(vec![".into());
                    lines.push(format!(
                        "        {first_fn}(&v.{field0}, &format!(\"{{}}[0]\", p))?,"
                    ));
                    lines.push(format!(
                        "        {second_fn}(&v.{field1}, &format!(\"{{}}[1]\", p))?,"
                    ));
                    lines.push("    ]))".into());
                } else if let Ok((decl, subst)) = self.lookup_struct(name, args) {
                    let mut specs: Vec<(String, String, String)> = Vec::new();
                    for field in &decl.fields {
                        let field_ty = substitute(&field.ty, &subst);
                        let enc_fn = self.enc_ref(&field_ty)?;
                        specs.push((field.name.clone(), ident(&field.name), enc_fn));
                    }
                    lines.push(format!(
                        "    let mut __out = Vec::with_capacity({});",
                        specs.len()
                    ));
                    for (source, rust_field, enc_fn) in &specs {
                        lines.push(format!(
                            "    __out.push(({}.to_string(), {enc_fn}(&v.{rust_field}, &format!(\"{{}}.{{}}\", p, {}))?));",
                            q(source),
                            q(source)
                        ));
                    }
                    lines.push("    Ok(__JVal::Obj(__out))".into());
                } else if let Ok((decl, subst)) = self.lookup_enum(name, args) {
                    let type_path = self.named_base_path(name)?;
                    let mut variants: Vec<(String, String, Vec<String>)> = Vec::new();
                    for variant in &decl.variants {
                        let mut refs = Vec::new();
                        for payload in &variant.payload {
                            let payload_ty = substitute(payload, &subst);
                            refs.push(self.enc_ref(&payload_ty)?);
                        }
                        variants.push((variant.name.clone(), type_ident(&variant.name), refs));
                    }
                    lines.push("    match v {".into());
                    for (variant, variant_rust, refs) in &variants {
                        if refs.is_empty() {
                            lines.push(format!(
                                "        {type_path}::{variant_rust} => Ok(__JVal::Str({}.to_string())),",
                                q(variant)
                            ));
                        } else if refs.len() == 1 {
                            lines.push(format!(
                                "        {type_path}::{variant_rust}(__payload0) => {{"
                            ));
                            lines.push(format!(
                                "            let __encoded = {}(__payload0, &format!(\"{{}}.{}\", p))?;",
                                refs[0], variant
                            ));
                            lines.push(format!(
                                "            Ok(__JVal::Obj(vec![({}.to_string(), __encoded)]))",
                                q(variant)
                            ));
                            lines.push("        }".into());
                        } else {
                            lines.push(format!(
                                "        {type_path}::{variant_rust}({}) => {{",
                                (0..refs.len())
                                    .map(|index| format!("__payload{index}"))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ));
                            for (index, enc_fn) in refs.iter().enumerate() {
                                lines.push(format!(
                                    "            let __encoded{index} = {enc_fn}(__payload{index}, &format!(\"{{}}.{variant}[{index}]\", p))?;"
                                ));
                            }
                            let joined = (0..refs.len())
                                .map(|index| format!("__encoded{index}"))
                                .collect::<Vec<_>>()
                                .join(", ");
                            lines.push(format!(
                                "            Ok(__JVal::Obj(vec![({}.to_string(), __JVal::Arr(vec![{joined}]))]))",
                                q(variant)
                            ));
                            lines.push("        }".into());
                        }
                    }
                    lines.push("    }".into());
                } else {
                    return Err(format!("cannot resolve named type `{name}` in program IR"));
                }
            }
            Ty::Fn(..) | Ty::FnPtr(..) => {
                return Err(format!(
                    "function value type `{ty}` is not compatible with `lt call`"
                ));
            }
            Ty::Handle(name) => {
                return Err(format!(
                    "handle type `handle({})` is not compatible with `lt call`",
                    name.name
                ));
            }
            Ty::Generic(name) => {
                return Err(format!(
                    "unresolved generic type parameter `{name}` is not compatible with `lt call`"
                ));
            }
            Ty::Var(_) | Ty::Error => {
                return Err(format!("type `{ty}` is not representable by `lt call`"));
            }
        }
        Ok(lines.join("\n") + "\n")
    }
}

const RUNNER_PRELUDE: &str = r#"#[derive(Clone, Debug)]
enum __JVal {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<__JVal>),
    Obj(Vec<(String, __JVal)>),
}

struct __JParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> __JParser<'a> {
    fn fail<T>(&self, message: &str) -> Result<T, String> {
        Err(format!("{} in JSON at offset {}", message, self.pos))
    }

    fn ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\n' | b'\r')
        {
            self.pos += 1;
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
                            match char::from_u32(code) {
                                Some(ch) => out.push(ch),
                                None => return self.fail("invalid unicode escape"),
                            }
                        }
                        _ => return self.fail("invalid escape"),
                    }
                }
                0x00..=0x1f => return self.fail("control character in a string"),
                _ => {
                    let start = self.pos - 1;
                    let width = if byte < 0x80 {
                        1
                    } else if byte >> 5 == 0b110 {
                        2
                    } else if byte >> 4 == 0b1110 {
                        3
                    } else {
                        4
                    };
                    let end = (start + width).min(self.bytes.len());
                    let text = std::str::from_utf8(&self.bytes[start..end])
                        .map_err(|_| format!("invalid utf-8 in JSON string at offset {}", self.pos))?;
                    out.push_str(text);
                    self.pos = end;
                }
            }
        }
    }

    fn number(&mut self) -> Result<__JVal, String> {
        let start = self.pos;
        if self.bytes.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        match self.bytes.get(self.pos) {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => {
                self.pos = start;
                return self.fail("invalid number");
            }
        }
        if self.bytes.get(self.pos) == Some(&b'.') {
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
        let raw = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| format!("invalid number at offset {}", start))?;
        Ok(__JVal::Num(raw.to_string()))
    }

    fn value(&mut self, depth: usize) -> Result<__JVal, String> {
        if depth > 256 {
            return self.fail("nesting is too deep");
        }
        self.ws();
        let byte = match self.bytes.get(self.pos) {
            Some(byte) => *byte,
            None => return self.fail("unexpected end of input"),
        };
        match byte {
            b'{' => {
                self.pos += 1;
                let mut entries = Vec::new();
                self.ws();
                if self.bytes.get(self.pos) == Some(&b'}') {
                    self.pos += 1;
                    return Ok(__JVal::Obj(entries));
                }
                loop {
                    self.ws();
                    let key = self.string()?;
                    self.ws();
                    self.expect(b':')?;
                    let value = self.value(depth + 1)?;
                    entries.push((key, value));
                    self.ws();
                    match self.take()? {
                        b'}' => return Ok(__JVal::Obj(entries)),
                        b',' => {}
                        _ => return self.fail("expected `,` or `}`"),
                    }
                }
            }
            b'[' => {
                self.pos += 1;
                let mut items = Vec::new();
                self.ws();
                if self.bytes.get(self.pos) == Some(&b']') {
                    self.pos += 1;
                    return Ok(__JVal::Arr(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    self.ws();
                    match self.take()? {
                        b']' => return Ok(__JVal::Arr(items)),
                        b',' => {}
                        _ => return self.fail("expected `,` or `]`"),
                    }
                }
            }
            b'"' => self.string().map(__JVal::Str),
            b't' => {
                if self.literal(b"true") {
                    Ok(__JVal::Bool(true))
                } else {
                    self.fail("expected a value")
                }
            }
            b'f' => {
                if self.literal(b"false") {
                    Ok(__JVal::Bool(false))
                } else {
                    self.fail("expected a value")
                }
            }
            b'n' => {
                if self.literal(b"null") {
                    Ok(__JVal::Null)
                } else {
                    self.fail("expected a value")
                }
            }
            b'-' | b'0'..=b'9' => self.number(),
            _ => self.fail("expected a value"),
        }
    }
}

fn __j_parse(text: &str) -> Result<__JVal, String> {
    let mut parser = __JParser {
        bytes: text.as_bytes(),
        pos: 0,
    };
    let value = parser.value(0)?;
    parser.ws();
    if parser.pos != parser.bytes.len() {
        return parser.fail("trailing characters");
    }
    Ok(value)
}

fn __j_obj<'a>(v: &'a __JVal, p: &str) -> Result<&'a Vec<(String, __JVal)>, String> {
    match v {
        __JVal::Obj(entries) => Ok(entries),
        _ => Err(format!("{}: expected object", p)),
    }
}

fn __j_arr<'a>(v: &'a __JVal, p: &str) -> Result<&'a Vec<__JVal>, String> {
    match v {
        __JVal::Arr(items) => Ok(items),
        _ => Err(format!("{}: expected array", p)),
    }
}

fn __j_str<'a>(v: &'a __JVal, p: &str) -> Result<&'a str, String> {
    match v {
        __JVal::Str(text) => Ok(text.as_str()),
        _ => Err(format!("{}: expected string", p)),
    }
}

fn __j_args<'a>(
    v: &'a __JVal,
    p: &str,
    allowed: &[&str],
) -> Result<&'a [(String, __JVal)], String> {
    let entries = __j_obj(v, p)?;
    for (index, (key, _)) in entries.iter().enumerate() {
        if !allowed.iter().any(|name| *name == key.as_str()) {
            return Err(format!("{}.{}: unknown argument `{}`", p, key, key));
        }
        if entries[..index].iter().any(|(other, _)| other == key) {
            return Err(format!("{}.{}: duplicate argument `{}`", p, key, key));
        }
    }
    for name in allowed {
        if !entries.iter().any(|(key, _)| key == name) {
            return Err(format!("{}.{}: missing required argument `{}`", p, name, name));
        }
    }
    Ok(entries.as_slice())
}

fn __j_obj_field<'a>(v: &'a __JVal, key: &str, p: &str) -> Result<&'a __JVal, String> {
    let entries = __j_obj(v, p)?;
    let mut found: Option<&__JVal> = None;
    for (name, value) in entries {
        if name == key {
            if found.is_some() {
                return Err(format!("{}.{}: duplicate argument `{}`", p, key, key));
            }
            found = Some(value);
        }
    }
    found.ok_or_else(|| format!("{}.{}: missing required argument `{}`", p, key, key))
}

fn __j_obj_entries<'a>(
    v: &'a __JVal,
    p: &str,
) -> Result<&'a Vec<(String, __JVal)>, String> {
    let entries = __j_obj(v, p)?;
    for (index, (key, _)) in entries.iter().enumerate() {
        if entries[..index].iter().any(|(other, _)| other == key) {
            return Err(format!("{}.{}: duplicate object key `{}`", p, key, key));
        }
    }
    Ok(entries)
}

fn __j_struct_fields<'a>(
    v: &'a __JVal,
    p: &str,
    allowed: &[&str],
) -> Result<Vec<&'a __JVal>, String> {
    let entries = __j_obj_entries(v, p)?;
    let mut slots: Vec<Option<&__JVal>> = vec![None; allowed.len()];
    for (key, value) in entries {
        let Some(index) = allowed.iter().position(|name| *name == key.as_str()) else {
            return Err(format!("{}.{}: unknown field `{}`", p, key, key));
        };
        if slots[index].is_some() {
            return Err(format!("{}.{}: duplicate field `{}`", p, key, key));
        }
        slots[index] = Some(value);
    }
    let mut out = Vec::with_capacity(allowed.len());
    for (index, name) in allowed.iter().enumerate() {
        match slots[index] {
            Some(value) => out.push(value),
            None => {
                return Err(format!(
                    "{}.{}: missing required field `{}`",
                    p, name, name
                ))
            }
        }
    }
    Ok(out)
}

fn __j_is_integer_text(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    if index < bytes.len() && bytes[index] == b'-' {
        index += 1;
    }
    if index >= bytes.len() {
        return false;
    }
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() {
            return false;
        }
        index += 1;
    }
    true
}

fn __j_text_number(v: &__JVal, p: &str) -> Result<String, String> {
    match v {
        __JVal::Num(raw) => Ok(raw.clone()),
        __JVal::Str(text) => Ok(text.clone()),
        _ => Err(format!(
            "{}: expected decimal string or JSON number",
            p
        )),
    }
}

fn __j_int_text(v: &__JVal, p: &str) -> Result<String, String> {
    match v {
        __JVal::Num(raw) => {
            if __j_is_integer_text(raw) {
                Ok(raw.clone())
            } else {
                Err(format!(
                    "{}: expected an exact integer, got JSON number `{}`",
                    p, raw
                ))
            }
        }
        __JVal::Str(text) => {
            if __j_is_integer_text(text) {
                Ok(text.clone())
            } else {
                Err(format!(
                    "{}: expected a decimal integer string, got `{}`",
                    p, text
                ))
            }
        }
        _ => Err(format!(
            "{}: expected an integer as JSON number or decimal string",
            p
        )),
    }
}

fn __j_dec_i128(v: &__JVal, p: &str, bits: u32, name: &str) -> Result<i128, String> {
    let text = __j_int_text(v, p)?;
    let value = text
        .parse::<i128>()
        .map_err(|_| format!("{}: integer does not fit in `{}`", p, name))?;
    let (min, max) = if bits == 128 {
        (i128::MIN, i128::MAX)
    } else {
        let limit = 1i128 << (bits - 1);
        (-limit, limit - 1)
    };
    if value < min || value > max {
        return Err(format!("{}: integer does not fit in `{}`", p, name));
    }
    Ok(value)
}

fn __j_dec_u128(v: &__JVal, p: &str, bits: u32, name: &str) -> Result<u128, String> {
    let text = __j_int_text(v, p)?;
    if text.starts_with('-') {
        return Err(format!("{}: integer does not fit in `{}`", p, name));
    }
    let value = text
        .parse::<u128>()
        .map_err(|_| format!("{}: integer does not fit in `{}`", p, name))?;
    let max = if bits == 128 {
        u128::MAX
    } else {
        (1u128 << bits) - 1
    };
    if value > max {
        return Err(format!("{}: integer does not fit in `{}`", p, name));
    }
    Ok(value)
}

fn __j_dec_i64(v: &__JVal, p: &str) -> Result<i64, String> {
    let value = __j_dec_i128(v, p, 64, "Int (i64)")?;
    Ok(value as i64)
}

fn __j_dec_byte(v: &__JVal, p: &str) -> Result<u8, String> {
    match v {
        __JVal::Num(raw) => {
            if !__j_is_integer_text(raw) {
                return Err(format!("{}: byte must be a JSON integer", p));
            }
            let value = raw
                .parse::<i128>()
                .map_err(|_| format!("{}: byte must be in 0..=255", p))?;
            if value < 0 || value > 255 {
                return Err(format!("{}: byte must be in 0..=255", p));
            }
            Ok(value as u8)
        }
        _ => Err(format!("{}: byte must be a JSON integer", p)),
    }
}

fn __j_utf16_encode(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn __j_utf16_decode(units: &[u16]) -> String {
    char::decode_utf16(units.iter().copied())
        .map(|unit| unit.unwrap_or('\u{FFFD}'))
        .collect()
}

fn __j_write(v: &__JVal) -> String {
    let mut out = String::new();
    __j_write_into(v, &mut out);
    out
}

fn __j_write_into(v: &__JVal, out: &mut String) {
    match v {
        __JVal::Null => out.push_str("null"),
        __JVal::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        __JVal::Num(raw) => out.push_str(raw),
        __JVal::Str(text) => __j_escape(out, text),
        __JVal::Arr(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                __j_write_into(item, out);
            }
            out.push(']');
        }
        __JVal::Obj(entries) => {
            out.push('{');
            for (index, (key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                __j_escape(out, key);
                out.push(':');
                __j_write_into(item, out);
            }
            out.push('}');
        }
    }
}

fn __j_escape(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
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
