//! Regression tests for C audit findings that conformance does not cover:
//! generic operator resolution, trigraph escaping, single index evaluation,
//! `?` over nullable function pointers, and a nullary api enum header.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-c-{tag}-{}-{}",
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

fn build(entry: &Path, out: &Path) {
    let status = Command::new(bin())
        .args(["build", "-t", "c"])
        .arg(entry)
        .arg("--out")
        .arg(out)
        .status()
        .unwrap();
    assert!(status.success(), "C build failed for {}", entry.display());
}

fn cc(dir: &Path, sources: &[PathBuf], consumer: &Path, output: &Path, pedantic: bool) {
    let mut command = Command::new("cc");
    command.args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-I"]);
    command.arg(dir);
    for source in sources {
        command.arg(source);
    }
    command.arg(consumer);
    if pedantic {
        command.arg("-pedantic-errors");
    }
    command.args(["-lm", "-o"]);
    command.arg(output);
    let status = command.status().unwrap();
    assert!(status.success(), "C compile failed");
}

#[cfg(unix)]
#[test]
fn c_api_edges_compile_and_run() {
    let dir = temp_dir("edges");
    let entry = dir.join("edges.lt");
    std::fs::write(
        &entry,
        r#"c_reg :: package {
  api Empty :: enum { A B }

  api text :: () -> Utf8 { "huh??!" }
  api at :: (xs: I64[3], f: () -> U64) -> Option<I64> { xs[f()] }
  api inner :: (x: Option<(I64) -> I64>) -> Option<(I64) -> I64> { x }
  api outer :: (x: Option<Option<(I64) -> I64>>) -> Option<(I64) -> I64> { inner(x?) }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build(&entry, &out);
    let consumer = dir.join("consumer.c");
    std::fs::write(
        &consumer,
        r#"#include "lt_runtime.h"
#include "lt_api.h"
#include <assert.h>
#include <stdint.h>
#include <string.h>

static int calls = 0;
static uint64_t one(void) { calls += 1; return 1; }

int main(void) {
    lt_utf8 s = c_reg_text();
    assert(s.len == 6);
    assert(memcmp(s.data, "huh\?\?!", 6) == 0);
    Lt_a_i64_3 xs = { .v = { 10, 20, 30 } };
    Lt_o_i64 r = c_reg_at(xs, one);
    assert(calls == 1);
    assert(r.tag == 1 && r.value == 20);
    (void)c_reg_outer;
    return 0;
}
"#,
    )
    .unwrap();
    let sources: Vec<PathBuf> = std::fs::read_dir(out.join("c"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
        .filter(|path| path.file_name().and_then(|name| name.to_str()) != Some("consumer.c"))
        .collect();
    let binary = dir.join("consumer");
    cc(&out.join("c"), &sources, &consumer, &binary, true);
    assert!(Command::new(binary).status().unwrap().success());
}

#[test]
fn c_generic_equality_runs() {
    let dir = temp_dir("generic");
    let entry = dir.join("gen.lt");
    std::fs::write(
        &entry,
        r#"c_gen :: package {
  export Duo<T> :: struct { a: T b: T }

  export same<T> :: (x: Duo<T>, y: Duo<T>) -> Bool {
    x.a == y.a && x.b == y.b
  }

  generic_equality :: test {
    expect.eq(same(Duo(a: 1, b: 2), Duo(a: 1, b: 2)), true)
  }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    let status = Command::new(bin())
        .args(["test", "-t", "c"])
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .status()
        .unwrap();
    assert!(status.success(), "C test emit failed");
    let sources: Vec<PathBuf> = std::fs::read_dir(out.join("c"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
        .filter(|path| path.file_name().and_then(|name| name.to_str()) != Some("tests.c"))
        .collect();
    let binary = dir.join("tests");
    cc(
        &out.join("c"),
        &sources,
        &out.join("c/tests.c"),
        &binary,
        false,
    );
    assert!(Command::new(binary).status().unwrap().success());
}

#[cfg(unix)]
#[test]
fn c_usage_uses_lt_str_and_lt_print_and_runs() {
    let dir = temp_dir("usage");
    let entry = dir.join("usage.lt");
    std::fs::write(
        &entry,
        r#"c_usage :: package {
  api greet :: (name: Utf8) -> Utf8 {
    `Hello, ${name}!`
  }

  weights :: test {
    expect.eq(greet("world"), "Hello, world!")
  }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    let output = Command::new(bin())
        .args(["test", "-t", "c", "--usage"])
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");

    let usage = out.join("c/usage/c_usage.c");
    let contents = std::fs::read_to_string(&usage).unwrap();
    assert!(contents.contains("\"world\""), "{contents}");
    assert!(contents.contains("lt_print("), "{contents}");
    assert!(!contents.contains("print_text"), "{contents}");

    let sources: Vec<PathBuf> = std::fs::read_dir(out.join("c"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
        .filter(|path| {
            !matches!(
                path.file_name().and_then(|name| name.to_str()),
                Some("tests.c" | "consumer.c")
            )
        })
        .collect();
    let binary = dir.join("usage");
    cc(&out.join("c"), &sources, &usage, &binary, true);
    let run = Command::new(binary).output().unwrap();
    assert!(run.status.success());
    assert_eq!(String::from_utf8_lossy(&run.stdout), "Hello, world!\n");
}
