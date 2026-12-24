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
        "lt-native-dep-{tag}-{}-{}",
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

const FS_NATIVE: &str = r#"fs :: native {
  export echo :: (text: Utf8) -> Utf8
}
"#;

const APP_IMPORTING_FS: &str = r#"app :: package {
  fs { echo } :: import from "dep"

  export greet :: (name: Utf8) -> Utf8 {
    fs.echo(name)
  }
}
"#;

const DEP_PLUGIN: &str = r#"import argparse, json, pathlib

parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
contract = json.loads(pathlib.Path(args.contract).read_text())
assert contract["package"]["dependency_key"] == "dep", contract
assert contract["package"]["is_root"] is False, contract
assert pathlib.Path.cwd().resolve() == pathlib.Path(__file__).resolve().parent.parent
function = contract["functions"][0]
out = pathlib.Path(args.out)
(out / "fs.impl.ts").write_text(
    f"export function {function['impl_name']}(text: string): string {{ return 'dep:' + text; }}\n"
)
(out / "result.json").write_text(json.dumps({"protocol_version": 1, "files": ["fs.impl.ts"]}))
"#;

fn write_dependency(dir: &Path, manifest: &str) {
    write(dir, "dep/lt.toml", manifest);
    write(dir, "dep/src/fs.lt", FS_NATIVE);
    write(dir, "dep/native/plugin.py", DEP_PLUGIN);
}

#[test]
fn add_syncs_dependency_native_provider_and_build_runs_from_dependency_root() {
    let dir = temp_project("add");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(&dir, "src/app.lt", APP_IMPORTING_FS);
    write_dependency(
        &dir,
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
    );

    let add = run(&dir, &["add", "dep", "--path", "dep"]);
    assert!(add.status.success(), "add failed: {}", stderr(&add));
    let manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(manifest.contains("[native.\"dep/fs\"]"), "{manifest}");
    assert!(manifest.contains("managed = true"), "{manifest}");
    assert!(manifest.contains("cwd = \"dependency\""), "{manifest}");

    let build = run(&dir, &["build", "-t", "ts", "src/app.lt"]);
    assert!(build.status.success(), "build failed: {}", stderr(&build));
    let impl_file =
        std::fs::read_to_string(dir.join("out/ts/src/_deps/dep/src/fs.impl.ts")).unwrap();
    assert!(impl_file.contains("dep:"), "{impl_file}");
}

#[test]
fn update_refreshes_managed_entries_and_preserves_manual_overrides() {
    let dir = temp_project("update");
    write(
        &dir,
        "lt.toml",
        "[dependencies]\n\n[native.\"dep/fs\"]\npy = [\"python3\", \"manual.py\"]\n",
    );
    write(&dir, "src/app.lt", APP_IMPORTING_FS);
    write_dependency(
        &dir,
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\"]\npy = [\"python3\", \"native/plugin.py\"]\ngo = [\"python3\", \"native/plugin.py\"]\n",
    );

    let add = run(&dir, &["add", "dep", "--path", "dep"]);
    assert!(add.status.success(), "add failed: {}", stderr(&add));
    let manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(
        manifest.contains("py = [\"python3\", \"manual.py\"]"),
        "{manifest}"
    );
    assert!(manifest.contains("managed = true"), "{manifest}");

    write(
        &dir,
        "dep/lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\", \"--flag\"]\n",
    );
    let update = run(&dir, &["update", "dep"]);
    assert!(
        update.status.success(),
        "update failed: {}",
        stderr(&update)
    );
    let manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(manifest.contains("--flag"), "{manifest}");
    assert!(
        manifest.contains("py = [\"python3\", \"manual.py\"]"),
        "{manifest}"
    );
    assert!(
        !manifest.contains("go ="),
        "stale managed target must be removed: {manifest}"
    );

    let remove = run(&dir, &["remove", "dep"]);
    assert!(
        remove.status.success(),
        "remove failed: {}",
        stderr(&remove)
    );
    let manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(!manifest.contains("[native"), "{manifest}");
}

#[test]
fn add_rejects_malformed_or_unknown_dependency_native_declarations_without_writes() {
    let dir = temp_project("bad-dep");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(&dir, "src/app.lt", APP_IMPORTING_FS);
    write(
        &dir,
        "dep/lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\njs = [\"node\", \"native/plugin.py\"]\n",
    );
    write(&dir, "dep/src/fs.lt", FS_NATIVE);
    let before = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    let add = run(&dir, &["add", "dep", "--path", "dep"]);
    assert_eq!(
        add.status.code(),
        Some(1),
        "add should fail: {}",
        stderr(&add)
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
        before
    );
    assert!(!dir.join("lt.lock").exists());

    write(
        &dir,
        "dep/lt.toml",
        "[dependencies]\n\n[native.\"ghost\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
    );
    let add = run(&dir, &["add", "dep", "--path", "dep"]);
    assert_eq!(
        add.status.code(),
        Some(1),
        "add should fail: {}",
        stderr(&add)
    );
    let err = stderr(&add);
    assert!(err.contains("ghost") || err.contains("native"), "{err}");
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
        before
    );
}

#[test]
fn workspace_member_add_writes_provider_to_root_manifest() {
    let dir = temp_project("workspace");
    write(
        &dir,
        "lt.toml",
        "[workspace]\nmembers = [\"app\"]\n\n[dependencies]\n",
    );
    write(&dir, "app/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "app/src/app.lt",
        "app :: package {\n  export id :: (x: I64) -> I64 {\n    x\n  }\n}\n",
    );
    write_dependency(
        &dir,
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
    );

    let add = run(&dir.join("app"), &["add", "dep", "--path", "../dep"]);
    assert!(add.status.success(), "add failed: {}", stderr(&add));
    let app_manifest = std::fs::read_to_string(dir.join("app/lt.toml")).unwrap();
    assert!(app_manifest.contains("dep ="), "{app_manifest}");
    let root_manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(
        root_manifest.contains("[native.\"dep/fs\"]"),
        "{root_manifest}"
    );
}
