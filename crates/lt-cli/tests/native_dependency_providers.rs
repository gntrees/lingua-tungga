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
  echo :: (text: Utf8) -> Utf8

  expose { echo }
}
"#;

const APP_IMPORTING_FS: &str = r#"app :: package {
  fs { echo } :: use "dep"

  greet :: (name: Utf8) -> Utf8 {
    fs.echo(name)
  }

  expose { greet }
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
        "app :: package {\n  id :: (x: I64) -> I64 {\n    x\n  }\n\n  expose { id }\n}\n",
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

fn run_env(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut command = Command::new(bin());
    command.args(args).current_dir(dir);
    for (key, value) in envs {
        command.env(key, value);
    }
    command.output().expect("run lt")
}

const APP_IMPORTING_FS_AS_DEP: &str = r#"app :: package {
  fs { echo } :: use "{%KEY%}"

  greet :: (name: Utf8) -> Utf8 {
    fs.echo(name)
  }

  expose { greet }
}
"#;

fn app_importing_fs_from(key: &str) -> String {
    APP_IMPORTING_FS_AS_DEP.replace("{%KEY%}", key)
}

const TRANSITIVE_MID: &str = r#"mid :: package {
  deep { ping } :: use "dep"

  via :: (x: Utf8) -> Utf8 {
    deep.ping(x)
  }

  expose { via }
}
"#;

const TRANSITIVE_DEEP: &str = r#"deep :: native {
  ping :: (x: Utf8) -> Utf8

  expose { ping }
}
"#;

const TRANSITIVE_APP: &str = r#"app :: package {
  mid { via } :: use "mid"

  run :: (x: Utf8) -> Utf8 {
    mid.via(x)
  }

  expose { run }
}
"#;

const CANARY_PROVIDER: &str = r#"import pathlib
pathlib.Path("dependency-provider-ran").write_text("yes")
raise SystemExit(1)
"#;

#[test]
fn update_failure_on_malformed_dependency_declaration_rolls_back_manifest_and_lock() {
    let dir = temp_project("update-rollback");
    write(&dir, "lt.toml", "[dependencies]\n");
    for key in ["a", "b"] {
        write(
            &dir,
            &format!("{key}/lt.toml"),
            "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
        );
        write(&dir, &format!("{key}/src/fs.lt"), FS_NATIVE);
    }

    for key in ["a", "b"] {
        let add = run(&dir, &["add", key, "--path", key]);
        assert!(add.status.success(), "add {key} failed: {}", stderr(&add));
    }
    let manifest_before = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    let lock_before = std::fs::read_to_string(dir.join("lt.lock")).unwrap();
    assert!(
        manifest_before.contains("[native.\"a/fs\"]"),
        "{manifest_before}"
    );
    assert!(
        manifest_before.contains("[native.\"b/fs\"]"),
        "{manifest_before}"
    );

    let malformed = [
        (
            "invalid-target",
            "[dependencies]\n\n[native.\"fs\"]\njs = [\"node\", \"native/plugin.py\"]\n",
        ),
        (
            "invalid-argv",
            "[dependencies]\n\n[native.\"fs\"]\nts = []\n",
        ),
        (
            "unknown-package",
            "[dependencies]\n\n[native.\"ghost\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
        ),
    ];
    for (tag, content) in malformed {
        write(&dir, "b/lt.toml", content);
        let update = run(&dir, &["update", "b"]);
        assert_eq!(
            update.status.code(),
            Some(1),
            "{tag}: update b should fail: {}",
            stderr(&update)
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
            manifest_before,
            "{tag}: update b must leave lt.toml unchanged"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("lt.lock")).unwrap(),
            lock_before,
            "{tag}: update b must leave lt.lock unchanged"
        );

        let update_all = run(&dir, &["update", "--all"]);
        assert_eq!(
            update_all.status.code(),
            Some(1),
            "{tag}: update --all should fail: {}",
            stderr(&update_all)
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
            manifest_before,
            "{tag}: update --all must leave lt.toml unchanged"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("lt.lock")).unwrap(),
            lock_before,
            "{tag}: update --all must leave lt.lock unchanged"
        );
    }

    // A valid declaration change in `a` must not be partially applied when
    // `b` fails during `--all`.
    write(
        &dir,
        "a/lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\", \"--fresh\"]\n",
    );
    write(
        &dir,
        "b/lt.toml",
        "[dependencies]\n\n[native.\"ghost\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
    );
    let update_all = run(&dir, &["update", "--all"]);
    assert_eq!(update_all.status.code(), Some(1));
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
        manifest_before
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.lock")).unwrap(),
        lock_before
    );
    assert!(!std::fs::read_to_string(dir.join("lt.toml"))
        .unwrap()
        .contains("--fresh"));

    // Once the broken dependency is fixed, the same update applies both.
    write(
        &dir,
        "b/lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\", \"--b-fresh\"]\n",
    );
    let update_all = run(&dir, &["update", "--all"]);
    assert!(
        update_all.status.success(),
        "update --all after fix failed: {}",
        stderr(&update_all)
    );
    let manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(manifest.contains("--fresh"), "{manifest}");
    assert!(manifest.contains("--b-fresh"), "{manifest}");
}

#[test]
fn update_key_scopes_refresh_to_target_dependency_and_preserves_manual_entries() {
    let dir = temp_project("update-scope");
    write(
        &dir,
        "lt.toml",
        "[native.\"a/fs\"]\npy = [\"python3\", \"manual.py\"]\n\n[dependencies]\n",
    );
    for (key, prefix) in [("a", "plugin-a"), ("b", "plugin-b")] {
        write(
            &dir,
            &format!("{key}/lt.toml"),
            &format!("[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"{prefix}-v1.py\"]\n"),
        );
        write(&dir, &format!("{key}/src/fs.lt"), FS_NATIVE);
    }
    for key in ["a", "b"] {
        let add = run(&dir, &["add", key, "--path", key]);
        assert!(add.status.success(), "add {key} failed: {}", stderr(&add));
    }
    let after_add = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(after_add.contains("plugin-a-v1.py"), "{after_add}");
    assert!(after_add.contains("plugin-b-v1.py"), "{after_add}");
    assert!(
        after_add.contains("py = [\"python3\", \"manual.py\"]"),
        "{after_add}"
    );

    write(
        &dir,
        "a/lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"plugin-a-v2.py\"]\n",
    );
    let update = run(&dir, &["update", "a"]);
    assert!(
        update.status.success(),
        "update a failed: {}",
        stderr(&update)
    );
    let after_update_a = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(
        after_update_a.contains("plugin-a-v2.py"),
        "{after_update_a}"
    );
    assert!(
        !after_update_a.contains("plugin-a-v1.py"),
        "{after_update_a}"
    );
    assert!(
        after_update_a.contains("plugin-b-v1.py"),
        "update a must not refresh b: {after_update_a}"
    );
    assert!(
        after_update_a.contains("py = [\"python3\", \"manual.py\"]"),
        "{after_update_a}"
    );

    write(
        &dir,
        "b/lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"plugin-b-v2.py\"]\n",
    );
    let update_all = run(&dir, &["update", "--all"]);
    assert!(
        update_all.status.success(),
        "update --all failed: {}",
        stderr(&update_all)
    );
    let after_update_all = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(
        after_update_all.contains("plugin-a-v2.py"),
        "{after_update_all}"
    );
    assert!(
        after_update_all.contains("plugin-b-v2.py"),
        "{after_update_all}"
    );
    assert!(
        after_update_all.contains("py = [\"python3\", \"manual.py\"]"),
        "{after_update_all}"
    );
}

#[test]
fn transitive_native_dependency_reports_actionable_error_without_running_provider() {
    let dir = temp_project("transitive");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(&dir, "src/app.lt", TRANSITIVE_APP);
    write(
        &dir,
        "mid/lt.toml",
        "[dependencies]\ndep = { path = \"dep\" }\n",
    );
    write(&dir, "mid/src/mid.lt", TRANSITIVE_MID);
    write(
        &dir,
        "mid/dep/lt.toml",
        "[dependencies]\n\n[native.\"deep\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
    );
    write(&dir, "mid/dep/src/deep.lt", TRANSITIVE_DEEP);
    write(&dir, "mid/dep/native/plugin.py", CANARY_PROVIDER);

    let add = run(&dir, &["add", "mid", "--path", "mid"]);
    assert!(add.status.success(), "add mid failed: {}", stderr(&add));

    let build = run(&dir, &["build", "-t", "ts", "src/app.lt"]);
    assert_eq!(
        build.status.code(),
        Some(1),
        "transitive native dependency must fail build: {}",
        stderr(&build)
    );
    let err = stderr(&build);
    assert!(err.contains("transitive"), "{err}");
    assert!(
        err.contains("directly") || err.contains("direct dependency"),
        "{err}"
    );
    assert!(err.contains("target `ts`"), "{err}");
    assert!(
        !err.contains("[native.\"mid/dep/deep\"]"),
        "must not suggest an unparseable three-segment key: {err}"
    );
    assert!(
        !dir.join("dependency-provider-ran").exists()
            && !dir.join("mid/dep/dependency-provider-ran").exists(),
        "no provider may run for a transitive dependency"
    );
}

const REGISTRY_PLUGIN: &str = r#"import argparse, json, pathlib

parser = argparse.ArgumentParser()
parser.add_argument("--contract")
parser.add_argument("--out")
args = parser.parse_args()
contract = json.loads(pathlib.Path(args.contract).read_text())
assert contract["package"]["dependency_key"] == "fs", contract
assert contract["package"]["dependency"] == "fs", contract
assert contract["package"]["is_root"] is False, contract
assert (
    pathlib.Path.cwd().resolve()
    == pathlib.Path(__file__).resolve().parent.parent
), (pathlib.Path.cwd(), pathlib.Path(__file__).resolve())
function = contract["functions"][0]
out = pathlib.Path(args.out)
(out / "fs.impl.ts").write_text(
    f"export function {function['impl_name']}(text: string): string {{ return 'registry:' + text; }}\n"
)
(out / "result.json").write_text(
    json.dumps({"protocol_version": 1, "files": ["fs.impl.ts"]})
)
"#;

#[test]
fn registry_dependency_with_native_plugin_syncs_provider_and_builds_from_dependency_root() {
    let dir = temp_project("registry-native");
    let registry = dir.join("registry");
    std::fs::create_dir_all(registry.join("fs")).unwrap();
    let archive = lt_pkg::registry::build_archive(&[
        (
            "lt.toml".to_string(),
            b"[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\"]\n"
                .to_vec(),
        ),
        ("src/fs.lt".to_string(), FS_NATIVE.as_bytes().to_vec()),
        (
            "native/plugin.py".to_string(),
            REGISTRY_PLUGIN.as_bytes().to_vec(),
        ),
    ])
    .unwrap();
    let checksum = lt_pkg::sha256_hex(&archive);
    std::fs::write(registry.join("fs/1.0.0.tar.gz"), &archive).unwrap();
    let index = lt_pkg::registry::IndexFile {
        format: 1,
        name: "fs".to_string(),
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
        registry.join("fs.json"),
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
    let config = config.to_string_lossy().into_owned();
    let cache = dir.join("cache").to_string_lossy().into_owned();
    let envs = [
        ("LT_CONFIG", config.as_str()),
        ("LT_CACHE_DIR", cache.as_str()),
    ];

    let project = dir.join("project");
    write(&project, "lt.toml", "[dependencies]\n");
    write(&project, "src/app.lt", &app_importing_fs_from("fs"));

    let add = run_env(
        &project,
        &["add", "fs", "--registry", "main", "--version", "^1.0"],
        &envs,
    );
    assert!(add.status.success(), "add failed: {}", stderr(&add));
    let manifest = std::fs::read_to_string(project.join("lt.toml")).unwrap();
    assert!(manifest.contains("[native.\"fs/fs\"]"), "{manifest}");
    assert!(manifest.contains("managed = true"), "{manifest}");
    assert!(manifest.contains("cwd = \"dependency\""), "{manifest}");

    let lock = std::fs::read_to_string(project.join("lt.lock")).unwrap();
    assert!(lock.contains("native/plugin.py"), "{lock}");

    let build = run_env(&project, &["build", "-t", "ts", "src/app.lt"], &envs);
    assert!(build.status.success(), "build failed: {}", stderr(&build));
    let impl_file =
        std::fs::read_to_string(project.join("out/ts/src/_deps/fs/src/fs.impl.ts")).unwrap();
    assert!(impl_file.contains("registry:"), "{impl_file}");
}

#[test]
fn remove_deletes_manual_and_managed_entries_for_dependency_only() {
    let dir = temp_project("remove-all");
    write(
        &dir,
        "lt.toml",
        "[native.\"dep/fs\"]\npy = [\"python3\", \"manual.py\"]\n\n[native.\"dep/extra\"]\nts = [\"python3\", \"manual-extra.py\"]\n\n[native.\"other/fs\"]\npy = [\"python3\", \"other-manual.py\"]\n\n[dependencies]\n",
    );
    for key in ["dep", "other"] {
        write(
            &dir,
            &format!("{key}/lt.toml"),
            "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
        );
        write(&dir, &format!("{key}/src/fs.lt"), FS_NATIVE);
    }
    write(
        &dir,
        "dep/lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\"]\n\n[native.\"extra\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
    );
    write(
        &dir,
        "dep/src/extra.lt",
        "extra :: native {\n  id :: (x: Utf8) -> Utf8\n\n  expose { id }\n}\n",
    );
    for key in ["dep", "other"] {
        let add = run(&dir, &["add", key, "--path", key]);
        assert!(add.status.success(), "add {key} failed: {}", stderr(&add));
    }
    let before = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(before.contains("[native.\"dep/fs\"]"), "{before}");
    assert!(before.contains("[native.\"dep/extra\"]"), "{before}");
    assert!(before.contains("[native.\"other/fs\"]"), "{before}");

    let remove = run(&dir, &["remove", "dep"]);
    assert!(
        remove.status.success(),
        "remove failed: {}",
        stderr(&remove)
    );
    let manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(!manifest.contains("[native.\"dep/"), "{manifest}");
    assert!(!manifest.contains("manual-extra.py"), "{manifest}");
    assert!(manifest.contains("[native.\"other/fs\"]"), "{manifest}");
    assert!(manifest.contains("other-manual.py"), "{manifest}");
    assert!(manifest.contains("plugin.py"), "{manifest}");
}

#[test]
fn check_and_fmt_never_execute_synced_dependency_provider() {
    let dir = temp_project("check-dep-no-exec");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(&dir, "src/app.lt", &app_importing_fs_from("dep"));
    write(
        &dir,
        "dep/lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
    );
    write(&dir, "dep/src/fs.lt", FS_NATIVE);
    write(&dir, "dep/native/plugin.py", CANARY_PROVIDER);

    let add = run(&dir, &["add", "dep", "--path", "dep"]);
    assert!(add.status.success(), "add failed: {}", stderr(&add));
    let manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(manifest.contains("[native.\"dep/fs\"]"), "{manifest}");
    assert!(!dir.join("dep/dependency-provider-ran").exists());

    let check = run(&dir, &["check", "src/app.lt"]);
    assert!(check.status.success(), "check failed: {}", stderr(&check));
    assert!(
        !dir.join("dep/dependency-provider-ran").exists()
            && !dir.join("dependency-provider-ran").exists(),
        "check must not execute the dependency provider"
    );

    let fmt = run(&dir, &["fmt", "--check", "src/app.lt"]);
    assert!(fmt.status.success(), "fmt failed: {}", stderr(&fmt));
    assert!(
        !dir.join("dep/dependency-provider-ran").exists()
            && !dir.join("dependency-provider-ran").exists(),
        "fmt must not execute the dependency provider"
    );
}

#[test]
fn workspace_update_all_syncs_member_dependency_providers_into_root_manifest() {
    let dir = temp_project("workspace-update");
    write(
        &dir,
        "lt.toml",
        "[workspace]\nmembers = [\"app\"]\n\n[dependencies]\n",
    );
    write(
        &dir,
        "app/lt.toml",
        "[dependencies]\ndep = { path = \"../dep\" }\n",
    );
    write(
        &dir,
        "app/src/app.lt",
        "app :: package {\n  id :: (x: I64) -> I64 {\n    x\n  }\n\n  expose { id }\n}\n",
    );
    write(
        &dir,
        "dep/lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin-v1.py\"]\n",
    );
    write(&dir, "dep/src/fs.lt", FS_NATIVE);

    let update = run(&dir, &["update", "--all"]);
    assert!(
        update.status.success(),
        "workspace update --all failed: {}",
        stderr(&update)
    );
    let root_manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(
        root_manifest.contains("[native.\"dep/fs\"]"),
        "{root_manifest}"
    );
    let command = root_manifest
        .lines()
        .find(|line| line.starts_with("ts = "))
        .unwrap_or_default();
    assert!(
        command.contains("plugin-v1.py") && command.contains("managed = true"),
        "{root_manifest}"
    );
    let app_manifest = std::fs::read_to_string(dir.join("app/lt.toml")).unwrap();
    assert!(!app_manifest.contains("[native."), "{app_manifest}");

    write(
        &dir,
        "dep/lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin-v2.py\"]\n",
    );
    let update = run(&dir, &["update", "--all"]);
    assert!(
        update.status.success(),
        "second workspace update --all failed: {}",
        stderr(&update)
    );
    let root_manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(root_manifest.contains("plugin-v2.py"), "{root_manifest}");
    assert!(!root_manifest.contains("plugin-v1.py"), "{root_manifest}");
    let app_manifest = std::fs::read_to_string(dir.join("app/lt.toml")).unwrap();
    assert!(!app_manifest.contains("[native."), "{app_manifest}");
}

#[test]
fn update_all_removes_stale_managed_entries_after_dependency_removed_by_hand() {
    let dir = temp_project("update-stale-removed");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(&dir, "src/app.lt", APP_IMPORTING_FS);
    write_dependency(
        &dir,
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
    );
    let add = run(&dir, &["add", "dep", "--path", "dep"]);
    assert!(add.status.success(), "add failed: {}", stderr(&add));

    let manifest_path = dir.join("lt.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains("managed = true"), "{manifest}");
    let manifest = manifest.replace("dep = { path = \"dep\" }\n", "");
    let manifest = format!("{manifest}\n[native.\"dep/manual\"]\nts = [\"manual\"]\n");
    std::fs::write(&manifest_path, manifest).unwrap();

    let update = run(&dir, &["update", "--all"]);
    assert!(
        update.status.success(),
        "update --all failed: {}",
        stderr(&update)
    );
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert!(!manifest.contains("[native.\"dep/fs\"]"), "{manifest}");
    assert!(manifest.contains("[native.\"dep/manual\"]"), "{manifest}");
}

#[test]
fn update_restores_manifest_when_lock_write_fails() {
    let dir = temp_project("update-lock-fail");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(&dir, "src/app.lt", APP_IMPORTING_FS);
    write_dependency(
        &dir,
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
    );
    let add = run(&dir, &["add", "dep", "--path", "dep"]);
    assert!(add.status.success(), "add failed: {}", stderr(&add));
    let before = std::fs::read_to_string(dir.join("lt.toml")).unwrap();

    write(
        &dir,
        "dep/lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin-v2.py\"]\n",
    );
    std::fs::remove_file(dir.join("lt.lock")).unwrap();
    std::fs::create_dir(dir.join("lt.lock")).unwrap();
    let update = run(&dir, &["update", "--all"]);
    assert_eq!(
        update.status.code(),
        Some(1),
        "update should fail when lock cannot be written: {}",
        stderr(&update)
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
        before
    );
}

#[test]
fn add_ignores_dependency_prefixed_native_keys_when_consuming_dependency() {
    let dir = temp_project("dep-prefixed-key");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(&dir, "src/app.lt", APP_IMPORTING_FS);
    write(
        &dir,
        "dep/lt.toml",
        "[dependencies]\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\"]\n\n[native.\"ghost/fs\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
    );
    write(&dir, "dep/src/fs.lt", FS_NATIVE);
    write(&dir, "dep/native/plugin.py", DEP_PLUGIN);
    let add = run(&dir, &["add", "dep", "--path", "dep"]);
    assert!(add.status.success(), "add failed: {}", stderr(&add));
    let manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(manifest.contains("[native.\"dep/fs\"]"), "{manifest}");
    assert!(!manifest.contains("ghost/fs"), "{manifest}");
    assert!(!manifest.contains("dep/ghost"), "{manifest}");
}
