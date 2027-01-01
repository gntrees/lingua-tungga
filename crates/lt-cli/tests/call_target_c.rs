#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

struct TempProject(PathBuf);

impl std::ops::Deref for TempProject {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp_project(tag: &str) -> TempProject {
    let dir = std::env::temp_dir().join(format!(
        "lt-call-target-c-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    TempProject(dir)
}

fn write(dir: &Path, relative: &str, contents: &str) {
    let path = dir.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, contents).unwrap();
}

fn run_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(bin())
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run lt")
}

fn run_env(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut command = Command::new(bin());
    command.args(args).current_dir(dir);
    for (key, value) in envs {
        command.env(key, value);
    }
    command.output().expect("run lt")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn expect_ok(dir: &Path, args: &[&str]) -> String {
    let output = run_in(dir, args);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{args:?} failed: {}",
        stderr(&output)
    );
    assert_eq!(stderr(&output), "", "{args:?} wrote stderr");
    stdout(&output)
}

fn expect_code(dir: &Path, args: &[&str], code: i32) -> Output {
    let output = run_in(dir, args);
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?}: stdout={} stderr={}",
        stdout(&output),
        stderr(&output)
    );
    output
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

const TYPES_SOURCE: &str = r#"app :: package {
  dict { Dict }, json { JsonNumber, Value }, list { List }, map { Map }, set { Set } :: use "std"

  Record :: struct {
    name: Utf8
    age: I64
  }

  Box<T> :: struct {
    value: T
  }

  Choice :: enum {
    Empty
    One(I64)
    Two(I64, Bool)
  }

  Color :: enum {
    Red
    Green
    Blue
  }

  MaybeBox<T> :: enum {
    EmptyBox
    SomeBox(T)
  }

  unit_fn :: () {
  }

  bool_echo :: (b: Bool) -> Bool { b }

  i8_echo :: (x: I8) -> I8 { x }

  u8_echo :: (x: U8) -> U8 { x }

  i16_echo :: (x: I16) -> I16 { x }

  u16_echo :: (x: U16) -> U16 { x }

  i32_echo :: (x: I32) -> I32 { x }

  u32_echo :: (x: U32) -> U32 { x }

  i64_echo :: (x: I64) -> I64 { x }

  u64_echo :: (x: U64) -> U64 { x }

  i128_echo :: (x: I128) -> I128 { x }

  u128_echo :: (x: U128) -> U128 { x }

  utf8_echo :: (s: Utf8) -> Utf8 { s }

  ascii_echo :: (s: Ascii) -> Ascii { s }

  utf16_echo :: (s: Utf16) -> Utf16 { s }

  utf32_echo :: (s: Utf32) -> Utf32 { s }

  list_echo :: (xs: List<I64>) -> List<I64> { xs }

  array_echo :: (xs: U8[3]) -> U8[3] { xs }

  set_echo :: (xs: Set<I64>) -> Set<I64> { xs }

  map_echo :: (m: Map<Utf8, I64>) -> Map<Utf8, I64> { m }

  dict_echo :: (d: Dict<I64>) -> Dict<I64> { d }

  pair_echo :: (p: Pair<I64, Utf8>) -> Pair<I64, Utf8> { p }

  record_echo :: (r: Record) -> Record { r }

  box_echo :: (b: Box<I64>) -> Box<I64> { b }

  choice_echo :: (c: Choice) -> Choice { c }

  color_echo :: (c: Color) -> Color { c }

  maybe_echo :: (m: MaybeBox<I64>) -> MaybeBox<I64> { m }

  opt_echo :: (o: Option<I64>) -> Option<I64> { o }

  opt_nested :: (o: Option<Option<I64>>) -> Option<Option<I64>> { o }

  res_echo :: (r: Result<I64, Utf8>) -> Result<I64, Utf8> { r }

  res_err :: () -> Result<I64, Utf8> { Err("nope") }

  none_fn :: () -> Option<I64> { None }

  hidden :: (x: I64) -> I64 { x }

  ANSWER :: 42

  PRIVATE_BINDING :: 7

  dec_echo :: (d: Decimal<2, I64>) -> Decimal<2, I64> { d }

  dec_wide_echo :: (d: Decimal<3, I128>) -> Decimal<3, I128> { d }

  dec_scale_echo :: (d: Decimal<2>) -> Decimal<2> { d }

  bytes_echo :: (b: Bytes) -> Bytes { b }

  json_num_echo :: (n: JsonNumber) -> JsonNumber { n }

  value_echo :: (v: Value) -> Value { v }

  Bundle :: struct {
    b: Bool
    i8v: I8
    u8v: U8
    i16v: I16
    u16v: U16
    i32v: I32
    u32v: U32
    i64v: I64
    u64v: U64
    i128v: I128
    u128v: U128
    utf8v: Utf8
    asciiv: Ascii
    utf16v: Utf16
    utf32v: Utf32
    listv: List<I64>
    arrayv: U8[3]
    setv: Set<I64>
    mapv: Map<Utf8, I64>
    dictv: Dict<I64>
    pairv: Pair<I64, Utf8>
    recordv: Record
    boxv: Box<I64>
    choice0: Choice
    choice1: Choice
    choice2: Choice
    colorv: Color
    maybe0: MaybeBox<I64>
    maybe1: MaybeBox<I64>
    opt_some: Option<I64>
    opt_none: Option<I64>
    opt_nested_none: Option<Option<I64>>
    opt_nested_some: Option<Option<I64>>
    res_ok: Result<I64, Utf8>
    res_err: Result<I64, Utf8>
  }

  bundle_echo :: (bundle: Bundle) -> Bundle { bundle }

  HostOnly :: struct {
    decv: Decimal<2, I64>
    decwide: Decimal<3, I128>
    decscale: Decimal<2>
    bytesv: Bytes
    jsonnum: JsonNumber
    valuev: Value
  }

  host_echo :: (host: HostOnly) -> HostOnly { host }

  expose { ANSWER, Box, Bundle, Choice, Color, HostOnly, MaybeBox, Record, array_echo, ascii_echo, bool_echo, box_echo, bundle_echo, bytes_echo, choice_echo, color_echo, dec_echo, dec_scale_echo, dec_wide_echo, dict_echo, host_echo, i128_echo, i16_echo, i32_echo, i64_echo, i8_echo, json_num_echo, list_echo, map_echo, maybe_echo, none_fn, opt_echo, opt_nested, pair_echo, record_echo, res_echo, res_err, set_echo, u128_echo, u16_echo, u32_echo, u64_echo, u8_echo, unit_fn, utf16_echo, utf32_echo, utf8_echo, value_echo }
}
"#;

fn types_project(tag: &str) -> TempProject {
    let dir = temp_project(tag);
    write(&dir, "lt.toml", "[dependencies]\n");
    write(&dir, "src/app.lt", TYPES_SOURCE);
    dir
}

#[test]
fn host_call_parity_and_host_only_types() {
    let dir = types_project("parity");

    // One aggregate round-trip exercises the full Val-representable type matrix.
    let bundle_args = r#"{"bundle":{
        "b":true,
        "i8v":-128,"u8v":255,"i16v":-32768,"u16v":65535,
        "i32v":-2147483648,"u32v":4294967295,"i64v":7,"u64v":"18446744073709551615",
        "i128v":"-170141183460469231731687303715884105728",
        "u128v":"340282366920938463463374607431768211455",
        "utf8v":"héllo","asciiv":"plain","utf16v":"hé😀","utf32v":"hé😀",
        "listv":[1,"2"],"arrayv":[1,2,3],"setv":[10,2,2],
        "mapv":[["b",2],["a",1]],"dictv":{"b":2,"a":1},
        "pairv":[1,"x"],"recordv":{"name":"Ana","age":30},
        "boxv":{"value":7},
        "choice0":"Empty","choice1":{"One":5},"choice2":{"Two":[5,true]},
        "colorv":"Red","maybe0":"EmptyBox","maybe1":{"SomeBox":9},
        "opt_some":3,"opt_none":null,
        "opt_nested_none":{"some":null},"opt_nested_some":{"some":3},
        "res_ok":{"ok":4},"res_err":{"err":"bad"}
    }}"#;
    let bundle_pretty = expect_ok(&dir, &["call", "app.bundle_echo", "--args", bundle_args]);
    let bundle_json = expect_ok(
        &dir,
        &["call", "app.bundle_echo", "--args", bundle_args, "--json"],
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.bundle_echo",
                "--args",
                bundle_args,
            ]
        ),
        bundle_pretty,
        "bundle default parity"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.bundle_echo",
                "--args",
                bundle_args,
                "--json",
            ]
        ),
        bundle_json,
        "bundle json parity"
    );

    // One aggregate round-trip covers the host-only types with exact lexemes.
    let host_args = r#"{"host":{
        "decv":"1.50","decwide":"123.450","decscale":"9.75",
        "bytesv":[0,1,255],"jsonnum":2.50,
        "valuev":{"Object":{"a":{"Array":[{"Int":1},{"Number":2.50},{"Number":1.5e2},{"Str":"x"},{"Bool":true},"Null"]}}}
    }}"#;
    let host_expected = "{\"decv\":\"1.50\",\"decwide\":\"123.450\",\"decscale\":\"9.75\",\"bytesv\":[0,1,255],\"jsonnum\":2.50,\"valuev\":{\"Object\":{\"a\":{\"Array\":[{\"Int\":\"1\"},{\"Number\":2.50},{\"Number\":1.5e2},{\"Str\":\"x\"},{\"Bool\":true},\"Null\"]}}}}\n";
    let host_pretty = "HostOnly(bytesv: Bytes(0, 1, 255), decscale: 9.75, decv: 1.50, decwide: 123.450, jsonnum: 2.50, valuev: Value.Object(Dict(a: Value.Array(List(Value.Int(1), Value.Number(2.50), Value.Number(1.5e2), Value.Str(x), Value.Bool(true), Value.Null)))))\n";
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.host_echo",
                "--args",
                host_args,
                "--json",
            ]
        ),
        host_expected
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.host_echo",
                "--args",
                host_args,
            ]
        ),
        host_pretty,
        "host-only default"
    );

    // Pure function and bindings, including private items, in both output modes.
    for (selector, args, pretty, json) in [
        ("app.unit_fn", "{}", "()\n", "null\n"),
        ("app.hidden", r#"{"x": 9}"#, "9\n", "\"9\"\n"),
        ("app.ANSWER", "{}", "42\n", "\"42\"\n"),
        ("app.PRIVATE_BINDING", "{}", "7\n", "\"7\"\n"),
    ] {
        assert_eq!(
            expect_ok(&dir, &["call", selector, "--args", args]),
            pretty,
            "interpreter default {selector}"
        );
        assert_eq!(
            expect_ok(&dir, &["call", selector, "--args", args, "--json"]),
            json,
            "interpreter json {selector}"
        );
        assert_eq!(
            expect_ok(&dir, &["call", "--target", "c", selector, "--args", args]),
            pretty,
            "host default {selector}"
        );
        assert_eq!(
            expect_ok(
                &dir,
                &["call", "--target", "c", selector, "--args", args, "--json",]
            ),
            json,
            "host json {selector}"
        );
    }

    // Standalone host-only functions and exact number lexemes.
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.dec_echo",
                "--args",
                r#"{"d": 2.50}"#,
                "--json",
            ]
        ),
        "\"2.50\"\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.dec_echo",
                "--args",
                r#"{"d": 2.50}"#
            ]
        ),
        "\"2.50\"\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.json_num_echo",
                "--args",
                r#"{"n": 1.5e2}"#,
                "--json",
            ]
        ),
        "1.5e2\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.bytes_echo",
                "--args",
                r#"{"b": [0, 1, 255]}"#,
                "--json",
            ]
        ),
        "[0,1,255]\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.bytes_echo",
                "--args",
                r#"{"b": [0, 1, 255]}"#
            ]
        ),
        "Bytes(0, 1, 255)\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.value_echo",
                "--args",
                r#"{"v":{"Object":{"a":{"Array":[{"Int":1},{"Number":2.50},{"Number":1.5e2},{"Str":"x"},{"Bool":true},"Null"]}}}}"#,
                "--json",
            ]
        ),
        "{\"Object\":{\"a\":{\"Array\":[{\"Int\":\"1\"},{\"Number\":2.50},{\"Number\":1.5e2},{\"Str\":\"x\"},{\"Bool\":true},\"Null\"]}}}\n"
    );

    // The pure interpreter supports the same host-only values.
    assert_eq!(
        expect_ok(
            &dir,
            &["call", "app.dec_echo", "--args", r#"{"d": "1.50"}"#]
        ),
        "1.50\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &["call", "app.bytes_echo", "--args", r#"{"b": [1, 2]}"#]
        ),
        "Bytes(1, 2)\n"
    );
}

#[test]
fn host_rejects_invalid_arguments_before_running_c() {
    let dir = types_project("arg-errors");

    for (selector, args) in [
        ("app.i64_echo", r#"{"x": true}"#),
        ("app.i64_echo", r#"{"x": "9223372036854775808"}"#),
        ("app.u8_echo", r#"{"x": 256}"#),
        ("app.i8_echo", r#"{"x": -129}"#),
        ("app.u128_echo", r#"{"x": -1}"#),
        (
            "app.u128_echo",
            r#"{"x": "340282366920938463463374607431768211456"}"#,
        ),
        ("app.ascii_echo", r#"{"s": "é"}"#),
        ("app.array_echo", r#"{"xs": [1, 2]}"#),
        ("app.record_echo", r#"{"r": {"name": "Ana"}}"#),
        (
            "app.record_echo",
            r#"{"r": {"name": "Ana", "age": 30, "extra": 1}}"#,
        ),
        ("app.choice_echo", r#"{"c": {"One": [1]}}"#),
        ("app.choice_echo", r#"{"c": {"Empty": null}}"#),
        ("app.choice_echo", r#"{"c": "Missing"}"#),
        ("app.color_echo", r#"{"c": "Purple"}"#),
        ("app.opt_echo", r#"{"o": {"some": 3}}"#),
        ("app.opt_nested", r#"{"o": 3}"#),
        ("app.res_echo", r#"{"r": {}}"#),
        ("app.res_echo", r#"{"r": {"other": 1}}"#),
        ("app.map_echo", r#"{"m": [["a"]]}"#),
        ("app.bytes_echo", r#"{"b": [0, 256]}"#),
        ("app.bytes_echo", r#"{"b": ["1"]}"#),
        ("app.dec_echo", r#"{"d": "1.234"}"#),
        ("app.dec_echo", r#"{"d": "nope"}"#),
        ("app.json_num_echo", r#"{"n": "NaN"}"#),
    ] {
        let output = expect_code(
            &dir,
            &["call", "--target", "c", selector, "--args", args],
            2,
        );
        assert!(!stderr(&output).is_empty(), "{selector} {args}");
        assert_eq!(stdout(&output), "", "{selector} {args}");
    }

    // Invalid arguments fail before invoking cc, even with an unusable path.
    let empty_bin = temp_project("empty-bin");
    let output = run_env(
        &dir,
        &[
            "call",
            "--target",
            "c",
            "app.i64_echo",
            "--args",
            r#"{"x": true}"#,
        ],
        &[("PATH", empty_bin.to_str().unwrap())],
    );
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
}

#[test]
fn host_runner_handles_receiver_selector_and_json_values() {
    let dir = temp_project("overload");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(
        &dir,
        "src/app.lt",
        r#"app :: package {
  json { Value } :: use "std"
  Point :: struct { x: I64 }
  len :: (p: Point) -> I64 { p.x }
  use_p :: (p: Point) -> I64 { p.len() }
  encode :: (text: Utf8) -> Result<Utf8, Utf8> {
    match json.parse(text) {
      Ok(value) => Ok(json.stringify(value))
      Err(error) => Err(error)
    }
  }
  echo_value :: (value: Value) -> Value { value }

  expose { Point, echo_value, encode, len, use_p }
}
"#,
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.Point.len",
                "--args",
                r#"{"p": {"x": 4}}"#,
            ]
        ),
        "4\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.use_p",
                "--args",
                r#"{"p": {"x": 3}}"#,
            ]
        ),
        "3\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.encode",
                "--args",
                r#"{"text": "{\"a\":[1,2.5,true,null]}"}"#,
                "--json",
            ]
        ),
        "{\"ok\":\"{\\\"a\\\":[1,2.5,true,null]}\"}\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.echo_value",
                "--args",
                r#"{"value":{"Object":{"a":{"Array":[{"Int":1},{"Number":2.50},{"Str":"x"},{"Bool":true},"Null"]}}}}"#,
                "--json",
            ]
        ),
        "{\"Object\":{\"a\":{\"Array\":[{\"Int\":\"1\"},{\"Number\":2.50},{\"Str\":\"x\"},{\"Bool\":true},\"Null\"]}}}\n"
    );
}

const NATIVE_FS: &str = r#"fs :: native {
  echo :: (text: Utf8) -> Utf8
  ANSWER: I64

  expose { ANSWER, echo }
}
"#;

const NATIVE_APP: &str = r#"app :: package {
  fs { echo } :: use
  greet :: (name: Utf8) -> Utf8 { fs.echo(name) }
  answer :: () -> I64 { fs.ANSWER }

  expose { answer, greet }
}
"#;

const GOOD_PLUGIN: &str = r##"import argparse, json, pathlib

parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
contract = json.loads(pathlib.Path(args.contract).read_text())
assert contract["protocol_version"] == 1, contract
assert contract["target"] == "c", contract
assert contract["package"]["name"] == "fs", contract
assert contract["package"]["output_dir"] == "gen/fs", contract
skeleton = [entry for entry in contract["skeleton_files"] if entry["relative"] == "gen/fs/fs.h"]
assert skeleton, contract["skeleton_files"]
assert pathlib.Path(skeleton[0]["path"]).is_file()
functions = {entry["name"]: entry for entry in contract["functions"]}
assert functions["echo"]["impl_name"] == "__lt_native_fs_echo", functions
bindings = {entry["name"]: entry for entry in contract["bindings"]}
assert bindings["ANSWER"]["impl_name"] == "__lt_native_get_fs_ANSWER", bindings
pathlib.Path("plugin-ran").write_text("yes")
out = pathlib.Path(args.out)
echo = functions["echo"]
binding = bindings["ANSWER"]
(out / "fs_impl.c").write_text(
    "#include \"lt_api.h\"\n"
    "#include <string.h>\n"
    f"{echo['ret']['target_type']} {echo['impl_name']}({echo['params'][0]['target_type']} text) {{\n"
    "    char *buffer = (char *)lt_alloc(text.len + 8);\n"
    "    memcpy(buffer, \"native:\", 7);\n"
    "    memcpy(buffer + 7, text.data, text.len);\n"
    "    lt_utf8 result = {(const uint8_t *)buffer, text.len + 7};\n"
    "    return result;\n"
    "}\n"
    f"{binding['target_type']} {binding['impl_name']}(void) {{ return 42; }}\n"
)
(out / "result.json").write_text(json.dumps({"protocol_version": 1, "files": ["fs_impl.c"]}))
"##;

const BAD_C_PLUGIN: &str = r#"import argparse, json, pathlib

parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
out = pathlib.Path(args.out)
(out / "fs_impl.c").write_text("int broken( {\n")
(out / "result.json").write_text(json.dumps({"protocol_version": 1, "files": ["fs_impl.c"]}))
"#;

const FAILING_C_PLUGIN: &str = r##"import argparse, json, pathlib

parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
contract = json.loads(pathlib.Path(args.contract).read_text())
echo = {entry["name"]: entry for entry in contract["functions"]}["echo"]
binding = {entry["name"]: entry for entry in contract["bindings"]}["ANSWER"]
out = pathlib.Path(args.out)
(out / "fs_impl.c").write_text(
    "#include \"lt_api.h\"\n"
    "#include <stdio.h>\n"
    "#include <stdlib.h>\n"
    f"{echo['ret']['target_type']} {echo['impl_name']}({echo['params'][0]['target_type']} text) {{\n"
    "    (void)text;\n"
    "    fprintf(stderr, \"runner boom\\n\");\n"
    "    exit(1);\n"
    "}\n"
    f"{binding['target_type']} {binding['impl_name']}(void) {{ return 42; }}\n"
)
(out / "result.json").write_text(json.dumps({"protocol_version": 1, "files": ["fs_impl.c"]}))
"##;

fn native_project(tag: &str, manifest: &str, plugin: &str) -> TempProject {
    let dir = temp_project(tag);
    write(&dir, "lt.toml", manifest);
    write(&dir, "src/fs.lt", NATIVE_FS);
    write(&dir, "src/app.lt", NATIVE_APP);
    write(&dir, "plugin.py", plugin);
    dir
}

#[test]
fn native_provider_host_calls_and_interpreter_never_runs_it() {
    let dir = native_project(
        "native",
        "[dependencies]\n\n[native.\"fs\"]\nc = [\"python3\", \"plugin.py\"]\n",
        GOOD_PLUGIN,
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.greet",
                "--args",
                r#"{"name": "hi"}"#,
                "--json",
            ]
        ),
        "\"native:hi\"\n"
    );
    assert!(dir.join("plugin-ran").is_file());
    let _ = std::fs::remove_file(dir.join("plugin-ran"));

    assert_eq!(
        expect_ok(&dir, &["call", "--target", "c", "app.answer", "--json",]),
        "\"42\"\n"
    );
    assert!(
        dir.join("plugin-ran").is_file(),
        "binding getter uses provider"
    );
    let _ = std::fs::remove_file(dir.join("plugin-ran"));

    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "fs.echo",
                "--args",
                r#"{"text": "x"}"#,
                "--json",
            ]
        ),
        "\"native:x\"\n"
    );
    assert!(dir.join("plugin-ran").is_file());
    let _ = std::fs::remove_file(dir.join("plugin-ran"));

    // Interpreter mode never runs providers.
    let direct = expect_code(&dir, &["call", "fs.echo", "--args", r#"{"text": "x"}"#], 1);
    assert!(stderr(&direct).contains("native"), "{}", stderr(&direct));
    let call_time = expect_code(
        &dir,
        &["call", "app.greet", "--args", r#"{"name": "hi"}"#],
        1,
    );
    assert!(
        stderr(&call_time).contains("--target"),
        "{}",
        stderr(&call_time)
    );
    assert!(
        !dir.join("plugin-ran").exists(),
        "interpreter mode must not run providers"
    );

    // Invalid argument exits 2 before temp-dir creation, provider execution,
    // or toolchain invocation.
    let tmp = temp_project("native-invalid-tmp");
    let empty_bin = temp_project("native-empty-bin");
    let output = run_env(
        &dir,
        &[
            "call",
            "--target",
            "c",
            "app.greet",
            "--args",
            r#"{"name": 123}"#,
        ],
        &[
            ("TMPDIR", tmp.to_str().unwrap()),
            ("PATH", empty_bin.to_str().unwrap()),
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
    assert!(entries(&tmp).is_empty(), "exit 2 must not create temp dirs");
    assert!(
        !dir.join("plugin-ran").exists(),
        "exit 2 must not run the provider"
    );
}

#[test]
fn missing_and_dependency_only_providers_error_naming_package_and_target() {
    let dir = native_project("missing-provider", "[dependencies]\n", GOOD_PLUGIN);
    let output = expect_code(
        &dir,
        &[
            "call",
            "--target",
            "c",
            "app.greet",
            "--args",
            r#"{"name": "hi"}"#,
        ],
        1,
    );
    let err = stderr(&output);
    assert!(err.contains("native package `fs`"), "{err}");
    assert!(err.contains("target `c`"), "{err}");
    assert_eq!(stdout(&output), "");
    assert!(!dir.join("plugin-ran").exists());

    // A provider declared only in a dependency manifest is not executable; the
    // root manifest must configure it. With the root provider, direct
    // dependency calls work and --offline is accepted.
    let dep_dir = temp_project("dep-provider");
    write(
        &dep_dir,
        "lt.toml",
        "[dependencies]\ndep = { path = \"dep\" }\n",
    );
    write(
        &dep_dir,
        "src/app.lt",
        r#"app :: package {
  fs :: use "dep"
  greet :: (name: Utf8) -> Utf8 { fs.echo(name) }

  expose { greet }
}
"#,
    );
    write(
        &dep_dir,
        "dep/lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nc = [\"python3\", \"plugin.py\"]\n",
    );
    write(&dep_dir, "dep/src/fs.lt", NATIVE_FS);
    write(
        &dep_dir,
        "dep/plugin.py",
        r##"import argparse, json, pathlib
parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
contract = json.loads(pathlib.Path(args.contract).read_text())
assert contract["package"]["dependency_key"] == "dep", contract
out = pathlib.Path(args.out)
function = {entry["name"]: entry for entry in contract["functions"]}["echo"]
binding = {entry["name"]: entry for entry in contract["bindings"]}["ANSWER"]
(out / "fs_impl.c").write_text(
    "#include \"lt_api.h\"\n"
    "#include <string.h>\n"
    f"{function['ret']['target_type']} {function['impl_name']}({function['params'][0]['target_type']} text) {{\n"
    "    char *buffer = (char *)lt_alloc(text.len + 4);\n"
    "    memcpy(buffer, \"dep:\", 4);\n"
    "    memcpy(buffer + 4, text.data, text.len);\n"
    "    lt_utf8 result = {(const uint8_t *)buffer, text.len + 4};\n"
    "    return result;\n"
    "}\n"
    f"{binding['target_type']} {binding['impl_name']}(void) {{ return 7; }}\n"
)
(out / "result.json").write_text(json.dumps({"protocol_version": 1, "files": ["fs_impl.c"]}))
"##,
    );

    let output = expect_code(
        &dep_dir,
        &[
            "call",
            "--target",
            "c",
            "app.greet",
            "--args",
            r#"{"name": "hi"}"#,
        ],
        1,
    );
    let err = stderr(&output);
    assert!(err.contains("native package `dep/fs`"), "{err}");
    assert!(err.contains("target `c`"), "{err}");
    assert!(
        !dep_dir.join("plugin-ran").exists(),
        "dependency manifest provider must not run"
    );

    write(
        &dep_dir,
        "lt.toml",
        "[dependencies]\ndep = { path = \"dep\" }\n\n[native.\"dep/fs\"]\nc = [\"python3\", \"dep/plugin.py\"]\n",
    );
    assert_eq!(
        expect_ok(
            &dep_dir,
            &[
                "call",
                "--target",
                "c",
                "app.greet",
                "--offline",
                "--args",
                r#"{"name": "hi"}"#,
                "--json",
            ]
        ),
        "\"dep:hi\"\n"
    );
}

#[test]
fn provider_compile_and_runner_failures_exit_1_and_clean_temp() {
    let tmp = temp_project("failure-tmp");
    let dir = native_project(
        "compile-fail",
        "[dependencies]\n\n[native.\"fs\"]\nc = [\"python3\", \"plugin.py\"]\n",
        BAD_C_PLUGIN,
    );
    let output = run_env(
        &dir,
        &[
            "call",
            "--target",
            "c",
            "app.greet",
            "--args",
            r#"{"name": "hi"}"#,
        ],
        &[("TMPDIR", tmp.to_str().unwrap())],
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
    assert!(!stderr(&output).is_empty());
    assert!(entries(&tmp).is_empty(), "compile failure must clean temp");

    let dir = native_project(
        "runtime-fail",
        "[dependencies]\n\n[native.\"fs\"]\nc = [\"python3\", \"plugin.py\"]\n",
        FAILING_C_PLUGIN,
    );
    let output = run_env(
        &dir,
        &[
            "call",
            "--target",
            "c",
            "app.greet",
            "--args",
            r#"{"name": "hi"}"#,
        ],
        &[("TMPDIR", tmp.to_str().unwrap())],
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
    assert!(
        stderr(&output).contains("runner boom"),
        "{}",
        stderr(&output)
    );
    assert!(entries(&tmp).is_empty(), "runner failure must clean temp");
}

#[test]
fn process_hygiene_temp_cleanup_keep_and_no_out_writes() {
    let dir = temp_project("hygiene");
    write(
        &dir,
        "lt.toml",
        "[build]\nout = \"dist\"\n\n[dependencies]\n",
    );
    write(
        &dir,
        "src/app.lt",
        "app :: package {\n  id :: (x: I64) -> I64 { x }\n\n  expose { id }\n}\n",
    );
    write(&dir, "out/sentinel", "keep");
    write(&dir, "dist/sentinel", "keep");
    let tmp = temp_project("hygiene-tmp");
    let tmp_env = [("TMPDIR", tmp.to_str().unwrap())];

    let output = run_env(
        &dir,
        &["call", "--target", "c", "app.id", "--args", r#"{"x": 5}"#],
        &tmp_env,
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "5\n");
    assert_eq!(stderr(&output), "");
    assert!(entries(&tmp).is_empty(), "success must remove temp dir");
    assert_eq!(entries(&dir.join("out")), vec!["sentinel"]);
    assert_eq!(entries(&dir.join("dist")), vec!["sentinel"]);
    assert_eq!(
        std::fs::read_to_string(dir.join("out/sentinel")).unwrap(),
        "keep"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("dist/sentinel")).unwrap(),
        "keep"
    );

    // --keep retains the directory and prints its path to stderr.
    let output = run_env(
        &dir,
        &[
            "call",
            "--target",
            "c",
            "app.id",
            "--args",
            r#"{"x": 6}"#,
            "--keep",
        ],
        &tmp_env,
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "6\n");
    let err = stderr(&output);
    let kept = err
        .lines()
        .find_map(|line| line.strip_prefix("lt: kept build at "))
        .unwrap_or_else(|| panic!("missing kept path line: {err}"));
    let kept = PathBuf::from(kept);
    assert!(
        kept.starts_with(&*tmp),
        "{} not under {}",
        kept.display(),
        tmp.display()
    );
    assert!(kept.is_dir());
    assert!(kept.join("c/_lt_runner/runner.c").is_file());
    assert!(kept.join("c/lt_api.h").is_file());
    assert!(kept.join("c/lt_gen.c").is_file());
    assert!(kept.join("c/gen/app/app.h").is_file());
    assert_eq!(entries(&tmp).len(), 1);
    let _ = std::fs::remove_dir_all(&kept);
    assert!(entries(&tmp).is_empty());

    // --keep without --target exits 2.
    let output = expect_code(
        &dir,
        &["call", "app.id", "--args", r#"{"x": 1}"#, "--keep"],
        2,
    );
    assert!(stderr(&output).contains("--keep"), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");

    // Missing toolchain exits 1 with clean stderr and no temp leftovers.
    let empty_bin = temp_project("empty-bin");
    let missing_cc_env = [
        ("TMPDIR", tmp.to_str().unwrap()),
        ("PATH", empty_bin.to_str().unwrap()),
    ];
    let output = run_env(
        &dir,
        &["call", "--target", "c", "app.id", "--args", r#"{"x": 5}"#],
        &missing_cc_env,
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
    let err = stderr(&output);
    assert!(err.contains("cc") || err.contains("C compiler"), "{err}");
    assert!(
        entries(&tmp).is_empty(),
        "toolchain failure must clean temp"
    );
}

#[test]
fn interpreter_only_flags_and_entry_overrides_with_target() {
    let dir = temp_project("flags");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(
        &dir,
        "src/app.lt",
        r#"app :: package {
  id :: (x: I64) -> I64 { x }

  expose { id }
}
"#,
    );
    // --fuel is accepted and ignored by the host backend.
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.id",
                "--args",
                r#"{"x": 5}"#,
                "--fuel",
                "1",
                "--json",
            ]
        ),
        "\"5\"\n"
    );
    let fuel_err = expect_code(
        &dir,
        &["call", "app.id", "--args", r#"{"x": 5}"#, "--fuel", "1"],
        1,
    );
    assert!(stderr(&fuel_err).contains("fuel"), "{}", stderr(&fuel_err));

    // --list works and rejects --target instead of silently ignoring it.
    let listed = expect_ok(&dir, &["call", "--list", "app"]);
    assert!(listed.contains("package app"), "{listed}");
    let listed_target = expect_code(&dir, &["call", "--target", "c", "--list", "app"], 2);
    assert!(
        stderr(&listed_target).contains("--list"),
        "{}",
        stderr(&listed_target)
    );

    write(&dir, "src/broken.lt", "broken :: package { nope +++ }\n");

    // --entry overrides source scanning for the host backend too.
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.id",
                "--entry",
                "src/app.lt",
                "--args",
                r#"{"x": 4}"#,
            ]
        ),
        "4\n"
    );
    let broken = expect_code(
        &dir,
        &["call", "--target", "c", "app.id", "--args", r#"{"x": 4}"#],
        1,
    );
    assert!(!stderr(&broken).is_empty());
    assert_eq!(stdout(&broken), "");

    // --offline is accepted by the host backend.
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "c",
                "app.id",
                "--offline",
                "--entry",
                "src/app.lt",
                "--args",
                r#"{"x": 6}"#,
            ]
        ),
        "6\n"
    );
}
