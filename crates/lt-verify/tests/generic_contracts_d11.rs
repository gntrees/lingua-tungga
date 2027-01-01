// D11/A4: generic procedure contracts are explicit `unknown: generic`
// obligations on every verification level and are never tested or guessed.

use lt_verify::emit::emit_tests;
use lt_verify::frontend::{parse_files, parse_program};
use lt_verify::obligation::Status;
use lt_verify::verify::{run_verify, CliOptions, Levels};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "lt-verify-d11-{}-{}-{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lt-verify"))
        .args(args)
        .output()
        .expect("spawn lt-verify")
}

const GENERIC_SRC: &str = r#"gen_contract :: package {
  identity<T> :: api (x: T) -> T
    requires true
    ensures out == x
  { x }

  helper<T> :: (x: T) -> T
    requires true
    ensures out == x
  { x }

  generic_call :: api (x: I64) -> I64
    requires helper(x) == x
    ensures out == x
  { x }

  ok_free :: api (x: I64) -> I64
    requires x >= -100
    ensures out == x
  { x }

  expose { generic_call, identity, ok_free }
}
"#;

#[test]
fn generic_contracts_are_unknown_generic_on_all_levels_and_never_tested() {
    let parsed = parse_program(GENERIC_SRC).expect("generic contracts must parse and type-check");
    assert!(parsed.find_fn("identity").unwrap().generic);
    assert!(parsed.find_fn("helper").unwrap().generic);
    assert!(!parsed.find_fn("generic_call").unwrap().generic);
    assert!(!parsed.find_fn("ok_free").unwrap().generic);
    assert!(parsed.has_generic_contract_context(parsed.find_fn("identity").unwrap()));
    assert!(parsed.has_generic_contract_context(parsed.find_fn("helper").unwrap()));
    // A non-generic procedure whose contract invokes a generic procedure is
    // also conservative `unknown: generic`.
    assert!(parsed.has_generic_contract_context(parsed.find_fn("generic_call").unwrap()));
    assert!(!parsed.has_generic_contract_context(parsed.find_fn("ok_free").unwrap()));

    let dir = temp_dir("levels");
    let path = dir.join("generic.lt");
    fs::write(&path, GENERIC_SRC).unwrap();
    let path_s = path.to_string_lossy().to_string();

    let generic_ids = [
        "gen_contract.identity#requires[0]",
        "gen_contract.identity#ensures[0]",
        "gen_contract.helper#requires[0]",
        "gen_contract.helper#ensures[0]",
        "gen_contract.generic_call#requires[0]",
        "gen_contract.generic_call#ensures[0]",
    ];
    let levels = [
        ("default", Levels::default()),
        (
            "contracts",
            Levels {
                contracts: true,
                model: false,
                smt: false,
            },
        ),
        (
            "model",
            Levels {
                contracts: false,
                model: true,
                smt: false,
            },
        ),
        (
            "smt",
            Levels {
                contracts: false,
                model: false,
                smt: true,
            },
        ),
    ];
    for (name, level) in levels {
        let opts = CliOptions {
            files: vec![path_s.clone()],
            levels: level,
            solver: if level.smt {
                Some("builtin".to_string())
            } else {
                None
            },
            seeds: Some(20),
            ..Default::default()
        };
        let run = run_verify(&opts).unwrap_or_else(|e| panic!("{name}: {e}"));
        let by: BTreeMap<&str, _> = run
            .receipt
            .obligations
            .iter()
            .map(|o| (o.id.as_str(), o))
            .collect();
        for id in generic_ids {
            let ob = by.get(id).unwrap_or_else(|| panic!("{name}: missing {id}"));
            assert_eq!(ob.status, Status::Unknown, "{name} {id}");
            assert_eq!(
                ob.reason.as_deref(),
                Some("unknown: generic"),
                "{name} {id}"
            );
            assert_eq!(
                ob.kind,
                if id.contains("#requires") {
                    "requires"
                } else {
                    "ensures"
                },
                "{name} {id}"
            );
            assert_eq!(ob.file.as_deref(), Some(path_s.as_str()), "{name} {id}");
            assert!(ob.line.unwrap_or(0) > 0, "{name} {id}");
            assert!(ob.targets.is_none(), "{name} {id} must not stage tests");
            assert_ne!(ob.status, Status::Failed, "{name} {id}");
            assert_ne!(ob.status, Status::Tested, "{name} {id}");
            assert_ne!(ob.status, Status::Proven, "{name} {id}");
        }
        let free_req = "gen_contract.ok_free#requires[0]";
        let free_ens = "gen_contract.ok_free#ensures[0]";
        if level.contracts {
            for id in [free_req, free_ens] {
                let ob = by.get(id).unwrap_or_else(|| panic!("{name}: missing {id}"));
                assert_ne!(
                    ob.reason.as_deref(),
                    Some("unknown: generic"),
                    "{name} {id} must stay unaffected"
                );
                assert_eq!(ob.status, Status::Tested, "{name} {id}");
            }
        }
        if level.smt {
            for id in [free_req, free_ens] {
                let ob = by.get(id).unwrap_or_else(|| panic!("{name}: missing {id}"));
                assert_eq!(ob.status, Status::Proven, "{name} {id}");
            }
        }
    }

    // Strict promotes unknown: generic to an error; normal mode warns and
    // exits 0.
    let normal = cli(&["--level", "model", &path_s]);
    assert_eq!(
        normal.status.code(),
        Some(0),
        "normal generic warnings should exit 0: {}",
        String::from_utf8_lossy(&normal.stdout)
    );
    let normal_out = String::from_utf8_lossy(&normal.stdout);
    assert!(normal_out.contains("(unknown: generic)"), "{normal_out}");
    assert!(!normal_out.contains("unknown: unknown:"), "{normal_out}");

    let strict = cli(&["--strict", "--level", "model", &path_s]);
    assert_eq!(
        strict.status.code(),
        Some(1),
        "--strict must promote unknown: generic to exit 1: {}",
        String::from_utf8_lossy(&strict.stdout)
    );
    let strict_out = String::from_utf8_lossy(&strict.stdout);
    assert!(strict_out.contains("unknown: generic"), "{strict_out}");
}

#[test]
fn emit_tests_skips_generic_procedures_cleanly_and_keeps_generic_free_ones() {
    let dir = temp_dir("emit");
    let path = dir.join("generic.lt");
    fs::write(&path, GENERIC_SRC).unwrap();
    let out_dir = dir.join("out");
    let opts = CliOptions {
        files: vec![path.to_string_lossy().to_string()],
        emit_tests: true,
        targets: vec![
            "ts".to_string(),
            "py".to_string(),
            "go".to_string(),
            "c".to_string(),
            "rs".to_string(),
        ],
        out_dir: out_dir.to_string_lossy().to_string(),
        seeds: Some(10),
        ..Default::default()
    };
    let written = emit_tests(&opts).expect("emit-tests must skip generic contracts cleanly");
    assert!(!written.is_empty());
    for file in &written {
        let content = fs::read_to_string(file)
            .unwrap_or_else(|e| panic!("cannot read emitted harness {file}: {e}"));
        for id in [
            "gen_contract.identity#requires[0]",
            "gen_contract.identity#ensures[0]",
            "gen_contract.helper#requires[0]",
            "gen_contract.helper#ensures[0]",
            "gen_contract.generic_call#requires[0]",
            "gen_contract.generic_call#ensures[0]",
        ] {
            assert!(
                !content.contains(id),
                "{file} must not stage generic obligation {id}"
            );
        }
        assert!(
            content.contains("gen_contract.ok_free#requires[0]"),
            "{file} should keep generic-free requires"
        );
        assert!(
            content.contains("gen_contract.ok_free#ensures[0]"),
            "{file} should keep generic-free ensures"
        );
    }
}

#[test]
fn helper_decreases_calling_generic_procedure_is_conservatively_generic() {
    let src = r#"decr_demo :: package {
  gen<T> :: (x: T) -> I64 { 0 }
  helper :: (x: I64) -> I64
    decreases gen(x)
  { x }
  f :: api (x: I64) -> I64
    requires helper(x) == x
    ensures out == x
  { x }

  expose { f }
}
"#;
    let p = parse_program(src).expect("parse decr fixture");
    assert!(p.has_generic_contract_context(p.find_fn("f").unwrap()));
    let obs = lt_verify::solver::Verifier::new(&p, "inline.lt").verify_all_smts();
    let requires = obs
        .iter()
        .find(|o| o.id == "decr_demo.f#requires[0]")
        .unwrap();
    assert_eq!(requires.status, Status::Unknown);
    assert_eq!(requires.reason.as_deref(), Some("unknown: generic"));
}

#[test]
fn imported_helper_owner_context_detects_generic_with_shadowing_package() {
    let dir = temp_dir("xmod-shadow");
    let apkg = dir.join("apkg.lt");
    let app = dir.join("app.lt");
    fs::write(
        &apkg,
        r#"apkg :: package {
  gen<T> :: (x: T) -> I64 { 0 }
  wrap :: (x: I64) -> I64
    requires gen(x) == 0
    ensures out == x
  { x }

  expose { gen, wrap }
}
"#,
    )
    .unwrap();
    fs::write(
        &app,
        r#"app :: package {
  apkg as a :: use

  gen :: (x: I64) -> I64 { 0 }
  f :: api (x: I64) -> I64
    requires a.wrap(x) == x
    ensures out == x
  { x }

  expose { f, gen }
}
"#,
    )
    .unwrap();
    let loaded = parse_files(&[app.to_string_lossy().to_string()]).expect("parse imports");
    let app_pkg = loaded
        .iter()
        .find(|f| f.pkg.name == "app")
        .map(|f| &f.pkg)
        .expect("app package");
    let f = app_pkg.find_fn("f").unwrap();
    assert!(
        app_pkg.has_generic_contract_context(f),
        "imported helper must be walked in owner package, not shadowed by app.gen"
    );
}
