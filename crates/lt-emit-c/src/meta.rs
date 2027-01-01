//! Type definitions, equality/ordering/display functions, and file assembly.

use std::collections::HashMap;

use lt_hir::types::substitute as substitute_ty;
use lt_hir::{Ty, TypeName};

use crate::{c_ident, c_string, field, package_of, Ctx, NodeDef, NodeKind};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum MetaKind {
    Eq,
    Cmp,
    Disp,
}

impl MetaKind {
    fn tag(self) -> &'static str {
        match self {
            MetaKind::Eq => "Eq",
            MetaKind::Cmp => "Cmp",
            MetaKind::Disp => "Disp",
        }
    }

    fn cb_tag(self) -> &'static str {
        match self {
            MetaKind::Eq => "EqCb",
            MetaKind::Cmp => "CmpCb",
            MetaKind::Disp => "DispCb",
        }
    }
}

impl<'a> Ctx<'a> {
    /* --- orchestration ------------------------------------------------- */

    pub(crate) fn build(&mut self) {
        self.emit_native_protos();
        let modules: Vec<usize> = self.program.modules.iter().map(|m| m.id).collect();
        for module_id in modules {
            self.current_module = module_id;
            let binding_count = self
                .find_module(module_id)
                .map(|m| m.bindings.len())
                .unwrap_or(0);
            for index in 0..binding_count {
                self.emit_binding(module_id, index);
            }
            let function_count = self
                .find_module(module_id)
                .map(|m| m.functions.len())
                .unwrap_or(0);
            for index in 0..function_count {
                let is_generic = self
                    .find_module(module_id)
                    .map(|m| !m.functions[index].generics.is_empty())
                    .unwrap_or(false);
                if !is_generic {
                    self.emit_function_by_index(module_id, index, None);
                }
            }
            self.emit_runtime_checks(module_id);
            if self.with_tests {
                let test_count = self
                    .find_module(module_id)
                    .filter(|module| module.is_root)
                    .map(|module| module.tests.len())
                    .unwrap_or(0);
                for index in 0..test_count {
                    self.emit_test(module_id, index);
                }
            }
        }
        self.drain_instances();
        // Register every api declaration even when no function uses it: the
        // contract header must describe the whole surface, not just the
        // reachable part.
        for module in &self.program.modules {
            self.current_module = module.id;
            for strukt in &module.structs {
                if strukt.is_api {
                    let ty = Ty::Named(
                        TypeName {
                            module: module.id,
                            name: strukt.name.clone(),
                        },
                        Vec::new(),
                    );
                    let _ = self.type_ref(&ty);
                }
            }
            for enumeration in &module.enums {
                if enumeration.is_api {
                    let ty = Ty::Named(
                        TypeName {
                            module: module.id,
                            name: enumeration.name.clone(),
                        },
                        Vec::new(),
                    );
                    let _ = self.type_ref(&ty);
                }
            }
        }
        loop {
            let before_nodes = self.nodes.len();
            let before_meta = self.meta_done.len();
            let before_instances = self.instances.len();
            if self.for_call {
                self.ensure_call_meta();
            }
            self.generate_all_meta();
            self.drain_instances();
            if self.nodes.len() == before_nodes
                && self.meta_done.len() == before_meta
                && self.instances.len() == before_instances
            {
                break;
            }
        }
    }

    fn drain_instances(&mut self) {
        while self.drained_instances < self.instances.len() {
            let instance = self.instances[self.drained_instances].clone();
            self.drained_instances += 1;
            let saved_subst = std::mem::take(&mut self.subst);
            let saved_module = self.current_module;
            let saved_ret = self.current_ret.clone();
            let saved_vars = std::mem::take(&mut self.var_types);
            self.subst = instance.subst.clone();
            self.current_module = instance.module;
            let text = self.emit_instance(&instance);
            self.body.push_str(&text);
            self.subst = saved_subst;
            self.current_module = saved_module;
            self.current_ret = saved_ret;
            self.var_types = saved_vars;
        }
    }

    fn generate_all_meta(&mut self) {
        // Generating one function can register a new structural type, so keep
        // going until every node has all three functions.
        loop {
            let nodes = self.nodes.clone();
            for node in &nodes {
                let ty = node.ty.clone();
                let _ = self.ensure_meta(&ty, MetaKind::Eq);
                let _ = self.ensure_meta(&ty, MetaKind::Cmp);
                let _ = self.ensure_meta(&ty, MetaKind::Disp);
                // Containers need element callbacks.
                match &node.kind {
                    NodeKind::Array { elem, .. }
                    | NodeKind::Option(elem)
                    | NodeKind::Result(elem, _)
                    | NodeKind::Closure { ret: elem, .. } => {
                        let elem = elem.clone();
                        let _ = self.callback_name(&elem, MetaKind::Eq);
                        let _ = self.callback_name(&elem, MetaKind::Cmp);
                        let _ = self.callback_name(&elem, MetaKind::Disp);
                    }
                    NodeKind::Struct { fields } => {
                        for (_, ty) in fields {
                            let ty = ty.clone();
                            let _ = self.ensure_meta(&ty, MetaKind::Eq);
                            let _ = self.ensure_meta(&ty, MetaKind::Cmp);
                            let _ = self.ensure_meta(&ty, MetaKind::Disp);
                        }
                    }
                    NodeKind::Enum { variants } => {
                        for (_, payload) in variants {
                            for ty in payload {
                                let ty = ty.clone();
                                let _ = self.ensure_meta(&ty, MetaKind::Eq);
                                let _ = self.ensure_meta(&ty, MetaKind::Cmp);
                                let _ = self.ensure_meta(&ty, MetaKind::Disp);
                            }
                        }
                    }
                    // A function pointer has no `Eq`/`Ord`/`Display`; the
                    // checker rejects those operations before emission.
                    NodeKind::FnPtr { .. } => {}
                }
            }
            // Collection types themselves are not nodes; register their
            // element callbacks for each container type used.
            let mut container_types = Vec::new();
            for node in &self.nodes {
                collect_container_tys(&node.kind, &mut container_types);
            }
            for ty in container_types {
                match &ty {
                    Ty::List(inner) | Ty::Set(inner) | Ty::Dict(inner) => {
                        let inner = (**inner).clone();
                        let _ = self.callback_name(&inner, MetaKind::Eq);
                        let _ = self.callback_name(&inner, MetaKind::Cmp);
                        let _ = self.callback_name(&inner, MetaKind::Disp);
                    }
                    Ty::Map(key, value) => {
                        for ty in [key.as_ref().clone(), value.as_ref().clone()] {
                            let _ = self.callback_name(&ty, MetaKind::Eq);
                            let _ = self.callback_name(&ty, MetaKind::Cmp);
                            let _ = self.callback_name(&ty, MetaKind::Disp);
                        }
                    }
                    _ => {}
                }
            }
            let before = self.nodes.len();
            if self.nodes.len() == before {
                break;
            }
        }
    }

    /* --- meta names ---------------------------------------------------- */

    /// A handle, or any type structurally containing one, has no `Eq`, `Ord`,
    /// or `Display`; the checker rejects those operations, and no metadata is
    /// generated for it.
    fn ty_contains_handle(&self, ty: &Ty, seen: &mut std::collections::HashSet<TypeName>) -> bool {
        let ty = self.resolve(ty);
        match &ty {
            Ty::Handle(_) => true,
            Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
                self.ty_contains_handle(inner, seen)
            }
            Ty::Array(inner, _) => self.ty_contains_handle(inner, seen),
            Ty::Map(key, value) | Ty::Result(key, value) => {
                self.ty_contains_handle(key, seen) || self.ty_contains_handle(value, seen)
            }
            Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
                params
                    .iter()
                    .any(|param| self.ty_contains_handle(param, seen))
                    || self.ty_contains_handle(ret, seen)
            }
            Ty::Named(name, args) => {
                if args.iter().any(|arg| self.ty_contains_handle(arg, seen)) {
                    return true;
                }
                if !seen.insert(name.clone()) {
                    return false;
                }
                let mut result = false;
                if let Some(module) = self.program.modules.iter().find(|m| m.id == name.module) {
                    if let Some(decl) = module.structs.iter().find(|s| s.name == name.name) {
                        let subst: HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        result = decl.fields.iter().any(|field| {
                            let field_ty = substitute_ty(&field.ty, &subst);
                            self.ty_contains_handle(&field_ty, seen)
                        });
                    } else if let Some(decl) = module.enums.iter().find(|e| e.name == name.name) {
                        let subst: HashMap<String, Ty> = decl
                            .generics
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        result = decl.variants.iter().any(|variant| {
                            variant.payload.iter().any(|payload| {
                                let payload_ty = substitute_ty(payload, &subst);
                                self.ty_contains_handle(&payload_ty, seen)
                            })
                        });
                    }
                }
                seen.remove(name);
                result
            }
            _ => false,
        }
    }

    pub(crate) fn meta_name(&mut self, ty: &Ty, kind: MetaKind) -> String {
        let ty = self.resolve(ty);
        // `Unit` has no storable value in normal emission (a `void`-parameter
        // function would not compile). For host-runner call emission, Unit can
        // appear inside containers as a byte placeholder (see runner
        // `storage_type`), so synthesize byte-based meta functions.
        if matches!(ty, Ty::Unit) {
            let mangle = self.mangle(&ty);
            let name = self.meta_symbol(kind.tag(), &mangle);
            if self.meta_done.contains(&name) {
                return name;
            }
            self.meta_done.insert(name.clone());
            let cdecl = match kind {
                MetaKind::Eq => format!("bool {name}(uint8_t a, uint8_t b)"),
                MetaKind::Cmp => format!("int {name}(uint8_t a, uint8_t b)"),
                MetaKind::Disp => format!("lt_utf8 {name}(uint8_t a)"),
            };
            self.meta_decls.push(format!("{cdecl};"));
            let body = match kind {
                MetaKind::Eq => format!("{cdecl} {{ (void)a; (void)b; return true; }}\n"),
                MetaKind::Cmp => format!("{cdecl} {{ (void)a; (void)b; return 0; }}\n"),
                MetaKind::Disp => format!("{cdecl} {{ (void)a; return lt_disp_unit(); }}\n"),
            };
            self.meta_defs.push_str(&body);
            return name;
        }
        if self.ty_contains_handle(&ty, &mut std::collections::HashSet::new()) {
            return String::new();
        }
        let mangle = self.mangle(&ty);
        let name = self.meta_symbol(kind.tag(), &mangle);
        if self.meta_done.contains(&name) {
            return name;
        }
        self.meta_done.insert(name.clone());
        let ctype = self.type_ref(&ty);
        self.meta_decls
            .push(format!("{};", meta_signature(kind, &ctype, &name)));
        let body = self.generate_meta_body(&ty, kind, &ctype, &name);
        self.meta_defs.push_str(&body);
        name
    }

    pub(crate) fn ensure_meta(&mut self, ty: &Ty, kind: MetaKind) -> String {
        self.meta_name(ty, kind)
    }

    pub(crate) fn callback_name(&mut self, ty: &Ty, kind: MetaKind) -> String {
        let ty = self.resolve(ty);
        if matches!(ty, Ty::Unit) {
            let mangle = self.mangle(&ty);
            let name = self.meta_symbol(kind.cb_tag(), &mangle);
            if self.meta_done.contains(&name) {
                return name;
            }
            self.meta_done.insert(name.clone());
            let cdecl = match kind {
                MetaKind::Eq => format!("bool {name}(const void *pa, const void *pb)"),
                MetaKind::Cmp => format!("int {name}(const void *pa, const void *pb)"),
                MetaKind::Disp => format!("lt_utf8 {name}(const void *pa)"),
            };
            self.meta_decls.push(format!("{cdecl};"));
            let body = match kind {
                MetaKind::Eq => format!("{cdecl} {{ (void)pa; (void)pb; return true; }}\n"),
                MetaKind::Cmp => format!("{cdecl} {{ (void)pa; (void)pb; return 0; }}\n"),
                MetaKind::Disp => {
                    format!("{cdecl} {{ (void)pa; return lt_disp_unit(); }}\n")
                }
            };
            self.meta_defs.push_str(&body);
            return name;
        }
        if self.ty_contains_handle(&ty, &mut std::collections::HashSet::new()) {
            return String::new();
        }
        let mangle = self.mangle(&ty);
        let name = self.meta_symbol(kind.cb_tag(), &mangle);
        if self.meta_done.contains(&name) {
            return name;
        }
        self.meta_done.insert(name.clone());
        let ctype = self.type_ref(&ty);
        let cdecl = match kind {
            MetaKind::Eq => format!("bool {name}(const void *pa, const void *pb)"),
            MetaKind::Cmp => format!("int {name}(const void *pa, const void *pb)"),
            MetaKind::Disp => format!("lt_utf8 {name}(const void *pa)"),
        };
        self.meta_decls.push(format!("{cdecl};"));
        let target = self.meta_name(&ty, kind);
        let body = match kind {
            MetaKind::Eq => format!(
                "{cdecl} {{ return {target}(*({ctype} const *)pa, *({ctype} const *)pb); }}\n"
            ),
            MetaKind::Cmp => format!(
                "{cdecl} {{ return {target}(*({ctype} const *)pa, *({ctype} const *)pb); }}\n"
            ),
            MetaKind::Disp => {
                format!("{cdecl} {{ return {target}(*({ctype} const *)pa); }}\n")
            }
        };
        self.meta_defs.push_str(&body);
        name
    }

    fn generate_meta_body(&mut self, ty: &Ty, kind: MetaKind, ctype: &str, name: &str) -> String {
        if let Some(abi_ctype) = self.abi_prelude_enum_ctype(ty) {
            return self.abi_prelude_enum_meta(ty, kind, abi_ctype, name);
        }
        match ty {
            Ty::Int | Ty::Decimal | Ty::Str => {
                unreachable!("legacy C type {ty} is not produced by the language surface")
            }
            Ty::Fixed(_)
            | Ty::DecimalFixed { .. }
            | Ty::JsonNumber
            | Ty::Bool
            | Ty::Text(_)
            | Ty::Bytes
            | Ty::Unit => self.primitive_meta(ty, kind, ctype, name),
            Ty::List(_) | Ty::Map(_, _) | Ty::Set(_) | Ty::Dict(_) => {
                self.container_meta(ty, kind, ctype, name)
            }
            Ty::Array(..)
            | Ty::Option(_)
            | Ty::Result(_, _)
            | Ty::Fn(_, _)
            | Ty::FnPtr(_, _)
            | Ty::Named(..) => {
                let key = self.mangle(&self.resolve(ty));
                let node = self
                    .node_index
                    .get(&key)
                    .map(|index| self.nodes[*index].clone());
                match node {
                    Some(node) => self.node_meta(&node, kind, name),
                    None => unsupported_meta(kind, ctype, name),
                }
            }
            _ => unsupported_meta(kind, ctype, name),
        }
    }

    fn abi_prelude_enum_meta(&self, ty: &Ty, kind: MetaKind, ctype: &str, name: &str) -> String {
        let head = meta_signature(kind, ctype, name);
        match kind {
            MetaKind::Eq => format!("{head} {{ return a == b; }}\n"),
            MetaKind::Cmp => {
                format!("{head} {{ return a < b ? -1 : (a > b ? 1 : 0); }}\n")
            }
            MetaKind::Disp => {
                let mut out = format!("{head} {{\n    switch ((int)a) {{\n");
                if let Ty::Named(named, _) = ty {
                    if let Some(decl) = self.find_enum(named.module, &named.name) {
                        for (index, variant) in decl.variants.iter().enumerate() {
                            let label = format!("{}.{}", named.name, variant.name);
                            out.push_str(&format!(
                                "        case {index}: return (lt_utf8){{ .data = (const uint8_t *)({}), .len = {} }};\n",
                                c_string(&label),
                                label.len()
                            ));
                        }
                    }
                }
                out.push_str("        default: return (lt_utf8){ .data = (const uint8_t *)\"?\", .len = 1 };\n    }\n}\n");
                out
            }
        }
    }

    fn primitive_meta(&mut self, ty: &Ty, kind: MetaKind, ctype: &str, name: &str) -> String {
        let head = meta_signature(kind, ctype, name);
        if let Ty::Fixed(kind_fixed) = ty {
            let name = crate::c_fixed_name(*kind_fixed);
            let body = match kind {
                MetaKind::Eq => format!("return lt_fixed_{name}_eq(a, b);"),
                MetaKind::Cmp => format!("return lt_fixed_{name}_cmp(a, b);"),
                MetaKind::Disp => format!("return lt_fixed_{name}_disp(a);"),
            };
            return format!("{head} {{ {body} }}\n");
        }
        if let Ty::Text(text_kind) = ty {
            let name = crate::c_text_name(*text_kind);
            let body = match kind {
                MetaKind::Eq => format!("return lt_{name}_eq(a, b);"),
                MetaKind::Cmp => format!("return lt_{name}_cmp(a, b);"),
                MetaKind::Disp => format!("return lt_disp_{name}(a);"),
            };
            return format!("{head} {{ {body} }}\n");
        }
        if let Ty::DecimalFixed { scale, width } = ty {
            let bits = width.bits();
            let suffix = if bits == 64 { "i64" } else { "i128" };
            let body = match kind {
                MetaKind::Eq => format!("return lt_fixed_{suffix}_eq(a.coef, b.coef);"),
                MetaKind::Cmp => format!("return lt_fixed_{suffix}_cmp(a.coef, b.coef);"),
                MetaKind::Disp => {
                    if bits == 64 {
                        format!("return lt_decimal_fx_disp(lt_i128_from_i64(a.coef), {scale});")
                    } else {
                        format!("return lt_decimal_fx_disp(a.coef, {scale});")
                    }
                }
            };
            return format!("{head} {{ {body} }}\n");
        }
        if matches!(ty, Ty::JsonNumber) {
            let body = match kind {
                MetaKind::Eq => "return lt_json_number_eq(a, b);".to_string(),
                MetaKind::Cmp => "return lt_json_number_cmp(a, b);".to_string(),
                MetaKind::Disp => "return lt_json_number_disp(a);".to_string(),
            };
            return format!("{head} {{ {body} }}\n");
        }
        let body = match (ty, kind) {
            (Ty::Bool, MetaKind::Eq) => "return a == b;".to_string(),
            (Ty::Bool, MetaKind::Cmp) => "return (a == b) ? 0 : (a ? 1 : -1);".to_string(),
            (Ty::Bool, MetaKind::Disp) => "return lt_disp_bool(a);".to_string(),
            (Ty::Bytes, MetaKind::Eq) => "return lt_bytes_eq(a, b);".to_string(),
            (Ty::Bytes, MetaKind::Cmp) => "return lt_bytes_cmp(a, b);".to_string(),
            (Ty::Bytes, MetaKind::Disp) => "return lt_disp_bytes(a);".to_string(),
            (Ty::Unit, MetaKind::Eq) => "return true;".to_string(),
            (Ty::Unit, MetaKind::Cmp) => "return 0;".to_string(),
            (Ty::Unit, MetaKind::Disp) => "return lt_disp_unit();".to_string(),
            _ => unreachable!("unsupported primitive meta type {ty}"),
        };
        format!("{head} {{ {body} }}\n")
    }

    fn container_meta(&mut self, ty: &Ty, kind: MetaKind, ctype: &str, name: &str) -> String {
        let head = meta_signature(kind, ctype, name);
        match (ty, kind) {
            (Ty::List(inner), MetaKind::Eq) => {
                let elem = self.type_ref(inner);
                let eq = self.callback_name(inner, MetaKind::Eq);
                format!("{head} {{ return lt_list_eq(a, b, sizeof({elem}), {eq}); }}\n")
            }
            (Ty::List(inner), MetaKind::Disp) => {
                let disp = self.callback_name(inner, MetaKind::Disp);
                format!("{head} {{ return lt_list_disp(&a, {disp}); }}\n")
            }
            (Ty::List(inner), MetaKind::Cmp) => {
                let elem = self.type_ref(inner);
                let cmp = self.callback_name(inner, MetaKind::Cmp);
                format!(
                    "{head} {{\n    size_t n = a.len < b.len ? a.len : b.len;\n    for (size_t i = 0; i < n; i++) {{\n        int c = {cmp}((const void *)(a.data + i * sizeof({elem})), (const void *)(b.data + i * sizeof({elem})));\n        if (c != 0) return c;\n    }}\n    return (a.len < b.len) ? -1 : ((a.len > b.len) ? 1 : 0);\n}}\n"
                )
            }
            (Ty::Map(key, value), MetaKind::Eq) => {
                let eq = self.callback_name(value, MetaKind::Eq);
                let _ = key;
                format!("{head} {{ return lt_map_eq(&a, &b, {eq}); }}\n")
            }
            (Ty::Map(key, value), MetaKind::Disp) => {
                let kd = self.callback_name(key, MetaKind::Disp);
                let vd = self.callback_name(value, MetaKind::Disp);
                format!("{head} {{ return lt_map_disp(&a, {kd}, {vd}); }}\n")
            }
            (Ty::Map(key, value), MetaKind::Cmp) => {
                let kc = self.callback_name(key, MetaKind::Cmp);
                let vc = self.callback_name(value, MetaKind::Cmp);
                format!("{head} {{ return lt_map_cmp(&a, &b, {kc}, {vc}); }}\n")
            }
            (Ty::Dict(value), MetaKind::Eq) => {
                let eq = self.callback_name(value, MetaKind::Eq);
                format!("{head} {{ return lt_dict_eq(&a, &b, {eq}); }}\n")
            }
            (Ty::Dict(value), MetaKind::Disp) => {
                let vd = self.callback_name(value, MetaKind::Disp);
                format!("{head} {{ return lt_dict_disp(&a, {vd}); }}\n")
            }
            (Ty::Dict(value), MetaKind::Cmp) => {
                let vc = self.callback_name(value, MetaKind::Cmp);
                format!("{head} {{ return lt_dict_cmp(&a, &b, {vc}); }}\n")
            }
            (Ty::Set(_inner), MetaKind::Eq) => {
                format!("{head} {{ (void)a; (void)b; return lt_set_eq(&a, &b); }}\n")
            }
            (Ty::Set(inner), MetaKind::Disp) => {
                let disp = self.callback_name(inner, MetaKind::Disp);
                format!("{head} {{ return lt_set_disp(&a, {disp}); }}\n")
            }
            (Ty::Set(inner), MetaKind::Cmp) => {
                let cmp = self.callback_name(inner, MetaKind::Cmp);
                format!("{head} {{ return lt_set_cmp(&a, &b, {cmp}); }}\n")
            }
            _ => unsupported_meta(kind, ctype, name),
        }
    }

    fn node_meta(&mut self, node: &NodeDef, kind: MetaKind, name: &str) -> String {
        let ctype = node.name.clone();
        let display_name = match &node.ty {
            Ty::Named(named, _) => named.name.clone(),
            _ => ctype.clone(),
        };
        let head = meta_signature(kind, &ctype, name);
        match (&node.kind, kind) {
            (NodeKind::Struct { .. }, MetaKind::Disp) => {
                if let Some(symbol) = self.display_override(&node.ty) {
                    // `to_string` replaces the generated `Type(field: …)`.
                    return format!("{head} {{ return {symbol}(a); }}\n");
                }
                let NodeKind::Struct { fields } = &node.kind else {
                    unreachable!("matched a struct")
                };
                self.struct_meta(&ctype, &display_name, fields, kind, &head)
            }
            (NodeKind::Struct { fields }, _) => {
                self.struct_meta(&ctype, &display_name, fields, kind, &head)
            }
            (NodeKind::Enum { variants }, MetaKind::Disp) => {
                if let Some(symbol) = self.display_override(&node.ty) {
                    return format!("{head} {{ return {symbol}(a); }}\n");
                }
                self.enum_meta(&ctype, &display_name, variants, kind, &head)
            }
            (NodeKind::Enum { variants }, _) => {
                self.enum_meta(&ctype, &display_name, variants, kind, &head)
            }
            (NodeKind::Array { elem, dims }, _) => {
                let total: u64 = dims.iter().product();
                let elem_ty = self.type_ref(elem);
                let eq = self.meta_name(elem, MetaKind::Eq);
                let cmp = self.meta_name(elem, MetaKind::Cmp);
                let disp = self.meta_name(elem, MetaKind::Disp);
                match kind {
                    MetaKind::Eq => format!(
                        "{head} {{\n    {elem_ty} const *pa = ({elem_ty} const *)&a.v;\n    {elem_ty} const *pb = ({elem_ty} const *)&b.v;\n    for (size_t i = 0; i < {total}; i++) {{ if (!{eq}(pa[i], pb[i])) return false; }}\n    return true;\n}}\n"
                    ),
                    MetaKind::Cmp => format!(
                        "{head} {{\n    {elem_ty} const *pa = ({elem_ty} const *)&a.v;\n    {elem_ty} const *pb = ({elem_ty} const *)&b.v;\n    for (size_t i = 0; i < {total}; i++) {{ int c = {cmp}(pa[i], pb[i]); if (c != 0) return c; }}\n    return 0;\n}}\n"
                    ),
                    MetaKind::Disp => {
                        if dims.len() > 1 {
                            let sub = Ty::Array(Box::new(elem.clone()), dims[1..].to_vec());
                            let sub_disp = self.meta_name(&sub, MetaKind::Disp);
                            format!(
                                "{head} {{\n    lt_buf buf = lt_buf_new();\n    lt_buf_cstr(&buf, \"Array(\");\n    for (size_t i = 0; i < {}; i++) {{ if (i) lt_buf_cstr(&buf, \", \"); lt_buf_utf8(&buf, {sub_disp}(a.v[i])); }}\n    lt_buf_cstr(&buf, \")\");\n    return lt_buf_finish_utf8(&buf);\n}}\n",
                                dims[0]
                            )
                        } else {
                            format!(
                                "{head} {{\n    {elem_ty} const *pa = ({elem_ty} const *)&a.v;\n    lt_buf buf = lt_buf_new();\n    lt_buf_cstr(&buf, \"Array(\");\n    for (size_t i = 0; i < {total}; i++) {{ if (i) lt_buf_cstr(&buf, \", \"); lt_buf_utf8(&buf, {disp}(pa[i])); }}\n    lt_buf_cstr(&buf, \")\");\n    return lt_buf_finish_utf8(&buf);\n}}\n"
                            )
                        }
                    }
                }
            }
            (NodeKind::Option(inner), _) => {
                if matches!(self.resolve(inner), Ty::Unit) {
                    match kind {
                        MetaKind::Eq => format!("{head} {{ return a.tag == b.tag; }}\n"),
                        MetaKind::Cmp => format!(
                            "{head} {{ if (a.tag != b.tag) return a.tag < b.tag ? -1 : 1; return 0; }}\n"
                        ),
                        MetaKind::Disp => format!(
                            "{head} {{ if (a.tag == 0) return (lt_utf8){{ .data = (const uint8_t *)\"None\", .len = 4 }}; return (lt_utf8){{ .data = (const uint8_t *)\"Some(())\", .len = 8 }}; }}\n"
                        ),
                    }
                } else {
                    let eq = self.meta_name(inner, MetaKind::Eq);
                    let cmp = self.meta_name(inner, MetaKind::Cmp);
                    let disp = self.meta_name(inner, MetaKind::Disp);
                    match kind {
                        MetaKind::Eq => format!(
                            "{head} {{ if (a.tag != b.tag) return false; if (a.tag == 0) return true; return {eq}(a.value, b.value); }}\n"
                        ),
                        MetaKind::Cmp => format!(
                            "{head} {{ if (a.tag != b.tag) return a.tag < b.tag ? -1 : 1; if (a.tag == 0) return 0; return {cmp}(a.value, b.value); }}\n"
                        ),
                        MetaKind::Disp => format!(
                            "{head} {{ if (a.tag == 0) return (lt_utf8){{ .data = (const uint8_t *)\"None\", .len = 4 }}; lt_buf buf = lt_buf_new(); lt_buf_cstr(&buf, \"Some(\"); lt_buf_utf8(&buf, {disp}(a.value)); lt_buf_cstr(&buf, \")\"); return lt_buf_finish_utf8(&buf); }}\n"
                        ),
                    }
                }
            }
            (NodeKind::Result(ok, err), _) => {
                let ok_unit = matches!(self.resolve(ok), Ty::Unit);
                let err_unit = matches!(self.resolve(err), Ty::Unit);
                if ok_unit || err_unit {
                    let ok_eq = if ok_unit {
                        "true".to_string()
                    } else {
                        let eq = self.meta_name(ok, MetaKind::Eq);
                        format!("{eq}(a.ok, b.ok)")
                    };
                    let err_eq = if err_unit {
                        "true".to_string()
                    } else {
                        let eq = self.meta_name(err, MetaKind::Eq);
                        format!("{eq}(a.err, b.err)")
                    };
                    let ok_cmp = if ok_unit {
                        "0".to_string()
                    } else {
                        let cmp = self.meta_name(ok, MetaKind::Cmp);
                        format!("{cmp}(a.ok, b.ok)")
                    };
                    let err_cmp = if err_unit {
                        "0".to_string()
                    } else {
                        let cmp = self.meta_name(err, MetaKind::Cmp);
                        format!("{cmp}(a.err, b.err)")
                    };
                    let ok_disp = if ok_unit {
                        "lt_buf_cstr(&buf, \"()\");".to_string()
                    } else {
                        let disp = self.meta_name(ok, MetaKind::Disp);
                        format!("lt_buf_utf8(&buf, {disp}(a.ok));")
                    };
                    let err_disp = if err_unit {
                        "lt_buf_cstr(&buf, \"()\");".to_string()
                    } else {
                        let disp = self.meta_name(err, MetaKind::Disp);
                        format!("lt_buf_utf8(&buf, {disp}(a.err));")
                    };
                    match kind {
                        MetaKind::Eq => format!(
                            "{head} {{ if (a.tag != b.tag) return false; return a.tag == 0 ? {ok_eq} : {err_eq}; }}\n"
                        ),
                        MetaKind::Cmp => format!(
                            "{head} {{ if (a.tag != b.tag) return a.tag < b.tag ? -1 : 1; return a.tag == 0 ? {ok_cmp} : {err_cmp}; }}\n"
                        ),
                        MetaKind::Disp => format!(
                            "{head} {{ lt_buf buf = lt_buf_new(); if (a.tag == 0) {{ lt_buf_cstr(&buf, \"Ok(\"); {ok_disp} }} else {{ lt_buf_cstr(&buf, \"Err(\"); {err_disp} }} lt_buf_cstr(&buf, \")\"); return lt_buf_finish_utf8(&buf); }}\n"
                        ),
                    }
                } else {
                    let eq_ok = self.meta_name(ok, MetaKind::Eq);
                    let eq_err = self.meta_name(err, MetaKind::Eq);
                    let cmp_ok = self.meta_name(ok, MetaKind::Cmp);
                    let cmp_err = self.meta_name(err, MetaKind::Cmp);
                    let disp_ok = self.meta_name(ok, MetaKind::Disp);
                    let disp_err = self.meta_name(err, MetaKind::Disp);
                    match kind {
                        MetaKind::Eq => format!(
                            "{head} {{ if (a.tag != b.tag) return false; return a.tag == 0 ? {eq_ok}(a.ok, b.ok) : {eq_err}(a.err, b.err); }}\n"
                        ),
                        MetaKind::Cmp => format!(
                            "{head} {{ if (a.tag != b.tag) return a.tag < b.tag ? -1 : 1; return a.tag == 0 ? {cmp_ok}(a.ok, b.ok) : {cmp_err}(a.err, b.err); }}\n"
                        ),
                        MetaKind::Disp => format!(
                            "{head} {{ lt_buf buf = lt_buf_new(); if (a.tag == 0) {{ lt_buf_cstr(&buf, \"Ok(\"); lt_buf_utf8(&buf, {disp_ok}(a.ok)); }} else {{ lt_buf_cstr(&buf, \"Err(\"); lt_buf_utf8(&buf, {disp_err}(a.err)); }} lt_buf_cstr(&buf, \")\"); return lt_buf_finish_utf8(&buf); }}\n"
                        ),
                    }
                }
            }
            (NodeKind::Closure { .. }, _) | (NodeKind::FnPtr { .. }, _) => {
                unsupported_meta(kind, &ctype, name)
            }
        }
    }

    /// The C symbol of a `to_string` receiver override on this struct, if any.
    ///
    /// The override must match the exact instantiated receiver type arguments.
    /// Generic overrides are instantiated for the receiver's type arguments so
    /// the generated display helper calls the same monomorphized symbol as a
    /// direct `v.to_string()` call.
    fn display_override(&mut self, ty: &Ty) -> Option<String> {
        let actual = self.resolve(ty);
        let Ty::Named(name, args) = &actual else {
            return None;
        };
        let candidates: Vec<_> = self
            .program
            .modules
            .iter()
            .find(|module| module.id == name.module)?
            .functions
            .iter()
            .filter(|function| {
                function.name == "to_string"
                    && function.is_receiver
                    && function.params.len() == 1
                    && matches!(
                        &function.params[0].ty,
                        Ty::Named(owner, _)
                            if owner.module == name.module && owner.name == name.name
                    )
            })
            .cloned()
            .collect();
        let actual = Ty::Named(name.clone(), args.clone());
        for function in candidates {
            let mut subst = HashMap::new();
            if !match_override_type(
                &function.params[0].ty,
                &actual,
                &function.generics,
                &mut subst,
            ) {
                continue;
            }
            if function.generics.is_empty() {
                return Some(self.function_symbol(name.module, &function));
            }
            let mut type_args = Vec::with_capacity(function.generics.len());
            let mut complete = true;
            for generic in &function.generics {
                match subst.get(generic) {
                    Some(arg) => type_args.push(arg.clone()),
                    None => {
                        complete = false;
                        break;
                    }
                }
            }
            if complete {
                return Some(self.instance_symbol(name.module, "to_string", &type_args, &function));
            }
        }
        None
    }

    fn struct_meta(
        &mut self,
        _ctype: &str,
        display_name: &str,
        fields: &[(String, Ty)],
        kind: MetaKind,
        head: &str,
    ) -> String {
        match kind {
            MetaKind::Eq => {
                if fields.is_empty() {
                    return format!("{head} {{ (void)a; (void)b; return true; }}\n");
                }
                let mut checks = Vec::new();
                for (name, ty) in fields {
                    let eq = self.meta_name(ty, MetaKind::Eq);
                    checks.push(format!("{eq}(a.{}, b.{})", field(name), field(name)));
                }
                format!("{head} {{ return {}; }}\n", checks.join(" && "))
            }
            MetaKind::Cmp => {
                if fields.is_empty() {
                    return format!("{head} {{ (void)a; (void)b; return 0; }}\n");
                }
                let mut out = format!("{head} {{\n    int c;\n");
                for (name, ty) in fields {
                    let cmp = self.meta_name(ty, MetaKind::Cmp);
                    out.push_str(&format!(
                        "    c = {cmp}(a.{}, b.{}); if (c != 0) return c;\n",
                        field(name),
                        field(name)
                    ));
                }
                out.push_str("    return 0;\n}\n");
                out
            }
            MetaKind::Disp => {
                let mut out = format!("{head} {{\n    lt_buf buf = lt_buf_new();\n");
                if fields.is_empty() {
                    out.push_str("    (void)a;\n");
                }
                out.push_str(&format!(
                    "    lt_buf_cstr(&buf, {});\n",
                    c_string(&format!("{}(", display_name))
                ));
                for (index, (name, ty)) in fields.iter().enumerate() {
                    let disp = self.meta_name(ty, MetaKind::Disp);
                    if index == 0 {
                        out.push_str(&format!(
                            "    lt_buf_cstr(&buf, {});\n",
                            c_string(&format!("{name}: "))
                        ));
                    } else {
                        out.push_str(&format!(
                            "    lt_buf_cstr(&buf, {});\n",
                            c_string(&format!(", {name}: "))
                        ));
                    }
                    out.push_str(&format!(
                        "    lt_buf_utf8(&buf, {disp}(a.{}));\n",
                        field(name)
                    ));
                }
                out.push_str(
                    "    lt_buf_cstr(&buf, \")\");\n    return lt_buf_finish_utf8(&buf);\n}\n",
                );
                out
            }
        }
    }

    fn enum_meta(
        &mut self,
        _ctype: &str,
        display_name: &str,
        variants: &[(String, Vec<Ty>)],
        kind: MetaKind,
        head: &str,
    ) -> String {
        let mut out = format!("{head} {{\n");
        match kind {
            MetaKind::Eq => {
                out.push_str("    if (a.tag != b.tag) return false;\n    switch (a.tag) {\n");
                for (index, (variant, payload)) in variants.iter().enumerate() {
                    let member = field(variant);
                    let mut checks = Vec::new();
                    for (pos, ty) in payload.iter().enumerate() {
                        let eq = self.meta_name(ty, MetaKind::Eq);
                        let (left, right) = payload_access(&member, payload.len(), pos);
                        checks.push(format!("{eq}({left}, {right})"));
                    }
                    out.push_str(&format!(
                        "        case {index}: return {};\n",
                        if checks.is_empty() {
                            "true".to_string()
                        } else {
                            checks.join(" && ")
                        }
                    ));
                }
                out.push_str("    }\n    return false;\n}\n");
            }
            MetaKind::Cmp => {
                out.push_str("    if (a.tag != b.tag) return a.tag < b.tag ? -1 : 1;\n    switch (a.tag) {\n");
                for (index, (variant, payload)) in variants.iter().enumerate() {
                    let member = field(variant);
                    out.push_str(&format!("        case {index}: {{\n"));
                    for (pos, ty) in payload.iter().enumerate() {
                        let cmp = self.meta_name(ty, MetaKind::Cmp);
                        let (left, right) = payload_access(&member, payload.len(), pos);
                        out.push_str(&format!(
                            "            int c{pos} = {cmp}({left}, {right}); if (c{pos} != 0) return c{pos};\n"
                        ));
                    }
                    out.push_str("            return 0;\n        }\n");
                }
                out.push_str("    }\n    return 0;\n}\n");
            }
            MetaKind::Disp => {
                out.push_str("    lt_buf buf = lt_buf_new();\n    switch (a.tag) {\n");
                for (index, (variant, payload)) in variants.iter().enumerate() {
                    let member = field(variant);
                    out.push_str(&format!(
                        "        case {index}:\n            lt_buf_cstr(&buf, {});\n",
                        c_string(&format!("{}.{}", display_name, variant))
                    ));
                    if !payload.is_empty() {
                        out.push_str("            lt_buf_cstr(&buf, \"(\");\n");
                        for (pos, ty) in payload.iter().enumerate() {
                            let disp = self.meta_name(ty, MetaKind::Disp);
                            if pos > 0 {
                                out.push_str("            lt_buf_cstr(&buf, \", \");\n");
                            }
                            let (value, _) = payload_access(&member, payload.len(), pos);
                            out.push_str(&format!(
                                "            lt_buf_utf8(&buf, {disp}({value}));\n"
                            ));
                        }
                        out.push_str("            lt_buf_cstr(&buf, \")\");\n");
                    }
                    out.push_str("            break;\n");
                }
                out.push_str("    }\n    return lt_buf_finish_utf8(&buf);\n}\n");
            }
        }
        out
    }

    /* --- header and source -------------------------------------------- */

    pub(crate) fn api_header(&mut self) -> String {
        let mut out = String::new();
        out.push_str("/* Generated by Lingua Tungga. Do not edit by hand. */\n");
        out.push_str("#ifndef LT_API_H\n#define LT_API_H\n\n");
        out.push_str("#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n#include \"lt_runtime.h\"\n\n");
        let mut has_handles = false;
        for module in &self.program.modules {
            for handle in &module.handles {
                let package = package_of(self.program, module.id);
                let name = crate::named_base(&package, &handle.name, true);
                out.push_str(&format!("typedef void * {name};\n"));
                has_handles = true;
            }
        }
        if has_handles {
            out.push('\n');
        }
        let ordered = self.ordered_nodes();
        for node in &ordered {
            // `FnPtr` nodes are typedefs for function pointers, not structs;
            // their forward declaration would conflict with the typedef.
            if matches!(node.kind, NodeKind::FnPtr { .. }) {
                continue;
            }
            out.push_str(&format!("typedef struct {} {};\n", node.name, node.name));
        }
        out.push('\n');
        for node in &ordered {
            out.push_str(&self.node_definition(node));
        }
        out.push('\n');
        for decl in &self.meta_decls {
            out.push_str(decl);
            out.push('\n');
        }
        out.push('\n');
        for proto in &self.protos {
            out.push_str(proto);
            out.push('\n');
        }
        out.push_str("\n#endif\n");
        out
    }

    pub(crate) fn gen_source(&self) -> String {
        let mut out = String::new();
        out.push_str("/* Generated by Lingua Tungga. Do not edit by hand. */\n");
        out.push_str("#include \"lt_api.h\"\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n\n");
        out.push_str(&self.globals);
        for def in &self.aux_defs {
            out.push_str(def);
        }
        for proto in &self.aux_protos {
            out.push_str(proto);
            out.push('\n');
        }
        out.push_str(&self.meta_defs);
        out.push_str(&self.body);
        out
    }

    pub(crate) fn makefile_with_sources(&self, extra_sources: &[String], with_abi: bool) -> String {
        let plan = self.runtime_plan();
        let mut sources = String::from(" lt_runtime.c lt_gen.c");
        let mut compile = String::new();
        let mut objects = String::new();
        let mut clean_extra = String::new();
        let mut extra_compile = String::new();
        let mut extra_objects = String::new();
        let mut extra_clean = String::new();
        let mut domain_pairs: Vec<(&str, &str)> = Vec::new();
        let mut add = |source: &'static str, object: &'static str| {
            sources.push(' ');
            sources.push_str(source);
            compile.push_str(&format!("	$(CC) $(CFLAGS) -c {source} -o {object}\n"));
            objects.push(' ');
            objects.push_str(object);
            clean_extra.push(' ');
            clean_extra.push_str(object);
            domain_pairs.push((source, object));
        };
        if plan.fixed {
            add("lt_fixed.c", "lt_fixed.o");
        }
        if plan.json {
            add("lt_json.c", "lt_json.o");
        }
        if plan.bytes {
            add("lt_bytes.c", "lt_bytes.o");
        }
        if plan.decimal {
            add("lt_decimal.c", "lt_decimal.o");
        }
        if plan.json_number {
            add("lt_json_number.c", "lt_json_number.o");
        }
        let mut native_pairs: Vec<(String, String)> = Vec::new();
        for (index, source) in extra_sources.iter().enumerate() {
            let object = format!(
                "native_{index}_{}.o",
                source
                    .chars()
                    .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
                    .collect::<String>()
            );
            sources.push(' ');
            sources.push_str(source);
            extra_compile.push_str(&format!(
                "\t$(CC) $(CFLAGS) -c \"{source}\" -o \"{object}\"\n"
            ));
            extra_objects.push(' ');
            extra_objects.push_str(&object);
            extra_clean.push(' ');
            extra_clean.push_str(&object);
            native_pairs.push((source.clone(), object));
        }
        let mut out = format!(
            "CC ?= cc\nAR ?= ar\nCFLAGS ?= -std=c11 -O2 -Wall -Wextra -I.\n\nall: liblt.a\n\nliblt.a:{sources}\n\t$(CC) $(CFLAGS) -c lt_runtime.c -o lt_runtime.o\n\t$(CC) $(CFLAGS) -c lt_gen.c -o lt_gen.o\n{compile}{extra_compile}\t$(AR) rcs $@ lt_runtime.o lt_gen.o{objects}{extra_objects}\n"
        );
        if with_abi {
            let mut abi_deps = String::from("lt_abi.c lt_runtime.c lt_abi.h lt_runtime.h");
            let mut abi_cmd_sources = String::from("lt_abi.c lt_runtime.c");
            let mut abi_objects = String::from("lt_runtime.o lt_abi.o");
            let mut rules = String::new();
            for (source, object) in &domain_pairs {
                // ABI json helpers are embedded in lt_abi.c with ABI types;
                // the native lt_json.o must not leak into liblt_abi.
                if *source == "lt_json.c" {
                    continue;
                }
                abi_deps.push(' ');
                abi_deps.push_str(source);
                abi_cmd_sources.push(' ');
                abi_cmd_sources.push_str(source);
                abi_objects.push(' ');
                abi_objects.push_str(object);
                rules.push_str(&format!(
                    "{object}: {source}\n\t$(CC) $(CFLAGS) -c {source} -o {object}\n\n"
                ));
            }
            for (source, object) in &native_pairs {
                abi_deps.push(' ');
                abi_deps.push_str(source);
                abi_cmd_sources.push_str(&format!(" \"{source}\""));
                abi_objects.push(' ');
                abi_objects.push_str(object);
                rules.push_str(&format!(
                    "{object}: {source}\n\t$(CC) $(CFLAGS) -c \"{source}\" -o \"{object}\"\n\n"
                ));
            }
            out.push_str(&format!(
                "\nlt_runtime.o: lt_runtime.c lt_runtime.h\n\t$(CC) $(CFLAGS) -c lt_runtime.c -o lt_runtime.o\n\nlt_abi.o: lt_abi.c lt_abi.h lt_runtime.h\n\t$(CC) $(CFLAGS) -c lt_abi.c -o lt_abi.o\n\n{rules}liblt_abi.a: {abi_objects}\n\t$(AR) rcs $@ $^\n\nliblt_abi.so.1: {abi_deps}\n\t$(CC) $(CFLAGS) -fPIC -shared -Wl,-soname,liblt_abi.so.1 -o $@ {abi_cmd_sources} -lm\n\nliblt_abi.so: liblt_abi.so.1\n\tln -sf liblt_abi.so.1 liblt_abi.so\n"
            ));
        }
        out.push_str(&format!(
            "\nclean:\n\trm -f liblt.a lt_runtime.o lt_gen.o{clean_extra}{extra_clean}{abi_clean}\n.PHONY: all clean\n",
            abi_clean = if with_abi {
                " lt_abi.o liblt_abi.a liblt_abi.so liblt_abi.so.1"
            } else {
                ""
            }
        ));
        out
    }

    pub(crate) fn ordered_nodes(&self) -> Vec<NodeDef> {
        let mut order = Vec::new();
        let mut state: HashMap<String, u8> = HashMap::new();
        for node in &self.nodes {
            self.visit_node(node, &mut state, &mut order);
        }
        order
    }

    fn visit_node(
        &self,
        node: &NodeDef,
        state: &mut HashMap<String, u8>,
        order: &mut Vec<NodeDef>,
    ) {
        let key = self.mangle(&node.ty);
        match state.get(&key).copied().unwrap_or(0) {
            1 => return,
            2 => return,
            _ => {}
        }
        state.insert(key.clone(), 1);
        for dep in self.node_deps(&node.kind) {
            if let Some(index) = self.node_index.get(&dep) {
                let child = self.nodes[*index].clone();
                self.visit_node(&child, state, order);
            }
        }
        state.insert(key, 2);
        order.push(node.clone());
    }

    fn node_deps(&self, kind: &NodeKind) -> Vec<String> {
        let mut out = Vec::new();
        let mut add = |ty: &Ty| {
            if let Some(name) = self.dep_node_name(ty) {
                out.push(name);
            }
        };
        match kind {
            NodeKind::Struct { fields } => {
                for (_, ty) in fields {
                    add(ty);
                }
            }
            NodeKind::Enum { variants } => {
                for (_, payload) in variants {
                    for ty in payload {
                        add(ty);
                    }
                }
            }
            NodeKind::Array { elem, dims } => {
                if dims.len() > 1 {
                    let sub = Ty::Array(Box::new(elem.clone()), dims[1..].to_vec());
                    add(&sub);
                } else {
                    add(elem);
                }
            }
            NodeKind::Option(inner) => add(inner),
            NodeKind::Result(ok, err) => {
                add(ok);
                add(err);
            }
            NodeKind::Closure { params, ret } | NodeKind::FnPtr { params, ret } => {
                for param in params {
                    add(param);
                }
                add(ret);
            }
        }
        out
    }

    fn dep_node_name(&self, ty: &Ty) -> Option<String> {
        let resolved = self.resolve(ty);
        match &resolved {
            Ty::Option(inner)
                if !self.abi_mode && matches!(**inner, Ty::FnPtr(..) | Ty::Handle(..)) =>
            {
                self.dep_node_name(inner)
            }
            Ty::Array(..)
            | Ty::Option(_)
            | Ty::Result(_, _)
            | Ty::Named(..)
            | Ty::Fn(_, _)
            | Ty::FnPtr(_, _) => {
                let key = self.mangle(&resolved);
                self.node_index.get(&key).map(|_| key)
            }
            _ => None,
        }
    }

    pub(crate) fn return_type_no_register(&self, ty: &Ty) -> String {
        if matches!(self.resolve(ty), Ty::Unit) {
            "void".to_string()
        } else {
            self.type_name_no_register(ty)
        }
    }

    pub(crate) fn node_definition(&self, node: &NodeDef) -> String {
        let name = &node.name;
        match &node.kind {
            NodeKind::Struct { fields } => {
                if fields.is_empty() {
                    return format!("struct {name} {{ char _empty; }};\n");
                }
                let mut out = format!("struct {name} {{\n");
                for (field_name, ty) in fields {
                    out.push_str(&format!(
                        "    {} {};\n",
                        self.type_name_no_register(ty),
                        field(field_name)
                    ));
                }
                out.push_str("};\n");
                out
            }
            NodeKind::Enum { variants } => {
                if variants.iter().all(|(_, payload)| payload.is_empty()) {
                    return format!("struct {name} {{ uint8_t tag; }};\n");
                }
                let mut out = format!("struct {name} {{\n    uint8_t tag;\n    union {{\n");
                for (variant, payload) in variants {
                    if payload.is_empty() {
                        continue;
                    }
                    if payload.len() == 1 {
                        out.push_str(&format!(
                            "        {} {};\n",
                            self.type_name_no_register(&payload[0]),
                            field(variant)
                        ));
                    } else {
                        out.push_str(&format!(
                            "        struct {{ {} }} {};\n",
                            payload
                                .iter()
                                .enumerate()
                                .map(|(index, ty)| format!(
                                    "{} value{};",
                                    self.type_name_no_register(ty),
                                    index
                                ))
                                .collect::<Vec<_>>()
                                .join(" "),
                            field(variant)
                        ));
                    }
                }
                out.push_str("    } u;\n};\n");
                out
            }
            NodeKind::Array { elem, dims } => {
                let inner_ty = if dims.len() > 1 {
                    let sub = Ty::Array(Box::new(elem.clone()), dims[1..].to_vec());
                    let key = self.mangle(&sub);
                    self.node_index
                        .get(&key)
                        .map(|i| self.nodes[*i].name.clone())
                        .unwrap_or_else(|| "void *".to_string())
                } else {
                    self.type_name_no_register(elem)
                };
                format!("struct {name} {{ {inner_ty} v[{}]; }};\n", dims[0])
            }
            NodeKind::Option(inner) => {
                if matches!(self.resolve(inner), Ty::Unit) {
                    format!("struct {name} {{ uint8_t tag; }};\n")
                } else {
                    format!(
                        "struct {name} {{ uint8_t tag; uint8_t _pad[7]; {} value; }};\n",
                        self.type_name_no_register(inner)
                    )
                }
            }
            NodeKind::Result(ok, err) => {
                let ok_unit = matches!(self.resolve(ok), Ty::Unit);
                let err_unit = matches!(self.resolve(err), Ty::Unit);
                if ok_unit || err_unit {
                    let mut fields = String::from("uint8_t tag;");
                    if !ok_unit {
                        fields.push_str(&format!(" {} ok;", self.type_name_no_register(ok)));
                    }
                    if !err_unit {
                        fields.push_str(&format!(" {} err;", self.type_name_no_register(err)));
                    }
                    format!("struct {name} {{ {fields} }};\n")
                } else {
                    format!(
                        "struct {name} {{ uint8_t tag; {} ok; {} err; }};\n",
                        self.type_name_no_register(ok),
                        self.type_name_no_register(err)
                    )
                }
            }
            NodeKind::Closure { params, ret } => {
                let ret_ty = self.return_type_no_register(ret);
                let mut args = String::from("void *");
                for param in params {
                    args.push_str(", ");
                    if matches!(self.resolve(param), Ty::Unit) {
                        args.push_str("uint8_t");
                    } else {
                        args.push_str(&self.type_name_no_register(param));
                    }
                }
                format!("struct {name} {{ void *env; {ret_ty} (*fn)({args}); }};\n")
            }
            NodeKind::FnPtr { params, ret } => {
                let ret_ty = self.return_type_no_register(ret);
                let args = if params.is_empty() {
                    "void".to_string()
                } else {
                    params
                        .iter()
                        .map(|param| {
                            if matches!(self.resolve(param), Ty::Unit) {
                                "uint8_t".to_string()
                            } else {
                                self.type_name_no_register(param)
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                format!("typedef {ret_ty} (*{name})({args});\n")
            }
        }
    }

    pub(crate) fn type_name_no_register(&self, ty: &Ty) -> String {
        let ty = self.resolve(ty);
        if let Some(ctype) = self.abi_prelude_enum_ctype(&ty) {
            return ctype.to_string();
        }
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
                unreachable!("legacy C type {ty} is not produced by the language surface")
            }
            Ty::Fixed(kind) => crate::c_fixed_type(*kind).to_string(),
            Ty::DecimalFixed { scale, width } => {
                format!("lt_decimal_{}_{}", scale, width.name().to_lowercase())
            }
            Ty::JsonNumber => "lt_json_number".to_string(),
            Ty::Bool => "bool".to_string(),
            Ty::Text(kind) => crate::c_text_type(*kind).to_string(),
            Ty::Bytes => "lt_bytes".to_string(),
            Ty::Unit => "uint8_t".to_string(),
            Ty::List(_) => "lt_list".to_string(),
            Ty::Map(_, _) => "lt_map".to_string(),
            Ty::Set(_) => "lt_set".to_string(),
            Ty::Dict(_) => "lt_dict".to_string(),
            Ty::Option(inner)
                if !self.abi_mode && matches!(**inner, Ty::FnPtr(..) | Ty::Handle(..)) =>
            {
                self.type_name_no_register(inner)
            }
            Ty::Array(..) | Ty::Option(_) | Ty::Result(_, _) | Ty::Fn(_, _) | Ty::FnPtr(_, _) => {
                let key = self.mangle(&ty);
                self.node_index
                    .get(&key)
                    .map(|i| self.nodes[*i].name.clone())
                    .unwrap_or_else(|| "void *".to_string())
            }
            Ty::Named(name, args) => {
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
            Ty::Generic(name) => c_ident(name),
            _ => "void *".to_string(),
        }
    }
}

/// Match a declared receiver type against a concrete instantiated type,
/// binding the function's generic parameters by exact structure.
fn match_override_type(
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
        | (Ty::Dict(a), Ty::Dict(b)) => match_override_type(a, b, generics, subst),
        (Ty::Map(ak, av), Ty::Map(bk, bv)) | (Ty::Result(ak, av), Ty::Result(bk, bv)) => {
            match_override_type(ak, bk, generics, subst)
                && match_override_type(av, bv, generics, subst)
        }
        (Ty::Array(a, da), Ty::Array(b, db)) if da == db => {
            match_override_type(a, b, generics, subst)
        }
        (Ty::Fn(ap, ar), Ty::Fn(bp, br)) | (Ty::FnPtr(ap, ar), Ty::FnPtr(bp, br))
            if ap.len() == bp.len() =>
        {
            ap.iter()
                .zip(bp.iter())
                .all(|(a, b)| match_override_type(a, b, generics, subst))
                && match_override_type(ar, br, generics, subst)
        }
        (Ty::Named(a, aa), Ty::Named(b, ba)) if a == b && aa.len() == ba.len() => aa
            .iter()
            .zip(ba.iter())
            .all(|(a, b)| match_override_type(a, b, generics, subst)),
        _ => declared == actual,
    }
}

fn meta_signature(kind: MetaKind, ctype: &str, name: &str) -> String {
    match kind {
        MetaKind::Eq => format!("bool {name}({ctype} a, {ctype} b)"),
        MetaKind::Cmp => format!("int {name}({ctype} a, {ctype} b)"),
        MetaKind::Disp => format!("lt_utf8 {name}({ctype} a)"),
    }
}

fn unsupported_meta(kind: MetaKind, ctype: &str, name: &str) -> String {
    let head = meta_signature(kind, ctype, name);
    match kind {
        MetaKind::Eq => format!("{head} {{ (void)a; (void)b; return false; }}\n"),
        MetaKind::Cmp => format!("{head} {{ (void)a; (void)b; return 0; }}\n"),
        MetaKind::Disp => {
            format!("{head} {{ (void)a; return (lt_utf8){{ .data = (const uint8_t *)\"?\", .len = 1 }}; }}\n")
        }
    }
}

fn payload_access(member: &str, payload_len: usize, pos: usize) -> (String, String) {
    if payload_len == 1 {
        (format!("a.u.{member}"), format!("b.u.{member}"))
    } else {
        (
            format!("a.u.{member}.value{pos}"),
            format!("b.u.{member}.value{pos}"),
        )
    }
}

fn collect_container_tys(kind: &NodeKind, out: &mut Vec<Ty>) {
    let mut add = |ty: &Ty| out.push(ty.clone());
    match kind {
        NodeKind::Struct { fields } => {
            for (_, ty) in fields {
                collect_containers(ty, out);
            }
        }
        NodeKind::Enum { variants } => {
            for (_, payload) in variants {
                for ty in payload {
                    collect_containers(ty, out);
                }
            }
        }
        NodeKind::Array { elem, .. } => add(elem),
        NodeKind::Option(inner) => add(inner),
        NodeKind::Result(ok, err) => {
            add(ok);
            add(err);
        }
        NodeKind::Closure { params, ret } | NodeKind::FnPtr { params, ret } => {
            for param in params {
                add(param);
            }
            add(ret);
        }
    }
}

fn collect_containers(ty: &Ty, out: &mut Vec<Ty>) {
    match ty {
        Ty::List(_) | Ty::Map(_, _) | Ty::Set(_) | Ty::Dict(_) => out.push(ty.clone()),
        Ty::Array(inner, _) | Ty::Option(inner) => collect_containers(inner, out),
        _ => {}
    }
}
