//! Standalone Go runner generation for `lt call --target go`.

use std::collections::{BTreeSet, HashMap, HashSet};

use lt_hir::types::substitute;
use lt_hir::{FixedInt, TextType, Ty, TypeName};
use lt_ir::{IrEnum, IrModule, IrProgram, IrStruct, RunnerTarget};

use crate::go::{
    call_binding_symbol, call_fn_symbol, call_struct_symbol, field_name, go_fixed_type,
};
use crate::EmittedFile;

pub const RUNNER_PATH: &str = "_lt_runner/main.go";

fn q(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn path_field(path: &str, field: &str) -> String {
    format!("({path}) + {}", q(&format!(".{field}")))
}

fn encodes_null(ty: &Ty) -> bool {
    matches!(ty, Ty::Option(_) | Ty::Unit)
}

fn native_key(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Int
            | Ty::Fixed(_)
            | Ty::Bool
            | Ty::Str
            | Ty::JsonNumber
            | Ty::Text(TextType::Ascii | TextType::Utf8)
    )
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

fn fixed_bounds(kind: FixedInt) -> (String, String) {
    let bits = kind.bits();
    if kind.signed() {
        if bits == 128 {
            (i128::MIN.to_string(), i128::MAX.to_string())
        } else {
            let min = -(1i128 << (bits - 1));
            let max = (1i128 << (bits - 1)) - 1;
            (min.to_string(), max.to_string())
        }
    } else if bits == 128 {
        (0.to_string(), u128::MAX.to_string())
    } else {
        let max = (1u128 << bits) - 1;
        (0.to_string(), max.to_string())
    }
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
            let symbol = call_fn_symbol(program, module_ref, index)?;
            let args: Vec<String> = params
                .iter()
                .enumerate()
                .map(|(index, _)| format!("__arg{index}"))
                .collect();
            let call = format!("m{}.{}({})", module_ref.id, symbol, args.join(", "));
            (params, function.ret.clone(), call)
        }
        RunnerTarget::Binding(index) => {
            let binding = module_ref.bindings.get(index).ok_or_else(|| {
                format!(
                    "binding index {index} is out of range in module `{}`",
                    module_ref.name
                )
            })?;
            let symbol = call_binding_symbol(program, module_ref, index)?;
            let call = format!("m{}.{}", module_ref.id, symbol);
            (Vec::new(), binding.ty.clone(), call)
        }
    };

    let mut codegen = RunnerCodegen {
        program,
        used_modules: BTreeSet::new(),
        dec_ids: HashMap::new(),
        dec_defs: Vec::new(),
        enc_ids: HashMap::new(),
        enc_defs: Vec::new(),
        temp: 0,
    };
    codegen.used_modules.insert(module_ref.id);

    let mut visiting = HashSet::new();
    for (_, ty) in &params {
        codegen.ensure_supported(ty, &mut visiting)?;
    }
    codegen.ensure_supported(&ret_ty, &mut visiting)?;

    let mut param_refs = Vec::new();
    for (name, ty) in &params {
        param_refs.push((name.clone(), codegen.dec_ref(ty)?));
    }
    let ret_ref = codegen.enc_ref(&ret_ty)?;

    let mut main_body = String::new();
    main_body.push_str("  raw, err := io.ReadAll(os.Stdin)\n");
    main_body.push_str("  if err != nil {\n    __jFail(\"$\", err.Error())\n  }\n");
    main_body.push_str("  root := __jParse(string(raw))\n");
    let param_names: Vec<String> = params.iter().map(|(name, _)| q(name)).collect();
    main_body.push_str(&format!(
        "  args := __jObjMap(root, \"$\", []string{{{}}})\n",
        param_names.join(", ")
    ));
    main_body.push_str("  _ = args\n");
    for (index, (name, dec_fn)) in param_refs.iter().enumerate() {
        main_body.push_str(&format!(
            "  __arg{index} := {dec_fn}(args[{}], {})\n",
            q(name),
            q(&format!("$.{name}"))
        ));
    }
    if matches!(ret_ty, Ty::Unit) {
        match target {
            RunnerTarget::Function(_) => main_body.push_str(&format!("  {call_expr}\n")),
            RunnerTarget::Binding(_) => main_body.push_str(&format!("  _ = {call_expr}\n")),
        }
        main_body.push_str("  var out __jval\n");
    } else {
        main_body.push_str(&format!("  result := {call_expr}\n"));
        main_body.push_str(&format!("  out := {ret_ref}(result, \"$\")\n"));
    }
    main_body.push_str("  os.Stdout.WriteString(__jWrite(out) + \"\\n\")\n");

    let mut imports = String::new();
    imports.push_str(
        "import (\n\t\"encoding/json\"\n\t\"fmt\"\n\t\"io\"\n\t\"math/big\"\n\t\"os\"\n\t\"sort\"\n\t\"strings\"\n\t\"unicode/utf16\"\n\n\tlt \"linguatungga/lt\"\n",
    );
    for id in &codegen.used_modules {
        let path_name = program
            .names
            .get(*id)
            .cloned()
            .or_else(|| {
                program
                    .modules
                    .iter()
                    .find(|candidate| candidate.id == *id)
                    .map(|candidate| candidate.name.clone())
            })
            .ok_or_else(|| format!("cannot resolve module index {id} for runner import"))?;
        imports.push_str(&format!("\tm{id} \"linguatungga/gen/{path_name}\"\n"));
    }
    imports.push_str(")\n\n");

    let needs_i128 = codegen
        .dec_defs
        .iter()
        .chain(codegen.enc_defs.iter())
        .any(|def| {
            def.contains("lt.I128")
                || def.contains("lt.U128")
                || def.contains("__jBigToI128")
                || def.contains("__jBigToU128")
        });

    let mut contents = String::new();
    contents.push_str("// Generated by Lingua Tungga. Do not edit by hand.\n");
    contents.push_str("package main\n\n");
    contents.push_str(&imports);
    contents.push_str(RUNNER_PRELUDE);
    contents.push('\n');
    if needs_i128 {
        contents.push_str(RUNNER_PRELUDE_I128);
        contents.push('\n');
    }
    for def in &codegen.dec_defs {
        contents.push_str(def);
        contents.push('\n');
    }
    for def in &codegen.enc_defs {
        contents.push_str(def);
        contents.push('\n');
    }
    contents.push_str("func main() {\n");
    contents.push_str("  defer func() {\n");
    contents.push_str("    if recovered := recover(); recovered != nil {\n");
    contents.push_str("      fmt.Fprintln(os.Stderr, \"lt: \"+fmt.Sprint(recovered))\n");
    contents.push_str("      os.Exit(1)\n");
    contents.push_str("    }\n");
    contents.push_str("  }()\n");
    contents.push_str(&main_body);
    contents.push_str("}\n");

    Ok(EmittedFile {
        path: std::path::PathBuf::from(RUNNER_PATH),
        contents,
    })
}

struct RunnerCodegen<'a> {
    program: &'a IrProgram,
    used_modules: BTreeSet<usize>,
    dec_ids: HashMap<String, usize>,
    dec_defs: Vec<String>,
    enc_ids: HashMap<String, usize>,
    enc_defs: Vec<String>,
    temp: usize,
}

impl<'a> RunnerCodegen<'a> {
    fn fresh(&mut self, base: &str) -> String {
        self.temp += 1;
        format!("__{base}{}", self.temp)
    }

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
                if self.is_prelude_pair(name) {
                    if args.len() != 2 {
                        return Err(format!("Pair expects 2 type arguments, got {}", args.len()));
                    }
                    for arg in args {
                        self.ensure_supported(arg, visiting)?;
                    }
                    return Ok(());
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

    fn ty_spelling(&mut self, ty: &Ty) -> Result<String, String> {
        match ty {
            Ty::Unit => Ok("struct{}".to_string()),
            Ty::Bool => Ok("bool".to_string()),
            Ty::Int => Ok("int64".to_string()),
            Ty::Fixed(kind) => Ok(go_fixed_type(*kind)),
            Ty::Decimal => Ok("lt.Decimal".to_string()),
            Ty::DecimalFixed { scale, width } => Ok(format!("lt.Decimal{}{}", scale, width.name())),
            Ty::JsonNumber => Ok("lt.JsonNumber".to_string()),
            Ty::Str => Ok("string".to_string()),
            Ty::Text(TextType::Ascii) => Ok("lt.Ascii".to_string()),
            Ty::Text(TextType::Utf8) => Ok("lt.Utf8".to_string()),
            Ty::Text(TextType::Utf16) => Ok("lt.Utf16".to_string()),
            Ty::Text(TextType::Utf32) => Ok("lt.Utf32".to_string()),
            Ty::Bytes => Ok("[]byte".to_string()),
            Ty::List(inner) => Ok(format!("[]{}", self.ty_spelling(inner)?)),
            Ty::Array(inner, dims) => {
                let mut text = self.ty_spelling(inner)?;
                for length in dims.iter().rev() {
                    text = format!("[{length}]{text}");
                }
                Ok(text)
            }
            Ty::Set(inner) => {
                let inner_ref = self.ty_spelling(inner)?;
                if native_key(inner) {
                    Ok(format!("map[{inner_ref}]struct{{}}"))
                } else {
                    Ok(format!("lt.Set[{inner_ref}]"))
                }
            }
            Ty::Map(key, value) => {
                let key_ref = self.ty_spelling(key)?;
                let value_ref = self.ty_spelling(value)?;
                if native_key(key) {
                    Ok(format!("map[{key_ref}]{value_ref}"))
                } else {
                    Ok(format!("lt.Map[{key_ref}, {value_ref}]"))
                }
            }
            Ty::Dict(value) => Ok(format!("lt.Dict[{}]", self.ty_spelling(value)?)),
            Ty::Option(_) | Ty::Result(_, _) => Ok("lt.Variant".to_string()),
            Ty::Named(name, args) => {
                let module = self.module(name.module)?;
                if module.enums.iter().any(|decl| decl.name == name.name) {
                    return Ok("lt.Variant".to_string());
                }
                let symbol = call_struct_symbol(self.program, module, &name.name)?;
                self.used_modules.insert(name.module);
                let base = format!("m{}.{}", name.module, symbol);
                if args.is_empty() {
                    Ok(base)
                } else {
                    let rendered: Vec<String> = args
                        .iter()
                        .map(|arg| self.ty_spelling(arg))
                        .collect::<Result<_, _>>()?;
                    Ok(format!("{base}[{}]", rendered.join(", ")))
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
        let ty_go = self.ty_spelling(ty)?;
        let body = self.build_dec(ty)?;
        self.dec_defs[id] = format!("func __ldec{id}(v __jval, p string) {ty_go} {{\n{body}}}\n");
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
        let ty_go = self.ty_spelling(ty)?;
        let body = self.build_enc(ty)?;
        self.enc_defs[id] = format!("func __lenc{id}(v {ty_go}, p string) __jval {{\n{body}}}\n");
        Ok(format!("__lenc{id}"))
    }

    fn dec_call(&mut self, ty: &Ty, value: &str, path: &str) -> Result<String, String> {
        let func = self.dec_ref(ty)?;
        Ok(format!("{func}({value}, {path})"))
    }

    fn enc_call(&mut self, ty: &Ty, value: &str, path: &str) -> Result<String, String> {
        let func = self.enc_ref(ty)?;
        Ok(format!("{func}({value}, {path})"))
    }

    fn payload_access(
        &mut self,
        ty: &Ty,
        raw: &str,
        lines: &mut Vec<String>,
    ) -> Result<String, String> {
        if matches!(ty, Ty::Unit) {
            return Ok("struct{}{}".to_string());
        }
        let go_ty = self.ty_spelling(ty)?;
        let var = self.fresh("payload");
        lines.push(format!("{var} := {raw}.({go_ty})"));
        Ok(var)
    }

    fn build_dec(&mut self, ty: &Ty) -> Result<String, String> {
        let mut lines: Vec<String> = Vec::new();
        match ty {
            Ty::Unit => {
                lines.push("if v != nil { __jFail(p, \"expected null for Unit\") }".into());
                lines.push("return struct{}{}".into());
            }
            Ty::Bool => {
                lines.push("if b, ok := v.(bool); ok { return b }".into());
                lines.push("__jFail(p, \"expected boolean\")".into());
                lines.push("return false".into());
            }
            Ty::Int => {
                lines.push("n := __jParseInt(v, p)".into());
                lines.push(
                    "__jCheckRange(n, p, \"-9223372036854775808\", \"9223372036854775807\", \"Int (i64)\")"
                        .into(),
                );
                lines.push("return n.Int64()".into());
            }
            Ty::Fixed(kind) => {
                let (min, max) = fixed_bounds(*kind);
                lines.push("n := __jParseInt(v, p)".into());
                lines.push(format!(
                    "__jCheckRange(n, p, {}, {}, {})",
                    q(&min),
                    q(&max),
                    q(kind.name())
                ));
                match kind {
                    FixedInt::I128 => lines.push("return __jBigToI128(n)".into()),
                    FixedInt::U128 => lines.push("return __jBigToU128(n)".into()),
                    FixedInt::I8 | FixedInt::I16 | FixedInt::I32 | FixedInt::I64 => {
                        lines.push(format!("return {}(n.Int64())", go_fixed_type(*kind)));
                    }
                    FixedInt::U8 | FixedInt::U16 | FixedInt::U32 | FixedInt::U64 => {
                        lines.push(format!("return {}(n.Uint64())", go_fixed_type(*kind)));
                    }
                }
            }
            Ty::Decimal => {
                lines.push("text := __jTextNumber(v, p)".into());
                lines.push("parsed, ok := lt.DecimalParseRaw(text)".into());
                lines.push("if !ok { __jFail(p, \"invalid decimal `\"+text+\"`\") }".into());
                lines.push("return parsed".into());
            }
            Ty::DecimalFixed { scale, width } => {
                let bits = width.bits();
                lines.push("text := __jTextNumber(v, p)".into());
                lines.push(format!(
                    "parsed := lt.DecimalFixedParse(text, {scale}, {bits})"
                ));
                lines.push(format!(
                    "if parsed.Tag != \"some\" {{ __jFail(p, \"invalid decimal for `Decimal<{scale}, {}>`\") }}",
                    width.name()
                ));
                lines.push("payload := parsed.Values[0].(lt.I128)".into());
                if width == &lt_hir::DecimalWidth::I64 {
                    lines.push(format!("return lt.Decimal{scale}I64(int64(payload.Lo))"));
                } else {
                    lines.push(format!("return lt.Decimal{scale}I128(payload)"));
                }
            }
            Ty::JsonNumber => {
                lines.push("text := __jTextNumber(v, p)".into());
                lines.push(
                    "if !lt.JsonNumberValid(text) { __jFail(p, \"invalid JsonNumber\") }".into(),
                );
                lines.push("return lt.JsonNumber(text)".into());
            }
            Ty::Str => {
                lines.push("if s, ok := v.(string); ok { return s }".into());
                lines.push("__jFail(p, \"expected string\")".into());
                lines.push("return \"\"".into());
            }
            Ty::Text(kind) => {
                lines.push("s := __jStr(v, p)".into());
                match kind {
                    TextType::Ascii => {
                        lines.push("for _, ch := range s {".into());
                        lines.push(
                            "  if ch > 0x7f { __jFail(p, \"string is not valid ASCII\") }".into(),
                        );
                        lines.push("}".into());
                        lines.push("return lt.Ascii(s)".into());
                    }
                    TextType::Utf8 => {
                        lines.push("return lt.Utf8(s)".into());
                    }
                    TextType::Utf16 => {
                        lines.push("return __jUtf16Encode(s)".into());
                    }
                    TextType::Utf32 => {
                        lines.push("return lt.Utf32([]rune(s))".into());
                    }
                }
            }
            Ty::Bytes => {
                let items = self.fresh("items");
                let out = self.fresh("out");
                let index = self.fresh("i");
                let item = self.fresh("item");
                let path_var = self.fresh("p");
                lines.push(format!("{items} := __jArr(v, p)"));
                lines.push(format!("{out} := make([]byte, len({items}))"));
                lines.push(format!("for {index}, {item} := range {items} {{"));
                lines.push(format!("{path_var} := fmt.Sprintf(\"%s[%d]\", p, {index})"));
                lines.push(format!("{out}[{index}] = __jByteInt({item}, {path_var})"));
                lines.push("}".into());
                lines.push(format!("return {out}"));
            }
            Ty::List(inner) => {
                let items = self.fresh("items");
                let out = self.fresh("out");
                let index = self.fresh("i");
                let item = self.fresh("item");
                let path_var = self.fresh("p");
                let inner_ty = self.ty_spelling(inner)?;
                let call = self.dec_call(inner, &item, &path_var)?;
                lines.push(format!("{items} := __jArr(v, p)"));
                lines.push(format!("{out} := make([]{inner_ty}, 0, len({items}))"));
                lines.push(format!("for {index}, {item} := range {items} {{"));
                lines.push(format!("{path_var} := fmt.Sprintf(\"%s[%d]\", p, {index})"));
                lines.push(format!("{out} = append({out}, {call})"));
                lines.push("}".into());
                lines.push(format!("return {out}"));
            }
            Ty::Array(inner, dims) => {
                let ty_go = self.ty_spelling(ty)?;
                let out = self.fresh("out");
                lines.push(format!("var {out} {ty_go}"));
                self.emit_dec_array(inner, dims, 0, "v", "p", &out, &mut lines)?;
                lines.push(format!("return {out}"));
            }
            Ty::Set(inner) => {
                let items = self.fresh("items");
                let index = self.fresh("i");
                let item = self.fresh("item");
                let path_var = self.fresh("p");
                let inner_ty = self.ty_spelling(inner)?;
                let call = self.dec_call(inner, &item, &path_var)?;
                lines.push(format!("{items} := __jArr(v, p)"));
                if native_key(inner) {
                    let out = self.fresh("out");
                    let value = self.fresh("value");
                    let call = self.dec_call(inner, &item, &path_var)?;
                    lines.push(format!(
                        "{out} := make(map[{inner_ty}]struct{{}}, len({items}))"
                    ));
                    lines.push(format!("for {index}, {item} := range {items} {{"));
                    lines.push(format!("{path_var} := fmt.Sprintf(\"%s[%d]\", p, {index})"));
                    lines.push(format!("{value} := {call}"));
                    lines.push(format!("{out}[{value}] = struct{{}}{{}}"));
                    lines.push("}".into());
                    lines.push(format!("return {out}"));
                } else {
                    let out = self.fresh("out");
                    lines.push(format!("{out} := make([]{inner_ty}, 0, len({items}))"));
                    lines.push(format!("for {index}, {item} := range {items} {{"));
                    lines.push(format!("{path_var} := fmt.Sprintf(\"%s[%d]\", p, {index})"));
                    lines.push(format!("{out} = append({out}, {call})"));
                    lines.push("}".into());
                    lines.push(format!("return lt.Set[{inner_ty}]{{Items: {out}}}"));
                }
            }
            Ty::Map(key_ty, value_ty) => {
                let entries = self.fresh("entries");
                let out = self.fresh("out");
                let index = self.fresh("i");
                let entry = self.fresh("entry");
                let pair = self.fresh("pair");
                let entry_path = self.fresh("p");
                let key_var = self.fresh("key");
                let value_var = self.fresh("value");
                let key_ref = self.ty_spelling(key_ty)?;
                let value_ref = self.ty_spelling(value_ty)?;
                let key_dec = self.dec_call(
                    key_ty,
                    &format!("{pair}[0]"),
                    &format!("{entry_path} + \"[0]\""),
                )?;
                let value_dec = self.dec_call(
                    value_ty,
                    &format!("{pair}[1]"),
                    &format!("{entry_path} + \"[1]\""),
                )?;
                lines.push(format!("{entries} := __jArr(v, p)"));
                if native_key(key_ty) {
                    lines.push(format!(
                        "{out} := make(map[{key_ref}]{value_ref}, len({entries}))"
                    ));
                } else {
                    lines.push(format!("{out} := lt.NewMap[{key_ref}, {value_ref}]()"));
                }
                lines.push(format!("for {index}, {entry} := range {entries} {{"));
                lines.push(format!(
                    "{entry_path} := fmt.Sprintf(\"%s[%d]\", p, {index})"
                ));
                lines.push(format!("{pair} := __jArr({entry}, {entry_path})"));
                lines.push(format!(
                    "if len({pair}) != 2 {{ __jFail({entry_path}, \"map entry must be a 2-element array\") }}"
                ));
                lines.push(format!("{key_var} := {key_dec}"));
                lines.push(format!("{value_var} := {value_dec}"));
                if native_key(key_ty) {
                    lines.push(format!("{out}[{key_var}] = {value_var}"));
                } else {
                    lines.push(format!("{out} = {out}.Insert({key_var}, {value_var})"));
                }
                lines.push("}".into());
                lines.push(format!("return {out}"));
            }
            Ty::Dict(value_ty) => {
                let entries = self.fresh("entries");
                let pairs = self.fresh("pairs");
                let entry = self.fresh("entry");
                let path_var = self.fresh("p");
                let value_ty_ref = self.ty_spelling(value_ty)?;
                let value_dec = self.dec_call(
                    value_ty,
                    &format!("{entry}.val"),
                    &format!("p + \".\" + {entry}.key"),
                )?;
                lines.push(format!("{entries} := __jObjEntries(v, p)"));
                lines.push(format!(
                    "{pairs} := make([]lt.DictEntry[{value_ty_ref}], 0, len({entries}))"
                ));
                lines.push(format!("for _, {entry} := range {entries} {{"));
                lines.push(format!("{path_var} := p + \".\" + {entry}.key"));
                lines.push(format!("_ = {path_var}"));
                lines.push(format!(
                    "{pairs} = append({pairs}, lt.DictEntry[{value_ty_ref}]{{Key: lt.Utf8({entry}.key), Value: {value_dec}}})"
                ));
                lines.push("}".into());
                lines.push(format!("return lt.NewDict({pairs})"));
            }
            Ty::Option(inner) => {
                let wrapped = encodes_null(inner);
                lines.push("if v == nil { return lt.Variant{Tag: \"none\", Order: 0} }".into());
                if wrapped {
                    let fields = self.fresh("fields");
                    let path = path_field("p", "some");
                    let inner_dec = self.dec_call(inner, &format!("{fields}[\"some\"]"), &path)?;
                    lines.push(format!("{fields} := __jObjMap(v, p, []string{{\"some\"}})"));
                    lines.push(format!(
                        "return lt.Variant{{Tag: \"some\", Order: 1, Values: []any{{{inner_dec}}}}}"
                    ));
                } else {
                    let inner_dec = self.dec_call(inner, "v", "p")?;
                    lines.push(format!(
                        "return lt.Variant{{Tag: \"some\", Order: 1, Values: []any{{{inner_dec}}}}}"
                    ));
                }
            }
            Ty::Result(ok_ty, err_ty) => {
                let entries = self.fresh("entries");
                let entry = self.fresh("entry");
                let ok_dec =
                    self.dec_call(ok_ty, &format!("{entry}.val"), &path_field("p", "ok"))?;
                let err_dec =
                    self.dec_call(err_ty, &format!("{entry}.val"), &path_field("p", "err"))?;
                lines.push(format!("{entries} := __jObjEntries(v, p)"));
                lines.push(format!(
                    "if len({entries}) != 1 {{ __jFail(p, \"Result must be encoded as {{\\\"ok\\\": value}} or {{\\\"err\\\": value}}\") }}"
                ));
                lines.push(format!("{entry} := {entries}[0]"));
                lines.push(format!("switch {entry}.key {{"));
                lines.push("case \"ok\":".into());
                lines.push(format!(
                    "  return lt.Variant{{Tag: \"ok\", Order: 0, Values: []any{{{ok_dec}}}}}"
                ));
                lines.push("case \"err\":".into());
                lines.push(format!(
                    "  return lt.Variant{{Tag: \"err\", Order: 1, Values: []any{{{err_dec}}}}}"
                ));
                lines.push("default:".into());
                lines.push(format!(
                    "  __jFail(p, \"unknown Result wrapper `\"+{entry}.key+\"`\")"
                ));
                lines.push("}".into());
                lines.push("return lt.Variant{}".into());
            }
            Ty::Named(name, args) => {
                if self.is_prelude_pair(name) {
                    if args.len() != 2 {
                        return Err(format!("Pair expects 2 type arguments, got {}", args.len()));
                    }
                    let type_go = self.ty_spelling(ty)?;
                    let items = self.fresh("items");
                    lines.push(format!("{items} := __jArr(v, p)"));
                    lines.push(format!(
                        "if len({items}) != 2 {{ __jFail(p, \"Pair must be a 2-element array\") }}"
                    ));
                    let first_val =
                        self.dec_call(&args[0], &format!("{items}[0]"), "p + \"[0]\"")?;
                    let second_val =
                        self.dec_call(&args[1], &format!("{items}[1]"), "p + \"[1]\"")?;
                    lines.push(format!(
                        "return {type_go}{{First: {first_val}, Second: {second_val}}}"
                    ));
                } else if let Ok((decl, subst)) = self.lookup_struct(name, args) {
                    let type_go = self.ty_spelling(ty)?;
                    let mut specs = Vec::new();
                    for field in &decl.fields {
                        let field_ty = substitute(&field.ty, &subst);
                        let dec = self.dec_ref(&field_ty)?;
                        specs.push((field.name.clone(), field_name(&field.name), dec));
                    }
                    let allowed: Vec<String> =
                        decl.fields.iter().map(|field| q(&field.name)).collect();
                    let fields = self.fresh("fields");
                    lines.push(format!(
                        "{fields} := __jObjMap(v, p, []string{{{}}})",
                        allowed.join(", ")
                    ));
                    if specs.is_empty() {
                        lines.push(format!("return {type_go}{{}}"));
                    } else {
                        let rendered: Vec<String> = specs
                            .iter()
                            .map(|(source, go_field, dec)| {
                                format!(
                                    "{go_field}: {dec}({fields}[{}], {})",
                                    q(source),
                                    path_field("p", source)
                                )
                            })
                            .collect();
                        lines.push(format!("return {type_go}{{{}}}", rendered.join(", ")));
                    }
                } else if let Ok((decl, subst)) = self.lookup_enum(name, args) {
                    let enum_module = self.module(name.module)?;
                    let type_name = decl.name.clone();
                    let package_name = enum_module.name.clone();
                    let variants: Vec<(String, usize, Vec<Ty>)> = decl
                        .variants
                        .iter()
                        .enumerate()
                        .map(|(order, variant)| {
                            (
                                variant.name.clone(),
                                order,
                                variant
                                    .payload
                                    .iter()
                                    .map(|payload| substitute(payload, &subst))
                                    .collect(),
                            )
                        })
                        .collect();
                    lines.push("if s, ok := v.(string); ok {".into());
                    lines.push("  switch s {".into());
                    for (variant, order, payload) in &variants {
                        if payload.is_empty() {
                            lines.push(format!(
                                "  case {}: return lt.Variant{{Tag: {}, Order: {}, Type: {}, Package: {}}}",
                                q(variant),
                                q(variant),
                                order,
                                q(&type_name),
                                q(&package_name)
                            ));
                        } else {
                            lines.push(format!(
                                "  case {}: __jFail(p, \"variant `{}` expects {} payload value(s)\")",
                                q(variant),
                                variant,
                                payload.len()
                            ));
                        }
                    }
                    lines.push("  default: __jFail(p, \"unknown variant `\"+s+\"`\")".into());
                    lines.push("  }".into());
                    lines.push("}".into());
                    let entries = self.fresh("entries");
                    let name_var = self.fresh("name");
                    let payload_var = self.fresh("payload");
                    lines.push(format!("{entries} := __jObjEntries(v, p)"));
                    lines.push(format!(
                        "if len({entries}) != 1 {{ __jFail(p, \"enum object must contain exactly one variant key\") }}"
                    ));
                    lines.push(format!("{name_var} := {entries}[0].key"));
                    lines.push(format!("{payload_var} := {entries}[0].val"));
                    lines.push(format!("_ = {payload_var}"));
                    lines.push(format!("switch {name_var} {{"));
                    for (variant, order, payload) in &variants {
                        lines.push(format!("case {}:", q(variant)));
                        if payload.is_empty() {
                            lines.push(format!(
                                "  __jFail(p, \"variant `{variant}` has no payload; encode it as a string\")"
                            ));
                        } else if payload.len() == 1 {
                            let path = path_field("p", variant);
                            let value = self.dec_call(&payload[0], &payload_var, &path)?;
                            lines.push(format!(
                                "  return lt.Variant{{Tag: {}, Order: {}, Type: {}, Package: {}, Values: []any{{{value}}}}}",
                                q(variant),
                                order,
                                q(&type_name),
                                q(&package_name)
                            ));
                        } else {
                            let items = self.fresh("items");
                            let variant_path = self.fresh("vp");
                            lines.push(format!("  {variant_path} := {}", path_field("p", variant)));
                            lines.push(format!(
                                "  {items} := __jArr({payload_var}, {variant_path})"
                            ));
                            lines.push(format!(
                                "  if len({items}) != {} {{ __jFail({variant_path}, \"variant `{variant}` expects {} payload values\") }}",
                                payload.len(),
                                payload.len()
                            ));
                            let mut vals = Vec::new();
                            for (id, payload_ty) in payload.iter().enumerate() {
                                let call = self.dec_call(
                                    payload_ty,
                                    &format!("{items}[{id}]"),
                                    &format!("fmt.Sprintf(\"%s[%d]\", {variant_path}, {id})"),
                                )?;
                                vals.push(call);
                            }
                            lines.push(format!(
                                "  return lt.Variant{{Tag: {}, Order: {}, Type: {}, Package: {}, Values: []any{{{}}}}}",
                                q(variant),
                                order,
                                q(&type_name),
                                q(&package_name),
                                vals.join(", ")
                            ));
                        }
                    }
                    lines.push(
                        "default: __jFail(p, \"unknown variant `\"+".to_string()
                            + &name_var
                            + "+\"`\")",
                    );
                    lines.push("}".into());
                    lines.push("return lt.Variant{}".into());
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
                lines.push("if v != struct{}{} { __jFail(p, \"expected Unit value\") }".into());
                lines.push("return nil".into());
            }
            Ty::Bool => {
                lines.push("return v".into());
            }
            Ty::Int => {
                lines.push("return fmt.Sprintf(\"%d\", v)".into());
            }
            Ty::Fixed(kind) => match kind {
                FixedInt::I128 | FixedInt::U128 => {
                    lines.push("return v.String()".into());
                }
                _ => {
                    lines.push("return fmt.Sprintf(\"%d\", v)".into());
                }
            },
            Ty::Decimal => {
                lines.push("if !lt.IsValidDecimal(v) { __jFail(p, \"invalid Decimal\") }".into());
                lines.push("return v.LtDisplay()".into());
            }
            Ty::DecimalFixed { .. } => {
                lines.push("return v.LtDisplay()".into());
            }
            Ty::JsonNumber => {
                lines.push(
                    "if !lt.JsonNumberValid(string(v)) { __jFail(p, \"invalid JsonNumber\") }"
                        .into(),
                );
                lines.push("return __jnum(string(v))".into());
            }
            Ty::Str => {
                lines.push("return string(v)".into());
            }
            Ty::Text(kind) => match kind {
                TextType::Ascii | TextType::Utf8 => {
                    lines.push("return string(v)".into());
                }
                TextType::Utf16 => {
                    lines.push("return __jUtf16Decode(v)".into());
                }
                TextType::Utf32 => {
                    lines.push("return string([]rune(v))".into());
                }
            },
            Ty::Bytes => {
                let out = self.fresh("out");
                let index = self.fresh("i");
                let item = self.fresh("item");
                lines.push(format!("{out} := make([]__jval, len(v))"));
                lines.push(format!("for {index}, {item} := range v {{"));
                lines.push(format!(
                    "{out}[{index}] = __jnum(fmt.Sprintf(\"%d\", {item}))"
                ));
                lines.push("}".into());
                lines.push(format!("return {out}"));
            }
            Ty::List(inner) => {
                let out = self.fresh("out");
                let index = self.fresh("i");
                let item = self.fresh("item");
                let path_var = self.fresh("p");
                let call = self.enc_call(inner, &item, &path_var)?;
                lines.push(format!("{out} := make([]__jval, len(v))"));
                lines.push(format!("for {index}, {item} := range v {{"));
                lines.push(format!("{path_var} := fmt.Sprintf(\"%s[%d]\", p, {index})"));
                lines.push(format!("{out}[{index}] = {call}"));
                lines.push("}".into());
                lines.push(format!("return {out}"));
            }
            Ty::Array(inner, dims) => {
                let out_expr = self.emit_enc_array(inner, dims, 0, "v", "p", &mut lines)?;
                lines.push(format!("return {out_expr}"));
            }
            Ty::Set(inner) => {
                let items_ty = self.ty_spelling(inner)?;
                let items = self.fresh("items");
                let out = self.fresh("out");
                let index = self.fresh("i");
                let item = self.fresh("item");
                let path_var = self.fresh("p");
                let call = self.enc_call(inner, &item, &path_var)?;
                if native_key(inner) {
                    let key = self.fresh("key");
                    lines.push(format!("{items} := make([]{items_ty}, 0, len(v))"));
                    lines.push(format!("for {key} := range v {{"));
                    lines.push(format!("{items} = append({items}, {key})"));
                    lines.push("}".into());
                } else {
                    lines.push(format!("{items} := append([]{items_ty}{{}}, v.Items...)"));
                }
                lines.push(format!("__jSort({items})"));
                lines.push(format!("{out} := make([]__jval, len({items}))"));
                lines.push(format!("for {index}, {item} := range {items} {{"));
                lines.push(format!("{path_var} := fmt.Sprintf(\"%s[%d]\", p, {index})"));
                lines.push(format!("{out}[{index}] = {call}"));
                lines.push("}".into());
                lines.push(format!("return {out}"));
            }
            Ty::Map(key_ty, value_ty) => {
                let key_ref = self.ty_spelling(key_ty)?;
                let value_ref = self.ty_spelling(value_ty)?;
                let out = self.fresh("out");
                let index = self.fresh("i");
                let key = self.fresh("key");
                let value = self.fresh("value");
                let entry_path = self.fresh("p");
                if native_key(key_ty) {
                    let key_enc =
                        self.enc_call(key_ty, &key, &format!("{entry_path} + \"[0]\""))?;
                    let value_enc =
                        self.enc_call(value_ty, &value, &format!("{entry_path} + \"[1]\""))?;
                    let keys = self.fresh("keys");
                    lines.push(format!("{keys} := make([]{key_ref}, 0, len(v))"));
                    lines.push(format!("for {key} := range v {{"));
                    lines.push(format!("{keys} = append({keys}, {key})"));
                    lines.push("}".into());
                    lines.push(format!("__jSort({keys})"));
                    lines.push(format!("{out} := make([]__jval, len({keys}))"));
                    lines.push(format!("for {index}, {key} := range {keys} {{"));
                    lines.push(format!(
                        "{entry_path} := fmt.Sprintf(\"%s[%d]\", p, {index})"
                    ));
                    lines.push(format!("{value} := v[{key}]"));
                    lines.push(format!(
                        "{out}[{index}] = []__jval{{{key_enc}, {value_enc}}}"
                    ));
                    lines.push("}".into());
                    lines.push(format!("return {out}"));
                } else {
                    let key_enc = self.enc_call(
                        key_ty,
                        &format!("{key}.Key"),
                        &format!("{entry_path} + \"[0]\""),
                    )?;
                    let value_enc = self.enc_call(
                        value_ty,
                        &format!("{key}.Value"),
                        &format!("{entry_path} + \"[1]\""),
                    )?;
                    let entries = self.fresh("entries");
                    let ei = self.fresh("ei");
                    let ej = self.fresh("ej");
                    lines.push(format!(
                        "{entries} := append([]lt.Entry[{key_ref}, {value_ref}]{{}}, v.Entries...)"
                    ));
                    lines.push(format!(
                        "sort.SliceStable({entries}, func({ei}, {ej} int) bool {{ return lt.Cmp({entries}[{ei}].Key, {entries}[{ej}].Key) < 0 }})"
                    ));
                    lines.push(format!("{out} := make([]__jval, len({entries}))"));
                    lines.push(format!("for {index}, {key} := range {entries} {{"));
                    lines.push(format!(
                        "{entry_path} := fmt.Sprintf(\"%s[%d]\", p, {index})"
                    ));
                    lines.push(format!(
                        "{out}[{index}] = []__jval{{{key_enc}, {value_enc}}}"
                    ));
                    lines.push("}".into());
                    lines.push(format!("return {out}"));
                }
            }
            Ty::Dict(value_ty) => {
                let out = self.fresh("out");
                let entry = self.fresh("entry");
                let key_str = self.fresh("key");
                let enc = self.enc_call(
                    value_ty,
                    &format!("{entry}.Value"),
                    &format!("p + \".\" + {key_str}"),
                )?;
                lines.push(format!("{out} := make([]__jentry, 0, len(v.Entries))"));
                lines.push(format!("for _, {entry} := range v.Entries {{"));
                lines.push(format!("{key_str} := string({entry}.Key)"));
                lines.push(format!(
                    "{out} = append({out}, __jentry{{key: {key_str}, val: {enc}}})"
                ));
                lines.push("}".into());
                lines.push(format!("return __jobj{{entries: {out}}}"));
            }
            Ty::Option(inner) => {
                let wrapped = encodes_null(inner);
                lines.push("if v.Tag == \"none\" { return nil }".into());
                lines.push(
                    "if v.Tag != \"some\" || len(v.Values) != 1 { __jFail(p, \"expected Option value\") }"
                        .into(),
                );
                let payload = self.payload_access(inner, "v.Values[0]", &mut lines)?;
                let enc = self.enc_call(inner, &payload, "p")?;
                lines.push(format!("encoded := {enc}"));
                if wrapped {
                    lines.push(
                        "return __jobj{entries: []__jentry{{key: \"some\", val: encoded}}}".into(),
                    );
                } else {
                    lines.push("return encoded".into());
                }
            }
            Ty::Result(ok_ty, err_ty) => {
                lines.push("switch v.Tag {".into());
                for (tag, order, payload_ty) in [
                    ("ok", 0usize, ok_ty.as_ref()),
                    ("err", 1usize, err_ty.as_ref()),
                ] {
                    lines.push(format!("case {}:", q(tag)));
                    lines.push(
                        "  if len(v.Values) != 1 { __jFail(p, \"expected Result value\") }"
                            .to_string(),
                    );
                    let payload = self.payload_access(payload_ty, "v.Values[0]", &mut lines)?;
                    let enc = self.enc_call(payload_ty, &payload, &path_field("p", tag))?;
                    lines.push(format!(
                        "  return __jobj{{entries: []__jentry{{__jKey({}, {enc})}}}}",
                        q(tag)
                    ));
                    let _ = order;
                }
                lines.push("default:".into());
                lines.push("  __jFail(p, \"expected Result value\")".into());
                lines.push("}".into());
                lines.push("return nil".into());
            }
            Ty::Named(name, args) => {
                if self.is_prelude_pair(name) {
                    let a = self.enc_call(&args[0], "v.First", "p + \"[0]\"")?;
                    let b = self.enc_call(&args[1], "v.Second", "p + \"[1]\"")?;
                    lines.push(format!("return []__jval{{{a}, {b}}}"));
                } else if let Ok((decl, subst)) = self.lookup_struct(name, args) {
                    let mut entries = Vec::new();
                    for field in &decl.fields {
                        let field_ty = substitute(&field.ty, &subst);
                        let access = format!("v.{}", field_name(&field.name));
                        let enc =
                            self.enc_call(&field_ty, &access, &path_field("p", &field.name))?;
                        entries.push(format!("__jentry{{key: {}, val: {enc}}}", q(&field.name)));
                    }
                    lines.push(format!(
                        "return __jobj{{entries: []__jentry{{{}}}}}",
                        entries.join(", ")
                    ));
                } else if let Ok((decl, subst)) = self.lookup_enum(name, args) {
                    let variants: Vec<(String, Vec<Ty>)> = decl
                        .variants
                        .iter()
                        .map(|variant| {
                            (
                                variant.name.clone(),
                                variant
                                    .payload
                                    .iter()
                                    .map(|payload| substitute(payload, &subst))
                                    .collect(),
                            )
                        })
                        .collect();
                    lines.push("switch v.Tag {".into());
                    for (variant, payload) in &variants {
                        lines.push(format!("case {}:", q(variant)));
                        if payload.is_empty() {
                            lines.push(format!("  return {}", q(variant)));
                        } else if payload.len() == 1 {
                            lines.push(
                                "  if len(v.Values) != 1 { __jFail(p, \"malformed enum value\") }"
                                    .to_string(),
                            );
                            let raw =
                                self.payload_access(&payload[0], "v.Values[0]", &mut lines)?;
                            let enc =
                                self.enc_call(&payload[0], &raw, &path_field("p", variant))?;
                            lines.push(format!(
                                "  return __jobj{{entries: []__jentry{{__jKey({}, {enc})}}}}",
                                q(variant)
                            ));
                        } else {
                            lines.push(format!(
                                "  if len(v.Values) != {} {{ __jFail(p, \"malformed enum value\") }}",
                                payload.len()
                            ));
                            let mut encoded = Vec::new();
                            for (index, payload_ty) in payload.iter().enumerate() {
                                let raw = self.payload_access(
                                    payload_ty,
                                    &format!("v.Values[{index}]"),
                                    &mut lines,
                                )?;
                                let enc = self.enc_call(
                                    payload_ty,
                                    &raw,
                                    &format!(
                                        "fmt.Sprintf(\"%s[%d]\", {}, {index})",
                                        path_field("p", variant)
                                    ),
                                )?;
                                encoded.push(enc);
                            }
                            lines.push(format!(
                                "  return __jobj{{entries: []__jentry{{__jKey({}, []__jval{{{}}})}}}}",
                                q(variant),
                                encoded.join(", ")
                            ));
                        }
                    }
                    lines.push("default:".into());
                    lines.push("  __jFail(p, \"unknown enum variant `\"+v.Tag+\"`\")".into());
                    lines.push("}".into());
                    lines.push("return nil".into());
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

    #[allow(clippy::too_many_arguments)]
    fn emit_dec_array(
        &mut self,
        inner: &Ty,
        dims: &[u64],
        depth: usize,
        value_expr: &str,
        path_expr: &str,
        target_expr: &str,
        lines: &mut Vec<String>,
    ) -> Result<(), String> {
        if depth == dims.len() {
            let call = self.dec_call(inner, value_expr, path_expr)?;
            lines.push(format!("{target_expr} = {call}"));
            return Ok(());
        }
        let items = self.fresh("items");
        let index = self.fresh("i");
        let path_var = self.fresh("p");
        let length = dims[depth];
        lines.push(format!("{items} := __jArr({value_expr}, {path_expr})"));
        lines.push(format!(
            "if len({items}) != {length} {{ __jFail({path_expr}, fmt.Sprintf(\"expected array of length {length}, got %d\", len({items}))) }}"
        ));
        lines.push(format!(
            "for {index} := 0; {index} < len({items}); {index}++ {{"
        ));
        lines.push(format!(
            "{path_var} := fmt.Sprintf(\"%s[%d]\", {path_expr}, {index})"
        ));
        self.emit_dec_array(
            inner,
            dims,
            depth + 1,
            &format!("{items}[{index}]"),
            &path_var,
            &format!("{target_expr}[{index}]"),
            lines,
        )?;
        lines.push("}".into());
        Ok(())
    }

    fn emit_enc_array(
        &mut self,
        inner: &Ty,
        dims: &[u64],
        depth: usize,
        value_expr: &str,
        path_expr: &str,
        lines: &mut Vec<String>,
    ) -> Result<String, String> {
        if depth == dims.len() {
            return self.enc_call(inner, value_expr, path_expr);
        }
        let out = self.fresh("arr");
        let index = self.fresh("i");
        let item = self.fresh("e");
        let path_var = self.fresh("p");
        lines.push(format!("{out} := make([]__jval, len({value_expr}))"));
        lines.push(format!("for {index}, {item} := range {value_expr} {{"));
        lines.push(format!(
            "{path_var} := fmt.Sprintf(\"%s[%d]\", {path_expr}, {index})"
        ));
        let inner_expr = self.emit_enc_array(inner, dims, depth + 1, &item, &path_var, lines)?;
        lines.push(format!("{out}[{index}] = {inner_expr}"));
        lines.push("}".into());
        Ok(out)
    }
}

const RUNNER_PRELUDE: &str = r#"
type __jval interface{}
type __jnum string
type __jentry struct {
	key string
	val __jval
}
type __jobj struct {
	entries []__jentry
}

func __jFail(p string, msg string) {
	panic(p + ": " + msg)
}

func __jKey(key string, val __jval) __jentry {
	return __jentry{key: key, val: val}
}

func __jIsInteger(text string) bool {
	index := 0
	if index < len(text) && text[index] == '-' {
		index++
	}
	if index >= len(text) {
		return false
	}
	for index < len(text) {
		if text[index] < '0' || text[index] > '9' {
			return false
		}
		index++
	}
	return true
}

func __jParse(text string) __jval {
	pos := 0
	skip := func() {
		for pos < len(text) {
			switch text[pos] {
			case ' ', '\t', '\n', '\r':
				pos++
			default:
				return
			}
		}
	}
	fail := func(msg string) {
		panic(msg + " in JSON at offset " + fmt.Sprint(pos))
	}
	parseString := func() string {
		if pos >= len(text) || text[pos] != '"' {
			fail("expected string")
		}
		start := pos
		pos++
		for pos < len(text) {
			ch := text[pos]
			if ch == '"' {
				pos++
				var out string
				if err := json.Unmarshal([]byte(text[start:pos]), &out); err != nil {
					fail("invalid JSON string: " + err.Error())
				}
				return out
			}
			if ch == '\\' {
				pos += 2
				continue
			}
			if ch < 0x20 {
				fail("unescaped control character")
			}
			pos++
		}
		fail("unterminated string")
		return ""
	}
	parseNumber := func() __jval {
		start := pos
		if pos < len(text) && text[pos] == '-' {
			pos++
		}
		if pos >= len(text) {
			fail("invalid number")
		}
		if text[pos] == '0' {
			pos++
		} else if text[pos] >= '1' && text[pos] <= '9' {
			pos++
			for pos < len(text) && text[pos] >= '0' && text[pos] <= '9' {
				pos++
			}
		} else {
			fail("invalid number")
		}
		if pos < len(text) && text[pos] == '.' {
			pos++
			frac := pos
			for pos < len(text) && text[pos] >= '0' && text[pos] <= '9' {
				pos++
			}
			if pos == frac {
				fail("invalid number")
			}
		}
		if pos < len(text) && (text[pos] == 'e' || text[pos] == 'E') {
			pos++
			if pos < len(text) && (text[pos] == '+' || text[pos] == '-') {
				pos++
			}
			exp := pos
			for pos < len(text) && text[pos] >= '0' && text[pos] <= '9' {
				pos++
			}
			if pos == exp {
				fail("invalid number")
			}
		}
		return __jnum(text[start:pos])
	}
	var parseValue func() __jval
	parseValue = func() __jval {
		skip()
		if pos >= len(text) {
			fail("unexpected end of input")
		}
		ch := text[pos]
		switch ch {
		case '{':
			pos++
			entries := []__jentry{}
			skip()
			if pos < len(text) && text[pos] == '}' {
				pos++
				return __jobj{entries: entries}
			}
			for {
				skip()
				key := parseString()
				skip()
				if pos >= len(text) || text[pos] != ':' {
					fail("expected `:`")
				}
				pos++
				val := parseValue()
				entries = append(entries, __jentry{key: key, val: val})
				skip()
				if pos < len(text) && text[pos] == ',' {
					pos++
					continue
				}
				if pos < len(text) && text[pos] == '}' {
					pos++
					return __jobj{entries: entries}
				}
				fail("expected `,` or `}`")
			}
		case '[':
			pos++
			items := []__jval{}
			skip()
			if pos < len(text) && text[pos] == ']' {
				pos++
				return items
			}
			for {
				items = append(items, parseValue())
				skip()
				if pos < len(text) && text[pos] == ',' {
					pos++
					continue
				}
				if pos < len(text) && text[pos] == ']' {
					pos++
					return items
				}
				fail("expected `,` or `]`")
			}
		case '"':
			return parseString()
		case 't':
			if pos+4 <= len(text) && text[pos:pos+4] == "true" {
				pos += 4
				return true
			}
			fail("invalid JSON token")
		case 'f':
			if pos+5 <= len(text) && text[pos:pos+5] == "false" {
				pos += 5
				return false
			}
			fail("invalid JSON token")
		case 'n':
			if pos+4 <= len(text) && text[pos:pos+4] == "null" {
				pos += 4
				return nil
			}
			fail("invalid JSON token")
		default:
			if ch == '-' || (ch >= '0' && ch <= '9') {
				return parseNumber()
			}
			fail("expected a value")
		}
		return nil
	}
	value := parseValue()
	skip()
	if pos != len(text) {
		fail("trailing characters")
	}
	return value
}

func __jQuote(text string) string {
	var out strings.Builder
	out.WriteByte('"')
	for index := 0; index < len(text); index++ {
		ch := text[index]
		switch ch {
		case '"':
			out.WriteString("\\\"")
		case '\\':
			out.WriteString("\\\\")
		case '\b':
			out.WriteString("\\b")
		case '\f':
			out.WriteString("\\f")
		case '\n':
			out.WriteString("\\n")
		case '\r':
			out.WriteString("\\r")
		case '\t':
			out.WriteString("\\t")
		default:
			if ch < 0x20 {
				out.WriteString(fmt.Sprintf("\\u%04x", ch))
			} else {
				out.WriteByte(ch)
			}
		}
	}
	out.WriteByte('"')
	return out.String()
}

func __jWrite(v __jval) string {
	switch value := v.(type) {
	case nil:
		return "null"
	case bool:
		if value {
			return "true"
		}
		return "false"
	case string:
		return __jQuote(value)
	case __jnum:
		return string(value)
	case []__jval:
		parts := make([]string, len(value))
		for index, item := range value {
			parts[index] = __jWrite(item)
		}
		return "[" + strings.Join(parts, ",") + "]"
	case __jobj:
		parts := make([]string, len(value.entries))
		for index, entry := range value.entries {
			parts[index] = __jQuote(entry.key) + ":" + __jWrite(entry.val)
		}
		return "{" + strings.Join(parts, ",") + "}"
	}
	panic("internal runner error: invalid JSON value")
}

func __jArr(v __jval, p string) []__jval {
	if items, ok := v.([]__jval); ok {
		return items
	}
	__jFail(p, "expected array")
	return nil
}

func __jStr(v __jval, p string) string {
	if text, ok := v.(string); ok {
		return text
	}
	__jFail(p, "expected string")
	return ""
}

func __jObjEntries(v __jval, p string) []__jentry {
	obj, ok := v.(__jobj)
	if !ok {
		__jFail(p, "expected object")
	}
	seen := make(map[string]bool, len(obj.entries))
	for _, entry := range obj.entries {
		if seen[entry.key] {
			__jFail(p+"."+entry.key, "duplicate object key `"+entry.key+"`")
		}
		seen[entry.key] = true
	}
	return obj.entries
}

func __jObjMap(v __jval, p string, allowed []string) map[string]__jval {
	entries := __jObjEntries(v, p)
	out := make(map[string]__jval, len(entries))
	for _, entry := range entries {
		found := false
		for _, name := range allowed {
			if name == entry.key {
				found = true
				break
			}
		}
		if !found {
			__jFail(p+"."+entry.key, "unknown field `"+entry.key+"`")
		}
		out[entry.key] = entry.val
	}
	for _, name := range allowed {
		if _, ok := out[name]; !ok {
			__jFail(p+"."+name, "missing required field `"+name+"`")
		}
	}
	return out
}

func __jTextNumber(v __jval, p string) string {
	if text, ok := v.(string); ok {
		return text
	}
	if raw, ok := v.(__jnum); ok {
		return string(raw)
	}
	__jFail(p, "expected decimal string or JSON number")
	return ""
}

func __jIntText(v __jval, p string) string {
	var text string
	switch value := v.(type) {
	case string:
		text = value
	case __jnum:
		text = string(value)
	default:
		__jFail(p, "expected integer as decimal string or JSON number")
	}
	if !__jIsInteger(text) {
		__jFail(p, "expected an exact integer, got `"+text+"`")
	}
	return text
}

func __jParseInt(v __jval, p string) *big.Int {
	text := __jIntText(v, p)
	n, ok := new(big.Int).SetString(text, 10)
	if !ok {
		__jFail(p, "expected an exact integer, got `"+text+"`")
	}
	return n
}

func __jBigConst(text string) *big.Int {
	n, ok := new(big.Int).SetString(text, 10)
	if !ok {
		panic("internal runner error: invalid integer bound")
	}
	return n
}

func __jCheckRange(n *big.Int, p string, minText string, maxText string, name string) {
	if n.Cmp(__jBigConst(minText)) < 0 || n.Cmp(__jBigConst(maxText)) > 0 {
		__jFail(p, "integer does not fit in `"+name+"`")
	}
}

func __jByteInt(v __jval, p string) byte {
	raw, ok := v.(__jnum)
	if !ok {
		__jFail(p, "expected exact integer byte")
	}
	text := string(raw)
	if !__jIsInteger(text) {
		__jFail(p, "expected an exact integer, got `"+text+"`")
	}
	n, ok := new(big.Int).SetString(text, 10)
	if !ok {
		__jFail(p, "expected an exact integer, got `"+text+"`")
	}
	__jCheckRange(n, p, "0", "255", "byte")
	return byte(n.Uint64())
}

func __jSort[T any](items []T) {
	sort.SliceStable(items, func(left, right int) bool {
		return lt.Cmp(items[left], items[right]) < 0
	})
}

func __jUtf16Encode(text string) lt.Utf16 {
	return lt.Utf16(utf16.Encode([]rune(text)))
}

func __jUtf16Decode(value lt.Utf16) string {
	return string(utf16.Decode([]uint16(value)))
}
"#;

const RUNNER_PRELUDE_I128: &str = r#"
var __jTwo128 = new(big.Int).Lsh(big.NewInt(1), 128)
var __jMask64 = new(big.Int).Sub(new(big.Int).Lsh(big.NewInt(1), 64), big.NewInt(1))
var __jMask128 = new(big.Int).Sub(new(big.Int).Set(__jTwo128), big.NewInt(1))

func __jBigBits(n *big.Int, signed bool) (uint64, uint64) {
	u := new(big.Int).Set(n)
	if signed && u.Sign() < 0 {
		u.Add(u, __jTwo128)
	}
	u.And(u, __jMask128)
	lo := new(big.Int).And(u, __jMask64).Uint64()
	hi := new(big.Int).Rsh(u, 64).Uint64()
	return hi, lo
}

func __jBigToI128(n *big.Int) lt.I128 {
	hi, lo := __jBigBits(n, true)
	return lt.I128FromBits(hi, lo)
}

func __jBigToU128(n *big.Int) lt.U128 {
	hi, lo := __jBigBits(n, false)
	return lt.U128FromBits(hi, lo)
}

"#;
