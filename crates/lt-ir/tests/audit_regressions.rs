use std::path::PathBuf;

use lt_hir::{check_entries, MapLoader};
use lt_ir::{lower_program, IrProgram, IrStmt};

fn lower(source: &str) -> IrProgram {
    let mut loader = MapLoader::new();
    loader.add("p.lt", source);
    let checked = check_entries(&[PathBuf::from("p.lt")], &mut loader);
    assert!(checked.is_ok(), "type errors: {:#?}", checked.diagnostics);
    let names = checked
        .program
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();
    let (ir, diagnostics) = lower_program(&checked.program, &checked.types, names);
    assert!(diagnostics.is_empty(), "lowering errors: {diagnostics:#?}");
    ir
}

#[test]
fn bindings_ordered_after_bindings_read_by_called_functions() {
    let ir = lower(
        r#"indirect :: package {
  export read :: () -> I64 { A }
  export A :: helper()
  B :: 2
  helper :: () -> I64 { B }
}"#,
    );
    let module = ir
        .modules
        .iter()
        .find(|module| module.name == "indirect")
        .expect("indirect module");
    let names: Vec<&str> = module
        .bindings
        .iter()
        .map(|binding| binding.name.as_str())
        .collect();
    let b = names
        .iter()
        .position(|name| *name == "B")
        .expect("B binding");
    let a = names
        .iter()
        .position(|name| *name == "A")
        .expect("A binding");
    assert!(b < a, "expected B before A, got {names:?}");
}

#[test]
fn bindings_ordered_after_callee_binding_in_call_value() {
    let ir = lower(
        r#"call_value :: package {
  export A :: F(1)
  F :: (x: I64) => x
}"#,
    );
    let module = ir
        .modules
        .iter()
        .find(|module| module.name == "call_value")
        .expect("call_value module");
    let names: Vec<&str> = module
        .bindings
        .iter()
        .map(|binding| binding.name.as_str())
        .collect();
    let f = names
        .iter()
        .position(|name| *name == "F")
        .expect("F binding");
    let a = names
        .iter()
        .position(|name| *name == "A")
        .expect("A binding");
    assert!(f < a, "expected F before A, got {names:?}");
}

#[test]
fn generic_struct_construction_substitutes_field_types_before_coercion() {
    let ir = lower(
        r#"generic_struct :: package {
  export Base :: struct { id: I64 }
  export Derived :: struct {
    embed b: Base
    extra: I64
  }
  export Box<T> :: struct { item: T }
  export make :: (d: Derived) -> Box<Base> { Box(item: d) }
}"#,
    );
    let module = ir
        .modules
        .iter()
        .find(|module| module.name == "generic_struct")
        .expect("generic_struct module");
    let debug = format!("{module:?}");
    assert!(
        debug.contains("Upcast"),
        "generic field coercion lost the embed upcast: {debug}"
    );
}

#[test]
fn callback_lambda_return_matches_its_ir_return_type() {
    let ir = lower(
        r#"callback_return :: package {
  list { List } :: import "std"
  export Base :: struct { id: I64 }
  export Derived :: struct {
    embed b: Base
    extra: I64
  }
  export make :: (xs: List<I64>) -> Base {
    xs.fold(
      Derived(b: Base(id: 0), extra: 0),
      (acc, x) => { return Derived(b: acc, extra: x) },
    )
  }
}"#,
    );
    let module = ir
        .modules
        .iter()
        .find(|module| module.name == "callback_return")
        .expect("callback_return module");
    let debug = format!("{module:?}");
    assert!(
        !debug.contains("Return(Some(Upcast"),
        "callback return was coerced against the enclosing return type: {debug}"
    );
}

#[test]
fn match_arm_bindings_shadow_packages_and_outer_locals_in_scope() {
    let ir = lower(
        r#"match_scope :: package {
  list { List } :: import "std"
  export f :: (o: Option<List<I64>>) -> Option<U64> {
    match o {
      Some(list) => Some(list.len())
      None => None
    }
  }
}"#,
    );
    let module = ir
        .modules
        .iter()
        .find(|module| module.name == "match_scope")
        .expect("match_scope module");
    let debug = format!("{module:?}");
    assert!(
        !debug.contains("Unsupported") && !debug.contains("\"undefined\""),
        "match arm binding was not treated as a local: {debug}"
    );
}

#[test]
fn generic_jsx_children_use_instantiated_element_type() {
    let ir = lower(
        r#"generic_jsx :: package {
  list { List } :: import "std"
  export Box<T> :: struct { children: List<T> }
  export make :: () -> Box<I64> { <Box>{1}</Box> }
}"#,
    );
    let module = ir
        .modules
        .iter()
        .find(|module| module.name == "generic_jsx")
        .expect("generic_jsx module");
    let debug = format!("{module:?}");
    assert!(
        debug.contains("ty: List(Fixed(I64))"),
        "JSX children list did not use the instantiated element type: {debug}"
    );
}

#[test]
fn while_condition_capture_prelude_runs_each_iteration() {
    let ir = lower(
        r#"while_capture :: package {
  export f :: () -> I64 {
    n := 0
    while (() => n < 3)() {
      n = 4
    }
    n
  }
}"#,
    );
    let module = ir
        .modules
        .iter()
        .find(|module| module.name == "while_capture")
        .expect("while_capture module");
    let f = module
        .functions
        .iter()
        .find(|function| function.name == "f")
        .expect("f function");
    assert!(
        matches!(f.body.stmts.get(1), Some(IrStmt::While { .. })),
        "unexpected statements: {:#?}",
        f.body.stmts
    );
    assert_eq!(
        f.body.stmts.len(),
        3,
        "condition snapshot was hoisted out of the loop: {:#?}",
        f.body.stmts
    );
}

#[test]
fn nested_lambda_capture_snapshots_are_not_emitted_after_their_uses() {
    let ir = lower(
        r#"nested_capture :: package {
  export f :: (n: I64) -> I64 {
    outer := () => {
      a := n
      inner := () => a
      inner()
    }
    outer()
  }
}"#,
    );
    let module = ir
        .modules
        .iter()
        .find(|module| module.name == "nested_capture")
        .expect("nested_capture module");
    let f = module
        .functions
        .iter()
        .find(|function| function.name == "f")
        .expect("f function");
    let debug = format!("{f:?}");
    let first = debug.find("captured_value").expect("capture snapshot");
    assert!(
        debug[..first].ends_with("name: \""),
        "snapshot was used before its declaration: {debug}"
    );
}

#[test]
fn match_guard_capture_prelude_is_not_hoisted_before_scrutinee() {
    let ir = lower(
        r#"guard_capture :: package {
  export f :: () -> I64 {
    n := 0
    match (if true {
      n = 1
      Some(0)
    } else {
      None
    }) {
      Some(_) if (() => n > 0)() => 1
      _ => 0
    }
  }
}"#,
    );
    let module = ir
        .modules
        .iter()
        .find(|module| module.name == "guard_capture")
        .expect("guard_capture module");
    let f = module
        .functions
        .iter()
        .find(|function| function.name == "f")
        .expect("f function");
    assert_eq!(
        f.body.stmts.len(),
        2,
        "guard snapshot was hoisted before the scrutinee: {:#?}",
        f.body.stmts
    );
}
