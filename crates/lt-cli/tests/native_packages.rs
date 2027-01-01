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
        "lt-native-cli-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    TempProject(dir)
}

fn write(dir: &Path, relative: &str, contents: &str) {
    let path = dir.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, contents).unwrap();
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(bin())
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run lt")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn basic_manifest(provider: bool) -> String {
    if provider {
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"plugin.py\"]\n".to_string()
    } else {
        "[dependencies]\n".to_string()
    }
}

const FS_NATIVE: &str = r#"fs :: native {
  echo :: (text: Utf8) -> Utf8
  ANSWER: I64

  expose { ANSWER, echo }
}
"#;

const APP_IMPORTING_FS: &str = r#"app :: package {
  fs { echo } :: use

  greet :: (name: Utf8) -> Utf8 {
    fs.echo(name)
  }

  expose { greet }
}
"#;

const CANARY_PLUGIN: &str = r#"import pathlib, sys
pathlib.Path("plugin-ran").write_text("yes")
sys.exit(1)
"#;

#[test]
fn check_and_fmt_do_not_execute_provider() {
    let dir = temp_project("no-exec");
    write(&dir, "lt.toml", &basic_manifest(true));
    write(&dir, "src/fs.lt", FS_NATIVE);
    write(&dir, "src/app.lt", APP_IMPORTING_FS);
    write(&dir, "plugin.py", CANARY_PLUGIN);

    let check = run(&dir, &["check", "src/app.lt", "src/fs.lt"]);
    assert!(check.status.success(), "check failed: {}", stderr(&check));
    assert!(
        !dir.join("plugin-ran").exists(),
        "check must not execute the provider"
    );

    let fmt = run(&dir, &["fmt", "src/fs.lt", "src/app.lt"]);
    assert!(fmt.status.success(), "fmt failed: {}", stderr(&fmt));
    assert!(
        !dir.join("plugin-ran").exists(),
        "fmt must not execute the provider"
    );
}

#[test]
fn build_ts_native_package_with_fixture_plugin() {
    let dir = temp_project("ts-build");
    write(&dir, "lt.toml", &basic_manifest(true));
    write(&dir, "src/fs.lt", FS_NATIVE);
    write(&dir, "src/app.lt", APP_IMPORTING_FS);
    write(
        &dir,
        "plugin.py",
        r#"import argparse, json, pathlib

parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
contract = json.loads(pathlib.Path(args.contract).read_text())

assert contract["protocol_version"] == 1, contract
assert contract["target"] == "ts", contract
assert contract["package"]["name"] == "fs", contract
assert contract["package"]["dependency"] == "root", contract
assert contract["package"]["dependency_key"] is None, contract
assert contract["package"]["output_dir"] == "src", contract
assert contract["package"]["output_module"] == "fs", contract
skeleton = [entry for entry in contract["skeleton_files"] if entry["relative"] == "src/fs.ts"]
assert skeleton, contract["skeleton_files"]
assert pathlib.Path(skeleton[0]["path"]).is_file()

functions = {entry["name"]: entry for entry in contract["functions"]}
echo = functions["echo"]
assert echo["impl_name"] == "__lt_native_fs_echo", echo
assert echo["is_export"] is True and echo["is_api"] is False, echo
assert echo["params"][0]["name"] == "text", echo
assert echo["params"][0]["lt_type"] == "Utf8", echo
assert echo["params"][0]["target_type"] == "string", echo
assert echo["ret"]["target_type"] == "string", echo
assert echo["span"]["line"] == 2, echo["span"]

bindings = {entry["name"]: entry for entry in contract["bindings"]}
answer = bindings["ANSWER"]
assert answer["impl_name"] == "__lt_native_get_fs_ANSWER", answer
assert answer["target_type"] == "bigint", answer

out = pathlib.Path(args.out)
(out / "fs.impl.ts").write_text(
    "export function __lt_native_fs_echo(text: string): string { return text; }\n"
    "export function __lt_native_get_fs_ANSWER(): bigint { return 42n; }\n"
)
(out / "result.json").write_text(
    json.dumps({"protocol_version": 1, "files": ["fs.impl.ts"]})
)
"#,
    );

    let build = run(&dir, &["build", "-t", "ts", "src/app.lt"]);
    assert!(build.status.success(), "build failed: {}", stderr(&build));
    let impl_file = dir.join("out/ts/src/fs.impl.ts");
    assert!(impl_file.is_file(), "missing plugin impl file");
    let wrapper = std::fs::read_to_string(dir.join("out/ts/src/fs.ts")).unwrap();
    assert!(
        wrapper.contains("__lt_native_fs_echo"),
        "wrapper does not call impl symbol:\n{wrapper}"
    );
    assert!(
        wrapper.contains("__lt_native_get_fs_ANSWER"),
        "wrapper does not read binding getter:\n{wrapper}"
    );
    assert!(
        wrapper.contains("fs.impl"),
        "wrapper does not import plugin entry:\n{wrapper}"
    );
    assert!(
        !dir.join("out/ts/result.json").exists(),
        "result.json must not be copied into output"
    );
}

#[test]
fn missing_provider_fails_build_and_test_but_not_check() {
    let dir = temp_project("missing-provider");
    write(&dir, "lt.toml", &basic_manifest(false));
    write(&dir, "src/fs.lt", FS_NATIVE);
    write(&dir, "src/app.lt", APP_IMPORTING_FS);
    write(&dir, "plugin.py", CANARY_PLUGIN);

    let check = run(&dir, &["check", "src/app.lt", "src/fs.lt"]);
    assert!(check.status.success(), "check failed: {}", stderr(&check));

    let build = run(&dir, &["build", "-t", "ts", "src/app.lt"]);
    assert_eq!(build.status.code(), Some(1));
    let err = stderr(&build);
    assert!(err.contains("native package `fs`"), "{err}");
    assert!(err.contains("target `ts`"), "{err}");

    let test = run(&dir, &["test", "-t", "py", "--run", "src/app.lt"]);
    assert_eq!(test.status.code(), Some(1));
    let err = stderr(&test);
    assert!(err.contains("native package `fs`"), "{err}");
    assert!(err.contains("target `py`"), "{err}");
    assert!(!dir.join("plugin-ran").exists());
}

#[test]
fn type_only_native_package_needs_no_provider() {
    let dir = temp_project("type-only");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(
        &dir,
        "src/types.lt",
        r#"types :: native {
  File :: struct {
    fd: I64
  }

  expose { File }
}
"#,
    );
    write(
        &dir,
        "src/app.lt",
        r#"app :: package {
  types { File } :: use

  fd_of :: (file: File) -> I64 {
    file.fd
  }

  expose { fd_of }
}
"#,
    );

    let build = run(&dir, &["build", "-t", "ts", "src/app.lt"]);
    assert!(build.status.success(), "build failed: {}", stderr(&build));
    let types = std::fs::read_to_string(dir.join("out/ts/src/types.ts")).unwrap();
    assert!(types.contains("File"), "{types}");
    assert!(!dir.join("out/ts/src/types.impl.ts").exists());
    assert!(!stderr(&build).contains("provider"));
}

#[test]
fn rejects_escaping_result_path_without_touching_output() {
    let dir = temp_project("bad-result");
    write(&dir, "lt.toml", &basic_manifest(true));
    write(&dir, "src/fs.lt", FS_NATIVE);
    write(&dir, "src/app.lt", APP_IMPORTING_FS);
    write(
        &dir,
        "plugin.py",
        r#"import argparse, json, pathlib
parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
out = pathlib.Path(args.out)
(out / "result.json").write_text(json.dumps({"protocol_version": 1, "files": ["../escape.ts"]}))
"#,
    );
    write(&dir, "out/ts/sentinel.txt", "keep");
    let build = run(&dir, &["build", "-t", "ts", "src/app.lt"]);
    assert_eq!(build.status.code(), Some(1));
    let err = stderr(&build);
    assert!(err.contains("clean relative path"), "{err}");
    assert_eq!(
        std::fs::read_to_string(dir.join("out/ts/sentinel.txt")).unwrap(),
        "keep"
    );
    assert!(!dir.join("out/ts/src/fs.impl.ts").exists());
    assert!(!dir.join("out/ts/escape.ts").exists());
}

#[test]
fn reports_plugin_diagnostics_with_location_and_item() {
    let dir = temp_project("diagnostics");
    write(&dir, "lt.toml", &basic_manifest(true));
    write(&dir, "src/fs.lt", FS_NATIVE);
    write(&dir, "src/app.lt", APP_IMPORTING_FS);
    write(
        &dir,
        "plugin.py",
        r#"import argparse, json, pathlib
parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
out = pathlib.Path(args.out)
(out / "result.json").write_text(json.dumps({
    "protocol_version": 1,
    "files": [],
    "diagnostics": [{
        "code": "E001",
        "message": "unable to implement echo",
        "item": "echo",
    }],
}))
"#,
    );
    let build = run(&dir, &["build", "-t", "ts", "src/app.lt"]);
    assert_eq!(build.status.code(), Some(1));
    let err = stderr(&build);
    assert!(err.contains("E001"), "{err}");
    assert!(err.contains("unable to implement echo"), "{err}");
    assert!(err.contains("src/fs.lt:2:3"), "{err}");
    assert!(err.contains("echo"), "{err}");
}

#[test]
fn manifest_keys_must_name_existing_native_packages() {
    let dir = temp_project("manifest-key");
    write(
        &dir,
        "lt.toml",
        "[dependencies]\n\n[native.\"ghost\"]\nts = [\"python3\", \"plugin.py\"]\n",
    );
    write(
        &dir,
        "src/app.lt",
        "app :: package {\n  id :: (x: I64) -> I64 {\n    x\n  }\n\n  expose { id }\n}\n",
    );
    let check = run(&dir, &["check", "src/app.lt"]);
    assert_eq!(check.status.code(), Some(1));
    let err = stderr(&check);
    assert!(err.contains("does not name a native package"), "{err}");
    assert!(err.contains("ghost"), "{err}");
}

const ALL_TARGETS_PLUGIN: &str = r##"import argparse, json, pathlib

parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
contract = json.loads(pathlib.Path(args.contract).read_text())
out = pathlib.Path(args.out)
target = contract["target"]
functions = {entry["name"]: entry for entry in contract["functions"]}
echo = functions["echo"]
binding = {entry["name"]: entry for entry in contract["bindings"]}["ANSWER"]
arg = echo["params"][0]["target_type"]
ret = echo["ret"]["target_type"]
bind_ty = binding["target_type"]
impl = echo["impl_name"]
getter = binding["impl_name"]
if target == "ts":
    (out / "fs.impl.ts").write_text(
        f"export function {impl}(text: {arg}): {ret} {{ return text; }}\n"
        f"export function {getter}(): {bind_ty} {{ return 42n; }}\n"
    )
    files = ["fs.impl.ts"]
elif target == "py":
    (out / "fs_impl.py").write_text(
        f"def {impl}(text: {arg}) -> {ret}:\n    return text\n"
        f"def {getter}() -> {bind_ty}:\n    return 42\n"
    )
    files = ["fs_impl.py"]
elif target == "go":
    (out / "fs_impl.go").write_text(
        "package fs\n\nimport \"linguatungga/lt\"\n\n"
        f"func {impl}(text {arg}) {ret} {{ return text }}\n"
        f"func {getter}() {bind_ty} {{ return 42 }}\n"
    )
    files = ["fs_impl.go"]
elif target == "c":
    (out / "fs_impl.c").write_text(
        "#include \"lt_api.h\"\n"
        f"{ret} {impl}({arg} text) {{ return text; }}\n"
        f"{bind_ty} {getter}(void) {{ return 42; }}\n"
    )
    files = ["fs_impl.c"]
else:
    (out / "fs_impl.rs").write_text(
        f"pub fn {impl}(text: {arg}) -> {ret} {{ text }}\n"
        f"pub fn {getter}() -> {bind_ty} {{ 42 }}\n"
    )
    files = ["fs_impl.rs"]
(out / "result.json").write_text(json.dumps({"protocol_version": 1, "files": files}))
"##;

#[test]
fn builds_native_package_for_all_five_targets() {
    let dir = temp_project("all-targets");
    write(
        &dir,
        "lt.toml",
        r#"[dependencies]

[native."fs"]
ts = ["python3", "plugin.py"]
py = ["python3", "plugin.py"]
go = ["python3", "plugin.py"]
c = ["python3", "plugin.py"]
rs = ["python3", "plugin.py"]
"#,
    );
    write(&dir, "src/fs.lt", FS_NATIVE);
    write(
        &dir,
        "src/app.lt",
        r#"app :: package {
  expect, json :: use "std"
  fs :: use

  greet :: (name: Utf8) -> Utf8 {
    fs.echo(name)
  }

  encoded :: () -> Utf8 {
    match json.parse("1") {
      Ok(value) => json.stringify(value)
      Err(e) => ""
    }
  }

  smoke :: test {
    expect.eq(fs.echo("hi"), "hi")
    expect.eq(fs.ANSWER, 42)
  }

  expose { encoded, greet }
}
"#,
    );
    write(&dir, "plugin.py", ALL_TARGETS_PLUGIN);

    for target in ["ts", "py", "go", "c", "rs"] {
        let build = run(&dir, &["build", "-t", target, "src/app.lt"]);
        assert!(
            build.status.success(),
            "{target} build failed: {}",
            stderr(&build)
        );
    }

    let ts_wrapper = std::fs::read_to_string(dir.join("out/ts/src/fs.ts")).unwrap();
    assert!(
        ts_wrapper.contains("__lt_native_impl.__lt_native_fs_echo"),
        "{ts_wrapper}"
    );
    assert!(
        ts_wrapper.contains("__lt_native_impl.__lt_native_get_fs_ANSWER"),
        "{ts_wrapper}"
    );
    assert!(dir.join("out/ts/src/fs.impl.ts").is_file());

    let py_wrapper = std::fs::read_to_string(dir.join("out/py/gen/fs.py")).unwrap();
    assert!(
        py_wrapper.contains("__lt_native_impl.__lt_native_fs_echo"),
        "{py_wrapper}"
    );
    assert!(
        py_wrapper.contains("__lt_native_impl.__lt_native_get_fs_ANSWER"),
        "{py_wrapper}"
    );
    assert!(dir.join("out/py/gen/fs_impl.py").is_file());

    let go_wrapper = std::fs::read_to_string(dir.join("out/go/gen/fs/fs.go")).unwrap();
    assert!(go_wrapper.contains("__lt_native_fs_echo("), "{go_wrapper}");
    assert!(
        go_wrapper.contains("__lt_native_get_fs_ANSWER("),
        "{go_wrapper}"
    );
    assert!(dir.join("out/go/gen/fs/fs_impl.go").is_file());

    let c_header = std::fs::read_to_string(dir.join("out/c/lt_api.h")).unwrap();
    assert!(
        c_header.contains("extern lt_utf8 __lt_native_fs_echo"),
        "{c_header}"
    );
    assert!(
        c_header.contains("extern int64_t __lt_native_get_fs_ANSWER"),
        "{c_header}"
    );
    let c_gen = std::fs::read_to_string(dir.join("out/c/lt_gen.c")).unwrap();
    assert!(c_gen.contains("__lt_native_fs_echo("), "{c_gen}");
    assert!(dir.join("out/c/gen/fs/fs_impl.c").is_file());
    let c_makefile = std::fs::read_to_string(dir.join("out/c/Makefile")).unwrap();
    assert!(
        c_makefile.contains("gen/fs/fs_impl.c"),
        "Makefile must compile plugin C sources:\n{c_makefile}"
    );
    assert!(
        c_makefile.contains("lt_json.c"),
        "Makefile must keep runtime domains such as json:\n{c_makefile}"
    );
    if Command::new("make").arg("--version").output().is_ok() {
        let make = Command::new("make")
            .current_dir(dir.join("out/c"))
            .output()
            .expect("make");
        assert!(
            make.status.success(),
            "make failed: {}",
            String::from_utf8_lossy(&make.stderr)
        );
        if let Ok(nm) = Command::new("nm")
            .arg("liblt.a")
            .current_dir(dir.join("out/c"))
            .output()
        {
            let symbols = String::from_utf8_lossy(&nm.stdout);
            assert!(
                symbols.lines().any(|line| {
                    line.contains("__lt_native_fs_echo") && !line.trim_start().starts_with('U')
                }),
                "plugin symbol missing from liblt.a:\n{symbols}"
            );
        }
    }

    let rust_lib = std::fs::read_to_string(dir.join("out/rs/src/lib.rs")).unwrap();
    assert!(rust_lib.contains("include!(\"fs_impl.rs\");"), "{rust_lib}");
    assert!(rust_lib.contains("__lt_native_fs_echo("), "{rust_lib}");
    assert!(dir.join("out/rs/src/fs_impl.rs").is_file());

    // Python output is executable directly: exercise the wrapper/impl and
    // the immutable binding getter through CPython.
    let py_run = Command::new("python3")
        .args([
            "-c",
            "import gen.app as app, gen.fs as fs; assert app._lt_app_greet('hi') == 'hi'; assert fs._lt_fs_ANSWER == 42",
        ])
        .current_dir(dir.join("out/py"))
        .output()
        .expect("python3");
    assert!(
        py_run.status.success(),
        "python output failed: {}",
        String::from_utf8_lossy(&py_run.stderr)
    );
}

const ORDER_PLUGIN: &str = r##"import argparse, json, pathlib

parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
contract = json.loads(pathlib.Path(args.contract).read_text())
package = contract["package"]["name"]
out = pathlib.Path(args.out)
with pathlib.Path("invocations.log").open("a") as log:
    log.write(package + "\n")
if package == "fs":
    imported = {entry["package"] for entry in contract["imports"]}
    assert imported == {"base", "util"}, contract["imports"]
    assert all(entry["target_module"] for entry in contract["imports"]), contract["imports"]
    assert any(entry["package"] == "util" and entry["target_module"] == "./util" for entry in contract["imports"]), contract["imports"]
    assert any(
        entry["package"] == "util"
        and entry["items"] == [{"name": "Extra", "binding": "Extra", "is_export": False}]
        for entry in contract["imports"]
    ), contract["imports"]
functions = {entry["name"]: entry for entry in contract["functions"]}
echo = functions.get("echo") or next(iter(functions.values()))
impl = echo["impl_name"]
arg = echo["params"][0]["target_type"]
ret = echo["ret"]["target_type"]
(out / f"{package}_impl.ts").write_text(
    f"export function {impl}(text: {arg}): {ret} {{ return text; }}\n"
)
(out / "result.json").write_text(
    json.dumps({"protocol_version": 1, "files": [f"{package}_impl.ts"]})
)
"##;

#[test]
fn native_package_imports_ordinary_and_native_in_topological_order() {
    let dir = temp_project("imports-order");
    write(
        &dir,
        "lt.toml",
        r#"[dependencies]

[native."base"]
ts = ["python3", "plugin.py"]

[native."fs"]
ts = ["python3", "plugin.py"]
"#,
    );
    write(
        &dir,
        "src/base.lt",
        r#"base :: native {
  Tag :: struct {
    name: Utf8
  }

  make :: (name: Utf8) -> Tag

  expose { Tag, make }
}
"#,
    );
    write(
        &dir,
        "src/util.lt",
        r#"util :: package {
  Extra :: struct {
    label: Utf8
  }

  shout :: (text: Utf8) -> Utf8 {
    text
  }

  expose { Extra, shout }
}
"#,
    );
    write(
        &dir,
        "src/fs.lt",
        r#"fs :: native {
  base :: use
  util { Extra } :: use

  PairInfo :: struct {
    tag: base.Tag
    extra: Extra
  }

  echo :: (text: Utf8) -> Utf8

  expose { PairInfo, echo }
}
"#,
    );
    write(
        &dir,
        "src/app.lt",
        "app :: package {\n  fs :: use\n\n  run :: (text: Utf8) -> Utf8 {\n    fs.echo(text)\n  }\n\n  expose { run }\n}\n",
    );
    write(&dir, "plugin.py", ORDER_PLUGIN);

    let build = run(&dir, &["build", "-t", "ts", "src/app.lt"]);
    assert!(build.status.success(), "build failed: {}", stderr(&build));
    let log = std::fs::read_to_string(dir.join("invocations.log")).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines, vec!["base", "fs"]);
    assert!(dir.join("out/ts/src/base_impl.ts").is_file());
    assert!(dir.join("out/ts/src/fs_impl.ts").is_file());
    assert!(dir.join("out/ts/src/util.ts").is_file());
}

#[test]
fn native_api_proxy_runs_under_c() {
    if Command::new("cc").arg("--version").output().is_err() {
        return;
    }
    let dir = temp_project("api-c");
    write(
        &dir,
        "lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nc = [\"python3\", \"plugin.py\"]\n",
    );
    write(
        &dir,
        "src/fs.lt",
        "fs :: native {\n  shout :: api (text: Utf8) -> Utf8\n\n  expose { shout }\n}\n",
    );
    write(
        &dir,
        "src/app.lt",
        r#"app :: package {
  expect :: use "std"
  fs :: use

  smoke :: test {
    expect.eq(fs.shout("hi"), "hi")
  }
}
"#,
    );
    write(
        &dir,
        "plugin.py",
        r##"import argparse, json, pathlib
parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
contract = json.loads(pathlib.Path(args.contract).read_text())
out = pathlib.Path(args.out)
function = contract["functions"][0]
arg = function["params"][0]["target_type"]
ret = function["ret"]["target_type"]
impl = function["impl_name"]
(out / "fs_impl.c").write_text(
    "#include \"lt_api.h\"\n"
    f"{ret} {impl}({arg} text) {{ return text; }}\n"
)
(out / "result.json").write_text(
    json.dumps({"protocol_version": 1, "files": ["fs_impl.c"]})
)
"##,
    );
    let test = run(&dir, &["test", "-t", "c", "--run", "src/app.lt"]);
    assert!(
        test.status.success(),
        "C api wrapper test failed: {}",
        stderr(&test)
    );
}

#[test]
fn provider_keys_for_other_project_packages_do_not_break_single_entry() {
    let dir = temp_project("multi-entry");
    write(
        &dir,
        "lt.toml",
        r#"[dependencies]

[native."fs"]
ts = ["python3", "plugin.py"]

[native."net"]
ts = ["python3", "plugin.py"]
"#,
    );
    write(&dir, "src/fs.lt", FS_NATIVE);
    write(
        &dir,
        "src/net.lt",
        "net :: native {\n  fetch :: (url: Utf8) -> Utf8\n\n  expose { fetch }\n}\n",
    );
    write(&dir, "src/app.lt", APP_IMPORTING_FS);
    write(&dir, "plugin.py", CANARY_PLUGIN);

    for entry in ["src/app.lt", "src/fs.lt", "src/net.lt"] {
        let check = run(&dir, &["check", entry]);
        assert!(
            check.status.success(),
            "check {entry} failed: {}",
            stderr(&check)
        );
    }
    assert!(!dir.join("plugin-ran").exists());
}

#[test]
fn dependency_native_table_is_ignored() {
    let dir = temp_project("dep-native-ignored");
    write(
        &dir,
        "lt.toml",
        "[dependencies]\ndep = { path = \"dep\" }\n",
    );
    write(
        &dir,
        "src/app.lt",
        r#"app :: package {
  dep { value } :: use "dep"

  run :: () -> I64 {
    value()
  }

  expose { run }
}
"#,
    );
    write(
        &dir,
        "dep/lt.toml",
        "[native.\"dep\"]\njs = [\"definitely-not-a-target\"]\n",
    );
    write(
        &dir,
        "dep/src/dep.lt",
        "dep :: package {\n  value :: () -> I64 {\n    1\n  }\n\n  expose { value }\n}\n",
    );
    let check = run(&dir, &["check", "src/app.lt"]);
    assert!(
        check.status.success(),
        "dependency [native] should be ignored: {}",
        stderr(&check)
    );
}

#[test]
fn go_native_contract_type_names_match_emitter() {
    let dir = temp_project("go-contract-types");
    write(
        &dir,
        "lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\ngo = [\"python3\", \"plugin.py\"]\n",
    );
    write(
        &dir,
        "src/fs.lt",
        r#"fs :: native {
  Tag :: struct {
    name: Utf8
  }

  make :: (name: Utf8) -> Tag

  expose { Tag, make }
}
"#,
    );
    write(
        &dir,
        "plugin.py",
        r##"import argparse, json, pathlib
parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
contract = json.loads(pathlib.Path(args.contract).read_text())
types = {entry["name"]: entry for entry in contract["types"]}
assert types["Tag"]["target_name"] == "Lt_FsTag", types
function = contract["functions"][0]
assert function["ret"]["target_type"] == "Lt_FsTag", function
out = pathlib.Path(args.out)
out.joinpath("fs_impl.go").write_text(
    "package fs\n\nimport \"linguatungga/lt\"\n\n"
    f"func {function['impl_name']}(name lt.Utf8) Lt_FsTag {{ return Lt_FsTag{{}} }}\n"
)
out.joinpath("result.json").write_text(
    json.dumps({"protocol_version": 1, "files": ["fs_impl.go"]})
)
"##,
    );
    let build = run(&dir, &["build", "-t", "go", "src/fs.lt"]);
    assert!(
        build.status.success(),
        "go build failed: {}",
        stderr(&build)
    );
    assert!(dir.join("out/go/gen/fs/fs_impl.go").is_file());
}

#[test]
fn c_usage_program_links_with_library() {
    if Command::new("make").arg("--version").output().is_err()
        || Command::new("cc").arg("--version").output().is_err()
    {
        return;
    }
    let dir = temp_project("c-usage");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(
        &dir,
        "src/app.lt",
        "app :: package {\n  expect :: use \"std\"\n  smoke :: test {\n    expect.eq(1, 1)\n  }\n}\n",
    );
    let emit = run(&dir, &["test", "-t", "c", "--usage", "src/app.lt"]);
    assert!(emit.status.success(), "emit failed: {}", stderr(&emit));
    let make = Command::new("make")
        .current_dir(dir.join("out/c"))
        .output()
        .expect("make");
    assert!(
        make.status.success(),
        "make failed: {}",
        String::from_utf8_lossy(&make.stderr)
    );
    let compile = Command::new("cc")
        .args([
            "-std=c11",
            "-I.",
            "usage/app.c",
            "liblt.a",
            "-lm",
            "-o",
            "usage_check",
        ])
        .current_dir(dir.join("out/c"))
        .output()
        .expect("cc");
    assert!(
        compile.status.success(),
        "usage link failed: {}\n{}",
        String::from_utf8_lossy(&compile.stderr),
        String::from_utf8_lossy(&compile.stdout)
    );
    let run_bin = Command::new("./usage_check")
        .current_dir(dir.join("out/c"))
        .output()
        .expect("run usage");
    assert!(
        run_bin.status.success(),
        "usage run failed: {}",
        String::from_utf8_lossy(&run_bin.stderr)
    );
}

#[test]
fn root_scan_skips_symlink_loops_and_nested_manifests() {
    let dir = temp_project("symlink-scan");
    write(&dir, "lt.toml", &basic_manifest(true));
    write(&dir, "src/fs.lt", FS_NATIVE);
    write(&dir, "src/app.lt", APP_IMPORTING_FS);
    std::os::unix::fs::symlink(".", dir.join("self-loop")).unwrap();
    let check = run(&dir, &["check", "src/fs.lt"]);
    assert!(
        check.status.success(),
        "check with symlink loop failed: {}",
        stderr(&check)
    );

    let nested = temp_project("nested-manifest");
    write(
        &nested,
        "lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"plugin.py\"]\n",
    );
    write(
        &nested,
        "src/app.lt",
        "app :: package {\n  id :: (x: I64) -> I64 {\n    x\n  }\n\n  expose { id }\n}\n",
    );
    write(&nested, "dep/lt.toml", "[package]\nname = \"dep\"\n");
    write(&nested, "dep/src/fs.lt", FS_NATIVE);
    let check = run(&nested, &["check", "src/app.lt"]);
    assert_eq!(check.status.code(), Some(1));
    let err = stderr(&check);
    assert!(err.contains("does not name a native package"), "{err}");
}

#[test]
fn python_plugin_can_import_wrapper_types_at_runtime() {
    let dir = temp_project("py-circular");
    write(
        &dir,
        "lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\npy = [\"python3\", \"plugin.py\"]\n",
    );
    write(
        &dir,
        "src/fs.lt",
        r#"fs :: native {
  Tag :: struct {
    name: Utf8
  }

  echo :: (tag: Tag) -> Tag

  expose { Tag, echo }
}
"#,
    );
    write(
        &dir,
        "plugin.py",
        r##"import argparse, json, pathlib
parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
contract = json.loads(pathlib.Path(args.contract).read_text())
function = contract["functions"][0]
arg = function["params"][0]["target_type"]
ret = function["ret"]["target_type"]
impl = function["impl_name"]
out = pathlib.Path(args.out)
out.joinpath("fs_impl.py").write_text(
    "from __future__ import annotations\n"
    f"from .fs import {arg}\n\n"
    f"def {impl}(tag: {arg}) -> {ret}:\n"
    "    return tag\n"
)
out.joinpath("result.json").write_text(
    json.dumps({"protocol_version": 1, "files": ["fs_impl.py"]})
)
"##,
    );
    let build = run(&dir, &["build", "-t", "py", "src/fs.lt"]);
    assert!(
        build.status.success(),
        "py build failed: {}",
        stderr(&build)
    );
    let run_py = Command::new("python3")
        .args([
            "-c",
            "import gen.fs as fs; t = fs._lt_fs_Tag(name='x'); assert fs._lt_fs_echo(t) == t",
        ])
        .current_dir(dir.join("out/py"))
        .output()
        .expect("python3");
    assert!(
        run_py.status.success(),
        "python wrapper import failed: {}",
        String::from_utf8_lossy(&run_py.stderr)
    );
}

#[test]
fn dependency_native_key_must_name_a_native_package_even_when_not_imported() {
    let dir = temp_project("dep-native-ghost");
    write(
        &dir,
        "lt.toml",
        "[dependencies]\ndep = { path = \"dep\" }\n\n[native.\"dep/ghost\"]\nts = [\"python3\", \"plugin.py\"]\n",
    );
    write(
        &dir,
        "src/app.lt",
        "app :: package {\n  id :: (x: I64) -> I64 {\n    x\n  }\n\n  expose { id }\n}\n",
    );
    write(
        &dir,
        "dep/lt.toml",
        "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nlicense = \"MIT\"\n",
    );
    write(
        &dir,
        "dep/src/dep.lt",
        "dep :: native {\n  value :: () -> I64\n\n  expose { value }\n}\n",
    );
    let check = run(&dir, &["check", "src/app.lt"]);
    assert_eq!(check.status.code(), Some(1));
    let err = stderr(&check);
    assert!(
        err.contains("does not name a native package in dependency"),
        "{err}"
    );
    assert!(err.contains("dep/ghost"), "{err}");
}

#[test]
fn dependency_native_key_accepts_a_declared_native_package_without_import() {
    let dir = temp_project("dep-native-ok");
    write(
        &dir,
        "lt.toml",
        "[dependencies]\ndep = { path = \"dep\" }\n\n[native.\"dep/dep\"]\nts = [\"python3\", \"plugin.py\"]\n",
    );
    write(
        &dir,
        "src/app.lt",
        "app :: package {\n  id :: (x: I64) -> I64 {\n    x\n  }\n\n  expose { id }\n}\n",
    );
    write(
        &dir,
        "dep/lt.toml",
        "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nlicense = \"MIT\"\n",
    );
    write(
        &dir,
        "dep/src/dep.lt",
        "dep :: native {\n  value :: () -> I64\n\n  expose { value }\n}\n",
    );
    let check = run(&dir, &["check", "src/app.lt"]);
    assert!(check.status.success(), "check failed: {}", stderr(&check));
}

#[test]
fn go_hidden_plugin_filename_cannot_overwrite_the_wrapper() {
    let dir = temp_project("go-hidden-plugin");
    write(
        &dir,
        "lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\ngo = [\"python3\", \"plugin.py\"]\n",
    );
    write(&dir, "src/fs.lt", FS_NATIVE);
    write(&dir, "src/app.lt", APP_IMPORTING_FS);
    write(
        &dir,
        "plugin.py",
        r#"import argparse, json, pathlib
p = argparse.ArgumentParser()
p.add_argument("--contract")
p.add_argument("--out")
args = p.parse_args()
out = pathlib.Path(args.out)
out.joinpath("_fs.go").write_text("package fs\n// CLOBBERED\n")
out.joinpath("result.json").write_text(json.dumps({"protocol_version": 1, "files": ["_fs.go"]}))
"#,
    );
    let build = run(&dir, &["build", "-t", "go", "src/app.lt"]);
    assert_eq!(build.status.code(), Some(1), "{build:?}");
    let err = stderr(&build);
    assert!(err.contains("collides"), "{err}");
    assert!(
        !dir.join("out/go/gen/fs/fs.go").exists() || {
            let text = std::fs::read_to_string(dir.join("out/go/gen/fs/fs.go")).unwrap_or_default();
            !text.contains("CLOBBERED")
        }
    );
}
