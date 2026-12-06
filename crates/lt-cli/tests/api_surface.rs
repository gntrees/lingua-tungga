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

#[test]
fn api_manifest_matches_the_emitted_c_header_and_consumer() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entry = root.join("tests/surface/shop.lt");
    let out = temp_dir("p4-c");
    build("c", &entry, &out);

    let header = emitted(&out, "c/lt_api.h");
    assert!(
        header.contains("typedef int64_t (*Lt_fp_i_i_i)(int64_t, int64_t);"),
        "C header is missing the function-pointer typedef: {header}"
    );
    assert!(
        header.contains("Lt_fp_i_i_i run;"),
        "C header field is not a thin function pointer: {header}"
    );
    assert!(
        header.contains("Lt_fp_i_i maybe;"),
        "C header Option<fnptr> is not a nullable pointer: {header}"
    );
    assert!(
        !header.contains("Lt_o_fp"),
        "C header still has a tagged Option<fnptr>: {header}"
    );
    assert!(
        header.contains("int64_t shop_call_handler(shop_Handler l_h, int64_t l_x);"),
        "C header is missing the callback-taking function: {header}"
    );

    let consumer = out.join("c/consumer.c");
    std::fs::write(
        &consumer,
        r#"#include "lt_api.h"
#include <assert.h>
#include <stdint.h>

static int64_t add(int64_t tag, int64_t x) { return tag + x; }
static int64_t one(int64_t x) { return x + 1; }

int main(void) {
    shop_Handler h = { .tag = 5, .run = add, .maybe = NULL };
    assert(shop_call_handler(h, 3) == 8);
    shop_Handler h2 = shop_make_handler(2, add);
    assert(shop_call_handler(h2, 4) == 6);
    assert(shop_apply_twice(one, 3) == 5);
    shop_Genre fiction = { .tag = 0, .u.Reference = 0 };
    assert(shop_genre_rank(fiction) == 0);
    shop_Genre reference = { .tag = 1, .u.Reference = 7 };
    assert(shop_genre_rank(reference) == 7);
    return 0;
}
"#,
    )
    .unwrap();
    let status = Command::new("cc")
        .args(["-std=c11", "-Wall", "-Wextra", "-I"])
        .arg(out.join("c"))
        .arg(out.join("c/lt_runtime.c"))
        .arg(out.join("c/lt_gen.c"))
        .arg(&consumer)
        .args(["-lm", "-o"])
        .arg(out.join("c/consumer"))
        .status()
        .unwrap();
    assert!(status.success(), "C consumer did not compile");
    let run = Command::new(out.join("c/consumer")).status().unwrap();
    assert!(run.success(), "C consumer failed");
}

#[test]
fn api_manifest_matches_the_emitted_rust_abi() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entry = root.join("tests/surface/shop.lt");
    let out = temp_dir("p5-rs");
    build("rs", &entry, &out);

    let source = emitted(&out, "rs/src/lib.rs");
    assert!(
        source.contains("extern \"C\" fn"),
        "Rust api contract does not use a thin function pointer: {source}"
    );
    let header = emitted(&out, "rs/lt_api.h");
    assert!(
        header.contains("typedef int64_t (*Lt_fp_i_i_i)(int64_t, int64_t);"),
        "Rust C header is missing the function-pointer typedef: {header}"
    );

    let crate_dir = out.join("rs");
    let status = Command::new("cargo")
        .args(["build", "--quiet", "--release", "--manifest-path"])
        .arg(crate_dir.join("Cargo.toml"))
        .status()
        .unwrap();
    assert!(status.success(), "generated Rust crate did not build");

    // The generated crate builds everywhere, but linking its staticlib with
    // the host `cc` is a Unix flow: Windows CI has mingw `cc` and an MSVC
    // staticlib, so the two cannot link. The ABI header is still checked above.
    #[cfg(unix)]
    {
        let consumer = crate_dir.join("consumer.c");
        std::fs::write(
            &consumer,
            r#"#include "lt_api.h"
#include <assert.h>
#include <stdint.h>

static int64_t add(int64_t tag, int64_t x) { return tag + x; }
static int64_t one(int64_t x) { return x + 1; }

int main(void) {
    shop_Handler h = { .tag = 5, .run = add, .maybe = NULL };
    assert(shop_call_handler(h, 3) == 8);
    shop_Handler h2 = shop_make_handler(2, add);
    assert(shop_call_handler(h2, 4) == 6);
    assert(shop_apply_twice(one, 3) == 5);
    shop_Genre fiction = { .tag = 0, .u.Reference = 0 };
    assert(shop_genre_rank(fiction) == 0);
    shop_Genre reference = { .tag = 1, .u.Reference = 7 };
    assert(shop_genre_rank(reference) == 7);
    return 0;
}
"#,
        )
        .unwrap();
        let status = Command::new("cc")
            .args(["-std=c11", "-Wall", "-Wextra", "-I"])
            .arg(&crate_dir)
            .arg(&consumer)
            .arg(crate_dir.join("target/release/liblingua_tungga_out.a"))
            .args(["-lpthread", "-ldl", "-lm", "-o"])
            .arg(crate_dir.join("consumer"))
            .status()
            .unwrap();
        assert!(
            status.success(),
            "C consumer did not link the Rust staticlib"
        );
        let run = Command::new(crate_dir.join("consumer")).status().unwrap();
        assert!(
            run.success(),
            "C consumer failed against the Rust staticlib"
        );
    }
}

#[test]
fn rust_plain_api_lowering_compiles() {
    let dir = temp_dir("rs-plain");
    let entry = dir.join("plain.lt");
    std::fs::write(
        &entry,
        r#"package plain_rs {
  api enum G { A }
  api struct B { g: G }
  api enum E { V(Int, Int) }

  api fn ok(x: Bool) -> Bool { x }
  api fn make() -> E { E.V(1, 2) }
  api fn len(xs: Int[2]) -> Int { xs.len() }
  api fn has(x: Option<Int>) -> Bool { x.is_some() }
  api fn next(x: Option<Int>) -> Option<Int> {
    let y = x?
    Some(y + 1)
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

    #[cfg(unix)]
    {
        let consumer = dir.join("consumer.c");
        std::fs::write(
            &consumer,
            "#include \"lt_api.h\"\nint main(void) { return 0; }\n",
        )
        .unwrap();
        let status = Command::new("cc")
            .args(["-std=c11", "-I"])
            .arg(out.join("rs"))
            .arg(&consumer)
            .args(["-c", "-o"])
            .arg(dir.join("consumer.o"))
            .status()
            .unwrap();
        assert!(status.success(), "generated lt_api.h does not compile");
    }
}

#[test]
fn api_fn_only_surface_keeps_the_rust_c_contract() {
    let dir = temp_dir("rs-only-fn");
    let entry = dir.join("only.lt");
    std::fs::write(
        &entry,
        "package only_fn {\n  api fn add(a: Int, b: Int) -> Int { a + b }\n}\n",
    )
    .unwrap();
    let out = dir.join("out");
    build("rs", &entry, &out);
    let cargo = emitted(&out, "rs/Cargo.toml");
    assert!(
        cargo.contains("staticlib"),
        "api fn alone must keep the staticlib: {cargo}"
    );
    assert!(
        out.join("rs/lt_api.h").is_file(),
        "api fn alone must emit lt_api.h"
    );
}

#[test]
fn rust_plain_str_lowering_compiles() {
    let dir = temp_dir("rs-str");
    let entry = dir.join("str.lt");
    std::fs::write(
        &entry,
        r#"package plain_str {
  api fn up(s: Str) -> Str { s.upper() }
  api fn has(s: Str, x: Str) -> Bool { s.contains(x) }
  api fn label(n: Int) -> Str { `n=${n}` }
  api fn same(a: Str, b: Str) -> Bool { a == b }
  api fn first(s: Str) -> Str { s.slice(0, 1) }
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
        "generated Rust plain Str lowering does not compile"
    );
}

#[test]
fn api_handle_crosses_the_boundary() {
    let dir = temp_dir("handle");
    let entry = dir.join("handle.lt");
    std::fs::write(
        &entry,
        r#"package h {
  api handle Catalog

  api fn count(c: Catalog, f: fn(Catalog) -> Int) -> Int { f(c) }
  api fn echo(c: Catalog) -> Catalog { c }
  api fn maybe(c: Option<Catalog>) -> Option<Catalog> { c }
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
