//! Standalone Python runner generation for `lt call --target py`.

use std::collections::{BTreeSet, HashMap, HashSet};

use lt_hir::types::substitute;
use lt_hir::{TextType, Ty, TypeName};
use lt_ir::{IrEnum, IrModule, IrProgram, IrStruct, RunnerTarget};

use crate::py::{
    binding_symbol, field_member, function_symbol, is_prelude_runtime_enum, py_text_kind,
    type_symbol, variant_member,
};
use crate::EmittedFile;

pub const RUNNER_PATH: &str = "runner.py";

fn py_quote(value: &str) -> String {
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

fn py_bool(value: bool) -> &'static str {
    if value {
        "True"
    } else {
        "False"
    }
}

fn path_index(path: &str, index: &str) -> String {
    format!("__jIndex({path}, {index})")
}

fn path_field(path: &str, field: &str) -> String {
    format!("__jField({path}, {})", py_quote(field))
}

fn encodes_null(ty: &Ty) -> bool {
    matches!(ty, Ty::Option(_) | Ty::Unit)
}

fn native_key(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Int | Ty::Fixed(_) | Ty::Bool | Ty::Str | Ty::Text(_) | Ty::Bytes | Ty::JsonNumber
    )
}

fn text_kind_name(kind: TextType) -> &'static str {
    py_text_kind(kind)
}

fn dims_literal(dims: &[u64]) -> String {
    let parts: Vec<String> = dims.iter().map(|dim| dim.to_string()).collect();
    format!("[{}]", parts.join(", "))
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
            let symbol = function_symbol(program, module_ref, function);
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
            let symbol = binding_symbol(module_ref, binding);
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
    main_body.push_str("    __raw = sys.stdin.read()\n");
    main_body.push_str("    __root = __jParse(__raw)\n");
    let param_names: Vec<String> = params.iter().map(|(name, _)| py_quote(name)).collect();
    main_body.push_str(&format!(
        "    __args = __jObjMap(__root, \"$\", [{}])\n",
        param_names.join(", ")
    ));
    for (index, (name, dec_fn)) in param_refs.iter().enumerate() {
        main_body.push_str(&format!(
            "    __arg{index} = {dec_fn}(__args[{}], {})\n",
            py_quote(name),
            py_quote(&format!("$.{name}"))
        ));
    }
    main_body.push_str(&format!("    __result = {call_expr}\n"));
    main_body.push_str(&format!("    __out = {ret_ref}(__result, \"$\")\n"));
    main_body.push_str("    __lt_stdout.write(__jWrite(__out) + \"\\n\")\n");

    let mut imports = String::new();
    imports.push_str("import json as __lt_json\n");
    imports.push_str("import re as __lt_re\n");
    imports.push_str("import sys\n\n");
    imports.push_str("__lt_stdout = sys.stdout\n");
    imports.push_str("sys.stdout = sys.stderr\n\n");
    imports.push_str("import lt_runtime as _lt\n");
    for id in &codegen.used_modules {
        let Some(module) = program.modules.iter().find(|candidate| candidate.id == *id) else {
            continue;
        };
        imports.push_str(&format!(
            "import gen.{} as m{id}\n",
            module.name.replace('/', ".")
        ));
    }

    let mut contents = String::new();
    contents.push_str("# Generated by Lingua Tungga. Do not edit by hand.\n");
    contents.push_str(&imports);
    contents.push('\n');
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
    contents.push_str("def main() -> None:\n");
    contents.push_str(&main_body);
    contents.push_str(
        "\nif __name__ == \"__main__\":\n    try:\n        main()\n    except Exception as __error:\n        sys.stderr.write(\"lt: \" + str(__error) + \"\\n\")\n        sys.exit(1)\n",
    );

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
                if is_prelude_runtime_enum(self.program, name) {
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

    fn dec_ref(&mut self, ty: &Ty) -> Result<String, String> {
        let key = format!("{ty:?}");
        if let Some(id) = self.dec_ids.get(&key) {
            return Ok(format!("__ldec{id}"));
        }
        let id = self.dec_defs.len();
        self.dec_ids.insert(key, id);
        self.dec_defs.push(String::new());
        let body = self.build_dec(ty)?;
        self.dec_defs[id] = format!("def __ldec{id}(v, p):\n{body}\n");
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
        let body = self.build_enc(ty)?;
        self.enc_defs[id] = format!("def __lenc{id}(v, p):\n{body}\n");
        Ok(format!("__lenc{id}"))
    }

    fn build_dec(&mut self, ty: &Ty) -> Result<String, String> {
        let mut lines: Vec<String> = Vec::new();
        match ty {
            Ty::Unit => {
                lines.push("    if v is not None:".into());
                lines.push("        raise ValueError(p + \": expected null for Unit\")".into());
                lines.push("    return None".into());
            }
            Ty::Bool => {
                lines.push("    if not isinstance(v, bool):".into());
                lines.push("        raise ValueError(p + \": expected boolean\")".into());
                lines.push("    return v".into());
            }
            Ty::Int => lines.push("    return __jDecInt(v, p)".into()),
            Ty::Fixed(kind) => {
                lines.push(format!(
                    "    return __jDecFixed(v, p, {}, {}, {})",
                    kind.bits(),
                    py_bool(kind.signed()),
                    py_quote(kind.name())
                ));
            }
            Ty::Decimal => {
                lines.push("    text = __jTextNumber(v, p)".into());
                lines.push("    parsed = _lt.decimal_parse_raw(text)".into());
                lines.push("    if parsed is None:".into());
                lines.push(
                    "        raise ValueError(p + \": invalid decimal `\" + text + \"`\")".into(),
                );
                lines.push("    return parsed".into());
            }
            Ty::DecimalFixed { scale, width } => {
                let bits = width.bits();
                lines.push("    text = __jTextNumber(v, p)".into());
                lines.push(format!(
                    "    parsed = _lt.decimal_fixed_parse(text, {scale}, {bits})"
                ));
                lines.push("    if parsed.tag != \"some\":".into());
                lines.push(format!(
                    "        raise ValueError(p + {})",
                    py_quote(&format!(
                        ": invalid decimal for `Decimal<{scale}, {}>`",
                        width.name()
                    ))
                ));
                lines.push("    return parsed.values[0]".into());
            }
            Ty::JsonNumber => {
                lines.push("    text = __jTextNumber(v, p)".into());
                lines.push("    if not _lt.json_number_valid(text):".into());
                lines.push("        raise ValueError(p + \": invalid JsonNumber\")".into());
                lines.push("    return text".into());
            }
            Ty::Str => lines.push("    return __jStr(v, p)".into()),
            Ty::Text(kind) => {
                lines.push("    text = __jStr(v, p)".into());
                match kind {
                    TextType::Utf16 => {
                        lines.push("    return _lt.Utf16.from_str(text)".into());
                    }
                    TextType::Ascii => {
                        lines.push("    if any(ord(ch) > 0x7F for ch in text):".into());
                        lines.push(
                            "        raise ValueError(p + \": Ascii contains a non-ASCII code point\")"
                                .into(),
                        );
                        lines.push("    return text".into());
                    }
                    TextType::Utf8 | TextType::Utf32 => {
                        let kind_name = text_kind_name(*kind);
                        lines
                            .push("    if any(0xD800 <= ord(ch) <= 0xDFFF for ch in text):".into());
                        lines.push(format!(
                            "        raise ValueError(p + {})",
                            py_quote(&format!(": {kind_name} contains a lone surrogate"))
                        ));
                        lines.push("    return text".into());
                    }
                }
            }
            Ty::Bytes => {
                let items = self.fresh("items");
                let out = self.fresh("out");
                let index = self.fresh("i");
                lines.push(format!("    {items} = __jArr(v, p)"));
                lines.push(format!("    {out} = []"));
                lines.push(format!("    for {index} in range(len({items})):"));
                lines.push(format!(
                    "        {out}.append(__jDecByte({items}[{index}], {}))",
                    path_index("p", &index)
                ));
                lines.push(format!("    return bytes({out})"));
            }
            Ty::List(inner) => {
                let inner_fn = self.dec_ref(inner)?;
                let items = self.fresh("items");
                let out = self.fresh("out");
                let index = self.fresh("i");
                lines.push(format!("    {items} = __jArr(v, p)"));
                lines.push(format!("    {out} = []"));
                lines.push(format!("    for {index} in range(len({items})):"));
                lines.push(format!(
                    "        {out}.append({inner_fn}({items}[{index}], {}))",
                    path_index("p", &index)
                ));
                lines.push(format!("    return {out}"));
            }
            Ty::Array(inner, dims) => {
                let inner_fn = self.dec_ref(inner)?;
                lines.push(format!(
                    "    return __jDecodeArray(v, p, {}, {inner_fn})",
                    dims_literal(dims)
                ));
            }
            Ty::Set(inner) => {
                let inner_fn = self.dec_ref(inner)?;
                let items = self.fresh("items");
                let out = self.fresh("out");
                let index = self.fresh("i");
                lines.push(format!("    {items} = __jArr(v, p)"));
                lines.push(format!("    {out} = []"));
                lines.push(format!("    for {index} in range(len({items})):"));
                lines.push(format!(
                    "        {out}.append({inner_fn}({items}[{index}], {}))",
                    path_index("p", &index)
                ));
                if native_key(inner) {
                    lines.push(format!("    return set({out})"));
                } else {
                    lines.push(format!("    return _lt.LSet.create({out})"));
                }
            }
            Ty::Map(key_ty, value_ty) => {
                let key_fn = self.dec_ref(key_ty)?;
                let value_fn = self.dec_ref(value_ty)?;
                let entries = self.fresh("entries");
                let out = self.fresh("out");
                let index = self.fresh("i");
                let entry = self.fresh("entry");
                let key = self.fresh("key");
                let value = self.fresh("value");
                lines.push(format!("    {entries} = __jArr(v, p)"));
                if native_key(key_ty) {
                    lines.push(format!("    {out} = {{}}"));
                } else {
                    lines.push(format!("    {out} = []"));
                }
                lines.push(format!("    for {index} in range(len({entries})):"));
                let entry_path = path_index("p", &index);
                lines.push(format!(
                    "        {entry} = __jArr({entries}[{index}], {entry_path})"
                ));
                lines.push(format!("        if len({entry}) != 2:"));
                lines.push(format!(
                    "            raise ValueError({entry_path} + \": map entry must be a 2-element array\")"
                ));
                lines.push(format!(
                    "        {key} = {key_fn}({entry}[0], {})",
                    path_index(&entry_path, "0")
                ));
                lines.push(format!(
                    "        {value} = {value_fn}({entry}[1], {})",
                    path_index(&entry_path, "1")
                ));
                if native_key(key_ty) {
                    lines.push(format!("        {out}[{key}] = {value}"));
                } else {
                    lines.push(format!("        {out}.append(({key}, {value}))"));
                }
                if native_key(key_ty) {
                    lines.push(format!("    return {out}"));
                } else {
                    lines.push(format!("    return _lt.LMap.create({out})"));
                }
            }
            Ty::Dict(value_ty) => {
                let value_fn = self.dec_ref(value_ty)?;
                let pairs = self.fresh("pairs");
                let out = self.fresh("out");
                let index = self.fresh("i");
                let key = self.fresh("key");
                lines.push(format!("    {pairs} = __jObjEntries(v, p)"));
                lines.push(format!("    {out} = {{}}"));
                lines.push(format!("    for {index} in range(len({pairs})):"));
                lines.push(format!("        {key} = {pairs}[{index}][0]"));
                lines.push(format!(
                    "        {out}[{key}] = {value_fn}({pairs}[{index}][1], {})",
                    path_field("p", &key)
                ));
                lines.push(format!("    return {out}"));
            }
            Ty::Option(inner) => {
                let inner_fn = self.dec_ref(inner)?;
                if encodes_null(inner) {
                    let fields = self.fresh("fields");
                    lines.push("    if v is None:".into());
                    lines.push("        return _lt.None_()".into());
                    lines.push(format!("    {fields} = __jObjMap(v, p, [\"some\"])"));
                    lines.push(format!(
                        "    return _lt.Some({inner_fn}({fields}[\"some\"], {}))",
                        path_field("p", "some")
                    ));
                } else {
                    lines.push("    if v is None:".into());
                    lines.push("        return _lt.None_()".into());
                    lines.push(format!("    return _lt.Some({inner_fn}(v, p))"));
                }
            }
            Ty::Result(ok_ty, err_ty) => {
                let ok_fn = self.dec_ref(ok_ty)?;
                let err_fn = self.dec_ref(err_ty)?;
                let pairs = self.fresh("pairs");
                let key = self.fresh("key");
                let value = self.fresh("value");
                lines.push(format!("    {pairs} = __jObj(v, p)"));
                lines.push(format!("    if len({pairs}) != 1:"));
                lines.push(
                    "        raise ValueError(p + \": Result must be encoded as {\\\"ok\\\": value} or {\\\"err\\\": value}\")"
                        .into(),
                );
                lines.push(format!("    {key} = {pairs}[0][0]"));
                lines.push(format!("    {value} = {pairs}[0][1]"));
                lines.push(format!("    if {key} == \"ok\":"));
                lines.push(format!(
                    "        return _lt.Ok({ok_fn}({value}, {}))",
                    path_field("p", "ok")
                ));
                lines.push(format!("    if {key} == \"err\":"));
                lines.push(format!(
                    "        return _lt.Err({err_fn}({value}, {}))",
                    path_field("p", "err")
                ));
                lines.push(format!(
                    "    raise ValueError(p + \": unknown Result wrapper `\" + {key} + \"`\")"
                ));
            }
            Ty::Named(name, args) => {
                if self.is_prelude_pair(name) {
                    if args.len() != 2 {
                        return Err(format!("Pair expects 2 type arguments, got {}", args.len()));
                    }
                    let first_fn = self.dec_ref(&args[0])?;
                    let second_fn = self.dec_ref(&args[1])?;
                    let module = self.module(name.module)?;
                    self.used_modules.insert(module.id);
                    let class = format!(
                        "m{}.{}",
                        module.id,
                        type_symbol(self.program, module.id, "Pair")
                    );
                    let items = self.fresh("items");
                    lines.push(format!("    {items} = __jArr(v, p)"));
                    lines.push(format!("    if len({items}) != 2:"));
                    lines.push(
                        "        raise ValueError(p + \": Pair must be a 2-element array\")".into(),
                    );
                    let first = field_member("first");
                    let second = field_member("second");
                    lines.push(format!(
                        "    return {class}({first}={first_fn}({items}[0], {}), {second}={second_fn}({items}[1], {}))",
                        path_index("p", "0"),
                        path_index("p", "1")
                    ));
                } else if is_prelude_runtime_enum(self.program, name) {
                    let module = self.module(name.module)?;
                    let decl = module
                        .enums
                        .iter()
                        .find(|decl| decl.name == name.name)
                        .ok_or_else(|| {
                            format!("cannot resolve enum type `{name}` in program IR")
                        })?;
                    let subst = HashMap::new();
                    let class = format!("_lt.{}", name.name);
                    self.build_dec_enum(&mut lines, decl, &subst, &class)?;
                } else if let Ok((decl, subst)) = self.lookup_struct(name, args) {
                    let module = self.module(name.module)?;
                    self.used_modules.insert(module.id);
                    let class = format!(
                        "m{}.{}",
                        module.id,
                        type_symbol(self.program, module.id, &decl.name)
                    );
                    let mut field_specs = Vec::new();
                    for field in &decl.fields {
                        let field_ty = substitute(&field.ty, &subst);
                        let fn_ref = self.dec_ref(&field_ty)?;
                        field_specs.push((field.name.clone(), field_member(&field.name), fn_ref));
                    }
                    let names: Vec<String> = decl
                        .fields
                        .iter()
                        .map(|field| py_quote(&field.name))
                        .collect();
                    let fields = self.fresh("fields");
                    lines.push(format!(
                        "    {fields} = __jObjMap(v, p, [{}])",
                        names.join(", ")
                    ));
                    if field_specs.is_empty() {
                        lines.push(format!("    return {class}()"));
                    } else {
                        let rendered: Vec<String> = field_specs
                            .iter()
                            .map(|(source, member, fn_ref)| {
                                format!(
                                    "{member}={fn_ref}({fields}[{source}], {})",
                                    path_field("p", source),
                                    source = py_quote(source)
                                )
                            })
                            .collect();
                        lines.push(format!("    return {class}({})", rendered.join(", ")));
                    }
                } else if let Ok((decl, subst)) = self.lookup_enum(name, args) {
                    let module = self.module(name.module)?;
                    self.used_modules.insert(module.id);
                    let class = format!(
                        "m{}.{}",
                        module.id,
                        type_symbol(self.program, module.id, &decl.name)
                    );
                    self.build_dec_enum(&mut lines, decl, &subst, &class)?;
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

    fn build_dec_enum(
        &mut self,
        lines: &mut Vec<String>,
        decl: &'a IrEnum,
        subst: &HashMap<String, Ty>,
        class: &str,
    ) -> Result<(), String> {
        let mut variant_refs: Vec<(String, Vec<String>)> = Vec::new();
        for variant in &decl.variants {
            let mut refs = Vec::new();
            for payload in &variant.payload {
                let payload_ty = substitute(payload, subst);
                refs.push(self.dec_ref(&payload_ty)?);
            }
            variant_refs.push((variant.name.clone(), refs));
        }
        let name_var = self.fresh("name");
        let payload = self.fresh("payload");
        lines.push("    if isinstance(v, str):".into());
        for (variant, refs) in &variant_refs {
            lines.push(format!("        if v == {}:", py_quote(variant)));
            if refs.is_empty() {
                lines.push(format!(
                    "            return {class}.{}",
                    variant_member(variant)
                ));
            } else {
                lines.push(format!(
                    "            raise ValueError(p + {})",
                    py_quote(&format!(
                        ": variant `{variant}` expects {} payload value(s)",
                        refs.len()
                    ))
                ));
            }
        }
        lines.push("        raise ValueError(p + \": unknown variant `\" + v + \"`\")".into());
        lines.push("    __pairs = __jObj(v, p)".into());
        lines.push("    if len(__pairs) != 1:".into());
        lines.push(
            "        raise ValueError(p + \": enum object must contain exactly one variant key\")"
                .into(),
        );
        lines.push(format!("    {name_var} = __pairs[0][0]"));
        lines.push(format!("    {payload} = __pairs[0][1]"));
        for (variant, refs) in &variant_refs {
            lines.push(format!("    if {name_var} == {}:", py_quote(variant)));
            if refs.is_empty() {
                lines.push(format!(
                    "        raise ValueError(p + {})",
                    py_quote(&format!(
                        ": variant `{variant}` has no payload; encode it as a string"
                    ))
                ));
            } else if refs.len() == 1 {
                lines.push(format!(
                    "        return {class}.{}({}({payload}, {}))",
                    variant_member(variant),
                    refs[0],
                    path_field("p", variant)
                ));
            } else {
                let items = self.fresh("items");
                lines.push(format!(
                    "        {items} = __jArr({payload}, {})",
                    path_field("p", variant)
                ));
                lines.push(format!("        if len({items}) != {}:", refs.len()));
                lines.push(format!(
                    "            raise ValueError({} + {})",
                    path_field("p", variant),
                    py_quote(&format!(
                        ": variant `{variant}` expects {} payload values",
                        refs.len()
                    ))
                ));
                let args: Vec<String> = refs
                    .iter()
                    .enumerate()
                    .map(|(index, fn_ref)| {
                        format!(
                            "{fn_ref}({items}[{index}], {})",
                            path_index(&path_field("p", variant), &index.to_string())
                        )
                    })
                    .collect();
                lines.push(format!(
                    "        return {class}.{}({})",
                    variant_member(variant),
                    args.join(", ")
                ));
            }
        }
        lines.push(format!(
            "    raise ValueError(p + \": unknown variant `\" + {name_var} + \"`\")"
        ));
        Ok(())
    }

    fn build_enc(&mut self, ty: &Ty) -> Result<String, String> {
        let mut lines: Vec<String> = Vec::new();
        match ty {
            Ty::Unit => {
                lines.push("    if v is not None:".into());
                lines.push("        raise ValueError(p + \": expected Unit value\")".into());
                lines.push("    return None".into());
            }
            Ty::Bool => {
                lines.push("    if not isinstance(v, bool):".into());
                lines.push("        raise ValueError(p + \": expected boolean value\")".into());
                lines.push("    return v".into());
            }
            Ty::Int => lines.push("    return __jEncInt(v, p)".into()),
            Ty::Fixed(kind) => {
                lines.push(format!(
                    "    return __jEncFixed(v, p, {}, {}, {})",
                    kind.bits(),
                    py_bool(kind.signed()),
                    py_quote(kind.name())
                ));
            }
            Ty::Decimal => {
                lines.push("    if not isinstance(v, _lt.Decimal):".into());
                lines.push("        raise ValueError(p + \": expected Decimal value\")".into());
                lines.push("    return v.to_display()".into());
            }
            Ty::DecimalFixed { scale, width } => {
                lines.push("    if isinstance(v, bool) or not isinstance(v, int):".into());
                lines.push("        raise ValueError(p + \": expected Decimal value\")".into());
                lines.push(format!(
                    "    if v < {} or v > {}:",
                    width.min(),
                    width.max()
                ));
                lines.push(format!(
                    "        raise ValueError(p + {})",
                    py_quote(&format!(
                        ": value does not fit in `Decimal<{scale}, {}>`",
                        width.name()
                    ))
                ));
                lines.push(format!("    return _lt.decimal_fixed_display(v, {scale})"));
            }
            Ty::JsonNumber => {
                lines.push("    if not isinstance(v, str):".into());
                lines.push("        raise ValueError(p + \": expected JsonNumber value\")".into());
                lines.push("    if not _lt.json_number_valid(v):".into());
                lines.push("        raise ValueError(p + \": invalid JsonNumber\")".into());
                lines.push("    return __JNum(v)".into());
            }
            Ty::Str => {
                lines.push("    if not isinstance(v, str):".into());
                lines.push("        raise ValueError(p + \": expected string value\")".into());
                lines.push("    return v".into());
            }
            Ty::Text(kind) => match kind {
                TextType::Utf16 => {
                    lines.push("    if not isinstance(v, _lt.Utf16):".into());
                    lines.push("        raise ValueError(p + \": expected Utf16 value\")".into());
                    lines.push("    return str(v)".into());
                }
                TextType::Ascii => {
                    lines.push("    if not isinstance(v, str):".into());
                    lines.push("        raise ValueError(p + \": expected text value\")".into());
                    lines.push("    if any(ord(ch) > 0x7F for ch in v):".into());
                    lines.push(
                        "        raise ValueError(p + \": Ascii contains a non-ASCII code point\")"
                            .into(),
                    );
                    lines.push("    return v".into());
                }
                TextType::Utf8 | TextType::Utf32 => {
                    let kind_name = text_kind_name(*kind);
                    lines.push("    if not isinstance(v, str):".into());
                    lines.push("        raise ValueError(p + \": expected text value\")".into());
                    lines.push("    if any(0xD800 <= ord(ch) <= 0xDFFF for ch in v):".into());
                    lines.push(format!(
                        "        raise ValueError(p + {})",
                        py_quote(&format!(": {kind_name} contains a lone surrogate"))
                    ));
                    lines.push("    return v".into());
                }
            },
            Ty::Bytes => {
                let out = self.fresh("out");
                let index = self.fresh("i");
                lines.push("    if not isinstance(v, bytes):".into());
                lines.push("        raise ValueError(p + \": expected Bytes value\")".into());
                lines.push(format!("    {out} = []"));
                lines.push(format!("    for {index} in range(len(v)):"));
                lines.push(format!("        {out}.append(__JNum(str(v[{index}])))"));
                lines.push(format!("    return {out}"));
            }
            Ty::List(inner) => {
                let inner_fn = self.enc_ref(inner)?;
                let out = self.fresh("out");
                let index = self.fresh("i");
                lines.push("    if not isinstance(v, list):".into());
                lines.push("        raise ValueError(p + \": expected List value\")".into());
                lines.push(format!("    {out} = []"));
                lines.push(format!("    for {index} in range(len(v)):"));
                lines.push(format!(
                    "        {out}.append({inner_fn}(v[{index}], {}))",
                    path_index("p", &index)
                ));
                lines.push(format!("    return {out}"));
            }
            Ty::Array(inner, dims) => {
                let inner_fn = self.enc_ref(inner)?;
                lines.push(format!(
                    "    return __jEncodeArray(v, p, {}, {inner_fn})",
                    dims_literal(dims)
                ));
            }
            Ty::Set(inner) => {
                let inner_fn = self.enc_ref(inner)?;
                let items = self.fresh("items");
                let out = self.fresh("out");
                let index = self.fresh("i");
                if native_key(inner) {
                    lines.push("    if not isinstance(v, set):".into());
                    lines.push("        raise ValueError(p + \": expected Set value\")".into());
                    lines.push(format!("    {items} = _lt.set_items(v)"));
                } else {
                    lines.push("    if not isinstance(v, _lt.LSet):".into());
                    lines.push("        raise ValueError(p + \": expected Set value\")".into());
                    lines.push(format!("    {items} = v.items"));
                }
                lines.push(format!("    {out} = []"));
                lines.push(format!("    for {index} in range(len({items})):"));
                lines.push(format!(
                    "        {out}.append({inner_fn}({items}[{index}], {}))",
                    path_index("p", &index)
                ));
                lines.push(format!("    return {out}"));
            }
            Ty::Map(key_ty, value_ty) => {
                let key_fn = self.enc_ref(key_ty)?;
                let value_fn = self.enc_ref(value_ty)?;
                let entries = self.fresh("entries");
                let out = self.fresh("out");
                let index = self.fresh("i");
                let key = self.fresh("key");
                let value = self.fresh("value");
                if native_key(key_ty) {
                    lines.push("    if not isinstance(v, dict):".into());
                    lines.push("        raise ValueError(p + \": expected Map value\")".into());
                    lines.push(format!(
                        "    {entries} = _lt.map_entries(v, lambda k, item: (k, item))"
                    ));
                } else {
                    lines.push("    if not isinstance(v, _lt.LMap):".into());
                    lines.push("        raise ValueError(p + \": expected Map value\")".into());
                    lines.push(format!("    {entries} = v.entries"));
                }
                lines.push(format!("    {out} = []"));
                lines.push(format!("    for {index} in range(len({entries})):"));
                let entry_path = path_index("p", &index);
                lines.push(format!("        {key} = {entries}[{index}][0]"));
                lines.push(format!("        {value} = {entries}[{index}][1]"));
                lines.push(format!(
                    "        {out}.append([{key_fn}({key}, {}), {value_fn}({value}, {})])",
                    path_index(&entry_path, "0"),
                    path_index(&entry_path, "1")
                ));
                lines.push(format!("    return {out}"));
            }
            Ty::Dict(value_ty) => {
                let value_fn = self.enc_ref(value_ty)?;
                let out = self.fresh("out");
                let key = self.fresh("key");
                let value = self.fresh("value");
                lines.push("    if not isinstance(v, dict):".into());
                lines.push("        raise ValueError(p + \": expected Dict value\")".into());
                lines.push(format!("    {out} = []"));
                lines.push(format!("    for {key}, {value} in v.items():"));
                lines.push(format!(
                    "        {out}.append(({key}, {value_fn}({value}, {})))",
                    path_field("p", &key)
                ));
                lines.push(format!("    return __JObj({out})"));
            }
            Ty::Option(inner) => {
                let inner_fn = self.enc_ref(inner)?;
                let value = self.fresh("value");
                let encoded = self.fresh("encoded");
                lines.push(
                    "    if v is None or not hasattr(v, \"tag\") or not hasattr(v, \"values\"):"
                        .into(),
                );
                lines.push("        raise ValueError(p + \": expected Option value\")".into());
                lines.push("    if v.tag == \"none\":".into());
                lines.push("        return None".into());
                lines.push("    if v.tag != \"some\":".into());
                lines.push("        raise ValueError(p + \": expected Option value\")".into());
                lines.push(format!("    {value} = v.values[0]"));
                lines.push(format!("    {encoded} = {inner_fn}({value}, p)"));
                if encodes_null(inner) {
                    lines.push(format!("    return __JObj([(\"some\", {encoded})])"));
                } else {
                    lines.push(format!("    return {encoded}"));
                }
            }
            Ty::Result(ok_ty, err_ty) => {
                let ok_fn = self.enc_ref(ok_ty)?;
                let err_fn = self.enc_ref(err_ty)?;
                lines.push(
                    "    if v is None or not hasattr(v, \"tag\") or not hasattr(v, \"values\"):"
                        .into(),
                );
                lines.push("        raise ValueError(p + \": expected Result value\")".into());
                lines.push("    if v.tag == \"ok\":".into());
                lines.push(format!(
                    "        return __JObj([(\"ok\", {ok_fn}(v.values[0], {}))])",
                    path_field("p", "ok")
                ));
                lines.push("    if v.tag == \"err\":".into());
                lines.push(format!(
                    "        return __JObj([(\"err\", {err_fn}(v.values[0], {}))])",
                    path_field("p", "err")
                ));
                lines.push("    raise ValueError(p + \": expected Result value\")".into());
            }
            Ty::Named(name, args) => {
                if self.is_prelude_pair(name) {
                    if args.len() != 2 {
                        return Err(format!("Pair expects 2 type arguments, got {}", args.len()));
                    }
                    let first_fn = self.enc_ref(&args[0])?;
                    let second_fn = self.enc_ref(&args[1])?;
                    let module = self.module(name.module)?;
                    self.used_modules.insert(module.id);
                    let class = format!(
                        "m{}.{}",
                        module.id,
                        type_symbol(self.program, module.id, "Pair")
                    );
                    let first = field_member("first");
                    let second = field_member("second");
                    lines.push(format!("    if not isinstance(v, {class}):"));
                    lines.push("        raise ValueError(p + \": expected Pair value\")".into());
                    lines.push(format!(
                        "    return [{first_fn}(getattr(v, {}), {}), {second_fn}(getattr(v, {}), {})]",
                        py_quote(&first),
                        path_index("p", "0"),
                        py_quote(&second),
                        path_index("p", "1")
                    ));
                } else if is_prelude_runtime_enum(self.program, name) {
                    let module = self.module(name.module)?;
                    let decl = module
                        .enums
                        .iter()
                        .find(|decl| decl.name == name.name)
                        .ok_or_else(|| {
                            format!("cannot resolve enum type `{name}` in program IR")
                        })?;
                    let subst = HashMap::new();
                    let class = format!("_lt.{}", name.name);
                    self.build_enc_enum(&mut lines, decl, &subst, &class)?;
                } else if let Ok((decl, subst)) = self.lookup_struct(name, args) {
                    let module = self.module(name.module)?;
                    self.used_modules.insert(module.id);
                    let class = format!(
                        "m{}.{}",
                        module.id,
                        type_symbol(self.program, module.id, &decl.name)
                    );
                    let mut field_specs = Vec::new();
                    for field in &decl.fields {
                        let field_ty = substitute(&field.ty, &subst);
                        let fn_ref = self.enc_ref(&field_ty)?;
                        field_specs.push((field.name.clone(), field_member(&field.name), fn_ref));
                    }
                    let out = self.fresh("out");
                    lines.push(format!("    if not isinstance(v, {class}):"));
                    lines.push("        raise ValueError(p + \": expected struct value\")".into());
                    lines.push(format!("    {out} = []"));
                    for (source, member, fn_ref) in &field_specs {
                        lines.push(format!(
                            "    {out}.append(({}, {fn_ref}(getattr(v, {}), {})))",
                            py_quote(source),
                            py_quote(member),
                            path_field("p", source)
                        ));
                    }
                    lines.push(format!("    return __JObj({out})"));
                } else if let Ok((decl, subst)) = self.lookup_enum(name, args) {
                    let module = self.module(name.module)?;
                    self.used_modules.insert(module.id);
                    let class = format!(
                        "m{}.{}",
                        module.id,
                        type_symbol(self.program, module.id, &decl.name)
                    );
                    self.build_enc_enum(&mut lines, decl, &subst, &class)?;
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

    fn build_enc_enum(
        &mut self,
        lines: &mut Vec<String>,
        decl: &'a IrEnum,
        subst: &HashMap<String, Ty>,
        class: &str,
    ) -> Result<(), String> {
        let mut variant_refs: Vec<(String, Vec<String>)> = Vec::new();
        for variant in &decl.variants {
            let mut refs = Vec::new();
            for payload in &variant.payload {
                let payload_ty = substitute(payload, subst);
                refs.push(self.enc_ref(&payload_ty)?);
            }
            variant_refs.push((variant.name.clone(), refs));
        }
        lines.push(format!("    if not isinstance(v, {class}):"));
        lines.push("        raise ValueError(p + \": expected enum value\")".into());
        for (variant, refs) in &variant_refs {
            lines.push(format!("    if v.tag == {}:", py_quote(variant)));
            if refs.is_empty() {
                lines.push(format!("        return {}", py_quote(variant)));
            } else if refs.len() == 1 {
                lines.push(format!(
                    "        return __JObj([({}, {}(v.values[0], {}))])",
                    py_quote(variant),
                    refs[0],
                    path_field("p", variant)
                ));
            } else {
                let items: Vec<String> = refs
                    .iter()
                    .enumerate()
                    .map(|(index, fn_ref)| {
                        format!(
                            "{fn_ref}(v.values[{index}], {})",
                            path_index(&path_field("p", variant), &index.to_string())
                        )
                    })
                    .collect();
                lines.push(format!(
                    "        return __JObj([({}, [{}])])",
                    py_quote(variant),
                    items.join(", ")
                ));
            }
        }
        lines
            .push("    raise ValueError(p + \": unknown enum tag `\" + str(v.tag) + \"`\")".into());
        Ok(())
    }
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

const RUNNER_PRELUDE: &str = r#"
__INT_RE = __lt_re.compile(r"-?[0-9]+")


class __JNum:
    __slots__ = ("raw",)

    def __init__(self, raw):
        self.raw = raw


class __JObj:
    __slots__ = ("pairs",)

    def __init__(self, pairs):
        self.pairs = pairs


def __jParse(text):
    def reject(token):
        raise ValueError("invalid JSON constant `" + token + "`")

    try:
        return __lt_json.loads(
            text,
            parse_int=__JNum,
            parse_float=__JNum,
            parse_constant=reject,
            object_pairs_hook=__JObj,
        )
    except ValueError as error:
        raise ValueError("invalid JSON input: " + str(error))


def __jQuote(text):
    return __lt_json.dumps(text, ensure_ascii=False)


def __jWrite(v):
    if v is None:
        return "null"
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, __JNum):
        return v.raw
    if isinstance(v, str):
        return __jQuote(v)
    if isinstance(v, list):
        return "[" + ",".join(__jWrite(item) for item in v) + "]"
    if isinstance(v, __JObj):
        return "{" + ",".join(
            __jQuote(key) + ":" + __jWrite(item) for key, item in v.pairs
        ) + "}"
    raise ValueError("internal runner error: invalid JSON value")


def __jObj(v, p):
    if isinstance(v, __JObj):
        return v.pairs
    raise ValueError(p + ": expected object")


def __jArr(v, p):
    if isinstance(v, list):
        return v
    raise ValueError(p + ": expected array")


def __jStr(v, p):
    if isinstance(v, str):
        return v
    raise ValueError(p + ": expected string")


def __jNumRaw(v):
    if isinstance(v, __JNum):
        return v.raw
    return None


def __jTextNumber(v, p):
    if isinstance(v, str):
        return v
    if isinstance(v, __JNum):
        return v.raw
    raise ValueError(p + ": expected decimal string or JSON number")


def __jIntText(v, p):
    if isinstance(v, str):
        text = v
    elif isinstance(v, __JNum):
        text = v.raw
    else:
        raise ValueError(p + ": expected integer as decimal string or JSON number")
    if __INT_RE.fullmatch(text) is None:
        raise ValueError(p + ": expected an exact integer, got `" + text + "`")
    return text


def __jObjMap(v, p, allowed):
    pairs = __jObj(v, p)
    out = {}
    for key, item in pairs:
        if key not in allowed:
            raise ValueError(p + "." + key + ": unknown field `" + key + "`")
        if key in out:
            raise ValueError(p + "." + key + ": duplicate field `" + key + "`")
        out[key] = item
    for key in allowed:
        if key not in out:
            raise ValueError(p + "." + key + ": missing required field `" + key + "`")
    return out


def __jObjEntries(v, p):
    pairs = __jObj(v, p)
    seen = set()
    for key, _item in pairs:
        if key in seen:
            raise ValueError(p + "." + key + ": duplicate object key `" + key + "`")
        seen.add(key)
    return pairs


def __jIndex(path, index):
    return path + "[" + str(index) + "]"


def __jField(path, field):
    return path + "." + field


def __jDecInt(v, p):
    value = int(__jIntText(v, p))
    if value < -(1 << 63) or value > (1 << 63) - 1:
        raise ValueError(p + ": integer does not fit in Int (i64)")
    return value


def __jDecFixed(v, p, bits, signed, name):
    value = int(__jIntText(v, p))
    low = -(1 << (bits - 1)) if signed else 0
    high = (1 << (bits - 1)) - 1 if signed else (1 << bits) - 1
    if value < low or value > high:
        raise ValueError(p + ": integer does not fit in `" + name + "`")
    return value


def __jDecByte(v, p):
    raw = __jNumRaw(v)
    if raw is None or __INT_RE.fullmatch(raw) is None:
        raise ValueError(p + ": expected byte integer")
    value = int(raw)
    if value < 0 or value > 255:
        raise ValueError(p + ": byte must be in 0..=255")
    return value


def __jEncInt(v, p):
    if isinstance(v, bool) or not isinstance(v, int):
        raise ValueError(p + ": expected Int value")
    if v < -(1 << 63) or v > (1 << 63) - 1:
        raise ValueError(p + ": Int value out of range")
    return str(v)


def __jEncFixed(v, p, bits, signed, name):
    if isinstance(v, bool) or not isinstance(v, int):
        raise ValueError(p + ": expected fixed-width integer value")
    low = -(1 << (bits - 1)) if signed else 0
    high = (1 << (bits - 1)) - 1 if signed else (1 << bits) - 1
    if v < low or v > high:
        raise ValueError(p + ": value does not fit in `" + name + "`")
    return str(v)


def __jDecodeArray(v, p, dims, leaf):
    if not dims:
        return leaf(v, p)
    items = __jArr(v, p)
    if len(items) != dims[0]:
        raise ValueError(
            p + ": expected array of length " + str(dims[0]) + ", got " + str(len(items))
        )
    return tuple(
        __jDecodeArray(items[index], __jIndex(p, index), dims[1:], leaf)
        for index in range(len(items))
    )


def __jEncodeArray(v, p, dims, leaf):
    if not dims:
        return leaf(v, p)
    if not isinstance(v, tuple):
        raise ValueError(p + ": expected array value")
    if len(v) != dims[0]:
        raise ValueError(p + ": expected array of length " + str(dims[0]))
    return [
        __jEncodeArray(v[index], __jIndex(p, index), dims[1:], leaf)
        for index in range(len(v))
    ]
"#;
