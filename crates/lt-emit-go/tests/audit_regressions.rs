use std::path::{Path, PathBuf};

use lt_emit_go::{emit_package, emit_package_with_tests, emit_usage, EmittedFile};
use lt_hir::{check_entries, MapLoader};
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

fn emit(files: &[(&str, &str)], entry: &str) -> Vec<EmittedFile> {
    emit_package(&lower(files, entry))
}

fn find<'a>(files: &'a [EmittedFile], path: &str) -> &'a str {
    files
        .iter()
        .find(|file| file.path == Path::new(path))
        .unwrap_or_else(|| panic!("missing emitted file `{path}`"))
        .contents
        .as_str()
}

#[test]
fn mutable_non_native_map_uses_insert_and_remove_methods() {
    let src = r#"map_mut :: package {
  map { Map } :: use "std"
  Key :: struct { n: I64 }
  f :: (k: Key) -> U64 {
    m: Map<Key, I64> := map.empty()
    m = m.insert(k, 1)
    m = m.remove(k)
    m.len()
  }

  expose { Key, f }
}"#;
    let files = emit(&[("map_mut.lt", src)], "map_mut.lt");
    let module = find(&files, "gen/map_mut/map_mut.go");
    assert!(!module.contains("InsertMut"), "{module}");
    assert!(!module.contains("RemoveMut"), "{module}");
    assert!(module.contains(".Insert("), "{module}");
    assert!(module.contains(".Remove("), "{module}");
}

#[test]
fn underscore_distinct_fields_and_locals_are_injective() {
    let src = r#"names :: package {
  Holder :: struct {
    _z: I64
    z: I64
    a_b: I64
    a__b: I64
  }
  f :: (_x: I64, x_: I64) -> I64 {
    if _x == x_ { _x } else { x_ }
  }
  g :: () -> I64 {
    x: I64 :: 1
    x_: I64 :: 2
    x
  }

  expose { Holder, f, g }
}"#;
    let files = emit(&[("names.lt", src)], "names.lt");
    let module = find(&files, "gen/names/names.go");
    assert!(module.contains("LtEsc___z"), "{module}");
    assert!(module.contains("LtEsc_a____b"), "{module}");
    assert!(
        module.contains("Lt_NamesF(X_ int64, ltEsc_x__ int64)"),
        "{module}"
    );
    assert!(module.contains("ltEsc_x__ := int64(2)"), "{module}");
}

#[test]
fn generic_call_with_erased_type_argument_keeps_explicit_type_args() {
    let src = r#"generic_call :: package {
  wrap<T> :: (x: T) -> Option<T> { Some(x) }
  outer<T> :: (x: T) -> Option<T> { wrap(x) }

  expose { outer, wrap }
}"#;
    let files = emit(&[("generic_call.lt", src)], "generic_call.lt");
    let module = find(&files, "gen/generic_call/generic_call.go");
    assert!(module.contains("[T]("), "{module}");
}

#[test]
fn enum_display_override_registers_before_package_bindings() {
    let src = r#"override_init :: package {
  display :: use "std"
  E :: enum { A }
  to_string :: (e: E) -> Utf8 { "custom" }
  SHOWN: Utf8 :: display.to_string(E.A)

  expose { E, SHOWN }
}"#;
    let files = emit(&[("override_init.lt", src)], "override_init.lt");
    let module = find(&files, "gen/override_init/override_init.go");
    assert!(!module.contains("func init()"), "{module}");
    let register = module
        .find("RegisterDisplay")
        .expect("override registration");
    let binding = module.find("Shown").expect("binding");
    assert!(register < binding, "override registers too late:\n{module}");
}

#[test]
fn usage_bridge_does_not_import_modules_only_used_by_main() {
    let a = r#"a :: package {
  expect :: use "std"
  b :: use
  helper :: (x: I64) -> I64 { x }
  call_b :: test { expect.eq(b.answer(), 7) }
  call_helper :: test { expect.eq(helper(1), 1) }
}"#;
    let b = r#"b :: package {
  answer :: () -> I64 { 7 }

  expose { answer }
}"#;
    let ir = lower(&[("a.lt", a), ("b.lt", b)], "a.lt");
    let files = emit_usage(&ir);
    let main = files
        .iter()
        .find(|file| file.path == Path::new("usage/a/main.go"))
        .expect("usage main");
    assert!(main.contents.contains("gen/b"), "{}", main.contents);
    let bridge = files
        .iter()
        .find(|file| file.path == Path::new("gen/a/a_usage_bridge.go"))
        .expect("usage bridge");
    assert!(!bridge.contents.contains("gen/b"), "{}", bridge.contents);
}

#[test]
fn unit_values_use_struct_and_immediate_calls_in_value_positions() {
    let src = r#"unit_value :: package {
  list { List } :: use "std"
  tick :: () { }
  xs :: () -> U64 {
    values :: [tick()]
    values.len()
  }
  some_tick :: () -> U64 {
    o :: Some(tick())
    match o {
      Some(_) => 1
      None => 0
    }
  }

  expose { some_tick, xs }
}"#;
    let files = emit(&[("unit_value.lt", src)], "unit_value.lt");
    let module = find(&files, "gen/unit_value/unit_value.go");
    assert!(module.contains("[]struct{}"), "{module}");
    assert!(module.contains("func() struct{} {"), "{module}");
}

#[test]
fn unit_function_types_omit_the_return_value() {
    let src = r#"unit_fn_ty :: package {
  expect :: use "std"
  ignore :: (x: I64) { }
  apply :: (f: (I64)) -> I64 {
    f(0)
    42
  }
  run :: test {
    expect.eq(apply(ignore), 42)
  }

  expose { apply }
}"#;
    let files = emit(&[("unit_fn_ty.lt", src)], "unit_fn_ty.lt");
    let module = find(&files, "gen/unit_fn_ty/unit_fn_ty.go");
    assert!(
        module.contains("func Lt_UnitFnTyApply(f func(int64)) int64"),
        "{module}"
    );
    assert!(module.contains("func ignore(x int64)"), "{module}");
}

#[test]
fn emitted_tests_avoid_parameter_name_collision_for_t() {
    let src = r#"test_t :: package {
  expect :: use "std"
  uses_t :: test {
    t: I64 :: 1
    expect.eq(t, 1)
  }
}"#;
    let ir = lower(&[("test_t.lt", src)], "test_t.lt");
    let files = emit_package_with_tests(&ir);
    let tests = find(&files, "gen/test_t/test_t_test.go");
    assert!(tests.contains("func TestUsesT(t *testing.T)"), "{tests}");
    assert!(tests.contains("t_ := int64(1)"), "{tests}");
    assert!(tests.contains("lt.ExpectEqual(t_, int64(1))"), "{tests}");
}

#[test]
fn predicate_negative_minimum_literals_render_without_overflow() {
    let src = r#"pred_min_go :: package {
  I8HexMin :: refine I8 where self >= -0x80
  I8DecMin :: refine I8 where self >= -128
  I64Min :: refine I64 where self >= -9223372036854775808

  expose { I8DecMin, I8HexMin, I64Min }
}"#;
    let files = emit(&[("pred_min_go.lt", src)], "pred_min_go.lt");
    let module = find(&files, "gen/pred_min_go/pred_min_go.go");
    assert!(module.contains("int8(-128)"), "{module}");
    assert!(module.contains("int64(-9223372036854775808)"), "{module}");
    assert!(!module.contains("Unsupported refine"), "{module}");
}
