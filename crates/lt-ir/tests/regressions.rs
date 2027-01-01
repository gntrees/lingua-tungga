use std::path::PathBuf;

use lt_hir::{check_entries, MapLoader, Ty};
use lt_ir::{
    lower_program, prelude_is_referenced, runtime_check_name, IrBlock, IrExpr, IrPredicate,
    IrProgram, IrStmt,
};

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

fn find_calls(block: &IrBlock, out: &mut Vec<(String, Vec<Ty>)>) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Let { value, .. } | IrStmt::Assign { value, .. } => find_calls_expr(value, out),
            IrStmt::Return(Some(value)) | IrStmt::Expr(value) => find_calls_expr(value, out),
            IrStmt::For { iter, body, .. } => {
                find_calls_expr(iter, out);
                find_calls(body, out);
            }
            IrStmt::While { cond, body } => {
                find_calls_expr(cond, out);
                find_calls(body, out);
            }
            IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => {}
        }
    }
}

fn find_calls_expr(expr: &IrExpr, out: &mut Vec<(String, Vec<Ty>)>) {
    match expr {
        IrExpr::FnCall {
            name, type_args, ..
        } => out.push((name.clone(), type_args.clone())),
        IrExpr::CallValue { callee, args, .. } => {
            find_calls_expr(callee, out);
            for arg in args {
                find_calls_expr(arg, out);
            }
        }
        IrExpr::Bin { lhs, rhs, .. } => {
            find_calls_expr(lhs, out);
            find_calls_expr(rhs, out);
        }
        IrExpr::Un { value, .. }
        | IrExpr::Field { base: value, .. }
        | IrExpr::Upcast { value, .. }
        | IrExpr::Try { value, .. }
        | IrExpr::WrapFnPtr { value, .. } => find_calls_expr(value, out),
        IrExpr::Builtin { receiver, args, .. } => {
            find_calls_expr(receiver, out);
            for arg in args {
                find_calls_expr(arg, out);
            }
        }
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            find_calls_expr(cond, out);
            find_calls(then_block, out);
            if let Some(branch) = else_branch {
                match branch {
                    lt_ir::IrElse::Block(block) => find_calls(block, out),
                    lt_ir::IrElse::If(expr) => find_calls_expr(expr, out),
                }
            }
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            find_calls_expr(scrutinee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    find_calls_expr(guard, out);
                }
                find_calls(&arm.body, out);
            }
        }
        IrExpr::List { items, .. } => {
            for item in items {
                find_calls_expr(item, out);
            }
        }
        _ => {}
    }
}

#[test]
fn match_guard_prelude_reference_is_seen() {
    let ir = lower(
        r#"
p :: package {
  ord { Ordering } :: use "std"

  pick :: (a: Option<I64>, b: I64) -> I64 {
    match a {
      Some(x) if ord.cmp(x, b) == Ordering.Less => 1
      _ => 2
    }
  }

  expose { pick }
}
"#,
    );
    assert!(prelude_is_referenced(&ir));
}

#[test]
fn builtin_result_type_prelude_reference_is_seen() {
    let ir = lower(
        r#"
p :: package {
  list { List } :: use "std"

  count :: (xs: List<I64>) -> U64 { xs.enumerate().len() }

  expose { count }
}
"#,
    );
    assert!(prelude_is_referenced(&ir));
}

#[test]
fn generic_receiver_call_uses_concrete_receiver_type_args() {
    let ir = lower(
        r#"
p :: package {
  Box<T> :: enum {
    Empty
    Full(T)
  }
  show<T> :: (b: Box<T>) -> I64 {
    match b {
      Box.Empty => 0
      Box.Full(_) => 1
    }
  }
  use_it :: (b: Box<I64>) -> I64 { b.show() }

  expose { Box, show, use_it }
}
"#,
    );
    let mut calls = Vec::new();
    for module in &ir.modules {
        for function in &module.functions {
            find_calls(&function.body, &mut calls);
        }
    }
    let show = calls
        .iter()
        .find(|(name, _)| name == "show")
        .expect("show receiver call lowered");
    assert_eq!(show.1, vec![Ty::Fixed(lt_hir::FixedInt::I64)]);
}

#[test]
fn lowers_refine_and_invariant_metadata_for_runtime_checks() {
    let ir = lower(
        r#"
p :: package {
  Month :: api refine U8 where self >= 1 && self <= 12
  Fallback :: refine U8 where if self > 0 { self <= 12 } else { false }
  Range :: api struct {
    lo: I64
    hi: I64
  } invariant lo <= hi
  Color :: api enum {
    Red
    Green
  } invariant self == Color.Red || self == Color.Green

  expose { Color, Month, Range }
}
"#,
    );
    let module = &ir.modules[0];
    assert_eq!(module.refines.len(), 2);
    assert_eq!(module.refines[0].name, "Month");
    assert_eq!(module.refines[0].base, Ty::Fixed(lt_hir::FixedInt::U8));
    assert!(matches!(
        module.refines[0].predicate,
        IrPredicate::Binary {
            op: lt_ir::BinOp::And,
            ..
        }
    ));
    assert!(!module.refines[1].is_export);
    assert!(!module.refines[1].is_api);
    assert!(matches!(
        module.refines[1].predicate,
        IrPredicate::Unsupported { .. }
    ));
    let range = module.structs.iter().find(|s| s.name == "Range").unwrap();
    assert!(matches!(
        range.invariant,
        Some(IrPredicate::Binary {
            op: lt_ir::BinOp::Le,
            ..
        })
    ));
    let color = module.enums.iter().find(|e| e.name == "Color").unwrap();
    assert!(matches!(
        color.invariant,
        Some(IrPredicate::Binary {
            op: lt_ir::BinOp::Or,
            ..
        })
    ));
    assert_eq!(runtime_check_name("Month"), "check_month");
    assert_eq!(runtime_check_name("Range"), "check_range");
    assert_eq!(runtime_check_name("HTTPServer"), "check_h_t_t_p_server");
}

#[test]
fn api_abi_declarations_carry_the_flag_and_a_strict_boundary() {
    let mut loader = MapLoader::new();
    let source = r#"
p :: package {
  Box :: api abi struct {
    value: I64
  }

  Color :: api abi enum {
    Red
    Green(I64)
  }

  Counter :: api abi handle

  echo :: api abi (b: Box) -> Box { b }

  plain :: api (n: I64) -> I64 { n }

  expose { Box, Color, Counter, echo, plain }
}
"#;
    loader.add("p.lt", source);
    let checked = check_entries(&[PathBuf::from("p.lt")], &mut loader);
    assert!(checked.is_ok(), "type errors: {:#?}", checked.diagnostics);
    let names = checked
        .program
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();
    let (ir, diagnostics) = lt_ir::lower_program_with_boundary(
        &checked.program,
        &checked.types,
        names,
        lt_hir::BoundaryMode::Trap,
    );
    assert!(diagnostics.is_empty(), "lowering errors: {diagnostics:#?}");
    let module = &ir.modules[0];
    assert!(
        module
            .structs
            .iter()
            .find(|s| s.name == "Box")
            .unwrap()
            .is_abi
    );
    assert!(
        module
            .enums
            .iter()
            .find(|e| e.name == "Color")
            .unwrap()
            .is_abi
    );
    assert!(
        module
            .handles
            .iter()
            .find(|h| h.name == "Counter")
            .unwrap()
            .is_abi
    );
    let echo = module.functions.iter().find(|f| f.name == "echo").unwrap();
    assert!(echo.is_abi);
    assert_eq!(echo.boundary, lt_hir::BoundaryMode::Strict);
    let plain = module.functions.iter().find(|f| f.name == "plain").unwrap();
    assert!(!plain.is_abi);
    assert_eq!(plain.boundary, lt_hir::BoundaryMode::Trap);
}
