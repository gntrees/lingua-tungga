use std::path::PathBuf;

use lt_hir::{check_entries, MapLoader};
use lt_ir::{lower_program, IrProgram};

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
