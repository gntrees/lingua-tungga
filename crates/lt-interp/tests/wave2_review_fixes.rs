use std::path::PathBuf;

use lt_hir::{check_entries, DecimalWidth, MapLoader};
use lt_interp::host::{dec_div, dec_rem};
use lt_interp::{
    err, fixed, invoke_fn, new_ctx, none, num_error, ok, some, val_eq, IntType, IntValue,
    NumError, Val,
};
use lt_ir::{lower_program, IrProgram};


#[test]
fn decimal_division_is_exact_at_nonzero_base_scale() {
    assert_eq!(dec_div((10, 1), (20, 1)), Ok((5, 1)));
    assert_eq!(dec_div((1, 2), (4, 2)), Ok((25, 2)));
    assert_eq!(dec_div((1000, 3), (8000, 3)), Ok((125, 3)));
    assert_eq!(dec_div((10, 1), (-20, 1)), Ok((-5, 1)));
    assert_eq!(dec_div((0, 2), (20, 1)), Ok((0, 2)));
    assert_eq!(dec_div((1, 1), (3, 1)), Err(NumError::NonTerminating));
    assert_eq!(dec_div((1, 0), (0, 0)), Err(NumError::DivisionByZero));
}

fn lower(files: &[(&str, &str)], entry: &str) -> IrProgram {
    let mut loader = MapLoader::new();
    for (path, source) in files {
        loader.add(path, source);
    }
    let checked = check_entries(&[PathBuf::from(entry)], &mut loader);
    assert!(checked.is_ok(), "{:#?}", checked.diagnostics);
    let names = checked
        .program
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();
    let (ir, diagnostics) = lower_program(&checked.program, &checked.types, names);
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    ir
}

fn invoke(ir: &IrProgram, module_name: &str, name: &str, args: Vec<Val>) -> Val {
    let module = ir
        .modules
        .iter()
        .position(|module| module.name == module_name)
        .expect("root module");
    let mut ctx = new_ctx(100_000);
    invoke_fn(ir, module, name, args, &mut ctx)
        .unwrap_or_else(|error| panic!("invoke {name}: {error:?}"))
}

#[test]
fn contextual_parse_accepts_signed_minima_and_rejects_overflow() {
    let ir = lower(
        &[(
            "parse_fixed.lt",
            r#"parse_fixed :: package {
  utf8 :: use "std"
  parse_i8 :: (s: Utf8) -> Option<I8> { utf8.parse(s) }
  parse_i64 :: (s: Utf8) -> Option<I64> { utf8.parse(s) }
  parse_i128 :: (s: Utf8) -> Option<I128> { s.parse() }
  parse_u128 :: (s: Utf8) -> Option<U128> { utf8.parse(s) }

  expose { parse_i8, parse_i64, parse_i128, parse_u128 }
}"#,
        )],
        "parse_fixed.lt",
    );
    let text = |s: &str| Vec::from([Val::Str(s.to_string())]);
    let i8_val = |n: i128| fixed(IntType::I8, IntValue::Signed(n));
    let i64_val = |n: i128| fixed(IntType::I64, IntValue::Signed(n));
    let i128_val = |n: i128| fixed(IntType::I128, IntValue::Signed(n));
    let u128_val = |n: u128| fixed(IntType::U128, IntValue::Unsigned(n));

    for (input, expected) in [
        ("-128", some(i8_val(-128))),
        ("127", some(i8_val(127))),
        ("-0", some(i8_val(0))),
        ("128", none()),
        ("-129", none()),
    ] {
        let actual = invoke(&ir, "parse_fixed", "parse_i8", text(input));
        assert!(val_eq(&actual, &expected), "parse_i8({input}): {actual:?}");
    }
    for (input, expected) in [
        ("-9223372036854775808", some(i64_val(i64::MIN as i128))),
        ("9223372036854775807", some(i64_val(i64::MAX as i128))),
        ("9223372036854775808", none()),
        ("-9223372036854775809", none()),
    ] {
        let actual = invoke(&ir, "parse_fixed", "parse_i64", text(input));
        assert!(val_eq(&actual, &expected), "parse_i64({input}): {actual:?}");
    }
    for (input, expected) in [
        (
            "-170141183460469231731687303715884105728",
            some(i128_val(i128::MIN)),
        ),
        (
            "170141183460469231731687303715884105727",
            some(i128_val(i128::MAX)),
        ),
        ("170141183460469231731687303715884105728", none()),
        ("-170141183460469231731687303715884105729", none()),
    ] {
        let actual = invoke(&ir, "parse_fixed", "parse_i128", text(input));
        assert!(
            val_eq(&actual, &expected),
            "parse_i128({input}): {actual:?}"
        );
    }
    for (input, expected) in [
        (
            "340282366920938463463374607431768211455",
            some(u128_val(u128::MAX)),
        ),
        ("340282366920938463463374607431768211456", none()),
        ("-0", none()),
    ] {
        let actual = invoke(&ir, "parse_fixed", "parse_u128", text(input));
        assert!(
            val_eq(&actual, &expected),
            "parse_u128({input}): {actual:?}"
        );
    }
}

#[test]
fn decimal_and_fixed_remainder_handle_signed_minimum() {
    assert_eq!(dec_rem((i128::MIN, 1), (-1, 1)), Ok((0, 1)));
    assert_eq!(dec_rem((-700, 2), (200, 2)), Ok((-100, 2)));
    assert_eq!(
        dec_rem((100, 1), (0, 1)),
        Err(NumError::DivisionByZero)
    );

    let ir = lower(
        &[(
            "decimal_fixed.lt",
            r#"decimal_fixed :: package {
  decimal :: use "std"
  rem :: (a: Decimal<1>, b: Decimal<1>) -> Result<Decimal<1>, NumError> { a % b }
  div_round :: (a: Decimal<0>, b: Decimal<0>) -> Result<Decimal<0>, NumError> {
    decimal.div_round(a, b, decimal.Rounding.Trunc)
  }

  expose { div_round, rem }
}"#,
        )],
        "decimal_fixed.lt",
    );
    let min_scale_one = Val::Decimal {
        coef: i128::MIN,
        scale: 1,
        width: DecimalWidth::I128,
    };
    let neg_tenth = Val::Decimal {
        coef: -1,
        scale: 1,
        width: DecimalWidth::I128,
    };
    let rem = invoke(
        &ir,
        "decimal_fixed",
        "rem",
        vec![min_scale_one.clone(), neg_tenth],
    );
    assert!(
        val_eq(
            &rem,
            &ok(Val::Decimal {
                coef: 0,
                scale: 1,
                width: DecimalWidth::I128,
            })
        ),
        "DecimalFixedRem min % -0.1: {rem:?}"
    );

    let min_scale_zero = Val::Decimal {
        coef: i128::MIN,
        scale: 0,
        width: DecimalWidth::I128,
    };
    let one = Val::Decimal {
        coef: 1,
        scale: 0,
        width: DecimalWidth::I128,
    };
    let divided = invoke(&ir, "decimal_fixed", "div_round", vec![one, min_scale_zero]);
    assert!(
        val_eq(&divided, &err(num_error(NumError::Overflow))),
        "round_rational with i128::MIN denominator: {divided:?}"
    );
}
