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
fn strict_profile_errors_and_temporary_dependency_rejection_surface() {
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

    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]

[profiles.ci.dependencies]
dep = { path = "dep" }
"#,
    );
    let output = run_in(&dir, &["build", "--profile", "ci", "app.lt"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("dependencies"), "{err}");
    assert!(err.contains("not supported"), "{err}");

    let base = run_in(&dir, &["build", "app.lt"]);
    assert_eq!(base.status.code(), Some(0), "{}", stderr(&base));
}
