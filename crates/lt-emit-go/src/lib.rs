//! Go backend for Lingua Tungga.

pub mod go;
mod runner;

pub use go::native_contract_type;
pub use runner::emit_runner;

use std::path::PathBuf;

use lt_ir::IrProgram;

pub const RUNTIME_CORE: &str = include_str!("../../../runtimes/go/core.go");
pub const RUNTIME_OPTION: &str = include_str!("../../../runtimes/go/option.go");
pub const RUNTIME_RESULT: &str = include_str!("../../../runtimes/go/result.go");
pub const RUNTIME_LIST: &str = include_str!("../../../runtimes/go/list.go");
pub const RUNTIME_SET: &str = include_str!("../../../runtimes/go/set.go");
pub const RUNTIME_MAP: &str = include_str!("../../../runtimes/go/map.go");
pub const RUNTIME_DICT: &str = include_str!("../../../runtimes/go/dict.go");
pub const RUNTIME_UTF8: &str = include_str!("../../../runtimes/go/utf8.go");
pub const RUNTIME_BYTES: &str = include_str!("../../../runtimes/go/bytes.go");
pub const RUNTIME_DECIMAL: &str = include_str!("../../../runtimes/go/decimal.go");
pub const RUNTIME_DECIMAL_FIXED: &str = include_str!("../../../runtimes/go/decimal_fixed.go");
pub const RUNTIME_JSON_NUMBER: &str = include_str!("../../../runtimes/go/json_number.go");
pub const RUNTIME_NUM_ERROR: &str = include_str!("../../../runtimes/go/num_error.go");
pub const RUNTIME_FIXED: &str = include_str!("../../../runtimes/go/fixed.go");
pub const RUNTIME_JSON: &str = include_str!("../../../runtimes/go/json.go");
pub const RUNTIME_EXPECT: &str = include_str!("../../../runtimes/go/expect.go");

#[derive(Debug, Clone)]
pub struct EmittedFile {
    pub path: PathBuf,
    pub contents: String,
}

fn module_dir(name: &str) -> String {
    format!("gen/{name}")
}

fn module_base(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

pub fn emit_package(program: &IrProgram) -> Vec<EmittedFile> {
    let d = lt_ir::used_domains(program);
    let skip_prelude = !lt_ir::prelude_is_referenced(program);
    let mut selected = std::collections::HashSet::new();
    selected.insert("core");
    if d.option || d.list || d.set || d.map || d.dict || d.str_ || d.json || d.bytes {
        selected.insert("option");
    }
    if d.result || d.json {
        selected.insert("result");
    }
    if d.list || d.set || d.map || d.dict || d.str_ || d.json || d.ord {
        selected.insert("list");
    }
    if d.set {
        selected.insert("set");
    }
    if d.map {
        selected.insert("map");
    }
    if d.dict || d.json {
        selected.insert("dict");
        selected.insert("map");
    }
    if d.text {
        selected.insert("utf8");
        selected.insert("option");
    }
    if d.bytes {
        selected.insert("bytes");
    }
    if d.num || d.fixed || d.decimal || d.json {
        selected.insert("num_error");
        selected.insert("option");
        selected.insert("result");
    }
    if d.fixed || d.decimal || d.json || !skip_prelude {
        selected.insert("fixed");
    }
    if d.decimal || d.json || !skip_prelude {
        selected.insert("decimal");
        selected.insert("decimal_fixed");
    }
    if d.json_number || d.json || !skip_prelude {
        selected.insert("json_number");
    }
    if d.json_number || d.json {
        selected.insert("json_number");
        selected.insert("option");
    }
    if d.json {
        selected.insert("json");
    }
    if d.expect {
        selected.insert("expect");
    }
    if !skip_prelude {
        // The prelude module emits Value/Pair/Entry and references
        // List/Dict and Decimal (Value.Decimal).
        selected.insert("list");
        selected.insert("dict");
        selected.insert("option");
        selected.insert("result");
        selected.insert("num_error");
        selected.insert("decimal");
    }
    // Transitive closure over Go runtime file dependencies.
    loop {
        let before = selected.len();
        if selected.contains("list") || selected.contains("bytes") {
            selected.insert("option");
        }
        if selected.contains("set")
            || selected.contains("map")
            || selected.contains("dict")
            || selected.contains("json")
        {
            selected.insert("list");
            selected.insert("option");
        }
        if selected.contains("json") {
            selected.insert("result");
            selected.insert("dict");
            selected.insert("list");
            selected.insert("option");
        }
        if selected.contains("dict") {
            selected.insert("map");
        }
        if selected.contains("option") {
            // `OptOkOr` constructs Result values; fixed helpers return Result.
            selected.insert("result");
        }
        if selected.contains("fixed") {
            selected.insert("result");
            selected.insert("num_error");
        }
        if selected.contains("utf8") {
            // `Utf8ParseFixed` returns 128-bit fixed values.
            selected.insert("fixed");
        }
        if selected.len() == before {
            break;
        }
    }
    let modules = [
        ("core", RUNTIME_CORE),
        ("option", RUNTIME_OPTION),
        ("result", RUNTIME_RESULT),
        ("list", RUNTIME_LIST),
        ("set", RUNTIME_SET),
        ("map", RUNTIME_MAP),
        ("dict", RUNTIME_DICT),
        ("utf8", RUNTIME_UTF8),
        ("bytes", RUNTIME_BYTES),
        ("decimal", RUNTIME_DECIMAL),
        ("decimal_fixed", RUNTIME_DECIMAL_FIXED),
        ("json_number", RUNTIME_JSON_NUMBER),
        ("num_error", RUNTIME_NUM_ERROR),
        ("fixed", RUNTIME_FIXED),
        ("json", RUNTIME_JSON),
        ("expect", RUNTIME_EXPECT),
    ];
    let mut files = vec![
        EmittedFile {
            path: PathBuf::from("go.mod"),
            contents: "module linguatungga\n\ngo 1.22\n".to_string(),
        },
        EmittedFile {
            path: PathBuf::from("gen/contract/contract.go"),
            contents: "// Generated by Lingua Tungga. Do not edit by hand.\npackage contract\n"
                .to_string(),
        },
    ];
    for (name, source) in modules {
        if selected.contains(name) {
            files.push(EmittedFile {
                path: PathBuf::from(format!("lt/{name}.go")),
                contents: source.to_string(),
            });
        }
    }

    for module in &program.modules {
        if module.is_stdlib || (skip_prelude && module.is_prelude) {
            continue;
        }
        files.push(EmittedFile {
            path: PathBuf::from(format!(
                "{}/{}.go",
                module_dir(&module.name),
                module_base(&module.name)
            )),
            contents: go::emit_module(program, module),
        });
    }

    files
}

pub fn emit_tests(program: &IrProgram) -> Vec<EmittedFile> {
    let mut files = Vec::new();
    for module in &program.modules {
        if !module.is_root {
            continue;
        }
        if let Some(contents) = go::emit_tests(program, module) {
            files.push(EmittedFile {
                path: PathBuf::from(format!(
                    "{}/{}_test.go",
                    module_dir(&module.name),
                    module_base(&module.name)
                )),
                contents,
            });
        }
    }
    files
}

pub fn emit_package_with_tests(program: &IrProgram) -> Vec<EmittedFile> {
    let mut files = emit_package(program);
    files.extend(emit_tests(program));
    files
}

/// One runnable `main` package per module: how to call it from Go.
pub fn emit_usage(program: &IrProgram) -> Vec<EmittedFile> {
    let mut files = Vec::new();
    for module in &program.modules {
        if !module.is_root {
            continue;
        }
        if let Some((bridge, contents)) = go::emit_usage(program, module) {
            if !bridge.is_empty() {
                let base = module_base(&module.name);
                files.push(EmittedFile {
                    path: PathBuf::from(format!("gen/{}/{base}_usage_bridge.go", module.name)),
                    contents: bridge,
                });
            }
            files.push(EmittedFile {
                path: PathBuf::from(format!("usage/{}/main.go", module.name)),
                contents,
            });
        }
    }
    files
}

/// Emit the library package with every declaration reachable by the host
/// runner harness (private call targets included).
pub fn emit_package_for_call(program: &IrProgram) -> Vec<EmittedFile> {
    let mut files = emit_package(program);
    let skip_prelude = !lt_ir::prelude_is_referenced(program);
    for module in &program.modules {
        if module.is_stdlib || (skip_prelude && module.is_prelude) {
            continue;
        }
        if let Some((path, contents)) = go::call_bridge_file(program, module) {
            files.push(EmittedFile {
                path: PathBuf::from(path),
                contents,
            });
        }
    }
    files
}
