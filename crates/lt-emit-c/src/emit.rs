//! Statement and expression lowering to C with preludes.

use std::collections::{BTreeSet, HashMap, HashSet};

use lt_hir::{
    fixed_int_for, BoundaryMode, DecimalWidth, FixedInt, ModuleId, TextType, Ty, TypeName,
};
use lt_ir::*;

use crate::meta::MetaKind;
use crate::{
    binding_base, c_ident, c_string, field, int_literal, local, package_name, package_of,
    test_function, Ctx,
};

#[derive(Clone)]
pub(crate) enum Tail {
    Plain,
    Return,
    Assign(String),
}

pub(crate) struct Frag {
    pub prelude: Vec<String>,
    pub code: String,
}

impl Frag {
    fn plain(code: impl Into<String>) -> Self {
        Frag {
            prelude: Vec::new(),
            code: code.into(),
        }
    }
}

#[derive(Clone)]
struct PredCode {
    code: String,
    kind: PredKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PredKind {
    Plain,
    Unsigned(FixedInt),
    Signed(FixedInt),
}

/// Readable base word for a generated local. The short codes at call sites
/// remain internal, while emitted C reads like hand-written code.
fn temp_name(prefix: &str) -> &str {
    match prefix {
        "acc" => "accumulator",
        "arg" => "argument",
        "arr" => "array",
        "bool" => "flag",
        "buf" => "buffer",
        "byte" => "byte_value",
        "bytes" => "bytes_value",
        "cat" => "joined",
        "chars" => "characters",
        "cmp" => "comparison",
        "dict" => "dict_value",
        "dictsrc" => "dict_source",
        "e" => "error",
        "entries" => "entries",
        "enum" => "enum_value",
        "env" => "environment",
        "f" => "callback",
        "fixed_bytes" => "fixed_bytes",
        "fixed_off" => "fixed_offset",
        "fixed_opt" => "fixed_option",
        "fixed_opt_out" => "fixed_option_value",
        "fixed_out" => "fixed_output",
        "fixed_raw" => "fixed_raw",
        "fixed_src" => "fixed_source",
        "fixed_sv" => "fixed_signed_value",
        "fixed_uv" => "fixed_unsigned_value",
        "fixed_value" => "fixed_value",
        "fp" => "function_pointer",
        "fxerr" => "fixed_error",
        "fxok" => "fixed_ok",
        "fxopt_ok" => "fixed_option_ok",
        "fxopt_out" => "fixed_option_output",
        "fxopt_res" => "fixed_option_result",
        "fxopt_val" => "fixed_option_value",
        "fxout" => "fixed_output",
        "fxres" => "fixed_result",
        "fxval" => "fixed_value",
        "get" => "found",
        "has" => "present",
        "i" => "index",
        "idx" => "index_value",
        "if" => "if_value",
        "items" => "items",
        "j" => "inner_index",
        "join" => "joined",
        "k" | "key" => "key",
        "key2" => "next_key",
        "keys" => "keys",
        "list" => "list_value",
        "map" => "map_value",
        "mapped" => "mapped_result",
        "mapsrc" => "map_source",
        "match" => "match_value",
        "matched" => "matched",
        "num_err" => "number_error",
        "num_ok" => "number_ok",
        "num_out" => "number_output",
        "num_res" => "number_result",
        "opt" => "option",
        "opt_out" => "option_value",
        "opt_res" => "option_result",
        "other" => "other",
        "out" => "output",
        "parsed" => "parsed",
        "pop" => "popped",
        "pushed" => "pushed",
        "res" => "result",
        "rev" => "reversed",
        "set" => "set_value",
        "setsrc" => "set_source",
        "sorted" => "sorted",
        "src" => "source",
        "str" | "text" => "text",
        "strct" => "struct_value",
        "try" => "try_value",
        "u16" => "value16",
        "u32" => "value32",
        "unit" => "unit_value",
        "v" | "vv" => "value",
        "values" => "values",
        "varr" => "array_value",
        "vdict" => "dict_value",
        "ve" => "error_value",
        "venum" => "enum_value",
        "vi" => "item_index",
        "vk" => "key_value",
        "vlist" => "list_value",
        "vmap" => "map_value",
        "vopt" => "option_value",
        "vres" => "result_value",
        "vset" => "set_value",
        "vstruct" => "struct_value",
        "wrap" => "wrapped",
        other => other,
    }
}

impl<'a> Ctx<'a> {
    /* --- top-level ----------------------------------------------------- */

    pub(crate) fn emit_binding(&mut self, module: ModuleId, index: usize) {
        let Some(binding) = self
            .find_module(module)
            .and_then(|m| m.bindings.get(index))
            .cloned()
        else {
            return;
        };
        let package = package_of(self.program, module);
        let name = self.abi_impl_symbol(binding_base(&package, &binding.name));
        let ret = self.ret_type(&binding.ty);
        self.add_proto(&format!("{ret} {name}(void);"));
        let saved_ret = self.current_ret.clone();
        let saved_vars = std::mem::take(&mut self.var_types);
        let saved_exprs = std::mem::take(&mut self.var_exprs);
        self.current_ret = binding.ty.clone();
        self.used_temps.clear();
        let mut out = format!("{ret} {name}(void) {{\n");
        let frag = self.expr(&binding.value, 1);
        for line in frag.prelude {
            out.push_str(&line);
            out.push('\n');
        }
        if self.is_unit_ty(&binding.ty) {
            if !frag.code.is_empty() {
                out.push_str(&format!("    (void)({});\n", frag.code));
            }
            out.push_str("}\n\n");
        } else {
            out.push_str(&format!("    return {};\n}}\n\n", frag.code));
        }
        self.var_types = saved_vars;
        self.var_exprs = saved_exprs;
        self.current_ret = saved_ret;
        self.body.push_str(&out);
    }

    pub(crate) fn emit_function_by_index(
        &mut self,
        module: ModuleId,
        index: usize,
        instance: Option<(&str, &HashMap<String, Ty>)>,
    ) {
        let Some(function) = self
            .find_module(module)
            .and_then(|m| m.functions.get(index))
            .cloned()
        else {
            return;
        };
        let symbol = match instance {
            Some((name, _)) => name.to_string(),
            None => self.function_symbol(module, &function),
        };
        let subst = instance.map(|(_, s)| s.clone()).unwrap_or_default();
        let saved_subst = std::mem::replace(&mut self.subst, subst);
        self.current_module = module;
        self.current_ret = self.resolve(&function.ret);
        self.var_types.clear();
        self.var_exprs.clear();
        self.used_temps.clear();
        let signature = self.fn_signature(&function, &symbol);
        let proto = format!("{signature};");
        self.add_proto(&proto);
        let mut out = format!("{signature} {{\n");
        for param in &function.params {
            let ty = self.resolve(&param.ty);
            let expr = if matches!(ty, Ty::Unit) {
                "(uint8_t)0".to_string()
            } else {
                local(&param.name)
            };
            self.var_types.insert(param.name.clone(), ty);
            self.var_exprs.insert(param.name.clone(), expr);
            out.push_str(&format!("    (void){};\n", local(&param.name)));
        }
        if function.is_api && !self.abi_mode {
            for param in &function.params {
                let ty = self.resolve(&param.ty);
                let mut lines = Vec::new();
                let target = local(&param.name);
                if function.boundary == BoundaryMode::Convert {
                    let mut stack = Vec::new();
                    self.emit_boundary(
                        &mut lines,
                        &ty,
                        &target,
                        BoundaryMode::Convert,
                        1,
                        &mut stack,
                    );
                } else {
                    self.emit_validation(&mut lines, &ty, &target, 1);
                }
                for line in lines {
                    out.push_str(&line);
                    out.push('\n');
                }
            }
        }
        let lines = self.block_lines(&function.body, 1, Tail::Return);
        for line in lines {
            out.push_str(&line);
            out.push('\n');
        }
        out.push_str("}\n\n");
        self.subst = saved_subst;
        self.body.push_str(&out);
    }

    /* --- runtime check constructors ----------------------------------- */

    pub(crate) fn emit_runtime_checks(&mut self, module_id: ModuleId) {
        let Some(module) = self.find_module(module_id).cloned() else {
            return;
        };
        let package = crate::package_name(&module);
        for refine in &module.refines {
            self.emit_refine_check(&package, refine);
        }
        for strukt in &module.structs {
            if let Some(invariant) = &strukt.invariant {
                if !strukt.generics.is_empty() {
                    continue;
                }
                self.emit_struct_invariant_check(&package, module_id, strukt, invariant);
            }
        }
        for enumeration in &module.enums {
            if let Some(invariant) = &enumeration.invariant {
                if !enumeration.generics.is_empty() {
                    continue;
                }
                self.emit_enum_invariant_check(&package, module_id, enumeration, invariant);
            }
        }
    }

    fn emit_refine_check(&mut self, package: &str, refine: &IrRefine) {
        let base = crate::function_base(package, &runtime_check_name(&refine.name), refine.is_api);
        let symbol = self.abi_impl_symbol(base);
        let param_ty = self.type_ref(&refine.base);
        let option_ty = self.type_ref(&Ty::Option(Box::new(refine.base.clone())));
        let param = local("n");
        let signature = format!("{option_ty} {symbol}({param_ty} {param})");
        self.add_proto(&format!("{signature};"));
        let mut out = format!("{signature} {{\n    (void){param};\n");
        let mut vars = HashMap::new();
        vars.insert("self".to_string(), param.clone());
        match self.check_predicate_code(&refine.predicate, &vars) {
            Ok(cond) => {
                let cond = cond.code;
                out.push_str(&format!(
                    "    if ({cond}) {{\n        return ({option_ty}){{ .tag = 1, .value = {param} }};\n    }}\n    return ({option_ty}){{ .tag = 0 }};\n"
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
                    "    /* Unsupported refine predicate for `{}`: {}; refusing to construct. */\n    return ({option_ty}){{ .tag = 0 }};\n",
                    refine.name,
                    sanitize_comment(&reason)
                ));
            }
        }
        out.push_str("}\n\n");
        self.body.push_str(&out);
    }

    fn emit_struct_invariant_check(
        &mut self,
        package: &str,
        module_id: ModuleId,
        strukt: &IrStruct,
        invariant: &IrPredicate,
    ) {
        let base = crate::function_base(package, &runtime_check_name(&strukt.name), strukt.is_api);
        let symbol = self.abi_impl_symbol(base);
        let named_ty = Ty::Named(
            TypeName {
                module: module_id,
                name: strukt.name.clone(),
            },
            Vec::new(),
        );
        let ctype = self.type_ref(&named_ty);
        let option_ty = self.type_ref(&Ty::Option(Box::new(named_ty)));
        let mut params = Vec::new();
        let mut param_names = Vec::new();
        let mut used = Vec::new();
        let mut initializers = Vec::new();
        let mut vars = HashMap::new();
        for declared_field in &strukt.fields {
            let mut param = local(&declared_field.name);
            while used.contains(&param) {
                param.push('_');
            }
            used.push(param.clone());
            let ty = self.type_ref(&declared_field.ty);
            params.push(format!("{ty} {param}"));
            param_names.push(param.clone());
            initializers.push(format!(".{} = {param}", field(&declared_field.name)));
            vars.insert(declared_field.name.clone(), param);
        }
        let mut self_local = local("self_value");
        while used.contains(&self_local) {
            self_local.push('_');
        }
        vars.insert("self".to_string(), self_local.clone());
        let params_text = if params.is_empty() {
            "void".to_string()
        } else {
            params.join(", ")
        };
        let signature = format!("{option_ty} {symbol}({params_text})");
        self.add_proto(&format!("{signature};"));
        let mut out = format!("{signature} {{\n");
        for param in &param_names {
            out.push_str(&format!("    (void){param};\n"));
        }
        let constructed = if initializers.is_empty() {
            format!("({ctype}){{0}}")
        } else {
            format!("({ctype}){{ {} }}", initializers.join(", "))
        };
        match self.check_predicate_code(invariant, &vars) {
            Ok(cond) => {
                let cond = cond.code;
                out.push_str(&format!(
                    "    {ctype} {self_local} = {constructed};\n    if ({cond}) {{\n        return ({option_ty}){{ .tag = 1, .value = {self_local} }};\n    }}\n    return ({option_ty}){{ .tag = 0 }};\n"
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
                    "    /* Unsupported struct invariant for `{}`: {}; refusing to construct. */\n    return ({option_ty}){{ .tag = 0 }};\n",
                    strukt.name,
                    sanitize_comment(&reason)
                ));
            }
        }
        out.push_str("}\n\n");
        self.body.push_str(&out);
    }

    fn emit_enum_invariant_check(
        &mut self,
        package: &str,
        module_id: ModuleId,
        enumeration: &IrEnum,
        invariant: &IrPredicate,
    ) {
        let base = crate::function_base(
            package,
            &runtime_check_name(&enumeration.name),
            enumeration.is_api,
        );
        let symbol = self.abi_impl_symbol(base);
        let named_ty = Ty::Named(
            TypeName {
                module: module_id,
                name: enumeration.name.clone(),
            },
            Vec::new(),
        );
        let param_ty = self.type_ref(&named_ty);
        let option_ty = self.type_ref(&Ty::Option(Box::new(named_ty)));
        let param = local("value");
        let signature = format!("{option_ty} {symbol}({param_ty} {param})");
        self.add_proto(&format!("{signature};"));
        let mut out = format!("{signature} {{\n    (void){param};\n");
        let mut vars = HashMap::new();
        vars.insert("self".to_string(), param.clone());
        match self.check_predicate_code(invariant, &vars) {
            Ok(cond) => {
                let cond = cond.code;
                out.push_str(&format!(
                    "    if ({cond}) {{\n        return ({option_ty}){{ .tag = 1, .value = {param} }};\n    }}\n    return ({option_ty}){{ .tag = 0 }};\n"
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
                    "    /* Unsupported enum invariant for `{}`: {}; refusing to construct. */\n    return ({option_ty}){{ .tag = 0 }};\n",
                    enumeration.name,
                    sanitize_comment(&reason)
                ));
            }
        }
        out.push_str("}\n\n");
        self.body.push_str(&out);
    }

    fn predicate_operand_ty(lhs: &IrPredicate, rhs: &IrPredicate) -> Option<Ty> {
        lhs.ty().or_else(|| rhs.ty()).cloned().or({
            if matches!(lhs, IrPredicate::Bool(_)) || matches!(rhs, IrPredicate::Bool(_)) {
                Some(Ty::Bool)
            } else {
                None
            }
        })
    }

    fn predicate_leaf(&self, code: String, ty: &Ty) -> PredCode {
        match self.resolve(ty) {
            Ty::Fixed(kind) if kind.bits() <= 64 => {
                if kind.signed() {
                    PredCode {
                        code: format!(
                            "lt_pred_i_make((int64_t)({code}), INT{}_MIN, INT{}_MAX)",
                            kind.bits(),
                            kind.bits()
                        ),
                        kind: PredKind::Signed(kind),
                    }
                } else {
                    PredCode {
                        code: format!(
                            "lt_pred_u_make((uint64_t)({code}), UINT{}_MAX)",
                            kind.bits()
                        ),
                        kind: PredKind::Unsigned(kind),
                    }
                }
            }
            _ => PredCode {
                code,
                kind: PredKind::Plain,
            },
        }
    }

    fn predicate_operand(&self, operand: PredCode, kind: FixedInt) -> PredCode {
        match operand.kind {
            PredKind::Unsigned(k) if k == kind => operand,
            PredKind::Signed(k) if k == kind => operand,
            _ => self.predicate_leaf(operand.code, &Ty::Fixed(kind)),
        }
    }

    fn predicate_compare(
        &self,
        op: BinOp,
        left: &PredCode,
        right: &PredCode,
        kind: FixedInt,
    ) -> String {
        let suffix = if kind.signed() { "i" } else { "u" };
        let name = match op {
            BinOp::Eq => "eq",
            BinOp::Ne => "ne",
            BinOp::Lt => "lt",
            BinOp::Le => "le",
            BinOp::Gt => "gt",
            BinOp::Ge => "ge",
            _ => unreachable!(),
        };
        format!("lt_pred_{suffix}_{name}({}, {})", left.code, right.code)
    }

    fn check_predicate_code(
        &mut self,
        predicate: &IrPredicate,
        vars: &HashMap<String, String>,
    ) -> Result<PredCode, String> {
        match predicate {
            IrPredicate::Bool(value) => Ok(PredCode {
                code: if *value { "true" } else { "false" }.to_string(),
                kind: PredKind::Plain,
            }),
            IrPredicate::Int { raw, ty } => match ty {
                Ty::Fixed(kind) => {
                    let bits = kind
                        .parse_literal(raw, false)
                        .map_err(|error| format!("invalid integer literal `{raw}`: {error}"))?;
                    let literal = c_fixed_literal(*kind, bits);
                    Ok(self.predicate_leaf(literal, ty))
                }
                Ty::Error | Ty::Var(_) | Ty::Generic(_) => Ok(PredCode {
                    code: raw.clone(),
                    kind: PredKind::Plain,
                }),
                other => Err(format!("unsupported integer predicate type `{other}`")),
            },
            IrPredicate::Str { value, ty } => match ty {
                Ty::Text(kind @ (TextType::Ascii | TextType::Utf8)) => Ok(PredCode {
                    code: c_text_literal(value, *kind),
                    kind: PredKind::Plain,
                }),
                Ty::Text(TextType::Utf16 | TextType::Utf32) | Ty::Bytes => Err(format!(
                    "unsupported string literal type `{ty}` in predicate"
                )),
                Ty::Str => Ok(PredCode {
                    code: c_string(value),
                    kind: PredKind::Plain,
                }),
                _ => Err(format!(
                    "unsupported string literal type `{ty}` in predicate"
                )),
            },
            IrPredicate::Var { name, ty } => {
                let raw = vars.get(name).cloned().unwrap_or_else(|| local(name));
                Ok(self.predicate_leaf(raw, ty))
            }
            IrPredicate::Field { base, name, ty } => {
                let base = self.check_predicate_code(base, vars)?;
                let raw = format!("{}.{}", base.code, field(name));
                Ok(self.predicate_leaf(raw, ty))
            }
            IrPredicate::Variant {
                module,
                enum_name,
                variant,
                ty,
            } => {
                let info = self.find_enum(*module, enum_name).and_then(|decl| {
                    decl.variants
                        .iter()
                        .position(|item| item.name == *variant)
                        .map(|index| (index, decl.variants[index].payload.len()))
                });
                let (index, payload) =
                    info.ok_or_else(|| format!("unknown enum variant `{enum_name}.{variant}`"))?;
                if payload != 0 {
                    return Err(format!("variant `{enum_name}.{variant}` carries a payload"));
                }
                let ctype = self.type_ref(ty);
                Ok(PredCode {
                    code: format!("({ctype}){{ .tag = {index} }}"),
                    kind: PredKind::Plain,
                })
            }
            IrPredicate::Unary { op, value, .. } => {
                if matches!(op, UnOp::Neg) {
                    if let IrPredicate::Int { raw, ty } = value.as_ref() {
                        if let Ty::Fixed(kind) = ty {
                            if kind.bits() > 64 {
                                return Err(format!(
                                    "negation of `{}` is not supported in a predicate",
                                    kind.name()
                                ));
                            }
                            let bits = kind.parse_literal(raw, true).map_err(|error| {
                                format!("invalid integer literal `-{raw}`: {error}")
                            })?;
                            let literal = c_fixed_literal(*kind, bits);
                            return Ok(self.predicate_leaf(literal, ty));
                        }
                    }
                }
                let operand = value.ty().cloned();
                let rendered = self.check_predicate_code(value, vars)?;
                match op {
                    UnOp::Not => Ok(PredCode {
                        code: format!("(!({}))", rendered.code),
                        kind: PredKind::Plain,
                    }),
                    UnOp::Neg => match operand {
                        Some(Ty::Fixed(kind)) if kind.bits() > 64 => Err(format!(
                            "negation of `{}` is not supported in a predicate",
                            kind.name()
                        )),
                        Some(Ty::Fixed(kind)) => {
                            let wrapped = self.predicate_operand(rendered, kind);
                            if kind.signed() {
                                Ok(PredCode {
                                    code: format!(
                                        "lt_pred_i_neg({}, INT{}_MIN)",
                                        wrapped.code,
                                        kind.bits()
                                    ),
                                    kind: PredKind::Signed(kind),
                                })
                            } else {
                                Ok(PredCode {
                                    code: format!("lt_pred_u_neg({})", wrapped.code),
                                    kind: PredKind::Unsigned(kind),
                                })
                            }
                        }
                        Some(Ty::Error) | Some(Ty::Var(_)) => Ok(PredCode {
                            code: format!("(-({}))", rendered.code),
                            kind: PredKind::Plain,
                        }),
                        Some(other) => Err(format!(
                            "unsupported negation operand `{other}` in predicate"
                        )),
                        None => Ok(PredCode {
                            code: format!("(-({}))", rendered.code),
                            kind: PredKind::Plain,
                        }),
                    },
                }
            }
            IrPredicate::Binary {
                op,
                lhs,
                rhs,
                ty: _,
            } => {
                let left = self.check_predicate_code(lhs, vars)?;
                let right = self.check_predicate_code(rhs, vars)?;
                if matches!(op, BinOp::And | BinOp::Or) {
                    let symbol = if matches!(op, BinOp::And) { "&&" } else { "||" };
                    return Ok(PredCode {
                        code: format!("({} {symbol} {})", left.code, right.code),
                        kind: PredKind::Plain,
                    });
                }
                let operand = Self::predicate_operand_ty(lhs, rhs);
                let resolved_operand = operand
                    .as_ref()
                    .map(|value| self.resolve(value))
                    .unwrap_or(Ty::Error);
                if let Ty::Fixed(kind) = resolved_operand {
                    if kind.bits() <= 64 {
                        let left = self.predicate_operand(left, kind);
                        let right = self.predicate_operand(right, kind);
                        let signed = kind.signed();
                        match op {
                            BinOp::Add | BinOp::Sub | BinOp::Mul => {
                                let code = match (op, signed) {
                                    (BinOp::Add, true) => format!(
                                        "lt_pred_i_add({}, {}, INT{}_MIN, INT{}_MAX)",
                                        left.code,
                                        right.code,
                                        kind.bits(),
                                        kind.bits()
                                    ),
                                    (BinOp::Add, false) => format!(
                                        "lt_pred_u_add({}, {}, UINT{}_MAX)",
                                        left.code,
                                        right.code,
                                        kind.bits()
                                    ),
                                    (BinOp::Sub, true) => format!(
                                        "lt_pred_i_sub({}, {}, INT{}_MIN, INT{}_MAX)",
                                        left.code,
                                        right.code,
                                        kind.bits(),
                                        kind.bits()
                                    ),
                                    (BinOp::Sub, false) => {
                                        format!("lt_pred_u_sub({}, {})", left.code, right.code)
                                    }
                                    (BinOp::Mul, true) => format!(
                                        "lt_pred_i_mul({}, {}, INT{}_MIN, INT{}_MAX)",
                                        left.code,
                                        right.code,
                                        kind.bits(),
                                        kind.bits()
                                    ),
                                    (BinOp::Mul, false) => format!(
                                        "lt_pred_u_mul({}, {}, UINT{}_MAX)",
                                        left.code,
                                        right.code,
                                        kind.bits()
                                    ),
                                    _ => unreachable!(),
                                };
                                let result_kind = if signed {
                                    PredKind::Signed(kind)
                                } else {
                                    PredKind::Unsigned(kind)
                                };
                                return Ok(PredCode {
                                    code,
                                    kind: result_kind,
                                });
                            }
                            BinOp::Eq
                            | BinOp::Ne
                            | BinOp::Lt
                            | BinOp::Le
                            | BinOp::Gt
                            | BinOp::Ge => {
                                return Ok(PredCode {
                                    code: self.predicate_compare(*op, &left, &right, kind),
                                    kind: PredKind::Plain,
                                });
                            }
                            BinOp::Div | BinOp::Rem => {
                                return Err("division/remainder is not supported in a predicate"
                                    .to_string());
                            }
                            BinOp::And | BinOp::Or => unreachable!(),
                        }
                    }
                }
                match op {
                    BinOp::Eq | BinOp::Ne => {
                        if !matches!(
                            resolved_operand,
                            Ty::Fixed(_)
                                | Ty::Bool
                                | Ty::Bytes
                                | Ty::Text(_)
                                | Ty::DecimalFixed { .. }
                                | Ty::JsonNumber
                                | Ty::Int
                                | Ty::Str
                                | Ty::Decimal
                                | Ty::Error
                        ) {
                            let _ = self.meta_name(&resolved_operand, MetaKind::Eq);
                        }
                    }
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => match resolved_operand {
                        Ty::Fixed(_)
                        | Ty::Text(_)
                        | Ty::Bytes
                        | Ty::JsonNumber
                        | Ty::DecimalFixed { .. }
                        | Ty::Int
                        | Ty::Str
                        | Ty::Decimal
                        | Ty::Bool
                        | Ty::Error => {}
                        _ => {
                            return Err(format!(
                                "unsupported ordered comparison on `{resolved_operand}` in predicate"
                            ));
                        }
                    },
                    BinOp::Add | BinOp::Sub | BinOp::Mul => match &resolved_operand {
                        Ty::Fixed(kind) if kind.bits() > 64 => {
                            return Err(format!(
                                "arithmetic on `{}` is not supported in a predicate",
                                kind.name()
                            ));
                        }
                        Ty::Fixed(_) | Ty::Error => {}
                        other => {
                            return Err(format!(
                                "unsupported arithmetic type `{other}` in predicate"
                            ));
                        }
                    },
                    BinOp::Div | BinOp::Rem => {
                        return Err(
                            "division/remainder is not supported in a predicate".to_string()
                        );
                    }
                    BinOp::And | BinOp::Or => unreachable!(),
                }
                Ok(PredCode {
                    code: self.binary(*op, &left.code, &right.code, &resolved_operand),
                    kind: PredKind::Plain,
                })
            }
            IrPredicate::Unsupported { reason } => Err(reason.clone()),
        }
    }

    pub(crate) fn emit_instance(&mut self, instance: &crate::FnInstance) -> String {
        let function = &instance.function;
        self.current_ret = self.resolve(&function.ret);
        self.var_types.clear();
        self.var_exprs.clear();
        self.used_temps.clear();
        let signature = self.fn_signature(function, &instance.name);
        let proto = format!("{signature};");
        self.add_proto(&proto);
        let mut out = format!("{signature} {{\n");
        for param in &function.params {
            let ty = self.resolve(&param.ty);
            let expr = if matches!(ty, Ty::Unit) {
                "(uint8_t)0".to_string()
            } else {
                local(&param.name)
            };
            self.var_types.insert(param.name.clone(), ty);
            self.var_exprs.insert(param.name.clone(), expr);
            out.push_str(&format!("    (void){};\n", local(&param.name)));
        }
        if function.is_api && !self.abi_mode {
            for param in &function.params {
                let ty = self.resolve(&param.ty);
                let mut lines = Vec::new();
                let target = local(&param.name);
                if function.boundary == BoundaryMode::Convert {
                    let mut stack = Vec::new();
                    self.emit_boundary(
                        &mut lines,
                        &ty,
                        &target,
                        BoundaryMode::Convert,
                        1,
                        &mut stack,
                    );
                } else {
                    self.emit_validation(&mut lines, &ty, &target, 1);
                }
                for line in lines {
                    out.push_str(&line);
                    out.push('\n');
                }
            }
        }
        let lines = self.block_lines(&function.body, 1, Tail::Return);
        for line in lines {
            out.push_str(&line);
            out.push('\n');
        }
        out.push_str("}\n\n");
        out
    }

    pub(crate) fn emit_test(&mut self, module: ModuleId, index: usize) {
        let Some(test) = self
            .find_module(module)
            .and_then(|m| m.tests.get(index))
            .cloned()
        else {
            return;
        };
        self.current_module = module;
        self.current_ret = Ty::Unit;
        self.var_types.clear();
        self.var_exprs.clear();
        self.used_temps.clear();
        let package = package_name(self.find_module(module).unwrap());
        let name = format!(
            "{}_{}",
            c_ident(&package),
            test_function(index, &test.title)
        );
        let mut out = format!("void {name}(void) {{\n");
        for line in self.block_lines(&test.body, 1, Tail::Plain) {
            out.push_str(&line);
            out.push('\n');
        }
        out.push_str("}\n\n");
        self.body.push_str(&out);
    }

    fn add_proto(&mut self, proto: &str) {
        if self.proto_set.insert(proto.to_string()) {
            self.protos.push(proto.to_string());
        }
    }

    /// Declare the provider-owned impl symbols for every native procedure and
    /// binding so the generated `lt_gen.c` compiles against plugin files.
    pub(crate) fn emit_native_protos(&mut self) {
        let modules = self.program.modules.clone();
        for module in &modules {
            self.current_module = module.id;
            for function in &module.functions {
                if !function.is_native {
                    continue;
                }
                let symbol = module.native_fn_impl_name(&function.name);
                let signature = self.fn_signature(function, &symbol);
                self.add_proto(&format!("extern {signature};"));
            }
            for binding in &module.bindings {
                if !binding.is_native {
                    continue;
                }
                let symbol = module.native_binding_impl_name(&binding.name);
                let ret = self.ret_type(&binding.ty);
                self.add_proto(&format!("extern {ret} {symbol}(void);"));
            }
        }
    }

    fn fn_signature(&mut self, function: &IrFn, symbol: &str) -> String {
        let ret = self.ret_type(&function.ret);
        let mut params = Vec::new();
        for param in &function.params {
            let ty = self.type_ref(&param.ty);
            params.push(format!("{ty} {}", local(&param.name)));
        }
        let params = if params.is_empty() {
            "void".to_string()
        } else {
            params.join(", ")
        };
        format!("{ret} {symbol}({params})")
    }

    /* --- statements ---------------------------------------------------- */

    pub(crate) fn block_lines(&mut self, block: &IrBlock, level: usize, tail: Tail) -> Vec<String> {
        let mut lines = Vec::new();
        for (index, stmt) in block.stmts.iter().enumerate() {
            let last = index + 1 == block.stmts.len();
            lines.extend(self.stmt(stmt, level, if last { tail.clone() } else { Tail::Plain }));
        }
        lines
    }

    fn stmt(&mut self, stmt: &IrStmt, level: usize, tail: Tail) -> Vec<String> {
        let pad = "    ".repeat(level);
        match stmt {
            IrStmt::Let {
                name, ty, value, ..
            } => {
                let ty = self.resolve(ty);
                let frag = self.expr(value, level);
                let mut lines = frag.prelude;
                if self.is_unit_ty(&ty) {
                    if !frag.code.is_empty() {
                        lines.push(format!("{pad}(void)({});", frag.code));
                    }
                    self.var_types.insert(name.clone(), Ty::Unit);
                    self.var_exprs
                        .insert(name.clone(), "(uint8_t)0".to_string());
                    return lines;
                }
                let declared = self.declare_local(name);
                self.var_types.insert(name.clone(), ty.clone());
                self.var_exprs.insert(name.clone(), declared.clone());
                lines.push(format!(
                    "{pad}{} {} = {};",
                    self.type_ref(&ty),
                    declared,
                    frag.code
                ));
                lines
            }
            IrStmt::Assign { name, value } => {
                let frag = self.expr(value, level);
                let mut lines = frag.prelude;
                if self
                    .var_types
                    .get(name)
                    .is_some_and(|ty| self.is_unit_ty(ty))
                {
                    if !frag.code.is_empty() {
                        lines.push(format!("{pad}(void)({});", frag.code));
                    }
                    return lines;
                }
                let target = self
                    .var_exprs
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| local(name));
                lines.push(format!("{pad}{target} = {};", frag.code));
                lines
            }
            IrStmt::Return(value) => match value {
                Some(value) => {
                    let frag = self.expr(value, level);
                    let mut lines = frag.prelude;
                    if is_void_expr(value) || matches!(self.expr_ty(value), Ty::Unit) {
                        if !frag.code.is_empty() {
                            lines.push(format!("{pad}(void)({});", frag.code));
                        }
                        lines.push(format!("{pad}return;"));
                    } else {
                        lines.push(format!("{pad}return {};", frag.code));
                    }
                    lines
                }
                None => vec![format!("{pad}return;")],
            },
            IrStmt::Break => vec![format!("{pad}break;")],
            IrStmt::Continue => vec![format!("{pad}continue;")],
            IrStmt::Expr(expr) => {
                let frag = self.expr(expr, level);
                let mut lines = frag.prelude;
                let void = is_void_expr(expr) || matches!(self.expr_ty(expr), Ty::Unit);
                match &tail {
                    Tail::Return => {
                        if void {
                            if !frag.code.is_empty() {
                                lines.push(format!("{pad}(void)({});", frag.code));
                            }
                        } else {
                            lines.push(format!("{pad}return {};", frag.code));
                        }
                    }
                    Tail::Plain => {
                        if void {
                            if !frag.code.is_empty() {
                                lines.push(format!("{pad}(void)({});", frag.code));
                            }
                        } else if !frag.code.is_empty() {
                            lines.push(format!("{pad}(void)({});", frag.code));
                        }
                    }
                    Tail::Assign(target) => {
                        if !void && !frag.code.is_empty() {
                            lines.push(format!("{pad}{target} = {};", frag.code));
                        } else if void && !frag.code.is_empty() {
                            lines.push(format!("{pad}(void)({});", frag.code));
                        }
                    }
                }
                lines
            }
            IrStmt::For {
                var,
                ty,
                iter,
                body,
            } => self.for_stmt(var, ty, iter, body, level),
            IrStmt::While { cond, body } => {
                let cond_frag = self.expr(cond, level + 1);
                let mut lines = vec![format!("{pad}for (;;) {{")];
                lines.extend(cond_frag.prelude);
                lines.push(format!("{pad}    if (!({})) break;", cond_frag.code));
                let saved_types = self.var_types.clone();
                let saved_exprs = self.var_exprs.clone();
                lines.extend(self.block_lines(body, level + 1, Tail::Plain));
                self.var_types = saved_types;
                self.var_exprs = saved_exprs;
                lines.push(format!("{pad}}}"));
                lines
            }
        }
    }

    fn for_stmt(
        &mut self,
        var: &str,
        _ty: &Ty,
        iter: &IrExpr,
        body: &IrBlock,
        level: usize,
    ) -> Vec<String> {
        let pad = "    ".repeat(level);
        let iter_ty = self.resolve(&self.expr_ty(iter));
        let src = self.temp("src");
        let index = self.temp("i");
        let frag = self.expr(iter, level);
        let mut lines = frag.prelude;
        let (declare, count, elem_ty, element_code) = match &iter_ty {
            Ty::List(inner) => {
                lines.push(format!("{pad}lt_list {src} = {};", frag.code));
                let elem = self.type_ref(inner);
                (
                    elem.clone(),
                    format!("lt_list_len(&{src})"),
                    inner.as_ref().clone(),
                    format!("*({elem} *)lt_list_at(&{src}, {index})"),
                )
            }
            Ty::Array(inner, dims) => {
                let elem_ty = if dims.len() > 1 {
                    Ty::Array(inner.clone(), dims[1..].to_vec())
                } else {
                    inner.as_ref().clone()
                };
                let elem = self.type_ref(&elem_ty);
                lines.push(format!(
                    "{pad}{} {src} = {};",
                    self.type_ref(&iter_ty),
                    frag.code
                ));
                (
                    elem,
                    dims.first().copied().unwrap_or(0).to_string(),
                    elem_ty,
                    format!("{src}.v[{index}]"),
                )
            }
            Ty::Set(inner) => {
                lines.push(format!("{pad}lt_set {src}_set = {};", frag.code));
                lines.push(format!("{pad}lt_list {src} = lt_set_items(&{src}_set);"));
                let elem = self.type_ref(inner);
                (
                    elem.clone(),
                    format!("lt_list_len(&{src})"),
                    inner.as_ref().clone(),
                    format!("*({elem} *)lt_list_at(&{src}, {index})"),
                )
            }
            Ty::Dict(value) => {
                lines.push(format!("{pad}lt_dict {src}_dict = {};", frag.code));
                lines.push(format!("{pad}lt_list {src} = lt_dict_keys(&{src}_dict);"));
                let _ = value;
                (
                    "lt_utf8".to_string(),
                    format!("lt_list_len(&{src})"),
                    Ty::Text(TextType::Utf8),
                    format!("*(lt_utf8 *)lt_list_at(&{src}, {index})"),
                )
            }
            Ty::Map(key, value) => {
                lines.push(format!("{pad}lt_map {src}_map = {};", frag.code));
                lines.push(format!("{pad}lt_list {src} = lt_map_keys(&{src}_map);"));
                let _ = value;
                let elem = self.type_ref(key);
                (
                    elem.clone(),
                    format!("lt_list_len(&{src})"),
                    key.as_ref().clone(),
                    format!("*({elem} *)lt_list_at(&{src}, {index})"),
                )
            }
            _ => unreachable!("unsupported C for-loop iterable type {iter_ty:?}"),
        };
        let element = element_code;
        let saved_types = self.var_types.clone();
        let saved_exprs = self.var_exprs.clone();
        let bound = self.declare_local(var);
        self.var_types.insert(var.to_string(), elem_ty);
        self.var_exprs.insert(var.to_string(), bound.clone());
        lines.push(format!(
            "{pad}for (size_t {index} = 0; {index} < {count}; {index}++) {{"
        ));
        lines.push(format!("{pad}    {declare} {bound} = {element};"));
        lines.push(format!("{pad}    (void){bound};"));
        lines.extend(self.block_lines(body, level + 1, Tail::Plain));
        lines.push(format!("{pad}}}"));
        self.var_types = saved_types;
        self.var_exprs = saved_exprs;
        lines
    }

    /* --- expressions --------------------------------------------------- */

    fn expr(&mut self, expr: &IrExpr, level: usize) -> Frag {
        let _ = level;
        match expr {
            IrExpr::Int(value) => Frag::plain(int_literal(*value)),
            IrExpr::FixedInt { ty, bits } => Frag::plain(c_fixed_literal(*ty, *bits)),
            IrExpr::Decimal(value) => {
                let bits = value.coef as u128;
                let lo = bits as u64;
                let hi = (bits >> 64) as u64;
                let hi_lit = if hi <= i64::MAX as u64 {
                    format!("{}LL", hi as i64)
                } else {
                    format!("((int64_t)0x{hi:x}ULL)")
                };
                Frag::plain(format!(
                    "((lt_decimal){{ .lo = 0x{lo:x}ULL, .hi = {hi_lit}, .scale = {} }})",
                    value.scale
                ))
            }
            IrExpr::DecimalFixed { value, ty } => {
                let (scale, width) = match ty {
                    Ty::DecimalFixed { scale, width } => (*scale, *width),
                    _ => (0, DecimalWidth::I128),
                };
                let name = format!("lt_decimal_{}_{}", scale, width.name().to_lowercase());
                let code = match width {
                    DecimalWidth::I64 => {
                        let coef = value.coef;
                        if coef == i64::MIN as i128 {
                            format!("(({name}){{ .coef = INT64_MIN }})")
                        } else {
                            format!("(({name}){{ .coef = INT64_C({coef}) }})")
                        }
                    }
                    DecimalWidth::I128 => {
                        let bits = value.coef as u128;
                        let lo = (bits & 0xffff_ffff_ffff_ffff) as u64;
                        let hi = (bits >> 64) as u64;
                        format!(
                            "(({name}){{ .coef = {{ .lo = 0x{lo:x}ULL, .hi = 0x{hi:x}ULL }} }})"
                        )
                    }
                };
                Frag::plain(code)
            }
            IrExpr::Str { value, ty } => match ty {
                Ty::Text(kind) => self.text_literal(value, *kind),
                _ => Frag::plain(c_string(value)),
            },
            IrExpr::Bytes { value, .. } => self.bytes_literal(value),
            IrExpr::Bool(value) => Frag::plain(if *value { "true" } else { "false" }),
            IrExpr::Var(name) => Frag::plain(
                self.var_exprs
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| local(name)),
            ),
            IrExpr::BindingRef { module, name, .. } => {
                let package = package_of(self.program, *module);
                let symbol = self.abi_impl_symbol(binding_base(&package, name));
                Frag::plain(format!("{symbol}()"))
            }
            IrExpr::List { items, ty } => self.list_literal(items, ty),
            IrExpr::DictLit { entries, ty } => self.dict_literal(entries, ty),
            IrExpr::EmptyCollection { ty } => self.empty_collection(ty),
            IrExpr::MapFrom {
                entries,
                key_ty,
                value_ty,
                ..
            } => self.map_from(entries, key_ty, value_ty),
            IrExpr::StructNew {
                module,
                strukt,
                args,
                ty,
            } => {
                let _ = (module, strukt);
                let name = self.type_ref(ty);
                if args.is_empty() {
                    return Frag::plain(format!("({name}){{0}}"));
                }
                let mut prelude = Vec::new();
                let fields: Vec<String> = args
                    .iter()
                    .map(|(field_name, value)| {
                        let frag = self.expr(value, level);
                        prelude.extend(frag.prelude);
                        format!(".{} = {}", field(field_name), frag.code)
                    })
                    .collect();
                Frag {
                    prelude,
                    code: format!("({name}){{ {} }}", fields.join(", ")),
                }
            }
            IrExpr::NewVariant {
                target,
                variant,
                args,
                ty,
            } => self.new_variant(target, variant, args, ty, level),
            IrExpr::Field { base, name, .. } => {
                let frag = self.expr(base, level);
                Frag {
                    prelude: frag.prelude,
                    code: format!("{}.{}", frag.code, field(name)),
                }
            }
            IrExpr::Upcast {
                value, field: name, ..
            } => {
                let frag = self.expr(value, level);
                Frag {
                    prelude: frag.prelude,
                    code: format!("{}.{}", frag.code, field(name)),
                }
            }
            IrExpr::WrapFnPtr { value, ty } => self.wrap_fnptr(value, ty, level),
            IrExpr::FnCall {
                module,
                name,
                args,
                ty,
                impl_name,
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
                let target = match impl_name {
                    Some(symbol) => symbol.clone(),
                    None => self.fn_symbol(*module, name, args),
                };
                let call = format!("{target}({})", rendered.join(", "));
                if matches!(self.resolve(ty), Ty::Unit) {
                    prelude.push(format!("{call};"));
                    return Frag {
                        prelude,
                        code: "(uint8_t)0".to_string(),
                    };
                }
                Frag {
                    prelude,
                    code: call,
                }
            }
            IrExpr::FnRef { module, name, ty } => self.fn_ref(*module, name, ty),
            IrExpr::CallValue { callee, args, ty } => self.call_value(callee, args, ty, level),
            IrExpr::Lambda { params, ret, body } => self.lambda(params, ret, body, level),
            IrExpr::Bin {
                op,
                lhs,
                rhs,
                ty: _,
            } => {
                let left = self.expr(lhs, level);
                let operand_ty = self.expr_ty(lhs);
                let right = self.expr(rhs, level);
                if matches!(op, BinOp::And | BinOp::Or) && !right.prelude.is_empty() {
                    let result = self.temp("bool");
                    let mut prelude = left.prelude;
                    prelude.push(format!("bool {result} = {};", left.code));
                    let condition = if matches!(op, BinOp::And) {
                        result.clone()
                    } else {
                        format!("!{result}")
                    };
                    prelude.push(format!("if ({condition}) {{"));
                    prelude.extend(right.prelude);
                    prelude.push(format!("    {result} = {};", right.code));
                    prelude.push("}".to_string());
                    return Frag {
                        prelude,
                        code: result,
                    };
                }
                let mut prelude = left.prelude;
                prelude.extend(right.prelude);
                // Unit equality has a single value: evaluate both operands for
                // their effects and return the constant result without touching
                // a `void`-typed meta callback.
                if matches!(op, BinOp::Eq | BinOp::Ne)
                    && matches!(self.resolve(&operand_ty), Ty::Unit)
                {
                    if !left.code.is_empty() {
                        prelude.push(format!("(void)({});", left.code));
                    }
                    if !right.code.is_empty() {
                        prelude.push(format!("(void)({});", right.code));
                    }
                    return Frag {
                        prelude,
                        code: if matches!(op, BinOp::Eq) {
                            "true".to_string()
                        } else {
                            "false".to_string()
                        },
                    };
                }
                // A structural comparison calls the generated `LtEq_*` helper;
                // make sure that helper is emitted for this type.
                if matches!(op, BinOp::Eq | BinOp::Ne) {
                    let resolved = self.resolve(&operand_ty);
                    if !matches!(resolved, Ty::Fixed(_) | Ty::Bool | Ty::Bytes) {
                        let _ = self.meta_name(&resolved, MetaKind::Eq);
                    }
                }
                let code = self.binary(*op, &left.code, &right.code, &operand_ty);
                Frag { prelude, code }
            }
            IrExpr::Un { op, value, ty } => {
                let frag = self.expr(value, level);
                let code = match (op, ty) {
                    (UnOp::Not, _) => format!("(!({}))", frag.code),
                    (UnOp::Neg, Ty::Int) => unreachable!("legacy Int negation is not produced"),
                    (UnOp::Neg, _) => format!("(-({}))", frag.code),
                };
                Frag {
                    prelude: frag.prelude,
                    code,
                }
            }
            IrExpr::Builtin {
                kind,
                receiver,
                recv_ty,
                args,
                ty,
            } => self.builtin(*kind, receiver, recv_ty, args, ty, level),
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
                    let hay_ty = self.resolve(&tys.first().cloned().unwrap_or(Ty::Error));
                    let needle_ty = self.resolve(&tys.get(1).cloned().unwrap_or(Ty::Error));
                    // Evaluate both arguments once, left to right. In
                    // particular the needle must not be re-evaluated by the
                    // membership loop or reused for the failure message.
                    let hay = self.temp("hay");
                    let needle = self.temp("needle");
                    let hay_c = self.type_ref(&hay_ty);
                    let needle_c = self.type_ref(&needle_ty);
                    prelude.push(format!("{hay_c} {hay} = {};", rendered[0]));
                    prelude.push(format!("{needle_c} {needle} = {};", rendered[1]));
                    let cond = match &hay_ty {
                        Ty::Text(kind) => {
                            format!("lt_{}_contains({hay}, {needle})", crate::c_text_name(*kind))
                        }
                        Ty::List(inner) => {
                            let eq = self.meta_name(inner, MetaKind::Eq);
                            let elem = self.type_ref(inner);
                            let has = self.temp("has");
                            let index = self.temp("i");
                            prelude.push(format!("bool {has} = false;"));
                            prelude.push(format!(
                                "for (size_t {index} = 0; {index} < lt_list_len(&{hay}); {index}++) {{ {elem} const *e = ({elem} const *)lt_list_at(&{hay}, {index}); if ({eq}(*e, {needle})) {{ {has} = true; break; }} }}"
                            ));
                            has
                        }
                        Ty::Set(inner) => {
                            let has = self.temp("has");
                            let arg = self.addr_temp(&mut prelude, inner, &needle);
                            prelude.push(format!("bool {has} = lt_set_contains(&{hay}, &{arg});"));
                            has
                        }
                        Ty::Map(key, _) => {
                            let has = self.temp("has");
                            let arg = self.addr_temp(&mut prelude, key, &needle);
                            prelude
                                .push(format!("bool {has} = lt_map_get(&{hay}, &{arg}) != NULL;"));
                            has
                        }
                        Ty::Dict(_) => {
                            let has = self.temp("has");
                            prelude.push(format!(
                                "bool {has} = lt_dict_get(&{hay}, {needle}) != NULL;"
                            ));
                            has
                        }
                        _ => "false".to_string(),
                    };
                    let disp = self.meta_name(&needle_ty, MetaKind::Disp);
                    return Frag {
                        prelude,
                        code: format!(
                            "lt_expect_contains({cond}, {disp}({needle}), {})",
                            c_string("test")
                        ),
                    };
                }
                if matches!(name.as_str(), "eq" | "not_equal")
                    && tys
                        .first()
                        .is_some_and(|ty| matches!(self.resolve(ty), Ty::Unit))
                {
                    for code in &rendered {
                        if !code.is_empty() {
                            prelude.push(format!("(void)({});", code));
                        }
                    }
                    let pass = name == "eq";
                    let call = format!(
                        "lt_expect_true({}, {})",
                        if pass { "true" } else { "false" },
                        c_string("test")
                    );
                    return Frag {
                        prelude,
                        code: call,
                    };
                }
                let call = self.expect_call(name, tys, &rendered);
                Frag {
                    prelude,
                    code: call,
                }
            }
            IrExpr::Print { value } => {
                let frag = self.expr(value, level);
                let ty = self.expr_ty(value);
                let mut prelude = frag.prelude;
                // Int and Bool print with `printf` directly; a string or a
                // generated `LtDisp_*` helper goes through the runtime printer.
                match ty {
                    Ty::Bool => prelude.push(format!(
                        "printf(\"%s\\n\", ({}) ? \"true\" : \"false\");",
                        frag.code
                    )),
                    Ty::Int | Ty::Str | Ty::Decimal => {
                        unreachable!("legacy C print type is not produced")
                    }
                    Ty::Text(_) => prelude.push(format!("lt_print(({}));", frag.code)),
                    _ => {
                        let disp = self.meta_name(&ty, MetaKind::Disp);
                        prelude.push(format!("lt_print_utf8({disp}({}));", frag.code));
                    }
                }
                Frag {
                    prelude,
                    code: String::new(),
                }
            }
            IrExpr::ToStr { value, ty, out } => {
                let frag = self.expr(value, level);
                if matches!(ty, Ty::Text(TextType::Utf8)) && matches!(out, Ty::Text(TextType::Utf8))
                {
                    return Frag {
                        prelude: frag.prelude,
                        code: frag.code,
                    };
                }
                if matches!(out, Ty::Text(TextType::Utf8)) {
                    if let Ty::Text(kind) = ty {
                        let helper = format!("lt_disp_{}_utf8", crate::c_text_name(*kind));
                        return Frag {
                            prelude: frag.prelude,
                            code: format!("{helper}({})", frag.code),
                        };
                    }
                }
                let disp = self.meta_name(ty, MetaKind::Disp);
                let rendered = format!("{disp}({})", frag.code);
                let code = rendered;
                Frag {
                    prelude: frag.prelude,
                    code,
                }
            }
            IrExpr::Template { parts, exprs, ty } => {
                // A template without an interpolation is just its text.
                if exprs.is_empty() {
                    let text = parts.first().map(String::as_str).unwrap_or("");
                    return match ty {
                        Ty::Text(kind) => self.text_literal(text, *kind),
                        _ => Frag::plain(c_string(text)),
                    };
                }
                let mut prelude = Vec::new();
                let buffer = self.temp("buf");
                prelude.push(format!("lt_buf {buffer} = lt_buf_new();"));
                for (index, part) in parts.iter().enumerate() {
                    if !part.is_empty() {
                        prelude.push(format!(
                            "lt_buf_bytes(&{buffer}, {}, {});",
                            c_string(part),
                            part.len()
                        ));
                    }
                    if let Some(inner) = exprs.get(index) {
                        let frag = self.expr(inner, level);
                        prelude.extend(frag.prelude);
                        let inner_ty = self.resolve(&self.expr_ty(inner));
                        if let Ty::Text(kind) = inner_ty {
                            prelude.push(format!(
                                "lt_buf_{}(&{buffer}, {});",
                                crate::c_text_name(kind),
                                frag.code
                            ));
                        } else {
                            let disp = self.meta_name(&inner_ty, MetaKind::Disp);
                            prelude.push(format!("lt_buf_utf8(&{buffer}, {disp}({}));", frag.code));
                        }
                    }
                }
                let result = self.temp("text");
                match ty {
                    Ty::Text(TextType::Utf8) => {
                        prelude.push(format!("lt_utf8 {result} = lt_buf_finish_utf8(&{buffer});"));
                    }
                    Ty::Text(TextType::Ascii) => {
                        let finished = self.temp("text");
                        prelude.push(format!(
                            "lt_utf8 {finished} = lt_buf_finish_utf8(&{buffer});"
                        ));
                        prelude.push(format!(
                            "lt_ascii {result} = {{ .data = {finished}.data, .len = {finished}.len }};"
                        ));
                    }
                    _ => unreachable!("template expressions produce Utf8"),
                }
                Frag {
                    prelude,
                    code: result,
                }
            }
            IrExpr::Try {
                value,
                source_ty,
                ty,
            } => self.try_expr(value, source_ty, ty, level),
            IrExpr::If {
                cond,
                then_block,
                else_branch,
                ty,
            } => self.if_expr(cond, then_block, else_branch.as_ref(), ty, level),
            IrExpr::Match {
                scrutinee,
                arms,
                ty,
            } => self.match_expr(scrutinee, arms, ty, level),
            IrExpr::OrdCmp {
                left, right, ty, ..
            } => {
                let l = self.expr(left, level);
                let r = self.expr(right, level);
                let mut prelude = l.prelude;
                prelude.extend(r.prelude);
                let name = self.type_ref(ty);
                let ordering = match ty {
                    Ty::Named(name, _) => self
                        .find_enum(name.module, &name.name)
                        .map(|decl| {
                            decl.variants
                                .iter()
                                .map(|v| v.name.clone())
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                let (less, equal, greater) = (
                    ordering
                        .iter()
                        .position(|v| v == "Less" || v == "Low")
                        .unwrap_or(0),
                    ordering
                        .iter()
                        .position(|v| v == "Equal" || v == "Mid")
                        .unwrap_or(1),
                    ordering
                        .iter()
                        .position(|v| v == "Greater" || v == "High")
                        .unwrap_or(2),
                );
                let operand_ty = self.expr_ty(left);
                let cmp = self.meta_name(&operand_ty, MetaKind::Cmp);
                let c = self.temp("cmp");
                prelude.push(format!("int {c} = {cmp}({}, {});", l.code, r.code));
                let code = if self.abi_prelude_enum_ctype(ty).is_some() {
                    format!("(({name})({c} < 0 ? {less} : ({c} > 0 ? {greater} : {equal})))")
                } else {
                    format!(
                        "({name}){{ .tag = ({c} < 0 ? {less} : ({c} > 0 ? {greater} : {equal})) }}"
                    )
                };
                Frag { prelude, code }
            }
            IrExpr::Json {
                parse, args, ty, ..
            } => self.json_expr(*parse, args, ty, level),
        }
    }

    /* --- literals ------------------------------------------------------ */

    fn list_literal(&mut self, items: &[IrExpr], ty: &Ty) -> Frag {
        let ty = self.resolve(ty);
        match &ty {
            Ty::Array(inner, dims) => {
                let name = self.type_ref(&ty);
                let mut prelude = Vec::new();
                let mut rendered = Vec::new();
                for item in items {
                    let frag = self.expr(item, 1);
                    prelude.extend(frag.prelude);
                    rendered.push(frag.code);
                }
                let init = if rendered.is_empty() {
                    "0".to_string()
                } else {
                    rendered.join(", ")
                };
                let _ = inner;
                let _ = dims;
                Frag {
                    prelude,
                    code: format!("({name}){{ .v = {{ {init} }} }}"),
                }
            }
            Ty::List(_) | Ty::Set(_) => self.list_literal_values(items, &ty),
            _ => {
                let mut prelude = Vec::new();
                let mut rendered = Vec::new();
                for item in items {
                    let frag = self.expr(item, 1);
                    prelude.extend(frag.prelude);
                    rendered.push(frag.code);
                }
                Frag {
                    prelude,
                    code: rendered.join(", "),
                }
            }
        }
    }

    fn list_literal_values(&mut self, items: &[IrExpr], ty: &Ty) -> Frag {
        let (elem_ty, is_set) = match ty {
            Ty::List(inner) => (inner.as_ref().clone(), false),
            Ty::Set(inner) => (inner.as_ref().clone(), true),
            _ => (Ty::Error, false),
        };
        let elem = self.type_ref(&elem_ty);
        let target = if is_set {
            let cmp = self.callback_name(&elem_ty, MetaKind::Cmp);
            format!("lt_set_new(sizeof({elem}), {cmp})")
        } else {
            format!("lt_list_new(sizeof({elem}))")
        };
        let mut prelude = Vec::new();
        let temp = self.temp("list");
        prelude.push(format!(
            "{} {temp} = {target};",
            if is_set { "lt_set" } else { "lt_list" }
        ));
        for item in items {
            let frag = self.expr(item, 1);
            prelude.extend(frag.prelude);
            let arg = self.addr_temp(&mut prelude, &elem_ty, &frag.code);
            if is_set {
                prelude.push(format!("{temp} = lt_set_insert({temp}, &{arg});"));
            } else {
                prelude.push(format!("{temp} = lt_list_push({temp}, &{arg});"));
            }
        }
        Frag {
            prelude,
            code: temp,
        }
    }

    fn dict_literal(&mut self, entries: &[(IrExpr, IrExpr)], ty: &Ty) -> Frag {
        let value_ty = match self.resolve(ty) {
            Ty::Dict(value) => value.as_ref().clone(),
            _ => Ty::Error,
        };
        let value = self.type_ref(&value_ty);
        let temp = self.temp("dict");
        let mut prelude = vec![format!("lt_dict {temp} = lt_dict_new(sizeof({value}));")];
        for (key, value_expr) in entries {
            let k = self.expr(key, 1);
            prelude.extend(k.prelude);
            let v = self.expr(value_expr, 1);
            prelude.extend(v.prelude);
            let varg = self.addr_temp(&mut prelude, &value_ty, &v.code);
            prelude.push(format!(
                "{temp} = lt_dict_insert({temp}, {}, &{varg});",
                k.code
            ));
        }
        Frag {
            prelude,
            code: temp,
        }
    }

    fn empty_collection(&mut self, ty: &Ty) -> Frag {
        let ty = self.resolve(ty);
        match &ty {
            Ty::Bytes => Frag::plain("lt_bytes_empty()"),
            Ty::Map(key, value) => {
                let k = self.type_ref(key);
                let v = self.type_ref(value);
                let eq = self.callback_name(key, MetaKind::Eq);
                let cmp = self.callback_name(key, MetaKind::Cmp);
                Frag::plain(format!("lt_map_new(sizeof({k}), sizeof({v}), {eq}, {cmp})"))
            }
            Ty::Set(inner) => {
                let elem = self.type_ref(inner);
                let cmp = self.callback_name(inner, MetaKind::Cmp);
                Frag::plain(format!("lt_set_new(sizeof({elem}), {cmp})"))
            }
            Ty::Dict(value) => {
                let value = self.type_ref(value);
                Frag::plain(format!("lt_dict_new(sizeof({value}))"))
            }
            Ty::List(inner) => {
                let elem = self.type_ref(inner);
                Frag::plain(format!("lt_list_new(sizeof({elem}))"))
            }
            _ => Frag::plain("0"),
        }
    }

    fn map_from(&mut self, entries: &IrExpr, key_ty: &Ty, value_ty: &Ty) -> Frag {
        let k = self.type_ref(key_ty);
        let v = self.type_ref(value_ty);
        let eq = self.callback_name(key_ty, MetaKind::Eq);
        let cmp = self.callback_name(key_ty, MetaKind::Cmp);
        let temp = self.temp("map");
        let index = self.temp("i");
        let src = self.temp("entries");
        let frag = self.expr(entries, 1);
        let mut prelude = frag.prelude;
        prelude.push(format!("lt_list {src} = {};", frag.code));
        prelude.push(format!(
            "lt_map {temp} = lt_map_new(sizeof({k}), sizeof({v}), {eq}, {cmp});"
        ));
        let entry_ty = match self.expr_ty(entries) {
            Ty::List(inner) => inner.as_ref().clone(),
            _ => Ty::Error,
        };
        let entry = self.type_ref(&entry_ty);
        prelude.push(format!(
            "for (size_t {index} = 0; {index} < lt_list_len(&{src}); {index}++) {{"
        ));
        let (first, second) = entry_fields(&entry_ty);
        prelude.push(format!(
            "    {entry} e = *({entry} const *)lt_list_at(&{src}, {index});"
        ));
        prelude.push(format!(
            "    {temp} = lt_map_insert({temp}, ({k} const *)&e.{}, ({v} const *)&e.{});",
            field(&first),
            field(&second)
        ));
        prelude.push("}".to_string());
        Frag {
            prelude,
            code: temp,
        }
    }

    /* --- variants and patterns ----------------------------------------- */

    fn new_variant(
        &mut self,
        target: &VariantRef,
        variant: &str,
        args: &[IrExpr],
        ty: &Ty,
        level: usize,
    ) -> Frag {
        let ty = self.resolve(ty);
        let name = self.type_ref(&ty);
        let mut prelude = Vec::new();
        let rendered: Vec<String> = args
            .iter()
            .map(|arg| {
                let frag = self.expr(arg, level);
                prelude.extend(frag.prelude);
                frag.code
            })
            .collect();
        if matches!(target, VariantRef::Option) && self.nullable_fnptr(&ty) {
            let value = if variant == "Some" || variant == "some" {
                rendered
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "NULL".to_string())
            } else {
                "NULL".to_string()
            };
            return Frag {
                prelude,
                code: value,
            };
        }
        let tag = match target {
            VariantRef::Option => {
                if variant == "Some" || variant == "some" {
                    1
                } else {
                    0
                }
            }
            VariantRef::Result => {
                if variant == "Ok" || variant == "ok" {
                    0
                } else {
                    1
                }
            }
            VariantRef::Enum { module, name } => self
                .find_enum(*module, name)
                .and_then(|decl| decl.variants.iter().position(|v| v.name == variant))
                .unwrap_or(0),
        };
        if self.abi_mode && self.abi_prelude_enum_ctype(&ty).is_some() {
            return Frag {
                prelude,
                code: format!("(({name}){tag})"),
            };
        }
        let option_unit =
            matches!(&ty, Ty::Option(inner) if matches!(self.resolve(inner), Ty::Unit));
        let result_unit_ok =
            matches!(&ty, Ty::Result(ok, _) if matches!(self.resolve(ok), Ty::Unit));
        let result_unit_err =
            matches!(&ty, Ty::Result(_, err) if matches!(self.resolve(err), Ty::Unit));
        let omit_payload = match target {
            VariantRef::Option => tag == 1 && option_unit,
            VariantRef::Result => (tag == 0 && result_unit_ok) || (tag == 1 && result_unit_err),
            VariantRef::Enum { .. } => false,
        };
        if omit_payload {
            if let Some(code) = rendered.first() {
                if !code.is_empty() {
                    prelude.push(format!("(void)({code});"));
                }
            }
        }
        let body = match target {
            VariantRef::Option => {
                if tag == 1 && !option_unit {
                    format!(
                        " .value = {}",
                        rendered.first().cloned().unwrap_or_default()
                    )
                } else {
                    String::new()
                }
            }
            VariantRef::Result => {
                if tag == 0 && !result_unit_ok {
                    format!(" .ok = {}", rendered.first().cloned().unwrap_or_default())
                } else if tag == 1 && !result_unit_err {
                    format!(" .err = {}", rendered.first().cloned().unwrap_or_default())
                } else {
                    String::new()
                }
            }
            VariantRef::Enum { module, name } => {
                let decl = self.find_enum(*module, name).cloned();
                let payload_len = decl
                    .as_ref()
                    .and_then(|d| d.variants.iter().find(|v| v.name == variant))
                    .map(|v| v.payload.len())
                    .unwrap_or(0);
                if payload_len == 1 {
                    format!(
                        " .u.{} = {}",
                        c_ident(variant),
                        rendered.first().cloned().unwrap_or_default()
                    )
                } else if payload_len > 1 {
                    let fields: Vec<String> = rendered
                        .iter()
                        .enumerate()
                        .map(|(index, code)| format!(".value{index} = {code}"))
                        .collect();
                    format!(" .u.{} = {{ {} }}", c_ident(variant), fields.join(", "))
                } else {
                    String::new()
                }
            }
        };
        Frag {
            prelude,
            code: format!("({name}){{ .tag = {tag},{body} }}"),
        }
    }

    fn match_expr(&mut self, scrutinee: &IrExpr, arms: &[IrArm], ty: &Ty, level: usize) -> Frag {
        let ty = self.resolve(ty);
        let scrut_ty = self.expr_ty(scrutinee);
        let frag = self.expr(scrutinee, level);
        let mut prelude = frag.prelude;
        let scrut = self.temp("match");
        prelude.push(format!(
            "{} {scrut} = {};",
            self.type_ref(&scrut_ty),
            frag.code
        ));
        let unit = matches!(ty, Ty::Unit);
        let result = self.temp("res");
        if !unit {
            prelude.push(format!(
                "{} {result} = ({} ){{0}};",
                self.type_ref(&ty),
                self.type_ref(&ty)
            ));
        }
        if !arms.is_empty()
            && arms
                .iter()
                .all(|arm| arm.guard.is_none() && arm.pattern.is_simple_arm())
        {
            let body_tail = if unit {
                Tail::Plain
            } else {
                Tail::Assign(result.clone())
            };
            let mut opened_if = false;
            for (index, arm) in arms.iter().enumerate() {
                let last = index + 1 == arms.len();
                let save_exprs = self.var_exprs.clone();
                let save_types = self.var_types.clone();
                let mut binds = Vec::new();
                let mut conds = Vec::new();
                let mut pattern_prelude = Vec::new();
                self.pattern_bind(
                    &arm.pattern,
                    &scrut,
                    &scrut_ty,
                    &mut binds,
                    &mut conds,
                    &mut pattern_prelude,
                );
                prelude.extend(pattern_prelude);
                let irrefutable =
                    matches!(arm.pattern, IrPattern::Binding { .. } | IrPattern::Wildcard);
                let final_branch = irrefutable || last;
                if final_branch {
                    if opened_if {
                        prelude.push("} else {".to_string());
                    } else {
                        prelude.push("{".to_string());
                    }
                } else {
                    let cond = conds.join(" && ");
                    if opened_if {
                        prelude.push(format!("}} else if ({cond}) {{"));
                    } else {
                        prelude.push(format!("if ({cond}) {{"));
                        opened_if = true;
                    }
                }
                for bind in &binds {
                    prelude.push(format!("    {bind}"));
                }
                let body_lines = self.block_lines(&arm.body, 0, body_tail.clone());
                for line in body_lines {
                    prelude.push(format!("    {line}"));
                }
                self.var_exprs = save_exprs;
                self.var_types = save_types;
                if final_branch {
                    prelude.push("}".to_string());
                    break;
                }
            }
            return Frag {
                prelude,
                code: if unit { String::new() } else { result },
            };
        }
        let matched = self.temp("matched");
        prelude.push(format!("bool {matched} = false;"));
        let mut out = 0usize;
        for arm in arms {
            let save_exprs = self.var_exprs.clone();
            let save_types = self.var_types.clone();
            let mut binds = Vec::new();
            let mut conds = Vec::new();
            let mut pattern_prelude = Vec::new();
            self.pattern_bind(
                &arm.pattern,
                &scrut,
                &scrut_ty,
                &mut binds,
                &mut conds,
                &mut pattern_prelude,
            );
            prelude.extend(pattern_prelude);
            let cond = if conds.is_empty() {
                "true".to_string()
            } else {
                conds.join(" && ")
            };
            prelude.push(format!("if (!{matched} && ({cond})) {{"));
            for bind in &binds {
                prelude.push(format!("    {bind}"));
            }
            let inner_pad = "    ".to_string();
            let mut guard_ok = true;
            if let Some(guard) = &arm.guard {
                let g = self.expr(guard, level);
                for line in g.prelude {
                    prelude.push(format!("{inner_pad}{line}"));
                }
                prelude.push(format!("{inner_pad}if ({}) {{", g.code));
                guard_ok = false;
            }
            let body_level = if guard_ok { 1 } else { 2 };
            let body_tail = if unit {
                Tail::Plain
            } else {
                Tail::Assign(result.clone())
            };
            let body_lines = self.block_lines(&arm.body, body_level, body_tail);
            for line in body_lines {
                if guard_ok {
                    prelude.push(format!("    {line}"));
                } else {
                    prelude.push(format!("        {line}"));
                }
            }
            prelude.push(format!(
                "{}{matched} = true;",
                if guard_ok { "    " } else { "        " }
            ));
            if !guard_ok {
                prelude.push("    }".to_string());
            }
            prelude.push("}".to_string());
            self.var_exprs = save_exprs;
            self.var_types = save_types;
            out += 1;
        }
        let _ = out;
        Frag {
            prelude,
            code: if unit { String::new() } else { result },
        }
    }

    fn pattern_bind(
        &mut self,
        pattern: &IrPattern,
        value: &str,
        ty: &Ty,
        binds: &mut Vec<String>,
        conds: &mut Vec<String>,
        preludes: &mut Vec<String>,
    ) {
        let ty = self.resolve(ty);
        match pattern {
            IrPattern::Wildcard => {}
            IrPattern::Literal {
                value: lit,
                ty: lit_ty,
            } => {
                let resolved = self.resolve(lit_ty);
                if !matches!(resolved, Ty::Fixed(_) | Ty::Bool | Ty::Bytes) {
                    let _ = self.meta_name(&resolved, MetaKind::Eq);
                }
                let lit_frag = self.expr(lit, 0);
                preludes.extend(lit_frag.prelude);
                let cond = self.binary(BinOp::Eq, value, &lit_frag.code, &resolved);
                conds.push(cond);
            }
            IrPattern::Binding { name, ty } => {
                let ty = self.resolve(ty);
                if self.is_unit_ty(&ty) {
                    self.var_exprs
                        .insert(name.clone(), "(uint8_t)0".to_string());
                    self.var_types.insert(name.clone(), Ty::Unit);
                    return;
                }
                let bound = self.declare_local(name);
                binds.push(format!("{} {} = {};", self.type_ref(&ty), bound, value));
                binds.push(format!("(void){bound};"));
                self.var_exprs.insert(name.clone(), bound);
                self.var_types.insert(name.clone(), ty);
            }
            IrPattern::Struct { ty, fields } => {
                let structural = self.resolve(ty);
                for (name, field_ty, pattern) in fields {
                    let field_expr = format!("{value}.{}", field(name));
                    self.pattern_bind(pattern, &field_expr, field_ty, binds, conds, preludes);
                    let _ = &structural;
                }
            }
            IrPattern::Variant { variant, args, .. } => {
                if self.nullable_fnptr(&ty) {
                    let (tag, payload) = self.variant_info(&ty, variant);
                    conds.push(if tag == 1 {
                        format!("{value} != NULL")
                    } else {
                        format!("{value} == NULL")
                    });
                    if tag == 1 {
                        for (index, pattern) in args.iter().enumerate() {
                            let payload_ty = payload.get(index).cloned().unwrap_or(Ty::Error);
                            self.pattern_bind(pattern, value, &payload_ty, binds, conds, preludes);
                        }
                    }
                    return;
                }
                if self.abi_mode && self.abi_prelude_enum_ctype(&ty).is_some() {
                    let (tag, _) = self.variant_info(&ty, variant);
                    conds.push(format!("{value} == {tag}"));
                    return;
                }
                let (tag, payload) = self.variant_info(&ty, variant);
                conds.push(format!("{value}.tag == {tag}"));
                let member = match &ty {
                    Ty::Option(_) => "value".to_string(),
                    Ty::Result(..) => {
                        if tag == 0 {
                            "ok".to_string()
                        } else {
                            "err".to_string()
                        }
                    }
                    _ => c_ident(variant),
                };
                for (index, pattern) in args.iter().enumerate() {
                    let payload_ty = payload
                        .get(index)
                        .cloned()
                        .unwrap_or_else(|| pattern_ty(pattern));
                    if self.is_unit_ty(&payload_ty) {
                        if let IrPattern::Binding { name, .. } = pattern {
                            self.var_exprs
                                .insert(name.clone(), "(uint8_t)0".to_string());
                            self.var_types.insert(name.clone(), Ty::Unit);
                        }
                        continue;
                    }
                    let accessor = if matches!(ty, Ty::Option(_) | Ty::Result(_, _)) {
                        format!("{value}.{member}")
                    } else if payload.len() <= 1 {
                        format!("{value}.u.{member}")
                    } else {
                        format!("{value}.u.{member}.value{index}")
                    };
                    self.pattern_bind(pattern, &accessor, &payload_ty, binds, conds, preludes);
                }
            }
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
            Ty::Named(name, _) => {
                if let Some(decl) = self.find_enum(name.module, &name.name) {
                    if let Some(index) = decl.variants.iter().position(|v| v.name == variant) {
                        let args = match ty {
                            Ty::Named(_, args) => args.clone(),
                            _ => Vec::new(),
                        };
                        let subst: HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        let payload = decl.variants[index]
                            .payload
                            .iter()
                            .map(|p| substitute(p, &subst))
                            .collect();
                        return (index, payload);
                    }
                }
                (0, Vec::new())
            }
            _ => (0, Vec::new()),
        }
    }

    /* --- control flow --------------------------------------------------- */

    fn if_expr(
        &mut self,
        cond: &IrExpr,
        then_block: &IrBlock,
        else_branch: Option<&IrElse>,
        ty: &Ty,
        level: usize,
    ) -> Frag {
        let ty = self.resolve(ty);
        let unit = matches!(ty, Ty::Unit);
        let cond_frag = self.expr(cond, level);
        let mut prelude = cond_frag.prelude;
        let result = self.temp("if");
        if !unit {
            prelude.push(format!(
                "{} {result} = ({} ){{0}};",
                self.type_ref(&ty),
                self.type_ref(&ty)
            ));
        }
        let tail = if unit {
            Tail::Plain
        } else {
            Tail::Assign(result.clone())
        };
        prelude.push(format!("if ({}) {{", cond_frag.code));
        let saved_types = self.var_types.clone();
        let saved_exprs = self.var_exprs.clone();
        prelude.extend(self.block_lines(then_block, 1, tail.clone()));
        self.var_types = saved_types;
        self.var_exprs = saved_exprs;
        prelude.push("}".to_string());
        if let Some(branch) = else_branch {
            prelude.push("else {".to_string());
            let saved_types = self.var_types.clone();
            let saved_exprs = self.var_exprs.clone();
            match branch {
                IrElse::Block(block) => {
                    prelude.extend(self.block_lines(block, 1, tail.clone()));
                }
                IrElse::If(inner) => {
                    let frag = self.expr(inner, level);
                    prelude.extend(frag.prelude.into_iter().map(|line| format!("    {line}")));
                    if unit {
                        if !frag.code.is_empty() {
                            prelude.push(format!("    (void)({});", frag.code));
                        }
                    } else {
                        prelude.push(format!("    {result} = {};", frag.code));
                    }
                }
            }
            self.var_types = saved_types;
            self.var_exprs = saved_exprs;
            prelude.push("}".to_string());
        }
        Frag {
            prelude,
            code: if unit { String::new() } else { result },
        }
    }

    fn try_expr(&mut self, value: &IrExpr, source_ty: &Ty, ty: &Ty, level: usize) -> Frag {
        let source_ty = self.resolve(source_ty);
        let ty = self.resolve(ty);
        let frag = self.expr(value, level);
        let mut prelude = frag.prelude;
        let src = self.temp("try");
        prelude.push(format!(
            "{} {src} = {};",
            self.type_ref(&source_ty),
            frag.code
        ));
        let ret = self.resolve(&self.current_ret.clone());
        match &source_ty {
            Ty::Option(_) if self.nullable_fnptr(&source_ty) => {
                let ret = self.resolve(&ret);
                let none = if self.nullable_fnptr(&ret) {
                    "NULL".to_string()
                } else {
                    format!("({}){{ .tag = 0 }}", self.type_ref(&ret))
                };
                prelude.push(format!("if ({src} == NULL) return {none};"));
                Frag { prelude, code: src }
            }
            Ty::Option(inner) => {
                let ret_name = self.type_ref(&ret);
                let none = if self.nullable_fnptr(&ret) {
                    "NULL".to_string()
                } else {
                    format!("({ret_name}){{ .tag = 0 }}")
                };
                prelude.push(format!("if ({src}.tag == 0) return {none};"));
                let inner_unit = self.is_unit_ty(inner);
                Frag {
                    prelude,
                    code: if inner_unit {
                        "(void)0".to_string()
                    } else {
                        format!("{src}.value")
                    },
                }
            }
            Ty::Result(ok, err) => {
                let ret_name = self.type_ref(&ret);
                let ok_unit = self.is_unit_ty(ok);
                let err_unit = self.is_unit_ty(err)
                    || matches!(self.resolve(&ret), Ty::Result(_, ret_err) if self.is_unit_ty(&ret_err));
                if err_unit {
                    prelude.push(format!(
                        "if ({src}.tag == 1) return ({ret_name}){{ .tag = 1 }};"
                    ));
                } else {
                    prelude.push(format!(
                        "if ({src}.tag == 1) return ({ret_name}){{ .tag = 1, .err = {src}.err }};"
                    ));
                }
                Frag {
                    prelude,
                    code: if ok_unit {
                        "(void)0".to_string()
                    } else {
                        format!("{src}.ok")
                    },
                }
            }
            _ => Frag {
                prelude,
                code: format!("(void){src}"),
            },
        }
        .with_ty(ty)
    }

    /* --- functions and closures ---------------------------------------- */

    fn fn_ref(&mut self, module: ModuleId, name: &str, ty: &Ty) -> Frag {
        let Some(function) = self.find_fn(module, name).cloned() else {
            return Frag::plain("0");
        };
        let symbol = self.function_symbol(module, &function);
        if matches!(ty, Ty::FnPtr(_, _)) {
            // A top-level `api` function already has the C signature the
            // contract promises; its address is the value.
            let _ = self.type_ref(ty);
            return Frag::plain(symbol);
        }
        let closure_ty = Ty::Fn(
            function
                .params
                .iter()
                .map(|p| self.resolve(&p.ty))
                .collect(),
            Box::new(self.resolve(&function.ret)),
        );
        let closure_name = self.type_ref(&closure_ty);
        let mut params = String::from("void *env");
        let mut args = Vec::new();
        for param in &function.params {
            let ty = self.type_ref(&param.ty);
            params.push_str(&format!(", {ty} {}", local(&param.name)));
            args.push(local(&param.name));
        }
        let adaptor = self.helper_symbol("Ref", self.lambdas);
        self.lambdas += 1;
        let ret = self.ret_type(&function.ret);
        let body = if matches!(self.resolve(&function.ret), Ty::Unit) {
            format!("{symbol}({});", args.join(", "))
        } else {
            format!("return {symbol}({});", args.join(", "))
        };
        let def = format!("static {ret} {adaptor}({params}) {{ (void)env; {body} }}\n");
        self.aux_protos
            .push(format!("static {ret} {adaptor}({params});"));
        self.aux_defs.push(def);
        Frag::plain(format!(
            "({closure_name}){{ .env = NULL, .fn = {adaptor} }}"
        ))
    }

    fn call_value(&mut self, callee: &IrExpr, args: &[IrExpr], ty: &Ty, level: usize) -> Frag {
        let callee_ty = self.resolve(&self.expr_ty(callee));
        let callee_name = self.type_ref(&callee_ty);
        let cf = self.expr(callee, level);
        let mut prelude = cf.prelude;
        let f = self.temp("f");
        prelude.push(format!("{callee_name} {f} = {};", cf.code));
        let mut rendered = Vec::new();
        for arg in args {
            let frag = self.expr(arg, level);
            prelude.extend(frag.prelude);
            rendered.push(frag.code);
        }
        let call = if matches!(callee_ty, Ty::FnPtr(_, _)) {
            format!("{f}({})", rendered.join(", "))
        } else {
            format!(
                "{f}.fn({f}.env{})",
                if rendered.is_empty() {
                    String::new()
                } else {
                    format!(", {}", rendered.join(", "))
                }
            )
        };
        if matches!(self.resolve(ty), Ty::Unit) {
            prelude.push(format!("{call};"));
            return Frag {
                prelude,
                code: "(uint8_t)0".to_string(),
            };
        }
        Frag {
            prelude,
            code: call,
        }
    }

    /// Wrap a thin contract function pointer into the fat closure the C
    /// backend uses internally. The adaptor receives the pointer as `env`
    /// (the closure representation is `{env, fn}`) and calls it with the
    /// ordinary arguments.
    fn wrap_fnptr(&mut self, value: &IrExpr, ty: &Ty, level: usize) -> Frag {
        let thin_ty = self.resolve(&self.expr_ty(value));
        let thin_name = self.type_ref(&thin_ty);
        let closure_name = self.type_ref(ty);
        let Ty::Fn(params, ret) = ty else {
            return self.expr(value, level);
        };
        let mut signature = String::from("void *env");
        let mut args = Vec::new();
        for (index, param) in params.iter().enumerate() {
            let param_ty = self.type_ref(param);
            signature.push_str(&format!(", {param_ty} arg{index}"));
            args.push(format!("arg{index}"));
        }
        let ret_ty = self.ret_type(ret);
        let adaptor = self.helper_symbol("Wrap", self.lambdas);
        self.lambdas += 1;
        let call = format!("(({thin_name})env)({})", args.join(", "));
        let body = if matches!(ret.as_ref(), Ty::Unit) {
            format!("{call};")
        } else {
            format!("return {call};")
        };
        self.aux_protos
            .push(format!("static {ret_ty} {adaptor}({signature});"));
        self.aux_defs.push(format!(
            "static {ret_ty} {adaptor}({signature}) {{ {body} }}\n"
        ));
        let cf = self.expr(value, level);
        let mut prelude = cf.prelude;
        let v = self.temp("fp");
        prelude.push(format!("{thin_name} {v} = {};", cf.code));
        let wrap = self.temp("wrap");
        prelude.push(format!(
            "{closure_name} {wrap} = {{ .env = (void *){v}, .fn = {adaptor} }};"
        ));
        Frag {
            prelude,
            code: wrap,
        }
    }

    fn lambda(&mut self, params: &[IrParam], ret: &Ty, body: &IrLambdaBody, level: usize) -> Frag {
        let params: Vec<(String, Ty)> = params
            .iter()
            .map(|p| (p.name.clone(), self.resolve(&p.ty)))
            .collect();
        let ret = self.resolve(ret);
        let closure_ty = Ty::Fn(
            params.iter().map(|(_, ty)| ty.clone()).collect(),
            Box::new(ret.clone()),
        );
        let closure_name = self.type_ref(&closure_ty);
        let id = self.lambdas;
        self.lambdas += 1;
        let fn_name = self.helper_symbol("Lam", id);
        let env_name = self.helper_symbol("Env", id);
        let mut bound: HashSet<String> = params.iter().map(|(name, _)| name.clone()).collect();
        let mut free = BTreeSet::new();
        match body {
            IrLambdaBody::Expr(expr) => collect_free(expr, &mut bound, &mut free),
            IrLambdaBody::Block(block) => collect_free_block(block, &mut bound, &mut free),
        }
        let captures: Vec<String> = free
            .into_iter()
            .filter(|name| self.var_exprs.contains_key(name))
            .collect();
        let mut env_fields = String::new();
        for name in &captures {
            let ty = self.var_types.get(name).cloned().unwrap_or(Ty::Error);
            env_fields.push_str(&format!("    {} {};\n", self.type_ref(&ty), local(name)));
        }
        if !captures.is_empty() {
            self.aux_defs
                .push(format!("struct {env_name} {{\n{env_fields}}};\n"));
        }
        let saved_exprs = std::mem::take(&mut self.var_exprs);
        let saved_types = std::mem::take(&mut self.var_types);
        for (name, ty) in &params {
            let expr = if self.is_unit_ty(ty) {
                "(uint8_t)0".to_string()
            } else {
                local(name)
            };
            self.var_exprs.insert(name.clone(), expr);
            self.var_types.insert(name.clone(), ty.clone());
        }
        for name in &captures {
            let ty = saved_types.get(name).cloned().unwrap_or(Ty::Error);
            self.var_types.insert(name.clone(), ty);
            self.var_exprs.insert(
                name.clone(),
                format!("((struct {env_name} *)env)->{}", local(name)),
            );
        }
        let saved_ret = self.current_ret.clone();
        self.current_ret = ret.clone();
        let mut out = format!("static {} {fn_name}(void *env", self.ret_type(&ret));
        for (name, ty) in &params {
            let c_ty = if self.is_unit_ty(ty) {
                "uint8_t".to_string()
            } else {
                self.type_ref(ty)
            };
            out.push_str(&format!(", {c_ty} {}", local(name)));
        }
        out.push_str(") {\n    (void)env;\n");
        for (name, ty) in &params {
            let _ = ty;
            out.push_str(&format!("    (void){};\n", local(name)));
        }
        match body {
            IrLambdaBody::Expr(expr) => {
                let frag = self.expr(expr, 0);
                for line in frag.prelude {
                    out.push_str(&format!("    {line}\n"));
                }
                if self.is_unit_ty(&ret) || is_void_expr(expr) {
                    if !frag.code.is_empty() {
                        out.push_str(&format!("    (void)({});\n", frag.code));
                    }
                    out.push_str("    return;\n");
                } else {
                    out.push_str(&format!("    return {};\n", frag.code));
                }
            }
            IrLambdaBody::Block(block) => {
                for line in self.block_lines(block, 1, Tail::Return) {
                    out.push_str(&line);
                    out.push('\n');
                }
            }
        }
        out.push_str("}\n\n");
        self.var_exprs = saved_exprs;
        self.var_types = saved_types;
        self.current_ret = saved_ret;
        self.lambda_defs.push(out.clone());
        self.body.push_str(&out);
        let mut prelude = Vec::new();
        let env_init = if !captures.is_empty() {
            let env = self.temp("env");
            prelude.push(format!(
                "struct {env_name} *{env} = lt_alloc_zeroed(sizeof(struct {env_name}));"
            ));
            for name in &captures {
                let value = self
                    .var_exprs
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| local(name));
                prelude.push(format!("{env}->{} = {value};", local(name)));
            }
            env
        } else {
            "NULL".to_string()
        };
        let _ = level;
        Frag {
            prelude,
            code: format!("({closure_name}){{ .env = {env_init}, .fn = {fn_name} }}"),
        }
    }

    /* --- builtins ------------------------------------------------------- */

    fn checked_result(
        &mut self,
        mut prelude: Vec<String>,
        call_template: &str,
        result_ty: &Ty,
    ) -> Frag {
        let result_ty = self.resolve(result_ty);
        let (ok_ty, err_ty) = match &result_ty {
            Ty::Result(ok, err) => ((**ok).clone(), (**err).clone()),
            _ => (Ty::Error, Ty::Error),
        };
        let result_c = self.type_ref(&result_ty);
        let ok_c = self.type_ref(&ok_ty);
        let err_c = self.type_ref(&err_ty);
        let out = self.temp("num_out");
        let err = self.temp("num_err");
        let ok = self.temp("num_ok");
        let res = self.temp("num_res");
        let ok_unit = self.is_unit_ty(&ok_ty);
        let err_unit = self.is_unit_ty(&err_ty);
        if !ok_unit {
            prelude.push(format!("{ok_c} {out} = {{0}};"));
        }
        prelude.push(format!("lt_num_error {err} = LT_NUM_OVERFLOW;"));
        let call = call_template
            .replace("__OUT__", &out)
            .replace("__ERR__", &err);
        prelude.push(format!("bool {ok} = {call};"));
        let ok_field = if ok_unit {
            String::new()
        } else {
            format!(", .ok = {out}")
        };
        let err_field = if err_unit {
            String::new()
        } else {
            let err_init = if self.abi_prelude_enum_ctype(&err_ty).is_some() {
                err.clone()
            } else {
                format!("({err_c}){{ .tag = (uint8_t){err} }}")
            };
            format!(", .err = {err_init}")
        };
        prelude.push(format!(
            "{result_c} {res} = {ok} ? ({result_c}){{ .tag = 0{ok_field} }} : ({result_c}){{ .tag = 1{err_field} }};"
        ));
        Frag { prelude, code: res }
    }

    fn checked_option(
        &mut self,
        mut prelude: Vec<String>,
        call_template: &str,
        result_ty: &Ty,
    ) -> Frag {
        let result_ty = self.resolve(result_ty);
        let inner = match &result_ty {
            Ty::Option(inner) => (**inner).clone(),
            _ => Ty::Error,
        };
        let option = self.type_ref(&result_ty);
        let inner_c = self.type_ref(&inner);
        let inner_unit = self.is_unit_ty(&inner);
        let out = self.temp("opt_out");
        let res = self.temp("opt_res");
        if !inner_unit {
            prelude.push(format!("{inner_c} {out} = {{0}};"));
        }
        let call = call_template.replace("__OUT__", &out);
        let some_field = if inner_unit {
            String::new()
        } else {
            format!(", .value = {out}")
        };
        prelude.push(format!(
            "{option} {res} = {call} ? ({option}){{ .tag = 1{some_field} }} : ({option}){{ .tag = 0 }};"
        ));
        Frag { prelude, code: res }
    }

    fn checked_decimal_fixed(
        &mut self,
        mut prelude: Vec<String>,
        result_ty: &Ty,
        build: impl FnOnce(&str, &str) -> String,
    ) -> Frag {
        let result_ty = self.resolve(result_ty);
        let (ok_ty, err_ty) = match &result_ty {
            Ty::Result(ok, err) => ((**ok).clone(), (**err).clone()),
            _ => (Ty::Error, Ty::Error),
        };
        let width = match ok_ty {
            Ty::DecimalFixed { width, .. } => width,
            _ => DecimalWidth::I128,
        };
        let result_c = self.type_ref(&result_ty);
        let ok_c = self.type_ref(&ok_ty);
        let err_c = self.type_ref(&err_ty);
        let out = self.temp("fxout");
        let err = self.temp("fxerr");
        let ok = self.temp("fxok");
        let ok_val = self.temp("fxval");
        let res = self.temp("fxres");
        prelude.push(format!("lt_i128 {out} = {{0, 0}};"));
        prelude.push(format!("lt_num_error {err} = LT_NUM_OVERFLOW;"));
        let call = build(&format!("&{out}"), &format!("&{err}"));
        prelude.push(format!("bool {ok} = {call};"));
        let ok_unit = self.is_unit_ty(&ok_ty);
        let err_unit = self.is_unit_ty(&err_ty);
        let coef = match width {
            DecimalWidth::I64 => format!("(int64_t){out}.lo"),
            DecimalWidth::I128 => out.to_string(),
        };
        if !ok_unit {
            prelude.push(format!("{ok_c} {ok_val} = {{ .coef = {coef} }};"));
        }
        let ok_field = if ok_unit {
            String::new()
        } else {
            format!(", .ok = {ok_val}")
        };
        let err_field = if err_unit {
            String::new()
        } else {
            let err_init = if self.abi_prelude_enum_ctype(&err_ty).is_some() {
                err.clone()
            } else {
                format!("({err_c}){{ .tag = (uint8_t){err} }}")
            };
            format!(", .err = {err_init}")
        };
        prelude.push(format!(
            "{result_c} {res} = {ok} ? ({result_c}){{ .tag = 0{ok_field} }} : ({result_c}){{ .tag = 1{err_field} }};"
        ));
        Frag { prelude, code: res }
    }

    fn checked_decimal_fixed_option(
        &mut self,
        mut prelude: Vec<String>,
        result_ty: &Ty,
        build: impl FnOnce(&str) -> String,
    ) -> Frag {
        let result_ty = self.resolve(result_ty);
        let inner = match &result_ty {
            Ty::Option(inner) => (**inner).clone(),
            _ => Ty::Error,
        };
        let width = match &inner {
            Ty::DecimalFixed { width, .. } => *width,
            _ => DecimalWidth::I128,
        };
        let option_c = self.type_ref(&result_ty);
        let inner_c = self.type_ref(&inner);
        let inner_unit = self.is_unit_ty(&inner);
        let out = self.temp("fxopt_out");
        let ok = self.temp("fxopt_ok");
        let val = self.temp("fxopt_val");
        let res = self.temp("fxopt_res");
        prelude.push(format!("lt_i128 {out} = {{0, 0}};"));
        let call = build(&format!("&{out}"));
        prelude.push(format!("bool {ok} = {call};"));
        let coef = match width {
            DecimalWidth::I64 => format!("(int64_t){out}.lo"),
            DecimalWidth::I128 => out.to_string(),
        };
        let some_field = if inner_unit {
            String::new()
        } else {
            prelude.push(format!("{inner_c} {val} = {{ .coef = {coef} }};"));
            format!(", .value = {val}")
        };
        prelude.push(format!(
            "{option_c} {res} = {ok} ? ({option_c}){{ .tag = 1{some_field} }} : ({option_c}){{ .tag = 0 }};"
        ));
        Frag { prelude, code: res }
    }

    fn builtin(
        &mut self,
        kind: Builtin,
        receiver: &IrExpr,
        recv_ty: &Ty,
        args: &[IrExpr],
        ty: &Ty,
        level: usize,
    ) -> Frag {
        let recv = self.expr(receiver, level);
        let mut prelude = recv.prelude;
        let recv_ty = self.resolve(recv_ty);
        let rendered: Vec<String> = args
            .iter()
            .map(|arg| {
                let frag = self.expr(arg, level);
                prelude.extend(frag.prelude);
                frag.code
            })
            .collect();
        let result_ty = self.resolve(ty);
        match kind {
            Builtin::FixedAdd(k) => self.checked_result(
                prelude,
                &format!(
                    "lt_fixed_{}_add({}, {}, &__OUT__, &__ERR__)",
                    crate::c_fixed_name(k),
                    recv.code,
                    rendered.first().cloned().unwrap_or_default()
                ),
                &result_ty,
            ),
            Builtin::FixedSub(k) => self.checked_result(
                prelude,
                &format!(
                    "lt_fixed_{}_sub({}, {}, &__OUT__, &__ERR__)",
                    crate::c_fixed_name(k),
                    recv.code,
                    rendered.first().cloned().unwrap_or_default()
                ),
                &result_ty,
            ),
            Builtin::FixedMul(k) => self.checked_result(
                prelude,
                &format!(
                    "lt_fixed_{}_mul({}, {}, &__OUT__, &__ERR__)",
                    crate::c_fixed_name(k),
                    recv.code,
                    rendered.first().cloned().unwrap_or_default()
                ),
                &result_ty,
            ),
            Builtin::FixedDiv(k) => self.checked_result(
                prelude,
                &format!(
                    "lt_fixed_{}_div({}, {}, &__OUT__, &__ERR__)",
                    crate::c_fixed_name(k),
                    recv.code,
                    rendered.first().cloned().unwrap_or_default()
                ),
                &result_ty,
            ),
            Builtin::FixedRem(k) => self.checked_result(
                prelude,
                &format!(
                    "lt_fixed_{}_rem({}, {}, &__OUT__, &__ERR__)",
                    crate::c_fixed_name(k),
                    recv.code,
                    rendered.first().cloned().unwrap_or_default()
                ),
                &result_ty,
            ),
            Builtin::FixedNeg(k) => self.checked_result(
                prelude,
                &format!(
                    "lt_fixed_{}_neg({}, &__OUT__, &__ERR__)",
                    crate::c_fixed_name(k),
                    recv.code
                ),
                &result_ty,
            ),
            Builtin::FixedAbs(k) => self.checked_result(
                prelude,
                &format!(
                    "lt_fixed_{}_abs({}, &__OUT__, &__ERR__)",
                    crate::c_fixed_name(k),
                    recv.code
                ),
                &result_ty,
            ),
            Builtin::FixedBitAnd(k) => Frag {
                prelude,
                code: format!(
                    "lt_fixed_{}_and({}, {})",
                    crate::c_fixed_name(k),
                    recv.code,
                    rendered.first().cloned().unwrap_or_default()
                ),
            },
            Builtin::FixedBitOr(k) => Frag {
                prelude,
                code: format!(
                    "lt_fixed_{}_or({}, {})",
                    crate::c_fixed_name(k),
                    recv.code,
                    rendered.first().cloned().unwrap_or_default()
                ),
            },
            Builtin::FixedBitXor(k) => Frag {
                prelude,
                code: format!(
                    "lt_fixed_{}_xor({}, {})",
                    crate::c_fixed_name(k),
                    recv.code,
                    rendered.first().cloned().unwrap_or_default()
                ),
            },
            Builtin::FixedBitNot(k) => Frag {
                prelude,
                code: format!("lt_fixed_{}_not({})", crate::c_fixed_name(k), recv.code),
            },
            Builtin::FixedShl(k) => Frag {
                prelude,
                code: format!(
                    "lt_fixed_{}_shl({}, (uint64_t)({}))",
                    crate::c_fixed_name(k),
                    recv.code,
                    rendered.first().cloned().unwrap_or_default()
                ),
            },
            Builtin::FixedShr(k) => Frag {
                prelude,
                code: format!(
                    "lt_fixed_{}_shr({}, (uint64_t)({}))",
                    crate::c_fixed_name(k),
                    recv.code,
                    rendered.first().cloned().unwrap_or_default()
                ),
            },
            Builtin::FixedTo { from, to } => Frag {
                prelude,
                code: c_fixed_to_expr(&recv.code, from, to),
            },
            Builtin::FixedTryTo { from, to } => {
                self.fixed_try_to(prelude, &recv.code, from, to, &result_ty)
            }
            Builtin::BytesGetEndian {
                bits,
                signed,
                little,
            } => self.fixed_endian_get(
                prelude,
                &recv.code,
                &rendered.first().cloned().unwrap_or_default(),
                bits,
                signed,
                little,
                &result_ty,
            ),
            Builtin::BytesPutEndian {
                bits,
                signed,
                little,
            } => self.fixed_endian_put(
                prelude, &recv.code, &rendered, bits, signed, little, &result_ty,
            ),
            Builtin::BytesFromStr | Builtin::BytesToStr => {
                unreachable!("legacy Bytes<->Str builtin is not produced by the language surface")
            }
            Builtin::BytesLen => Frag {
                prelude,
                code: format!("lt_bytes_len({})", recv.code),
            },
            Builtin::BytesGet => {
                let option = self.type_ref(&result_ty);
                let out = self.temp("byte");
                let value = self.temp("opt");
                prelude.push(format!("int64_t {out} = 0;"));
                prelude.push(format!(
                    "{option} {value} = lt_bytes_get({}, {}, &{out}) ? ({option}){{ .tag = 1, .value = {out} }} : ({option}){{ .tag = 0 }};",
                    recv.code, rendered[0]
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::BytesSlice => {
                let value = self.temp("bytes");
                prelude.push(format!(
                    "lt_bytes {value} = lt_bytes_slice({}, {}, {});",
                    recv.code, rendered[0], rendered[1]
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::BytesConcat => {
                let value = self.temp("bytes");
                prelude.push(format!(
                    "lt_bytes {value} = lt_bytes_concat({}, {});",
                    recv.code, rendered[0]
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::TextLen => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                Frag {
                    prelude,
                    code: format!(
                        "((uint64_t)lt_{}_len({}))",
                        crate::c_text_name(kind),
                        recv.code
                    ),
                }
            }
            Builtin::TextSlice => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                let value = self.temp("text");
                prelude.push(format!(
                    "{} {value} = lt_{}_slice({}, {}, {});",
                    crate::c_text_type(kind),
                    crate::c_text_name(kind),
                    recv.code,
                    rendered[0],
                    rendered[1]
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::TextGet => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                let option = self.type_ref(&result_ty);
                let out = self.temp("unit");
                let value = self.temp("opt");
                prelude.push(format!("{} {out} = 0;", c_text_unit_type(kind)));
                prelude.push(format!(
                    "{option} {value} = lt_{}_get({}, {}, &{out}) ? ({option}){{ .tag = 1, .value = {out} }} : ({option}){{ .tag = 0 }};",
                    crate::c_text_name(kind),
                    recv.code,
                    rendered[0]
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::TextChars => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                let value = self.temp("chars");
                prelude.push(format!(
                    "lt_list {value} = lt_{}_chars({});",
                    crate::c_text_name(kind),
                    recv.code
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::TextIndex => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                let option = self.type_ref(&result_ty);
                let out = self.temp("unit");
                let value = self.temp("opt");
                prelude.push(format!("{} {out} = {{0}};", crate::c_text_type(kind)));
                prelude.push(format!(
                    "{option} {value} = lt_{}_index({}, {}, &{out}) ? ({option}){{ .tag = 1, .value = {out} }} : ({option}){{ .tag = 0 }};",
                    crate::c_text_name(kind),
                    recv.code,
                    rendered[0]
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::TextConvert { from, to } => self.checked_option(
                prelude,
                &format!(
                    "lt_{}_to_{}({}, &__OUT__)",
                    crate::c_text_name(from),
                    crate::c_text_name(to),
                    recv.code
                ),
                &result_ty,
            ),
            Builtin::TextToBytes {
                from,
                endian,
                optional,
            } => {
                let function = match (from, endian) {
                    (TextType::Ascii, _) => "lt_ascii_to_bytes".to_string(),
                    (TextType::Utf8, _) => "lt_utf8_to_bytes".to_string(),
                    (TextType::Utf16, Some(true)) => "lt_utf16_to_bytes_le".to_string(),
                    (TextType::Utf16, _) => "lt_utf16_to_bytes_be".to_string(),
                    (TextType::Utf32, Some(true)) => "lt_utf32_to_bytes_le".to_string(),
                    (TextType::Utf32, _) => "lt_utf32_to_bytes_be".to_string(),
                };
                if optional {
                    self.checked_option(
                        prelude,
                        &format!("{function}({}, &__OUT__)", recv.code),
                        &result_ty,
                    )
                } else {
                    let value = self.temp("bytes");
                    prelude.push(format!("lt_bytes {value} = {{0}};"));
                    prelude.push(format!(
                        "if (!{function}({}, &{value})) lt_panic(\"invalid text conversion\");",
                        recv.code
                    ));
                    Frag {
                        prelude,
                        code: value,
                    }
                }
            }
            Builtin::BytesToText { to, endian } => {
                let function = match (to, endian) {
                    (TextType::Ascii, _) => "lt_bytes_to_ascii".to_string(),
                    (TextType::Utf8, _) => "lt_bytes_to_utf8".to_string(),
                    (TextType::Utf16, Some(true)) => "lt_bytes_to_utf16_le".to_string(),
                    (TextType::Utf16, _) => "lt_bytes_to_utf16_be".to_string(),
                    (TextType::Utf32, Some(true)) => "lt_bytes_to_utf32_le".to_string(),
                    (TextType::Utf32, _) => "lt_bytes_to_utf32_be".to_string(),
                };
                self.checked_option(
                    prelude,
                    &format!("{function}({}, &__OUT__)", recv.code),
                    &result_ty,
                )
            }
            Builtin::LegacyStrToUtf8 | Builtin::Utf8ToLegacyStr => {
                unreachable!("legacy Str conversion is not produced by the language surface")
            }
            Builtin::StrLen => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                Frag {
                    prelude,
                    code: format!("lt_{}_len({})", crate::c_text_name(kind), recv.code),
                }
            }
            Builtin::StrByteLen => Frag {
                prelude,
                code: format!("lt_utf8_byte_len({})", recv.code),
            },
            Builtin::StrUtf16Len => Frag {
                prelude,
                code: format!("lt_utf8_utf16_len({})", recv.code),
            },
            Builtin::StrFind => self.checked_option(
                prelude,
                &format!("lt_utf8_find({}, {}, &__OUT__)", recv.code, rendered[0]),
                &result_ty,
            ),
            Builtin::StrLines => {
                let value = self.temp("lines");
                prelude.push(format!("lt_list {value} = lt_utf8_lines({});", recv.code));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::StrRepeat => {
                let value = self.temp("rep");
                prelude.push(format!(
                    "lt_utf8 {value} = lt_utf8_repeat({}, {});",
                    recv.code, rendered[0]
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::StrTrim => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                self.str1(
                    prelude,
                    &format!("lt_{}_trim", crate::c_text_name(kind)),
                    &recv.code,
                )
            }
            Builtin::StrTrimIndent => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                self.str1(
                    prelude,
                    &format!("lt_{}_trim_indent", crate::c_text_name(kind)),
                    &recv.code,
                )
            }
            Builtin::StrLower => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                self.str1(
                    prelude,
                    &format!("lt_{}_lower", crate::c_text_name(kind)),
                    &recv.code,
                )
            }
            Builtin::StrUpper => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                self.str1(
                    prelude,
                    &format!("lt_{}_upper", crate::c_text_name(kind)),
                    &recv.code,
                )
            }
            Builtin::StrSplit => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                self.str2(
                    prelude,
                    &format!("lt_{}_split", crate::c_text_name(kind)),
                    &recv.code,
                    &rendered[0],
                )
            }
            Builtin::StrStartsWith => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                self.str2bool(
                    prelude,
                    &format!("lt_{}_starts_with", crate::c_text_name(kind)),
                    &recv.code,
                    &rendered[0],
                )
            }
            Builtin::StrEndsWith => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                self.str2bool(
                    prelude,
                    &format!("lt_{}_ends_with", crate::c_text_name(kind)),
                    &recv.code,
                    &rendered[0],
                )
            }
            Builtin::StrContains => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                self.str2bool(
                    prelude,
                    &format!("lt_{}_contains", crate::c_text_name(kind)),
                    &recv.code,
                    &rendered[0],
                )
            }
            Builtin::StrReplace => {
                let value = self.temp("str");
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                prelude.push(format!(
                    "{} {value} = lt_{}_replace({}, {}, {});",
                    crate::c_text_type(kind),
                    crate::c_text_name(kind),
                    recv.code,
                    rendered[0],
                    rendered[1]
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::StrSlice => {
                let value = self.temp("str");
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                prelude.push(format!(
                    "{} {value} = lt_{}_slice({}, {}, {});",
                    crate::c_text_type(kind),
                    crate::c_text_name(kind),
                    recv.code,
                    rendered[0],
                    rendered[1]
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::StrChars => {
                let value = self.temp("chars");
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                prelude.push(format!(
                    "lt_list {value} = lt_{}_chars({});",
                    crate::c_text_name(kind),
                    recv.code
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::StrChar => {
                unreachable!("legacy Str indexing is not produced by the language surface")
            }
            Builtin::StrParseDecimal => {
                if matches!(recv_ty, Ty::Text(_)) {
                    if let Ty::Option(inner) = &result_ty {
                        if let Ty::DecimalFixed { scale, width } = inner.as_ref() {
                            let recv_code = recv.code.clone();
                            let scale = *scale;
                            let bits = width.bits();
                            return self.checked_decimal_fixed_option(
                                prelude,
                                &result_ty,
                                |out| {
                                    format!(
                                        "lt_decimal_fx_parse(({recv_code}).data, ({recv_code}).len, {scale}, {bits}, {out})"
                                    )
                                },
                            );
                        }
                    }
                }
                unreachable!("Utf8.parse_decimal always targets Option<Decimal<S, W>>")
            }
            Builtin::DecimalFromInt
            | Builtin::DecimalToInt
            | Builtin::DecimalScale
            | Builtin::DecimalAdd
            | Builtin::DecimalSub
            | Builtin::DecimalMul
            | Builtin::DecimalDiv
            | Builtin::DecimalRem
            | Builtin::DecimalNeg
            | Builtin::DecimalAbs
            | Builtin::DecimalRound
            | Builtin::DecimalAddRound
            | Builtin::DecimalSubRound
            | Builtin::DecimalMulRound
            | Builtin::DecimalDivRound => {
                unreachable!("legacy dynamic Decimal is not produced by the language surface")
            }
            Builtin::DecimalFixedFromInt { scale, width, from } => {
                let source = match (from.bits() <= 64, from.signed()) {
                    (true, true) => format!("lt_i128_from_i64((int64_t)({}))", recv.code),
                    (true, false) => format!("lt_i128_from_u64((uint64_t)({}))", recv.code),
                    (false, true) => format!("({})", recv.code),
                    (false, false) => format!(
                        "lt_i128{{ .lo = ({}).lo, .hi = ({}).hi }}",
                        recv.code, recv.code
                    ),
                };
                self.checked_decimal_fixed(prelude, &result_ty, |out, err| {
                    format!(
                        "lt_decimal_fx_from_int({source}, {}, {scale}, {}, {out}, {err})",
                        from.signed(),
                        width.bits()
                    )
                })
            }
            Builtin::DecimalFixedFromJsonNumber { scale, width } => {
                let recv_code = recv.code.clone();
                self.checked_decimal_fixed_option(prelude, &result_ty, |out| {
                    format!(
                        "lt_decimal_fx_parse(({recv_code}).data, ({recv_code}).len, {scale}, {}, {out})",
                        width.bits()
                    )
                })
            }
            Builtin::DecimalFixedAdd { scale, width } => {
                let a = fx_coef(&recv.code, width);
                let b = fx_coef(&rendered[0], width);
                self.checked_decimal_fixed(prelude, &result_ty, |out, err| {
                    format!(
                        "lt_decimal_fx_add({a}, {b}, {scale}, {}, {out}, {err})",
                        width.bits()
                    )
                })
            }
            Builtin::DecimalFixedSub { scale, width } => {
                let a = fx_coef(&recv.code, width);
                let b = fx_coef(&rendered[0], width);
                self.checked_decimal_fixed(prelude, &result_ty, |out, err| {
                    format!(
                        "lt_decimal_fx_sub({a}, {b}, {scale}, {}, {out}, {err})",
                        width.bits()
                    )
                })
            }
            Builtin::DecimalFixedMul { s1, s2, width } => {
                let a = fx_coef(&recv.code, width);
                let b = fx_coef(&rendered[0], width);
                self.checked_decimal_fixed(prelude, &result_ty, |out, err| {
                    format!(
                        "lt_decimal_fx_mul({a}, {b}, {s1}, {s2}, {}, {out}, {err})",
                        width.bits()
                    )
                })
            }
            Builtin::DecimalFixedDiv { scale, width } => {
                let a = fx_coef(&recv.code, width);
                let b = fx_coef(&rendered[0], width);
                self.checked_decimal_fixed(prelude, &result_ty, |out, err| {
                    format!(
                        "lt_decimal_fx_div({a}, {b}, {scale}, {}, {out}, {err})",
                        width.bits()
                    )
                })
            }
            Builtin::DecimalFixedRem { scale, width } => {
                let a = fx_coef(&recv.code, width);
                let b = fx_coef(&rendered[0], width);
                self.checked_decimal_fixed(prelude, &result_ty, |out, err| {
                    format!(
                        "lt_decimal_fx_rem({a}, {b}, {scale}, {}, {out}, {err})",
                        width.bits()
                    )
                })
            }
            Builtin::DecimalFixedNeg { scale, width } => {
                let a = fx_coef(&recv.code, width);
                self.checked_decimal_fixed(prelude, &result_ty, |out, err| {
                    format!(
                        "lt_decimal_fx_neg({a}, {scale}, {}, {out}, {err})",
                        width.bits()
                    )
                })
            }
            Builtin::DecimalFixedAbs { scale, width } => {
                let a = fx_coef(&recv.code, width);
                self.checked_decimal_fixed(prelude, &result_ty, |out, err| {
                    format!(
                        "lt_decimal_fx_abs({a}, {scale}, {}, {out}, {err})",
                        width.bits()
                    )
                })
            }
            Builtin::DecimalFixedRound {
                from_scale,
                from_width,
                to_scale,
                to_width,
            } => {
                let a = fx_coef(&recv.code, from_width);
                let mode = rendered.first().cloned().unwrap_or_default();
                let mode_arg = if self.abi_mode {
                    format!("({mode})")
                } else {
                    format!("(lt_rounding)(({mode}).tag)")
                };
                self.checked_decimal_fixed(prelude, &result_ty, |out, err| {
                    format!(
                        "lt_decimal_fx_round({a}, {from_scale}, {to_scale}, {}, {mode_arg}, {out}, {err})",
                        to_width.bits()
                    )
                })
            }
            Builtin::DecimalFixedAddRound {
                s1,
                s2,
                width,
                to_scale,
                to_width,
            } => {
                let a = fx_coef(&recv.code, width);
                let b = fx_coef(&rendered[0], width);
                let mode = rendered.get(1).cloned().unwrap_or_default();
                let mode_arg = if self.abi_mode {
                    format!("({mode})")
                } else {
                    format!("(lt_rounding)(({mode}).tag)")
                };
                self.checked_decimal_fixed(prelude, &result_ty, |out, err| {
                    format!(
                        "lt_decimal_fx_add_round({a}, {b}, {s1}, {s2}, {to_scale}, {}, {mode_arg}, {out}, {err})",
                        to_width.bits()
                    )
                })
            }
            Builtin::DecimalFixedSubRound {
                s1,
                s2,
                width,
                to_scale,
                to_width,
            } => {
                let a = fx_coef(&recv.code, width);
                let b = fx_coef(&rendered[0], width);
                let mode = rendered.get(1).cloned().unwrap_or_default();
                let mode_arg = if self.abi_mode {
                    format!("({mode})")
                } else {
                    format!("(lt_rounding)(({mode}).tag)")
                };
                self.checked_decimal_fixed(prelude, &result_ty, |out, err| {
                    format!(
                        "lt_decimal_fx_sub_round({a}, {b}, {s1}, {s2}, {to_scale}, {}, {mode_arg}, {out}, {err})",
                        to_width.bits()
                    )
                })
            }
            Builtin::DecimalFixedMulRound {
                s1,
                s2,
                width,
                to_scale,
                to_width,
            } => {
                let a = fx_coef(&recv.code, width);
                let b = fx_coef(&rendered[0], width);
                let mode = rendered.get(1).cloned().unwrap_or_default();
                let mode_arg = if self.abi_mode {
                    format!("({mode})")
                } else {
                    format!("(lt_rounding)(({mode}).tag)")
                };
                self.checked_decimal_fixed(prelude, &result_ty, |out, err| {
                    format!(
                        "lt_decimal_fx_mul_round({a}, {b}, {s1}, {s2}, {to_scale}, {}, {mode_arg}, {out}, {err})",
                        to_width.bits()
                    )
                })
            }
            Builtin::DecimalFixedDivRound {
                s1,
                s2,
                width,
                to_scale,
                to_width,
            } => {
                let a = fx_coef(&recv.code, width);
                let b = fx_coef(&rendered[0], width);
                let mode = rendered.get(1).cloned().unwrap_or_default();
                let mode_arg = if self.abi_mode {
                    format!("({mode})")
                } else {
                    format!("(lt_rounding)(({mode}).tag)")
                };
                self.checked_decimal_fixed(prelude, &result_ty, |out, err| {
                    format!(
                        "lt_decimal_fx_div_round({a}, {b}, {s1}, {s2}, {to_scale}, {}, {mode_arg}, {out}, {err})",
                        to_width.bits()
                    )
                })
            }
            Builtin::JsonNumber => {
                let recv_code = recv.code.clone();
                let result = self.resolve(&result_ty);
                self.checked_option(
                    prelude,
                    &format!(
                        "lt_json_number_parse(({recv_code}).data, ({recv_code}).len, &__OUT__)"
                    ),
                    &result,
                )
            }
            Builtin::IntAdd
            | Builtin::IntSub
            | Builtin::IntMul
            | Builtin::IntDiv
            | Builtin::IntRem
            | Builtin::IntNeg => {
                unreachable!("legacy Int builtin is not produced by the language surface")
            }
            Builtin::StrParseBool => {
                let option = self.type_ref(&result_ty);
                let out = self.temp("parsed");
                let value = self.temp("opt");
                prelude.push(format!("bool {out} = false;"));
                prelude.push(format!(
                    "{option} {value} = lt_utf8_parse_bool({}, &{out}) ? ({option}){{ .tag = 1, .value = {out} }} : ({option}){{ .tag = 0 }};",
                    recv.code
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::StrParseFixed(kind) => {
                let option = self.type_ref(&result_ty);
                let s_out = self.temp("parsed_s");
                let u_out = self.temp("parsed_u");
                let value = self.temp("opt");
                let ok = self.temp("parsed_ok");
                prelude.push(format!("lt_i128 {s_out} = {{0, 0}};"));
                prelude.push(format!("lt_u128 {u_out} = {{0, 0}};"));
                prelude.push(format!(
                    "bool {ok} = lt_utf8_parse_fixed({}, {}, {}, &{s_out}, &{u_out});",
                    recv.code,
                    kind.bits(),
                    if kind.signed() { "true" } else { "false" }
                ));
                let fixed_c = self.type_ref(&Ty::Fixed(kind));
                let payload = if kind.bits() > 64 {
                    if kind.signed() {
                        s_out.clone()
                    } else {
                        u_out.clone()
                    }
                } else if kind.signed() {
                    format!("({fixed_c})(int64_t){s_out}.lo")
                } else {
                    format!("({fixed_c}){u_out}.lo")
                };
                prelude.push(format!(
                    "{option} {value} = {ok} ? ({option}){{ .tag = 1, .value = {payload} }} : ({option}){{ .tag = 0 }};"
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::HexEncode => Frag {
                prelude,
                code: format!("lt_hex_encode({})", recv.code),
            },
            Builtin::HexDecode => self.checked_option(
                prelude,
                &format!("lt_hex_decode({}, &__OUT__)", recv.code),
                &result_ty,
            ),
            Builtin::Base64Encode => Frag {
                prelude,
                code: format!("lt_base64_encode({})", recv.code),
            },
            Builtin::Base64Decode => self.checked_option(
                prelude,
                &format!("lt_base64_decode({}, &__OUT__)", recv.code),
                &result_ty,
            ),
            Builtin::StrParseInt => {
                let kind = c_text_kind_of(&recv_ty).unwrap_or(TextType::Utf8);
                let option = self.type_ref(&result_ty);
                let out = self.temp("parsed");
                let value = self.temp("opt");
                prelude.push(format!("int64_t {out} = 0;"));
                prelude.push(format!(
                    "{} {value} = lt_{}_parse_int({}, &{out}) ? ({} ){{ .tag = 1, .value = {out} }} : ({} ){{ .tag = 0 }};",
                    option,
                    crate::c_text_name(kind),
                    recv.code,
                    option,
                    option
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::ListLen => {
                let src = self.container_temp(&mut prelude, &recv.code, &recv_ty, "src");
                Frag {
                    prelude,
                    code: format!("((int64_t)lt_list_len(&{src}))"),
                }
            }
            Builtin::ArrayLen => {
                let count = match &recv_ty {
                    Ty::Array(_, dims) => dims.first().copied().unwrap_or(0),
                    _ => 0,
                };
                Frag {
                    prelude,
                    code: count.to_string(),
                }
            }
            Builtin::ListGet | Builtin::ArrayGet => self.get_expr(
                kind,
                prelude,
                &recv.code,
                &recv_ty,
                &rendered[0],
                &result_ty,
            ),
            Builtin::ListPush | Builtin::ListPushMut => {
                let push = if matches!(kind, Builtin::ListPushMut) {
                    "lt_list_push_mut"
                } else {
                    "lt_list_push"
                };
                let elem_ty = match &recv_ty {
                    Ty::List(inner) => inner.as_ref().clone(),
                    _ => Ty::Error,
                };
                let elem = self.type_ref(&elem_ty);
                let value = self.temp("pushed");
                let arg = self.addr_temp(&mut prelude, &elem_ty, &rendered[0]);
                prelude.push(format!("lt_list {value} = {push}({}, &{arg});", recv.code));
                let _ = elem;
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::ListPop => {
                let elem_ty = match &recv_ty {
                    Ty::List(inner) => inner.as_ref().clone(),
                    _ => Ty::Error,
                };
                let elem = self.type_ref(&elem_ty);
                let option = self.type_ref(&result_ty);
                let value = self.temp("pop");
                let src = self.container_temp(&mut prelude, &recv.code, &recv_ty, "src");
                if self.nullable_fnptr(&result_ty) {
                    prelude.push(format!(
                        "{} {value} = lt_list_len(&{src}) > 0 ? *({elem} const *)lt_list_at(&{src}, lt_list_len(&{src}) - 1) : NULL;",
                        option
                    ));
                } else {
                    prelude.push(format!("{} {value} = ({} ){{ .tag = 0 }};", option, option));
                    prelude.push(format!(
                        "if (lt_list_len(&{src}) > 0) {{ {value}.tag = 1; {value}.value = *({elem} const *)lt_list_at(&{src}, lt_list_len(&{src}) - 1); }}"
                    ));
                }
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::ListMap | Builtin::ListFilter => {
                self.list_transform(kind, prelude, &recv.code, &recv_ty, &rendered, &result_ty)
            }
            Builtin::ListFold => {
                let src = self.temp("src");
                let index = self.temp("i");
                let acc = self.temp("acc");
                let elem_ty = match &recv_ty {
                    Ty::List(inner) => inner.as_ref().clone(),
                    _ => Ty::Error,
                };
                let elem = self.type_ref(&elem_ty);
                let acc_ty = self.type_ref(&result_ty);
                let closure_ty = Ty::Fn(
                    vec![result_ty.clone(), elem_ty.clone()],
                    Box::new(result_ty.clone()),
                );
                let closure_name = self.type_ref(&closure_ty);
                prelude.push(format!("lt_list {src} = {};", recv.code));
                prelude.push(format!("{acc_ty} {acc} = {};", rendered[0]));
                let f = self.temp("f");
                prelude.push(format!(
                    "{closure_name} {f} = ({} ){{ .env = NULL }}; /* closure */",
                    closure_name
                ));
                // The closure argument is the second rendered argument.
                if let Some(closure) = rendered.get(1) {
                    prelude.pop();
                    prelude.push(format!("{closure_name} {f} = {closure};"));
                }
                prelude.push(format!(
                    "for (size_t {index} = 0; {index} < lt_list_len(&{src}); {index}++) {{"
                ));
                prelude.push(format!(
                    "    {elem} e = *({elem} const *)lt_list_at(&{src}, {index});"
                ));
                prelude.push(format!("    {acc} = {f}.fn({f}.env, {acc}, e);"));
                prelude.push("}".to_string());
                Frag { prelude, code: acc }
            }
            Builtin::ListAny | Builtin::ListAll => {
                let src = self.temp("src");
                let index = self.temp("i");
                let out = self.temp("bool");
                let elem_ty = match &recv_ty {
                    Ty::List(inner) => inner.as_ref().clone(),
                    _ => Ty::Error,
                };
                let elem = self.type_ref(&elem_ty);
                let closure_ty = Ty::Fn(vec![elem_ty.clone()], Box::new(Ty::Bool));
                let closure_name = self.type_ref(&closure_ty);
                let f = self.temp("f");
                let want = matches!(kind, Builtin::ListAny);
                prelude.push(format!("lt_list {src} = {};", recv.code));
                prelude.push(format!(
                    "{closure_name} {f} = {};",
                    rendered
                        .first()
                        .cloned()
                        .unwrap_or_else(|| format!("({closure_name}){{0}}"))
                ));
                prelude.push(format!(
                    "bool {out} = {};",
                    if want { "false" } else { "true" }
                ));
                prelude.push(format!(
                    "for (size_t {index} = 0; {index} < lt_list_len(&{src}); {index}++) {{"
                ));
                prelude.push(format!(
                    "    {elem} e = *({elem} const *)lt_list_at(&{src}, {index});"
                ));
                prelude.push(format!(
                    "    if ({f}.fn({f}.env, e) == {}) {{ {out} = {}; break; }}",
                    if want { "true" } else { "false" },
                    if want { "true" } else { "false" }
                ));
                prelude.push("}".to_string());
                Frag { prelude, code: out }
            }
            Builtin::ListSort => {
                let elem_ty = match &recv_ty {
                    Ty::List(inner) => inner.as_ref().clone(),
                    _ => Ty::Error,
                };
                let cmp = self.callback_name(&elem_ty, MetaKind::Cmp);
                let value = self.temp("sorted");
                prelude.push(format!(
                    "lt_list {value} = lt_list_sort({}, {cmp});",
                    recv.code
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::ListSortBy => {
                let key_ty = args
                    .first()
                    .map(|expr| match self.expr_ty(expr) {
                        Ty::Fn(_, ret) => *ret,
                        _ => Ty::Fixed(FixedInt::I64),
                    })
                    .unwrap_or(Ty::Fixed(FixedInt::I64));
                self.list_sort_by(
                    prelude, &recv.code, &recv_ty, &rendered, &result_ty, &key_ty,
                )
            }
            Builtin::ListEnumerate => {
                self.list_enumerate(prelude, &recv.code, &recv_ty, &result_ty)
            }
            Builtin::ListZip => self.list_zip(prelude, &recv.code, &recv_ty, &rendered, &result_ty),
            Builtin::ListReverse => {
                let value = self.temp("rev");
                prelude.push(format!("lt_list {value} = lt_list_reverse({});", recv.code));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::ListConcat => {
                let value = self.temp("cat");
                prelude.push(format!(
                    "lt_list {value} = lt_list_concat({}, {});",
                    recv.code, rendered[0]
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::ListSlice | Builtin::ListTake | Builtin::ListDrop => {
                let src = self.temp("src");
                let start = self.temp("start");
                let end = self.temp("end");
                let index = self.temp("i");
                let out = self.temp("out");
                prelude.push(format!("lt_list {src} = {};", recv.code));
                prelude.push(format!("uint64_t {end} = (uint64_t)lt_list_len(&{src});"));
                match kind {
                    Builtin::ListSlice => {
                        let raw_start = self.temp("slice_start");
                        let raw_end = self.temp("slice_end");
                        prelude.push(format!(
                            "uint64_t {raw_start} = (uint64_t)({});",
                            rendered.first().cloned().unwrap_or_default()
                        ));
                        prelude.push(format!(
                            "uint64_t {raw_end} = (uint64_t)({});",
                            rendered.get(1).cloned().unwrap_or_default()
                        ));
                        prelude.push(format!(
                            "uint64_t {start} = {raw_start} > {end} ? {end} : {raw_start};"
                        ));
                        prelude.push(format!("if ({raw_end} < {end}) {{ {end} = {raw_end}; }}"));
                    }
                    Builtin::ListTake => {
                        let raw = self.temp("take_count");
                        prelude.push(format!("uint64_t {start} = 0;"));
                        prelude.push(format!(
                            "uint64_t {raw} = (uint64_t)({});",
                            rendered.first().cloned().unwrap_or_default()
                        ));
                        prelude.push(format!("if ({raw} < {end}) {{ {end} = {raw}; }}"));
                    }
                    Builtin::ListDrop => {
                        let raw = self.temp("drop_count");
                        prelude.push(format!(
                            "uint64_t {raw} = (uint64_t)({});",
                            rendered.first().cloned().unwrap_or_default()
                        ));
                        prelude.push(format!("uint64_t {start} = {raw} > {end} ? {end} : {raw};"));
                    }
                    _ => unreachable!(),
                }
                prelude.push(format!("lt_list {out} = lt_list_new({src}.elem_size);"));
                prelude.push(format!(
                    "for (uint64_t {index} = {start}; {index} < {end}; {index}++) {{ {out} = lt_list_push({out}, lt_list_at(&{src}, (size_t){index})); }}"
                ));
                Frag { prelude, code: out }
            }
            Builtin::ListFlatMap => {
                let src = self.temp("src");
                let out = self.temp("out");
                let index = self.temp("i");
                let inner = self.temp("j");
                let produced = self.temp("produced");
                let f = self.temp("f");
                let in_elem = list_elem(&recv_ty);
                let out_elem = list_elem(&result_ty);
                let in_c = self.type_ref(&in_elem);
                let out_c = self.type_ref(&out_elem);
                let closure_ty = Ty::Fn(vec![in_elem.clone()], Box::new(result_ty.clone()));
                let closure_name = self.type_ref(&closure_ty);
                prelude.push(format!("lt_list {src} = {};", recv.code));
                prelude.push(format!("lt_list {out} = lt_list_new(sizeof({out_c}));"));
                prelude.push(format!(
                    "{closure_name} {f} = {};",
                    rendered
                        .first()
                        .cloned()
                        .unwrap_or_else(|| format!("({closure_name}){{0}}"))
                ));
                prelude.push(format!(
                    "for (size_t {index} = 0; {index} < lt_list_len(&{src}); {index}++) {{"
                ));
                prelude.push(format!(
                    "    {in_c} e = *({in_c} const *)lt_list_at(&{src}, {index});"
                ));
                prelude.push(format!("    lt_list {produced} = {f}.fn({f}.env, e);"));
                prelude.push(format!(
                    "    for (size_t {inner} = 0; {inner} < lt_list_len(&{produced}); {inner}++) {{ {out_c} v = *({out_c} const *)lt_list_at(&{produced}, {inner}); {out} = lt_list_push({out}, &v); }}"
                ));
                prelude.push("}".to_string());
                Frag { prelude, code: out }
            }
            Builtin::ListUnique => {
                let elem_ty = list_elem(&recv_ty);
                let elem_c = self.type_ref(&elem_ty);
                let eq = self.meta_name(&elem_ty, MetaKind::Eq);
                let src = self.temp("src");
                let out = self.temp("out");
                let index = self.temp("i");
                let prev_index = self.temp("j");
                let dup = self.temp("dup");
                prelude.push(format!("lt_list {src} = {};", recv.code));
                prelude.push(format!("lt_list {out} = lt_list_new({src}.elem_size);"));
                prelude.push(format!(
                    "for (size_t {index} = 0; {index} < lt_list_len(&{src}); {index}++) {{"
                ));
                prelude.push(format!(
                    "    {elem_c} e = *({elem_c} const *)lt_list_at(&{src}, {index});"
                ));
                prelude.push(format!("    bool {dup} = false;"));
                prelude.push(format!(
                    "    for (size_t {prev_index} = 0; {prev_index} < {index}; {prev_index}++) {{ {elem_c} const *p = ({elem_c} const *)lt_list_at(&{src}, {prev_index}); if ({eq}(*p, e)) {{ {dup} = true; break; }} }}"
                ));
                prelude.push(format!(
                    "    if (!{dup}) {{ {out} = lt_list_push({out}, &e); }}"
                ));
                prelude.push("}".to_string());
                Frag { prelude, code: out }
            }
            Builtin::ListMin | Builtin::ListMax => {
                let elem_ty = list_elem(&recv_ty);
                let elem_c = self.type_ref(&elem_ty);
                let cmp = self.meta_name(&elem_ty, MetaKind::Cmp);
                let option_c = self.type_ref(&result_ty);
                let src = self.temp("src");
                let index = self.temp("i");
                let best = self.temp("best");
                let has = self.temp("has");
                let out = self.temp("extreme");
                let comparison = if matches!(kind, Builtin::ListMin) {
                    "< 0"
                } else {
                    "> 0"
                };
                prelude.push(format!("lt_list {src} = {};", recv.code));
                prelude.push(format!("{elem_c} {best} = {{0}};"));
                prelude.push(format!("bool {has} = false;"));
                prelude.push(format!(
                    "for (size_t {index} = 0; {index} < lt_list_len(&{src}); {index}++) {{"
                ));
                prelude.push(format!(
                    "    {elem_c} e = *({elem_c} const *)lt_list_at(&{src}, {index});"
                ));
                prelude.push(format!(
                    "    if (!{has} || {cmp}(e, {best}) {comparison}) {{ {best} = e; {has} = true; }}"
                ));
                prelude.push("}".to_string());
                if self.nullable_fnptr(&result_ty) {
                    prelude.push(format!("{option_c} {out} = {has} ? {best} : NULL;"));
                } else {
                    prelude.push(format!("{option_c} {out} = ({option_c}){{ .tag = 0 }};"));
                    prelude.push(format!(
                        "if ({has}) {{ {out}.tag = 1; {out}.value = {best}; }}"
                    ));
                }
                Frag { prelude, code: out }
            }
            Builtin::ListContains => {
                let elem_ty = match &recv_ty {
                    Ty::List(inner) => inner.as_ref().clone(),
                    _ => Ty::Error,
                };
                let eq = self.meta_name(&elem_ty, MetaKind::Eq);
                let value = self.temp("has");
                let index = self.temp("i");
                let src = self.temp("src");
                let elem = self.type_ref(&elem_ty);
                prelude.push(format!("lt_list {src} = {};", recv.code));
                prelude.push(format!("bool {value} = false;"));
                prelude.push(format!(
                    "for (size_t {index} = 0; {index} < lt_list_len(&{src}); {index}++) {{ {elem} const *e = ({elem} const *)lt_list_at(&{src}, {index}); if ({eq}(*e, {})) {{ {value} = true; break; }} }}",
                    rendered[0]
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::ListIndexOf => {
                let elem_ty = match &recv_ty {
                    Ty::List(inner) => inner.as_ref().clone(),
                    _ => Ty::Error,
                };
                let eq = self.meta_name(&elem_ty, MetaKind::Eq);
                let option = self.type_ref(&result_ty);
                let value = self.temp("idx");
                let index = self.temp("i");
                let src = self.temp("src");
                let elem = self.type_ref(&elem_ty);
                prelude.push(format!("lt_list {src} = {};", recv.code));
                prelude.push(format!("{} {value} = ({} ){{ .tag = 0 }};", option, option));
                prelude.push(format!(
                    "for (size_t {index} = 0; {index} < lt_list_len(&{src}); {index}++) {{ {elem} const *e = ({elem} const *)lt_list_at(&{src}, {index}); if ({eq}(*e, {})) {{ {value}.tag = 1; {value}.value = (int64_t){index}; break; }} }}",
                    rendered[0]
                ));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::ListJoin => {
                let elem_ty = match &recv_ty {
                    Ty::List(inner) => inner.as_ref().clone(),
                    _ => Ty::Error,
                };
                if matches!(elem_ty, Ty::Text(_)) {
                    let value = self.temp("join");
                    prelude.push(format!(
                        "lt_utf8 {value} = lt_utf8_join({}, {});",
                        recv.code, rendered[0]
                    ));
                    return Frag {
                        prelude,
                        code: value,
                    };
                }
                let disp = self.meta_name(&elem_ty, MetaKind::Disp);
                let buffer = self.temp("buf");
                let index = self.temp("i");
                let src = self.temp("src");
                let elem = self.type_ref(&elem_ty);
                let value = self.temp("join");
                prelude.push(format!("lt_list {src} = {};", recv.code));
                prelude.push(format!("lt_buf {buffer} = lt_buf_new();"));
                prelude.push(format!(
                    "for (size_t {index} = 0; {index} < lt_list_len(&{src}); {index}++) {{ if ({index} > 0) lt_buf_utf8(&{buffer}, {}); {elem} const *e = ({elem} const *)lt_list_at(&{src}, {index}); lt_buf_utf8(&{buffer}, {disp}(*e)); }}",
                    rendered[0]
                ));
                prelude.push(format!("lt_utf8 {value} = lt_buf_finish_utf8(&{buffer});"));
                Frag {
                    prelude,
                    code: value,
                }
            }
            Builtin::MapLen | Builtin::DictLen | Builtin::SetLen => {
                let temp = self.container_temp(&mut prelude, &recv.code, &recv_ty, "coll");
                let call = match kind {
                    Builtin::MapLen => format!("lt_map_len(&{temp})"),
                    Builtin::DictLen => format!("lt_dict_len(&{temp})"),
                    _ => format!("lt_set_len(&{temp})"),
                };
                Frag {
                    prelude,
                    code: format!("((int64_t){call})"),
                }
            }
            Builtin::MapGet => {
                let temp = self.container_temp(&mut prelude, &recv.code, &recv_ty, "map");
                self.map_get(prelude, &temp, &recv_ty, &rendered[0], &result_ty)
            }
            Builtin::DictGet => {
                let temp = self.container_temp(&mut prelude, &recv.code, &recv_ty, "dict");
                self.dict_get(prelude, &temp, &rendered[0], &result_ty)
            }
            Builtin::MapInsert | Builtin::MapInsertMut => {
                let insert = if matches!(kind, Builtin::MapInsertMut) {
                    "lt_map_insert_mut"
                } else {
                    "lt_map_insert"
                };
                let (key, value) = map_types(&recv_ty);
                let k = self.type_ref(&key);
                let v = self.type_ref(&value);
                let out = self.temp("map");
                let karg = self.addr_temp(&mut prelude, &key, &rendered[0]);
                let varg = self.addr_temp(&mut prelude, &value, &rendered[1]);
                prelude.push(format!(
                    "lt_map {out} = {insert}({}, &{karg}, &{varg});",
                    recv.code
                ));
                let _ = (k, v);
                Frag { prelude, code: out }
            }
            Builtin::DictInsert | Builtin::DictInsertMut => {
                let insert = if matches!(kind, Builtin::DictInsertMut) {
                    "lt_dict_insert_mut"
                } else {
                    "lt_dict_insert"
                };
                let value_ty = dict_value(&recv_ty);
                let v = self.type_ref(&value_ty);
                let out = self.temp("dict");
                let varg = self.addr_temp(&mut prelude, &value_ty, &rendered[1]);
                prelude.push(format!(
                    "lt_dict {out} = {insert}({}, {}, &{varg});",
                    recv.code, rendered[0]
                ));
                let _ = v;
                Frag { prelude, code: out }
            }
            Builtin::MapRemove | Builtin::MapRemoveMut => {
                let remove = if matches!(kind, Builtin::MapRemoveMut) {
                    "lt_map_remove_mut"
                } else {
                    "lt_map_remove"
                };
                let (key, _) = map_types(&recv_ty);
                let k = self.type_ref(&key);
                let out = self.temp("map");
                let karg = self.addr_temp(&mut prelude, &key, &rendered[0]);
                prelude.push(format!("lt_map {out} = {remove}({}, &{karg});", recv.code));
                let _ = k;
                Frag { prelude, code: out }
            }
            Builtin::DictRemove | Builtin::DictRemoveMut => {
                let remove = if matches!(kind, Builtin::DictRemoveMut) {
                    "lt_dict_remove_mut"
                } else {
                    "lt_dict_remove"
                };
                let out = self.temp("dict");
                prelude.push(format!(
                    "lt_dict {out} = {remove}({}, {});",
                    recv.code, rendered[0]
                ));
                Frag { prelude, code: out }
            }
            Builtin::MapKeys => {
                let out = self.temp("keys");
                let src = self.container_temp(&mut prelude, &recv.code, &recv_ty, "map");
                prelude.push(format!("lt_list {out} = lt_map_keys(&{src});"));
                Frag { prelude, code: out }
            }
            Builtin::MapValues => {
                let out = self.temp("values");
                let src = self.container_temp(&mut prelude, &recv.code, &recv_ty, "map");
                prelude.push(format!("lt_list {out} = lt_map_values(&{src});"));
                Frag { prelude, code: out }
            }
            Builtin::DictKeys => {
                let out = self.temp("keys");
                let src = self.container_temp(&mut prelude, &recv.code, &recv_ty, "dict");
                prelude.push(format!("lt_list {out} = lt_dict_keys(&{src});"));
                Frag { prelude, code: out }
            }
            Builtin::DictValues => {
                let out = self.temp("values");
                let src = self.container_temp(&mut prelude, &recv.code, &recv_ty, "dict");
                prelude.push(format!("lt_list {out} = lt_dict_values(&{src});"));
                Frag { prelude, code: out }
            }
            Builtin::MapContainsKey => {
                let (key, _) = map_types(&recv_ty);
                let k = self.type_ref(&key);
                let out = self.temp("has");
                let karg = self.addr_temp(&mut prelude, &key, &rendered[0]);
                let src = self.container_temp(&mut prelude, &recv.code, &recv_ty, "map");
                prelude.push(format!("bool {out} = lt_map_get(&{src}, &{karg}) != NULL;"));
                let _ = k;
                Frag { prelude, code: out }
            }
            Builtin::DictContainsKey => {
                let out = self.temp("has");
                let src = self.container_temp(&mut prelude, &recv.code, &recv_ty, "dict");
                prelude.push(format!(
                    "bool {out} = lt_dict_get(&{src}, {}) != NULL;",
                    rendered[0]
                ));
                Frag { prelude, code: out }
            }
            Builtin::SetInsert => {
                let elem_ty = set_elem(&recv_ty);
                let elem = self.type_ref(&elem_ty);
                let out = self.temp("set");
                let arg = self.addr_temp(&mut prelude, &elem_ty, &rendered[0]);
                prelude.push(format!(
                    "lt_set {out} = lt_set_insert({}, &{arg});",
                    recv.code
                ));
                let _ = elem;
                Frag { prelude, code: out }
            }
            Builtin::SetRemove => {
                let elem_ty = set_elem(&recv_ty);
                let elem = self.type_ref(&elem_ty);
                let out = self.temp("set");
                let arg = self.addr_temp(&mut prelude, &elem_ty, &rendered[0]);
                prelude.push(format!(
                    "lt_set {out} = lt_set_remove({}, &{arg});",
                    recv.code
                ));
                let _ = elem;
                Frag { prelude, code: out }
            }
            Builtin::SetContains => {
                let elem_ty = set_elem(&recv_ty);
                let elem = self.type_ref(&elem_ty);
                let out = self.temp("has");
                let src = self.container_temp(&mut prelude, &recv.code, &recv_ty, "set");
                let arg = self.addr_temp(&mut prelude, &elem_ty, &rendered[0]);
                prelude.push(format!("bool {out} = lt_set_contains(&{src}, &{arg});"));
                let _ = elem;
                Frag { prelude, code: out }
            }
            Builtin::SetUnion | Builtin::SetIntersect | Builtin::SetDifference => {
                let function = match kind {
                    Builtin::SetUnion => "lt_set_union",
                    Builtin::SetIntersect => "lt_set_intersect",
                    _ => "lt_set_difference",
                };
                let out = self.temp("set");
                prelude.push(format!(
                    "lt_set {out} = {function}({}, {});",
                    recv.code, rendered[0]
                ));
                Frag { prelude, code: out }
            }
            Builtin::SetIsSubset => Frag {
                prelude,
                code: format!("lt_set_is_subset({}, {})", recv.code, rendered[0]),
            },
            Builtin::SetIsSuperset => Frag {
                prelude,
                code: format!("lt_set_is_superset({}, {})", recv.code, rendered[0]),
            },
            Builtin::SetSymmetricDifference => {
                let out = self.temp("set");
                prelude.push(format!(
                    "lt_set {out} = lt_set_symmetric_difference({}, {});",
                    recv.code, rendered[0]
                ));
                Frag { prelude, code: out }
            }
            Builtin::SetItems => {
                let out = self.temp("items");
                let src = self.container_temp(&mut prelude, &recv.code, &recv_ty, "set");
                prelude.push(format!("lt_list {out} = lt_set_items(&{src});"));
                Frag { prelude, code: out }
            }
            Builtin::MapEntries => self.entries(prelude, &recv.code, &recv_ty, &result_ty, false),
            Builtin::DictEntries => self.entries(prelude, &recv.code, &recv_ty, &result_ty, true),
            Builtin::OptionIsSome => Frag {
                prelude,
                code: if self.nullable_fnptr(&recv_ty) {
                    format!("({} != NULL)", recv.code)
                } else {
                    format!("({}.tag == 1)", recv.code)
                },
            },
            Builtin::OptionIsNone => Frag {
                prelude,
                code: if self.nullable_fnptr(&recv_ty) {
                    format!("({} == NULL)", recv.code)
                } else {
                    format!("({}.tag == 0)", recv.code)
                },
            },
            Builtin::OptionUnwrapOr => {
                let value = self.temp("opt");
                prelude.push(format!(
                    "{} {value} = {};",
                    self.type_ref(&recv_ty),
                    recv.code
                ));
                let payload_unit =
                    matches!(self.resolve(&recv_ty), Ty::Option(inner) if self.is_unit_ty(&inner));
                Frag {
                    prelude,
                    code: if self.nullable_fnptr(&recv_ty) {
                        format!("({value} != NULL ? {value} : {})", rendered[0])
                    } else if payload_unit {
                        format!("({value}.tag == 1 ? (void)0 : (void)({}))", rendered[0])
                    } else {
                        format!("({value}.tag == 1 ? {value}.value : {})", rendered[0])
                    },
                }
            }
            Builtin::ResultUnwrapOr => {
                let value = self.temp("opt");
                prelude.push(format!(
                    "{} {value} = {};",
                    self.type_ref(&recv_ty),
                    recv.code
                ));
                let ok_unit =
                    matches!(self.resolve(&recv_ty), Ty::Result(ok, _) if self.is_unit_ty(&ok));
                Frag {
                    prelude,
                    code: if ok_unit {
                        format!("({value}.tag == 0 ? (void)0 : (void)({}))", rendered[0])
                    } else {
                        format!("({value}.tag == 0 ? {value}.ok : {})", rendered[0])
                    },
                }
            }
            Builtin::OptionMap | Builtin::OptionAndThen => self.option_map(
                kind,
                prelude,
                &recv.code,
                &recv_ty,
                &rendered[0],
                &result_ty,
            ),
            Builtin::ResultIsOk => Frag {
                prelude,
                code: format!("({}.tag == 0)", recv.code),
            },
            Builtin::ResultIsErr => Frag {
                prelude,
                code: format!("({}.tag == 1)", recv.code),
            },
            Builtin::ResultMap | Builtin::ResultMapErr | Builtin::ResultAndThen => self.result_map(
                kind,
                prelude,
                &recv.code,
                &recv_ty,
                &rendered[0],
                &result_ty,
            ),
            Builtin::OptionOkOr => {
                self.option_ok_or(prelude, &recv.code, &recv_ty, &rendered[0], &result_ty)
            }
            Builtin::OptionFilter => {
                self.option_filter(prelude, &recv.code, &recv_ty, &rendered[0], &result_ty)
            }
            Builtin::OptionOrElse => {
                self.option_or_else(prelude, &recv.code, &recv_ty, &rendered[0], &result_ty)
            }
            Builtin::ResultOrElse => {
                self.result_or_else(prelude, &recv.code, &recv_ty, &rendered[0], &result_ty)
            }
            Builtin::ResultUnwrapOrElse => {
                self.result_unwrap_or_else(prelude, &recv.code, &recv_ty, &rendered[0], &result_ty)
            }
        }
    }

    fn option_ok_or(
        &mut self,
        mut prelude: Vec<String>,
        recv: &str,
        recv_ty: &Ty,
        error: &str,
        result_ty: &Ty,
    ) -> Frag {
        let inner = option_inner(recv_ty);
        let result_c = self.type_ref(result_ty);
        let (_, err_ty) = match self.resolve(result_ty) {
            Ty::Result(ok, err) => ((*ok).clone(), (*err).clone()),
            _ => (Ty::Error, Ty::Error),
        };
        let nullable = self.nullable_fnptr(recv_ty);
        let inner_unit = self.is_unit_ty(&inner);
        let err_unit = self.is_unit_ty(&err_ty);
        let src = self.temp("opt");
        let err_val = self.temp("err");
        let out = self.temp("res");
        prelude.push(format!("{} {src} = {recv};", self.type_ref(recv_ty)));
        if !err_unit {
            prelude.push(format!("{} {err_val} = {error};", self.type_ref(&err_ty)));
        } else {
            prelude.push(format!("(void)({error});"));
        }
        prelude.push(format!("{result_c} {out} = ({result_c}){{ .tag = 0 }};"));
        let cond = if nullable {
            format!("{src} != NULL")
        } else {
            format!("{src}.tag == 1")
        };
        let some_body = if inner_unit {
            String::new()
        } else if nullable {
            format!("{out}.ok = {src};")
        } else {
            format!("{out}.ok = {src}.value;")
        };
        let none_body = if err_unit {
            format!("{out}.tag = 1;")
        } else {
            format!("{out}.tag = 1; {out}.err = {err_val};")
        };
        prelude.push(format!(
            "if ({cond}) {{ {some_body} }} else {{ {none_body} }}"
        ));
        Frag { prelude, code: out }
    }

    fn option_filter(
        &mut self,
        mut prelude: Vec<String>,
        recv: &str,
        recv_ty: &Ty,
        closure: &str,
        result_ty: &Ty,
    ) -> Frag {
        let inner = option_inner(recv_ty);
        let inner_unit = self.is_unit_ty(&inner);
        let nullable = self.nullable_fnptr(recv_ty);
        let closure_ty = Ty::Fn(vec![inner.clone()], Box::new(Ty::Bool));
        let f = self.temp("f");
        let src = self.temp("opt");
        let out = self.temp("opt_out");
        prelude.push(format!("{} {src} = {recv};", self.type_ref(recv_ty)));
        prelude.push(format!(
            "{} {out} = ({}){{ .tag = 0 }};",
            self.type_ref(result_ty),
            self.type_ref(result_ty)
        ));
        prelude.push(format!("{} {f} = {closure};", self.type_ref(&closure_ty)));
        let (cond, arg) = if nullable {
            (format!("{src} != NULL"), src.clone())
        } else if inner_unit {
            (format!("{src}.tag == 1"), "0".to_string())
        } else {
            (format!("{src}.tag == 1"), format!("{src}.value"))
        };
        prelude.push(format!(
            "if ({cond}) {{ if ({f}.fn({f}.env, {arg})) {{ {out} = {src}; }} }}"
        ));
        Frag { prelude, code: out }
    }

    fn option_or_else(
        &mut self,
        mut prelude: Vec<String>,
        recv: &str,
        recv_ty: &Ty,
        closure: &str,
        result_ty: &Ty,
    ) -> Frag {
        let inner = option_inner(recv_ty);
        let nullable = self.nullable_fnptr(recv_ty);
        let closure_ty = Ty::Fn(Vec::new(), Box::new(result_ty.clone()));
        let f = self.temp("f");
        let src = self.temp("opt");
        let out = self.temp("opt_out");
        prelude.push(format!("{} {src} = {recv};", self.type_ref(recv_ty)));
        prelude.push(format!("{} {out};", self.type_ref(result_ty)));
        prelude.push(format!("{} {f} = {closure};", self.type_ref(&closure_ty)));
        let cond = if nullable {
            format!("{src} != NULL")
        } else {
            format!("{src}.tag == 1")
        };
        prelude.push(format!(
            "if ({cond}) {{ {out} = {src}; }} else {{ {out} = {f}.fn({f}.env); }}"
        ));
        let _ = inner;
        Frag { prelude, code: out }
    }

    fn result_or_else(
        &mut self,
        mut prelude: Vec<String>,
        recv: &str,
        recv_ty: &Ty,
        closure: &str,
        result_ty: &Ty,
    ) -> Frag {
        let (ok_ty, err_ty) = match self.resolve(recv_ty) {
            Ty::Result(ok, err) => ((*ok).clone(), (*err).clone()),
            _ => (Ty::Error, Ty::Error),
        };
        let ok_unit = self.is_unit_ty(&ok_ty);
        let err_unit = self.is_unit_ty(&err_ty);
        let closure_ty = Ty::Fn(vec![err_ty.clone()], Box::new(result_ty.clone()));
        let f = self.temp("f");
        let src = self.temp("res");
        let out = self.temp("res_out");
        prelude.push(format!("{} {src} = {recv};", self.type_ref(recv_ty)));
        prelude.push(format!("{} {out};", self.type_ref(result_ty)));
        prelude.push(format!("{} {f} = {closure};", self.type_ref(&closure_ty)));
        let ok_body = if ok_unit {
            format!("{out} = ({}){{ .tag = 0 }};", self.type_ref(result_ty))
        } else {
            format!(
                "{out} = ({}){{ .tag = 0, .ok = {src}.ok }};",
                self.type_ref(result_ty)
            )
        };
        let arg = if err_unit {
            "0".to_string()
        } else {
            format!("{src}.err")
        };
        prelude.push(format!(
            "if ({src}.tag == 0) {{ {ok_body} }} else {{ {out} = {f}.fn({f}.env, {arg}); }}"
        ));
        Frag { prelude, code: out }
    }

    fn result_unwrap_or_else(
        &mut self,
        mut prelude: Vec<String>,
        recv: &str,
        recv_ty: &Ty,
        closure: &str,
        result_ty: &Ty,
    ) -> Frag {
        let (ok_ty, err_ty) = match self.resolve(recv_ty) {
            Ty::Result(ok, err) => ((*ok).clone(), (*err).clone()),
            _ => (Ty::Error, Ty::Error),
        };
        let ok_unit = self.is_unit_ty(&ok_ty);
        let err_unit = self.is_unit_ty(&err_ty);
        let closure_ty = Ty::Fn(vec![err_ty.clone()], Box::new(result_ty.clone()));
        let f = self.temp("f");
        let src = self.temp("res");
        let out = self.temp("unwrapped");
        prelude.push(format!("{} {src} = {recv};", self.type_ref(recv_ty)));
        if !ok_unit {
            prelude.push(format!("{} {out};", self.type_ref(result_ty)));
        }
        prelude.push(format!("{} {f} = {closure};", self.type_ref(&closure_ty)));
        let arg = if err_unit {
            "0".to_string()
        } else {
            format!("{src}.err")
        };
        let ok_body = if ok_unit {
            "(void)0;".to_string()
        } else {
            format!("{out} = {src}.ok;")
        };
        let err_body = if ok_unit {
            format!("(void){f}.fn({f}.env, {arg});")
        } else {
            format!("{out} = {f}.fn({f}.env, {arg});")
        };
        prelude.push(format!(
            "if ({src}.tag == 0) {{ {ok_body} }} else {{ {err_body} }}"
        ));
        Frag {
            prelude,
            code: if ok_unit {
                "(uint8_t)0".to_string()
            } else {
                out
            },
        }
    }

    fn map_get(
        &mut self,
        mut prelude: Vec<String>,
        recv: &str,
        recv_ty: &Ty,
        key: &str,
        result_ty: &Ty,
    ) -> Frag {
        let (key_ty, value_ty) = map_types(recv_ty);
        let key_c = self.type_ref(&key_ty);
        let value_c = self.type_ref(&value_ty);
        let option = self.type_ref(result_ty);
        let out = self.temp("get");
        let key_temp = self.temp("key");
        prelude.push(format!("{key_c} {key_temp} = {key};"));
        prelude.push(format!(
            "{value_c} const *{out}p = ({value_c} const *)lt_map_get(&{}, &{key_temp});",
            recv
        ));
        if self.nullable_fnptr(result_ty) {
            prelude.push(format!("{} {out} = {out}p ? *{out}p : NULL;", option));
        } else {
            prelude.push(format!(
                "{} {out} = {out}p ? ({} ){{ .tag = 1, .value = *{out}p }} : ({} ){{ .tag = 0 }};",
                option, option, option
            ));
        }
        Frag { prelude, code: out }
    }

    fn dict_get(
        &mut self,
        mut prelude: Vec<String>,
        recv: &str,
        key: &str,
        result_ty: &Ty,
    ) -> Frag {
        let value_c = self.type_ref(&dict_value(&self.resolve(&Ty::Dict(Box::new(Ty::Error)))));
        let _ = value_c;
        let option = self.type_ref(result_ty);
        let out = self.temp("get");
        prelude.push(format!(
            "const void *{out}p = lt_dict_get(&{}, {});",
            recv, key
        ));
        let inner = match self.resolve(result_ty) {
            Ty::Option(inner) => inner.as_ref().clone(),
            _ => Ty::Error,
        };
        let inner_c = self.type_ref(&inner);
        if self.nullable_fnptr(result_ty) {
            prelude.push(format!(
                "{} {out} = {out}p ? *({inner_c} const *){out}p : NULL;",
                option
            ));
        } else {
            prelude.push(format!(
                "{} {out} = {out}p ? ({} ){{ .tag = 1, .value = *({inner_c} const *){out}p }} : ({} ){{ .tag = 0 }};",
                option, option, option
            ));
        }
        Frag { prelude, code: out }
    }

    fn addr_temp(&mut self, prelude: &mut Vec<String>, ty: &Ty, value: &str) -> String {
        let ctype = self.type_ref(ty);
        let temp = self.temp("arg");
        prelude.push(format!("{ctype} {temp} = {value};"));
        temp
    }

    fn container_temp(
        &mut self,
        prelude: &mut Vec<String>,
        recv: &str,
        ty: &Ty,
        prefix: &str,
    ) -> String {
        let temp = self.temp(prefix);
        let ctype = self.type_ref(ty);
        prelude.push(format!("{ctype} {temp} = {recv};"));
        temp
    }

    fn str1(&self, prelude: Vec<String>, function: &str, value: &str) -> Frag {
        Frag {
            prelude,
            code: format!("{function}({value})"),
        }
    }

    fn str2(&self, prelude: Vec<String>, function: &str, a: &str, b: &str) -> Frag {
        Frag {
            prelude,
            code: format!("{function}({a}, {b})"),
        }
    }

    fn str2bool(&self, prelude: Vec<String>, function: &str, a: &str, b: &str) -> Frag {
        Frag {
            prelude,
            code: format!("{function}({a}, {b})"),
        }
    }

    fn get_expr(
        &mut self,
        kind: Builtin,
        mut prelude: Vec<String>,
        recv: &str,
        recv_ty: &Ty,
        index: &str,
        result_ty: &Ty,
    ) -> Frag {
        let option = self.type_ref(result_ty);
        let inner = match kind {
            Builtin::ListGet => list_elem(recv_ty),
            _ => array_elem(recv_ty),
        };
        let elem = self.type_ref(&inner);
        let out = self.temp("get");
        let idx = self.temp("idx");
        prelude.push(format!("int64_t {idx} = {index};"));
        if self.nullable_fnptr(result_ty) {
            match kind {
                Builtin::ListGet => {
                    let src = self.temp("src");
                    prelude.push(format!("lt_list {src} = {recv};"));
                    prelude.push(format!(
                        "{} {out} = ({idx} >= 0 && (size_t){idx} < lt_list_len(&{src})) ? *({elem} const *)lt_list_at(&{src}, (size_t){idx}) : NULL;",
                        option
                    ));
                }
                _ => {
                    let src = self.temp("src");
                    let count = match &self.resolve(recv_ty) {
                        Ty::Array(_, dims) => dims.first().copied().unwrap_or(0),
                        _ => 0,
                    };
                    prelude.push(format!("{} {src} = {recv};", self.type_ref(recv_ty)));
                    prelude.push(format!(
                        "{} {out} = ({idx} >= 0 && {idx} < {count}) ? {src}.v[{idx}] : NULL;",
                        option
                    ));
                }
            }
        } else {
            prelude.push(format!("{} {out} = ({} ){{ .tag = 0 }};", option, option));
            match kind {
                Builtin::ListGet => {
                    let src = self.temp("src");
                    prelude.push(format!("lt_list {src} = {recv};"));
                    prelude.push(format!(
                        "if ({idx} >= 0 && (size_t){idx} < lt_list_len(&{src})) {{ {out}.tag = 1; {out}.value = *({elem} const *)lt_list_at(&{src}, (size_t){idx}); }}"
                    ));
                }
                _ => {
                    let src = self.temp("src");
                    let count = match &self.resolve(recv_ty) {
                        Ty::Array(_, dims) => dims.first().copied().unwrap_or(0),
                        _ => 0,
                    };
                    prelude.push(format!("{} {src} = {recv};", self.type_ref(recv_ty)));
                    prelude.push(format!(
                        "if ({idx} >= 0 && {idx} < {count}) {{ {out}.tag = 1; {out}.value = {src}.v[{idx}]; }}"
                    ));
                }
            }
        }
        Frag { prelude, code: out }
    }

    fn list_transform(
        &mut self,
        kind: Builtin,
        mut prelude: Vec<String>,
        recv: &str,
        recv_ty: &Ty,
        rendered: &[String],
        result_ty: &Ty,
    ) -> Frag {
        let in_elem = list_elem(recv_ty);
        let out_elem = list_elem(result_ty);
        let in_c = self.type_ref(&in_elem);
        let out_c = self.type_ref(&out_elem);
        let src = self.temp("src");
        let index = self.temp("i");
        let out = self.temp("out");
        let filter = matches!(kind, Builtin::ListFilter);
        let closure_ty = Ty::Fn(
            vec![in_elem.clone()],
            Box::new(if filter { Ty::Bool } else { out_elem.clone() }),
        );
        let closure_name = self.type_ref(&closure_ty);
        let f = self.temp("f");
        prelude.push(format!("lt_list {src} = {recv};"));
        prelude.push(format!("lt_list {out} = lt_list_new(sizeof({out_c}));"));
        prelude.push(format!(
            "{closure_name} {f} = {};",
            rendered
                .first()
                .cloned()
                .unwrap_or_else(|| format!("({closure_name}){{0}}"))
        ));
        prelude.push(format!(
            "for (size_t {index} = 0; {index} < lt_list_len(&{src}); {index}++) {{"
        ));
        prelude.push(format!(
            "    {in_c} e = *({in_c} const *)lt_list_at(&{src}, {index});"
        ));
        if filter {
            prelude.push(format!(
                "    if ({f}.fn({f}.env, e)) {{ {out} = lt_list_push({out}, &e); }}"
            ));
        } else {
            prelude.push(format!(
                "    {out_c} v = {f}.fn({f}.env, e); {out} = lt_list_push({out}, &v);"
            ));
        }
        prelude.push("}".to_string());
        Frag { prelude, code: out }
    }

    fn list_sort_by(
        &mut self,
        mut prelude: Vec<String>,
        recv: &str,
        recv_ty: &Ty,
        rendered: &[String],
        _result_ty: &Ty,
        key_ty: &Ty,
    ) -> Frag {
        let elem_ty = list_elem(recv_ty);
        let elem = self.type_ref(&elem_ty);
        let key = self.type_ref(key_ty);
        let key_cmp = self.meta_name(key_ty, MetaKind::Cmp);
        let src = self.temp("src");
        let out = self.temp("out");
        let i = self.temp("i");
        let j = self.temp("j");
        let k = self.temp("key");
        let k2 = self.temp("key2");
        let closure_ty = Ty::Fn(vec![elem_ty.clone()], Box::new(key_ty.clone()));
        let closure_name = self.type_ref(&closure_ty);
        let f = self.temp("f");
        prelude.push(format!("lt_list {src} = lt_list_copy({recv});"));
        prelude.push(format!(
            "{closure_name} {f} = {};",
            rendered
                .first()
                .cloned()
                .unwrap_or_else(|| format!("({closure_name}){{0}}"))
        ));
        prelude.push(format!(
            "for (size_t {i} = 1; {i} < lt_list_len(&{src}); {i}++) {{"
        ));
        prelude.push(format!(
            "    {elem} item = *({elem} const *)lt_list_at(&{src}, {i});"
        ));
        prelude.push(format!("    {key} {k} = {f}.fn({f}.env, item);"));
        prelude.push(format!("    size_t {j} = {i};"));
        prelude.push(format!(
            "    while ({j} > 0) {{ {elem} prev = *({elem} const *)lt_list_at(&{src}, {j} - 1); {key} {k2} = {f}.fn({f}.env, prev); int c = {key_cmp}({k}, {k2}); if (c >= 0) break; *( {elem} *)lt_list_at(&{src}, {j}) = prev; {j}--; }}"
        ));
        prelude.push(format!("    *( {elem} *)lt_list_at(&{src}, {j}) = item;"));
        prelude.push("}".to_string());
        let _ = out;
        Frag { prelude, code: src }
    }

    fn list_enumerate(
        &mut self,
        mut prelude: Vec<String>,
        recv: &str,
        recv_ty: &Ty,
        result_ty: &Ty,
    ) -> Frag {
        let elem = list_elem(recv_ty);
        let entry = list_elem(result_ty);
        let entry_c = self.type_ref(&entry);
        let elem_c = self.type_ref(&elem);
        let src = self.temp("src");
        let out = self.temp("out");
        let i = self.temp("i");
        let (first, second) = entry_fields(&entry);
        prelude.push(format!("lt_list {src} = {recv};"));
        prelude.push(format!("lt_list {out} = lt_list_new(sizeof({entry_c}));"));
        prelude.push(format!(
            "for (size_t {i} = 0; {i} < lt_list_len(&{src}); {i}++) {{"
        ));
        prelude.push(format!(
            "    {elem_c} e = *({elem_c} const *)lt_list_at(&{src}, {i});"
        ));
        prelude.push(format!(
            "    {entry_c} p = {{ .{} = (int64_t){i}, .{} = e }}; {out} = lt_list_push({out}, &p);",
            field(&first),
            field(&second)
        ));
        prelude.push("}".to_string());
        Frag { prelude, code: out }
    }

    fn list_zip(
        &mut self,
        mut prelude: Vec<String>,
        recv: &str,
        recv_ty: &Ty,
        rendered: &[String],
        result_ty: &Ty,
    ) -> Frag {
        let left = list_elem(recv_ty);
        let right = match self.expr_ty_from_rendered(rendered, recv_ty) {
            Some(_) => Ty::Error,
            None => Ty::Error,
        };
        let _ = right;
        let entry = list_elem(result_ty);
        let entry_c = self.type_ref(&entry);
        let left_c = self.type_ref(&left);
        let right_ty = entry_fields_types(&entry).1;
        let right_c = self.type_ref(&right_ty);
        let src = self.temp("src");
        let other = self.temp("other");
        let out = self.temp("out");
        let i = self.temp("i");
        let (first, second) = entry_fields(&entry);
        prelude.push(format!("lt_list {src} = {recv};"));
        prelude.push(format!("lt_list {other} = {};", rendered[0]));
        prelude.push(format!("lt_list {out} = lt_list_new(sizeof({entry_c}));"));
        prelude.push(format!(
            "for (size_t {i} = 0; {i} < lt_list_len(&{src}) && {i} < lt_list_len(&{other}); {i}++) {{"
        ));
        prelude.push(format!(
            "    {left_c} a = *({left_c} const *)lt_list_at(&{src}, {i});"
        ));
        prelude.push(format!(
            "    {right_c} b = *({right_c} const *)lt_list_at(&{other}, {i});"
        ));
        prelude.push(format!(
            "    {entry_c} p = {{ .{} = a, .{} = b }}; {out} = lt_list_push({out}, &p);",
            field(&first),
            field(&second)
        ));
        prelude.push("}".to_string());
        Frag { prelude, code: out }
    }

    fn entries(
        &mut self,
        mut prelude: Vec<String>,
        recv: &str,
        recv_ty: &Ty,
        result_ty: &Ty,
        dict: bool,
    ) -> Frag {
        let entry = list_elem(result_ty);
        let entry_c = self.type_ref(&entry);
        let (first, second) = entry_fields(&entry);
        let (key_ty, value_ty) = if dict {
            (Ty::Text(TextType::Utf8), dict_value(recv_ty))
        } else {
            map_types(recv_ty)
        };
        let key_c = self.type_ref(&key_ty);
        let value_c = self.type_ref(&value_ty);
        let src = self.temp("src");
        let out = self.temp("out");
        let i = self.temp("i");
        if dict {
            prelude.push(format!("lt_dict {src} = {recv};"));
            prelude.push(format!("lt_list {out} = lt_list_new(sizeof({entry_c}));"));
            prelude.push(format!(
                "for (size_t {i} = 0; {i} < lt_dict_len(&{src}); {i}++) {{"
            ));
            prelude.push(format!("    {key_c} k = {src}.keys[{i}];"));
            prelude.push(format!(
                "    {value_c} v = *({value_c} const *)({src}.vals + {i} * sizeof({value_c}));"
            ));
        } else {
            prelude.push(format!("lt_map {src} = {recv};"));
            prelude.push(format!("lt_list {out} = lt_list_new(sizeof({entry_c}));"));
            prelude.push(format!(
                "for (size_t {i} = 0; {i} < lt_map_len(&{src}); {i}++) {{"
            ));
            prelude.push(format!(
                "    {key_c} k = *({key_c} const *)({src}.keys + {i} * sizeof({key_c}));"
            ));
            prelude.push(format!(
                "    {value_c} v = *({value_c} const *)({src}.vals + {i} * sizeof({value_c}));"
            ));
        }
        prelude.push(format!(
            "    {entry_c} p = {{ .{} = k, .{} = v }}; {out} = lt_list_push({out}, &p);",
            field(&first),
            field(&second)
        ));
        prelude.push("}".to_string());
        Frag { prelude, code: out }
    }

    fn option_map(
        &mut self,
        kind: Builtin,
        mut prelude: Vec<String>,
        recv: &str,
        recv_ty: &Ty,
        closure: &str,
        result_ty: &Ty,
    ) -> Frag {
        let inner = option_inner(recv_ty);
        let out_inner = match self.resolve(result_ty) {
            Ty::Option(inner) => inner.as_ref().clone(),
            _ => Ty::Error,
        };
        let nullable = self.nullable_fnptr(recv_ty);
        let nullable_result = self.nullable_fnptr(result_ty);
        let src_unit = self.is_unit_ty(&inner);
        let out_unit = self.is_unit_ty(&out_inner);
        let src_ty = self.type_ref(recv_ty);
        let out_ty = self.type_ref(result_ty);
        let inner_c = if src_unit {
            String::new()
        } else {
            self.type_ref(&inner)
        };
        let out_c = if out_unit {
            String::new()
        } else {
            self.type_ref(&out_inner)
        };
        let ret_ty = if matches!(kind, Builtin::OptionAndThen) {
            Ty::Option(Box::new(out_inner.clone()))
        } else {
            out_inner.clone()
        };
        let closure_ty = Ty::Fn(vec![inner.clone()], Box::new(ret_ty));
        let closure_name = self.type_ref(&closure_ty);
        let src = self.temp("opt");
        let out = self.temp("mapped");
        let f = self.temp("f");
        prelude.push(format!("{src_ty} {src} = {recv};"));
        if nullable_result {
            prelude.push(format!("{out_ty} {out} = NULL;"));
        } else {
            prelude.push(format!("{out_ty} {out} = ({out_ty} ){{ .tag = 0 }};"));
        }
        prelude.push(format!("{closure_name} {f} = {closure};"));
        prelude.push(format!(
            "if ({}) {{",
            if nullable {
                format!("{src} != NULL")
            } else {
                format!("{src}.tag == 1")
            }
        ));
        if !src_unit {
            prelude.push(format!(
                "    {inner_c} inner = {};",
                if nullable {
                    src.clone()
                } else {
                    format!("{src}.value")
                }
            ));
        }
        let inner_arg = if src_unit {
            "0".to_string()
        } else {
            "inner".to_string()
        };
        if matches!(kind, Builtin::OptionAndThen) || nullable_result {
            prelude.push(format!("    {out} = {f}.fn({f}.env, {inner_arg});"));
        } else if out_unit {
            prelude.push(format!(
                "    (void){f}.fn({f}.env, {inner_arg}); {out}.tag = 1;"
            ));
        } else {
            prelude.push(format!(
                "    {out_c} mapped = {f}.fn({f}.env, {inner_arg}); {out}.tag = 1; {out}.value = mapped;"
            ));
        }
        prelude.push("}".to_string());
        Frag { prelude, code: out }
    }

    fn result_map(
        &mut self,
        kind: Builtin,
        mut prelude: Vec<String>,
        recv: &str,
        recv_ty: &Ty,
        closure: &str,
        result_ty: &Ty,
    ) -> Frag {
        let (ok_ty, err_ty) = match self.resolve(recv_ty) {
            Ty::Result(ok, err) => (ok.as_ref().clone(), err.as_ref().clone()),
            _ => (Ty::Error, Ty::Error),
        };
        let (out_ok, out_err) = match self.resolve(result_ty) {
            Ty::Result(ok, err) => (ok.as_ref().clone(), err.as_ref().clone()),
            _ => (Ty::Error, Ty::Error),
        };
        let src_ok_unit = self.is_unit_ty(&ok_ty);
        let src_err_unit = self.is_unit_ty(&err_ty);
        let out_ok_unit = self.is_unit_ty(&out_ok);
        let out_err_unit = self.is_unit_ty(&out_err);
        let src_c = self.type_ref(recv_ty);
        let out_c = self.type_ref(result_ty);
        let src = self.temp("res");
        let out = self.temp("mapped");
        let f = self.temp("f");
        prelude.push(format!("{src_c} {src} = {recv};"));
        prelude.push(format!("{out_c} {out} = ({out_c} ){{ .tag = 0 }};"));
        match kind {
            Builtin::ResultMap => {
                let closure_ty = Ty::Fn(vec![ok_ty.clone()], Box::new(out_ok.clone()));
                let name = self.type_ref(&closure_ty);
                let mapped = self.type_ref(&out_ok);
                prelude.push(format!("{name} {f} = {closure};"));
                let mut ok_stmt = String::new();
                let arg = if src_ok_unit {
                    "0".to_string()
                } else {
                    let ok_c = self.type_ref(&ok_ty);
                    ok_stmt.push_str(&format!("{ok_c} v = {src}.ok; "));
                    "v".to_string()
                };
                if out_ok_unit {
                    ok_stmt.push_str(&format!("(void){f}.fn({f}.env, {arg});"));
                } else {
                    ok_stmt.push_str(&format!(
                        "{mapped} m = {f}.fn({f}.env, {arg}); {out}.ok = m;"
                    ));
                }
                let mut else_stmt = format!("{out}.tag = 1;");
                if !src_err_unit && !out_err_unit {
                    else_stmt.push_str(&format!(" {out}.err = {src}.err;"));
                }
                prelude.push(format!(
                    "if ({src}.tag == 0) {{ {ok_stmt} }} else {{ {else_stmt} }}"
                ));
            }
            Builtin::ResultMapErr => {
                let closure_ty = Ty::Fn(vec![err_ty.clone()], Box::new(out_err.clone()));
                let name = self.type_ref(&closure_ty);
                let mapped = self.type_ref(&out_err);
                prelude.push(format!("{name} {f} = {closure};"));
                let ok_stmt = if src_ok_unit || out_ok_unit {
                    String::new()
                } else {
                    format!("{out}.ok = {src}.ok;")
                };
                let mut else_stmt = String::new();
                let arg = if src_err_unit {
                    "0".to_string()
                } else {
                    let err_c = self.type_ref(&err_ty);
                    else_stmt.push_str(&format!("{err_c} e = {src}.err; "));
                    "e".to_string()
                };
                if out_err_unit {
                    else_stmt.push_str(&format!("(void){f}.fn({f}.env, {arg}); {out}.tag = 1;"));
                } else {
                    else_stmt.push_str(&format!(
                        "{mapped} m = {f}.fn({f}.env, {arg}); {out}.tag = 1; {out}.err = m;"
                    ));
                }
                prelude.push(format!(
                    "if ({src}.tag == 0) {{ {ok_stmt} }} else {{ {else_stmt} }}"
                ));
            }
            _ => {
                let closure_ty = Ty::Fn(vec![ok_ty.clone()], Box::new(result_ty.clone()));
                let name = self.type_ref(&closure_ty);
                prelude.push(format!("{name} {f} = {closure};"));
                let mut ok_stmt = String::new();
                let arg = if src_ok_unit {
                    "0".to_string()
                } else {
                    let ok_c = self.type_ref(&ok_ty);
                    ok_stmt.push_str(&format!("{ok_c} v = {src}.ok; "));
                    "v".to_string()
                };
                ok_stmt.push_str(&format!("{out} = {f}.fn({f}.env, {arg});"));
                let mut else_stmt = format!("{out}.tag = 1;");
                if !src_err_unit && !out_err_unit {
                    else_stmt.push_str(&format!(" {out}.err = {src}.err;"));
                }
                prelude.push(format!(
                    "if ({src}.tag == 0) {{ {ok_stmt} }} else {{ {else_stmt} }}"
                ));
            }
        }
        Frag { prelude, code: out }
    }

    fn json_expr(&mut self, parse: bool, args: &[IrExpr], ty: &Ty, level: usize) -> Frag {
        let mut prelude = Vec::new();
        let mut rendered = Vec::new();
        for arg in args {
            let frag = self.expr(arg, level);
            prelude.extend(frag.prelude);
            rendered.push(frag.code);
        }
        let ty = self.resolve(ty);
        if parse {
            let value_ty = match &ty {
                Ty::Result(ok, _) => ok.as_ref().clone(),
                _ => Ty::Error,
            };
            self.json_used = true;
            self.json_value_ty = Some(value_ty.clone());
            self.json_result_ty = Some(ty.clone());
            let result = self.type_ref(&ty);
            let value = self.type_ref(&value_ty);
            let prefix = if self.abi_mode { "LtAbiJson" } else { "LtJson" };
            self.add_proto(&format!("{result} {prefix}_parse(lt_utf8 text);"));
            self.add_proto(&format!("lt_utf8 {prefix}_stringify({value} value);"));
            self.add_proto(&format!(
                "lt_utf8 {prefix}_pretty({value} value, uint64_t indent);"
            ));
            Frag {
                prelude,
                code: format!("{prefix}_parse({})", rendered[0]),
            }
        } else {
            let value_ty = self.expr_ty(args.first().expect("json value"));
            self.json_used = true;
            self.json_value_ty = Some(value_ty.clone());
            let value = self.type_ref(&value_ty);
            let prefix = if self.abi_mode { "LtAbiJson" } else { "LtJson" };
            self.add_proto(&format!("lt_utf8 {prefix}_stringify({value} value);"));
            self.add_proto(&format!(
                "lt_utf8 {prefix}_pretty({value} value, uint64_t indent);"
            ));
            if rendered.len() > 1 {
                Frag {
                    prelude,
                    code: format!("{prefix}_pretty({}, {})", rendered[0], rendered[1]),
                }
            } else {
                Frag {
                    prelude,
                    code: format!("{prefix}_stringify({})", rendered[0]),
                }
            }
        }
    }

    fn expect_call(&mut self, name: &str, tys: &[Ty], rendered: &[String]) -> String {
        let ty = tys.first().cloned().unwrap_or(Ty::Error);
        let where_ = "test";
        match name {
            "true" => format!("lt_expect_true({}, {})", rendered[0], c_string(where_)),
            "false" => format!("lt_expect_false({}, {})", rendered[0], c_string(where_)),
            "eq" | "not_equal" => {
                let equal = name == "eq";
                let direct = match (&ty, equal) {
                    (Ty::Fixed(FixedInt::I64), true) => Some("lt_expect_eq_i64"),
                    (Ty::Fixed(FixedInt::I64), false) => Some("lt_expect_ne_i64"),
                    (Ty::Bool, true) => Some("lt_expect_eq_bool"),
                    (Ty::Bool, false) => Some("lt_expect_ne_bool"),
                    _ => None,
                };
                match direct {
                    Some(function) => format!(
                        "{function}({}, {}, {})",
                        rendered[0],
                        rendered[1],
                        c_string(where_)
                    ),
                    None => {
                        let eq = self.meta_name(&ty, MetaKind::Eq);
                        let call = format!("{eq}({}, {})", rendered[0], rendered[1]);
                        if equal {
                            format!("lt_expect_true({call}, {})", c_string(where_))
                        } else {
                            format!("lt_expect_true(!({call}), {})", c_string(where_))
                        }
                    }
                }
            }
            "some" | "none" | "ok" | "err" => {
                let (cond, expected) = match (&self.resolve(&ty), name) {
                    (Ty::Option(_), _) if self.nullable_fnptr(&ty) => {
                        let cond = if name == "some" {
                            format!("({} != NULL)", rendered[0])
                        } else {
                            format!("({} == NULL)", rendered[0])
                        };
                        (cond, if name == "some" { "Some(_)" } else { "None" })
                    }
                    (Ty::Option(_), _) => {
                        let tag = if name == "some" { 1 } else { 0 };
                        (
                            format!("({}.tag == {tag})", rendered[0]),
                            if name == "some" { "Some(_)" } else { "None" },
                        )
                    }
                    (Ty::Result(_, _), _) => {
                        let tag = if name == "ok" { 0 } else { 1 };
                        (
                            format!("({}.tag == {tag})", rendered[0]),
                            if name == "ok" { "Ok(_)" } else { "Err(_)" },
                        )
                    }
                    _ => ("false".to_string(), "matching value"),
                };
                let disp = self.meta_name(&ty, MetaKind::Disp);
                format!(
                    "lt_expect_shape({cond}, {}, {disp}({}), {})",
                    c_string(expected),
                    rendered[0],
                    c_string(where_)
                )
            }
            other => format!("/* unknown expect {other} */"),
        }
    }

    fn binary(&self, op: BinOp, left: &str, right: &str, ty: &Ty) -> String {
        let resolved = self.resolve(ty);
        let ty = &resolved;
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                if matches!(ty, Ty::Int) {
                    unreachable!("legacy Int arithmetic is not produced by the language surface");
                }
                let symbol = match op {
                    BinOp::Add => "+",
                    BinOp::Sub => "-",
                    BinOp::Mul => "*",
                    _ => "+",
                };
                format!("({left} {symbol} {right})")
            }
            BinOp::Eq | BinOp::Ne => {
                let negate = matches!(op, BinOp::Ne);
                let base = match ty {
                    Ty::Bool => format!("({left} == {right})"),
                    Ty::Int | Ty::Str | Ty::Decimal => {
                        unreachable!("legacy C comparison type is not produced")
                    }
                    Ty::Fixed(kind) => format!(
                        "lt_fixed_{}_eq({left}, {right})",
                        crate::c_fixed_name(*kind)
                    ),
                    Ty::Text(kind) => {
                        format!("lt_{}_eq({left}, {right})", crate::c_text_name(*kind))
                    }
                    Ty::Bytes => format!("lt_bytes_eq({left}, {right})"),
                    Ty::DecimalFixed { width, .. } => format!(
                        "lt_fixed_{}_eq(({left}).coef, ({right}).coef)",
                        if width.bits() == 64 { "i64" } else { "i128" }
                    ),
                    Ty::JsonNumber => format!("lt_json_number_eq({left}, {right})"),
                    _ => {
                        let mangle = self.mangle(ty);
                        format!("{}({left}, {right})", self.meta_symbol("Eq", &mangle))
                    }
                };
                if negate {
                    format!("(!({base}))")
                } else {
                    base
                }
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                if let Ty::Fixed(kind) = ty {
                    let symbol = match op {
                        BinOp::Lt => "<",
                        BinOp::Le => "<=",
                        BinOp::Gt => ">",
                        _ => ">=",
                    };
                    return format!(
                        "(lt_fixed_{}_cmp({left}, {right}) {symbol} 0)",
                        crate::c_fixed_name(*kind)
                    );
                }
                if matches!(ty, Ty::Str) {
                    unreachable!("legacy Str ordering is not produced by the language surface");
                }
                if let Ty::Text(kind) = ty {
                    let symbol = match op {
                        BinOp::Lt => "<",
                        BinOp::Le => "<=",
                        BinOp::Gt => ">",
                        _ => ">=",
                    };
                    return format!(
                        "(lt_{}_cmp({left}, {right}) {symbol} 0)",
                        crate::c_text_name(*kind)
                    );
                }
                if matches!(ty, Ty::Bytes) {
                    let symbol = match op {
                        BinOp::Lt => "<",
                        BinOp::Le => "<=",
                        BinOp::Gt => ">",
                        _ => ">=",
                    };
                    return format!("(lt_bytes_cmp({left}, {right}) {symbol} 0)");
                }
                if matches!(ty, Ty::Decimal) {
                    unreachable!("legacy Decimal ordering is not produced by the language surface");
                }
                if let Ty::DecimalFixed { width, .. } = ty {
                    let symbol = match op {
                        BinOp::Lt => "<",
                        BinOp::Le => "<=",
                        BinOp::Gt => ">",
                        _ => ">=",
                    };
                    return format!(
                        "(lt_fixed_{}_cmp(({left}).coef, ({right}).coef) {symbol} 0)",
                        if width.bits() == 64 { "i64" } else { "i128" }
                    );
                }
                if matches!(ty, Ty::JsonNumber) {
                    let symbol = match op {
                        BinOp::Lt => "<",
                        BinOp::Le => "<=",
                        BinOp::Gt => ">",
                        _ => ">=",
                    };
                    return format!("(lt_json_number_cmp({left}, {right}) {symbol} 0)");
                }
                let symbol = match op {
                    BinOp::Lt => "<",
                    BinOp::Le => "<=",
                    BinOp::Gt => ">",
                    _ => ">=",
                };
                format!("({left} {symbol} {right})")
            }
            BinOp::And => format!("({left} && {right})"),
            BinOp::Or => format!("({left} || {right})"),
        }
    }

    fn fixed_try_to(
        &mut self,
        mut prelude: Vec<String>,
        recv: &str,
        from: FixedInt,
        to: FixedInt,
        result_ty: &Ty,
    ) -> Frag {
        let option_c = self.type_ref(result_ty);
        let target_c = crate::c_fixed_type(to);
        let from_c = crate::c_fixed_type(from);
        let src = self.temp("fixed_src");
        let out = self.temp("fixed_opt_out");
        let opt = self.temp("fixed_opt");
        prelude.push(format!("{from_c} {src} = {recv};"));
        prelude.push(format!("{target_c} {out} = {{0}};"));
        prelude.push(format!("{option_c} {opt} = ({option_c}){{ .tag = 0 }};"));
        if to.bits() <= 64 && from.bits() <= 64 {
            if from.signed() {
                let canonical = self.temp("fixed_sv");
                prelude.push(format!("int64_t {canonical} = (int64_t){src};"));
                let cond = if to.signed() {
                    let (lo, hi) = c_fixed_signed_bounds(to);
                    format!("{canonical} >= {lo} && {canonical} <= {hi}")
                } else {
                    let hi = c_fixed_unsigned_max(to);
                    format!("{canonical} >= 0 && (uint64_t){canonical} <= {hi}")
                };
                prelude.push(format!("if ({cond}) {{"));
                prelude.push(format!("    {out} = ({target_c}){canonical};"));
                prelude.push(format!(
                    "    {opt} = ({option_c}){{ .tag = 1, .value = {out} }};"
                ));
                prelude.push("}".to_string());
            } else {
                let canonical = self.temp("fixed_uv");
                prelude.push(format!("uint64_t {canonical} = (uint64_t){src};"));
                let cond = if to.signed() {
                    let (_lo, hi) = c_fixed_signed_bounds(to);
                    format!("{canonical} <= (uint64_t){hi}")
                } else {
                    let hi = c_fixed_unsigned_max(to);
                    format!("{canonical} <= {hi}")
                };
                prelude.push(format!("if ({cond}) {{"));
                prelude.push(format!("    {out} = ({target_c}){canonical};"));
                prelude.push(format!(
                    "    {opt} = ({option_c}){{ .tag = 1, .value = {out} }};"
                ));
                prelude.push("}".to_string());
            }
        } else if to.bits() <= 64 {
            let prefix = if from.signed() { "i128" } else { "u128" };
            if to.signed() {
                let (lo, hi) = c_fixed_signed_bounds(to);
                let outv = self.temp("fixed_sv");
                prelude.push(format!("int64_t {outv} = 0;"));
                prelude.push(format!(
                    "if (lt_{prefix}_fits_signed({src}, {}, &{outv}) && {outv} >= {lo} && {outv} <= {hi}) {{",
                    to.bits()
                ));
                prelude.push(format!("    {out} = ({target_c}){outv};"));
                prelude.push(format!(
                    "    {opt} = ({option_c}){{ .tag = 1, .value = {out} }};"
                ));
                prelude.push("}".to_string());
            } else {
                let hi = c_fixed_unsigned_max(to);
                let outv = self.temp("fixed_uv");
                prelude.push(format!("uint64_t {outv} = 0;"));
                prelude.push(format!(
                    "if (lt_{prefix}_fits_unsigned({src}, {}, &{outv}) && {outv} <= {hi}) {{",
                    to.bits()
                ));
                prelude.push(format!("    {out} = ({target_c}){outv};"));
                prelude.push(format!(
                    "    {opt} = ({option_c}){{ .tag = 1, .value = {out} }};"
                ));
                prelude.push("}".to_string());
            }
        } else if from.bits() <= 64 {
            if to == FixedInt::I128 {
                let expr = if from.signed() {
                    format!("lt_i128_from_i64((int64_t){src})")
                } else {
                    format!("lt_i128_from_u64((uint64_t){src})")
                };
                prelude.push(format!("{out} = {expr};"));
                prelude.push(format!(
                    "{opt} = ({option_c}){{ .tag = 1, .value = {out} }};"
                ));
            } else if from.signed() {
                let sv = self.temp("fixed_sv");
                prelude.push(format!("int64_t {sv} = (int64_t){src};"));
                prelude.push(format!("if ({sv} >= 0) {{"));
                prelude.push(format!("    {out} = lt_u128_from_i64({sv});"));
                prelude.push(format!(
                    "    {opt} = ({option_c}){{ .tag = 1, .value = {out} }};"
                ));
                prelude.push("}".to_string());
            } else {
                prelude.push(format!("{out} = lt_u128_from_u64((uint64_t){src});"));
                prelude.push(format!(
                    "{opt} = ({option_c}){{ .tag = 1, .value = {out} }};"
                ));
            }
        } else if from == to {
            prelude.push(format!("{out} = {src};"));
            prelude.push(format!(
                "{opt} = ({option_c}){{ .tag = 1, .value = {out} }};"
            ));
        } else if from == FixedInt::I128 && to == FixedInt::U128 {
            prelude.push(format!("if (({src}.hi >> 63) == 0) {{"));
            prelude.push(format!("    {out}.lo = {src}.lo; {out}.hi = {src}.hi;"));
            prelude.push(format!(
                "    {opt} = ({option_c}){{ .tag = 1, .value = {out} }};"
            ));
            prelude.push("}".to_string());
        } else {
            prelude.push(format!("if ({src}.hi < UINT64_C(0x8000000000000000)) {{"));
            prelude.push(format!("    {out}.lo = {src}.lo; {out}.hi = {src}.hi;"));
            prelude.push(format!(
                "    {opt} = ({option_c}){{ .tag = 1, .value = {out} }};"
            ));
            prelude.push("}".to_string());
        }
        Frag { prelude, code: opt }
    }

    #[allow(clippy::too_many_arguments)]
    fn fixed_endian_get(
        &mut self,
        mut prelude: Vec<String>,
        recv: &str,
        offset_expr: &str,
        bits: u16,
        signed: bool,
        little: bool,
        result_ty: &Ty,
    ) -> Frag {
        let target = fixed_int_for(bits, signed).unwrap_or(FixedInt::U8);
        let target_c = crate::c_fixed_type(target);
        let option_c = self.type_ref(result_ty);
        let bytes = self.temp("fixed_bytes");
        let offset = self.temp("fixed_off");
        let out = self.temp("fixed_out");
        let opt = self.temp("fixed_opt");
        prelude.push(format!("lt_bytes {bytes} = {recv};"));
        prelude.push(format!("uint64_t {offset} = (uint64_t)({offset_expr});"));
        let width = bits / 8;
        if target.bits() <= 64 {
            let raw = self.temp("fixed_raw");
            prelude.push(format!("{target_c} {out} = ({target_c})0;"));
            prelude.push(format!("{option_c} {opt} = ({option_c}){{ .tag = 0 }};"));
            prelude.push(format!(
                "if ({offset} <= (uint64_t){bytes}.len && {width}ULL <= (uint64_t){bytes}.len - {offset}) {{"
            ));
            prelude.push(format!("    uint64_t {raw} = 0;"));
            prelude.push(format!(
                "    for (size_t fixed_i = 0; fixed_i < {width}; fixed_i++) {{"
            ));
            if little {
                prelude.push(format!(
                    "        {raw} |= ((uint64_t){bytes}.data[(size_t){offset} + fixed_i]) << (8 * fixed_i);"
                ));
            } else {
                prelude.push(format!(
                    "        {raw} = ({raw} << 8) | (uint64_t){bytes}.data[(size_t){offset} + fixed_i];"
                ));
            }
            prelude.push("    }".to_string());
            if signed && bits < 64 {
                prelude.push(format!(
                    "    if (({raw} & (UINT64_C(1) << {})) != 0) {raw} |= ~UINT64_C(0) << {bits};",
                    bits - 1
                ));
            }
            let value_expr = if signed {
                format!("({target_c})(int64_t){raw}")
            } else {
                format!("({target_c}){raw}")
            };
            prelude.push(format!("    {out} = {value_expr};"));
            prelude.push(format!(
                "    {opt} = ({option_c}){{ .tag = 1, .value = {out} }};"
            ));
            prelude.push("}".to_string());
        } else {
            let raw = self.temp("fixed_raw");
            prelude.push(format!("{target_c} {out} = {{0}};"));
            prelude.push(format!("{option_c} {opt} = ({option_c}){{ .tag = 0 }};"));
            prelude.push(format!(
                "if ({offset} <= (uint64_t){bytes}.len && {width}ULL <= (uint64_t){bytes}.len - {offset}) {{"
            ));
            prelude.push(format!("    lt_u128 {raw} = {{0, 0}};"));
            prelude.push(format!(
                "    for (size_t fixed_i = 0; fixed_i < {width}; fixed_i++) {{"
            ));
            if little {
                prelude.push(format!(
                    "        size_t fixed_pos = (size_t){offset} + ({width} - 1 - fixed_i);"
                ));
            } else {
                prelude.push(format!(
                    "        size_t fixed_pos = (size_t){offset} + fixed_i;"
                ));
            }
            prelude.push(format!(
                "        uint8_t fixed_byte = {bytes}.data[fixed_pos];"
            ));
            prelude.push(format!(
                "        {raw}.hi = ({raw}.hi << 8) | ({raw}.lo >> 56); {raw}.lo = ({raw}.lo << 8) | (uint64_t)fixed_byte;"
            ));
            prelude.push("    }".to_string());
            prelude.push(format!("    {out}.lo = {raw}.lo; {out}.hi = {raw}.hi;"));
            prelude.push(format!(
                "    {opt} = ({option_c}){{ .tag = 1, .value = {out} }};"
            ));
            prelude.push("}".to_string());
        }
        Frag { prelude, code: opt }
    }

    #[allow(clippy::too_many_arguments)]
    fn fixed_endian_put(
        &mut self,
        mut prelude: Vec<String>,
        recv: &str,
        rendered: &[String],
        bits: u16,
        signed: bool,
        little: bool,
        result_ty: &Ty,
    ) -> Frag {
        let target = fixed_int_for(bits, signed).unwrap_or(FixedInt::U8);
        let target_c = crate::c_fixed_type(target);
        let option_c = self.type_ref(result_ty);
        let bytes = self.temp("fixed_bytes");
        let offset = self.temp("fixed_off");
        let value = self.temp("fixed_value");
        let opt = self.temp("fixed_opt");
        let width = bits / 8;
        prelude.push(format!("lt_bytes {bytes} = {recv};"));
        prelude.push(format!(
            "uint64_t {offset} = (uint64_t)({});",
            rendered.first().cloned().unwrap_or_default()
        ));
        prelude.push(format!(
            "{target_c} {value} = ({target_c})({});",
            rendered.get(1).cloned().unwrap_or_default()
        ));
        prelude.push(format!("{option_c} {opt} = ({option_c}){{ .tag = 0 }};"));
        prelude.push(format!(
            "if ({offset} <= (uint64_t){bytes}.len && {width}ULL <= (uint64_t){bytes}.len - {offset}) {{"
        ));
        prelude.push(format!(
            "    uint8_t *fixed_data = (uint8_t *)lt_alloc({bytes}.len == 0 ? 1 : {bytes}.len);"
        ));
        prelude.push(format!(
            "    for (size_t fixed_i = 0; fixed_i < {bytes}.len; fixed_i++) fixed_data[fixed_i] = {bytes}.data[fixed_i];"
        ));
        if target.bits() <= 64 {
            let raw = self.temp("fixed_raw");
            prelude.push(format!("    uint64_t {raw} = (uint64_t){value};"));
            prelude.push(format!(
                "    for (size_t fixed_i = 0; fixed_i < {width}; fixed_i++) {{"
            ));
            prelude.push(format!(
                "        uint8_t fixed_byte = (uint8_t)({raw} & 0xFFU);"
            ));
            prelude.push(format!("        {raw} >>= 8;"));
            if little {
                prelude.push(format!(
                    "        fixed_data[(size_t){offset} + fixed_i] = fixed_byte;"
                ));
            } else {
                prelude.push(format!(
                    "        fixed_data[(size_t){offset} + ({width} - 1 - fixed_i)] = fixed_byte;"
                ));
            }
            prelude.push("    }".to_string());
        } else {
            let raw = self.temp("fixed_raw");
            prelude.push(format!(
                "    lt_u128 {raw} = {{ .lo = {value}.lo, .hi = {value}.hi }};"
            ));
            prelude.push(format!(
                "    for (size_t fixed_i = 0; fixed_i < {width}; fixed_i++) {{"
            ));
            prelude.push(format!(
                "        uint8_t fixed_byte = (uint8_t)({raw}.lo & 0xFFU);"
            ));
            prelude.push(format!(
                "        {raw}.lo = ({raw}.lo >> 8) | ({raw}.hi << 56); {raw}.hi >>= 8;"
            ));
            if little {
                prelude.push(format!(
                    "        fixed_data[(size_t){offset} + fixed_i] = fixed_byte;"
                ));
            } else {
                prelude.push(format!(
                    "        fixed_data[(size_t){offset} + ({width} - 1 - fixed_i)] = fixed_byte;"
                ));
            }
            prelude.push("    }".to_string());
        }
        prelude.push(format!(
            "    lt_bytes fixed_new = {{ .data = fixed_data, .len = {bytes}.len }};"
        ));
        prelude.push(format!(
            "    {opt} = ({option_c}){{ .tag = 1, .value = fixed_new }};"
        ));
        prelude.push("}".to_string());
        Frag { prelude, code: opt }
    }

    fn expr_ty_from_rendered(&self, _rendered: &[String], _recv_ty: &Ty) -> Option<Ty> {
        None
    }

    fn temp(&mut self, prefix: &str) -> String {
        let base = temp_name(prefix);
        if self.used_temps.insert(base.to_string()) {
            return base.to_string();
        }
        let mut suffix = 2usize;
        loop {
            let candidate = format!("{base}_{suffix}");
            if self.used_temps.insert(candidate.clone()) {
                return candidate;
            }
            suffix += 1;
        }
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
        let ty = self.resolve(ty);
        let pad = "    ".repeat(level);
        match &ty {
            Ty::Text(kind) => {
                if mode == BoundaryMode::Convert {
                    lines.push(format!(
                        "{pad}{target} = lt_{}_boundary({target});",
                        crate::c_text_name(*kind)
                    ));
                } else {
                    lines.push(format!(
                        "{pad}lt_validate_{}({target});",
                        crate::c_text_name(*kind)
                    ));
                }
            }
            Ty::JsonNumber => {
                lines.push(format!("{pad}lt_validate_json_number({target});"));
            }
            Ty::Generic(_) => {
                unreachable!("generic api declarations are rejected for C")
            }
            Ty::Int | Ty::Decimal | Ty::Str => {
                unreachable!("legacy C type is not produced by the language surface")
            }
            Ty::Bool
            | Ty::Bytes
            | Ty::Fixed(_)
            | Ty::DecimalFixed { .. }
            | Ty::Unit
            | Ty::Fn(_, _)
            | Ty::FnPtr(_, _)
            | Ty::Handle(_)
            | Ty::Var(_)
            | Ty::Error => {}
            Ty::Option(inner) => {
                if self.nullable_fnptr(&ty) {
                    if matches!(**inner, Ty::Text(_)) {
                        lines.push(format!("{pad}if ({target} != NULL) {{"));
                        let tmp = self.temp("opt");
                        let inner_c = self.type_ref(inner);
                        lines.push(format!("{pad}    {inner_c} {tmp} = *({target});"));
                        let mut body = Vec::new();
                        self.emit_boundary(&mut body, inner, &tmp, mode, level + 1, stack);
                        lines.extend(body);
                        lines.push(format!("{pad}    *({target}) = {tmp};"));
                        lines.push(format!("{pad}}}"));
                    }
                } else {
                    let ctype = self.type_ref(&ty);
                    let tmp = self.temp("vopt");
                    lines.push(format!("{pad}{ctype} {tmp} = {target};"));
                    lines.push(format!("{pad}if ({tmp}.tag == 1) {{"));
                    let mut body = Vec::new();
                    self.emit_boundary(
                        &mut body,
                        inner,
                        &format!("{tmp}.value"),
                        mode,
                        level + 1,
                        stack,
                    );
                    lines.extend(body);
                    lines.push(format!("{pad}}}"));
                    lines.push(format!("{pad}{target} = {tmp};"));
                }
            }
            Ty::Result(ok, err) => {
                let ctype = self.type_ref(&ty);
                let tmp = self.temp("vres");
                lines.push(format!("{pad}{ctype} {tmp} = {target};"));
                lines.push(format!("{pad}if ({tmp}.tag == 0) {{"));
                let mut body = Vec::new();
                self.emit_boundary(&mut body, ok, &format!("{tmp}.ok"), mode, level + 1, stack);
                lines.extend(body);
                lines.push(format!("{pad}}} else {{"));
                let mut body = Vec::new();
                self.emit_boundary(
                    &mut body,
                    err,
                    &format!("{tmp}.err"),
                    mode,
                    level + 1,
                    stack,
                );
                lines.extend(body);
                lines.push(format!("{pad}}}"));
                lines.push(format!("{pad}{target} = {tmp};"));
            }
            Ty::List(inner) => {
                let tmp = self.temp("list");
                let idx = self.temp("i");
                let elem = self.temp("e");
                let elem_c = self.type_ref(inner);
                lines.push(format!("{pad}lt_list {tmp} = lt_list_copy({target});"));
                lines.push(format!(
                    "{pad}for (size_t {idx} = 0; {idx} < lt_list_len(&{tmp}); {idx}++) {{"
                ));
                lines.push(format!(
                    "{pad}    {elem_c} {elem} = *({elem_c} const *)lt_list_at(&{tmp}, {idx});"
                ));
                let mut body = Vec::new();
                self.emit_boundary(&mut body, inner, &elem, mode, level + 1, stack);
                lines.extend(body);
                lines.push(format!(
                    "{pad}    *({elem_c} *)lt_list_at(&{tmp}, {idx}) = {elem};"
                ));
                lines.push(format!("{pad}}}"));
                lines.push(format!("{pad}{target} = {tmp};"));
            }
            Ty::Array(inner, dims) => {
                let ctype = self.type_ref(&ty);
                let tmp = self.temp("arr");
                let idx = self.temp("i");
                let elem_ty = if dims.len() > 1 {
                    Ty::Array(inner.clone(), dims[1..].to_vec())
                } else {
                    (**inner).clone()
                };
                let count = dims.first().copied().unwrap_or(0);
                let mut body = Vec::new();
                let access = format!("{tmp}.v[{idx}]");
                self.emit_boundary(&mut body, &elem_ty, &access, mode, level + 1, stack);
                if !body.is_empty() {
                    lines.push(format!("{pad}{ctype} {tmp} = {target};"));
                    lines.push(format!(
                        "{pad}for (size_t {idx} = 0; {idx} < {count}; {idx}++) {{"
                    ));
                    lines.extend(body);
                    lines.push(format!("{pad}}}"));
                    lines.push(format!("{pad}{target} = {tmp};"));
                }
            }
            Ty::Map(key, value) => {
                let src = self.temp("mapsrc");
                let tmp = self.temp("map");
                let idx = self.temp("i");
                let k = self.temp("k");
                let v = self.temp("v");
                let key_c = self.type_ref(key);
                let val_c = self.type_ref(value);
                let mut body = Vec::new();
                self.emit_boundary(&mut body, key, &k, mode, level + 1, stack);
                self.emit_boundary(&mut body, value, &v, mode, level + 1, stack);
                if !body.is_empty() {
                    lines.push(format!("{pad}lt_map {src} = {target};"));
                    lines.push(format!(
                        "{pad}lt_map {tmp} = lt_map_new({src}.ksize, {src}.vsize, {src}.eq, {src}.cmp);"
                    ));
                    lines.push(format!(
                        "{pad}for (size_t {idx} = 0; {idx} < {src}.len; {idx}++) {{"
                    ));
                    lines.push(format!("{pad}    {key_c} {k} = *({key_c} const *)({src}.keys + {idx} * {src}.ksize);"));
                    lines.push(format!("{pad}    {val_c} {v} = *({val_c} const *)({src}.vals + {idx} * {src}.vsize);"));
                    lines.extend(body);
                    lines.push(format!(
                        "{pad}    {tmp} = lt_map_insert({tmp}, &{k}, &{v});"
                    ));
                    lines.push(format!("{pad}}}"));
                    lines.push(format!("{pad}{target} = {tmp};"));
                }
            }
            Ty::Set(inner) => {
                let src = self.temp("setsrc");
                let tmp = self.temp("set");
                let idx = self.temp("i");
                let e = self.temp("e");
                let elem_c = self.type_ref(inner);
                let mut body = Vec::new();
                self.emit_boundary(&mut body, inner, &e, mode, level + 1, stack);
                if !body.is_empty() {
                    lines.push(format!("{pad}lt_set {src} = {target};"));
                    lines.push(format!(
                        "{pad}lt_set {tmp} = lt_set_new({src}.elem_size, {src}.cmp);"
                    ));
                    lines.push(format!(
                        "{pad}for (size_t {idx} = 0; {idx} < {src}.len; {idx}++) {{"
                    ));
                    lines.push(format!("{pad}    {elem_c} {e} = *({elem_c} const *)({src}.data + {idx} * {src}.elem_size);"));
                    lines.extend(body);
                    lines.push(format!("{pad}    {tmp} = lt_set_insert({tmp}, &{e});"));
                    lines.push(format!("{pad}}}"));
                    lines.push(format!("{pad}{target} = {tmp};"));
                }
            }
            Ty::Dict(value) => {
                let src = self.temp("dictsrc");
                let tmp = self.temp("dict");
                let idx = self.temp("i");
                let k = self.temp("k");
                let v = self.temp("v");
                let val_c = self.type_ref(value);
                let mut body = Vec::new();
                let mut key_body = Vec::new();
                self.emit_boundary(
                    &mut key_body,
                    &Ty::Text(TextType::Utf8),
                    &k,
                    mode,
                    level + 1,
                    stack,
                );
                self.emit_boundary(&mut body, value, &v, mode, level + 1, stack);
                if !key_body.is_empty() || !body.is_empty() {
                    lines.push(format!("{pad}lt_dict {src} = {target};"));
                    lines.push(format!("{pad}lt_dict {tmp} = lt_dict_new({src}.vsize);"));
                    lines.push(format!(
                        "{pad}for (size_t {idx} = 0; {idx} < {src}.len; {idx}++) {{"
                    ));
                    lines.push(format!("{pad}    lt_utf8 {k} = {src}.keys[{idx}];"));
                    lines.extend(key_body);
                    lines.push(format!("{pad}    {val_c} {v} = *({val_c} const *)({src}.vals + {idx} * {src}.vsize);"));
                    lines.extend(body);
                    lines.push(format!(
                        "{pad}    {tmp} = lt_dict_insert({tmp}, {k}, &{v});"
                    ));
                    lines.push(format!("{pad}}}"));
                    lines.push(format!("{pad}{target} = {tmp};"));
                }
            }
            Ty::Named(name, args) => {
                if self.abi_prelude_enum_ctype(&ty).is_some() {
                    return;
                }
                if stack.contains(name) {
                    return;
                }
                stack.push(name.clone());
                if let Some(decl) = self.find_struct(name.module, &name.name).cloned() {
                    let subst: HashMap<String, Ty> = decl
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    let ctype = self.type_ref(&ty);
                    let tmp = self.temp("strct");
                    let mut body = Vec::new();
                    for fld in &decl.fields {
                        let field_ty = substitute(&fld.ty, &subst);
                        let access = format!("{tmp}.{}", field(&fld.name));
                        self.emit_boundary(&mut body, &field_ty, &access, mode, level, stack);
                    }
                    if !body.is_empty() {
                        lines.push(format!("{pad}{ctype} {tmp} = {target};"));
                        lines.extend(body);
                        lines.push(format!("{pad}{target} = {tmp};"));
                    }
                } else if let Some(decl) = self.find_enum(name.module, &name.name).cloned() {
                    let subst: HashMap<String, Ty> = decl
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    let ctype = self.type_ref(&ty);
                    let tmp = self.temp("enum");
                    let mut cases = Vec::new();
                    for (index, variant) in decl.variants.iter().enumerate() {
                        if variant.payload.is_empty() {
                            continue;
                        }
                        let mut body = Vec::new();
                        for (pos, payload) in variant.payload.iter().enumerate() {
                            let payload_ty = substitute(payload, &subst);
                            let access = if variant.payload.len() <= 1 {
                                format!("{tmp}.u.{}", field(&variant.name))
                            } else {
                                format!("{tmp}.u.{}.value{pos}", field(&variant.name))
                            };
                            self.emit_boundary(
                                &mut body,
                                &payload_ty,
                                &access,
                                mode,
                                level + 1,
                                stack,
                            );
                        }
                        if !body.is_empty() {
                            cases.push(format!("{pad}case {index}: {{"));
                            cases.extend(body);
                            cases.push(format!("{pad}    break;"));
                            cases.push(format!("{pad}}}"));
                        }
                    }
                    if !cases.is_empty() {
                        lines.push(format!("{pad}{ctype} {tmp} = {target};"));
                        lines.push(format!("{pad}switch ({tmp}.tag) {{"));
                        lines.extend(cases);
                        lines.push(format!("{pad}}}"));
                        lines.push(format!("{pad}{target} = {tmp};"));
                    }
                }
                stack.pop();
            }
        }
    }

    /// Emit recursive `Str` validation for a host value crossing `api`.
    fn emit_validation(&mut self, lines: &mut Vec<String>, ty: &Ty, expr: &str, level: usize) {
        let ty = self.resolve(ty);
        let pad = "    ".repeat(level);
        match &ty {
            Ty::Int | Ty::Decimal | Ty::Str => {
                unreachable!("legacy C type is not produced by the language surface")
            }
            Ty::Text(kind) => lines.push(format!(
                "{pad}lt_validate_{}({expr});",
                crate::c_text_name(*kind)
            )),
            Ty::DecimalFixed { .. } => {}
            Ty::JsonNumber => lines.push(format!("{pad}lt_validate_json_number({expr});")),
            Ty::Bytes
            | Ty::Fixed(_)
            | Ty::Bool
            | Ty::Unit
            | Ty::Fn(_, _)
            | Ty::FnPtr(_, _)
            | Ty::Handle(_)
            | Ty::Generic(_)
            | Ty::Var(_)
            | Ty::Error => {}
            Ty::Option(inner) => {
                if self.nullable_fnptr(&ty) {
                } else {
                    let ctype = self.type_ref(&ty);
                    let tmp = self.temp("vopt");
                    lines.push(format!("{pad}{ctype} {tmp} = {expr};"));
                    lines.push(format!("{pad}if ({tmp}.tag == 1) {{"));
                    self.emit_validation(lines, inner, &format!("{tmp}.value"), level + 1);
                    lines.push(format!("{pad}}}"));
                }
            }
            Ty::Result(ok, err) => {
                let ctype = self.type_ref(&ty);
                let tmp = self.temp("vres");
                lines.push(format!("{pad}{ctype} {tmp} = {expr};"));
                lines.push(format!("{pad}if ({tmp}.tag == 0) {{"));
                self.emit_validation(lines, ok, &format!("{tmp}.ok"), level + 1);
                lines.push(format!("{pad}}} else {{"));
                self.emit_validation(lines, err, &format!("{tmp}.err"), level + 1);
                lines.push(format!("{pad}}}"));
            }
            Ty::List(inner) => {
                let tmp = self.temp("vlist");
                let idx = self.temp("vi");
                let elem = self.temp("ve");
                let elem_c = self.type_ref(inner);
                lines.push(format!("{pad}lt_list {tmp} = {expr};"));
                lines.push(format!(
                    "{pad}for (size_t {idx} = 0; {idx} < lt_list_len(&{tmp}); {idx}++) {{"
                ));
                lines.push(format!(
                    "{pad}    {elem_c} {elem} = *({elem_c} const *)lt_list_at(&{tmp}, {idx});"
                ));
                lines.push(format!("{pad}    (void){elem};"));
                self.emit_validation(lines, inner, &elem, level + 1);
                lines.push(format!("{pad}}}"));
            }
            Ty::Array(inner, dims) => {
                let ctype = self.type_ref(&ty);
                let tmp = self.temp("varr");
                let idx = self.temp("vi");
                let count = dims.first().copied().unwrap_or(0);
                let elem_ty = if dims.len() > 1 {
                    Ty::Array(inner.clone(), dims[1..].to_vec())
                } else {
                    (**inner).clone()
                };
                let access = format!("{tmp}.v[{idx}]");
                let mut body = Vec::new();
                self.emit_validation(&mut body, &elem_ty, &access, level + 1);
                if !body.is_empty() {
                    lines.push(format!("{pad}{ctype} {tmp} = {expr};"));
                    lines.push(format!(
                        "{pad}for (size_t {idx} = 0; {idx} < {count}; {idx}++) {{"
                    ));
                    lines.extend(body);
                    lines.push(format!("{pad}}}"));
                }
            }
            Ty::Map(key, value) => {
                let tmp = self.temp("vmap");
                let idx = self.temp("vi");
                let key_t = self.temp("vk");
                let val_t = self.temp("vv");
                let key_c = self.type_ref(key);
                let val_c = self.type_ref(value);
                lines.push(format!("{pad}lt_map {tmp} = {expr};"));
                lines.push(format!(
                    "{pad}for (size_t {idx} = 0; {idx} < {tmp}.len; {idx}++) {{"
                ));
                lines.push(format!(
                    "{pad}    {key_c} {key_t} = *({key_c} const *)({tmp}.keys + {idx} * {tmp}.ksize);"
                ));
                lines.push(format!(
                    "{pad}    {val_c} {val_t} = *({val_c} const *)({tmp}.vals + {idx} * {tmp}.vsize);"
                ));
                lines.push(format!("{pad}    (void){key_t}; (void){val_t};"));
                self.emit_validation(lines, key, &key_t, level + 1);
                self.emit_validation(lines, value, &val_t, level + 1);
                lines.push(format!("{pad}}}"));
            }
            Ty::Set(inner) => {
                let tmp = self.temp("vset");
                let idx = self.temp("vi");
                let elem = self.temp("ve");
                let elem_c = self.type_ref(inner);
                lines.push(format!("{pad}lt_set {tmp} = {expr};"));
                lines.push(format!(
                    "{pad}for (size_t {idx} = 0; {idx} < {tmp}.len; {idx}++) {{"
                ));
                lines.push(format!(
                    "{pad}    {elem_c} {elem} = *({elem_c} const *)({tmp}.data + {idx} * {tmp}.elem_size);"
                ));
                lines.push(format!("{pad}    (void){elem};"));
                self.emit_validation(lines, inner, &elem, level + 1);
                lines.push(format!("{pad}}}"));
            }
            Ty::Dict(value) => {
                let tmp = self.temp("vdict");
                let idx = self.temp("vi");
                let val_t = self.temp("vv");
                let val_c = self.type_ref(value);
                lines.push(format!("{pad}lt_dict {tmp} = {expr};"));
                lines.push(format!(
                    "{pad}for (size_t {idx} = 0; {idx} < {tmp}.len; {idx}++) {{"
                ));
                lines.push(format!("{pad}    lt_validate_utf8({tmp}.keys[{idx}]);"));
                lines.push(format!(
                    "{pad}    {val_c} {val_t} = *({val_c} const *)({tmp}.vals + {idx} * {tmp}.vsize);"
                ));
                lines.push(format!("{pad}    (void){val_t};"));
                self.emit_validation(lines, value, &val_t, level + 1);
                lines.push(format!("{pad}}}"));
            }
            Ty::Named(name, args) => {
                if self.abi_prelude_enum_ctype(&ty).is_some() {
                    return;
                }
                if let Some(decl) = self.find_struct(name.module, &name.name).cloned() {
                    let subst: HashMap<String, Ty> = decl
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    let ctype = self.type_ref(&ty);
                    let tmp = self.temp("vstruct");
                    let mut body = Vec::new();
                    for field_info in &decl.fields {
                        let field_ty = substitute(&field_info.ty, &subst);
                        let access = format!("{tmp}.{}", field(&field_info.name));
                        self.emit_validation(&mut body, &field_ty, &access, level);
                    }
                    if !body.is_empty() {
                        lines.push(format!("{pad}{ctype} {tmp} = {expr};"));
                        lines.extend(body);
                    }
                } else if let Some(decl) = self.find_enum(name.module, &name.name).cloned() {
                    let subst: HashMap<String, Ty> = decl
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    let ctype = self.type_ref(&ty);
                    let tmp = self.temp("venum");
                    lines.push(format!("{pad}{ctype} {tmp} = {expr};"));
                    lines.push(format!("{pad}switch ({tmp}.tag) {{"));
                    for (index, variant) in decl.variants.iter().enumerate() {
                        if variant.payload.is_empty() {
                            continue;
                        }
                        lines.push(format!("{pad}case {index}: {{"));
                        for (pos, payload) in variant.payload.iter().enumerate() {
                            let payload_ty = substitute(payload, &subst);
                            let access = if variant.payload.len() <= 1 {
                                format!("{tmp}.u.{}", field(&variant.name))
                            } else {
                                format!("{tmp}.u.{}.value{pos}", field(&variant.name))
                            };
                            self.emit_validation(lines, &payload_ty, &access, level + 1);
                        }
                        lines.push(format!("{pad}    break;"));
                        lines.push(format!("{pad}}}"));
                    }
                    lines.push(format!("{pad}}}"));
                }
            }
        }
    }
}

fn fx_coef(code: &str, width: DecimalWidth) -> String {
    match width {
        DecimalWidth::I64 => format!("lt_i128_from_i64((int64_t)({code}).coef)"),
        DecimalWidth::I128 => format!("(({code}).coef)"),
    }
}

fn is_void_expr(expr: &IrExpr) -> bool {
    matches!(expr, IrExpr::Expect { .. } | IrExpr::Print { .. })
}

pub(crate) fn c_text_kind_of(ty: &Ty) -> Option<TextType> {
    match ty {
        Ty::Text(kind) => Some(*kind),
        _ => None,
    }
}

impl<'a> Ctx<'a> {
    fn is_unit_ty(&self, ty: &Ty) -> bool {
        matches!(self.resolve(ty), Ty::Unit)
    }

    fn bytes_literal(&mut self, value: &[u8]) -> Frag {
        if value.is_empty() {
            return Frag::plain("(lt_bytes){ .data = NULL, .len = 0 }".to_string());
        }
        let data = self.temp("bytes");
        let items = value
            .iter()
            .map(|byte| format!("0x{byte:02x}u"))
            .collect::<Vec<_>>()
            .join(", ");
        Frag {
            prelude: vec![format!("static const uint8_t {data}[] = {{ {items} }};")],
            code: format!("(lt_bytes){{ .data = {data}, .len = {} }}", value.len()),
        }
    }

    /// Render an encoded text literal. UTF-16/UTF-32 data is stored in a
    /// function-local `static const` array so returning the value cannot leave
    /// a dangling compound-literal pointer; the value itself is still built
    /// with a C compound literal.
    fn text_literal(&mut self, value: &str, kind: TextType) -> Frag {
        match kind {
            TextType::Utf16 => {
                let units: Vec<u16> = value.encode_utf16().collect();
                if units.is_empty() {
                    return Frag::plain("(lt_utf16){ .data = NULL, .len = 0 }".to_string());
                }
                let data = self.temp("u16");
                let items = units
                    .iter()
                    .map(|unit| format!("0x{unit:04x}u"))
                    .collect::<Vec<_>>()
                    .join(", ");
                Frag {
                    prelude: vec![format!("static const uint16_t {data}[] = {{ {items} }};")],
                    code: format!("(lt_utf16){{ .data = {data}, .len = {} }}", units.len()),
                }
            }
            TextType::Utf32 => {
                let scalars: Vec<u32> = value.chars().map(|ch| ch as u32).collect();
                if scalars.is_empty() {
                    return Frag::plain("(lt_utf32){ .data = NULL, .len = 0 }".to_string());
                }
                let data = self.temp("u32");
                let items = scalars
                    .iter()
                    .map(|scalar| format!("0x{scalar:04x}u"))
                    .collect::<Vec<_>>()
                    .join(", ");
                Frag {
                    prelude: vec![format!("static const uint32_t {data}[] = {{ {items} }};")],
                    code: format!("(lt_utf32){{ .data = {data}, .len = {} }}", scalars.len()),
                }
            }
            _ => Frag::plain(c_text_literal(value, kind)),
        }
    }
}

fn c_text_literal(value: &str, kind: TextType) -> String {
    let quoted = c_string(value);
    let len = value.len();
    match kind {
        TextType::Ascii => {
            format!("(lt_ascii){{ .data = (const uint8_t *){quoted}, .len = {len} }}")
        }
        TextType::Utf8 => format!("(lt_utf8){{ .data = (const uint8_t *){quoted}, .len = {len} }}"),
        TextType::Utf16 | TextType::Utf32 => {
            unreachable!("encoded literals are rendered by Ctx::text_literal")
        }
    }
}

fn c_text_unit_type(kind: TextType) -> &'static str {
    match kind {
        TextType::Ascii => "uint8_t",
        TextType::Utf16 => "uint16_t",
        TextType::Utf8 | TextType::Utf32 => "uint32_t",
    }
}

fn list_elem(ty: &Ty) -> Ty {
    match ty {
        Ty::List(inner) => inner.as_ref().clone(),
        _ => Ty::Error,
    }
}

fn set_elem(ty: &Ty) -> Ty {
    match ty {
        Ty::Set(inner) => inner.as_ref().clone(),
        _ => Ty::Error,
    }
}

fn array_elem(ty: &Ty) -> Ty {
    match ty {
        Ty::Array(inner, dims) => {
            if dims.len() > 1 {
                Ty::Array(inner.clone(), dims[1..].to_vec())
            } else {
                inner.as_ref().clone()
            }
        }
        _ => Ty::Error,
    }
}

fn dict_value(ty: &Ty) -> Ty {
    match ty {
        Ty::Dict(value) => value.as_ref().clone(),
        _ => Ty::Error,
    }
}

fn map_types(ty: &Ty) -> (Ty, Ty) {
    match ty {
        Ty::Map(key, value) => (key.as_ref().clone(), value.as_ref().clone()),
        _ => (Ty::Error, Ty::Error),
    }
}

pub(crate) fn nullable_fnptr(ty: &Ty) -> bool {
    matches!(ty, Ty::Option(inner) if matches!(**inner, Ty::FnPtr(..) | Ty::Handle(..)))
}

fn option_inner(ty: &Ty) -> Ty {
    match ty {
        Ty::Option(inner) => inner.as_ref().clone(),
        _ => Ty::Error,
    }
}

fn entry_fields(ty: &Ty) -> (String, String) {
    match ty {
        Ty::Named(name, _) => {
            if name.name == "Pair" || name.name == "Entry" {
                if name.name == "Entry" {
                    ("key".to_string(), "value".to_string())
                } else {
                    ("first".to_string(), "second".to_string())
                }
            } else {
                ("first".to_string(), "second".to_string())
            }
        }
        _ => ("first".to_string(), "second".to_string()),
    }
}

fn entry_fields_types(ty: &Ty) -> (Ty, Ty) {
    match ty {
        Ty::Named(_, args) if args.len() == 2 => (args[0].clone(), args[1].clone()),
        _ => (Ty::Error, Ty::Error),
    }
}

fn substitute(ty: &Ty, subst: &HashMap<String, Ty>) -> Ty {
    match ty {
        Ty::Generic(name) => subst.get(name).cloned().unwrap_or_else(|| ty.clone()),
        Ty::List(inner) => Ty::List(Box::new(substitute(inner, subst))),
        Ty::Dict(inner) => Ty::Dict(Box::new(substitute(inner, subst))),
        Ty::Map(key, value) => Ty::Map(
            Box::new(substitute(key, subst)),
            Box::new(substitute(value, subst)),
        ),
        Ty::Set(inner) => Ty::Set(Box::new(substitute(inner, subst))),
        Ty::Array(inner, dims) => Ty::Array(Box::new(substitute(inner, subst)), dims.clone()),
        Ty::Option(inner) => Ty::Option(Box::new(substitute(inner, subst))),
        Ty::Result(ok, err) => Ty::Result(
            Box::new(substitute(ok, subst)),
            Box::new(substitute(err, subst)),
        ),
        Ty::Fn(params, ret) => Ty::Fn(
            params.iter().map(|p| substitute(p, subst)).collect(),
            Box::new(substitute(ret, subst)),
        ),
        Ty::Named(name, args) => Ty::Named(
            name.clone(),
            args.iter().map(|a| substitute(a, subst)).collect(),
        ),
        _ => ty.clone(),
    }
}

fn pattern_ty(pattern: &IrPattern) -> Ty {
    match pattern {
        IrPattern::Binding { ty, .. }
        | IrPattern::Struct { ty, .. }
        | IrPattern::Literal { ty, .. } => ty.clone(),
        _ => Ty::Error,
    }
}

/* --- free variables ---------------------------------------------------- */

fn collect_free(expr: &IrExpr, bound: &mut HashSet<String>, out: &mut BTreeSet<String>) {
    match expr {
        IrExpr::Var(name) => {
            if !bound.contains(name) {
                out.insert(name.clone());
            }
        }
        IrExpr::BindingRef { .. }
        | IrExpr::Int(_)
        | IrExpr::FixedInt { .. }
        | IrExpr::Decimal(_)
        | IrExpr::DecimalFixed { .. }
        | IrExpr::Str { .. }
        | IrExpr::Bytes { .. }
        | IrExpr::Bool(_) => {}
        IrExpr::List { items, .. } => {
            for item in items {
                collect_free(item, bound, out);
            }
        }
        IrExpr::DictLit { entries, .. } => {
            for (key, value) in entries {
                collect_free(key, bound, out);
                collect_free(value, bound, out);
            }
        }
        IrExpr::OrdCmp { left, right, .. } => {
            collect_free(left, bound, out);
            collect_free(right, bound, out);
        }
        IrExpr::CallValue { callee, args, .. } => {
            collect_free(callee, bound, out);
            for arg in args {
                collect_free(arg, bound, out);
            }
        }
        IrExpr::MapFrom { entries, .. } => collect_free(entries, bound, out),
        IrExpr::Json { args, .. } => {
            for arg in args {
                collect_free(arg, bound, out);
            }
        }
        IrExpr::EmptyCollection { .. } => {}
        IrExpr::Field { base, .. }
        | IrExpr::Upcast { value: base, .. }
        | IrExpr::WrapFnPtr { value: base, .. } => collect_free(base, bound, out),
        IrExpr::StructNew { args, .. } => {
            for (_, value) in args {
                collect_free(value, bound, out);
            }
        }
        IrExpr::NewVariant { args, .. } => {
            for arg in args {
                collect_free(arg, bound, out);
            }
        }
        IrExpr::FnCall { args, .. } => {
            for arg in args {
                collect_free(arg, bound, out);
            }
        }
        IrExpr::FnRef { .. } => {}
        IrExpr::Builtin { receiver, args, .. } => {
            collect_free(receiver, bound, out);
            for arg in args {
                collect_free(arg, bound, out);
            }
        }
        IrExpr::Expect { args, .. } => {
            for arg in args {
                collect_free(arg, bound, out);
            }
        }
        IrExpr::Print { value } => collect_free(value, bound, out),
        IrExpr::ToStr { value, .. } => collect_free(value, bound, out),
        IrExpr::Template { exprs, .. } => {
            for expr in exprs {
                collect_free(expr, bound, out);
            }
        }
        IrExpr::Try { value, .. } => collect_free(value, bound, out),
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            collect_free(cond, bound, out);
            collect_free_block(then_block, bound, out);
            if let Some(branch) = else_branch {
                match branch {
                    IrElse::Block(block) => collect_free_block(block, bound, out),
                    IrElse::If(expr) => collect_free(expr, bound, out),
                }
            }
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            collect_free(scrutinee, bound, out);
            for arm in arms {
                let mut inner = bound.clone();
                collect_pattern_bindings(&arm.pattern, &mut inner);
                if let Some(guard) = &arm.guard {
                    collect_free(guard, &mut inner, out);
                }
                collect_free_block(&arm.body, &mut inner, out);
            }
        }
        IrExpr::Bin { lhs, rhs, .. } => {
            collect_free(lhs, bound, out);
            collect_free(rhs, bound, out);
        }
        IrExpr::Un { value, .. } => collect_free(value, bound, out),
        IrExpr::Lambda { params, body, .. } => {
            let mut inner = bound.clone();
            for param in params {
                inner.insert(param.name.clone());
            }
            match body {
                IrLambdaBody::Expr(expr) => collect_free(expr, &mut inner, out),
                IrLambdaBody::Block(block) => collect_free_block(block, &mut inner, out),
            }
        }
    }
}

fn collect_free_block(block: &IrBlock, bound: &mut HashSet<String>, out: &mut BTreeSet<String>) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Let { name, value, .. } => {
                collect_free(value, bound, out);
                bound.insert(name.clone());
            }
            IrStmt::Assign { name, value } => {
                if !bound.contains(name) {
                    out.insert(name.clone());
                }
                collect_free(value, bound, out);
            }
            IrStmt::Return(value) => {
                if let Some(value) = value {
                    collect_free(value, bound, out);
                }
            }
            IrStmt::Break | IrStmt::Continue => {}
            IrStmt::For {
                var, iter, body, ..
            } => {
                collect_free(iter, bound, out);
                let mut inner = bound.clone();
                inner.insert(var.clone());
                collect_free_block(body, &mut inner, out);
            }
            IrStmt::While { cond, body } => {
                collect_free(cond, bound, out);
                collect_free_block(body, bound, out);
            }
            IrStmt::Expr(expr) => collect_free(expr, bound, out),
        }
    }
}

fn collect_pattern_bindings(pattern: &IrPattern, bound: &mut HashSet<String>) {
    match pattern {
        IrPattern::Wildcard => {}
        IrPattern::Binding { name, .. } => {
            bound.insert(name.clone());
        }
        IrPattern::Struct { fields, .. } => {
            for (_, _, pattern) in fields {
                collect_pattern_bindings(pattern, bound);
            }
        }
        IrPattern::Variant { args, .. } => {
            for pattern in args {
                collect_pattern_bindings(pattern, bound);
            }
        }
        IrPattern::Literal { .. } => {}
    }
}

impl Frag {
    fn with_ty(self, _ty: Ty) -> Self {
        self
    }
}

fn sanitize_comment(text: &str) -> String {
    text.replace(['\n', '\r'], " ").replace("*/", "* /")
}

fn c_fixed_literal(kind: FixedInt, bits: u128) -> String {
    if kind == FixedInt::I128 || kind == FixedInt::U128 {
        let lo = (bits & 0xffff_ffff_ffff_ffff) as u64;
        let hi = ((bits >> 64) & 0xffff_ffff_ffff_ffff) as u64;
        let ty = if kind == FixedInt::I128 {
            "lt_i128"
        } else {
            "lt_u128"
        };
        return format!("(({ty}){{ .lo = UINT64_C(0x{lo:016x}), .hi = UINT64_C(0x{hi:016x}) }})");
    }
    let ctype = crate::c_fixed_type(kind);
    if kind.signed() {
        if kind == FixedInt::I64 && kind.to_i128(bits) == i64::MIN as i128 {
            "INT64_MIN".to_string()
        } else {
            format!("(({ctype}){})", kind.to_i128(bits))
        }
    } else {
        format!("(({ctype})UINT64_C({}))", bits & kind.mask())
    }
}

fn c_fixed_signed_bounds(kind: FixedInt) -> (String, String) {
    if kind == FixedInt::I64 {
        return ("INT64_MIN".to_string(), "INT64_MAX".to_string());
    }
    if kind == FixedInt::I128 {
        return ("((int64_t)INT64_MIN)".to_string(), "INT64_MAX".to_string());
    }
    let bits = kind.bits();
    let half = 1i128 << (bits - 1);
    (format!("({}LL)", -half), format!("({}LL)", half - 1))
}

fn c_fixed_unsigned_max(kind: FixedInt) -> String {
    if kind == FixedInt::U64
        || kind == FixedInt::I64
        || kind == FixedInt::I128
        || kind == FixedInt::U128
    {
        return "UINT64_MAX".to_string();
    }
    format!("{}ULL", (1u128 << kind.bits()) - 1)
}

fn c_fixed_to_expr(recv: &str, from: FixedInt, to: FixedInt) -> String {
    if to.bits() <= 64 {
        let target = crate::c_fixed_type(to);
        if from.bits() <= 64 {
            format!("(({target})({recv}))")
        } else {
            format!("(({target})(({recv}).lo))")
        }
    } else {
        let target = crate::c_fixed_type(to);
        if from.bits() <= 64 {
            let prefix = if to.signed() { "i128" } else { "u128" };
            if from.signed() {
                format!("lt_{prefix}_from_i64((int64_t)({recv}))")
            } else {
                format!("lt_{prefix}_from_u64((uint64_t)({recv}))")
            }
        } else if from == to {
            format!("({recv})")
        } else {
            format!("(({target}){{ .lo = ({recv}).lo, .hi = ({recv}).hi }})")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_literals_dispatch_encoded_kinds() {
        let ascii = c_text_literal("A", TextType::Ascii);
        assert!(
            ascii.contains("lt_ascii") && ascii.contains(".len = 1"),
            "{ascii}"
        );
        let utf8 = c_text_literal("A😀", TextType::Utf8);
        assert!(
            utf8.contains("lt_utf8") && utf8.contains(".len = 5"),
            "{utf8}"
        );
    }
}
