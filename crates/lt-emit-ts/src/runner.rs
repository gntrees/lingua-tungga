//! Standalone TypeScript runner generation for `lt call --target ts`.

use std::collections::{BTreeSet, HashMap};

use lt_hir::types::substitute;
use lt_hir::{TextType, Ty, TypeName};
use lt_ir::{IrEnum, IrModule, IrProgram, IrStruct, RunnerTarget};

use crate::ts::{binding_symbol, function_symbol, is_prelude_runtime_enum, type_symbol};
use crate::EmittedFile;

pub const RUNNER_PATH: &str = "_lt_runner/runner.ts";

fn js_quote(value: &str) -> String {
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

fn path_index(path: &str, index: &str) -> String {
    format!("({path}) + \"[\" + ({index}) + \"]\"")
}

fn path_field(path: &str, field: &str) -> String {
    format!("({path}) + {}", js_quote(&format!(".{field}")))
}

fn encodes_null(ty: &Ty) -> bool {
    matches!(ty, Ty::Option(_) | Ty::Unit)
}

fn native_key(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Int | Ty::Fixed(_) | Ty::Bool | Ty::Str | Ty::Text(_) | Ty::JsonNumber
    )
}

fn text_kind_name(kind: TextType) -> &'static str {
    match kind {
        TextType::Ascii => "ascii",
        TextType::Utf8 => "utf8",
        TextType::Utf16 => "utf16",
        TextType::Utf32 => "utf32",
    }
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
            let symbol = function_symbol(module_ref, function);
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

    let mut main_body = String::new();
    main_body.push_str("  const __raw = readFileSync(0, \"utf8\");\n");
    main_body.push_str("  const __root = __jParse(__raw);\n");
    let param_names: Vec<String> = params.iter().map(|(name, _)| js_quote(name)).collect();
    main_body.push_str(&format!(
        "  const __args = __jObjMap(__root, \"$\", [{}]);\n",
        param_names.join(", ")
    ));
    for (index, (name, dec_fn)) in param_refs.iter().enumerate() {
        main_body.push_str(&format!(
            "  const __arg{index} = {dec_fn}(__args.get({}), {});\n",
            js_quote(name),
            js_quote(&format!("$.{name}"))
        ));
    }
    main_body.push_str(&format!("  const __result = {call_expr};\n"));
    main_body.push_str(&format!("  const __out = {ret_ref}(__result, \"$\");\n"));
    main_body.push_str("  process.stdout.write(__jWrite(__out) + \"\\n\");\n");

    let mut imports = String::new();
    imports.push_str(
        "import { readFileSync } from \"node:fs\";\nimport * as lt from \"../_lingua_rt/index.ts\";\n",
    );
    for id in &codegen.used_modules {
        let Some(module) = program.modules.iter().find(|candidate| candidate.id == *id) else {
            continue;
        };
        imports.push_str(&format!(
            "import * as m{id} from \"../src/{}.ts\";\n",
            module.name
        ));
    }

    let mut contents = String::new();
    contents.push_str("// Generated by Lingua Tungga. Do not edit by hand.\n");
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
    contents.push_str("function main() {\n");
    contents.push_str(&main_body);
    contents.push_str("}\n\n");
    contents.push_str("try {\n  main();\n} catch (error) {\n  process.stderr.write(\"lt: \" + (error instanceof Error ? error.message : String(error)) + \"\\n\");\n  process.exitCode = 1;\n}\n");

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
                if is_prelude_runtime_enum(self.program, name) {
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

    fn dec_ref(&mut self, ty: &Ty) -> Result<String, String> {
        let key = format!("{ty:?}");
        if let Some(id) = self.dec_ids.get(&key) {
            return Ok(format!("__ldec{id}"));
        }
        let id = self.dec_defs.len();
        self.dec_ids.insert(key, id);
        self.dec_defs.push(String::new());
        let body = self.build_dec(ty)?;
        self.dec_defs[id] = format!("function __ldec{id}(v, p) {{\n{body}}}\n");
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
        self.enc_defs[id] = format!("function __lenc{id}(v, p) {{\n{body}}}\n");
        Ok(format!("__lenc{id}"))
    }

    fn build_dec(&mut self, ty: &Ty) -> Result<String, String> {
        let mut lines: Vec<String> = Vec::new();
        match ty {
            Ty::Unit => {
                lines.push(
                    "  if (v !== null) throw new Error(p + \": expected null for Unit\");".into(),
                );
                lines.push("  return null;".into());
            }
            Ty::Bool => {
                lines.push(
                    "  if (typeof v !== \"boolean\") throw new Error(p + \": expected boolean\");"
                        .into(),
                );
                lines.push("  return v;".into());
            }
            Ty::Int => {
                lines.push("  return __jDecInt(v, p);".into());
            }
            Ty::Fixed(kind) => {
                lines.push(format!(
                    "  return __jDecFixed(v, p, {}, {}, {});",
                    kind.bits(),
                    kind.signed(),
                    js_quote(kind.name())
                ));
            }
            Ty::Decimal => {
                lines.push("  const text = __jTextNumber(v, p);".into());
                lines.push("  const parsed = lt.decimalParseRaw(text);".into());
                lines.push(
                    "  if (parsed === null) throw new Error(p + \": invalid decimal `\" + text + \"`\");"
                        .into(),
                );
                lines.push("  return parsed;".into());
            }
            Ty::DecimalFixed { scale, width } => {
                let bits = width.bits();
                lines.push("  const text = __jTextNumber(v, p);".into());
                lines.push(format!(
                    "  const parsed = lt.decimalFixedParse(text, {scale}, {bits});"
                ));
                lines.push(format!(
                    "  if (parsed.tag !== \"some\") throw new Error(p + \": invalid decimal for `Decimal<{scale}, {}>`\");",
                    width.name()
                ));
                lines.push("  return parsed.values[0];".into());
            }
            Ty::JsonNumber => {
                lines.push("  const text = __jTextNumber(v, p);".into());
                lines.push(
                    "  if (!lt.jsonNumberValid(text)) throw new Error(p + \": invalid JsonNumber\");"
                        .into(),
                );
                lines.push("  return text;".into());
            }
            Ty::Str => {
                lines.push("  return __jStr(v, p);".into());
            }
            Ty::Text(kind) => {
                let kind = text_kind_name(*kind);
                lines.push("  const text = __jStr(v, p);".into());
                lines.push(format!("  lt.textValidate({}, text);", js_quote(kind)));
                lines.push("  return text;".into());
            }
            Ty::Bytes => {
                let items = self.fresh("items");
                let out = self.fresh("out");
                let index = self.fresh("i");
                let raw = self.fresh("raw");
                let number = self.fresh("n");
                lines.push(format!("  const {items} = __jArr(v, p);"));
                lines.push(format!("  const {out} = new Uint8Array({items}.length);"));
                lines.push(format!(
                    "  for (let {index} = 0; {index} < {items}.length; {index} += 1) {{"
                ));
                lines.push(format!("    const {raw} = __jNumRaw({items}[{index}]);"));
                lines.push(format!(
                    "    if ({raw} === null || !/^-?[0-9]+$/.test({raw})) throw new Error({} + \": expected byte integer\");",
                    path_index("p", &index)
                ));
                lines.push(format!("    const {number} = BigInt({raw});"));
                lines.push(format!(
                    "    if ({number} < 0n || {number} > 255n) throw new Error({} + \": byte must be in 0..=255\");",
                    path_index("p", &index)
                ));
                lines.push(format!("    {out}[{index}] = Number({number});"));
                lines.push("  }".into());
                lines.push(format!("  return {out};"));
            }
            Ty::List(inner) => {
                let inner_fn = self.dec_ref(inner)?;
                let items = self.fresh("items");
                let out = self.fresh("out");
                let index = self.fresh("i");
                lines.push(format!("  const {items} = __jArr(v, p);"));
                lines.push(format!("  const {out} = [];"));
                lines.push(format!(
                    "  for (let {index} = 0; {index} < {items}.length; {index} += 1) {{"
                ));
                lines.push(format!(
                    "    {out}.push({inner_fn}({items}[{index}], {}));",
                    path_index("p", &index)
                ));
                lines.push("  }".into());
                lines.push(format!("  return lt.list({out});"));
            }
            Ty::Array(inner, dims) => {
                let inner_fn = self.dec_ref(inner)?;
                lines.push(format!(
                    "  return __jDecodeArray(v, p, {}, {inner_fn});",
                    dims_literal(dims)
                ));
            }
            Ty::Set(inner) => {
                let inner_fn = self.dec_ref(inner)?;
                let items = self.fresh("items");
                let out = self.fresh("out");
                let index = self.fresh("i");
                lines.push(format!("  const {items} = __jArr(v, p);"));
                lines.push(format!("  const {out} = [];"));
                lines.push(format!(
                    "  for (let {index} = 0; {index} < {items}.length; {index} += 1) {{"
                ));
                lines.push(format!(
                    "    {out}.push({inner_fn}({items}[{index}], {}));",
                    path_index("p", &index)
                ));
                lines.push("  }".into());
                if native_key(inner) {
                    lines.push(format!("  return lt.setOf({out});"));
                } else {
                    lines.push(format!("  return new lt.LSet({out});"));
                }
            }
            Ty::Map(key_ty, value_ty) => {
                let key_fn = self.dec_ref(key_ty)?;
                let value_fn = self.dec_ref(value_ty)?;
                let entries = self.fresh("entries");
                let out = self.fresh("out");
                let map = self.fresh("map");
                let index = self.fresh("i");
                let entry = self.fresh("entry");
                let key = self.fresh("key");
                let value = self.fresh("value");
                lines.push(format!("  const {entries} = __jArr(v, p);"));
                if native_key(key_ty) {
                    lines.push(format!("  const {map} = new Map();"));
                } else {
                    lines.push(format!("  const {out} = [];"));
                }
                lines.push(format!(
                    "  for (let {index} = 0; {index} < {entries}.length; {index} += 1) {{"
                ));
                let entry_path = path_index("p", &index);
                lines.push(format!(
                    "    const {entry} = __jArr({entries}[{index}], {entry_path});"
                ));
                lines.push(format!(
                    "    if ({entry}.length !== 2) throw new Error({entry_path} + \": map entry must be a 2-element array\");"
                ));
                lines.push(format!(
                    "    const {key} = {key_fn}({entry}[0], {});",
                    path_index(&entry_path, "0")
                ));
                lines.push(format!(
                    "    const {value} = {value_fn}({entry}[1], {});",
                    path_index(&entry_path, "1")
                ));
                if native_key(key_ty) {
                    lines.push(format!("    {map}.set({key}, {value});"));
                } else {
                    lines.push(format!("    {out}.push([{key}, {value}]);"));
                }
                lines.push("  }".into());
                if native_key(key_ty) {
                    lines.push(format!("  return lt.brandMap({map});"));
                } else {
                    lines.push(format!("  return new lt.LMap({out});"));
                }
            }
            Ty::Dict(value_ty) => {
                let value_fn = self.dec_ref(value_ty)?;
                let pairs = self.fresh("pairs");
                let out = self.fresh("out");
                let index = self.fresh("i");
                let key = self.fresh("key");
                lines.push(format!("  const {pairs} = __jObjEntries(v, p);"));
                lines.push(format!("  const {out} = [];"));
                lines.push(format!(
                    "  for (let {index} = 0; {index} < {pairs}.length; {index} += 1) {{"
                ));
                lines.push(format!("    const {key} = {pairs}[{index}][0];"));
                lines.push(format!(
                    "    {out}.push([{key}, {value_fn}({pairs}[{index}][1], p + \".\" + {key})]);"
                ));
                lines.push("  }".into());
                lines.push(format!("  return lt.dictOf({out});"));
            }
            Ty::Option(inner) => {
                let inner_fn = self.dec_ref(inner)?;
                if encodes_null(inner) {
                    let fields = self.fresh("fields");
                    lines.push("  if (v === null) return lt.None();".into());
                    lines.push(format!("  const {fields} = __jObjMap(v, p, [\"some\"]);"));
                    lines.push(format!(
                        "  return lt.Some({inner_fn}({fields}.get(\"some\"), p + \".some\"));"
                    ));
                } else {
                    lines.push("  if (v === null) return lt.None();".into());
                    lines.push(format!("  return lt.Some({inner_fn}(v, p));"));
                }
            }
            Ty::Result(ok_ty, err_ty) => {
                let ok_fn = self.dec_ref(ok_ty)?;
                let err_fn = self.dec_ref(err_ty)?;
                let pairs = self.fresh("pairs");
                let key = self.fresh("key");
                let value = self.fresh("value");
                lines.push(format!("  const {pairs} = __jObj(v, p);"));
                lines.push(format!(
                    "  if ({pairs}.length !== 1) throw new Error(p + \": Result must be encoded as {{\\\"ok\\\": value}} or {{\\\"err\\\": value}}\");"
                ));
                lines.push(format!("  const {key} = {pairs}[0][0];"));
                lines.push(format!("  const {value} = {pairs}[0][1];"));
                lines.push(format!(
                    "  if ({key} === \"ok\") return lt.Ok({ok_fn}({value}, p + \".ok\"));"
                ));
                lines.push(format!(
                    "  if ({key} === \"err\") return lt.Err({err_fn}({value}, p + \".err\"));"
                ));
                lines.push(format!(
                    "  throw new Error(p + \": unknown Result wrapper `\" + {key} + \"`\");"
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
                    lines.push(format!("  const {items} = __jArr(v, p);"));
                    lines.push(format!(
                        "  if ({items}.length !== 2) throw new Error(p + \": Pair must be a 2-element array\");"
                    ));
                    lines.push(format!(
                        "  return new {class}({{ first: {first_fn}({items}[0], p + \"[0]\"), second: {second_fn}({items}[1], p + \"[1]\") }});"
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
                    let ctor = format!("lt.{}", name.name);
                    lines.push("  if (typeof v !== \"string\") throw new Error(p + \": expected enum variant string\");".into());
                    lines.push("  switch (v) {".into());
                    for variant in &decl.variants {
                        if variant.payload.is_empty() {
                            lines.push(format!(
                                "    case {}: return {ctor}{};",
                                js_quote(&variant.name),
                                format_args!("[{}]", js_quote(&variant.name))
                            ));
                        } else {
                            lines.push(format!(
                                "    case {}: throw new Error(p + \": variant `{}` expects payload\");",
                                js_quote(&variant.name),
                                variant.name
                            ));
                        }
                    }
                    lines.push(
                        "    default: throw new Error(p + \": unknown variant `\" + v + \"`\");"
                            .into(),
                    );
                    lines.push("  }".into());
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
                        field_specs.push((
                            field.name.clone(),
                            crate::ts::field_name(&field.name),
                            fn_ref,
                        ));
                    }
                    let names: Vec<String> = decl
                        .fields
                        .iter()
                        .map(|field| js_quote(&field.name))
                        .collect();
                    let fields = self.fresh("fields");
                    lines.push(format!(
                        "  const {fields} = __jObjMap(v, p, [{}]);",
                        names.join(", ")
                    ));
                    if field_specs.is_empty() {
                        lines.push(format!("  return new {class}();"));
                    } else {
                        let rendered: Vec<String> = field_specs
                            .iter()
                            .map(|(source, camel, fn_ref)| {
                                format!(
                                    "{}: {fn_ref}({fields}.get({}), {})",
                                    js_quote(camel),
                                    js_quote(source),
                                    path_field("p", source)
                                )
                            })
                            .collect();
                        lines.push(format!(
                            "  return new {class}({{ {} }});",
                            rendered.join(", ")
                        ));
                    }
                } else if let Ok((decl, subst)) = self.lookup_enum(name, args) {
                    let module = self.module(name.module)?;
                    self.used_modules.insert(module.id);
                    let enum_symbol = format!(
                        "m{}.{}",
                        module.id,
                        type_symbol(self.program, module.id, &decl.name)
                    );
                    let mut variant_refs: Vec<(String, Vec<String>)> = Vec::new();
                    for variant in &decl.variants {
                        let mut refs = Vec::new();
                        for payload in &variant.payload {
                            let payload_ty = substitute(payload, &subst);
                            refs.push(self.dec_ref(&payload_ty)?);
                        }
                        variant_refs.push((variant.name.clone(), refs));
                    }
                    let pairs = self.fresh("pairs");
                    let name_var = self.fresh("name");
                    let payload = self.fresh("payload");
                    lines.push("  if (typeof v === \"string\") {".into());
                    lines.push("    switch (v) {".into());
                    for (variant, refs) in &variant_refs {
                        if refs.is_empty() {
                            lines.push(format!(
                                "      case {}: return {enum_symbol}[{}];",
                                js_quote(variant),
                                js_quote(variant)
                            ));
                        } else {
                            lines.push(format!(
                                "      case {}: throw new Error(p + \": variant `{}` expects {} payload value(s)\");",
                                js_quote(variant),
                                variant,
                                refs.len()
                            ));
                        }
                    }
                    lines.push(
                        "      default: throw new Error(p + \": unknown variant `\" + v + \"`\");"
                            .into(),
                    );
                    lines.push("    }".into());
                    lines.push("  }".into());
                    lines.push(format!("  const {pairs} = __jObj(v, p);"));
                    lines.push(format!(
                        "  if ({pairs}.length !== 1) throw new Error(p + \": enum object must contain exactly one variant key\");"
                    ));
                    lines.push(format!("  const {name_var} = {pairs}[0][0];"));
                    lines.push(format!("  const {payload} = {pairs}[0][1];"));
                    lines.push(format!("  switch ({name_var}) {{"));
                    for (variant, refs) in &variant_refs {
                        if refs.is_empty() {
                            lines.push(format!(
                                "    case {}: throw new Error(p + \": variant `{}` has no payload; encode it as a string\");",
                                js_quote(variant),
                                variant
                            ));
                        } else if refs.len() == 1 {
                            lines.push(format!("    case {}: {{", js_quote(variant)));
                            lines.push(format!(
                                "      return {enum_symbol}[{}]({}({payload}, {}));",
                                js_quote(variant),
                                refs[0],
                                path_field("p", variant)
                            ));
                            lines.push("    }".into());
                        } else {
                            let items = self.fresh("items");
                            lines.push(format!("    case {}: {{", js_quote(variant)));
                            lines.push(format!(
                                "      const {items} = __jArr({payload}, {});",
                                path_field("p", variant)
                            ));
                            lines.push(format!(
                                "      if ({items}.length !== {}) throw new Error({} + \": variant `{}` expects {} payload values\");",
                                refs.len(),
                                path_field("p", variant),
                                variant,
                                refs.len()
                            ));
                            let args_js: Vec<String> = refs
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
                                "      return {enum_symbol}[{}]({});",
                                js_quote(variant),
                                args_js.join(", ")
                            ));
                            lines.push("    }".into());
                        }
                    }
                    lines.push(
                        "    default: throw new Error(p + \": unknown variant `\" + ".to_string()
                            + &name_var
                            + " + \"`\");",
                    );
                    lines.push("  }".into());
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
                lines.push(
                    "  if (v !== null && v !== undefined) throw new Error(p + \": expected Unit value\");"
                        .into(),
                );
                lines.push("  return null;".into());
            }
            Ty::Bool => {
                lines.push("  if (typeof v !== \"boolean\") throw new Error(p + \": expected boolean value\");".into());
                lines.push("  return v;".into());
            }
            Ty::Int => {
                lines.push("  return __jEncInt(v, p);".into());
            }
            Ty::Fixed(kind) => {
                lines.push(format!(
                    "  return __jEncFixed(v, p, {}, {}, {});",
                    kind.bits(),
                    kind.signed(),
                    js_quote(kind.name())
                ));
            }
            Ty::Decimal => {
                lines.push("  if (!(v instanceof lt.Decimal)) throw new Error(p + \": expected Decimal value\");".into());
                lines.push("  return v.__lt_to_string();".into());
            }
            Ty::DecimalFixed { scale, width } => {
                lines.push(format!("  lt.validateDecimalFixed(v, {});", width.bits()));
                lines.push(format!("  return lt.decimalFixedDisp(v, {scale});"));
            }
            Ty::JsonNumber => {
                lines.push("  if (typeof v !== \"string\") throw new Error(p + \": expected JsonNumber value\");".into());
                lines.push(
                    "  if (!lt.jsonNumberValid(v)) throw new Error(p + \": invalid JsonNumber\");"
                        .into(),
                );
                lines.push("  return { __jnum: v };".into());
            }
            Ty::Str => {
                lines.push("  if (typeof v !== \"string\") throw new Error(p + \": expected string value\");".into());
                lines.push("  return v;".into());
            }
            Ty::Text(kind) => {
                let kind = text_kind_name(*kind);
                lines.push("  if (typeof v !== \"string\") throw new Error(p + \": expected text value\");".into());
                lines.push(format!("  lt.textValidate({}, v);", js_quote(kind)));
                lines.push("  return v;".into());
            }
            Ty::Bytes => {
                let out = self.fresh("out");
                let index = self.fresh("i");
                lines.push(
                    "  if (!(v instanceof Uint8Array)) throw new Error(p + \": expected Bytes value\");"
                        .into(),
                );
                lines.push(format!("  const {out} = [];"));
                lines.push(format!(
                    "  for (let {index} = 0; {index} < v.length; {index} += 1) {{"
                ));
                lines.push(format!("    {out}.push({{ __jnum: String(v[{index}]) }});"));
                lines.push("  }".into());
                lines.push(format!("  return {out};"));
            }
            Ty::List(inner) => {
                let inner_fn = self.enc_ref(inner)?;
                let out = self.fresh("out");
                let index = self.fresh("i");
                lines.push(
                    "  if (!Array.isArray(v)) throw new Error(p + \": expected List value\");"
                        .into(),
                );
                lines.push(format!("  const {out} = [];"));
                lines.push(format!(
                    "  for (let {index} = 0; {index} < v.length; {index} += 1) {{"
                ));
                lines.push(format!(
                    "    {out}.push({inner_fn}(v[{index}], {}));",
                    path_index("p", &index)
                ));
                lines.push("  }".into());
                lines.push(format!("  return {out};"));
            }
            Ty::Array(inner, dims) => {
                let inner_fn = self.enc_ref(inner)?;
                lines.push(format!(
                    "  return __jEncodeArray(v, p, {}, {inner_fn});",
                    dims_literal(dims)
                ));
            }
            Ty::Set(inner) => {
                let inner_fn = self.enc_ref(inner)?;
                let items = self.fresh("items");
                let out = self.fresh("out");
                let index = self.fresh("i");
                if native_key(inner) {
                    lines.push(
                        "  if (!(v instanceof Set)) throw new Error(p + \": expected Set value\");"
                            .into(),
                    );
                    lines.push(format!(
                        "  const {items} = Array.from(v.values()).sort(lt.cmp);"
                    ));
                } else {
                    lines.push(
                        "  if (!(v instanceof lt.LSet)) throw new Error(p + \": expected Set value\");"
                            .into(),
                    );
                    lines.push(format!("  const {items} = v.items;"));
                }
                lines.push(format!("  const {out} = [];"));
                lines.push(format!(
                    "  for (let {index} = 0; {index} < {items}.length; {index} += 1) {{"
                ));
                lines.push(format!(
                    "    {out}.push({inner_fn}({items}[{index}], {}));",
                    path_index("p", &index)
                ));
                lines.push("  }".into());
                lines.push(format!("  return {out};"));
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
                    lines.push(
                        "  if (!(v instanceof Map)) throw new Error(p + \": expected Map value\");"
                            .into(),
                    );
                    lines.push(format!(
                        "  const {entries} = Array.from(v.entries()).sort((a, b) => lt.cmp(a[0], b[0]));"
                    ));
                } else {
                    lines.push(
                        "  if (!(v instanceof lt.LMap)) throw new Error(p + \": expected Map value\");"
                            .into(),
                    );
                    lines.push(format!("  const {entries} = v.entries;"));
                }
                lines.push(format!("  const {out} = [];"));
                lines.push(format!(
                    "  for (let {index} = 0; {index} < {entries}.length; {index} += 1) {{"
                ));
                let entry_path = path_index("p", &index);
                lines.push(format!("    const {key} = {entries}[{index}][0];"));
                lines.push(format!("    const {value} = {entries}[{index}][1];"));
                lines.push(format!(
                    "    {out}.push([{key_fn}({key}, {}), {value_fn}({value}, {})]);",
                    path_index(&entry_path, "0"),
                    path_index(&entry_path, "1")
                ));
                lines.push("  }".into());
                lines.push(format!("  return {out};"));
            }
            Ty::Dict(value_ty) => {
                let value_fn = self.enc_ref(value_ty)?;
                let entries = self.fresh("entries");
                let key = self.fresh("key");
                let value = self.fresh("value");
                lines.push(
                    "  if (!(v instanceof Map)) throw new Error(p + \": expected Dict value\");"
                        .into(),
                );
                lines.push(format!("  const {entries} = [];"));
                lines.push(format!("  for (const [{key}, {value}] of v) {{"));
                lines.push(format!(
                    "    {entries}.push([{key}, {value_fn}({value}, p + \".\" + {key})]);"
                ));
                lines.push("  }".into());
                lines.push(format!("  return {{ __jobj: {entries} }};"));
            }
            Ty::Option(inner) => {
                let inner_fn = self.enc_ref(inner)?;
                let value = self.fresh("value");
                let encoded = self.fresh("encoded");
                lines.push("  if (v === null || v === undefined) return null;".into());
                lines.push("  if (v.tag === \"none\") return null;".into());
                lines.push(
                    "  if (v.tag !== \"some\") throw new Error(p + \": expected Option value\");"
                        .into(),
                );
                lines.push(format!("  const {value} = v.values[0];"));
                lines.push(format!("  const {encoded} = {inner_fn}({value}, p);"));
                if encodes_null(inner) {
                    lines.push(format!("  return {{ __jobj: [[\"some\", {encoded}]] }};"));
                } else {
                    lines.push(format!("  return {encoded};"));
                }
            }
            Ty::Result(ok_ty, err_ty) => {
                let ok_fn = self.enc_ref(ok_ty)?;
                let err_fn = self.enc_ref(err_ty)?;
                lines.push(
                    "  if (v === null || typeof v !== \"object\") throw new Error(p + \": expected Result value\");"
                        .into(),
                );
                lines.push(format!(
                    "  if (v.tag === \"ok\") return {{ __jobj: [[\"ok\", {ok_fn}(v.values[0], p + \".ok\")]] }};"
                ));
                lines.push(format!(
                    "  if (v.tag === \"err\") return {{ __jobj: [[\"err\", {err_fn}(v.values[0], p + \".err\")]] }};"
                ));
                lines.push("  throw new Error(p + \": expected Result value\");".into());
            }
            Ty::Named(name, args) => {
                if self.is_prelude_pair(name) {
                    if args.len() != 2 {
                        return Err(format!("Pair expects 2 type arguments, got {}", args.len()));
                    }
                    let first_fn = self.enc_ref(&args[0])?;
                    let second_fn = self.enc_ref(&args[1])?;
                    lines.push(
                        "  if (v === null || typeof v !== \"object\") throw new Error(p + \": expected Pair value\");"
                            .into(),
                    );
                    lines.push(format!(
                        "  return [{first_fn}(v.first, p + \"[0]\"), {second_fn}(v.second, p + \"[1]\")];"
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
                    lines.push(
                        "  if (v === null || typeof v !== \"object\") throw new Error(p + \": expected enum value\");"
                            .into(),
                    );
                    lines.push("  switch (v.tag) {".into());
                    for variant in &decl.variants {
                        lines.push(format!(
                            "    case {}: return {};",
                            js_quote(&variant.name),
                            js_quote(&variant.name)
                        ));
                    }
                    lines.push(
                        "    default: throw new Error(p + \": unknown enum tag `\" + String(v.tag) + \"`\");"
                            .into(),
                    );
                    lines.push("  }".into());
                } else if let Ok((decl, subst)) = self.lookup_struct(name, args) {
                    let mut field_specs = Vec::new();
                    for field in &decl.fields {
                        let field_ty = substitute(&field.ty, &subst);
                        let fn_ref = self.enc_ref(&field_ty)?;
                        field_specs.push((
                            field.name.clone(),
                            crate::ts::field_name(&field.name),
                            fn_ref,
                        ));
                    }
                    let out = self.fresh("out");
                    lines.push(
                        "  if (v === null || typeof v !== \"object\") throw new Error(p + \": expected struct value\");"
                            .into(),
                    );
                    lines.push(format!("  const {out} = [];"));
                    for (source, camel, fn_ref) in &field_specs {
                        lines.push(format!(
                            "  {out}.push([{}, {fn_ref}(v[{}], {})]);",
                            js_quote(source),
                            js_quote(camel),
                            path_field("p", source)
                        ));
                    }
                    lines.push(format!("  return {{ __jobj: {out} }};"));
                } else if let Ok((decl, subst)) = self.lookup_enum(name, args) {
                    let mut variant_refs: Vec<(String, Vec<String>)> = Vec::new();
                    for variant in &decl.variants {
                        let mut refs = Vec::new();
                        for payload in &variant.payload {
                            let payload_ty = substitute(payload, &subst);
                            refs.push(self.enc_ref(&payload_ty)?);
                        }
                        variant_refs.push((variant.name.clone(), refs));
                    }
                    lines.push(
                        "  if (v === null || typeof v !== \"object\") throw new Error(p + \": expected enum value\");"
                            .into(),
                    );
                    lines.push("  switch (v.tag) {".into());
                    for (variant, refs) in &variant_refs {
                        if refs.is_empty() {
                            lines.push(format!(
                                "    case {}: return {};",
                                js_quote(variant),
                                js_quote(variant)
                            ));
                        } else if refs.len() == 1 {
                            lines.push(format!(
                                "    case {}: return {{ __jobj: [[{}, {}(v.values[0], {})]] }};",
                                js_quote(variant),
                                js_quote(variant),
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
                                "    case {}: return {{ __jobj: [[{}, [{}]]] }};",
                                js_quote(variant),
                                js_quote(variant),
                                items.join(", ")
                            ));
                        }
                    }
                    lines.push(
                        "    default: throw new Error(p + \": unknown enum tag `\" + String(v.tag) + \"`\");"
                            .into(),
                    );
                    lines.push("  }".into());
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
function __jIsDigit(ch) {
  return ch !== undefined && ch >= "0" && ch <= "9";
}

function __jParse(text) {
  let i = 0;
  function ws() {
    while (i < text.length) {
      const c = text.charCodeAt(i);
      if (c === 32 || c === 9 || c === 10 || c === 13) i += 1;
      else break;
    }
  }
  function fail(message) {
    throw new Error(message + " in JSON at offset " + i);
  }
  function string() {
    if (text[i] !== "\"") fail("expected string");
    const start = i;
    i += 1;
    while (i < text.length) {
      const ch = text[i];
      if (ch === "\"") {
        i += 1;
        try {
          return JSON.parse(text.slice(start, i));
        } catch (error) {
          throw new Error("invalid JSON string: " + error.message);
        }
      }
      if (ch === "\\") {
        i += 2;
        continue;
      }
      if (text.charCodeAt(i) < 0x20) fail("unescaped control character");
      i += 1;
    }
    fail("unterminated string");
  }
  function number() {
    const start = i;
    if (text[i] === "-") i += 1;
    if (text[i] === "0") {
      i += 1;
    } else if (__jIsDigit(text[i])) {
      while (__jIsDigit(text[i])) i += 1;
    } else {
      fail("invalid number");
    }
    if (text[i] === ".") {
      i += 1;
      const frac = i;
      while (__jIsDigit(text[i])) i += 1;
      if (i === frac) fail("invalid number");
    }
    if (text[i] === "e" || text[i] === "E") {
      i += 1;
      if (text[i] === "+" || text[i] === "-") i += 1;
      const exp = i;
      while (__jIsDigit(text[i])) i += 1;
      if (i === exp) fail("invalid number");
    }
    return { __jnum: text.slice(start, i) };
  }
  function value() {
    ws();
    const ch = text[i];
    if (ch === undefined) fail("unexpected end of input");
    if (ch === "{") {
      i += 1;
      const pairs = [];
      ws();
      if (text[i] === "}") {
        i += 1;
        return { __jobj: pairs };
      }
      for (;;) {
        ws();
        const key = string();
        ws();
        if (text[i] !== ":") fail("expected `:`");
        i += 1;
        const item = value();
        pairs.push([key, item]);
        ws();
        if (text[i] === ",") {
          i += 1;
          continue;
        }
        if (text[i] === "}") {
          i += 1;
          return { __jobj: pairs };
        }
        fail("expected `,` or `}`");
      }
    }
    if (ch === "[") {
      i += 1;
      const items = [];
      ws();
      if (text[i] === "]") {
        i += 1;
        return items;
      }
      for (;;) {
        items.push(value());
        ws();
        if (text[i] === ",") {
          i += 1;
          continue;
        }
        if (text[i] === "]") {
          i += 1;
          return items;
        }
        fail("expected `,` or `]`");
      }
    }
    if (ch === "\"") return string();
    if (text.startsWith("true", i)) {
      i += 4;
      return true;
    }
    if (text.startsWith("false", i)) {
      i += 5;
      return false;
    }
    if (text.startsWith("null", i)) {
      i += 4;
      return null;
    }
    if (ch === "-" || __jIsDigit(ch)) return number();
    fail("expected a value");
  }
  const result = value();
  ws();
  if (i !== text.length) fail("trailing characters");
  return result;
}

function __jWrite(v) {
  if (v === null) return "null";
  if (typeof v === "boolean") return v ? "true" : "false";
  if (typeof v === "string") return JSON.stringify(v);
  if (Array.isArray(v)) return "[" + v.map(__jWrite).join(",") + "]";
  if (typeof v === "object" && v.__jnum !== undefined) return v.__jnum;
  if (typeof v === "object" && v.__jobj !== undefined) {
    return "{" + v.__jobj.map(([key, item]) => JSON.stringify(key) + ":" + __jWrite(item)).join(",") + "}";
  }
  throw new Error("internal runner error: invalid JSON value");
}

function __jObj(v, p) {
  if (v !== null && typeof v === "object" && !Array.isArray(v) && v.__jobj !== undefined) {
    return v.__jobj;
  }
  throw new Error(p + ": expected object");
}

function __jArr(v, p) {
  if (Array.isArray(v)) return v;
  throw new Error(p + ": expected array");
}

function __jStr(v, p) {
  if (typeof v === "string") return v;
  throw new Error(p + ": expected string");
}

function __jNumRaw(v) {
  if (v !== null && typeof v === "object" && !Array.isArray(v) && v.__jnum !== undefined) {
    return v.__jnum;
  }
  return null;
}

function __jTextNumber(v, p) {
  if (typeof v === "string") return v;
  const raw = __jNumRaw(v);
  if (raw !== null) return raw;
  throw new Error(p + ": expected decimal string or JSON number");
}

function __jIntText(v, p) {
  let text;
  if (typeof v === "string") text = v;
  else {
    const raw = __jNumRaw(v);
    if (raw !== null) text = raw;
    else throw new Error(p + ": expected integer as decimal string or JSON number");
  }
  if (!/^-?[0-9]+$/.test(text)) {
    throw new Error(p + ": expected an exact integer, got `" + text + "`");
  }
  return text;
}

function __jObjMap(v, p, allowed) {
  const pairs = __jObj(v, p);
  const map = new Map();
  for (const [key, item] of pairs) {
    if (!allowed.includes(key)) {
      throw new Error(p + "." + key + ": unknown field `" + key + "`");
    }
    if (map.has(key)) {
      throw new Error(p + "." + key + ": duplicate field `" + key + "`");
    }
    map.set(key, item);
  }
  for (const key of allowed) {
    if (!map.has(key)) {
      throw new Error(p + "." + key + ": missing required field `" + key + "`");
    }
  }
  return map;
}

function __jObjEntries(v, p) {
  const pairs = __jObj(v, p);
  const seen = new Set();
  for (const [key] of pairs) {
    if (seen.has(key)) throw new Error(p + "." + key + ": duplicate object key `" + key + "`");
    seen.add(key);
  }
  return pairs;
}

function __jDecInt(v, p) {
  const n = BigInt(__jIntText(v, p));
  if (n < -(1n << 63n) || n > (1n << 63n) - 1n) {
    throw new Error(p + ": integer does not fit in Int (i64)");
  }
  return n;
}

function __jDecFixed(v, p, bits, signed, name) {
  const n = BigInt(__jIntText(v, p));
  const min = signed ? -(1n << BigInt(bits - 1)) : 0n;
  const max = signed ? (1n << BigInt(bits - 1)) - 1n : (1n << BigInt(bits)) - 1n;
  if (n < min || n > max) throw new Error(p + ": integer does not fit in `" + name + "`");
  return bits <= 32 ? Number(n) : n;
}

function __jEncInt(v, p) {
  let n;
  if (typeof v === "bigint") n = v;
  else if (typeof v === "number") {
    if (!Number.isInteger(v)) throw new Error(p + ": expected integer value");
    n = BigInt(v);
  } else {
    throw new Error(p + ": expected Int value");
  }
  if (n < -(1n << 63n) || n > (1n << 63n) - 1n) {
    throw new Error(p + ": Int value out of range");
  }
  return n.toString();
}

function __jEncFixed(v, p, bits, signed, name) {
  let n;
  if (typeof v === "bigint") n = v;
  else if (typeof v === "number") {
    if (!Number.isInteger(v)) throw new Error(p + ": expected integer value");
    n = BigInt(v);
  } else {
    throw new Error(p + ": expected fixed-width integer value");
  }
  const min = signed ? -(1n << BigInt(bits - 1)) : 0n;
  const max = signed ? (1n << BigInt(bits - 1)) - 1n : (1n << BigInt(bits)) - 1n;
  if (n < min || n > max) throw new Error(p + ": value does not fit in `" + name + "`");
  return n.toString();
}

function __jDecodeArray(v, p, dims, leaf) {
  if (dims.length === 0) return leaf(v, p);
  const items = __jArr(v, p);
  if (items.length !== dims[0]) {
    throw new Error(p + ": expected array of length " + dims[0] + ", got " + items.length);
  }
  const out = [];
  for (let i = 0; i < items.length; i += 1) {
    out.push(__jDecodeArray(items[i], p + "[" + i + "]", dims.slice(1), leaf));
  }
  return out;
}

function __jEncodeArray(v, p, dims, leaf) {
  if (dims.length === 0) return leaf(v, p);
  if (!Array.isArray(v)) throw new Error(p + ": expected array value");
  if (v.length !== dims[0]) {
    throw new Error(p + ": expected array of length " + dims[0]);
  }
  const out = [];
  for (let i = 0; i < v.length; i += 1) {
    out.push(__jEncodeArray(v[i], p + "[" + i + "]", dims.slice(1), leaf));
  }
  return out;
}
"#;
