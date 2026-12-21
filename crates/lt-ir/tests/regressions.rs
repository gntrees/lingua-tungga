use std::path::PathBuf;

use lt_hir::{check_entries, MapLoader, Ty};
use lt_ir::{lower_program, prelude_is_referenced, IrBlock, IrExpr, IrProgram, IrStmt};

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
  export pick :: (a: Option<I64>, b: I64) -> I64 {
    match a {
      Some(x) if ord.cmp(x, b) == Ordering.Less => 1
      _ => 2
    }
  }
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
  export count :: (xs: List<I64>) -> U64 { xs.enumerate().len() }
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
  export Box<T> :: enum {
    Empty
    Full(T)
  }
  export show<T> :: (b: Box<T>) -> I64 {
    match b {
      Box.Empty => 0
      Box.Full(_) => 1
    }
  }
  export use_it :: (b: Box<I64>) -> I64 { b.show() }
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
