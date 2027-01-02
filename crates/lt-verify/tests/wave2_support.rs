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

  bool_contract :: api () -> Bool
    requires true
    ensures utf8.parse_bool(" true ") == Some(true)
    ensures utf8.parse_bool(" false ") == Some(false)
    ensures "TRUE".parse_bool() == None
    ensures utf8.parse_bool("1") == None
    ensures utf8.parse_bool("") == None
  { true }

  parse_contract :: api () -> Bool
    requires true
    ensures parse_h("42") == Some(42)
    ensures parse_h(" -9223372036854775808 ") == Some(-9223372036854775808)
    ensures parse_h("9223372036854775808") == None
    ensures parse_h("1_0") == None
  { true }

  option_contract :: api (o: Option<I64>) -> Bool
    requires true
    ensures option.ok_or(o, 9).is_ok() == o.is_some()
    ensures option.filter(Some(3), (x) => x > 0) == Some(3)
    ensures option.filter(Some(-1), (x) => x > 0) == None
    ensures option.filter(o, (x) => true) == o
    ensures option.or_else(Some(3), () => Some(9)) == Some(3)
    ensures option.or_else(None, () => Some(9)) == Some(9)
  { true }

  ok3 :: spec () -> Result<I64, I64> { Ok(3) }
  ok7 :: spec () -> Result<I64, I64> { Ok(7) }
  err7 :: spec () -> Result<I64, I64> { Err(7) }
  is_ok3 :: spec (x: Result<I64, I64>) -> Bool {
    match x {
      Ok(v) => v == 3
      Err(_) => false
    }
  }
  is_ok7 :: spec (x: Result<I64, I64>) -> Bool {
    match x {
      Ok(v) => v == 7
      Err(_) => false
    }
  }

  result_contract :: api (r: Result<I64, I64>) -> Bool
    requires true
    ensures is_ok3(result.or_else(ok3(), (e) => err7()))
    ensures is_ok7(result.or_else(err7(), (e) => ok7()))
    ensures result.unwrap_or_else(ok3(), (e) => e) == 3
    ensures result.unwrap_or_else(err7(), (e) => e) == 7
    ensures result.or_else(r, (e) => err7()).is_err() == r.is_err()
  { true }

  set_contract :: api (a: Set<I64>, b: Set<I64>) -> Bool
    requires true
    ensures set.is_subset(a, a)
    ensures set.is_superset(a, a)
    ensures set.is_subset(set.intersect(a, b), a)
    ensures set.symmetric_difference(a, a).len() == 0
    ensures a.is_subset(b) == set.is_subset(a, b)
  { true }

  int_contract :: api (x: I64) -> Bool
    requires true
    ensures int.abs(-5) == Ok(5)
    ensures int.abs(x).is_ok() == (x != -9223372036854775808)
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
        for contract in [
            "bool_contract",
            "parse_contract",
            "option_contract",
            "result_contract",
            "set_contract",
            "int_contract",
        ] {
            let id = format!("wave2_verify.{contract}#ensures[0]");
            assert!(
                spec.supported_ids.contains(&id),
                "{target} should support {contract}: skipped {:?}",
                spec.skipped_ids
            );
        }
    }
}

#[test]
fn host_only_values_work_in_shared_interpreter_and_stay_skipped_by_harnesses() {
    let src = r#"wave2_host_verify :: package {
  bytes, hex, base64, utf8, decimal, json, result :: use "std"

  pd :: spec (s: Utf8) -> Option<Decimal<2>> { utf8.parse_decimal(s) }
  round_half_even :: spec (d: Decimal<1>) -> Result<Decimal<0>, NumError> {
    decimal.round(d, decimal.Rounding.HalfEven)
  }
  from_i64_h :: spec (x: I64) -> Result<Decimal<2>, NumError> {
    decimal.from_I64(x)
  }
  json_to_dec :: spec (s: Utf8) -> Option<Decimal<2>> {
    match json.number(s) {
      Some(n) => n.to_decimal()
      None => None
    }
  }

  bytes_contract :: api (b: Bytes) -> Bool
    requires true
    ensures hex.decode(hex.encode(b)) == Some(b)
    ensures base64.decode(base64.encode(b)) == Some(b)
    ensures hex.encode(bytes.from_utf8("hi")) == "6869"
    ensures base64.encode(bytes.from_utf8("hi")) == "aGk="
    ensures hex.decode("zz") == None
    ensures base64.decode("aGk") == None
    ensures b.len() == bytes.len(b)
    ensures b.slice(0, b.len()) == b
    ensures bytes.to_utf8(bytes.from_utf8("ok")) == Some("ok")
    ensures utf8.utf16_len("😀") == 2
  { true }

  decimal_contract :: api (d: Decimal<2>) -> Bool
    requires true
    ensures decimal.add(d, d).is_ok()
    ensures decimal.add(1.50, 2.50) == Ok(4.00)
    ensures decimal.sub(5.00, 1.25) == Ok(3.75)
    ensures decimal.rem(-7.00, 2.00) == Ok(-1.00)
    ensures round_half_even(2.5) == Ok(2.0)
    ensures round_half_even(3.5) == Ok(4.0)
    ensures from_i64_h(-5) == Ok(-5.00)
  { true }

  parse_contract :: api (s: Utf8) -> Bool
    requires true
    ensures pd("1.50") == Some(1.50)
    ensures pd("1.555") == None
    ensures pd(" 1.50") == None
    ensures json_to_dec("1.50") == Some(1.50)
    ensures json_to_dec("1.555") == None
  { true }

  json_contract :: api () -> Bool
    requires true
    ensures json.number("+1.5") == None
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
    let hex = module_helper("hex", "encode").unwrap();
    assert_eq!(hex.method, "encode");
    let b64 = module_helper("base64", "decode").unwrap();
    assert_eq!(b64.method, "decode");
}
