use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use lt_verify::harness::{acquire_harness_lock_at, parse_json};
use lt_verify::json::Json;
use lt_verify::obligation::Status;
use lt_verify::verify::{run_verify, CliOptions, Levels};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_file(name: &str, source: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "lt-verify-audit-{}-{}-{}",
        std::process::id(),
        n,
        name
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, source).unwrap();
    path
}

#[test]
fn inlined_callee_assume_protects_caller_overflow() {
    let entry = temp_file(
        "assume_probe.lt",
        r#"assume_probe :: package {
  helper :: (x: I64) -> Result<I64, NumError> assume x != 0 { 10 / x }
  target :: (a: I64) -> Result<I64, NumError> ensures true { helper(a) }
}
"#,
    );
    let opts = CliOptions {
        files: vec![entry.to_string_lossy().into_owned()],
        levels: Levels {
            contracts: false,
            model: false,
            smt: true,
        },
        solver: Some("builtin".to_string()),
        ..CliOptions::default()
    };
    let run = run_verify(&opts).expect("verify");
    let overflow = run
        .receipt
        .obligations
        .iter()
        .find(|o| o.id == "assume_probe.target#overflow[2]")
        .expect("target overflow obligation");
    assert_ne!(
        overflow.status,
        Status::Failed,
        "inlined helper assume was dropped: {overflow:?}"
    );
    let _ = fs::remove_dir_all(entry.parent().unwrap());
}

#[test]
fn tier1_tracks_each_ensures_and_requires_clause_independently() {
    let entry = temp_file(
        "multi_clauses.lt",
        r#"multi_clauses :: package {
  f :: (x: I64) -> I64 ensures out == x ensures out > 0 { x }
  g :: (x: I64) -> I64 requires true requires x > 100 && x < 50 { 1 }
}
"#,
    );
    let opts = CliOptions {
        files: vec![entry.to_string_lossy().into_owned()],
        levels: Levels {
            contracts: true,
            model: false,
            smt: false,
        },
        seeds: Some(20),
        targets: vec!["ts".to_string()],
        ..CliOptions::default()
    };
    let run = run_verify(&opts).expect("verify");
    let status = |id: &str| {
        run.receipt
            .obligations
            .iter()
            .find(|o| o.id == id)
            .unwrap_or_else(|| panic!("missing {id}"))
            .status
    };
    assert_eq!(status("multi_clauses.f#ensures[0]"), Status::Tested);
    assert_eq!(status("multi_clauses.f#ensures[1]"), Status::Failed);
    assert_eq!(status("multi_clauses.g#requires[0]"), Status::Tested);
    assert_eq!(status("multi_clauses.g#requires[1]"), Status::Failed);
    let _ = fs::remove_dir_all(entry.parent().unwrap());
}

#[test]
fn tier1_runtime_error_does_not_pass_ensures() {
    let pkg = lt_verify::frontend::parse_program(
        r#"trap_probe :: package {
  f :: (x: I64) -> I64 ensures out == 1 / 0 { x }
}
"#,
    )
    .expect("parse trap_probe");
    let mut rt = lt_verify::runtime::Runtime::new(&pkg);
    let outcome = lt_verify::property::verify_contracts(
        &pkg,
        &mut rt,
        "trap_probe.lt",
        &lt_verify::property::Tier1Options {
            attempts: 3,
            min_accepted: 1,
            target: "ts".to_string(),
        },
    );
    let ob = outcome
        .obligations
        .iter()
        .find(|o| o.id == "trap_probe.f#ensures[0]")
        .expect("f ensures obligation");
    assert_ne!(
        ob.status,
        Status::Tested,
        "runtime trap was reported as a passing sample: {ob:?}"
    );
}

#[test]
fn displaced_lock_holder_does_not_remove_the_new_owner_lock() {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let path =
        std::env::temp_dir().join(format!("lt-verify-audit-lock-{}-{}", std::process::id(), n));
    let _ = fs::remove_dir_all(&path);
    let first = acquire_harness_lock_at(&path, std::time::Duration::from_secs(1)).unwrap();
    let aside = path.with_extension("displaced");
    let _ = fs::remove_dir_all(&aside);
    fs::rename(&path, &aside).unwrap();
    let second = acquire_harness_lock_at(&path, std::time::Duration::from_secs(1)).unwrap();
    drop(first);
    assert!(path.exists(), "old owner removed the new owner's lock");
    drop(second);
    assert!(!path.exists(), "current owner lock must be removed on drop");
    let _ = fs::remove_dir_all(&aside);
}

#[test]
fn json_parser_decodes_surrogate_pairs_and_rejects_unpaired() {
    assert_eq!(
        parse_json("\"\\ud83d\\ude00\"").unwrap(),
        Json::Str("😀".into())
    );
    assert!(parse_json("\"\\ud83d\"").is_err());
    assert!(parse_json("\"\\ude00\"").is_err());
}

#[test]
fn emitted_harness_basenames_never_collide() {
    let dir = temp_file("root.lt", "").parent().unwrap().to_path_buf();
    let sources = [
        (
            "d1/a-b.lt",
            "a :: package {\n  f :: (x: I64) -> I64 ensures out == x { x }\n\n  expose { f }\n}\n",
        ),
        (
            "d2/a_b.lt",
            "b :: package {\n  g :: (x: I64) -> I64 ensures out == x { x }\n\n  expose { g }\n}\n",
        ),
        (
            "d3/a_b_lt_2",
            "c :: package {\n  h :: (x: I64) -> I64 ensures out == x { x }\n\n  expose { h }\n}\n",
        ),
    ];
    let mut files = Vec::new();
    for (rel, src) in sources {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, src).unwrap();
        files.push(path.to_string_lossy().into_owned());
    }
    let out = dir.join("out");
    let opts = CliOptions {
        files,
        emit_tests: true,
        targets: vec!["py".to_string()],
        out_dir: out.to_string_lossy().into_owned(),
        seeds: Some(3),
        ..CliOptions::default()
    };
    let written = lt_verify::emit::emit_tests(&opts).expect("emit tests");
    let unique: std::collections::BTreeSet<std::path::PathBuf> =
        written.iter().map(PathBuf::from).collect();
    assert_eq!(
        unique.len(),
        3,
        "written harness paths collided: {written:?}"
    );
    for path in &unique {
        assert!(path.is_file(), "missing emitted harness {path:?}");
    }
    let _ = fs::remove_dir_all(&dir);
}
