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
  bytes, list { List }, map { Map }, option :: use "std"
  SEED: List<I64> :: [7, 8]

  Holder :: api struct {
    name: Utf8
    note: Utf8
  }

  Opaque :: api handle

  Session :: api struct {
    conn: Opaque
    label: Utf8
  }

  items :: api () -> List<I64> { [1, 2] }
  seed_copy :: api () -> List<I64> { SEED }
  echo :: api (s: Utf8) -> Utf8 { s }
  some_empty :: api () -> Option<Utf8> { Some("") }
  none_str :: api () -> Option<Utf8> { None }
  opt_echo :: api (v: Option<Utf8>) -> Utf8 { option.unwrap_or(v, "") }
  list_join :: api (xs: List<Utf8>) -> Utf8 { list.join(xs, ",") }
  map_echo :: api (m: Map<Utf8, Utf8>) -> Utf8 { option.unwrap_or(map.get(m, "k"), "") }
  holder_name :: api (h: Holder) -> Utf8 { h.name }
  session_label :: api (s: Session) -> Utf8 { s.label }

  SEED_BYTES: Bytes :: bytes.from_utf8("seed")

  Blob :: api struct {
    data: Bytes
    label: Utf8
  }

  Packet :: api enum {
    Raw(Bytes)
    Label(Utf8)
  }

  bytes_echo :: api (b: Bytes) -> Bytes { b }
  seed_bytes_copy :: api () -> Bytes { SEED_BYTES }
  bytes_to_str_opt :: api (b: Bytes) -> Option<Utf8> { bytes.to_utf8(b) }
  bytes_len :: api (b: Bytes) -> U64 { bytes.len(b) }
  blob_data :: api (b: Blob) -> Bytes { b.data }
  raw_payload :: api (p: Packet) -> Bytes {
    match p {
      Packet.Raw(data) => data
      Packet.Label(_) => bytes.empty()
    }
  }

  expose { Blob, Holder, Opaque, Packet, Session, blob_data, bytes_echo, bytes_len, bytes_to_str_opt, echo, holder_name, items, list_join, map_echo, none_str, opt_echo, raw_payload, seed_bytes_copy, seed_copy, session_label, some_empty }
}
"#;

const COLLECTION_SOURCE: &str = r#"collections_api :: package {
  dict { Dict }, list { List }, map { Map }, set { Set } :: use "std"
  SEED_LIST: List<I64> :: [7, 8]
  SEED_DICT: Dict<I64> :: ["b": 2, "a": 1]
  SEED_MAP: Map<Utf8, I64> :: map.empty().insert("b", 2).insert("a", 1)
  SEED_SET: Set<I64> :: set.empty().insert(3).insert(1).insert(2)
  SEED_NESTED: List<List<I64>> :: [[1, 2], [3]]
  SEED_COMPOSITE_MAP: Map<Point, I64> :: map.empty()
    .insert(Point(x: 2, y: 0), 2)
    .insert(Point(x: 1, y: 0), 1)
  SEED_COMPOSITE_SET: Set<Point> :: set.empty()
    .insert(Point(x: 2, y: 0))
    .insert(Point(x: 1, y: 0))

  Point :: api struct {
    x: I64
    y: I64
  }

  Holder :: api struct {
    items: List<I64>
    lookup: Map<Utf8, I64>
  }

  SEED_HOLDER: Holder :: Holder(
    items: [4, 5],
    lookup: map.empty().insert("x", 9)
  )

  list_items :: api () -> List<I64> { SEED_LIST }
  list_echo :: api (xs: List<I64>) -> List<I64> { xs }
  dict_items :: api () -> Dict<I64> { SEED_DICT }
  dict_echo :: api (d: Dict<I64>) -> Dict<I64> { d }
  map_items :: api () -> Map<Utf8, I64> { SEED_MAP }
  map_echo :: api (m: Map<Utf8, I64>) -> Map<Utf8, I64> { m }
  set_items :: api () -> Set<I64> { SEED_SET }
  set_echo :: api (s: Set<I64>) -> Set<I64> { s }
  nested_list :: api () -> List<List<I64>> { SEED_NESTED }
  nested_echo :: api (xs: List<List<I64>>) -> List<List<I64>> { xs }
  holder_items :: api () -> Holder { SEED_HOLDER }
  holder_echo :: api (h: Holder) -> Holder { h }
  composite_map :: api () -> Map<Point, I64> { SEED_COMPOSITE_MAP }
  composite_map_keys :: api () -> List<Point> { SEED_COMPOSITE_MAP.keys() }
  composite_map_get :: api (p: Point) -> Option<I64> { map.get(SEED_COMPOSITE_MAP, p) }
  composite_map_echo :: api (m: Map<Point, I64>) -> Map<Point, I64> { m }
  composite_set :: api () -> Set<Point> { SEED_COMPOSITE_SET }
  composite_set_contains :: api (p: Point) -> Bool { set.contains(SEED_COMPOSITE_SET, p) }
  composite_set_echo :: api (s: Set<Point>) -> Set<Point> { s }
  maybe_dict :: api () -> Option<Dict<I64>> { Some(SEED_DICT) }
  maybe_map :: api () -> Option<Map<Utf8, I64>> { Some(SEED_MAP) }
  desc_list :: api (xs: List<I64>) -> Utf8 { `${xs}` }
  desc_dict :: api (d: Dict<I64>) -> Utf8 { `${d}` }
  desc_map :: api (m: Map<Utf8, I64>) -> Utf8 { `${m}` }
  desc_set :: api (s: Set<I64>) -> Utf8 { `${s}` }

  expose { Holder, Point, composite_map, composite_map_echo, composite_map_get, composite_map_keys, composite_set, composite_set_contains, composite_set_echo, desc_dict, desc_list, desc_map, desc_set, dict_echo, dict_items, holder_echo, holder_items, list_echo, list_items, map_echo, map_items, maybe_dict, maybe_map, nested_echo, nested_list, set_echo, set_items }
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
use lingua_tungga_out::lt::{Bytes, Utf8};
use std::collections::BTreeMap;
fn main() {
    let mut xs = items();
    xs.push(99);
    assert_eq!(items().len(), 2);
    let mut seed = seed_copy();
    seed.push(99);
    assert_eq!(seed_copy(), vec![7, 8]);
    assert_eq!(echo(Utf8("ok".to_string())).0, "ok");
    assert_eq!(some_empty(), Some(Utf8(String::new())));
    assert_eq!(none_str(), None);
    assert_eq!(echo(Utf8("a\0b".to_string())).0, "a\0b");
    assert_eq!(opt_echo(Some(Utf8("a\0b".to_string()))).0, "a\0b");
    assert_eq!(list_join(vec![Utf8("ok".into()), Utf8("a\0b".into())]).0, "ok,a\0b");
    let mut map = BTreeMap::new();
    map.insert(Utf8("k".into()), Utf8("a\0b".into()));
    assert_eq!(map_echo(map).0, "a\0b");
    let holder = Holder { name: Utf8("a\0b".into()), note: Utf8("ok".into()) };
    assert_eq!(holder_name(holder).0, "a\0b");
    let session = Session { conn: std::ptr::null_mut(), label: Utf8("ok".into()) };
    assert_eq!(session_label(session).0, "ok");
    let nul_session = Session { conn: std::ptr::null_mut(), label: Utf8("a\0b".into()) };
    assert_eq!(session_label(nul_session).0, "a\0b");
    let mut raw = bytes_echo(Bytes(vec![0xff, 0, 1]));
    assert_eq!(raw, Bytes(vec![0xff, 0, 1]));
    raw.0[0] = 0;
    assert_eq!(bytes_len(raw), 3);
    assert_eq!(bytes_to_str_opt(Bytes(vec![0xff])).map(|u| u.0), None);
    assert_eq!(bytes_to_str_opt(Bytes(vec![0])).map(|u| u.0), Some("\0".to_string()));
    assert_eq!(bytes_to_str_opt(Bytes(Vec::new())).map(|u| u.0), Some(String::new()));
    assert_eq!(bytes_to_str_opt(Bytes(b"ok".to_vec())).map(|u| u.0), Some("ok".to_string()));
    let mut seed = seed_bytes_copy();
    seed.0[0] = b'x';
    assert_eq!(seed_bytes_copy(), Bytes(b"seed".to_vec()));
    let blob = Blob { data: Bytes(vec![1, 2, 3]), label: Utf8("b".into()) };
    assert_eq!(blob_data(blob), Bytes(vec![1, 2, 3]));
    assert_eq!(raw_payload(Packet::Raw(Bytes(vec![9, 8]))), Bytes(vec![9, 8]));
    assert_eq!(raw_payload(Packet::Label(Utf8("x".into()))), Bytes(Vec::new()));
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
	if api.Echo("a\x00b") != "a\x00b" { panic("nul preserved") }
	if api.OptEcho(lt.Some(lt.Utf8("a\x00b"))) != "a\x00b" { panic("opt nul") }
	if api.ListJoin([]lt.Utf8{"ok", "a\x00b"}) != "ok,a\x00b" { panic("list nul") }
	if api.MapEcho(map[lt.Utf8]lt.Utf8{lt.Utf8("k"): lt.Utf8("a\x00b")}) != "a\x00b" { panic("map nul") }
	if api.HolderName(api.Holder{Name: "a\x00b", Note: "ok"}) != "a\x00b" { panic("holder nul") }
	if api.SessionLabel(api.Session{Conn: nil, Label: "ok"}) != "ok" { panic("handle skipped") }
	if api.SessionLabel(api.Session{Conn: nil, Label: "a\x00b"}) != "a\x00b" { panic("session nul") }
	if got := string(api.Echo(lt.Utf8("\xff"))); got != "\uFFFD" { panic("utf8 conversion") }
	raw := api.BytesEcho([]byte{0xff, 0, 1})
	if len(raw) != 3 || raw[0] != 0xff || raw[1] != 0 || raw[2] != 1 { panic("bytes echo") }
	if api.BytesLen(raw) != 3 { panic("bytes len") }
	if api.BytesToStrOpt([]byte{0xff}).Tag != "none" { panic("invalid utf8") }
	if api.BytesToStrOpt([]byte{0}).Values[0].(lt.Utf8) != "\x00" { panic("nul bytes") }
	if api.BytesToStrOpt([]byte{}).Tag != "some" { panic("empty bytes") }
	if api.BytesToStrOpt([]byte("ok")).Values[0].(lt.Utf8) != "ok" { panic("valid bytes") }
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
assert api.echo("a\0b") == "a\0b"
assert api.opt_echo(lt_rt.Some("a\0b")) == "a\0b"
assert api.list_join(["ok", "a\0b"]) == "ok,a\0b"
assert api.map_echo({"k": "a\0b"}) == "a\0b"
assert api.holder_name(api.Holder(name="a\0b", note="ok")) == "a\0b"
assert api.session_label(api.Session(conn="a", label="ok")) == "ok"
assert api.session_label(api.Session(conn="a", label="a\0b")) == "a\0b"
assert api.echo("\ud800") == "\ufffd"
assert api.bytes_echo(b"\xff\x00\x01") == b"\xff\x00\x01"
assert api.bytes_len(b"\xff\x00\x01") == 3
assert api.bytes_to_str_opt(b"\xff").tag == "none"
assert api.bytes_to_str_opt(b"\x00").values[0] == "\0"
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
    assert!(
        source.contains("s = lt.boundaryText(\"utf8\", s, \"convert\");"),
        "{source}"
    );
    assert!(
        source.contains("export function bytesEcho(b: lt.Bytes): lt.Bytes"),
        "{source}"
    );
    assert!(
        source.contains("export function bytesToStrOpt(b: lt.Bytes): lt.Opt<string>"),
        "{source}"
    );
    assert!(
        source.contains("export function blobData(b: Blob): lt.Bytes"),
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

static int utf8_is(const lt_utf8 value, const char *text) {
    size_t len = strlen(text);
    return value.len == len && (len == 0 || memcmp(value.data, text, len) == 0);
}

int main(void) {
    lt_list xs = native__api_items();
    assert(lt_list_len(&xs) == 2);
    lt_list seed = native__api_seed__copy();
    assert(lt_list_len(&seed) == 2);
    assert(*(const int64_t *)lt_list_at(&seed, 0) == 7);
    lt_list seed2 = native__api_seed__copy();
    assert(lt_list_len(&seed2) == 2);
    assert(utf8_is(native__api_echo((lt_utf8){ (const uint8_t *)"ok", 2 }), "ok"));
    Lt_o_utf8 some = native__api_some__empty();
    assert(some.tag == 1 && some.value.len == 0);
    Lt_o_utf8 none = native__api_none__str();
    assert(none.tag == 0);
    lt_utf8 nul = lt_utf8_lit("a\0b", 3);
    lt_utf8 col = native__api_echo(nul);
    assert(col.len == 3 && col.data[1] == 0);
    native__api_Session session = { .conn = (void *)"a", .label = { (const uint8_t *)"ok", 2 } };
    assert(utf8_is(native__api_session__label(session), "ok"));
    const uint8_t raw_bytes[3] = { 0xff, 0, 1 };
    lt_bytes raw = { .data = raw_bytes, .len = 3 };
    lt_bytes echoed = native__api_bytes__echo(raw);
    assert(echoed.len == 3 && memcmp(echoed.data, raw_bytes, 3) == 0);
    assert(native__api_bytes__len(raw) == 3);
    assert(native__api_bytes__to__str__opt(raw).tag == 0);
    lt_bytes nul_bytes = { .data = (const uint8_t *)"\0", .len = 1 };
    Lt_o_utf8 nul_text = native__api_bytes__to__str__opt(nul_bytes);
    assert(nul_text.tag == 1 && nul_text.value.len == 1 && nul_text.value.data[0] == 0);
    lt_bytes empty_bytes = lt_bytes_empty();
    Lt_o_utf8 empty_text = native__api_bytes__to__str__opt(empty_bytes);
    assert(empty_text.tag == 1 && empty_text.value.len == 0);
    lt_bytes ok = { .data = (const uint8_t *)"ok", .len = 2 };
    assert(utf8_is(native__api_bytes__to__str__opt(ok).value, "ok"));
    lt_bytes seed_bytes = native__api_seed__bytes__copy();
    assert(seed_bytes.len == 4 && memcmp(seed_bytes.data, "seed", 4) == 0);
    assert(native__api_bytes__echo((lt_bytes){ .data = (const uint8_t *)"ab", .len = 2 }).len == 2);
    native__api_Blob blob = { .data = raw, .label = { (const uint8_t *)"b", 1 } };
    assert(memcmp(native__api_blob__data(blob).data, raw_bytes, 3) == 0);
    lt_arena_reset();
    return 0;
}
"#,
    )
    .unwrap();
    let mut c_sources: Vec<PathBuf> = std::fs::read_dir(&c_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
        .collect();
    c_sources.sort();
    let mut cc = Command::new("cc");
    cc.args(["-std=c11", "-Wall", "-Wextra", "-I"]).arg(&c_dir);
    for source in &c_sources {
        cc.arg(source);
    }
    let status = cc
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
}

#[test]
fn c_rejects_generic_api_declarations() {
    let dir = temp_dir("c-generic-api");
    let entry = dir.join("generic.lt");
    std::fs::write(
        &entry,
        "generic_api :: package {\n  identity<T> :: api (value: T) -> T { value }\n}\n",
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
  Point :: api struct {
    name: Utf8
    x: I64
  }
  Named<T> :: api struct {
    name: Utf8
    value: T
  }
  id<T> :: api (value: T) -> T { value }
  keep :: api (n: Named<Point>) -> Utf8 { n.name }

  expose { Named, Point, id, keep }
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
        "generic_api :: package {\n  echo<T> :: api (value: T) -> T { value }\n\n  expose { echo }\n}\n",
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
    assert!(go.contains("lt.Boundary(value, \"convert\")"), "{go}");
}

#[test]
fn rust_handle_and_fn_leaves_build_in_api_validation() {
    let dir = temp_dir("rs-leaves");
    let entry = dir.join("leaves.lt");
    std::fs::write(
        &entry,
        r#"leaves :: package {
  list { List }, map { Map } :: use "std"
  Opaque :: api handle
  Both<T> :: api struct { value: T }

  res_handle :: api (r: Result<Opaque, Utf8>) -> I64 {
    match r {
      Ok(_) => 1
      Err(_) => 0
    }
  }

  list_handle :: api (xs: List<Opaque>) -> U64 { list.len(xs) }
  map_handle :: api (m: Map<Utf8, Opaque>) -> U64 { map.len(m) }
  both_handle :: api (b: Both<Opaque>) -> I64 { 1 }
  apply_fn :: api (f: (I64) -> I64, x: I64) -> I64 { f(x) }

  expose { Both, Opaque, apply_fn, both_handle, list_handle, map_handle, res_handle }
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
	inpMap := map[lt.Utf8]int64{"x": 1}
	outMap := api.MapEcho(inpMap)
	outMap["x"] = 9
	if inpMap["x"] != 1 { panic("map boundary isolation") }
	if api.DescMap(map[lt.Utf8]int64{"a": 1, "b": 2}) != "Map(a: 1, b: 2)" { panic("map display") }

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
	inpHolder := api.NewHolder([]int64{8}, map[lt.Utf8]int64{"y": 2})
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
        source.contains("export function dictItems(): lt.NativeMap<string, bigint>"),
        "{source}"
    );
    assert!(
        source.contains("export function mapItems(): lt.NativeMap<string, bigint>"),
        "{source}"
    );
    assert!(
        source.contains("export function compositeMap(): lt.LMap<Point, bigint>"),
        "{source}"
    );
    assert!(
        source.contains("export function setItems(): lt.NativeSet<bigint>"),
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
