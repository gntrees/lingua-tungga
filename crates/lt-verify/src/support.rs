//! Shared verifier helper support catalog.
//!
//! One source of truth for method arity/status and std helper module calls used
//! by the native harness generators, AST runtime, and solver classification.

use crate::ast::Package;

/// Supported receiver methods and their allowed argument counts.
pub fn method_arity(method: &str) -> Option<&'static [usize]> {
    match method {
        "len" | "keys" | "values" | "entries" | "is_some" | "is_none" | "is_ok" | "is_err"
        | "trim" | "trim_indent" | "lower" | "upper" | "chars" | "sort" | "reverse" | "pop"
        | "parse_int" | "parse_bool" | "parse" | "to_ascii" | "to_utf8" | "to_utf16"
        | "to_utf32" | "byte_len" | "utf16_len" | "lines" | "abs" | "expect_some"
        | "expect_none" | "expect_ok" | "expect_err" => Some(&[0]),
        "get"
        | "contains"
        | "contains_key"
        | "remove"
        | "union"
        | "intersect"
        | "difference"
        | "unwrap_or"
        | "push"
        | "starts_with"
        | "ends_with"
        | "split"
        | "join"
        | "concat"
        | "index_of"
        | "map"
        | "filter"
        | "any"
        | "all"
        | "sort_by"
        | "map_err"
        | "and_then"
        | "find"
        | "repeat"
        | "ok_or"
        | "or_else"
        | "unwrap_or_else"
        | "is_subset"
        | "is_superset"
        | "symmetric_difference" => Some(&[1]),
        "insert" => Some(&[1, 2]),
        "fold" | "slice" | "replace" => Some(&[2]),
        _ => None,
    }
}

pub fn is_method_supported(method: &str) -> bool {
    method_arity(method).is_some()
}

/// A supported pure std module helper call expressed as a receiver method.
#[derive(Clone, Debug)]
pub struct ModuleHelper {
    /// Standard package name owning the helper (`utf8`, `set`, `option`, ...).
    pub std_package: String,
    /// Original exported helper name.
    pub item: String,
    /// Runtime method name to dispatch on the first argument.
    pub method: String,
    /// Total argument count, including the receiver.
    pub arity: usize,
    /// True for helpers that require host-only Decimal/Bytes/JSON values.
    pub host_only: bool,
}

pub fn module_helper(std_package: &str, item: &str) -> Option<ModuleHelper> {
    let (method, arity, host_only) = match (std_package, item) {
        ("map" | "set" | "dict", "empty") => ("empty".to_string(), 0, false),
        ("map", "from") => ("from".to_string(), 1, false),
        ("int", "abs") => ("abs".to_string(), 1, false),
        ("expect", "contains") => ("contains".to_string(), 2, false),
        ("expect", name @ ("some" | "none" | "ok" | "err")) => (format!("expect_{name}"), 1, false),
        ("hex" | "base64", name @ ("encode" | "decode")) => {
            (format!("_{std_package}_{name}"), 1, true)
        }
        ("utf8", "parse_decimal") => ("parse_decimal".to_string(), 1, true),
        ("json", name @ ("parse" | "stringify" | "number")) => (name.to_string(), 1, true),
        ("json", "pretty") => ("pretty".to_string(), 2, true),
        ("decimal", name @ ("add" | "sub" | "mul" | "div" | "rem")) => (name.to_string(), 2, true),
        ("decimal", name @ ("neg" | "abs")) => (name.to_string(), 1, true),
        ("decimal", "round") => ("round".to_string(), 2, true),
        ("decimal", name @ ("add_round" | "sub_round" | "mul_round" | "div_round")) => {
            (name.to_string(), 3, true)
        }
        ("decimal", name) if name.starts_with("from_") => (name.to_string(), 1, true),
        (
            "bytes",
            name @ ("empty" | "from_utf8" | "from_ascii" | "from_utf16_le" | "from_utf16_be"
            | "from_utf32_le" | "from_utf32_be" | "to_utf8" | "to_ascii" | "to_utf16_le"
            | "to_utf16_be" | "to_utf32_le" | "to_utf32_be"),
        ) => {
            let arity = if name == "empty" { 0 } else { 1 };
            (name.to_string(), arity, true)
        }
        (
            "utf8" | "ascii" | "utf16" | "utf32" | "list" | "map" | "dict" | "set" | "array"
            | "option" | "result" | "bytes" | "decimal" | "json",
            name,
        ) => {
            let arity = method_arity(name)?[0] + 1;
            let host_only = matches!(std_package, "bytes" | "decimal" | "json")
                || matches!(name, "to_bytes" | "to_bytes_le" | "to_bytes_be");
            (name.to_string(), arity, host_only)
        }
        _ => return None,
    };
    Some(ModuleHelper {
        std_package: std_package.to_string(),
        item: item.to_string(),
        method,
        arity,
        host_only,
    })
}

fn resolve_import_binding(
    pkg: &Package,
    name: &str,
    seen: &mut Vec<*const Package>,
) -> Option<(String, String)> {
    let ptr = pkg as *const Package;
    if seen.contains(&ptr) {
        return None;
    }
    seen.push(ptr);
    for (local, dep, original) in &pkg.imported_bindings {
        if local == name {
            if is_std_package_name(&dep.name) {
                return Some((dep.name.clone(), original.clone()));
            }
            if let Some(found) = resolve_import_binding(dep, original, seen) {
                return Some(found);
            }
        }
    }
    for (local, dep) in &pkg.imports {
        if local == name {
            if is_std_package_name(&dep.name) {
                return Some((dep.name.clone(), name.to_string()));
            }
        }
    }
    None
}

fn resolve_qualified(
    pkg: &Package,
    binding: &str,
    item: &str,
    seen: &mut Vec<*const Package>,
) -> Option<(String, String)> {
    let ptr = pkg as *const Package;
    if seen.contains(&ptr) {
        return None;
    }
    seen.push(ptr);
    for (local, dep) in &pkg.imports {
        if local == binding {
            if is_std_package_name(&dep.name) {
                return Some((dep.name.clone(), item.to_string()));
            }
            for (import_local, target, original) in &dep.imported_bindings {
                if import_local == item {
                    if is_std_package_name(&target.name) {
                        return Some((target.name.clone(), original.clone()));
                    }
                    if let Some(found) = resolve_import_binding(target, original, seen) {
                        return Some(found);
                    }
                }
            }
        }
    }
    None
}

fn is_std_package_name(name: &str) -> bool {
    matches!(
        name,
        "display"
            | "int"
            | "decimal"
            | "utf8"
            | "ascii"
            | "utf16"
            | "utf32"
            | "bytes"
            | "hex"
            | "base64"
            | "list"
            | "map"
            | "dict"
            | "set"
            | "array"
            | "option"
            | "result"
            | "eq"
            | "ord"
            | "json"
            | "expect"
    )
}

/// Resolve a call path such as `utf8.byte_len`, `text.byte_size`, or a
/// selectively imported/reexported helper to its std package and exported item.
pub fn resolve_std_call(pkg: &Package, parts: &[String]) -> Option<(String, String)> {
    let mut seen = Vec::new();
    match parts {
        [binding, item] => resolve_qualified(pkg, binding, item, &mut seen),
        [local] => resolve_import_binding(pkg, local, &mut seen),
        _ => None,
    }
}

pub fn resolve_std_helper(pkg: &Package, parts: &[String]) -> Option<ModuleHelper> {
    let (std_package, item) = resolve_std_call(pkg, parts)?;
    module_helper(&std_package, &item)
}

/// Native-harness-unsupported host helpers/constructs stay explicit unknown.
pub fn is_host_only_helper(helper: &ModuleHelper) -> bool {
    helper.host_only
}

#[allow(dead_code)]
pub(crate) fn unsupported_wave1_module_call(pkg: &Package, parts: &[String]) -> bool {
    // Host-only and portable helpers are evaluated by the shared interpreter.
    let _ = (pkg, parts);
    false
}

#[allow(dead_code)]
pub(crate) fn unsupported_wave1_method(method: &str) -> bool {
    // All portable Wave 1/2 methods are supported by the shared interpreter.
    let _ = method;
    false
}
