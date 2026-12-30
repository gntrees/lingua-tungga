use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

fn fixture(name: &str) -> String {
    format!(
        "{}/../lt-verify/tests/fixtures/{}",
        env!("CARGO_MANIFEST_DIR"),
        name
    )
}

#[test]
fn lt_verify_json_receipt_and_exit_code() {
    let out = Command::new(bin())
        .args([
            "verify",
            "--json",
            "--level",
            "contracts",
            "--seeds",
            "100",
            &fixture("contracts.lt"),
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run lt verify");
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\"version\": 1"));
    assert!(stdout.contains("contracts.clamp#ensures[0]"));
    assert!(stdout.contains("\"witness_input\""));
    assert!(stdout.contains("contracts.clamp"));
}

#[test]
fn lt_verify_model_and_solver_usage() {
    let model = Command::new(bin())
        .args([
            "verify",
            "--json",
            "--level",
            "model",
            &fixture("models.lt"),
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run lt verify model");
    assert_eq!(model.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&model.stdout);
    assert!(stdout.contains("models.unsafe_airlock#model"));
    assert!(stdout.contains("\"trace\""));

    let missing_solver = Command::new(bin())
        .args(["verify", "--level", "smt", &fixture("contracts.lt")])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run lt verify smt");
    assert_eq!(missing_solver.status.code(), Some(2));

    let strict_and_allow = Command::new(bin())
        .args([
            "verify",
            "--strict",
            "--allow-unproven",
            &fixture("contracts.lt"),
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run lt verify flags");
    assert_eq!(strict_and_allow.status.code(), Some(2));
}

#[test]
fn lt_verify_emitted_ts_test_runs_with_lt_binary() {
    let dir = std::env::temp_dir().join(format!("lt-verify-emit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let out = Command::new(bin())
        .args([
            "verify",
            "--emit-tests",
            "-t",
            "ts",
            "--out",
            dir.to_str().unwrap(),
            &fixture("refine.lt"),
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("emit tests");
    assert!(
        out.status.success(),
        "{} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let generated = dir.join("ts").join("verify_refine_lt.test.ts");
    assert!(generated.is_file());
    let node = Command::new("node")
        .args([
            "--experimental-strip-types",
            "--test",
            generated.to_str().unwrap(),
        ])
        .env("LT_VERIFY_BIN", bin())
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output();
    match node {
        Ok(n) => assert!(
            n.status.success(),
            "generated test failed: {} {}",
            String::from_utf8_lossy(&n.stdout),
            String::from_utf8_lossy(&n.stderr)
        ),
        Err(_) => eprintln!("node unavailable; skipping generated test execution"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}
