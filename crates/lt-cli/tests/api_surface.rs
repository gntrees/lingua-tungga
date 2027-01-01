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
    assert!(
        source.contains("s = lt.boundaryText(\"utf8\", s, \"convert\");"),
        "TS api misses Utf8 validation: {source}"
    );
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
    assert!(
        source.contains("s = _lt.boundary_text(\"utf8\", s, \"convert\")"),
        "Python api misses Utf8 validation: {source}"
    );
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
fn api_manifest_matches_the_emitted_go_module() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entry = root.join("tests/surface/shop.lt");
    let out = temp_dir("p3");
    build("go", &entry, &out);
    let source = emitted(&out, "go/gen/shop/shop.go");
    let value = manifest(&entry);
    let items = value["packages"][0]["items"].as_array().unwrap();

    assert!(
        source.contains("func Parse(s lt.Utf8) lt.Variant"),
        "Go api is not using the unified representation: {source}"
    );
    assert!(
        source.contains("lt.Boundary(s, \"convert\")"),
        "Go api misses Utf8 validation: {source}"
    );
    assert!(
        !source.contains("Impl") && !source.contains("LtTo") && !source.contains("LtFrom"),
        "Go api still has the old C-ABI Impl boundary: {source}"
    );
    assert!(
        source.contains("type Book struct {\n\tTitle lt.Utf8\n\tPages int64\n}"),
        "Go api struct is not plain host fields: {source}"
    );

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
	_ = api.GenreRank(api.GenreReference(1))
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
                for field in item["fields"].as_array().unwrap() {
                    let field = pascal(field["name"].as_str().unwrap());
                    assert!(
                        block.contains(&format!("\t{field} ")),
                        "missing Go field {name}.{field}"
                    );
                }
            }
            "enum" => {
                for variant in item["variants"].as_array().unwrap() {
                    let variant = pascal(variant["name"].as_str().unwrap());
                    assert!(
                        source.contains(&format!("Genre{variant}")),
                        "missing Go variant {name}.{variant}"
                    );
                }
            }
            "fn" => {
                let name = pascal(name);
                assert!(
                    source.contains(&format!("func {name}(")),
                    "missing Go function {name}"
                );
            }
            other => panic!("unknown manifest kind {other}"),
        }
    }
}

#[test]
fn api_manifest_uses_emitted_c_names_for_prelude_enums() {
    let dir = temp_dir("prelude-c");
    let entry = dir.join("prelude.lt");
    std::fs::write(
        &entry,
        r#"prelude_c :: package {
  decimal { Rounding } :: use "std"
  keep_num_error :: api (e: NumError) -> NumError { e }
  keep_rounding :: api (r: Rounding) -> Rounding { r }
}
"#,
    )
    .unwrap();
    let output = Command::new(bin())
        .arg("api")
        .arg("--target")
        .arg("c")
        .arg(&entry)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let items = value["packages"][0]["items"].as_array().unwrap();
    let mut seen = std::collections::HashMap::new();
    for item in items {
        seen.insert(item["name"].as_str().unwrap().to_string(), item.clone());
    }
    let num_error = &seen["prelude__c_keep__num__error"];
    assert_eq!(num_error["params"][0]["type"], "Lt_value_NumError");
    assert_eq!(num_error["ret"], "Lt_value_NumError");
    let rounding = &seen["prelude__c_keep__rounding"];
    assert_eq!(rounding["params"][0]["type"], "Lt_value_Rounding");
    assert_eq!(rounding["ret"], "Lt_value_Rounding");
}

#[test]
fn api_manifest_matches_the_emitted_c_header_and_consumer() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entry = root.join("tests/surface/shop.lt");
    let out = temp_dir("p4-c");
    build("c", &entry, &out);

    let gen = emitted(&out, "c/lt_gen.c");
    assert!(
        gen.contains("l_s = lt_utf8_boundary(l_s);"),
        "C api misses Utf8 validation: {gen}"
    );
    let header = emitted(&out, "c/lt_api.h");
    assert!(
        header.contains("typedef int64_t (*Lt_fp_i64_i64_i64)(int64_t, int64_t);"),
        "C header is missing the function-pointer typedef: {header}"
    );
    assert!(
        header.contains("Lt_fp_i64_i64_i64 run;"),
        "C header field is not a thin function pointer: {header}"
    );
    assert!(
        header.contains("Lt_fp_i64_i64 maybe;"),
        "C header Option<fnptr> is not a nullable pointer: {header}"
    );
    assert!(
        !header.contains("Lt_o_fp"),
        "C header still has a tagged Option<fnptr>: {header}"
    );
    assert!(
        header.contains("int64_t shop_call__handler(shop_Handler l_h, int64_t l_x);"),
        "C header is missing the callback-taking function: {header}"
    );

    let consumer = out.join("consumer.c");
    std::fs::write(
        &consumer,
        r#"#include "lt_api.h"
#include <assert.h>
#include <stdint.h>

static int64_t add(int64_t tag, int64_t x) { return tag + x; }
static int64_t one(int64_t x) { return x + 1; }

int main(void) {
    shop_Handler h = { .tag = 5, .run = add, .maybe = NULL };
    assert(shop_call__handler(h, 3) == 8);
    shop_Handler h2 = shop_make__handler(2, add);
    assert(shop_call__handler(h2, 4) == 6);
    assert(shop_apply__twice(one, 3) == 5);
    shop_Genre fiction = { .tag = 0, .u.Reference = 0 };
    assert(shop_genre__rank(fiction) == 0);
    shop_Genre reference = { .tag = 1, .u.Reference = 7 };
    assert(shop_genre__rank(reference) == 7);
    return 0;
}
"#,
    )
    .unwrap();
    let mut c_sources: Vec<PathBuf> = std::fs::read_dir(out.join("c"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
        .collect();
    c_sources.sort();
    let mut cc = Command::new("cc");
    cc.args(["-std=c11", "-Wall", "-Wextra", "-I"])
        .arg(out.join("c"));
    for source in &c_sources {
        cc.arg(source);
    }
    let status = cc
        .arg(&consumer)
        .args(["-lm", "-o"])
        .arg(out.join("consumer"))
        .status()
        .unwrap();
    assert!(status.success(), "C consumer did not compile");
    let run = Command::new(out.join("consumer")).status().unwrap();
    assert!(run.success(), "C consumer failed");
}

#[test]
fn api_manifest_matches_the_emitted_rust_module() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entry = root.join("tests/surface/shop.lt");
    let out = temp_dir("p5-rs");
    build("rs", &entry, &out);

    let source = emitted(&out, "rs/src/lib.rs");
    assert!(
        source.contains("pub fn parse(s: crate::lt::Utf8) -> Option<Book>"),
        "Rust api is not native: {source}"
    );
    assert!(
        source.contains("let s = crate::lt::LtBoundary::lt_boundary(s);"),
        "Rust api misses Utf8 validation: {source}"
    );
    assert!(
        !source.contains("LtStr"),
        "Rust api still carries the C ABI string wrapper: {source}"
    );
    assert!(
        !out.join("rs/lt_api.h").exists(),
        "Rust native api must not emit a C header"
    );
    let cargo = emitted(&out, "rs/Cargo.toml");
    assert!(
        cargo.contains("crate-type = [\"rlib\"]"),
        "Rust native api crate must remain an ordinary rlib: {cargo}"
    );

    let crate_dir = out.join("rs");
    let status = Command::new("cargo")
        .args(["build", "--quiet", "--manifest-path"])
        .arg(crate_dir.join("Cargo.toml"))
        .status()
        .unwrap();
    assert!(status.success(), "generated Rust crate did not build");
}

#[test]
fn rust_plain_api_lowering_compiles() {
    let dir = temp_dir("rs-plain");
    let entry = dir.join("plain.lt");
    std::fs::write(
        &entry,
        r#"plain_rs :: package {
  array, option :: use "std"
  G :: api enum { A }
  B :: api struct { g: G }
  E :: api enum { V(I64, I64) }

  ok :: api (x: Bool) -> Bool { x }
  make :: api () -> E { E.V(1, 2) }
  len :: api (xs: I64[2]) -> U64 { xs.len() }
  has :: api (x: Option<I64>) -> Bool { x.is_some() }
  next :: api (x: Option<I64>) -> Option<I64> {
    y :: x?
    match y + 1 {
      Ok(n) => Some(n)
      Err(_) => None
    }
  }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build("rs", &entry, &out);
    let status = Command::new("cargo")
        .args(["check", "--quiet", "--manifest-path"])
        .arg(out.join("rs/Cargo.toml"))
        .status()
        .unwrap();
    assert!(
        status.success(),
        "generated Rust plain api lowering does not compile"
    );

    assert!(
        !out.join("rs/lt_api.h").exists(),
        "native Rust output must not emit lt_api.h"
    );
}

#[test]
fn api_fn_only_surface_uses_a_native_rust_crate() {
    let dir = temp_dir("rs-only-fn");
    let entry = dir.join("only.lt");
    std::fs::write(
        &entry,
        "only_fn :: package {\n  add :: api (a: I64, b: I64) -> I64 {\n    match a + b {\n      Ok(sum) => sum\n      Err(_) => 0\n    }\n  }\n}\n",
    )
    .unwrap();
    let out = dir.join("out");
    build("rs", &entry, &out);
    let cargo = emitted(&out, "rs/Cargo.toml");
    assert!(
        cargo.contains("crate-type = [\"rlib\"]"),
        "api fn alone must produce an ordinary rlib: {cargo}"
    );
    assert!(
        !out.join("rs/lt_api.h").exists(),
        "native Rust output must not emit lt_api.h"
    );
    let source = emitted(&out, "rs/src/lib.rs");
    assert!(
        source.contains("pub fn add(a: i64, b: i64) -> i64"),
        "api fn is not emitted as an ordinary Rust function: {source}"
    );
}

#[test]
fn rust_plain_str_lowering_compiles() {
    let dir = temp_dir("rs-str");
    let entry = dir.join("utf8.lt");
    std::fs::write(
        &entry,
        r#"plain_str :: package {
  utf8 :: use "std"
  up :: api (s: Utf8) -> Utf8 { s.upper() }
  has :: api (s: Utf8, x: Utf8) -> Bool { s.contains(x) }
  label :: api (n: I64) -> Utf8 { `n=${n}` }
  same :: api (a: Utf8, b: Utf8) -> Bool { a == b }
  first :: api (s: Utf8) -> Utf8 { s.slice(0, 1) }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build("rs", &entry, &out);
    let status = Command::new("cargo")
        .args(["check", "--quiet", "--manifest-path"])
        .arg(out.join("rs/Cargo.toml"))
        .status()
        .unwrap();
    assert!(
        status.success(),
        "generated Rust plain Utf8 lowering does not compile"
    );
}

#[test]
fn api_handle_crosses_the_boundary() {
    let dir = temp_dir("handle");
    let entry = dir.join("handle.lt");
    std::fs::write(
        &entry,
        r#"h :: package {
  Catalog :: api handle

  count :: api (c: Catalog, f: (Catalog) -> I64) -> I64 { f(c) }
  echo :: api (c: Catalog) -> Catalog { c }
  maybe :: api (c: Option<Catalog>) -> Option<Catalog> { c }
}
"#,
    )
    .unwrap();

    let manifest = manifest(&entry);
    let items = manifest["packages"][0]["items"].as_array().unwrap();
    assert!(items
        .iter()
        .any(|item| item["kind"] == "handle" && item["name"] == "Catalog"));
    let echo = items.iter().find(|item| item["name"] == "echo").unwrap();
    assert_eq!(echo["ret"], "handle(Catalog)");

    let out = dir.join("out");
    build("rs", &entry, &out);
    let status = Command::new("cargo")
        .args(["check", "--quiet", "--manifest-path"])
        .arg(out.join("rs/Cargo.toml"))
        .status()
        .unwrap();
    assert!(
        status.success(),
        "generated Rust handle surface does not compile"
    );

    #[cfg(unix)]
    {
        let out_c = dir.join("out-c");
        build("c", &entry, &out_c);
        let header = emitted(&out_c, "c/lt_api.h");
        assert!(header.contains("int64_t h_count(void * l_c"), "{header}");
        assert!(header.contains("void * h_echo(void * l_c)"), "{header}");
        let consumer = dir.join("consumer.c");
        std::fs::write(
            &consumer,
            r#"#include "lt_api.h"
#include <assert.h>
#include <stdint.h>

struct Catalog { int64_t n; };

static int64_t count_cb(void *p) { return ((struct Catalog *)p)->n; }

int main(void) {
    struct Catalog cat = { 7 };
    assert(h_count(&cat, count_cb) == 7);
    assert(h_echo(&cat) == &cat);
    assert(h_maybe(NULL) == NULL);
    assert(h_maybe(&cat) == &cat);
    return 0;
}
"#,
        )
        .unwrap();
        let sources: Vec<PathBuf> = std::fs::read_dir(out_c.join("c"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
            .collect();
        let mut command = Command::new("cc");
        command.args(["-std=c11", "-I"]);
        command.arg(out_c.join("c"));
        for source in &sources {
            command.arg(source);
        }
        command.arg(&consumer);
        command.args(["-lm", "-o"]);
        command.arg(dir.join("consumer"));
        assert!(
            command.status().unwrap().success(),
            "C consumer did not compile"
        );
        assert!(Command::new(dir.join("consumer"))
            .status()
            .unwrap()
            .success());
    }
}

#[test]
fn api_manifest_target_mapping() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entry = root.join("tests/surface/shop.lt");
    let output = Command::new(bin())
        .args(["api", "--target", "ts"])
        .arg(&entry)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["target"], "ts");
    let items = value["packages"][0]["items"].as_array().unwrap();
    let parse = items.iter().find(|item| item["name"] == "parse").unwrap();
    assert_eq!(parse["params"][0]["type"], "string");
    assert_eq!(parse["ret"], "lt.Opt<Book>");
    let dir = temp_dir("ts-generic-manifest");
    let generic_entry = dir.join("generic_manifest.lt");
    std::fs::write(
        &generic_entry,
        r#"generic_manifest :: package {
  Box<T> :: api struct {
    value: T
  }
  unwrap_int :: api (b: Box<I64>) -> I64 { b.value }

  expose { Box, unwrap_int }
}
"#,
    )
    .unwrap();
    let output = Command::new(bin())
        .args(["api", "--target", "ts"])
        .arg(&generic_entry)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let items = value["packages"][0]["items"].as_array().unwrap();
    let unwrap = items
        .iter()
        .find(|item| item["name"] == "unwrapInt")
        .unwrap();
    assert_eq!(unwrap["params"][0]["type"], "Box<bigint>");

    for (target, fn_name, param_ty, ret_ty) in [
        ("py", "parse", "str", "_lt.Opt[Book]"),
        ("go", "Parse", "lt.Utf8", "lt.Variant"),
        ("c", "shop_parse", "lt_utf8", "Lt_o_n_shop_Book"),
        ("rs", "parse", "crate::lt::Utf8", "Option<Book>"),
    ] {
        let output = Command::new(bin())
            .args(["api", "--target", target])
            .arg(&entry)
            .output()
            .unwrap();
        assert!(output.status.success(), "{target}: {output:?}");
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["target"], target);
        let items = value["packages"][0]["items"].as_array().unwrap();
        let parse = items
            .iter()
            .find(|item| item["name"] == fn_name)
            .unwrap_or_else(|| panic!("missing {fn_name} in {target}: {value}"));
        if target == "c" {
            assert_eq!(parse["params"][0]["name"], "l_s");
            assert_eq!(parse["params"][0]["type"], param_ty);
        } else {
            assert_eq!(parse["params"][0]["type"], param_ty);
        }
        assert_eq!(parse["ret"], ret_ty);
        if target == "py" {
            let book = items.iter().find(|item| item["name"] == "Book").unwrap();
            assert_eq!(book["kind"], "struct");
            let genre = items.iter().find(|item| item["name"] == "Genre").unwrap();
            let variants: Vec<&str> = genre["variants"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v["name"].as_str().unwrap())
                .collect();
            assert_eq!(variants, vec!["fiction", "reference"]);
        }
        if target == "go" {
            let genre = items.iter().find(|item| item["name"] == "Genre").unwrap();
            let variants: Vec<&str> = genre["variants"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v["name"].as_str().unwrap())
                .collect();
            assert_eq!(variants, vec!["GenreFiction", "GenreReference"]);
        }
    }
    let bad = Command::new(bin())
        .args(["api", "--target", "nope"])
        .arg(&entry)
        .status()
        .unwrap();
    assert!(!bad.success());
}

#[test]
fn api_target_maps_bytes_consistently() {
    let dir = temp_dir("bytes-api");
    let entry = dir.join("bytes_api.lt");
    std::fs::write(
        &entry,
        r#"bytes_api :: package {
  Blob :: api struct {
    data: Bytes
  }

  Chunk :: api enum {
    Raw(Bytes)
  }

  echo :: api (b: Bytes) -> Bytes { b }
  maybe_bytes :: api (b: Bytes) -> Option<Bytes> { Some(b) }
}
"#,
    )
    .unwrap();

    let canonical = manifest(&entry);
    let items = canonical["packages"][0]["items"].as_array().unwrap();
    let blob = items.iter().find(|item| item["name"] == "Blob").unwrap();
    assert_eq!(blob["fields"][0]["type"], "Bytes");
    let chunk = items.iter().find(|item| item["name"] == "Chunk").unwrap();
    assert_eq!(chunk["variants"][0]["payload"][0], "Bytes");
    let echo = items.iter().find(|item| item["name"] == "echo").unwrap();
    assert_eq!(echo["params"][0]["type"], "Bytes");
    assert_eq!(echo["ret"], "Bytes");
    let maybe = items
        .iter()
        .find(|item| item["name"] == "maybe_bytes")
        .unwrap();
    assert_eq!(maybe["ret"], "Option<Bytes>");

    let cases: [(&str, &str, &str, &str, &str); 5] = [
        ("ts", "lt.Bytes", "lt.Bytes", "lt.Opt<lt.Bytes>", "echo"),
        ("py", "bytes", "bytes", "_lt.Opt[bytes]", "echo"),
        ("go", "[]byte", "[]byte", "lt.Variant", "Echo"),
        ("c", "lt_bytes", "lt_bytes", "Lt_o_by", "bytes__api_echo"),
        (
            "rs",
            "crate::lt::Bytes",
            "crate::lt::Bytes",
            "Option<crate::lt::Bytes>",
            "echo",
        ),
    ];
    for (target, field_ty, param_ty, option_ty, echo_name) in cases {
        let output = Command::new(bin())
            .args(["api", "--target", target])
            .arg(&entry)
            .output()
            .unwrap();
        assert!(output.status.success(), "{target}: {output:?}");
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let items = value["packages"][0]["items"].as_array().unwrap();
        let blob = items
            .iter()
            .find(|item| item["name"].as_str().unwrap().ends_with("Blob"))
            .unwrap();
        assert_eq!(blob["fields"][0]["type"], field_ty, "{target}");
        let chunk = items
            .iter()
            .find(|item| item["name"].as_str().unwrap().ends_with("Chunk"))
            .unwrap();
        assert_eq!(chunk["variants"][0]["payload"][0], field_ty, "{target}");
        let echo = items.iter().find(|item| item["name"] == echo_name).unwrap();
        assert_eq!(echo["params"][0]["type"], param_ty, "{target}");
        assert_eq!(echo["ret"], param_ty, "{target}");
        let maybe_name = match target {
            "ts" => "maybeBytes",
            "go" => "MaybeBytes",
            "c" => "bytes__api_maybe__bytes",
            _ => "maybe_bytes",
        };
        let maybe = items
            .iter()
            .find(|item| item["name"] == maybe_name)
            .unwrap();
        assert_eq!(maybe["ret"], option_ty, "{target}");
    }

    let ts_out = dir.join("ts");
    build("ts", &entry, &ts_out);
    assert!(ts_out.join("ts/_lingua_rt/bytes.ts").is_file());
    let ts_source = emitted(&ts_out, "ts/src/bytes_api.ts");
    assert!(
        ts_source.contains("readonly data: lt.Bytes;"),
        "{ts_source}"
    );
    assert!(
        ts_source.contains("export function echo(b: lt.Bytes): lt.Bytes"),
        "{ts_source}"
    );

    let py_out = dir.join("py");
    build("py", &entry, &py_out);
    assert!(py_out.join("py/lt_runtime/bytes.py").is_file());
    let py_source = emitted(&py_out, "py/gen/bytes_api.py");
    assert!(py_source.contains("    data: bytes\n"), "{py_source}");
    assert!(
        py_source.contains("def echo(b: bytes) -> bytes:"),
        "{py_source}"
    );

    let go_out = dir.join("go");
    build("go", &entry, &go_out);
    assert!(go_out.join("go/lt/bytes.go").is_file());
    let go_source = emitted(&go_out, "go/gen/bytes_api/bytes_api.go");
    assert!(
        go_source.contains("type Blob struct {\n\tData []byte\n}"),
        "{go_source}"
    );
    assert!(
        go_source.contains("func Echo(b []byte) []byte"),
        "{go_source}"
    );

    let c_out = dir.join("c");
    build("c", &entry, &c_out);
    assert!(c_out.join("c/lt_bytes.h").is_file());
    assert!(c_out.join("c/lt_bytes.c").is_file());
    let c_header = emitted(&c_out, "c/lt_api.h");
    assert!(c_header.contains("lt_bytes data;"), "{c_header}");
    assert!(
        c_header.contains("lt_bytes bytes__api_echo(lt_bytes l_b);"),
        "{c_header}"
    );
    let c_runtime_h = emitted(&c_out, "c/lt_runtime.h");
    assert!(
        c_runtime_h.contains("#include \"lt_bytes.h\""),
        "{c_runtime_h}"
    );

    let rs_out = dir.join("rs");
    build("rs", &entry, &rs_out);
    let rs_source = emitted(&rs_out, "rs/src/lib.rs");
    assert!(
        rs_source.contains("pub data: crate::lt::Bytes"),
        "{rs_source}"
    );
    assert!(
        rs_source.contains("pub fn echo(b: crate::lt::Bytes) -> crate::lt::Bytes"),
        "{rs_source}"
    );

    // Without Bytes, C omits the domain header/source and the umbrella include.
    let plain = dir.join("plain.lt");
    std::fs::write(
        &plain,
        "plain_c :: package {\n  one :: api () -> I64 { 1 }\n}\n",
    )
    .unwrap();
    let plain_out = dir.join("plain-c");
    build("c", &plain, &plain_out);
    assert!(!plain_out.join("c/lt_bytes.h").exists());
    assert!(!plain_out.join("c/lt_bytes.c").exists());
    let plain_runtime_h = emitted(&plain_out, "c/lt_runtime.h");
    assert!(!plain_runtime_h.contains("lt_bytes.h"), "{plain_runtime_h}");
}

#[test]
fn api_manifest_maps_native_and_fallback_collections() {
    let dir = temp_dir("collection-api");
    let entry = dir.join("collections_map.lt");
    std::fs::write(
        &entry,
        r#"collections_map :: package {
  dict { Dict }, list { List }, map { Map }, set { Set } :: use "std"
  Point :: api struct {
    x: I64
    y: I64
  }

  Shapes :: api struct {
    names: List<Utf8>
    prices: Dict<I64>
    by_id: Map<I64, Utf8>
    by_name: Map<Utf8, Utf8>
    by_point: Map<Point, I64>
    tags: Set<Utf8>
    points: Set<Point>
  }

  echo_lists :: api (xs: List<I64>) -> List<I64> { xs }
  echo_dicts :: api (d: Dict<I64>) -> Dict<I64> { d }
  echo_maps :: api (m: Map<Utf8, I64>) -> Map<Utf8, I64> { m }
  echo_fallback_maps :: api (m: Map<Point, I64>) -> Map<Point, I64> { m }
  echo_sets :: api (s: Set<I64>) -> Set<I64> { s }
  echo_fallback_sets :: api (s: Set<Point>) -> Set<Point> { s }

  expose { Point, Shapes, echo_dicts, echo_fallback_maps, echo_fallback_sets, echo_lists, echo_maps, echo_sets }
}
"#,
    )
    .unwrap();
    type Case = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
    );
    let cases: [Case; 5] = [
        (
            "ts",
            "readonly string[]",
            "lt.NativeMap<string, bigint>",
            "lt.NativeMap<bigint, string>",
            "lt.NativeMap<string, string>",
            "lt.LMap<Point, bigint>",
            "lt.NativeSet<string>",
            "lt.LSet<Point>",
        ),
        (
            "py",
            "list[str]",
            "dict[str, int]",
            "dict[int, str]",
            "dict[str, str]",
            "_lt.LMap[Point, int]",
            "set[str]",
            "_lt.LSet[Point]",
        ),
        (
            "go",
            "[]lt.Utf8",
            "lt.Dict[int64]",
            "map[int64]lt.Utf8",
            "map[lt.Utf8]lt.Utf8",
            "lt.Map[Point, int64]",
            "map[lt.Utf8]struct{}",
            "lt.Set[Point]",
        ),
        (
            "c", "lt_list", "lt_dict", "lt_map", "lt_map", "lt_map", "lt_set", "lt_set",
        ),
        (
            "rs",
            "std::vec::Vec<crate::lt::Utf8>",
            "crate::lt::LtDict<i64>",
            "std::collections::BTreeMap<i64, crate::lt::Utf8>",
            "std::collections::BTreeMap<crate::lt::Utf8, crate::lt::Utf8>",
            "std::collections::BTreeMap<Point, i64>",
            "std::collections::BTreeSet<crate::lt::Utf8>",
            "std::collections::BTreeSet<Point>",
        ),
    ];
    for (target, names, prices, by_id, by_name, by_point, tags, points) in cases {
        let output = Command::new(bin())
            .args(["api", "--target", target])
            .arg(&entry)
            .output()
            .unwrap();
        assert!(output.status.success(), "{target}: {output:?}");
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let items = value["packages"][0]["items"].as_array().unwrap();
        let shapes = items
            .iter()
            .find(|item| item["name"].as_str().unwrap().ends_with("Shapes"))
            .unwrap();
        let fields: Vec<&str> = shapes["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| field["type"].as_str().unwrap())
            .collect();
        assert_eq!(
            fields,
            vec![names, prices, by_id, by_name, by_point, tags, points],
            "{target}: {value}"
        );
    }
}

#[test]
fn api_manifest_maps_fixed_width_integer_types() {
    let dir = temp_dir("fixed-manifest");
    let entry = dir.join("fixed_api.lt");
    std::fs::write(
        &entry,
        r#"fixed_api :: package {
  Fixes :: api struct {
    a: U8
    b: I128
    c: U128
  }
  conv :: api (x: I64) -> Option<U16> { x.try_to_U16() }

  expose { Fixes, conv }
}
"#,
    )
    .unwrap();
    for (target, a, b, c, x, ret) in [
        (
            "ts",
            "number",
            "bigint",
            "bigint",
            "bigint",
            "lt.Opt<number>",
        ),
        ("py", "int", "int", "int", "int", "_lt.Opt[int]"),
        ("go", "uint8", "lt.I128", "lt.U128", "int64", "lt.Variant"),
        ("c", "uint8_t", "lt_i128", "lt_u128", "int64_t", "Lt_o_u16"),
        ("rs", "u8", "i128", "u128", "i64", "Option<u16>"),
    ] {
        let output = Command::new(bin())
            .args(["api", "--target", target])
            .arg(&entry)
            .output()
            .unwrap();
        assert!(output.status.success(), "{target}: {output:?}");
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let items = value["packages"][0]["items"].as_array().unwrap();
        let fixes = items
            .iter()
            .find(|item| item["name"].as_str().unwrap().ends_with("Fixes"))
            .unwrap();
        let fields: Vec<&str> = fixes["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| field["type"].as_str().unwrap())
            .collect();
        assert_eq!(fields, vec![a, b, c], "{target}: {value}");
        let conv = items
            .iter()
            .find(|item| item["name"].as_str().unwrap().ends_with("conv") || item["name"] == "Conv")
            .unwrap();
        assert_eq!(conv["params"][0]["type"], x, "{target}: {value}");
        assert_eq!(conv["ret"], ret, "{target}: {value}");
    }
}

#[test]
fn api_manifest_qualifies_cross_package_named_types() {
    let dir = temp_dir("cross-package-manifest");
    let dep = dir.join("alpha");
    std::fs::create_dir_all(&dep).unwrap();
    std::fs::write(dep.join("lt.toml"), "[dependencies]\n").unwrap();
    std::fs::write(
        dep.join("alpha.lt"),
        "alpha :: package {\n  Point :: api struct {\n    x: I64\n  }\n\n  expose { Point }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lt.toml"),
        "[dependencies]\nalpha = { path = \"alpha\" }\n",
    )
    .unwrap();
    let entry = dir.join("app.lt");
    std::fs::write(
        &entry,
        "app :: package {\n  alpha { Point } :: use \"alpha\"\n\n  wrap :: api (p: Point) -> Point { p }\n\n  expose { wrap }\n}\n",
    )
    .unwrap();

    for (target, expected) in [
        ("go", "m1.Point"),
        ("rs", "crate::__lt_dep_alpha_0_alpha::Point"),
    ] {
        let output = Command::new(bin())
            .args(["api", "--target", target])
            .arg(&entry)
            .output()
            .unwrap();
        assert!(output.status.success(), "{target}: {output:?}");
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let items = value["packages"][0]["items"].as_array().unwrap();
        let wrap = items
            .iter()
            .find(|item| item["name"].as_str().unwrap().ends_with("wrap") || item["name"] == "Wrap")
            .unwrap();
        assert_eq!(wrap["params"][0]["type"], expected, "{target}: {value}");
        assert_eq!(wrap["ret"], expected, "{target}: {value}");
    }
}

#[test]
fn api_manifest_matches_emitter_for_prelude_pair_and_ordering() {
    let dir = temp_dir("prelude-pair-order");
    let entry = dir.join("pair_ord.lt");
    std::fs::write(
        &entry,
        r#"pair_ord :: package {
  ord { Ordering } :: use "std"
  pair_it :: api (p: Pair<I64, I64>) -> Pair<I64, I64> { p }
  order_it :: api (o: Ordering) -> Ordering { o }

  expose { order_it, pair_it }
}
"#,
    )
    .unwrap();
    for target in ["ts", "py", "go"] {
        let output = Command::new(bin())
            .args(["api", "--target", target])
            .arg(&entry)
            .output()
            .unwrap();
        assert!(output.status.success(), "{target}: {output:?}");
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let items = value["packages"][0]["items"].as_array().unwrap();
        let pair = items
            .iter()
            .find(|item| {
                item["kind"] == "fn"
                    && item["name"]
                        .as_str()
                        .unwrap()
                        .to_lowercase()
                        .contains("pair")
            })
            .unwrap();
        let pair_ty = pair["params"][0]["type"].as_str().unwrap().to_string();
        let order = items
            .iter()
            .find(|item| {
                item["kind"] == "fn"
                    && item["name"]
                        .as_str()
                        .unwrap()
                        .to_lowercase()
                        .contains("order")
            })
            .unwrap();
        let order_ty = order["params"][0]["type"].as_str().unwrap().to_string();
        let out = dir.join(format!("out-{target}"));
        build(target, &entry, &out);
        let source = match target {
            "ts" => std::fs::read_to_string(out.join("ts/src/pair_ord.ts")).unwrap(),
            "py" => std::fs::read_to_string(out.join("py/gen/pair_ord.py")).unwrap(),
            _ => std::fs::read_to_string(out.join("go/gen/pair_ord/pair_ord.go")).unwrap(),
        };
        assert!(
            source.contains(&pair_ty),
            "{target}: manifest type `{pair_ty}` missing from emitted source:\n{source}"
        );
        assert!(
            source.contains(&order_ty),
            "{target}: manifest type `{order_ty}` missing from emitted source:\n{source}"
        );
    }
}

#[test]
fn api_manifest_encodes_dependency_module_names_for_c_and_rs() {
    let dir = temp_dir("encoded-deps");
    let dep = dir.join("dep/src");
    std::fs::create_dir_all(&dep).unwrap();
    std::fs::write(dir.join("dep/lt.toml"), "[dependencies]\n").unwrap();
    std::fs::write(
        dep.join("types.lt"),
        "types :: package {\n  Thing :: api struct { x: I64 }\n\n  expose { Thing }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lt.toml"),
        "[dependencies]\ndep = { path = \"dep\" }\n",
    )
    .unwrap();
    let entry = dir.join("app.lt");
    std::fs::write(
        &entry,
        "app :: package {\n  types { Thing } :: use \"dep\"\n  wrap :: api (t: Thing) -> Thing { t }\n\n  expose { wrap }\n}\n",
    )
    .unwrap();
    for target in ["c", "rs"] {
        let output = Command::new(bin())
            .args(["api", "--target", target])
            .arg(&entry)
            .output()
            .unwrap();
        assert!(output.status.success(), "{target}: {output:?}");
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let items = value["packages"][0]["items"].as_array().unwrap();
        let wrap = items.iter().find(|item| item["kind"] == "fn").unwrap();
        let ty = wrap["params"][0]["type"].as_str().unwrap().to_string();
        let out = dir.join(format!("out-{target}"));
        build(target, &entry, &out);
        let source = if target == "c" {
            std::fs::read_to_string(out.join("c/lt_api.h")).unwrap()
        } else {
            std::fs::read_to_string(out.join("rs/src/lib.rs")).unwrap()
        };
        assert!(
            source.contains(&ty),
            "{target}: manifest type `{ty}` missing from emitted source"
        );
    }
}
