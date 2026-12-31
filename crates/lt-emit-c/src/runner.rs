//! Standalone C11 runner generation for `lt call --target c`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use lt_hir::types::substitute;
use lt_hir::{DecimalWidth, FixedInt, TextType, Ty, TypeName};
use lt_ir::{IrEnum, IrModule, IrProgram, IrStruct, RunnerTarget};

use crate::meta::MetaKind;
use crate::{c_fixed_type, c_string, field, Ctx, EmittedFile};

pub const RUNNER_PATH: &str = "_lt_runner/runner.c";

fn encodes_null(ty: &Ty) -> bool {
    matches!(ty, Ty::Option(_) | Ty::Unit)
}

struct CFn {
    ctype: String,
    body: String,
}

struct RunnerCodegen<'a> {
    program: &'a IrProgram,
    type_ctx: Ctx<'a>,
    dec_ids: HashMap<String, usize>,
    dec_defs: Vec<CFn>,
    enc_ids: HashMap<String, usize>,
    enc_defs: Vec<CFn>,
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

fn c_literal(text: &str) -> String {
    c_string(text)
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
            let package = crate::package_of(program, module_ref.id);
            let symbol = crate::function_base(&package, &function.name, function.is_api);
            let args: Vec<String> = params
                .iter()
                .enumerate()
                .map(|(index, _)| format!("arg{index}"))
                .collect();
            let call = format!("{symbol}({})", args.join(", "));
            (params, function.ret.clone(), call)
        }
        RunnerTarget::Binding(index) => {
            let binding = module_ref.bindings.get(index).ok_or_else(|| {
                format!(
                    "binding index {index} is out of range in module `{}`",
                    module_ref.name
                )
            })?;
            let package = crate::package_of(program, module_ref.id);
            let symbol = crate::binding_base(&package, &binding.name);
            let call = format!("{symbol}()");
            (Vec::new(), binding.ty.clone(), call)
        }
    };

    let mut codegen = RunnerCodegen {
        program,
        type_ctx: Ctx::new(program, false),
        dec_ids: HashMap::new(),
        dec_defs: Vec::new(),
        enc_ids: HashMap::new(),
        enc_defs: Vec::new(),
    };

    let mut visiting = HashSet::new();
    for (_, ty) in &params {
        codegen.ensure_supported(ty, &mut visiting)?;
    }
    codegen.ensure_supported(&ret_ty, &mut visiting)?;

    let mut param_specs = Vec::new();
    for (name, ty) in &params {
        let dec = codegen.dec_ref(ty)?;
        let ctype = codegen.storage_type(ty)?;
        param_specs.push((name.clone(), ty.clone(), dec, ctype));
    }
    let ret_enc = codegen.enc_ref(&ret_ty)?;
    let ret_ctype = codegen.storage_type(&ret_ty)?;

    let mut main_body = String::new();
    main_body.push_str("    size_t input_len = 0;\n");
    main_body.push_str("    char *input = j_read_stdin(&input_len);\n");
    main_body.push_str("    if (input == NULL) {\n");
    main_body.push_str("        fprintf(stderr, \"lt: cannot read stdin\\n\");\n");
    main_body.push_str("        return 1;\n");
    main_body.push_str("    }\n");
    main_body.push_str("    JParser parser;\n");
    main_body.push_str("    memset(&parser, 0, sizeof parser);\n");
    main_body.push_str("    parser.p = input;\n");
    main_body.push_str("    parser.n = input_len;\n");
    main_body.push_str("    JVal *root = NULL;\n");
    main_body.push_str(
        "    if (!jp_parse_all(&parser, &root)) {\n        fprintf(stderr, \"lt: invalid JSON input: %s\\n\", parser.error);\n        return 1;\n    }\n",
    );
    if param_specs.is_empty() {
        main_body.push_str("    if (!j_obj_map(root, \"$\", NULL, 0, NULL)) return 1;\n");
    } else {
        let names: Vec<String> = param_specs
            .iter()
            .map(|(name, _, _, _)| c_literal(name))
            .collect();
        main_body.push_str(&format!(
            "    static const char *const arg_names[{}] = {{ {} }};\n",
            param_specs.len(),
            names.join(", ")
        ));
        main_body.push_str(&format!(
            "    JVal *arg_vals[{}] = {{0}};\n",
            param_specs.len()
        ));
        main_body.push_str(&format!(
            "    if (!j_obj_map(root, \"$\", arg_names, {}, arg_vals)) return 1;\n",
            param_specs.len()
        ));
    }
    for (index, (name, _ty, dec, ctype)) in param_specs.iter().enumerate() {
        main_body.push_str(&format!("    {ctype} arg{index};\n"));
        main_body.push_str(&format!(
            "    if (!{dec}(arg_vals[{index}], \"$.{name}\", &arg{index})) return 1;\n"
        ));
    }
    if matches!(ret_ty, Ty::Unit) {
        main_body.push_str(&format!("    {call_expr};\n"));
    } else {
        main_body.push_str(&format!("    {ret_ctype} result = {call_expr};\n"));
    }
    main_body.push_str("    JBuf outbuf = {NULL, 0, 0};\n");
    if matches!(ret_ty, Ty::Unit) {
        main_body.push_str(&format!(
            "    if (!{ret_enc}(NULL, \"$\", &outbuf)) return 1;\n"
        ));
    } else {
        main_body.push_str(&format!(
            "    if (!{ret_enc}(&result, \"$\", &outbuf)) return 1;\n"
        ));
    }
    main_body.push_str(
        "    if (outbuf.len > 0 && fwrite(outbuf.data, 1, outbuf.len, stdout) != outbuf.len) return 1;\n    if (fputc('\\n', stdout) == EOF) return 1;\n    return 0;\n",
    );

    let mut contents = String::new();
    contents.push_str("/* Generated by Lingua Tungga. Do not edit by hand. */\n");
    contents.push_str("#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n");
    contents.push_str("#include \"lt_api.h\"\n\n");
    contents.push_str(PRELUDE);
    contents.push('\n');
    for (id, def) in codegen.dec_defs.iter().enumerate() {
        contents.push_str(&format!(
            "static bool ltl_dec{id}(const JVal *v, const char *path, {} *out);\n",
            def.ctype
        ));
    }
    for (id, def) in codegen.enc_defs.iter().enumerate() {
        contents.push_str(&format!(
            "static bool ltl_enc{id}(const {} *v, const char *path, JBuf *out);\n",
            def.ctype
        ));
    }
    contents.push('\n');
    for (id, def) in codegen.dec_defs.iter().enumerate() {
        contents.push_str(&format!(
            "static bool ltl_dec{id}(const JVal *v, const char *path, {} *out) {{\n{}}}\n\n",
            def.ctype, def.body
        ));
    }
    for (id, def) in codegen.enc_defs.iter().enumerate() {
        contents.push_str(&format!(
            "static bool ltl_enc{id}(const {} *v, const char *path, JBuf *out) {{\n{}}}\n\n",
            def.ctype, def.body
        ));
    }
    contents.push_str("int main(void) {\n");
    contents.push_str(&main_body);
    contents.push_str("}\n");

    Ok(EmittedFile {
        path: PathBuf::from(RUNNER_PATH),
        contents,
    })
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

    fn lookup_struct(
        &self,
        name: &TypeName,
        args: &[Ty],
    ) -> Result<(IrStruct, HashMap<String, Ty>), String> {
        let module = self.module(name.module)?;
        let decl = module
            .structs
            .iter()
            .find(|decl| decl.name == name.name)
            .cloned()
            .ok_or_else(|| format!("cannot resolve struct type `{name}` in program IR"))?;
        let subst = generic_subst(&decl.generics, args, name)?;
        Ok((decl, subst))
    }

    fn lookup_enum(
        &self,
        name: &TypeName,
        args: &[Ty],
    ) -> Result<(IrEnum, HashMap<String, Ty>), String> {
        let module = self.module(name.module)?;
        let decl = module
            .enums
            .iter()
            .find(|decl| decl.name == name.name)
            .cloned()
            .ok_or_else(|| format!("cannot resolve enum type `{name}` in program IR"))?;
        let subst = generic_subst(&decl.generics, args, name)?;
        Ok((decl, subst))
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

    fn ensure_supported(
        &self,
        ty: &Ty,
        visiting: &mut HashSet<(usize, String)>,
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
                for arg in args {
                    self.ensure_supported(arg, visiting)?;
                }
                let key = (name.module, name.name.clone());
                if !visiting.insert(key.clone()) {
                    return Ok(());
                }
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

    fn storage_type(&mut self, ty: &Ty) -> Result<String, String> {
        match ty {
            Ty::Unit => Ok("uint8_t".to_string()),
            Ty::Int => Ok("int64_t".to_string()),
            Ty::Str => Ok("lt_utf8".to_string()),
            Ty::Decimal => Ok("lt_decimal".to_string()),
            _ => Ok(self.type_ctx.type_ref(ty)),
        }
    }

    fn callback(&mut self, ty: &Ty, kind: MetaKind) -> Result<String, String> {
        let name = self.type_ctx.callback_name(ty, kind);
        if name.is_empty() {
            return Err(format!(
                "type `{ty}` has no metadata callback for the C runner"
            ));
        }
        Ok(name)
    }

    fn dec_ref(&mut self, ty: &Ty) -> Result<String, String> {
        let key = format!("{ty:?}");
        if let Some(id) = self.dec_ids.get(&key) {
            return Ok(format!("ltl_dec{id}"));
        }
        let id = self.dec_defs.len();
        self.dec_ids.insert(key, id);
        let ctype = self.storage_type(ty)?;
        self.dec_defs.push(CFn {
            ctype,
            body: String::new(),
        });
        let body = self.build_dec(ty)?;
        self.dec_defs[id].body = body;
        Ok(format!("ltl_dec{id}"))
    }

    fn enc_ref(&mut self, ty: &Ty) -> Result<String, String> {
        let key = format!("{ty:?}");
        if let Some(id) = self.enc_ids.get(&key) {
            return Ok(format!("ltl_enc{id}"));
        }
        let id = self.enc_defs.len();
        self.enc_ids.insert(key, id);
        let ctype = self.storage_type(ty)?;
        self.enc_defs.push(CFn {
            ctype,
            body: String::new(),
        });
        let body = self.build_enc(ty)?;
        self.enc_defs[id].body = body;
        Ok(format!("ltl_enc{id}"))
    }

    fn build_dec(&mut self, ty: &Ty) -> Result<String, String> {
        let mut lines: Vec<String> = Vec::new();
        match ty {
            Ty::Unit => {
                lines.push(
                    "    if (v->kind != J_NULL) return jfail(path, \"expected null for Unit\");"
                        .to_string(),
                );
                lines.push("    return true;".to_string());
            }
            Ty::Bool => {
                lines.push(
                    "    if (v->kind != J_BOOL) return jfail(path, \"expected boolean\");"
                        .to_string(),
                );
                lines.push("    *out = v->boolean;".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Int => {
                lines.push("    int64_t tmp;".to_string());
                lines.push(
                    "    if (!jdec_signed_bits(v, path, 64, &tmp)) return false;".to_string(),
                );
                lines.push("    *out = tmp;".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Fixed(kind) => match kind {
                FixedInt::I128 => {
                    lines.push("    if (!jdec_i128(v, path, out)) return false;".to_string());
                    lines.push("    return true;".to_string());
                }
                FixedInt::U128 => {
                    lines.push("    if (!jdec_u128(v, path, out)) return false;".to_string());
                    lines.push("    return true;".to_string());
                }
                _ if kind.signed() => {
                    lines.push("    int64_t tmp;".to_string());
                    lines.push(format!(
                        "    if (!jdec_signed_bits(v, path, {}, &tmp)) return false;",
                        kind.bits()
                    ));
                    lines.push(format!("    *out = ({})tmp;", c_fixed_type(*kind)));
                    lines.push("    return true;".to_string());
                }
                _ => {
                    lines.push("    uint64_t tmp;".to_string());
                    lines.push(format!(
                        "    if (!jdec_unsigned_bits(v, path, {}, &tmp)) return false;",
                        kind.bits()
                    ));
                    lines.push(format!("    *out = ({})tmp;", c_fixed_type(*kind)));
                    lines.push("    return true;".to_string());
                }
            },
            Ty::Decimal => {
                lines.push("    const char *text; size_t text_len;".to_string());
                lines.push(
                    "    if (!j_decimal_text(v, path, &text, &text_len)) return false;".to_string(),
                );
                lines.push(
                    "    if (memchr(text, 0, text_len) != NULL) return jfail(path, \"invalid Decimal\");"
                        .to_string(),
                );
                lines.push("    char *copy = (char *)j_alloc(text_len + 1);".to_string());
                lines.push("    if (text_len > 0) memcpy(copy, text, text_len);".to_string());
                lines.push("    copy[text_len] = '\\0';".to_string());
                lines.push("    if (!lt_decimal_parse(copy, out)) return jfail(path, \"invalid Decimal\");".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::DecimalFixed { scale, width } => {
                let bits = width.bits();
                lines.push("    const char *text; size_t text_len;".to_string());
                lines.push(
                    "    if (!j_decimal_text(v, path, &text, &text_len)) return false;".to_string(),
                );
                lines.push("    lt_i128 coef;".to_string());
                lines.push(format!(
                    "    if (!lt_decimal_fx_parse((const uint8_t *)text, text_len, {scale}, {bits}, &coef)) return jfail(path, \"invalid decimal for Decimal<{scale}, {}>\");",
                    width.name()
                ));
                match width {
                    DecimalWidth::I64 => {
                        lines.push("    int64_t value;".to_string());
                        lines.push(
                            "    if (!lt_i128_fits_signed(coef, 64, &value)) return jfail(path, \"decimal out of range\");".to_string(),
                        );
                        lines.push("    out->coef = value;".to_string());
                    }
                    DecimalWidth::I128 => {
                        lines.push("    out->coef = coef;".to_string());
                    }
                }
                lines.push("    return true;".to_string());
            }
            Ty::JsonNumber => {
                lines.push("    const char *text; size_t text_len;".to_string());
                lines.push(
                    "    if (!j_decimal_text(v, path, &text, &text_len)) return false;".to_string(),
                );
                lines.push(
                    "    if (!j_json_number_valid(text, text_len)) return jfail(path, \"invalid JsonNumber\");"
                        .to_string(),
                );
                lines.push(
                    "    uint8_t *copy = (uint8_t *)lt_alloc(text_len == 0 ? 1 : text_len);"
                        .to_string(),
                );
                lines.push("    if (text_len > 0) memcpy(copy, text, text_len);".to_string());
                lines.push("    out->data = copy;".to_string());
                lines.push("    out->len = text_len;".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Str => {
                lines.push(
                    "    if (v->kind != J_STR) return jfail(path, \"expected string\");"
                        .to_string(),
                );
                lines.push("    out->data = (const uint8_t *)v->str;".to_string());
                lines.push("    out->len = v->str_len;".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Text(kind) => match kind {
                TextType::Utf8 => {
                    lines.push("    if (!jdec_utf8(v, path, out)) return false;".to_string());
                    lines.push("    return true;".to_string());
                }
                TextType::Ascii => {
                    lines.push("    if (!jdec_ascii(v, path, out)) return false;".to_string());
                    lines.push("    return true;".to_string());
                }
                TextType::Utf16 => {
                    lines.push("    if (!jdec_utf16(v, path, out)) return false;".to_string());
                    lines.push("    return true;".to_string());
                }
                TextType::Utf32 => {
                    lines.push("    if (!jdec_utf32(v, path, out)) return false;".to_string());
                    lines.push("    return true;".to_string());
                }
            },
            Ty::Bytes => {
                lines.push(
                    "    if (v->kind != J_ARR) return jfail(path, \"expected Bytes array\");"
                        .to_string(),
                );
                lines.push(
                    "    uint8_t *data = v->len == 0 ? NULL : (uint8_t *)lt_alloc(v->len);"
                        .to_string(),
                );
                lines.push("    for (size_t i = 0; i < v->len; i++) {".to_string());
                lines.push("        uint8_t byte;".to_string());
                lines.push("        if (!jdec_byte(v->items[i], jpath_index(path, i), &byte)) return false;".to_string());
                lines.push("        data[i] = byte;".to_string());
                lines.push("    }".to_string());
                lines.push("    out->data = data;".to_string());
                lines.push("    out->len = v->len;".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::List(inner) => {
                let inner_fn = self.dec_ref(inner)?;
                let elem = self.storage_type(inner)?;
                lines.push(
                    "    if (v->kind != J_ARR) return jfail(path, \"expected List array\");"
                        .to_string(),
                );
                lines.push(format!("    lt_list list = lt_list_new(sizeof({elem}));"));
                lines.push("    for (size_t i = 0; i < v->len; i++) {".to_string());
                lines.push(format!("        {elem} item = {{0}};"));
                lines.push(format!(
                    "        if (!{inner_fn}(v->items[i], jpath_index(path, i), &item)) return false;"
                ));
                lines.push("        list = lt_list_push(list, &item);".to_string());
                lines.push("    }".to_string());
                lines.push("    *out = list;".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Set(inner) => {
                let inner_fn = self.dec_ref(inner)?;
                let cmp = self.callback(inner, MetaKind::Cmp)?;
                let elem = self.storage_type(inner)?;
                lines.push(
                    "    if (v->kind != J_ARR) return jfail(path, \"expected Set array\");"
                        .to_string(),
                );
                lines.push(format!(
                    "    lt_set set = lt_set_new(sizeof({elem}), {cmp});"
                ));
                lines.push("    for (size_t i = 0; i < v->len; i++) {".to_string());
                lines.push(format!("        {elem} item = {{0}};"));
                lines.push(format!(
                    "        if (!{inner_fn}(v->items[i], jpath_index(path, i), &item)) return false;"
                ));
                lines.push("        set = lt_set_insert(set, &item);".to_string());
                lines.push("    }".to_string());
                lines.push("    *out = set;".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Map(key_ty, value_ty) => {
                let key_fn = self.dec_ref(key_ty)?;
                let value_fn = self.dec_ref(value_ty)?;
                let eq = self.callback(key_ty, MetaKind::Eq)?;
                let cmp = self.callback(key_ty, MetaKind::Cmp)?;
                let key_c = self.storage_type(key_ty)?;
                let value_c = self.storage_type(value_ty)?;
                lines.push(
                    "    if (v->kind != J_ARR) return jfail(path, \"expected Map array\");"
                        .to_string(),
                );
                lines.push(format!(
                    "    lt_map map = lt_map_new(sizeof({key_c}), sizeof({value_c}), {eq}, {cmp});"
                ));
                lines.push("    for (size_t i = 0; i < v->len; i++) {".to_string());
                lines.push("        JVal *entry = v->items[i];".to_string());
                lines.push("        char *entry_path = jpath_index(path, i);".to_string());
                lines.push(
                    "        if (entry->kind != J_ARR || entry->len != 2) return jfail(entry_path, \"map entry must be a 2-element array\");"
                        .to_string(),
                );
                lines.push(format!("        {key_c} key = {{0}};"));
                lines.push(format!("        {value_c} item = {{0}};"));
                lines.push(format!(
                    "        if (!{key_fn}(entry->items[0], jpath_index(entry_path, 0), &key)) return false;"
                ));
                lines.push(format!(
                    "        if (!{value_fn}(entry->items[1], jpath_index(entry_path, 1), &item)) return false;"
                ));
                lines.push("        map = lt_map_insert(map, &key, &item);".to_string());
                lines.push("    }".to_string());
                lines.push("    *out = map;".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Dict(value_ty) => {
                let value_fn = self.dec_ref(value_ty)?;
                let value_c = self.storage_type(value_ty)?;
                lines.push(
                    "    if (v->kind != J_OBJ) return jfail(path, \"expected Dict object\");"
                        .to_string(),
                );
                lines.push("    if (!j_obj_check_unique(v, path)) return false;".to_string());
                lines.push(format!(
                    "    lt_dict dict = lt_dict_new(sizeof({value_c}));"
                ));
                lines.push("    for (size_t i = 0; i < v->len; i++) {".to_string());
                lines.push("        JMember *member = &v->members[i];".to_string());
                lines.push(
                    "        lt_utf8 key = {(const uint8_t *)member->key, member->key_len};"
                        .to_string(),
                );
                lines.push(format!("        {value_c} item = {{0}};"));
                lines.push(
                    "        char *child = jpath_field_n(path, member->key, member->key_len);"
                        .to_string(),
                );
                lines.push(format!(
                    "        if (!{value_fn}(member->value, child, &item)) return false;"
                ));
                lines.push("        dict = lt_dict_insert(dict, key, &item);".to_string());
                lines.push("    }".to_string());
                lines.push("    *out = dict;".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Array(inner, dims) => {
                let ctype = self.storage_type(ty)?;
                let sub_fn = if dims.len() > 1 {
                    let sub = Ty::Array(inner.clone(), dims[1..].to_vec());
                    self.dec_ref(&sub)?
                } else {
                    self.dec_ref(inner)?
                };
                let first = dims.first().copied().unwrap_or(0);
                lines.push(
                    "    if (v->kind != J_ARR) return jfail(path, \"expected array\");".to_string(),
                );
                lines.push(format!(
                    "    if (v->len != {first}) return jfail(path, \"array length mismatch\");"
                ));
                lines.push(format!("    *out = ({ctype}){{0}};"));
                lines.push("    for (size_t i = 0; i < v->len; i++) {".to_string());
                lines.push(format!(
                    "        if (!{sub_fn}(v->items[i], jpath_index(path, i), &out->v[i])) return false;"
                ));
                lines.push("    }".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Option(inner) => {
                let inner_fn = self.dec_ref(inner)?;
                let ctype = self.storage_type(ty)?;
                let inner_unit = matches!(inner.as_ref(), Ty::Unit);
                let tagged = encodes_null(inner);
                lines.push(format!(
                    "    if (v->kind == J_NULL) {{ *out = ({ctype}){{0}}; return true; }}"
                ));
                lines.push(format!("    *out = ({ctype}){{0}};"));
                lines.push("    out->tag = 1;".to_string());
                if tagged {
                    lines.push("    JVal *inner_value = NULL;".to_string());
                    lines.push(
                        "    if (!j_obj_single(v, path, \"some\", &inner_value)) return false;"
                            .to_string(),
                    );
                    lines.push("    char *child = jpath_field(path, \"some\");".to_string());
                    if inner_unit {
                        lines.push(format!(
                            "    if (!{inner_fn}(inner_value, child, NULL)) return false;"
                        ));
                    } else {
                        lines.push(format!(
                            "    if (!{inner_fn}(inner_value, child, &out->value)) return false;"
                        ));
                    }
                } else if inner_unit {
                    lines.push(format!("    if (!{inner_fn}(v, path, NULL)) return false;"));
                } else {
                    lines.push(format!(
                        "    if (!{inner_fn}(v, path, &out->value)) return false;"
                    ));
                }
                lines.push("    return true;".to_string());
            }
            Ty::Result(ok_ty, err_ty) => {
                let ok_fn = self.dec_ref(ok_ty)?;
                let err_fn = self.dec_ref(err_ty)?;
                let ctype = self.storage_type(ty)?;
                let ok_unit = matches!(ok_ty.as_ref(), Ty::Unit);
                let err_unit = matches!(err_ty.as_ref(), Ty::Unit);
                lines.push(
                    "    if (v->kind != J_OBJ) return jfail(path, \"expected Result object\");"
                        .to_string(),
                );
                lines.push("    if (v->len != 1) return jfail(path, \"Result must contain exactly one of `ok` or `err`\");".to_string());
                lines.push(format!("    *out = ({ctype}){{0}};"));
                lines.push("    JMember *member = &v->members[0];".to_string());
                lines.push("    if (j_member_key_eq(member, \"ok\", 2)) {".to_string());
                lines.push("        out->tag = 0;".to_string());
                lines.push("        char *child = jpath_field(path, \"ok\");".to_string());
                if ok_unit {
                    lines.push(format!(
                        "        if (!{ok_fn}(member->value, child, NULL)) return false;"
                    ));
                } else {
                    lines.push(format!(
                        "        if (!{ok_fn}(member->value, child, &out->ok)) return false;"
                    ));
                }
                lines.push("        return true;".to_string());
                lines.push("    }".to_string());
                lines.push("    if (j_member_key_eq(member, \"err\", 3)) {".to_string());
                lines.push("        out->tag = 1;".to_string());
                lines.push("        char *child = jpath_field(path, \"err\");".to_string());
                if err_unit {
                    lines.push(format!(
                        "        if (!{err_fn}(member->value, child, NULL)) return false;"
                    ));
                } else {
                    lines.push(format!(
                        "        if (!{err_fn}(member->value, child, &out->err)) return false;"
                    ));
                }
                lines.push("        return true;".to_string());
                lines.push("    }".to_string());
                lines.push("    return jfail(path, \"unknown Result wrapper\");".to_string());
            }
            Ty::Named(name, args) => {
                if self.is_prelude_pair(name) {
                    if args.len() != 2 {
                        return Err(format!("Pair expects 2 type arguments, got {}", args.len()));
                    }
                    let first_fn = self.dec_ref(&args[0])?;
                    let second_fn = self.dec_ref(&args[1])?;
                    lines.push(
                        "    if (v->kind != J_ARR || v->len != 2) return jfail(path, \"Pair must be a 2-element array\");"
                            .to_string(),
                    );
                    let first_c = field("first");
                    let second_c = field("second");
                    if matches!(args[0], Ty::Unit) {
                        lines.push(format!(
                            "    if (!{first_fn}(v->items[0], jpath_index(path, 0), NULL)) return false;"
                        ));
                    } else {
                        lines.push(format!(
                            "    if (!{first_fn}(v->items[0], jpath_index(path, 0), &out->{first_c})) return false;"
                        ));
                    }
                    if matches!(args[1], Ty::Unit) {
                        lines.push(format!(
                            "    if (!{second_fn}(v->items[1], jpath_index(path, 1), NULL)) return false;"
                        ));
                    } else {
                        lines.push(format!(
                            "    if (!{second_fn}(v->items[1], jpath_index(path, 1), &out->{second_c})) return false;"
                        ));
                    }
                    lines.push("    return true;".to_string());
                } else if let Ok((decl, subst)) = self.lookup_struct(name, args) {
                    let ctype = self.storage_type(ty)?;
                    let mut field_specs = Vec::new();
                    for field_decl in &decl.fields {
                        let field_ty = substitute(&field_decl.ty, &subst);
                        let field_dec = self.dec_ref(&field_ty)?;
                        field_specs.push((
                            field_decl.name.clone(),
                            field(&field_decl.name),
                            field_ty,
                            field_dec,
                        ));
                    }
                    lines.push(
                        "    if (v->kind != J_OBJ) return jfail(path, \"expected struct object\");"
                            .to_string(),
                    );
                    if field_specs.is_empty() {
                        lines.push(
                            "    if (!j_obj_map(v, path, NULL, 0, NULL)) return false;".to_string(),
                        );
                    } else {
                        let names: Vec<String> = field_specs
                            .iter()
                            .map(|(source, _, _, _)| c_literal(source))
                            .collect();
                        lines.push(format!(
                            "    static const char *const allowed[{}] = {{ {} }};",
                            field_specs.len(),
                            names.join(", ")
                        ));
                        lines.push(format!("    JVal *fields[{}] = {{0}};", field_specs.len()));
                        lines.push(format!(
                            "    if (!j_obj_map(v, path, allowed, {}, fields)) return false;",
                            field_specs.len()
                        ));
                    }
                    lines.push(format!("    *out = ({ctype}){{0}};"));
                    for (index, (source, cfield, field_ty, field_dec)) in
                        field_specs.iter().enumerate()
                    {
                        let child = format!("jpath_field(path, {})", c_literal(source));
                        if matches!(field_ty, Ty::Unit) {
                            lines.push(format!(
                                "    if (!{field_dec}(fields[{index}], {child}, NULL)) return false;"
                            ));
                        } else {
                            lines.push(format!(
                                "    if (!{field_dec}(fields[{index}], {child}, &out->{cfield})) return false;"
                            ));
                        }
                    }
                    lines.push("    return true;".to_string());
                } else if let Ok((decl, subst)) = self.lookup_enum(name, args) {
                    let ctype = self.storage_type(ty)?;
                    let mut variants = Vec::new();
                    for variant in &decl.variants {
                        let mut payload_fns = Vec::new();
                        for payload in &variant.payload {
                            let payload_ty = substitute(payload, &subst);
                            payload_fns.push((payload_ty.clone(), self.dec_ref(&payload_ty)?));
                        }
                        variants.push((variant.name.clone(), payload_fns));
                    }
                    lines.push(format!("    *out = ({ctype}){{0}};"));
                    lines.push("    if (v->kind == J_STR) {".to_string());
                    for (variant, payloads) in &variants {
                        lines.push(format!(
                            "        if (j_str_eq(v, {})) {{",
                            c_literal(variant)
                        ));
                        if payloads.is_empty() {
                            lines.push(format!(
                                "            out->tag = {}; return true;",
                                variants
                                    .iter()
                                    .position(|(name, _)| name == variant)
                                    .unwrap_or(0)
                            ));
                        } else {
                            lines.push(format!(
                                "            return jfail(path, \"variant `{variant}` expects {} payload value(s)\");",
                                payloads.len()
                            ));
                        }
                        lines.push("        }".to_string());
                    }
                    lines.push("        return jfail(path, \"unknown variant\");".to_string());
                    lines.push("    }".to_string());
                    lines.push("    if (v->kind != J_OBJ || v->len != 1) return jfail(path, \"enum object must contain exactly one variant key\");".to_string());
                    lines.push("    JMember *variant = &v->members[0];".to_string());
                    for (index, (variant, payloads)) in variants.iter().enumerate() {
                        let variant_c = field(variant);
                        lines.push(format!(
                            "    if (j_member_key_eq(variant, {}, {})) {{",
                            c_literal(variant),
                            variant.len()
                        ));
                        if payloads.is_empty() {
                            lines.push(format!(
                                "        return jfail(path, \"variant `{variant}` has no payload; encode it as a string\");"
                            ));
                        } else if payloads.len() == 1 {
                            let (payload_ty, payload_fn) = &payloads[0];
                            lines.push(format!("        out->tag = {index};"));
                            let child = format!("jpath_field(path, {})", c_literal(variant));
                            if matches!(payload_ty, Ty::Unit) {
                                lines.push(format!(
                                    "        if (!{payload_fn}(variant->value, {child}, NULL)) return false;"
                                ));
                            } else {
                                lines.push(format!(
                                    "        if (!{payload_fn}(variant->value, {child}, &out->u.{variant_c})) return false;"
                                ));
                            }
                            lines.push("        return true;".to_string());
                        } else {
                            lines.push(format!("        out->tag = {index};"));
                            lines.push("        JVal *payload = variant->value;".to_string());
                            lines.push(
                                "        char *variant_path = jpath_field(path, ".to_string()
                                    + &c_literal(variant)
                                    + ");",
                            );
                            lines.push(format!(
                                "        if (payload->kind != J_ARR || payload->len != {}) return jfail(variant_path, \"variant payload arity mismatch\");",
                                payloads.len()
                            ));
                            for (pos, (payload_ty, payload_fn)) in payloads.iter().enumerate() {
                                let child = format!("jpath_index(variant_path, {pos})");
                                if matches!(payload_ty, Ty::Unit) {
                                    lines.push(format!(
                                        "        if (!{payload_fn}(payload->items[{pos}], {child}, NULL)) return false;"
                                    ));
                                } else {
                                    lines.push(format!(
                                        "        if (!{payload_fn}(payload->items[{pos}], {child}, &out->u.{variant_c}.value{pos})) return false;"
                                    ));
                                }
                            }
                            lines.push("        return true;".to_string());
                        }
                        lines.push("    }".to_string());
                    }
                    lines.push("    return jfail(path, \"unknown variant\");".to_string());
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
                lines.push("    (void)v; (void)path;".to_string());
                lines.push("    jb_puts(out, \"null\");".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Bool => {
                lines.push("    (void)path;".to_string());
                lines.push("    jb_puts(out, *v ? \"true\" : \"false\");".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Int => {
                lines.push("    (void)path;".to_string());
                lines.push("    jenc_i64(out, *v);".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Fixed(kind) => {
                lines.push("    (void)path;".to_string());
                match kind {
                    FixedInt::I128 => {
                        lines.push("    jenc_i128(out, *v);".to_string());
                    }
                    FixedInt::U128 => {
                        lines.push("    jenc_u128(out, *v);".to_string());
                    }
                    _ if kind.signed() => {
                        lines.push("    jenc_i64(out, (int64_t)(*v));".to_string());
                    }
                    _ => {
                        lines.push("    jenc_u64(out, (uint64_t)(*v));".to_string());
                    }
                }
                lines.push("    return true;".to_string());
            }
            Ty::Decimal => {
                lines.push("    (void)path;".to_string());
                lines.push("    char buffer[128];".to_string());
                lines.push(
                    "    if (!lt_decimal_format(*v, buffer, sizeof buffer)) return jfail(path, \"invalid Decimal\");"
                        .to_string(),
                );
                lines.push(
                    "    jb_put_quoted(out, (const uint8_t *)buffer, strlen(buffer));".to_string(),
                );
                lines.push("    return true;".to_string());
            }
            Ty::DecimalFixed { scale, width } => {
                lines.push("    (void)path;".to_string());
                let coef = match width {
                    DecimalWidth::I64 => "lt_i128_from_i64(v->coef)".to_string(),
                    DecimalWidth::I128 => "v->coef".to_string(),
                };
                lines.push(format!(
                    "    lt_utf8 text = lt_decimal_fx_disp({coef}, {scale});"
                ));
                lines.push("    jb_put_quoted(out, text.data, text.len);".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::JsonNumber => {
                lines.push(
                    "    if (!j_json_number_valid((const char *)v->data, v->len)) return jfail(path, \"invalid JsonNumber\");"
                        .to_string(),
                );
                lines.push("    jb_putn(out, (const char *)v->data, v->len);".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Str => {
                lines.push("    (void)path;".to_string());
                lines.push("    jb_put_quoted(out, v->data, v->len);".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Text(kind) => {
                lines.push("    (void)path;".to_string());
                match kind {
                    TextType::Ascii | TextType::Utf8 => {
                        lines.push("    jb_put_quoted(out, v->data, v->len);".to_string());
                    }
                    TextType::Utf16 => {
                        lines.push("    lt_utf8 text = lt_disp_utf16_utf8(*v);".to_string());
                        lines.push("    jb_put_quoted(out, text.data, text.len);".to_string());
                    }
                    TextType::Utf32 => {
                        lines.push("    lt_utf8 text = lt_disp_utf32_utf8(*v);".to_string());
                        lines.push("    jb_put_quoted(out, text.data, text.len);".to_string());
                    }
                }
                lines.push("    return true;".to_string());
            }
            Ty::Bytes => {
                lines.push("    (void)path;".to_string());
                lines.push("    jb_putc(out, '[');".to_string());
                lines.push("    for (size_t i = 0; i < v->len; i++) {".to_string());
                lines.push("        if (i > 0) jb_putc(out, ',');".to_string());
                lines.push("        char number[8];".to_string());
                lines.push(
                    "        snprintf(number, sizeof number, \"%u\", (unsigned)v->data[i]);"
                        .to_string(),
                );
                lines.push("        jb_puts(out, number);".to_string());
                lines.push("    }".to_string());
                lines.push("    jb_putc(out, ']');".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::List(inner) => {
                let inner_fn = self.enc_ref(inner)?;
                let elem = self.storage_type(inner)?;
                lines.push("    jb_putc(out, '[');".to_string());
                lines.push("    for (size_t i = 0; i < v->len; i++) {".to_string());
                lines.push("        if (i > 0) jb_putc(out, ',');".to_string());
                lines.push(format!(
                    "        const {elem} *item = (const {elem} *)(v->data + i * v->elem_size);"
                ));
                lines.push(format!(
                    "        if (!{inner_fn}(item, jpath_index(path, i), out)) return false;"
                ));
                lines.push("    }".to_string());
                lines.push("    jb_putc(out, ']');".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Set(inner) => {
                let inner_fn = self.enc_ref(inner)?;
                let elem = self.storage_type(inner)?;
                lines.push("    jb_putc(out, '[');".to_string());
                lines.push("    for (size_t i = 0; i < v->len; i++) {".to_string());
                lines.push("        if (i > 0) jb_putc(out, ',');".to_string());
                lines.push(format!(
                    "        const {elem} *item = (const {elem} *)(v->data + i * v->elem_size);"
                ));
                lines.push(format!(
                    "        if (!{inner_fn}(item, jpath_index(path, i), out)) return false;"
                ));
                lines.push("    }".to_string());
                lines.push("    jb_putc(out, ']');".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Map(key_ty, value_ty) => {
                let key_fn = self.enc_ref(key_ty)?;
                let value_fn = self.enc_ref(value_ty)?;
                let key_c = self.storage_type(key_ty)?;
                let value_c = self.storage_type(value_ty)?;
                lines.push("    jb_putc(out, '[');".to_string());
                lines.push("    for (size_t i = 0; i < v->len; i++) {".to_string());
                lines.push("        if (i > 0) jb_putc(out, ',');".to_string());
                lines.push("        jb_putc(out, '[');".to_string());
                lines.push("        char *entry_path = jpath_index(path, i);".to_string());
                lines.push(format!(
                    "        const {key_c} *key = (const {key_c} *)(v->keys + i * v->ksize);"
                ));
                lines.push(format!(
                    "        const {value_c} *item = (const {value_c} *)(v->vals + i * v->vsize);"
                ));
                lines.push(format!(
                    "        if (!{key_fn}(key, jpath_index(entry_path, 0), out)) return false;"
                ));
                lines.push("        jb_putc(out, ',');".to_string());
                lines.push(format!(
                    "        if (!{value_fn}(item, jpath_index(entry_path, 1), out)) return false;"
                ));
                lines.push("        jb_putc(out, ']');".to_string());
                lines.push("    }".to_string());
                lines.push("    jb_putc(out, ']');".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Dict(value_ty) => {
                let value_fn = self.enc_ref(value_ty)?;
                let value_c = self.storage_type(value_ty)?;
                lines.push("    jb_putc(out, '{');".to_string());
                lines.push("    for (size_t i = 0; i < v->len; i++) {".to_string());
                lines.push("        if (i > 0) jb_putc(out, ',');".to_string());
                lines.push("        const lt_utf8 *key = &v->keys[i];".to_string());
                lines.push("        jb_put_quoted(out, key->data, key->len);".to_string());
                lines.push("        jb_putc(out, ':');".to_string());
                lines.push(format!(
                    "        const {value_c} *item = (const {value_c} *)(v->vals + i * v->vsize);"
                ));
                lines.push(
                    "        char *child = jpath_field_n(path, (const char *)key->data, key->len);"
                        .to_string(),
                );
                lines.push(format!(
                    "        if (!{value_fn}(item, child, out)) return false;"
                ));
                lines.push("    }".to_string());
                lines.push("    jb_putc(out, '}');".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Array(inner, dims) => {
                let sub_fn = if dims.len() > 1 {
                    let sub = Ty::Array(inner.clone(), dims[1..].to_vec());
                    self.enc_ref(&sub)?
                } else {
                    self.enc_ref(inner)?
                };
                let first = dims.first().copied().unwrap_or(0);
                lines.push("    jb_putc(out, '[');".to_string());
                lines.push(format!("    for (size_t i = 0; i < {first}; i++) {{"));
                lines.push("        if (i > 0) jb_putc(out, ',');".to_string());
                lines.push(format!(
                    "        if (!{sub_fn}(&v->v[i], jpath_index(path, i), out)) return false;"
                ));
                lines.push("    }".to_string());
                lines.push("    jb_putc(out, ']');".to_string());
                lines.push("    return true;".to_string());
            }
            Ty::Option(inner) => {
                let inner_fn = self.enc_ref(inner)?;
                let inner_unit = matches!(inner.as_ref(), Ty::Unit);
                let tagged = encodes_null(inner);
                lines.push("    if (v->tag == 0) {".to_string());
                lines.push("        jb_puts(out, \"null\");".to_string());
                lines.push("        return true;".to_string());
                lines.push("    }".to_string());
                lines.push(
                    "    if (v->tag != 1) return jfail(path, \"invalid Option tag\");".to_string(),
                );
                if tagged {
                    lines.push("    jb_puts(out, \"{\\\"some\\\":\");".to_string());
                    if inner_unit {
                        lines.push(format!(
                            "    if (!{inner_fn}(NULL, path, out)) return false;"
                        ));
                    } else {
                        lines.push(format!(
                            "    if (!{inner_fn}(&v->value, path, out)) return false;"
                        ));
                    }
                    lines.push("    jb_putc(out, '}');".to_string());
                } else if inner_unit {
                    lines.push(format!(
                        "    if (!{inner_fn}(NULL, path, out)) return false;"
                    ));
                } else {
                    lines.push(format!(
                        "    if (!{inner_fn}(&v->value, path, out)) return false;"
                    ));
                }
                lines.push("    return true;".to_string());
            }
            Ty::Result(ok_ty, err_ty) => {
                let ok_fn = self.enc_ref(ok_ty)?;
                let err_fn = self.enc_ref(err_ty)?;
                let ok_unit = matches!(ok_ty.as_ref(), Ty::Unit);
                let err_unit = matches!(err_ty.as_ref(), Ty::Unit);
                lines.push("    if (v->tag == 0) {".to_string());
                lines.push("        jb_puts(out, \"{\\\"ok\\\":\");".to_string());
                if ok_unit {
                    lines.push(format!(
                        "        if (!{ok_fn}(NULL, path, out)) return false;"
                    ));
                } else {
                    lines.push(format!(
                        "        if (!{ok_fn}(&v->ok, path, out)) return false;"
                    ));
                }
                lines.push("        jb_putc(out, '}');".to_string());
                lines.push("        return true;".to_string());
                lines.push("    }".to_string());
                lines.push("    if (v->tag == 1) {".to_string());
                lines.push("        jb_puts(out, \"{\\\"err\\\":\");".to_string());
                if err_unit {
                    lines.push(format!(
                        "        if (!{err_fn}(NULL, path, out)) return false;"
                    ));
                } else {
                    lines.push(format!(
                        "        if (!{err_fn}(&v->err, path, out)) return false;"
                    ));
                }
                lines.push("        jb_putc(out, '}');".to_string());
                lines.push("        return true;".to_string());
                lines.push("    }".to_string());
                lines.push("    return jfail(path, \"invalid Result tag\");".to_string());
            }
            Ty::Named(name, args) => {
                if self.is_prelude_pair(name) {
                    if args.len() != 2 {
                        return Err(format!("Pair expects 2 type arguments, got {}", args.len()));
                    }
                    let first_fn = self.enc_ref(&args[0])?;
                    let second_fn = self.enc_ref(&args[1])?;
                    let first_c = field("first");
                    let second_c = field("second");
                    lines.push("    jb_putc(out, '[');".to_string());
                    if matches!(args[0], Ty::Unit) {
                        lines.push(format!(
                            "    if (!{first_fn}(NULL, jpath_index(path, 0), out)) return false;"
                        ));
                    } else {
                        lines.push(format!(
                            "    if (!{first_fn}(&v->{first_c}, jpath_index(path, 0), out)) return false;"
                        ));
                    }
                    lines.push("    jb_putc(out, ',');".to_string());
                    if matches!(args[1], Ty::Unit) {
                        lines.push(format!(
                            "    if (!{second_fn}(NULL, jpath_index(path, 1), out)) return false;"
                        ));
                    } else {
                        lines.push(format!(
                            "    if (!{second_fn}(&v->{second_c}, jpath_index(path, 1), out)) return false;"
                        ));
                    }
                    lines.push("    jb_putc(out, ']');".to_string());
                    lines.push("    return true;".to_string());
                } else if let Ok((decl, subst)) = self.lookup_struct(name, args) {
                    let mut field_specs = Vec::new();
                    for field_decl in &decl.fields {
                        let field_ty = substitute(&field_decl.ty, &subst);
                        let field_enc = self.enc_ref(&field_ty)?;
                        field_specs.push((
                            field_decl.name.clone(),
                            field(&field_decl.name),
                            field_ty,
                            field_enc,
                        ));
                    }
                    lines.push("    jb_putc(out, '{');".to_string());
                    for (index, (source, cfield, field_ty, field_enc)) in
                        field_specs.iter().enumerate()
                    {
                        if index > 0 {
                            lines.push("    jb_putc(out, ',');".to_string());
                        }
                        lines.push(format!(
                            "    jb_put_quoted(out, (const uint8_t *){}, {});",
                            c_literal(source),
                            source.len()
                        ));
                        lines.push("    jb_putc(out, ':');".to_string());
                        let child = format!("jpath_field(path, {})", c_literal(source));
                        if matches!(field_ty, Ty::Unit) {
                            lines.push(format!(
                                "    if (!{field_enc}(NULL, {child}, out)) return false;"
                            ));
                        } else {
                            lines.push(format!(
                                "    if (!{field_enc}(&v->{cfield}, {child}, out)) return false;"
                            ));
                        }
                    }
                    lines.push("    jb_putc(out, '}');".to_string());
                    lines.push("    return true;".to_string());
                } else if let Ok((decl, subst)) = self.lookup_enum(name, args) {
                    let mut variants = Vec::new();
                    for variant in &decl.variants {
                        let mut payload_fns = Vec::new();
                        for payload in &variant.payload {
                            let payload_ty = substitute(payload, &subst);
                            payload_fns.push((payload_ty.clone(), self.enc_ref(&payload_ty)?));
                        }
                        variants.push((variant.name.clone(), payload_fns));
                    }
                    lines.push("    switch (v->tag) {".to_string());
                    for (index, (variant, payloads)) in variants.iter().enumerate() {
                        let variant_c = field(variant);
                        lines.push(format!("    case {index}: {{"));
                        if payloads.is_empty() {
                            lines.push(format!(
                                "        jb_put_quoted(out, (const uint8_t *){}, {});",
                                c_literal(variant),
                                variant.len()
                            ));
                        } else if payloads.len() == 1 {
                            let (payload_ty, payload_fn) = &payloads[0];
                            let prefix = format!("{{\"{variant}\":");
                            lines.push(format!("        jb_puts(out, {});", c_literal(&prefix)));
                            if matches!(payload_ty, Ty::Unit) {
                                lines.push(format!(
                                    "        if (!{payload_fn}(NULL, path, out)) return false;"
                                ));
                            } else {
                                lines.push(format!(
                                    "        if (!{payload_fn}(&v->u.{variant_c}, path, out)) return false;"
                                ));
                            }
                            lines.push("        jb_putc(out, '}');".to_string());
                        } else {
                            let prefix = format!("{{\"{variant}\":[");
                            lines.push(format!("        jb_puts(out, {});", c_literal(&prefix)));
                            for (pos, (payload_ty, payload_fn)) in payloads.iter().enumerate() {
                                if pos > 0 {
                                    lines.push("        jb_putc(out, ',');".to_string());
                                }
                                let child = format!(
                                    "jpath_index(jpath_field(path, {}), {pos})",
                                    c_literal(variant)
                                );
                                if matches!(payload_ty, Ty::Unit) {
                                    lines.push(format!(
                                        "        if (!{payload_fn}(NULL, {child}, out)) return false;"
                                    ));
                                } else {
                                    lines.push(format!(
                                        "        if (!{payload_fn}(&v->u.{variant_c}.value{pos}, {child}, out)) return false;"
                                    ));
                                }
                            }
                            lines.push("        jb_puts(out, \"]}\");".to_string());
                        }
                        lines.push("        return true;".to_string());
                        lines.push("    }".to_string());
                    }
                    lines.push("    }".to_string());
                    lines.push("    return jfail(path, \"invalid enum tag\");".to_string());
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

const PRELUDE: &str = r##"/* --- JSON values ------------------------------------------------------- */
typedef enum { J_NULL, J_BOOL, J_NUM, J_STR, J_ARR, J_OBJ } JKind;
typedef struct JVal JVal;
typedef struct {
    char *key;
    size_t key_len;
    JVal *value;
} JMember;
struct JVal {
    JKind kind;
    bool boolean;
    const char *raw;
    size_t raw_len;
    char *str;
    size_t str_len;
    JVal **items;
    size_t len;
    JMember *members;
};

static void *j_alloc(size_t bytes) {
    void *ptr = malloc(bytes == 0 ? 1 : bytes);
    if (ptr == NULL) {
        fprintf(stderr, "lt: out of memory\n");
        exit(1);
    }
    return ptr;
}

static void *j_realloc(void *ptr, size_t bytes) {
    void *next = realloc(ptr, bytes == 0 ? 1 : bytes);
    if (next == NULL) {
        fprintf(stderr, "lt: out of memory\n");
        exit(1);
    }
    return next;
}

typedef struct {
    const char *p;
    size_t n;
    size_t i;
    char error[160];
} JParser;

static bool jp_fail(JParser *j, const char *message) {
    if (j->error[0] == '\0') {
        snprintf(j->error, sizeof j->error, "%s at byte %zu", message, j->i);
    }
    return false;
}

static void jp_ws(JParser *j) {
    while (j->i < j->n) {
        char c = j->p[j->i];
        if (c == ' ' || c == '\t' || c == '\n' || c == '\r') j->i++;
        else break;
    }
}

static bool jp_lit(JParser *j, const char *lit) {
    size_t n = strlen(lit);
    if (j->i + n > j->n || memcmp(j->p + j->i, lit, n) != 0) return false;
    j->i += n;
    return true;
}

static bool jp_hex4(JParser *j, uint32_t *out) {
    if (j->i + 4 > j->n) return jp_fail(j, "invalid escape");
    uint32_t v = 0;
    for (int k = 0; k < 4; k++) {
        char c = j->p[j->i + (size_t)k];
        v <<= 4;
        if (c >= '0' && c <= '9') v |= (uint32_t)(c - '0');
        else if (c >= 'a' && c <= 'f') v |= (uint32_t)(c - 'a' + 10);
        else if (c >= 'A' && c <= 'F') v |= (uint32_t)(c - 'A' + 10);
        else return jp_fail(j, "invalid escape");
    }
    j->i += 4;
    *out = v;
    return true;
}

static void jp_push_byte(unsigned char **buf, size_t *len, size_t *cap, unsigned char c) {
    if (*len == *cap) {
        *cap = *cap == 0 ? 32 : *cap * 2;
        *buf = (unsigned char *)j_realloc(*buf, *cap);
    }
    (*buf)[(*len)++] = c;
}

static void jp_push_utf8(unsigned char **buf, size_t *len, size_t *cap, uint32_t cp) {
    if (cp <= 0x7F) {
        jp_push_byte(buf, len, cap, (unsigned char)cp);
    } else if (cp <= 0x7FF) {
        jp_push_byte(buf, len, cap, (unsigned char)(0xC0 | (cp >> 6)));
        jp_push_byte(buf, len, cap, (unsigned char)(0x80 | (cp & 0x3F)));
    } else if (cp <= 0xFFFF) {
        jp_push_byte(buf, len, cap, (unsigned char)(0xE0 | (cp >> 12)));
        jp_push_byte(buf, len, cap, (unsigned char)(0x80 | ((cp >> 6) & 0x3F)));
        jp_push_byte(buf, len, cap, (unsigned char)(0x80 | (cp & 0x3F)));
    } else {
        jp_push_byte(buf, len, cap, (unsigned char)(0xF0 | (cp >> 18)));
        jp_push_byte(buf, len, cap, (unsigned char)(0x80 | ((cp >> 12) & 0x3F)));
        jp_push_byte(buf, len, cap, (unsigned char)(0x80 | ((cp >> 6) & 0x3F)));
        jp_push_byte(buf, len, cap, (unsigned char)(0x80 | (cp & 0x3F)));
    }
}

static bool jp_string(JParser *j, char **out, size_t *out_len) {
    if (j->i >= j->n || j->p[j->i] != '"') return jp_fail(j, "expected string");
    j->i++;
    unsigned char *buf = NULL;
    size_t len = 0;
    size_t cap = 0;
    for (;;) {
        if (j->i >= j->n) return jp_fail(j, "unterminated string");
        unsigned char c = (unsigned char)j->p[j->i++];
        if (c == '"') break;
        if (c < 0x20) return jp_fail(j, "control character in string");
        if (c != '\\') {
            jp_push_byte(&buf, &len, &cap, c);
            continue;
        }
        if (j->i >= j->n) return jp_fail(j, "unterminated escape");
        char e = j->p[j->i++];
        switch (e) {
        case '"': jp_push_byte(&buf, &len, &cap, '"'); break;
        case '\\': jp_push_byte(&buf, &len, &cap, '\\'); break;
        case '/': jp_push_byte(&buf, &len, &cap, '/'); break;
        case 'b': jp_push_byte(&buf, &len, &cap, '\b'); break;
        case 'f': jp_push_byte(&buf, &len, &cap, '\f'); break;
        case 'n': jp_push_byte(&buf, &len, &cap, '\n'); break;
        case 'r': jp_push_byte(&buf, &len, &cap, '\r'); break;
        case 't': jp_push_byte(&buf, &len, &cap, '\t'); break;
        case 'u': {
            uint32_t cp = 0;
            if (!jp_hex4(j, &cp)) return false;
            if (cp >= 0xD800 && cp <= 0xDBFF) {
                if (j->i + 2 > j->n || j->p[j->i] != '\\' || j->p[j->i + 1] != 'u') {
                    return jp_fail(j, "unpaired surrogate");
                }
                j->i += 2;
                uint32_t low = 0;
                if (!jp_hex4(j, &low)) return false;
                if (low < 0xDC00 || low > 0xDFFF) return jp_fail(j, "unpaired surrogate");
                cp = 0x10000u + (((cp - 0xD800u) << 10) | (low - 0xDC00u));
            } else if (cp >= 0xDC00 && cp <= 0xDFFF) {
                return jp_fail(j, "unpaired surrogate");
            }
            jp_push_utf8(&buf, &len, &cap, cp);
            break;
        }
        default: return jp_fail(j, "invalid escape");
        }
    }
    char *text = (char *)j_alloc(len + 1);
    if (len > 0) memcpy(text, buf, len);
    text[len] = '\0';
    if (buf != NULL) free(buf);
    *out = text;
    *out_len = len;
    return true;
}

static bool jp_number(JParser *j, JVal **out) {
    size_t start = j->i;
    if (j->i < j->n && j->p[j->i] == '-') j->i++;
    if (j->i >= j->n) return jp_fail(j, "invalid number");
    if (j->p[j->i] == '0') {
        j->i++;
        if (j->i < j->n && j->p[j->i] >= '0' && j->p[j->i] <= '9') {
            return jp_fail(j, "leading zero in number");
        }
    } else if (j->p[j->i] >= '1' && j->p[j->i] <= '9') {
        j->i++;
        while (j->i < j->n && j->p[j->i] >= '0' && j->p[j->i] <= '9') j->i++;
    } else {
        return jp_fail(j, "invalid number");
    }
    if (j->i < j->n && j->p[j->i] == '.') {
        j->i++;
        size_t digits = j->i;
        while (j->i < j->n && j->p[j->i] >= '0' && j->p[j->i] <= '9') j->i++;
        if (j->i == digits) return jp_fail(j, "invalid number fraction");
    }
    if (j->i < j->n && (j->p[j->i] == 'e' || j->p[j->i] == 'E')) {
        j->i++;
        if (j->i < j->n && (j->p[j->i] == '+' || j->p[j->i] == '-')) j->i++;
        size_t digits = j->i;
        while (j->i < j->n && j->p[j->i] >= '0' && j->p[j->i] <= '9') j->i++;
        if (j->i == digits) return jp_fail(j, "invalid number exponent");
    }
    JVal *v = (JVal *)j_alloc(sizeof(JVal));
    memset(v, 0, sizeof(JVal));
    v->kind = J_NUM;
    v->raw = j->p + start;
    v->raw_len = j->i - start;
    *out = v;
    return true;
}

static bool jp_value(JParser *j, JVal **out);

static bool jp_array(JParser *j, JVal **out) {
    j->i++;
    JVal *v = (JVal *)j_alloc(sizeof(JVal));
    memset(v, 0, sizeof(JVal));
    v->kind = J_ARR;
    jp_ws(j);
    if (j->i < j->n && j->p[j->i] == ']') {
        j->i++;
        *out = v;
        return true;
    }
    size_t cap = 0;
    for (;;) {
        JVal *item = NULL;
        if (!jp_value(j, &item)) return false;
        if (v->len == cap) {
            cap = cap == 0 ? 8 : cap * 2;
            v->items = (JVal **)j_realloc(v->items, cap * sizeof(JVal *));
        }
        v->items[v->len++] = item;
        jp_ws(j);
        if (j->i < j->n && j->p[j->i] == ',') {
            j->i++;
            continue;
        }
        if (j->i < j->n && j->p[j->i] == ']') {
            j->i++;
            *out = v;
            return true;
        }
        return jp_fail(j, "expected `,` or `]`");
    }
}

static bool jp_object(JParser *j, JVal **out) {
    j->i++;
    JVal *v = (JVal *)j_alloc(sizeof(JVal));
    memset(v, 0, sizeof(JVal));
    v->kind = J_OBJ;
    jp_ws(j);
    if (j->i < j->n && j->p[j->i] == '}') {
        j->i++;
        *out = v;
        return true;
    }
    size_t cap = 0;
    for (;;) {
        jp_ws(j);
        char *key = NULL;
        size_t key_len = 0;
        if (!jp_string(j, &key, &key_len)) return false;
        jp_ws(j);
        if (j->i >= j->n || j->p[j->i] != ':') return jp_fail(j, "expected `:`");
        j->i++;
        JVal *value = NULL;
        if (!jp_value(j, &value)) return false;
        if (v->len == cap) {
            cap = cap == 0 ? 8 : cap * 2;
            v->members = (JMember *)j_realloc(v->members, cap * sizeof(JMember));
        }
        v->members[v->len].key = key;
        v->members[v->len].key_len = key_len;
        v->members[v->len].value = value;
        v->len++;
        jp_ws(j);
        if (j->i < j->n && j->p[j->i] == ',') {
            j->i++;
            continue;
        }
        if (j->i < j->n && j->p[j->i] == '}') {
            j->i++;
            *out = v;
            return true;
        }
        return jp_fail(j, "expected `,` or `}`");
    }
}

static bool jp_value(JParser *j, JVal **out) {
    jp_ws(j);
    if (j->i >= j->n) return jp_fail(j, "unexpected end of input");
    char c = j->p[j->i];
    if (c == 'n') {
        if (!jp_lit(j, "null")) return jp_fail(j, "invalid literal");
        JVal *v = (JVal *)j_alloc(sizeof(JVal));
        memset(v, 0, sizeof(JVal));
        v->kind = J_NULL;
        *out = v;
        return true;
    }
    if (c == 't') {
        if (!jp_lit(j, "true")) return jp_fail(j, "invalid literal");
        JVal *v = (JVal *)j_alloc(sizeof(JVal));
        memset(v, 0, sizeof(JVal));
        v->kind = J_BOOL;
        v->boolean = true;
        *out = v;
        return true;
    }
    if (c == 'f') {
        if (!jp_lit(j, "false")) return jp_fail(j, "invalid literal");
        JVal *v = (JVal *)j_alloc(sizeof(JVal));
        memset(v, 0, sizeof(JVal));
        v->kind = J_BOOL;
        v->boolean = false;
        *out = v;
        return true;
    }
    if (c == '"') {
        char *text = NULL;
        size_t len = 0;
        if (!jp_string(j, &text, &len)) return false;
        JVal *v = (JVal *)j_alloc(sizeof(JVal));
        memset(v, 0, sizeof(JVal));
        v->kind = J_STR;
        v->str = text;
        v->str_len = len;
        *out = v;
        return true;
    }
    if (c == '[') return jp_array(j, out);
    if (c == '{') return jp_object(j, out);
    if (c == '-' || (c >= '0' && c <= '9')) return jp_number(j, out);
    return jp_fail(j, "unexpected token");
}

static bool jp_parse_all(JParser *j, JVal **out) {
    jp_ws(j);
    if (!jp_value(j, out)) return false;
    jp_ws(j);
    if (j->i != j->n) return jp_fail(j, "trailing data after JSON value");
    return true;
}

static bool jfail(const char *path, const char *message) {
    fprintf(stderr, "lt: %s: %s\n", path, message);
    return false;
}

static char *jpath_index(const char *path, size_t index) {
    size_t n = strlen(path) + 32;
    char *out = (char *)j_alloc(n);
    snprintf(out, n, "%s[%zu]", path, index);
    return out;
}

static char *jpath_field(const char *path, const char *field_name) {
    size_t n = strlen(path) + strlen(field_name) + 2;
    char *out = (char *)j_alloc(n);
    snprintf(out, n, "%s.%s", path, field_name);
    return out;
}

static char *jpath_field_n(const char *path, const char *field_name, size_t len) {
    size_t plen = strlen(path);
    char *out = (char *)j_alloc(plen + len + 2);
    memcpy(out, path, plen);
    out[plen] = '.';
    if (len > 0) memcpy(out + plen + 1, field_name, len);
    out[plen + 1 + len] = '\0';
    return out;
}

static bool j_key_eq(const JMember *member, const char *key) {
    size_t n = strlen(key);
    return member->key_len == n && (n == 0 || memcmp(member->key, key, n) == 0);
}

static bool j_member_key_eq(const JMember *member, const char *key, size_t key_len) {
    return member->key_len == key_len &&
           (key_len == 0 || memcmp(member->key, key, key_len) == 0);
}

static bool j_obj_map(const JVal *v, const char *path, const char *const *allowed,
                      size_t count, JVal **out) {
    if (v->kind != J_OBJ) return jfail(path, "expected object");
    for (size_t i = 0; i < v->len; i++) {
        const JMember *member = &v->members[i];
        size_t found = (size_t)-1;
        for (size_t a = 0; a < count; a++) {
            if (j_key_eq(member, allowed[a])) {
                found = a;
                break;
            }
        }
        if (found == (size_t)-1) {
            fprintf(stderr, "lt: %s.%s: unknown field `%s`\n", path, member->key,
                    member->key);
            return false;
        }
        if (out != NULL) {
            if (out[found] != NULL) {
                fprintf(stderr, "lt: %s.%s: duplicate field `%s`\n", path, member->key,
                        member->key);
                return false;
            }
            out[found] = member->value;
        }
    }
    for (size_t a = 0; a < count; a++) {
        if (out == NULL || out[a] == NULL) {
            fprintf(stderr, "lt: %s.%s: missing required field `%s`\n", path, allowed[a],
                    allowed[a]);
            return false;
        }
    }
    return true;
}

static bool j_obj_single(const JVal *v, const char *path, const char *key, JVal **out) {
    if (v->kind != J_OBJ) return jfail(path, "expected object");
    if (v->len != 1) return jfail(path, "expected object with exactly one key");
    if (!j_key_eq(&v->members[0], key)) {
        fprintf(stderr, "lt: %s: expected key `%s`\n", path, key);
        return false;
    }
    *out = v->members[0].value;
    return true;
}

static bool j_obj_check_unique(const JVal *v, const char *path) {
    for (size_t i = 0; i < v->len; i++) {
        for (size_t k = 0; k < i; k++) {
            if (v->members[i].key_len == v->members[k].key_len &&
                (v->members[i].key_len == 0 ||
                 memcmp(v->members[i].key, v->members[k].key, v->members[i].key_len) == 0)) {
                fprintf(stderr, "lt: %s.%s: duplicate object key `%s`\n", path,
                        v->members[i].key, v->members[i].key);
                return false;
            }
        }
    }
    return true;
}

static bool j_str_eq(const JVal *v, const char *text) {
    if (v->kind != J_STR) return false;
    size_t n = strlen(text);
    return v->str_len == n && (n == 0 || memcmp(v->str, text, n) == 0);
}

typedef struct {
    char *data;
    size_t len;
    size_t cap;
} JBuf;

static void jb_putc(JBuf *buf, char c) {
    if (buf->len == buf->cap) {
        buf->cap = buf->cap == 0 ? 64 : buf->cap * 2;
        buf->data = (char *)j_realloc(buf->data, buf->cap);
    }
    buf->data[buf->len++] = c;
}

static void jb_putn(JBuf *buf, const char *data, size_t len) {
    for (size_t i = 0; i < len; i++) jb_putc(buf, data[i]);
}

static void jb_puts(JBuf *buf, const char *text) {
    jb_putn(buf, text, strlen(text));
}

static void jb_put_quoted(JBuf *buf, const uint8_t *data, size_t len) {
    static const char *hex = "0123456789abcdef";
    jb_putc(buf, '"');
    for (size_t i = 0; i < len; i++) {
        unsigned char c = data[i];
        switch (c) {
        case '"': jb_puts(buf, "\\\""); break;
        case '\\': jb_puts(buf, "\\\\"); break;
        case '\b': jb_puts(buf, "\\b"); break;
        case '\f': jb_puts(buf, "\\f"); break;
        case '\n': jb_puts(buf, "\\n"); break;
        case '\r': jb_puts(buf, "\\r"); break;
        case '\t': jb_puts(buf, "\\t"); break;
        default:
            if (c < 0x20) {
                jb_puts(buf, "\\u00");
                jb_putc(buf, hex[(c >> 4) & 0xF]);
                jb_putc(buf, hex[c & 0xF]);
            } else {
                jb_putc(buf, (char)c);
            }
            break;
        }
    }
    jb_putc(buf, '"');
}

static char *j_read_stdin(size_t *out_len) {
    size_t cap = 8192;
    size_t len = 0;
    char *data = (char *)j_alloc(cap);
    for (;;) {
        if (len == cap) {
            cap *= 2;
            data = (char *)j_realloc(data, cap);
        }
        size_t got = fread(data + len, 1, cap - len, stdin);
        len += got;
        if (got == 0) {
            if (ferror(stdin)) {
                free(data);
                return NULL;
            }
            break;
        }
    }
    *out_len = len;
    return data;
}

static bool jint_text(const JVal *v, const char *path, const char **out_text, size_t *out_len) {
    const char *text = NULL;
    size_t len = 0;
    if (v->kind == J_STR) {
        text = v->str;
        len = v->str_len;
    } else if (v->kind == J_NUM) {
        text = v->raw;
        len = v->raw_len;
    } else {
        return jfail(path, "expected integer as decimal string or JSON number");
    }
    if (len == 0) return jfail(path, "expected an exact integer");
    size_t i = 0;
    if (text[0] == '-') i++;
    if (i == len) return jfail(path, "expected an exact integer");
    for (; i < len; i++) {
        if (text[i] < '0' || text[i] > '9') return jfail(path, "expected an exact integer");
    }
    *out_text = text;
    *out_len = len;
    return true;
}

static bool u128_mul10_add(lt_u128 *value, uint32_t digit) {
    uint64_t lo = value->lo;
    uint64_t lo_lo = lo & 0xffffffffULL;
    uint64_t lo_hi = lo >> 32;
    uint64_t p0 = lo_lo * 10ULL + (uint64_t)digit;
    uint64_t p1 = lo_hi * 10ULL + (p0 >> 32);
    uint64_t new_lo = (p0 & 0xffffffffULL) | (p1 << 32);
    uint64_t carry = p1 >> 32;
    uint64_t hi = value->hi;
    uint64_t hi_lo = hi & 0xffffffffULL;
    uint64_t hi_hi = hi >> 32;
    uint64_t q0 = hi_lo * 10ULL + carry;
    uint64_t q1 = hi_hi * 10ULL + (q0 >> 32);
    if (q1 > 0xffffffffULL) return false;
    value->lo = new_lo;
    value->hi = (q0 & 0xffffffffULL) | (q1 << 32);
    return true;
}

static bool jparse_mag(const char *text, size_t len, bool *negative, lt_u128 *out) {
    size_t i = 0;
    bool neg = false;
    if (i < len && text[i] == '-') {
        neg = true;
        i++;
    }
    lt_u128 value = {0, 0};
    for (; i < len; i++) {
        if (text[i] < '0' || text[i] > '9') return false;
        if (!u128_mul10_add(&value, (uint32_t)(text[i] - '0'))) return false;
    }
    *negative = neg;
    *out = value;
    return true;
}

static int u128_cmp(lt_u128 a, lt_u128 b) {
    if (a.hi < b.hi) return -1;
    if (a.hi > b.hi) return 1;
    if (a.lo < b.lo) return -1;
    if (a.lo > b.lo) return 1;
    return 0;
}

static bool jdec_signed_bits(const JVal *v, const char *path, int bits, int64_t *out) {
    const char *text = NULL;
    size_t len = 0;
    bool neg = false;
    lt_u128 mag = {0, 0};
    if (!jint_text(v, path, &text, &len)) return false;
    if (!jparse_mag(text, len, &neg, &mag)) return jfail(path, "integer out of range");
    if (mag.hi != 0) return jfail(path, "integer out of range");
    uint64_t limit = bits == 64 ? (1ULL << 63) : (1ULL << (bits - 1));
    if (neg) {
        if (mag.lo > limit) return jfail(path, "integer out of range");
        if (mag.lo == 0) {
            *out = 0;
            return true;
        }
        if (bits == 64 && mag.lo == (1ULL << 63)) {
            *out = INT64_MIN;
            return true;
        }
        *out = -(int64_t)mag.lo;
    } else {
        if (mag.lo > limit - 1) return jfail(path, "integer out of range");
        *out = (int64_t)mag.lo;
    }
    return true;
}

static bool jdec_unsigned_bits(const JVal *v, const char *path, int bits, uint64_t *out) {
    const char *text = NULL;
    size_t len = 0;
    bool neg = false;
    lt_u128 mag = {0, 0};
    if (!jint_text(v, path, &text, &len)) return false;
    if (!jparse_mag(text, len, &neg, &mag)) return jfail(path, "integer out of range");
    if (mag.hi != 0) return jfail(path, "integer out of range");
    if (neg && mag.lo != 0) return jfail(path, "integer out of range");
    uint64_t maxv = bits == 64 ? UINT64_MAX : ((1ULL << bits) - 1);
    if (mag.lo > maxv) return jfail(path, "integer out of range");
    *out = mag.lo;
    return true;
}

static bool jdec_i128(const JVal *v, const char *path, lt_i128 *out) {
    const char *text = NULL;
    size_t len = 0;
    bool neg = false;
    lt_u128 mag = {0, 0};
    if (!jint_text(v, path, &text, &len)) return false;
    if (!jparse_mag(text, len, &neg, &mag)) return jfail(path, "integer out of range");
    lt_u128 max_pos = {UINT64_MAX, 0x7fffffffffffffffULL};
    lt_u128 min_mag = {0ULL, 0x8000000000000000ULL};
    if (neg) {
        if (u128_cmp(mag, min_mag) > 0) return jfail(path, "integer out of range");
    } else if (u128_cmp(mag, max_pos) > 0) {
        return jfail(path, "integer out of range");
    }
    lt_u128 bits = mag;
    if (neg) {
        bits.lo = 0ULL - mag.lo;
        bits.hi = ~mag.hi + (bits.lo == 0 ? 1ULL : 0ULL);
    }
    out->lo = bits.lo;
    out->hi = bits.hi;
    return true;
}

static bool jdec_u128(const JVal *v, const char *path, lt_u128 *out) {
    const char *text = NULL;
    size_t len = 0;
    bool neg = false;
    lt_u128 mag = {0, 0};
    if (!jint_text(v, path, &text, &len)) return false;
    if (!jparse_mag(text, len, &neg, &mag)) return jfail(path, "integer out of range");
    if (neg && (mag.lo != 0 || mag.hi != 0)) return jfail(path, "integer out of range");
    out->lo = mag.lo;
    out->hi = mag.hi;
    return true;
}

static bool jdec_byte(const JVal *v, const char *path, uint8_t *out) {
    if (v->kind != J_NUM) return jfail(path, "expected byte integer");
    const char *text = v->raw;
    size_t len = v->raw_len;
    if (len == 0) return jfail(path, "expected byte integer");
    size_t i = 0;
    if (text[0] == '-') i++;
    if (i == len) return jfail(path, "expected byte integer");
    for (; i < len; i++) {
        if (text[i] < '0' || text[i] > '9') return jfail(path, "expected byte integer");
    }
    bool neg = false;
    lt_u128 mag = {0, 0};
    if (!jparse_mag(text, len, &neg, &mag)) return jfail(path, "byte out of range");
    if (mag.hi != 0) return jfail(path, "byte out of range");
    if (neg && mag.lo != 0) return jfail(path, "byte out of range");
    if (mag.lo > 255ULL) return jfail(path, "byte out of range");
    *out = (uint8_t)mag.lo;
    return true;
}

static uint32_t u128_div10(lt_u128 *value) {
    uint32_t words[4];
    words[0] = (uint32_t)(value->lo & 0xffffffffULL);
    words[1] = (uint32_t)(value->lo >> 32);
    words[2] = (uint32_t)(value->hi & 0xffffffffULL);
    words[3] = (uint32_t)(value->hi >> 32);
    uint64_t rem = 0;
    for (int i = 3; i >= 0; i--) {
        uint64_t cur = (rem << 32) | (uint64_t)words[i];
        words[i] = (uint32_t)(cur / 10ULL);
        rem = cur % 10ULL;
    }
    value->lo = (uint64_t)words[0] | ((uint64_t)words[1] << 32);
    value->hi = (uint64_t)words[2] | ((uint64_t)words[3] << 32);
    return (uint32_t)rem;
}

static void jenc_i64(JBuf *out, int64_t value) {
    char tmp[32];
    snprintf(tmp, sizeof tmp, "%lld", (long long)value);
    jb_putc(out, '"');
    jb_puts(out, tmp);
    jb_putc(out, '"');
}

static void jenc_u64(JBuf *out, uint64_t value) {
    char tmp[32];
    snprintf(tmp, sizeof tmp, "%llu", (unsigned long long)value);
    jb_putc(out, '"');
    jb_puts(out, tmp);
    jb_putc(out, '"');
}

static void jenc_u128_digits(JBuf *out, lt_u128 mag) {
    char tmp[48];
    size_t n = 0;
    if (mag.lo == 0 && mag.hi == 0) {
        tmp[n++] = '0';
    } else {
        while (mag.lo != 0 || mag.hi != 0) {
            tmp[n++] = (char)('0' + u128_div10(&mag));
        }
    }
    while (n > 0) jb_putc(out, tmp[--n]);
}

static void jenc_i128(JBuf *out, lt_i128 value) {
    bool neg = (value.hi >> 63) != 0;
    lt_u128 mag = {value.lo, value.hi};
    if (neg) {
        mag.lo = 0ULL - mag.lo;
        mag.hi = ~mag.hi + (mag.lo == 0 ? 1ULL : 0ULL);
    }
    jb_putc(out, '"');
    if (neg) jb_putc(out, '-');
    jenc_u128_digits(out, mag);
    jb_putc(out, '"');
}

static void jenc_u128(JBuf *out, lt_u128 value) {
    jb_putc(out, '"');
    jenc_u128_digits(out, value);
    jb_putc(out, '"');
}

static bool j_json_number_valid(const char *text, size_t len) {
    size_t i = 0;
    if (len == 0) return false;
    if (text[i] == '-') i++;
    if (i >= len) return false;
    if (text[i] == '0') {
        i++;
        if (i < len && text[i] >= '0' && text[i] <= '9') return false;
    } else if (text[i] >= '1' && text[i] <= '9') {
        i++;
        while (i < len && text[i] >= '0' && text[i] <= '9') i++;
    } else {
        return false;
    }
    if (i < len && text[i] == '.') {
        i++;
        size_t start = i;
        while (i < len && text[i] >= '0' && text[i] <= '9') i++;
        if (i == start) return false;
    }
    if (i < len && (text[i] == 'e' || text[i] == 'E')) {
        i++;
        if (i < len && (text[i] == '+' || text[i] == '-')) i++;
        size_t start = i;
        while (i < len && text[i] >= '0' && text[i] <= '9') i++;
        if (i == start) return false;
    }
    return i == len;
}

static bool j_decimal_text(const JVal *v, const char *path, const char **out, size_t *out_len) {
    if (v->kind == J_STR) {
        *out = v->str;
        *out_len = v->str_len;
        return true;
    }
    if (v->kind == J_NUM) {
        *out = v->raw;
        *out_len = v->raw_len;
        return true;
    }
    return jfail(path, "expected decimal string or JSON number");
}

static bool jdec_utf8(const JVal *v, const char *path, lt_utf8 *out) {
    if (v->kind != J_STR) return jfail(path, "expected string");
    out->data = (const uint8_t *)v->str;
    out->len = v->str_len;
    return true;
}

static bool jdec_ascii(const JVal *v, const char *path, lt_ascii *out) {
    if (v->kind != J_STR) return jfail(path, "expected string");
    for (size_t i = 0; i < v->str_len; i++) {
        if ((unsigned char)v->str[i] > 0x7F) {
            return jfail(path, "Ascii contains a non-ASCII code point");
        }
    }
    out->data = (const uint8_t *)v->str;
    out->len = v->str_len;
    return true;
}

static bool j_utf8_next(const uint8_t *data, size_t len, size_t *pos, uint32_t *cp) {
    if (*pos >= len) return false;
    uint8_t lead = data[(*pos)++];
    if (lead < 0x80) {
        *cp = lead;
        return true;
    }
    int need = 0;
    uint32_t value = 0;
    uint32_t min = 0;
    if ((lead & 0xE0) == 0xC0) { need = 1; value = lead & 0x1F; min = 0x80; }
    else if ((lead & 0xF0) == 0xE0) { need = 2; value = lead & 0x0F; min = 0x800; }
    else if ((lead & 0xF8) == 0xF0) { need = 3; value = lead & 0x07; min = 0x10000; }
    else return false;
    if (len - *pos < (size_t)need) return false;
    for (int i = 0; i < need; i++) {
        uint8_t next = data[(*pos)++];
        if ((next & 0xC0) != 0x80) return false;
        value = (value << 6) | (uint32_t)(next & 0x3F);
    }
    if (value < min || value > 0x10FFFF || (value >= 0xD800 && value <= 0xDFFF)) return false;
    *cp = value;
    return true;
}

static bool jdec_utf16(const JVal *v, const char *path, lt_utf16 *out) {
    if (v->kind != J_STR) return jfail(path, "expected string");
    uint16_t *units = (uint16_t *)lt_alloc((v->str_len * 2 + 1) * sizeof(uint16_t));
    size_t count = 0;
    size_t pos = 0;
    while (pos < v->str_len) {
        uint32_t cp = 0;
        if (!j_utf8_next((const uint8_t *)v->str, v->str_len, &pos, &cp)) {
            return jfail(path, "invalid Utf16 text");
        }
        if (cp <= 0xFFFF) {
            units[count++] = (uint16_t)cp;
        } else {
            cp -= 0x10000;
            units[count++] = (uint16_t)(0xD800 + (cp >> 10));
            units[count++] = (uint16_t)(0xDC00 + (cp & 0x3FF));
        }
    }
    out->data = units;
    out->len = count;
    return true;
}

static bool jdec_utf32(const JVal *v, const char *path, lt_utf32 *out) {
    if (v->kind != J_STR) return jfail(path, "expected string");
    uint32_t *units = (uint32_t *)lt_alloc((v->str_len + 1) * sizeof(uint32_t));
    size_t count = 0;
    size_t pos = 0;
    while (pos < v->str_len) {
        uint32_t cp = 0;
        if (!j_utf8_next((const uint8_t *)v->str, v->str_len, &pos, &cp)) {
            return jfail(path, "invalid Utf32 text");
        }
        units[count++] = cp;
    }
    out->data = units;
    out->len = count;
    return true;
}
"##;
