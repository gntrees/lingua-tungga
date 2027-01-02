//! Built-in `std` dependency catalog.
//!
//! The compiler ships the exported surface of each standard package here.
//! Bodies are intrinsics lowered by the existing builtin checker/emitter paths;
//! only the names, type ownership, and home-package mapping live in metadata.

/// One package in the built-in `std` dependency.
#[derive(Clone, Copy, Debug)]
pub struct StdPackage {
    pub name: &'static str,
    pub types: &'static [&'static str],
    pub functions: &'static [&'static str],
}

pub const PACKAGES: &[StdPackage] = &[
    StdPackage {
        name: "display",
        types: &[],
        functions: &["to_string"],
    },
    StdPackage {
        name: "int",
        types: &[],
        functions: &["add", "sub", "mul", "div", "rem", "neg", "abs"],
    },
    StdPackage {
        name: "decimal",
        types: &["Rounding"],
        functions: &[
            "add",
            "sub",
            "mul",
            "div",
            "rem",
            "neg",
            "abs",
            "round",
            "add_round",
            "sub_round",
            "mul_round",
            "div_round",
            "from_json_number",
        ],
    },
    StdPackage {
        name: "utf8",
        types: &[],
        functions: &[
            "len",
            "get",
            "trim",
            "trim_indent",
            "lower",
            "upper",
            "split",
            "starts_with",
            "ends_with",
            "contains",
            "replace",
            "slice",
            "chars",
            "parse_int",
            "parse_decimal",
            "parse",
            "parse_bool",
            "byte_len",
            "utf16_len",
            "find",
            "lines",
            "repeat",
        ],
    },
    StdPackage {
        name: "ascii",
        types: &[],
        functions: &["len", "get", "slice", "chars"],
    },
    StdPackage {
        name: "utf16",
        types: &[],
        functions: &["len", "get", "slice", "chars"],
    },
    StdPackage {
        name: "utf32",
        types: &[],
        functions: &["len", "get", "slice", "chars"],
    },
    StdPackage {
        name: "bytes",
        types: &[],
        functions: &[
            "empty",
            "from_utf8",
            "from_ascii",
            "from_utf16_le",
            "from_utf16_be",
            "from_utf32_le",
            "from_utf32_be",
            "to_utf8",
            "to_ascii",
            "to_utf16_le",
            "to_utf16_be",
            "to_utf32_le",
            "to_utf32_be",
            "len",
            "get",
            "slice",
            "concat",
        ],
    },
    StdPackage {
        name: "hex",
        types: &[],
        functions: &["encode", "decode"],
    },
    StdPackage {
        name: "base64",
        types: &[],
        functions: &["encode", "decode"],
    },
    StdPackage {
        name: "list",
        types: &["List"],
        functions: &[
            "len",
            "get",
            "push",
            "pop",
            "map",
            "filter",
            "fold",
            "any",
            "all",
            "sort",
            "sort_by",
            "reverse",
            "enumerate",
            "zip",
            "concat",
            "contains",
            "index_of",
            "join",
            "slice",
            "take",
            "drop",
            "flat_map",
            "unique",
            "min",
            "max",
        ],
    },
    StdPackage {
        name: "map",
        types: &["Map", "Entry"],
        functions: &[
            "empty",
            "from",
            "len",
            "get",
            "insert",
            "remove",
            "keys",
            "values",
            "entries",
            "contains_key",
        ],
    },
    StdPackage {
        name: "dict",
        types: &["Dict"],
        functions: &[
            "empty",
            "len",
            "get",
            "insert",
            "remove",
            "keys",
            "values",
            "entries",
            "contains_key",
        ],
    },
    StdPackage {
        name: "set",
        types: &["Set"],
        functions: &[
            "empty",
            "len",
            "insert",
            "remove",
            "contains",
            "union",
            "intersect",
            "difference",
            "is_subset",
            "is_superset",
            "symmetric_difference",
        ],
    },
    StdPackage {
        name: "array",
        types: &[],
        functions: &["len", "get"],
    },
    StdPackage {
        name: "option",
        types: &[],
        functions: &[
            "is_some",
            "is_none",
            "unwrap_or",
            "map",
            "and_then",
            "ok_or",
            "filter",
            "or_else",
        ],
    },
    StdPackage {
        name: "result",
        types: &[],
        functions: &[
            "is_ok",
            "is_err",
            "unwrap_or",
            "map",
            "map_err",
            "and_then",
            "or_else",
            "unwrap_or_else",
        ],
    },
    StdPackage {
        name: "eq",
        types: &[],
        functions: &["eq", "ne"],
    },
    StdPackage {
        name: "ord",
        types: &["Ordering"],
        functions: &["cmp", "lt", "le", "gt", "ge"],
    },
    StdPackage {
        name: "json",
        types: &["Value", "JsonNumber"],
        functions: &["parse", "stringify", "pretty", "number"],
    },
    StdPackage {
        name: "expect",
        types: &[],
        functions: &[
            "eq",
            "not_equal",
            "true",
            "false",
            "contains",
            "some",
            "none",
            "ok",
            "err",
        ],
    },
];

pub fn package(name: &str) -> Option<&'static StdPackage> {
    PACKAGES.iter().find(|pkg| pkg.name == name)
}

pub fn is_std_package(name: &str) -> bool {
    package(name).is_some()
}

pub fn has_type(pkg: &str, name: &str) -> bool {
    package(pkg).is_some_and(|p| p.types.contains(&name))
}

pub fn has_function(pkg: &str, name: &str) -> bool {
    let Some(p) = package(pkg) else {
        return false;
    };
    if p.functions.contains(&name) {
        return true;
    }
    match pkg {
        "decimal" => {
            name == "from_json_number"
                || name
                    .strip_prefix("from_")
                    .and_then(crate::types::FixedInt::from_name)
                    .is_some()
        }
        "bytes" => crate::types::parse_endian_helper(name).is_some(),
        _ => false,
    }
}

/// Std packages that can satisfy a receiver method through a shared
/// receiver-sugar surface. `Bytes.encode` and `Utf8.decode` are provided by
/// both `hex` and `base64`, so callers resolve them by which packages the
/// current module imports rather than by the receiver's home package.
pub fn receiver_method_packages(
    ty: &crate::types::Ty,
    method: &str,
) -> Option<&'static [&'static str]> {
    use crate::types::{TextType, Ty};
    match (ty, method) {
        (Ty::Bytes, "encode") | (Ty::Text(TextType::Utf8), "decode") => Some(&["hex", "base64"]),
        _ => None,
    }
}

/// The std package that owns the receiver functions for a built-in type.
pub fn home_package(ty: &crate::types::Ty) -> Option<&'static str> {
    use crate::types::{TextType, Ty};
    match ty {
        Ty::List(_) => Some("list"),
        Ty::Array(_, _) => Some("array"),
        Ty::Map(_, _) => Some("map"),
        Ty::Dict(_) => Some("dict"),
        Ty::Set(_) => Some("set"),
        Ty::Option(_) => Some("option"),
        Ty::Result(_, _) => Some("result"),
        Ty::Text(TextType::Utf8) | Ty::Str => Some("utf8"),
        Ty::Text(TextType::Ascii) => Some("ascii"),
        Ty::Text(TextType::Utf16) => Some("utf16"),
        Ty::Text(TextType::Utf32) => Some("utf32"),
        Ty::Bytes => Some("bytes"),
        _ => None,
    }
}

pub fn is_exported_name(pkg: &str, name: &str) -> bool {
    has_type(pkg, name) || has_function(pkg, name)
}
