//! Runtime checks for the native `api` shape: value isolation, Option<Str>
//! representation, and host-string validation at the boundary.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-native-{tag}-{}-{}",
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

const SOURCE: &str = r#"native_api :: package {
  SEED: List<Int> :: [7, 8]

  export api Holder :: struct {
    name: Str
    note: Str
  }

  export api Opaque :: handle

  export api Session :: struct {
    conn: Opaque
    label: Str
  }

  export api items :: () -> List<Int> { [1, 2] }
  export api seed_copy :: () -> List<Int> { SEED }
  export api echo :: (s: Str) -> Str { s }
  export api some_empty :: () -> Option<Str> { Some("") }
  export api none_str :: () -> Option<Str> { None }
  export api opt_echo :: (v: Option<Str>) -> Str { option.unwrap_or(v, "") }
  export api list_join :: (xs: List<Str>) -> Str { list.join(xs, ",") }
  export api map_echo :: (m: Map<Str, Str>) -> Str { option.unwrap_or(map.get(m, "k"), "") }
  export api holder_name :: (h: Holder) -> Str { h.name }
  export api session_label :: (s: Session) -> Str { s.label }

  SEED_BYTES: Bytes :: bytes.from_str("seed")

  export api Blob :: struct {
    data: Bytes
    label: Str
  }

  export api Packet :: enum {
    Raw(Bytes)
    Label(Str)
  }

  export api bytes_echo :: (b: Bytes) -> Bytes { b }
  export api seed_bytes_copy :: () -> Bytes { SEED_BYTES }
  export api bytes_to_str_opt :: (b: Bytes) -> Option<Str> { bytes.to_str(b) }
  export api bytes_len :: (b: Bytes) -> Int { bytes.len(b) }
  export api blob_data :: (b: Blob) -> Bytes { b.data }
  export api raw_payload :: (p: Packet) -> Bytes {
    match p {
      Packet.Raw(data) => data
      Packet.Label(_) => bytes.empty()
    }
  }
}
"#;

const COLLECTION_SOURCE: &str = r#"collections_api :: package {
  SEED_LIST: List<Int> :: [7, 8]
  SEED_DICT: Dict<Int> :: ["b": 2, "a": 1]
  SEED_MAP: Map<Str, Int> :: map.empty().insert("b", 2).insert("a", 1)
  SEED_SET: Set<Int> :: set.empty().insert(3).insert(1).insert(2)
  SEED_NESTED: List<List<Int>> :: [[1, 2], [3]]
  SEED_COMPOSITE_MAP: Map<Point, Int> :: map.empty()
    .insert(Point(x: 2, y: 0), 2)
    .insert(Point(x: 1, y: 0), 1)
  SEED_COMPOSITE_SET: Set<Point> :: set.empty()
    .insert(Point(x: 2, y: 0))
    .insert(Point(x: 1, y: 0))

  export api Point :: struct {
    x: Int
    y: Int
  }

  export api Holder :: struct {
    items: List<Int>
    lookup: Map<Str, Int>
  }

  SEED_HOLDER: Holder :: Holder(
    items: [4, 5],
    lookup: map.empty().insert("x", 9)
  )

  export api list_items :: () -> List<Int> { SEED_LIST }
  export api list_echo :: (xs: List<Int>) -> List<Int> { xs }
  export api dict_items :: () -> Dict<Int> { SEED_DICT }
  export api dict_echo :: (d: Dict<Int>) -> Dict<Int> { d }
  export api map_items :: () -> Map<Str, Int> { SEED_MAP }
  export api map_echo :: (m: Map<Str, Int>) -> Map<Str, Int> { m }
  export api set_items :: () -> Set<Int> { SEED_SET }
  export api set_echo :: (s: Set<Int>) -> Set<Int> { s }
  export api nested_list :: () -> List<List<Int>> { SEED_NESTED }
  export api nested_echo :: (xs: List<List<Int>>) -> List<List<Int>> { xs }
  export api holder_items :: () -> Holder { SEED_HOLDER }
  export api holder_echo :: (h: Holder) -> Holder { h }
  export api composite_map :: () -> Map<Point, Int> { SEED_COMPOSITE_MAP }
  export api composite_map_keys :: () -> List<Point> { SEED_COMPOSITE_MAP.keys() }
  export api composite_map_get :: (p: Point) -> Option<Int> { map.get(SEED_COMPOSITE_MAP, p) }
  export api composite_map_echo :: (m: Map<Point, Int>) -> Map<Point, Int> { m }
  export api composite_set :: () -> Set<Point> { SEED_COMPOSITE_SET }
  export api composite_set_contains :: (p: Point) -> Bool { set.contains(SEED_COMPOSITE_SET, p) }
  export api composite_set_echo :: (s: Set<Point>) -> Set<Point> { s }
  export api maybe_dict :: () -> Option<Dict<Int>> { Some(SEED_DICT) }
  export api maybe_map :: () -> Option<Map<Str, Int>> { Some(SEED_MAP) }
  export api desc_list :: (xs: List<Int>) -> Str { `${xs}` }
  export api desc_dict :: (d: Dict<Int>) -> Str { `${d}` }
  export api desc_map :: (m: Map<Str, Int>) -> Str { `${m}` }
  export api desc_set :: (s: Set<Int>) -> Str { `${s}` }
}
"#;

fn build(entry: &Path, target: &str, out: &Path) {
    let status = Command::new(bin())
        .args(["build", "-t", target])
        .arg(entry)
        .arg("--out")
        .arg(out)
        .status()
        .unwrap();
    assert!(status.success(), "build failed for {target}");
}

#[test]
fn rust_native_api_boundary_and_value_isolation() {
    let dir = temp_dir("rs");
    let entry = dir.join("native_api.lt");
    std::fs::write(&entry, SOURCE).unwrap();
    let out = dir.join("out");
    build(&entry, "rs", &out);
    let crate_dir = out.join("rs");
    std::fs::create_dir_all(crate_dir.join("examples")).unwrap();
    std::fs::write(
        crate_dir.join("examples/consumer.rs"),
        r#"use lingua_tungga_out::native_api::*;
use std::collections::BTreeMap;
fn main() {
    let mut xs = items();
    xs.push(99);
    assert_eq!(items().len(), 2);
    let mut seed = seed_copy();
    seed.push(99);
    assert_eq!(seed_copy(), vec![7, 8]);
    assert_eq!(echo("ok".to_string()), "ok");
    assert_eq!(some_empty(), Some(String::new()));
    assert_eq!(none_str(), None);
    assert!(std::panic::catch_unwind(|| echo("a\0b".to_string())).is_err());
    assert!(std::panic::catch_unwind(|| opt_echo(Some("a\0b".to_string()))).is_err());
    assert!(std::panic::catch_unwind(|| list_join(vec!["ok".into(), "a\0b".into()])).is_err());
    let mut map = BTreeMap::new();
    map.insert("k".to_string(), "a\0b".to_string());
    assert!(std::panic::catch_unwind(|| map_echo(map)).is_err());
    let holder = Holder { name: "a\0b".to_string(), note: "ok".to_string() };
    assert!(std::panic::catch_unwind(|| holder_name(holder)).is_err());
    let session = Session { conn: std::ptr::null_mut(), label: "ok".to_string() };
    assert_eq!(session_label(session), "ok");
    let bad_session = Session { conn: std::ptr::null_mut(), label: "a\0b".to_string() };
    assert!(std::panic::catch_unwind(|| session_label(bad_session)).is_err());
    let mut raw = bytes_echo(vec![0xff, 0, 1]);
    assert_eq!(raw, vec![0xff, 0, 1]);
    raw[0] = 0;
    assert_eq!(bytes_len(raw), 3);
    assert_eq!(bytes_to_str_opt(vec![0xff]), None);
    assert_eq!(bytes_to_str_opt(vec![0]), None);
    assert_eq!(bytes_to_str_opt(Vec::new()), Some(String::new()));
    assert_eq!(bytes_to_str_opt(b"ok".to_vec()), Some("ok".to_string()));
    let mut seed = seed_bytes_copy();
    seed[0] = b'x';
    assert_eq!(seed_bytes_copy(), b"seed".to_vec());
    let blob = Blob { data: vec![1, 2, 3], label: "b".to_string() };
    assert_eq!(blob_data(blob), vec![1, 2, 3]);
    assert_eq!(raw_payload(Packet::Raw(vec![9, 8])), vec![9, 8]);
    assert_eq!(raw_payload(Packet::Label("x".to_string())), Vec::<u8>::new());
}
"#,
    )
    .unwrap();
    let status = Command::new("cargo")
        .args(["run", "--quiet", "--manifest-path"])
        .arg(crate_dir.join("Cargo.toml"))
        .args(["--example", "consumer"])
        .status()
        .unwrap();
    assert!(status.success(), "Rust native api consumer failed");
}

#[cfg(unix)]
#[test]
fn go_native_api_boundary_and_value_isolation() {
    let dir = temp_dir("go");
    let entry = dir.join("native_api.lt");
    std::fs::write(&entry, SOURCE).unwrap();
    let out = dir.join("out");
    build(&entry, "go", &out);
    let go_dir = out.join("go");
    let consumer = go_dir.join("cmd/contract/main.go");
    std::fs::create_dir_all(consumer.parent().unwrap()).unwrap();
    std::fs::write(
        &consumer,
        r#"package main

import (
	api "linguatungga/gen/native_api"
	lt "linguatungga/lt"
)

func main() {
	xs := api.Items()
	xs = append(xs, 99)
	if len(api.Items()) != 2 { panic("value isolation") }
	seed := api.SeedCopy()
	seed = append(seed, 99)
	if len(api.SeedCopy()) != 2 || api.SeedCopy()[0] != 7 { panic("binding isolation") }
	if api.Echo("ok") != "ok" { panic("echo") }
	if api.SomeEmpty().Tag != "some" { panic("some_empty") }
	if api.NoneStr().Tag != "none" { panic("none_str") }
	expectPanic := func(fn func()) {
		defer func() { if recover() == nil { panic("expected validation trap") } }()
		fn()
	}
	expectPanic(func() { api.Echo("\xff") })
	expectPanic(func() { api.OptEcho(lt.Some("a\x00b")) })
	expectPanic(func() { api.ListJoin([]string{"ok", "a\x00b"}) })
	expectPanic(func() { api.MapEcho(map[string]string{"k": "a\x00b"}) })
	expectPanic(func() { api.HolderName(api.Holder{Name: "a\x00b", Note: "ok"}) })
	if api.SessionLabel(api.Session{Conn: "a\x00b", Label: "ok"}) != "ok" { panic("handle skipped") }
	expectPanic(func() { api.SessionLabel(api.Session{Conn: "a\x00b", Label: "a\x00b"}) })
	raw := api.BytesEcho([]byte{0xff, 0, 1})
	if len(raw) != 3 || raw[0] != 0xff || raw[1] != 0 || raw[2] != 1 { panic("bytes echo") }
	if api.BytesLen(raw) != 3 { panic("bytes len") }
	if api.BytesToStrOpt([]byte{0xff}).Tag != "none" { panic("invalid utf8") }
	if api.BytesToStrOpt([]byte{0}).Tag != "none" { panic("nul") }
	if api.BytesToStrOpt([]byte{}).Tag != "some" { panic("empty bytes") }
	if api.BytesToStrOpt([]byte("ok")).Values[0].(string) != "ok" { panic("valid bytes") }
	bytesSeed := api.SeedBytesCopy()
	bytesSeed[0] = 'x'
	if string(api.SeedBytesCopy()) != "seed" { panic("binding isolation") }
	if string(api.BlobData(api.NewBlob([]byte{1, 2, 3}, "b"))) != "\x01\x02\x03" { panic("field bytes") }
	if string(api.RawPayload(api.PacketRaw([]byte{9, 8}))) != "\x09\x08" { panic("payload bytes") }
	if len(api.RawPayload(api.PacketLabel("x"))) != 0 { panic("payload empty") }
}
"#,
    )
    .unwrap();
    let status = Command::new("go")
        .args(["run", "./cmd/contract"])
        .current_dir(&go_dir)
        .status()
        .unwrap();
    assert!(status.success(), "Go native api consumer failed");
}

#[cfg(unix)]
#[test]
fn python_native_api_boundary_and_value_isolation() {
    let dir = temp_dir("py");
    let entry = dir.join("native_api.lt");
    std::fs::write(&entry, SOURCE).unwrap();
    let out = dir.join("out");
    build(&entry, "py", &out);
    let script = dir.join("consumer.py");
    std::fs::write(
        &script,
        r#"import sys
sys.path.insert(0, ".")
sys.path.insert(0, "gen")
import native_api as api
import lt_runtime as lt_rt

xs = api.items()
xs.append(99)
assert api.items() == [1, 2], "value isolation"
seed = api.seed_copy()
seed.append(99)
assert api.seed_copy() == [7, 8], "binding isolation"
assert api.echo("ok") == "ok"
assert api.some_empty().tag == "some"
assert api.none_str().tag == "none"

def expect_error(fn):
    try:
        fn()
        raise AssertionError("expected validation error")
    except ValueError:
        pass

expect_error(lambda: api.echo("a\0b"))
expect_error(lambda: api.opt_echo(lt_rt.Some("a\0b")))
expect_error(lambda: api.list_join(["ok", "a\0b"]))
expect_error(lambda: api.map_echo({"k": "a\0b"}))
expect_error(lambda: api.holder_name(api.Holder(name="a\0b", note="ok")))
assert api.session_label(api.Session(conn="a\0b", label="ok")) == "ok"
expect_error(lambda: api.session_label(api.Session(conn="a\0b", label="a\0b")))
assert api.bytes_echo(b"\xff\x00\x01") == b"\xff\x00\x01"
assert api.bytes_len(b"\xff\x00\x01") == 3
assert api.bytes_to_str_opt(b"\xff").tag == "none"
assert api.bytes_to_str_opt(b"\x00").tag == "none"
assert api.bytes_to_str_opt(b"").tag == "some"
assert api.bytes_to_str_opt(b"ok").values[0] == "ok"
assert api.seed_bytes_copy() == b"seed"
assert api.blob_data(api.Blob(data=b"\x01\x02\x03", label="b")) == b"\x01\x02\x03"
assert api.raw_payload(api.Packet.raw(b"\x09\x08")) == b"\x09\x08"
assert api.raw_payload(api.Packet.label("x")) == b""
"#,
    )
    .unwrap();
    let status = Command::new("python3")
        .arg(&script)
        .current_dir(out.join("py"))
        .status()
        .unwrap();
    assert!(status.success(), "Python native api consumer failed");
}

#[test]
fn typescript_native_api_typechecks_and_validates() {
    let dir = temp_dir("ts");
    let entry = dir.join("native_api.lt");
    std::fs::write(&entry, SOURCE).unwrap();
    let out = dir.join("out");
    build(&entry, "ts", &out);
    let source = std::fs::read_to_string(out.join("ts/src/native_api.ts")).unwrap();
    assert!(source.contains("lt.validateStr(s);"), "{source}");
    assert!(
        source.contains("export function bytesEcho(b: Uint8Array): Uint8Array"),
        "{source}"
    );
    assert!(
        source.contains("export function bytesToStrOpt(b: Uint8Array): lt.Opt<string>"),
        "{source}"
    );
    assert!(
        source.contains("export function blobData(b: Blob): Uint8Array"),
        "{source}"
    );

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tsc = root.join("site/node_modules/.bin/tsc");
    if tsc.is_file() {
        let status = Command::new(&tsc)
            .args(["-p", "tsconfig.json"])
            .current_dir(out.join("ts"))
            .status()
            .unwrap();
        assert!(status.success(), "generated TS package did not typecheck");
    }
}

#[cfg(unix)]
#[test]
fn c_native_api_option_str_and_boundary_validation() {
    let dir = temp_dir("c");
    let entry = dir.join("native_api.lt");
    std::fs::write(&entry, SOURCE).unwrap();
    let out = dir.join("out");
    build(&entry, "c", &out);
    let c_dir = out.join("c");
    let consumer = dir.join("consumer.c");
    std::fs::write(
        &consumer,
        r#"#include "lt_api.h"
#include <assert.h>
#include <string.h>

int main(void) {
    lt_list xs = native_api_items();
    assert(lt_list_len(&xs) == 2);
    lt_list seed = native_api_seed_copy();
    assert(lt_list_len(&seed) == 2);
    assert(*(const int64_t *)lt_list_at(&seed, 0) == 7);
    lt_list seed2 = native_api_seed_copy();
    assert(lt_list_len(&seed2) == 2);
    assert(strcmp(native_api_echo("ok"), "ok") == 0);
    const char *empty = native_api_some_empty();
    assert(empty != NULL && strcmp(empty, "") == 0);
    assert(native_api_none_str() == NULL);
    native_api_Session session = { .conn = (void *)"a", .label = "ok" };
    assert(strcmp(native_api_session_label(session), "ok") == 0);
    const uint8_t raw_bytes[3] = { 0xff, 0, 1 };
    lt_bytes raw = { .data = raw_bytes, .len = 3 };
    lt_bytes echoed = native_api_bytes_echo(raw);
    assert(echoed.len == 3 && memcmp(echoed.data, raw_bytes, 3) == 0);
    assert(native_api_bytes_len(raw) == 3);
    assert(native_api_bytes_to_str_opt(raw) == NULL);
    const uint8_t nul_bytes[1] = { 0 };
    lt_bytes nul = { .data = nul_bytes, .len = 1 };
    assert(native_api_bytes_to_str_opt(nul) == NULL);
    lt_bytes empty_bytes = lt_bytes_empty();
    const char *empty_text = native_api_bytes_to_str_opt(empty_bytes);
    assert(empty_text != NULL && strcmp(empty_text, "") == 0);
    const uint8_t ok_bytes[2] = { 'o', 'k' };
    lt_bytes ok = { .data = ok_bytes, .len = 2 };
    assert(strcmp(native_api_bytes_to_str_opt(ok), "ok") == 0);
    lt_bytes seed_bytes = native_api_seed_bytes_copy();
    assert(seed_bytes.len == 4 && memcmp(seed_bytes.data, "seed", 4) == 0);
    assert(native_api_bytes_echo((lt_bytes){ .data = (const uint8_t *)"ab", .len = 2 }).len == 2);
    native_api_Blob blob = { .data = raw, .label = "b" };
    assert(memcmp(native_api_blob_data(blob).data, raw_bytes, 3) == 0);
    lt_arena_reset();
    return 0;
}
"#,
    )
    .unwrap();
    let status = Command::new("cc")
        .args(["-std=c11", "-Wall", "-Wextra", "-I"])
        .arg(&c_dir)
        .arg(c_dir.join("lt_runtime.c"))
        .arg(c_dir.join("lt_bytes.c"))
        .arg(c_dir.join("lt_gen.c"))
        .arg(&consumer)
        .args(["-lm", "-o"])
        .arg(dir.join("consumer"))
        .status()
        .unwrap();
    assert!(status.success(), "C consumer did not compile");
    assert!(Command::new(dir.join("consumer"))
        .status()
        .unwrap()
        .success());

    let bad = dir.join("bad.c");
    std::fs::write(
        &bad,
        r#"#include "lt_api.h"
#include <string.h>
int main(int argc, char **argv) {
    (void)argc;
    if (strcmp(argv[1], "echo") == 0) native_api_echo("\xff");
    if (strcmp(argv[1], "opt") == 0) native_api_opt_echo("\xff");
    if (strcmp(argv[1], "list") == 0) {
        lt_list list = lt_list_new(sizeof(const char *));
        const char *bad = "\xff";
        list = lt_list_push(list, &bad);
        native_api_list_join(list);
    }
    if (strcmp(argv[1], "map") == 0) {
        lt_map map = lt_map_new(sizeof(lt_str), sizeof(lt_str), NULL, NULL);
        lt_str v = "\xff";
        map = lt_map_insert(map, &v, &v);
        native_api_map_echo(map);
    }
    if (strcmp(argv[1], "struct") == 0) {
        native_api_Holder h = { .name = "\xff", .note = "ok" };
        native_api_holder_name(h);
    }
    if (strcmp(argv[1], "session") == 0) {
        native_api_Session s = { .conn = (void *)"a", .label = "\xff" };
        native_api_session_label(s);
    }
    return 0;
}
"#,
    )
    .unwrap();
    let status = Command::new("cc")
        .args(["-std=c11", "-Wall", "-Wextra", "-I"])
        .arg(&c_dir)
        .arg(c_dir.join("lt_runtime.c"))
        .arg(c_dir.join("lt_bytes.c"))
        .arg(c_dir.join("lt_gen.c"))
        .arg(&bad)
        .args(["-lm", "-o"])
        .arg(dir.join("bad"))
        .status()
        .unwrap();
    assert!(status.success(), "C invalid-input consumer did not compile");
    for case in ["echo", "opt", "list", "map", "struct", "session"] {
        let run = Command::new(dir.join("bad")).arg(case).status().unwrap();
        assert!(!run.success(), "invalid UTF-8 must trap in C case {case}");
    }
}

#[test]
fn c_rejects_generic_api_declarations() {
    let dir = temp_dir("c-generic-api");
    let entry = dir.join("generic.lt");
    std::fs::write(
        &entry,
        "generic_api :: package {\n  api identity<T> :: (value: T) -> T { value }\n}\n",
    )
    .unwrap();
    let output = Command::new(bin())
        .args(["build", "-t", "c"])
        .arg(&entry)
        .arg("--out")
        .arg(dir.join("out"))
        .output()
        .unwrap();
    assert!(!output.status.success(), "generic api fn must fail for C");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot represent generic `api identity :: ...`"),
        "unexpected stderr: {stderr}"
    );
}

#[test]
fn rust_generic_api_validation_bounds_compile() {
    let dir = temp_dir("rs-generic");
    let entry = dir.join("generic.lt");
    std::fs::write(
        &entry,
        r#"generic_api :: package {
  export api Point :: struct {
    name: Str
    x: Int
  }
  export api Named<T> :: struct {
    name: Str
    value: T
  }
  export api id<T> :: (value: T) -> T { value }
  export api keep :: (n: Named<Point>) -> Str { n.name }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build(&entry, "rs", &out);
    let status = Command::new("cargo")
        .args(["check", "--quiet", "--manifest-path"])
        .arg(out.join("rs/Cargo.toml"))
        .status()
        .unwrap();
    assert!(
        status.success(),
        "Rust generic api validation bounds did not build"
    );
}

#[test]
fn native_targets_validate_generic_api_parameters() {
    let dir = temp_dir("generic-validation");
    let entry = dir.join("generic.lt");
    std::fs::write(
        &entry,
        "generic_api :: package {\n  export api echo<T> :: (value: T) -> T { value }\n}\n",
    )
    .unwrap();
    let out = dir.join("out");
    for target in ["ts", "py", "go"] {
        build(&entry, target, &out);
    }
    let ts = std::fs::read_to_string(out.join("ts/src/generic_api.ts")).unwrap();
    assert!(ts.contains("lt.validateAny(value);"), "{ts}");
    let py = std::fs::read_to_string(out.join("py/gen/generic_api.py")).unwrap();
    assert!(py.contains("_lt.validate_any(value)"), "{py}");
    let go = std::fs::read_to_string(out.join("go/gen/generic_api/generic_api.go")).unwrap();
    assert!(go.contains("lt.ValidateAny(value)"), "{go}");
}

#[test]
fn rust_handle_and_fn_leaves_build_in_api_validation() {
    let dir = temp_dir("rs-leaves");
    let entry = dir.join("leaves.lt");
    std::fs::write(
        &entry,
        r#"leaves :: package {
  export api Opaque :: handle
  export api Both<T> :: struct { value: T }

  export api res_handle :: (r: Result<Opaque, Str>) -> Int {
    match r {
      Ok(_) => 1
      Err(_) => 0
    }
  }

  export api list_handle :: (xs: List<Opaque>) -> Int { list.len(xs) }
  export api map_handle :: (m: Map<Str, Opaque>) -> Int { map.len(m) }
  export api both_handle :: (b: Both<Opaque>) -> Int { 1 }
  export api both_fn :: (b: Both<(Int) -> Int>) -> Int { 1 }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build(&entry, "rs", &out);
    let status = Command::new("cargo")
        .args(["check", "--quiet", "--manifest-path"])
        .arg(out.join("rs/Cargo.toml"))
        .status()
        .unwrap();
    assert!(
        status.success(),
        "Rust api with handle/fn leaves did not build"
    );
}

#[cfg(unix)]
#[test]
fn go_native_collection_api_and_value_isolation() {
    let dir = temp_dir("go-collections");
    let entry = dir.join("collections_api.lt");
    std::fs::write(&entry, COLLECTION_SOURCE).unwrap();
    let out = dir.join("out");
    build(&entry, "go", &out);
    let go_dir = out.join("go");
    let consumer = go_dir.join("cmd/contract/main.go");
    std::fs::create_dir_all(consumer.parent().unwrap()).unwrap();
    std::fs::write(
        &consumer,
        r#"package main

import (
	api "linguatungga/gen/collections_api"
	lt "linguatungga/lt"
)

func main() {
	xs := api.ListItems()
	xs = append(xs, 99)
	if len(api.ListItems()) != 2 || api.ListItems()[0] != 7 { panic("list binding isolation") }
	inp := []int64{1, 2}
	out := api.ListEcho(inp)
	out[0] = 9
	if inp[0] != 1 || api.ListEcho(inp)[0] != 1 { panic("list boundary isolation") }
	if api.DescList([]int64{1, 2}) != "List(1, 2)" { panic("list display") }
	if lt.Disp(api.MaybeDict()) != "Some(Dict(b: 2, a: 1))" { panic("option dict display") }
	if lt.Disp(api.MaybeMap()) != "Some(Map(a: 1, b: 2))" { panic("option map display") }

	d := api.DictItems()
	d.Entries[0].Value = 99
	if api.DictItems().Entries[0].Value != 2 { panic("dict binding isolation") }
	if len(api.DictItems().Keys()) != 2 || api.DictItems().Keys()[0] != "b" { panic("dict order") }
	inpDict := lt.NewDict([]lt.DictEntry[int64]{{Key: "z", Value: 5}})
	outDict := api.DictEcho(inpDict)
	if outDict.Insert("z", 6).Get("z").Values[0].(int64) != 6 { panic("dict echo") }
	if api.DescDict(inpDict) != "Dict(z: 5)" { panic("dict display") }

	m := api.MapItems()
	m["c"] = 3
	if len(api.MapItems()) != 2 { panic("map binding isolation") }
	inpMap := map[string]int64{"x": 1}
	outMap := api.MapEcho(inpMap)
	outMap["x"] = 9
	if inpMap["x"] != 1 { panic("map boundary isolation") }
	if api.DescMap(map[string]int64{"a": 1, "b": 2}) != "Map(a: 1, b: 2)" { panic("map display") }

	s := api.SetItems()
	s[int64(99)] = struct{}{}
	if len(api.SetItems()) != 3 { panic("set binding isolation") }
	inpSet := map[int64]struct{}{1: {}}
	outSet := api.SetEcho(inpSet)
	outSet[2] = struct{}{}
	if len(inpSet) != 1 { panic("set boundary isolation") }
	if api.DescSet(map[int64]struct{}{1: {}, 2: {}}) != "Set(1, 2)" { panic("set display") }

	nested := api.NestedList()
	nested[0][0] = 99
	if api.NestedList()[0][0] != 1 { panic("nested list binding isolation") }
	inpNested := [][]int64{{4}}
	outNested := api.NestedEcho(inpNested)
	outNested[0][0] = 9
	if inpNested[0][0] != 4 { panic("nested list boundary isolation") }

	holder := api.HolderItems()
	holder.Items[0] = 99
	if api.HolderItems().Items[0] != 4 { panic("holder binding isolation") }
	inpHolder := api.NewHolder([]int64{8}, map[string]int64{"y": 2})
	outHolder := api.HolderEcho(inpHolder)
	outHolder.Items[0] = 9
	if inpHolder.Items[0] != 8 { panic("holder boundary isolation") }

	cm := api.CompositeMap()
	cm.Entries[0].Value = 99
	if api.CompositeMap().Entries[0].Value != 1 { panic("composite map isolation") }
	keys := api.CompositeMapKeys()
	if len(keys) != 2 || keys[0].X != 1 || keys[1].X != 2 { panic("composite map order") }
	if api.CompositeMapGet(api.Point{X: 2, Y: 0}).Values[0].(int64) != 2 { panic("composite map get") }
	compositeIn := api.CompositeMapEcho(lt.NewMap[api.Point, int64]())
	if len(compositeIn.Entries) != 0 { panic("composite map echo") }
	cs := api.CompositeSet()
	if cs.LtCmp(cs) != 0 || !api.CompositeSetContains(api.Point{X: 1, Y: 0}) { panic("composite set") }
	csIn := api.CompositeSetEcho(lt.NewSet[api.Point]())
	if len(csIn.Items) != 0 { panic("composite set echo") }
}
"#,
    )
    .unwrap();
    let status = Command::new("go")
        .args(["run", "./cmd/contract"])
        .current_dir(&go_dir)
        .status()
        .unwrap();
    assert!(status.success(), "Go native collection api consumer failed");
}

#[cfg(unix)]
#[test]
fn python_native_collection_api_and_value_isolation() {
    let dir = temp_dir("py-collections");
    let entry = dir.join("collections_api.lt");
    std::fs::write(&entry, COLLECTION_SOURCE).unwrap();
    let out = dir.join("out");
    build(&entry, "py", &out);
    let script = dir.join("consumer.py");
    std::fs::write(
        &script,
        r#"import sys
sys.path.insert(0, ".")
sys.path.insert(0, "gen")
import collections_api as api
import lt_runtime as lt_rt

xs = api.list_items()
xs.append(99)
assert api.list_items() == [7, 8]
inp = [1, 2]
out = api.list_echo(inp)
out.append(3)
assert inp == [1, 2]
assert api.list_echo(inp) == [1, 2]
assert api.desc_list([1, 2]) == "List(1, 2)"

d = api.dict_items()
d["c"] = 3
assert api.dict_items() == {"b": 2, "a": 1}
assert list(api.dict_items().keys()) == ["b", "a"]
out_dict = api.dict_echo({"z": 5})
out_dict["z"] = 6
assert api.desc_dict({"z": 5}) == "Dict(z: 5)"
assert str(api.maybe_dict()) == "Some(Dict(b: 2, a: 1))"
assert str(api.maybe_map()) == "Some(Map(a: 1, b: 2))"

m = api.map_items()
m["c"] = 3
assert api.map_items() == {"a": 1, "b": 2}
assert list(api.map_items().keys()) == ["a", "b"]
inp_map = {"x": 1}
out_map = api.map_echo(inp_map)
out_map["x"] = 9
assert inp_map["x"] == 1
assert api.desc_map({"a": 1, "b": 2}) == "Map(a: 1, b: 2)"

s = api.set_items()
s.add(99)
assert api.set_items() == {1, 2, 3}
inp_set = {1}
out_set = api.set_echo(inp_set)
out_set.add(2)
assert inp_set == {1}
assert api.desc_set({1, 2}) == "Set(1, 2)"

nested = api.nested_list()
nested[0].append(99)
assert api.nested_list() == [[1, 2], [3]]
inp_nested = [[4]]
out_nested = api.nested_echo(inp_nested)
out_nested[0].append(9)
assert inp_nested == [[4]]

holder = api.holder_items()
holder.items.append(99)
assert api.holder_items().items == [4, 5]
inp_holder = api.Holder(items=[8], lookup={"y": 2})
out_holder = api.holder_echo(inp_holder)
out_holder.items.append(9)
assert inp_holder.items == [8]

cm = api.composite_map()
assert len(api.composite_map_keys()) == 2
assert api.composite_map_get(api.Point(x=2, y=0)).values[0] == 2
assert api.composite_map_echo(cm) is not cm
assert api.composite_set_contains(api.Point(x=1, y=0)) is True
cs = api.composite_set()
assert api.composite_set_echo(cs) is not cs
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
        "Python native collection api consumer failed"
    );
}

#[test]
fn typescript_native_collection_api_signatures() {
    let dir = temp_dir("ts-collections");
    let entry = dir.join("collections_api.lt");
    std::fs::write(&entry, COLLECTION_SOURCE).unwrap();
    let out = dir.join("out");
    build(&entry, "ts", &out);
    let source = std::fs::read_to_string(out.join("ts/src/collections_api.ts")).unwrap();
    assert!(
        source.contains("export function listItems(): readonly bigint[]"),
        "{source}"
    );
    assert!(
        source.contains("export function dictItems(): Map<string, bigint>"),
        "{source}"
    );
    assert!(
        source.contains("export function mapItems(): Map<string, bigint>"),
        "{source}"
    );
    assert!(
        source.contains("export function compositeMap(): lt.LMap<Point, bigint>"),
        "{source}"
    );
    assert!(
        source.contains("export function setItems(): Set<bigint>"),
        "{source}"
    );
    assert!(
        source.contains("export function compositeSet(): lt.LSet<Point>"),
        "{source}"
    );
    assert!(
        source.contains("readonly items: readonly bigint[];"),
        "{source}"
    );
    root_tsc_check(&out);
}

fn root_tsc_check(out: &std::path::Path) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tsc = root.join("site/node_modules/.bin/tsc");
    if tsc.is_file() {
        let status = Command::new(&tsc)
            .args(["-p", "tsconfig.json"])
            .current_dir(out.join("ts"))
            .status()
            .unwrap();
        assert!(status.success(), "generated TS package did not typecheck");
    }
}
