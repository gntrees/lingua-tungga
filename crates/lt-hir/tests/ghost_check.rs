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
