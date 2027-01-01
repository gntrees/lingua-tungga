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
  list { List } :: use "std"
  Holder :: api struct {
    a: Ascii
    u: Utf8
    t: Utf32
    xs: List<Ascii>
    o: Option<Ascii>
  }

  default_ascii :: api (a: Ascii) -> Ascii { a }
  convert_ascii :: api(convert) (a: Ascii) -> Ascii { a }
  trap_ascii :: api(trap) (a: Ascii) -> Ascii { a }
  default_utf8 :: api (u: Utf8) -> Utf8 { u }
  trap_utf8 :: api(trap) (u: Utf8) -> Utf8 { u }
  default_utf32 :: api (p: Utf32) -> Utf32 { p }
  trap_utf32 :: api(trap) (p: Utf32) -> Utf32 { p }
  echo_i8 :: api (n: I8) -> I8 { n }
  trap_i8 :: api(trap) (n: I8) -> I8 { n }
  echo_u8 :: api (n: U8) -> U8 { n }
  echo_dec :: api (d: Decimal<2, I64>) -> Decimal<2, I64> { d }
  trap_dec :: api(trap) (d: Decimal<2, I64>) -> Decimal<2, I64> { d }
  echo_holder :: api (h: Holder) -> Holder { h }
  trap_holder :: api(trap) (h: Holder) -> Holder { h }
  force_convert :: api(convert) (a: Ascii) -> Ascii { a }

  expose { Holder, convert_ascii, default_ascii, default_utf32, default_utf8, echo_dec, echo_holder, echo_i8, echo_u8, force_convert, trap_ascii, trap_dec, trap_holder, trap_i8, trap_utf32, trap_utf8 }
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
        "p :: package { f :: api(lossy) (a: Ascii) -> Ascii { a } \n\n  expose { f }\n}\n",
    )
    .unwrap();
    let output = Command::new(bin()).arg("check").arg(&bad).output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown api boundary mode"), "{stderr}");

    // The formatter preserves both valid modifiers.
    std::fs::write(
        &bad,
        "p :: package {\n  to_ascii :: api(convert) (a: Ascii) -> Ascii { a }\n  strict :: api(trap) (a: Ascii) -> Ascii { a }\n\n  expose { strict, to_ascii }\n}\n",
    )
    .unwrap();
    let status = Command::new(bin()).arg("fmt").arg(&bad).status().unwrap();
    assert!(status.success());
    let text = std::fs::read_to_string(&bad).unwrap();
    assert!(text.contains("to_ascii :: api(convert)"), "{text}");
    assert!(text.contains("strict :: api(trap)"), "{text}");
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
        if (strcmp(argv[1], "ascii") == 0) bd_trap__ascii((lt_ascii){ (const uint8_t *)emoji, strlen(emoji) });
        else if (strcmp(argv[1], "utf8") == 0) bd_trap__utf8((lt_utf8){ bad, 1 });
        else if (strcmp(argv[1], "utf32") == 0) bd_trap__utf32((lt_utf32){ sur, 1 });
        else if (strcmp(argv[1], "holder") == 0) {
            bd_Holder h = { .a = { (const uint8_t *)emoji, strlen(emoji) }, .u = { (const uint8_t *)"ok", 2 }, .t = { (const uint32_t[]){ 65 }, 1 }, .xs = { NULL, 0, 0, 0 }, .o = { .tag = 0 } };
            bd_trap__holder(h);
        }
        return 0;
    }
    assert(ascii_is(bd_default__ascii((lt_ascii){ (const uint8_t *)emoji, strlen(emoji) }), "??"));
    assert(ascii_is(bd_force__convert((lt_ascii){ (const uint8_t *)emoji, strlen(emoji) }), "??"));
    const uint8_t nul[3] = { 'a', 0, 'b' };
    assert(bd_default__ascii((lt_ascii){ nul, 3 }).len == 3);
    lt_utf8 fixed = bd_default__utf8((lt_utf8){ bad, 1 });
    assert(fixed.len == 3 && fixed.data[0] == 0xef && fixed.data[1] == 0xbf && fixed.data[2] == 0xbd);
    assert(bd_default__utf8((lt_utf8){ nul, 3 }).len == 3);
    lt_utf32 pf = bd_default__utf32((lt_utf32){ sur, 1 });
    assert(pf.len == 1 && pf.data[0] == 0xFFFD);
    bd_Holder h = { .a = { (const uint8_t *)emoji, strlen(emoji) }, .u = { bad, 1 }, .t = { sur, 1 }, .xs = lt_list_push(lt_list_new(sizeof(lt_ascii)), &(lt_ascii){ (const uint8_t *)emoji, strlen(emoji) }), .o = { .tag = 1, .value = { (const uint8_t *)emoji, strlen(emoji) } } };
    bd_Holder r = bd_echo__holder(h);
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

const IMMUTABLE_SOURCE: &str = r#"immutable :: package {
  dict { Dict }, list { List }, map { Map }, set { Set } :: use "std"
  Simple :: api struct {
    a: Ascii
  }

  Box :: api struct {
    a: Ascii
    b: Utf8
  }

  Labeled :: api enum {
    Label(Ascii)
  }

  Opaque :: api handle

  Session :: api struct {
    conn: Opaque
    label: Utf8
  }

  simple_echo :: api (s: Simple) -> Simple { s }
  box_echo :: api (b: Box) -> Box { b }
  labeled_echo :: api (e: Labeled) -> Labeled { e }
  opt_echo :: api (o: Option<Ascii>) -> Option<Ascii> { o }
  res_echo :: api (r: Result<Ascii, Ascii>) -> Result<Ascii, Ascii> { r }
  list_simple_echo :: api (xs: List<Simple>) -> List<Simple> { xs }
  map_simple_echo :: api (m: Map<Utf8, Simple>) -> Map<Utf8, Simple> { m }
  session_echo :: api (s: Session) -> Session { s }
  trap_map :: api(trap) (m: Map<Utf8, Ascii>) -> Map<Utf8, Ascii> { m }
  trap_set :: api(trap) (s: Set<Ascii>) -> Set<Ascii> { s }
  trap_dict :: api(trap) (d: Dict<Ascii>) -> Dict<Ascii> { d }
  id<T> :: api (value: T) -> T { value }

  expose { Box, Labeled, Opaque, Session, Simple, box_echo, id, labeled_echo, list_simple_echo, map_simple_echo, opt_echo, res_echo, session_echo, simple_echo, trap_dict, trap_map, trap_set }
}
"#;

fn function_body<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source
        .find(&format!("function {name}"))
        .unwrap_or_else(|| panic!("missing function {name} in:\n{source}"));
    let rest = &source[start..];
    let end = rest
        .find("\n}\n")
        .map(|index| index + 3)
        .unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn ts_py_boundary_inputs_are_not_mutated_and_generic_utf8_allows_nul() {
    let dir = temp_dir("immutable");
    let entry = dir.join("immutable.lt");
    std::fs::write(&entry, IMMUTABLE_SOURCE).unwrap();
    let out = dir.join("out");

    build("py", &entry, &out);
    let script = dir.join("consumer.py");
    std::fs::write(
        &script,
        r#"import sys
sys.path.insert(0, ".")
sys.path.insert(0, "gen")
import immutable as api
import lt_runtime as lt

def raises(fn):
    try:
        fn()
    except Exception:
        return
    raise AssertionError("expected trap")

s = api.Simple(a="é")
r = api.simple_echo(s)
assert r.a == "?" and s.a == "é", "simple struct input mutated"

b = api.Box(a="é", b="\ud800")
rb = api.box_echo(b)
assert rb.a == "?" and rb.b == "\ufffd"
assert b.a == "é" and b.b == "\ud800", "struct fields mutated"

e = api.Labeled.label("é")
re = api.labeled_echo(e)
assert re.values[0] == "?" and e.values[0] == "é", "enum payload mutated"

o = lt.Some("é")
ro = api.opt_echo(o)
assert ro.values[0] == "?" and o.values[0] == "é", "option payload mutated"

ok = lt.Ok("é")
rok = api.res_echo(ok)
assert rok.values[0] == "?" and ok.values[0] == "é", "ok payload mutated"
err = lt.Err("é")
rerr = api.res_echo(err)
assert rerr.tag == "err" and rerr.values[0] == "?"
assert err.values[0] == "é", "err payload mutated"

sx = api.Simple(a="é")
xs = [sx]
rx = api.list_simple_echo(xs)
assert rx[0].a == "?" and xs[0].a == "é" and sx.a == "é", "named element mutated"

m = {"k": api.Simple(a="é")}
rm = api.map_simple_echo(m)
assert rm["k"].a == "?" and m["k"].a == "é", "named map value mutated"

conn = object()
session = api.Session(conn=conn, label="\ud800")
rsession = api.session_echo(session)
assert rsession.conn is conn and rsession.label == "\ufffd"
assert session.label == "\ud800", "handle struct input mutated"

trap_map = {"k": "é"}
raises(lambda: api.trap_map(trap_map))
assert trap_map["k"] == "é", "trap map corrupted input"
trap_set = {"é"}
raises(lambda: api.trap_set(trap_set))
assert trap_set == {"é"}, "trap set corrupted input"
trap_dict = {"k": "é"}
raises(lambda: api.trap_dict(trap_dict))
assert trap_dict["k"] == "é", "trap dict corrupted input"

assert api.id("a\0b") == "a\0b"
raises(lambda: api.id("\ud800"))
"#,
    )
    .unwrap();
    let status = Command::new("python3")
        .arg(&script)
        .current_dir(out.join("py"))
        .status()
        .unwrap();
    assert!(
        status.success(),
        "Python boundary immutability consumer failed"
    );

    build("ts", &entry, &out);
    let ts = read(&out, "ts/src/immutable.ts");
    let simple = function_body(&ts, "simpleEcho");
    assert!(simple.contains("new Simple("), "{simple}");
    assert!(
        simple.find("s = ((boundaryValue").unwrap() < simple.find("boundaryText").unwrap(),
        "simple struct must be copied before conversion:\n{simple}"
    );

    let boxed = function_body(&ts, "boxEcho");
    assert!(
        boxed.find("b = ((boundaryValue").unwrap() < boxed.find("boundaryText").unwrap(),
        "struct field conversion must follow the copy:\n{boxed}"
    );

    let labeled = function_body(&ts, "labeledEcho");
    assert!(
        labeled.find("e = ((boundaryValue").unwrap() < labeled.find("boundaryText").unwrap(),
        "enum payload conversion must follow the copy:\n{labeled}"
    );

    let optional = function_body(&ts, "optEcho");
    assert!(
        optional.find("o = lt.optCopy(o").unwrap() < optional.find("boundaryText").unwrap(),
        "option wrapper must be copied before conversion:\n{optional}"
    );

    let result = function_body(&ts, "resEcho");
    assert!(
        result.find("r = lt.resCopy(r").unwrap() < result.find("boundaryText").unwrap(),
        "result wrapper must be copied before conversion:\n{result}"
    );

    let list = function_body(&ts, "listSimpleEcho");
    assert!(list.contains("new Simple("), "{list}");
    assert!(
        list.find("xs = lt.listCopy(xs").unwrap() < list.find("boundaryText").unwrap(),
        "named list elements must be copied before conversion:\n{list}"
    );

    let map = function_body(&ts, "mapSimpleEcho");
    assert!(map.contains("new Simple("), "{map}");
    assert!(
        map.find("m = lt.mapCopy(m").unwrap() < map.find("boundaryText").unwrap(),
        "named map values must be copied before conversion:\n{map}"
    );

    let session = function_body(&ts, "sessionEcho");
    assert!(
        session.contains("conn: boundaryValue") && session.contains("label: boundaryValue"),
        "handle-preserving session copy must copy its fields:\n{session}"
    );
    assert!(
        session.find("s = ((boundaryValue").unwrap() < session.find("boundaryText").unwrap(),
        "handle struct conversion must follow the copy:\n{session}"
    );

    for (name, copy_prefix) in [
        ("trapMap", "m = lt.mapCopy(m"),
        ("trapSet", "s = lt.setCopy(s"),
        ("trapDict", "d = lt.dictCopy(d"),
    ] {
        let body = function_body(&ts, name);
        let copy_at = body
            .find(copy_prefix)
            .unwrap_or_else(|| panic!("missing boundary copy in {name}:\n{body}"));
        let clear_at = body
            .find(".clear()")
            .unwrap_or_else(|| panic!("missing trap clear in {name}:\n{body}"));
        assert!(
            copy_at < clear_at,
            "trap {name} must copy before clearing the collection:\n{body}"
        );
    }

    let core = read(&out, "ts/_lingua_rt/core.ts");
    let validate_utf8 = core
        .find("export function validateUtf8")
        .expect("missing validateUtf8 in runtime");
    let validate_str = core
        .find("export function validateStr")
        .expect("missing validateStr in runtime");
    let validate_any = core
        .find("export function validateAny")
        .expect("missing validateAny in runtime");
    assert!(
        core[validate_utf8..validate_str].contains("lone surrogate"),
        "validateUtf8 must reject lone surrogates:\n{core}"
    );
    assert!(
        !core[validate_utf8..validate_str].contains("U+0000"),
        "generic UTF-8 validation must allow U+0000:\n{core}"
    );
    assert!(
        core[validate_any..].contains("validateUtf8(value)"),
        "validateAny must validate strings as Utf8:\n{core}"
    );
    assert!(
        !core[validate_any..].contains("validateStr(value)"),
        "validateAny must not use the legacy Str validation:\n{core}"
    );
}

const HANDLE_ENUM_SOURCE: &str = r#"handle_enum :: package {
  Opaque :: api handle

  HandleEnum :: api enum {
    Wrap(Opaque, Utf8)
    Empty
  }

  wrap_echo :: api (e: HandleEnum) -> HandleEnum { e }
  convert_enum :: api(convert) (e: HandleEnum) -> HandleEnum { e }
  trap_enum :: api(trap) (e: HandleEnum) -> HandleEnum { e }

  expose { HandleEnum, Opaque, convert_enum, trap_enum, wrap_echo }
}
"#;

#[test]
fn python_boundary_copies_handle_bearing_api_enums() {
    let dir = temp_dir("handle-enum");
    let entry = dir.join("handle_enum.lt");
    std::fs::write(&entry, HANDLE_ENUM_SOURCE).unwrap();
    let out = dir.join("out");
    build("py", &entry, &out);

    let script = dir.join("consumer.py");
    std::fs::write(
        &script,
        r#"import sys
sys.path.insert(0, ".")
sys.path.insert(0, "gen")
import handle_enum as api
import lt_runtime as lt

def raises_value_error(fn):
    try:
        fn()
    except ValueError:
        return
    except Exception as exc:
        raise AssertionError(f"expected ValueError, got {type(exc).__name__}: {exc}")
    raise AssertionError("expected ValueError")

conn = object()
for fn in (api.wrap_echo, api.convert_enum):
    e = api.HandleEnum.wrap(conn, "\ud800")
    r = fn(e)
    assert r.tag == "Wrap" and r.values[0] is conn and r.values[1] == "\ufffd", (fn, r)
    assert r.order == e.order
    assert e.values[0] is conn and e.values[1] == "\ud800", "handle enum input mutated"

    ok = api.HandleEnum.wrap(conn, "ok")
    r_ok = fn(ok)
    assert r_ok is not ok and r_ok.values[0] is conn and r_ok.values[1] == "ok"
    assert ok.values[1] == "ok"

    tagged = lt.with_desc(api.HandleEnum.wrap(conn, "ok"), ("sentinel",))
    copied_tagged = fn(tagged)
    assert getattr(copied_tagged, "_lt_descs", None) == ("sentinel",)
    assert copied_tagged is not tagged

    empty = api.HandleEnum.empty
    r_empty = fn(empty)
    assert r_empty == empty

e = api.HandleEnum.wrap(conn, "\ud800")
raises_value_error(lambda: api.trap_enum(e))
assert e.values[0] is conn and e.values[1] == "\ud800", "trap mutated enum input"

ok = api.HandleEnum.wrap(conn, "ok")
r_ok = api.trap_enum(ok)
assert r_ok is not ok and r_ok.values[0] is conn and r_ok.values[1] == "ok"

tagged = lt.with_desc(api.HandleEnum.wrap(conn, "ok"), ("sentinel",))
copied_tagged = api.trap_enum(tagged)
assert getattr(copied_tagged, "_lt_descs", None) == ("sentinel",)
assert copied_tagged is not tagged

empty = api.HandleEnum.empty
assert api.trap_enum(empty) == empty
"#,
    )
    .unwrap();
    let status = Command::new("python3")
        .arg(&script)
        .current_dir(out.join("py"))
        .status()
        .unwrap();
    assert!(
        status.success(),
        "Python handle-bearing enum boundary consumer failed"
    );
}
