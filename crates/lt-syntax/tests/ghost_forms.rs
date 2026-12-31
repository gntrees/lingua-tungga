use lt_syntax::ast::*;
use lt_syntax::{format_file, parse};

fn parse_ok(src: &str) -> File {
    let out = parse(src);
    assert!(
        out.diagnostics.is_empty(),
        "expected no diagnostics, got:\n{:#?}",
        out.diagnostics
    );
    out.file
}

fn fmt(src: &str) -> String {
    let file = parse_ok(src);
    format_file(&file)
}

fn assert_stable(src: &str) -> String {
    let once = fmt(src);
    let twice = fmt(&once);
    assert_eq!(once, twice, "formatter is not idempotent");
    once
}

const GHOST_SOURCE: &str = "\
ghost :: package {
  export clamp :: api (x: I64, lo: I64, hi: I64) -> I64
    requires lo <= hi
    ensures out >= lo && out <= hi
    ensures out == x || out == lo || out == hi
  {
    if x < lo {
      lo
    } else if x > hi {
      hi
    } else {
      x
    }
  }

  helper :: spec (n: I64) -> I64
    requires n >= 0
    decreases n
  {
    n
  }

  export Range :: api struct {
    lo: I64
    hi: I64
  } invariant lo <= hi

  export Role :: api enum {
    Admin
    Guest
  } invariant true

  export Month :: refine U8 where self >= 1 && self <= 12

  airlock :: verify.model {
    state: AirlockState
    action: Action
    init: [AirlockState(inner: Door.Shut, outer: Door.Shut)]
    actions: (s: AirlockState) => [Action.Open]
    step: (s: AirlockState, a: Action) => Some(s)
    check: (s: AirlockState) => true
    limits: Limits(max_states: 50000)
  }

  tick :: () {
    x := 0
    while x < 10 invariant x >= 0 decreases 10 - x {
      x = x + 1
    }
    for v in [1, 2] invariant v >= 0 decreases 2 {
      nop
    }
  }
}
";

#[test]
fn parses_function_clauses_and_out_in_ensures() {
    let file = parse_ok(GHOST_SOURCE);
    let package = &file.packages[0];
    let PackageItem::Fn(clamp) = &package.items[0] else {
        panic!("expected clamp function");
    };
    assert_eq!(clamp.clauses.len(), 3);
    assert_eq!(clamp.clauses[0].kind, ClauseKind::Requires);
    assert_eq!(clamp.clauses[1].kind, ClauseKind::Ensures);
    assert_eq!(clamp.clauses[2].kind, ClauseKind::Ensures);
    assert!(clamp.decreases.is_none());
    assert!(!clamp.ghost);
    // `out` parses as an ordinary identifier inside an `ensures` clause.
    let ensures = &clamp.clauses[1].expr;
    assert!(format!("{ensures:?}").contains("\"out\""));
}

#[test]
fn parses_spec_helper_and_decreases() {
    let file = parse_ok(GHOST_SOURCE);
    let package = &file.packages[0];
    let PackageItem::Fn(helper) = &package.items[1] else {
        panic!("expected helper function");
    };
    assert!(helper.ghost);
    assert_eq!(helper.clauses.len(), 1);
    assert_eq!(helper.clauses[0].kind, ClauseKind::Requires);
    assert!(helper.decreases.is_some());
}

#[test]
fn parses_struct_and_enum_invariants() {
    let file = parse_ok(GHOST_SOURCE);
    let package = &file.packages[0];
    let PackageItem::Struct(record) = &package.items[2] else {
        panic!("expected Range struct");
    };
    assert!(record.invariant.is_some());
    let PackageItem::Enum(role) = &package.items[3] else {
        panic!("expected Role enum");
    };
    assert!(role.invariant.is_some());
}

#[test]
fn parses_refine_and_verify_model() {
    let file = parse_ok(GHOST_SOURCE);
    let package = &file.packages[0];
    let PackageItem::Refine(month) = &package.items[4] else {
        panic!("expected refine declaration");
    };
    assert_eq!(month.name, "Month");
    assert_eq!(month.base.name(), "U8");
    assert!(month.is_export);

    let PackageItem::VerifyModel(model) = &package.items[5] else {
        panic!("expected verify.model declaration");
    };
    assert_eq!(model.name, "airlock");
    assert_eq!(model.state.name(), "AirlockState");
    assert_eq!(model.action.name(), "Action");
    assert!(model.limits.is_some());
}

#[test]
fn parses_loop_invariant_and_decreases() {
    let file = parse_ok(GHOST_SOURCE);
    let package = &file.packages[0];
    let PackageItem::Fn(tick) = &package.items[6] else {
        panic!("expected tick function");
    };
    let stmts = &tick.body.as_ref().expect("body").stmts;
    let Stmt::While {
        invariant,
        decreases,
        ..
    } = &stmts[1]
    else {
        panic!("expected while loop");
    };
    assert!(invariant.is_some());
    assert!(decreases.is_some());
    let Stmt::For {
        invariant,
        decreases,
        ..
    } = &stmts[2]
    else {
        panic!("expected for loop");
    };
    assert!(invariant.is_some());
    assert!(decreases.is_some());
}

#[test]
fn ghost_forms_format_canonically() {
    let once = assert_stable(GHOST_SOURCE);
    assert_eq!(once, GHOST_SOURCE);
    assert!(once.contains(
        "  export clamp :: api (x: I64, lo: I64, hi: I64) -> I64\n    requires lo <= hi\n"
    ));
    assert!(once.contains("  helper :: spec (n: I64) -> I64\n"));
    assert!(once.contains("  } invariant lo <= hi\n"));
    assert!(once.contains("  export Month :: refine U8 where self >= 1 && self <= 12\n"));
    assert!(once.contains("    check: (s: AirlockState) => true\n"));
    assert!(once.contains("    while x < 10 invariant x >= 0 decreases 10 - x {\n"));
}

#[test]
fn ghost_forms_format_is_idempotent_from_compact_input() {
    let src = "g :: package {\n  f :: (x: I64) -> I64\n  requires x>=0\n  ensures out==x\n  decreases x { x }\n  export R :: struct { x: I64 } invariant x>=0\n  export E :: enum { A } invariant true\n  M :: refine I64 where self>0\n  m :: verify.model { state: S\n action: A\n init: s\n actions: as\n step: st\n check: c }\n  loop :: () { while true invariant true { break } }\n}\n";
    let once = assert_stable(src);
    assert!(once.contains(
        "  f :: (x: I64) -> I64\n    requires x >= 0\n    ensures out == x\n    decreases x\n  {\n"
    ));
    assert!(once.contains("  export R :: struct {\n    x: I64\n  } invariant x >= 0\n"));
    assert!(once.contains("  m :: verify.model {\n    state: S\n    action: A\n"));
}

#[test]
fn verify_model_accepts_arrow_lambdas_from_the_locked_example() {
    let src = "m :: package {\n  airlock :: verify.model {\n    state: St\n    action: Act\n    init: [St()]\n    actions: (s: St) -> [Act()]\n    step: (s: St, a: Act) -> s\n    check: (s: St) -> true\n  }\n}\n";
    let once = assert_stable(src);
    assert!(once.contains("    actions: (s: St) => [Act()]\n"), "{once}");
    assert!(once.contains("    step: (s: St, a: Act) => s\n"), "{once}");
    assert!(once.contains("    check: (s: St) => true\n"), "{once}");
    assert!(!once.contains("-> [Act()]"), "{once}");
}

#[test]
fn binding_called_refine_is_not_a_refine_declaration() {
    let src = "p :: package {\n  Y :: refine(1)\n}";
    let file = parse_ok(src);
    let pkg = &file.packages[0];
    assert!(pkg
        .items
        .iter()
        .any(|item| matches!(item, PackageItem::Binding(b) if b.name == "Y")));
}
