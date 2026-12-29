use lt_verify::frontend::parse_program_lenient;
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
  export Month :: refine U8 where self >= 1 && self <= 12

  export api use_match :: (n: U8) -> U8
    ensures out >= 1
  {
    match check_month(n) {
      Some(m) => m
      None => 1
    }
  }

  export api use_is_some :: (n: U8) -> Month
  {
    if check_month(n).is_some() {
      n
    } else {
      1
    }
  }

  export api use_ne_none :: (n: U8) -> Month
  {
    if check_month(n) != None {
      n
    } else {
      1
    }
  }

  export api narrowed_value_fails_when_unproven :: (n: U8) -> U8
    ensures out >= 2
  {
    match check_month(n) {
      Some(m) => m
      None => 2
    }
  }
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
  export Month :: refine U8 where self >= 1 && self <= 12
  export api Range :: struct {
    lo: I64
    hi: I64
  } invariant lo <= hi
  Holder :: struct {
    m: Month
  }
  Wrap :: enum {
    Box(Month)
  }
  export api Color :: enum {
    Red
    Blue
  } invariant self == Color.Red
  consume_month :: (m: Month) -> U8
    ensures out == m
  { m }
  mk_bad :: (n: U8) -> Month
    ensures true
  { n }

  export api let_ok :: (n: U8) -> U8
    requires n >= 1 && n <= 12
    ensures out == n
  {
    m: Month := n
    m
  }
  export api let_bad :: (n: U8) -> U8
    ensures true
  {
    m: Month := n
    m
  }
  export api assign_bad :: (n: U8) -> U8
    ensures true
  {
    m: Month := 1
    m = n
    m
  }
  export api call_arg_bad :: (n: U8) -> U8
    ensures true
  { consume_month(n) }
  export api call_return_bad :: (n: U8) -> Month
    ensures true
  { mk_bad(n) }
  export api range_ctor_bad :: (lo: I64, hi: I64) -> Range
    ensures true
  { Range(lo: lo, hi: hi) }
  export api field_ctor_bad :: (n: U8) -> Holder
    ensures true
  { Holder(m: n) }
  export api field_ctor_ok :: (n: U8) -> Holder
    requires n >= 1 && n <= 12
    ensures true
  { Holder(m: n) }
  export api enum_payload_bad :: (n: U8) -> Wrap
    ensures true
  { Wrap.Box(n) }
  export api return_range_bad :: (lo: I64, hi: I64) -> Range
    ensures true
  {
    return Range(lo: lo, hi: hi)
  }
  export api enum_ctor_bad :: () -> Color
    ensures true
  { Color.Blue }
  export api range_from_check :: (lo: I64, hi: I64) -> Range
    requires lo <= hi
  {
    match check_range(lo, hi) {
      Some(r) => r
      None => Range(lo: 0, hi: 0)
    }
  }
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
  export api Bad :: refine U8 where if self > 0 { self <= 12 } else { false }
  export api Gen<T> :: refine U8 where self >= 1 && self <= 12
  export api Box<T> :: struct {
    value: T
  } invariant true
  export api Color :: enum {
    Red
  } invariant if self == Color.Red { true } else { false }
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
  export api bits :: (x: I64) -> I64
    ensures out == (x << 1)
  { x }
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
  export api clamp :: (x: I64, lo: I64, hi: I64) -> I64
    requires lo <= hi
    ensures out >= lo && out <= hi
  {
    if x < lo { lo } else if x > hi { hi } else { x }
  }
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
