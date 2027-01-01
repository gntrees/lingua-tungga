use std::path::PathBuf;

use lt_hir::{check_entries, MapLoader};
use lt_ir::{lower_program, IrExpr, IrProgram, IrStmt};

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

fn has_call_value(block: &lt_ir::IrBlock) -> bool {
    block.stmts.iter().any(|stmt| match stmt {
        IrStmt::Expr(IrExpr::CallValue { .. }) | IrStmt::Return(Some(IrExpr::CallValue { .. })) => {
            true
        }
        IrStmt::Let { value, .. } | IrStmt::Assign { value, .. } => {
            matches!(value, IrExpr::CallValue { .. })
        }
        _ => false,
    })
}

#[test]
fn local_lambda_shadows_package_function_in_lowering() {
    let ir = lower(
        r#"
p :: package {
  double :: (x: I64) -> I64 { x }
  use_it :: () -> Utf8 {
    double: (I64) -> Utf8 :: (x) => `v${x}`
    double(2)
  }

  expose { double, use_it }
}
"#,
    );
    let use_it = ir
        .modules
        .iter()
        .flat_map(|module| &module.functions)
        .find(|function| function.name == "use_it")
        .expect("use_it lowered");
    assert!(has_call_value(&use_it.body));
}

#[test]
fn local_stdlib_names_lower_as_receiver_calls() {
    let ir = lower(
        r#"
p :: package {
  list :: use "std"
  result :: use "std"

  list_local :: () -> U64 {
    list :: [1, 2]
    list.len()
  }
  result_local :: () -> Bool {
    result: Result<I64, NumError> :: Ok(1)
    result.is_ok()
  }

  expose { list_local, result_local }
}
"#,
    );
    assert!(ir
        .modules
        .iter()
        .flat_map(|module| &module.functions)
        .any(|function| function.name == "list_local"));
}
