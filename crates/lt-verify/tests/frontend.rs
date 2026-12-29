use lt_verify::frontend::{parse_files, parse_program};
use lt_verify::obligation::Status;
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
  export api clamp :: (x: I64, lo: I64, hi: I64) -> I64
    requires lo <= hi
    ensures out >= lo
    ensures out <= hi
  {
    if x < lo { lo } else if x > hi { hi } else { x }
  }

  export Month :: refine U8 where self >= 1 && self <= 12

  export api mk_month :: (n: U8) -> Month
    requires n >= 1 && n <= 12
  { n }

  export api broken_month :: (n: U8) -> Month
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
  export Point :: struct {
    x: I64
    y: I64
  }
  export same :: (p: Point) -> I64
    requires p.x >= 0
    ensures out == p.x
  { p.x }
}
"#;

const APP_SRC: &str = r#"app :: package {
  b :: import base

  export call_base :: (p: b.Point) -> I64
    requires p.x >= 0
    ensures out == p.x
  { b.same(p) }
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
  export bits :: (x: I64) -> I64
    requires x >= 0
    ensures true
  { x << 1 }

  export dec :: () -> Decimal<1>
    ensures true
  { 1.5 }

  export pick :: (o: Option<I64>) -> I64
    ensures true
  {
    match o {
      Some(v) => v
      None => 0
    }
  }

  export try_it :: (r: Result<I64, NumError>) -> Result<I64, NumError>
    ensures true
  { Ok(r?) }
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
  export Shape :: enum {
    Dot
    Box(I64)
  }

  export Cell :: struct {
    shape: Shape
    label: Utf8
  }

  export option_value :: (x: I64) -> Option<I64>
    requires x >= 0
    ensures true
  {
    if x > 0 { Some(x) } else { None }
  }

  export result_value :: (x: I64) -> Result<I64, NumError>
    ensures true
  {
    if x > 0 { Ok(x) } else { Err(NumError.Overflow) }
  }

  export list_len :: (xs: List<I64>) -> U64
    requires xs.len() >= 0
    ensures out == xs.len()
  { xs.len() }

  export list_map :: (xs: List<I64>) -> List<I64>
    ensures out.len() == xs.len()
  { list.map(xs, (v) => v) }

  export map_ops :: () -> Map<Utf8, I64>
    ensures out.len() == 1
  { map.empty().insert("k", 7) }

  export text_len :: (s: Utf8) -> U64
    ensures out == s.len()
  { s.len() }

  export cell_label :: (c: Cell) -> Utf8
    requires c.label.len() >= 0
    ensures out == c.label
  { c.label }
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
