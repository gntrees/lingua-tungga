use std::path::PathBuf;

use lt_hir::{check_entries, MapLoader, Ty};
use lt_interp::{
    canonicalize_json, err, fixed, invoke_fn, new_ctx, ok, parse_json, pretty, some, val_eq,
    IntType, IntValue, Val,
};
use lt_ir::{lower_program, IrProgram};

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

fn u8_val(value: u128) -> Val {
    fixed(IntType::U8, IntValue::Unsigned(value))
}

fn u16_val(value: u128) -> Val {
    fixed(IntType::U16, IntValue::Unsigned(value))
}

fn u64_val(value: u128) -> Val {
    fixed(IntType::U64, IntValue::Unsigned(value))
}

#[test]
fn display_matches_target_structural_format() {
    let list = Val::List(vec![Val::Int(3), Val::Int(1), Val::Int(2)]);
    assert_eq!(pretty(&list), "List(3, 1, 2)");
    assert_eq!(
        pretty(&Val::Map(vec![(Val::Str("a".into()), Val::Int(1))])),
        "Map(a: 1)"
    );
    let dict = Val::Dict(vec![
        (Val::Str("b".into()), Val::Int(2)),
        (Val::Str("a".into()), Val::Int(1)),
    ]);
    assert_eq!(pretty(&dict), "Dict(b: 2, a: 1)");
    assert_eq!(
        pretty(&Val::Set(vec![Val::Int(1), Val::Int(2)])),
        "Set(1, 2)"
    );
    assert_eq!(pretty(&some(Val::Int(7))), "Some(7)");
    assert_eq!(pretty(&ok(Val::Str("hi".into()))), "Ok(hi)");
    assert_eq!(pretty(&err(Val::Str("bad".into()))), "Err(bad)");
    assert_eq!(pretty(&Val::Str("hello".into())), "hello");

    let ir = lower(
        &[(
            "display_format.lt",
            r#"display_format :: package {
  display :: use "std"
  show_list :: () -> Utf8 { display.to_string([3, 1, 2]) }
  show_dict :: () -> Utf8 { display.to_string(["b": 2, "a": 1]) }
  show_opt :: () -> Utf8 { `${Some(7)}` }

  expose { show_dict, show_list, show_opt }
}"#,
        )],
        "display_format.lt",
    );
    for (name, expected) in [
        ("show_list", "List(3, 1, 2)"),
        ("show_dict", "Dict(b: 2, a: 1)"),
        ("show_opt", "Some(7)"),
    ] {
        let value = invoke(&ir, "display_format", name, vec![]);
        assert!(
            val_eq(&value, &Val::Str(expected.into())),
            "{name}: {value:?}"
        );
    }
}

#[test]
fn to_string_override_wins_in_display_and_templates() {
    let ir = lower(
        &[(
            "display_override.lt",
            r#"display_override :: package {
  display :: use "std"
  Price :: struct { cents: I64 }
  to_string :: (p: Price) -> Utf8 { "5 cents" }
  make :: () -> Price { Price(cents: 5) }
  show :: (p: Price) -> Utf8 { display.to_string(p) }
  interpolate :: (p: Price) -> Utf8 { `${p}` }
  nested :: (p: Price) -> Utf8 { `${[p]}` }

  expose { Price, interpolate, make, nested, show, to_string }
}"#,
        )],
        "display_override.lt",
    );
    let price = invoke(&ir, "display_override", "make", vec![]);
    for (name, expected) in [
        ("show", "5 cents"),
        ("interpolate", "5 cents"),
        ("nested", "List(5 cents)"),
    ] {
        let value = invoke(&ir, "display_override", name, vec![price.clone()]);
        assert!(
            val_eq(&value, &Val::Str(expected.into())),
            "{name}: {value:?}"
        );
    }
}

#[test]
fn fixed_array_len_and_get_are_supported() {
    let ir = lower(
        &[(
            "array_interp.lt",
            r#"array_interp :: package {
  array :: use "std"
  len2 :: (xs: U8[2]) -> U64 { array.len(xs) }
  first :: (xs: U8[2]) -> Option<U8> { xs[0] }

  expose { first, len2 }
}"#,
        )],
        "array_interp.lt",
    );
    let xs = Val::List(vec![u8_val(7), u8_val(9)]);
    assert!(val_eq(
        &invoke(&ir, "array_interp", "len2", vec![xs.clone()]),
        &u64_val(2)
    ));
    assert!(val_eq(
        &invoke(&ir, "array_interp", "first", vec![xs]),
        &some(u8_val(7))
    ));
}

#[test]
fn utf16_length_and_get_use_code_units() {
    let ir = lower(
        &[(
            "utf16_interp.lt",
            r#"utf16_interp :: package {
  utf16 :: use "std"
  units_len :: () -> Option<U64> {
    u: Utf16 :: "A😀".to_utf16()?
    Some(utf16.len(u))
  }
  unit_at_one :: () -> Option<U16> {
    u: Utf16 :: "A😀".to_utf16()?
    utf16.get(u, 1)
  }

  expose { unit_at_one, units_len }
}"#,
        )],
        "utf16_interp.lt",
    );
    assert!(val_eq(
        &invoke(&ir, "utf16_interp", "units_len", vec![]),
        &some(u64_val(3))
    ));
    assert!(val_eq(
        &invoke(&ir, "utf16_interp", "unit_at_one", vec![]),
        &some(u16_val(55357))
    ));
}

#[test]
fn json_number_set_ordering_uses_exact_lexemes() {
    let ir = lower(&[("json_set.lt", "json_set :: package {}")], "json_set.lt");
    let ty = Ty::Set(Box::new(Ty::JsonNumber));
    let input = parse_json("[\"1.0\", \"1\"]").expect("valid JSON");
    let canonical = canonicalize_json(&ty, &input, &ir).expect("canonical set");
    assert_eq!(canonical.to_string(), "[1,1.0]");
}

#[test]
fn expect_contains_failure_message_is_deterministic() {
    let error = lt_interp::ir_interp::eval_expect(
        "contains",
        &[Val::List(vec![Val::Int(1), Val::Int(2)]), Val::Int(3)],
    )
    .expect_err("missing needle must fail");
    assert_eq!(error, "expectation failed: container does not contain 3");

    let error = lt_interp::ir_interp::eval_expect(
        "contains",
        &[Val::Str("hello".into()), Val::Str("ell".into())],
    )
    .expect("substring present");
    assert_eq!(pretty(&error), "()");
}
