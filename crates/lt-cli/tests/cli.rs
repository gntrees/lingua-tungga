use std::path::{Path, PathBuf};
use std::process::Command;

fn walk_paths(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn visit(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_dir() {
                visit(&path, out);
            } else {
                out.push(path);
            }
        }
    }
    visit(root, &mut out);
    out
}

fn snapshot_files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files: Vec<(PathBuf, Vec<u8>)> = walk_paths(root)
        .into_iter()
        .map(|path| {
            let relative = path.strip_prefix(root).unwrap().to_path_buf();
            (relative, std::fs::read(&path).unwrap())
        })
        .collect();
    files.sort_by(|left, right| left.0.cmp(&right.0));
    files
}

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-cli-{tag}-{}-{}",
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

#[test]
fn fmt_rewrites_file_in_place() {
    let dir = temp_dir("fmt");
    let file = dir.join("a.lt");
    std::fs::write(&file, "a :: package{A :: struct{name:Utf8}}\n").unwrap();

    let status = Command::new(bin()).arg("fmt").arg(&file).status().unwrap();
    assert!(status.success());

    let formatted = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        formatted,
        "a :: package {\n  A :: struct {\n    name: Utf8\n  }\n}\n"
    );

    // Idempotent: a second run leaves the file untouched.
    let status = Command::new(bin())
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn fmt_check_reports_unformatted_file_without_touching_it() {
    let dir = temp_dir("check");
    let file = dir.join("a.lt");
    let original = "a :: package{A :: struct{name:Utf8}}\n";
    std::fs::write(&file, original).unwrap();

    let output = Command::new(bin())
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
}

#[test]
fn fmt_preserves_comments() {
    let dir = temp_dir("comments");
    let file = dir.join("a.lt");
    let original = "// keep me\na :: package{A :: struct{name:Utf8}}\n";
    std::fs::write(&file, original).unwrap();

    let output = Command::new(bin()).arg("fmt").arg(&file).output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    let formatted = std::fs::read_to_string(&file).unwrap();
    assert!(formatted.starts_with("// keep me\n"), "{formatted}");
    assert!(formatted.contains("a :: package {"), "{formatted}");

    // Idempotent with comments.
    let output = Command::new(bin())
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn fmt_rejects_inline_comments() {
    let dir = temp_dir("inline-comment");
    let file = dir.join("a.lt");
    let original = "a :: package { A :: struct { x: I64 } } // trailing\n";
    std::fs::write(&file, original).unwrap();

    let output = Command::new(bin()).arg("fmt").arg(&file).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("inline comments are not allowed"),
        "{stderr}"
    );
}

#[test]
fn check_rejects_inline_comments_and_accepts_standalone_comments() {
    let dir = temp_dir("inline-check");
    for (name, source) in [
        (
            "line.lt",
            "a :: package {\n  A :: struct { x: I64 } // trailing\n}\n",
        ),
        (
            "block.lt",
            "a :: package {\n  A :: struct { x: I64 /* inline */ }\n}\n",
        ),
    ] {
        let file = dir.join(name);
        std::fs::write(&file, source).unwrap();
        let output = Command::new(bin())
            .arg("check")
            .arg(&file)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{name} should fail");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("inline comments are not allowed"),
            "{name}: {stderr}"
        );
    }

    let import_comment = dir.join("import_comment.lt");
    std::fs::write(
        &import_comment,
        "a :: package {\n  list, // src\n  map :: use\n}\n",
    )
    .unwrap();
    let output = Command::new(bin())
        .arg("check")
        .arg(&import_comment)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("inline comments are not allowed"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("inside an import declaration"),
        "duplicate diagnostic: {stderr}"
    );

    let standalone = dir.join("standalone.lt");
    std::fs::write(
        &standalone,
        "// note\na :: package {\n  A :: struct { x: I64 }\n}\n",
    )
    .unwrap();
    let output = Command::new(bin())
        .arg("check")
        .arg(&standalone)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn check_accepts_multiline_postfix_continuations() {
    let dir = temp_dir("multiline-postfix");
    let file = dir.join("postfix.lt");
    std::fs::write(
        &file,
        "a :: package {\n  list { List } :: use \"std\"\n  f :: (xs: List<I64>, maybe: Option<I64>) -> Option<I64> {\n    n :: xs\n      .len()\n    m := maybe\n      ?\n    Some(if n == 0 { 0 } else { m })\n  }\n}\n",
    )
    .unwrap();
    let output = Command::new(bin())
        .arg("check")
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn check_rejects_newline_before_binding_or_assignment_value() {
    let dir = temp_dir("newline-rhs");
    let cases = [
        (
            "local_immutable.lt",
            "a :: package {\n  f :: () -> I64 {\n    x ::\n      1\n    x\n  }\n}\n",
        ),
        (
            "local_mutable.lt",
            "a :: package {\n  f :: () -> I64 {\n    x :=\n      1\n    x\n  }\n}\n",
        ),
        (
            "destructure.lt",
            "a :: package {\n  P :: struct { x: I64 }\n  f :: (p: P) -> I64 {\n    P { x } ::\n      p\n    x\n  }\n}\n",
        ),
        (
            "destructure_mutable.lt",
            "a :: package {\n  P :: struct { x: I64 }\n  f :: (p: P) -> I64 {\n    P { x } :=\n      p\n    x\n  }\n}\n",
        ),
        (
            "comment_before_value.lt",
            "a :: package {\n  VALUE :: // note\n    1\n}\n",
        ),
        (
            "local_typed.lt",
            "a :: package {\n  f :: () -> I64 {\n    x: I64 ::\n      1\n    x\n  }\n}\n",
        ),
        (
            "package_binding.lt",
            "a :: package {\n  VALUE ::\n    1\n}\n",
        ),
        (
            "package_typed.lt",
            "a :: package {\n  VALUE: I64 ::\n    1\n}\n",
        ),
        (
            "assign.lt",
            "a :: package {\n  f :: () -> I64 {\n    x := 1\n    x =\n      2\n    x\n  }\n}\n",
        ),
    ];
    for (name, source) in cases {
        let file = dir.join(name);
        std::fs::write(&file, source).unwrap();
        let output = Command::new(bin())
            .arg("check")
            .arg(&file)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{name} should fail");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("same line"), "{name}: {stderr}");
    }
}

#[test]
fn check_accepts_grouped_function_type_suffixes_in_api() {
    let dir = temp_dir("fnptr-suffix");
    let file = dir.join("callbacks.lt");
    std::fs::write(
        &file,
        "a :: package {\n  Callbacks :: api struct {\n    direct: (I64) -> I64\n    many: ((I64) -> I64)[2]\n    maybe: ((I64) -> I64)?\n  }\n}\n",
    )
    .unwrap();
    let output = Command::new(bin())
        .arg("check")
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn check_rejects_function_type_suffixes_outside_api() {
    let dir = temp_dir("fnptr-suffix-non-api");
    let cases = [
        (
            "optional.lt",
            "a :: package {\n  f :: (x: ((I64) -> I64)?) -> I64 { 0 }\n}\n",
            "cannot be optional",
        ),
        (
            "array.lt",
            "a :: package {\n  f :: (xs: ((I64) -> I64)[2]) -> I64 { 0 }\n}\n",
            "cannot be an array",
        ),
        (
            "nested_grouped.lt",
            "a :: package {\n  Callbacks :: api struct {\n    weird: (((I64) -> I64)?)[2]\n  }\n}\n",
            "already-suffixed",
        ),
    ];
    for (name, source, expected) in cases {
        let file = dir.join(name);
        std::fs::write(&file, source).unwrap();
        let output = Command::new(bin())
            .arg("check")
            .arg(&file)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{name} should fail");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(expected), "{name}: {stderr}");
    }
}

#[test]
fn fmt_preserves_grouped_function_type_suffixes() {
    let dir = temp_dir("fnptr-suffix-fmt");
    let file = dir.join("callbacks.lt");
    std::fs::write(
        &file,
        "a :: package {\n  Callbacks :: api struct {\n    many: ((I64)->I64)[2]\n    maybe: ((I64)->I64)?\n  }\n}\n",
    )
    .unwrap();
    let output = Command::new(bin()).arg("fmt").arg(&file).output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let formatted = std::fs::read_to_string(&file).unwrap();
    let expected = "a :: package {\n  Callbacks :: api struct {\n    many: ((I64) -> I64)[2]\n    maybe: ((I64) -> I64)?\n  }\n}\n";
    assert_eq!(formatted, expected);
    let second = Command::new(bin())
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(second.status.code(), Some(0));
}

#[test]
fn check_reports_diagnostics() {
    let dir = temp_dir("broken");
    let file = dir.join("bad.lt");
    std::fs::write(&file, "a :: package {\n  A :: struct { name Utf8 }\n}\n").unwrap();

    let output = Command::new(bin())
        .arg("check")
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("bad.lt"), "{stderr}");
    assert!(stderr.contains("error:"), "{stderr}");
}

#[test]
fn check_walks_directories_recursively() {
    let dir = temp_dir("walk");
    let nested = dir.join("src/models");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(
        dir.join("root.lt"),
        "root :: package {\n  A :: struct { x: I64 }\n}\n",
    )
    .unwrap();
    std::fs::write(
        nested.join("user.lt"),
        "user :: package {\n  User :: struct { name: Utf8 }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin()).arg("check").arg(&dir).output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.lines().count(), 2, "{stdout}");
}

#[test]
fn ast_dumps_without_error() {
    let dir = temp_dir("ast");
    let file = dir.join("a.lt");
    std::fs::write(&file, "a :: package {\n  A :: struct { x: I64 }\n}\n").unwrap();

    let output = Command::new(bin()).arg("ast").arg(&file).output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("PackageDecl"), "{stdout}");
    assert!(stdout.contains("StructDecl"), "{stdout}");
}

#[test]
fn examples_typecheck() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let output = Command::new(bin())
        .arg("check")
        .arg(&root)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn build_emits_a_typescript_package() {
    let dir = temp_dir("build");
    let entry = dir.join("user.lt");
    std::fs::write(
        &entry,
        "user :: package {\n  User :: struct {\n    name: Utf8\n  }\n\n  greet :: (u: User) -> Utf8 {\n    `hi ${u.name}`\n  }\n\n  expose { User, greet }\n}\n",
    )
    .unwrap();

    let out = dir.join("out");
    let output = Command::new(bin())
        .arg("build")
        .arg("-t")
        .arg("ts")
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let file = out.join("ts/src/user.ts");
    let contents = std::fs::read_to_string(&file).unwrap();
    assert!(
        contents.contains("export class _lt_user_User"),
        "{contents}"
    );
    assert!(contents.contains("import * as lt from \"../_lingua_rt/index\";"));
    assert!(out.join("ts/_lingua_rt/core.ts").is_file());
    assert!(out.join("ts/package.json").is_file());
    assert!(out.join("ts/tsconfig.json").is_file());

    // Rebuilding produces byte-identical output.
    let first = contents;
    let output = Command::new(bin())
        .arg("build")
        .arg("-t")
        .arg("ts")
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let second = std::fs::read_to_string(file).unwrap();
    assert_eq!(first, second);
}

#[test]
fn build_refuses_type_errors() {
    let dir = temp_dir("build-bad");
    let entry = dir.join("bad.lt");
    std::fs::write(
        &entry,
        "bad :: package {\n  A :: struct { x: Missing }\n\n  expose { A }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .arg("build")
        .arg("-t")
        .arg("ts")
        .arg(&entry)
        .arg("--out")
        .arg(dir.join("out"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown type"), "{stderr}");
    assert!(!dir.join("out/ts/src/bad.ts").exists());
}

#[test]
fn ir_command_dumps_lowering() {
    let dir = temp_dir("ir");
    let entry = dir.join("a.lt");
    std::fs::write(&entry, "a :: package {\n  A :: struct { x: I64 }\n}\n").unwrap();

    let output = Command::new(bin()).arg("ir").arg(&entry).output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("IrProgram"), "{stdout}");
    assert!(stdout.contains("IrStruct"), "{stdout}");
}

#[test]
fn test_command_emits_vitest_files() {
    let dir = temp_dir("test-emit");
    let entry = dir.join("suite.lt");
    std::fs::write(
        &entry,
        r#"suite :: package {
  expect :: use "std"

add :: (a: I64, b: I64) -> Result<I64, NumError> { a + b }

adds :: test {
  expect.eq(add(1, 2), 3)
}

  expose { add }
}
"#,
    )
    .unwrap();

    let out = dir.join("out");
    let output = Command::new(bin())
        .arg("test")
        .arg("-t")
        .arg("ts")
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let test_file = out.join("ts/tests/suite.test.ts");
    let contents = std::fs::read_to_string(&test_file).unwrap();
    assert!(
        contents.contains("import { describe, it } from \"vitest\";"),
        "{contents}"
    );
    assert!(contents.contains("it(\"adds\""), "{contents}");

    let package = std::fs::read_to_string(out.join("ts/package.json")).unwrap();
    assert!(package.contains("\"vitest\""), "{package}");
    assert!(out.join("ts/src/suite.ts").is_file());
}

#[test]
fn build_does_not_emit_tests() {
    let dir = temp_dir("build-no-tests");
    let entry = dir.join("suite.lt");
    std::fs::write(
        &entry,
        "suite :: package {\n  expect :: use \"std\"\n  A :: struct { x: I64 }\n\n  ok :: test {\n    expect.eq(1, 1)\n  }\n\n  expose { A }\n}\n",
    )
    .unwrap();

    let out = dir.join("out");
    let output = Command::new(bin())
        .arg("build")
        .arg("-t")
        .arg("ts")
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(!out.join("ts/tests/suite.test.ts").exists());
}

#[test]
fn build_does_not_emit_tests_for_c_and_rust() {
    let dir = temp_dir("build-no-tests-native");
    let entry = dir.join("suite.lt");
    std::fs::write(
        &entry,
        "suite :: package {\n  expect :: use \"std\"\n  one :: () -> I64 { 1 }\n\n  ok :: test {\n    expect.eq(1, 1)\n  }\n\n  expose { one }\n}\n",
    )
    .unwrap();

    let out = dir.join("out");
    for target in ["c", "rs"] {
        let output = Command::new(bin())
            .arg("build")
            .arg("-t")
            .arg(target)
            .arg(&entry)
            .arg("--out")
            .arg(&out)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    assert!(!out.join("c/tests.c").exists());
    let c = std::fs::read_to_string(out.join("c/lt_gen.c")).unwrap();
    assert!(
        !c.contains("lt_expect"),
        "C build emitted a test body:\n{c}"
    );
    let rust = std::fs::read_to_string(out.join("rs/src/lib.rs")).unwrap();
    assert!(
        !rust.contains("mod tests"),
        "Rust build emitted tests:\n{rust}"
    );
}

#[test]
fn test_command_emits_c_and_rust_tests() {
    let dir = temp_dir("test-native");
    let entry = dir.join("suite.lt");
    std::fs::write(
        &entry,
        "suite :: package {\n  expect :: use \"std\"\n  one :: () -> I64 { 1 }\n\n  ok :: test {\n    expect.eq(1, 1)\n  }\n\n  expose { one }\n}\n",
    )
    .unwrap();

    let out = dir.join("out");
    for target in ["c", "rs"] {
        let output = Command::new(bin())
            .arg("test")
            .arg("-t")
            .arg(target)
            .arg(&entry)
            .arg("--out")
            .arg(&out)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    assert!(out.join("c/tests.c").is_file());
    let c = std::fs::read_to_string(out.join("c/lt_gen.c")).unwrap();
    assert!(c.contains("lt_expect_eq_i64"), "missing C test body:\n{c}");
    let rust = std::fs::read_to_string(out.join("rs/src/lib.rs")).unwrap();
    assert!(
        rust.contains("mod tests"),
        "missing Rust test module:\n{rust}"
    );
    assert!(rust.contains("#[test]"), "missing Rust test:\n{rust}");
}

#[test]
fn build_python_package() {
    let dir = temp_dir("build-py");
    let entry = dir.join("user.lt");
    std::fs::write(
        &entry,
        "user :: package {\n  User :: struct {\n    name: Utf8\n  }\n\n  greet :: (u: User) -> Utf8 {\n    `hi ${u.name}`\n  }\n\n  expose { User, greet }\n}\n",
    )
    .unwrap();

    let out = dir.join("out");
    let output = Command::new(bin())
        .arg("build")
        .arg("-t")
        .arg("py")
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    assert!(out.join("py/lt_runtime/__init__.py").is_file());
    assert!(out.join("py/gen/__init__.py").is_file());
    let module = std::fs::read_to_string(out.join("py/gen/user.py")).unwrap();
    assert!(module.contains("class _lt_user_User:"), "{module}");
    assert!(module.contains("import lt_runtime as _lt"), "{module}");
    assert!(!out.join("py/tests/test_user.py").exists());
}

#[test]
fn test_command_emits_pytest_files_for_python() {
    let dir = temp_dir("test-emit-py");
    let entry = dir.join("suite.lt");
    std::fs::write(
        &entry,
        "suite :: package {\n  expect :: use \"std\"\n  add :: (a: I64, b: I64) -> Result<I64, NumError> { a + b }\n\n  adds :: test {\n    expect.eq(add(1, 2), 3)\n  }\n\n  expose { add }\n}\n",
    )
    .unwrap();

    let out = dir.join("out");
    let output = Command::new(bin())
        .arg("test")
        .arg("-t")
        .arg("py")
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));

    let tests = std::fs::read_to_string(out.join("py/tests/test_suite.py")).unwrap();
    assert!(tests.contains("def test_adds() -> None:"), "{tests}");
    assert!(tests.contains("import gen.suite as m0"), "{tests}");
}

#[test]
fn build_go_package() {
    let dir = temp_dir("build-go");
    let entry = dir.join("user.lt");
    std::fs::write(
        &entry,
        "user :: package {\n  User :: struct {\n    name: Utf8\n  }\n\n  greet :: (u: User) -> Utf8 {\n    `hi ${u.name}`\n  }\n\n  expose { User, greet }\n}\n",
    )
    .unwrap();

    let out = dir.join("out");
    let output = Command::new(bin())
        .arg("build")
        .arg("-t")
        .arg("go")
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    assert!(out.join("go/go.mod").is_file());
    assert!(out.join("go/lt/core.go").is_file());
    let module = std::fs::read_to_string(out.join("go/gen/user/user.go")).unwrap();
    assert!(module.contains("package user"), "{module}");
    assert!(
        module.contains("func NewLt_UserUser(name lt.Utf8) Lt_UserUser"),
        "{module}"
    );
    assert!(module.contains("lt \"linguatungga/lt\""), "{module}");
    assert!(!out.join("go/gen/user/user_test.go").exists());
}

#[test]
fn test_command_emits_go_test_files() {
    let dir = temp_dir("test-emit-go");
    let entry = dir.join("suite.lt");
    std::fs::write(
        &entry,
        "suite :: package {\n  expect :: use \"std\"\n  add :: (a: I64, b: I64) -> Result<I64, NumError> { a + b }\n\n  adds :: test {\n    expect.eq(add(1, 2), 3)\n  }\n\n  expose { add }\n}\n",
    )
    .unwrap();

    let out = dir.join("out");
    let output = Command::new(bin())
        .arg("test")
        .arg("-t")
        .arg("go")
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));

    let tests = std::fs::read_to_string(out.join("go/gen/suite/suite_test.go")).unwrap();
    assert!(tests.contains("package suite"), "{tests}");
    assert!(tests.contains("func TestAdds(t *testing.T)"), "{tests}");
}

#[test]
fn local_projects_do_not_get_a_lockfile() {
    let dir = temp_dir("no-lock");
    let entry = dir.join("a.lt");
    std::fs::write(&entry, "a :: package {\n  A :: struct { x: I64 }\n}\n").unwrap();

    let output = Command::new(bin())
        .arg("build")
        .arg("-t")
        .arg("ts")
        .arg(&entry)
        .arg("--out")
        .arg(dir.join("out"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(
        !dir.join("lt.lock").exists(),
        "no remote imports means no lockfile"
    );
}

#[test]
fn vendor_without_remotes_is_a_noop() {
    let dir = temp_dir("vendor-empty");
    let entry = dir.join("a.lt");
    std::fs::write(&entry, "a :: package {\n  A :: struct { x: I64 }\n}\n").unwrap();

    let output = Command::new(bin())
        .arg("vendor")
        .arg(&entry)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("vendored 0 package(s)"), "{stdout}");
}

#[test]
fn migrate_removes_extension_and_moves_url_imports_to_the_manifest() {
    let dir = temp_dir("migrate");
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("util.lt"),
        "util :: package {\n  twice :: (x: I64) -> Result<I64, NumError> { x * 2 }\n\n  expose { twice }\n}\n",
    )
    .unwrap();
    std::fs::write(
        src.join("app.lt"),
        "import util { twice }\nimport post { Post } \"https://raw.githubusercontent.com/acme/blog/v1.2.0/src/post.lt\"\n\napp :: package {\n  run :: (x: I64) -> Result<I64, NumError> { twice(x) }\n  keep :: (p: Post) -> Post { p }\n\n  expose { keep, run }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["migrate", "--write", "src"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);

    let app = std::fs::read_to_string(src.join("app.lt")).unwrap();
    assert!(!app.trim_start().starts_with("import"), "{app}");
    assert!(app.contains("util { twice } :: use"), "{app}");
    assert!(app.contains("post { Post } :: use \"blog\""), "{app}");

    let manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(
        manifest.contains("blog = { git = \"https://github.com/acme/blog\""),
        "{manifest}"
    );
    assert!(manifest.contains("version = \"v1.2.0\""), "{manifest}");
}

#[test]
fn migrate_rejects_unrelated_syntax_errors_with_legacy_import() {
    let dir = temp_dir("migrate-syntax-error");
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let file = src.join("app.lt");
    let broken = "import util { twice }\n\napp :: package {\n  broken :: ( {\n}\n";
    std::fs::write(&file, broken).unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["migrate", "--write", "src"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot migrate a file with syntax errors"),
        "{stderr}"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
}

#[test]
fn migrate_rewrites_v3_dependency_path_imports() {
    let dir = temp_dir("migrate-dep-path");
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        dir.join("lt.toml"),
        "[dependencies]\nacme = { path = \"dep\" }\n",
    )
    .unwrap();
    std::fs::write(
        src.join("app.lt"),
        "import post { Post } \"acme/blog/post\"\n\napp :: package {\n  keep :: (p: Post) -> Post { p }\n\n  expose { keep }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["migrate", "--write", "src"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);

    let app = std::fs::read_to_string(src.join("app.lt")).unwrap();
    assert!(app.contains("post { Post } :: use \"acme\""), "{app}");
    assert!(!app.contains("acme/blog/post"), "{app}");
}

#[test]
fn build_is_read_only_and_update_writes_the_lock() {
    let dir = temp_dir("readonly");
    let app = dir.join("app");
    let util = dir.join("util");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(&util).unwrap();
    std::fs::write(util.join("lt.toml"), "[dependencies]\n").unwrap();
    std::fs::write(
        util.join("util.lt"),
        "util :: package {\n  twice :: (x: I64) -> Result<I64, NumError> { x * 2 }\n\n  expose { twice }\n}\n",
    )
    .unwrap();
    std::fs::write(
        app.join("lt.toml"),
        "[dependencies]\nutil = { path = \"../util\" }\n",
    )
    .unwrap();
    std::fs::write(
        app.join("app.lt"),
        "app :: package {\n  util { twice } :: use \"util\"\n  run :: (x: I64) -> Result<I64, NumError> { twice(x) }\n\n  expose { run }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&app)
        .args(["build", "-t", "ts", "app.lt", "--out", "out"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);
    assert!(
        !app.join("lt.lock").exists(),
        "build must not write the lock"
    );

    let output = Command::new(bin())
        .current_dir(&app)
        .args(["update", "--all"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);
    let lock = std::fs::read_to_string(app.join("lt.lock")).unwrap();
    assert!(lock.contains("path+"), "{lock}");

    let output = Command::new(bin())
        .current_dir(&app)
        .args(["build", "-t", "ts", "app.lt", "--out", "out"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);
    assert_eq!(
        std::fs::read_to_string(app.join("lt.lock")).unwrap(),
        lock,
        "build must not rewrite the lock"
    );
}

#[test]
fn missing_git_lock_entry_is_an_error_until_update() {
    let dir = temp_dir("missing-lock");
    std::fs::write(
        dir.join("lt.toml"),
        "[dependencies]\nblog = { git = \"file:///tmp/lt-does-not-exist\", version = \"^1\" }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.lt"),
        "app :: package {\n  post :: use \"blog\"\n  f :: (p: post.Post) -> I64 { 1 }\n\n  expose { f }\n}\n",
    )
    .unwrap();
    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["build", "-t", "ts", "app.lt"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not locked"), "{stderr}");
    assert!(stderr.contains("lt update"), "{stderr}");
}

#[test]
fn update_repairs_an_unsupported_lock() {
    let dir = temp_dir("repair-lock");
    std::fs::write(dir.join("lt.toml"), "[dependencies]\n").unwrap();
    std::fs::write(
        dir.join("app.lt"),
        "app :: package {\n  f :: () -> I64 { 1 }\n\n  expose { f }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lt.lock"),
        "version = 99\nroot = []\npackage = []\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["update", "--all"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);
    let lock = std::fs::read_to_string(dir.join("lt.lock")).unwrap();
    assert!(lock.contains("version = 3"), "{lock}");
}

#[test]
fn update_key_is_not_mistaken_for_a_directory() {
    let dir = temp_dir("update-key-dir");
    let app = dir.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("lt.toml"), "[dependencies]\n").unwrap();
    std::fs::write(app.join("app.lt"), "app :: package {}\n").unwrap();
    std::fs::write(
        dir.join("lt.toml"),
        "[dependencies]\napp = { path = \"app\" }\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["update", "app"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);
    let lock = std::fs::read_to_string(dir.join("lt.lock")).unwrap();
    assert!(lock.contains("key = \"app\""), "{lock}");
}

#[test]
fn migrate_refuses_a_colliding_dependency_key() {
    let dir = temp_dir("migrate-collision");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("lt.toml"),
        "[dependencies]\nblog = { git = \"https://github.com/other/blog\", version = \"^1\" }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/app.lt"),
        "import post \"https://raw.githubusercontent.com/acme/blog/v9.9.9/src/post.lt\"\n\napp :: package {\n  f :: () -> I64 { 1 }\n\n  expose { f }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["migrate", "src"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("already used"), "{stderr}");
}

fn run_in(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(bin())
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

#[test]
fn init_creates_a_package_that_checks_and_builds() {
    let dir = temp_dir("init-package");
    let output = run_in(&dir, &["init", "--name", "demo"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    assert_eq!(
        std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
        "[dependencies]\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join(".gitignore")).unwrap(),
        "/out\n"
    );
    let source = std::fs::read_to_string(dir.join("src/demo.lt")).unwrap();
    assert!(source.contains("demo :: package {"), "{source}");
    assert!(
        source.contains(
            "greet :: (name: Utf8) -> Utf8 {\n    `Hello, ${name}!`\n  }\n\n  expose { greet }\n"
        ),
        "{source}"
    );

    for args in [
        &["check", "src"][..],
        &["fmt", "--check", "src/demo.lt"][..],
        &["build", "-t", "ts", "src/demo.lt"][..],
        &["build", "-t", "py", "src/demo.lt"][..],
        &["build", "-t", "go", "src/demo.lt"][..],
    ] {
        let output = run_in(&dir, args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn init_creates_the_directory_and_normalizes_the_name() {
    let parent = temp_dir("init-dir");
    let output = run_in(&parent, &["init", "my-project"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let project = parent.join("my-project");
    let source = std::fs::read_to_string(project.join("src/my_project.lt")).unwrap();
    assert!(source.contains("my_project :: package {"), "{source}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("my_project"), "{stdout}");

    let output = run_in(&parent, &["init", "a/b", "--name", "nested"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(parent.join("a/b/src/nested.lt").is_file());
}

#[test]
fn init_refuses_existing_files_unless_forced() {
    let dir = temp_dir("init-existing");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/demo.lt"), "keep me\n").unwrap();
    std::fs::write(dir.join("notes.txt"), "keep\n").unwrap();

    let output = run_in(&dir, &["init", "--name", "demo"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        std::fs::read_to_string(dir.join("src/demo.lt")).unwrap(),
        "keep me\n"
    );
    assert!(!dir.join("lt.toml").exists());

    let output = run_in(&dir, &["init", "--name", "demo", "--force"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(std::fs::read_to_string(dir.join("src/demo.lt"))
        .unwrap()
        .contains("demo :: package {"));
    assert_eq!(
        std::fs::read_to_string(dir.join("notes.txt")).unwrap(),
        "keep\n"
    );
}

#[test]
fn init_rejects_a_name_it_cannot_use() {
    let dir = temp_dir("init-invalid");
    let output = run_in(&dir, &["init", "--name", "Bad-Name"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(!dir.join("src").exists());
    assert!(!dir.join("lt.toml").exists());

    let parent = temp_dir("init-invalid-dir");
    let output = run_in(&parent, &["init", "123app"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(!parent.join("123app").exists());
}

#[test]
fn api_manifest_is_deterministic_and_contract_only() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entry = root.join("tests/surface/shop.lt");
    let golden = std::fs::read_to_string(root.join("tests/surface/api.json")).unwrap();

    let output = Command::new(bin()).arg("api").arg(&entry).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let first = String::from_utf8(output.stdout).unwrap();
    assert_eq!(first, golden, "api manifest drifted from the golden");

    let output = Command::new(bin()).arg("api").arg(&entry).output().unwrap();
    let second = String::from_utf8(output.stdout).unwrap();
    assert_eq!(first, second, "api manifest is not deterministic");

    let value: serde_json::Value = serde_json::from_str(&first).unwrap();
    let items = value["packages"][0]["items"].as_array().unwrap();
    let names: Vec<&str> = items
        .iter()
        .map(|item| item["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "Book",
            "Grid",
            "Handler",
            "Genre",
            "call_handler",
            "make_handler",
            "apply_twice",
            "parse",
            "first_cell",
            "label",
            "genre_rank",
        ]
    );
    assert!(
        !first.contains("internal_helper"),
        "export without api leaked"
    );
}

#[test]
fn api_without_export_keeps_a_stable_target_name() {
    let dir = temp_dir("api-vis");
    let file = dir.join("api.lt");
    std::fs::write(
        &file,
        "apivis :: package {\n  secret :: api () -> I64 {\n    7\n  }\n}\n",
    )
    .unwrap();

    let cases = [
        ("ts", "ts/src/apivis.ts", "export function secret"),
        ("py", "py/gen/apivis.py", "def secret"),
        ("go", "go/gen/apivis/apivis.go", "func Secret"),
    ];
    for (target, relative, needle) in cases {
        let out = dir.join(format!("out-{target}"));
        let status = Command::new(bin())
            .arg("build")
            .arg("-t")
            .arg(target)
            .arg(&file)
            .arg("--out")
            .arg(&out)
            .status()
            .unwrap();
        assert!(status.success(), "build failed for {target}");
        let emitted = std::fs::read_to_string(out.join(relative)).unwrap();
        assert!(
            emitted.contains(needle),
            "{target} did not keep the api name: {emitted}"
        );
        assert!(
            !emitted.contains("_secret") && !emitted.contains("func secret"),
            "{target} mangled an api-only declaration"
        );
    }
}

#[test]
fn build_emits_every_package_in_one_file() {
    let dir = temp_dir("multi-package");
    let entry = dir.join("multi.lt");
    std::fs::write(
        &entry,
        "alpha :: package {\n  beta { tool } :: use\n\n  a :: () -> I64 {\n    tool()\n  }\n\n  expose { a }\n}\n\nbeta :: package {\n  tool :: () -> I64 {\n    1\n  }\n\n  expose { tool }\n}\n",
    )
    .unwrap();

    let out = dir.join("out");
    let output = Command::new(bin())
        .args(["build", "-t", "ts"])
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);

    let files: Vec<String> = walk_paths(&out)
        .into_iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    assert!(files.contains(&"alpha.ts".to_string()), "{files:?}");
    assert!(files.contains(&"beta.ts".to_string()), "{files:?}");

    let manifest = Command::new(bin()).arg("api").arg(&entry).output().unwrap();
    assert!(manifest.status.success());
    let value: serde_json::Value = serde_json::from_slice(&manifest.stdout).unwrap();
    let packages = value["packages"].as_array().unwrap();
    assert_eq!(packages.len(), 2, "{value}");
}

#[test]
fn migrate_keeps_multi_package_files_by_default() {
    let dir = temp_dir("migrate-keep");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("src/util.lt"),
        "util :: package {\n  twice :: (x: I64) -> Result<I64, NumError> { x * 2 }\n\n  expose { twice }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/multi.lt"),
        "import util { twice }\n\nalpha :: package {\n  a :: () -> Result<I64, NumError> { twice(1) }\n\n  expose { a }\n}\n\nbeta :: package {\n  b :: () -> I64 { 2 }\n\n  expose { b }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["migrate", "--write", "src"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);

    let multi = std::fs::read_to_string(dir.join("src/multi.lt")).unwrap();
    assert!(multi.contains("alpha :: package {"), "{multi}");
    assert!(multi.contains("beta :: package {"), "{multi}");
    assert!(!multi.trim_start().starts_with("import"), "{multi}");
    let alpha = multi.find("alpha :: package {").unwrap();
    let beta = multi.find("beta :: package {").unwrap();
    let import = multi.find("util { twice } :: use").unwrap();
    assert!(alpha < import && import < beta, "{multi}");
}

#[test]
fn migrate_split_opt_in_creates_one_file_per_package() {
    let dir = temp_dir("migrate-split");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("src/multi.lt"),
        "alpha :: package {\n  a :: () -> I64 { 1 }\n\n  expose { a }\n}\n\nbeta :: package {\n  b :: () -> I64 { 2 }\n\n  expose { b }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["migrate", "--write", "--split", "src"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);
    assert!(dir.join("src/alpha.lt").is_file());
    assert!(dir.join("src/beta.lt").is_file());
    assert!(!dir.join("src/multi.lt").exists());
}

#[test]
fn c_rejects_recursive_non_api_structs() {
    let dir = temp_dir("c-rec");
    std::fs::write(
        dir.join("rec.lt"),
        "rec :: package {\n  Node :: struct {\n    next: Option<Node>\n  }\n\n  expose { Node }\n}\n",
    )
    .unwrap();
    let output = run_in(&dir, &["build", "-t", "c", "rec.lt", "--out", "out"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("recursive non-`api`"), "{stderr}");
    let ts = run_in(&dir, &["build", "-t", "ts", "rec.lt", "--out", "out"]);
    assert!(ts.status.success(), "{ts:?}");
}

#[test]
fn native_targets_reject_duplicate_package_names_across_dependencies() {
    let dir = temp_dir("native-dup");
    std::fs::create_dir_all(dir.join("dep_a/src")).unwrap();
    std::fs::create_dir_all(dir.join("dep_b/src")).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("lt.toml"),
        "[dependencies]\na = { path = \"dep_a\" }\nb = { path = \"dep_b\" }\n",
    )
    .unwrap();
    std::fs::write(dir.join("dep_a/lt.toml"), "").unwrap();
    std::fs::write(dir.join("dep_b/lt.toml"), "").unwrap();
    std::fs::write(
        dir.join("dep_a/src/util.lt"),
        "util :: package {\n  make :: () -> I64 { 1 }\n\n  expose { make }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("dep_b/src/util.lt"),
        "util :: package {\n  make :: () -> I64 { 2 }\n\n  expose { make }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/app.lt"),
        "app :: package {\n  util as ua :: use \"a\"\n  util as ub :: use \"b\"\n\n  f :: () -> Result<I64, NumError> { ua.make() + ub.make() }\n\n  expose { f }\n}\n",
    )
    .unwrap();
    for target in ["c", "rs"] {
        let output = run_in(&dir, &["build", "-t", target, "src/app.lt", "--out", "out"]);
        assert_eq!(output.status.code(), Some(1), "{target}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("two packages are named `util`"),
            "{target}: {stderr}"
        );
    }
}

#[test]
fn usage_is_emitted_for_c_and_rs() {
    let dir = temp_dir("usage-native");
    let entry = dir.join("app.lt");
    std::fs::write(
        &entry,
        "app :: package {\n  expect :: use \"std\"\n  ok :: test {\n    expect.eq(1, 1)\n  }\n}\n",
    )
    .unwrap();

    for (target, usage_path, marker) in [
        ("c", "usage/app.c", "int main"),
        ("rs", "examples/app.rs", "fn main"),
    ] {
        let out = dir.join(format!("out-{target}"));
        let output = Command::new(bin())
            .args(["test", "-t", target, "--usage"])
            .arg(&entry)
            .arg("--out")
            .arg(&out)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{target}: {output:?}");
        let usage = out.join(target).join(usage_path);
        assert!(usage.is_file(), "{target}: missing {}", usage.display());
        let contents = std::fs::read_to_string(&usage).unwrap();
        assert!(contents.contains(marker), "{target}: {contents}");
    }
}

#[test]
fn usage_uses_compact_strings_and_skips_copy_clones() {
    let dir = temp_dir("usage-compact");
    let entry = dir.join("app.lt");
    std::fs::write(
        &entry,
        r#"app :: package {
  expect :: use "std"
  Point :: api struct {
    x: I64
    y: I64
  }

  greet :: api (name: Utf8) -> Utf8 {
    `Hello, ${name}!`
  }

  read_x :: api (p: Point) -> I64 {
    p.x
  }

  compact :: test {
    p :: Point(x: 1, y: 2)
    expect.eq(greet("world"), "Hello, world!")
    expect.eq(read_x(p), 1)
    expect.eq(read_x(p), 1)
  }
}
"#,
    )
    .unwrap();

    let out_c = dir.join("out-c");
    let output = Command::new(bin())
        .args(["test", "-t", "c", "--usage"])
        .arg(&entry)
        .arg("--out")
        .arg(&out_c)
        .output()
        .unwrap();
    assert!(output.status.success(), "C usage: {output:?}");
    let c_usage = std::fs::read_to_string(out_c.join("c/usage/app.c")).unwrap();
    assert!(c_usage.contains("\"world\""), "{c_usage}");
    assert!(c_usage.contains("lt_print("), "{c_usage}");
    assert!(!c_usage.contains("print_text"), "{c_usage}");

    let out_rs = dir.join("out-rs");
    let output = Command::new(bin())
        .args(["test", "-t", "rs", "--usage"])
        .arg(&entry)
        .arg("--out")
        .arg(&out_rs)
        .output()
        .unwrap();
    assert!(output.status.success(), "Rust usage: {output:?}");
    let rs_usage = std::fs::read_to_string(out_rs.join("rs/examples/app.rs")).unwrap();
    assert!(rs_usage.contains("String::from(\"world\")"), "{rs_usage}");
    assert!(!rs_usage.contains("lt_str("), "{rs_usage}");
    assert!(!rs_usage.contains("LtStr::from"), "{rs_usage}");
    assert!(rs_usage.contains("p.clone()"), "{rs_usage}");
}

#[test]
fn build_ignores_test_title_collisions_it_does_not_emit() {
    let dir = temp_dir("build-test-titles");
    let entry = dir.join("app.lt");
    std::fs::write(
        &entry,
        "app :: package {\n  expect :: use \"std\"\n  f :: () -> I64 { 1 }\n  add_one :: test { expect.eq(f(), 1) }\n  add_one_2 :: test { expect.eq(f(), 1) }\n\n  expose { f }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .args(["build", "-t", "py"])
        .arg(&entry)
        .arg("--out")
        .arg(dir.join("out"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);
}

#[test]
fn vendor_resolves_a_directory_argument_as_the_project() {
    let dir = temp_dir("vendor-dir");
    std::fs::create_dir_all(dir.join("packages/app")).unwrap();
    std::fs::write(
        dir.join("lt.toml"),
        "[package]\nname = \"root\"\nversion = \"0.1.0\"\nlicense = \"MIT\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("packages/app/lt.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nlicense = \"MIT\"\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["vendor", "packages/app"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);
    // Windows prints path separators as `\`.
    let stdout = String::from_utf8_lossy(&output.stdout).replace('\\', "/");
    assert!(
        stdout.contains("packages/app/vendor"),
        "vendored the enclosing project instead: {stdout}"
    );
}

#[test]
fn migrate_split_preserves_text_outside_package_spans() {
    let dir = temp_dir("migrate-split-comments");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("src/multi.lt"),
        "// license header\nalpha :: package {\n  a :: () -> I64 { 1 }\n\n  expose { a }\n}\n\n// between packages\nbeta :: package {\n  b :: () -> I64 { 2 }\n\n  expose { b }\n}\n\n// trailing note\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["migrate", "--write", "--split", "src"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);

    let alpha = std::fs::read_to_string(dir.join("src/alpha.lt")).unwrap();
    let beta = std::fs::read_to_string(dir.join("src/beta.lt")).unwrap();
    assert!(alpha.contains("// license header"), "{alpha}");
    assert!(beta.contains("// between packages"), "{beta}");
    assert!(beta.contains("// trailing note"), "{beta}");
}

#[test]
fn fmt_rejects_an_empty_scan() {
    let dir = temp_dir("fmt-empty");
    let empty = dir.join("empty");
    std::fs::create_dir_all(&empty).unwrap();

    let output = Command::new(bin()).arg("fmt").arg(&empty).output().unwrap();
    assert_eq!(output.status.code(), Some(2), "{:?}", output);
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("no .lt files found"),
        "{:?}",
        output
    );
}

#[test]
fn test_c_usage_run_does_not_duplicate_sources() {
    let dir = temp_dir("usage-run-c");
    let entry = dir.join("app.lt");
    std::fs::write(
        &entry,
        r#"app :: package {
  expect :: use "std"
  greet :: api (name: Utf8) -> Utf8 {
    `Hello, ${name}!`
  }

  ok :: () -> Bool { true }

  smoke :: test {
    expect.eq(greet("world"), "Hello, world!")
  }

  expose { ok }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    let output = Command::new(bin())
        .args(["test", "-t", "c", "--usage", "--run"])
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("multiple definition"),
        "duplicate C sources were compiled: {stderr}"
    );
}

#[test]
fn build_from_a_subdirectory_uses_the_parent_manifest() {
    let dir = temp_dir("subdir-root");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("util")).unwrap();
    std::fs::write(
        dir.join("lt.toml"),
        "[build]\nout = \"dist\"\n\n[dependencies]\nutil = { path = \"util\" }\n",
    )
    .unwrap();
    std::fs::write(dir.join("util/lt.toml"), "[dependencies]\n").unwrap();
    std::fs::write(
        dir.join("util/util.lt"),
        "util :: package {\n  twice :: (x: I64) -> Result<I64, NumError> { x * 2 }\n\n  expose { twice }\n}\n",
    )
    .unwrap();
    let entry = dir.join("src/app.lt");
    std::fs::write(
        &entry,
        "app :: package {\n  util { twice } :: use \"util\"\n\n  run :: (x: I64) -> Result<I64, NumError> { twice(x) }\n\n  expose { run }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(dir.join("src"))
        .args(["build", "-t", "ts", "app.lt"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let emitted = dir.join("dist/ts/src/app.ts");
    assert!(
        emitted.is_file(),
        "the parent `build.out` was ignored: {}",
        emitted.display()
    );
    let source = std::fs::read_to_string(emitted).unwrap();
    assert!(source.contains("_lt_app_run"), "{source}");
    assert!(source.contains("_deps/util"), "{source}");
}

#[test]
fn entry_commands_resolve_relative_and_absolute_paths_identically() {
    let dir = temp_dir("relative-entry");
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(dir.join("lt.toml"), "[dependencies]\n").unwrap();
    std::fs::write(
        src.join("helper.lt"),
        "helper :: package {\n  twice :: (x: I64) -> Result<I64, NumError> { x * 2 }\n\n  expose { twice }\n}\n",
    )
    .unwrap();
    std::fs::write(
        src.join("index.lt"),
        "app :: package {\n  expect :: use \"std\"\n  helper { twice } :: use\n  run :: (x: I64) -> Result<I64, NumError> { twice(x) }\n\n  ok :: test {\n    expect.eq(1, 1)\n  }\n\n  expose { run }\n}\n",
    )
    .unwrap();

    let relative = "src/index.lt";
    let absolute = dir.join("src/index.lt");
    let absolute = absolute.to_str().unwrap();

    for (entry, out_name) in [(relative, "out-rel"), (absolute, "out-abs")] {
        let out = dir.join(out_name);
        let output = Command::new(bin())
            .current_dir(&dir)
            .args(["build", "-t", "ts", entry, "--out"])
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "build {entry}:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(
        snapshot_files(&dir.join("out-rel/ts")),
        snapshot_files(&dir.join("out-abs/ts"))
    );
    assert!(dir.join("out-rel/ts/src/app.ts").is_file());
    assert!(dir.join("out-rel/ts/src/helper.ts").is_file());

    for command in ["api", "ir"] {
        let relative_output = Command::new(bin())
            .current_dir(&dir)
            .args([command, relative])
            .output()
            .unwrap();
        let absolute_output = Command::new(bin())
            .current_dir(&dir)
            .args([command, absolute])
            .output()
            .unwrap();
        assert!(
            relative_output.status.success(),
            "{command} relative:\n{}",
            String::from_utf8_lossy(&relative_output.stderr)
        );
        assert!(
            absolute_output.status.success(),
            "{command} absolute:\n{}",
            String::from_utf8_lossy(&absolute_output.stderr)
        );
        assert_eq!(relative_output.stdout, absolute_output.stdout, "{command}");
    }

    for (entry, out_name) in [(relative, "test-rel"), (absolute, "test-abs")] {
        let out = dir.join(out_name);
        let output = Command::new(bin())
            .current_dir(&dir)
            .args(["test", "-t", "ts", entry, "--out"])
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "test {entry}:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(
        snapshot_files(&dir.join("test-rel/ts")),
        snapshot_files(&dir.join("test-abs/ts"))
    );

    let relative_check = Command::new(bin())
        .current_dir(&dir)
        .args(["check", "src/index.lt", "src/helper.lt"])
        .output()
        .unwrap();
    let absolute_check = Command::new(bin())
        .current_dir(&dir)
        .arg("check")
        .arg(dir.join("src/index.lt"))
        .arg(dir.join("src/helper.lt"))
        .output()
        .unwrap();
    assert!(
        relative_check.status.success(),
        "check relative:\n{}",
        String::from_utf8_lossy(&relative_check.stderr)
    );
    assert!(
        absolute_check.status.success(),
        "check absolute:\n{}",
        String::from_utf8_lossy(&absolute_check.stderr)
    );
    assert_eq!(relative_check.stdout, absolute_check.stdout);
    let checked_stdout = String::from_utf8_lossy(&relative_check.stdout);
    let index_ok = format!("ok  {}", Path::new("src").join("index.lt").display());
    let helper_ok = format!("ok  {}", Path::new("src").join("helper.lt").display());
    assert!(checked_stdout.contains(&index_ok), "{checked_stdout}");
    assert!(checked_stdout.contains(&helper_ok), "{checked_stdout}");
}

#[test]
fn build_from_subdirectory_resolves_relative_and_absolute_entries() {
    let dir = temp_dir("subdir-relative-entry");
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        dir.join("lt.toml"),
        "[build]\nout = \"dist\"\n\n[dependencies]\n",
    )
    .unwrap();
    std::fs::write(
        src.join("helper.lt"),
        "helper :: package {\n  twice :: (x: I64) -> Result<I64, NumError> { x * 2 }\n\n  expose { twice }\n}\n",
    )
    .unwrap();
    std::fs::write(
        src.join("index.lt"),
        "app :: package {\n  helper { twice } :: use\n  run :: (x: I64) -> Result<I64, NumError> { twice(x) }\n\n  expose { run }\n}\n",
    )
    .unwrap();

    let absolute = dir.join("src/index.lt");
    for (entry, out_name) in [
        ("index.lt".to_string(), "out-rel"),
        (absolute.to_string_lossy().into_owned(), "out-abs"),
    ] {
        let out = dir.join(out_name);
        let output = Command::new(bin())
            .current_dir(&src)
            .args(["build", "-t", "ts", &entry, "--out"])
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "build {entry}:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(
        snapshot_files(&dir.join("out-rel/ts")),
        snapshot_files(&dir.join("out-abs/ts"))
    );
    assert!(dir.join("out-rel/ts/src/app.ts").is_file());
    assert!(dir.join("out-rel/ts/src/helper.ts").is_file());
}

#[test]
fn migrate_only_rewrites_and_counts_changed_files() {
    let dir = temp_dir("migrate-noop");
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(dir.join("util")).unwrap();
    std::fs::write(dir.join("util/lt.toml"), "[dependencies]\n").unwrap();
    std::fs::write(
        dir.join("util/util.lt"),
        "util :: package {\n  twice :: (x: I64) -> Result<I64, NumError> { x * 2 }\n\n  expose { twice }\n}\n",
    )
    .unwrap();
    let manifest_text = "# keep this comment\n[build]\nout = \"dist\"\n\n[dependencies]\nutil = { path = \"util\" }\n\n[api]\nboundary = \"trap\"\n";
    std::fs::write(dir.join("lt.toml"), manifest_text).unwrap();
    let app = src.join("app.lt");
    std::fs::write(
        &app,
        "import util { twice }\n\napp :: package {\n  run :: (x: I64) -> Result<I64, NumError> { twice(x) }\n\n  expose { run }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["migrate", "--write", "src"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("migrated 1 file(s)"), "{stdout}");
    assert!(
        !stdout.contains("migrated 2 file(s)"),
        "unrewritten files were counted: {stdout}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
        manifest_text,
        "the unchanged manifest must not be rewritten"
    );
    let migrated = std::fs::read_to_string(&app).unwrap();
    assert!(migrated.contains("util { twice } :: use"), "{migrated}");

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["migrate", "--write", "src"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("nothing to migrate"), "{stdout}");
    assert!(!stdout.contains("migrated "), "{stdout}");
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
        manifest_text,
        "an already migrated project must leave lt.toml untouched"
    );
}

#[test]
fn workspace_member_resolves_root_dependency_and_writes_root_lock() {
    let dir = temp_dir("workspace-member");
    let app = dir.join("app");
    let dep = dir.join("dep");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(&dep).unwrap();
    std::fs::write(
        dir.join("lt.toml"),
        "[workspace]\nmembers = [\"app\"]\n\n[dependencies]\ndep = { path = \"dep\" }\n",
    )
    .unwrap();
    std::fs::write(app.join("lt.toml"), "[dependencies]\n").unwrap();
    std::fs::write(
        app.join("app.lt"),
        "app :: package {\n  dep :: use \"dep\"\n  f :: () -> I64 { dep.one() }\n\n  expose { f }\n}\n",
    )
    .unwrap();
    std::fs::write(dep.join("lt.toml"), "[dependencies]\n").unwrap();
    std::fs::write(
        dep.join("dep.lt"),
        "dep :: package {\n  one :: () -> I64 { 1 }\n\n  expose { one }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&app)
        .args(["update", "--all"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(dir.join("lt.lock").is_file());
    assert!(!app.join("lt.lock").exists());

    let output = Command::new(bin())
        .current_dir(&app)
        .args(["check", "app.lt"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");

    let out = dir.join("out");
    let output = Command::new(bin())
        .current_dir(&app)
        .args(["build", "-t", "ts", "app.lt", "--out"])
        .arg(&out)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn add_registry_dependency_from_file_registry() {
    let dir = temp_dir("add-registry");
    let registry = dir.join("registry");
    std::fs::create_dir_all(&registry).unwrap();
    let archive = lt_pkg::registry::build_archive(&[
        ("lt.toml".to_string(), b"[dependencies]\n".to_vec()),
        (
            "money.lt".to_string(),
            b"money :: package {\n  one :: () -> I64 { 1 }\n\n  expose { one }\n}\n".to_vec(),
        ),
    ])
    .unwrap();
    let checksum = lt_pkg::sha256_hex(&archive);
    std::fs::create_dir_all(registry.join("money")).unwrap();
    std::fs::write(registry.join("money/1.0.0.tar.gz"), &archive).unwrap();
    let index = lt_pkg::registry::IndexFile {
        format: 1,
        name: "money".to_string(),
        versions: vec![lt_pkg::registry::IndexVersion {
            version: "1.0.0".to_string(),
            checksum,
            yanked: false,
            dependencies: Vec::new(),
            attestation: None,
            attestation_sha256: None,
        }],
    };
    std::fs::write(
        registry.join("money.json"),
        serde_json::to_string_pretty(&index).unwrap(),
    )
    .unwrap();
    let index_url = format!("file://{}", registry.to_string_lossy().replace('\\', "/"));
    let config = dir.join("config.toml");
    std::fs::write(
        &config,
        format!("default = \"main\"\n\n[registries.main]\nindex = \"{index_url}\"\n"),
    )
    .unwrap();

    let project = dir.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("lt.toml"), "[dependencies]\n").unwrap();
    let output = Command::new(bin())
        .current_dir(&project)
        .env("LT_CONFIG", &config)
        .args(["add", "money", "--registry", "main", "--version", "^1.0"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let manifest = std::fs::read_to_string(project.join("lt.toml")).unwrap();
    assert!(manifest.contains("registry = \"main\""), "{manifest}");
    let lock = std::fs::read_to_string(project.join("lt.lock")).unwrap();
    assert!(lock.contains("version = 3"), "{lock}");
    assert!(
        lock.contains(&format!("registry+{index_url}#money@1.0.0")),
        "{lock}"
    );

    // With a configured default, `lt add` may omit `--registry` and still
    // writes the explicit registry name into the manifest.
    let default_project = dir.join("default-project");
    std::fs::create_dir_all(&default_project).unwrap();
    std::fs::write(default_project.join("lt.toml"), "[dependencies]\n").unwrap();
    let output = Command::new(bin())
        .current_dir(&default_project)
        .env("LT_CONFIG", &config)
        .args(["add", "money", "--version", "^1.0"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let manifest = std::fs::read_to_string(default_project.join("lt.toml")).unwrap();
    assert!(manifest.contains("registry = \"main\""), "{manifest}");
}

#[test]
fn publish_and_yank_cli_validate_inputs() {
    let dir = temp_dir("publish-cli");
    std::fs::write(dir.join("lt.toml"), "[dependencies]\n").unwrap();
    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["publish", "--registry", "main"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("[package]"), "{stderr}");

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["yank", "bad-spec"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
}

#[test]
fn migrate_renders_v5_source_first_imports_with_exports_aliases_and_dependency_keys() {
    let dir = temp_dir("migrate-v5-syntax");
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        dir.join("lt.toml"),
        "[dependencies]\nblog = { git = \"https://github.com/acme/blog\", version = \"v1.2.0\" }\n",
    )
    .unwrap();
    std::fs::write(
        src.join("util.lt"),
        "util :: package {\n  twice :: (x: I64) -> I64 { x * 2 }\n\n  expose { twice }\n}\n",
    )
    .unwrap();
    std::fs::write(
        src.join("app.lt"),
        "import util as u { twice as doubled }\nexport import money { Price as P }\nimport post { Post } \"https://raw.githubusercontent.com/acme/blog/v1.2.0/src/post.lt\"\n\napp :: package {\n  keep :: (p: Post, price: P) -> I64 {\n    doubled(1)\n  }\n\n  expose { keep }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["migrate", "--write", "src"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);

    let app = std::fs::read_to_string(src.join("app.lt")).unwrap();
    assert!(
        app.contains("util as u { twice as doubled } :: use"),
        "{app}"
    );
    assert!(app.contains("money { Price as P } :: use"), "{app}");
    assert!(app.contains("expose { P }"), "{app}");
    assert!(!app.contains("export "), "{app}");
    assert!(app.contains("post { Post } :: use \"blog\""), "{app}");
    assert!(!app.contains(":: use from"), "{app}");
    assert!(!app.contains("P :: Price"), "{app}");
}

#[test]
fn migrate_does_not_convert_old_v4_imports() {
    let dir = temp_dir("migrate-v4-rejected");
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let file = src.join("app.lt");
    let original = "app :: package {\n  lib { twice } :: use from \"lib\"\n\n  f :: () -> I64 { twice() }\n\n  expose { f }\n}\n";
    std::fs::write(&file, original).unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["migrate", "--write", "src"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot migrate"), "{stderr}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
}

#[test]
fn manifest_rejects_the_reserved_std_dependency_key() {
    let dir = temp_dir("std-reserved");
    std::fs::write(
        dir.join("lt.toml"),
        "[dependencies]\nstd = { path = \"dep\" }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.lt"),
        "app :: package {\n  f :: () -> I64 { 1 }\n\n  expose { f }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["check", "app.lt"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("reserved"), "{stderr}");
    assert!(stderr.contains("std"), "{stderr}");
}

#[test]
fn check_rejects_old_v4_import_from_syntax() {
    let dir = temp_dir("v4-import-rejected");
    let file = dir.join("app.lt");
    std::fs::write(
        &file,
        "app :: package {\n  lib :: use from \"lib\"\n\n  f :: () -> I64 { lib.value() }\n\n  expose { f }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .arg("check")
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("from"), "{stderr}");
    assert!(stderr.contains("import"), "{stderr}");
}

#[test]
fn go_rejects_recursive_by_value_structs() {
    let dir = temp_dir("go-rec");
    std::fs::write(
        dir.join("rec.lt"),
        "rec :: package {\n  Node :: struct {\n    next: Node\n  }\n\n  expose { Node }\n}\n",
    )
    .unwrap();
    let output = run_in(&dir, &["build", "-t", "go", "rec.lt", "--out", "out"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("recursive non-`api`"), "{stderr}");

    std::fs::write(
        dir.join("ok.lt"),
        "ok_rec :: package {\n  Node :: struct {\n    next: Option<Node>\n  }\n\n  expose { Node }\n}\n",
    )
    .unwrap();
    let ok = run_in(&dir, &["build", "-t", "go", "ok.lt", "--out", "out"]);
    assert!(ok.status.success(), "{ok:?}");
}

#[test]
fn generic_by_value_recursion_ignores_heap_wrappers() {
    let dir = temp_dir("rec-generic");
    let source = r#"rec_ok :: package {
  list { List } :: use "std"
  Box<T> :: struct { items: List<T> }
  Node :: struct { children: Box<Node> }

  expose { Node }
}
"#;
    std::fs::write(dir.join("rec_ok.lt"), source).unwrap();
    for target in ["go", "c", "rs"] {
        let output = run_in(&dir, &["build", "-t", target, "rec_ok.lt", "--out", "out"]);
        assert!(
            output.status.success(),
            "{target} rejected a finite heap-wrapped type: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    std::fs::write(
        dir.join("rec_enum.lt"),
        r#"rec_enum :: package {
  Wrap<T> :: enum { Wrap(T) }
  Node :: struct { wrap: Wrap<Node> }

  expose { Node, Wrap }
}
"#,
    )
    .unwrap();
    let go = run_in(
        &dir,
        &["build", "-t", "go", "rec_enum.lt", "--out", "out-go"],
    );
    assert!(
        go.status.success(),
        "Go rejected a heap Variant enum wrapper: {}",
        String::from_utf8_lossy(&go.stderr)
    );
}

#[test]
fn rs_rejects_recursive_by_value_types() {
    let dir = temp_dir("rs-rec");
    std::fs::write(
        dir.join("rec.lt"),
        "rec_rs :: package {\n  Node :: struct {\n    next: Node\n  }\n\n  expose { Node }\n}\n",
    )
    .unwrap();
    let output = run_in(&dir, &["build", "-t", "rs", "rec.lt", "--out", "out"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("target `rs`"), "{stderr}");
    assert!(stderr.contains("recursive non-`api`"), "{stderr}");

    std::fs::write(
        dir.join("rec_opt.lt"),
        "rec_opt_rs :: package {\n  Tree :: enum {\n    Leaf\n    Next(Option<Tree>)\n  }\n\n  expose { Tree }\n}\n",
    )
    .unwrap();
    let output = run_in(
        &dir,
        &["build", "-t", "rs", "rec_opt.lt", "--out", "out-opt"],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("target `rs`"), "{stderr}");
    assert!(stderr.contains("recursive non-`api`"), "{stderr}");
}

#[test]
fn changing_argument_generic_recursion_reports_target_error_without_overflow() {
    let dir = temp_dir("rec-changing-args");
    std::fs::write(
        dir.join("rec_generic.lt"),
        "rec_generic :: package {\n  list { List } :: use \"std\"\n  Loop<T> :: struct {\n    next: Loop<List<T>>\n  }\n\n  expose { Loop }\n}\n",
    )
    .unwrap();
    for target in ["go", "c", "rs"] {
        let output = run_in(
            &dir,
            &[
                "build",
                "-t",
                target,
                "rec_generic.lt",
                "--out",
                &format!("out-{target}"),
            ],
        );
        assert_eq!(output.status.code(), Some(1), "{target}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("recursive non-`api`"), "{target}: {stderr}");
        assert!(!stderr.contains("stack overflow"), "{target}: {stderr}");
    }

    std::fs::write(
        dir.join("rec_exp.lt"),
        "rec_exp :: package {\n  Wrap2<A, B> :: struct {\n    a: A\n    b: B\n  }\n  Loop<T> :: struct {\n    next: Loop<Wrap2<T, T>>\n  }\n\n  expose { Loop, Wrap2 }\n}\n",
    )
    .unwrap();
    for target in ["go", "c", "rs"] {
        let output = run_in(
            &dir,
            &[
                "build",
                "-t",
                target,
                "rec_exp.lt",
                "--out",
                &format!("out-exp-{target}"),
            ],
        );
        assert_eq!(output.status.code(), Some(1), "{target}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("recursive non-`api`"), "{target}: {stderr}");
        assert!(
            !stderr.contains("stack overflow") && !stderr.contains("memory allocation"),
            "{target}: {stderr}"
        );
    }
}

#[test]
fn deep_acyclic_by_value_chain_is_not_rejected_as_recursive() {
    let dir = temp_dir("deep-acyclic");
    let mut source = String::from("deep_chain :: package {\n");
    for index in 1..=70 {
        if index == 70 {
            source.push_str(&format!("  S{index} :: struct {{ value: I64 }}\n"));
        } else {
            source.push_str(&format!(
                "  S{index} :: struct {{ next: S{} }}\n",
                index + 1
            ));
        }
    }
    source.push_str("\n  expose { S70 }\n}\n");
    std::fs::write(dir.join("deep_chain.lt"), source).unwrap();
    for target in ["go", "c", "rs"] {
        let output = run_in(
            &dir,
            &[
                "build",
                "-t",
                target,
                "deep_chain.lt",
                "--out",
                &format!("out-{target}"),
            ],
        );
        assert!(
            output.status.success(),
            "{target} rejected acyclic 70-type chain: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    std::fs::write(
        dir.join("intervening.lt"),
        "acyclic :: package {\n  Holder :: struct { b: Box<Box<I64>> }\n  Foo :: struct { p: Box<Holder> }\n  Box<T> :: struct { inner: T }\n\n  expose { Box, Foo, Holder }\n}\n",
    )
    .unwrap();
    for target in ["go", "c", "rs"] {
        let output = run_in(
            &dir,
            &[
                "build",
                "-t",
                target,
                "intervening.lt",
                "--out",
                &format!("out-intervening-{target}"),
            ],
        );
        assert!(
            output.status.success(),
            "{target} rejected acyclic intervening-struct generics: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[cfg(unix)]
#[test]
fn check_and_fmt_skip_symlink_loops() {
    let dir = temp_dir("walk-loop");
    let pkg = dir.join("pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("ok.lt"),
        "pkg_ok :: package {\n  value :: () -> I64 {\n    1\n  }\n\n  expose { value }\n}\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(".", pkg.join("loop")).unwrap();
    let check = run_in(&dir, &["check", "pkg"]);
    assert!(
        check.status.success(),
        "symlink loop broke check: {}",
        String::from_utf8_lossy(&check.stderr)
    );
    let check = run_in(&dir, &["fmt", "--check", "pkg"]);
    assert!(
        check.status.success(),
        "symlink loop broke fmt --check: {}",
        String::from_utf8_lossy(&check.stderr)
    );
}
