use std::path::{Path, PathBuf};

use lt_hir::{check_entries, MapLoader, normalize};

fn check(files: &[(&str, &str)], entry: &str) -> Vec<String> {
    let mut loader = MapLoader::new();
    for (path, source) in files {
        loader.add(path, source);
    }
    let output = check_entries(&[PathBuf::from(entry)], &mut loader);
    output
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.diagnostic.message.clone())
        .collect()
}

fn assert_ok(files: &[(&str, &str)], entry: &str) {
    let messages = check(files, entry);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:#?}");
}

fn assert_has(files: &[(&str, &str)], entry: &str, needle: &str) {
    let messages = check(files, entry);
    assert!(
        messages.iter().any(|message| message.contains(needle)),
        "expected diagnostic containing `{needle}`, got {messages:#?}"
    );
}

fn pkg(name: &str, body: &str) -> String {
    format!("{name} :: package {{\n{body}\n}}\n")
}

#[test]
fn normalize_preserves_leading_parent_components() {
    assert_eq!(normalize(PathBuf::from("../../a")), Path::new("../../a"));
    assert_eq!(normalize(PathBuf::from("../..")), Path::new("../.."));
}

#[test]
fn duplicate_generic_parameters_are_rejected() {
    let source = pkg(
        "dup",
        "export Box<T, T> :: struct { v: T }\nexport f<T, T> :: (x: T) -> T { x }",
    );
    assert_has(&[("dup.lt", source.as_str())], "dup.lt", "duplicate type parameter");
}
