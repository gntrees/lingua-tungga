use lt_verify::frontend::{parse_files, parse_program, parse_program_lenient};
use lt_verify::json::Json;
use lt_verify::obligation::{reason, Ce, Obligation, Status};
use lt_verify::solver::Verifier;
use lt_verify::verify::{format_human, run_verify, CliOptions, Levels, Receipt};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_file(tag: &str, name: &str, content: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "lt-verify-slice-p-{}-{}-{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    fs::write(&p, content).unwrap();
    p
}

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lt-verify"))
        .args(args)
        .output()
        .expect("spawn lt-verify")
}

fn smt_obs(src: &str) -> BTreeMap<String, Obligation> {
    let pkg = parse_program_lenient(src).expect("lenient parse");
    let verifier = Verifier::new(&pkg, "inline.lt");
    verifier
        .verify_all_smts()
        .into_iter()
        .map(|o| (o.id.clone(), o))
        .collect()
}

fn constructs_for<'a>(obs: &'a [Obligation], proc: &str) -> Vec<&'a Obligation> {
    obs.iter()
        .filter(|o| o.procedure == proc && o.kind == "constructs")
        .collect()
}

#[test]
fn tier4_symbolic_check_narrowing_match_and_condition_patterns() {
    let src = r#"narrow_demo :: package {
  Month :: refine U8 where self >= 1 && self <= 12

  use_match :: api (n: U8) -> U8
    ensures out >= 1
  {
    match check_month(n) {
      Some(m) => m
      None => 1
    }
  }

  use_is_some :: api (n: U8) -> Month
  {
    if check_month(n).is_some() {
      n
    } else {
      1
    }
  }

  use_ne_none :: api (n: U8) -> Month
  {
    if check_month(n) != None {
      n
    } else {
      1
    }
  }

  narrowed_value_fails_when_unproven :: api (n: U8) -> U8
    ensures out >= 2
  {
    match check_month(n) {
      Some(m) => m
      None => 2
    }
  }

  expose { Month, narrowed_value_fails_when_unproven, use_is_some, use_match, use_ne_none }
}"#;
    let by = smt_obs(src);
    for id in [
        "narrow_demo.use_match#ensures[0]",
        "narrow_demo.use_is_some#refine[ret]",
        "narrow_demo.use_ne_none#refine[ret]",
    ] {
        let ob = by.get(id).unwrap_or_else(|| panic!("missing {id}"));
        assert_eq!(ob.status, Status::Proven, "{id}: {:?}", ob.reason);
    }
    let bad = by
        .get("narrow_demo.narrowed_value_fails_when_unproven#ensures[0]")
        .expect("failure obligation");
    assert_eq!(bad.status, Status::Failed);
    match &bad.counterexample {
        Ce::Value(Json::Obj(fields)) => {
            let n = fields
                .iter()
                .find(|(k, _)| k == "n")
                .and_then(|(_, v)| match v {
                    Json::Str(s) => Some(s.as_str()),
                    _ => None,
                })
                .expect("n counterexample");
            assert_eq!(n, "1");
        }
        other => panic!("expected counterexample object, got {other:?}"),
    }
}

#[test]
fn tier4_construction_obligations_cover_let_assign_call_field_enum_and_return() {
    let src = r#"construct_demo :: package {
  Month :: refine U8 where self >= 1 && self <= 12
  Range :: api struct {
    lo: I64
    hi: I64
  } invariant lo <= hi
  Holder :: struct {
    m: Month
  }
  Wrap :: enum {
    Box(Month)
  }
  Color :: api enum {
    Red
    Blue
  } invariant self == Color.Red
  consume_month :: (m: Month) -> U8
    ensures out == m
  { m }
  mk_bad :: (n: U8) -> Month
    ensures true
  { n }

  let_ok :: api (n: U8) -> U8
    requires n >= 1 && n <= 12
    ensures out == n
  {
    m: Month := n
    m
  }
  let_bad :: api (n: U8) -> U8
    ensures true
  {
    m: Month := n
    m
  }
  assign_bad :: api (n: U8) -> U8
    ensures true
  {
    m: Month := 1
    m = n
    m
  }
  call_arg_bad :: api (n: U8) -> U8
    ensures true
  { consume_month(n) }
  call_return_bad :: api (n: U8) -> Month
    ensures true
  { mk_bad(n) }
  range_ctor_bad :: api (lo: I64, hi: I64) -> Range
    ensures true
  { Range(lo: lo, hi: hi) }
  field_ctor_bad :: api (n: U8) -> Holder
    ensures true
  { Holder(m: n) }
  field_ctor_ok :: api (n: U8) -> Holder
    requires n >= 1 && n <= 12
    ensures true
  { Holder(m: n) }
  enum_payload_bad :: api (n: U8) -> Wrap
    ensures true
  { Wrap.Box(n) }
  return_range_bad :: api (lo: I64, hi: I64) -> Range
    ensures true
  {
    return Range(lo: lo, hi: hi)
  }
  enum_ctor_bad :: api () -> Color
    ensures true
  { Color.Blue }
  range_from_check :: api (lo: I64, hi: I64) -> Range
    requires lo <= hi
  {
    match check_range(lo, hi) {
      Some(r) => r
      None => Range(lo: 0, hi: 0)
    }
  }

  expose { Color, Month, Range, assign_bad, call_arg_bad, call_return_bad, enum_ctor_bad, enum_payload_bad, field_ctor_bad, field_ctor_ok, let_bad, let_ok, range_ctor_bad, range_from_check, return_range_bad }
}"#;
    let pkg = parse_program_lenient(src).expect("lenient parse");
    let verifier = Verifier::new(&pkg, "inline.lt");
    let obs = verifier.verify_all_smts();

    // let construction: proven when requires discharges predicate, failed with
    // counterexample otherwise.
    let let_ok = constructs_for(&obs, "construct_demo.let_ok");
    assert!(
        let_ok.iter().any(|o| o.status == Status::Proven),
        "{let_ok:#?}"
    );
    let let_bad = constructs_for(&obs, "construct_demo.let_bad");
    assert!(
        let_bad.iter().any(|o| o.status == Status::Failed),
        "{let_bad:#?}"
    );
    assert!(let_bad
        .iter()
        .all(|o| matches!(o.counterexample, Ce::Value(_))));

    let assign_bad = constructs_for(&obs, "construct_demo.assign_bad");
    assert!(
        assign_bad.iter().any(|o| o.status == Status::Failed),
        "{assign_bad:#?}"
    );
    let call_arg_bad = constructs_for(&obs, "construct_demo.call_arg_bad");
    assert!(
        call_arg_bad.iter().any(|o| o.status == Status::Failed),
        "{call_arg_bad:#?}"
    );
    let call_return_bad = constructs_for(&obs, "construct_demo.call_return_bad");
    assert!(
        call_return_bad.iter().any(|o| o.status == Status::Failed),
        "{call_return_bad:#?}"
    );
    let range_ctor_bad = constructs_for(&obs, "construct_demo.range_ctor_bad");
    assert!(
        range_ctor_bad.iter().any(|o| o.status == Status::Failed),
        "{range_ctor_bad:#?}"
    );
    let field_ctor_bad = constructs_for(&obs, "construct_demo.field_ctor_bad");
    assert!(
        field_ctor_bad.iter().any(|o| o.status == Status::Failed),
        "{field_ctor_bad:#?}"
    );
    let field_ctor_ok = constructs_for(&obs, "construct_demo.field_ctor_ok");
    assert!(
        field_ctor_ok.iter().any(|o| o.status == Status::Proven),
        "{field_ctor_ok:#?}"
    );
    let enum_payload_bad = constructs_for(&obs, "construct_demo.enum_payload_bad");
    assert!(
        enum_payload_bad.iter().any(|o| o.status == Status::Failed),
        "{enum_payload_bad:#?}"
    );
    let return_range_bad = constructs_for(&obs, "construct_demo.return_range_bad");
    assert!(
        return_range_bad.iter().any(|o| o.status == Status::Failed),
        "{return_range_bad:#?}"
    );
    let enum_ctor_bad = constructs_for(&obs, "construct_demo.enum_ctor_bad");
    assert!(
        enum_ctor_bad.iter().any(|o| o.status == Status::Failed),
        "{enum_ctor_bad:#?}"
    );
    let range_from_check = constructs_for(&obs, "construct_demo.range_from_check");
    assert!(
        !range_from_check.is_empty() && range_from_check.iter().all(|o| o.status == Status::Proven),
        "{range_from_check:#?}"
    );
}

#[test]
fn a9_reason_contract_scoping_and_rendering() {
    assert_eq!(
        reason::allowed_status("unsupported-predicate"),
        Some(Status::Failed)
    );
    assert_eq!(
        reason::allowed_status("unsupported-generic"),
        Some(Status::Failed)
    );
    assert_eq!(
        reason::allowed_status("refined_param_rejected"),
        Some(Status::Failed)
    );
    assert_eq!(
        reason::allowed_status("unknown: unsupported-construct"),
        Some(Status::Unknown)
    );
    assert_eq!(
        reason::allowed_status("runner-error"),
        Some(Status::Unknown)
    );
    assert_eq!(
        reason::allowed_status("runner-unavailable"),
        Some(Status::Unknown)
    );

    assert_eq!(
        reason::normalize("unknown: unknown: unsupported-construct"),
        "unknown: unsupported-construct"
    );
    assert_eq!(
        reason::normalize("unsupported-construct"),
        "unsupported-construct"
    );

    let mut ob = Obligation::base(
        "demo.f#ensures[0]",
        "demo.f",
        "ensures",
        Some("demo.lt"),
        Some(4),
        Status::Unknown,
    );
    ob.reason = Some("unknown: unknown: runner-unavailable".to_string());
    let json = ob.to_json();
    match &json {
        Json::Obj(fields) => {
            let r = fields
                .iter()
                .find(|(k, _)| k == "reason")
                .map(|(_, v)| v.clone())
                .expect("reason field");
            assert_eq!(r.to_string(), "\"unknown: runner-unavailable\"");
        }
        _ => panic!("expected object"),
    }

    let receipt = Receipt {
        version: 1,
        sources: Vec::new(),
        target_semantics: "lt-core-v5-spike".to_string(),
        targets: Vec::new(),
        solver: None,
        model_checker: None,
        witness_input: BTreeMap::new(),
        obligations: vec![ob],
    };
    let human = format_human(&receipt);
    assert!(!human.contains("unknown: unknown:"), "{human}");
    assert!(human.contains("(unknown: runner-unavailable)"), "{human}");
}

#[test]
fn a9_public_predicate_and_generic_reasons_are_failed_error_level() {
    let src = r#"reason_demo :: package {
  Bad :: api refine U8 where if self > 0 { self <= 12 } else { false }
  Gen<T> :: api refine U8 where self >= 1 && self <= 12
  Box<T> :: api struct {
    value: T
  } invariant true
  Color :: api enum {
    Red
  } invariant if self == Color.Red { true } else { false }

  expose { Bad, Box, Color, Gen }
}"#;
    let by = smt_obs(src);
    for (id, code) in [
        ("reason_demo.Bad#refine", "unsupported-predicate"),
        ("reason_demo.Gen#refine", "unsupported-generic"),
        ("reason_demo.Box#invariant", "unsupported-generic"),
        ("reason_demo.Color#invariant", "unsupported-predicate"),
    ] {
        let ob = by.get(id).unwrap_or_else(|| panic!("missing {id}"));
        assert_eq!(ob.status, Status::Failed, "{id}");
        assert_eq!(ob.reason.as_deref(), Some(code), "{id}");
    }

    // CLI renders these as failed receipt obligations with exit 1, and
    // --allow-unproven downgrades them to warnings (exit 0).
    let path = temp_file("reasons", "reasons.lt", src);
    let path_s = path.to_string_lossy().to_string();
    let json = cli(&["--json", "--level", "smt", "--solver", "builtin", &path_s]);
    assert_eq!(json.status.code(), Some(1));
    let text = String::from_utf8_lossy(&json.stdout);
    assert!(text.contains("\"unsupported-predicate\""), "{text}");
    assert!(text.contains("\"unsupported-generic\""), "{text}");
    let allow = cli(&[
        "--allow-unproven",
        "--level",
        "smt",
        "--solver",
        "builtin",
        &path_s,
    ]);
    assert_eq!(allow.status.code(), Some(0));
    let human = cli(&["--level", "smt", "--solver", "builtin", &path_s]);
    assert_eq!(human.status.code(), Some(1));
    let out = String::from_utf8_lossy(&human.stdout);
    assert!(!out.contains("unknown: unknown:"), "{out}");
    assert!(out.contains("(unsupported-predicate)"), "{out}");
}

#[test]
fn a9_unknown_reason_strict_and_allow_exit_codes_and_human_output() {
    let src = r#"unknown_reason_cli :: package {
  bits :: api (x: I64) -> I64
    ensures out == (x << 1)
  { x }

  expose { bits }
}"#;
    let path = temp_file("unknown-reason", "unknown.lt", src);
    let path_s = path.to_string_lossy().to_string();
    let normal = cli(&["--json", "--level", "smt", "--solver", "builtin", &path_s]);
    assert_eq!(normal.status.code(), Some(0));
    let text = String::from_utf8_lossy(&normal.stdout);
    assert!(text.contains("\"status\": \"unknown\""), "{text}");
    assert!(text.contains("unsupported-construct"), "{text}");
    let strict = cli(&["--strict", "--level", "smt", "--solver", "builtin", &path_s]);
    assert_eq!(strict.status.code(), Some(1));
    let allow = cli(&[
        "--allow-unproven",
        "--level",
        "smt",
        "--solver",
        "builtin",
        &path_s,
    ]);
    assert_eq!(allow.status.code(), Some(0));
    let human = cli(&["--level", "smt", "--solver", "builtin", &path_s]);
    assert_eq!(human.status.code(), Some(0));
    let out = String::from_utf8_lossy(&human.stdout);
    assert!(!out.contains("unknown: unknown:"), "{out}");
    assert!(out.contains("unsupported-construct"), "{out}");
}

#[test]
fn run_verify_receipt_keeps_old_valid_contracts_green() {
    let src = r#"ok_demo :: package {
  clamp :: api (x: I64, lo: I64, hi: I64) -> I64
    requires lo <= hi
    ensures out >= lo && out <= hi
  {
    if x < lo { lo } else if x > hi { hi } else { x }
  }

  expose { clamp }
}"#;
    let path = temp_file("ok", "ok.lt", src);
    let opts = CliOptions {
        files: vec![path.to_string_lossy().to_string()],
        levels: Levels {
            contracts: false,
            model: false,
            smt: true,
        },
        solver: Some("builtin".to_string()),
        ..Default::default()
    };
    let run = run_verify(&opts).expect("run verify");
    assert!(run
        .receipt
        .obligations
        .iter()
        .any(|o| o.status == Status::Proven));
}

#[test]
fn a9_public_predicate_failures_emit_on_all_levels_and_strict_parse_rejects() {
    let src = r#"reason_all :: package {
  Bad :: api refine U8 where if self > 0 { self <= 12 } else { false }
  Gen<T> :: api refine U8 where self >= 1 && self <= 12
  Box<T> :: api struct {
    value: T
  } invariant true
  Color :: api enum {
    Red
  } invariant if self == Color.Red { true } else { false }

  expose { Bad, Box, Color, Gen }
}"#;
    let err = parse_program(src).expect_err("strict parse must reject public bad predicates");
    assert!(err.contains("unsupported-predicate"), "{err}");
    assert!(err.contains("unsupported-generic"), "{err}");
    assert!(parse_program_lenient(src).is_ok());

    let path = temp_file("all-levels", "all_levels.lt", src);
    let path_s = path.to_string_lossy().to_string();
    assert!(
        parse_files(std::slice::from_ref(&path_s)).is_err(),
        "strict parse_files rejects predicate support diagnostics"
    );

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
            ..Default::default()
        };
        let run = run_verify(&opts).unwrap_or_else(|e| panic!("{name}: {e}"));
        let by = |id: &str| {
            run.receipt
                .obligations
                .iter()
                .find(|o| o.id == id)
                .unwrap_or_else(|| panic!("{name}: missing {id}"))
        };
        for (id, code) in [
            ("reason_all.Bad#refine", "unsupported-predicate"),
            ("reason_all.Gen#refine", "unsupported-generic"),
            ("reason_all.Box#invariant", "unsupported-generic"),
            ("reason_all.Color#invariant", "unsupported-predicate"),
        ] {
            let ob = by(id);
            assert_eq!(ob.status, Status::Failed, "{name} {id}");
            assert_eq!(ob.reason.as_deref(), Some(code), "{name} {id}");
        }
        assert!(run.errors >= 4, "{name}: expected error-level obligations");
    }

    let default_cli = cli(&[&path_s]);
    assert_eq!(default_cli.status.code(), Some(1));
    let default_out = String::from_utf8_lossy(&default_cli.stdout);
    assert!(
        default_out.contains("(unsupported-predicate)"),
        "{default_out}"
    );
    assert!(
        default_out.contains("(unsupported-generic)"),
        "{default_out}"
    );

    let contracts_cli = cli(&["--level", "contracts", "--json", &path_s]);
    assert_eq!(contracts_cli.status.code(), Some(1));
    let contracts_out = String::from_utf8_lossy(&contracts_cli.stdout);
    assert!(
        contracts_out.contains("\"unsupported-predicate\""),
        "{contracts_out}"
    );
    assert!(
        contracts_out.contains("\"unsupported-generic\""),
        "{contracts_out}"
    );
}

#[test]
fn a9_imported_public_bad_predicate_obligation_and_function_reason_mapping() {
    let base_src = r#"base :: package {
  Bad :: api refine U8 where if self > 0 { self <= 12 } else { false }
  Gen<T> :: api refine U8 where self >= 1 && self <= 12

  expose { Bad, Gen }
}"#;
    let base_path = temp_file("imported-bad", "base.lt", base_src);
    let app_path = base_path.parent().unwrap().join("app.lt");
    fs::write(
        &app_path,
        r#"app :: package {
  base as b :: use

  take :: (m: b.Bad) -> U8
    ensures true
  { 1 }

  mk :: api (n: U8) -> b.Bad
    ensures true
  { n }

  expose { mk }
}
"#,
    )
    .unwrap();
    let app_s = app_path.to_string_lossy().to_string();

    // Default level: imported public declarations are error-level failed
    // obligations.
    let run = run_verify(&CliOptions {
        files: vec![app_s.clone()],
        ..Default::default()
    })
    .expect("verify imported default");
    let by = |id: &str| {
        run.receipt
            .obligations
            .iter()
            .find(|o| o.id == id)
            .unwrap_or_else(|| panic!("missing {id}"))
    };
    let bad = by("base.Bad#refine");
    assert_eq!(bad.status, Status::Failed);
    assert_eq!(bad.reason.as_deref(), Some("unsupported-predicate"));
    assert_eq!(
        bad.file.as_deref(),
        Some(base_path.to_string_lossy().as_ref())
    );
    let gen = by("base.Gen#refine");
    assert_eq!(gen.status, Status::Failed);
    assert_eq!(gen.reason.as_deref(), Some("unsupported-generic"));
    assert!(
        run.errors >= 2,
        "imported declaration errors must be error-level"
    );

    let contracts_cli = cli(&["--level", "contracts", "--json", &app_s]);
    assert_eq!(contracts_cli.status.code(), Some(1));
    let contracts_out = String::from_utf8_lossy(&contracts_cli.stdout);
    assert!(contracts_out.contains("base.Bad#refine"), "{contracts_out}");
    assert!(
        contracts_out.contains("\"unsupported-predicate\""),
        "{contracts_out}"
    );

    // SMT level: function obligations evaluating the imported predicate map
    // the internal unsupported_spec_expr path to unsupported-predicate.
    let smt = run_verify(&CliOptions {
        files: vec![app_s],
        levels: Levels {
            contracts: false,
            model: false,
            smt: true,
        },
        solver: Some("builtin".to_string()),
        ..Default::default()
    })
    .expect("verify imported smt");
    for ob in &smt.receipt.obligations {
        if let Some(reason) = ob.reason.as_deref() {
            assert!(
                !reason.contains("unsupported_spec_expr"),
                "internal reason leaked on {}: {reason}",
                ob.id
            );
        }
    }
    let take = smt
        .receipt
        .obligations
        .iter()
        .find(|o| o.id == "app.take#ensures[0]")
        .expect("imported take obligation");
    assert_eq!(take.status, Status::Failed);
    assert_eq!(
        take.reason.as_deref(),
        Some("unknown: unsupported-predicate")
    );
    let mk_refine = smt
        .receipt
        .obligations
        .iter()
        .find(|o| o.id == "app.mk#refine[ret]")
        .expect("imported refine return obligation");
    assert_eq!(mk_refine.status, Status::Failed);
    assert_eq!(
        mk_refine.reason.as_deref(),
        Some("unknown: unsupported-predicate")
    );
}

#[test]
fn a9_generic_unsupported_spec_expr_normalizes_to_unsupported_construct() {
    let src = r#"s2_demo :: package {
  pick :: api (x: I64) -> I64
    ensures true
  {
    y := if x > 0 { 1 } else { 0 }
    y
  }

  expose { pick }
}"#;
    let pkg = parse_program(src).expect("strict s2 package");
    let obs: BTreeMap<String, Obligation> = Verifier::new(&pkg, "inline.lt")
        .verify_all_smts()
        .into_iter()
        .map(|o| (o.id.clone(), o))
        .collect();
    let ob = obs.get("s2_demo.pick#ensures[0]").expect("pick ensures");
    assert_eq!(ob.status, Status::Unknown);
    assert_eq!(ob.reason.as_deref(), Some("unknown: unsupported-construct"));
    assert_eq!(
        reason::normalize_solver_reason("unknown: unsupported_spec_expr"),
        "unknown: unsupported-construct"
    );
    assert_eq!(
        reason::normalize_solver_reason("unsupported_spec_expr"),
        "unsupported-construct"
    );
}
