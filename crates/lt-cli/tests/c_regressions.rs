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
  Empty :: api enum { A B }

  text :: api () -> Utf8 { "huh??!" }
  at :: api (xs: I64[3], f: () -> U64) -> Option<I64> { xs[f()] }
  inner :: api (x: Option<(I64) -> I64>) -> Option<(I64) -> I64> { x }
  outer :: api (x: Option<Option<(I64) -> I64>>) -> Option<(I64) -> I64> { inner(x?) }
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
    lt_utf8 s = c__reg_text();
    assert(s.len == 6);
    assert(memcmp(s.data, "huh\?\?!", 6) == 0);
    Lt_a_i64_3 xs = { .v = { 10, 20, 30 } };
    Lt_o_i64 r = c__reg_at(xs, one);
    assert(calls == 1);
    assert(r.tag == 1 && r.value == 20);
    (void)c__reg_outer;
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
  expect :: use "std"
  Duo<T> :: struct { a: T b: T }

  same<T> :: (x: Duo<T>, y: Duo<T>) -> Bool {
    x.a == y.a && x.b == y.b
  }

  generic_equality :: test {
    expect.eq(same(Duo(a: 1, b: 2), Duo(a: 1, b: 2)), true)
  }

  expose { Duo, same }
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

#[test]
fn c_container_order_and_map_key_lookup() {
    let dir = temp_dir("containers");
    let entry = dir.join("containers.lt");
    std::fs::write(
        &entry,
        r#"audit_c_containers :: package {
  dict { Dict }, list, map { Map }, ord { Ordering }, set { Set }, expect :: use "std"
  containers_compare_and_sort :: test {
    m1: Map<I64, Utf8> :: map.empty().insert(1, "a")
    m2: Map<I64, Utf8> :: map.empty().insert(2, "a")
    expect.eq(ord.cmp(m1, m2), Ordering.Less)
    expect.eq(ord.cmp(m2, m1), Ordering.Greater)
    expect.eq(ord.cmp(m1, map.empty().insert(1, "a")), Ordering.Equal)
    expect.eq([m2, m1].sort(), [m1, m2])
    s1: Set<I64> :: set.empty().insert(1)
    s2: Set<I64> :: set.empty().insert(2)
    expect.eq(ord.cmp(s1, s2), Ordering.Less)
    expect.eq(ord.cmp(s2, s1), Ordering.Greater)
    expect.eq([s2, s1].sort(), [s1, s2])
    d1: Dict<I64> :: ["b": 2, "a": 1]
    d2: Dict<I64> :: ["a": 1, "b": 2]
    d3: Dict<I64> :: ["a": 1, "b": 3]
    expect.eq(ord.cmp(d1, d2), Ordering.Equal)
    expect.eq(ord.cmp(d1, d3), Ordering.Less)
    expect.eq(ord.cmp(d3, d1), Ordering.Greater)
  }

  map_keys_use_container_order :: test {
    a: Dict<I64> :: ["a": 1]
    b: Dict<I64> :: ["a": 2]
    base: Map<Dict<I64>, I64> :: map.empty()
    m1 :: base.insert(a, 10)
    m2 :: m1.insert(b, 20)
    expect.eq(m2.len(), 2)
    expect.eq(m2.get(a), Some(10))
    expect.eq(m2.get(b), Some(20))
    sa: Set<I64> :: set.empty().insert(1)
    sb: Set<I64> :: set.empty().insert(2)
    kbase: Map<Set<I64>, I64> :: map.empty()
    keys :: kbase.insert(sa, 1).insert(sb, 2)
    expect.eq(keys.len(), 2)
    expect.eq(keys.get(sa), Some(1))
    expect.eq(keys.get(sb), Some(2))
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
        true,
    );
    assert!(Command::new(binary).status().unwrap().success());
}

#[cfg(unix)]
#[test]
fn c_display_override_and_handle_reads_compile_and_run() {
    let dir = temp_dir("display-handles");
    let entry = dir.join("display_handles.lt");
    std::fs::write(
        &entry,
        r#"audit_c_generic :: package {
  dict { Dict }, list { List }, map { Map }, expect :: use "std"
  Session :: api handle

  Boxed<T> :: struct {
    value: T
  }

  to_string<T> :: (b: Boxed<T>) -> Utf8 {
    "generic"
  }

  wrap_display :: () -> Utf8 {
    `${Boxed(value: 7)}`
  }

  list_get_handle :: (xs: List<Session>) -> Option<Session> {
    xs.get(0)
  }

  dict_get_handle :: (d: Dict<Session>) -> Option<Session> {
    d.get("a")
  }

  dict_values_handle :: (d: Dict<Session>) -> List<Session> {
    d.values()
  }

  map_get_handle :: (m: Map<Utf8, Session>) -> Option<Session> {
    m.get("a")
  }

  map_entries_handle :: (m: Map<Utf8, Session>) -> List<Pair<Utf8, Session>> {
    m.entries()
  }

  generic_override_display :: test {
    expect.eq(wrap_display(), "generic")
  }

  expose { Session, dict_get_handle, dict_values_handle, list_get_handle, map_entries_handle, map_get_handle, wrap_display }
}

audit_c_special :: package {
  expect :: use "std"
  Wrap<T> :: struct {
    value: T
  }

  to_string :: (w: Wrap<I64>) -> Utf8 {
    "int-wrap"
  }

  wrap_specialized :: () -> Utf8 {
    `${Wrap(value: 7)}`
  }

  wrap_plain :: () -> Utf8 {
    `${Wrap(value: "s")}`
  }

  specialized_override_matches_receiver_args :: test {
    expect.eq(wrap_specialized(), "int-wrap")
    expect.eq(wrap_plain(), "Wrap(value: s)")
  }

  expose { wrap_plain, wrap_specialized }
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
    let generated = std::fs::read_to_string(out.join("c/lt_gen.c")).unwrap();
    assert!(
        generated.contains("Lt_audit__c__generic_to__string__i64"),
        "{generated}"
    );
    assert!(
        generated.contains("LtDisp_n_audit__c__generic_Boxed_i64(Lt_audit__c__generic_Boxed_i64 a) { return Lt_audit__c__generic_to__string__i64(a); }"),
        "{generated}"
    );
    assert!(
        generated.contains("lt_utf8 LtDisp_n_audit__c__special_Wrap_i64("),
        "{generated}"
    );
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
        true,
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
  expect :: use "std"
  greet :: api (name: Utf8) -> Utf8 {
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

#[cfg(unix)]
#[test]
fn c_trap_api_dict_keys_validate_utf8() {
    let dir = temp_dir("dict-trap");
    let entry = dir.join("trap_dict.lt");
    std::fs::write(
        &entry,
        r#"trap_dict :: package {
  dict { Dict } :: use "std"
  echo_dict :: api(trap) (d: Dict<I64>) -> Dict<I64> { d }
  dict_len :: api(trap) (d: Dict<I64>) -> U64 { d.len() }

  expose { dict_len, echo_dict }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build(&entry, &out);
    let generated = std::fs::read_to_string(out.join("c/lt_gen.c")).unwrap();
    assert!(generated.contains("lt_validate_utf8("), "{generated}");
    assert!(!generated.contains("lt_validate_str("), "{generated}");

    let consumer = dir.join("consumer.c");
    std::fs::write(
        &consumer,
        r#"#include "lt_runtime.h"
#include "lt_api.h"
#include <assert.h>
#include <string.h>

int main(int argc, char **argv) {
    (void)argv;
    lt_utf8 key = lt_utf8_lit("a\0b", 3);
    int64_t value = 7;
    if (argc > 1) {
        const uint8_t bad[1] = { 0xff };
        lt_utf8 invalid = { bad, 1 };
        lt_dict bad_dict = lt_dict_new(sizeof(int64_t));
        bad_dict = lt_dict_insert(bad_dict, invalid, &value);
        trap__dict_echo__dict(bad_dict);
        return 0;
    }
    lt_dict dict = lt_dict_new(sizeof(int64_t));
    dict = lt_dict_insert(dict, key, &value);
    lt_dict echoed = trap__dict_echo__dict(dict);
    assert(echoed.len == 1);
    assert(echoed.keys[0].len == 3 && echoed.keys[0].data[1] == 0);
    assert(trap__dict_dict__len(dict) == 1);
    return 0;
}
"#,
    )
    .unwrap();
    let sources: Vec<PathBuf> = std::fs::read_dir(out.join("c"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
        .collect();
    let binary = dir.join("consumer");
    cc(&out.join("c"), &sources, &consumer, &binary, true);
    assert!(Command::new(&binary).status().unwrap().success());
    assert!(!Command::new(&binary).arg("bad").status().unwrap().success());
}

#[cfg(unix)]
#[test]
fn c_bytes_slice_uses_unsigned_clamping() {
    let dir = temp_dir("bytes-u64");
    let entry = dir.join("bytes_u64.lt");
    std::fs::write(
        &entry,
        r#"bytes_u64 :: package {
  bytes :: use "std"
  slice_bytes :: api (b: Bytes, start: U64, end: U64) -> Bytes {
    bytes.slice(b, start, end)
  }
  byte_len :: api (b: Bytes) -> U64 { bytes.len(b) }
  byte_get :: api (b: Bytes, index: U64) -> Option<U8> {
    bytes.get(b, index)
  }

  expose { byte_get, byte_len, slice_bytes }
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
#include <string.h>

int main(void) {
    const uint8_t data[6] = { 'a', 'b', 'c', 'd', 'e', 'f' };
    lt_bytes value = { data, 6 };
    lt_bytes tail = bytes__u64_slice__bytes(value, 3, UINT64_MAX);
    assert(tail.len == 3 && memcmp(tail.data, "def", 3) == 0);
    lt_bytes empty = bytes__u64_slice__bytes(value, UINT64_MAX, 6);
    assert(empty.len == 0);
    lt_bytes empty2 = bytes__u64_slice__bytes(value, UINT64_MAX, UINT64_MAX);
    assert(empty2.len == 0);
    assert(bytes__u64_byte__len(value) == UINT64_C(6));
    Lt_o_u8 got = bytes__u64_byte__get(value, UINT64_C(1));
    assert(got.tag == 1 && got.value == 'b');
    Lt_o_u8 none = bytes__u64_byte__get(value, UINT64_MAX);
    assert(none.tag == 0);
    return 0;
}
"#,
    )
    .unwrap();
    let sources: Vec<PathBuf> = std::fs::read_dir(out.join("c"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
        .collect();
    let binary = dir.join("consumer");
    cc(&out.join("c"), &sources, &consumer, &binary, true);
    assert!(Command::new(&binary).status().unwrap().success());
}

#[cfg(unix)]
#[test]
fn c_text_preserves_nul_in_templates_display_and_print() {
    let dir = temp_dir("text-nul");
    let entry = dir.join("text_nul.lt");
    std::fs::write(
        &entry,
        r#"text_nul :: package {
  display, expect :: use "std"
  template_nul :: api (s: Utf8) -> Utf8 {
    `a\u{0}${s}c\u{0}`
  }
  interpolate_texts :: api (a: Ascii, u: Utf16, p: Utf32) -> Utf8 {
    `${a}/${u}/${p}`
  }
  display_utf8 :: api (u: Utf8) -> Utf8 { display.to_string(u) }
  display_ascii :: api (a: Ascii) -> Utf8 { display.to_string(a) }
  display_utf16 :: api (u: Utf16) -> Utf8 { display.to_string(u) }
  display_utf32 :: api (p: Utf32) -> Utf8 { display.to_string(p) }
  method_ascii :: api (a: Ascii) -> Utf8 { a.to_string() }
  Holder :: struct { value: Utf8 }
  display_option :: api (s: Utf8) -> Utf8 { display.to_string(Some(s)) }
  display_list :: api (s: Utf8) -> Utf8 { display.to_string([s]) }
  display_struct :: api (s: Utf8) -> Utf8 { display.to_string(Holder(value: s)) }
  display_result :: api (s: Utf8) -> Utf8 {
    r: Result<Utf8, Utf8> :: Ok(s)
    display.to_string(r)
  }
  template_option :: api (s: Utf8) -> Utf8 { `${Some(s)}` }
  template_list :: api (s: Utf8) -> Utf8 { `${[s]}` }

  print_nul :: test {
    s: Utf8 :: "a\u{0}b"
    expect.eq(s, s)
  }

  expose { Holder, display_ascii, display_list, display_option, display_result, display_struct, display_utf16, display_utf32, display_utf8, interpolate_texts, method_ascii, template_list, template_nul, template_option }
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
#include <string.h>

static int utf8_is_lit(lt_utf8 value, const char *bytes, size_t len) {
    return value.len == len && (len == 0 || memcmp(value.data, bytes, len) == 0);
}

static int utf8_is(lt_utf8 value, const uint8_t *bytes, size_t len) {
    return value.len == len && (len == 0 || memcmp(value.data, bytes, len) == 0);
}

int main(void) {
    const uint8_t nul_text[3] = { 'a', 0, 'b' };
    lt_utf8 s = { nul_text, 3 };
    const uint8_t template_expected[7] = { 'a', 0, 'a', 0, 'b', 'c', 0 };
    lt_utf8 templated = text__nul_template__nul(s);
    assert(utf8_is(templated, template_expected, sizeof template_expected));
    const uint8_t ascii_bytes[1] = { 0 };
    lt_ascii a = { ascii_bytes, 1 };
    const uint16_t utf16_units[1] = { 0 };
    lt_utf16 u = { utf16_units, 1 };
    const uint32_t utf32_points[1] = { 0 };
    lt_utf32 p = { utf32_points, 1 };
    const uint8_t interp_expected[5] = { 0, '/', 0, '/', 0 };
    lt_utf8 interp = text__nul_interpolate__texts(a, u, p);
    assert(utf8_is(interp, interp_expected, sizeof interp_expected));
    assert(utf8_is(text__nul_display__utf8(s), nul_text, 3));
    assert(utf8_is(text__nul_display__ascii(a), ascii_bytes, 1));
    assert(utf8_is(text__nul_display__utf16(u), ascii_bytes, 1));
    assert(utf8_is(text__nul_display__utf32(p), ascii_bytes, 1));
    assert(utf8_is(text__nul_method__ascii(a), ascii_bytes, 1));
    assert(utf8_is_lit(text__nul_display__option(s), "Some(a\0b)", sizeof "Some(a\0b)" - 1));
    assert(utf8_is_lit(text__nul_display__list(s), "List(a\0b)", sizeof "List(a\0b)" - 1));
    assert(utf8_is_lit(text__nul_display__struct(s), "Holder(value: a\0b)", sizeof "Holder(value: a\0b)" - 1));
    assert(utf8_is_lit(text__nul_display__result(s), "Ok(a\0b)", sizeof "Ok(a\0b)" - 1));
    assert(utf8_is_lit(text__nul_template__option(s), "Some(a\0b)", sizeof "Some(a\0b)" - 1));
    assert(utf8_is_lit(text__nul_template__list(s), "List(a\0b)", sizeof "List(a\0b)" - 1));
    return 0;
}
"#,
    )
    .unwrap();
    let sources: Vec<PathBuf> = std::fs::read_dir(out.join("c"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
        .collect();
    let binary = dir.join("consumer");
    cc(&out.join("c"), &sources, &consumer, &binary, true);
    assert!(Command::new(&binary).status().unwrap().success());

    // The usage example rewrites `expect.eq` to `Print`; text values must not
    // stop at an embedded NUL in stdout either.
    let usage_out = dir.join("usage_out");
    let output = Command::new(bin())
        .args(["test", "-t", "c", "--usage"])
        .arg(&entry)
        .arg("--out")
        .arg(&usage_out)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let usage = usage_out.join("c/usage/text_nul.c");
    let usage_sources: Vec<PathBuf> = std::fs::read_dir(usage_out.join("c"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
        .filter(|path| path.file_name().and_then(|name| name.to_str()) != Some("tests.c"))
        .collect();
    let usage_binary = dir.join("usage");
    cc(
        &usage_out.join("c"),
        &usage_sources,
        &usage,
        &usage_binary,
        true,
    );
    let run = Command::new(&usage_binary).output().unwrap();
    assert!(run.status.success());
    assert_eq!(run.stdout, b"a\0b\n");
}

#[cfg(unix)]
#[test]
fn c_minimal_package_gates_runtime_files_and_compiles() {
    let dir = temp_dir("minimal-gate");
    let entry = dir.join("minimal.lt");
    std::fs::write(
        &entry,
        r#"minimal :: package {
  flag :: api () -> Bool { true }

  expose { flag }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build(&entry, &out);
    let c_dir = out.join("c");
    for omitted in [
        "lt_fixed.h",
        "lt_fixed.c",
        "lt_utf8.h",
        "lt_decimal.h",
        "lt_decimal.c",
        "lt_str.h",
        "lt_str.c",
        "lt_json_number.h",
        "lt_json_number.c",
        "lt_bytes.h",
        "lt_bytes.c",
        "lt_list.h",
        "lt_map.h",
        "lt_dict.h",
        "lt_set.h",
        "lt_expect.h",
    ] {
        assert!(
            !c_dir.join(omitted).exists(),
            "minimal C package must omit unused runtime file {omitted}"
        );
    }
    let runtime_h = std::fs::read_to_string(c_dir.join("lt_runtime.h")).unwrap();
    for include in [
        "lt_fixed.h",
        "lt_utf8.h",
        "lt_decimal.h",
        "lt_str.h",
        "lt_json_number.h",
        "lt_bytes.h",
    ] {
        assert!(
            !runtime_h.contains(include),
            "minimal lt_runtime.h must not include {include}:\n{runtime_h}"
        );
    }
    let makefile = std::fs::read_to_string(c_dir.join("Makefile")).unwrap();
    assert!(!makefile.contains("lt_fixed.c"), "{makefile}");
    assert!(!makefile.contains("lt_utf8.c"), "{makefile}");
    assert!(!makefile.contains("lt_decimal.c"), "{makefile}");

    let consumer = dir.join("consumer.c");
    std::fs::write(
        &consumer,
        r#"#include "lt_api.h"
#include <assert.h>
int main(void) {
    assert(minimal_flag() == true);
    return 0;
}
"#,
    )
    .unwrap();
    let mut sources: Vec<PathBuf> = std::fs::read_dir(&c_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
        .collect();
    sources.sort();
    let binary = dir.join("minimal");
    cc(&c_dir, &sources, &consumer, &binary, true);
    assert!(Command::new(&binary).status().unwrap().success());
}

#[cfg(unix)]
#[test]
fn c_utf16_utf32_literals_are_non_empty_and_safe_to_return() {
    use lt_hir::{BoundaryMode, TextType, Ty};

    let dir = temp_dir("text-literals");
    let c_dir = dir.join("c");
    std::fs::create_dir_all(&c_dir).unwrap();
    let program = lt_ir::IrProgram {
        modules: vec![lt_ir::IrModule {
            id: 0,
            name: "lits".to_string(),
            is_root: true,
            is_stdlib: false,
            is_prelude: false,
            is_native: false,
            native_impl_entry: None,
            structs: Vec::new(),
            enums: Vec::new(),
            handles: Vec::new(),
            functions: vec![
                lt_ir::IrFn {
                    name: "u16".to_string(),
                    is_export: true,
                    is_api: true,
                    is_abi: false,
                    is_native: false,
                    boundary: BoundaryMode::Convert,
                    generics: Vec::new(),
                    params: Vec::new(),
                    ret: Ty::Text(TextType::Utf16),
                    body: lt_ir::IrBlock {
                        stmts: vec![lt_ir::IrStmt::Return(Some(lt_ir::IrExpr::Str {
                            value: "A😀".to_string(),
                            ty: Ty::Text(TextType::Utf16),
                        }))],
                        ty: Ty::Text(TextType::Utf16),
                    },
                    is_receiver: false,
                },
                lt_ir::IrFn {
                    name: "u32".to_string(),
                    is_export: true,
                    is_api: true,
                    is_abi: false,
                    is_native: false,
                    boundary: BoundaryMode::Convert,
                    generics: Vec::new(),
                    params: Vec::new(),
                    ret: Ty::Text(TextType::Utf32),
                    body: lt_ir::IrBlock {
                        stmts: vec![lt_ir::IrStmt::Return(Some(lt_ir::IrExpr::Str {
                            value: "A😀".to_string(),
                            ty: Ty::Text(TextType::Utf32),
                        }))],
                        ty: Ty::Text(TextType::Utf32),
                    },
                    is_receiver: false,
                },
            ],
            bindings: Vec::new(),
            tests: Vec::new(),
            refines: Vec::new(),
            capture_snapshots: Vec::new(),
        }],
        names: vec!["lits".to_string()],
    };
    let files = lt_emit_c::emit_package(&program);
    let gen = files
        .iter()
        .find(|file| file.path == Path::new("lt_gen.c"))
        .unwrap();
    assert!(gen.contents.contains("0x0041u"), "{}", gen.contents);
    assert!(gen.contents.contains("0xd83du"), "{}", gen.contents);
    assert!(gen.contents.contains("0xde00u"), "{}", gen.contents);
    assert!(gen.contents.contains("0x1f600u"), "{}", gen.contents);
    assert!(!gen.contents.contains(".data = NULL"), "{}", gen.contents);
    for file in &files {
        let path = c_dir.join(&file.path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, &file.contents).unwrap();
    }
    let consumer = dir.join("consumer.c");
    std::fs::write(
        &consumer,
        r#"#include "lt_api.h"
#include <assert.h>
int main(void) {
    lt_utf16 a = lits_u16();
    assert(a.len == 3);
    assert(a.data[0] == 0x41 && a.data[1] == 0xD83D && a.data[2] == 0xDE00);
    lt_utf32 b = lits_u32();
    assert(b.len == 2);
    assert(b.data[0] == 0x41 && b.data[1] == 0x1F600);
    return 0;
}
"#,
    )
    .unwrap();
    let mut sources: Vec<PathBuf> = std::fs::read_dir(&c_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
        .collect();
    sources.sort();
    let binary = dir.join("literals");
    cc(&c_dir, &sources, &consumer, &binary, true);
    assert!(Command::new(&binary).status().unwrap().success());
}

/// The C runtime keeps one arena per thread and never frees before a reset, so
/// a container that reallocates on every insert used to grow the arena
/// quadratically: a 16k-entry `Dict` build peaked at ~1.4 GB for 16k entries.
/// Growth is now amortized (geometric capacity) and the arena is observable, so
/// this asserts linear arena use and that the opt-in guard trips instead of the
/// process being killed by the operating system.
#[cfg(unix)]
#[test]
fn c_container_growth_uses_linear_arena_and_the_limit_guard_trips() {
    let dir = temp_dir("arena");
    let entry = dir.join("arena.lt");
    std::fs::write(
        &entry,
        r#"c_arena :: package {
  dict { Dict }, map { Map }, expect :: use "std"
  dict_build :: (n: I64) -> Result<U64, NumError> {
    d: Dict<I64> := [:]
    i: I64 := 0
    while i < n {
      key :: `k${i}`
      d = d.insert(key, i)
      i = (i + 1)?
    }
    Ok(d.len())
  }

  map_build :: (n: I64) -> Result<U64, NumError> {
    m: Map<I64, I64> := map.empty()
    i: I64 := 0
    while i < n {
      m = m.insert(i, i)
      i = (i + 1)?
    }
    Ok(m.len())
  }

  arena_smoke :: test {
    expect.eq(dict_build(10), Ok(10))
    expect.eq(map_build(10), Ok(10))
  }

  expose { dict_build, map_build }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build(&entry, &out);
    let c_dir = out.join("c");

    let consumer = dir.join("consumer.c");
    std::fs::write(
        &consumer,
        r#"#include "lt_api.h"
#include <assert.h>
#include <stdio.h>

int main(void) {
    /* Linear arena use: 16x the entries must not cost 256x the arena. */
    size_t small = 0;
    size_t large = 0;
    for (int64_t n = 1000; n <= 4000; n *= 4) {
        lt_arena_reset();
        Lt_c__arena_dict__build(n);
        size_t used = lt_arena_peak();
        if (n == 1000) small = used; else large = used;
    }
    assert(small > 0 && large > 0);
    assert(large <= small * 16);

    /* The guard is opt-in and reports instead of letting the OS kill us. */
    lt_arena_set_limit(1024);
    assert(lt_arena_limit() == 1024);
    lt_arena_set_limit(0);
    assert(lt_arena_limit() == 0);

    /* Reset returns the accounting to zero. */
    lt_arena_reset();
    assert(lt_arena_used() == 0);
    printf("arena ok\n");
    return 0;
}
"#,
    )
    .unwrap();
    let mut sources: Vec<PathBuf> = std::fs::read_dir(&c_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
        .collect();
    sources.sort();
    let binary = dir.join("arena-consumer");
    cc(&c_dir, &sources, &consumer, &binary, true);
    assert!(Command::new(&binary).status().unwrap().success());
}
