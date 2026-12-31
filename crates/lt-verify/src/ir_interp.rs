//! Verifier-side compatibility exports for the shared `lt-interp` IR
//! interpreter, plus the model-callback helper that needs the verifier AST
//! package module id.

pub use lt_interp::ir_interp::{
    call_ir_fn, call_ir_fn_index, call_ir_fn_val, eval_ir_binding, eval_ir_stmts, invoke_binding,
    invoke_fn, invoke_fn_index, model_fn_name, IR_MODEL_PREFIX,
};

use crate::runtime::{CallCtx, EvalResult, Runtime, Val};

pub(crate) fn call_model_callback(
    rt: &mut Runtime,
    model: &str,
    part: &str,
    args: Vec<Val>,
    ctx: &mut CallCtx,
) -> EvalResult<Val> {
    let ir = rt.ir.ok_or_else(|| "model IR unavailable".to_string())?;
    let module = rt.pkg.module_id;
    let name = model_fn_name(model, part);
    call_ir_fn(rt, ir, module, &name, args, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontend::parse_program;
    use crate::runtime::*;
    use lt_interp::ir_interp::eval_expect;

    const EXPECT_SRC: &str = r#"wave9_expect :: package {
  int, expect :: import "std"
  add8 :: (a: U8, b: U8) -> Result<U8, NumError> { int.add(a, b) }
  pass_eq :: test { expect.eq(add8(1, 2), 3) }
  fail_eq :: test { expect.eq(1, 2) }
  fail_eq_from_err :: test { expect.eq(add8(255, 1), 2) }
  pass_not_equal :: test { expect.not_equal(1, 2) }
  fail_not_equal :: test { expect.not_equal(1, 1) }
  pass_true :: test { expect.true(true) }
  fail_true :: test { expect.true(false) }
  pass_false :: test { expect.false(false) }
  fail_false :: test { expect.false(true) }
}"#;

    fn run_test(pkg: &crate::ast::Package, title: &str) -> EvalResult<Val> {
        let ir = pkg.ir_program.clone().expect("IR attached");
        let module = ir
            .modules
            .iter()
            .position(|module| module.name == "wave9_expect")
            .expect("root module");
        let test = ir.modules[module]
            .tests
            .iter()
            .find(|test| test.title == title)
            .unwrap_or_else(|| panic!("missing test {title}"));
        let mut rt = Runtime::new(pkg);
        let mut ctx = new_ctx(100_000);
        let mut env = Env::new();
        eval_ir_stmts(&test.body.stmts, &mut env, &mut rt, &ir, module, &mut ctx)
    }

    #[test]
    fn expect_assertions_pass_and_fail_with_diagnostics() {
        let pkg = parse_program(EXPECT_SRC).expect("strict parse");
        for passing in ["pass_eq", "pass_not_equal", "pass_true", "pass_false"] {
            let out = run_test(&pkg, passing);
            assert!(out.is_ok(), "{passing} should pass: {out:?}");
            assert_eq!(canonical(&out.unwrap()), canonical(&unit()));
        }
        for failing in [
            "fail_eq",
            "fail_eq_from_err",
            "fail_not_equal",
            "fail_true",
            "fail_false",
        ] {
            let err = run_test(&pkg, failing).expect_err(failing);
            assert!(
                err.contains("expectation failed"),
                "{failing} should report an expectation failure, got `{err}`"
            );
            assert!(
                !err.contains(UNSUPPORTED_CONSTRUCT),
                "{failing} must not be reported as unsupported: `{err}`"
            );
        }
    }

    #[test]
    fn expect_aliases_and_unknown_names() {
        assert!(eval_expect("equal", &[int128(4), int128(4)]).is_ok());
        assert!(eval_expect("equal", &[int128(4), int128(5)]).is_err());
        assert!(eval_expect("true", &[bool_(true)]).is_ok());
        assert!(eval_expect("false", &[bool_(false)]).is_ok());
        let err = eval_expect("bogus", &[]).expect_err("unknown expect name");
        assert!(
            err.contains(UNSUPPORTED_CONSTRUCT),
            "unknown expect names must be unsupported-construct: `{err}`"
        );
    }
}
