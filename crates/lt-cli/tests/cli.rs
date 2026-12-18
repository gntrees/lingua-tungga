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
    std::fs::write(&file, "package a{struct A{name:Str}}\n").unwrap();

    let status = Command::new(bin()).arg("fmt").arg(&file).status().unwrap();
    assert!(status.success());

    let formatted = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        formatted,
        "package a {\n  struct A {\n    name: Str\n  }\n}\n"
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
    let original = "package a{struct A{name:Str}}\n";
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
    let original = "// keep me\npackage a{struct A{name:Str}}\n";
    std::fs::write(&file, original).unwrap();

    let output = Command::new(bin()).arg("fmt").arg(&file).output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    let formatted = std::fs::read_to_string(&file).unwrap();
    assert!(formatted.starts_with("// keep me\n"), "{formatted}");
    assert!(formatted.contains("package a {"), "{formatted}");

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
    let original = "package a { struct A { x: Int } } // trailing\n";
    std::fs::write(&file, original).unwrap();

    let output = Command::new(bin()).arg("fmt").arg(&file).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("inline comments"), "{stderr}");
}

#[test]
fn check_reports_diagnostics() {
    let dir = temp_dir("broken");
    let file = dir.join("bad.lt");
    std::fs::write(&file, "package a {\n  struct A { name Str }\n}\n").unwrap();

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
        "package root {\n  struct A { x: Int }\n}\n",
    )
    .unwrap();
    std::fs::write(
        nested.join("user.lt"),
        "package user {\n  struct User { name: Str }\n}\n",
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
    std::fs::write(&file, "package a {\n  struct A { x: Int }\n}\n").unwrap();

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
        "package user {\n  export struct User {\n    name: Str\n  }\n\n  export fn greet(u: User) -> Str {\n    `hi ${u.name}`\n  }\n}\n",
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
        "package bad {\n  export struct A { x: Missing }\n}\n",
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
    std::fs::write(&entry, "package a {\n  struct A { x: Int }\n}\n").unwrap();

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
        r#"package suite {

export fn add(a: Int, b: Int) -> Result<Int, NumError> { a + b }

test "adds" {
  expect.eq(add(1, 2), 3)
}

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
        "package suite {\n  export struct A { x: Int }\n\n  test \"ok\" {\n    expect.eq(1, 1)\n  }\n}\n",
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
        "package suite {\n  export fn one() -> Int { 1 }\n\n  test \"ok\" {\n    expect.eq(1, 1)\n  }\n}\n",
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
        "package suite {\n  export fn one() -> Int { 1 }\n\n  test \"ok\" {\n    expect.eq(1, 1)\n  }\n}\n",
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
        "package user {\n  export struct User {\n    name: Str\n  }\n\n  export fn greet(u: User) -> Str {\n    `hi ${u.name}`\n  }\n}\n",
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
        "package suite {\n  export fn add(a: Int, b: Int) -> Result<Int, NumError> { a + b }\n\n  test \"adds\" {\n    expect.eq(add(1, 2), 3)\n  }\n}\n",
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
        "package user {\n  export struct User {\n    name: Str\n  }\n\n  export fn greet(u: User) -> Str {\n    `hi ${u.name}`\n  }\n}\n",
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
        module.contains("func NewLt_UserUser(name string) Lt_UserUser"),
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
        "package suite {\n  export fn add(a: Int, b: Int) -> Result<Int, NumError> { a + b }\n\n  test \"adds\" {\n    expect.eq(add(1, 2), 3)\n  }\n}\n",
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
    std::fs::write(&entry, "package a {\n  struct A { x: Int }\n}\n").unwrap();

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
    std::fs::write(&entry, "package a {\n  struct A { x: Int }\n}\n").unwrap();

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
        "package util {\n  export fn twice(x: Int) -> Result<Int, NumError> { x * 2 }\n}\n",
    )
    .unwrap();
    std::fs::write(
        src.join("app.lt"),
        "import util { twice }\nimport post { Post } \"https://raw.githubusercontent.com/acme/blog/v1.2.0/src/post.lt\"\n\npackage app {\n  export fn run(x: Int) -> Result<Int, NumError> { twice(x) }\n  export fn keep(p: Post) -> Post { p }\n}\n",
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
    assert!(app.contains("import util { twice }"), "{app}");
    assert!(app.contains("import post { Post } from \"blog\""), "{app}");

    let manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(
        manifest.contains("blog = { git = \"https://github.com/acme/blog\""),
        "{manifest}"
    );
    assert!(manifest.contains("version = \"v1.2.0\""), "{manifest}");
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
        "import post { Post } \"acme/blog/post\"\n\npackage app {\n  export fn keep(p: Post) -> Post { p }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["migrate", "--write", "src"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);

    let app = std::fs::read_to_string(src.join("app.lt")).unwrap();
    assert!(app.contains("import post { Post } from \"acme\""), "{app}");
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
        "package util {\n  export fn twice(x: Int) -> Result<Int, NumError> { x * 2 }\n}\n",
    )
    .unwrap();
    std::fs::write(
        app.join("lt.toml"),
        "[dependencies]\nutil = { path = \"../util\" }\n",
    )
    .unwrap();
    std::fs::write(
        app.join("app.lt"),
        "package app {\n  import util { twice } from \"util\"\n  export fn run(x: Int) -> Result<Int, NumError> { twice(x) }\n}\n",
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
        "package app {\n  import post from \"blog\"\n  export fn f(p: post.Post) -> Int { 1 }\n}\n",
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
        "package app {\n  export fn f() -> Int { 1 }\n}\n",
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
    assert!(lock.contains("version = 1"), "{lock}");
}

#[test]
fn update_key_is_not_mistaken_for_a_directory() {
    let dir = temp_dir("update-key-dir");
    let app = dir.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("lt.toml"), "[dependencies]\n").unwrap();
    std::fs::write(app.join("app.lt"), "package app {}\n").unwrap();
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
        "import post \"https://raw.githubusercontent.com/acme/blog/v9.9.9/src/post.lt\"\n\npackage app {\n  export fn f() -> Int { 1 }\n}\n",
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
    assert!(source.contains("package demo {"), "{source}");
    assert!(
        source.contains("export fn greet(name: Str) -> Str"),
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
    assert!(source.contains("package my_project {"), "{source}");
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
        .contains("package demo {"));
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
        "package apivis {\n  api fn secret() -> Int {\n    7\n  }\n}\n",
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
        "package alpha {\n  import beta { tool }\n\n  export fn a() -> Int {\n    tool()\n  }\n}\n\npackage beta {\n  export fn tool() -> Int {\n    1\n  }\n}\n",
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
        "package util {\n  export fn twice(x: Int) -> Result<Int, NumError> { x * 2 }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/multi.lt"),
        "import util { twice }\n\npackage alpha {\n  export fn a() -> Result<Int, NumError> { twice(1) }\n}\n\npackage beta {\n  export fn b() -> Int { 2 }\n}\n",
    )
    .unwrap();

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["migrate", "--write", "src"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{:?}", output);

    let multi = std::fs::read_to_string(dir.join("src/multi.lt")).unwrap();
    assert!(multi.contains("package alpha {"), "{multi}");
    assert!(multi.contains("package beta {"), "{multi}");
    assert!(!multi.trim_start().starts_with("import"), "{multi}");
    let alpha = multi.find("package alpha {").unwrap();
    let beta = multi.find("package beta {").unwrap();
    let import = multi.find("import util { twice }").unwrap();
    assert!(alpha < import && import < beta, "{multi}");
}

#[test]
fn migrate_split_opt_in_creates_one_file_per_package() {
    let dir = temp_dir("migrate-split");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("src/multi.lt"),
        "package alpha {\n  export fn a() -> Int { 1 }\n}\n\npackage beta {\n  export fn b() -> Int { 2 }\n}\n",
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
        "package rec {\n  export struct Node {\n    next: Option<Node>\n  }\n}\n",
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
        "package util {\n  export fn make() -> Int { 1 }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("dep_b/src/util.lt"),
        "package util {\n  export fn make() -> Int { 2 }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/app.lt"),
        "package app {\n  import util as ua from \"a\"\n  import util as ub from \"b\"\n\n  export fn f() -> Result<Int, NumError> { ua.make() + ub.make() }\n}\n",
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
        "package app {\n  test \"ok\" {\n    expect.eq(1, 1)\n  }\n}\n",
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
        r#"package app {
  api struct Point {
    x: Int
    y: Int
  }

  api fn greet(name: Str) -> Str {
    `Hello, ${name}!`
  }

  api fn read_x(p: Point) -> Int {
    p.x
  }

  test "compact" {
    let p = Point(x: 1, y: 2)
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
        "package app {\n  export fn f() -> Int { 1 }\n  test \"add one\" { expect.eq(f(), 1) }\n  test \"add-one\" { expect.eq(f(), 1) }\n}\n",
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
    std::fs::write(dir.join("lt.toml"), "[package]\nname = \"root\"\n").unwrap();
    std::fs::write(
        dir.join("packages/app/lt.toml"),
        "[package]\nname = \"app\"\n",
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
        "// license header\npackage alpha {\n  export fn a() -> Int { 1 }\n}\n\n// between packages\npackage beta {\n  export fn b() -> Int { 2 }\n}\n\n// trailing note\n",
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
