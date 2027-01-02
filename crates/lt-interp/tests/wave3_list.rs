use std::path::PathBuf;

use lt_hir::{check_entries, MapLoader};
use lt_interp::{fixed, invoke_fn, new_ctx, none, some, val_eq, IntType, IntValue, Val};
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

  nothing :: () -> List<I64> {
    []
  }

  flat_map_pairs :: (xs: List<I64>) -> List<I64> {
    list.flat_map(xs, (x) => [x, x])
  }

  flat_map_ordered :: (xs: List<I64>) -> List<I64> {
    list.flat_map(xs, (x) => if x == 2 { [8, 7] } else { [x] })
  }

  flat_map_receiver :: (xs: List<I64>) -> List<I64> {
    xs.flat_map((x) => [x])
  }

  flat_map_empty :: (xs: List<I64>) -> List<I64> {
    list.flat_map(xs, (x) => nothing())
  }

  unique :: (xs: List<I64>) -> List<I64> {
    list.unique(xs)
  }

  unique_receiver :: (xs: List<I64>) -> List<I64> {
    xs.unique()
  }

  unique_strings :: (xs: List<Utf8>) -> List<Utf8> {
    list.unique(xs)
  }

  min :: (xs: List<I64>) -> Option<I64> {
    list.min(xs)
  }

  max :: (xs: List<I64>) -> Option<I64> {
    xs.max()
  }

  min_strings :: (xs: List<Utf8>) -> Option<Utf8> {
    list.min(xs)
  }

  max_strings :: (xs: List<Utf8>) -> Option<Utf8> {
    xs.max()
  }

  expose {
    drop,
    drop_receiver,
    flat_map_empty,
    flat_map_ordered,
    flat_map_pairs,
    flat_map_receiver,
    max,
    max_strings,
    min,
    min_strings,
    slice,
    slice_receiver,
    take,
    take_receiver,
    unique,
    unique_receiver,
    unique_strings,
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

fn string_list(items: &[&str]) -> Val {
    Val::List(items.iter().map(|s| Val::Str((*s).to_string())).collect())
}

#[test]
fn interpreter_flat_map_preserves_order_and_handles_empty_results() {
    let ir = lower();
    let xs = list(&[1, 2, 3]);
    assert_list(
        invoke(&ir, "flat_map_pairs", vec![xs.clone()]),
        &[1, 1, 2, 2, 3, 3],
        "flat_map_pairs",
    );
    assert_list(
        invoke(&ir, "flat_map_ordered", vec![xs.clone()]),
        &[1, 8, 7, 3],
        "flat_map_ordered",
    );
    assert_list(
        invoke(&ir, "flat_map_receiver", vec![xs.clone()]),
        &[1, 2, 3],
        "flat_map_receiver",
    );
    assert_list(
        invoke(&ir, "flat_map_empty", vec![xs]),
        &[],
        "flat_map_empty on non-empty input",
    );
    assert_list(
        invoke(&ir, "flat_map_pairs", vec![list(&[])]),
        &[],
        "flat_map_pairs on empty input",
    );
}

#[test]
fn interpreter_unique_keeps_first_occurrence() {
    let ir = lower();
    assert_list(
        invoke(&ir, "unique", vec![list(&[3, 1, 3, 2, 1, 2])]),
        &[3, 1, 2],
        "unique namespace",
    );
    assert_list(
        invoke(&ir, "unique_receiver", vec![list(&[1, 1, 2, 1])]),
        &[1, 2],
        "unique receiver",
    );
    assert_list(invoke(&ir, "unique", vec![list(&[])]), &[], "unique empty");
    let expected = string_list(&["b", "a"]);
    let actual = invoke(&ir, "unique_strings", vec![string_list(&["b", "a", "b"])]);
    assert!(
        val_eq(&actual, &expected),
        "unique strings: expected {expected:?}, got {actual:?}"
    );
}

#[test]
fn interpreter_min_and_max_handle_empty_and_ties() {
    let ir = lower();
    let xs = list(&[3, 1, 2, 1]);
    assert!(val_eq(
        &invoke(&ir, "min", vec![xs.clone()]),
        &some(int_val(1))
    ));
    assert!(val_eq(
        &invoke(&ir, "max", vec![xs.clone()]),
        &some(int_val(3))
    ));
    assert!(val_eq(
        &invoke(&ir, "min", vec![list(&[4, 2, 4])]),
        &some(int_val(2))
    ));
    assert!(val_eq(
        &invoke(&ir, "max", vec![list(&[4, 2, 4])]),
        &some(int_val(4))
    ));
    assert!(val_eq(&invoke(&ir, "min", vec![list(&[])]), &none()));
    assert!(val_eq(&invoke(&ir, "max", vec![list(&[])]), &none()));
    assert!(val_eq(
        &invoke(&ir, "min_strings", vec![string_list(&["b", "a", "b"])]),
        &some(Val::Str("a".to_string()))
    ));
    assert!(val_eq(
        &invoke(&ir, "max_strings", vec![string_list(&["b", "a", "c"])]),
        &some(Val::Str("c".to_string()))
    ));
}

fn int_val(value: i128) -> Val {
    Val::Int(value)
}

#[test]
fn interpreter_list_index_helpers_reject_non_numeric_arguments() {
    let ir = lower();
    let module = ir
        .modules
        .iter()
        .position(|module| module.name == "wave3_list_interp")
        .expect("root module");
    let mut ctx = new_ctx(1_000);
    let bad = Val::Str("not-a-number".to_string());

    let error = invoke_fn(
        &ir,
        module,
        "slice",
        vec![list(&[1, 2, 3]), bad.clone(), u64v(1)],
        &mut ctx,
    )
    .expect_err("non-numeric slice start must fail");
    assert!(
        error.message.contains("slice() start expects Int"),
        "unexpected slice start error: {error:?}"
    );

    let error = invoke_fn(
        &ir,
        module,
        "slice",
        vec![list(&[1, 2, 3]), u64v(0), bad.clone()],
        &mut ctx,
    )
    .expect_err("non-numeric slice end must fail");
    assert!(
        error.message.contains("slice() end expects Int"),
        "unexpected slice end error: {error:?}"
    );

    for (name, expected) in [
        ("take", "take() count expects Int"),
        ("drop", "drop() count expects Int"),
    ] {
        let error = invoke_fn(
            &ir,
            module,
            name,
            vec![list(&[1, 2, 3]), bad.clone()],
            &mut ctx,
        )
        .expect_err("non-numeric count must fail");
        assert!(
            error.message.contains(expected),
            "unexpected {name} error: {error:?}"
        );
    }
}
