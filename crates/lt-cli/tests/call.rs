#![cfg(unix)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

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
        "lt-call-{tag}-{}-{}",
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

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

const TYPES_SOURCE: &str = r#"app :: package {
  dict { Dict }, list { List }, map { Map }, set { Set } :: import "std"

  export Record :: struct {
    name: Utf8
    age: I64
  }

  export Box<T> :: struct {
    value: T
  }

  export Choice :: enum {
    Empty
    One(I64)
    Two(I64, Bool)
  }

  export Color :: enum {
    Red
    Green
    Blue
  }

  export unit_fn :: () {
  }

  export bool_echo :: (b: Bool) -> Bool { b }

  export i64_echo :: (x: I64) -> I64 { x }

  export u8_echo :: (x: U8) -> U8 { x }

  export i8_echo :: (x: I8) -> I8 { x }

  export u128_echo :: (x: U128) -> U128 { x }

  export i128_echo :: (x: I128) -> I128 { x }

  export utf8_echo :: (s: Utf8) -> Utf8 { s }

  export ascii_echo :: (s: Ascii) -> Ascii { s }

  export utf16_echo :: (s: Utf16) -> Utf16 { s }

  export utf32_echo :: (s: Utf32) -> Utf32 { s }

  export list_echo :: (xs: List<I64>) -> List<I64> { xs }

  export array_echo :: (xs: U8[3]) -> U8[3] { xs }

  export set_echo :: (xs: Set<I64>) -> Set<I64> { xs }

  export map_echo :: (m: Map<Utf8, I64>) -> Map<Utf8, I64> { m }

  export dict_echo :: (d: Dict<I64>) -> Dict<I64> { d }

  export pair_echo :: (p: Pair<I64, Utf8>) -> Pair<I64, Utf8> { p }

  export record_echo :: (r: Record) -> Record { r }

  export box_echo :: (b: Box<I64>) -> Box<I64> { b }

  export choice_echo :: (c: Choice) -> Choice { c }

  export color_echo :: (c: Color) -> Color { c }

  export opt_echo :: (o: Option<I64>) -> Option<I64> { o }

  export opt_nested :: (o: Option<Option<I64>>) -> Option<Option<I64>> { o }

  export res_echo :: (r: Result<I64, Utf8>) -> Result<I64, Utf8> { r }

  export res_err :: () -> Result<I64, Utf8> { Err("nope") }

  export none_fn :: () -> Option<I64> { None }

  export hidden :: (x: I64) -> I64 { x }

  export ANSWER :: 42

  PRIVATE_BINDING :: 7

  export dec_echo :: (d: Decimal<2, I64>) -> Decimal<2, I64> { d }

  export bytes_echo :: (b: Bytes) -> Bytes { b }

  export fn_param :: (f: (I64) -> I64) -> I64 { f(1) }

  export id_generic<T> :: (x: T) -> T { x }

  export api Session :: handle

  export take_session :: (s: Session) -> Session { s }

  bad :: () -> I64 {
    d: Decimal<2, I64> := 1.50
    1
  }

  export call_bad :: () -> I64 { bad() }
}
"#;

fn types_project(tag: &str) -> TempProject {
    let dir = temp_project(tag);
    write(&dir, "lt.toml", "[dependencies]\n");
    write(&dir, "src/app.lt", TYPES_SOURCE);
    dir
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

#[test]
fn selectors_bindings_private_items_and_output_modes() {
    let dir = types_project("selectors");
    assert_eq!(
        expect_ok(&dir, &["call", "app.i64_echo", "--args", "{\"x\": 7}"]),
        "7\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &["call", "app.i64_echo", "--args", "{\"x\": \"7\"}", "--json"]
        ),
        "\"7\"\n"
    );
    assert_eq!(expect_ok(&dir, &["call", "app.ANSWER"]), "42\n");
    assert_eq!(
        expect_ok(&dir, &["call", "app.ANSWER", "--json"]),
        "\"42\"\n"
    );
    assert_eq!(
        expect_ok(&dir, &["call", "app.PRIVATE_BINDING", "--json"]),
        "\"7\"\n"
    );
    assert_eq!(
        expect_ok(&dir, &["call", "app.hidden", "--args", "{\"x\": 9}"]),
        "9\n"
    );
    assert_eq!(expect_ok(&dir, &["call", "app.unit_fn"]), "()\n");
    assert_eq!(
        expect_ok(&dir, &["call", "app.unit_fn", "--json"]),
        "null\n"
    );
    assert_eq!(
        expect_ok(&dir, &["call", "app.res_err", "--json"]),
        "{\"err\":\"nope\"}\n"
    );
    assert_eq!(expect_ok(&dir, &["call", "app.res_err"]), "Err(nope)\n");
    assert_eq!(
        expect_ok(&dir, &["call", "app.none_fn", "--json"]),
        "null\n"
    );
    assert_eq!(expect_ok(&dir, &["call", "app.none_fn"]), "None\n");
    assert!(
        !dir.join("lt.lock").exists(),
        "lt call must not write lt.lock"
    );
}

#[test]
fn receiver_selector_resolves_and_unknown_selectors_exit_2() {
    let dir = temp_project("receiver");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(
        &dir,
        "src/app.lt",
        r#"app :: package {
  export Point :: struct { x: I64 }
  export len :: (p: Point) -> I64 { p.x }
}
"#,
    );
    assert_eq!(
        expect_ok(
            &dir,
            &["call", "app.Point.len", "--args", "{\"p\": {\"x\": 5}}"]
        ),
        "5\n"
    );
    assert_eq!(
        expect_ok(&dir, &["call", "app.len", "--args", "{\"p\": {\"x\": 6}}"]),
        "6\n"
    );
    for selector in ["app.nope", "missing.fn", "app.Point.nope", "bad"] {
        let output = expect_code(&dir, &["call", selector], 2);
        assert!(
            stderr(&output).contains("lt:"),
            "{selector}: {}",
            stderr(&output)
        );
        assert_eq!(stdout(&output), "");
    }
}

#[test]
fn dependency_selectors_resolve_through_dependency_key() {
    let dir = temp_project("dependency");
    write(
        &dir,
        "lt.toml",
        "[dependencies]\ndep = { path = \"dep\" }\n",
    );
    write(
        &dir,
        "src/app.lt",
        r#"app :: package {
  dep { id, ANS, Point } :: import "dep"
  export call_dep :: (x: I64) -> I64 { dep.id(x) }
  export use_type :: (p: Point) -> I64 { dep.px(p) }
}
"#,
    );
    write(&dir, "dep/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "dep/src/dep.lt",
        r#"dep :: package {
  export id :: (x: I64) -> I64 { x }
  export ANS :: 11
  export Point :: struct { x: I64 }
  export px :: (p: Point) -> I64 { p.x }
}
"#,
    );
    assert_eq!(
        expect_ok(&dir, &["call", "dep::dep.id", "--args", "{\"x\": 5}"]),
        "5\n"
    );
    assert_eq!(
        expect_ok(&dir, &["call", "dep::dep.ANS", "--json"]),
        "\"11\"\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &["call", "dep::dep.Point.px", "--args", "{\"p\": {\"x\": 8}}"]
        ),
        "8\n"
    );
    assert_eq!(
        expect_ok(&dir, &["call", "app.call_dep", "--args", "{\"x\": 6}"]),
        "6\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &["call", "app.use_type", "--args", "{\"p\": {\"x\": 4}}"]
        ),
        "4\n"
    );
    let output = expect_code(&dir, &["call", "dep::missing.id"], 2);
    assert!(stderr(&output).contains("dep::missing"));
    assert!(!dir.join("lt.lock").exists());
}

#[test]
fn argument_forms_and_errors() {
    let dir = types_project("args");
    let output = expect_code(
        &dir,
        &["call", "app.i64_echo", "--arg", "x=12", "--arg", "x=12"],
        2,
    );
    assert!(stderr(&output).contains("duplicate"), "{}", stderr(&output));

    write(&dir, "args.json", "{\"x\": 21}");
    assert_eq!(
        expect_ok(&dir, &["call", "app.i64_echo", "--args", "@args.json"]),
        "21\n"
    );

    let mut child = Command::new(bin())
        .args(["call", "app.i64_echo", "--args", "-"])
        .current_dir(&*dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"{\"x\": 33}")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "33\n");

    for (args, needles) in [
        (
            vec![
                "call",
                "app.i64_echo",
                "--args",
                "{\"x\":1}",
                "--arg",
                "x=1",
            ],
            vec!["cannot be combined"],
        ),
        (vec!["call"], vec!["needs a selector"]),
        (
            vec!["call", "app.i64_echo", "--bogus"],
            vec!["unknown flag"],
        ),
        (
            vec!["call", "app.i64_echo", "--target", "bogus"],
            vec!["unknown target", "available targets", "ts"],
        ),
        (
            vec!["call", "app.i64_echo", "--keep"],
            vec!["--keep", "--target"],
        ),
        (
            vec!["call", "app.i64_echo", "-t", "cobol"],
            vec!["unknown target", "cobol", "available targets", "py"],
        ),
        (
            vec!["call", "app.i64_echo", "--fuel", "0"],
            vec!["positive"],
        ),
        (
            vec!["call", "app.i64_echo", "--fuel", "-1"],
            vec!["positive"],
        ),
        (
            vec!["call", "app.i64_echo", "--fuel", "abc"],
            vec!["invalid"],
        ),
        (
            vec!["call", "app.i64_echo", "--args", "{bad"],
            vec!["invalid JSON"],
        ),
        (
            vec!["call", "app.i64_echo", "--args", "[]"],
            vec!["JSON object"],
        ),
        (
            vec!["call", "app.i64_echo", "--args", "{}"],
            vec!["missing"],
        ),
        (
            vec!["call", "app.i64_echo", "--args", "{\"x\":1,\"extra\":2}"],
            vec!["unknown argument", "extra"],
        ),
        (
            vec!["call", "app.i64_echo", "--args", "{\"x\":true}"],
            vec!["$.x"],
        ),
        (
            vec!["call", "app.i64_echo", "--args", "{\"x\":1.5}"],
            vec!["$.x"],
        ),
        (
            vec!["call", "app.u8_echo", "--args", "{\"x\":256}"],
            vec!["$.x", "U8"],
        ),
        (
            vec!["call", "app.ANSWER", "--args", "{\"x\":1}"],
            vec!["unknown argument"],
        ),
        (
            vec!["call", "app.i64_echo", "--arg", "bad"],
            vec!["name=<json>"],
        ),
        (
            vec!["call", "app.i64_echo", "--arg", "x={bad"],
            vec!["invalid JSON"],
        ),
    ] {
        let output = expect_code(&dir, &args, 2);
        let err = stderr(&output);
        for needle in needles {
            assert!(err.contains(needle), "{args:?}: missing {needle:?}: {err}");
        }
        assert_eq!(stdout(&output), "", "{args:?}");
    }
    // Non-duplicate --arg works.
    assert_eq!(
        expect_ok(&dir, &["call", "app.i64_echo", "--arg", "x=12"]),
        "12\n"
    );
    // Binding accepts an explicit empty object.
    assert_eq!(
        expect_ok(&dir, &["call", "app.ANSWER", "--args", "{}"]),
        "42\n"
    );
}

#[test]
fn full_type_codec_through_the_cli() {
    let dir = types_project("codec");

    // Unit/Bool/integers.
    assert_eq!(
        expect_ok(&dir, &["call", "app.bool_echo", "--args", "{\"b\": true}"]),
        "true\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &["call", "app.u8_echo", "--args", "{\"x\": 255}", "--json"]
        ),
        "\"255\"\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.i8_echo",
                "--args",
                "{\"x\": \"-128\"}",
                "--json"
            ]
        ),
        "\"-128\"\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.u128_echo",
                "--args",
                "{\"x\": \"340282366920938463463374607431768211455\"}",
                "--json"
            ]
        ),
        "\"340282366920938463463374607431768211455\"\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.i128_echo",
                "--args",
                "{\"x\": \"-170141183460469231731687303715884105728\"}",
                "--json"
            ]
        ),
        "\"-170141183460469231731687303715884105728\"\n"
    );

    // Text types.
    for (function, value) in [
        ("app.utf8_echo", "\"héllo\""),
        ("app.ascii_echo", "\"ascii\""),
        ("app.utf16_echo", "\"wide\""),
        ("app.utf32_echo", "\"wide32\""),
    ] {
        let args = format!("{{\"s\": {value}}}");
        assert_eq!(
            expect_ok(&dir, &["call", function, "--args", &args, "--json"]),
            format!("{value}\n")
        );
    }
    let output = expect_code(
        &dir,
        &["call", "app.ascii_echo", "--args", "{\"s\": \"é\"}"],
        2,
    );
    assert!(stderr(&output).contains("$.s"), "{}", stderr(&output));

    // Collections and arrays.
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.list_echo",
                "--args",
                "{\"xs\": [1, \"2\"]}",
                "--json"
            ]
        ),
        "[\"1\",\"2\"]\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.array_echo",
                "--args",
                "{\"xs\": [1, 2, 3]}",
                "--json"
            ]
        ),
        "[\"1\",\"2\",\"3\"]\n"
    );
    let output = expect_code(
        &dir,
        &["call", "app.array_echo", "--args", "{\"xs\": [1, 2]}"],
        2,
    );
    assert!(stderr(&output).contains("$.xs"), "{}", stderr(&output));
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.set_echo",
                "--args",
                "{\"xs\": [10, 2, 2]}",
                "--json"
            ]
        ),
        "[\"2\",\"10\"]\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.map_echo",
                "--args",
                "{\"m\": [[\"b\", 2], [\"a\", 1]]}",
                "--json"
            ]
        ),
        "[[\"a\",\"1\"],[\"b\",\"2\"]]\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.dict_echo",
                "--args",
                "{\"d\": {\"b\": 2, \"a\": 1}}",
                "--json"
            ]
        ),
        "{\"b\":\"2\",\"a\":\"1\"}\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.pair_echo",
                "--args",
                "{\"p\": [1, \"x\"]}",
                "--json"
            ]
        ),
        "[\"1\",\"x\"]\n"
    );

    // Structs (including generic substitution) and strict field validation.
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.record_echo",
                "--args",
                "{\"r\": {\"name\": \"Ana\", \"age\": 30}}",
                "--json"
            ]
        ),
        "{\"name\":\"Ana\",\"age\":\"30\"}\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.box_echo",
                "--args",
                "{\"b\": {\"value\": 7}}",
                "--json"
            ]
        ),
        "{\"value\":\"7\"}\n"
    );
    let missing = expect_code(
        &dir,
        &[
            "call",
            "app.record_echo",
            "--args",
            "{\"r\": {\"name\": \"Ana\"}}",
        ],
        2,
    );
    assert!(stderr(&missing).contains("$.r.age"), "{}", stderr(&missing));
    let extra = expect_code(
        &dir,
        &[
            "call",
            "app.record_echo",
            "--args",
            "{\"r\": {\"name\": \"Ana\", \"age\": 30, \"x\": 1}}",
        ],
        2,
    );
    assert!(
        stderr(&extra).contains("unknown field"),
        "{}",
        stderr(&extra)
    );

    // Enums: 0/1/multi payload.
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.choice_echo",
                "--args",
                "{\"c\": \"Empty\"}",
                "--json"
            ]
        ),
        "\"Empty\"\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.choice_echo",
                "--args",
                "{\"c\": {\"One\": 5}}",
                "--json"
            ]
        ),
        "{\"One\":\"5\"}\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.choice_echo",
                "--args",
                "{\"c\": {\"Two\": [5, true]}}",
                "--json"
            ]
        ),
        "{\"Two\":[\"5\",true]}\n"
    );
    let bad_arity = expect_code(
        &dir,
        &[
            "call",
            "app.choice_echo",
            "--args",
            "{\"c\": {\"One\": [1]}}",
        ],
        2,
    );
    assert!(stderr(&bad_arity).contains("$.c"), "{}", stderr(&bad_arity));

    // Option (including nested tagged form) and Result.
    assert_eq!(
        expect_ok(
            &dir,
            &["call", "app.opt_echo", "--args", "{\"o\": null}", "--json"]
        ),
        "null\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &["call", "app.opt_echo", "--args", "{\"o\": 3}", "--json"]
        ),
        "\"3\"\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.opt_nested",
                "--args",
                "{\"o\": {\"some\": null}}",
                "--json"
            ]
        ),
        "{\"some\":null}\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.opt_nested",
                "--args",
                "{\"o\": {\"some\": 3}}",
                "--json"
            ]
        ),
        "{\"some\":\"3\"}\n"
    );
    let bad_opt = expect_code(&dir, &["call", "app.opt_nested", "--args", "{\"o\": 3}"], 2);
    assert!(stderr(&bad_opt).contains("$.o"), "{}", stderr(&bad_opt));
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app.res_echo",
                "--args",
                "{\"r\": {\"ok\": 4}}",
                "--json"
            ]
        ),
        "{\"ok\":\"4\"}\n"
    );
    let bad_res = expect_code(
        &dir,
        &[
            "call",
            "app.res_echo",
            "--args",
            "{\"r\": {\"ok\": 4, \"err\": \"x\"}}",
        ],
        2,
    );
    assert!(stderr(&bad_res).contains("$.r"), "{}", stderr(&bad_res));

    // Non-representable interpreter types are rejected clearly (exit 1).
    for (selector, args) in [
        ("app.dec_echo", "{\"d\": \"1.50\"}"),
        ("app.bytes_echo", "{\"b\": [1, 2]}"),
        ("app.fn_param", "{\"f\": null}"),
        ("app.id_generic", "{\"x\": 1}"),
        ("app.take_session", "{\"s\": null}"),
    ] {
        let output = expect_code(&dir, &["call", selector, "--args", args], 1);
        assert!(
            stderr(&output).contains("not supported") || stderr(&output).contains("cannot"),
            "{selector}: {}",
            stderr(&output)
        );
        assert_eq!(stdout(&output), "");
    }
}

#[test]
fn fuel_recursion_and_unsupported_call_stack_errors() {
    let dir = temp_project("runtime");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(
        &dir,
        "src/app.lt",
        r#"app :: package {
  export id :: (x: I64) -> I64 { x }
  export spin :: (x: I64) -> I64 { spin(x) }
  bad :: () -> I64 {
    d: Decimal<2, I64> := 1.50
    1
  }
  export call_bad :: () -> I64 { bad() }
}
"#,
    );
    let fuel = expect_code(
        &dir,
        &["call", "app.id", "--args", "{\"x\": 1}", "--fuel", "1"],
        1,
    );
    assert!(
        stderr(&fuel).contains("fuel exhausted"),
        "{}",
        stderr(&fuel)
    );
    assert_eq!(stdout(&fuel), "");

    let recursion = expect_code(&dir, &["call", "app.spin", "--args", "{\"x\": 1}"], 1);
    let recursion_err = stderr(&recursion);
    assert!(recursion_err.contains("recursion"), "{recursion_err}");
    assert!(
        recursion_err.contains("called from:") && recursion_err.contains("app.spin"),
        "{recursion_err}"
    );

    let unsupported = expect_code(&dir, &["call", "app.call_bad"], 1);
    let err = stderr(&unsupported);
    assert!(err.contains("unsupported"), "{err}");
    assert!(
        err.contains("called from: app.call_bad -> app.bad"),
        "{err}"
    );
    assert_eq!(stdout(&unsupported), "");
}

const NATIVE_SOURCE: &str = r#"fs :: native {
  export echo :: (text: Utf8) -> Utf8
  export ANSWER: I64
}
"#;

#[test]
fn native_preflight_call_time_type_only_and_no_provider_execution() {
    let dir = temp_project("native");
    write(
        &dir,
        "lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"plugin.py\"]\n",
    );
    write(&dir, "src/fs.lt", NATIVE_SOURCE);
    write(
        &dir,
        "src/app.lt",
        r#"app :: package {
  fs { echo } :: import
  export greet :: (name: Utf8) -> Utf8 { fs.echo(name) }
  export safe :: (flag: Bool) -> Utf8 {
    if flag { "yes" } else { "no" }
  }
}
"#,
    );
    write(
        &dir,
        "src/types.lt",
        r#"types :: native {
  export File :: struct {
    fd: I64
  }
  export Kind :: enum {
    Read
    Write
  }
  export Tag :: struct {
    name: Utf8
    kind: Kind
  }
}
"#,
    );
    write(
        &dir,
        "src/app_types.lt",
        r#"app_types :: package {
  types { File, Kind, Tag } :: import
  export fd_of :: (file: File) -> I64 { file.fd }
  export kind_of :: (k: Kind) -> Kind { k }
  export tag_of :: (t: Tag) -> Tag { t }
}
"#,
    );
    write(
        &dir,
        "plugin.py",
        "import pathlib\npathlib.Path('plugin-ran').write_text('yes')\n",
    );

    let direct_fn = expect_code(
        &dir,
        &["call", "fs.echo", "--args", "{\"text\": \"hi\"}"],
        1,
    );
    let err = stderr(&direct_fn);
    assert!(err.contains("fs.echo"), "{err}");
    assert!(err.contains("native"), "{err}");
    assert!(err.contains("type-only native packages work"), "{err}");
    assert!(err.contains("--target"), "{err}");
    assert!(err.contains("no LT body"), "{err}");

    let direct_binding = expect_code(&dir, &["call", "fs.ANSWER"], 1);
    let err = stderr(&direct_binding);
    assert!(err.contains("fs.ANSWER"), "{err}");
    assert!(err.contains("native"), "{err}");
    assert!(
        err.contains("binding") || err.contains("initializer"),
        "{err}"
    );
    assert!(err.contains("--target"), "{err}");

    let call_time = expect_code(
        &dir,
        &["call", "app.greet", "--args", "{\"name\": \"hi\"}"],
        1,
    );
    let err = stderr(&call_time);
    assert!(err.contains("fs.echo"), "{err}");
    assert!(err.contains("called from: app.greet -> fs.echo"), "{err}");
    assert!(err.contains("--target"), "{err}");
    assert_eq!(stdout(&call_time), "");

    // A branch that avoids the native call succeeds.
    assert_eq!(
        expect_ok(&dir, &["call", "app.safe", "--args", "{\"flag\": true}"]),
        "yes\n"
    );

    // Type-only native package structs/enums round-trip.
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app_types.fd_of",
                "--args",
                "{\"file\": {\"fd\": 9}}"
            ]
        ),
        "9\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app_types.kind_of",
                "--args",
                "{\"k\": \"Write\"}",
                "--json"
            ]
        ),
        "\"Write\"\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "app_types.tag_of",
                "--args",
                "{\"t\": {\"name\": \"n\", \"kind\": \"Read\"}}",
                "--json"
            ]
        ),
        "{\"name\":\"n\",\"kind\":\"Read\"}\n"
    );

    assert!(
        !dir.join("plugin-ran").exists(),
        "the interpreter must never run [native] providers"
    );
    assert!(!dir.join("lt.lock").exists());
}

#[test]
fn discovery_skips_output_and_vendor_dirs_and_entry_overrides_scan() {
    let dir = temp_project("discovery");
    write(
        &dir,
        "lt.toml",
        "[build]\nout = \"dist\"\n\n[dependencies]\n",
    );
    write(
        &dir,
        "src/app.lt",
        r#"app :: package {
  export id :: (x: I64) -> I64 { x }
}
"#,
    );
    for skipped in [
        "out/bad.lt",
        "dist/nested/bad.lt",
        "vendor/bad.lt",
        "target/bad.lt",
        ".git/bad.lt",
        "_deps/bad.lt",
        "node_modules/bad.lt",
    ] {
        write(&dir, skipped, "this is not valid LT syntax +++\n");
    }
    assert_eq!(
        expect_ok(&dir, &["call", "app.id", "--args", "{\"x\": 3}"]),
        "3\n"
    );

    // --entry overrides the scan and loads only the requested file.
    write(&dir, "src/broken.lt", "broken :: package { nope +++ }\n");
    write(
        &dir,
        "src/custom.lt",
        r#"custom :: package {
  export twice :: (x: I64) -> I64 { x }
}
"#,
    );
    assert_eq!(
        expect_ok(
            &dir,
            &[
                "call",
                "custom.twice",
                "--args",
                "{\"x\": 4}",
                "--entry",
                "src/custom.lt"
            ]
        ),
        "4\n"
    );

    // Broken sources report HIR diagnostics and exit 1.
    let broken = expect_code(&dir, &["call", "app.id", "--args", "{\"x\": 3}"], 1);
    assert!(!stderr(&broken).is_empty());
    assert_eq!(stdout(&broken), "");
}

#[test]
fn receiver_type_selector_resolution_and_unknown_receiver_error() {
    let dir = temp_project("overload");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(
        &dir,
        "src/app.lt",
        r#"app :: package {
  export Point :: struct { x: I64 }
  export len :: (p: Point) -> I64 { p.x }
  export use_p :: (p: Point) -> I64 { p.len() }
}
"#,
    );
    assert_eq!(
        expect_ok(
            &dir,
            &["call", "app.Point.len", "--args", "{\"p\": {\"x\": 4}}"]
        ),
        "4\n"
    );
    assert_eq!(
        expect_ok(&dir, &["call", "app.len", "--args", "{\"p\": {\"x\": 5}}"]),
        "5\n"
    );
    assert_eq!(
        expect_ok(
            &dir,
            &["call", "app.use_p", "--args", "{\"p\": {\"x\": 3}}"]
        ),
        "3\n"
    );
    let output = expect_code(&dir, &["call", "app.Unknown.len"], 2);
    let err = stderr(&output);
    assert!(err.contains("unknown receiver function"), "{err}");
    assert_eq!(stdout(&output), "");
}

#[test]
fn list_prints_packages_items_signatures_and_bindings() {
    let dir = types_project("list");
    let out = expect_ok(&dir, &["call", "--list"]);
    assert!(out.contains("package app"), "{out}");
    assert!(
        out.contains("app.i64_echo: i64_echo(x: I64) -> I64"),
        "{out}"
    );
    assert!(out.contains("app.Record"), "{out}");
    assert!(out.contains("binding app.ANSWER: I64"), "{out}");

    let filtered = expect_ok(&dir, &["call", "--list", "app"]);
    assert!(filtered.contains("package app"), "{filtered}");
    assert_eq!(filtered, out);

    let unknown = expect_code(&dir, &["call", "--list", "missing"], 2);
    assert!(
        stderr(&unknown).contains("unknown package"),
        "{}",
        stderr(&unknown)
    );
    let bad = expect_code(&dir, &["call", "--list", "app", "extra"], 2);
    assert!(
        stderr(&bad).contains("at most one package"),
        "{}",
        stderr(&bad)
    );
}

#[test]
fn workspace_root_and_member_subdirectory_discovery() {
    let dir = temp_project("workspace-discovery");
    write(
        &dir,
        "lt.toml",
        "[workspace]\nmembers = [\"packages/app\"]\n",
    );
    write(&dir, "packages/app/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "packages/app/src/app.lt",
        r#"app :: package {
  export id :: (x: I64) -> I64 { x }
}
"#,
    );
    assert_eq!(
        expect_ok(&dir, &["call", "app.id", "--args", "{\"x\": 7}"]),
        "7\n"
    );
    let member = dir.join("packages/app");
    assert_eq!(
        expect_ok(&member, &["call", "app.id", "--args", "{\"x\": 8}"]),
        "8\n"
    );
}

#[test]
fn list_rejects_target_flag() {
    let dir = temp_project("list-target");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(
        &dir,
        "src/app.lt",
        "app :: package {\n  export answer :: () -> I64 { 42 }\n}\n",
    );
    let output = run_in(&dir, &["call", "--list", "--target", "ts"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let err = stderr(&output);
    assert!(err.contains("--list"), "{err}");
}
