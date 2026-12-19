//! Phase 4: `[api] boundary` config, per-function `api(convert)`/`api(trap)`,
//! and convert/trap behavior across all five targets.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-boundary-{tag}-{}-{}",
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

const SOURCE: &str = r#"bd :: package {
  export api Holder :: struct {
    a: Ascii
    u: Utf8
    t: Utf32
    xs: List<Ascii>
    o: Option<Ascii>
  }

  export api default_ascii :: (a: Ascii) -> Ascii { a }
  export api(convert) convert_ascii :: (a: Ascii) -> Ascii { a }
  export api(trap) trap_ascii :: (a: Ascii) -> Ascii { a }
  export api default_utf8 :: (u: Utf8) -> Utf8 { u }
  export api(trap) trap_utf8 :: (u: Utf8) -> Utf8 { u }
  export api default_utf32 :: (p: Utf32) -> Utf32 { p }
  export api(trap) trap_utf32 :: (p: Utf32) -> Utf32 { p }
  export api echo_i8 :: (n: I8) -> I8 { n }
  export api(trap) trap_i8 :: (n: I8) -> I8 { n }
  export api echo_u8 :: (n: U8) -> U8 { n }
  export api echo_dec :: (d: Decimal<2, I64>) -> Decimal<2, I64> { d }
  export api(trap) trap_dec :: (d: Decimal<2, I64>) -> Decimal<2, I64> { d }
  export api echo_holder :: (h: Holder) -> Holder { h }
  export api(trap) trap_holder :: (h: Holder) -> Holder { h }
  export api(convert) force_convert :: (a: Ascii) -> Ascii { a }
}
"#;

fn write_project(dir: &Path, boundary: &str) -> PathBuf {
    std::fs::write(
        dir.join("lt.toml"),
        format!("[api]\nboundary = \"{boundary}\"\n"),
    )
    .unwrap();
    let entry = dir.join("bd.lt");
    std::fs::write(&entry, SOURCE).unwrap();
    entry
}

fn build(target: &str, entry: &Path, out: &Path) {
    let status = Command::new(bin())
        .args(["build", "-t", target])
        .arg(entry)
        .arg("--out")
        .arg(out)
        .status()
        .unwrap();
    assert!(status.success(), "build failed for {target}");
}

fn read(out: &Path, relative: &str) -> String {
    std::fs::read_to_string(out.join(relative)).unwrap()
}

#[test]
fn boundary_config_and_modifiers_validate_and_format() {
    // Invalid global mode is a manifest error.
    let dir = temp_dir("bad-config");
    let entry = write_project(&dir, "lossy");
    let output = Command::new(bin())
        .arg("check")
        .arg(&entry)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("api.boundary"), "{stderr}");

    // Invalid per-function mode is a parse error.
    let dir = temp_dir("modifiers");
    let bad = dir.join("bad.lt");
    std::fs::write(
        &bad,
        "p :: package { export api(lossy) f :: (a: Ascii) -> Ascii { a } }\n",
    )
    .unwrap();
    let output = Command::new(bin()).arg("check").arg(&bad).output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown api boundary mode"), "{stderr}");

    // The formatter preserves both valid modifiers.
    std::fs::write(
        &bad,
        "p :: package {\n  export api(convert) to_ascii :: (a: Ascii) -> Ascii { a }\n  export api(trap) strict :: (a: Ascii) -> Ascii { a }\n}\n",
    )
    .unwrap();
    let status = Command::new(bin()).arg("fmt").arg(&bad).status().unwrap();
    assert!(status.success());
    let text = std::fs::read_to_string(&bad).unwrap();
    assert!(text.contains("api(convert) to_ascii"), "{text}");
    assert!(text.contains("api(trap) strict"), "{text}");
}

#[test]
fn global_trap_and_convert_override_emit_expected_wrappers() {
    let dir = temp_dir("trap-global");
    let entry = write_project(&dir, "trap");
    let out = dir.join("out");
    for target in ["ts", "py", "go", "c", "rs"] {
        build(target, &entry, &out);
    }
    let ts = read(&out, "ts/src/bd.ts");
    assert!(
        ts.contains("lt.boundaryText(\"ascii\", a, \"trap\")"),
        "{ts}"
    );
    assert!(
        ts.contains("lt.boundaryText(\"ascii\", a, \"convert\")"),
        "{ts}"
    );

    let py = read(&out, "py/gen/bd.py");
    assert!(
        py.contains("_lt.boundary_text(\"ascii\", a, \"trap\")"),
        "{py}"
    );
    assert!(
        py.contains("_lt.boundary_text(\"ascii\", a, \"convert\")"),
        "{py}"
    );

    let go = read(&out, "go/gen/bd/bd.go");
    assert!(go.contains("lt.ValidateAscii(a)"), "{go}");
    assert!(go.contains("lt.Boundary(a, \"convert\")"), "{go}");

    let c = read(&out, "c/lt_gen.c");
    assert!(c.contains("lt_validate_ascii(l_a);"), "{c}");
    assert!(c.contains("l_a = lt_ascii_boundary(l_a);"), "{c}");

    let rs = read(&out, "rs/src/lib.rs");
    assert!(
        rs.contains("crate::lt::LtValidate::lt_validate(&a);"),
        "{rs}"
    );
    assert!(rs.contains("crate::lt::LtBoundary::lt_boundary(a)"), "{rs}");
}

#[test]
fn python_boundary_convert_and_trap() {
    let dir = temp_dir("py");
    let entry = write_project(&dir, "convert");
    let out = dir.join("out");
    build("py", &entry, &out);
    let script = dir.join("consumer.py");
    std::fs::write(
        &script,
        r#"import sys
sys.path.insert(0, ".")
sys.path.insert(0, "gen")
import bd
import lt_runtime as lt

def eq(a, b):
    assert a == b, (a, b)

def raises(fn):
    try:
        fn()
    except Exception:
        return
    raise AssertionError("expected trap")

eq(bd.default_ascii("é😀"), "??")
eq(bd.default_ascii("a\0b"), "a\0b")
eq(bd.force_convert("é"), "?")
raises(lambda: bd.trap_ascii("é"))
eq(bd.trap_ascii("a\0b"), "a\0b")
eq(bd.default_utf8("\ud800"), "\ufffd")
eq(bd.default_utf8("a\0b"), "a\0b")
raises(lambda: bd.trap_utf8("\ud800"))
eq(bd.default_utf32("\ud800"), "\ufffd")
raises(lambda: bd.trap_utf32("\ud800"))
eq(bd.echo_i8(300.9), 44)
raises(lambda: bd.trap_i8(300))
raises(lambda: bd.trap_i8(1.5))
raises(lambda: bd.echo_i8(float("nan")))
raises(lambda: bd.echo_i8(float("inf")))
eq(bd.echo_u8(-1.9), 255)
eq(bd.echo_dec(2**63), -(2**63))
eq(bd.echo_dec(2**64 + 5), 5)
raises(lambda: bd.trap_dec(2**63))
h = bd.Holder(a="é", u="\ud800", t="\ud800", xs=["é"], o=lt.Some("é"))
r = bd.echo_holder(h)
assert r.a == "?" and r.u == "\ufffd" and r.t == "\ufffd"
assert r.xs == ["?"] and r.o.values[0] == "?"
raises(lambda: bd.trap_holder(h))
"#,
    )
    .unwrap();
    let status = Command::new("python3")
        .arg(&script)
        .current_dir(out.join("py"))
        .status()
        .unwrap();
    assert!(status.success(), "python boundary consumer failed");
}

#[cfg(unix)]
#[test]
fn go_boundary_convert_and_trap() {
    let dir = temp_dir("go");
    let entry = write_project(&dir, "convert");
    let out = dir.join("out");
    build("go", &entry, &out);
    let go_dir = out.join("go");
    let consumer = go_dir.join("cmd/check/main.go");
    std::fs::create_dir_all(consumer.parent().unwrap()).unwrap();
    std::fs::write(
        &consumer,
        r#"package main

import (
	"fmt"
	api "linguatungga/gen/bd"
	lt "linguatungga/lt"
)

func eq(a, b any) { if fmt.Sprintf("%v", a) != fmt.Sprintf("%v", b) { panic(fmt.Sprintf("%v != %v", a, b)) } }
func raises(fn func()) {
	defer func() { if recover() == nil { panic("expected trap") } }()
	fn()
}
func main() {
	eq(api.DefaultAscii("é😀"), lt.Ascii("??"))
	eq(api.DefaultAscii("a\x00b"), lt.Ascii("a\x00b"))
	eq(api.ForceConvert("é"), lt.Ascii("?"))
	raises(func() { api.TrapAscii("é") })
	eq(api.TrapAscii("a\x00b"), lt.Ascii("a\x00b"))
	eq(api.DefaultUtf8(lt.Utf8([]byte{0xff})), lt.Utf8("\ufffd"))
	eq(api.DefaultUtf8("a\x00b"), lt.Utf8("a\x00b"))
	raises(func() { api.TrapUtf8(lt.Utf8([]byte{0xff})) })
	if p := api.DefaultUtf32(lt.Utf32{0xD800}); len(p) != 1 || p[0] != 0xFFFD { panic("utf32") }
	raises(func() { api.TrapUtf32(lt.Utf32{0xD800}) })
	h := api.Holder{A: "é", U: lt.Utf8([]byte{0xff}), T: lt.Utf32{0xD800}, Xs: []lt.Ascii{"é"}, O: lt.Some(lt.Ascii("é"))}
	r := api.EchoHolder(h)
	if r.A != "?" || r.U != "\ufffd" || r.T[0] != 0xFFFD || r.Xs[0] != "?" || r.O.Values[0].(lt.Ascii) != "?" { panic("holder convert") }
	raises(func() { api.TrapHolder(h) })
}
"#,
    )
    .unwrap();
    let status = Command::new("go")
        .args(["run", "./cmd/check"])
        .current_dir(&go_dir)
        .status()
        .unwrap();
    assert!(status.success(), "go boundary consumer failed");
}

#[cfg(unix)]
#[test]
fn c_boundary_convert_and_trap() {
    let dir = temp_dir("c");
    let entry = write_project(&dir, "convert");
    let out = dir.join("out");
    build("c", &entry, &out);
    let c_dir = out.join("c");
    let consumer = dir.join("consumer.c");
    std::fs::write(
        &consumer,
        r#"#include "lt_api.h"
#include <assert.h>
#include <string.h>

static int ascii_is(lt_ascii v, const char *s) {
    size_t n = strlen(s);
    return v.len == n && (n == 0 || memcmp(v.data, s, n) == 0);
}

int main(int argc, char **argv) {
    const uint8_t bad[1] = { 0xff };
    const uint32_t sur[1] = { 0xD800 };
    const char *emoji = "é😀";
    if (argc > 1) {
        if (strcmp(argv[1], "ascii") == 0) bd_trap_ascii((lt_ascii){ (const uint8_t *)emoji, strlen(emoji) });
        else if (strcmp(argv[1], "utf8") == 0) bd_trap_utf8((lt_utf8){ bad, 1 });
        else if (strcmp(argv[1], "utf32") == 0) bd_trap_utf32((lt_utf32){ sur, 1 });
        else if (strcmp(argv[1], "holder") == 0) {
            bd_Holder h = { .a = { (const uint8_t *)emoji, strlen(emoji) }, .u = { (const uint8_t *)"ok", 2 }, .t = { (const uint32_t[]){ 65 }, 1 }, .xs = { NULL, 0, 0, 0 }, .o = { .tag = 0 } };
            bd_trap_holder(h);
        }
        return 0;
    }
    assert(ascii_is(bd_default_ascii((lt_ascii){ (const uint8_t *)emoji, strlen(emoji) }), "??"));
    assert(ascii_is(bd_force_convert((lt_ascii){ (const uint8_t *)emoji, strlen(emoji) }), "??"));
    const uint8_t nul[3] = { 'a', 0, 'b' };
    assert(bd_default_ascii((lt_ascii){ nul, 3 }).len == 3);
    lt_utf8 fixed = bd_default_utf8((lt_utf8){ bad, 1 });
    assert(fixed.len == 3 && fixed.data[0] == 0xef && fixed.data[1] == 0xbf && fixed.data[2] == 0xbd);
    assert(bd_default_utf8((lt_utf8){ nul, 3 }).len == 3);
    lt_utf32 pf = bd_default_utf32((lt_utf32){ sur, 1 });
    assert(pf.len == 1 && pf.data[0] == 0xFFFD);
    bd_Holder h = { .a = { (const uint8_t *)emoji, strlen(emoji) }, .u = { bad, 1 }, .t = { sur, 1 }, .xs = lt_list_push(lt_list_new(sizeof(lt_ascii)), &(lt_ascii){ (const uint8_t *)emoji, strlen(emoji) }), .o = { .tag = 1, .value = { (const uint8_t *)emoji, strlen(emoji) } } };
    bd_Holder r = bd_echo_holder(h);
    assert(ascii_is(r.a, "??"));
    assert(r.u.len == 3 && r.u.data[0] == 0xef);
    assert(r.t.len == 1 && r.t.data[0] == 0xFFFD);
    assert(ascii_is(*(lt_ascii *)lt_list_at(&r.xs, 0), "??"));
    assert(ascii_is(r.o.value, "??"));
    return 0;
}
"#,
    )
    .unwrap();
    let sources: Vec<PathBuf> = std::fs::read_dir(&c_dir)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            (path.extension().and_then(|ext| ext.to_str()) == Some("c")).then_some(path)
        })
        .collect();
    let binary = dir.join("consumer");
    let mut command = Command::new("cc");
    command.args(["-std=c11", "-O2", "-Wall", "-Wextra", "-Werror", "-I"]);
    command.arg(&c_dir);
    for source in &sources {
        command.arg(source);
    }
    command.arg(&consumer);
    command.args(["-lm", "-o"]).arg(&binary);
    let status = command.status().unwrap();
    assert!(status.success(), "C boundary consumer compile failed");
    assert!(Command::new(&binary).status().unwrap().success());
    for mode in ["ascii", "utf8", "utf32", "holder"] {
        let status = Command::new(&binary).arg(mode).status().unwrap();
        assert!(!status.success(), "C trap mode {mode} did not trap");
    }
}

#[test]
fn rust_boundary_convert_and_trap() {
    let dir = temp_dir("rs");
    let entry = write_project(&dir, "convert");
    let out = dir.join("out");
    build("rs", &entry, &out);
    let crate_dir = out.join("rs");
    std::fs::create_dir_all(crate_dir.join("examples")).unwrap();
    std::fs::write(
        crate_dir.join("examples/check.rs"),
        r#"use lingua_tungga_out::bd::*;
use lingua_tungga_out::lt::{Ascii, Utf8, Utf32};
fn main() {
    assert_eq!(default_ascii(Ascii("é😀".into())).0, "??");
    assert_eq!(default_ascii(Ascii("a\0b".into())).0, "a\0b");
    assert_eq!(force_convert(Ascii("é".into())).0, "?");
    assert!(std::panic::catch_unwind(|| trap_ascii(Ascii("é".into()))).is_err());
    assert_eq!(trap_ascii(Ascii("a\0b".into())).0, "a\0b");
    assert_eq!(default_utf8(Utf8("a\0b".into())).0, "a\0b");
    assert_eq!(default_utf32(Utf32(vec!['A'])).0, vec!['A']);
    let h = Holder { a: Ascii("é".into()), u: Utf8("a\0b".into()), t: Utf32(vec!['A']), xs: vec![Ascii("é".into())], o: Some(Ascii("é".into())) };
    let r = echo_holder(h);
    assert_eq!(r.a.0, "?");
    assert_eq!(r.u.0, "a\0b");
    assert_eq!(r.xs[0].0, "?");
    assert_eq!(r.o.unwrap().0, "?");
    assert!(std::panic::catch_unwind(|| trap_holder(Holder { a: Ascii("é".into()), u: Utf8("ok".into()), t: Utf32(vec!['A']), xs: vec![], o: None })).is_err());
}
"#,
    )
    .unwrap();
    let status = Command::new("cargo")
        .args(["run", "--quiet", "--manifest-path"])
        .arg(crate_dir.join("Cargo.toml"))
        .args(["--example", "check"])
        .status()
        .unwrap();
    assert!(status.success(), "rust boundary consumer failed");
}
