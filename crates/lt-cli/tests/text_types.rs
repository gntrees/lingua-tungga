//! Phase 2 text types: per-target mappings, emitted boundary validation, and
//! C length-prefixed runtime helpers.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-text-{tag}-{}-{}",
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

const SOURCE: &str = r#"text_boundary :: package {
  Holder :: api struct {
    a: Ascii
    b: Utf8
    c: Utf16
    d: Utf32
    e: Bytes
  }

  echo_ascii :: api (a: Ascii) -> Ascii { a }
  echo_utf8 :: api (u: Utf8) -> Utf8 { u }
  echo_utf16 :: api (u: Utf16) -> Utf16 { u }
  echo_utf32 :: api (p: Utf32) -> Utf32 { p }
  conv_utf8_utf16 :: api (u: Utf8) -> Option<Utf16> { u.to_utf16() }
  holder_echo :: api (h: Holder) -> Holder { h }

  expose { Holder, conv_utf8_utf16, echo_ascii, echo_utf16, echo_utf32, echo_utf8, holder_echo }
}
"#;

fn manifest(entry: &Path, target: Option<&str>) -> serde_json::Value {
    let mut command = Command::new(bin());
    command.arg("api");
    if let Some(target) = target {
        command.args(["--target", target]);
    }
    let output = command.arg(entry).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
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

fn emitted(out: &Path, relative: &str) -> String {
    std::fs::read_to_string(out.join(relative)).unwrap()
}

#[test]
fn manifest_maps_text_types_per_target() {
    let dir = temp_dir("manifest");
    let entry = dir.join("boundary.lt");
    std::fs::write(&entry, SOURCE).unwrap();

    let canonical = manifest(&entry, None);
    let items = canonical["packages"][0]["items"].as_array().unwrap();
    let holder = items
        .iter()
        .find(|item| {
            item["name"]
                .as_str()
                .is_some_and(|name| name == "Holder" || name.ends_with("_Holder"))
        })
        .unwrap();
    let fields: Vec<&str> = holder["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| field["type"].as_str().unwrap())
        .collect();
    assert_eq!(fields, vec!["Ascii", "Utf8", "Utf16", "Utf32", "Bytes"]);

    let expectations = [
        (
            "ts",
            ["string", "string", "string", "string", "lt.Bytes"],
            "echoUtf8",
            "convUtf8Utf16",
            "lt.Opt<string>",
        ),
        (
            "py",
            ["str", "str", "_lt.Utf16", "str", "bytes"],
            "echo_utf8",
            "conv_utf8_utf16",
            "_lt.Opt[_lt.Utf16]",
        ),
        (
            "go",
            ["lt.Ascii", "lt.Utf8", "lt.Utf16", "lt.Utf32", "[]byte"],
            "EchoUtf8",
            "ConvUtf8Utf16",
            "lt.Variant",
        ),
        (
            "c",
            ["lt_ascii", "lt_utf8", "lt_utf16", "lt_utf32", "lt_bytes"],
            "text__boundary_echo__utf8",
            "text__boundary_conv__utf8__utf16",
            "Lt_o_utf16",
        ),
        (
            "rs",
            [
                "crate::lt::Ascii",
                "crate::lt::Utf8",
                "crate::lt::Utf16",
                "crate::lt::Utf32",
                "crate::lt::Bytes",
            ],
            "echo_utf8",
            "conv_utf8_utf16",
            "Option<crate::lt::Utf16>",
        ),
    ];
    for (target, field_tys, echo_name, conv_name, conv_ret) in expectations {
        let value = manifest(&entry, Some(target));
        let items = value["packages"][0]["items"].as_array().unwrap();
        let holder = items
            .iter()
            .find(|item| {
                item["name"]
                    .as_str()
                    .is_some_and(|name| name == "Holder" || name.ends_with("_Holder"))
            })
            .unwrap();
        let got: Vec<&str> = holder["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| field["type"].as_str().unwrap())
            .collect();
        assert_eq!(got, field_tys, "{target}");
        let echo = items.iter().find(|item| item["name"] == echo_name).unwrap();
        assert_eq!(echo["params"][0]["type"], field_tys[1], "{target}");
        assert_eq!(echo["ret"], field_tys[1], "{target}");
        let conv = items.iter().find(|item| item["name"] == conv_name).unwrap();
        assert_eq!(conv["ret"], conv_ret, "{target}");
    }
}

#[test]
fn emitters_validate_text_boundaries_and_c_helpers_run() {
    let dir = temp_dir("emit");
    let entry = dir.join("boundary.lt");
    std::fs::write(&entry, SOURCE).unwrap();

    let out = dir.join("out");

    build("ts", &entry, &out);
    let ts = emitted(&out, "ts/src/text_boundary.ts");
    assert!(
        ts.contains("a = lt.boundaryText(\"ascii\", a, \"convert\");"),
        "{ts}"
    );
    assert!(
        ts.contains("u = lt.boundaryText(\"utf8\", u, \"convert\");"),
        "{ts}"
    );
    assert!(
        ts.contains("u = lt.boundaryText(\"utf16\", u, \"convert\");"),
        "{ts}"
    );
    assert!(
        ts.contains("p = lt.boundaryText(\"utf32\", p, \"convert\");"),
        "{ts}"
    );
    assert!(
        ts.contains("export function echoUtf16(u: string): string"),
        "{ts}"
    );
    assert!(out.join("ts/_lingua_rt/utf8.ts").is_file());

    build("py", &entry, &out);
    let py = emitted(&out, "py/gen/text_boundary.py");
    assert!(
        py.contains("a = _lt.boundary_text(\"ascii\", a, \"convert\")"),
        "{py}"
    );
    assert!(
        py.contains("u = _lt.boundary_text(\"utf8\", u, \"convert\")"),
        "{py}"
    );
    assert!(
        py.contains("def echo_utf16(u: _lt.Utf16) -> _lt.Utf16:"),
        "{py}"
    );
    assert!(out.join("py/lt_runtime/utf8.py").is_file());

    build("go", &entry, &out);
    let go = emitted(&out, "go/gen/text_boundary/text_boundary.go");
    assert!(go.contains("func EchoAscii(a lt.Ascii) lt.Ascii"), "{go}");
    assert!(go.contains("lt.Boundary(a, \"convert\")"), "{go}");
    assert!(go.contains("func EchoUtf16(u lt.Utf16) lt.Utf16"), "{go}");
    assert!(go.contains("lt.Boundary(u, \"convert\")"), "{go}");
    assert!(go.contains("func EchoUtf32(p lt.Utf32) lt.Utf32"), "{go}");
    assert!(out.join("go/lt/utf8.go").is_file());

    build("rs", &entry, &out);
    let rs = emitted(&out, "rs/src/lib.rs");
    assert!(rs.contains("pub struct Ascii(pub String);"), "{rs}");
    assert!(rs.contains("pub struct Utf16(pub Vec<u16>);"), "{rs}");
    assert!(
        rs.contains("pub fn echo_utf16(u: crate::lt::Utf16) -> crate::lt::Utf16"),
        "{rs}"
    );
    assert!(rs.contains("crate::lt::LtBoundary::lt_boundary(u)"), "{rs}");

    build("c", &entry, &out);
    let header = emitted(&out, "c/lt_api.h");
    assert!(header.contains("lt_ascii a;"), "{header}");
    assert!(header.contains("lt_utf16 c;"), "{header}");
    assert!(header.contains("lt_utf32 d;"), "{header}");
    assert!(
        header.contains("lt_utf8 text__boundary_echo__utf8(lt_utf8 l_u);"),
        "{header}"
    );
    let gen = emitted(&out, "c/lt_gen.c");
    assert!(gen.contains("l_a = lt_ascii_boundary(l_a);"), "{gen}");
    assert!(gen.contains("l_u = lt_utf8_boundary(l_u);"), "{gen}");
    assert!(gen.contains("l_p = lt_utf32_boundary(l_p);"), "{gen}");
    let utf8_header = emitted(&out, "c/lt_utf8.h");
    assert!(
        utf8_header.contains("utf8_to_cstr(lt_utf8 value);"),
        "{utf8_header}"
    );
    assert!(
        utf8_header.contains("lt_utf8 utf8_from_cstr(const char *value);"),
        "{utf8_header}"
    );

    let c_dir = out.join("c");
    let consumer = dir.join("consumer.c");
    std::fs::write(
        &consumer,
        r#"#include "lt_api.h"
#include <assert.h>
#include <string.h>
int main(void) {
    lt_utf8 u = utf8_from_cstr("ok");
    assert(u.len == 2 && strcmp(utf8_to_cstr(u), "ok") == 0);
    lt_utf8 nul = lt_utf8_lit("a\0b", 3);
    lt_utf8 echoed = text__boundary_echo__utf8(nul);
    assert(echoed.len == 3 && echoed.data[1] == 0);
    const uint8_t bad_utf8[1] = { 0xff };
    lt_utf8 fixed = text__boundary_echo__utf8((lt_utf8){ bad_utf8, 1 });
    assert(fixed.len == 3 && fixed.data[0] == 0xef && fixed.data[1] == 0xbf && fixed.data[2] == 0xbd);
    uint16_t units[1] = { 0xD800 };
    text__boundary_echo__utf16((lt_utf16){ units, 1 });
    lt_utf32 pts = { (const uint32_t[]){ 0xD800 }, 1 };
    lt_utf32 pfixed = text__boundary_echo__utf32(pts);
    assert(pfixed.len == 1 && pfixed.data[0] == 0xFFFD);
    const uint8_t bad_ascii[2] = { 0x80, 'A' };
    lt_ascii mapped = text__boundary_echo__ascii((lt_ascii){ bad_ascii, 2 });
    assert(mapped.len == 2 && mapped.data[0] == '?' && mapped.data[1] == 'A');
    return 0;
}
"#,
    )
    .unwrap();
    let mut sources: Vec<PathBuf> = std::fs::read_dir(&c_dir)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            (path.extension().and_then(|ext| ext.to_str()) == Some("c")).then_some(path)
        })
        .collect();
    sources.sort();
    let binary = dir.join("consumer");
    let mut command = Command::new("cc");
    command.args(["-std=c11", "-O2", "-Wall", "-Wextra", "-Werror", "-I"]);
    command.arg(&c_dir);
    for source in &sources {
        command.arg(source);
    }
    let status = command
        .arg(&consumer)
        .args(["-lm", "-o"])
        .arg(&binary)
        .status()
        .unwrap();
    assert!(status.success(), "C boundary consumer compile failed");
    assert!(Command::new(&binary).status().unwrap().success());
}

fn rewrite_ts_runtime_imports(source: &str) -> String {
    let mut rewritten = String::with_capacity(source.len() + 32);
    let mut rest = source;
    while let Some(pos) = rest.find("from \"./") {
        let after = &rest[pos + "from \"./".len()..];
        let Some(quote) = after.find('"') else {
            break;
        };
        let module = &after[..quote];
        let with_ext = if module.ends_with(".ts") {
            module.to_string()
        } else {
            format!("{module}.ts")
        };
        rewritten.push_str(&rest[..pos]);
        rewritten.push_str("from \"./");
        rewritten.push_str(&with_ext);
        rewritten.push('"');
        rest = &after[quote + 1..];
    }
    rewritten.push_str(rest);
    rewritten
}

fn output_text(output: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn run_emitted_failing_test(
    dir: &Path,
    entry: &Path,
    package: &str,
    test_fn: &str,
    target: &str,
    expected: &[&str],
) {
    let output = match target {
        "c" | "go" | "rs" => {
            let out = dir.join(format!("out-{target}-{package}"));
            Command::new(bin())
                .args(["test", "-t", target, "--run"])
                .arg(entry)
                .arg("--out")
                .arg(&out)
                .output()
                .unwrap()
        }
        "py" => {
            let out = dir.join(format!("out-py-{package}"));
            let status = Command::new(bin())
                .args(["test", "-t", "py"])
                .arg(entry)
                .arg("--out")
                .arg(&out)
                .status()
                .unwrap();
            assert!(status.success(), "py emit failed");
            let script = format!(
                "import sys; sys.path.insert(0, {:?}); from tests.test_{package} import test_{test_fn}; test_{test_fn}()",
                out.join("py").to_string_lossy()
            );
            Command::new("python3")
                .args(["-c", &script])
                .output()
                .unwrap()
        }
        "ts" => {
            let out = dir.join(format!("out-ts-{package}"));
            let status = Command::new(bin())
                .args(["test", "-t", "ts"])
                .arg(entry)
                .arg("--out")
                .arg(&out)
                .status()
                .unwrap();
            assert!(status.success(), "ts emit failed");
            let run_dir = dir.join(format!("ts-run-{package}"));
            let runtime_dst = run_dir.join("_lingua_rt");
            let tests_dst = run_dir.join("tests");
            std::fs::create_dir_all(&runtime_dst).unwrap();
            std::fs::create_dir_all(&tests_dst).unwrap();
            let emitted = out.join("ts");
            for item in std::fs::read_dir(emitted.join("_lingua_rt")).unwrap() {
                let path = item.unwrap().path();
                if path.extension().and_then(|ext| ext.to_str()) == Some("ts") {
                    let source = std::fs::read_to_string(&path).unwrap();
                    std::fs::write(
                        runtime_dst.join(path.file_name().unwrap()),
                        rewrite_ts_runtime_imports(&source),
                    )
                    .unwrap();
                }
            }
            for item in std::fs::read_dir(emitted.join("tests")).unwrap() {
                let path = item.unwrap().path();
                if path.extension().and_then(|ext| ext.to_str()) == Some("ts") {
                    let source = std::fs::read_to_string(&path).unwrap();
                    let source =
                        source.replace("from \"../_lingua_rt\"", "from \"../_lingua_rt/index.ts\"");
                    std::fs::write(tests_dst.join(path.file_name().unwrap()), source).unwrap();
                }
            }
            let vitest = run_dir.join("node_modules").join("vitest");
            std::fs::create_dir_all(&vitest).unwrap();
            std::fs::write(
                vitest.join("package.json"),
                r#"{"name":"vitest","type":"module","main":"index.js"}"#,
            )
            .unwrap();
            std::fs::write(
                vitest.join("index.js"),
                "export function describe(name, fn) { fn(); }\nexport function it(name, fn) { fn(); }\n",
            )
            .unwrap();
            Command::new("node")
                .args([
                    "--experimental-strip-types",
                    &format!("tests/{package}.test.ts"),
                ])
                .current_dir(&run_dir)
                .output()
                .unwrap()
        }
        other => panic!("unsupported target {other}"),
    };
    let text = output_text(&output);
    assert!(
        !output.status.success(),
        "{target}: expected failing test, got success:\n{text}"
    );
    for needle in expected {
        assert!(
            text.contains(needle),
            "{target}: expected {needle:?} in output:\n{text}"
        );
    }
}

#[test]
fn utf8_repeat_length_overflow_is_consistent_across_targets() {
    let dir = temp_dir("repeat-overflow");
    let entry = dir.join("repeat_overflow.lt");
    std::fs::write(
        &entry,
        r#"repeat_overflow :: package {
  expect, utf8 :: use "std"

  overflow :: test {
    expect.eq(utf8.repeat("ab", 18446744073709551615), "")
  }
}
"#,
    )
    .unwrap();
    for target in ["c", "go", "rs", "py", "ts"] {
        run_emitted_failing_test(
            &dir,
            &entry,
            "repeat_overflow",
            "overflow",
            target,
            &["utf8.repeat length overflow"],
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn find_in_dir(dir: &Path, needle: &str) -> usize {
    let mut count = 0;
    fn walk(dir: &Path, needle: &str, count: &mut usize) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, needle, count);
            } else if let Ok(text) = std::fs::read_to_string(&path) {
                *count += text.matches(needle).count();
            }
        }
    }
    walk(dir, needle, &mut count);
    count
}

#[test]
fn expect_contains_evaluates_needle_once_across_targets() {
    let dir = temp_dir("expect-contains-once");
    let entry = dir.join("expect_contains_once.lt");
    std::fs::write(
        &entry,
        r#"expect_contains_once :: package {
  expect :: use "std"

  needle_once :: test {
    expect.contains([1, 2, 3], 2)
    expect.contains("hello", "needle-sentinel-once")
  }
}
"#,
    )
    .unwrap();
    for target in ["c", "go", "rs", "py", "ts"] {
        let out = dir.join(format!("out-{target}"));
        let status = Command::new(bin())
            .args(["test", "-t", target])
            .arg(&entry)
            .arg("--out")
            .arg(&out)
            .status()
            .unwrap();
        assert!(status.success(), "{target}: emit failed");
        let count = find_in_dir(&out, "needle-sentinel-once");
        assert_eq!(
            count, 1,
            "{target}: needle expression must be evaluated once in emitted code"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn python_parse_int_handles_long_digit_strings() {
    let dir = temp_dir("parse-int-long-py");
    let entry = dir.join("parse_long.lt");
    let long_digits = "9".repeat(5000);
    let leading_zero_digits = format!("{}1", "0".repeat(5000));
    let source = r#"parse_long_py :: package {
  expect, utf8 :: use "std"

  long_cases :: test {
    expect.eq(utf8.parse_int("__LONG_DIGITS__"), None)
    expect.eq(utf8.parse_int("__ZERO_DIGITS__"), Some(1))
  }
}
"#
    .replace("__LONG_DIGITS__", &long_digits)
    .replace("__ZERO_DIGITS__", &leading_zero_digits);
    std::fs::write(&entry, source).unwrap();
    let out = dir.join("out-py");
    let emit = Command::new(bin())
        .args(["test", "-t", "py"])
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "py emit failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&emit.stdout),
        String::from_utf8_lossy(&emit.stderr)
    );
    let script = format!(
        "import sys; sys.path.insert(0, {:?}); from tests.test_parse_long_py import test_long_cases; test_long_cases()",
        out.join("py").to_string_lossy()
    );
    let output = Command::new("python3")
        .args(["-c", &script])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "py parse_int long digits failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn expect_contains_failure_names_missing_value_across_targets() {
    let dir = temp_dir("expect-contains-failure");
    let entry = dir.join("expect_contains_fail.lt");
    std::fs::write(
        &entry,
        r#"expect_contains_fail :: package {
  expect :: use "std"

  missing :: test {
    expect.contains("hello", "zzz")
  }
}
"#,
    )
    .unwrap();
    for target in ["c", "go", "rs", "py", "ts"] {
        run_emitted_failing_test(
            &dir,
            &entry,
            "expect_contains_fail",
            "missing",
            target,
            &["expected container to contain", "zzz"],
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
