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
        "lt-call-target-py-{tag}-{}-{}",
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

  i64_echo :: (x: I64) -> I64 { x }

  u8_echo :: (x: U8) -> U8 { x }

  i8_echo :: (x: I8) -> I8 { x }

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

  expose { ANSWER, Box, Choice, Color, MaybeBox, Record, array_echo, ascii_echo, bool_echo, box_echo, bytes_echo, choice_echo, color_echo, dec_echo, dec_scale_echo, dec_wide_echo, dict_echo, i128_echo, i64_echo, i8_echo, json_num_echo, list_echo, map_echo, maybe_echo, none_fn, opt_echo, opt_nested, pair_echo, record_echo, res_echo, res_err, set_echo, u128_echo, u64_echo, u8_echo, unit_fn, utf16_echo, utf32_echo, utf8_echo, value_echo }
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

    let cases: &[(&str, &str, &str, &str)] = &[
        ("app.unit_fn", "{}", "()\n", "null\n"),
        ("app.bool_echo", r#"{"b": true}"#, "true\n", "true\n"),
        ("app.i64_echo", r#"{"x": 7}"#, "7\n", "\"7\"\n"),
        ("app.u8_echo", r#"{"x": 255}"#, "255\n", "\"255\"\n"),
        ("app.i8_echo", r#"{"x": -128}"#, "-128\n", "\"-128\"\n"),
        (
            "app.u64_echo",
            r#"{"x": "18446744073709551615"}"#,
            "18446744073709551615\n",
            "\"18446744073709551615\"\n",
        ),
        (
            "app.i128_echo",
            r#"{"x": "-170141183460469231731687303715884105728"}"#,
            "-170141183460469231731687303715884105728\n",
            "\"-170141183460469231731687303715884105728\"\n",
        ),
        (
            "app.u128_echo",
            r#"{"x": "340282366920938463463374607431768211455"}"#,
            "340282366920938463463374607431768211455\n",
            "\"340282366920938463463374607431768211455\"\n",
        ),
        (
            "app.utf8_echo",
            r#"{"s": "héllo"}"#,
            "héllo\n",
            "\"héllo\"\n",
        ),
        (
            "app.ascii_echo",
            r#"{"s": "plain"}"#,
            "plain\n",
            "\"plain\"\n",
        ),
        ("app.utf16_echo", r#"{"s": "hé😀"}"#, "hé😀\n", "\"hé😀\"\n"),
        ("app.utf32_echo", r#"{"s": "hé😀"}"#, "hé😀\n", "\"hé😀\"\n"),
        (
            "app.list_echo",
            r#"{"xs": [1, "2"]}"#,
            "List(1, 2)\n",
            "[\"1\",\"2\"]\n",
        ),
        (
            "app.array_echo",
            r#"{"xs": [1, 2, 3]}"#,
            "List(1, 2, 3)\n",
            "[\"1\",\"2\",\"3\"]\n",
        ),
        (
            "app.set_echo",
            r#"{"xs": [10, 2, 2]}"#,
            "Set(2, 10)\n",
            "[\"2\",\"10\"]\n",
        ),
        (
            "app.map_echo",
            r#"{"m": [["b", 2], ["a", 1]]}"#,
            "Map(a: 1, b: 2)\n",
            "[[\"a\",\"1\"],[\"b\",\"2\"]]\n",
        ),
        (
            "app.dict_echo",
            r#"{"d": {"b": 2, "a": 1}}"#,
            "Dict(b: 2, a: 1)\n",
            "{\"b\":\"2\",\"a\":\"1\"}\n",
        ),
        (
            "app.pair_echo",
            r#"{"p": [1, "x"]}"#,
            "Pair(first: 1, second: x)\n",
            "[\"1\",\"x\"]\n",
        ),
        (
            "app.record_echo",
            r#"{"r": {"name": "Ana", "age": 30}}"#,
            "Record(age: 30, name: Ana)\n",
            "{\"name\":\"Ana\",\"age\":\"30\"}\n",
        ),
        (
            "app.box_echo",
            r#"{"b": {"value": 7}}"#,
            "Box(value: 7)\n",
            "{\"value\":\"7\"}\n",
        ),
        (
            "app.choice_echo",
            r#"{"c": {"Empty": null}}"#,
            "\"Empty\"\n",
            "\"Empty\"\n",
        ),
        (
            "app.choice_echo",
            r#"{"c": {"One": 5}}"#,
            "Choice.One(5)\n",
            "{\"One\":\"5\"}\n",
        ),
        (
            "app.choice_echo",
            r#"{"c": {"Two": [5, true]}}"#,
            "Choice.Two(5, true)\n",
            "{\"Two\":[\"5\",true]}\n",
        ),
        (
            "app.color_echo",
            r#"{"c": "Red"}"#,
            "Color.Red\n",
            "\"Red\"\n",
        ),
        (
            "app.maybe_echo",
            r#"{"m": {"SomeBox": 9}}"#,
            "MaybeBox.SomeBox(9)\n",
            "{\"SomeBox\":\"9\"}\n",
        ),
        ("app.opt_echo", r#"{"o": 3}"#, "Some(3)\n", "\"3\"\n"),
        ("app.opt_echo", r#"{"o": null}"#, "None\n", "null\n"),
        (
            "app.opt_nested",
            r#"{"o": {"some": 3}}"#,
            "Some(Some(3))\n",
            "{\"some\":\"3\"}\n",
        ),
        (
            "app.opt_nested",
            r#"{"o": {"some": null}}"#,
            "Some(None)\n",
            "{\"some\":null}\n",
        ),
        (
            "app.res_echo",
            r#"{"r": {"ok": 4}}"#,
            "Ok(4)\n",
            "{\"ok\":\"4\"}\n",
        ),
        (
            "app.res_echo",
            r#"{"r": {"err": "bad"}}"#,
            "Err(bad)\n",
            "{\"err\":\"bad\"}\n",
        ),
        ("app.res_err", "{}", "Err(nope)\n", "{\"err\":\"nope\"}\n"),
        ("app.none_fn", "{}", "None\n", "null\n"),
        ("app.hidden", r#"{"x": 9}"#, "9\n", "\"9\"\n"),
        ("app.ANSWER", "{}", "42\n", "\"42\"\n"),
        ("app.PRIVATE_BINDING", "{}", "7\n", "\"7\"\n"),
    ];

    for (selector, args, pretty, json) in cases {
        // Choice object forms are canonical input shapes; an enum with no
        // payload is encoded as the bare variant string. The canonicalizer
        // rejects {"Empty": null}, so normalize that case to "Empty".
        let args = if *args == r#"{"c": {"Empty": null}}"# {
            r#"{"c": "Empty"}"#
        } else {
            *args
        };
        let expected_pretty = if *pretty == "\"Empty\"\n" {
            "Choice.Empty\n"
        } else {
            *pretty
        };
        let expected_json = if *json == "\"Empty\"\n" {
            "\"Empty\"\n"
        } else {
            *json
        };
        assert_eq!(
            &expect_ok(&dir, &["call", selector, "--args", args]),
            expected_pretty,
            "interpreter default {selector}"
        );
        assert_eq!(
            &expect_ok(&dir, &["call", selector, "--args", args, "--json"]),
            expected_json,
            "interpreter json {selector}"
        );
        assert_eq!(
            &expect_ok(&dir, &["call", "--target", "py", selector, "--args", args]),
            expected_pretty,
            "host default {selector}"
        );
        assert_eq!(
            &expect_ok(
                &dir,
                &["call", "--target", "py", selector, "--args", args, "--json",]
            ),
            expected_json,
            "host json {selector}"
        );
    }

    // Host-only types: canonical JSON output, structural Display by default.
    for (selector, args, pretty, json) in [
        ("app.dec_echo", r#"{"d": "1.50"}"#, "1.50\n", "\"1.50\"\n"),
        ("app.dec_echo", r#"{"d": 2.50}"#, "2.50\n", "\"2.50\"\n"),
        (
            "app.dec_wide_echo",
            r#"{"d": "123.450"}"#,
            "123.450\n",
            "\"123.450\"\n",
        ),
        (
            "app.dec_scale_echo",
            r#"{"d": "1.50"}"#,
            "1.50\n",
            "\"1.50\"\n",
        ),
        (
            "app.bytes_echo",
            r#"{"b": [0, 1, 255]}"#,
            "Bytes(0, 1, 255)\n",
            "[0,1,255]\n",
        ),
        (
            "app.json_num_echo",
            r#"{"n": 123456789012345678901234567890.12345}"#,
            "123456789012345678901234567890.12345\n",
            "123456789012345678901234567890.12345\n",
        ),
        ("app.json_num_echo", r#"{"n": 2.50}"#, "2.50\n", "2.50\n"),
        ("app.json_num_echo", r#"{"n": 1.5e2}"#, "1.5e2\n", "1.5e2\n"),
    ] {
        assert_eq!(
            expect_ok(
                &dir,
                &["call", "--target", "py", selector, "--args", args, "--json",]
            ),
            json,
            "host-only json {selector} {args}"
        );
        assert_eq!(
            expect_ok(&dir, &["call", "--target", "py", selector, "--args", args]),
            pretty,
            "host-only default {selector} {args}"
        );
    }

    // Exact number lexemes inside a JSON Value round-trip unchanged.
    let value_args = r#"{"v":{"Object":{"a":{"Array":[{"Int":1},{"Number":2.50},{"Number":1.5e2},{"Str":"x"},{"Bool":true},"Null"]}}}}"#;
    let value_expected = "{\"Object\":{\"a\":{\"Array\":[{\"Int\":\"1\"},{\"Number\":2.50},{\"Number\":1.5e2},{\"Str\":\"x\"},{\"Bool\":true},\"Null\"]}}}\n";
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "py",
                "app.value_echo",
                "--args",
                value_args,
                "--json",
            ]
        ),
        value_expected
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
fn host_rejects_invalid_arguments_before_running_python() {
    let dir = types_project("arg-errors");

    for (selector, args) in [
        ("app.i64_echo", r#"{"x": true}"#),
        ("app.i64_echo", r#"{"x": "9223372036854775808"}"#),
        ("app.u8_echo", r#"{"x": 256}"#),
        ("app.i8_echo", r#"{"x": -129}"#),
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
            &["call", "--target", "py", selector, "--args", args],
            2,
        );
        assert!(!stderr(&output).is_empty(), "{selector} {args}");
        assert_eq!(stdout(&output), "", "{selector} {args}");
    }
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
                "py",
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
                "py",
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
                "py",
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
                "py",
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
assert contract["target"] == "py", contract
assert contract["package"]["name"] == "fs", contract
assert contract["package"]["output_dir"] == "gen", contract
skeleton = [entry for entry in contract["skeleton_files"] if entry["relative"] == "gen/fs.py"]
assert skeleton, contract["skeleton_files"]
assert pathlib.Path(skeleton[0]["path"]).is_file()
functions = {entry["name"]: entry for entry in contract["functions"]}
assert functions["echo"]["impl_name"] == "__lt_native_fs_echo", functions
bindings = {entry["name"]: entry for entry in contract["bindings"]}
assert bindings["ANSWER"]["impl_name"] == "__lt_native_get_fs_ANSWER", bindings
pathlib.Path("plugin-ran").write_text("yes")
out = pathlib.Path(args.out)
echo = functions["echo"]["impl_name"]
getter = bindings["ANSWER"]["impl_name"]
(out / "fs_impl.py").write_text(
    f"def {echo}(text):\n    return 'native:' + text\n"
    f"def {getter}():\n    return 42\n"
)
(out / "result.json").write_text(json.dumps({"protocol_version": 1, "files": ["fs_impl.py"]}))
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
    let dir = native_project(
        "native",
        "[dependencies]\n\n[native.\"fs\"]\npy = [\"python3\", \"plugin.py\"]\n",
        GOOD_PLUGIN,
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "--target",
                "py",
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
        expect_ok(&dir, &["call", "--target", "py", "app.answer", "--json",]),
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
                "py",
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
            "py",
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
    let dir = native_project("missing-provider", "[dependencies]\n", GOOD_PLUGIN);
    let output = expect_code(
        &dir,
        &[
            "call",
            "--target",
            "py",
            "app.greet",
            "--args",
            r#"{"name": "hi"}"#,
        ],
        1,
    );
    let err = stderr(&output);
    assert!(err.contains("native package `fs`"), "{err}");
    assert!(err.contains("target `py`"), "{err}");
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
        "[dependencies]\n\n[native.\"fs\"]\npy = [\"python3\", \"plugin.py\"]\n",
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
(out / "fs_impl.py").write_text(
    f"def {function['impl_name']}(text):\n    return 'dep:' + text\n"
    f"def {binding['impl_name']}():\n    return 7\n"
)
(out / "result.json").write_text(json.dumps({"protocol_version": 1, "files": ["fs_impl.py"]}))
"#,
    );

    let output = expect_code(
        &dep_dir,
        &[
            "call",
            "--target",
            "py",
            "app.greet",
            "--args",
            r#"{"name": "hi"}"#,
        ],
        1,
    );
    let err = stderr(&output);
    assert!(err.contains("native package `dep/fs`"), "{err}");
    assert!(err.contains("target `py`"), "{err}");
    assert!(
        !dep_dir.join("plugin-ran").exists(),
        "dependency manifest provider must not run"
    );

    write(
        &dep_dir,
        "lt.toml",
        "[dependencies]\ndep = { path = \"dep\" }\n\n[native.\"dep/fs\"]\npy = [\"python3\", \"dep/plugin.py\"]\n",
    );
    assert_eq!(
        expect_ok(
            &dep_dir,
            &[
                "call",
                "--target",
                "py",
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
fn provider_import_and_runner_failures_exit_1_and_clean_temp() {
    let tmp = temp_project("failure-tmp");
    let invalid_plugin = GOOD_PLUGIN.replace(
        "f\"def {echo}(text):\\n    return 'native:' + text\\n\"",
        "f\"def {echo}(text):\\n    return (\\n\"",
    );
    assert_ne!(invalid_plugin, GOOD_PLUGIN);
    let dir = native_project(
        "import-fail",
        "[dependencies]\n\n[native.\"fs\"]\npy = [\"python3\", \"plugin.py\"]\n",
        &invalid_plugin,
    );
    let output = run_env(
        &dir,
        &[
            "call",
            "--target",
            "py",
            "app.greet",
            "--args",
            r#"{"name": "hi"}"#,
        ],
        &[("TMPDIR", tmp.to_str().unwrap())],
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
    assert!(!stderr(&output).is_empty());
    assert!(entries(&tmp).is_empty(), "import failure must clean temp");

    let throwing_plugin = GOOD_PLUGIN.replace(
        "f\"def {echo}(text):\\n    return 'native:' + text\\n\"",
        "f\"def {echo}(text):\\n    raise RuntimeError('runner boom')\\n\"",
    );
    assert_ne!(throwing_plugin, GOOD_PLUGIN);
    let dir = native_project(
        "runtime-fail",
        "[dependencies]\n\n[native.\"fs\"]\npy = [\"python3\", \"plugin.py\"]\n",
        &throwing_plugin,
    );
    let output = run_env(
        &dir,
        &[
            "call",
            "--target",
            "py",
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
        &["call", "--target", "py", "app.id", "--args", r#"{"x": 5}"#],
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
            "py",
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
    assert!(kept.join("py/runner.py").is_file());
    assert!(kept.join("py/gen/app.py").is_file());
    assert!(kept.join("py/lt_runtime/__init__.py").is_file());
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
    let missing_python_env = [
        ("TMPDIR", tmp.to_str().unwrap()),
        ("PATH", empty_bin.to_str().unwrap()),
    ];
    let output = run_env(
        &dir,
        &["call", "--target", "py", "app.id", "--args", r#"{"x": 5}"#],
        &missing_python_env,
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
    let err = stderr(&output);
    assert!(err.contains("python3") || err.contains("Python"), "{err}");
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
                "py",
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
    let listed_target = expect_code(&dir, &["call", "--target", "py", "--list", "app"], 2);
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
                "py",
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
        &["call", "--target", "py", "app.id", "--args", r#"{"x": 4}"#],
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
                "py",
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
