// Slice T / A8: one Rust interpreter over the compiler IR (`lt-ir`).
//
// These integration tests build real `.lt` sources through lt-syntax / lt-hir /
// lt-ir (via the verifier frontend), assert the IR is attached, and exercise
// Tier 1 contracts, Tier 2 models and Tier 4 runtime `check_<type>` calls
// through that interpreter.

use lt_ir::IrProgram;
use lt_verify::ast::Expr;
use lt_verify::frontend::{parse_files, parse_program};
use lt_verify::int::{checked_add, checked_div, checked_neg, checked_rem};
use lt_verify::int::{IntType, IntValue, NumError};
use lt_verify::model::verify_model;
use lt_verify::obligation::Status;
use lt_verify::property::{tier1_options, verify_contracts};
use lt_verify::runtime::{
    canonical, err, fixed, int, new_ctx, none, num_error, ok, some, Runtime, Val,
};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("lt-verify-a8-{}-{}-{}", tag, std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn u8v(v: u128) -> Val {
    fixed(IntType::U8, IntValue::Unsigned(v))
}
fn i8v(v: i128) -> Val {
    fixed(IntType::I8, IntValue::Signed(v))
}

fn call(pkg: &lt_verify::ast::Package, name: &str, args: Vec<Val>) -> Val {
    let mut rt = Runtime::new(pkg);
    let mut ctx = new_ctx(200000);
    rt.call_fn(name, args, &mut ctx).expect("runtime call")
}

const D2_SRC: &str = r#"a8_fixed :: package {
  int :: use "std"
  add8 :: (a: U8, b: U8) -> Result<U8, NumError> { int.add(a, b) }
  bare_add8 :: (a: U8, b: U8) -> Result<U8, NumError> { a + b }
  div_i8 :: (a: I8, b: I8) -> Result<I8, NumError> { int.div(a, b) }
  rem_i8 :: (a: I8, b: I8) -> Result<I8, NumError> { int.rem(a, b) }
  bare_div_i8 :: (a: I8, b: I8) -> Result<I8, NumError> { a / b }
  bare_rem_i8 :: (a: I8, b: I8) -> Result<I8, NumError> { a % b }
  neg_i8 :: (a: I8) -> Result<I8, NumError> { int.neg(a) }

  expose { add8, bare_add8, bare_div_i8, bare_rem_i8, div_i8, neg_i8, rem_i8 }
}"#;

#[test]
fn ir_interpreter_enforces_d2_fixed_width_semantics() {
    let pkg = parse_program(D2_SRC).expect("strict parse");
    let ir: &IrProgram = pkg
        .ir_program
        .as_deref()
        .expect("compiler IR must be attached for a well-typed source");
    let funcs: Vec<&str> = ir
        .modules
        .iter()
        .flat_map(|m| m.functions.iter().map(|f| f.name.as_str()))
        .collect();
    for expected in ["add8", "bare_add8", "div_i8", "rem_i8", "neg_i8"] {
        assert!(
            funcs.contains(&expected),
            "IR missing compiled fn {expected}"
        );
    }

    assert_eq!(
        canonical(&call(&pkg, "add8", vec![int(250), int(5)])),
        canonical(&ok(u8v(255)))
    );
    assert_eq!(
        canonical(&call(&pkg, "add8", vec![int(255), int(1)])),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call(&pkg, "bare_add8", vec![int(255), int(1)])),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call(&pkg, "bare_add8", vec![int(7), int(0)])),
        canonical(&ok(u8v(7)))
    );

    // Truncating division and dividend-signed remainder.
    assert_eq!(
        canonical(&call(&pkg, "div_i8", vec![int(-7), int(2)])),
        canonical(&ok(i8v(-3)))
    );
    assert_eq!(
        canonical(&call(&pkg, "rem_i8", vec![int(-7), int(2)])),
        canonical(&ok(i8v(-1)))
    );
    assert_eq!(
        canonical(&call(&pkg, "div_i8", vec![int(7), int(-2)])),
        canonical(&ok(i8v(-3)))
    );
    assert_eq!(
        canonical(&call(&pkg, "rem_i8", vec![int(7), int(-2)])),
        canonical(&ok(i8v(1)))
    );
    assert_eq!(
        canonical(&call(&pkg, "bare_div_i8", vec![int(-7), int(2)])),
        canonical(&ok(i8v(-3)))
    );
    assert_eq!(
        canonical(&call(&pkg, "bare_rem_i8", vec![int(-7), int(2)])),
        canonical(&ok(i8v(-1)))
    );

    // MIN / -1 overflows; MIN % -1 is Ok(0).
    assert_eq!(
        canonical(&call(&pkg, "div_i8", vec![int(-128), int(-1)])),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call(&pkg, "rem_i8", vec![int(-128), int(-1)])),
        canonical(&ok(i8v(0)))
    );
    assert_eq!(
        canonical(&call(&pkg, "neg_i8", vec![int(-128)])),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call(&pkg, "neg_i8", vec![int(5)])),
        canonical(&ok(i8v(-5)))
    );
    assert_eq!(
        canonical(&call(&pkg, "rem_i8", vec![int(7), int(0)])),
        canonical(&err(num_error(NumError::DivisionByZero)))
    );

    // Value-level checks share the same D2 rules.
    assert_eq!(
        checked_add(IntType::U8, IntValue::Unsigned(255), IntValue::Unsigned(1)),
        Err(NumError::Overflow)
    );
    assert_eq!(
        checked_div(IntType::I8, IntValue::Signed(-128), IntValue::Signed(-1)),
        Err(NumError::Overflow)
    );
    assert_eq!(
        checked_rem(IntType::I8, IntValue::Signed(-128), IntValue::Signed(-1)),
        Ok(IntValue::Signed(0))
    );
    assert_eq!(
        checked_neg(IntType::I8, IntValue::Signed(-128)),
        Err(NumError::Overflow)
    );
}

#[test]
fn compiled_calls_are_authoritative_over_the_ast_fallback() {
    let pkg = parse_program(D2_SRC).expect("strict parse");
    assert!(pkg.ir_program.is_some());
    // Corrupt the verifier AST function body. The IR interpreter is
    // authoritative for compiled calls, so the result must remain correct.
    let mut corrupted = pkg.clone();
    corrupted.functions[0].body = vec![lt_verify::ast::Stmt::Expr(Expr {
        kind: lt_verify::ast::ExprKind::Unsupported {
            what: "ast-body-must-not-run".to_string(),
        },
        line: 1,
    })];
    assert_eq!(
        canonical(&call(&corrupted, "add8", vec![int(2), int(3)])),
        canonical(&ok(u8v(5)))
    );
}

const A7_SRC: &str = r#"a8_a7 :: package {
  dict, list { List }, map { Map } :: use "std"
  Shape :: enum {
    Dot
    Box(I64)
  }
  describe :: (s: Shape) -> I64 {
    match s {
      Shape.Dot => 0
      Shape.Box(v) if v > 5 => v
      Shape.Box(_) => 5
    }
  }
  try_result :: (r: Result<I64, NumError>) -> Result<I64, NumError> {
    v := r?
    Ok((v + 1)?)
  }
  try_option :: (o: Option<I64>) -> Option<I64> {
    v := o?
    Some(v)
  }
  sum_until :: (xs: List<I64>) -> Result<I64, NumError> {
    total: I64 := 0
    for x in xs {
      if x < 0 { continue }
      if x > 100 { break }
      total = (total + x)?
    }
    Ok(total)
  }
  first :: (xs: List<I64>) -> Option<I64> { xs[0] }
  list_map :: (xs: List<I64>) -> List<I64> { xs.map((v) => v) }
  dict_lookup :: () -> Option<I64> { ["a": 3].get("a") }
  map_ops :: () -> Map<I64, Utf8> {
    m: Map<I64, Utf8> := map.empty()
    m = m.insert(2, "two")
    m = m.insert(1, "one")
    m
  }

  expose { Shape, describe, dict_lookup, first, list_map, map_ops, sum_until, try_option, try_result }
}"#;

#[test]
fn ir_interpreter_runs_a7_option_result_match_try_collections_and_lambdas() {
    let pkg = parse_program(A7_SRC).expect("strict parse");
    assert!(pkg.ir_program.is_some());
    let tag = pkg.enum_tag("Shape").expect("Shape tag");
    let dot = Val::Variant {
        ty: tag.clone(),
        variant: "Dot".to_string(),
        payload: vec![],
    };
    let boxed = |v: i64| Val::Variant {
        ty: tag.clone(),
        variant: "Box".to_string(),
        payload: vec![int(v)],
    };
    assert_eq!(
        canonical(&call(&pkg, "describe", vec![dot])),
        canonical(&int(0))
    );
    assert_eq!(
        canonical(&call(&pkg, "describe", vec![boxed(8)])),
        canonical(&int(8))
    );
    assert_eq!(
        canonical(&call(&pkg, "describe", vec![boxed(2)])),
        canonical(&int(5))
    );
    assert_eq!(
        canonical(&call(&pkg, "try_result", vec![ok(int(4))])),
        canonical(&ok(int(5)))
    );
    assert_eq!(
        canonical(&call(
            &pkg,
            "try_result",
            vec![err(num_error(NumError::Overflow))]
        )),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call(&pkg, "try_option", vec![some(int(5))])),
        canonical(&some(int(5)))
    );
    assert_eq!(
        canonical(&call(&pkg, "try_option", vec![none()])),
        canonical(&none())
    );
    let xs = Val::List(vec![int(1), int(2), int(-3), int(4)]);
    assert_eq!(
        canonical(&call(&pkg, "sum_until", vec![xs.clone()])),
        canonical(&ok(int(7)))
    );
    assert_eq!(
        canonical(&call(&pkg, "first", vec![xs.clone()])),
        canonical(&some(int(1)))
    );
    assert_eq!(
        canonical(&call(&pkg, "first", vec![Val::List(vec![])])),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call(&pkg, "list_map", vec![xs])),
        canonical(&Val::List(vec![int(1), int(2), int(-3), int(4)]))
    );
    assert_eq!(
        canonical(&call(&pkg, "dict_lookup", vec![])),
        canonical(&some(int(3)))
    );
    assert_eq!(
        canonical(&call(&pkg, "map_ops", vec![])),
        canonical(&Val::Map(vec![
            (int(1), Val::Str("one".to_string())),
            (int(2), Val::Str("two".to_string())),
        ]))
    );
}

const TIER1_SRC: &str = r#"a8_tier1 :: package {
  int, result :: use "std"
  clamp :: api (x: I64, lo: I64, hi: I64) -> I64
    requires lo <= hi
    ensures out >= lo
    ensures out <= hi
  {
    if x < lo { lo } else if x > hi { hi } else { x }
  }
  checked_div :: api (a: I8, b: I8) -> Result<I8, NumError>
    requires b != 0 && !(a == -128 && b == -1)
    ensures out.is_ok()
  { int.div(a, b) }

  expose { checked_div, clamp }
}"#;

#[test]
fn ir_interpreter_runs_tier1_contracts_and_keeps_ir_authoritative() {
    let pkg = parse_program(TIER1_SRC).expect("strict parse");
    assert!(pkg.ir_program.is_some());
    let mut pkg = pkg;
    // Mutate the AST body to an unsupported expression; Tier 1 still tests the
    // compiled IR body.
    pkg.functions[0].body = vec![lt_verify::ast::Stmt::Expr(Expr {
        kind: lt_verify::ast::ExprKind::Unsupported {
            what: "ast-must-not-run".to_string(),
        },
        line: 1,
    })];
    let mut rt = Runtime::new(&pkg);
    let opts = tier1_options(Some(100), false, "ts");
    let outcome = verify_contracts(&pkg, &mut rt, "a8_tier1.lt", &opts);
    let by = |suffix: &str| {
        outcome
            .obligations
            .iter()
            .find(|o| o.id == suffix)
            .unwrap_or_else(|| panic!("missing obligation {suffix}"))
    };
    assert_eq!(by("a8_tier1.clamp#ensures[0]").status, Status::Tested);
    assert_eq!(by("a8_tier1.clamp#ensures[1]").status, Status::Tested);
    assert_eq!(by("a8_tier1.checked_div#ensures[0]").status, Status::Tested);
    assert_ne!(
        by("a8_tier1.checked_div#ensures[0]").reason.as_deref(),
        Some("unknown: unsupported-construct")
    );
}

const MODEL_SRC: &str = r#"a8_model :: package {
  Door :: enum {
    Shut
    Open
  }
  Action :: enum {
    Flip
  }
  State :: struct {
    door: Door
  }
  flip :: (s: State) -> State {
    if s.door == Door.Shut {
      State(door: Door.Open)
    } else {
      State(door: Door.Shut)
    }
  }
  door_opens :: verify.model {
    state: State
    action: Action
    init: [State(door: Door.Shut)]
    actions: (s) => [Action.Flip]
    step: (s, a) => Some(flip(s))
    check: (s) => s.door == Door.Shut
    limits: Limits(max_states: 20)
  }

  expose { flip }
}"#;

#[test]
fn ir_interpreter_runs_tier2_model_callbacks_from_compiled_ir() {
    let mut pkg = parse_program(MODEL_SRC).expect("strict parse");
    let ir = pkg.ir_program.as_ref().expect("compiler IR attached");
    let model_fns: Vec<&str> = ir
        .modules
        .iter()
        .flat_map(|m| m.functions.iter().map(|f| f.name.as_str()))
        .collect();
    for part in ["init", "actions", "step", "check"] {
        let name = lt_verify::ir_interp::model_fn_name("door_opens", part);
        assert!(
            model_fns.contains(&name.as_str()),
            "missing compiled model callback {name}"
        );
    }
    // Corrupt the AST model callbacks; Tier 2 must use the compiled IR ones.
    pkg.models[0].init = Expr {
        kind: lt_verify::ast::ExprKind::Unsupported {
            what: "ast-model-must-not-run".to_string(),
        },
        line: 1,
    };
    let mut rt = Runtime::new(&pkg);
    let ob = verify_model(&pkg, &mut rt, &pkg.models[0], "a8_model.lt");
    assert_eq!(ob.status, Status::Failed);
    assert_eq!(ob.model_only, Some(false));
    let called = ob.called_procedures.as_deref().unwrap_or(&[]);
    assert!(
        called.contains(&"a8_model.flip".to_string()),
        "model calls must run through compiled IR: {called:?}"
    );
}

const REFINE_SRC: &str = r#"a8_refine :: package {
  Month :: refine U8 where self >= 1 && self <= 12
  Range :: api struct {
    lo: I64
    hi: I64
  } invariant lo <= hi
  Color :: api enum {
    Red
    Blue
  } invariant self == Color.Red
  check_month_ok :: (n: U8) -> Option<Month> { check_month(n) }
  check_range_ok :: (lo: I64, hi: I64) -> Option<Range> { check_range(lo, hi) }
  check_color_ok :: (c: Color) -> Option<Color> { check_color(c) }

  expose { Color, Month, Range, check_color_ok, check_month_ok, check_range_ok }
}"#;

#[test]
fn ir_interpreter_runs_generated_refine_and_invariant_checks() {
    let pkg = parse_program(REFINE_SRC).expect("strict parse");
    assert!(pkg.ir_program.is_some());
    assert_eq!(
        canonical(&call(&pkg, "check_month_ok", vec![int(5)])),
        canonical(&some(u8v(5)))
    );
    assert_eq!(
        canonical(&call(&pkg, "check_month_ok", vec![int(0)])),
        canonical(&none())
    );
    let good = Val::Struct {
        ty: pkg.struct_tag("Range").expect("Range tag"),
        fields: [("lo".to_string(), int(1)), ("hi".to_string(), int(3))]
            .into_iter()
            .collect(),
    };
    assert_eq!(
        canonical(&call(&pkg, "check_range_ok", vec![int(1), int(3)])),
        canonical(&some(good))
    );
    assert_eq!(
        canonical(&call(&pkg, "check_range_ok", vec![int(5), int(3)])),
        canonical(&none())
    );
    let tag = pkg.enum_tag("Color").expect("Color tag");
    let red = Val::Variant {
        ty: tag.clone(),
        variant: "Red".to_string(),
        payload: vec![],
    };
    let blue = Val::Variant {
        ty: tag,
        variant: "Blue".to_string(),
        payload: vec![],
    };
    assert_eq!(
        canonical(&call(&pkg, "check_color_ok", vec![red.clone()])),
        canonical(&some(red))
    );
    assert_eq!(
        canonical(&call(&pkg, "check_color_ok", vec![blue])),
        canonical(&none())
    );
}

#[test]
fn ir_interpreter_runs_cross_package_imports_for_property_model_and_refine() {
    let dir = temp_dir("imports");
    let base = dir.join("basea8.lt");
    let app = dir.join("appa8.lt");
    fs::write(
        &base,
        r#"basea8 :: package {
  int, result :: use "std"
  Month :: refine U8 where self >= 1 && self <= 12
  inc :: (x: U8) -> Result<U8, NumError> { int.add(x, 1) }
  State :: struct {
    n: U8
  }
  next :: (s: State) -> State {
    State(n: result.unwrap_or(int.add(s.n, 1), 0))
  }
  check_month_api :: (n: U8) -> Option<Month> { check_month(n) }

  expose { Month, State, check_month_api, inc, next }
}"#,
    )
    .unwrap();
    fs::write(
        &app,
        r#"appa8 :: package {
  result :: use "std"
  basea8 as b :: use
  Action :: enum {
    Step
  }
  checked :: (x: U8) -> Result<U8, NumError>
    requires true
    ensures out.is_ok() || out.is_err()
  { b.inc(x) }
  check_imported_month :: (x: U8) -> Option<b.Month> { b.check_month_api(x) }
  cross_model :: verify.model {
    state: b.State
    action: Action
    init: [b.State(n: 1)]
    actions: (s) => [Action.Step]
    step: (s, a) => Some(b.next(s))
    check: (s) => s.n >= 1 && s.n <= 3
    limits: Limits(max_states: 10)
  }

  expose { check_imported_month, checked }
}"#,
    )
    .unwrap();

    let loaded = parse_files(&[app.to_string_lossy().to_string()]).expect("parse imports");
    assert_eq!(loaded.len(), 1);
    let pkg = &loaded[0].pkg;
    let ir = pkg.ir_program.as_ref().expect("cross-package IR attached");
    assert!(
        ir.modules.iter().any(|m| m.name == "basea8"),
        "base package must be lowered into the same IR program"
    );
    assert!(ir.modules.iter().any(|m| m.name == "appa8"));

    // Cross-package function call and fixed-width D2 overflow.
    assert_eq!(
        canonical(&call(pkg, "checked", vec![int(1)])),
        canonical(&ok(u8v(2)))
    );
    assert_eq!(
        canonical(&call(pkg, "checked", vec![int(255)])),
        canonical(&err(num_error(NumError::Overflow)))
    );
    // Generated check through the imported refine in the app package.
    assert_eq!(
        canonical(&call(pkg, "check_imported_month", vec![int(7)])),
        canonical(&some(u8v(7)))
    );
    assert_eq!(
        canonical(&call(pkg, "check_imported_month", vec![int(0)])),
        canonical(&none())
    );

    // Tier 1 contract runs through the cross-package IR.
    let mut rt = Runtime::new(pkg);
    let opts = tier1_options(Some(80), false, "ts");
    let outcome = verify_contracts(pkg, &mut rt, "appa8.lt", &opts);
    let ob = outcome
        .obligations
        .iter()
        .find(|o| o.id == "appa8.checked#ensures[0]")
        .expect("cross-package ensures obligation");
    assert_eq!(ob.status, Status::Tested, "reason={:?}", ob.reason);

    // Tier 2 model step calls the imported base procedure through IR.
    let mut rt = Runtime::new(pkg);
    let model = pkg
        .models
        .iter()
        .find(|m| m.name == "cross_model")
        .expect("cross model");
    let mo = verify_model(pkg, &mut rt, model, "appa8.lt");
    assert_eq!(mo.status, Status::Failed);
    let called = mo.called_procedures.as_deref().unwrap_or(&[]);
    assert!(
        called.contains(&"basea8.next".to_string()),
        "expected cross-package step call in {called:?}"
    );
}
