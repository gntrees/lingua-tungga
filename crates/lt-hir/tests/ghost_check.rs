use std::path::PathBuf;

use lt_hir::{check_entries, CheckOutput, FixedInt, MapLoader, Ty};

fn check(name: &str, body: &str) -> (CheckOutput, String) {
    let source = format!("{name} :: package {{\n{body}\n}}\n");
    let mut loader = MapLoader::new();
    loader.add(&format!("{name}.lt"), &source);
    let out = check_entries(&[PathBuf::from(format!("{name}.lt"))], &mut loader);
    (out, source)
}

fn messages(out: &CheckOutput) -> Vec<String> {
    out.diagnostics
        .iter()
        .map(|file| file.diagnostic.message.clone())
        .collect()
}

fn assert_ok(name: &str, body: &str) -> CheckOutput {
    let (out, source) = check(name, body);
    assert!(
        out.diagnostics.is_empty(),
        "unexpected diagnostics for {source}:\n{:#?}",
        messages(&out)
    );
    out
}

fn assert_has(name: &str, body: &str, needle: &str) -> (CheckOutput, String) {
    let (out, source) = check(name, body);
    let diagnostics = messages(&out);
    assert!(
        diagnostics.iter().any(|message| message.contains(needle)),
        "expected a diagnostic containing `{needle}` for {source}, got {diagnostics:#?}"
    );
    (out, source)
}

fn check_files(files: &[(&str, &str)], entry: &str) -> CheckOutput {
    let mut loader = MapLoader::new();
    for (path, source) in files {
        loader.add(path, source);
    }
    check_entries(&[PathBuf::from(entry)], &mut loader)
}

#[test]
fn valid_contract_types_and_out_resolve() {
    let out = assert_ok(
        "contracts",
        r#"
export api f :: (x: I64) -> I64
  requires x >= 0
  ensures out == x
  ensures out >= 0
  decreases x
{
  x
}
"#,
    );
    assert_eq!(out.program.modules[0].functions.len(), 1);
}

#[test]
fn requires_must_have_type_bool() {
    let (_, _) = assert_has(
        "bad_contract",
        r#"
f :: (x: I64) -> I64
  requires x
{
  x
}
"#,
        "expected `Bool` in this `requires` clause",
    );
}

#[test]
fn ensures_must_have_type_bool() {
    assert_has(
        "bad_ensures",
        r#"
f :: (x: I64) -> I64
  ensures 1
{
  x
}
"#,
        "expected `Bool` in this `ensures` clause",
    );
}

#[test]
fn unknown_identifier_in_clause_reports_on_clause_span() {
    let (out, source) = assert_has(
        "unknown_clause",
        r#"
f :: (x: I64) -> I64
  requires y > 0
{
  x
}
"#,
        "unknown variable `y`",
    );
    let diagnostic = &out.diagnostics[0].diagnostic;
    let text = &source[diagnostic.span.start..diagnostic.span.end];
    assert_eq!(text, "requires y > 0");
}

#[test]
fn decreases_must_be_integer_like() {
    assert_has(
        "bad_decreases",
        r#"
f :: (x: I64) -> I64
  decreases true
{
  x
}
"#,
        "`decreases` measure must be an integer",
    );
}

#[test]
fn struct_invariant_binds_self_and_fields() {
    assert_ok(
        "struct_invariant",
        r#"
export api Range :: struct {
  lo: I64
  hi: I64
} invariant self.lo <= self.hi && lo <= hi
"#,
    );
    assert_has(
        "struct_invariant_bad",
        r#"
export api Range :: struct {
  lo: I64
  hi: I64
} invariant self.lo
"#,
        "expected `Bool` in this `invariant`",
    );
}

#[test]
fn enum_invariant_binds_self() {
    assert_ok(
        "enum_invariant",
        r#"
export api Color :: enum {
  Red
  Green
} invariant self == Color.Red || self == Color.Green
"#,
    );
}

#[test]
fn refine_base_and_predicate_are_checked() {
    let out = assert_ok(
        "refine",
        r#"
export Month :: refine U8 where self >= 1 && self <= 12

export as_u8 :: (m: Month) -> U8 {
  m
}
"#,
    );
    let module = &out.program.modules[0];
    assert_eq!(module.refines.len(), 1);
    assert_eq!(module.refines[0].base, Ty::Fixed(FixedInt::U8));
    let param_ty = &module.functions[0].params[0].1;
    assert_eq!(*param_ty, Ty::Fixed(FixedInt::U8));

    assert_has(
        "bad_refine_base",
        "Bad :: refine Bool where self",
        "refine base `Bool` is not allowed",
    );
    assert_has(
        "bad_refine_list",
        "Bad :: refine List<U8> where true",
        "refine base",
    );
    assert_has(
        "bad_refine_predicate",
        "Month :: refine U8 where self",
        "expected `Bool` in this `refine` predicate",
    );
}

#[test]
fn spec_helper_resolves_in_spec_contexts_but_is_not_runtime() {
    let out = assert_ok(
        "ghost_fn",
        r#"
helper :: spec (n: I64) -> I64
  requires n >= 0
  decreases n
{
  n
}

export f :: (x: I64) -> I64
  requires helper(x) >= 0
  ensures out == x
{
  x
}
"#,
    );
    let module = &out.program.modules[0];
    assert_eq!(module.ghost_functions.len(), 1);
    assert_eq!(module.functions.len(), 1);
    assert_eq!(module.functions[0].name, "f");
}

#[test]
fn valid_model_type_checks_and_is_registered() {
    let out = assert_ok(
        "models",
        r#"
Door :: enum {
  Shut
  Open
}

Action :: enum {
  Inner
  Outer
}

State :: struct {
  door: Door
}

export tick :: (s: State) -> State {
  s
}

airlock :: verify.model {
  state: State
  action: Action
  init: [State(door: Door.Shut)]
  actions: (s) => [Action.Inner, Action.Outer]
  step: (s, a) => Some(tick(s))
  check: (s) => s.door == Door.Open || s.door == Door.Shut
}
"#,
    );
    let module = &out.program.modules[0];
    assert_eq!(module.models.len(), 1);
    assert_eq!(module.models[0].name, "airlock");
    assert_eq!(module.functions.len(), 1);
}

#[test]
fn model_check_must_return_bool() {
    assert_has(
        "bad_model",
        r#"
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

m :: verify.model {
  state: State
  action: Action
  init: [State(door: Door.Shut)]
  actions: (s) => [Action.Inner]
  step: (s, a) => Some(s)
  check: (s) => s.door
}
"#,
        "in the `check` field of model `m`",
    );
}
#[test]
fn loop_invariant_and_decreases_are_checked() {
    assert_ok(
        "loop_ok",
        r#"
tick :: () {
  x := 0
  while x < 10 invariant x >= 0 decreases x {
    break
  }
}
"#,
    );
    assert_has(
        "loop_bad",
        r#"
tick :: () {
  x := 0
  while x < 10 invariant x {
    break
  }
}
"#,
        "expected `Bool` in this loop `invariant`",
    );
}

#[test]
fn spec_helper_is_not_callable_from_runtime_body() {
    assert_has(
        "ghost_runtime_only",
        r#"
helper :: spec (n: I64) -> I64 {
  n
}

export f :: (x: I64) -> I64 {
  helper(x)
}
"#,
        "unknown function or type `helper`",
    );
}

#[test]
fn generated_checks_typecheck_with_expected_signatures() {
    let body = r#"
export Month :: refine U8 where self >= 1 && self <= 12

export api Range :: struct {
  lo: I64
  hi: I64
} invariant lo <= hi

export api Color :: enum {
  Red
  Green
} invariant self == Color.Red || self == Color.Green

export as_month :: (n: U8) -> Option<Month> {
  check_month(n)
}

export as_range :: (lo: I64, hi: I64) -> Option<Range> {
  check_range(lo, hi)
}

export as_color :: (c: Color) -> Option<Color> {
  check_color(c)
}
"#;
    let (out, source) = check("generated_checks_ok", body);
    assert!(out.diagnostics.is_empty(), "{:#?}", messages(&out));

    let module = &out.program.modules[0];
    let month = module
        .functions
        .iter()
        .find(|function| function.name == "check_month")
        .expect("generated refine check");
    assert_eq!(month.params.len(), 1);
    assert_eq!(month.params[0].1, Ty::Fixed(FixedInt::U8));
    assert_eq!(month.ret, Ty::option(Ty::Fixed(FixedInt::U8)));

    let range = module
        .functions
        .iter()
        .find(|function| function.name == "check_range")
        .expect("generated struct check");
    assert_eq!(
        range
            .params
            .iter()
            .map(|(name, ty, _)| (name.as_str(), ty.clone()))
            .collect::<Vec<_>>(),
        vec![
            ("lo", Ty::Fixed(FixedInt::I64)),
            ("hi", Ty::Fixed(FixedInt::I64)),
        ]
    );
    assert!(matches!(
        &range.ret,
        Ty::Option(inner)
            if matches!(inner.as_ref(), Ty::Named(name, _) if name.name == "Range")
    ));

    let color = module
        .functions
        .iter()
        .find(|function| function.name == "check_color")
        .expect("generated enum check");
    assert_eq!(color.params.len(), 1);
    assert!(matches!(
        &color.params[0].1,
        Ty::Named(name, _) if name.name == "Color"
    ));
    assert!(matches!(
        &color.ret,
        Ty::Option(inner)
            if matches!(inner.as_ref(), Ty::Named(name, _) if name.name == "Color")
    ));

    // Calls resolve to the generated declaration, for go-to-definition.
    let call_offset = source.find("check_month(n)").unwrap() + 4;
    let (decl_module, decl_span) = out.refs.at(0, call_offset).expect("check_month ref");
    assert_eq!(decl_module, 0);
    assert_eq!(decl_span, module.refines[0].span);
}

#[test]
fn generated_check_rejects_wrong_argument_types() {
    assert_has(
        "bad_refine_check_arg",
        r#"
Month :: refine U8 where self >= 1 && self <= 12

export f :: (s: Utf8) -> Option<Month> {
  check_month(s)
}
"#,
        "expected `U8` for `n`, found `Utf8`",
    );
    assert_has(
        "bad_struct_check_arg",
        r#"
export api Range :: struct {
  lo: I64
  hi: I64
} invariant lo <= hi

export f :: (lo: I64, hi: Utf8) -> Option<Range> {
  check_range(lo, hi)
}
"#,
        "expected `I64` for `hi`, found `Utf8`",
    );
    assert_has(
        "bad_enum_check_arg",
        r#"
export api Color :: enum {
  Red
  Green
} invariant self == Color.Red

export f :: (n: I64) -> Option<Color> {
  check_color(n)
}
"#,
        "expected `Color` for `value`, found `I64`",
    );
}

#[test]
fn generated_check_rejects_wrong_arity() {
    assert_has(
        "bad_refine_check_arity",
        r#"
Month :: refine U8 where self >= 1 && self <= 12

export f :: () -> Option<Month> {
  check_month(1, 2)
}
"#,
        "`check_month` expects 1 argument(s), found 2",
    );
    assert_has(
        "bad_struct_check_arity",
        r#"
export api Range :: struct {
  lo: I64
  hi: I64
} invariant lo <= hi

export f :: (lo: I64) -> Option<Range> {
  check_range(lo)
}
"#,
        "`check_range` expects 2 argument(s), found 1",
    );
    assert_has(
        "bad_enum_check_arity",
        r#"
export api Color :: enum {
  Red
} invariant self == Color.Red

export f :: () -> Option<Color> {
  check_color()
}
"#,
        "`check_color` expects 1 argument(s), found 0",
    );
}

#[test]
fn unknown_generated_check_name_is_rejected() {
    assert_has(
        "unknown_check",
        r#"
export f :: (n: I64) -> I64 {
  check_missing(n)
}
"#,
        "unknown function or type `check_missing`",
    );
    // Structs without an invariant have no generated constructor.
    assert_has(
        "no_invariant_check",
        r#"
export Plain :: struct {
  n: I64
}

export f :: (n: I64) -> Option<Plain> {
  check_plain(n)
}
"#,
        "unknown function or type `check_plain`",
    );
}

#[test]
fn generated_checks_are_importable_and_reexportable() {
    let checks = r#"
checks :: package {
  export Month :: refine U8 where self >= 1 && self <= 12

  export api Range :: struct {
    lo: I64
    hi: I64
  } invariant lo <= hi

  export api Color :: enum {
    Red
    Green
  } invariant self == Color.Red || self == Color.Green

  export mk :: (n: U8) -> Option<Month> {
    check_month(n)
  }
}
"#;
    let facade = r#"
facade :: package {
  checks { export check_month, export check_range, export check_color } :: import
}
"#;
    let app = r#"
app :: package {
  checks { check_month, Month } :: import
  facade { check_range, check_color } :: import

  export via_import :: (n: U8) -> Option<Month> {
    check_month(n)
  }

  export via_reexport :: (lo: I64, hi: I64) -> Option<checks.Range> {
    check_range(lo, hi)
  }

  export via_qualified :: (c: checks.Color) -> Option<checks.Color> {
    checks.check_color(c)
  }
}
"#;
    let out = check_files(
        &[
            ("checks.lt", checks),
            ("facade.lt", facade),
            ("app.lt", app),
        ],
        "app.lt",
    );
    assert!(out.diagnostics.is_empty(), "{:#?}", messages(&out));
}

#[test]
fn private_generated_checks_are_not_importable() {
    let checks = r#"
checks :: package {
  Month :: refine U8 where self >= 1 && self <= 12
}
"#;
    let app = r#"
app :: package {
  checks { check_month } :: import

  export f :: (n: U8) -> Option<U8> {
    check_month(n)
  }
}
"#;
    let out = check_files(&[("checks.lt", checks), ("app.lt", app)], "app.lt");
    let diagnostics = messages(&out);
    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("private to package `checks`")),
        "expected private check diagnostic, got {diagnostics:#?}"
    );
}

#[test]
fn generated_check_name_collision_is_reported() {
    assert_has(
        "check_collision",
        r#"
Month :: refine U8 where self >= 1 && self <= 12

check_month :: (n: U8) -> Option<U8> {
  Some(n)
}
"#,
        "declared more than once",
    );
}

#[test]
fn public_unsupported_predicates_are_visible_errors() {
    let (out, source) = assert_has(
        "bad_public_refine_pred",
        r#"
export api Bad :: refine U8 where if self > 0 { self <= 12 } else { false }
"#,
        "unsupported-predicate",
    );
    let diagnostic = &out.diagnostics[0].diagnostic;
    let text = &source[diagnostic.span.start..diagnostic.span.end];
    assert!(text.starts_with("export api Bad :: refine"), "{text}");

    assert_has(
        "bad_public_struct_invariant",
        r#"
export api Range :: struct {
  lo: I64
  hi: I64
} invariant if lo <= hi { true } else { false }
"#,
        "unsupported-predicate",
    );
    assert_has(
        "bad_public_enum_invariant",
        r#"
export api Color :: enum {
  Red
} invariant if self == Color.Red { true } else { false }
"#,
        "unsupported-predicate",
    );
}

#[test]
fn private_unsupported_predicate_does_not_fail_check() {
    assert_ok(
        "private_bad_refine",
        r#"
Fallback :: refine U8 where if self > 0 { self <= 12 } else { false }
"#,
    );
}

#[test]
fn generic_public_refine_and_invariants_are_rejected() {
    assert_has(
        "generic_api_refine",
        "export api Months<T> :: refine U8 where self >= 1 && self <= 12",
        "unsupported-generic",
    );
    assert_has(
        "generic_api_struct_invariant",
        r#"
export api Box<T> :: struct {
  value: T
} invariant true
"#,
        "unsupported-generic",
    );
    assert_has(
        "generic_api_enum_invariant",
        r#"
export api Maybe<T> :: enum {
  Nil
  Just(T)
} invariant true
"#,
        "unsupported-generic",
    );
}

#[test]
fn supported_public_predicates_remain_accepted() {
    assert_ok(
        "supported_public_predicates",
        r#"
export Small :: refine U8 where self >= 1 && self <= 12
export Wide :: refine U128 where self > 0
export Blob :: refine Bytes where true
export api Range :: struct {
  lo: I64
  hi: I64
} invariant lo <= hi
export api Color :: enum {
  Red
  Green
} invariant self == Color.Red || self == Color.Green
"#,
    );
}

#[test]
fn public_128_bit_arithmetic_and_negation_are_unsupported() {
    assert_has(
        "wide_arithmetic",
        "export Wide :: refine U128 where self + 1 > 0",
        "unsupported-predicate",
    );
    assert_has(
        "wide_negation",
        "export Signed :: refine I128 where -self > 0",
        "unsupported-predicate",
    );
    assert_has(
        "wide_invariant_arithmetic",
        r#"
export api Big :: struct {
  n: U128
} invariant self.n + 1 > 0
"#,
        "unsupported-predicate",
    );
    assert_ok(
        "private_wide_arithmetic",
        "Wide :: refine U128 where if self > 0 { true } else { false }",
    );
}
