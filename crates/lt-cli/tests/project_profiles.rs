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
        "lt-cli-profiles-{tag}-{}-{}",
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

fn run_in_env(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut command = Command::new(bin());
    command.args(args).current_dir(dir);
    for (key, value) in env {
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

const APP: &str = "app :: package {\n  id :: (x: I64) -> I64 { x }\n\n  expose { id }\n}\n";

const SUITE: &str = r#"suite :: package {
  expect :: use "std"
  add :: (a: I64, b: I64) -> Result<I64, NumError> { a + b }

  adds :: test {
    expect.eq(add(1, 2), 3)
  }

  expose { add }
}
"#;

#[test]
fn build_uses_profile_target_and_out_while_no_selection_uses_base() {
    let dir = temp_project("build-selection");
    write(
        &dir,
        "lt.toml",
        r#"
[build]
out = "base-out"
target = "ts"

[profiles.ci.build]
out = "ci-out"
target = "py"
"#,
    );
    write(&dir, "app.lt", APP);

    let output = run_in(&dir, &["build", "app.lt", "--profile", "ci"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(dir.join("ci-out/py/gen/app.py").is_file());
    assert!(!dir.join("base-out").exists());

    let output = run_in(&dir, &["build", "app.lt"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(dir.join("base-out/ts/src/app.ts").is_file());
}

#[test]
fn profile_selection_prefers_cli_over_env_over_default_and_keeps_order() {
    let dir = temp_project("precedence");
    write(
        &dir,
        "lt.toml",
        r#"
[profile]
default = "dev"

[build]
out = "base-out"

[profiles.dev.build]
out = "dev-out"

[profiles.ci.build]
out = "ci-out"

[profiles.one.build]
out = "one-out"

[profiles.two.build]
out = "two-out"
target = "py"
"#,
    );
    write(&dir, "app.lt", APP);

    let default = run_in(&dir, &["build", "app.lt"]);
    assert_eq!(default.status.code(), Some(0), "{}", stderr(&default));
    assert!(dir.join("dev-out/ts/src/app.ts").is_file());

    let env = run_in_env(&dir, &["build", "app.lt"], &[("LT_PROFILE", "ci")]);
    assert_eq!(env.status.code(), Some(0), "{}", stderr(&env));
    assert!(dir.join("ci-out/ts/src/app.ts").is_file());

    let cli = run_in_env(
        &dir,
        &["build", "--profile", "dev", "app.lt"],
        &[("LT_PROFILE", "ci")],
    );
    assert_eq!(cli.status.code(), Some(0), "{}", stderr(&cli));
    assert!(dir.join("dev-out/ts/src/app.ts").is_file());

    let stacked = run_in(
        &dir,
        &["build", "--profile", "one", "--profile", "two", "app.lt"],
    );
    assert_eq!(stacked.status.code(), Some(0), "{}", stderr(&stacked));
    assert!(dir.join("two-out/py/gen/app.py").is_file());
    assert!(!dir.join("one-out").exists());

    let unknown = run_in(&dir, &["build", "--profile", "missing", "app.lt"]);
    assert_eq!(unknown.status.code(), Some(1), "{:?}", unknown);
    assert!(
        stderr(&unknown).contains("unknown project profile"),
        "{}",
        stderr(&unknown)
    );

    let _ = std::fs::remove_dir_all(dir.join("dev-out"));
}

#[test]
fn explicit_cli_flags_override_profile_config_without_conflicts() {
    let dir = temp_project("flag-override");
    write(
        &dir,
        "lt.toml",
        r#"
[build]
out = "base-out"
target = "ts"

[profiles.ci.build]
out = "ci-out"
target = "py"
"#,
    );
    write(&dir, "app.lt", APP);

    let output = run_in(
        &dir,
        &[
            "build",
            "--profile",
            "ci",
            "-t",
            "go",
            "--out",
            "flag-out",
            "--no-ownership",
            "app.lt",
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(dir.join("flag-out/go/go.mod").is_file());
    assert!(dir.join("flag-out/go/gen/app/app.go").is_file());
    assert!(!dir.join("ci-out").exists());
}

#[test]
fn check_test_and_run_use_effective_profile_config() {
    let dir = temp_project("commands");
    write(
        &dir,
        "lt.toml",
        r#"
[build]
out = "base-out"
target = "ts"

[scripts]
hello = ["sh", "-c", "printf base"]
only_base = ["sh", "-c", "printf base-only"]

[profiles.ci]
remove = ["scripts.only_base"]
[profiles.ci.build]
out = "ci-out"
target = "py"
[profiles.ci.scripts]
hello = ["sh", "-c", "printf ci"]
only_ci = ["sh", "-c", "printf ci-only"]
"#,
    );
    write(&dir, "suite.lt", SUITE);

    let check = run_in(&dir, &["check", "--profile", "ci", "suite.lt"]);
    assert_eq!(check.status.code(), Some(0), "{}", stderr(&check));

    let test = run_in(&dir, &["test", "--profile", "ci", "suite.lt"]);
    assert_eq!(test.status.code(), Some(0), "{}", stderr(&test));
    assert!(dir.join("ci-out/py/tests/test_suite.py").is_file());

    let run = run_in(&dir, &["run", "--profile", "ci", "hello"]);
    assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
    assert_eq!(stdout(&run), "ci");

    let list = run_in(&dir, &["run", "--profile", "ci", "--list"]);
    assert_eq!(list.status.code(), Some(0), "{}", stderr(&list));
    let listing = stdout(&list);
    assert!(listing.contains("hello"), "{listing}");
    assert!(listing.contains("only_ci"), "{listing}");
    assert!(!listing.contains("only_base"), "{listing}");

    let run_flag_after = run_in(&dir, &["run", "hello", "--profile", "ci"]);
    assert_eq!(
        run_flag_after.status.code(),
        Some(0),
        "{}",
        stderr(&run_flag_after)
    );
    assert_eq!(stdout(&run_flag_after), "ci");

    let base = run_in(&dir, &["run", "hello"]);
    assert_eq!(base.status.code(), Some(0), "{}", stderr(&base));
    assert_eq!(stdout(&base), "base");
}

#[test]
fn run_exports_effective_profile_stack_and_nested_lt_inherits_it() {
    let dir = temp_project("run-env");
    write(
        &dir,
        "lt.toml",
        r#"
[profile]
default = "dev"

[scripts]
which = ["sh", "-c", "printf 'base:%s' \"${LT_PROFILE-unset}\""]
nested = ["sh", "-c", "\"$LT_BIN\" run which"]

[profiles.dev.scripts]
which = ["sh", "-c", "printf 'dev:%s' \"${LT_PROFILE-unset}\""]

[profiles.ci.scripts]
which = ["sh", "-c", "printf 'ci:%s' \"${LT_PROFILE-unset}\""]
"#,
    );
    let base_env = [("LT_BIN", bin())];

    let default = run_in_env(&dir, &["run", "which"], &base_env);
    assert_eq!(default.status.code(), Some(0), "{}", stderr(&default));
    assert_eq!(stdout(&default), "dev:dev");

    let env_selected = [("LT_BIN", bin()), ("LT_PROFILE", "ci")];
    let env_run = run_in_env(&dir, &["run", "which"], &env_selected);
    assert_eq!(env_run.status.code(), Some(0), "{}", stderr(&env_run));
    assert_eq!(stdout(&env_run), "ci:ci");

    let cli_override = run_in_env(&dir, &["run", "--profile", "dev", "which"], &env_selected);
    assert_eq!(
        cli_override.status.code(),
        Some(0),
        "{}",
        stderr(&cli_override)
    );
    assert_eq!(stdout(&cli_override), "dev:dev");

    let stacked = run_in_env(
        &dir,
        &["run", "--profile", "dev", "--profile", "ci", "which"],
        &env_selected,
    );
    assert_eq!(stacked.status.code(), Some(0), "{}", stderr(&stacked));
    assert_eq!(stdout(&stacked), "ci:dev,ci");

    let nested = run_in_env(&dir, &["run", "--profile", "ci", "nested"], &base_env);
    assert_eq!(nested.status.code(), Some(0), "{}", stderr(&nested));
    assert_eq!(stdout(&nested), "ci:ci");
}

#[test]
fn profile_scripts_merge_remove_cwd_description_and_ignore_dependencies() {
    let dir = temp_project("run-profile-scripts");
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
dep = { path = "dep" }

[scripts]
keep = { argv = ["sh", "-c", "cat probe"], cwd = "work/base", description = "base keep" }
replace = { argv = ["sh", "-c", "printf base"], description = "base desc" }
remove_me = ["sh", "-c", "printf removed"]

[profiles.parent.scripts]
inherited = ["sh", "-c", "printf inherited"]

[profiles.ci]
extends = ["parent"]
remove = ["scripts.remove_me", "scripts.inherited"]

[profiles.ci.scripts]
replace = ["sh", "-c", "printf ci"]
added = { argv = ["sh", "-c", "cat probe"], cwd = "work/ci", description = "ci cwd" }
"#,
    );
    write(
        &dir,
        "dep/lt.toml",
        r#"
[dependencies]

[scripts]
depscript = ["sh", "-c", "touch dep-script-ran"]

[profiles.ci.scripts]
depscript = ["sh", "-c", "touch dep-profile-script-ran"]
"#,
    );
    std::fs::create_dir_all(dir.join("work/base")).unwrap();
    std::fs::create_dir_all(dir.join("work/ci")).unwrap();
    std::fs::write(dir.join("work/base/probe"), "base-cwd").unwrap();
    std::fs::write(dir.join("work/ci/probe"), "ci-cwd").unwrap();

    let list = run_in(&dir, &["run", "--profile", "ci", "--list"]);
    assert_eq!(list.status.code(), Some(0), "{}", stderr(&list));
    assert_eq!(stdout(&list), "added  ci cwd\nkeep  base keep\nreplace\n");

    let keep = run_in(&dir, &["run", "--profile", "ci", "keep"]);
    assert_eq!(keep.status.code(), Some(0), "{}", stderr(&keep));
    assert_eq!(stdout(&keep), "base-cwd");

    let added = run_in(&dir, &["run", "--profile", "ci", "added"]);
    assert_eq!(added.status.code(), Some(0), "{}", stderr(&added));
    assert_eq!(stdout(&added), "ci-cwd");

    let replace = run_in(&dir, &["run", "--profile", "ci", "replace"]);
    assert_eq!(replace.status.code(), Some(0), "{}", stderr(&replace));
    assert_eq!(stdout(&replace), "ci");

    for removed in ["remove_me", "inherited", "depscript"] {
        let output = run_in(&dir, &["run", "--profile", "ci", removed]);
        assert_eq!(output.status.code(), Some(2), "{removed}: {:?}", output);
        assert!(
            stderr(&output).contains(&format!("unknown script `{removed}`")),
            "{removed}: {}",
            stderr(&output)
        );
    }
    assert!(!dir.join("dep-script-ran").exists());
    assert!(!dir.join("dep/dep-script-ran").exists());
    assert!(!dir.join("dep-profile-script-ran").exists());
    assert!(!dir.join("dep/dep-profile-script-ran").exists());
}

#[test]
fn extends_and_remove_flow_through_cli_commands() {
    let dir = temp_project("extends-remove");
    write(
        &dir,
        "lt.toml",
        r#"
[build]
out = "base-out"

[scripts]
temp = ["sh", "-c", "printf base-temp"]
keep = ["sh", "-c", "printf keep"]
"#,
    );
    write(
        &dir,
        "lt.profiles/shared.toml",
        r#"
remove = ["scripts.temp"]

[build]
target = "py"
"#,
    );
    write(
        &dir,
        "lt.profiles/ci.toml",
        r#"
extends = ["shared"]

[build]
out = "ci-out"
"#,
    );
    write(&dir, "app.lt", APP);

    let build = run_in(&dir, &["build", "--profile", "ci", "app.lt"]);
    assert_eq!(build.status.code(), Some(0), "{}", stderr(&build));
    assert!(dir.join("ci-out/py/gen/app.py").is_file());

    let list = run_in(&dir, &["run", "--profile", "ci", "--list"]);
    assert_eq!(list.status.code(), Some(0), "{}", stderr(&list));
    let listing = stdout(&list);
    assert!(listing.contains("keep"), "{listing}");
    assert!(!listing.contains("temp"), "{listing}");
}

#[test]
fn strict_profile_errors_surface_without_rejecting_profile_dependencies() {
    let dir = temp_project("errors");
    write(&dir, "app.lt", APP);

    write(&dir, "lt.toml", "[build]\nout = \"dist\"\nbogus = true\n");
    let output = run_in(&dir, &["build", "app.lt"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    assert!(
        stderr(&output).contains("unknown field"),
        "{}",
        stderr(&output)
    );

    write(
        &dir,
        "lt.toml",
        "[dependencies]\n\n[profiles.ci.build]\nbogus = true\n",
    );
    let output = run_in(&dir, &["build", "--profile", "ci", "app.lt"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    assert!(
        stderr(&output).contains("unknown field"),
        "{}",
        stderr(&output)
    );
}

fn write_dependency(dir: &Path, name: &str, package_body: &str) {
    write(dir, &format!("{name}/lt.toml"), "[dependencies]\n");
    write(
        dir,
        &format!("{name}/util.lt"),
        &format!("util :: package {{\n{package_body}}}\n"),
    );
    if name == "dep_extra" {
        write(
            dir,
            &format!("{name}/extra.lt"),
            &format!("extra :: package {{\n{package_body}}}\n"),
        );
    }
}

#[test]
fn profile_dependency_graphs_drive_build_check_test_and_lock_v3() {
    let dir = temp_project("dep-graphs");
    write_dependency(
        &dir,
        "dep_base",
        "  value :: () -> I64 { 33 }\n  base_only :: () -> I64 { 33 }\n\n  expose { base_only, value }\n",
    );
    write_dependency(
        &dir,
        "dep_a",
        "  value :: () -> I64 { 11 }\n  a_only :: () -> I64 { 11 }\n\n  expose { a_only, value }\n",
    );
    write_dependency(
        &dir,
        "dep_b",
        "  value :: () -> I64 { 22 }\n  b_only :: () -> I64 { 22 }\n\n  expose { b_only, value }\n",
    );
    write_dependency(
        &dir,
        "dep_extra",
        "  value :: () -> I64 { 44 }\n  extra_only :: () -> I64 { 44 }\n\n  expose { extra_only, value }\n",
    );
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
util = { path = "dep_base" }

[profiles.a.dependencies]
util = { path = "dep_a" }

[profiles.b.dependencies]
util = { path = "dep_b" }

[profiles.lite]
remove = ["dependencies.util"]
[profiles.lite.dependencies]
extra = { path = "dep_extra" }
"#,
    );
    write(
        &dir,
        "app.lt",
        "app :: package {\n  util { value } :: use \"util\"\n  answer :: () -> I64 { value() }\n\n  expose { answer }\n}\n",
    );
    write(
        &dir,
        "check_a.lt",
        "check_a :: package {\n  util { a_only } :: use \"util\"\n  run :: () -> I64 { a_only() }\n\n  expose { run }\n}\n",
    );
    write(
        &dir,
        "check_b.lt",
        "check_b :: package {\n  util { b_only } :: use \"util\"\n  run :: () -> I64 { b_only() }\n\n  expose { run }\n}\n",
    );
    write(
        &dir,
        "lite.lt",
        "lite :: package {\n  extra { value } :: use \"extra\"\n  answer :: () -> I64 { value() }\n\n  expose { answer }\n}\n",
    );
    write(
        &dir,
        "suite_a.lt",
        "suite_a :: package {\n  expect :: use \"std\"\n  util { value, a_only } :: use \"util\"\n  sample :: test {\n    expect.eq(value(), 11)\n    expect.eq(a_only(), 11)\n  }\n}\n",
    );
    write(
        &dir,
        "suite_b.lt",
        "suite_b :: package {\n  expect :: use \"std\"\n  util { value, b_only } :: use \"util\"\n  sample :: test {\n    expect.eq(value(), 22)\n    expect.eq(b_only(), 22)\n  }\n}\n",
    );

    let update = run_in(&dir, &["update", "--all"]);
    assert_eq!(update.status.code(), Some(0), "{}", stderr(&update));
    let lock = std::fs::read_to_string(dir.join("lt.lock")).unwrap();
    assert!(lock.contains("version = 3"), "{lock}");
    assert!(lock.contains("profiles = []"), "{lock}");
    assert!(lock.contains("profiles = [\"a\"]"), "{lock}");
    assert!(lock.contains("profiles = [\"b\"]"), "{lock}");
    assert!(lock.contains("profiles = [\"lite\"]"), "{lock}");
    assert!(lock.contains("path+dep_base"), "{lock}");
    assert!(lock.contains("path+dep_a"), "{lock}");
    assert!(lock.contains("path+dep_b"), "{lock}");
    assert!(lock.contains("path+dep_extra"), "{lock}");

    // update --all is deterministic across runs.
    let update_again = run_in(&dir, &["update", "--all"]);
    assert_eq!(
        update_again.status.code(),
        Some(0),
        "{}",
        stderr(&update_again)
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.lock")).unwrap(),
        lock,
        "lock output must be deterministic"
    );

    // check uses the selected profile's dependency graph.
    let check_a = run_in(&dir, &["check", "--profile", "a", "check_a.lt"]);
    assert_eq!(check_a.status.code(), Some(0), "{}", stderr(&check_a));
    let check_b = run_in(&dir, &["check", "--profile", "b", "check_b.lt"]);
    assert_eq!(check_b.status.code(), Some(0), "{}", stderr(&check_b));
    let wrong_check = run_in(&dir, &["check", "--profile", "a", "check_b.lt"]);
    assert_eq!(wrong_check.status.code(), Some(1), "{:?}", wrong_check);
    assert!(
        stderr(&wrong_check).contains("b_only") || stderr(&wrong_check).contains("not exported"),
        "{}",
        stderr(&wrong_check)
    );

    // test uses the selected profile's dependency graph.
    let test_a = run_in(&dir, &["test", "--profile", "a", "suite_a.lt"]);
    assert_eq!(test_a.status.code(), Some(0), "{}", stderr(&test_a));
    let test_b = run_in(&dir, &["test", "--profile", "b", "suite_b.lt"]);
    assert_eq!(test_b.status.code(), Some(0), "{}", stderr(&test_b));
    let wrong_test = run_in(&dir, &["test", "--profile", "a", "suite_b.lt"]);
    assert_eq!(wrong_test.status.code(), Some(1), "{:?}", wrong_test);

    // build emits from the selected graph: 11 / 22 / 33 / 44.
    for (profiles, entry, expected) in [
        (vec!["--profile", "a"], "app.lt", "11"),
        (vec!["--profile", "b"], "app.lt", "22"),
        (vec![], "app.lt", "33"),
        (vec!["--profile", "lite"], "lite.lt", "44"),
    ] {
        let out_name = if profiles.is_empty() {
            "out-base".to_string()
        } else {
            format!("out-{}", profiles[1])
        };
        let mut args = vec!["build".to_string()];
        args.extend(profiles.iter().map(|s| s.to_string()));
        args.push(entry.to_string());
        args.push("--out".to_string());
        args.push(out_name.clone());
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let build = run_in(&dir, &arg_refs);
        assert_eq!(build.status.code(), Some(0), "{args:?}: {}", stderr(&build));
        let dep_module = if profiles.contains(&"--profile") && profiles[1] == "lite" {
            "extra.ts"
        } else {
            "util.ts"
        };
        let emitted = find_file(&dir.join(&out_name), dep_module)
            .unwrap_or_else(|| panic!("missing emitted {dep_module} under {out_name}"));
        let text = std::fs::read_to_string(emitted).unwrap();
        assert!(text.contains(expected), "{text}");
    }

    // build/check/test are read-only for lt.lock.
    let lock = std::fs::read_to_string(dir.join("lt.lock")).unwrap();
    let check = run_in(&dir, &["check", "--profile", "a", "app.lt"]);
    assert_eq!(check.status.code(), Some(0), "{}", stderr(&check));
    let build = run_in(
        &dir,
        &["build", "--profile", "b", "app.lt", "--out", "out-ro"],
    );
    assert_eq!(build.status.code(), Some(0), "{}", stderr(&build));
    let test = run_in(&dir, &["test", "--profile", "a", "suite_a.lt"]);
    assert_eq!(test.status.code(), Some(0), "{}", stderr(&test));
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.lock")).unwrap(),
        lock,
        "build/check/test must not rewrite lt.lock"
    );

    // Lock v2 is rejected clearly and is not used for resolution.
    write(&dir, "lt.lock", "version = 2\nroot = []\npackage = []\n");
    let rejected = run_in(&dir, &["check", "--profile", "a", "app.lt"]);
    assert_eq!(rejected.status.code(), Some(1), "{:?}", rejected);
    let err = stderr(&rejected);
    assert!(err.contains("unsupported lock version 2"), "{err}");
    assert!(err.contains("version 3"), "{err}");
}

fn find_file(root: &Path, name: &str) -> Option<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().and_then(|n| n.to_str()) == Some(name) {
                return Some(path);
            }
        }
    }
    None
}

#[test]
fn update_key_refreshes_the_selected_profile_graph_only() {
    let dir = temp_project("update-selected");
    write_dependency(
        &dir,
        "dep_a",
        "  value :: () -> I64 { 1 }\n\n  expose { value }\n",
    );
    write_dependency(
        &dir,
        "dep_b",
        "  value :: () -> I64 { 2 }\n\n  expose { value }\n",
    );
    write_dependency(
        &dir,
        "dep_b2",
        "  value :: () -> I64 { 3 }\n\n  expose { value }\n",
    );
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
util = { path = "dep_a" }

[profiles.b.dependencies]
util = { path = "dep_b" }
"#,
    );
    let update = run_in(&dir, &["update", "--all"]);
    assert_eq!(update.status.code(), Some(0), "{}", stderr(&update));
    let before = std::fs::read_to_string(dir.join("lt.lock")).unwrap();
    assert!(before.contains("path+dep_b"), "{before}");

    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
util = { path = "dep_a" }

[profiles.b.dependencies]
util = { path = "dep_b2" }
"#,
    );
    let update_key = run_in(&dir, &["update", "util", "--profile", "b"]);
    assert_eq!(update_key.status.code(), Some(0), "{}", stderr(&update_key));
    let lock = std::fs::read_to_string(dir.join("lt.lock")).unwrap();
    assert!(lock.contains("path+dep_b2"), "{lock}");
    // Base graph stays pinned to dep_a.
    let base_section = lock
        .split("profiles = [\"b\"]")
        .next()
        .expect("base graph before profile b");
    assert!(base_section.contains("path+dep_a"), "{lock}");
    assert!(!base_section.contains("path+dep_b2"), "{lock}");
}

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn git_dep(tag: &str, value: i64) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "lt-cli-profile-git-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    write(&dir, "lt.toml", "[dependencies]\n");
    write(
        &dir,
        "util.lt",
        &format!(
            "util :: package {{\n  value :: () -> I64 {{ {value} }}\n\n  expose {{ value }}\n}}\n"
        ),
    );
    git(&dir, &["init", "--quiet"]);
    git(&dir, &["add", "."]);
    git(
        &dir,
        &[
            "-c",
            "user.email=lt@example.test",
            "-c",
            "user.name=lt",
            "commit",
            "--quiet",
            "-m",
            "initial",
        ],
    );
    dir
}

#[test]
fn profile_git_graphs_pin_distinct_versions_and_verify_selected_graph() {
    let repo = git_dep("repo", 11);
    git(&repo, &["tag", "v1.0.0"]);
    write(
        &repo,
        "util.lt",
        "util :: package {\n  value :: () -> I64 { 22 }\n\n  expose { value }\n}\n",
    );
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "-c",
            "user.email=lt@example.test",
            "-c",
            "user.name=lt",
            "commit",
            "--quiet",
            "-m",
            "second",
        ],
    );
    git(&repo, &["tag", "v2.0.0"]);
    let url = format!("file://{}", repo.to_string_lossy().replace('\\', "/"));
    let dir = temp_project("git-graphs");
    write(
        &dir,
        "lt.toml",
        &format!(
            "[dependencies]\nutil = {{ git = \"{url}\", version = \"=1.0.0\" }}\n\n[profiles.b.dependencies]\nutil = {{ git = \"{url}\", version = \"=2.0.0\" }}\n"
        ),
    );
    write(
        &dir,
        "app.lt",
        "app :: package {\n  util { value } :: use \"util\"\n  answer :: () -> I64 { value() }\n\n  expose { answer }\n}\n",
    );

    let update = run_in(&dir, &["update", "--all"]);
    assert_eq!(update.status.code(), Some(0), "{}", stderr(&update));
    let lock = std::fs::read_to_string(dir.join("lt.lock")).unwrap();
    assert!(lock.contains("version = 3"), "{lock}");
    assert!(lock.contains("profiles = [\"b\"]"), "{lock}");
    assert!(
        lock.matches(&format!("source = \"git+{url}\"")).count() >= 2
            || lock.matches("kind = \"git\"").count() >= 2,
        "{lock}"
    );

    let build_base = run_in(&dir, &["build", "app.lt", "--out", "out-base"]);
    assert_eq!(build_base.status.code(), Some(0), "{}", stderr(&build_base));
    let base_ts = find_file(&dir.join("out-base"), "util.ts").unwrap();
    let base_text = std::fs::read_to_string(base_ts).unwrap();
    assert!(base_text.contains("11"), "{base_text}");

    let build_b = run_in(
        &dir,
        &["build", "--profile", "b", "app.lt", "--out", "out-b"],
    );
    assert_eq!(build_b.status.code(), Some(0), "{}", stderr(&build_b));
    let b_ts = find_file(&dir.join("out-b"), "util.ts").unwrap();
    let b_text = std::fs::read_to_string(b_ts).unwrap();
    assert!(b_text.contains("22"), "{b_text}");

    // A stack with no lock graph must not fall back to the base graph.
    write(
        &dir,
        "lt.toml",
        &format!(
            "[dependencies]\nutil = {{ git = \"{url}\", version = \"=1.0.0\" }}\n\n[profiles.b.dependencies]\nutil = {{ git = \"{url}\", version = \"=2.0.0\" }}\n\n[profiles.c]\n"
        ),
    );
    let missing = run_in(&dir, &["build", "--profile", "c", "app.lt"]);
    assert_eq!(missing.status.code(), Some(1), "{:?}", missing);
    assert!(
        stderr(&missing).contains("not locked"),
        "{}",
        stderr(&missing)
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.lock")).unwrap(),
        lock,
        "failed locked build must not rewrite the lock"
    );

    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn build_without_entry_groups_profile_packages_by_target_and_runs_emitted_outputs() {
    let dir = temp_project("mixed-build");
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
util = { path = "deps/util" }

[build]
out = "base-out"
target = "ts"

[profiles.mixed.build]
out = "mixed-out"

[profiles.mixed.build.packages]
app = "c"
helper = "py"
"util/math" = "py"
"#,
    );
    write(
        &dir,
        "src/app.lt",
        "app :: package {\n  answer :: api () -> I64 { 42 }\n}\n",
    );
    write(
        &dir,
        "src/helper.lt",
        "helper :: package {\n  answer :: api () -> I64 { 7 }\n}\n",
    );
    write(&dir, "deps/util/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "deps/util/math.lt",
        "math :: package {\n  answer :: api () -> I64 { 43 }\n}\n",
    );
    write(&dir, "mixed-out/py/stale.txt", "keep");

    let build = run_in(&dir, &["build", "--profile", "mixed"]);
    assert_eq!(build.status.code(), Some(0), "{}", stderr(&build));
    assert!(!dir.join("base-out").exists());
    assert!(dir.join("mixed-out/c/lt_api.h").is_file());
    assert!(dir.join("mixed-out/py/gen/helper.py").is_file());
    assert!(dir.join("mixed-out/py/gen/_deps/util/math.py").is_file());
    assert_eq!(
        std::fs::read_to_string(dir.join("mixed-out/py/stale.txt")).unwrap(),
        "keep"
    );

    let py = Command::new("python3")
        .args([
            "-c",
            "import gen.helper as helper; from gen._deps.util import math; assert helper.answer() == 7; assert math.answer() == 43",
        ])
        .current_dir(dir.join("mixed-out/py"))
        .output()
        .expect("python3");
    assert!(
        py.status.success(),
        "python output failed: {}",
        String::from_utf8_lossy(&py.stderr)
    );

    let consumer = dir.join("consumer.c");
    write(
        &dir,
        "consumer.c",
        "#include \"lt_api.h\"\n#include <assert.h>\nint main(void) {\n  assert(app_answer() == 42);\n  return 0;\n}\n",
    );
    let mut c_sources: Vec<PathBuf> = std::fs::read_dir(dir.join("mixed-out/c"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
        .collect();
    c_sources.sort();
    let mut cc = Command::new("cc");
    cc.args(["-std=c11", "-I"]).arg(dir.join("mixed-out/c"));
    for source in &c_sources {
        cc.arg(source);
    }
    cc.arg(&consumer)
        .args(["-lm", "-o"])
        .arg(dir.join("consumer"));
    let compile = cc.output().expect("cc");
    assert!(
        compile.status.success(),
        "C compile failed: {}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(dir.join("consumer")).output().expect("run c");
    assert!(
        run.status.success(),
        "C consumer failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn grouped_build_rejects_closure_package_configured_for_another_target() {
    let dir = temp_project("grouped-target-conflict");
    write(
        &dir,
        "lt.toml",
        r#"
[build]
out = "out"

[build.packages]
app = "py"
helper = "ts"
"#,
    );
    write(
        &dir,
        "src/app.lt",
        "app :: package {\n  helper { answer } :: use\n  result :: () -> I64 { answer() }\n\n  expose { result }\n}\n",
    );
    write(
        &dir,
        "src/helper.lt",
        "helper :: package {\n  answer :: () -> I64 { 7 }\n\n  expose { answer }\n}\n",
    );

    let output = run_in(&dir, &["build"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(
        err.contains("package `helper` is configured for target `ts`"),
        "{err}"
    );
    assert!(err.contains("active build target is `py`"), "{err}");
    assert!(!dir.join("out").exists());
}

#[test]
fn single_entry_build_rejects_configured_dependency_target_conflict_by_path_and_identity() {
    let dir = temp_project("single-target-conflict");
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
util = { path = "deps/util" }

[build]
target = "py"

[build.packages]
app = "py"
"util/math" = "ts"
"#,
    );
    write(
        &dir,
        "src/app.lt",
        "app :: package {\n  math { answer } :: use \"util\"\n  result :: () -> I64 { answer() }\n\n  expose { result }\n}\n",
    );
    write(&dir, "deps/util/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "deps/util/math.lt",
        "math :: package {\n  answer :: () -> I64 { 43 }\n\n  expose { answer }\n}\n",
    );

    for (entry, out) in [("src/app.lt", "out-path"), ("app", "out-id")] {
        let output = run_in(&dir, &["build", "--out", out, entry]);
        assert_eq!(output.status.code(), Some(1), "{:?}", output);
        let err = stderr(&output);
        assert!(
            err.contains("package `util/math` is configured for target `ts`"),
            "{err}"
        );
        assert!(err.contains("active build target is `py`"), "{err}");
        assert!(!dir.join(out).exists());
    }
}

#[test]
fn shared_unconfigured_dependency_compiles_separately_for_each_entry_target() {
    let dir = temp_project("shared-unconfigured-dep");
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
util = { path = "deps/util" }

[build]
out = "out"

[build.packages]
py_root = "py"
ts_root = "ts"
"#,
    );
    write(
        &dir,
        "src/py_root.lt",
        "py_root :: package {\n  math { answer } :: use \"util\"\n  result :: () -> I64 { answer() }\n\n  expose { result }\n}\n",
    );
    write(
        &dir,
        "src/ts_root.lt",
        "ts_root :: package {\n  math { answer } :: use \"util\"\n  result :: () -> I64 { answer() }\n\n  expose { result }\n}\n",
    );
    write(&dir, "deps/util/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "deps/util/math.lt",
        "math :: package {\n  answer :: () -> I64 { 43 }\n\n  expose { answer }\n}\n",
    );

    let output = run_in(&dir, &["build"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(find_file(&dir.join("out/ts"), "ts_root.ts").is_some());
    assert!(find_file(&dir.join("out/py"), "py_root.py").is_some());
    let ts_math = find_file(&dir.join("out/ts"), "math.ts").expect("ts dependency module");
    let py_math = find_file(&dir.join("out/py"), "math.py").expect("py dependency module");
    assert!(
        std::fs::read_to_string(ts_math).unwrap().contains("43"),
        "ts dependency module missing body"
    );
    assert!(
        std::fs::read_to_string(py_math).unwrap().contains("43"),
        "py dependency module missing body"
    );
}

#[test]
fn explicit_target_flag_overrides_conflicting_configured_package_targets() {
    let dir = temp_project("target-override-conflict");
    write(
        &dir,
        "lt.toml",
        r#"
[build]
out = "out"

[build.packages]
app = "py"
helper = "ts"
"#,
    );
    write(
        &dir,
        "src/app.lt",
        "app :: package {\n  helper { answer } :: use\n  result :: () -> I64 { answer() }\n\n  expose { result }\n}\n",
    );
    write(
        &dir,
        "src/helper.lt",
        "helper :: package {\n  answer :: () -> I64 { 7 }\n\n  expose { answer }\n}\n",
    );

    let by_identity = run_in(&dir, &["build", "-t", "go", "--out", "out-id", "app"]);
    assert_eq!(
        by_identity.status.code(),
        Some(0),
        "{}",
        stderr(&by_identity)
    );
    assert!(find_file(&dir.join("out-id/go"), "app.go").is_some());

    let by_path = run_in(
        &dir,
        &["build", "--target", "rs", "--out", "out-path", "src/app.lt"],
    );
    assert_eq!(by_path.status.code(), Some(0), "{}", stderr(&by_path));
    assert!(dir.join("out-path/rs/src/lib.rs").is_file());

    let grouped = run_in(&dir, &["build", "-t", "c", "--out", "out-grouped"]);
    assert_eq!(grouped.status.code(), Some(0), "{}", stderr(&grouped));
    assert!(dir.join("out-grouped/c/lt_api.h").is_file());
    assert!(!dir.join("out-grouped/py").exists());
    assert!(!dir.join("out-grouped/ts").exists());
}

#[test]
fn non_build_commands_keep_ignoring_build_packages() {
    let dir = temp_project("non-build-ignores-packages");
    write(
        &dir,
        "lt.toml",
        r#"
[build]
out = "out"
target = "ts"

[build.packages]
app = "py"
helper = "ts"
suite = "py"
"#,
    );
    write(
        &dir,
        "src/app.lt",
        r#"app :: package {
  helper { id } :: use
  identity :: api (x: I64) -> I64
    ensures out == x
  {
    id(x)
  }

  expose { identity }
}
"#,
    );
    write(
        &dir,
        "src/helper.lt",
        "helper :: package {\n  id :: (x: I64) -> I64 { x }\n\n  expose { id }\n}\n",
    );
    write(
        &dir,
        "src/suite.lt",
        "suite :: package {\n  expect :: use \"std\"\n  helper { id } :: use\n  sample :: test { expect.eq(id(7), 7) }\n\n  expose { id }\n}\n",
    );

    let check = run_in(&dir, &["check", "src/app.lt"]);
    assert_eq!(check.status.code(), Some(0), "{}", stderr(&check));

    let test = run_in(&dir, &["test", "--out", "test-out", "src/suite.lt"]);
    assert_eq!(test.status.code(), Some(0), "{}", stderr(&test));
    assert!(dir.join("test-out/ts/tests/suite.test.ts").is_file());
    assert!(!dir.join("test-out/py").exists());

    let api = run_in(&dir, &["api", "src/app.lt"]);
    assert_eq!(api.status.code(), Some(0), "{}", stderr(&api));
    let value: serde_json::Value = serde_json::from_slice(&api.stdout).unwrap();
    assert_eq!(value["target"], "ts", "{value}");

    let verify = run_in(
        &dir,
        &[
            "verify",
            "--level",
            "contracts",
            "--seeds",
            "10",
            "--json",
            "src/app.lt",
        ],
    );
    assert_eq!(verify.status.code(), Some(0), "{}", stderr(&verify));
    let value: serde_json::Value = serde_json::from_slice(&verify.stdout).unwrap();
    assert_eq!(value["targets"][0], "ts", "{value}");
}

#[test]
fn build_entry_accepts_path_or_identity_and_applies_target_and_out_precedence() {
    let dir = temp_project("build-precedence");
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
util = { path = "deps/util" }

[build]
out = "base-out"
target = "go"

[build.packages]
app = "py"
"util/math" = "ts"

[profiles.ci.build]
out = "ci-out"

[profiles.ci.build.packages]
app = "c"

[profiles.fallback]
remove = ["build.packages"]

[profiles.fallback.build]
out = "fallback-out"

[profiles.default-ts]
remove = ["build.packages", "build.target"]

[profiles.default-ts.build]
out = "default-out"
"#,
    );
    write(
        &dir,
        "src/app.lt",
        "app :: package {\n  answer :: api () -> I64 { 42 }\n}\n",
    );
    write(&dir, "deps/util/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "deps/util/math.lt",
        "math :: package {\n  answer :: api () -> I64 { 43 }\n}\n",
    );

    // Configured entry target beats [build] target; identity and path agree.
    let by_id = run_in(&dir, &["build", "--out", "by-id", "app"]);
    assert_eq!(by_id.status.code(), Some(0), "{}", stderr(&by_id));
    let by_path = run_in(&dir, &["build", "--out", "by-path", "src/app.lt"]);
    assert_eq!(by_path.status.code(), Some(0), "{}", stderr(&by_path));
    assert!(dir.join("by-id/py/gen/app.py").is_file());
    assert!(dir.join("by-path/py/gen/app.py").is_file());
    assert!(!dir.join("by-id/go").exists());
    assert!(!dir.join("by-path/go").exists());

    // Explicit -t overrides the configured entry target.
    let forced = run_in(&dir, &["build", "-t", "go", "--out", "forced", "app"]);
    assert_eq!(forced.status.code(), Some(0), "{}", stderr(&forced));
    assert!(dir.join("forced/go/gen/app/app.go").is_file());
    assert!(!dir.join("forced/py").exists());

    // Dependency package identities resolve to their owning dependency and
    // emit under _deps/<key>/.
    let dep = run_in(&dir, &["build", "--out", "dep-out", "util/math"]);
    assert_eq!(dep.status.code(), Some(0), "{}", stderr(&dep));
    assert!(dir.join("dep-out/ts/src/_deps/util/math.ts").is_file());
    assert!(!dir.join("dep-out/ts/src/math.ts").exists());

    // Profile out and per-entry target override base config.
    let ci = run_in(&dir, &["build", "--profile", "ci", "app"]);
    assert_eq!(ci.status.code(), Some(0), "{}", stderr(&ci));
    assert!(dir.join("ci-out/c/lt_api.h").is_file());
    assert!(!dir.join("base-out").exists());

    // --out overrides profile out.
    std::fs::remove_dir_all(dir.join("ci-out")).unwrap();
    let flag = run_in(
        &dir,
        &["build", "--profile", "ci", "app", "--out", "flag-out"],
    );
    assert_eq!(flag.status.code(), Some(0), "{}", stderr(&flag));
    assert!(dir.join("flag-out/c/lt_api.h").is_file());
    assert!(!dir.join("ci-out").exists());

    // [build] target applies when a profile removes build.packages.
    let fallback = run_in(
        &dir,
        &[
            "build",
            "--profile",
            "fallback",
            "app",
            "--out",
            "fallback-out-cmd",
        ],
    );
    assert_eq!(fallback.status.code(), Some(0), "{}", stderr(&fallback));
    assert!(dir.join("fallback-out-cmd/go/gen/app/app.go").is_file());

    // With no configured target, ts is the fallback.
    let default_ts = run_in(
        &dir,
        &[
            "build",
            "--profile",
            "default-ts",
            "app",
            "--out",
            "default-out-cmd",
        ],
    );
    assert_eq!(default_ts.status.code(), Some(0), "{}", stderr(&default_ts));
    assert!(dir.join("default-out-cmd/ts/src/app.ts").is_file());
}

#[test]
fn build_entry_errors_are_clear_for_invalid_entries_targets_and_empty_config() {
    let dir = temp_project("build-errors");
    write(
        &dir,
        "src/app.lt",
        "app :: package {\n  answer :: api () -> I64 { 42 }\n}\n",
    );
    write(&dir, "src/fs.lt", "fs :: native {\n}\n");
    write(&dir, "deps/util/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "deps/util/math.lt",
        "math :: package {\n  answer :: api () -> I64 { 43 }\n}\n",
    );

    // No entry and no [build.packages] is a clear usage/config error.
    write(&dir, "lt.toml", "[build]\ntarget = \"ts\"\n");
    let empty = run_in(&dir, &["build"]);
    assert_eq!(empty.status.code(), Some(2), "{:?}", empty);
    let err = stderr(&empty);
    assert!(
        err.contains("entry") && err.contains("build.packages"),
        "{err}"
    );

    // Explicit CLI target validation.
    let bad_flag = run_in(&dir, &["build", "-t", "ruby", "src/app.lt"]);
    assert_eq!(bad_flag.status.code(), Some(2), "{:?}", bad_flag);
    assert!(
        stderr(&bad_flag).contains("unknown target"),
        "{}",
        stderr(&bad_flag)
    );

    // Manifest target validation.
    write(&dir, "lt.toml", "[build.packages]\napp = \"ruby\"\n");
    let bad_manifest = run_in(&dir, &["build"]);
    assert_eq!(bad_manifest.status.code(), Some(1), "{:?}", bad_manifest);
    let err = stderr(&bad_manifest);
    assert!(
        err.contains("unknown target") && err.contains("ruby"),
        "{err}"
    );

    write(&dir, "lt.toml", "[build.packages]\nstd = \"ts\"\n");
    let std_entry = run_in(&dir, &["build"]);
    assert_eq!(std_entry.status.code(), Some(1), "{:?}", std_entry);
    assert!(stderr(&std_entry).contains("std"), "{}", stderr(&std_entry));

    write(
        &dir,
        "lt.toml",
        "[dependencies]\nutil = { path = \"deps/util\" }\n\n[build.packages]\nmissing = \"ts\"\n",
    );
    let unknown = run_in(&dir, &["build"]);
    assert_eq!(unknown.status.code(), Some(1), "{:?}", unknown);
    let err = stderr(&unknown);
    assert!(
        err.contains("missing") && err.contains("not found"),
        "{err}"
    );

    write(
        &dir,
        "lt.toml",
        "[dependencies]\nutil = { path = \"deps/util\" }\n\n[build.packages]\nfs = \"ts\"\n",
    );
    let native = run_in(&dir, &["build"]);
    assert_eq!(native.status.code(), Some(1), "{:?}", native);
    assert!(stderr(&native).contains("Native"), "{}", stderr(&native));

    write(
        &dir,
        "lt.toml",
        "[dependencies]\nutil = { path = \"deps/util\" }\n\n[build.packages]\n\"util/missing\" = \"ts\"\n",
    );
    let unknown_dep = run_in(&dir, &["build"]);
    assert_eq!(unknown_dep.status.code(), Some(1), "{:?}", unknown_dep);
    let err = stderr(&unknown_dep);
    assert!(
        err.contains("util/missing") && err.contains("not found"),
        "{err}"
    );

    write(
        &dir,
        "lt.toml",
        "[dependencies]\nutil = { path = \"deps/util\" }\n\n[build.packages]\n\"other/math\" = \"ts\"\n",
    );
    let non_direct = run_in(&dir, &["build"]);
    assert_eq!(non_direct.status.code(), Some(1), "{:?}", non_direct);
    let err = stderr(&non_direct);
    assert!(err.contains("not a direct dependency"), "{err}");

    write(
        &dir,
        "lt.toml",
        "[dependencies]\nutil = { path = \"deps/util\" }\n",
    );
    let unknown_identity = run_in(&dir, &["build", "missing"]);
    assert_eq!(
        unknown_identity.status.code(),
        Some(1),
        "{:?}",
        unknown_identity
    );
    assert!(
        stderr(&unknown_identity).contains("not found"),
        "{}",
        stderr(&unknown_identity)
    );
}

#[test]
fn build_stops_on_the_first_failed_target_group() {
    let dir = temp_project("stop-group");
    write(
        &dir,
        "lt.toml",
        r#"
[build]
out = "stop-out"

[build.packages]
a_bad = "py"
z_good = "c"
"#,
    );
    write(
        &dir,
        "src/a_bad.lt",
        "a_bad :: package {\n  broken :: () -> I64 { \"not an int\" }\n\n  expose { broken }\n}\n",
    );
    write(
        &dir,
        "src/z_good.lt",
        "z_good :: package {\n  answer :: api () -> I64 { 9 }\n}\n",
    );

    let output = run_in(&dir, &["build"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    assert!(
        stderr(&output).contains("expected `I64`") || stderr(&output).contains("type"),
        "{}",
        stderr(&output)
    );
    assert!(
        !dir.join("stop-out/c").exists(),
        "a later target group must not run after an earlier group fails"
    );
}

const CONFIG_VALID_SKELETON: &str = r#"lt_config :: package {
  map { Map } :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {
    scripts: Map<Utf8, ConfigScript> :: map.empty().insert(
      "hello",
      ConfigScript(argv: ["sh", "-c", "printf lt"], cwd: None, description: None)
    )
    deps: Map<Utf8, ConfigDependency> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    CONFIG_BODY
  }

  expose { config }
}
"#;

fn config_fixture(body: &str) -> String {
    CONFIG_VALID_SKELETON.replace("CONFIG_BODY", body)
}

#[test]
fn lt_config_overlay_is_final_layer_and_merges_with_remove_rules() {
    let dir = temp_project("lt-config-merge");
    write(
        &dir,
        "lt.toml",
        r#"
[build]
out = "base-out"
target = "ts"

[scripts]
hello = ["sh", "-c", "printf base"]
old = ["sh", "-c", "printf old"]

[profiles.ci.build]
out = "ci-out"
target = "py"
"#,
    );
    write(
        &dir,
        "lt.config.lt",
        &config_fixture(
            r#"ConfigOverlay(
      build: Some(ConfigBuild(out: Some("lt-out"), target: Some("ts"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: ["scripts.old"]
    )"#,
        ),
    );
    write(&dir, "app.lt", APP);

    let build = run_in(&dir, &["build", "--profile", "ci", "app.lt"]);
    assert_eq!(build.status.code(), Some(0), "{}", stderr(&build));
    assert!(dir.join("lt-out/ts/src/app.ts").is_file());
    assert!(!dir.join("ci-out").exists());
    assert!(!dir.join("base-out").exists());

    let run = run_in(&dir, &["run", "--profile", "ci", "hello"]);
    assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
    assert_eq!(stdout(&run), "lt");

    let list = run_in(&dir, &["run", "--profile", "ci", "--list"]);
    assert_eq!(list.status.code(), Some(0), "{}", stderr(&list));
    let listing = stdout(&list);
    assert!(listing.contains("hello"), "{listing}");
    assert!(!listing.contains("old"), "{listing}");
}

#[test]
fn lt_config_context_exposes_command_profiles_root_and_config_vars() {
    let dir = temp_project("lt-config-context");
    write(&dir, "lt.toml", "[build]\nout = \"base-out\"\n");
    write(
        &dir,
        "lt.config.lt",
        r#"lt_config :: package {
  list { List }, map { Map }, utf8 :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {
    label: Utf8 :: match ctx.vars["label"] {
      Some(value) => value
      None => "none"
    }
    first: Utf8 :: match ctx.profiles.get(0) {
      Some(value) => value
      None => "none"
    }
    root_tag: Utf8 :: if ctx.root.contains("lt-config-context-") { "root-ok" } else { "root-bad" }
    out_dir: Utf8 :: `${ctx.command}-${ctx.profile}-${ctx.profiles.len()}-${first}-${root_tag}-${label}`
    target: Utf8 :: if ctx.command == "test" { "py" } else { "ts" }
    scripts: Map<Utf8, ConfigScript> :: map.empty()
    deps: Map<Utf8, ConfigDependency> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    ConfigOverlay(
      build: Some(ConfigBuild(out: Some(out_dir), target: Some(target), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: ["scripts.unused"]
    )
  }

  expose { config }
}
"#,
    );
    // Provide the selected profiles and removed script so the overlay is valid.
    write(
        &dir,
        "lt.toml",
        "[build]\nout = \"base-out\"\n[profiles.one]\n[profiles.two]\n[scripts]\nunused = [\"sh\", \"-c\", \"true\"]\n",
    );
    write(&dir, "app.lt", APP);

    let build = run_in(
        &dir,
        &[
            "build",
            "--profile",
            "one",
            "--profile",
            "two",
            "--config-var",
            "label=blue",
            "app.lt",
        ],
    );
    assert_eq!(build.status.code(), Some(0), "{}", stderr(&build));
    assert!(
        dir.join("build-two-2-one-root-ok-blue/ts/src/app.ts")
            .is_file(),
        "expected context-derived out directory; stderr: {}",
        stderr(&build)
    );

    let check = run_in(
        &dir,
        &[
            "check",
            "--profile",
            "one",
            "--profile",
            "two",
            "--config-var=label=green",
            "app.lt",
        ],
    );
    assert_eq!(check.status.code(), Some(0), "{}", stderr(&check));

    write(&dir, "suite.lt", SUITE);
    let test = run_in(
        &dir,
        &[
            "test",
            "--profile",
            "two",
            "--config-var=label=red",
            "suite.lt",
        ],
    );
    assert_eq!(test.status.code(), Some(0), "{}", stderr(&test));
    assert!(
        dir.join("test-two-1-two-root-ok-red/py/tests/test_suite.py")
            .is_file(),
        "expected test command context; stderr: {}",
        stderr(&test)
    );
}

#[test]
fn lt_config_errors_are_reported_with_file_and_line_context() {
    let dir = temp_project("lt-config-errors");
    write(&dir, "lt.toml", "");
    write(&dir, "app.lt", APP);

    write(
        &dir,
        "lt.config.lt",
        &config_fixture(
            r#"ConfigOverlay(
      build: Some(ConfigBuild(out: Some(42), target: Some("ts"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: ["scripts.unused"]
    )"#,
        ),
    );
    let output = run_in(&dir, &["build", "app.lt"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("lt.config.lt:"), "{err}");
    assert!(err.contains("-->"), "{err}");
    assert!(err.contains("lt.config.lt:12:"), "{err}");

    write(
        &dir,
        "lt.config.lt",
        "lt_config :: package {\n  helper :: use\n}\n",
    );
    let output = run_in(&dir, &["check", "app.lt"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("may import only from `std`"), "{err}");
    assert!(err.contains("lt.config.lt:"), "{err}");

    for package in ["fs", "net", "env"] {
        write(
            &dir,
            "lt.config.lt",
            &format!("lt_config :: package {{\n  {package} :: use \"std\"\n}}\n"),
        );
        let output = run_in(&dir, &["build", "app.lt"]);
        assert_eq!(output.status.code(), Some(1), "{package}: {:?}", output);
        let err = stderr(&output);
        assert!(err.contains("pure"), "{package}: {err}");
        assert!(err.contains(&format!("std.{package}")), "{package}: {err}");
        assert!(err.contains("lt.config.lt:"), "{package}: {err}");
    }
}

#[test]
fn lt_config_rejects_identity_unknown_and_invalid_overlay_fields() {
    let dir = temp_project("lt-config-invalid");
    write(&dir, "lt.toml", "");
    write(&dir, "app.lt", APP);

    write(
        &dir,
        "lt.config.lt",
        &config_fixture(
            r#"ConfigOverlay(
      build: Some(ConfigBuild(out: Some("ok"), target: Some("ts"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: ["package.name"]
    )"#,
        ),
    );
    let output = run_in(&dir, &["build", "app.lt"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("identity"), "{err}");
    assert!(err.contains("lt.config.lt"), "{err}");

    write(
        &dir,
        "lt.config.lt",
        &config_fixture(
            r#"ConfigOverlay(
      build: Some(ConfigBuild(out: Some("ok"), target: Some("bogus"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
        ),
    );
    let output = run_in(&dir, &["build", "app.lt"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("unknown target"), "{err}");
    assert!(err.contains("lt.config.lt"), "{err}");

    write(
        &dir,
        "lt.config.lt",
        &config_fixture(
            r#"ConfigOverlay(
      build: Some(ConfigBuild(out: Some("ok"), target: Some("ts"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      package: None
    )"#,
        ),
    );
    let output = run_in(&dir, &["build", "app.lt"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("lt.config.lt:"), "{err}");
    assert!(err.contains("package"), "{err}");
    assert!(err.contains("field") || err.contains("unknown"), "{err}");

    write(
        &dir,
        "lt.config.lt",
        &config_fixture(
            r#"ConfigOverlay(
      build: Some(ConfigBuild(out: Some("ok"), target: Some("ts"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      profiles: map.empty()
    )"#,
        ),
    );
    let output = run_in(&dir, &["build", "app.lt"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("lt.config.lt:"), "{err}");
    assert!(err.contains("profiles"), "{err}");
}

#[test]
fn lt_config_evaluation_is_deterministic_for_identical_context() {
    let dir = temp_project("lt-config-determinism");
    write(
        &dir,
        "lt.toml",
        "[scripts]\nunused = [\"sh\", \"-c\", \"true\"]\n",
    );
    write(
        &dir,
        "lt.config.lt",
        r#"lt_config :: package {
  map { Map } :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {
    target: Utf8 :: if ctx.command == "build" { "ts" } else { "py" }
    scripts: Map<Utf8, ConfigScript> :: map.empty().insert(
      "hello",
      ConfigScript(argv: ["sh", "-c", "printf det"], cwd: None, description: None)
    )
    deps: Map<Utf8, ConfigDependency> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    ConfigOverlay(
      build: Some(ConfigBuild(out: Some("det-out"), target: Some(target), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: ["scripts.unused"]
    )
  }

  expose { config }
}
"#,
    );
    write(&dir, "app.lt", APP);

    let first = run_in(&dir, &["build", "--config-var", "key=value", "app.lt"]);
    assert_eq!(first.status.code(), Some(0), "{}", stderr(&first));
    let artifact = dir.join("det-out/ts/src/app.ts");
    let first_bytes = std::fs::read(&artifact).unwrap();

    let second = run_in(&dir, &["build", "--config-var", "key=value", "app.lt"]);
    assert_eq!(second.status.code(), Some(0), "{}", stderr(&second));
    assert_eq!(std::fs::read(&artifact).unwrap(), first_bytes);

    let list_one = run_in(&dir, &["run", "--list"]);
    let list_two = run_in(&dir, &["run", "--list"]);
    assert_eq!(list_one.status.code(), Some(0), "{}", stderr(&list_one));
    assert_eq!(list_two.status.code(), Some(0), "{}", stderr(&list_two));
    assert_eq!(stdout(&list_one), stdout(&list_two));
    assert!(stdout(&list_one).contains("hello"));
    assert!(!stdout(&list_one).contains("unused"));
}

#[test]
fn check_validates_all_profiles_and_config_even_when_not_selected() {
    let dir = temp_project("check-all-profile-schema");
    write(&dir, "app.lt", APP);
    write(
        &dir,
        "lt.toml",
        r#"
[scripts]
keep = ["sh", "-c", "true"]

[profiles.broken]
remove = ["scripts.missing"]
"#,
    );
    let output = run_in(&dir, &["check", "app.lt"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("broken"), "{err}");
    assert!(err.contains("missing"), "{err}");

    // The root lt.config.lt is evaluated for every profile, so an invalid
    // value produced only by an unselected profile is still rejected.
    write(
        &dir,
        "lt.toml",
        r#"
[profiles.broken]
"#,
    );
    write(
        &dir,
        "lt.config.lt",
        &config_fixture(
            r#"target: Utf8 :: if ctx.profile == "broken" { "ruby" } else { "ts" }
    ConfigOverlay(
      build: Some(ConfigBuild(out: Some("out"), target: Some(target), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
        ),
    );
    let output = run_in(&dir, &["check", "app.lt"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(
        err.contains("unknown target") && err.contains("ruby"),
        "{err}"
    );
}

#[test]
fn check_validates_member_manifest_profiles() {
    let dir = temp_project("check-member-profile");
    write(&dir, "app.lt", APP);
    write(&dir, "lt.toml", "[workspace]\nmembers = [\"member\"]\n");
    write(
        &dir,
        "member/lt.toml",
        r#"
[scripts]
keep = ["sh", "-c", "true"]

[profiles.broken]
remove = ["scripts.missing"]
"#,
    );
    let output = run_in(&dir, &["check", "app.lt"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("broken"), "{err}");
    assert!(err.contains("missing"), "{err}");
}

#[test]
fn check_all_profiles_checks_base_and_each_defined_profile() {
    let dir = temp_project("check-all-profiles-source");
    write_dependency(
        &dir,
        "dep_base",
        "  value :: () -> I64 { 1 }\n\n  expose { value }\n",
    );
    write_dependency(
        &dir,
        "dep_a",
        "  value :: () -> I64 { 2 }\n  only_a :: () -> I64 { 2 }\n\n  expose { only_a, value }\n",
    );
    write_dependency(
        &dir,
        "dep_b",
        "  value :: () -> I64 { 3 }\n\n  expose { value }\n",
    );
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
util = { path = "dep_base" }

[profiles.a.dependencies]
util = { path = "dep_a" }

[profiles.b.dependencies]
util = { path = "dep_b" }
"#,
    );
    write(
        &dir,
        "app.lt",
        "app :: package {\n  util { value } :: use \"util\"\n  answer :: () -> I64 { value() }\n\n  expose { answer }\n}\n",
    );
    write(
        &dir,
        "only_a.lt",
        "only_a :: package {\n  util { only_a } :: use \"util\"\n  answer :: () -> I64 { only_a() }\n\n  expose { answer }\n}\n",
    );
    let update = run_in(&dir, &["update", "--all"]);
    assert_eq!(update.status.code(), Some(0), "{}", stderr(&update));

    let base = run_in(&dir, &["check", "app.lt"]);
    assert_eq!(base.status.code(), Some(0), "{}", stderr(&base));

    let all = run_in(&dir, &["check", "--all-profiles", "app.lt"]);
    assert_eq!(all.status.code(), Some(0), "{}", stderr(&all));

    let only = run_in(&dir, &["check", "--profile", "a", "only_a.lt"]);
    assert_eq!(only.status.code(), Some(0), "{}", stderr(&only));

    let all_only = run_in(&dir, &["check", "--all-profiles", "only_a.lt"]);
    assert_eq!(all_only.status.code(), Some(1), "{:?}", all_only);
    let err = stderr(&all_only);
    assert!(err.contains("only_a"), "{err}");
}

const PROFILE_NATIVE_FS: &str =
    "fs :: native {\n  echo :: (text: Utf8) -> Utf8\n\n  expose { echo }\n}\n";
const PROFILE_NATIVE_APP: &str = "app :: package {\n  fs { echo } :: use\n  answer :: (name: Utf8) -> Utf8 { echo(name) }\n\n  expose { answer }\n}\n";
const PROFILE_NATIVE_SUITE: &str = "suite :: package {\n  expect :: use \"std\"\n  fs { echo } :: use\n  sample :: test {\n    expect.eq(echo(\"hi\"), \"hi\")\n  }\n}\n";

fn profile_native_plugin() -> String {
    String::from(
        r#"import json, pathlib, sys
args = sys.argv[1:]
tag = args[0] if args and not args[0].startswith("--") else "base"
contract = json.loads(pathlib.Path(args[args.index("--contract") + 1]).read_text())
out = pathlib.Path(args[args.index("--out") + 1])
pathlib.Path("provider-" + tag).write_text(tag)
target = contract["target"]
fn = contract["functions"][0]
impl = fn["impl_name"]
if target == "py":
    arg = fn["params"][0]["target_type"]
    ret = fn["ret"]["target_type"]
    (out / "fs_impl.py").write_text(f"def {impl}(text: {arg}) -> {ret}:\n    return text\n")
    files = ["fs_impl.py"]
elif target == "ts":
    (out / "fs_impl.ts").write_text(
        f"export function {impl}(text: string): string {{ return text; }}\n"
    )
    files = ["fs_impl.ts"]
else:
    raise SystemExit(f"unsupported target {target}")
(out / "result.json").write_text(json.dumps({"protocol_version": 1, "files": files}))
"#,
    )
}

#[test]
fn build_and_test_use_profile_native_providers_and_target() {
    let dir = temp_project("profile-native");
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]

[build]
out = "base-out"
target = "ts"

[native."fs"]
ts = ["python3", "plugin.py", "base"]

[profiles.ci.build]
out = "ci-out"
target = "py"

[profiles.ci.native."fs"]
py = ["python3", "plugin.py", "ci"]
"#,
    );
    write(&dir, "plugin.py", &profile_native_plugin());
    write(&dir, "fs.lt", PROFILE_NATIVE_FS);
    write(&dir, "app.lt", PROFILE_NATIVE_APP);
    write(&dir, "suite.lt", PROFILE_NATIVE_SUITE);

    let build = run_in(&dir, &["build", "--profile", "ci", "app.lt"]);
    assert_eq!(build.status.code(), Some(0), "{}", stderr(&build));
    assert!(dir.join("ci-out/py/gen/fs.py").is_file());
    assert!(dir.join("provider-ci").is_file());

    let _ = std::fs::remove_file(dir.join("provider-ci"));
    let test = run_in(&dir, &["test", "--profile", "ci", "suite.lt"]);
    assert_eq!(test.status.code(), Some(0), "{}", stderr(&test));
    assert!(dir.join("ci-out/py/tests/test_suite.py").is_file());
    assert!(dir.join("provider-ci").is_file());

    let _ = std::fs::remove_file(dir.join("provider-base"));
    let base = run_in(&dir, &["build", "app.lt"]);
    assert_eq!(base.status.code(), Some(0), "{}", stderr(&base));
    assert!(dir.join("base-out/ts/src/fs.ts").is_file());
    assert!(dir.join("provider-base").is_file());
}

#[test]
fn build_and_test_follow_profile_api_boundary() {
    let dir = temp_project("profile-boundary");
    write(
        &dir,
        "lt.toml",
        r#"
[api]
boundary = "convert"

[build]
out = "base-out"

[profiles.strict.api]
boundary = "trap"
[profiles.strict.build]
out = "strict-out"
"#,
    );
    let source = r#"boundary_app :: package {
  expect :: use "std"
  echo_ascii :: api (a: Ascii) -> Ascii { a }
  smoke :: test { expect.eq(1, 1) }

  expose { echo_ascii }
}
"#;
    write(&dir, "app.lt", source);

    let base = run_in(&dir, &["build", "app.lt"]);
    assert_eq!(base.status.code(), Some(0), "{}", stderr(&base));
    let base_ts = std::fs::read_to_string(dir.join("base-out/ts/src/boundary_app.ts")).unwrap();
    assert!(base_ts.contains("\"convert\""), "{base_ts}");

    let strict = run_in(&dir, &["build", "--profile", "strict", "app.lt"]);
    assert_eq!(strict.status.code(), Some(0), "{}", stderr(&strict));
    let strict_ts = std::fs::read_to_string(dir.join("strict-out/ts/src/boundary_app.ts")).unwrap();
    assert!(strict_ts.contains("\"trap\""), "{strict_ts}");

    let test = run_in(&dir, &["test", "--profile", "strict", "app.lt"]);
    assert_eq!(test.status.code(), Some(0), "{}", stderr(&test));
    let test_ts = std::fs::read_to_string(dir.join("strict-out/ts/src/boundary_app.ts"))
        .or_else(|_| std::fs::read_to_string(dir.join("strict-out/ts/tests/boundary_app.test.ts")))
        .unwrap();
    assert!(
        test_ts.contains("\"trap\""),
        "test emission must use profile boundary: {test_ts}"
    );
}

#[test]
fn call_uses_selected_profile_dependencies_and_target() {
    let dir = temp_project("call-profile");
    write_dependency(
        &dir,
        "dep_a",
        "  value :: () -> I64 { 11 }\n  only_a :: () -> I64 { 11 }\n\n  expose { only_a, value }\n",
    );
    write_dependency(
        &dir,
        "dep_b",
        "  value :: () -> I64 { 22 }\n\n  expose { value }\n",
    );
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
dep = { path = "dep_a" }

[profiles.a.dependencies]
dep = { path = "dep_a" }

[profiles.b.dependencies]
dep = { path = "dep_b" }
"#,
    );
    write(
        &dir,
        "app.lt",
        "app :: package {\n  util { value } :: use \"dep\"\n  answer :: () -> I64 { value() }\n\n  expose { answer }\n}\n",
    );

    let a = run_in(&dir, &["call", "--profile", "a", "dep::util.value"]);
    assert_eq!(a.status.code(), Some(0), "{}", stderr(&a));
    assert_eq!(stdout(&a).trim(), "11");

    let b_env = run_in_env(
        &dir,
        &["call", "--target", "py", "dep::util.value"],
        &[("LT_PROFILE", "b")],
    );
    assert_eq!(b_env.status.code(), Some(0), "{}", stderr(&b_env));
    assert_eq!(stdout(&b_env).trim(), "22");

    let list = run_in(&dir, &["call", "--list", "--profile", "b"]);
    assert_eq!(list.status.code(), Some(0), "{}", stderr(&list));
    assert!(stdout(&list).contains("dep::util"));

    let unknown = run_in(&dir, &["call", "--profile", "missing", "dep::util.value"]);
    assert_eq!(unknown.status.code(), Some(1), "{:?}", unknown);
    assert!(
        stderr(&unknown).contains("unknown project profile"),
        "{}",
        stderr(&unknown)
    );
}

#[test]
fn api_uses_profile_dependencies_and_target_while_explicit_flag_wins() {
    let dir = temp_project("api-profile");
    write_dependency(
        &dir,
        "dep_a",
        "  only_a :: () -> I64 { 11 }\n\n  expose { only_a }\n",
    );
    write_dependency(
        &dir,
        "dep_b",
        "  only_b :: () -> I64 { 22 }\n\n  expose { only_b }\n",
    );
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
dep = { path = "dep_a" }

[profiles.a.build]
target = "py"
[profiles.a.dependencies]
dep = { path = "dep_a" }

[profiles.b.dependencies]
dep = { path = "dep_b" }
"#,
    );
    write(
        &dir,
        "app.lt",
        "app :: package {\n  util { only_a } :: use \"dep\"\n  answer :: api () -> I64 { only_a() }\n\n  expose { answer }\n}\n",
    );

    let a = run_in(&dir, &["api", "--profile", "a", "app.lt"]);
    assert_eq!(a.status.code(), Some(0), "{}", stderr(&a));
    let value: serde_json::Value = serde_json::from_slice(&a.stdout).unwrap();
    assert_eq!(value["target"], "py", "{value}");

    let explicit = run_in(&dir, &["api", "--profile", "a", "--target", "ts", "app.lt"]);
    assert_eq!(explicit.status.code(), Some(0), "{}", stderr(&explicit));
    let value: serde_json::Value = serde_json::from_slice(&explicit.stdout).unwrap();
    assert_eq!(value["target"], "ts", "{value}");

    let b = run_in(&dir, &["api", "--profile", "b", "app.lt"]);
    assert_eq!(b.status.code(), Some(1), "{:?}", b);
    assert!(
        stderr(&b).contains("only_a") || stderr(&b).contains("not exported"),
        "{}",
        stderr(&b)
    );
}

#[test]
fn verify_uses_profile_dependencies_and_default_target() {
    let dir = temp_project("verify-profile");
    write_dependency(
        &dir,
        "dep_a",
        "  id :: (x: I64) -> I64 { x }\n\n  expose { id }\n",
    );
    write_dependency(
        &dir,
        "dep_b",
        "  other :: (x: I64) -> I64 { x }\n\n  expose { other }\n",
    );
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
dep = { path = "dep_a" }

[profiles.a.build]
target = "py"
[profiles.a.dependencies]
dep = { path = "dep_a" }

[profiles.b.dependencies]
dep = { path = "dep_b" }
"#,
    );
    write(
        &dir,
        "app.lt",
        r#"app :: package {
  util { id } :: use "dep"
  identity :: api (x: I64) -> I64
    ensures out == x
  {
    id(x)
  }

  expose { identity }
}
"#,
    );
    let a = run_in(
        &dir,
        &[
            "verify",
            "--profile",
            "a",
            "--level",
            "contracts",
            "--seeds",
            "10",
            "--json",
            "app.lt",
        ],
    );
    assert_eq!(a.status.code(), Some(0), "{}", stderr(&a));
    let value: serde_json::Value = serde_json::from_slice(&a.stdout).unwrap();
    assert_eq!(value["targets"][0], "py", "{value}");

    let b = run_in(
        &dir,
        &["verify", "--profile", "b", "--level", "contracts", "app.lt"],
    );
    assert_eq!(b.status.code(), Some(2), "{:?}", b);
    assert!(
        stderr(&b).contains("id") || stderr(&b).contains("not exported"),
        "{}",
        stderr(&b)
    );
}

fn write_playground_fixture(root: &Path) {
    write(
        root,
        "features.toml",
        r##"
[[feature]]
id = "demo/run"
group = "basic"
title = "Demo"
spec = "#1"

[[feature]]
id = "demo/diag"
group = "debugging"
title = "Diagnostics"
spec = "#2"
"##,
    );
    write(
        root,
        "curriculum.toml",
        r#"
[[chapter]]
id = "start"
title = "Start"
cases = ["demo/ok", "diag/bad"]
"#,
    );
    write(
        root,
        "cases/demo/ok.lt",
        "ok :: package {\n  expect :: use \"std\"\n  id :: (n: I64) -> I64 { n }\n  smoke :: test { expect.eq(id(1), 1) }\n\n  expose { id }\n}\n",
    );
    write(
        root,
        "cases/demo/ok.toml",
        "title = \"OK\"\nfeature = \"demo/run\"\n",
    );
    write(
        root,
        "diagnostics/bad.lt",
        "bad :: package {\n  A :: struct { field: Missing }\n\n  expose { A }\n}\n",
    );
    write(
        root,
        "diagnostics/bad.toml",
        "title = \"Bad\"\nfeature = \"demo/diag\"\nexpect = \"unknown type\"\n",
    );
}

#[test]
fn playground_accepts_profiles_and_uses_effective_config_context() {
    let dir = temp_project("playground-profile");
    let corpus = dir.join("corpus");
    write_playground_fixture(&corpus);
    write(
        &dir,
        "lt.toml",
        r#"
[build]
out = "base-out"
[profiles.ci]
"#,
    );
    write(
        &dir,
        "lt.config.lt",
        &config_fixture(
            r#"target: Utf8 :: if ctx.command == "playground" && ctx.profile == "ci" { "ruby" } else { "ts" }
    ConfigOverlay(
      build: Some(ConfigBuild(out: Some("out"), target: Some(target), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
        ),
    );
    let out = dir.join("out/corpus.json");
    let ok = run_in(
        &dir,
        &[
            "playground",
            "--root",
            corpus.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
            "--allow-stale",
        ],
    );
    assert_eq!(ok.status.code(), Some(0), "{}", stderr(&ok));
    assert!(out.is_file());

    let bad = run_in(
        &dir,
        &[
            "playground",
            "--profile",
            "ci",
            "--root",
            corpus.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
            "--allow-stale",
        ],
    );
    assert_eq!(bad.status.code(), Some(1), "{:?}", bad);
    assert!(stderr(&bad).contains("unknown target"), "{}", stderr(&bad));

    let unknown = run_in(
        &dir,
        &[
            "playground",
            "--profile",
            "missing",
            "--root",
            corpus.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
            "--allow-stale",
        ],
    );
    assert_eq!(unknown.status.code(), Some(1), "{:?}", unknown);
    assert!(
        stderr(&unknown).contains("unknown project profile"),
        "{}",
        stderr(&unknown)
    );
}

#[test]
fn migrate_follows_selected_manifest_profile() {
    let dir = temp_project("migrate-profile");
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
blog = { git = "https://github.com/acme/blog", version = "v1.0.0" }

[profiles.ci.dependencies]
blog = { git = "https://github.com/acme/blog", version = "v1.2.0" }
"#,
    );
    let legacy = "import post { Post } \"https://raw.githubusercontent.com/acme/blog/v1.2.0/src/post.lt\"\n\napp :: package {\n  keep :: (p: Post) -> Post { p }\n\n  expose { keep }\n}\n";
    write(&dir, "src/app.lt", legacy);
    let manifest_before = std::fs::read_to_string(dir.join("lt.toml")).unwrap();

    let without = run_in(&dir, &["migrate", "src"]);
    assert_eq!(without.status.code(), Some(1), "{:?}", without);
    assert!(
        stderr(&without).contains("already pinned"),
        "{}",
        stderr(&without)
    );

    let with = run_in(&dir, &["migrate", "--profile", "ci", "--write", "src"]);
    assert_eq!(with.status.code(), Some(0), "{}", stderr(&with));
    let app = std::fs::read_to_string(dir.join("src/app.lt")).unwrap();
    assert!(app.contains("post { Post } :: use \"blog\""), "{app}");
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
        manifest_before,
        "migrate must not fold profile config into the base manifest"
    );

    let unknown = run_in(&dir, &["migrate", "--profile", "missing", "src"]);
    assert_eq!(unknown.status.code(), Some(1), "{:?}", unknown);
    assert!(
        stderr(&unknown).contains("unknown project profile"),
        "{}",
        stderr(&unknown)
    );
}

#[test]
fn fmt_and_init_are_profile_agnostic_and_reject_profile_flags() {
    let dir = temp_project("fmt-init-profile");
    let source = dir.join("app.lt");
    std::fs::write(&source, "app :: package{}\n").unwrap();
    let original = std::fs::read(&source).unwrap();

    let fmt_profile = run_in(&dir, &["fmt", "--profile", "ci", "app.lt"]);
    assert_eq!(fmt_profile.status.code(), Some(2), "{:?}", fmt_profile);
    assert!(
        stderr(&fmt_profile).contains("--profile"),
        "{}",
        stderr(&fmt_profile)
    );
    assert_eq!(std::fs::read(&source).unwrap(), original);

    let fmt_env = run_in_env(&dir, &["fmt", "app.lt"], &[("LT_PROFILE", "ci")]);
    assert_eq!(fmt_env.status.code(), Some(0), "{}", stderr(&fmt_env));

    let target = dir.join("fresh");
    let init_profile = run_in(&dir, &["init", "--profile", "ci", target.to_str().unwrap()]);
    assert_eq!(init_profile.status.code(), Some(2), "{:?}", init_profile);
    assert!(
        stderr(&init_profile).contains("--profile"),
        "{}",
        stderr(&init_profile)
    );
    assert!(!target.exists());

    let init_env = run_in_env(
        &dir,
        &["init", "--name", "fresh", target.to_str().unwrap()],
        &[("LT_PROFILE", "ci")],
    );
    assert_eq!(init_env.status.code(), Some(0), "{}", stderr(&init_env));
    assert!(target.join("lt.toml").is_file());
}

#[test]
fn workspace_root_config_overlay_applies_after_member_dependency_merge() {
    let dir = temp_project("workspace-overlay-final");
    write(
        &dir,
        "lt.toml",
        r#"
[workspace]
members = ["app"]

[build]
out = "overlay-out"
target = "ts"

[dependencies]
util = { path = "deps/root-base" }
"#,
    );
    write(
        &dir,
        "lt.config.lt",
        r#"lt_config :: package {
  map { Map } :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {
    dependencies: Map<Utf8, ConfigDependency> :: map.empty().insert(
      "extra",
      ConfigDependency(
        git: None,
        path: Some("deps/overlay-extra"),
        registry: None,
        version: None,
        root: None
      )
    )
    scripts: Map<Utf8, ConfigScript> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    ConfigOverlay(
      build: Some(ConfigBuild(out: Some("overlay-out"), target: Some("ts"), packages: map.empty())),
      dependencies: dependencies,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )
  }

  expose { config }
}
"#,
    );
    write(
        &dir,
        "app/lt.toml",
        "[dependencies]\nextra = { path = \"../deps/member-extra\" }\n",
    );
    write(&dir, "deps/root-base/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "deps/root-base/util.lt",
        "util :: package {\n  value :: () -> I64 { 1 }\n\n  expose { value }\n}\n",
    );
    write(&dir, "deps/member-extra/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "deps/member-extra/extra.lt",
        "extra :: package {\n  value :: () -> I64 { 2 }\n\n  expose { value }\n}\n",
    );
    write(&dir, "deps/overlay-extra/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "deps/overlay-extra/extra.lt",
        "extra :: package {\n  value :: () -> I64 { 3 }\n\n  expose { value }\n}\n",
    );
    write(
        &dir,
        "app/app.lt",
        "app :: package {\n  util { value as util_value } :: use \"util\"\n  extra { value as extra_value } :: use \"extra\"\n  answer :: () -> I64 { util_value() }\n  extra_answer :: () -> I64 { extra_value() }\n\n  expose { answer, extra_answer }\n}\n",
    );

    for (label, cwd, entry) in [
        ("root", dir.to_path_buf(), "app/app.lt"),
        ("member", dir.join("app"), "app.lt"),
    ] {
        let build = run_in(&cwd, &["build", entry]);
        assert_eq!(build.status.code(), Some(0), "{label}: {}", stderr(&build));
        let emitted = find_file(&dir.join("overlay-out"), "extra.ts")
            .unwrap_or_else(|| panic!("{label}: missing emitted extra.ts"));
        let text = std::fs::read_to_string(emitted).unwrap();
        assert!(text.contains('3'), "{label}: {text}");
        let _ = std::fs::remove_dir_all(dir.join("overlay-out"));
    }
}

fn write_workspace_dependency(dir: &Path, path: &str, package: &str, value: i64) {
    write(dir, &format!("{path}/lt.toml"), "[dependencies]\n");
    write(
        dir,
        &format!("{path}/{package}.lt"),
        &format!("{package} :: package {{\n  value :: () -> I64 {{ {value} }}\n\n  expose {{ value }}\n}}\n"),
    );
}

#[test]
fn workspace_profiles_compose_same_name_root_and_member_from_files() {
    let dir = temp_project("workspace-compose");
    write(
        &dir,
        "lt.toml",
        r#"
[workspace]
members = ["app"]

[build]
out = "base-root"
target = "ts"

[dependencies]
util = { path = "deps/root-base" }

[profiles.ci.build]
out = "ci-root"
target = "py"

[profiles.ci.dependencies]
util = { path = "deps/root-ci" }
"#,
    );
    write(
        &dir,
        "app/lt.toml",
        r#"
[dependencies]
extra = { path = "../deps/member-base" }
"#,
    );
    write(
        &dir,
        "app/lt.profiles/ci.toml",
        r#"
[dependencies]
extra = { path = "../deps/member-ci" }
"#,
    );
    write_workspace_dependency(&dir, "deps/root-base", "util", 10);
    write_workspace_dependency(&dir, "deps/root-ci", "util", 11);
    write_workspace_dependency(&dir, "deps/member-base", "extra", 20);
    write_workspace_dependency(&dir, "deps/member-ci", "extra", 22);
    write(
        &dir,
        "app/app.lt",
        "app :: package {\n  util { value as util_value } :: use \"util\"\n  extra { value as extra_value } :: use \"extra\"\n  answer :: () -> I64 { util_value() }\n  extra_answer :: () -> I64 { extra_value() }\n\n  expose { answer, extra_answer }\n}\n",
    );

    let update = run_in(&dir, &["update", "--all"]);
    assert_eq!(update.status.code(), Some(0), "{}", stderr(&update));
    let lock = std::fs::read_to_string(dir.join("lt.lock")).unwrap();
    assert!(lock.contains("profiles = [\"ci\"]"), "{lock}");
    assert!(lock.contains("path+deps/root-base"), "{lock}");
    assert!(lock.contains("path+deps/root-ci"), "{lock}");
    assert!(lock.contains("path+deps/member-base"), "{lock}");
    assert!(lock.contains("path+deps/member-ci"), "{lock}");

    for (label, cwd, entry, profile_args, out_dir, target, util_value, extra_value) in [
        (
            "root base",
            dir.to_path_buf(),
            "app/app.lt",
            vec![],
            "base-root",
            "ts",
            "10",
            "20",
        ),
        (
            "member base",
            dir.join("app"),
            "app.lt",
            vec![],
            "base-root",
            "ts",
            "10",
            "20",
        ),
        (
            "root ci",
            dir.to_path_buf(),
            "app/app.lt",
            vec!["--profile", "ci"],
            "ci-root",
            "py",
            "11",
            "22",
        ),
        (
            "member ci",
            dir.join("app"),
            "app.lt",
            vec!["--profile", "ci"],
            "ci-root",
            "py",
            "11",
            "22",
        ),
    ] {
        let mut args = vec!["build"];
        args.extend(profile_args);
        args.push(entry);
        let build = run_in(&cwd, &args);
        assert_eq!(build.status.code(), Some(0), "{label}: {}", stderr(&build));
        let root_out = dir.join(out_dir).join(target);
        let util_file = if target == "py" {
            find_file(&root_out, "util.py")
        } else {
            find_file(&root_out, "util.ts")
        }
        .unwrap_or_else(|| panic!("{label}: missing util module"));
        let extra_file = if target == "py" {
            find_file(&root_out, "extra.py")
        } else {
            find_file(&root_out, "extra.ts")
        }
        .unwrap_or_else(|| panic!("{label}: missing extra module"));
        let util_text = std::fs::read_to_string(util_file).unwrap();
        let extra_text = std::fs::read_to_string(extra_file).unwrap();
        assert!(util_text.contains(util_value), "{label}: {util_text}");
        assert!(extra_text.contains(extra_value), "{label}: {extra_text}");
        let _ = std::fs::remove_dir_all(dir.join(out_dir));
    }
}

#[test]
fn workspace_root_default_applies_to_members_and_member_default_is_rejected() {
    let dir = temp_project("workspace-default");
    write(
        &dir,
        "lt.toml",
        r#"
[workspace]
members = ["app"]

[profile]
default = "dev"

[build]
out = "base-root"
target = "ts"

[profiles.dev.build]
out = "dev-root"
target = "py"
"#,
    );
    write(
        &dir,
        "app/lt.toml",
        r#"
[scripts]
which = ["sh", "-c", "printf member-base"]

[profiles.dev.scripts]
which = ["sh", "-c", "printf member-dev"]
"#,
    );
    write(
        &dir,
        "app/app.lt",
        "app :: package {\n  id :: (x: I64) -> I64 { x }\n\n  expose { id }\n}\n",
    );

    let build = run_in(&dir.join("app"), &["build", "app.lt"]);
    assert_eq!(build.status.code(), Some(0), "{}", stderr(&build));
    assert!(dir.join("dev-root/py/gen/app.py").is_file());
    assert!(!dir.join("base-root").exists());

    let run = run_in(&dir.join("app"), &["run", "which"]);
    assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
    assert_eq!(stdout(&run), "member-dev");

    write(
        &dir,
        "app/lt.toml",
        r#"
[profile]
default = "dev"

[scripts]
which = ["sh", "-c", "printf member-base"]

[profiles.dev.scripts]
which = ["sh", "-c", "printf member-dev"]
"#,
    );
    let from_root = run_in(&dir, &["build", "app/app.lt"]);
    assert_eq!(from_root.status.code(), Some(1), "{:?}", from_root);
    let err = stderr(&from_root);
    assert!(err.contains("default"), "{err}");
    assert!(err.contains("workspace root"), "{err}");

    let from_member = run_in(&dir.join("app"), &["run", "which"]);
    assert_eq!(from_member.status.code(), Some(1), "{:?}", from_member);
    let err = stderr(&from_member);
    assert!(err.contains("default"), "{err}");
    assert!(err.contains("workspace root"), "{err}");
}

#[test]
fn workspace_member_profile_names_are_global_for_selection() {
    let dir = temp_project("workspace-member-only");
    write(
        &dir,
        "lt.toml",
        r#"
[workspace]
members = ["app"]

[build]
out = "solo-root"
target = "ts"
"#,
    );
    write(
        &dir,
        "app/lt.toml",
        r#"
[dependencies]
extra = { path = "../deps/base" }

[profiles.solo.dependencies]
extra = { path = "../deps/solo" }
"#,
    );
    write_workspace_dependency(&dir, "deps/base", "extra", 20);
    write_workspace_dependency(&dir, "deps/solo", "extra", 42);
    write(
        &dir,
        "app/app.lt",
        "app :: package {\n  extra { value } :: use \"extra\"\n  answer :: () -> I64 { value() }\n\n  expose { answer }\n}\n",
    );

    let update = run_in(&dir, &["update", "--all"]);
    assert_eq!(update.status.code(), Some(0), "{}", stderr(&update));
    let lock = std::fs::read_to_string(dir.join("lt.lock")).unwrap();
    assert!(lock.contains("profiles = [\"solo\"]"), "{lock}");

    for (label, cwd, entry) in [
        ("root", dir.to_path_buf(), "app/app.lt"),
        ("member", dir.join("app"), "app.lt"),
    ] {
        let build = run_in(&cwd, &["build", "--profile", "solo", entry]);
        assert_eq!(build.status.code(), Some(0), "{label}: {}", stderr(&build));
        let emitted = find_file(&dir.join("solo-root/ts"), "extra.ts")
            .unwrap_or_else(|| panic!("{label}: missing emitted extra.ts"));
        let text = std::fs::read_to_string(emitted).unwrap();
        assert!(text.contains("42"), "{label}: {text}");
        let _ = std::fs::remove_dir_all(dir.join("solo-root"));
    }
}

#[test]
fn workspace_profile_extends_stays_manifest_local() {
    let dir = temp_project("workspace-extends-local");
    write(
        &dir,
        "lt.toml",
        r#"
[workspace]
members = ["app"]

[profiles.root-profile]
extends = ["member-profile"]
"#,
    );
    write(
        &dir,
        "app/lt.toml",
        r#"
[profiles.member-profile]
[profiles.member-profile.build]
out = "member-out"
"#,
    );
    write(&dir, "app/app.lt", APP);

    let from_root = run_in(&dir, &["build", "app/app.lt"]);
    assert_eq!(from_root.status.code(), Some(1), "{:?}", from_root);
    let err = stderr(&from_root);
    assert!(err.contains("extends"), "{err}");
    assert!(err.contains("member-profile"), "{err}");

    // The reverse direction fails when loading the member manifest.
    write(
        &dir,
        "lt.toml",
        "[workspace]\nmembers = [\"app\"]\n\n[profiles.root-profile]\n",
    );
    write(
        &dir,
        "app/lt.toml",
        "[profiles.member-profile]\nextends = [\"root-profile\"]\n",
    );
    let from_member = run_in(
        &dir,
        &["build", "--profile", "member-profile", "app/app.lt"],
    );
    assert_eq!(from_member.status.code(), Some(1), "{:?}", from_member);
    let err = stderr(&from_member);
    assert!(err.contains("extends"), "{err}");
    assert!(err.contains("root-profile"), "{err}");
}

#[test]
fn workspace_dependency_conflicts_are_checked_per_effective_profile() {
    let dir = temp_project("workspace-profile-conflict");
    write(
        &dir,
        "lt.toml",
        r#"
[workspace]
members = ["app"]

[profiles.ci.dependencies]
util = { path = "deps/root-ci" }
"#,
    );
    write(
        &dir,
        "app/lt.toml",
        r#"
[profiles.ci.dependencies]
util = { path = "../deps/member-ci" }
"#,
    );
    write(&dir, "app/app.lt", APP);
    write_workspace_dependency(&dir, "deps/root-ci", "util", 1);
    write_workspace_dependency(&dir, "deps/member-ci", "util", 2);

    let base = run_in(&dir, &["build", "app/app.lt"]);
    assert_eq!(base.status.code(), Some(0), "{}", stderr(&base));

    let ci = run_in(&dir, &["build", "--profile", "ci", "app/app.lt"]);
    assert_eq!(ci.status.code(), Some(1), "{:?}", ci);
    let err = stderr(&ci);
    assert!(err.contains("different specs"), "{err}");
    assert!(
        err.contains(&format!(
            "{}",
            dir.join("lt.toml")
                .canonicalize()
                .unwrap_or_else(|_| dir.join("lt.toml"))
                .display()
        )) || err.contains("lt.toml"),
        "{err}"
    );
    assert!(err.replace('\\', "/").contains("app/lt.toml"), "{err}");
}

#[test]
fn dependency_edits_target_base_profile_layers_and_preserve_manifest_content() {
    let dir = temp_project("dep-edit-layers");
    for name in ["dep_base", "dep_a", "dep_b", "dep_c"] {
        write_dependency(
            &dir,
            name,
            "  value :: () -> I64 { 1 }\n\n  expose { value }\n",
        );
    }
    write(
        &dir,
        "lt.toml",
        r#"
# keep this comment through rewrites
[scripts]
keep = ["sh", "-c", "true"]
drop = ["sh", "-c", "true"]

[build]
out = "base-out"

[dependencies]
stale = { path = "dep_base" }

[profiles.inline.build]
target = "py"
"#,
    );
    let profile_file = "extends = []\n\nremove = [\"scripts.drop\"]\n\n[build]\ntarget = \"go\"\n\n[scripts]\nkeepfile = [\"sh\", \"-c\", \"true\"]\n";
    write(&dir, "lt.profiles/file.toml", profile_file);

    let add_inline = run_in(
        &dir,
        &["add", "dep_a", "--path", "dep_a", "--profile", "inline"],
    );
    assert_eq!(add_inline.status.code(), Some(0), "{}", stderr(&add_inline));
    let root_after_inline = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(root_after_inline.contains("dep_a"), "{root_after_inline}");
    assert!(
        root_after_inline.contains("# keep this comment through rewrites"),
        "{root_after_inline}"
    );
    assert!(
        root_after_inline.contains("[profiles.inline.build]"),
        "{root_after_inline}"
    );
    assert!(
        root_after_inline.contains("out = \"base-out\""),
        "{root_after_inline}"
    );
    assert!(
        root_after_inline.contains("keep = [\"sh\", \"-c\", \"true\"]"),
        "{root_after_inline}"
    );
    assert!(
        !root_after_inline.contains("[profiles.file]"),
        "{root_after_inline}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.profiles/file.toml")).unwrap(),
        profile_file,
        "editing an inline profile must leave profile files untouched"
    );
    let base = lt_pkg::Manifest::load(&dir.join("lt.toml")).unwrap();
    assert!(base.dependencies.contains_key("stale"));
    assert!(!base.dependencies.contains_key("dep_a"));
    let inline =
        lt_pkg::Manifest::load_with_profiles(&dir.join("lt.toml"), &["inline".to_string()])
            .unwrap();
    assert!(inline.dependencies.contains_key("dep_a"));
    assert_eq!(inline.build.target.as_deref(), Some("py"));

    let add_file = run_in(
        &dir,
        &["add", "dep_b", "--path", "dep_b", "--profile", "file"],
    );
    assert_eq!(add_file.status.code(), Some(0), "{}", stderr(&add_file));
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
        root_after_inline,
        "editing a profile file must not rewrite lt.toml"
    );
    let saved_file = std::fs::read_to_string(dir.join("lt.profiles/file.toml")).unwrap();
    assert!(
        saved_file.contains("dep_b = { path = \"dep_b\" }"),
        "{saved_file}"
    );
    assert!(
        saved_file.contains("remove = [\"scripts.drop\"]"),
        "{saved_file}"
    );
    assert!(
        saved_file.contains("[build]") && saved_file.contains("target = \"go\""),
        "{saved_file}"
    );
    assert!(saved_file.contains("keepfile"), "{saved_file}");
    let file_effective =
        lt_pkg::Manifest::load_with_profiles(&dir.join("lt.toml"), &["file".to_string()]).unwrap();
    assert!(file_effective.dependencies.contains_key("dep_b"));
    assert!(!file_effective.scripts.contains_key("drop"));
    assert!(file_effective.scripts.contains_key("keepfile"));
    let list = run_in(&dir, &["run", "--profile", "file", "--list"]);
    assert_eq!(list.status.code(), Some(0), "{}", stderr(&list));
    assert!(stdout(&list).contains("keepfile"), "{}", stdout(&list));
    assert!(!stdout(&list).contains("drop"), "{}", stdout(&list));

    let add_base = run_in(
        &dir,
        &[
            "add",
            "other",
            "--path",
            "dep_c",
            "--profile",
            "inline",
            "--base",
        ],
    );
    assert_eq!(add_base.status.code(), Some(0), "{}", stderr(&add_base));
    let base = lt_pkg::Manifest::load(&dir.join("lt.toml")).unwrap();
    assert!(base.dependencies.contains_key("other"));
    assert!(!base.dependencies.contains_key("dep_c"));
    assert!(!base.dependencies.contains_key("dep_a"));
    let inline =
        lt_pkg::Manifest::load_with_profiles(&dir.join("lt.toml"), &["inline".to_string()])
            .unwrap();
    assert!(inline.dependencies.contains_key("dep_a"));
    assert!(inline.dependencies.contains_key("other"));
    assert!(!inline.dependencies.contains_key("dep_b"));

    let ambiguous = run_in(
        &dir,
        &[
            "add",
            "ambiguous",
            "--path",
            "dep_a",
            "--profile",
            "inline",
            "--profile",
            "file",
        ],
    );
    assert_eq!(ambiguous.status.code(), Some(1), "{:?}", ambiguous);
    let ambiguous_err = stderr(&ambiguous);
    assert!(
        ambiguous_err.contains("multiple project profiles"),
        "{ambiguous_err}"
    );
    assert!(ambiguous_err.contains("--base"), "{ambiguous_err}");
    assert!(!lt_pkg::Manifest::load(&dir.join("lt.toml"))
        .unwrap()
        .dependencies
        .contains_key("ambiguous"));

    let override_multi = run_in(
        &dir,
        &[
            "add",
            "multibase",
            "--path",
            "dep_a",
            "--profile",
            "inline",
            "--profile",
            "file",
            "--base",
        ],
    );
    assert_eq!(
        override_multi.status.code(),
        Some(0),
        "{}",
        stderr(&override_multi)
    );
    assert!(lt_pkg::Manifest::load(&dir.join("lt.toml"))
        .unwrap()
        .dependencies
        .contains_key("multibase"));

    let generated_source = profile_fixture(
        r#"ConfigOverlay(
      build: None,
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
    );
    write(&dir, "lt.profiles/generated.lt", &generated_source);
    let generated_add = run_in(
        &dir,
        &["add", "gen", "--path", "dep_a", "--profile", "generated"],
    );
    assert_eq!(generated_add.status.code(), Some(1), "{:?}", generated_add);
    let generated_err = stderr(&generated_add);
    assert!(
        generated_err.contains("cannot edit project profile `generated`"),
        "{generated_err}"
    );
    assert!(
        generated_err
            .replace('\\', "/")
            .contains("lt.profiles/generated.lt"),
        "{generated_err}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.profiles/generated.lt")).unwrap(),
        generated_source
    );
    let generated_remove = run_in(&dir, &["remove", "dep_a", "--profile", "generated"]);
    assert_eq!(
        generated_remove.status.code(),
        Some(1),
        "{:?}",
        generated_remove
    );
    assert!(stderr(&generated_remove)
        .replace('\\', "/")
        .contains("lt.profiles/generated.lt"));

    let remove_base = run_in(&dir, &["remove", "multibase"]);
    assert_eq!(
        remove_base.status.code(),
        Some(0),
        "{}",
        stderr(&remove_base)
    );
    assert!(!lt_pkg::Manifest::load(&dir.join("lt.toml"))
        .unwrap()
        .dependencies
        .contains_key("multibase"));

    let remove_inline = run_in(&dir, &["remove", "dep_a", "--profile", "inline"]);
    assert_eq!(
        remove_inline.status.code(),
        Some(0),
        "{}",
        stderr(&remove_inline)
    );
    let inline =
        lt_pkg::Manifest::load_with_profiles(&dir.join("lt.toml"), &["inline".to_string()])
            .unwrap();
    assert!(!inline.dependencies.contains_key("dep_a"));
    assert_eq!(inline.build.target.as_deref(), Some("py"));
    let base = lt_pkg::Manifest::load(&dir.join("lt.toml")).unwrap();
    assert_eq!(base.profile_names(), vec!["file", "generated", "inline"]);

    let remove_file = run_in(&dir, &["remove", "dep_b", "--profile", "file"]);
    assert_eq!(
        remove_file.status.code(),
        Some(0),
        "{}",
        stderr(&remove_file)
    );
    let saved_file = std::fs::read_to_string(dir.join("lt.profiles/file.toml")).unwrap();
    assert!(!saved_file.contains("dep_b"), "{saved_file}");
    assert!(
        saved_file.contains("remove = [\"scripts.drop\"]"),
        "{saved_file}"
    );
    assert!(saved_file.contains("target = \"go\""), "{saved_file}");
    let file_effective =
        lt_pkg::Manifest::load_with_profiles(&dir.join("lt.toml"), &["file".to_string()]).unwrap();
    assert!(!file_effective.dependencies.contains_key("dep_b"));
    assert!(!file_effective.scripts.contains_key("drop"));
}

#[test]
fn dependency_edits_maintain_all_lock_graphs_and_prune_unreachable_packages() {
    let dir = temp_project("dep-edit-lock");
    for name in ["dep_base", "dep_a", "dep_extra", "dep_new"] {
        write_dependency(
            &dir,
            name,
            "  value :: () -> I64 { 1 }\n\n  expose { value }\n",
        );
    }
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
shared = { path = "dep_base" }

[profiles.a.dependencies]
shared = { path = "dep_a" }

[profiles.b.dependencies]
extra = { path = "dep_extra" }
"#,
    );
    let update = run_in(&dir, &["update", "--all"]);
    assert_eq!(update.status.code(), Some(0), "{}", stderr(&update));

    let add = run_in(
        &dir,
        &["add", "newdep", "--path", "dep_new", "--profile", "a"],
    );
    assert_eq!(add.status.code(), Some(0), "{}", stderr(&add));
    let lock = lt_pkg::Lockfile::load(&dir.join("lt.lock")).unwrap();
    let base_roots = lock.roots_for(&[]).unwrap();
    assert!(base_roots["shared"].ends_with("dep_base"), "{base_roots:?}");
    assert!(!base_roots.contains_key("newdep"));
    let a_roots = lock.roots_for(&["a".to_string()]).unwrap();
    assert!(a_roots["shared"].ends_with("dep_a"), "{a_roots:?}");
    assert!(a_roots["newdep"].ends_with("dep_new"), "{a_roots:?}");
    let b_roots = lock.roots_for(&["b".to_string()]).unwrap();
    assert!(b_roots["extra"].ends_with("dep_extra"), "{b_roots:?}");
    assert!(b_roots["shared"].ends_with("dep_base"), "{b_roots:?}");
    assert!(!b_roots.contains_key("newdep"));

    let remove_override = run_in(&dir, &["remove", "shared", "--profile", "a"]);
    assert_eq!(
        remove_override.status.code(),
        Some(0),
        "{}",
        stderr(&remove_override)
    );
    let lock = lt_pkg::Lockfile::load(&dir.join("lt.lock")).unwrap();
    let a_roots = lock.roots_for(&["a".to_string()]).unwrap();
    assert!(
        a_roots["shared"].ends_with("dep_base"),
        "profile a must fall back to the base dependency: {a_roots:?}"
    );
    assert!(a_roots["newdep"].ends_with("dep_new"), "{a_roots:?}");
    let base_roots = lock.roots_for(&[]).unwrap();
    assert!(base_roots["shared"].ends_with("dep_base"), "{base_roots:?}");

    let remove_profile_only = run_in(&dir, &["remove", "newdep", "--profile", "a"]);
    assert_eq!(
        remove_profile_only.status.code(),
        Some(0),
        "{}",
        stderr(&remove_profile_only)
    );
    let lock = lt_pkg::Lockfile::load(&dir.join("lt.lock")).unwrap();
    assert!(!lock
        .roots_for(&["a".to_string()])
        .unwrap()
        .contains_key("newdep"));
    let lock_text = std::fs::read_to_string(dir.join("lt.lock")).unwrap();
    assert!(!lock_text.contains("dep_new"), "{lock_text}");

    let remove_base = run_in(&dir, &["remove", "shared"]);
    assert_eq!(
        remove_base.status.code(),
        Some(0),
        "{}",
        stderr(&remove_base)
    );
    let lock = lt_pkg::Lockfile::load(&dir.join("lt.lock")).unwrap();
    for stack in [Vec::new(), vec!["a".to_string()], vec!["b".to_string()]] {
        assert!(
            !lock.roots_for(&stack).unwrap().contains_key("shared"),
            "{stack:?}"
        );
    }
    let b_roots = lock.roots_for(&["b".to_string()]).unwrap();
    assert!(b_roots["extra"].ends_with("dep_extra"), "{b_roots:?}");
    let lock_text = std::fs::read_to_string(dir.join("lt.lock")).unwrap();
    assert!(!lock_text.contains("dep_base"), "{lock_text}");
    assert!(!lock_text.contains("dep_a"), "{lock_text}");
    assert!(lock_text.contains("dep_extra"), "{lock_text}");

    let remove_extra = run_in(&dir, &["remove", "extra", "--profile", "b"]);
    assert_eq!(
        remove_extra.status.code(),
        Some(0),
        "{}",
        stderr(&remove_extra)
    );
    let lock = lt_pkg::Lockfile::load(&dir.join("lt.lock")).unwrap();
    assert!(lock.roots_for(&["b".to_string()]).unwrap().is_empty());
    let lock_text = std::fs::read_to_string(dir.join("lt.lock")).unwrap();
    assert!(!lock_text.contains("dep_extra"), "{lock_text}");
    let loaded = lt_pkg::Manifest::load(&dir.join("lt.toml")).unwrap();
    assert!(loaded.profile_names().contains(&"b"));
}

fn git_named_package(tag: &str, package: &str, value: i64) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "lt-cli-profile-vendor-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    write(&dir, "lt.toml", "[dependencies]\n");
    write(
        &dir,
        &format!("{package}.lt"),
        &format!("{package} :: package {{\n  value :: () -> I64 {{ {value} }}\n\n  expose {{ value }}\n}}\n"),
    );
    git(&dir, &["init", "--quiet"]);
    git(&dir, &["add", "."]);
    git(
        &dir,
        &[
            "-c",
            "user.email=lt@example.test",
            "-c",
            "user.name=lt",
            "commit",
            "--quiet",
            "-m",
            "initial",
        ],
    );
    git(&dir, &["tag", "v1.0.0"]);
    dir
}

#[test]
fn vendor_scopes_to_selected_profile_graph_or_all_profiles() {
    let base_repo = git_named_package("base", "basepkg", 1);
    let profile_repo = git_named_package("prof", "profpkg", 2);
    let base_url = format!("file://{}", base_repo.to_string_lossy().replace('\\', "/"));
    let profile_url = format!(
        "file://{}",
        profile_repo.to_string_lossy().replace('\\', "/")
    );
    let dir = temp_project("vendor-profiles");
    write(
        &dir,
        "lt.toml",
        &format!(
            r#"
[dependencies]
base_dep = {{ git = "{base_url}", version = "=1.0.0" }}

[profiles.a]
remove = ["dependencies.base_dep"]
[profiles.a.dependencies]
prof_dep = {{ git = "{profile_url}", version = "=1.0.0" }}
"#
        ),
    );
    let update = run_in(&dir, &["update", "--all"]);
    assert_eq!(update.status.code(), Some(0), "{}", stderr(&update));

    let base_vendor = run_in(&dir, &["vendor"]);
    assert_eq!(
        base_vendor.status.code(),
        Some(0),
        "{}",
        stderr(&base_vendor)
    );
    assert!(
        stdout(&base_vendor).contains("vendored 1 package(s)"),
        "{}",
        stdout(&base_vendor)
    );
    assert!(find_file(&dir.join("vendor"), "basepkg.lt").is_some());
    assert!(find_file(&dir.join("vendor"), "profpkg.lt").is_none());

    std::fs::remove_dir_all(dir.join("vendor")).unwrap();
    let profile_vendor = run_in(&dir, &["vendor", "--profile", "a"]);
    assert_eq!(
        profile_vendor.status.code(),
        Some(0),
        "{}",
        stderr(&profile_vendor)
    );
    assert!(
        stdout(&profile_vendor).contains("vendored 1 package(s)"),
        "{}",
        stdout(&profile_vendor)
    );
    assert!(find_file(&dir.join("vendor"), "profpkg.lt").is_some());
    assert!(find_file(&dir.join("vendor"), "basepkg.lt").is_none());

    std::fs::remove_dir_all(dir.join("vendor")).unwrap();
    let all_vendor = run_in(&dir, &["vendor", "--all-profiles", "--offline"]);
    assert_eq!(all_vendor.status.code(), Some(0), "{}", stderr(&all_vendor));
    assert!(
        stdout(&all_vendor).contains("vendored 2 package(s)"),
        "{}",
        stdout(&all_vendor)
    );
    assert!(find_file(&dir.join("vendor"), "basepkg.lt").is_some());
    assert!(find_file(&dir.join("vendor"), "profpkg.lt").is_some());

    let _ = std::fs::remove_dir_all(&base_repo);
    let _ = std::fs::remove_dir_all(&profile_repo);
}

#[test]
fn dependency_removal_updates_profile_remove_paths_without_stale_errors() {
    let dir = temp_project("dep-edit-remove-paths");
    write_dependency(
        &dir,
        "dep_base",
        "  value :: () -> I64 { 1 }\n\n  expose { value }\n",
    );
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
base = { path = "dep_base" }

[profiles.inherit.build]
target = "py"
"#,
    );
    write(
        &dir,
        "lt.profiles/prune.toml",
        "remove = [\"dependencies.base\"]\n\n[build]\ntarget = \"go\"\n",
    );
    let update = run_in(&dir, &["update", "--all"]);
    assert_eq!(update.status.code(), Some(0), "{}", stderr(&update));

    let remove_inherited = run_in(&dir, &["remove", "base", "--profile", "inherit"]);
    assert_eq!(
        remove_inherited.status.code(),
        Some(0),
        "{}",
        stderr(&remove_inherited)
    );
    let inherit =
        lt_pkg::Manifest::load_with_profiles(&dir.join("lt.toml"), &["inherit".to_string()])
            .unwrap();
    assert!(!inherit.dependencies.contains_key("base"));
    assert_eq!(inherit.build.target.as_deref(), Some("py"));
    let root_text = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(root_text.contains("dependencies.base"), "{root_text}");
    let lock = lt_pkg::Lockfile::load(&dir.join("lt.lock")).unwrap();
    assert!(!lock
        .roots_for(&["inherit".to_string()])
        .unwrap()
        .contains_key("base"));
    assert!(lock.roots_for(&[]).unwrap().contains_key("base"));

    let remove_base = run_in(&dir, &["remove", "base"]);
    assert_eq!(
        remove_base.status.code(),
        Some(0),
        "{}",
        stderr(&remove_base)
    );
    let lock = lt_pkg::Lockfile::load(&dir.join("lt.lock")).unwrap();
    for stack in [
        Vec::new(),
        vec!["inherit".to_string()],
        vec!["prune".to_string()],
    ] {
        assert!(!lock.roots_for(&stack).unwrap().contains_key("base"));
    }
    assert!(lock.packages.is_empty(), "{:?}", lock.packages);
    let prune_text = std::fs::read_to_string(dir.join("lt.profiles/prune.toml")).unwrap();
    assert!(!prune_text.contains("dependencies.base"), "{prune_text}");
    assert!(prune_text.contains("target = \"go\""), "{prune_text}");
    let loaded = lt_pkg::Manifest::load(&dir.join("lt.toml")).unwrap();
    assert!(loaded.profile_names().contains(&"prune"));

    let add_profile = run_in(
        &dir,
        &["add", "base", "--path", "dep_base", "--profile", "prune"],
    );
    assert_eq!(
        add_profile.status.code(),
        Some(0),
        "{}",
        stderr(&add_profile)
    );
    let prune_text = std::fs::read_to_string(dir.join("lt.profiles/prune.toml")).unwrap();
    assert!(!prune_text.contains("dependencies.base"), "{prune_text}");
    assert!(
        prune_text.contains(r#"base = { path = "dep_base" }"#),
        "{prune_text}"
    );
    let prune =
        lt_pkg::Manifest::load_with_profiles(&dir.join("lt.toml"), &["prune".to_string()]).unwrap();
    assert!(prune.dependencies.contains_key("base"));
}

fn profile_fixture(body: &str) -> String {
    format!(
        r#"lt_profile :: package {{
  map {{ Map }} :: use "std"

  profile :: (ctx: ConfigContext) -> ConfigOverlay {{
    scripts: Map<Utf8, ConfigScript> :: map.empty().insert(
      "from_lt",
      ConfigScript(argv: ["sh", "-c", "printf lt"], cwd: None, description: None)
    )
    deps: Map<Utf8, ConfigDependency> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    {body}
  }}

  expose {{ profile }}
}}
"#
    )
}

#[test]
fn lt_profile_file_composes_with_extends_and_selection_order() {
    let dir = temp_project("lt-profile-compose");
    write(
        &dir,
        "lt.toml",
        r#"
[build]
out = "base-out"
target = "ts"

[scripts]
keep = ["sh", "-c", "printf keep"]
old = ["sh", "-c", "printf old"]

[profiles.inline]
extends = ["shared"]
[profiles.inline.build]
out = "inline-out"
"#,
    );
    write(
        &dir,
        "lt.profiles/shared.lt",
        &profile_fixture(
            r#"ConfigOverlay(
      build: Some(ConfigBuild(out: Some("shared-out"), target: Some("py"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: ["scripts.old"]
    )"#,
        ),
    );
    write(
        &dir,
        "lt.profiles/ci.toml",
        "extends = [\"shared\"]\n\n[build]\nout = \"ci-out\"\n",
    );
    write(&dir, "app.lt", APP);

    let shared = run_in(&dir, &["build", "--profile", "shared", "app.lt"]);
    assert_eq!(shared.status.code(), Some(0), "{}", stderr(&shared));
    assert!(dir.join("shared-out/py/gen/app.py").is_file());
    assert!(!dir.join("base-out").exists());

    let ci = run_in(&dir, &["build", "--profile", "ci", "app.lt"]);
    assert_eq!(ci.status.code(), Some(0), "{}", stderr(&ci));
    assert!(dir.join("ci-out/py/gen/app.py").is_file());

    let inline = run_in(&dir, &["build", "--profile", "inline", "app.lt"]);
    assert_eq!(inline.status.code(), Some(0), "{}", stderr(&inline));
    assert!(dir.join("inline-out/py/gen/app.py").is_file());

    let run_lt = run_in(&dir, &["run", "--profile", "ci", "from_lt"]);
    assert_eq!(run_lt.status.code(), Some(0), "{}", stderr(&run_lt));
    assert_eq!(stdout(&run_lt), "lt");

    let keep = run_in(&dir, &["run", "--profile", "ci", "keep"]);
    assert_eq!(keep.status.code(), Some(0), "{}", stderr(&keep));
    assert_eq!(stdout(&keep), "keep");

    let removed = run_in(&dir, &["run", "--profile", "ci", "old"]);
    assert_eq!(removed.status.code(), Some(2), "{:?}", removed);
    assert!(
        stderr(&removed).contains("unknown script `old`"),
        "{}",
        stderr(&removed)
    );

    // A `.toml` and `.lt` definition with the same name in one manifest is a clear error.
    write(
        &dir,
        "lt.profiles/shared.toml",
        "[build]\ntarget = \"ts\"\n",
    );
    let duplicate = run_in(&dir, &["build", "--profile", "ci", "app.lt"]);
    assert_eq!(duplicate.status.code(), Some(1), "{:?}", duplicate);
    let err = stderr(&duplicate);
    assert!(err.contains("duplicate"), "{err}");
    assert!(err.contains("shared"), "{err}");
    assert!(err.contains("shared.toml"), "{err}");
    assert!(err.contains("shared.lt"), "{err}");

    // Inline plus `.lt` is also a duplicate.
    std::fs::remove_file(dir.join("lt.profiles/shared.toml")).unwrap();
    write(
        &dir,
        "lt.toml",
        "[profiles.shared]\n[build]\ntarget = \"ts\"\n",
    );
    let duplicate_inline = run_in(&dir, &["build", "--profile", "shared", "app.lt"]);
    assert_eq!(
        duplicate_inline.status.code(),
        Some(1),
        "{:?}",
        duplicate_inline
    );
    let err = stderr(&duplicate_inline);
    assert!(err.contains("duplicate"), "{err}");
    assert!(err.contains("shared"), "{err}");
    assert!(err.contains("shared.lt"), "{err}");
}

#[test]
fn member_lt_profiles_and_config_apply_before_workspace_merge_with_context() {
    let dir = temp_project("member-context");
    write(
        &dir,
        "lt.toml",
        r#"
[workspace]
members = ["app"]

[build]
out = "base-root"
target = "ts"

[dependencies]
util = { path = "deps/root-base" }

[profiles.ci.build]
out = "root-ci"
target = "py"
"#,
    );
    write(
        &dir,
        "lt.config.lt",
        r#"lt_config :: package {
  map { Map } :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {
    dependencies: Map<Utf8, ConfigDependency> :: map.empty()
      .insert(
        "extra",
        ConfigDependency(git: None, path: Some("deps/root-final"), registry: None, version: None, root: None)
      )
      .insert(
        "rootcfg",
        ConfigDependency(git: None, path: Some("deps/rootcfg"), registry: None, version: None, root: None)
      )
    scripts: Map<Utf8, ConfigScript> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    ConfigOverlay(
      build: Some(ConfigBuild(out: Some("root-ci"), target: Some("py"), packages: map.empty())),
      dependencies: dependencies,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )
  }

  expose { config }
}
"#,
    );
    write(&dir, "app/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "app/lt.profiles/ci.lt",
        r#"lt_profile :: package {
  map { Map }, utf8 :: use "std"

  profile :: (ctx: ConfigContext) -> ConfigOverlay {
    first_ok: Bool :: match ctx.profiles.get(0) {
      Some(value) => value == "ci"
      None => false
    }
    root_ok: Bool :: ctx.root.contains("member-context")
    good: Bool :: ctx.profile == "ci" && first_ok && root_ok
    profile_msg: Utf8 :: if good { "profile-context-ok" } else { "profile-context-bad" }
    deps: Map<Utf8, ConfigDependency> :: map.empty()
      .insert(
        "extra",
        ConfigDependency(
          git: None,
          path: Some(if good { "../deps/member-good" } else { "../deps/member-bad" }),
          registry: None,
          version: None,
          root: None
        )
      )
      .insert(
        "memberlt",
        ConfigDependency(
          git: None,
          path: Some(if good { "../deps/memberlt-good" } else { "../deps/memberlt-bad" }),
          registry: None,
          version: None,
          root: None
        )
      )
    scripts: Map<Utf8, ConfigScript> :: map.empty().insert(
      "member_lt",
      ConfigScript(argv: ["sh", "-c", `printf ${profile_msg}`], cwd: None, description: None)
    )
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    ConfigOverlay(
      build: Some(ConfigBuild(out: Some("member-lt-out"), target: Some("go"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )
  }

  expose { profile }
}
"#,
    );
    write(
        &dir,
        "app/lt.config.lt",
        r#"lt_config :: package {
  map { Map }, utf8 :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {
    first_ok: Bool :: match ctx.profiles.get(0) {
      Some(value) => value == "ci"
      None => false
    }
    root_ok: Bool :: ctx.root.contains("member-context")
    good: Bool :: ctx.profile == "ci" && first_ok && root_ok
    config_msg: Utf8 :: if good { "config-context-ok" } else { "config-context-bad" }
    dependencies: Map<Utf8, ConfigDependency> :: map.empty().insert(
      "membercfg",
      ConfigDependency(
        git: None,
        path: Some(if good { "../deps/membercfg-good" } else { "../deps/membercfg-bad" }),
        registry: None,
        version: None,
        root: None
      )
    )
    scripts: Map<Utf8, ConfigScript> :: map.empty().insert(
      "member_cfg",
      ConfigScript(argv: ["sh", "-c", `printf ${config_msg}`], cwd: None, description: None)
    )
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    ConfigOverlay(
      build: None,
      dependencies: dependencies,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )
  }

  expose { config }
}
"#,
    );
    write_workspace_dependency(&dir, "deps/root-base", "util", 10);
    write_workspace_dependency(&dir, "deps/root-final", "extra", 52);
    write_workspace_dependency(&dir, "deps/rootcfg", "rootcfg", 53);
    write_workspace_dependency(&dir, "deps/member-good", "extra", 41);
    write_workspace_dependency(&dir, "deps/member-bad", "extra", 40);
    write_workspace_dependency(&dir, "deps/memberlt-good", "memberlt", 42);
    write_workspace_dependency(&dir, "deps/memberlt-bad", "memberlt", 43);
    write_workspace_dependency(&dir, "deps/membercfg-good", "membercfg", 31);
    write_workspace_dependency(&dir, "deps/membercfg-bad", "membercfg", 30);
    write(
        &dir,
        "app/app.lt",
        r#"app :: package {
  util { value as util_value } :: use "util"
  extra { value as extra_value } :: use "extra"
  membercfg { value as membercfg_value } :: use "membercfg"
  memberlt { value as memberlt_value } :: use "memberlt"
  rootcfg { value as rootcfg_value } :: use "rootcfg"

  util_answer :: () -> I64 { util_value() }
  extra_answer :: () -> I64 { extra_value() }
  membercfg_answer :: () -> I64 { membercfg_value() }
  memberlt_answer :: () -> I64 { memberlt_value() }
  rootcfg_answer :: () -> I64 { rootcfg_value() }

  expose { extra_answer, membercfg_answer, memberlt_answer, rootcfg_answer, util_answer }
}
"#,
    );

    let update = run_in(&dir, &["update", "--all"]);
    assert_eq!(update.status.code(), Some(0), "{}", stderr(&update));

    for (label, cwd, entry) in [
        ("root", dir.to_path_buf(), "app/app.lt"),
        ("member", dir.join("app"), "app.lt"),
    ] {
        let build = run_in(&cwd, &["build", "--profile", "ci", entry]);
        assert_eq!(build.status.code(), Some(0), "{label}: {}", stderr(&build));
        let out = dir.join("root-ci/py");
        let extra = std::fs::read_to_string(find_file(&out, "extra.py").unwrap()).unwrap();
        let membercfg = std::fs::read_to_string(find_file(&out, "membercfg.py").unwrap()).unwrap();
        let memberlt = std::fs::read_to_string(find_file(&out, "memberlt.py").unwrap()).unwrap();
        let rootcfg = std::fs::read_to_string(find_file(&out, "rootcfg.py").unwrap()).unwrap();
        assert!(extra.contains("52"), "{label} extra: {extra}");
        assert!(membercfg.contains("31"), "{label} membercfg: {membercfg}");
        assert!(memberlt.contains("42"), "{label} memberlt: {memberlt}");
        assert!(rootcfg.contains("53"), "{label} rootcfg: {rootcfg}");
        let _ = std::fs::remove_dir_all(dir.join("root-ci"));
    }

    let profile_run = run_in(&dir.join("app"), &["run", "--profile", "ci", "member_lt"]);
    assert_eq!(
        profile_run.status.code(),
        Some(0),
        "{}",
        stderr(&profile_run)
    );
    assert_eq!(stdout(&profile_run), "profile-context-ok");

    let config_run = run_in(&dir.join("app"), &["run", "--profile", "ci", "member_cfg"]);
    assert_eq!(config_run.status.code(), Some(0), "{}", stderr(&config_run));
    assert_eq!(stdout(&config_run), "config-context-ok");
}

#[test]
fn check_typechecks_all_config_and_profile_lt_files_with_diagnostics() {
    let dir = temp_project("check-lt-configs");
    write(&dir, "lt.toml", "[build]\nout = \"base-out\"\n");
    write(&dir, "app.lt", APP);
    write(
        &dir,
        "lt.profiles/good.lt",
        &profile_fixture(
            r#"ConfigOverlay(
      build: Some(ConfigBuild(out: Some("good-out"), target: Some("ts"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
        ),
    );

    // An unselected profile `.lt` with a type error still fails `lt check`.
    write(
        &dir,
        "lt.profiles/bad.lt",
        &profile_fixture(
            r#"ConfigOverlay(
      build: Some(ConfigBuild(out: Some(42), target: Some("ts"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
        ),
    );
    let type_error = run_in(&dir, &["check", "--profile", "good", "app.lt"]);
    assert_eq!(type_error.status.code(), Some(1), "{:?}", type_error);
    let err = stderr(&type_error);
    assert!(err.contains("bad.lt:"), "{err}");
    assert!(err.contains("-->"), "{err}");

    // Profile `.lt` files enforce the same std-only purity rule.
    for package in ["fs", "net", "env"] {
        write(
            &dir,
            "lt.profiles/bad.lt",
            &format!("lt_profile :: package {{\n  {package} :: use \"std\"\n}}\n"),
        );
        let output = run_in(&dir, &["check", "--profile", "good", "app.lt"]);
        assert_eq!(output.status.code(), Some(1), "{package}: {:?}", output);
        let err = stderr(&output);
        assert!(err.contains("bad.lt:"), "{package}: {err}");
        assert!(err.contains(&format!("std.{package}")), "{package}: {err}");
        assert!(err.contains("pure"), "{package}: {err}");
    }

    // Local/dependency imports are rejected in profile `.lt` files too.
    write(
        &dir,
        "lt.profiles/bad.lt",
        "lt_profile :: package {\n  helper :: use\n}\n",
    );
    let local_import = run_in(&dir, &["check", "--profile", "good", "app.lt"]);
    assert_eq!(local_import.status.code(), Some(1), "{:?}", local_import);
    let err = stderr(&local_import);
    assert!(err.contains("may import only from `std`"), "{err}");
    assert!(err.contains("bad.lt:"), "{err}");

    // The entry point must be `profile`, not `config`.
    write(
        &dir,
        "lt.profiles/bad.lt",
        "lt_profile :: package {\n  map { Map } :: use \"std\"\n  config :: (ctx: ConfigContext) -> ConfigOverlay {\n    deps: Map<Utf8, ConfigDependency> :: map.empty()\n    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()\n    scripts: Map<Utf8, ConfigScript> :: map.empty()\n    ConfigOverlay(build: None, dependencies: deps, native: native, scripts: scripts, api: None, remove: [])\n  }\n\n  expose { config }\n}\n",
    );
    let wrong_entry = run_in(&dir, &["check", "--profile", "good", "app.lt"]);
    assert_eq!(wrong_entry.status.code(), Some(1), "{:?}", wrong_entry);
    let err = stderr(&wrong_entry);
    assert!(err.contains("must export `profile"), "{err}");
    assert!(err.contains("bad.lt"), "{err}");

    // Identity removal is rejected for profile `.lt` overlays.
    write(
        &dir,
        "lt.profiles/bad.lt",
        &profile_fixture(
            r#"ConfigOverlay(
      build: Some(ConfigBuild(out: Some("bad-out"), target: Some("ts"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: ["package.name"]
    )"#,
        ),
    );
    let identity = run_in(&dir, &["check", "--profile", "good", "app.lt"]);
    assert_eq!(identity.status.code(), Some(1), "{:?}", identity);
    let err = stderr(&identity);
    assert!(err.contains("identity"), "{err}");
    assert!(err.contains("bad.lt"), "{err}");

    // Workspace member config `.lt` and member profile `.lt` are also
    // type-checked even when another profile is selected for source checking.
    std::fs::remove_file(dir.join("lt.profiles/bad.lt")).unwrap();
    write(&dir, "lt.toml", "[workspace]\nmembers = [\"app\"]\n");
    write(&dir, "app/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "app/lt.config.lt",
        &config_fixture(
            r#"ConfigOverlay(
      build: Some(ConfigBuild(out: Some(42), target: Some("ts"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
        ),
    );
    let member_config = run_in(&dir, &["check", "--profile", "good", "app.lt"]);
    assert_eq!(member_config.status.code(), Some(1), "{:?}", member_config);
    let err = stderr(&member_config);
    assert!(
        err.replace('\\', "/").contains("app/lt.config.lt:"),
        "{err}"
    );
    assert!(err.contains("-->"), "{err}");

    write(
        &dir,
        "app/lt.config.lt",
        &config_fixture(
            r#"ConfigOverlay(
      build: None,
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
        ),
    );
    write(
        &dir,
        "app/lt.profiles/member_bad.lt",
        &profile_fixture(
            r#"ConfigOverlay(
      build: Some(ConfigBuild(out: Some(42), target: Some("ts"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
        ),
    );
    let member_profile = run_in(&dir, &["check", "--profile", "good", "app.lt"]);
    assert_eq!(
        member_profile.status.code(),
        Some(1),
        "{:?}",
        member_profile
    );
    let err = stderr(&member_profile);
    assert!(err.contains("member_bad.lt:"), "{err}");
    assert!(err.contains("-->"), "{err}");
}

#[test]
fn add_and_remove_reject_lt_profile_edits_and_keep_base_editing() {
    let dir = temp_project("lt-profile-add-remove");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(&dir, "app.lt", APP);
    write(
        &dir,
        "lt.profiles/generated.lt",
        &profile_fixture(
            r#"ConfigOverlay(
      build: None,
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
        ),
    );
    write_workspace_dependency(&dir, "deps/dep", "dep", 7);
    write_workspace_dependency(&dir, "deps/base", "base", 8);

    for args in [
        vec!["add", "--profile", "generated", "dep", "--path", "deps/dep"],
        vec!["remove", "--profile", "generated", "dep"],
    ] {
        let output = run_in(&dir, &args);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {:?}", output);
        let err = stderr(&output);
        assert!(err.contains("generated.lt"), "{args:?}: {err}");
        assert!(
            err.contains("generated") && err.contains("profile"),
            "{args:?}: {err}"
        );
        assert!(
            err.contains("edit") || err.contains("rewrite"),
            "{args:?}: {err}"
        );
    }

    // Base editing still works on a project that also has `.lt` profiles.
    let add = run_in(&dir, &["add", "base", "--path", "deps/base"]);
    assert_eq!(add.status.code(), Some(0), "{}", stderr(&add));
    let manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(
        manifest.contains("base = { path = \"deps/base\" }"),
        "{manifest}"
    );

    let remove = run_in(&dir, &["remove", "base"]);
    assert_eq!(remove.status.code(), Some(0), "{}", stderr(&remove));
    let manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(!manifest.contains("base = { path"), "{manifest}");
}

type RegistryRequests = std::sync::Arc<std::sync::Mutex<Vec<(String, Vec<u8>)>>>;

struct PublishRegistry {
    base: String,
    requests: RegistryRequests,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PublishRegistry {
    fn start() -> Self {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_requests = Arc::clone(&requests);
        let thread_stop = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut reader = match stream.try_clone() {
                            Ok(clone) => BufReader::new(clone),
                            Err(_) => continue,
                        };
                        let mut request_line = String::new();
                        if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
                            continue;
                        }
                        let target = request_line
                            .split_whitespace()
                            .nth(1)
                            .unwrap_or("/")
                            .to_string();
                        let mut length = 0usize;
                        loop {
                            let mut line = String::new();
                            if reader.read_line(&mut line).unwrap_or(0) == 0
                                || line.trim().is_empty()
                            {
                                break;
                            }
                            if let Some((name, value)) = line.split_once(':') {
                                if name.trim().eq_ignore_ascii_case("content-length") {
                                    length = value.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                        let mut body = vec![0u8; length];
                        if length > 0 && reader.read_exact(&mut body).is_err() {
                            continue;
                        }
                        thread_requests.lock().unwrap().push((target, body));
                        let _ = stream.write_all(
                            b"HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                        let _ = stream.flush();
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base: format!("http://{address}"),
            requests,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for PublishRegistry {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn publish_archive_entries(bytes: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    use std::io::Read;
    let decoder = flate2::read::GzDecoder::new(bytes);
    let mut archive = tar::Archive::new(decoder);
    let mut entries = std::collections::BTreeMap::new();
    for entry in archive.entries().unwrap() {
        let mut entry = entry.unwrap();
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path().unwrap().to_string_lossy().replace('\\', "/");
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        entries.insert(path, body);
    }
    entries
}

fn write_publish_config(dir: &Path, index: &str) -> PathBuf {
    let config = dir.join("publish-registry.toml");
    write(
        dir,
        "publish-registry.toml",
        &format!("default = \"main\"\n\n[registries.main]\nindex = \"{index}\"\n"),
    );
    config
}

#[test]
fn publish_validates_all_profiles_and_command_contexts_for_registry_only_dependencies() {
    let dir = temp_project("publish-profile-deps");
    let config = write_publish_config(&dir, "http://127.0.0.1:1");
    let config = config.display().to_string();
    let env = [("LT_CONFIG", config.as_str())];

    write(
        &dir,
        "lt.toml",
        r#"
[package]
name = "demo"
version = "1.0.0"
license = "MIT"

[profiles.ci.dependencies]
util = { path = "deps/util" }
"#,
    );
    let output = run_in_env(&dir, &["publish", "--registry", "main"], &env);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("ci"), "{err}");
    assert!(err.contains("util"), "{err}");
    assert!(err.contains("path"), "{err}");

    // An unselected profile file with a git dependency is rejected too.
    write(
        &dir,
        "lt.toml",
        "[package]\nname = \"demo\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n",
    );
    write(
        &dir,
        "lt.profiles/gitprof.toml",
        "[dependencies]\nutil = { git = \"https://example.com/util\", version = \"v1.0.0\" }\n",
    );
    let output = run_in_env(&dir, &["publish", "--registry", "main"], &env);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("gitprof"), "{err}");
    assert!(err.contains("util"), "{err}");
    assert!(err.contains("git"), "{err}");
    std::fs::remove_file(dir.join("lt.profiles/gitprof.toml")).unwrap();

    // A profile `.lt` branch that introduces a path dependency only for the
    // `test` command context is still rejected when publishing.
    write(
        &dir,
        "lt.profiles/ctx.lt",
        r#"lt_profile :: package {
  map { Map } :: use "std"

  profile :: (ctx: ConfigContext) -> ConfigOverlay {
    deps: Map<Utf8, ConfigDependency> :: if ctx.command == "test" {
      map.empty().insert(
        "testdep",
        ConfigDependency(git: None, path: Some("deps/test"), registry: None, version: None, root: None)
      )
    } else {
      map.empty()
    }
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    scripts: Map<Utf8, ConfigScript> :: map.empty()
    ConfigOverlay(
      build: None,
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )
  }

  expose { profile }
}
"#,
    );
    let output = run_in_env(&dir, &["publish", "--registry", "main"], &env);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("ctx"), "{err}");
    assert!(err.contains("testdep"), "{err}");
    assert!(err.contains("test"), "{err}");
    assert!(err.contains("path"), "{err}");
    std::fs::remove_file(dir.join("lt.profiles/ctx.lt")).unwrap();

    // Root `lt.config.lt` dependencies are checked for every command context.
    write(
        &dir,
        "lt.config.lt",
        r#"lt_config :: package {
  map { Map } :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {
    deps: Map<Utf8, ConfigDependency> :: if ctx.command == "build" {
      map.empty().insert(
        "cfgbad",
        ConfigDependency(git: None, path: Some("deps/cfg"), registry: None, version: None, root: None)
      )
    } else {
      map.empty()
    }
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    scripts: Map<Utf8, ConfigScript> :: map.empty()
    ConfigOverlay(
      build: None,
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )
  }

  expose { config }
}
"#,
    );
    let output = run_in_env(&dir, &["publish", "--registry", "main"], &env);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("base config"), "{err}");
    assert!(err.contains("cfgbad"), "{err}");
    assert!(err.contains("build"), "{err}");
    assert!(err.contains("path"), "{err}");
}

#[test]
fn publish_validates_workspace_member_profiles_and_context_errors() {
    let dir = temp_project("publish-workspace-profile");
    let config = write_publish_config(&dir, "http://127.0.0.1:1");
    let config = config.display().to_string();
    let env = [("LT_CONFIG", config.as_str())];
    write(
        &dir,
        "lt.toml",
        r#"[package]
name = "demo"
version = "1.0.0"
license = "MIT"

[workspace]
members = ["member"]
"#,
    );
    write(
        &dir,
        "member/lt.toml",
        r#"
[profiles.memberci.dependencies]
util = { path = "../deps/util" }
"#,
    );
    let output = run_in_env(&dir, &["publish", "--registry", "main"], &env);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("memberci"), "{err}");
    assert!(err.contains("util"), "{err}");
    assert!(err.contains("path"), "{err}");

    // A config error that only appears under one command context for an
    // unselected profile is wrapped with the profile, command, and file.
    write(&dir, "member/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "lt.toml",
        r#"[package]
name = "demo"
version = "1.0.0"
license = "MIT"
"#,
    );
    write(
        &dir,
        "lt.profiles/ctx.lt",
        &profile_fixture(
            r#"target: Utf8 :: if ctx.command == "test" { "ruby" } else { "ts" }
    ConfigOverlay(
      build: Some(ConfigBuild(out: Some("ctx-out"), target: Some(target), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
        ),
    );
    let output = run_in_env(&dir, &["publish", "--registry", "main"], &env);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("ctx"), "{err}");
    assert!(err.contains("test"), "{err}");
    assert!(err.contains("ruby"), "{err}");
    assert!(err.contains("ctx.lt"), "{err}");
}

#[test]
fn publish_archives_config_and_profiles_and_keeps_package_identity() {
    let dir = temp_project("publish-archive");
    let registry = PublishRegistry::start();
    let project = dir.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let config_path = write_publish_config(&dir, &registry.base);
    let config = config_path.display().to_string();
    let env = [("LT_CONFIG", config.as_str()), ("LT_TOKEN_MAIN", "secret")];
    let manifest_text = r#"[package]
name = "demo"
version = "2.3.4"
license = "MIT"

[workspace]
members = ["member"]

[build]
out = "dist"

[profile]
default = "ci"

[profiles.inline.build]
out = "inline-out"
"#;
    write(&project, "lt.toml", manifest_text);
    write(&project, "src/app.lt", APP);
    write(
        &project,
        "lt.profiles/ci.toml",
        "[build]\nout = \"ci-out\"\ntarget = \"py\"\n",
    );
    write(
        &project,
        "lt.profiles/generated.lt",
        &profile_fixture(
            r#"ConfigOverlay(
      build: Some(ConfigBuild(out: Some("gen-out"), target: Some("ts"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
        ),
    );
    write(
        &project,
        "lt.config.lt",
        r#"lt_config :: package {
  map { Map } :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {
    tag: Utf8 :: match ctx.vars["tag"] {
      Some(value) => value
      None => "none"
    }
    scripts: Map<Utf8, ConfigScript> :: map.empty().insert(
      "tagged",
      ConfigScript(argv: ["sh", "-c", `printf ${tag}`], cwd: None, description: None)
    )
    deps: Map<Utf8, ConfigDependency> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    ConfigOverlay(
      build: None,
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )
  }

  expose { config }
}
"#,
    );
    write(&project, "member/lt.toml", "[dependencies]\n");
    write(
        &project,
        "member/lt.config.lt",
        &config_fixture(
            r#"ConfigOverlay(
      build: None,
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
        ),
    );
    write(
        &project,
        "member/lt.profiles/memberci.toml",
        "[build]\nout = \"member-out\"\n",
    );
    write(&project, "native/plugin.py", "print('native')");
    write(&project, "native/.secret", "secret");
    write(&project, "native/out/gen.txt", "generated");
    write(&project, "lt.lock", "version = 3\n");
    write(&project, "vendor/extra.lt", "extra :: package {}\n");
    write(&project, "out/gen.lt", "gen :: package {}\n");
    write(&project, "dist/gen.lt", "gen :: package {}\n");
    write(&project, "ci-out/gen.lt", "gen :: package {}\n");
    write(&project, "gen-out/gen.lt", "gen :: package {}\n");
    write(&project, "inline-out/gen.lt", "gen :: package {}\n");
    write(&project, "member/member-out/gen.lt", "gen :: package {}\n");
    write(&project, ".hidden.lt", "hidden :: package {}\n");
    write(&project, ".hidden-dir/x.lt", "hidden :: package {}\n");

    let args = [
        "publish",
        "--registry",
        "main",
        "--profile",
        "ci",
        "--config-var",
        "tag=blue",
    ];
    let first = run_in_env(&project, &args, &env);
    assert_eq!(first.status.code(), Some(0), "{}", stderr(&first));
    let second = run_in_env(&project, &args, &env);
    assert_eq!(second.status.code(), Some(0), "{}", stderr(&second));

    let requests = registry.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert_eq!(requests[0].0, "/api/publish/demo/2.3.4");
    assert_eq!(requests[1].0, "/api/publish/demo/2.3.4");
    assert_eq!(
        requests[0].1, requests[1].1,
        "archive must be deterministic"
    );

    let entries = publish_archive_entries(&requests[0].1);
    for expected in [
        "lt.toml",
        "lt.config.lt",
        "lt.profiles/ci.toml",
        "lt.profiles/generated.lt",
        "member/lt.config.lt",
        "member/lt.profiles/memberci.toml",
        "src/app.lt",
        "native/plugin.py",
    ] {
        assert!(
            entries.contains_key(expected),
            "missing {expected}: {:?}",
            entries.keys().collect::<Vec<_>>()
        );
    }
    assert_eq!(
        entries.get("lt.toml").map(Vec::as_slice),
        Some(manifest_text.as_bytes())
    );
    for excluded in [
        "lt.lock",
        "vendor/extra.lt",
        "out/gen.lt",
        "dist/gen.lt",
        "ci-out/gen.lt",
        "gen-out/gen.lt",
        "inline-out/gen.lt",
        "member/member-out/gen.lt",
        ".hidden.lt",
        ".hidden-dir/x.lt",
        "native/.secret",
        "native/out/gen.txt",
    ] {
        assert!(
            !entries.contains_key(excluded),
            "unexpected archive entry {excluded}: {:?}",
            entries.keys().collect::<Vec<_>>()
        );
    }

    // Config variables reach publish validation: an invalid target produced by
    // the selected variable is rejected.
    write(
        &project,
        "lt.config.lt",
        &config_fixture(
            r#"target: Utf8 :: match ctx.vars["target"] {
      Some(value) => value
      None => "ts"
    }
    ConfigOverlay(
      build: Some(ConfigBuild(out: Some("dist"), target: Some(target), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
        ),
    );
    let output = run_in_env(
        &project,
        &[
            "publish",
            "--registry",
            "main",
            "--config-var",
            "target=ruby",
        ],
        &env,
    );
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("ruby"), "{err}");
    assert!(err.contains("lt.config.lt"), "{err}");
}

#[test]
fn config_and_profile_lt_files_are_not_indexed_or_scanned_as_source() {
    let dir = temp_project("config-exclusion");
    write(&dir, "lt.toml", "");
    write(&dir, "app.lt", APP);
    let profile = profile_fixture(
        r#"ConfigOverlay(
      build: None,
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
    );
    write(&dir, "lt.profiles/ci.lt", &profile);
    write(&dir, "lt.profiles/release.lt", &profile);
    let config = config_fixture(
        r#"ConfigOverlay(
      build: None,
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )"#,
    );
    write(&dir, "lt.config.lt", &config);

    let single = run_in(&dir, &["check", "app.lt"]);
    assert_eq!(single.status.code(), Some(0), "{}", stderr(&single));

    let dir_check = run_in(&dir, &["check", "."]);
    assert_eq!(dir_check.status.code(), Some(0), "{}", stderr(&dir_check));

    let fmt = run_in(&dir, &["fmt", "."]);
    assert_eq!(fmt.status.code(), Some(0), "{}", stderr(&fmt));
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.config.lt")).unwrap(),
        config
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.profiles/ci.lt")).unwrap(),
        profile
    );
}

#[test]
fn consumer_loads_dependency_with_file_default_profile() {
    let dir = temp_project("dep-file-profile");
    write(&dir, "dep/lt.toml", "[profile]\ndefault = \"ci\"\n");
    write(
        &dir,
        "dep/lt.profiles/ci.toml",
        "[build]\ntarget = \"py\"\n",
    );
    write(
        &dir,
        "dep/util.lt",
        "util :: package {\n  value :: () -> I64 { 9 }\n\n  expose { value }\n}\n",
    );
    write(
        &dir,
        "lt.toml",
        "[dependencies]\nutil = { path = \"dep\" }\n",
    );
    write(
        &dir,
        "app.lt",
        "app :: package {\n  util { value } :: use \"util\"\n  answer :: () -> I64 { value() }\n\n  expose { answer }\n}\n",
    );
    let output = run_in(&dir, &["check", "app.lt"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

#[test]
fn check_all_profiles_includes_member_only_profiles_in_source_checking() {
    let dir = temp_project("member-all-profiles");
    write(&dir, "lt.toml", "[workspace]\nmembers = [\"app\"]\n");
    write(
        &dir,
        "app/lt.toml",
        r#"
[dependencies]
util = { path = "../dep-ok" }

[profiles.memberonly.dependencies]
util = { path = "../dep-bad" }
"#,
    );
    write(
        &dir,
        "app/app.lt",
        "app :: package {\n  util { value } :: use \"util\"\n  answer :: () -> I64 { value() }\n\n  expose { answer }\n}\n",
    );
    write(&dir, "dep-ok/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "dep-ok/util.lt",
        "util :: package {\n  value :: () -> I64 { 1 }\n\n  expose { value }\n}\n",
    );
    write(&dir, "dep-bad/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "dep-bad/util.lt",
        "util :: package {\n  other :: () -> I64 { 2 }\n\n  expose { other }\n}\n",
    );

    let base = run_in(&dir, &["check", "app/app.lt"]);
    assert_eq!(base.status.code(), Some(0), "{}", stderr(&base));

    let selected = run_in(&dir, &["check", "--profile", "memberonly", "app/app.lt"]);
    assert_eq!(selected.status.code(), Some(1), "{:?}", selected);

    let all = run_in(&dir, &["check", "--all-profiles", "app/app.lt"]);
    assert_eq!(all.status.code(), Some(1), "{:?}", all);
}

#[test]
fn build_target_flag_overrides_grouped_profile_packages() {
    let dir = temp_project("grouped-target-flag");
    write(
        &dir,
        "lt.toml",
        r#"
[build]
out = "out"

[build.packages]
app = "py"
"#,
    );
    write(&dir, "src/app.lt", APP);
    let output = run_in(&dir, &["build", "-t", "ts"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(find_file(&dir.join("out/ts"), "app.ts").is_some());
    assert!(find_file(&dir.join("out/py"), "app.py").is_none());
}

#[test]
fn workspace_root_default_can_name_member_profile_and_member_default_is_rejected_in_migrate() {
    let dir = temp_project("workspace-default-migrate");
    write(
        &dir,
        "lt.toml",
        "[workspace]\nmembers = [\"app\"]\n\n[profile]\ndefault = \"dev\"\n",
    );
    write(
        &dir,
        "app/lt.toml",
        "[profiles.dev.build]\ntarget = \"py\"\n",
    );
    write(&dir, "app/app.lt", APP);

    let ok = run_in(&dir.join("app"), &["migrate"]);
    assert_eq!(ok.status.code(), Some(0), "{}", stderr(&ok));

    write(
        &dir,
        "app/lt.toml",
        "[profile]\ndefault = \"dev\"\n\n[profiles.dev.build]\ntarget = \"py\"\n",
    );
    let rejected = run_in(&dir.join("app"), &["migrate"]);
    assert_eq!(rejected.status.code(), Some(1), "{:?}", rejected);
    let err = stderr(&rejected);
    assert!(err.contains("workspace root"), "{err}");
}

#[test]
fn dependency_edits_from_root_can_target_member_only_profile() {
    let dir = temp_project("member-profile-edit");
    write(&dir, "lt.toml", "[workspace]\nmembers = [\"app\"]\n");
    write(&dir, "app/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "app/lt.profiles/ci.toml",
        "[build]\ntarget = \"py\"\n",
    );
    write_workspace_dependency(&dir, "deps/dep", "dep", 5);

    let add = run_in(
        &dir,
        &["add", "dep", "--path", "../deps/dep", "--profile", "ci"],
    );
    assert_eq!(add.status.code(), Some(0), "{}", stderr(&add));
    let profile = std::fs::read_to_string(dir.join("app/lt.profiles/ci.toml")).unwrap();
    assert!(profile.contains("../deps/dep"), "{profile}");
    let root_manifest = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    assert!(!root_manifest.contains("../deps/dep"), "{root_manifest}");

    let remove = run_in(&dir, &["remove", "dep", "--profile", "ci"]);
    assert_eq!(remove.status.code(), Some(0), "{}", stderr(&remove));
    let profile = std::fs::read_to_string(dir.join("app/lt.profiles/ci.toml")).unwrap();
    assert!(!profile.contains("../deps/dep"), "{profile}");
}

#[test]
fn workspace_unknown_default_profile_errors_even_when_cli_selects_other_profile() {
    let dir = temp_project("unknown-default-cli");
    write(
        &dir,
        "lt.toml",
        r#"
[workspace]
members = ["app"]

[profile]
default = "ghost"

[profiles.ci.build]
target = "py"
"#,
    );
    write(&dir, "app/lt.toml", "[dependencies]\n");
    write(&dir, "app/app.lt", APP);

    let run = run_in(&dir.join("app"), &["run", "--profile", "ci", "--list"]);
    assert_eq!(run.status.code(), Some(1), "{:?}", run);
    let err = stderr(&run);
    assert!(err.contains("ghost"), "{err}");
    assert!(err.contains("unknown project profile"), "{err}");

    let migrate = run_in(&dir.join("app"), &["migrate", "--profile", "ci"]);
    assert_eq!(migrate.status.code(), Some(1), "{:?}", migrate);
    let err = stderr(&migrate);
    assert!(err.contains("ghost"), "{err}");
    assert!(err.contains("unknown project profile"), "{err}");
}

#[test]
fn config_path_predicate_ignores_ancestor_directory_named_lt_profiles() {
    let outer = temp_project("ancestor-lt-profiles");
    let dir = outer.join("lt.profiles/repo");
    std::fs::create_dir_all(&dir).unwrap();
    write(&dir, "lt.toml", "");
    write(
        &dir,
        "src/nested.lt",
        "nested :: package {\n  value :: () -> I64 { 3 }\n\n  expose { value }\n}\n",
    );
    write(
        &dir,
        "app.lt",
        "app :: package {\n  nested { value } :: use\n  answer :: () -> I64 { value() }\n\n  expose { answer }\n}\n",
    );

    let output = run_in(&dir, &["check", "app.lt"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

#[test]
fn migrate_from_workspace_root_uses_member_effective_profile_for_member_files() {
    let dir = temp_project("workspace-migrate-member-profile");
    write(&dir, "lt.toml", "[workspace]\nmembers = [\"app\"]\n");
    write(
        &dir,
        "a_root.lt",
        "root :: package {\n  id :: (x: I64) -> I64 { x }\n\n  expose { id }\n}\n",
    );
    write(
        &dir,
        "app/lt.toml",
        r#"
[profiles.ci.dependencies]
blog = { git = "https://github.com/acme/blog", version = "v1.2.0" }
"#,
    );
    let legacy = "import post { Post } \"https://raw.githubusercontent.com/acme/blog/v1.2.0/src/post.lt\"\n\napp :: package {\n  keep :: (p: Post) -> Post { p }\n\n  expose { keep }\n}\n";
    write(&dir, "app/src/post.lt", legacy);
    let root_before = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    let member_before = std::fs::read_to_string(dir.join("app/lt.toml")).unwrap();

    let output = run_in(&dir, &["migrate", "--profile", "ci", "--write", "."]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let post = std::fs::read_to_string(dir.join("app/src/post.lt")).unwrap();
    assert!(post.contains("post { Post } :: use \"blog\""), "{post}");
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
        root_before
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("app/lt.toml")).unwrap(),
        member_before
    );
}

#[test]
fn migrate_fails_on_invalid_config_overlay_without_writing() {
    let dir = temp_project("migrate-invalid-config");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(
        &dir,
        "lt.config.lt",
        "lt_config :: package {\n  helper :: use\n}\n",
    );
    write(
        &dir,
        "src/app.lt",
        "import post { Post } \"https://raw.githubusercontent.com/acme/blog/v1.2.0/src/post.lt\"\n\napp :: package {\n  keep :: (p: Post) -> Post { p }\n\n  expose { keep }\n}\n",
    );
    let before = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    let output = run_in(&dir, &["migrate", "--write", "src"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("lt.config.lt"), "{err}");
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
        before
    );
}

#[test]
fn migrate_member_file_reuses_root_workspace_dependency_without_duplicating() {
    let dir = temp_project("migrate-root-dep");
    write(
        &dir,
        "lt.toml",
        "[workspace]\nmembers = [\"app\"]\n\n[dependencies]\nblog = { git = \"https://github.com/acme/blog\", version = \"v1.2.0\" }\n",
    );
    write(&dir, "a_root.lt", APP);
    write(&dir, "app/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "app/src/post.lt",
        "import post { Post } \"https://raw.githubusercontent.com/acme/blog/v1.2.0/src/post.lt\"\n\napp :: package {\n  keep :: (p: Post) -> Post { p }\n\n  expose { keep }\n}\n",
    );
    let root_before = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    let member_before = std::fs::read_to_string(dir.join("app/lt.toml")).unwrap();
    let output = run_in(&dir, &["migrate", "--write", "."]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let post = std::fs::read_to_string(dir.join("app/src/post.lt")).unwrap();
    assert!(post.contains("post { Post } :: use \"blog\""), "{post}");
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
        root_before
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("app/lt.toml")).unwrap(),
        member_before
    );
}

#[test]
fn migrate_member_file_rejects_conflicting_root_workspace_dependency() {
    let dir = temp_project("migrate-root-dep-conflict");
    write(
        &dir,
        "lt.toml",
        "[workspace]\nmembers = [\"app\"]\n\n[dependencies]\nblog = { git = \"https://github.com/acme/blog\", version = \"v1.0.0\" }\n",
    );
    write(&dir, "a_root.lt", APP);
    write(&dir, "app/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "app/src/post.lt",
        "import post { Post } \"https://raw.githubusercontent.com/acme/blog/v1.2.0/src/post.lt\"\n\napp :: package {\n  keep :: (p: Post) -> Post { p }\n\n  expose { keep }\n}\n",
    );
    let root_before = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    let member_before = std::fs::read_to_string(dir.join("app/lt.toml")).unwrap();
    let output = run_in(&dir, &["migrate", "--write", "."]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
        root_before
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("app/lt.toml")).unwrap(),
        member_before
    );
}

#[test]
fn migrate_nested_foreign_manifest_rejects_conflicting_dependency() {
    let dir = temp_project("migrate-foreign-manifest-conflict");
    write(&dir, "lt.toml", "[workspace]\nmembers = [\"app\"]\n");
    write(&dir, "a_root.lt", APP);
    write(&dir, "app/lt.toml", "[dependencies]\n");
    write(&dir, "app/src/app.lt", APP);
    write(
        &dir,
        "fixtures/proj/lt.toml",
        "[dependencies]\nblog = { git = \"https://github.com/acme/blog\", version = \"v1.0.0\" }\n",
    );
    write(
        &dir,
        "fixtures/proj/src/post.lt",
        "import post { Post } \"https://raw.githubusercontent.com/acme/blog/v1.2.0/src/post.lt\"\n\napp :: package {\n  keep :: (p: Post) -> Post { p }\n\n  expose { keep }\n}\n",
    );
    let foreign_before = std::fs::read_to_string(dir.join("fixtures/proj/lt.toml")).unwrap();
    let output = run_in(&dir, &["migrate", "--write", "."]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    assert!(
        stderr(&output).contains("already pinned"),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("fixtures/proj/lt.toml")).unwrap(),
        foreign_before
    );
}

#[test]
fn migrate_nested_foreign_manifest_adds_reused_version_to_owning_manifest() {
    let dir = temp_project("migrate-foreign-manifest-reuse");
    write(
        &dir,
        "lt.toml",
        "[workspace]\nmembers = [\"app\"]\n\n[dependencies]\nblog = { git = \"https://github.com/acme/blog\", version = \"v1.2.0\" }\n",
    );
    write(&dir, "a_root.lt", APP);
    write(&dir, "app/lt.toml", "[dependencies]\n");
    write(&dir, "app/src/app.lt", APP);
    write(&dir, "fixtures/proj/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "fixtures/proj/src/post.lt",
        "import post { Post } \"https://raw.githubusercontent.com/acme/blog/v1.2.0/src/post.lt\"\n\napp :: package {\n  keep :: (p: Post) -> Post { p }\n\n  expose { keep }\n}\n",
    );
    let output = run_in(&dir, &["migrate", "--write", "."]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let post = std::fs::read_to_string(dir.join("fixtures/proj/src/post.lt")).unwrap();
    assert!(post.contains("post { Post } :: use \"blog\""), "{post}");
    let foreign = std::fs::read_to_string(dir.join("fixtures/proj/lt.toml")).unwrap();
    assert!(
        foreign.contains("blog = { git = \"https://github.com/acme/blog\", version = \"v1.2.0\" }"),
        "{foreign}"
    );
}

#[test]
fn migrate_nested_foreign_invalid_config_overlay_fails_without_writing() {
    let dir = temp_project("migrate-foreign-manifest-invalid-config");
    write(&dir, "lt.toml", "[workspace]\nmembers = [\"app\"]\n");
    write(&dir, "a_root.lt", APP);
    write(&dir, "app/lt.toml", "[dependencies]\n");
    write(&dir, "app/src/app.lt", APP);
    write(&dir, "fixtures/proj/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "fixtures/proj/lt.config.lt",
        "lt_config :: package {\n  helper :: use\n}\n",
    );
    write(
        &dir,
        "fixtures/proj/src/post.lt",
        "import post { Post } \"https://raw.githubusercontent.com/acme/blog/v1.2.0/src/post.lt\"\n\napp :: package {\n  keep :: (p: Post) -> Post { p }\n\n  expose { keep }\n}\n",
    );
    let manifest_before = std::fs::read_to_string(dir.join("fixtures/proj/lt.toml")).unwrap();
    let source_before = std::fs::read_to_string(dir.join("fixtures/proj/src/post.lt")).unwrap();
    let output = run_in(&dir, &["migrate", "--write", "."]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    assert!(
        stderr(&output).contains("lt.config.lt"),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("fixtures/proj/lt.toml")).unwrap(),
        manifest_before
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("fixtures/proj/src/post.lt")).unwrap(),
        source_before
    );
}

#[test]
fn migrate_member_file_uses_root_profile_dependency_without_folding_it_into_member_base() {
    let dir = temp_project("migrate-root-profile-dep");
    write(
        &dir,
        "lt.toml",
        "[workspace]\nmembers = [\"app\"]\n\n[profiles.ci.dependencies]\nblog = { git = \"https://github.com/acme/blog\", version = \"v1.2.0\" }\n",
    );
    write(&dir, "a_root.lt", APP);
    write(&dir, "app/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "app/src/post.lt",
        "import post { Post } \"https://raw.githubusercontent.com/acme/blog/v1.2.0/src/post.lt\"\n\napp :: package {\n  keep :: (p: Post) -> Post { p }\n\n  expose { keep }\n}\n",
    );
    let root_before = std::fs::read_to_string(dir.join("lt.toml")).unwrap();
    let member_before = std::fs::read_to_string(dir.join("app/lt.toml")).unwrap();
    let output = run_in(&dir, &["migrate", "--profile", "ci", "--write", "."]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let post = std::fs::read_to_string(dir.join("app/src/post.lt")).unwrap();
    assert!(post.contains("post { Post } :: use \"blog\""), "{post}");
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.toml")).unwrap(),
        root_before
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("app/lt.toml")).unwrap(),
        member_before
    );
}

#[test]
fn config_overlay_rejects_unsupported_std_packages_before_evaluation() {
    let dir = temp_project("config-unsupported-package");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(&dir, "app.lt", APP);
    write(
        &dir,
        "lt.config.lt",
        r#"lt_config :: package {
  fs :: use "std"
  map { Map } :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {
    deps: Map<Utf8, ConfigDependency> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    scripts: Map<Utf8, ConfigScript> :: map.empty()
    ConfigOverlay(
      build: None,
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )
  }

  expose { config }
}
"#,
    );

    let output = run_in(&dir, &["build", "app.lt"]);
    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    let err = stderr(&output);
    assert!(
        err.contains("std.fs") || err.contains("has no package `fs`"),
        "unexpected diagnostic:\n{err}"
    );
}

#[test]
fn config_overlay_accepts_host_only_values() {
    let dir = temp_project("config-host-only-values");
    write(&dir, "lt.toml", "[dependencies]\n");
    write(&dir, "app.lt", APP);
    write(
        &dir,
        "lt.config.lt",
        r#"lt_config :: package {
  bytes, json, map { Map }, utf8 :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {
    deps: Map<Utf8, ConfigDependency> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    scripts: Map<Utf8, ConfigScript> :: map.empty()
    parsed: Option<Decimal<2, I64>> :: utf8.parse_decimal("1.50")
    encoded: Bytes :: bytes.from_utf8("ok")
    value :: json.parse("{\"a\":1}")
    ConfigOverlay(
      build: None,
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )
  }

  expose { config }
}
"#,
    );

    let output = run_in(&dir, &["build", "app.lt"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout:\n{}\nstderr:\n{}",
        stdout(&output),
        stderr(&output)
    );
}
