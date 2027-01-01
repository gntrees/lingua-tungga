use lt_verify::frontend::{parse_program, parse_program_lenient};
use lt_verify::int::*;
use lt_verify::json::Json;
use lt_verify::obligation::{Ce, Obligation, Status};
use lt_verify::runtime::{canonical, err, fixed, int, new_ctx, num_error, ok, Runtime, Val};
use lt_verify::solver::Verifier;

fn call(src: &str, name: &str, args: Vec<Val>) -> Result<Val, String> {
    let pkg = parse_program(src).expect("strict parse");
    let mut rt = Runtime::new(&pkg);
    let mut ctx = new_ctx(200000);
    rt.call_fn(name, args, &mut ctx)
}

fn u8v(v: u128) -> Val {
    fixed(IntType::U8, IntValue::Unsigned(v))
}
fn i8v(v: i128) -> Val {
    fixed(IntType::I8, IntValue::Signed(v))
}

const RT_SRC: &str = r#"
rt_demo :: package {
  int, result :: use "std"
  add8 :: (a: U8, b: U8) -> Result<U8, NumError> { int.add(a, b) }
  sub8 :: (a: U8, b: U8) -> Result<U8, NumError> { int.sub(a, b) }
  mul8 :: (a: U8, b: U8) -> Result<U8, NumError> { int.mul(a, b) }
  div8 :: (a: U8, b: U8) -> Result<U8, NumError> { int.div(a, b) }
  rem8 :: (a: U8, b: U8) -> Result<U8, NumError> { int.rem(a, b) }
  div_i8 :: (a: I8, b: I8) -> Result<I8, NumError> { int.div(a, b) }
  rem_i8 :: (a: I8, b: I8) -> Result<I8, NumError> { int.rem(a, b) }
  neg_i8 :: (a: I8) -> Result<I8, NumError> { int.neg(a) }
  bare_add8 :: (a: U8, b: U8) -> Result<U8, NumError> { a + b }
  bare_neg8 :: (a: U8) -> Result<U8, NumError> { -a }
  bare_or_zero :: (a: U8, b: U8) -> U8 {
    r :: a + b
    r.unwrap_or(0)
  }
  id_res :: (a: U8) -> Result<U8, NumError> { Ok(a) }
  fail_res :: (a: U8) -> Result<U8, NumError> { Err(NumError.Overflow) }
  propagate :: (a: U8, b: U8) -> Result<U8, NumError> { int.add(id_res(a), b) }
  propagate_err :: (a: U8) -> Result<U8, NumError> {
    int.add(fail_res(a), a)
  }
  bare_propagate :: (a: U8, b: U8) -> Result<U8, NumError> { a + id_res(b) }
  bare_propagate_err :: (a: U8) -> Result<U8, NumError> { a + fail_res(a) }
  big_u128 :: (a: U128) -> Result<U128, NumError> {
    int.add(a, 340282366920938463463374607431768211455)
  }
}
"#;

#[test]
fn runtime_checked_fixed_width_builtins_and_bare_operations() {
    // U8 add/sub/mul/div/rem and overflow.
    assert_eq!(
        canonical(&call(RT_SRC, "add8", vec![int(250), int(5)]).unwrap()),
        canonical(&ok(u8v(255)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "add8", vec![int(255), int(1)]).unwrap()),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "sub8", vec![int(0), int(1)]).unwrap()),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "mul8", vec![int(20), int(20)]).unwrap()),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "div8", vec![int(7), int(0)]).unwrap()),
        canonical(&err(num_error(NumError::DivisionByZero)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "rem8", vec![int(7), int(0)]).unwrap()),
        canonical(&err(num_error(NumError::DivisionByZero)))
    );

    // Signed division truncates toward zero; remainder follows dividend sign.
    assert_eq!(
        canonical(&call(RT_SRC, "div_i8", vec![int(-7), int(2)]).unwrap()),
        canonical(&ok(i8v(-3)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "rem_i8", vec![int(-7), int(2)]).unwrap()),
        canonical(&ok(i8v(-1)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "div_i8", vec![int(7), int(-2)]).unwrap()),
        canonical(&ok(i8v(-3)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "rem_i8", vec![int(7), int(-2)]).unwrap()),
        canonical(&ok(i8v(1)))
    );

    // MIN/-1 and MIN%-1 rules.
    assert_eq!(
        canonical(&call(RT_SRC, "div_i8", vec![int(-128), int(-1)]).unwrap()),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "rem_i8", vec![int(-128), int(-1)]).unwrap()),
        canonical(&ok(i8v(0)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "neg_i8", vec![int(-128)]).unwrap()),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "neg_i8", vec![int(5)]).unwrap()),
        canonical(&ok(i8v(-5)))
    );

    // Bare source operators on fixed-width operands follow lt-hir's
    // `Result<T, NumError>` typing, matching int.*.
    assert_eq!(
        canonical(&call(RT_SRC, "bare_add8", vec![int(1), int(2)]).unwrap()),
        canonical(&ok(u8v(3)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "bare_add8", vec![int(255), int(1)]).unwrap()),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "bare_add8", vec![int(7), int(0)]).unwrap()),
        canonical(&ok(u8v(7)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "bare_add8", vec![int(0), int(0)]).unwrap()),
        canonical(&ok(u8v(0)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "bare_neg8", vec![int(0)]).unwrap()),
        canonical(&ok(u8v(0)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "bare_neg8", vec![int(1)]).unwrap()),
        canonical(&err(num_error(NumError::Overflow)))
    );
    // Direct Result use and .unwrap_or(0).
    assert_eq!(
        canonical(&call(RT_SRC, "bare_or_zero", vec![int(3), int(4)]).unwrap()),
        canonical(&u8v(7))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "bare_or_zero", vec![int(255), int(1)]).unwrap()),
        canonical(&u8v(0))
    );

    // Result operand auto-propagation (both int.* and bare operators).
    assert_eq!(
        canonical(&call(RT_SRC, "propagate", vec![int(1), int(2)]).unwrap()),
        canonical(&ok(u8v(3)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "propagate_err", vec![int(1)]).unwrap()),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "bare_propagate", vec![int(1), int(2)]).unwrap()),
        canonical(&ok(u8v(3)))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "bare_propagate_err", vec![int(1)]).unwrap()),
        canonical(&err(num_error(NumError::Overflow)))
    );

    // Full U128 range via literals/values.
    let max = fixed(IntType::U128, IntValue::Unsigned(u128::MAX));
    assert_eq!(
        canonical(
            &call(
                RT_SRC,
                "big_u128",
                vec![fixed(IntType::U128, IntValue::Unsigned(0))]
            )
            .unwrap()
        ),
        canonical(&ok(max.clone()))
    );
    assert_eq!(
        canonical(&call(RT_SRC, "big_u128", vec![max.clone()]).unwrap()),
        canonical(&err(num_error(NumError::Overflow)))
    );
}

#[test]
fn fixed_width_value_level_checked_operations() {
    assert_eq!(
        checked_add(
            IntType::U128,
            IntValue::Unsigned(u128::MAX),
            IntValue::Unsigned(1)
        ),
        Err(NumError::Overflow)
    );
    assert_eq!(
        checked_neg(IntType::U8, IntValue::Unsigned(0)),
        Ok(IntValue::Unsigned(0))
    );
    assert_eq!(
        checked_neg(IntType::U8, IntValue::Unsigned(1)),
        Err(NumError::Overflow)
    );
    assert_eq!(
        checked_div(
            IntType::I128,
            IntValue::Signed(i128::MIN),
            IntValue::Signed(-1)
        ),
        Err(NumError::Overflow)
    );
    assert_eq!(
        checked_rem(
            IntType::I128,
            IntValue::Signed(i128::MIN),
            IntValue::Signed(-1)
        ),
        Ok(IntValue::Signed(0))
    );
    assert_eq!(
        IntLit::parse_decimal("340282366920938463463374607431768211455")
            .unwrap()
            .to_u128(),
        Some(u128::MAX)
    );
    assert!(!IntLit::parse_decimal("128").unwrap().fits_type(IntType::I8));
    assert!(IntLit::parse_decimal("-128")
        .unwrap()
        .fits_type(IntType::I8));
}

fn check_smt(src: &str) -> Vec<Obligation> {
    let pkg = parse_program_lenient(src).expect("parse");
    let verifier = Verifier::new(&pkg, "inline.lt");
    verifier.verify_all_smts()
}

fn overflow_obs<'a>(obs: &'a [Obligation], procedure: &str) -> &'a Obligation {
    obs.iter()
        .find(|o| o.procedure == procedure && o.kind == "overflow")
        .unwrap_or_else(|| panic!("missing overflow obligation for {}", procedure))
}

fn cex_i128(o: &Obligation, key: &str) -> i128 {
    match &o.counterexample {
        Ce::Value(Json::Obj(fields)) => {
            let v = fields
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v)
                .unwrap_or_else(|| panic!("missing cex field {}", key));
            match v {
                Json::Str(s) => s.parse::<i128>().expect("integer cex value"),
                other => panic!("unexpected cex value {:?}", other),
            }
        }
        other => panic!("expected cex object, got {:?}", other),
    }
}

const SMT_SRC: &str = r#"
fixed_smt :: package {
  bounded_u8_add :: api (x: U8, y: U8) -> U8
    requires x <= 100 && y <= 100
    ensures out == x + y
  { x + y }

  unbounded_u8_add :: api (x: U8, y: U8) -> U8
    ensures out == x + y
  { x + y }

  bounded_i8_add :: api (x: I8, y: I8) -> I8
    requires x >= -10 && x <= 10 && y >= -10 && y <= 10
    ensures out == x + y
  { x + y }

  unbounded_i8_add :: api (x: I8, y: I8) -> I8
    ensures out == x + y
  { x + y }

  bounded_i64_add :: api (x: I64, y: I64) -> I64
    requires x >= 0 && x <= 100 && y >= 0 && y <= 100
    ensures out == x + y
  { x + y }

  unbounded_i64_add :: api (x: I64, y: I64) -> I64
    ensures out == x + y
  { x + y }

  div_min_i8 :: api (x: I8) -> I8
    requires x == -128
    ensures out == 0
  { x / -1 }

  rem_min_i8 :: api (x: I8) -> I8
    requires x == -128
    ensures out == 0
  { x % -1 }

  div_by_zero :: api (x: I64) -> I64
    ensures true
  { x / 0 }

  safe_div :: api (x: I64, y: I64) -> I64
    requires y > 0
    ensures out == x
  { x / y }

  expose { bounded_i64_add, bounded_i8_add, bounded_u8_add, div_by_zero, div_min_i8, rem_min_i8, safe_div, unbounded_i64_add, unbounded_i8_add, unbounded_u8_add }
}
"#;

#[test]
fn solver_reports_checked_op_overflow_side_conditions() {
    let obs = check_smt(SMT_SRC);

    // Bounded additions prove the D2 range side condition and the ensures.
    for proc in [
        "fixed_smt.bounded_u8_add",
        "fixed_smt.bounded_i8_add",
        "fixed_smt.bounded_i64_add",
    ] {
        let ov = overflow_obs(&obs, proc);
        assert_eq!(ov.status, Status::Proven, "{}", proc);
        let ens = obs
            .iter()
            .find(|o| o.procedure == proc && o.kind == "ensures")
            .unwrap();
        assert_eq!(ens.status, Status::Proven, "{} ensures", proc);
    }

    // Unbounded additions get a counterexample located inside the type.
    let u8ov = overflow_obs(&obs, "fixed_smt.unbounded_u8_add");
    assert_eq!(u8ov.status, Status::Failed);
    let x = cex_i128(u8ov, "x");
    let y = cex_i128(u8ov, "y");
    assert!((0..=255).contains(&x) && (0..=255).contains(&y));
    assert!(x + y > 255 || x + y < 0);

    let i8ov = overflow_obs(&obs, "fixed_smt.unbounded_i8_add");
    assert_eq!(i8ov.status, Status::Failed);
    let x = cex_i128(i8ov, "x");
    let y = cex_i128(i8ov, "y");
    assert!((-128..=127).contains(&x) && (-128..=127).contains(&y));
    assert!(x + y > 127 || x + y < -128);

    let i64ov = overflow_obs(&obs, "fixed_smt.unbounded_i64_add");
    assert_eq!(i64ov.status, Status::Failed);
    let x = cex_i128(i64ov, "x");
    let y = cex_i128(i64ov, "y");
    assert!(x >= i64::MIN as i128 && x <= i64::MAX as i128);
    assert!(y >= i64::MIN as i128 && y <= i64::MAX as i128);
    assert!(
        (x + y) > i64::MAX as i128 || (x + y) < i64::MIN as i128,
        "expected I64 overflow cex x={} y={}",
        x,
        y
    );

    // MIN / -1 violates the division side condition; MIN % -1 is valid 0.
    let div_min = overflow_obs(&obs, "fixed_smt.div_min_i8");
    assert_eq!(div_min.status, Status::Failed);
    assert_eq!(cex_i128(div_min, "x"), -128);

    let rem_min = overflow_obs(&obs, "fixed_smt.rem_min_i8");
    assert_eq!(rem_min.status, Status::Proven);
    let rem_ens = obs
        .iter()
        .find(|o| o.procedure == "fixed_smt.rem_min_i8" && o.kind == "ensures")
        .unwrap();
    assert_eq!(rem_ens.status, Status::Proven);

    // Divisor != 0 side condition.
    let dz = overflow_obs(&obs, "fixed_smt.div_by_zero");
    assert_eq!(dz.status, Status::Failed);

    // Requires y > 0 discharges divisor != 0 and the MIN/-1 exclusion.
    let safe_div = overflow_obs(&obs, "fixed_smt.safe_div");
    assert_eq!(safe_div.status, Status::Proven);
}

#[test]
fn all_fixed_width_names_parse_and_128bit_identities_verify() {
    let src = r#"
all_widths :: package {
  f_u8 :: (x: U8) -> U8 ensures out == x { x }
  f_u16 :: (x: U16) -> U16 ensures out == x { x }
  f_u32 :: (x: U32) -> U32 ensures out == x { x }
  f_u64 :: (x: U64) -> U64 ensures out == x { x }
  f_u128 :: (x: U128) -> U128 ensures out == x { x }
  f_i8 :: (x: I8) -> I8 ensures out == x { x }
  f_i16 :: (x: I16) -> I16 ensures out == x { x }
  f_i32 :: (x: I32) -> I32 ensures out == x { x }
  f_i64 :: (x: I64) -> I64 ensures out == x { x }
  f_i128 :: (x: I128) -> I128 ensures out == x { x }
}
"#;
    let obs = check_smt(src);
    assert_eq!(obs.len(), 10);
    for o in obs {
        assert_eq!(o.status, Status::Proven, "{}", o.id);
    }
}

#[test]
fn runtime_typed_let_contextual_literal_is_checked() {
    let src = r#"
typed_let :: package {
  int :: use "std"
  div_min :: () -> Result<I8, NumError> {
    a: I8 := -128
    int.div(a, -1)
  }
  rem_min :: () -> Result<I8, NumError> {
    a: I8 := -128
    int.rem(a, -1)
  }
}
"#;
    assert_eq!(
        canonical(&call(src, "div_min", vec![]).unwrap()),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call(src, "rem_min", vec![]).unwrap()),
        canonical(&ok(i8v(0)))
    );
}

#[test]
fn i128_division_emits_unknown_overflow_without_panicking() {
    let src = r#"
i128_div :: package {
  f :: (a: I128, b: I128) -> I128
    requires b > 0 && b < 10
    ensures out == out
  { a / b }
}
"#;
    let obs = check_smt(src);
    assert!(obs
        .iter()
        .any(|o| o.id.contains("#overflow[") && o.status == Status::Unknown));
}

#[test]
fn fixed_width_coercion_obligations_for_assign_return_and_inline_call() {
    let src = r#"
coerce_demo :: package {
  helper :: (y: U8) -> U8 { y }
  assign_case :: (x: I64) -> U8
    ensures out == 0
  {
    v: U8 := 0
    v = x
    v
  }
  return_case :: (x: I64) -> U8
    ensures out == 0
  { return x }
}
"#;
    let obs = check_smt(src);
    assert!(
        obs.iter()
            .any(|o| o.kind == "overflow" && o.status == Status::Failed),
        "{obs:#?}"
    );
}

#[test]
fn fixed_width_coercions_emit_distinct_obligations() {
    let src = r#"
coerce_demo2 :: package {
  assign_case :: (x: I64) -> U8
    ensures out == 0
  {
    v: U8 := 0
    v = x
    v
  }
  return_case :: (x: I64) -> U8
    ensures out == 0
  { return x }
  mixed_return :: (x: I64) -> U8
  {
    if x > 0 { return x }
    x
  }
  fall :: (x: I64) -> U8 { x }
  call_fall :: (x: I64) -> U8 { fall(x) }
}
"#;
    let obs = check_smt(src);
    for proc in ["assign_case", "return_case", "mixed_return", "call_fall"] {
        assert!(
            obs.iter().any(|o| {
                o.kind == "overflow"
                    && o.status == Status::Failed
                    && o.id.contains(&format!("coerce_demo2.{proc}#"))
            }),
            "missing failed overflow obligation for {proc}: {obs:#?}"
        );
    }
}
