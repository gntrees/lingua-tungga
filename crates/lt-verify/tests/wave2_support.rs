use lt_verify::frontend::parse_program;
use lt_verify::obligation::Status;
use lt_verify::property::{tier1_options, verify_contracts};
use lt_verify::runtime::Runtime;
use lt_verify::support::{module_helper, resolve_std_helper};

fn check_tested(src: &str, file: &str) {
    let pkg = parse_program(src).expect("strict wave2 verifier fixture");
    let mut rt = Runtime::new(&pkg);
    let opts = tier1_options(Some(20), false, "ts");
    let outcome = verify_contracts(&pkg, &mut rt, file, &opts);
    assert!(!outcome.obligations.is_empty());
    for ob in &outcome.obligations {
        assert_ne!(
            ob.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "{}: {:?}",
            ob.id,
            ob.status
        );
        assert_ne!(ob.status, Status::Failed, "{}: {:?}", ob.id, ob.reason);
        assert_eq!(ob.status, Status::Tested, "{}: {:?}", ob.id, ob.reason);
    }
}

#[test]
fn wave2_portable_helpers_are_supported_in_shared_interpreter_and_harnesses() {
    let src = r#"wave2_verify :: package {
  set { Set }, utf8, option, result, int :: use "std"

  parse_h :: spec (s: Utf8) -> Option<I64> { utf8.parse(s) }

  bool_contract :: api (s: Utf8) -> Bool
    requires true
    ensures utf8.parse_bool(s) == utf8.parse_bool(s)
    ensures s.parse_bool() == utf8.parse_bool(s)
  { true }

  parse_contract :: api (s: Utf8) -> Bool
    requires true
    ensures parse_h(s) == parse_h(s)
  { true }

  option_contract :: api (o: Option<I64>) -> Bool
    requires true
    ensures option.ok_or(o, 9).is_ok() == o.is_some()
    ensures option.filter(o, (x) => x > 0).is_some() == option.filter(o, (x) => x > 0).is_some()
    ensures option.or_else(o, () => None).is_some() == o.is_some()
  { true }

  result_contract :: api (r: Result<I64, I64>) -> Bool
    requires true
    ensures result.or_else(r, (e) => Err(e)).is_err() == r.is_err()
    ensures result.unwrap_or_else(r, (e) => e) == result.unwrap_or_else(r, (e) => e)
  { true }

  set_contract :: api (a: Set<I64>, b: Set<I64>) -> Bool
    requires true
    ensures set.is_subset(a, b) == set.is_subset(a, b)
    ensures set.is_superset(a, b) == set.is_superset(a, b)
    ensures set.symmetric_difference(a, b).len() == set.symmetric_difference(a, b).len()
    ensures a.is_subset(b) == set.is_subset(a, b)
  { true }

  int_contract :: api (x: I64) -> Bool
    requires true
    ensures int.abs(x) == int.abs(x)
  { true }
}"#;
    check_tested(src, "wave2_verify.lt");
    let pkg = parse_program(src).expect("strict wave2 verifier fixture");
    let ir = pkg.ir_program.as_ref().expect("compiler IR attached");
    let helper = resolve_std_helper(&pkg, &["utf8".to_string(), "parse_bool".to_string()])
        .expect("utf8.parse_bool resolved");
    assert!(!helper.host_only);
    let hex = module_helper("hex", "encode").expect("hex.encode in catalog");
    assert!(hex.host_only);
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec =
            lt_verify::harness::build_harness_spec(target, &pkg, "wave2_verify.lt", ir, 10, 1);
        assert!(
            spec.supported_ids
                .iter()
                .any(|id| id.contains("wave2_verify.bool_contract")),
            "{target} should support parse_bool contracts: skipped {:?}",
            spec.skipped_ids
        );
        assert!(
            spec.supported_ids
                .iter()
                .any(|id| id.contains("wave2_verify.option_contract")),
            "{target} should support option combinators: skipped {:?}",
            spec.skipped_ids
        );
        assert!(
            spec.supported_ids
                .iter()
                .any(|id| id.contains("wave2_verify.result_contract")),
            "{target} should support result combinators: skipped {:?}",
            spec.skipped_ids
        );
        assert!(
            spec.supported_ids
                .iter()
                .any(|id| id.contains("wave2_verify.set_contract")),
            "{target} should support set helpers: skipped {:?}",
            spec.skipped_ids
        );
    }
}

#[test]
fn host_only_values_work_in_shared_interpreter_and_stay_skipped_by_harnesses() {
    let src = r#"wave2_host_verify :: package {
  bytes, hex, base64, utf8, decimal, json, result :: use "std"

  pd :: spec (s: Utf8) -> Option<Decimal<2>> { utf8.parse_decimal(s) }

  bytes_contract :: api (b: Bytes) -> Bool
    requires true
    ensures hex.decode(hex.encode(b)) == Some(b)
    ensures base64.decode(base64.encode(b)) == Some(b)
    ensures b.len() == bytes.len(b)
    ensures b.slice(0, b.len()) == b
    ensures bytes.to_utf8(bytes.from_utf8("ok")) == Some("ok")
  { true }

  decimal_contract :: api (d: Decimal<2>) -> Bool
    requires true
    ensures d == d
    ensures decimal.add(d, d).is_ok()
  { true }

  parse_contract :: api (s: Utf8) -> Bool
    requires true
    ensures pd(s) == pd(s)
  { true }

  json_contract :: api (s: Utf8) -> Bool
    requires true
    ensures json.number(s) == json.number(s)
    ensures match json.parse("1") {
      Ok(v) => json.stringify(v) == "1"
      Err(_) => false
    }
    ensures match json.parse("true") {
      Ok(v) => json.stringify(v) == "true"
      Err(_) => false
    }
  { true }
}"#;
    check_tested(src, "wave2_host_verify.lt");
    let pkg = parse_program(src).expect("strict wave2 host fixture");
    let ir = pkg.ir_program.as_ref().expect("compiler IR attached");
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec =
            lt_verify::harness::build_harness_spec(target, &pkg, "wave2_host_verify.lt", ir, 10, 1);
        for name in [
            "bytes_contract",
            "decimal_contract",
            "parse_contract",
            "json_contract",
        ] {
            let id = format!("wave2_host_verify.{}#ensures[0]", name);
            assert!(
                spec.skipped_ids.contains(&id),
                "{target} must report host-only {name} as unsupported in the generated harness; supported={:?} skipped={:?}",
                spec.supported_ids,
                spec.skipped_ids
            );
            assert!(!spec.supported_ids.contains(&id));
        }
    }
    for (pkg_name, item) in [
        ("hex", "encode"),
        ("base64", "decode"),
        ("bytes", "len"),
        ("decimal", "add"),
        ("json", "parse"),
        ("utf8", "parse_decimal"),
    ] {
        let helper = module_helper(pkg_name, item)
            .unwrap_or_else(|| panic!("missing catalog entry {pkg_name}.{item}"));
        assert!(helper.host_only, "{pkg_name}.{item} should be host-only");
    }
}
