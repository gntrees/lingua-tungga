use lt_verify::frontend::{parse_files, parse_program, spec_sha256};
use lt_verify::int::NumError;
use lt_verify::obligation::Status;
use lt_verify::property::{tier1_options, verify_contracts};
use lt_verify::runtime::{canonical, err, int, new_ctx, none, num_error, ok, some, Runtime, Val};
use lt_verify::solver::Verifier;
use lt_verify::verify::{run_verify, CliOptions, Levels};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "lt-verify-frontend-{}-{}-{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &std::path::Path, name: &str, body: &str) -> String {
    let path = dir.join(name);
    fs::write(&path, body).unwrap();
    path.to_string_lossy().to_string()
}

fn all_levels() -> Levels {
    Levels {
        contracts: true,
        model: true,
        smt: true,
    }
}

fn smt_levels() -> Levels {
    Levels {
        contracts: false,
        model: false,
        smt: true,
    }
}

const REAL_SRC: &str = r#"demo :: package {
  clamp :: api (x: I64, lo: I64, hi: I64) -> I64
    requires lo <= hi
    ensures out >= lo
    ensures out <= hi
  {
    if x < lo { lo } else if x > hi { hi } else { x }
  }

  Month :: refine U8 where self >= 1 && self <= 12

  mk_month :: api (n: U8) -> Month
    requires n >= 1 && n <= 12
  { n }

  broken_month :: api (n: U8) -> Month
  { n }

  Door :: enum {
    Shut
    Open
  }

  Action :: enum {
    Inner
  }

  State :: struct {
    door: Door
  }

  unsafe_door :: verify.model {
    state: State
    action: Action
    init: [State(door: Door.Shut)]
    actions: (s) => [Action.Inner]
    step: (s, a) => Some(State(door: Door.Open))
    check: (s) => s.door == Door.Shut
    limits: Limits(max_states: 20)
  }

  expose { Month, broken_month, clamp, mk_month }
}
"#;

#[test]
fn real_lt_contracts_models_refines_flow_through_lt_syntax_and_hir_to_receipt() {
    let dir = temp_dir("real");
    let path = write(&dir, "real.lt", REAL_SRC);
    let parsed = parse_files(std::slice::from_ref(&path)).expect("strict frontend parse");
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].pkg.name, "demo");
    assert_eq!(parsed[0].pkg.functions.len(), 3);
    assert_eq!(parsed[0].pkg.refines.len(), 1);
    assert_eq!(parsed[0].pkg.models.len(), 1);
    assert_eq!(parsed[0].pkg.models[0].max_states, Some(20));

    let mut opts = CliOptions {
        files: vec![path],
        levels: all_levels(),
        solver: Some("builtin".to_string()),
        seeds: Some(120),
        ..Default::default()
    };
    opts.levels = all_levels();
    let run = run_verify(&opts).expect("verify real LT");

    let by = |id: &str| {
        run.receipt
            .obligations
            .iter()
            .find(|o| o.id == id)
            .unwrap_or_else(|| panic!("missing {}", id))
    };
    for i in 0..2 {
        let o = by(&format!("demo.clamp#ensures[{}]", i));
        assert!(
            o.status == Status::Proven || o.status == Status::Tested,
            "clamp ensures {i}: {:?}",
            o.status
        );
    }
    assert_eq!(by("demo.mk_month#refine[ret]").status, Status::Proven);
    assert_eq!(by("demo.broken_month#refine[ret]").status, Status::Failed);
    let model = by("demo.unsafe_door#model");
    assert_eq!(model.status, Status::Failed);
    assert!(model
        .counterexample
        .to_opt_json()
        .map(|j| j.to_string().contains("Action.Inner"))
        .unwrap_or(false));
    assert!(run.receipt.sources[0].spec_sha256.len() == 64);
}

const BASE_SRC: &str = r#"base :: package {
  Point :: struct {
    x: I64
    y: I64
  }
  same :: (p: Point) -> I64
    requires p.x >= 0
    ensures out == p.x
  { p.x }

  expose { Point, same }
}
"#;

const APP_SRC: &str = r#"app :: package {
  base as b :: use

  call_base :: (p: b.Point) -> I64
    requires p.x >= 0
    ensures out == p.x
  { b.same(p) }

  expose { call_base }
}
"#;

#[test]
fn package_qualified_imports_resolve_within_provided_files() {
    let dir = temp_dir("imports");
    let base = write(&dir, "base.lt", BASE_SRC);
    let app = write(&dir, "app.lt", APP_SRC);
    // Parsing only the importing entry must still resolve `base.lt` in the
    // same project directory through lt-hir.
    let loaded = parse_files(std::slice::from_ref(&app)).expect("resolve import");
    assert_eq!(loaded.len(), 1);
    let opts = CliOptions {
        files: vec![app.clone()],
        levels: smt_levels(),
        solver: Some("builtin".to_string()),
        ..Default::default()
    };
    let run = run_verify(&opts).expect("verify imported package");
    assert!(!run.receipt.obligations.is_empty());
    // Also prove the explicit provided-files path accepts both entries.
    let both = parse_files(&[base, app]).expect("parse both entries");
    assert_eq!(both.len(), 2);
}

#[test]
fn unsupported_constructs_are_unknown_not_parse_failures() {
    let src = r#"unsup :: package {
  bits :: (x: I64) -> I64
    requires x >= 0
    ensures true
  { x << 1 }

  dec :: () -> Decimal<1>
    ensures true
  { 1.5 }

  pick :: (o: Option<I64>) -> I64
    ensures true
  {
    match o {
      Some(v) => v
      None => 0
    }
  }

  try_it :: (r: Result<I64, NumError>) -> Result<I64, NumError>
    ensures true
  { Ok(r?) }

  expose { bits, dec, pick, try_it }
}
"#;
    assert!(parse_program(src).is_ok(), "real LT must parse/check");
    let dir = temp_dir("unsup");
    let path = write(&dir, "unsup.lt", src);
    let opts = CliOptions {
        files: vec![path],
        levels: all_levels(),
        solver: Some("builtin".to_string()),
        ..Default::default()
    };
    let run = run_verify(&opts).expect("unsupported constructs verify");
    let unknown: Vec<_> = run
        .receipt
        .obligations
        .iter()
        .filter(|o| o.status == Status::Unknown)
        .collect();
    assert!(!unknown.is_empty());
    for o in unknown {
        assert_eq!(o.reason.as_deref(), Some("unknown: unsupported-construct"));
    }
    assert_eq!(run.errors, 0);
}

#[test]
fn a7_minimum_constructs_convert_and_run() {
    let src = r#"a7 :: package {
  list { List }, map { Map }, utf8 :: use "std"
  Shape :: enum {
    Dot
    Box(I64)
  }

  Cell :: struct {
    shape: Shape
    label: Utf8
  }

  option_value :: (x: I64) -> Option<I64>
    requires x >= 0
    ensures true
  {
    if x > 0 { Some(x) } else { None }
  }

  result_value :: (x: I64) -> Result<I64, NumError>
    ensures true
  {
    if x > 0 { Ok(x) } else { Err(NumError.Overflow) }
  }

  list_len :: (xs: List<I64>) -> U64
    requires xs.len() >= 0
    ensures out == xs.len()
  { xs.len() }

  list_map :: (xs: List<I64>) -> List<I64>
    ensures out.len() == xs.len()
  { list.map(xs, (v) => v) }

  map_ops :: () -> Map<Utf8, I64>
    ensures out.len() == 1
  { map.empty().insert("k", 7) }

  text_len :: (s: Utf8) -> U64
    ensures out == s.len()
  { s.len() }

  cell_label :: (c: Cell) -> Utf8
    requires c.label.len() >= 0
    ensures out == c.label
  { c.label }

  expose { Cell, Shape, cell_label, list_len, list_map, map_ops, option_value, result_value, text_len }
}
"#;
    let pkg = parse_program(src).expect("A7 constructs parse/check");
    assert_eq!(pkg.functions.len(), 7);
    let dir = temp_dir("a7");
    let path = write(&dir, "a7.lt", src);
    let opts = CliOptions {
        files: vec![path],
        levels: all_levels(),
        solver: Some("builtin".to_string()),
        seeds: Some(120),
        ..Default::default()
    };
    let run = run_verify(&opts).expect("A7 constructs verify");
    for o in &run.receipt.obligations {
        assert_ne!(
            o.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "listed A7 construct was unexpectedly unsupported: {}",
            o.id
        );
    }
}

#[test]
fn syntax_and_type_diagnostics_are_reported_by_strict_frontend() {
    let bad_syntax = "bad :: package { x :: (a: I64) -> I64 { a + }";
    assert!(parse_program(bad_syntax).is_err());

    let bad_type = "bad :: package {\n  f :: (x: I64) -> I64\n    requires x\n  { x }\n}\n";
    assert!(parse_program(bad_type).is_err());
}

const A7_EXTENDED_SRC: &str = r#"a7m :: package {
  list { List } :: use "std"
  BASE: I64 :: 10
  LIMIT: I64 :: 3
  PICKED: I64 :: BASE
  FLAG: Bool :: true
  COND: I64 :: if FLAG { 1 } else { 2 }

  Point :: struct {
    x: I64
    y: I64
  }

  Shape :: enum {
    Dot
    Box(I64)
    Pair(I64, I64)
  }

  use_bindings :: () -> I64
    requires true
    ensures out == 10
  { BASE }

  use_picked :: () -> I64
    requires true
    ensures out == 10
  { PICKED }

  use_cond :: () -> I64
    requires true
    ensures true
  { COND }

  describe :: (s: Shape) -> I64
    requires true
    ensures true
  {
    match s {
      Shape.Dot => 0
      Shape.Box(v) if v > 5 => v
      Shape.Box(_) => 5
      Shape.Pair(a, b) => if a > b { a } else { b }
    }
  }

  pick :: (o: Option<I64>) -> I64
    requires true
    ensures true
  {
    match o {
      Some(n) if n > 0 => n
      Some(_) => 0
      None => 0
    }
  }

  result_or :: (r: Result<I64, NumError>) -> I64
    requires true
    ensures true
  {
    match r {
      Ok(v) => v
      Err(NumError.Overflow) => 0
      Err(_) => 1
    }
  }

  try_result :: (r: Result<I64, NumError>) -> Result<I64, NumError>
    requires true
    ensures true
  {
    v :: r?
    Ok(v)
  }

  try_option :: (o: Option<I64>) -> Option<I64>
    requires true
    ensures true
  {
    v :: o?
    Some(v)
  }

  sum_until :: (xs: List<I64>) -> Result<I64, NumError>
    requires true
    ensures true
  {
    total: I64 := 0
    for x in xs {
      if x < 0 { continue }
      if x > 100 { break }
      total = (total + x)?
    }
    Ok(total)
  }

  first :: (xs: List<I64>) -> Option<I64>
    requires true
    ensures true
  { xs[0] }

  first_x :: (p: Point) -> I64
    requires true
    ensures true
  {
    Point { x, y } :: p
    x
  }

  expose { LIMIT, Point, Shape, describe, first, first_x, pick, result_or, sum_until, try_option, try_result, use_bindings, use_cond, use_picked }
}
"#;

#[test]
fn a7_extended_match_try_bindings_for_index_execute_in_runtime_and_tier1() {
    let pkg = parse_program(A7_EXTENDED_SRC).expect("A7 constructs parse/check");
    assert_eq!(pkg.bindings.len(), 5);

    let call = |name: &str, args: Vec<Val>| {
        let mut rt = Runtime::new(&pkg);
        let mut ctx = new_ctx(200000);
        rt.call_fn(name, args, &mut ctx).expect("runtime call")
    };
    let tag = |name: &str| pkg.enum_tag(name).expect("enum tag");
    let shape = |variant: &str, payload: Vec<Val>| Val::Variant {
        ty: tag("Shape"),
        variant: variant.to_string(),
        payload,
    };

    assert_eq!(
        canonical(&call("use_bindings", vec![])),
        canonical(&int(10))
    );
    assert_eq!(canonical(&call("use_picked", vec![])), canonical(&int(10)));
    assert_eq!(canonical(&call("use_cond", vec![])), canonical(&int(1)));
    assert_eq!(
        canonical(&call("describe", vec![shape("Dot", vec![])])),
        canonical(&int(0))
    );
    assert_eq!(
        canonical(&call("describe", vec![shape("Box", vec![int(8)])])),
        canonical(&int(8))
    );
    assert_eq!(
        canonical(&call("describe", vec![shape("Box", vec![int(2)])])),
        canonical(&int(5))
    );
    assert_eq!(
        canonical(&call("describe", vec![shape("Pair", vec![int(4), int(9)])])),
        canonical(&int(9))
    );
    assert_eq!(
        canonical(&call("pick", vec![some(int(7))])),
        canonical(&int(7))
    );
    assert_eq!(
        canonical(&call("pick", vec![some(int(-2))])),
        canonical(&int(0))
    );
    assert_eq!(canonical(&call("pick", vec![none()])), canonical(&int(0)));
    assert_eq!(
        canonical(&call("result_or", vec![ok(int(11))])),
        canonical(&int(11))
    );
    assert_eq!(
        canonical(&call("result_or", vec![err(num_error(NumError::Overflow))])),
        canonical(&int(0))
    );
    // `?` propagation preserves the unwrapped value and short-circuits the
    // function on `None`/`Err`.
    assert_eq!(
        canonical(&call("try_result", vec![ok(int(4))])),
        canonical(&ok(int(4)))
    );
    assert_eq!(
        canonical(&call(
            "try_result",
            vec![err(num_error(NumError::Overflow))]
        )),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call("try_option", vec![some(int(5))])),
        canonical(&some(int(5)))
    );
    assert_eq!(
        canonical(&call("try_option", vec![none()])),
        canonical(&none())
    );
    let xs = |vals: Vec<i64>| Val::List(vals.into_iter().map(int).collect());
    assert_eq!(
        canonical(&call("sum_until", vec![xs(vec![1, 2, -3, 4])])),
        canonical(&ok(int(7)))
    );
    assert_eq!(
        canonical(&call("sum_until", vec![xs(vec![1, 200, 3])])),
        canonical(&ok(int(1)))
    );
    assert_eq!(
        canonical(&call("first", vec![xs(vec![7, 8])])),
        canonical(&some(int(7)))
    );
    assert_eq!(
        canonical(&call("first", vec![xs(vec![])])),
        canonical(&none())
    );
    let point = Val::Struct {
        ty: pkg.struct_tag("Point").expect("struct tag"),
        fields: [("x".to_string(), int(4)), ("y".to_string(), int(9))]
            .into_iter()
            .collect(),
    };
    assert_eq!(canonical(&call("first_x", vec![point])), canonical(&int(4)));

    // Tier 1 executes every extended construct; none may degrade to
    // `unknown: unsupported-construct`.
    let mut rt = Runtime::new(&pkg);
    let opts = tier1_options(Some(200), false, "ts");
    let outcome = verify_contracts(&pkg, &mut rt, "a7m.lt", &opts);
    assert!(!outcome.obligations.is_empty());
    for o in &outcome.obligations {
        assert_ne!(
            o.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "runtime A7 construct degraded: {}",
            o.id
        );
        assert_eq!(o.status, Status::Tested, "{}: {:?}", o.id, o.reason);
    }

    // Symbolic layer handles simple package bindings and leaves match/try as
    // explicit unknown: unsupported-construct rather than parse errors.
    let verifier = Verifier::new(&pkg, "a7m.lt");
    let obs: std::collections::BTreeMap<String, _> = verifier
        .verify_all_smts()
        .into_iter()
        .map(|o| (o.id.clone(), o))
        .collect();
    assert_eq!(obs["a7m.use_bindings#ensures[0]"].status, Status::Proven);
    assert_eq!(obs["a7m.use_picked#ensures[0]"].status, Status::Proven);
    assert_eq!(
        obs["a7m.try_result#ensures[0]"].reason.as_deref(),
        Some("unknown: unsupported-construct")
    );
}

#[test]
fn imported_package_bindings_resolve_qualified_and_destructured() {
    let dir = temp_dir("bindings");
    let base = write(
        &dir,
        "baseb.lt",
        r#"baseb :: package {
  LIMIT: I64 :: 7
  SECRET: I64 :: 9

  expose { LIMIT }
}
"#,
    );
    let qualified = write(
        &dir,
        "appq.lt",
        r#"appq :: package {
  baseb as b :: use

  use_imported :: () -> I64
    requires true
    ensures out == 7
  { b.LIMIT }

  expose { use_imported }
}
"#,
    );
    let destructured = write(
        &dir,
        "appd.lt",
        r#"appd :: package {
  baseb { LIMIT } :: use

  use_imported :: () -> I64
    requires true
    ensures out == 7
  { LIMIT }

  expose { use_imported }
}
"#,
    );
    let loaded = parse_files(&[base, qualified, destructured]).expect("parse imports");
    for pkg in loaded.iter().filter(|f| f.pkg.name != "baseb") {
        let mut rt = Runtime::new(&pkg.pkg);
        let mut ctx = new_ctx(200000);
        assert_eq!(
            canonical(&rt.call_fn("use_imported", vec![], &mut ctx).unwrap()),
            canonical(&int(7)),
            "{}",
            pkg.pkg.name
        );
    }
}

const GHOST_HASH_SRC: &str = r#"ghost_hash_demo :: package {
  clamp :: api (x: I64, lo: I64, hi: I64) -> I64
    requires lo <= hi
    ensures out >= lo
    decreases x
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

  assume_helper :: (x: I64) -> I64
    assume x >= 0
    ensures true
  { x }

  count_loop :: (x: I64) -> Result<I64, NumError>
    requires true
    ensures true
  {
    n: I64 := x
    while n < 10 invariant n >= 0 decreases n {
      n = (n + 1)?
    }
    Ok(n)
  }

  Range :: api struct {
    lo: I64
    hi: I64
  } invariant lo <= hi

  Role :: api enum {
    Admin
    Guest
  } invariant true

  Month :: refine U8 where self >= 1 && self <= 12

  Door :: enum {
    Shut
    Open
  }

  AirlockState :: struct {
    inner: Door
  }

  Action :: enum {
    Open
  }

  airlock :: verify.model {
    state: AirlockState
    action: Action
    init: [AirlockState(inner: Door.Shut)]
    actions: (s: AirlockState) => [Action.Open]
    step: (s: AirlockState, a: Action) => Some(s)
    check: (s: AirlockState) => true
    limits: Limits(max_states: 50)
  }

  expose { Range, Role, clamp }
}
"#;

#[test]
fn spec_sha256_hashes_only_ghost_forms_and_ignores_body_formatting_comments() {
    let base_pkg = parse_program(GHOST_HASH_SRC).expect("strict ghost source");
    let base = spec_sha256(&base_pkg);
    assert_eq!(base.len(), 64);

    // Ordinary body edit + comments + formatting only: ghost hash is stable.
    let ordinary_edit = GHOST_HASH_SRC
        .replace(
            "    if x < lo {\n      lo\n    } else if x > hi {\n      hi\n    } else {\n      x\n    }",
            "    // harmless implementation change\n    if x > hi { hi } else if x < lo { lo } else { x }",
        );
    let ordinary_pkg = parse_program(&ordinary_edit).expect("ordinary edit parses");
    assert_eq!(
        spec_sha256(&ordinary_pkg),
        base,
        "ordinary body/comment/formatting edits changed spec_sha256"
    );

    // Every ghost form changes the hash.
    let variants = [
        ("requires", GHOST_HASH_SRC.replace("requires lo <= hi", "requires lo < hi")),
        (
            "ensures",
            GHOST_HASH_SRC.replace("ensures out >= lo", "ensures out > lo"),
        ),
        (
            "assume",
            GHOST_HASH_SRC.replace("assume x >= 0", "assume x > 0"),
        ),
        (
            "decreases",
            GHOST_HASH_SRC.replace("decreases x", "decreases lo"),
        ),
        (
            "struct invariant",
            GHOST_HASH_SRC.replace("invariant lo <= hi", "invariant lo < hi"),
        ),
        (
            "enum invariant",
            GHOST_HASH_SRC.replace("} invariant true", "} invariant self == Role.Admin"),
        ),
        (
            "refine",
            GHOST_HASH_SRC.replace("self >= 1", "self >= 2"),
        ),
        (
            "old-style helper clause",
            GHOST_HASH_SRC.replace("requires n >= 0", "requires n > 0"),
        ),
        (
            "spec helper body",
            GHOST_HASH_SRC.replace(
                "  helper :: spec (n: I64) -> I64\n    requires n >= 0\n    decreases n\n  {\n    n\n  }",
                "  helper :: spec (n: I64) -> I64\n    requires n >= 0\n    decreases n\n  {\n    if n >= 0 { n } else { 0 }\n  }",
            ),
        ),
        (
            "loop invariant",
            GHOST_HASH_SRC.replace(
                "while n < 10 invariant n >= 0 decreases n",
                "while n < 10 invariant n >= 1 decreases n",
            ),
        ),
        (
            "loop decreases",
            GHOST_HASH_SRC.replace(
                "while n < 10 invariant n >= 0 decreases n",
                "while n < 10 invariant n >= 0 decreases x",
            ),
        ),
        (
            "verify.model",
            GHOST_HASH_SRC.replace("limits: Limits(max_states: 50)", "limits: Limits(max_states: 51)"),
        ),
    ];
    for (label, src) in variants {
        assert_ne!(src, GHOST_HASH_SRC, "mutation did not apply: {label}");
        let pkg = parse_program(&src).unwrap_or_else(|e| panic!("{label} parse failed: {e}"));
        assert_ne!(
            spec_sha256(&pkg),
            base,
            "ghost edit ({label}) did not change spec_sha256"
        );
    }
}

#[test]
fn receipt_spec_sha256_uses_ghost_hash_not_whole_file_hash() {
    let dir = temp_dir("spec-hash-receipt");
    let edit = GHOST_HASH_SRC.replace(
        "    if x < lo {\n      lo\n    } else if x > hi {\n      hi\n    } else {\n      x\n    }",
        "    // changed body\n    x",
    );
    let first = write(&dir, "first.lt", GHOST_HASH_SRC);
    let second = write(&dir, "second.lt", &edit);
    let levels = Levels {
        contracts: false,
        model: false,
        smt: false,
    };
    let run = |path: String| {
        run_verify(&CliOptions {
            files: vec![path],
            levels,
            ..Default::default()
        })
        .expect("verify receipt")
    };
    let a = run(first);
    let b = run(second);
    assert_ne!(
        a.receipt.sources[0].sha256, b.receipt.sources[0].sha256,
        "whole-file sha must change for body edits"
    );
    assert_eq!(
        a.receipt.sources[0].spec_sha256, b.receipt.sources[0].spec_sha256,
        "receipt spec_sha256 must ignore ordinary body edits"
    );
    assert_eq!(
        a.receipt.sources[0].spec_sha256,
        spec_sha256(&parse_program(GHOST_HASH_SRC).unwrap())
    );
}
