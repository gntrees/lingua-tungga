use lt_verify::ast::TypeExpr;
use lt_verify::frontend::{parse_files, parse_program, parse_program_lenient, spec_sha256};
use lt_verify::int::{IntType, IntValue, NumError};
use lt_verify::obligation::Status;
use lt_verify::property::{tier1_options, verify_contracts};
use lt_verify::runtime::{
    canonical, err, eval_contract, fixed, int, new_ctx, none, num_error, ok, some, Runtime, Val,
};
use lt_verify::solver::Verifier;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "lt-verify-review-{}-{}-{}",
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

fn call(src: &str, name: &str, args: Vec<Val>) -> Result<Val, String> {
    let pkg = parse_program(src).expect("strict parse");
    let mut rt = Runtime::new(&pkg);
    let mut ctx = new_ctx(200000);
    rt.call_fn(name, args, &mut ctx)
}

#[test]
fn map_keys_use_typed_ord_and_dict_preserves_insertion_order() {
    let src = r#"mapdict :: package {
  dict, list { List }, map { Map } :: use "std"
  map_keys :: () -> List<I64>
    ensures true
  {
    m: Map<I64, Utf8> := map.empty()
    m = m.insert(10, "ten")
    m = m.insert(2, "two")
    m = m.insert(-3, "neg")
    m.keys()
  }

  map_values :: () -> List<Utf8>
    ensures true
  {
    m: Map<I64, Utf8> := map.empty()
    m = m.insert(10, "ten")
    m = m.insert(2, "two")
    m.values()
  }

  dict_keys :: () -> List<Utf8>
    ensures true
  {
    d := ["z": 1, "a": 2, "m": 3]
    d.keys()
  }

  dict_values :: () -> List<I64>
    ensures true
  {
    d := ["z": 1, "a": 2, "m": 3]
    d.values()
  }

  dict_lookup :: () -> Option<I64>
    ensures true
  {
    d := ["z": 1, "a": 2, "m": 3]
    d.get("a")
  }
}"#;
    assert_eq!(
        canonical(&call(src, "map_keys", vec![]).unwrap()),
        canonical(&Val::List(vec![int(-3), int(2), int(10)]))
    );
    assert_eq!(
        canonical(&call(src, "map_values", vec![]).unwrap()),
        canonical(&Val::List(vec![
            Val::Str("two".to_string()),
            Val::Str("ten".to_string())
        ]))
    );
    assert_eq!(
        canonical(&call(src, "dict_keys", vec![]).unwrap()),
        canonical(&Val::List(vec![
            Val::Str("z".to_string()),
            Val::Str("a".to_string()),
            Val::Str("m".to_string())
        ]))
    );
    assert_eq!(
        canonical(&call(src, "dict_values", vec![]).unwrap()),
        canonical(&Val::List(vec![int(1), int(2), int(3)]))
    );
    assert_eq!(
        canonical(&call(src, "dict_lookup", vec![]).unwrap()),
        canonical(&some(int(2)))
    );
}

#[test]
fn property_generation_supports_map_parameters_and_rejects_unknown_types() {
    let map_src = r#"prop_map :: package {
  map { Map } :: use "std"
  use_map :: (m: Map<Utf8, I64>) -> Map<Utf8, I64>
    ensures true
  { m }
}"#;
    let pkg = parse_program(map_src).expect("strict map package");
    let mut rt = Runtime::new(&pkg);
    let opts = tier1_options(Some(100), false, "ts");
    let outcome = verify_contracts(&pkg, &mut rt, "map.lt", &opts);
    let ob = outcome
        .obligations
        .iter()
        .find(|o| o.id == "prop_map.use_map#ensures[0]")
        .expect("map ensures obligation");
    assert_eq!(ob.status, Status::Tested, "reason={:?}", ob.reason);
    assert_ne!(ob.reason.as_deref(), Some("unknown: unsupported-construct"));

    let unknown_src = r#"prop_unknown :: package {
  ord { Ordering } :: use "std"
  use_ordering :: (o: Ordering) -> I64
    ensures true
  { 0 }
}"#;
    let pkg = parse_program(unknown_src).expect("strict ordering package");
    let mut rt = Runtime::new(&pkg);
    let outcome = verify_contracts(&pkg, &mut rt, "unknown.lt", &opts);
    let ob = outcome
        .obligations
        .iter()
        .find(|o| o.id == "prop_unknown.use_ordering#ensures[0]")
        .expect("ordering ensures obligation");
    assert_eq!(ob.status, Status::Unknown);
    assert_eq!(ob.reason.as_deref(), Some("unknown: unsupported-construct"));
}

#[test]
fn result_map_and_option_result_and_then_execute_and_unimplemented_builtins_unknown() {
    let src = r#"stdlib :: package {
  list { List }, option, result, utf8 :: use "std"
  result_map :: (r: Result<U64, NumError>) -> Result<U64, NumError>
    ensures true
  { r.map((x) => x) }

  result_map_ns :: (r: Result<U64, NumError>) -> Result<U64, NumError>
    ensures true
  { result.map(r, (x) => x) }

  option_and_then :: (o: Option<U64>) -> Option<U64>
    ensures true
  { o.and_then((x) => if x > 0 { Some(x) } else { None }) }

  result_and_then :: (r: Result<U64, NumError>) -> Result<U64, NumError>
    ensures true
  { r.and_then((x) => if x > 0 { Ok(x) } else { Err(NumError.Overflow) }) }

  implemented_sort_by :: (xs: List<U64>) -> List<U64>
    ensures true
  { xs.sort_by((x) => x) }

  implemented_utf8_lower :: (s: Utf8) -> Utf8
    ensures true
  { s.lower() }

  unsupported_text_bytes :: (s: Utf8) -> Option<Bytes>
    ensures true
  { s.to_bytes() }
}"#;
    let u64v = |n: u128| fixed(IntType::U64, IntValue::Unsigned(n));
    assert_eq!(
        canonical(&call(src, "result_map", vec![ok(u64v(7))]).unwrap()),
        canonical(&ok(u64v(7)))
    );
    assert_eq!(
        canonical(&call(src, "result_map", vec![err(num_error(NumError::Overflow))]).unwrap()),
        canonical(&err(num_error(NumError::Overflow)))
    );
    assert_eq!(
        canonical(&call(src, "result_map_ns", vec![ok(u64v(9))]).unwrap()),
        canonical(&ok(u64v(9)))
    );
    assert_eq!(
        canonical(&call(src, "option_and_then", vec![some(u64v(5))]).unwrap()),
        canonical(&some(u64v(5)))
    );
    assert_eq!(
        canonical(&call(src, "option_and_then", vec![none()]).unwrap()),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call(src, "result_and_then", vec![ok(u64v(5))]).unwrap()),
        canonical(&ok(u64v(5)))
    );
    assert_eq!(
        canonical(&call(src, "result_and_then", vec![ok(u64v(0))]).unwrap()),
        canonical(&err(num_error(NumError::Overflow)))
    );

    let pkg = parse_program(src).expect("strict stdlib package");
    let mut rt = Runtime::new(&pkg);
    let opts = tier1_options(Some(100), false, "ts");
    let outcome = verify_contracts(&pkg, &mut rt, "stdlib.lt", &opts);
    let by = |suffix: &str| {
        outcome
            .obligations
            .iter()
            .find(|o| o.id == suffix)
            .unwrap_or_else(|| panic!("missing {}", suffix))
    };
    for id in [
        "stdlib.implemented_sort_by#ensures[0]",
        "stdlib.implemented_utf8_lower#ensures[0]",
        "stdlib.result_map#ensures[0]",
    ] {
        let ob = by(id);
        assert_eq!(ob.status, Status::Tested, "{}: {:?}", id, ob.reason);
    }
    let unsupported = by("stdlib.unsupported_text_bytes#ensures[0]");
    assert_ne!(unsupported.status, Status::Failed);
    assert_ne!(
        unsupported.reason.as_deref(),
        Some("unknown: unsupported-construct")
    );
}

#[test]
fn solver_propagates_postcondition_unsupported_reason_and_refines() {
    let src = r#"unsup_post :: package {
  bits :: api (x: I64) -> I64
    ensures out == (x ^ 1)
  { x }

  shift :: api (x: I64) -> I64
    ensures out == (x << 1)
  { x }

  M :: refine U8 where self == (self << 0)

  bad_refine :: api (n: U8) -> M
  { n }

  expose { bad_refine, bits, shift }
}"#;
    let pkg = parse_program(src).expect("strict unsupported post package");
    let verifier = Verifier::new(&pkg, "inline.lt");
    let obs: BTreeMap<String, _> = verifier
        .verify_all_smts()
        .into_iter()
        .map(|o| (o.id.clone(), o))
        .collect();
    for id in [
        "unsup_post.bits#ensures[0]",
        "unsup_post.shift#ensures[0]",
        "unsup_post.bad_refine#refine[ret]",
    ] {
        let ob = obs
            .get(id)
            .unwrap_or_else(|| panic!("missing obligation {}", id));
        assert_eq!(ob.status, Status::Unknown, "{}", id);
        assert_eq!(
            ob.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "{}",
            id
        );
    }
}

#[test]
fn frontend_marks_unsupported_types_unknown_not_failed() {
    let src = r#"unsup_types :: package {
  json { JsonNumber } :: use "std"
  Store :: api handle
  Box<T> :: struct {
    value: T
  }
  Maybe<T> :: enum {
    Nil
    Just(T)
  }
  Wrap :: struct {
    n: JsonNumber
  }
  Blob :: refine Bytes where true

  use_json :: (n: JsonNumber) -> I64
    ensures true
  { 0 }

  use_bytes :: (b: Bytes) -> I64
    ensures true
  { 0 }

  use_handle :: (s: Store) -> I64
    ensures true
  { 0 }

  use_generic_struct :: (b: Box<I64>) -> I64
    ensures true
  { 0 }

  use_generic_enum :: (m: Maybe<I64>) -> I64
    ensures true
  { 0 }

  use_transitive :: (w: Wrap) -> I64
    ensures true
  { 0 }

  use_refine_bytes :: (b: Blob) -> I64
    ensures true
  { 0 }

  expose { Blob, Box, Maybe, Store, Wrap }
}"#;
    let pkg = parse_program(src).expect("strict unsupported types package");
    let verifier = Verifier::new(&pkg, "inline.lt");
    let obs: BTreeMap<String, _> = verifier
        .verify_all_smts()
        .into_iter()
        .map(|o| (o.id.clone(), o))
        .collect();
    for name in ["use_handle", "use_generic_struct", "use_generic_enum"] {
        let id = format!("unsup_types.{}#ensures[0]", name);
        let ob = obs
            .get(&id)
            .unwrap_or_else(|| panic!("missing obligation {}", id));
        assert_eq!(ob.status, Status::Unknown, "{}", id);
        assert_eq!(
            ob.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "{}",
            id
        );
    }
    for name in [
        "use_json",
        "use_bytes",
        "use_transitive",
        "use_refine_bytes",
    ] {
        let id = format!("unsup_types.{}#ensures[0]", name);
        let ob = obs
            .get(&id)
            .unwrap_or_else(|| panic!("missing obligation {}", id));
        assert_ne!(
            ob.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "host-only types must be supported by the shared model: {}",
            id
        );
    }
}

#[test]
fn imported_types_canonicalize_and_functions_run_in_owning_package() {
    let dir = temp_dir("canonical");
    let base = write(
        &dir,
        "base.lt",
        r#"base :: package {
  Color :: enum {
    Red
    Blue
  }
  is_red :: (c: Color) -> Bool
    ensures true
  { c == Color.Red }

  helper :: () -> I64 { 1 }
  call_helper :: () -> I64
    ensures true
  { helper() }

  expose { Color, call_helper, is_red }
}
"#,
    );
    let app = write(
        &dir,
        "app.lt",
        r#"app :: package {
  base as b :: use

  helper :: () -> I64 { 2 }

  imported_is_red :: () -> Bool
    ensures true
  { b.is_red(b.Color.Red) }

  call_base_helper :: () -> I64
    ensures true
  { b.call_helper() }

  call_local_helper :: () -> I64
    ensures true
  { helper() }

  imported_red :: () -> b.Color
    ensures true
  { b.Color.Red }

  expose { call_base_helper, call_local_helper, imported_is_red, imported_red }
}
"#,
    );
    let files = parse_files(&[base, app]).expect("strict multi-package parse");
    let app_pkg = files.iter().find(|f| f.pkg.name == "app").unwrap();
    let mut rt = Runtime::new(&app_pkg.pkg);
    let mut ctx = new_ctx(200000);
    assert_eq!(
        canonical(&rt.call_fn("imported_is_red", vec![], &mut ctx).unwrap()),
        canonical(&Val::Bool(true))
    );
    assert_eq!(
        canonical(&rt.call_fn("call_base_helper", vec![], &mut ctx).unwrap()),
        canonical(&int(1))
    );
    assert_eq!(
        canonical(&rt.call_fn("call_local_helper", vec![], &mut ctx).unwrap()),
        canonical(&int(2))
    );
    let imported_red = rt.call_fn("imported_red", vec![], &mut ctx).unwrap();
    assert!(matches!(imported_red, Val::Variant { .. }));

    // A second package with the same unqualified enum name has distinct
    // canonical identity.
    let other = write(
        &dir,
        "other.lt",
        r#"other :: package {
  Color :: enum {
    Red
    Blue
  }
  red :: () -> Color
    ensures true
  { Color.Red }

  expose { Color, red }
}
"#,
    );
    let files = parse_files(&[other]).expect("strict other package parse");
    let other_pkg = &files[0].pkg;
    let mut other_rt = Runtime::new(other_pkg);
    let mut other_ctx = new_ctx(200000);
    let other_red = other_rt.call_fn("red", vec![], &mut other_ctx).unwrap();
    assert!(!lt_verify::runtime::val_eq(&imported_red, &other_red));
}

#[test]
fn imported_refined_return_and_api_param_obligations() {
    let refine_file = write(
        &temp_dir("imported-refine"),
        "base_refine.lt",
        r#"base_refine :: package {
  Month :: refine U8 where self >= 1 && self <= 12

  expose { Month }
}
"#,
    );
    let base_pkg = parse_files(std::slice::from_ref(&refine_file))
        .expect("strict base refine parse")
        .remove(0)
        .pkg;

    let app_path = write(
        std::path::Path::new(&refine_file).parent().unwrap(),
        "app_refine.lt",
        r#"app_refine :: package {
  base_refine as b :: use

  mk_good :: api (n: U8) -> b.Month
    requires n >= 1 && n <= 12
  { n }

  mk_bad :: api (n: U8) -> b.Month
  { n }

  expose { mk_bad, mk_good }
}
"#,
    );
    let app = parse_files(&[app_path]).expect("strict imported refine app parse");
    let app_pkg = &app[0].pkg;
    let verifier = Verifier::new(app_pkg, "app_refine.lt");
    let obs: BTreeMap<String, _> = verifier
        .verify_all_smts()
        .into_iter()
        .map(|o| (o.id.clone(), o))
        .collect();
    assert_eq!(
        obs.get("app_refine.mk_good#refine[ret]")
            .expect("imported refined return obligation")
            .status,
        Status::Proven
    );
    assert_eq!(
        obs.get("app_refine.mk_bad#refine[ret]")
            .expect("imported refined return bad obligation")
            .status,
        Status::Failed
    );

    // Engine-level imported refined api parameter rejection. The HIR checker
    // also reports this separately; the solver obligation must still exist.
    let mut param_app = parse_program_lenient(
        r#"app_param :: package {
  take_month :: api (m: U8) -> U8
    ensures true
  { m }

  expose { take_month }
}
"#,
    )
    .expect("param app parse");
    param_app.key = "app_param".to_string();
    param_app
        .imports
        .push(("b".to_string(), Rc::new(base_pkg.clone())));
    let imported_month = TypeExpr::simple(&format!("{}::Month", base_pkg.key));
    param_app.functions[0].params[0].1 = imported_month;
    let verifier = Verifier::new(&param_app, "param.lt");
    let obs: BTreeMap<String, _> = verifier
        .verify_all_smts()
        .into_iter()
        .map(|o| (o.id.clone(), o))
        .collect();
    let param = obs
        .get("app_param.take_month#param[m]")
        .expect("imported refined param obligation");
    assert_eq!(param.status, Status::Failed);
    assert_eq!(param.reason.as_deref(), Some("refined_param_rejected"));
}

#[test]
fn nested_ok() {
    let src = r#"nested_ok :: package {
  option :: use "std"
  nested_ok :: (o: Option<U8?>) -> Bool
    requires o.is_some()
    ensures out
  {
    inner := o.unwrap_or(None)
    inner == None || inner.is_some()
  }

  expose { nested_ok }
}"#;
    let pkg = parse_program(src).expect("nested optional package parses");
    let ty = &pkg.functions[0].params[0].1;
    assert_eq!(ty.name, "Option");
    assert_eq!(ty.args.len(), 1);
    assert_eq!(ty.args[0].name, "Option");
    assert_eq!(ty.args[0].args.len(), 1);
    assert_eq!(ty.args[0].args[0].name, "U8");
    let mut rt = Runtime::new(&pkg);
    let opts = tier1_options(Some(200), false, "ts");
    let outcome = verify_contracts(&pkg, &mut rt, "nested_ok.lt", &opts);
    let ob = outcome
        .obligations
        .iter()
        .find(|o| o.id == "nested_ok.nested_ok#ensures[0]")
        .expect("nested_ok ensures obligation");
    assert_eq!(ob.status, Status::Tested, "reason={:?}", ob.reason);
}

#[test]
fn implemented_builtin_methods_execute() {
    let src = r#"builtins :: package {
  list { List }, set, utf8 :: use "std"
  list_any :: (xs: List<I64>) -> Bool
    ensures true
  { xs.any((x) => x > 1) }

  list_all :: (xs: List<I64>) -> Bool
    ensures true
  { xs.all((x) => x > 1) }

  list_concat :: () -> List<I64>
    ensures true
  { [1, 2].concat([3, 4]) }

  list_join :: () -> Utf8
    ensures true
  { ["a", "b"].join(",") }

  list_sort :: () -> List<I64>
    ensures true
  { [3, 1, 2].sort() }

  str_contains :: (s: Utf8) -> Bool
    ensures true
  { s.contains("ell") }

  set_union_ok :: () -> Bool
    ensures true
  {
    left := set.empty().insert(1)
    right := set.empty().insert(2)
    left.union(right).len() == 2 && left.union(right).contains(2)
  }

  set_intersect_ok :: () -> Bool
    ensures true
  {
    left := set.empty().insert(1).insert(2)
    right := set.empty().insert(2).insert(3)
    left.intersect(right).len() == 1 && left.intersect(right).contains(2)
  }

  set_difference_ok :: () -> Bool
    ensures true
  {
    left := set.empty().insert(1).insert(2)
    right := set.empty().insert(2)
    left.difference(right).len() == 1 && left.difference(right).contains(1)
  }
}"#;
    let list = |xs: Vec<i64>| Val::List(xs.into_iter().map(int).collect());
    assert_eq!(
        canonical(&call(src, "list_any", vec![list(vec![1, 2])]).unwrap()),
        canonical(&Val::Bool(true))
    );
    assert_eq!(
        canonical(&call(src, "list_any", vec![list(vec![1])]).unwrap()),
        canonical(&Val::Bool(false))
    );
    assert_eq!(
        canonical(&call(src, "list_all", vec![list(vec![2, 3])]).unwrap()),
        canonical(&Val::Bool(true))
    );
    assert_eq!(
        canonical(&call(src, "list_all", vec![list(vec![1, 3])]).unwrap()),
        canonical(&Val::Bool(false))
    );
    assert_eq!(
        canonical(&call(src, "list_concat", vec![]).unwrap()),
        canonical(&list(vec![1, 2, 3, 4]))
    );
    assert_eq!(
        canonical(&call(src, "list_join", vec![]).unwrap()),
        canonical(&Val::Str("a,b".to_string()))
    );
    assert_eq!(
        canonical(&call(src, "list_sort", vec![]).unwrap()),
        canonical(&list(vec![1, 2, 3]))
    );
    assert_eq!(
        canonical(&call(src, "str_contains", vec![Val::Str("hello".to_string())]).unwrap()),
        canonical(&Val::Bool(true))
    );
    assert_eq!(
        canonical(&call(src, "str_contains", vec![Val::Str("world".to_string())]).unwrap()),
        canonical(&Val::Bool(false))
    );
    assert_eq!(
        canonical(&call(src, "set_union_ok", vec![]).unwrap()),
        canonical(&Val::Bool(true))
    );
    assert_eq!(
        canonical(&call(src, "set_intersect_ok", vec![]).unwrap()),
        canonical(&Val::Bool(true))
    );
    assert_eq!(
        canonical(&call(src, "set_difference_ok", vec![]).unwrap()),
        canonical(&Val::Bool(true))
    );
}

#[test]
fn solver_and_property_resolve_imported_function_and_refine_owners() {
    let dir = temp_dir("owner-shadow");
    let base = write(
        &dir,
        "base.lt",
        r#"base :: package {
  helper :: (x: I64) -> I64
    ensures true
  { 1 }

  pred :: (n: U8) -> Bool
    ensures true
  { true }

  call :: (x: I64) -> I64
    requires x >= 0
    ensures out == 1
  { helper(x) }

  Good :: refine U8 where self <= 10

  expose { Good, call }
}
"#,
    );
    let app = write(
        &dir,
        "app.lt",
        r#"app :: package {
  base as b :: use

  helper :: (x: I64) -> I64
    ensures true
  { 2 }

  pred :: (n: U8) -> Bool
    ensures true
  { false }

  run :: (x: I64) -> I64
    requires x >= 0
    ensures out == 1
  { b.call(x) }

  take :: (m: b.Good) -> U8
    requires m <= 10
    ensures true
  { m }

  mk_good :: api (n: U8) -> b.Good
    requires n <= 10
    ensures true
  { n }

  expose { mk_good, run, take }
}
"#,
    );
    let app_pkg = parse_files(&[base, app]).expect("strict owner-shadow parse");
    let app_pkg = app_pkg.iter().find(|f| f.pkg.name == "app").unwrap();

    let verifier = Verifier::new(&app_pkg.pkg, "app.lt");
    let obs: BTreeMap<String, _> = verifier
        .verify_all_smts()
        .into_iter()
        .map(|o| (o.id.clone(), o))
        .collect();
    for id in [
        "app.run#requires[0]",
        "app.run#ensures[0]",
        "app.take#requires[0]",
        "app.take#ensures[0]",
        "app.mk_good#requires[0]",
        "app.mk_good#refine[ret]",
    ] {
        let ob = obs
            .get(id)
            .unwrap_or_else(|| panic!("missing solver obligation {}", id));
        assert_eq!(ob.status, Status::Proven, "{}: {:?}", id, ob.reason);
    }

    let mut rt = Runtime::new(&app_pkg.pkg);
    let opts = tier1_options(Some(200), false, "ts");
    let outcome = verify_contracts(&app_pkg.pkg, &mut rt, "app.lt", &opts);
    let by_id = |id: &str| {
        outcome
            .obligations
            .iter()
            .find(|o| o.id == id)
            .unwrap_or_else(|| panic!("missing property obligation {}", id))
    };
    for id in [
        "app.run#requires[0]",
        "app.run#ensures[0]",
        "app.take#requires[0]",
        "app.take#ensures[0]",
        "app.mk_good#requires[0]",
        "app.mk_good#ensures[0]",
    ] {
        let ob = by_id(id);
        assert_eq!(ob.status, Status::Tested, "{}: {:?}", id, ob.reason);
    }
}

#[test]
fn match_unqualified_prelude_enum_variant_is_not_a_binding() {
    let src = r#"prelude_match :: package {
  classify_result :: (r: Result<I64, NumError>) -> I64
    requires true
    ensures true
  {
    match r {
      Ok(v) => v
      Err(Overflow) => 1
      Err(DivisionByZero) => 2
      Err(_) => 3
    }
  }

  classify_error :: (e: NumError) -> I64
    requires true
    ensures true
  {
    match e {
      Overflow => 1
      DivisionByZero => 2
      _ => 3
    }
  }

  expose { classify_error, classify_result }
}"#;
    assert_eq!(
        canonical(&call(src, "classify_result", vec![ok(int(7))]).unwrap()),
        canonical(&int(7))
    );
    assert_eq!(
        canonical(
            &call(
                src,
                "classify_result",
                vec![err(num_error(NumError::Overflow))]
            )
            .unwrap()
        ),
        canonical(&int(1))
    );
    assert_eq!(
        canonical(
            &call(
                src,
                "classify_result",
                vec![err(num_error(NumError::DivisionByZero))]
            )
            .unwrap()
        ),
        canonical(&int(2)),
        "DivisionByZero must not match the bare Overflow arm"
    );
    assert_eq!(
        canonical(
            &call(
                src,
                "classify_result",
                vec![err(Val::Variant {
                    ty: "NumError".to_string(),
                    variant: "ScaleOverflow".to_string(),
                    payload: Vec::new(),
                })]
            )
            .unwrap()
        ),
        canonical(&int(3))
    );
    assert_eq!(
        canonical(
            &call(
                src,
                "classify_error",
                vec![Val::Variant {
                    ty: "NumError".to_string(),
                    variant: "DivisionByZero".to_string(),
                    payload: Vec::new(),
                }]
            )
            .unwrap()
        ),
        canonical(&int(2)),
        "bare DivisionByZero must not bind the payload"
    );
}

#[test]
fn struct_valued_package_binding_field_projection_runtime_and_solver() {
    let src = r#"binding_projection :: package {
  Point :: struct {
    x: I64
    y: I64
  }

  B: Point :: Point(x: 3, y: 4)

  read_x :: () -> I64
    requires true
    ensures out == B.x
  { B.x }

  read_y :: () -> I64
    requires true
    ensures out == B.y
  { B.y }

  expose { Point, read_x, read_y }
}"#;
    assert_eq!(
        canonical(&call(src, "read_x", vec![]).unwrap()),
        canonical(&int(3))
    );
    assert_eq!(
        canonical(&call(src, "read_y", vec![]).unwrap()),
        canonical(&int(4))
    );

    let pkg = parse_program(src).expect("strict binding projection package");
    let verifier = Verifier::new(&pkg, "binding_projection.lt");
    let obs: BTreeMap<String, _> = verifier
        .verify_all_smts()
        .into_iter()
        .map(|o| (o.id.clone(), o))
        .collect();
    for id in [
        "binding_projection.read_x#requires[0]",
        "binding_projection.read_x#ensures[0]",
        "binding_projection.read_y#requires[0]",
        "binding_projection.read_y#ensures[0]",
    ] {
        let ob = obs
            .get(id)
            .unwrap_or_else(|| panic!("missing solver obligation {}", id));
        assert_eq!(ob.status, Status::Proven, "{}: {:?}", id, ob.reason);
    }
}

#[test]
fn spec_sha256_tracks_decimal_and_template_payloads() {
    let base_src = r#"hash_payload :: package {
  decimal_guard :: api (x: Decimal<1>) -> Bool
    requires x > 1.5
    ensures true
  { true }

  template_guard :: api (name: Utf8, tag: Utf8) -> Bool
    requires `hello ${name}` == tag
    ensures true
  { true }

  expose { decimal_guard, template_guard }
}"#;
    let base_pkg = parse_program(base_src).expect("strict hash payload package");
    let base = spec_sha256(&base_pkg);

    let decimal_changed = base_src.replace("requires x > 1.5", "requires x > 2.5");
    assert_ne!(decimal_changed, base_src);
    let decimal_pkg = parse_program(&decimal_changed).expect("decimal mutation parses");
    assert_ne!(
        spec_sha256(&decimal_pkg),
        base,
        "changing an unsupported decimal literal must change spec_sha256"
    );

    let template_content_changed = base_src.replace("`hello ${name}`", "`hi ${name}`");
    assert_ne!(template_content_changed, base_src);
    let content_pkg =
        parse_program(&template_content_changed).expect("template content mutation parses");
    assert_ne!(
        spec_sha256(&content_pkg),
        base,
        "changing template content must change spec_sha256"
    );

    let template_expr_changed = base_src.replace("`hello ${name}`", "`hello ${tag}`");
    assert_ne!(template_expr_changed, base_src);
    let expr_pkg = parse_program(&template_expr_changed).expect("template expr mutation parses");
    assert_ne!(
        spec_sha256(&expr_pkg),
        base,
        "changing a template interpolation expression must change spec_sha256"
    );
}

#[test]
fn try_in_contract_propagates_option_result_false_without_flow_leak() {
    let src = r#"contract_try :: package {
  guarded :: api (r: Result<I64, NumError>) -> Result<I64, NumError>
    requires (r? > 0)
    ensures true
  { Ok(0) }

  expose { guarded }
}"#;
    let pkg = parse_program(src).expect("strict contract try package");
    let clause = pkg.functions[0].clauses[0].e.clone();
    let mut rt = Runtime::new(&pkg);
    let mut ctx = new_ctx(200000);
    let failed = eval_contract(
        &clause,
        &[("r".to_string(), err(num_error(NumError::Overflow)))],
        &mut rt,
        &mut ctx,
    )
    .expect("`?` propagation is evaluated in contracts");
    assert!(!failed, "Err propagation must make the clause false");
    let passed = eval_contract(&clause, &[("r".to_string(), ok(int(5)))], &mut rt, &mut ctx)
        .expect("Ok unwrap in contract");
    assert!(passed, "Ok value must satisfy r? > 0");

    let mut rt = Runtime::new(&pkg);
    let opts = tier1_options(Some(50), false, "ts");
    let outcome = verify_contracts(&pkg, &mut rt, "contract_try.lt", &opts);
    let ob = outcome
        .obligations
        .iter()
        .find(|o| o.id == "contract_try.guarded#requires[0]")
        .expect("requires obligation");
    assert_eq!(ob.status, Status::Tested, "reason={:?}", ob.reason);
}

#[test]
fn spec_sha256_loop_ghosts_include_position_and_loop_header() {
    let base_src = r#"loop_hash :: package {
  two_loops :: (x: I64) -> Result<I64, NumError>
    requires true
    ensures true
  {
    n: I64 := x
    while n < 10 invariant n >= 0 {
      n = (n + 1)?
    }
    while n < 20 {
      n = (n + 1)?
    }
    Ok(n)
  }
}"#;
    let base_kind = parse_program(base_src).expect("strict loop hash package");
    let base = spec_sha256(&base_kind);

    let moved = base_src.replace(
        "while n < 10 invariant n >= 0 {\n      n = (n + 1)?\n    }\n    while n < 20 {",
        "while n < 10 {\n      n = (n + 1)?\n    }\n    while n < 20 invariant n >= 0 {",
    );
    assert_ne!(moved, base_src, "invariant move mutation did not apply");
    let moved_pkg = parse_program(&moved).expect("moved invariant parses");
    assert_ne!(
        spec_sha256(&moved_pkg),
        base,
        "moving a loop invariant between loops must change spec_sha256"
    );

    let condition_changed = base_src.replace(
        "while n < 10 invariant n >= 0",
        "while n < 11 invariant n >= 0",
    );
    assert_ne!(condition_changed, base_src);
    let condition_pkg = parse_program(&condition_changed).expect("loop condition mutation parses");
    assert_ne!(
        spec_sha256(&condition_pkg),
        base,
        "changing the guarded loop condition must change spec_sha256"
    );
}

#[test]
fn dict_ord_sorts_entries_by_key_and_preserves_iteration_order() {
    let src = r#"wave11_dict_ord :: package {
  dict, list { List }, ord { Ordering } :: use "std"
  dict_equal_ord :: api () -> Ordering {
    ord.cmp(["a": 1, "b": 2], ["b": 2, "a": 1])
  }
  dict_keyed_less :: api () -> Ordering {
    ord.cmp(["b": 1, "a": 9], ["a": 9, "b": 2])
  }
  dict_keyed_reverse :: api () -> Ordering {
    ord.cmp(["a": 9, "b": 2], ["b": 1, "a": 9])
  }
  dict_keys :: api () -> List<Utf8> {
    d := ["b": 1, "a": 9]
    d.keys()
  }

  expose { dict_equal_ord, dict_keyed_less, dict_keyed_reverse, dict_keys }
}"#;
    let order = |name: &str| Val::Variant {
        ty: "Ordering".to_string(),
        variant: name.to_string(),
        payload: vec![],
    };
    assert_eq!(
        canonical(&call(src, "dict_equal_ord", vec![]).unwrap()),
        canonical(&order("Equal"))
    );
    assert_eq!(
        canonical(&call(src, "dict_keyed_less", vec![]).unwrap()),
        canonical(&order("Less"))
    );
    assert_eq!(
        canonical(&call(src, "dict_keyed_reverse", vec![]).unwrap()),
        canonical(&order("Greater"))
    );
    assert_eq!(
        canonical(&call(src, "dict_keys", vec![]).unwrap()),
        canonical(&Val::List(vec![
            Val::Str("b".to_string()),
            Val::Str("a".to_string())
        ]))
    );
}

#[test]
fn contract_block_returns_are_unsupported_with_and_without_try() {
    use lt_verify::ast::ClauseKind;
    let src = r#"block_return_contracts :: package {
  match_return :: api (o: Option<I64>) -> Bool
    requires true
    ensures (match o {
      Some(v) => { return true }
      None => true
    })
  { true }

  if_return :: api (b: Bool) -> Bool
    requires true
    ensures (if b { return true } else { false })
  { true }

  match_return_try :: api (r: Result<I64, NumError>) -> Result<Bool, NumError>
    requires true
    ensures (match r {
      Ok(_) => { return Ok(r? > 0) }
      Err(_) => true
    })
  { Ok(true) }

  if_return_try :: api (r: Result<I64, NumError>) -> Result<Bool, NumError>
    requires true
    ensures (if true { return Ok(r? > 0) } else { false })
  { Ok(true) }

  plain_try :: api (r: Result<I64, NumError>) -> Result<Bool, NumError>
    requires true
    ensures (r? > 0)
  { Ok(true) }

  expose { if_return, if_return_try, match_return, match_return_try, plain_try }
}"#;
    let pkg = parse_program(src).expect("strict block-return contract package");
    let ensures_clause = |name: &str| {
        pkg.functions
            .iter()
            .find(|f| f.name == name)
            .and_then(|f| f.clauses.iter().find(|c| c.kind == ClauseKind::Ensures))
            .map(|c| c.e.clone())
            .unwrap_or_else(|| panic!("missing ensures for {name}"))
    };

    let cases: Vec<(&str, Vec<(String, Val)>)> = vec![
        ("match_return", vec![("o".to_string(), some(int(1)))]),
        ("match_return", vec![("o".to_string(), none())]),
        ("if_return", vec![("b".to_string(), Val::Bool(true))]),
        ("if_return", vec![("b".to_string(), Val::Bool(false))]),
        ("match_return_try", vec![("r".to_string(), ok(int(5)))]),
        (
            "match_return_try",
            vec![("r".to_string(), err(num_error(NumError::Overflow)))],
        ),
        ("if_return_try", vec![("r".to_string(), ok(int(5)))]),
        (
            "if_return_try",
            vec![("r".to_string(), err(num_error(NumError::Overflow)))],
        ),
    ];
    for (name, bindings) in cases {
        let clause = ensures_clause(name);
        let mut rt = Runtime::new(&pkg);
        let mut ctx = new_ctx(200000);
        let err = eval_contract(&clause, &bindings, &mut rt, &mut ctx)
            .expect_err("contract block return must be unsupported");
        assert!(
            err.contains(lt_verify::runtime::UNSUPPORTED_CONSTRUCT),
            "{name}: unexpected error {err}"
        );
    }

    let plain = ensures_clause("plain_try");
    let mut rt = Runtime::new(&pkg);
    let mut ctx = new_ctx(200000);
    assert!(
        !eval_contract(
            &plain,
            &[("r".to_string(), err(num_error(NumError::Overflow)),)],
            &mut rt,
            &mut ctx
        )
        .expect("`?` propagation stays supported in contracts"),
        "Err propagation must still make the clause false"
    );
    assert!(
        eval_contract(&plain, &[("r".to_string(), ok(int(5)))], &mut rt, &mut ctx)
            .expect("Ok unwrap stays supported in contracts"),
        "Ok value must satisfy r? > 0"
    );
}

#[test]
fn runtime_trim_indent_reference_edge_cases() {
    let src = r#"trim_ref :: package {
  utf8 :: use "std"
  tab :: () -> Utf8
    ensures true
  { "\ta\n\tb".trim_indent() }

  spaces_leading :: () -> Utf8
    ensures true
  { "  \n  a".trim_indent() }

  whitespace_remainder :: () -> Utf8
    ensures true
  { "   \n  a".trim_indent() }

  trailing_spaces :: () -> Utf8
    ensures true
  { "a\nb  ".trim_indent() }

  unicode_indent :: () -> Utf8
    ensures true
  { "\u{3000}a\n\u{3000}  b".trim_indent() }

  blank_edges :: () -> Utf8
    ensures true
  { "\n    a\n      b\n".trim_indent() }

  expose { blank_edges, spaces_leading, tab, trailing_spaces, unicode_indent, whitespace_remainder }
}"#;
    assert_eq!(
        canonical(&call(src, "tab", vec![]).unwrap()),
        canonical(&Val::Str("a\nb".to_string()))
    );
    assert_eq!(
        canonical(&call(src, "spaces_leading", vec![]).unwrap()),
        canonical(&Val::Str("\na".to_string()))
    );
    assert_eq!(
        canonical(&call(src, "whitespace_remainder", vec![]).unwrap()),
        canonical(&Val::Str(" \na".to_string()))
    );
    assert_eq!(
        canonical(&call(src, "trailing_spaces", vec![]).unwrap()),
        canonical(&Val::Str("a\nb  ".to_string()))
    );
    assert_eq!(
        canonical(&call(src, "unicode_indent", vec![]).unwrap()),
        canonical(&Val::Str("a\n  b".to_string()))
    );
    assert_eq!(
        canonical(&call(src, "blank_edges", vec![]).unwrap()),
        canonical(&Val::Str("a\n  b".to_string()))
    );
}

#[test]
fn recursive_helper_in_method_lambda_argument_is_bounded() {
    let src = r#"recursive_method :: package {
  list { List } :: use "std"
  helper :: (n: I64) -> List<I64>
    ensures true
  { [n].filter((v) => helper(v).len() >= 0) }

  probe :: api (x: I64) -> Bool
    requires true
    ensures helper(x).len() >= 0
    ensures [x].filter((v) => helper(v).len() >= 0).len() >= 0
  { true }

  expose { probe }
}"#;
    let pkg = parse_program(src).expect("strict recursive-method package");
    let ir = pkg.ir_program.as_ref().expect("compiler IR attached");
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec = lt_verify::harness::build_harness_spec(target, &pkg, "inline.lt", ir, 10, 1);
        assert!(
            spec.skipped_ids
                .iter()
                .any(|id| id.contains("recursive_method.probe")),
            "{target} must reject unbounded recursive helper method argument: supported={:?} skipped={:?}",
            spec.supported_ids,
            spec.skipped_ids
        );
    }
}

#[test]
fn wave1_helpers_are_supported_in_verification() {
    let src = r#"wave1_verify_status :: package {
  dict { Dict }, int, result, set { Set }, utf8 :: use "std"
  empty_dict :: () -> Dict<I64> { dict.empty() }

  abs_contract :: api (x: I64) -> I64
    requires true
    ensures int.abs(-5) == Ok(5)
    ensures int.abs(x).is_ok() == (x != -9223372036854775808)
  { x }

  utf8_contract :: api (s: Utf8) -> Bool
    requires true
    ensures utf8.byte_len(s) == s.byte_len()
    ensures utf8.utf16_len("😀") == 2
    ensures utf8.find("abc", "b") == Some(1)
    ensures utf8.lines("a\nb\n") == ["a", "b"]
    ensures utf8.repeat("ab", 2) == "abab"
    ensures utf8.repeat(s, 0) == ""
  { true }

  utf8_method_contract :: api (s: Utf8) -> Bool
    requires true
    ensures "A👍é".byte_len() == 7
    ensures "A👍é".utf16_len() == 4
  { true }

  set_method_contract :: api (a: Set<I64>, b: Set<I64>) -> Bool
    requires true
    ensures a.is_subset(a)
    ensures a.is_superset(a)
    ensures a.symmetric_difference(a).len() == 0
  { true }

  set_module_contract :: api (a: Set<I64>, b: Set<I64>) -> Bool
    requires true
    ensures set.is_subset(a, a)
    ensures set.is_superset(a, a)
    ensures set.symmetric_difference(a, a).len() == 0
    ensures set.is_subset(set.intersect(a, a), a)
  { true }

  dict_contract :: api () -> Bool
    requires true
    ensures empty_dict().len() == 0
  { true }

  expose {
    abs_contract,
    dict_contract,
    set_method_contract,
    set_module_contract,
    utf8_contract,
    utf8_method_contract,
  }
}"#;
    let pkg = parse_program(src).expect("strict wave1 verifier status package");

    let mut rt = Runtime::new(&pkg);
    let opts = tier1_options(Some(20), false, "ts");
    let outcome = verify_contracts(&pkg, &mut rt, "wave1_status.lt", &opts);
    for ob in &outcome.obligations {
        assert_ne!(
            ob.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "{}: Wave 1 helpers must be supported, got {:?}",
            ob.id,
            ob.status
        );
        assert_eq!(ob.status, Status::Tested, "{}: {:?}", ob.id, ob.reason);
    }
    assert_eq!(
        outcome
            .obligations
            .iter()
            .filter(|o| o.id.contains("#ensures"))
            .count(),
        18,
        "unexpected obligations: {:#?}",
        outcome.obligations
    );

    let smt = Verifier::new(&pkg, "wave1_status.lt").verify_all_smts();
    for ob in smt.iter().filter(|o| o.id.contains("#ensures")) {
        assert_ne!(ob.status, Status::Failed, "{}: {:?}", ob.id, ob.reason);
        if ob.status == Status::Unknown {
            assert!(
                ob.reason
                    .as_deref()
                    .is_some_and(|reason| reason.starts_with("unknown:")),
                "{}: unknown must carry an explicit reason: {:?}",
                ob.id,
                ob.reason
            );
        }
    }
}

#[test]
fn wave1_helper_aliases_and_selective_imports_are_supported() {
    let src = r#"wave1_alias_status :: package {
  dict { Dict, empty as empty_dict }, int { abs }, set as ss { Set, is_subset as subset }, utf8 as text { byte_len as byte_size } :: use "std"
  dict_value :: () -> Dict<I64> { empty_dict() }

  alias_module_utf8 :: api (s: Utf8) -> Bool
    requires true
    ensures text.byte_len("é") == 2
  { true }

  alias_item_utf8 :: api (s: Utf8) -> Bool
    requires true
    ensures byte_size("é") == 2
  { true }

  alias_item_int :: api (x: I64) -> Bool
    requires true
    ensures abs(-5) == Ok(5)
  { true }

  alias_item_set :: api (a: Set<I64>, b: Set<I64>) -> Bool
    requires true
    ensures subset(a, a)
  { true }

  alias_module_set :: api (a: Set<I64>, b: Set<I64>) -> Bool
    requires true
    ensures ss.is_subset(a, a)
    ensures ss.is_superset(a, a)
  { true }

  alias_item_dict :: api () -> Bool
    requires true
    ensures dict_value().len() == 0
  { true }

  expose {
    alias_item_dict,
    alias_item_int,
    alias_item_set,
    alias_item_utf8,
    alias_module_set,
    alias_module_utf8,
  }
}"#;
    let pkg = parse_program(src).expect("strict wave1 alias package");

    let mut rt = Runtime::new(&pkg);
    let opts = tier1_options(Some(20), false, "ts");
    let outcome = verify_contracts(&pkg, &mut rt, "wave1_alias.lt", &opts);
    for ob in outcome
        .obligations
        .iter()
        .filter(|o| o.id.contains("#ensures"))
    {
        assert_ne!(
            ob.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "{}: {:?}",
            ob.id,
            ob.status
        );
        assert_eq!(ob.status, Status::Tested, "{}: {:?}", ob.id, ob.reason);
    }
    assert_eq!(
        outcome
            .obligations
            .iter()
            .filter(|o| o.id.contains("#ensures"))
            .count(),
        7
    );

    let smt = Verifier::new(&pkg, "wave1_alias.lt").verify_all_smts();
    for ob in smt.iter().filter(|o| o.id.contains("#ensures")) {
        assert_ne!(
            ob.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "{}: {:?}",
            ob.id,
            ob.status
        );
    }
}

#[test]
fn solver_method_forms_report_unsupported_construct_before_strings() {
    let src = r#"wave1_method_symbolic :: package {
  utf8 :: use "std"

  method_arg :: api (s: Utf8) -> Bool
    requires true
    ensures s.find("a") == None
  { true }

  literal_receiver :: api () -> Bool
    requires true
    ensures "abc".find("a") == None
  { true }

  expose { literal_receiver, method_arg }
}"#;
    let pkg = parse_program(src).expect("strict wave1 method symbolic package");
    let smt = Verifier::new(&pkg, "wave1_method.lt").verify_all_smts();
    for ob in smt.iter().filter(|o| o.id.contains("#ensures")) {
        assert_eq!(ob.status, Status::Unknown, "{}: {:?}", ob.id, ob.reason);
        assert!(
            ob.reason
                .as_deref()
                .is_some_and(|reason| reason.starts_with("unknown:")),
            "{}: {:?}",
            ob.id,
            ob.reason
        );
    }
}

#[test]
fn wave1_helper_reexports_are_resolved_supported() {
    let dir = temp_dir("wave1-reexport");
    let facade = write(
        &dir,
        "facade_pkg.lt",
        r#"facade_pkg :: package {
  utf8 { byte_len as byte_size } :: use "std"

  expose { byte_size }
}
"#,
    );
    let app = write(
        &dir,
        "app_pkg.lt",
        r#"app_pkg :: package {
  facade_pkg { byte_size as bs } :: use

  item_call :: api (s: Utf8) -> Bool
    requires true
    ensures bs("é") == 2
  { true }

  expose { item_call }
}
"#,
    );
    let files = parse_files(&[facade, app]).expect("strict wave1 re-export parse");
    let app_pkg = files
        .iter()
        .find(|file| file.pkg.name == "app_pkg")
        .expect("app package");

    let mut rt = Runtime::new(&app_pkg.pkg);
    let opts = tier1_options(Some(20), false, "ts");
    let outcome = verify_contracts(&app_pkg.pkg, &mut rt, "app_pkg.lt", &opts);
    let ensures: Vec<_> = outcome
        .obligations
        .iter()
        .filter(|o| o.id.contains("#ensures"))
        .collect();
    assert_eq!(ensures.len(), 1);
    for ob in ensures {
        assert_ne!(
            ob.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "{}: re-exported helper must be supported: {:?}",
            ob.id,
            ob.status
        );
        assert_eq!(ob.status, Status::Tested, "{}: {:?}", ob.id, ob.reason);
    }

    let smt = Verifier::new(&app_pkg.pkg, "app_pkg.lt").verify_all_smts();
    for ob in smt.iter().filter(|o| o.id.contains("#ensures")) {
        assert_ne!(
            ob.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "{}: {:?}",
            ob.id,
            ob.status
        );
    }
}
