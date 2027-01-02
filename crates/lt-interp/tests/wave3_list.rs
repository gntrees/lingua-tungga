use std::path::PathBuf;

use lt_hir::{check_entries, MapLoader};
use lt_interp::{fixed, invoke_fn, new_ctx, val_eq, IntType, IntValue, Val};
use lt_ir::{lower_program, IrProgram};

const SOURCE: &str = r#"wave3_list_interp :: package {
  list { List } :: use "std"

  slice :: (xs: List<I64>, start: U64, end: U64) -> List<I64> {
    list.slice(xs, start, end)
  }

  slice_receiver :: (xs: List<I64>, start: U64, end: U64) -> List<I64> {
    xs.slice(start, end)
  }

  take :: (xs: List<I64>, n: U64) -> List<I64> {
    list.take(xs, n)
  }

  take_receiver :: (xs: List<I64>, n: U64) -> List<I64> {
    xs.take(n)
  }

  drop :: (xs: List<I64>, n: U64) -> List<I64> {
    list.drop(xs, n)
  }

  drop_receiver :: (xs: List<I64>, n: U64) -> List<I64> {
    xs.drop(n)
  }

  expose {
    drop,
    drop_receiver,
    slice,
    slice_receiver,
    take,
    take_receiver,
  }
}"#;

fn lower() -> IrProgram {
    let mut loader = MapLoader::default();
    loader.add("wave3_list_interp.lt", SOURCE);
    let checked = check_entries(&[PathBuf::from("wave3_list_interp.lt")], &mut loader);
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
        .position(|module| module.name == "wave3_list_interp")
        .expect("root module");
    let mut ctx = new_ctx(100_000);
    invoke_fn(ir, module, name, args, &mut ctx).expect("interpreter invocation")
}

fn u64v(value: u128) -> Val {
    fixed(IntType::U64, IntValue::Unsigned(value))
}

fn list(items: &[i64]) -> Val {
    Val::List(items.iter().map(|value| Val::Int(*value as i128)).collect())
}

fn assert_list(actual: Val, expected: &[i64], context: &str) {
    let expected = list(expected);
    assert!(
        val_eq(&actual, &expected),
        "{context}: expected {expected:?}, got {actual:?}"
    );
}

#[test]
fn interpreter_slice_clamps_reversed_bounds_and_empty_lists() {
    let ir = lower();
    let xs = list(&[1, 2, 3, 4]);
    for (name, start, end, expected) in [
        ("slice", 1, 3, vec![2, 3]),
        ("slice_receiver", 0, 4, vec![1, 2, 3, 4]),
        ("slice", 0, 0, vec![]),
        ("slice", 2, 2, vec![]),
        ("slice", 3, 1, vec![]),
        ("slice_receiver", 1, 100, vec![2, 3, 4]),
        ("slice", 100, 200, vec![]),
    ] {
        let actual = invoke(&ir, name, vec![xs.clone(), u64v(start), u64v(end)]);
        assert_list(actual, &expected, &format!("{name}({start}, {end})"));
    }
    let actual = invoke(&ir, "slice", vec![list(&[]), u64v(0), u64v(1)]);
    assert_list(actual, &[], "slice empty");
}

#[test]
fn interpreter_take_and_drop_clamp_to_length() {
    let ir = lower();
    let xs = list(&[1, 2, 3]);
    for (name, n, expected) in [
        ("take", 2, vec![1, 2]),
        ("take_receiver", 0, vec![]),
        ("take", 9, vec![1, 2, 3]),
        ("take", 1, vec![1]),
        ("drop", 2, vec![3]),
        ("drop_receiver", 0, vec![1, 2, 3]),
        ("drop", 3, vec![]),
        ("drop", 99, vec![]),
    ] {
        let actual = invoke(&ir, name, vec![xs.clone(), u64v(n)]);
        assert_list(actual, &expected, &format!("{name}({n})"));
    }
    let actual = invoke(&ir, "take", vec![list(&[]), u64v(3)]);
    assert_list(actual, &[], "take empty");
    let actual = invoke(&ir, "drop", vec![list(&[]), u64v(1)]);
    assert_list(actual, &[], "drop empty");
}
