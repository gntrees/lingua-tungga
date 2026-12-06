//! C11 emitter: plain structs, arena-backed values, package-prefixed symbols.

use std::collections::BTreeSet;
use std::path::PathBuf;

use lt_hir::{ModuleId, Ty};
use lt_ir::*;

pub const RUNTIME_H: &str = include_str!("../../../runtimes/c/runtime.h");
pub const RUNTIME_C: &str = include_str!("../../../runtimes/c/runtime.c");

#[derive(Debug, Clone)]
pub struct EmittedFile {
    pub path: PathBuf,
    pub contents: String,
}

fn package_name(module: &IrModule) -> String {
    module
        .name
        .rsplit('/')
        .next()
        .unwrap_or(&module.name)
        .to_string()
}

fn module_dir(module: &IrModule) -> String {
    format!("gen/{}", module.name)
}

fn c_ident(name: &str) -> String {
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
    if matches!(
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
    ) {
        out.push('_');
    }
    out
}

fn local(name: &str) -> String {
    format!("l_{}", c_ident(name))
}

fn field(name: &str) -> String {
    c_ident(name)
}

fn struct_symbol(package: &str, name: &str) -> String {
    format!("{}_{}", c_ident(package), name)
}

fn fn_symbol(package: &str, name: &str) -> String {
    format!("{}_{}", c_ident(package), c_ident(name))
}

fn c_string(value: &str) -> String {
    let mut out = String::from("\"");
    for byte in value.as_bytes() {
        match *byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(*byte as char),
            other => out.push_str(&format!("\\{:03o}", other)),
        }
    }
    out.push('"');
    out
}

fn float_literal(value: f64) -> String {
    if value.is_nan() {
        return "NAN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "INFINITY" } else { "-INFINITY" }.to_string();
    }
    let text = format!("{value:?}");
    if text.contains('.') || text.contains('e') || text.contains('E') {
        text
    } else {
        format!("{text}.0")
    }
}

fn int_literal(value: i64) -> String {
    if value == i64::MIN {
        "INT64_MIN".to_string()
    } else {
        format!("INT64_C({value})")
    }
}

fn expr_ty(expr: &IrExpr) -> Ty {
    match expr {
        IrExpr::Int(_) => Ty::Int,
        IrExpr::Float(_) => Ty::Float,
        IrExpr::Str(_) => Ty::Str,
        IrExpr::Bool(_) => Ty::Bool,
        IrExpr::Var(_) => Ty::Error,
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
        | IrExpr::StructNew { ty, .. }
        | IrExpr::NewVariant { ty, .. }
        | IrExpr::FnCall { ty, .. }
        | IrExpr::FnRef { ty, .. }
        | IrExpr::Builtin { ty, .. }
        | IrExpr::Math { ty, .. }
        | IrExpr::ToStr { ty, .. }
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

struct Frag {
    prelude: Vec<String>,
    code: String,
}

pub fn emit_package(program: &IrProgram) -> Vec<EmittedFile> {
    let mut files = vec![
        EmittedFile {
            path: PathBuf::from("lt_runtime.h"),
            contents: RUNTIME_H.to_string(),
        },
        EmittedFile {
            path: PathBuf::from("lt_runtime.c"),
            contents: RUNTIME_C.to_string(),
        },
        EmittedFile {
            path: PathBuf::from("lt_api.h"),
            contents: "/* Generated by Lingua Tungga. Contract helper types live here. */\n#ifndef LT_API_H\n#define LT_API_H\n#include \"lt_runtime.h\"\n#endif\n".to_string(),
        },
    ];
    let skip_prelude = !lt_ir::prelude_is_referenced(program);
    for module in &program.modules {
        if skip_prelude && module.is_root && module.name == "value" {
            continue;
        }
        files.push(EmittedFile {
            path: PathBuf::from(format!("{}/{}.h", module_dir(module), package_name(module))),
            contents: header(program, module),
        });
        files.push(EmittedFile {
            path: PathBuf::from(format!("{}/{}.c", module_dir(module), package_name(module))),
            contents: source(program, module),
        });
    }
    files.push(EmittedFile {
        path: PathBuf::from("Makefile"),
        contents: makefile(program),
    });
    files
}

pub fn emit_tests(program: &IrProgram) -> Vec<EmittedFile> {
    let mut out = String::from(
        "/* Generated by Lingua Tungga. */\n#include <stdio.h>\n#include \"lt_runtime.h\"\n",
    );
    let mut prototypes = String::new();
    let mut calls = String::new();
    for module in &program.modules {
        if module.tests.is_empty() {
            continue;
        }
        let package = package_name(module);
        out.push_str(&format!("#include \"gen/{}/{}.h\"\n", module.name, package));
        for (index, test) in module.tests.iter().enumerate() {
            let name = format!(
                "{}_{}",
                c_ident(&package),
                test_function(index, &test.title)
            );
            prototypes.push_str(&format!("void {name}(void);\n"));
            calls.push_str(&format!("    {name}();\n"));
        }
    }
    out.push('\n');
    out.push_str(&prototypes);
    out.push_str("\nint main(void) {\n");
    out.push_str(&calls);
    out.push_str("    int failures = lt_test_failures();\n");
    out.push_str("    if (failures != 0) {\n        fprintf(stderr, \"%d test(s) failed\\n\", failures);\n        return 1;\n    }\n    return 0;\n}\n");
    vec![EmittedFile {
        path: PathBuf::from("tests.c"),
        contents: out,
    }]
}

pub fn emit_usage(_program: &IrProgram) -> Vec<EmittedFile> {
    Vec::new()
}

fn header(program: &IrProgram, module: &IrModule) -> String {
    let package = package_name(module);
    let mut out = String::new();
    out.push_str("/* Generated by Lingua Tungga. Do not edit by hand. */\n");
    out.push_str(&format!(
        "#ifndef LT_PKG_{}_H\n#define LT_PKG_{}_H\n\n",
        c_ident(&package).to_uppercase(),
        c_ident(&package).to_uppercase()
    ));
    out.push_str("#include \"lt_runtime.h\"\n#include \"lt_api.h\"\n");
    let mut used = BTreeSet::new();
    for function in &module.functions {
        for param in &function.params {
            collect_modules(&param.ty, &mut used);
        }
        collect_modules(&function.ret, &mut used);
    }
    for strukt in &module.structs {
        for field_ty in &strukt.fields {
            collect_modules(&field_ty.ty, &mut used);
        }
    }
    for id in used {
        if id != module.id {
            let other = package_of(program, id);
            out.push_str(&format!(
                "#include \"gen/{}/{}.h\"\n",
                program.names[id], other
            ));
        }
    }
    out.push('\n');
    for strukt in &module.structs {
        let symbol = struct_symbol(&package, &strukt.name);
        out.push_str(&format!("typedef struct {symbol} {symbol};\n"));
    }
    for enumeration in &module.enums {
        let symbol = struct_symbol(&package, &enumeration.name);
        out.push_str(&format!("typedef struct {symbol} {symbol};\n"));
    }
    out.push('\n');
    for function in &module.functions {
        out.push_str(&format!(
            "{} {}({});\n",
            type_ref(program, &function.ret),
            fn_symbol(&package, &function.name),
            signature_params(program, function)
        ));
    }
    out.push_str("\n#endif\n");
    out
}

fn signature_params(program: &IrProgram, function: &IrFn) -> String {
    if function.params.is_empty() {
        return "void".to_string();
    }
    function
        .params
        .iter()
        .map(|param| format!("{} {}", type_ref(program, &param.ty), local(&param.name)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn collect_modules(ty: &Ty, out: &mut BTreeSet<ModuleId>) {
    match ty {
        Ty::Named(name, args) => {
            out.insert(name.module);
            for arg in args {
                collect_modules(arg, out);
            }
        }
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            collect_modules(inner, out)
        }
        Ty::Map(key, value) | Ty::Result(key, value) => {
            collect_modules(key, out);
            collect_modules(value, out);
        }
        Ty::Array(inner, _) => collect_modules(inner, out),
        Ty::Fn(params, ret) => {
            for param in params {
                collect_modules(param, out);
            }
            collect_modules(ret, out);
        }
        _ => {}
    }
}

fn type_ref(program: &IrProgram, ty: &Ty) -> String {
    match ty {
        Ty::Int => "int64_t".to_string(),
        Ty::Float => "double".to_string(),
        Ty::Bool => "bool".to_string(),
        Ty::Str => "lt_str".to_string(),
        Ty::Unit => "void".to_string(),
        Ty::Named(name, _) => struct_symbol(&package_of(program, name.module), &name.name),
        Ty::List(_)
        | Ty::Set(_)
        | Ty::Dict(_)
        | Ty::Map(_, _)
        | Ty::Option(_)
        | Ty::Result(_, _) => "void *".to_string(),
        Ty::Array(inner, dims) => {
            let mut out = type_ref(program, inner);
            for dim in dims.iter().rev() {
                out = format!("{out}[{dim}]");
            }
            out
        }
        Ty::Fn(params, ret) => {
            let args = params
                .iter()
                .map(|p| type_ref(program, p))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{} (*)({})", type_ref(program, ret), args)
        }
        Ty::Generic(name) => name.clone(),
        Ty::Var(_) | Ty::Error => "void *".to_string(),
    }
}

fn package_of(program: &IrProgram, module: ModuleId) -> String {
    program
        .modules
        .get(module)
        .map(package_name)
        .unwrap_or_else(|| "unknown".to_string())
}

fn source(program: &IrProgram, module: &IrModule) -> String {
    let package = package_name(module);
    let mut out = String::new();
    out.push_str("/* Generated by Lingua Tungga. Do not edit by hand. */\n");
    out.push_str(&format!("#include \"{}.h\"\n\n", package));
    for enumeration in &module.enums {
        emit_enum(program, module, enumeration, &mut out);
    }
    for strukt in &module.structs {
        emit_struct(program, module, strukt, &mut out);
    }
    let mut emitter = Emitter {
        program,
        module,
        temps: 0,
    };
    for function in &module.functions {
        out.push_str(&emitter.function(function));
        out.push('\n');
    }
    for (index, test) in module.tests.iter().enumerate() {
        out.push_str(&format!(
            "void {}_{}(void) {{\n",
            c_ident(&package),
            test_function(index, &test.title)
        ));
        emitter.temps = 0;
        let lines = emitter.block_lines(&test.body, 1, Tail::Plain);
        for line in lines {
            out.push_str(&line);
            out.push('\n');
        }
        out.push_str("}\n\n");
    }
    out
}

fn test_function(index: usize, title: &str) -> String {
    let mut out = format!("test_{index}");
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push('_');
            out.push(ch.to_ascii_lowercase());
        }
    }
    out
}

fn emit_enum(program: &IrProgram, module: &IrModule, decl: &IrEnum, out: &mut String) {
    let package = package_name(module);
    let symbol = struct_symbol(&package, &decl.name);
    out.push_str(&format!(
        "struct {symbol} {{\n    uint8_t tag;\n    union {{\n"
    ));
    for variant in &decl.variants {
        if variant.payload.is_empty() {
            continue;
        }
        if variant.payload.len() == 1 {
            out.push_str(&format!(
                "        {} {};\n",
                type_ref(program, &variant.payload[0]),
                c_ident(&variant.name)
            ));
        } else {
            let nested = format!("{symbol}_{}_payload", c_ident(&variant.name));
            out.push_str(&format!("        struct {nested} {{\n"));
            for (index, payload) in variant.payload.iter().enumerate() {
                out.push_str(&format!(
                    "            {} _v{};\n",
                    type_ref(program, payload),
                    index
                ));
            }
            out.push_str(&format!("        }} {};\n", c_ident(&variant.name)));
        }
    }
    out.push_str("    } u;\n};\n\n");
}

fn emit_struct(program: &IrProgram, module: &IrModule, decl: &IrStruct, out: &mut String) {
    let package = package_name(module);
    let symbol = struct_symbol(&package, &decl.name);
    if decl.fields.is_empty() {
        out.push_str(&format!("struct {symbol} {{ char _empty; }};\n\n"));
        return;
    }
    out.push_str(&format!("struct {symbol} {{\n"));
    for f in &decl.fields {
        out.push_str(&format!(
            "    {} {};\n",
            type_ref(program, &f.ty),
            field(&f.name)
        ));
    }
    out.push_str("};\n\n");
}

#[derive(Clone, Copy)]
enum Tail {
    Plain,
    Return,
}

struct Emitter<'a> {
    program: &'a IrProgram,
    module: &'a IrModule,
    temps: usize,
}

impl<'a> Emitter<'a> {
    fn temp(&mut self, prefix: &str) -> String {
        self.temps += 1;
        format!("__{prefix}{}", self.temps)
    }

    fn package(&self) -> String {
        package_name(self.module)
    }

    fn function(&mut self, function: &IrFn) -> String {
        let package = self.package();
        self.temps = 0;
        let mut out = String::new();
        out.push_str(&format!(
            "{} {}({}) {{\n",
            type_ref(self.program, &function.ret),
            fn_symbol(&package, &function.name),
            signature_params(self.program, function)
        ));
        let lines = self.block_lines(&function.body, 1, Tail::Return);
        for line in lines {
            out.push_str(&line);
            out.push('\n');
        }
        out.push_str("}\n");
        out
    }

    fn block_lines(&mut self, block: &IrBlock, level: usize, tail: Tail) -> Vec<String> {
        let mut lines = Vec::new();
        for (index, stmt) in block.stmts.iter().enumerate() {
            let last = index + 1 == block.stmts.len();
            lines.extend(self.stmt(stmt, level, if last { tail } else { Tail::Plain }));
        }
        lines
    }

    fn stmt(&mut self, stmt: &IrStmt, level: usize, tail: Tail) -> Vec<String> {
        let pad = "    ".repeat(level);
        match stmt {
            IrStmt::Let {
                name, ty, value, ..
            } => {
                let frag = self.expr(value, level);
                let mut lines = frag.prelude;
                lines.push(format!(
                    "{pad}{} {} = {};",
                    type_ref(self.program, ty),
                    local(name),
                    frag.code
                ));
                lines
            }
            IrStmt::Assign { name, value } => {
                let frag = self.expr(value, level);
                let mut lines = frag.prelude;
                lines.push(format!("{pad}{} = {};", local(name), frag.code));
                lines
            }
            IrStmt::Return(value) => match value {
                Some(value) => {
                    let frag = self.expr(value, level);
                    let mut lines = frag.prelude;
                    lines.push(format!("{pad}return {};", frag.code));
                    lines
                }
                None => vec![format!("{pad}return;")],
            },
            IrStmt::Break => vec![format!("{pad}break;")],
            IrStmt::Continue => vec![format!("{pad}continue;")],
            IrStmt::Expr(expr) => {
                let frag = self.expr(expr, level);
                let mut lines = frag.prelude;
                match tail {
                    Tail::Return => {
                        if is_void_expr(expr) || frag.code.is_empty() {
                            if !frag.code.is_empty() {
                                lines.push(format!("{pad}{};", frag.code));
                            }
                        } else {
                            lines.push(format!("{pad}return {};", frag.code));
                        }
                    }
                    Tail::Plain => {
                        if is_void_expr(expr) {
                            lines.push(format!("{pad}{};", frag.code));
                        } else {
                            lines.push(format!("{pad}(void)({});", frag.code));
                        }
                    }
                }
                lines
            }
            IrStmt::For { .. } | IrStmt::While { .. } => {
                vec![format!("{pad}/* TODO: for/while */")]
            }
        }
    }

    fn expr(&mut self, expr: &IrExpr, level: usize) -> Frag {
        let _ = level; // preludes are emitted at the statement indent for now
        match expr {
            IrExpr::Int(value) => Frag {
                prelude: Vec::new(),
                code: int_literal(*value),
            },
            IrExpr::Float(value) => Frag {
                prelude: Vec::new(),
                code: float_literal(*value),
            },
            IrExpr::Str(value) => Frag {
                prelude: Vec::new(),
                code: format!("lt_str_lit({}, {})", c_string(value), value.len()),
            },
            IrExpr::Bool(value) => Frag {
                prelude: Vec::new(),
                code: value.to_string(),
            },
            IrExpr::Var(name) => Frag {
                prelude: Vec::new(),
                code: local(name),
            },
            IrExpr::FnCall {
                module, name, args, ..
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
                let target = if *module == self.module.id {
                    fn_symbol(&self.package(), name)
                } else {
                    fn_symbol(&package_of(self.program, *module), name)
                };
                Frag {
                    prelude,
                    code: format!("{target}({})", rendered.join(", ")),
                }
            }
            IrExpr::Bin { op, lhs, rhs, ty } => {
                let left = self.expr(lhs, level);
                let right = self.expr(rhs, level);
                let mut prelude = left.prelude;
                prelude.extend(right.prelude);
                let code = self.binary(*op, &left.code, &right.code, ty);
                Frag { prelude, code }
            }
            IrExpr::Un { op, value, ty } => {
                let frag = self.expr(value, level);
                let code = match (op, ty) {
                    (UnOp::Not, _) => format!("(!({}))", frag.code),
                    (UnOp::Neg, Ty::Int) => format!("lt_ineg({})", frag.code),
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
                ..
            } => {
                let recv = self.expr(receiver, level);
                let mut prelude = recv.prelude;
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        let frag = self.expr(arg, level);
                        prelude.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                let code = self.builtin(*kind, &recv.code, recv_ty, &rendered);
                Frag { prelude, code }
            }
            IrExpr::Math { name, args, .. } => {
                let mut prelude = Vec::new();
                let rendered: Vec<String> = args
                    .iter()
                    .map(|arg| {
                        let frag = self.expr(arg, level);
                        prelude.extend(frag.prelude);
                        frag.code
                    })
                    .collect();
                let call = match name.as_str() {
                    "pi" => "lt_math_pi()".to_string(),
                    "abs" => format!("lt_math_abs({})", rendered.join(", ")),
                    "floor" => format!("lt_math_floor({})", rendered.join(", ")),
                    "ceil" => format!("lt_math_ceil({})", rendered.join(", ")),
                    "round" => format!("lt_math_round({})", rendered.join(", ")),
                    "sqrt" => format!("lt_math_sqrt({})", rendered.join(", ")),
                    "pow" => format!("lt_math_pow({})", rendered.join(", ")),
                    "min" => format!("lt_math_min({})", rendered.join(", ")),
                    "max" => format!("lt_math_max({})", rendered.join(", ")),
                    other => format!("/* unknown math {other} */ 0.0"),
                };
                Frag {
                    prelude,
                    code: call,
                }
            }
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
                let call = self.expect_call(name, tys, &rendered);
                Frag {
                    prelude,
                    code: call,
                }
            }
            IrExpr::ToStr { value, ty } => {
                let frag = self.expr(value, level);
                let code = match ty {
                    Ty::Int => format!("lt_disp_i64({})", frag.code),
                    Ty::Float => format!("lt_disp_f64({})", frag.code),
                    Ty::Bool => format!("lt_disp_bool({})", frag.code),
                    Ty::Str => frag.code.clone(),
                    _ => format!("/* TODO display {} */ lt_str_cstr(\"?\")", ty),
                };
                Frag {
                    prelude: frag.prelude,
                    code,
                }
            }
            IrExpr::Template { parts, exprs } => {
                let mut prelude = Vec::new();
                let buffer = self.temp("buf");
                prelude.push(format!("lt_buf {buffer} = lt_buf_new();"));
                for (index, part) in parts.iter().enumerate() {
                    if !part.is_empty() {
                        prelude.push(format!(
                            "lt_buf_str(&{buffer}, lt_str_lit({}, {}));",
                            c_string(part),
                            part.len()
                        ));
                    }
                    if let Some(inner) = exprs.get(index) {
                        let frag = self.expr(inner, level);
                        prelude.extend(frag.prelude);
                        prelude.push(format!(
                            "{}(&{buffer}, {});",
                            disp_fn(&expr_ty(inner)),
                            frag.code
                        ));
                    }
                }
                let result = self.temp("str");
                prelude.push(format!("lt_str {result} = lt_buf_finish(&{buffer});"));
                Frag {
                    prelude,
                    code: result,
                }
            }
            IrExpr::StructNew {
                module,
                strukt,
                args,
                ..
            } => {
                let mut prelude = Vec::new();
                let package = if *module == self.module.id {
                    self.package()
                } else {
                    package_of(self.program, *module)
                };
                let symbol = struct_symbol(&package, strukt);
                if args.is_empty() {
                    return Frag {
                        prelude,
                        code: format!("({symbol}){{0}}"),
                    };
                }
                let fields: Vec<String> = args
                    .iter()
                    .map(|(name, value)| {
                        let frag = self.expr(value, level);
                        prelude.extend(frag.prelude);
                        format!(".{} = {}", field(name), frag.code)
                    })
                    .collect();
                Frag {
                    prelude,
                    code: format!("({symbol}){{ {} }}", fields.join(", ")),
                }
            }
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
            _ => Frag {
                prelude: Vec::new(),
                code: "/* TODO: expression */ 0".to_string(),
            },
        }
    }

    fn binary(&self, op: BinOp, left: &str, right: &str, ty: &Ty) -> String {
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                if matches!(ty, Ty::Int) {
                    let function = match op {
                        BinOp::Add => "lt_iadd",
                        BinOp::Sub => "lt_isub",
                        BinOp::Mul => "lt_imul",
                        BinOp::Div => "lt_idiv",
                        _ => "lt_irem",
                    };
                    return format!("{function}({left}, {right})");
                }
                if matches!(op, BinOp::Div) {
                    return format!("lt_fdiv({left}, {right})");
                }
                if matches!(op, BinOp::Rem) {
                    return format!("lt_frem({left}, {right})");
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
                    Ty::Int | Ty::Bool => format!("({left} == {right})"),
                    Ty::Float => format!("lt_feq({left}, {right})"),
                    Ty::Str => format!("lt_str_eq({left}, {right})"),
                    _ => "/* TODO eq */ 0".to_string(),
                };
                if negate {
                    format!("(!({base}))")
                } else {
                    base
                }
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                if matches!(ty, Ty::Str) {
                    let symbol = match op {
                        BinOp::Lt => "<",
                        BinOp::Le => "<=",
                        BinOp::Gt => ">",
                        _ => ">=",
                    };
                    return format!("(lt_str_cmp({left}, {right}) {symbol} 0)");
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

    fn builtin(&self, kind: Builtin, recv: &str, recv_ty: &Ty, args: &[String]) -> String {
        let _ = recv_ty;
        match kind {
            Builtin::StrLen => format!("lt_str_len({recv})"),
            Builtin::StrSlice => format!("lt_str_slice({recv}, {})", args.join(", ")),
            Builtin::StrTrim => format!("lt_str_trim({recv})"),
            Builtin::StrLower => format!("lt_str_lower({recv})"),
            Builtin::StrUpper => format!("lt_str_upper({recv})"),
            Builtin::StrStartsWith => format!("lt_str_starts_with({recv}, {})", args.join(", ")),
            Builtin::StrEndsWith => format!("lt_str_ends_with({recv}, {})", args.join(", ")),
            Builtin::StrContains => format!("lt_str_contains({recv}, {})", args.join(", ")),
            Builtin::StrReplace => format!("lt_str_replace({recv}, {})", args.join(", ")),
            _ => format!("/* TODO builtin {:?} */ 0", kind),
        }
    }

    fn expect_call(&self, name: &str, tys: &[Ty], rendered: &[String]) -> String {
        let ty = tys.first().cloned().unwrap_or(Ty::Error);
        let where_ = "test";
        match name {
            "true" => format!(
                "lt_expect_true({}, {})",
                rendered.join(", "),
                c_string(where_)
            ),
            "false" => format!(
                "lt_expect_false({}, {})",
                rendered.join(", "),
                c_string(where_)
            ),
            "eq" | "not_equal" => {
                let equal = name == "eq";
                let function = match (&ty, equal) {
                    (Ty::Int, true) => "lt_expect_eq_i64",
                    (Ty::Int, false) => "lt_expect_ne_i64",
                    (Ty::Float, true) => "lt_expect_eq_f64",
                    (Ty::Float, false) => "lt_expect_ne_f64",
                    (Ty::Str, true) => "lt_expect_eq_str",
                    (Ty::Str, false) => "lt_expect_ne_str",
                    (Ty::Bool, true) => "lt_expect_eq_bool",
                    (Ty::Bool, false) => "lt_expect_ne_bool",
                    _ => "lt_expect_eq_i64",
                };
                format!(
                    "{function}({}, {}, {})",
                    rendered[0],
                    rendered[1],
                    c_string(where_)
                )
            }
            other => format!("/* unknown expect {other} */"),
        }
    }
}

fn disp_fn(ty: &Ty) -> &'static str {
    match ty {
        Ty::Int => "lt_buf_i64",
        Ty::Float => "lt_buf_f64",
        Ty::Bool => "lt_buf_bool",
        Ty::Str => "lt_buf_str",
        _ => "lt_buf_i64",
    }
}

fn is_void_expr(expr: &IrExpr) -> bool {
    matches!(expr, IrExpr::Expect { .. })
}

fn makefile(program: &IrProgram) -> String {
    let mut sources = String::new();
    for module in &program.modules {
        sources.push_str(&format!(
            " {}/{}.c",
            module_dir(module),
            package_name(module)
        ));
    }
    format!(
        "CC ?= cc\nAR ?= ar\nCFLAGS ?= -std=c11 -O2 -Wall -Wextra -I.\n\nall: liblt.a\n\nliblt.a:{sources}\n\t$(CC) $(CFLAGS) -c lt_runtime.c -o lt_runtime.o\n\t$(AR) rcs $@ lt_runtime.o\n\nclean:\n\trm -f liblt.a lt_runtime.o\n.PHONY: all clean\n"
    )
}
