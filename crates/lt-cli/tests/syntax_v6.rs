//! CLI end-to-end coverage for the v6 syntax cut.

use std::path::PathBuf;
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-v6-{tag}-{}-{}",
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

fn check_source(tag: &str, source: &str) -> (bool, String, String) {
    let dir = temp_dir(tag);
    let file = dir.join("main.lt");
    std::fs::write(&file, source).unwrap();
    let output = Command::new(bin())
        .arg("check")
        .arg(&file)
        .output()
        .unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn rhs_api_and_abi_modifiers_are_accepted() {
    let source = "m :: package {\n  S :: api struct { x: I64 }\n  E :: api enum { A }\n  H :: api handle\n  f :: api (x: I64) -> I64 { x }\n  convert_fn :: api(convert) (x: I64) -> I64 { x }\n  trap_fn :: api(trap) (x: I64) -> I64 { x }\n  q :: api abi (x: I64) -> I64 { x }\n  B :: api abi struct { x: I64 }\n  C :: api abi enum { A }\n  AbiHandle :: api abi handle\n  R :: api refine I64 where self > 0\n  m_model :: api verify.model {\n    state: I64\n    action: I64\n    init: [0]\n    actions: (s: I64) => [0]\n    step: (s: I64, a: I64) => Some(s)\n    check: (s: I64) => true\n  }\n}\n";
    let (ok, stdout, stderr) = check_source("rhs-contract", source);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
}

#[test]
fn fmt_moves_contract_modifiers_to_the_rhs() {
    let dir = temp_dir("rhs-fmt");
    let file = dir.join("main.lt");
    std::fs::write(
        &file,
        "m :: package {\n  api abi S :: struct { x: I64 }\n  api(convert) f :: (x: I64) -> I64 { x }\n  api H :: handle\n}\n",
    )
    .unwrap();
    let output = Command::new(bin()).arg("fmt").arg(&file).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let formatted = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        formatted,
        "m :: package {\n  S :: api abi struct {\n    x: I64\n  }\n\n  f :: api(convert) (x: I64) -> I64 {\n    x\n  }\n\n  H :: api handle\n}\n"
    );
    let check = Command::new(bin())
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .output()
        .unwrap();
    assert!(check.status.success(), "{check:?}");
}

#[test]
fn rhs_contract_modifier_errors_are_reported() {
    for (tag, source, needle) in [
        (
            "bare-abi",
            "m :: package {\n  f :: abi (x: I64) -> I64 { x }\n}\n",
            "`abi` requires `api`",
        ),
        (
            "abi-before-api",
            "m :: package {\n  S :: abi api struct { x: I64 }\n}\n",
            "`api` comes before `abi`",
        ),
        (
            "abi-boundary",
            "m :: package {\n  f :: api(convert) abi (x: I64) -> I64 { x }\n}\n",
            "cannot be combined with `abi`",
        ),
        (
            "api-boundary-on-handle",
            "m :: package {\n  H :: api(convert) handle\n}\n",
            "applies only to procedures",
        ),
        (
            "api-on-binding",
            "m :: package {\n  x: I64 :: api 1\n}\n",
            "`api` does not apply to bindings",
        ),
        (
            "api-on-test",
            "m :: package {\n  t :: api test {}\n}\n",
            "`api` does not apply to tests",
        ),
    ] {
        let (ok, stdout, stderr) = check_source(tag, source);
        assert!(!ok, "expected error for {tag}\nstdout:\n{stdout}\nstderr:\n{stderr}");
        assert!(stderr.contains(needle), "{tag}: expected {needle:?} in:\n{stderr}");
    }
}

#[test]
fn use_declarations_bind_packages_and_keep_from_an_identifier() {
    let dir = temp_dir("use");
    std::fs::write(
        dir.join("util.lt"),
        "util :: package {\n  export twice :: (x: I64) -> I64 { x }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.lt"),
        "app :: package {\n  util { twice } :: use\n\n  Range :: struct { from: I64 }\n\n  from :: (r: Range) -> I64 { r.from }\n\n  answer :: () -> I64 { twice(from(Range(from: 21))) }\n}\n",
    )
    .unwrap();
    let output = Command::new(bin()).arg("check").arg(&dir).output().unwrap();
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fmt_renders_use_declarations_canonically() {
    let dir = temp_dir("use-fmt");
    let file = dir.join("main.lt");
    std::fs::write(
        &file,
        "m :: package {\n  util { twice } :: use \"dep\"\n}\n",
    )
    .unwrap();
    let output = Command::new(bin()).arg("fmt").arg(&file).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let formatted = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        formatted,
        "m :: package {\n  util { twice } :: use \"dep\"\n}\n"
    );
    let check = Command::new(bin())
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .output()
        .unwrap();
    assert!(check.status.success(), "{check:?}");
}



