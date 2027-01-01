#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

// Each host call compiles a fresh Rust crate in a temporary target directory.
// Serialize host invocations inside this test binary so parallel test threads
// never spawn multiple concurrent Cargo builds on a small machine.
static CARGO_LOCK: Mutex<()> = Mutex::new(());

fn cargo_guard() -> MutexGuard<'static, ()> {
    CARGO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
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
        "lt-call-target-rs-{tag}-{}-{}",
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

  Matrix :: struct {
    flag: Bool
    int64: I64
    u8v: U8
    i8v: I8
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
    choice_empty: Choice
    choice_one: Choice
    choice_two: Choice
    colorv: Color
    maybev: MaybeBox<I64>
    opt_some: Option<I64>
    opt_none: Option<I64>
    nested_some: Option<Option<I64>>
    nested_none: Option<Option<I64>>
    result_ok: Result<I64, Utf8>
    result_err: Result<I64, Utf8>
  }

  HostOnly :: struct {
    dec: Decimal<2, I64>
    dec_wide: Decimal<3, I128>
    dec_num: Decimal<2, I64>
    bytesv: Bytes
    num_plain: JsonNumber
    num_exp: JsonNumber
    num_big: JsonNumber
    arrayv: U8[3]
    value: Value
  }

  unit_fn :: () {
  }

  i64_echo :: (x: I64) -> I64 { x }

  u8_echo :: (x: U8) -> U8 { x }

  i8_echo :: (x: I8) -> I8 { x }

  i128_echo :: (x: I128) -> I128 { x }

  u128_echo :: (x: U128) -> U128 { x }

  ascii_echo :: (s: Ascii) -> Ascii { s }

  array_echo :: (xs: U8[3]) -> U8[3] { xs }

  record_echo :: (r: Record) -> Record { r }

  choice_echo :: (c: Choice) -> Choice { c }

  opt_echo :: (o: Option<I64>) -> Option<I64> { o }

  rec_echo :: (r: Result<I64, Utf8>) -> Result<I64, Utf8> { r }

  bytes_echo :: (b: Bytes) -> Bytes { b }

  dec_echo :: (d: Decimal<2, I64>) -> Decimal<2, I64> { d }

  json_num_echo :: (n: JsonNumber) -> JsonNumber { n }

  matrix_echo :: (m: Matrix) -> Matrix { m }

  host_echo :: (h: HostOnly) -> HostOnly { h }

  hidden :: (x: I64) -> I64 { x }

  ANSWER :: 42

  PRIVATE_BINDING :: 7

  expose { ANSWER, Box, Choice, Color, HostOnly, Matrix, MaybeBox, Record, array_echo, ascii_echo, bytes_echo, choice_echo, dec_echo, host_echo, i128_echo, i64_echo, i8_echo, json_num_echo, matrix_echo, opt_echo, rec_echo, record_echo, u128_echo, u8_echo, unit_fn }
}
"#;

fn types_project(tag: &str) -> TempProject {
    let dir = temp_project(tag);
    write(&dir, "lt.toml", "[dependencies]\n");
    write(&dir, "src/app.lt", TYPES_SOURCE);
    dir
}

const MATRIX_ARGS: &str = r#"{"m":{
  "flag":true,
  "int64":7,
  "u8v":255,
  "i8v":-128,
  "u64v":"18446744073709551615",
  "i128v":"-170141183460469231731687303715884105728",
  "u128v":"340282366920938463463374607431768211455",
  "utf8v":"héllo",
  "asciiv":"plain",
  "utf16v":"hé😀",
  "utf32v":"hé😀",
  "listv":[1,"2"],
  "arrayv":[1,2,3],
  "setv":[10,2,2],
  "mapv":[["b",2],["a",1]],
  "dictv":{"b":2,"a":1},
  "pairv":[1,"x"],
  "recordv":{"name":"Ana","age":30},
  "boxv":{"value":7},
  "choice_empty":"Empty",
  "choice_one":{"One":5},
  "choice_two":{"Two":[5,true]},
  "colorv":"Red",
  "maybev":{"SomeBox":9},
  "opt_some":3,
  "opt_none":null,
  "nested_some":{"some":3},
  "nested_none":{"some":null},
  "result_ok":{"ok":4},
  "result_err":{"err":"bad"}
}}"#;

#[test]
fn host_call_parity_and_host_only_types() {
    let _guard = cargo_guard();
    let dir = types_project("parity");

    // Val-representable §5 matrix: one composite value exercises decode and
    // encode for all types and variants, comparing host output with the
    // interpreter for both pretty and canonical JSON modes.
    let interp_pretty = expect_ok(&dir, &["call", "app.matrix_echo", "--args", MATRIX_ARGS]);
    let host_pretty = expect_ok(
        &dir,
        &[
            "call",
            "--target",
            "rs",
            "app.matrix_echo",
            "--args",
            MATRIX_ARGS,
        ],
    );
    assert_eq!(host_pretty, interp_pretty, "pretty parity");
    assert!(host_pretty.contains("Choice.Empty"), "{host_pretty}");
    assert!(host_pretty.contains("Choice.Two(5, true)"), "{host_pretty}");
    assert!(host_pretty.contains("Some(Some(3))"), "{host_pretty}");
    assert!(host_pretty.contains("Some(None)"), "{host_pretty}");
    assert!(host_pretty.contains("Err(bad)"), "{host_pretty}");

    let interp_json = expect_ok(
        &dir,
        &["call", "app.matrix_echo", "--args", MATRIX_ARGS, "--json"],
    );
    let host_json = expect_ok(
        &dir,
        &[
            "call",
            "--target",
            "rs",
            "app.matrix_echo",
            "--args",
            MATRIX_ARGS,
            "--json",
        ],
    );
    assert_eq!(host_json, interp_json, "json parity");
    assert!(host_json.contains("\"u128v\":\"340282366920938463463374607431768211455\""));
    assert!(host_json.contains("\"nested_some\":{\"some\":\"3\"}"));
    assert!(host_json.contains("\"nested_none\":{\"some\":null}"));
    assert!(host_json.contains("\"choice_empty\":\"Empty\""));
    assert!(host_json.contains("\"choice_one\":{\"One\":\"5\"}"));
    assert!(host_json.contains("\"choice_two\":{\"Two\":[\"5\",true]}"));
    assert!(host_json.contains("\"result_ok\":{\"ok\":\"4\"}"));
    assert!(host_json.contains("\"result_err\":{\"err\":\"bad\"}"));

    // Unit function output.
    assert_eq!(
        expect_ok(
            &dir,
            &["call", "--target", "rs", "app.unit_fn", "--args", "{}"]
        ),
        "()\n"
    );

    // Binding getter: public pretty and private canonical JSON.
    assert_eq!(
        expect_ok(
            &dir,
            &["call", "--target", "rs", "app.ANSWER", "--args", "{}"]
        ),
        "42\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "rs",
                "app.PRIVATE_BINDING",
                "--args",
                "{}",
                "--json",
            ]
        ),
        "\"7\"\n"
    );

    // Host-only types round-trip with exact lexemes.
    let host_only_args = r#"{"h":{
      "dec":"1.50",
      "dec_wide":"123.450",
      "dec_num":2.50,
      "bytesv":[0,1,255],
      "num_plain":2.50,
      "num_exp":1.5e2,
      "num_big":123456789012345678901234567890.12345,
      "arrayv":[1,2,3],
      "value":{"Object":{"a":{"Array":[{"Int":1},{"Number":2.50},{"Number":1.5e2},{"Str":"x"},{"Bool":true},"Null"]}}}
    }}"#;
    let host_only_expected = "{\"dec\":\"1.50\",\"dec_wide\":\"123.450\",\"dec_num\":\"2.50\",\"bytesv\":[0,1,255],\"num_plain\":2.50,\"num_exp\":1.5e2,\"num_big\":123456789012345678901234567890.12345,\"arrayv\":[\"1\",\"2\",\"3\"],\"value\":{\"Object\":{\"a\":{\"Array\":[{\"Int\":\"1\"},{\"Number\":2.50},{\"Number\":1.5e2},{\"Str\":\"x\"},{\"Bool\":true},\"Null\"]}}}}\n";
    let host_only_pretty = "HostOnly(arrayv: List(1, 2, 3), bytesv: Bytes(0, 1, 255), dec: 1.50, dec_num: 2.50, dec_wide: 123.450, num_big: 123456789012345678901234567890.12345, num_exp: 1.5e2, num_plain: 2.50, value: Value.Object(Dict(a: Value.Array(List(Value.Int(1), Value.Number(2.50), Value.Number(1.5e2), Value.Str(x), Value.Bool(true), Value.Null)))))\n";
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "rs",
                "app.host_echo",
                "--args",
                host_only_args,
                "--json",
            ]
        ),
        host_only_expected
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "rs",
                "app.host_echo",
                "--args",
                host_only_args,
            ]
        ),
        host_only_pretty
    );

    // The pure interpreter supports the same host-only values.
    assert_eq!(
        expect_ok(
            &dir,
            &["call", "app.dec_echo", "--args", r#"{"d": "1.50"}"#]
        ),
        "1.50\n"
    );
}

#[test]
fn host_rejects_invalid_arguments_before_cargo() {
    let _guard = cargo_guard();
    let dir = types_project("arg-errors");

    let tmp = temp_project("arg-errors-tmp");
    let tmp_env = [("TMPDIR", tmp.to_str().unwrap())];
    let invalids: &[(&str, &str)] = &[
        ("app.i64_echo", r#"{"x": true}"#),
        ("app.i64_echo", r#"{"x": "9223372036854775808"}"#),
        ("app.u8_echo", r#"{"x": 256}"#),
        ("app.i8_echo", r#"{"x": -129}"#),
        (
            "app.i128_echo",
            r#"{"x": "170141183460469231731687303715884105728"}"#,
        ),
        ("app.u128_echo", r#"{"x": -1}"#),
        ("app.ascii_echo", r#"{"s": "é"}"#),
        ("app.array_echo", r#"{"xs": [1, 2]}"#),
        ("app.record_echo", r#"{"r": {"name": "Ana"}}"#),
        (
            "app.record_echo",
            r#"{"r": {"name": "Ana", "age": 30, "extra": 1}}"#,
        ),
        ("app.choice_echo", r#"{"c": {"One": [1]}}"#),
        ("app.choice_echo", r#"{"c": {"Empty": 1}}"#),
        ("app.choice_echo", r#"{"c": "Missing"}"#),
        ("app.opt_echo", r#"{"o": {"some": 3}}"#),
        ("app.rec_echo", r#"{"r": {}}"#),
        ("app.rec_echo", r#"{"r": {"other": 1}}"#),
        ("app.bytes_echo", r#"{"b": [0, 256]}"#),
        ("app.bytes_echo", r#"{"b": ["1"]}"#),
        ("app.dec_echo", r#"{"d": "1.234"}"#),
        ("app.dec_echo", r#"{"d": "nope"}"#),
        ("app.json_num_echo", r#"{"n": "NaN"}"#),
    ];
    for (selector, args) in invalids {
        let output = run_env(
            &dir,
            &["call", "--target", "rs", selector, "--args", args],
            &tmp_env,
        );
        assert_eq!(
            output.status.code(),
            Some(2),
            "{selector} {args}: stdout={} stderr={}",
            stdout(&output),
            stderr(&output)
        );
        assert!(!stderr(&output).is_empty(), "{selector} {args}");
        assert_eq!(stdout(&output), "", "{selector} {args}");
    }
    assert!(
        entries(&tmp).is_empty(),
        "argument errors must not create temp directories"
    );
}

#[test]
fn host_runner_handles_receiver_selector_and_json_values() {
    let _guard = cargo_guard();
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
                "rs",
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
                "rs",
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
                "rs",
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
                "rs",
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

const GOOD_PLUGIN: &str = r#"import argparse, json, pathlib

parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
contract = json.loads(pathlib.Path(args.contract).read_text())
assert contract["protocol_version"] == 1, contract
assert contract["target"] == "rs", contract
assert contract["package"]["name"] == "fs", contract
assert contract["package"]["output_dir"] == "src", contract
skeleton = [entry for entry in contract["skeleton_files"] if entry["relative"] == "src/lib.rs"]
assert skeleton, contract["skeleton_files"]
assert pathlib.Path(skeleton[0]["path"]).is_file()
functions = {entry["name"]: entry for entry in contract["functions"]}
assert functions["echo"]["impl_name"] == "__lt_native_fs_echo", functions
bindings = {entry["name"]: entry for entry in contract["bindings"]}
assert bindings["ANSWER"]["impl_name"] == "__lt_native_get_fs_ANSWER", bindings
pathlib.Path("plugin-ran").write_text("yes")
out = pathlib.Path(args.out)
(out / "fs_impl.rs").write_text(
    "pub fn __lt_native_fs_echo(text: crate::lt::Utf8) -> crate::lt::Utf8 { crate::lt::Utf8(format!(\"native:{}\", text.0)) }\n"
    "pub fn __lt_native_get_fs_ANSWER() -> i64 { 42 }\n"
)
(out / "result.json").write_text(json.dumps({"protocol_version": 1, "files": ["fs_impl.rs"]}))
"#;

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
    let _guard = cargo_guard();
    let dir = native_project(
        "native",
        "[dependencies]\n\n[native.\"fs\"]\nrs = [\"python3\", \"plugin.py\"]\n",
        GOOD_PLUGIN,
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "rs",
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
        expect_ok(&dir, &["call", "--target", "rs", "app.answer", "--json"]),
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
                "rs",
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

    // Invalid argument exits 2 before temp-dir creation or provider execution.
    let tmp = temp_project("native-invalid-tmp");
    let output = run_env(
        &dir,
        &[
            "call",
            "--target",
            "rs",
            "app.greet",
            "--args",
            r#"{"name": 123}"#,
        ],
        &[("TMPDIR", tmp.to_str().unwrap())],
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
    let _guard = cargo_guard();
    let dir = native_project("missing-provider", "[dependencies]\n", GOOD_PLUGIN);
    let output = expect_code(
        &dir,
        &[
            "call",
            "--target",
            "rs",
            "app.greet",
            "--args",
            r#"{"name": "hi"}"#,
        ],
        1,
    );
    let err = stderr(&output);
    assert!(err.contains("native package `fs`"), "{err}");
    assert!(err.contains("target `rs`"), "{err}");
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
        "[dependencies]\n\n[native.\"fs\"]\nrs = [\"python3\", \"plugin.py\"]\n",
    );
    write(&dep_dir, "dep/src/fs.lt", NATIVE_FS);
    write(
        &dep_dir,
        "dep/plugin.py",
        r#"import argparse, json, pathlib
parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
contract = json.loads(pathlib.Path(args.contract).read_text())
assert contract["package"]["dependency_key"] == "dep", contract
out = pathlib.Path(args.out)
function = {entry["name"]: entry for entry in contract["functions"]}["echo"]
binding = {entry["name"]: entry for entry in contract["bindings"]}["ANSWER"]
(out / "fs_impl.rs").write_text(
    f"pub fn {function['impl_name']}(text: crate::lt::Utf8) -> crate::lt::Utf8 {{ crate::lt::Utf8(format!(\"dep:{{}}\", text.0)) }}\n"
    f"pub fn {binding['impl_name']}() -> i64 {{ 7 }}\n"
)
(out / "result.json").write_text(json.dumps({"protocol_version": 1, "files": ["fs_impl.rs"]}))
"#,
    );

    let output = expect_code(
        &dep_dir,
        &[
            "call",
            "--target",
            "rs",
            "app.greet",
            "--args",
            r#"{"name": "hi"}"#,
        ],
        1,
    );
    let err = stderr(&output);
    assert!(err.contains("native package `dep/fs`"), "{err}");
    assert!(err.contains("target `rs`"), "{err}");
    assert!(
        !dep_dir.join("plugin-ran").exists(),
        "dependency manifest provider must not run"
    );

    write(
        &dep_dir,
        "lt.toml",
        "[dependencies]\ndep = { path = \"dep\" }\n\n[native.\"dep/fs\"]\nrs = [\"python3\", \"dep/plugin.py\"]\n",
    );
    assert_eq!(
        expect_ok(
            &dep_dir,
            &[
                "call",
                "--target",
                "rs",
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
    let _guard = cargo_guard();
    let tmp = temp_project("failure-tmp");
    let compile_plugin = GOOD_PLUGIN.replace(
        r#""pub fn __lt_native_fs_echo(text: crate::lt::Utf8) -> crate::lt::Utf8 { crate::lt::Utf8(format!(\"native:{}\", text.0)) }\n""#,
        r#""pub fn __lt_native_fs_echo(text: crate::lt::Utf8) -> crate::lt::Utf8 { let _ = text; missing_symbol }\n""#,
    );
    assert_ne!(compile_plugin, GOOD_PLUGIN);
    let dir = native_project(
        "compile-fail",
        "[dependencies]\n\n[native.\"fs\"]\nrs = [\"python3\", \"plugin.py\"]\n",
        &compile_plugin,
    );
    let output = run_env(
        &dir,
        &[
            "call",
            "--target",
            "rs",
            "app.greet",
            "--args",
            r#"{"name": "hi"}"#,
        ],
        &[("TMPDIR", tmp.to_str().unwrap())],
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
    assert!(!stderr(&output).is_empty());
    assert!(
        stderr(&output).contains("missing_symbol") || stderr(&output).contains("error"),
        "{}",
        stderr(&output)
    );
    assert!(entries(&tmp).is_empty(), "compile failure must clean temp");

    let panic_plugin = GOOD_PLUGIN.replace(
        r#"crate::lt::Utf8(format!(\"native:{}\", text.0))"#,
        r#"{ let _ = text; panic!(\"runner boom\") }"#,
    );
    assert_ne!(panic_plugin, GOOD_PLUGIN);
    let dir = native_project(
        "runtime-fail",
        "[dependencies]\n\n[native.\"fs\"]\nrs = [\"python3\", \"plugin.py\"]\n",
        &panic_plugin,
    );
    let output = run_env(
        &dir,
        &[
            "call",
            "--target",
            "rs",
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
    let _guard = cargo_guard();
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
        &["call", "--target", "rs", "app.id", "--args", r#"{"x": 5}"#],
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
            "rs",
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
    assert!(kept.join("rs/Cargo.toml").is_file());
    assert!(kept.join("rs/examples/lt_runner.rs").is_file());
    assert!(kept.join("rs/src/lib.rs").is_file());
    assert_eq!(entries(&tmp).len(), 1);
    let _ = std::fs::remove_dir_all(&kept);
    assert!(entries(&tmp).is_empty());

    // Missing toolchain exits 1 with clear stderr and no temp leftovers.
    let empty_bin = temp_project("empty-bin");
    let missing_cargo_env = [
        ("TMPDIR", tmp.to_str().unwrap()),
        ("PATH", empty_bin.to_str().unwrap()),
    ];
    let output = run_env(
        &dir,
        &["call", "--target", "rs", "app.id", "--args", r#"{"x": 5}"#],
        &missing_cargo_env,
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
    let err = stderr(&output);
    assert!(err.contains("cargo") || err.contains("Rust"), "{err}");
    assert!(
        entries(&tmp).is_empty(),
        "toolchain failure must clean temp"
    );

    // --keep without --target exits 2.
    let output = expect_code(
        &dir,
        &["call", "app.id", "--args", r#"{"x": 1}"#, "--keep"],
        2,
    );
    assert!(stderr(&output).contains("--keep"), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
}
