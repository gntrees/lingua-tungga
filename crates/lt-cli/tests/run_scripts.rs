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
        "lt-run-scripts-{tag}-{}-{}",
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

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap()
}

const BASIC_APP: &str = "app :: package {\n  id :: (x: I64) -> I64 { x }\n\n  expose { id }\n}\n";

#[test]
fn run_and_list_print_scripts_without_banner() {
    let dir = temp_project("list");
    write(
        &dir,
        "lt.toml",
        r#"
[scripts]
check = ["sh", "-c", "exit 0"]
ci = { argv = ["sh", "-c", "exit 0"], description = "fmt + check" }
fmt = ["sh", "-c", "exit 0"]
"#,
    );
    for args in [&["run"][..], &["run", "--list"][..]] {
        let output = run_in(&dir, args);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{args:?}: {}",
            stderr(&output)
        );
        assert_eq!(stdout(&output), "check\nci  fmt + check\nfmt\n", "{args:?}");
        assert_eq!(stderr(&output), "", "{args:?}");
    }
}

#[test]
fn run_list_with_no_scripts_prints_nothing() {
    let dir = temp_project("empty-list");
    write(&dir, "lt.toml", "[dependencies]\n");
    let output = run_in(&dir, &["run"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "");
    assert_eq!(stderr(&output), "");
}

#[test]
fn manifest_script_validation_errors_surface_with_script_and_field() {
    let dir = temp_project("invalid");
    for (manifest, needles) in [
        ("[scripts]\nBad = [\"tool\"]\n", vec!["Bad", "script name"]),
        (
            "[scripts]\n\"bad.name\" = [\"tool\"]\n",
            vec!["bad.name", "script name"],
        ),
        (
            "[scripts]\ncheck = []\n",
            vec!["check", "must not be empty"],
        ),
        (
            "[scripts]\ncheck = { argv = [\"tool\"], shell = true }\n",
            vec!["check", "unknown field", "shell"],
        ),
        (
            "[scripts]\ncheck = { argv = [\"tool\"], cwd = \"/tmp\" }\n",
            vec!["check", "cwd", "relative"],
        ),
    ] {
        write(&dir, "lt.toml", manifest);
        let output = run_in(&dir, &["run"]);
        assert_eq!(output.status.code(), Some(1), "{manifest}: {:?}", output);
        let err = stderr(&output);
        for needle in needles {
            assert!(
                err.contains(needle),
                "{manifest}: missing {needle:?}: {err}"
            );
        }
        assert_eq!(stdout(&output), "", "{manifest}");
    }
}

#[test]
fn argv_tokens_are_passed_exactly_without_shell_expansion() {
    let dir = temp_project("argv");
    write(
        &dir,
        "lt.toml",
        r#"
[scripts]
show = ["sh", "-c", "printf '<%s>\\n' \"$@\"", "sh", "two words", "$HOME", "*", "a;b", "`echo no`", "plain"]
"#,
    );
    let output = run_in(&dir, &["run", "show"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "<two words>\n<$HOME>\n<*>\n<a;b>\n<`echo no`>\n<plain>\n"
    );
    assert_eq!(stderr(&output), "");
}

#[test]
fn double_dash_appends_arguments_verbatim() {
    let dir = temp_project("args");
    write(
        &dir,
        "lt.toml",
        r#"
[scripts]
args = ["sh", "-c", "printf '<%s>\\n' \"$@\"", "sh", "base"]
"#,
    );
    let output = run_in(
        &dir,
        &[
            "run",
            "args",
            "--",
            "two words",
            "$HOME",
            "*",
            "--watch",
            "--",
            "",
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "<base>\n<two words>\n<$HOME>\n<*>\n<--watch>\n<-->\n<>\n"
    );
}

#[test]
fn child_inherits_stdio_and_environment_with_lt_root() {
    let dir = temp_project("stdio");
    write(
        &dir,
        "lt.toml",
        r#"
[scripts]
io = ["sh", "-c", "printf 'out:%s\\n' \"$LT_CANARY\"; printf 'err:%s\\n' \"$LT_CANARY\" >&2; printf 'root:%s\\n' \"$LT_ROOT\"; cat"]
"#,
    );
    let mut child = Command::new(bin())
        .args(["run", "io"])
        .current_dir(&*dir)
        .env("LT_CANARY", "inherited-value")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"from-stdin\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("out:inherited-value\n"), "{out}");
    assert!(out.ends_with("from-stdin\n"), "{out}");
    let root_line = out
        .lines()
        .find_map(|line| line.strip_prefix("root:"))
        .expect("LT_ROOT line");
    assert_eq!(
        canonical(Path::new(root_line)),
        canonical(&dir),
        "LT_ROOT must name the manifest directory"
    );
    assert_eq!(stderr(&output), "err:inherited-value\n");
}

#[test]
fn cwd_defaults_to_manifest_and_custom_cwd_resolves_against_manifest() {
    let dir = temp_project("cwd");
    write(
        &dir,
        "lt.toml",
        r#"
[scripts]
here = ["sh", "-c", "pwd -P"]
custom = { argv = ["sh", "-c", "pwd -P"], cwd = "work/sub" }
"#,
    );
    std::fs::create_dir_all(dir.join("work/sub")).unwrap();
    std::fs::create_dir_all(dir.join("nested/deeper")).unwrap();

    let here = run_in(&dir.join("nested/deeper"), &["run", "here"]);
    assert_eq!(here.status.code(), Some(0), "{}", stderr(&here));
    assert_eq!(canonical(Path::new(stdout(&here).trim())), canonical(&dir));

    let custom = run_in(&dir.join("nested/deeper"), &["run", "custom"]);
    assert_eq!(custom.status.code(), Some(0), "{}", stderr(&custom));
    assert_eq!(
        canonical(Path::new(stdout(&custom).trim())),
        canonical(&dir.join("work/sub"))
    );
}

#[test]
fn child_exit_code_is_propagated_and_signal_maps_to_128_plus_signal() {
    let dir = temp_project("exit");
    write(
        &dir,
        "lt.toml",
        r#"
[scripts]
zero = ["sh", "-c", "exit 0"]
fail = ["sh", "-c", "exit 7"]
term = ["sh", "-c", "kill -TERM $$"]
"#,
    );
    assert_eq!(run_in(&dir, &["run", "zero"]).status.code(), Some(0));
    assert_eq!(run_in(&dir, &["run", "fail"]).status.code(), Some(7));
    assert_eq!(run_in(&dir, &["run", "term"]).status.code(), Some(143));
}

#[test]
fn spawn_failure_exits_1_with_clear_stderr() {
    let dir = temp_project("spawn");
    write(
        &dir,
        "lt.toml",
        r#"
[scripts]
missing = ["lt-no-such-executable-for-run-script-tests"]
"#,
    );
    let output = run_in(&dir, &["run", "missing"]);
    assert_eq!(output.status.code(), Some(1), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("cannot run script `missing`"), "{err}");
    assert_eq!(stdout(&output), "");
}

#[test]
fn unknown_script_exits_2_and_lists_available_scripts() {
    let dir = temp_project("unknown");
    write(
        &dir,
        "lt.toml",
        r#"
[scripts]
check = ["sh", "-c", "exit 0"]
fmt = ["sh", "-c", "exit 0"]
"#,
    );
    let output = run_in(&dir, &["run", "nope"]);
    assert_eq!(output.status.code(), Some(2), "{:?}", output);
    let err = stderr(&output);
    assert!(err.contains("unknown script `nope`"), "{err}");
    assert!(err.contains("available scripts:"), "{err}");
    assert!(err.contains("check") && err.contains("fmt"), "{err}");
    assert_eq!(stdout(&output), "");
}

#[test]
fn usage_errors_and_missing_manifest_exit_2() {
    let dir = temp_project("usage");
    write(
        &dir,
        "lt.toml",
        "[scripts]\ncheck = [\"sh\", \"-c\", \"exit 0\"]\n",
    );
    for args in [
        &["run", "--bogus"][..],
        &["run", "check", "extra"][..],
        &["run", "check", "--watch"][..],
        &["run", "--list", "check"][..],
        &["run", "--", "x"][..],
    ] {
        let output = run_in(&dir, args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {:?}", output);
        assert!(!stderr(&output).is_empty(), "{args:?}");
    }

    let empty = temp_project("no-manifest");
    let output = run_in(&empty, &["run"]);
    assert_eq!(output.status.code(), Some(2), "{:?}", output);
    assert!(stderr(&output).contains("lt.toml"), "{}", stderr(&output));
}

#[test]
fn workspace_member_and_root_manifests_do_not_merge_or_fall_back() {
    let dir = temp_project("workspace");
    write(
        &dir,
        "lt.toml",
        r#"
[workspace]
members = ["packages/app"]

[scripts]
rootonly = ["sh", "-c", "printf root"]
"#,
    );
    write(
        &dir,
        "packages/app/lt.toml",
        r#"
[scripts]
memberonly = ["sh", "-c", "printf member"]
where = ["sh", "-c", "printf '%s\\n%s\\n' \"$LT_ROOT\" \"$(pwd -P)\""]
"#,
    );
    std::fs::create_dir_all(dir.join("packages/app/src/deep")).unwrap();

    let root_list = run_in(&dir, &["run"]);
    assert_eq!(root_list.status.code(), Some(0));
    assert_eq!(stdout(&root_list), "rootonly\n");
    let root_unknown = run_in(&dir, &["run", "memberonly"]);
    assert_eq!(root_unknown.status.code(), Some(2));
    assert!(stderr(&root_unknown).contains("unknown script `memberonly`"));
    assert!(!stderr(&root_unknown).contains("memberonly,"));

    let member_dir = dir.join("packages/app");
    let member_list = run_in(&member_dir, &["run"]);
    assert_eq!(member_list.status.code(), Some(0));
    assert_eq!(stdout(&member_list), "memberonly\nwhere\n");
    let member_unknown = run_in(&member_dir, &["run", "rootonly"]);
    assert_eq!(member_unknown.status.code(), Some(2));
    assert!(stderr(&member_unknown).contains("unknown script `rootonly`"));

    let nested = run_in(&member_dir.join("src/deep"), &["run", "where"]);
    assert_eq!(nested.status.code(), Some(0), "{}", stderr(&nested));
    let nested_out = stdout(&nested);
    let lines: Vec<&str> = nested_out.lines().collect();
    assert_eq!(lines.len(), 2, "{nested_out:?}");
    assert_eq!(canonical(Path::new(lines[0])), canonical(&member_dir));
    assert_eq!(canonical(Path::new(lines[1])), canonical(&member_dir));
}

#[test]
fn dependency_scripts_are_ignored_and_cannot_be_invoked() {
    let dir = temp_project("dependency");
    write(
        &dir,
        "lt.toml",
        r#"
[dependencies]
dep = { path = "dep" }

[scripts]
mine = ["sh", "-c", "printf mine"]
"#,
    );
    write(&dir, "src/app.lt", BASIC_APP);
    write(
        &dir,
        "dep/lt.toml",
        r#"
[dependencies]

[scripts]
depscript = ["sh", "-c", "touch dep-script-ran"]
"#,
    );
    write(
        &dir,
        "dep/src/dep.lt",
        "dep :: package {\n  id :: (x: I64) -> I64 { x }\n\n  expose { id }\n}\n",
    );

    let list = run_in(&dir, &["run"]);
    assert_eq!(list.status.code(), Some(0), "{}", stderr(&list));
    assert_eq!(stdout(&list), "mine\n");

    let invoke = run_in(&dir, &["run", "depscript"]);
    assert_eq!(invoke.status.code(), Some(2), "{:?}", invoke);
    assert!(stderr(&invoke).contains("unknown script `depscript`"));
    assert!(!dir.join("dep-script-ran").exists());
    assert!(!dir.join("dep/dep-script-ran").exists());

    let check = run_in(&dir, &["check", "src/app.lt"]);
    assert_eq!(check.status.code(), Some(0), "{}", stderr(&check));
    assert!(!dir.join("dep-script-ran").exists());
}

#[test]
fn other_commands_never_run_scripts_implicitly_and_preserve_them() {
    let dir = temp_project("no-hooks");
    write(
        &dir,
        "lt.toml",
        r#"
[scripts]
check = ["sh", "-c", "touch ran-check"]
build = ["sh", "-c", "touch ran-build"]
test = ["sh", "-c", "touch ran-test"]
add = ["sh", "-c", "touch ran-add"]
update = ["sh", "-c", "touch ran-update"]
remove = ["sh", "-c", "touch ran-remove"]
publish = ["sh", "-c", "touch ran-publish"]

[dependencies]
"#,
    );
    write(&dir, "src/app.lt", BASIC_APP);
    write(
        &dir,
        "dep/lt.toml",
        "[dependencies]\n\n[scripts]\ndepscript = [\"sh\", \"-c\", \"touch ran-dep\"]\n",
    );
    write(
        &dir,
        "dep/src/dep.lt",
        "dep :: package {\n  id :: (x: I64) -> I64 { x }\n\n  expose { id }\n}\n",
    );

    let check = run_in(&dir, &["check", "src/app.lt"]);
    assert_eq!(check.status.code(), Some(0), "{}", stderr(&check));
    let build = run_in(&dir, &["build", "-t", "ts", "src/app.lt"]);
    assert_eq!(build.status.code(), Some(0), "{}", stderr(&build));
    let test = run_in(&dir, &["test", "-t", "ts", "src/app.lt"]);
    assert_eq!(test.status.code(), Some(0), "{}", stderr(&test));
    let add = run_in(&dir, &["add", "dep", "--path", "dep"]);
    assert_eq!(add.status.code(), Some(0), "{}", stderr(&add));
    let update = run_in(&dir, &["update", "--all"]);
    assert_eq!(update.status.code(), Some(0), "{}", stderr(&update));
    let remove = run_in(&dir, &["remove", "dep"]);
    assert_eq!(remove.status.code(), Some(0), "{}", stderr(&remove));
    let publish = run_in(&dir, &["publish"]);
    assert_eq!(publish.status.code(), Some(1));
    assert!(
        stderr(&publish).contains("[package]"),
        "{}",
        stderr(&publish)
    );

    for canary in [
        "ran-check",
        "ran-build",
        "ran-test",
        "ran-add",
        "ran-update",
        "ran-remove",
        "ran-publish",
        "dep/ran-dep",
    ] {
        assert!(
            !dir.join(canary).exists(),
            "unexpected script run: {canary}"
        );
    }

    let list = run_in(&dir, &["run"]);
    assert_eq!(list.status.code(), Some(0), "{}", stderr(&list));
    let names = stdout(&list);
    for name in [
        "add", "build", "check", "publish", "remove", "test", "update",
    ] {
        assert!(
            names.lines().any(|line| line == name),
            "script {name} missing after manifest edits: {names}"
        );
    }
}

#[test]
fn run_is_a_pure_dispatcher_on_broken_sources_and_never_touches_lock_or_out() {
    let dir = temp_project("pure");
    write(
        &dir,
        "lt.toml",
        r#"
[scripts]
hello = ["sh", "-c", "printf hi"]
"#,
    );
    write(
        &dir,
        "src/broken.lt",
        "broken :: package {\n  x :: (\n\n  expose { x }\n}\n",
    );

    let output = run_in(&dir, &["run", "hello"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "hi");
    assert!(!dir.join("lt.lock").exists());
    assert!(!dir.join("out").exists());

    write(&dir, "lt.lock", "sentinel-lock\n");
    write(&dir, "out/keep.txt", "keep");
    let output = run_in(&dir, &["run", "hello"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "hi");
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.lock")).unwrap(),
        "sentinel-lock\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("out/keep.txt")).unwrap(),
        "keep"
    );
}
