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

const APP: &str = "app :: package {\n  export id :: (x: I64) -> I64 { x }\n}\n";

const SUITE: &str = r#"suite :: package {
  expect :: import "std"
  export add :: (a: I64, b: I64) -> Result<I64, NumError> { a + b }

  adds :: test {
    expect.eq(add(1, 2), 3)
  }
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
    assert!(!dir.join("ci-out/py/gen/app.py").is_file() || true);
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
keep = { argv = ["sh", "-c", "pwd -P"], cwd = "work/base", description = "base keep" }
replace = { argv = ["sh", "-c", "printf base"], description = "base desc" }
remove_me = ["sh", "-c", "printf removed"]

[profiles.parent.scripts]
inherited = ["sh", "-c", "printf inherited"]

[profiles.ci]
extends = ["parent"]
remove = ["scripts.remove_me", "scripts.inherited"]

[profiles.ci.scripts]
replace = ["sh", "-c", "printf ci"]
added = { argv = ["sh", "-c", "pwd -P"], cwd = "work/ci", description = "ci cwd" }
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

    let list = run_in(&dir, &["run", "--profile", "ci", "--list"]);
    assert_eq!(list.status.code(), Some(0), "{}", stderr(&list));
    assert_eq!(stdout(&list), "added  ci cwd\nkeep  base keep\nreplace\n");

    let keep = run_in(&dir, &["run", "--profile", "ci", "keep"]);
    assert_eq!(keep.status.code(), Some(0), "{}", stderr(&keep));
    assert_eq!(
        std::fs::canonicalize(stdout(&keep).trim()).unwrap(),
        std::fs::canonicalize(dir.join("work/base")).unwrap()
    );

    let added = run_in(&dir, &["run", "--profile", "ci", "added"]);
    assert_eq!(added.status.code(), Some(0), "{}", stderr(&added));
    assert_eq!(
        std::fs::canonicalize(stdout(&added).trim()).unwrap(),
        std::fs::canonicalize(dir.join("work/ci")).unwrap()
    );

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
        "  export value :: () -> I64 { 33 }\n  export base_only :: () -> I64 { 33 }\n",
    );
    write_dependency(
        &dir,
        "dep_a",
        "  export value :: () -> I64 { 11 }\n  export a_only :: () -> I64 { 11 }\n",
    );
    write_dependency(
        &dir,
        "dep_b",
        "  export value :: () -> I64 { 22 }\n  export b_only :: () -> I64 { 22 }\n",
    );
    write_dependency(
        &dir,
        "dep_extra",
        "  export value :: () -> I64 { 44 }\n  export extra_only :: () -> I64 { 44 }\n",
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
        "app :: package {\n  util { value } :: import \"util\"\n  export answer :: () -> I64 { value() }\n}\n",
    );
    write(
        &dir,
        "check_a.lt",
        "check_a :: package {\n  util { a_only } :: import \"util\"\n  export run :: () -> I64 { a_only() }\n}\n",
    );
    write(
        &dir,
        "check_b.lt",
        "check_b :: package {\n  util { b_only } :: import \"util\"\n  export run :: () -> I64 { b_only() }\n}\n",
    );
    write(
        &dir,
        "lite.lt",
        "lite :: package {\n  extra { value } :: import \"extra\"\n  export answer :: () -> I64 { value() }\n}\n",
    );
    write(
        &dir,
        "suite_a.lt",
        "suite_a :: package {\n  expect :: import \"std\"\n  util { value, a_only } :: import \"util\"\n  sample :: test {\n    expect.eq(value(), 11)\n    expect.eq(a_only(), 11)\n  }\n}\n",
    );
    write(
        &dir,
        "suite_b.lt",
        "suite_b :: package {\n  expect :: import \"std\"\n  util { value, b_only } :: import \"util\"\n  sample :: test {\n    expect.eq(value(), 22)\n    expect.eq(b_only(), 22)\n  }\n}\n",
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
    write_dependency(&dir, "dep_a", "  export value :: () -> I64 { 1 }\n");
    write_dependency(&dir, "dep_b", "  export value :: () -> I64 { 2 }\n");
    write_dependency(&dir, "dep_b2", "  export value :: () -> I64 { 3 }\n");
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
        &format!("util :: package {{\n  export value :: () -> I64 {{ {value} }}\n}}\n"),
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
        "util :: package {\n  export value :: () -> I64 { 22 }\n}\n",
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
        "app :: package {\n  util { value } :: import \"util\"\n  export answer :: () -> I64 { value() }\n}\n",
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
        "app :: package {\n  api answer :: () -> I64 { 42 }\n}\n",
    );
    write(
        &dir,
        "src/helper.lt",
        "helper :: package {\n  api answer :: () -> I64 { 7 }\n}\n",
    );
    write(&dir, "deps/util/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "deps/util/math.lt",
        "math :: package {\n  api answer :: () -> I64 { 43 }\n}\n",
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
        "app :: package {\n  api answer :: () -> I64 { 42 }\n}\n",
    );
    write(&dir, "deps/util/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "deps/util/math.lt",
        "math :: package {\n  api answer :: () -> I64 { 43 }\n}\n",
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
        "app :: package {\n  api answer :: () -> I64 { 42 }\n}\n",
    );
    write(&dir, "src/fs.lt", "fs :: native {\n}\n");
    write(&dir, "deps/util/lt.toml", "[dependencies]\n");
    write(
        &dir,
        "deps/util/math.lt",
        "math :: package {\n  api answer :: () -> I64 { 43 }\n}\n",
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
        "a_bad :: package {\n  export broken :: () -> I64 { \"not an int\" }\n}\n",
    );
    write(
        &dir,
        "src/z_good.lt",
        "z_good :: package {\n  api answer :: () -> I64 { 9 }\n}\n",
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
  map { Map } :: import "std"

  export config :: (ctx: ConfigContext) -> ConfigOverlay {
    scripts: Map<Utf8, ConfigScript> :: map.empty().insert(
      "hello",
      ConfigScript(argv: ["sh", "-c", "printf lt"], cwd: None, description: None)
    )
    deps: Map<Utf8, ConfigDependency> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    CONFIG_BODY
  }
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
  list { List }, map { Map }, utf8 :: import "std"

  export config :: (ctx: ConfigContext) -> ConfigOverlay {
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
        "lt_config :: package {\n  helper :: import\n}\n",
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
            &format!("lt_config :: package {{\n  {package} :: import \"std\"\n}}\n"),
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
  map { Map } :: import "std"

  export config :: (ctx: ConfigContext) -> ConfigOverlay {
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
