use std::path::PathBuf;

use lt_hir::{check_entries, FixedInt, MapLoader, Ty};
use lt_interp::{
    canonicalize_json, decode_json, encode_val, err, fixed, int, invoke_fn, new_ctx, num_error, ok,
    parse_json, val_eq, IntType, IntValue, NumError, Val,
};
use lt_ir::{lower_program, IrProgram};

const SOURCE: &str = r#"seam_math :: package {
  add8 :: (a: U8, b: U8) -> Result<U8, NumError> { a + b }
  divide :: (a: I64, b: I64) -> Result<I64, NumError> { a / b }
  answer :: () -> I64 { 42 }

  expose { add8, answer, divide }
}
"#;

fn program() -> IrProgram {
    let mut loader = MapLoader::default();
    loader.add("seam_math.lt", SOURCE);
    let checked = check_entries(&[PathBuf::from("seam_math.lt")], &mut loader);
    assert!(
        checked.is_ok(),
        "fixture diagnostics: {:?}",
        checked.diagnostics
    );
    let names: Vec<String> = checked
        .program
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();
    let (ir, diagnostics) = lower_program(&checked.program, &checked.types, names);
    assert!(diagnostics.is_empty(), "lower diagnostics: {diagnostics:?}");
    ir
}

fn invoke(ir: &IrProgram, name: &str, args: Vec<Val>) -> Val {
    let module = ir
        .modules
        .iter()
        .position(|module| module.name == "seam_math")
        .expect("root module");
    let mut ctx = new_ctx(10_000);
    invoke_fn(ir, module, name, args, &mut ctx).expect("interpreter invocation")
}

fn fixed_u8(v: u128) -> Val {
    fixed(IntType::U8, IntValue::Unsigned(v))
}

#[test]
fn interpreter_preserves_checked_fixed_width_semantics_through_public_api() {
    let ir = program();

    let sum = invoke(&ir, "add8", vec![fixed_u8(200), fixed_u8(55)]);
    assert!(val_eq(&sum, &ok(fixed_u8(255))), "unexpected sum: {sum:?}");

    let overflow = invoke(&ir, "add8", vec![fixed_u8(255), fixed_u8(1)]);
    assert!(
        val_eq(&overflow, &err(num_error(NumError::Overflow))),
        "unexpected overflow result: {overflow:?}"
    );

    let zero = invoke(&ir, "divide", vec![int(7), int(0)]);
    assert!(
        val_eq(&zero, &err(num_error(NumError::DivisionByZero))),
        "unexpected division result: {zero:?}"
    );

    let answer = invoke(&ir, "answer", vec![]);
    assert!(
        val_eq(&answer, &Val::Int(42)),
        "unexpected answer: {answer:?}"
    );
}

#[test]
fn json_codec_round_trips_through_public_api() {
    let ir = program();
    let ty = Ty::Fixed(FixedInt::U8);
    let input = parse_json("255").expect("valid JSON");

    let canonical = canonicalize_json(&ty, &input, &ir).expect("canonical JSON");
    assert_eq!(canonical.to_string(), "\"255\"");

    let decoded = decode_json(&ty, &input, &ir).expect("decode value");
    assert!(val_eq(&decoded, &fixed_u8(255)), "decoded: {decoded:?}");

    let encoded = encode_val(&ty, &decoded, &ir).expect("encode value");
    assert_eq!(encoded.to_string(), "\"255\"");

    let invalid = parse_json("256").expect("valid JSON");
    assert!(decode_json(&ty, &invalid, &ir).is_err());
}
