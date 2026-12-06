//! The `api` manifest must match the code emitted for every target: P1 (TS),
//! P2 (Python), P3 (Go). Go also promises a runtime-free public shape.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-api-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let dir = std::env::temp_dir().join(unique);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for ch in name.chars() {
        if ch == '_' {
            upper = true;
        } else if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    out
}

fn pascal(name: &str) -> String {
    let mut out = String::new();
    let mut upper = true;
    for ch in name.chars() {
        if ch == '_' {
            upper = true;
        } else if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    out
}

fn manifest(entry: &Path) -> serde_json::Value {
    let output = Command::new(bin()).arg("api").arg(entry).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn build(target: &str, entry: &Path, out: &Path) {
    let status = Command::new(bin())
        .arg("build")
        .arg("-t")
        .arg(target)
        .arg(entry)
        .arg("--out")
        .arg(out)
        .status()
        .unwrap();
    assert!(status.success(), "build failed for {target}");
}

fn emitted(out: &Path, relative: &str) -> String {
    std::fs::read_to_string(out.join(relative)).unwrap()
}

#[test]
fn api_manifest_matches_the_emitted_ts_module() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entry = root.join("tests/surface/shop.lt");
    let out = temp_dir("p1");
    build("ts", &entry, &out);
    let source = emitted(&out, "ts/src/shop.ts");
    let value = manifest(&entry);
    let items = value["packages"][0]["items"].as_array().unwrap();

    for item in items {
        let name = item["name"].as_str().unwrap();
        match item["kind"].as_str().unwrap() {
            "struct" => {
                assert!(
                    source.contains(&format!("export class {name} {{")),
                    "missing TS struct {name}"
                );
                for field in item["fields"].as_array().unwrap() {
                    let field = camel(field["name"].as_str().unwrap());
                    assert!(
                        source.contains(&format!("readonly {field}:")),
                        "missing TS field {name}.{field}"
                    );
                }
            }
            "enum" => {
                assert!(
                    source.contains(&format!("export type {name} =")),
                    "missing TS enum {name}"
                );
                for variant in item["variants"].as_array().unwrap() {
                    let variant = variant["name"].as_str().unwrap();
                    assert!(
                        source.contains(&format!("\"{variant}\"")),
                        "missing TS variant {name}.{variant}"
                    );
                }
            }
            "fn" => {
                let name = camel(name);
                assert!(
                    source.contains(&format!("export function {name}(")),
                    "missing TS function {name}"
                );
            }
            other => panic!("unknown manifest kind {other}"),
        }
    }
}

#[test]
fn api_manifest_matches_the_emitted_python_module() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entry = root.join("tests/surface/shop.lt");
    let out = temp_dir("p2");
    build("py", &entry, &out);
    let source = emitted(&out, "py/gen/shop.py");
    let value = manifest(&entry);
    let items = value["packages"][0]["items"].as_array().unwrap();

    for item in items {
        let name = item["name"].as_str().unwrap();
        match item["kind"].as_str().unwrap() {
            "struct" => {
                assert!(
                    source.contains(&format!("class {name}:")),
                    "missing Python struct {name}"
                );
                for field in item["fields"].as_array().unwrap() {
                    let field = field["name"].as_str().unwrap();
                    assert!(
                        source.contains(&format!("    {field}: ")),
                        "missing Python field {name}.{field}"
                    );
                }
            }
            "enum" => {
                assert!(
                    source.contains(&format!("class {name}:")),
                    "missing Python enum {name}"
                );
                for variant in item["variants"].as_array().unwrap() {
                    let variant = variant["name"].as_str().unwrap();
                    assert!(
                        source.contains(&format!("\"{variant}\"")),
                        "missing Python variant {name}.{variant}"
                    );
                }
            }
            "fn" => {
                assert!(
                    source.contains(&format!("def {name}(")),
                    "missing Python function {name}"
                );
            }
            other => panic!("unknown manifest kind {other}"),
        }
    }
}

#[test]
fn api_manifest_matches_the_emitted_go_module_and_stays_plain() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entry = root.join("tests/surface/shop.lt");
    let out = temp_dir("p3");
    build("go", &entry, &out);
    let source = emitted(&out, "go/gen/shop/shop.go");
    let value = manifest(&entry);
    let items = value["packages"][0]["items"].as_array().unwrap();

    // Helper names are package-based, not module-index-based: adding an
    // unrelated package must not rename a public signature.
    assert!(
        source.contains("func Parse(s string) LtOptShopBook"),
        "Option<Book> is not named after its package: {source}"
    );
    assert!(source.contains("LtOptInt"), "Option<Int> helper missing");
    assert!(
        !source.contains("LtOptM"),
        "api helper names still carry a module index"
    );

    // A real consumer must compile against the plain signatures.
    let go_available = Command::new("go")
        .arg("version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    if go_available {
        let consumer = out.join("go/cmd/contract/main.go");
        std::fs::create_dir_all(consumer.parent().unwrap()).unwrap();
        std::fs::write(
            &consumer,
            r#"package main

import (
	api "linguatungga/gen/shop"
)

func main() {
	book := api.NewBook("t", 1)
	grid := api.NewGrid([2]int64{1, 2})
	_ = api.Parse("x").Tag
	_ = api.FirstCell(grid).Tag
	_ = api.Label(book).Tag
	_ = api.NewGenreReference(1).Reference
}
"#,
        )
        .unwrap();
        let status = Command::new("go")
            .arg("build")
            .arg("./...")
            .current_dir(out.join("go"))
            .status()
            .unwrap();
        assert!(status.success(), "a Go consumer cannot compile the api");
    }

    for item in items {
        let name = item["name"].as_str().unwrap();
        match item["kind"].as_str().unwrap() {
            "struct" => {
                let header = format!("type {name} struct {{");
                let start = source
                    .find(&header)
                    .unwrap_or_else(|| panic!("missing Go struct {name}"));
                let block = &source[start + header.len()..];
                let block = &block[..block.find('}').unwrap()];
                assert!(
                    !block.contains("lt.") && !block.contains("[]any"),
                    "Go struct {name} is not runtime-free: {block}"
                );
                for field in item["fields"].as_array().unwrap() {
                    let field = pascal(field["name"].as_str().unwrap());
                    assert!(
                        block.contains(&format!("\t{field} ")),
                        "missing Go field {name}.{field}"
                    );
                }
            }
            "enum" => {
                assert!(
                    source.contains(&format!("type {name} struct {{")),
                    "missing Go enum {name}"
                );
                for variant in item["variants"].as_array().unwrap() {
                    let variant = pascal(variant["name"].as_str().unwrap());
                    assert!(
                        source.contains(&format!("{name}{variant}Tag")),
                        "missing Go variant {name}.{variant}"
                    );
                }
            }
            "fn" => {
                let name = pascal(name);
                let header = format!("func {name}(");
                let start = source
                    .find(&header)
                    .unwrap_or_else(|| panic!("missing Go function {name}"));
                let signature = &source[start..];
                let end = signature.find('{').unwrap();
                let signature = &signature[..end];
                assert!(
                    !signature.contains("lt.") && !signature.contains("[]any"),
                    "Go api function {name} is not runtime-free: {signature}"
                );
            }
            other => panic!("unknown manifest kind {other}"),
        }
    }
}
