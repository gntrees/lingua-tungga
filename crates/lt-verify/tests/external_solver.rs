#![cfg(unix)]

use lt_verify::json::Json;
use lt_verify::obligation::{Ce, Status};
use lt_verify::verify::{run_verify, CliOptions, Levels};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "lt-verify-ext-{}-{}-{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_executable(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, body).unwrap();
    let mut perms = fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).unwrap();
    path
}

fn write_file(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, body).unwrap();
    path
}

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lt-verify"))
        .args(args)
        .output()
        .expect("spawn lt-verify")
}

fn smt_levels() -> Levels {
    Levels {
        contracts: false,
        model: false,
        smt: true,
    }
}

fn fake_z3_script() -> &'static str {
    r#"#!/bin/sh
if [ "$1" = "--version" ]; then
  echo "Z3 version 4.12.0 - fake test solver"
  exit 0
fi
input=$(cat)
case "$input" in
  *invalid_marker*)
    printf 'sat\n(\n  (define-fun invalid_marker () Int\n    1)\n)\n'
    exit 0
    ;;
  *"(not "*)
    printf 'unsat\n'
    exit 0
    ;;
  *)
    printf 'sat\n'
    exit 0
    ;;
esac
"#
}

const VALID_SRC: &str = r#"ext_demo :: package {
  ok :: api (valid_marker: I64) -> I64
    requires valid_marker >= 0 && valid_marker <= 10
    ensures out == valid_marker
  { valid_marker }

  expose { ok }
}
"#;

const INVALID_SRC: &str = r#"ext_demo :: package {
  bad :: api (invalid_marker: I64) -> I64
    ensures out >= invalid_marker
  {
    if invalid_marker > 0 { 0 } else { invalid_marker }
  }

  expose { bad }
}
"#;

#[test]
fn external_solver_proves_valid_contract_and_records_version() {
    let dir = temp_dir("valid");
    let solver = write_executable(&dir, "fake-z3", fake_z3_script());
    let valid = write_file(&dir, "valid.lt", VALID_SRC);

    let mut opts = CliOptions {
        files: vec![valid.to_string_lossy().to_string()],
        levels: smt_levels(),
        solver: Some(solver.to_string_lossy().to_string()),
        ..Default::default()
    };
    let run = run_verify(&opts).expect("run_verify external valid");
    let solver_info = run.receipt.solver.as_ref().expect("solver receipt");
    assert_eq!(solver_info.name, "z3");
    assert_eq!(solver_info.version, "Z3 version 4.12.0 - fake test solver");
    for o in &run.receipt.obligations {
        assert_eq!(
            o.status,
            Status::Proven,
            "obligation {}: {:?}",
            o.id,
            o.reason
        );
    }
    assert_eq!(run.errors, 0);

    // CLI path exercises startup validation and receipt JSON.
    let out = cli(&[
        "--json",
        "--level",
        "smt",
        "--solver",
        &solver.to_string_lossy(),
        &valid.to_string_lossy(),
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\"name\": \"z3\""));
    assert!(stdout.contains("\"version\": \"Z3 version 4.12.0 - fake test solver\""));
    assert!(stdout.contains("\"status\": \"proven\""));

    // Also verify the CLI accepts the literal `builtin` value unchanged.
    opts.solver = Some("builtin".to_string());
    let builtin_run = run_verify(&opts).unwrap();
    assert_eq!(
        builtin_run.receipt.solver.as_ref().unwrap().name,
        "builtin-linear"
    );
    assert_eq!(builtin_run.receipt.solver.as_ref().unwrap().version, "0.1");
}

#[test]
fn external_solver_invalid_contract_returns_failed_with_counterexample() {
    let dir = temp_dir("invalid");
    let solver = write_executable(&dir, "fake-z3", fake_z3_script());
    let invalid = write_file(&dir, "invalid.lt", INVALID_SRC);

    let opts = CliOptions {
        files: vec![invalid.to_string_lossy().to_string()],
        levels: smt_levels(),
        solver: Some(solver.to_string_lossy().to_string()),
        ..Default::default()
    };
    let run = run_verify(&opts).expect("run_verify external invalid");
    let ob = run
        .receipt
        .obligations
        .iter()
        .find(|o| o.id == "ext_demo.bad#ensures[0]")
        .expect("bad ensures obligation");
    assert_eq!(ob.status, Status::Failed);
    match &ob.counterexample {
        Ce::Value(Json::Obj(fields)) => {
            let value = fields
                .iter()
                .find(|(k, _)| k == "invalid_marker")
                .map(|(_, v)| v)
                .expect("counterexample variable");
            assert_eq!(value, &Json::Str("1".to_string()));
        }
        other => panic!("expected counterexample object, got {:?}", other),
    }
}

#[test]
fn external_solver_unknown_and_bad_output_never_prove() {
    let dir = temp_dir("unknown");
    let unknown_solver = write_executable(
        &dir,
        "unknown-z3",
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then
  echo "unknown-z3 1.0"
  exit 0
fi
cat >/dev/null
echo "unknown"
echo "(:reason-unknown timeout)"
"#,
    );
    let valid = write_file(&dir, "valid.lt", VALID_SRC);
    let opts = CliOptions {
        files: vec![valid.to_string_lossy().to_string()],
        levels: smt_levels(),
        solver: Some(unknown_solver.to_string_lossy().to_string()),
        ..Default::default()
    };
    let run = run_verify(&opts).expect("run_verify unknown solver output");
    assert!(!run.receipt.obligations.is_empty());
    for o in &run.receipt.obligations {
        assert_eq!(
            o.status,
            Status::Unknown,
            "obligation {} should be unknown",
            o.id
        );
        assert_eq!(o.reason.as_deref(), Some("solver-timeout"));
    }

    let bad_solver = write_executable(
        &dir,
        "bad-z3",
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then
  echo "bad-z3 1.0"
  exit 0
fi
cat >/dev/null
echo "not a sat status"
"#,
    );
    let mut opts2 = opts.clone();
    opts2.solver = Some(bad_solver.to_string_lossy().to_string());
    let run2 = run_verify(&opts2).expect("run_verify bad solver output");
    assert!(!run2.receipt.obligations.is_empty());
    for o in &run2.receipt.obligations {
        assert_eq!(o.status, Status::Unknown);
        assert!(o
            .reason
            .as_deref()
            .unwrap_or("")
            .starts_with("solver-output"));
    }
}

#[test]
fn missing_or_unexecutable_external_solver_exits_two() {
    let dir = temp_dir("missing");
    let valid = write_file(&dir, "valid.lt", VALID_SRC);

    let missing = dir.join("does-not-exist-z3");
    let out = cli(&[
        "--level",
        "smt",
        "--solver",
        &missing.to_string_lossy(),
        &valid.to_string_lossy(),
    ]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("solver"), "stderr: {}", stderr);

    let unexec = write_file(&dir, "unexecutable-z3", "#!/bin/sh\necho hi\n");
    let out2 = cli(&[
        "--level",
        "smt",
        "--solver",
        &unexec.to_string_lossy(),
        &valid.to_string_lossy(),
    ]);
    assert_eq!(out2.status.code(), Some(2));
    let stderr2 = String::from_utf8_lossy(&out2.stderr);
    assert!(stderr2.contains("solver"), "stderr: {}", stderr2);
}

#[test]
fn literal_z3_spec_resolves_on_path_or_exits_two_cleanly() {
    let dir = temp_dir("path");
    let valid = write_file(&dir, "valid.lt", VALID_SRC);
    let out = cli(&["--level", "smt", "--solver", "z3", &valid.to_string_lossy()]);
    let code = out.status.code();
    if code == Some(2) {
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("solver"), "stderr: {}", stderr);
    } else {
        // If z3 is installed, it must be used (never downgraded to builtin).
        assert!(code == Some(0) || code == Some(1) || code == Some(2));
        let stdout = String::from_utf8_lossy(&out.stdout);
        if code == Some(0) || code == Some(1) {
            assert!(stdout.contains("\"name\": \"z3\""));
        }
    }
}
