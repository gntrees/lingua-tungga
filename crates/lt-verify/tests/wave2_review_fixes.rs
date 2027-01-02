use lt_verify::frontend::{parse_program, parse_program_lenient};
use lt_verify::int::{IntType, IntValue, NumError};
use lt_verify::obligation::Status;
use lt_verify::property::{tier1_options, verify_contracts};
use lt_verify::runtime::{
    canonical, err, fixed, int, new_ctx, none, num_error, ok, some, Runtime, Val,
};
use lt_verify::verify::{run_verify, CliOptions, Levels};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_file(tag: &str, name: &str, source: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "lt-verify-wave2-review-{}-{}-{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, source).unwrap();
    path
}

fn call_spec(src: &str, name: &str, args: Vec<Val>) -> Val {
    let pkg = parse_program(src).expect("strict wave2 review fixture");
    let mut rt = Runtime::new(&pkg);
    let mut ctx = new_ctx(200_000);
    rt.call_fn(name, args, &mut ctx)
        .unwrap_or_else(|e| panic!("{name} failed: {e}"))
}

fn dec(coef: i128, scale: u8, width: lt_hir::DecimalWidth) -> Val {
    Val::Decimal { coef, scale, width }
}

const DECIMAL_PARSE_SRC: &str = r#"wave2_dec_parse :: package {
  decimal, json { JsonNumber }, utf8 :: use "std"

  round_half_even :: spec (d: Decimal<1>) -> Result<Decimal<0>, NumError> {
    decimal.round(d, decimal.Rounding.HalfEven)
  }
  round_half_up :: spec (d: Decimal<1>) -> Result<Decimal<0>, NumError> {
    decimal.round(d, decimal.Rounding.HalfUp)
  }
  add_round_h :: spec (a: Decimal<2>, b: Decimal<2>) -> Result<Decimal<1>, NumError> {
    decimal.add_round(a, b, decimal.Rounding.HalfUp)
  }
  sub_round_h :: spec (a: Decimal<2>, b: Decimal<2>) -> Result<Decimal<1>, NumError> {
    decimal.sub_round(a, b, decimal.Rounding.Trunc)
  }
  mul_round_h :: spec (a: Decimal<2>, b: Decimal<1>) -> Result<Decimal<1>, NumError> {
    decimal.mul_round(a, b, decimal.Rounding.HalfEven)
  }
  div_round_h :: spec (a: Decimal<2>, b: Decimal<2>) -> Result<Decimal<2>, NumError> {
    decimal.div_round(a, b, decimal.Rounding.HalfEven)
  }
  from_i64_h :: spec (x: I64) -> Result<Decimal<2, I64>, NumError> {
    decimal.from_I64(x)
  }
  from_u8_h :: spec (x: U8) -> Result<Decimal<1, I64>, NumError> {
    decimal.from_U8(x)
  }
  from_json_h :: spec (n: JsonNumber) -> Option<Decimal<2>> {
    decimal.from_json_number(n)
  }
  from_json_i64_h :: spec (n: JsonNumber) -> Option<Decimal<2, I64>> {
    decimal.from_json_number(n)
  }
  parse_dec_h :: spec (s: Utf8) -> Option<Decimal<2>> {
    utf8.parse_decimal(s)
  }
  parse_dec_i64_h :: spec (s: Utf8) -> Option<Decimal<2, I64>> {
    utf8.parse_decimal(s)
  }
  json_dec_h :: spec (s: Utf8) -> Option<Decimal<2>> {
    match json.number(s) {
      Some(n) => n.to_decimal()
      None => None
    }
  }
  parse_u8_h :: spec (s: Utf8) -> Option<U8> { utf8.parse(s) }
  parse_method_u8 :: spec (s: Utf8) -> Option<U8> { s.parse() }
  parse_i8_h :: spec (s: Utf8) -> Option<I8> { utf8.parse(s) }
  parse_i64_h :: spec (s: Utf8) -> Option<I64> { utf8.parse(s) }
  parse_i128_h :: spec (s: Utf8) -> Option<I128> { utf8.parse(s) }
  parse_i128_method :: spec (s: Utf8) -> Option<I128> { s.parse() }
  parse_u128_h :: spec (s: Utf8) -> Option<U128> { utf8.parse(s) }
  sub_i128 :: spec (a: Decimal<0, I128>, b: Decimal<0, I128>) -> Result<Decimal<0, I128>, NumError> {
    a - b
  }
  sub_i64 :: spec (a: Decimal<0, I64>, b: Decimal<0, I64>) -> Result<Decimal<0, I64>, NumError> {
    a - b
  }
  add_i64 :: spec (a: Decimal<2, I64>, b: Decimal<2, I64>) -> Result<Decimal<2, I64>, NumError> {
    decimal.add(a, b)
  }
  neg_i64 :: spec (a: Decimal<0, I64>) -> Result<Decimal<0, I64>, NumError> {
    decimal.neg(a)
  }
  rem_min :: spec (a: Decimal<0, I128>, b: Decimal<0, I128>) -> Result<Decimal<0, I128>, NumError> {
    decimal.rem(a, b)
  }
  add_overflow :: spec () -> Result<Decimal<2, I64>, NumError> {
    decimal.add(92233720368547758.07, 0.01)
  }
  div_scale_overflow :: spec () -> Result<Decimal<2, I64>, NumError> {
    decimal.div(1.00, 8.00)
  }
  neg_min_overflow :: spec () -> Result<Decimal<2, I64>, NumError> {
    decimal.neg(-92233720368547758.08)
  }
  mul_overflow :: spec () -> Result<Decimal<4, I64>, NumError> {
    decimal.mul(92233720368547758.07, 10.00)
  }
  add_op_overflow :: spec () -> Result<Decimal<2, I64>, NumError> {
    92233720368547758.07 + 0.01
  }
  div_op_scale_overflow :: spec () -> Result<Decimal<2, I64>, NumError> {
    1.00 / 8.00
  }
}"#;

#[test]
fn verifier_ast_decimal_and_contextual_helpers_use_context_types() {
    let src = DECIMAL_PARSE_SRC;
    let i128w = lt_hir::DecimalWidth::I128;
    let i64w = lt_hir::DecimalWidth::I64;
    let ok_dec = |coef, scale, width| ok(dec(coef, scale, width));
    let overflow = err(num_error(NumError::Overflow));

    // decimal.round targets the contextual Decimal<S, W>, not the receiver scale.
    assert_eq!(
        canonical(&call_spec(src, "round_half_even", vec![dec(25, 1, i128w)])),
        canonical(&ok_dec(2, 0, i128w))
    );
    assert_eq!(
        canonical(&call_spec(src, "round_half_even", vec![dec(35, 1, i128w)])),
        canonical(&ok_dec(4, 0, i128w))
    );
    assert_eq!(
        canonical(&call_spec(src, "round_half_up", vec![dec(-25, 1, i128w)])),
        canonical(&ok_dec(-3, 0, i128w))
    );

    // Explicit rounding operations and fixed width/scale target semantics.
    assert_eq!(
        canonical(&call_spec(
            src,
            "add_round_h",
            vec![dec(125, 2, i128w), dec(125, 2, i128w)]
        )),
        canonical(&ok_dec(25, 1, i128w))
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "sub_round_h",
            vec![dec(555, 2, i128w), dec(125, 2, i128w)]
        )),
        canonical(&ok_dec(43, 1, i128w))
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "mul_round_h",
            vec![dec(150, 2, i128w), dec(20, 1, i128w)]
        )),
        canonical(&ok_dec(30, 1, i128w))
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "div_round_h",
            vec![dec(100, 2, i128w), dec(300, 2, i128w)]
        )),
        canonical(&ok_dec(33, 2, i128w))
    );

    // from_<fixedint> uses the contextual scale/width and reports overflow.
    assert_eq!(
        canonical(&call_spec(src, "from_i64_h", vec![int(5)])),
        canonical(&ok_dec(500, 2, i64w))
    );
    assert_eq!(
        canonical(&call_spec(src, "from_i64_h", vec![int(i64::MAX)])),
        canonical(&overflow)
    );
    assert_eq!(
        canonical(&call_spec(src, "from_u8_h", vec![int(255)])),
        canonical(&ok_dec(2550, 1, i64w))
    );

    // from_json_number takes a JsonNumber and respects the contextual target.
    assert_eq!(
        canonical(&call_spec(
            src,
            "from_json_h",
            vec![Val::JsonNumber("1.50".to_string())]
        )),
        canonical(&some(dec(150, 2, i128w)))
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "from_json_h",
            vec![Val::JsonNumber("1.555".to_string())]
        )),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "from_json_i64_h",
            vec![Val::JsonNumber("92233720368547758.08".to_string())]
        )),
        canonical(&none())
    );

    // utf8.parse_decimal / JsonNumber.to_decimal use the contextual target.
    assert_eq!(
        canonical(&call_spec(
            src,
            "parse_dec_h",
            vec![Val::Str("1.50".to_string())]
        )),
        canonical(&some(dec(150, 2, i128w)))
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "parse_dec_h",
            vec![Val::Str("1.555".to_string())]
        )),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "parse_dec_i64_h",
            vec![Val::Str("92233720368547758.08".to_string())]
        )),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "json_dec_h",
            vec![Val::Str("1.50".to_string())]
        )),
        canonical(&some(dec(150, 2, i128w)))
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "json_dec_h",
            vec![Val::Str("1.555".to_string())]
        )),
        canonical(&none())
    );
}

#[test]
fn verifier_ast_utf8_parse_checks_context_range_and_signed_min() {
    let src = DECIMAL_PARSE_SRC;
    let call_str = |name: &str, text: &str| call_spec(src, name, vec![Val::Str(text.to_string())]);
    let u8 = |n: u128| fixed(IntType::U8, IntValue::Unsigned(n));
    let i8v = |n: i128| fixed(IntType::I8, IntValue::Signed(n));
    let i128v = |n: i128| fixed(IntType::I128, IntValue::Signed(n));
    let u128v = |n: u128| fixed(IntType::U128, IntValue::Unsigned(n));

    for text in ["-1", "-0", "256", "1_0", "", "  "] {
        assert_eq!(
            canonical(&call_str("parse_u8_h", text)),
            canonical(&none()),
            "U8 rejected {text:?}"
        );
    }
    for (text, expected) in [("255", u8(255)), ("+7", u8(7)), (" 42 ", u8(42))] {
        assert_eq!(
            canonical(&call_str("parse_u8_h", text)),
            canonical(&some(expected)),
            "U8 accepted {text:?}"
        );
    }
    assert_eq!(
        canonical(&call_str("parse_method_u8", "-0")),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call_str("parse_method_u8", "200")),
        canonical(&some(u8(200)))
    );

    assert_eq!(
        canonical(&call_str("parse_i8_h", "-128")),
        canonical(&some(i8v(-128)))
    );
    assert_eq!(
        canonical(&call_str("parse_i8_h", "127")),
        canonical(&some(i8v(127)))
    );
    for text in ["128", "-129"] {
        assert_eq!(
            canonical(&call_str("parse_i8_h", text)),
            canonical(&none()),
            "I8 rejected {text:?}"
        );
    }

    assert_eq!(
        canonical(&call_str("parse_i64_h", "-9223372036854775808")),
        canonical(&some(fixed(
            IntType::I64,
            IntValue::Signed(i64::MIN as i128)
        )))
    );
    assert_eq!(
        canonical(&call_str("parse_i64_h", "9223372036854775808")),
        canonical(&none())
    );

    let min_i128 = "-170141183460469231731687303715884105728";
    let max_i128 = "170141183460469231731687303715884105727";
    let over_i128 = "170141183460469231731687303715884105728";
    let under_i128 = "-170141183460469231731687303715884105729";
    assert_eq!(
        canonical(&call_str("parse_i128_h", min_i128)),
        canonical(&some(i128v(i128::MIN)))
    );
    assert_eq!(
        canonical(&call_str("parse_i128_h", max_i128)),
        canonical(&some(i128v(i128::MAX)))
    );
    assert_eq!(
        canonical(&call_str("parse_i128_method", min_i128)),
        canonical(&some(i128v(i128::MIN)))
    );
    for text in [over_i128, under_i128] {
        assert_eq!(
            canonical(&call_str("parse_i128_h", text)),
            canonical(&none()),
            "I128 rejected {text:?}"
        );
    }
    assert_eq!(
        canonical(&call_str(
            "parse_u128_h",
            "340282366920938463463374607431768211455"
        )),
        canonical(&some(u128v(u128::MAX)))
    );
    assert_eq!(
        canonical(&call_str(
            "parse_u128_h",
            "340282366920938463463374607431768211456"
        )),
        canonical(&none())
    );
}

#[test]
fn verifier_ast_decimal_overflow_and_signed_min_do_not_panic() {
    let src = DECIMAL_PARSE_SRC;
    let i128w = lt_hir::DecimalWidth::I128;
    let i64w = lt_hir::DecimalWidth::I64;
    let overflow = err(num_error(NumError::Overflow));

    assert_eq!(
        canonical(&call_spec(
            src,
            "sub_i128",
            vec![dec(0, 0, i128w), dec(i128::MIN, 0, i128w)]
        )),
        canonical(&overflow)
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "sub_i128",
            vec![dec(i128::MIN, 0, i128w), dec(i128::MIN, 0, i128w)]
        )),
        canonical(&ok(dec(0, 0, i128w)))
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "sub_i64",
            vec![dec(0, 0, i64w), dec(i64::MIN as i128, 0, i64w)]
        )),
        canonical(&overflow)
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "add_i64",
            vec![dec(i64::MAX as i128, 2, i64w), dec(1, 2, i64w)]
        )),
        canonical(&overflow)
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "neg_i64",
            vec![dec(i64::MIN as i128, 0, i64w)]
        )),
        canonical(&overflow)
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "rem_min",
            vec![dec(i128::MIN, 0, i128w), dec(-1, 0, i128w)]
        )),
        canonical(&ok(dec(0, 0, i128w)))
    );

    // The public method seam also enforces decimal coefficient width limits.
    let pkg = parse_program(src).expect("strict decimal package");
    let mut rt = Runtime::new(&pkg);
    let mut ctx = new_ctx(200_000);
    let method_result = lt_verify::runtime::call_method(
        dec(i64::MAX as i128, 2, i64w),
        "add",
        &[dec(1, 2, i64w)],
        pkg.ir_program.as_deref(),
        &mut rt,
        &mut ctx,
    )
    .expect("decimal.add method evaluation");
    assert_eq!(canonical(&method_result), canonical(&overflow));
}

#[test]
fn verifier_ast_decimal_ops_use_context_target_and_fixed_semantics() {
    let src = DECIMAL_PARSE_SRC;
    let overflow = err(num_error(NumError::Overflow));
    let scale_overflow = err(num_error(NumError::ScaleOverflow));

    assert_eq!(
        canonical(&call_spec(src, "add_overflow", vec![])),
        canonical(&overflow),
        "decimal.add must use the contextual Decimal<2, I64> target"
    );
    assert_eq!(
        canonical(&call_spec(src, "div_scale_overflow", vec![])),
        canonical(&scale_overflow),
        "decimal.div must reject an inexact fixed-scale quotient"
    );
    assert_eq!(
        canonical(&call_spec(src, "neg_min_overflow", vec![])),
        canonical(&overflow),
        "decimal.neg must reject I64 coefficient overflow"
    );
    assert_eq!(
        canonical(&call_spec(src, "mul_overflow", vec![])),
        canonical(&overflow),
        "decimal.mul must apply the contextual I64 width"
    );
    assert_eq!(
        canonical(&call_spec(src, "add_op_overflow", vec![])),
        canonical(&overflow),
        "binary decimal + must use the contextual target"
    );
    assert_eq!(
        canonical(&call_spec(src, "div_op_scale_overflow", vec![])),
        canonical(&scale_overflow),
        "binary decimal / must use fixed-scale division"
    );
}

const PARSE_HARNESS_SRC: &str = r#"parse_harness :: package {
  list { List }, utf8 :: use "std"
  parse_u8_h :: spec (s: Utf8) -> Option<U8> { utf8.parse(s) }
  parse_method_u8 :: spec (s: Utf8) -> Option<U8> { s.parse() }
  parse_i8_h :: spec (s: Utf8) -> Option<I8> { utf8.parse(s) }
  parse_i128_h :: spec (s: Utf8) -> Option<I128> { utf8.parse(s) }
  parse_u128_h :: spec (s: Utf8) -> Option<U128> { utf8.parse(s) }
  parse_list :: spec (s: Utf8) -> List<Option<U8>> { [utf8.parse(s)] }

  u8_contract :: api () -> Bool
    requires true
    ensures parse_u8_h("255") == Some(255)
    ensures parse_u8_h("256") == None
    ensures parse_u8_h("-1") == None
    ensures parse_method_u8("-0") == None
  { true }

  i8_contract :: api () -> Bool
    requires true
    ensures parse_i8_h("-128") == Some(-128)
    ensures parse_i8_h("127") == Some(127)
    ensures parse_i8_h("128") == None
    ensures parse_i8_h("-129") == None
  { true }

  i128_contract :: api () -> Bool
    requires true
    ensures parse_i128_h("-170141183460469231731687303715884105728") == Some(-170141183460469231731687303715884105728)
    ensures parse_i128_h("170141183460469231731687303715884105728") == None
  { true }

  u128_contract :: api () -> Bool
    requires true
    ensures parse_u128_h("340282366920938463463374607431768211455") == Some(340282366920938463463374607431768211455)
    ensures parse_u128_h("340282366920938463463374607431768211456") == None
    ensures parse_u128_h("-1") == None
  { true }

  utf16_contract :: api () -> Bool
    requires true
    ensures utf8.utf16_len("😀") == 2
    ensures "😀".utf16_len() == 2
    ensures utf8.utf16_len("a😀b") == 4
  { true }

  list_contract :: api () -> Bool
    requires true
    ensures parse_list("255") == [Some(255)]
    ensures parse_list("256") == parse_list("300")
  { true }
}"#;

#[test]
fn target_harnesses_fix_contextual_parse_and_astral_utf16_len() {
    let file = temp_file("harness", "parse_harness.lt", PARSE_HARNESS_SRC);
    let file_s = file.to_string_lossy().to_string();
    let opts = CliOptions {
        files: vec![file_s],
        levels: Levels {
            contracts: true,
            model: false,
            smt: false,
        },
        seeds: Some(5),
        targets: vec![
            "ts".to_string(),
            "py".to_string(),
            "go".to_string(),
            "c".to_string(),
            "rs".to_string(),
        ],
        ..CliOptions::default()
    };
    let run = run_verify(&opts).expect("run verifier harnesses");
    for proc in [
        "u8_contract",
        "i8_contract",
        "i128_contract",
        "utf16_contract",
        "list_contract",
    ] {
        let id = format!("parse_harness.{proc}#ensures[0]");
        let ob = run
            .receipt
            .obligations
            .iter()
            .find(|o| o.id == id)
            .unwrap_or_else(|| panic!("missing obligation {id}"));
        assert_eq!(ob.status, Status::Tested, "{id}: {:?}", ob.reason);
        let targets = ob.targets.as_ref().expect("target entries");
        assert_eq!(targets.len(), 5, "{id} targets: {targets:?}");
    }
    let pkg = parse_program(PARSE_HARNESS_SRC).expect("parse harness fixture");
    let ir = pkg.ir_program.as_ref().expect("IR attached");
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec =
            lt_verify::harness::build_harness_spec(target, &pkg, "parse_harness.lt", ir, 5, 1);
        for proc in [
            "u8_contract",
            "i8_contract",
            "i128_contract",
            "utf16_contract",
            "list_contract",
        ] {
            let id = format!("parse_harness.{proc}#ensures[0]");
            assert!(
                spec.supported_ids.contains(&id),
                "{target} must support {proc}: skipped {:?}",
                spec.skipped_ids
            );
        }
        let rendered = lt_verify::harness::render_harness(&spec, &pkg).expect("render harness");
        assert!(
            rendered.content.contains("ltvParseFixed"),
            "{target} harness must use contextual fixed parse"
        );
    }
}

#[test]
fn skipped_host_only_contracts_are_explicit_unknown_for_each_target() {
    let src = r#"host_only_skip :: package {
  hex :: use "std"
  bytes_contract :: api (b: Bytes) -> Bool
    requires true
    ensures hex.decode(hex.encode(b)) == Some(b)
  { true }
}"#;
    let file = temp_file("skip", "host_only_skip.lt", src);
    let opts = CliOptions {
        files: vec![file.to_string_lossy().to_string()],
        levels: Levels {
            contracts: true,
            model: false,
            smt: false,
        },
        seeds: Some(5),
        targets: vec![
            "ts".to_string(),
            "py".to_string(),
            "go".to_string(),
            "c".to_string(),
            "rs".to_string(),
        ],
        ..CliOptions::default()
    };
    let run = run_verify(&opts).expect("run verifier with host-only contract");
    let ob = run
        .receipt
        .obligations
        .iter()
        .find(|o| o.id == "host_only_skip.bytes_contract#ensures[0]")
        .expect("host-only obligation");
    assert_eq!(ob.status, Status::Unknown, "{:?}", ob.reason);
    assert_eq!(
        ob.reason.as_deref(),
        Some("unknown: unsupported-construct"),
        "host-only target fallback must stay explicit"
    );
    let targets = ob.targets.as_ref().expect("target entries");
    assert_eq!(targets.len(), 5, "targets: {targets:?}");
    for entry in targets {
        let text = entry.to_string();
        assert!(
            text.contains("\"status\":\"unknown\"") || text.contains("\"status\": \"unknown\""),
            "target entry must be unknown: {text}"
        );
    }
}

#[test]
fn receiver_sugar_encode_decode_contracts_evaluate_tested() {
    let hex_src = r#"receiver_hex :: package {
  hex :: use "std"
  bytes_contract :: api (b: Bytes) -> Bool
    requires true
    ensures b.encode() == hex.encode(b)
  { true }
}"#;
    let pkg = parse_program(hex_src).expect("strict hex receiver sugar fixture");
    let mut rt = Runtime::new(&pkg);
    let opts = tier1_options(Some(20), false, "ts");
    let outcome = verify_contracts(&pkg, &mut rt, "receiver_hex.lt", &opts);
    let ob = outcome
        .obligations
        .iter()
        .find(|o| o.id == "receiver_hex.bytes_contract#ensures[0]")
        .expect("hex receiver sugar obligation");
    assert_eq!(ob.status, Status::Tested, "{:?}", ob.reason);

    let base64_src = r#"receiver_base64 :: package {
  base64 :: use "std"
  utf8_contract :: api (s: Utf8) -> Bool
    requires true
    ensures s.decode() == base64.decode(s)
  { true }
}"#;
    let pkg = parse_program(base64_src).expect("strict base64 receiver sugar fixture");
    let mut rt = Runtime::new(&pkg);
    let outcome = verify_contracts(&pkg, &mut rt, "receiver_base64.lt", &opts);
    let ob = outcome
        .obligations
        .iter()
        .find(|o| o.id == "receiver_base64.utf8_contract#ensures[0]")
        .expect("base64 receiver sugar obligation");
    assert_eq!(ob.status, Status::Tested, "{:?}", ob.reason);
}

#[test]
fn ambiguous_receiver_sugar_is_explicit_unknown() {
    let src = r#"receiver_ambiguous :: package {
  bytes, hex, base64 :: use "std"
  bytes_contract :: api (b: Bytes) -> Bool
    requires true
    ensures b.encode() == hex.encode(b)
  { true }
}"#;
    let pkg = parse_program_lenient(src).expect("lenient ambiguous receiver sugar fixture");
    let mut rt = Runtime::new(&pkg);
    let opts = tier1_options(Some(10), false, "ts");
    let outcome = verify_contracts(&pkg, &mut rt, "receiver_ambiguous.lt", &opts);
    let ob = outcome
        .obligations
        .iter()
        .find(|o| o.id == "receiver_ambiguous.bytes_contract#ensures[0]")
        .expect("ambiguous receiver sugar obligation");
    assert_eq!(ob.status, Status::Unknown, "{:?}", ob.reason);
    assert_eq!(
        ob.reason.as_deref(),
        Some("unknown: unsupported-construct"),
        "ambiguous receiver sugar must stay explicit unknown"
    );
}

const ASSIGN_CONTEXT_SRC: &str = r#"assign_context :: package {
  decimal, utf8 :: use "std"

  parse_assign :: spec (s: Utf8) -> Option<U8> {
    x: Option<U8> := None
    x = utf8.parse(s)
    x
  }

  try_parse :: spec (s: Utf8) -> Option<U8> {
    Some(utf8.parse(s)?)
  }

  assign_decimal_literal :: spec () -> Result<Decimal<2, I64>, NumError> {
    d: Decimal<2, I64> := 0.00
    d = 92233720368547758.07
    Ok(d)
  }

  assign_decimal_overflow :: spec () -> Result<Decimal<2, I64>, NumError> {
    d: Decimal<2, I64> := 0.00
    d = -92233720368547758.08
    decimal.neg(d)
  }
}"#;

#[test]
fn verifier_ast_propagates_declared_types_to_assignments_and_try() {
    let src = ASSIGN_CONTEXT_SRC;
    let u8v = |n: u128| fixed(IntType::U8, IntValue::Unsigned(n));
    let call_str = |name: &str, text: &str| call_spec(src, name, vec![Val::Str(text.to_string())]);

    assert_eq!(
        canonical(&call_str("parse_assign", "8")),
        canonical(&some(u8v(8)))
    );
    assert_eq!(
        canonical(&call_str("parse_assign", "300")),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call_str("parse_assign", "-1")),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call_str("try_parse", "7")),
        canonical(&some(u8v(7)))
    );
    assert_eq!(canonical(&call_str("try_parse", "300")), canonical(&none()));

    let i64w = lt_hir::DecimalWidth::I64;
    let literal_result = call_spec(src, "assign_decimal_literal", vec![]);
    match literal_result {
        Val::Variant {
            ty,
            variant,
            payload,
        } => {
            assert_eq!(ty, "Result");
            assert_eq!(variant, "Ok");
            match &payload[0] {
                Val::Decimal { coef, scale, width } => {
                    assert_eq!(*coef, 9223372036854775807);
                    assert_eq!(*scale, 2);
                    assert_eq!(*width, i64w);
                }
                other => panic!("expected Decimal payload, got {other:?}"),
            }
        }
        other => panic!("expected Ok(Decimal), got {other:?}"),
    }
    assert_eq!(
        canonical(&call_spec(src, "assign_decimal_overflow", vec![])),
        canonical(&err(num_error(NumError::Overflow)))
    );
}

const TRY_CONTEXT_SRC: &str = r#"try_context :: package {
  decimal, utf8 :: use "std"

  parse_untyped :: spec (s: Utf8) -> Option<U8> {
    x := utf8.parse(s)?
    Some(x)
  }

  parse_immutable :: spec (s: Utf8) -> Option<U8> {
    x :: utf8.parse(s)?
    Some(x)
  }

  parse_stmt :: spec (s: Utf8) -> Option<U8> {
    utf8.parse(s)?
    Some(1)
  }

  dec_match :: spec (b: Bool) -> Result<Decimal<2, I64>, NumError> {
    x: Decimal<2, I64> := match b {
      true => decimal.add(92233720368547758.07, 0.01)
      false => decimal.add(0.00, 0.00)
    }?
    Ok(x)
  }

  neg_var :: spec (d: Decimal<2, I64>) -> Result<Decimal<2, I64>, NumError> {
    x := (-d)?
    Ok(x)
  }

  dec_assign_try :: spec () -> Result<Decimal<2, I64>, NumError> {
    d: Decimal<2, I64> := 0.00
    d = decimal.add(92233720368547758.07, 0.01)?
    Ok(d)
  }
}"#;

#[test]
fn verifier_ast_try_uses_enclosing_return_type_as_context() {
    let src = TRY_CONTEXT_SRC;
    let u8v = |n: u128| fixed(IntType::U8, IntValue::Unsigned(n));
    let call_str = |name: &str, text: &str| call_spec(src, name, vec![Val::Str(text.to_string())]);
    let overflow = err(num_error(NumError::Overflow));

    for name in ["parse_untyped", "parse_immutable"] {
        assert_eq!(
            canonical(&call_str(name, "255")),
            canonical(&some(u8v(255))),
            "{name} must parse with the enclosing Option<U8> return context"
        );
        assert_eq!(
            canonical(&call_str(name, "256")),
            canonical(&none()),
            "{name} must propagate None"
        );
    }
    assert_eq!(
        canonical(&call_str("parse_stmt", "1")),
        canonical(&some(u8v(1)))
    );
    assert_eq!(
        canonical(&call_str("parse_stmt", "300")),
        canonical(&none())
    );

    let i64w = lt_hir::DecimalWidth::I64;
    assert_eq!(
        canonical(&call_spec(src, "dec_match", vec![Val::Bool(true)])),
        canonical(&overflow),
        "match operand of `?` must keep the Result<Decimal<2, I64>, NumError> target"
    );
    assert_eq!(
        canonical(&call_spec(src, "dec_match", vec![Val::Bool(false)])),
        canonical(&ok(Val::Decimal {
            coef: 0,
            scale: 2,
            width: i64w,
        }))
    );

    assert_eq!(
        canonical(&call_spec(
            src,
            "neg_var",
            vec![Val::Decimal {
                coef: i64::MIN as i128,
                scale: 2,
                width: i64w,
            }]
        )),
        canonical(&overflow),
        "unary operand of `?` must keep the Result<Decimal<2, I64>, NumError> target"
    );
    assert_eq!(
        canonical(&call_spec(
            src,
            "neg_var",
            vec![Val::Decimal {
                coef: -150,
                scale: 2,
                width: i64w,
            }]
        )),
        canonical(&ok(Val::Decimal {
            coef: 150,
            scale: 2,
            width: i64w,
        }))
    );
    assert_eq!(
        canonical(&call_spec(src, "dec_assign_try", vec![])),
        canonical(&overflow)
    );
}
