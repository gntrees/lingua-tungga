use std::path::{Path, PathBuf};

use lt_emit_go::{emit_package, emit_package_with_tests, emit_usage, EmittedFile};
use lt_hir::{check_entries, MapLoader};
use lt_ir::{lower_program, IrProgram};

fn lower(files: &[(&str, &str)], entry: &str) -> IrProgram {
    let mut loader = MapLoader::new();
    for (path, source) in files {
        loader.add(path, source);
    }
    let checked = check_entries(&[PathBuf::from(entry)], &mut loader);
    assert!(checked.is_ok(), "{:#?}", checked.diagnostics);

    let root = Path::new(entry)
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let names = checked
        .program
        .modules
        .iter()
        .map(|module| {
            let base = module.path.strip_prefix(&root).unwrap();
            match base.parent().filter(|dir| !dir.as_os_str().is_empty()) {
                Some(dir) => format!("{}/{}", dir.to_string_lossy(), module.name),
                None => module.name.clone(),
            }
        })
        .collect();

    let (ir, diagnostics) = lower_program(&checked.program, &checked.types, names);
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    ir
}

fn emit(files: &[(&str, &str)], entry: &str, with_tests: bool) -> Vec<EmittedFile> {
    let ir = lower(files, entry);
    if with_tests {
        emit_package_with_tests(&ir)
    } else {
        emit_package(&ir)
    }
}

fn find<'a>(files: &'a [EmittedFile], path: &str) -> &'a str {
    files
        .iter()
        .find(|file| file.path == Path::new(path))
        .unwrap_or_else(|| panic!("missing emitted file `{path}`"))
        .contents
        .as_str()
}

const USER: &str = r#"
user :: package {

Role :: enum {
  Admin
  Member(I64)
  Guest
}

User :: struct {
  name: Utf8
  age: I64
  role: Role
}

greet :: (u: User) -> Utf8 {
  `Hi ${u.name}`
}

older :: (u: User) -> Result<I64, NumError> {
  u.age + 1
}

label :: (u: User) -> Utf8 {
  match u.role {
    Role.Admin => "admin"
    Role.Member(level) => `member-${level}`
    Role.Guest => "guest"
  }
}

anonymous :: () -> User {
  User(name: "?", age: 0, role: Role.Admin)
}

  expose { Role, User, anonymous, greet, label, older }
}
"#;

#[test]
fn emits_a_go_package() {
    let files = emit(&[("user.lt", USER)], "user.lt", false);
    assert!(files.iter().any(|f| f.path == Path::new("go.mod")));
    assert!(files.iter().any(|f| f.path == Path::new("lt/core.go")));

    let module = find(&files, "gen/user/user.go");
    assert!(module.contains("package user"), "{module}");
    assert!(module.contains("type Lt_UserUser struct {"), "{module}");
    assert!(module.contains("\tName lt.Utf8"), "{module}");
    assert!(module.contains("\tRole lt.Variant"), "{module}");
    assert!(
        module
            .contains("func NewLt_UserUser(name lt.Utf8, age int64, role lt.Variant) Lt_UserUser"),
        "{module}"
    );
    assert!(
        module.contains("func Lt_UserGreet(u Lt_UserUser) lt.Utf8"),
        "{module}"
    );
    assert!(module.contains("\"Hi \" + fmt.Sprint(u.Name)"), "{module}");
    assert!(
        module.contains("func Lt_UserAnonymous() Lt_UserUser"),
        "{module}"
    );
    assert!(
        module.contains("func (self Lt_UserUser) LtEq(other any) bool"),
        "{module}"
    );
    assert!(
        module.contains("var Lt_UserRoleAdmin = lt.Variant{Tag: \"Admin\""),
        "{module}"
    );
    assert!(
        module.contains("func Lt_UserRoleMember(value0 int64) lt.Variant"),
        "{module}"
    );
    assert!(
        module.contains("if matchValue.Tag == \"Admin\" {")
            && module.contains("} else if matchValue.Tag == \"Member\" {")
            && module.contains("} else {"),
        "{module}"
    );
    assert!(!module.contains("matched"), "{module}");
}

#[test]
fn imports_between_modules_use_go_import_paths() {
    let files = emit(
        &[("user.lt", USER), ("validator.lt", VALIDATOR)],
        "validator.lt",
        false,
    );
    let validator = find(&files, "gen/validator/validator.go");
    assert!(
        validator.contains("m1 \"linguatungga/gen/user\""),
        "{validator}"
    );
    assert!(
        validator.contains("func Lt_ValidatorCheck(u m1.Lt_UserUser) lt.Variant"),
        "{validator}"
    );
}

const VALIDATOR: &str = r#"
validator :: package {
  user { User } :: use
  list { List } :: use "std"

check :: (u: User) -> Result<User, Utf8> {
  if u.age < 0 {
    return Err("age must be >= 0")
  }
  Ok(u)
}

describe :: (u: User) -> Utf8 {
  match check(u) {
    Ok(valid) => valid.greet()
    Err(message) => `invalid: ${message}`
  }
}

all :: (users: List<User>) -> List<Result<User, Utf8>> {
  users.map((u) => check(u))
}

  expose { all, check, describe }
}
"#;

#[test]
fn option_and_result_use_variants() {
    let src = r#"
main :: package {
  utf8 { parse_int } :: use "std"

go :: (value: Option<I64>) -> Option<I64> {
  inner :: value?
  Some(inner)
}

parse :: (text: Utf8) -> Result<I64, Utf8> {
  match text.parse_int() {
    Some(value) => Ok(value)
    None => Err("bad number")
  }
}

run :: () -> Result<I64, Utf8> {
  number :: parse("42")?
  Ok(number)
}

}
"#;
    let files = emit(&[("main.lt", src)], "main.lt", false);
    let main = find(&files, "gen/main/main.go");
    assert!(main.contains("if tryValue.Tag == \"none\" {"), "{main}");
    assert!(main.contains(".Tag == \"err\" {"), "{main}");
}

#[test]
fn unguarded_simple_match_emits_an_if_else_chain() {
    let src = r#"
main :: package {

pick :: (value: Option<I64>) -> I64 {
  match value {
    Some(n) => n
    None => 0
  }
}

}
"#;
    let files = emit(&[("main.lt", src)], "main.lt", false);
    let main = find(&files, "gen/main/main.go");
    assert!(main.contains("if matchValue.Tag == \"some\" {"), "{main}");
    assert!(main.contains("} else {"), "{main}");
    assert!(main.contains("n := matchValue.Values[0].(int64)"), "{main}");
    assert!(main.contains("return n"), "{main}");
    assert!(!main.contains("matched"), "{main}");
    assert!(!main.contains("unreachable"), "{main}");
}

#[test]
fn a_guarded_simple_match_keeps_the_matched_flag() {
    let src = r#"
main :: package {

clamp :: (value: Option<I64>) -> I64 {
  match value {
    Some(n) if n > 0 => n
    Some(_) => 0
    None => -1
  }
}

}
"#;
    let files = emit(&[("main.lt", src)], "main.lt", false);
    let main = find(&files, "gen/main/main.go");
    assert!(main.contains("matched := false"), "{main}");
    assert!(main.contains("if !matched"), "{main}");
}

#[test]
fn lambdas_carry_parameter_and_result_types() {
    let src = r#"
main :: package {
  list { List } :: use "std"

total :: (xs: List<I64>) -> I64 {
  xs.fold(0, (acc, x) => x)
}

doubled :: (xs: List<I64>) -> List<I64> {
  xs.map((x) => x)
}

}
"#;
    let files = emit(&[("main.lt", src)], "main.lt", false);
    let main = find(&files, "gen/main/main.go");
    assert!(main.contains("func(acc int64, x int64) int64"), "{main}");
    assert!(main.contains("func(x int64) int64"), "{main}");
    assert!(main.contains("lt.FoldList[int64, int64]("), "{main}");
    assert!(main.contains("lt.MapList[int64, int64]("), "{main}");
}

#[test]
fn tests_become_go_test_functions() {
    let src = r#"
suite :: package {
  expect :: use "std"

add :: (a: I64, b: I64) -> Result<I64, NumError> { a + b }

adds :: test {
  expect.eq(add(1, 2), 3)
}

  expose { add }
}
"#;
    let files = emit(&[("suite.lt", src)], "suite.lt", true);
    let tests = find(&files, "gen/suite/suite_test.go");
    assert!(tests.contains("package suite"), "{tests}");
    assert!(tests.contains("func TestAdds(t *testing.T)"), "{tests}");
    assert!(
        tests.contains("matchValue := Lt_SuiteAdd(int64(1), int64(2))"),
        "{tests}"
    );
    assert!(
        tests.contains("lt.ExpectEqual(okValue, int64(3))"),
        "{tests}"
    );

    let library = emit(&[("suite.lt", src)], "suite.lt", false);
    assert!(!library.iter().any(|f| f.path.ends_with("suite_test.go")));
}

#[test]
fn emission_is_deterministic() {
    let first = emit(&[("user.lt", USER)], "user.lt", true);
    let second = emit(&[("user.lt", USER)], "user.lt", true);
    assert_eq!(
        first
            .iter()
            .map(|f| (f.path.clone(), f.contents.clone()))
            .collect::<Vec<_>>(),
        second
            .iter()
            .map(|f| (f.path.clone(), f.contents.clone()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn to_string_uses_the_display_runtime() {
    let src = r#"
a :: package {
  display { to_string } :: use "std"

f :: (x: I64) -> Utf8 {
  x.to_string()
}

}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    // A value with `fmt.Stringer` prints through it; the runtime `Disp` is
    // still what the native `String` methods call.
    assert!(module.contains("return lt.Utf8(fmt.Sprint(x))"), "{module}");
}

const GENERIC_ENUM: &str = r#"
a :: package {

MaybeBox<T> :: enum {
  Empty
  Value(T)
}

make :: () -> MaybeBox<I64> {
  MaybeBox.Value(7)
}

unwrap :: (value: MaybeBox<I64>) -> I64 {
  match value {
    MaybeBox.Empty => 0
    MaybeBox.Value(n) => n
  }
}

  expose { MaybeBox }
}
"#;

#[test]
fn generic_enum_constructors_declare_type_parameters() {
    let files = emit(&[("a.lt", GENERIC_ENUM)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(
        module.contains("func Lt_AMaybeBoxValue[T any](value0 T) lt.Variant"),
        "{module}"
    );
    assert!(
        module.contains("Lt_AMaybeBoxValue[int64](int64(7))"),
        "{module}"
    );
    assert!(
        module.contains("var Lt_AMaybeBoxEmpty = lt.Variant{Tag: \"Empty\""),
        "{module}"
    );
}

#[test]
fn a_named_catch_all_arm_does_not_assert_the_scrutinee_type() {
    // The catch-all body reads `other` itself (not a payload), which keeps the
    // assertion check meaningful now that compact arms skip unused bindings.
    let body = r#"
a :: package {

Color :: enum {
  Red
  Green
}

pick :: (c: Color) -> Color {
  match c {
    Red => c
    other => other
  }
}

  expose { Color, pick }
}
"#;
    let files = emit(&[("a.lt", body)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(
        !module.contains(".(lt.Variant)"),
        "a catch-all arm must not assert a non-interface value: {module}"
    );
    assert!(module.contains("other := matchValue"), "{module}");
}

#[test]
fn a_named_catch_all_arm_over_a_struct_binds_the_value_directly() {
    let body = r#"
a :: package {

Point :: struct {
  x: I64
}

pick :: (p: Point) -> I64 {
  match p {
    Point { x } => x
    other => 0
  }
}

  expose { Point, pick }
}
"#;
    let files = emit(&[("a.lt", body)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(module.contains("other := matchValue"), "{module}");
    assert!(
        !module.contains("matchValue.(Point)"),
        "a struct scrutinee is already typed: {module}"
    );
}

#[test]
fn an_inferred_lambda_takes_the_concrete_parameter_type() {
    let body = r#"
a :: package {

apply<T> :: (f: (T) -> T, x: T) -> T {
  f(x)
}

main :: () -> I64 {
  apply((v) => v, 1)
}

  expose { apply, main }
}
"#;
    let files = emit(&[("a.lt", body)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(
        module.contains("func(v int64) int64"),
        "the lambda must be monomorphised: {module}"
    );
}

#[test]
fn a_struct_payload_is_cast_before_its_fields_are_read() {
    let body = r#"
a :: package {

Point :: struct {
  x: I64
  y: I64
}

Maybe :: enum {
  At(Point)
  Nowhere
}

f :: (m: Maybe) -> I64 {
  match m {
    At(Point { x }) => x
    Nowhere => 0
  }
}

  expose { Maybe, Point, f }
}
"#;
    let files = emit(&[("a.lt", body)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(
        module.contains(".(Lt_APoint).X"),
        "a struct payload needs the cast before the field: {module}"
    );
}

#[test]
fn a_named_function_used_as_a_value_keeps_its_exported_name() {
    let body = r#"
a :: package {

apply<T> :: (f: (T) -> T, x: T) -> T {
  f(x)
}

inc :: (v: I64) -> I64 {
  v
}

main :: () -> I64 {
  apply(inc, 1)
}

  expose { apply, inc, main }
}
"#;
    let files = emit(&[("a.lt", body)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(
        module.contains("Lt_AApply[int64](Lt_AInc, int64(1))"),
        "{module}"
    );
}

#[test]
fn a_local_ordering_is_not_the_prelude_ordering() {
    let body = r#"
a :: package {
  ord :: use "std"

Ordering :: enum {
  Low
  High
}

rank :: (o: Ordering) -> I64 {
  match o {
    Ordering.Low => 0
    Ordering.High => 1
  }
}

compare :: (a: I64, b: I64) -> I64 {
  match ord.cmp(a, b) {
    ord.Ordering.Less => -1
    ord.Ordering.Equal => 0
    ord.Ordering.Greater => 1
  }
}

  expose { Ordering, compare, rank }
}
"#;
    let files = emit(&[("a.lt", body)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(
        module.contains("var Lt_AOrderingLow = lt.Variant{Tag: \"Low\""),
        "{module}"
    );
    assert!(
        module.contains("var Lt_AOrderingHigh = lt.Variant{Tag: \"High\""),
        "{module}"
    );
    assert!(module.contains("matchValue.Tag == \"Low\""), "{module}");
    assert!(module.contains("m2.Lt_ValueOrderingLess"), "{module}");
}

#[test]
fn a_package_binding_of_function_type_is_called_through_its_module() {
    let lib = r#"
s12lib :: package {

inc :: (v: I64) -> I64 {
  v
}

BUMP: (I64) -> I64 :: inc

  expose { BUMP, inc }
}
"#;
    let app = r#"
app :: package {
  s12lib :: use

run :: () -> I64 {
  s12lib.BUMP(1)
}

  expose { run }
}
"#;
    let files = emit(&[("s12lib.lt", lib), ("app.lt", app)], "app.lt", false);
    let module = find(&files, "gen/app/app.go");
    assert!(module.contains("m1.Bump(int64(1))"), "{module}");
    let library = find(&files, "gen/s12lib/s12lib.go");
    assert!(
        library.contains("var Bump func(int64) int64 = Lt_S12libInc"),
        "{library}"
    );
}

#[test]
#[should_panic(expected = "not exhaustive")]
fn a_guarded_irrefutable_arm_keeps_the_match_fallback() {
    let src = r#"
a :: package {

P :: struct {
  x: I64
}

f :: (p: P) -> I64 {
  match p {
    P { x } if x > 0 => x
  }
  100
}

}
"#;
    let _ = emit(&[("a.lt", src)], "a.lt", false);
}

#[test]
fn a_shadowed_binding_is_tracked_per_scope() {
    let outer_unused = r#"
a :: package {

f :: (c: Bool) -> I64 {
  x: I64 :: 1
  if c {
    x: I64 :: 2
    y: I64 :: x
    y
  } else {
    0
  }
  0
}

  expose { f }
}
"#;
    let files = emit(&[("a.lt", outer_unused)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(
        module.contains("\tx := int64(1)\n\t_ = x\n"),
        "the unused outer binding needs the blank assignment: {module}"
    );
    assert!(
        module.contains("x := int64(2)\n\t\ty := x"),
        "the used inner shadow must not get a blank assignment: {module}"
    );

    let inner_unused = r#"
a :: package {

f :: (c: Bool) -> I64 {
  x: I64 :: 1
  if c {
    x: I64 :: 2
    y: I64 :: 1
    y
  } else {
    0
  }
  x
}

  expose { f }
}
"#;
    let files = emit(&[("a.lt", inner_unused)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(
        module.contains("x := int64(2)\n\t\t_ = x\n"),
        "the unused inner shadow needs the blank assignment: {module}"
    );
    assert!(module.contains("\treturn x\n"), "{module}");
}

#[test]
fn locals_do_not_shadow_the_runtime_or_a_type() {
    let runtime = r#"
a :: package {

f :: () -> Option<I64> {
  lt :: 3
  Some(1)
}

  expose { f }
}
"#;
    let files = emit(&[("a.lt", runtime)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(module.contains("lt_ := int64(3)"), "{module}");
    assert!(module.contains("lt.Some(int64(1))"), "{module}");

    let type_name = r#"
a :: package {
  array { len } :: use "std"

Price :: struct {
  value: I64
}

f :: () -> U64 {
  _price :: Price(value: 1)
  xs: Price[1] :: [_price]
  xs.len()
}

  expose { f }
}
"#;
    let files = emit(&[("a.lt", type_name)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(module.contains("Price_ := NewPrice(int64(1))"), "{module}");
    assert!(module.contains("[1]Price{Price_}"), "{module}");
}

#[test]
fn a_user_init_is_not_go_special_init() {
    let src = r#"
a :: package {

init :: (x: I64) -> I64 {
  x
}

run :: () -> I64 {
  init(1)
}

  expose { run }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(module.contains("func init_(x int64) int64"), "{module}");
    assert!(module.contains("init_(int64(1))"), "{module}");
}

#[test]
fn a_field_named_after_a_generated_method_is_renamed() {
    let src = r#"
a :: package {

S :: struct {
  lt_eq: I64
}

f :: () -> I64 {
  1
}

  expose { f }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(module.contains("LtEq_ int64"), "{module}");
    assert!(
        module.contains("func (self S) LtEq(other any) bool"),
        "{module}"
    );
}

#[test]
fn public_struct_names_use_the_exported_spelling() {
    let src = r#"
a :: package {

Foo_Bar :: api struct {
  x: I64
}

make :: api () -> Foo_Bar {
  Foo_Bar(x: 1)
}

}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(module.contains("type FooBar struct"), "{module}");
    assert!(
        module.contains("func NewFooBar(x int64) FooBar"),
        "{module}"
    );
    assert!(!module.contains("FooBarImpl"), "{module}");
    assert!(!module.contains("LtToFooBar"), "{module}");
    assert!(!module.contains("type Foo_Bar struct"), "{module}");
    assert!(!module.contains("NewFoo_Bar("), "{module}");
}

#[test]
fn a_package_named_main_is_a_library() {
    let src = r#"
main :: package {

f :: () -> I64 {
  1
}

  expose { f }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/main/main.go");
    assert!(module.contains("package main_"), "{module}");
}

#[test]
fn usage_names_private_helpers_through_a_bridge() {
    let src = r#"
a :: package {
  expect :: use "std"

helper :: (x: I64) -> I64 {
  x
}

run :: () -> I64 {
  1
}

call_helper :: test {
  expect.eq(helper(1), 1)
}

  expose { run }
}
"#;
    let ir = lower(&[("a.lt", src)], "a.lt");
    let files = emit_usage(&ir);
    let usage = files
        .iter()
        .find(|file| file.path == Path::new("usage/a/main.go"))
        .expect("usage program");
    assert!(
        usage.contents.contains("a.LtUsageHelper(int64(1))"),
        "{}",
        usage.contents
    );
    let bridge = files
        .iter()
        .find(|file| file.path == Path::new("gen/a/a_usage_bridge.go"))
        .expect("usage bridge");
    assert!(
        bridge.contents.contains("var LtUsageHelper = helper"),
        "{}",
        bridge.contents
    );
}

#[test]
fn usage_does_not_import_a_module_it_never_mentions() {
    let src = r#"
a :: package {
  expect :: use "std"

constant :: test {
  expect.eq(1, 1)
}

}
"#;
    let ir = lower(&[("a.lt", src)], "a.lt");
    let files = emit_usage(&ir);
    assert_eq!(files.len(), 1);
    let usage = &files[0];
    assert_eq!(usage.path, Path::new("usage/a/main.go"));
    assert!(
        !usage.contents.contains(". \"linguatungga/gen/a\""),
        "{}",
        usage.contents
    );
}

#[test]
fn usage_calls_api_declarations_by_their_public_name() {
    let src = r#"
a :: package {
  expect :: use "std"

Price :: api struct {
  amount: I64
  currency: Utf8
}

Mode :: api enum {
  Exact
  Up(I64)
}

bump :: api (p: Price, step: I64) -> Price {
  Price(amount: p.amount, currency: p.currency)
}

rank :: api (r: Mode) -> I64 {
  match r {
    Mode.Exact => 0
    Mode.Up(n) => n
  }
}

bumps_and_ranks :: test {
  p :: Price(amount: 1, currency: "IDR")
  expect.eq(bump(p, 2).amount, 1)
  expect.eq(rank(Mode.Up(2)), 2)
  expect.eq(rank(Mode.Exact), 0)
}

  expose { bump, rank }
}
"#;
    let ir = lower(&[("a.lt", src)], "a.lt");
    let files = emit_usage(&ir);
    let usage = files
        .iter()
        .find(|file| file.path == Path::new("usage/a/main.go"))
        .expect("usage program");
    for expected in [
        "a.NewPrice(int64(1), lt.Utf8(\"IDR\"))",
        "a.Bump(p, int64(2)).Amount",
        "a.Rank(a.ModeUp(int64(2)))",
        "a.Rank(a.ModeExact)",
    ] {
        assert!(
            usage.contents.contains(expected),
            "missing {expected:?}\n{}",
            usage.contents
        );
    }
    assert!(!usage.contents.contains("Impl"), "{}", usage.contents);
}

#[test]
fn usage_writes_api_option_values_in_the_plain_shape() {
    let src = r#"
a :: package {
  expect :: use "std"

present :: api (value: Option<I64>) -> Bool {
  match value {
    None => false
    Some(_) => true
  }
}

keeps_none :: test {
  expect.eq(present(None), false)
}

keeps_some :: test {
  expect.eq(present(Some(1)), true)
}

some :: api () -> Option<I64> {
  Some(1)
}

matches_a_returned_option :: test {
  match some() {
    None => expect.true(false)
    Some(_) => expect.true(true)
  }
}

  expose { present, some }
}
"#;
    let ir = lower(&[("a.lt", src)], "a.lt");
    let files = emit_usage(&ir);
    let usage = files
        .iter()
        .find(|file| file.path == Path::new("usage/a/main.go"))
        .expect("usage program");
    assert!(
        usage.contents.contains("a.Present(lt.None())"),
        "{}",
        usage.contents
    );
    assert!(
        usage.contents.contains("a.Present(lt.Some(int64(1)))"),
        "{}",
        usage.contents
    );
    assert!(
        usage.contents.contains("matchValue.Tag == \"none\""),
        "{}",
        usage.contents
    );
    assert!(!usage.contents.contains("Impl"), "{}", usage.contents);
}

#[test]
fn upper_snake_bindings_map_to_pascal_and_camel_case() {
    let lib = r#"
money :: package {
  MAX_AMOUNT: I64 :: 1_000_000
  LIMIT: I64 :: 42

  read :: () -> I64 {
    if MAX_AMOUNT == LIMIT { MAX_AMOUNT } else { LIMIT }
  }

  expose { MAX_AMOUNT, read }
}
"#;
    let app = r#"
app :: package {
  money :: use

  total :: () -> I64 {
    money.MAX_AMOUNT
  }

  expose { total }
}
"#;
    let files = emit(&[("money.lt", lib), ("app.lt", app)], "app.lt", false);
    let money = find(&files, "gen/money/money.go");
    assert!(
        money.contains("var MaxAmount int64 = int64(1000000)"),
        "{money}"
    );
    assert!(money.contains("var limit int64 = int64(42)"), "{money}");
    assert!(!money.contains("MAXAMOUNT"), "{money}");
    assert!(money.contains("if MaxAmount == limit {"), "{money}");
    let app = find(&files, "gen/app/app.go");
    assert!(app.contains("return m1.MaxAmount"), "{app}");
}

#[test]
fn freed_keywords_remain_valid_go_identifiers() {
    let src = r#"
keywords :: package {
  S :: struct {
    let: I64
    class: I64
    static: I64
    self: I64
  }

  fn :: (mut: I64) -> I64 { mut }

  run :: (class: I64, self: I64) -> I64 {
    let :: if class == self { class } else { self }
    if S(let: let, class: class, static: let, self: self).let == fn(1) {
      S(let: let, class: class, static: let, self: self).let
    } else {
      fn(1)
    }
  }

  expose { run }
}
"#;
    let files = emit(&[("keywords.lt", src)], "keywords.lt", false);
    let module = find(&files, "gen/keywords/keywords.go");
    assert!(
        module.contains("func Lt_KeywordsRun(class int64, self_ int64) int64"),
        "{module}"
    );
    assert!(module.contains("if class == self_ {"), "{module}");
    assert!(module.contains("NewS(let, class, let, self_)"), "{module}");
    assert!(module.contains("func fn(mut int64) int64"), "{module}");
    assert!(module.contains("Let:"), "{module}");
    assert!(module.contains("Self:"), "{module}");
}

#[test]
fn locals_and_parameters_escape_package_binding_targets() {
    let src = r#"
money :: package {
  list { List } :: use "std"
  MAX_AMOUNT: I64 :: 1_000_000

  compute :: (max_amount: I64) -> I64 {
    before :: if MAX_AMOUNT == max_amount { MAX_AMOUNT } else { max_amount }
    max_amount: I64 :: 42
    after :: if MAX_AMOUNT == max_amount { MAX_AMOUNT } else { max_amount }
    if before == after { before } else { after }
  }

  lambdas :: (xs: List<I64>) -> I64 {
    xs.fold(0, (acc, max_amount) => if acc == max_amount { acc } else { max_amount })
  }

  loops :: (xs: List<I64>) -> I64 {
    total: I64 := 0
    for max_amount in xs {
      total = if max_amount == MAX_AMOUNT { max_amount } else { total }
    }
    total
  }

  matches :: (value: Option<I64>) -> I64 {
    match value {
      Some(max_amount) => if max_amount == MAX_AMOUNT { max_amount } else { 0 }
      None => 0
    }
  }

  expose { compute, lambdas, loops, matches }
}
"#;
    let files = emit(&[("money.lt", src)], "money.lt", false);
    let module = find(&files, "gen/money/money.go");
    assert!(
        module.contains("var maxAmount int64 = int64(1000000)"),
        "{module}"
    );
    assert!(
        module.contains("func Lt_MoneyCompute(maxAmount_ int64) int64"),
        "{module}"
    );
    assert!(module.contains("if maxAmount == maxAmount_ {"), "{module}");
    assert!(module.contains("before := ifValue"), "{module}");
    assert!(module.contains("maxAmount__2 := int64(42)"), "{module}");
    assert!(
        module.contains("if maxAmount == maxAmount__2 {"),
        "{module}"
    );
    assert!(module.contains("after := ifValue_2"), "{module}");
    assert!(
        module.contains("func(acc int64, maxAmount_ int64) int64"),
        "{module}"
    );
    assert!(module.contains("for _, maxAmount_ := range xs"), "{module}");
    assert!(module.contains("maxAmount_ := matchValue"), "{module}");
}

#[test]
fn self_and_reserved_word_binding_targets_are_escaped() {
    let src = r#"
self_pkg :: package {
  list { List } :: use "std"
  SELF: I64 :: 5
  TYPE: I64 :: 6

  from_param :: (self: I64, type: I64) -> I64 {
    if SELF == TYPE {
      if self == type { self } else { type }
    } else {
      SELF
    }
  }

  from_local :: () -> I64 {
    self: I64 :: 7
    type: I64 :: 8
    if SELF == TYPE {
      if self == type { self } else { type }
    } else {
      SELF
    }
  }

  lambdas :: (xs: List<I64>) -> I64 {
    xs.fold(0, (acc, self) => if acc == SELF { self } else { SELF })
  }

  matches :: (value: Option<I64>) -> I64 {
    match value {
      Some(self) => if self == SELF { self } else { SELF }
      None => 0
    }
  }

  expose { from_local, from_param, lambdas, matches }
}
"#;
    let files = emit(&[("self_pkg.lt", src)], "self_pkg.lt", false);
    let module = find(&files, "gen/self_pkg/self_pkg.go");
    assert!(module.contains("var self_ int64 = int64(5)"), "{module}");
    assert!(module.contains("var type_ int64 = int64(6)"), "{module}");
    assert!(
        module.contains("func Lt_SelfPkgFromParam(self__ int64, type__ int64) int64"),
        "{module}"
    );
    assert!(
        module.contains("if self_ == type_ {")
            && module.contains("if self__ == type__ {")
            && module.contains("return type__"),
        "{module}"
    );
    assert!(
        module.contains("func Lt_SelfPkgFromLocal() int64"),
        "{module}"
    );
    assert!(module.contains("self__ := int64(7)"), "{module}");
    assert!(module.contains("type__ := int64(8)"), "{module}");
    assert!(
        module.contains("func(acc int64, self__ int64) int64"),
        "{module}"
    );
    assert!(module.contains("self__ := matchValue"), "{module}");
}

#[test]
fn package_binding_targets_are_reserved_in_emitted_tests() {
    let src = r#"
suite :: package {
  expect :: use "std"
  MAX_AMOUNT: I64 :: 1_000_000
  SELF: I64 :: 1

  combine :: (max_amount: I64, self: I64) -> I64 {
    if MAX_AMOUNT == SELF {
      if max_amount == self { max_amount } else { self }
    } else {
      MAX_AMOUNT
    }
  }

  uses_bindings :: test {
    max_amount: I64 :: 5
    self: I64 :: 7
    expect.eq(
      combine(max_amount, self),
      if MAX_AMOUNT == SELF {
        if max_amount == self { max_amount } else { self }
      } else {
        MAX_AMOUNT
      },
    )
  }

  expose { combine }
}
"#;
    let files = emit(&[("suite.lt", src)], "suite.lt", true);
    let module = find(&files, "gen/suite/suite.go");
    assert!(
        module.contains("func Lt_SuiteCombine(maxAmount_ int64, self__ int64) int64"),
        "{module}"
    );
    let tests = find(&files, "gen/suite/suite_test.go");
    assert!(
        tests.contains("func TestUsesBindings(t *testing.T)"),
        "{tests}"
    );
    assert!(tests.contains("maxAmount_ := int64(5)"), "{tests}");
    assert!(tests.contains("self__ := int64(7)"), "{tests}");
    assert!(
        tests.contains("Lt_SuiteCombine(maxAmount_, self__)"),
        "{tests}"
    );
    assert!(
        tests.contains("if maxAmount == self_ {") && tests.contains("if maxAmount_ == self__ {"),
        "{tests}"
    );
}

#[test]
fn emitted_binding_collision_package_compiles_and_tests_with_go() {
    let src = r#"
suite :: package {
  expect :: use "std"
  MAX_AMOUNT: I64 :: 1_000_000
  SELF: I64 :: 1

  combine :: (max_amount: I64, self: I64) -> I64 {
    before :: if MAX_AMOUNT == self { MAX_AMOUNT } else { self }
    max_amount: I64 :: 42
    self: I64 :: 7
    if before == self { SELF } else { max_amount }
  }

  uses_bindings :: test {
    max_amount: I64 :: 5
    self: I64 :: 8
    expect.eq(combine(max_amount, self), 42)
  }

  expose { combine }
}
"#;
    let files = emit(&[("suite.lt", src)], "suite.lt", true);
    let unique = format!(
        "lt-emit-go-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let root = std::env::temp_dir().join(unique);
    std::fs::create_dir_all(&root).unwrap();
    for file in &files {
        let path = root.join(&file.path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, &file.contents).unwrap();
    }
    if std::process::Command::new("go")
        .arg("version")
        .output()
        .is_err()
    {
        let _ = std::fs::remove_dir_all(&root);
        return;
    }
    let output = std::process::Command::new("go")
        .current_dir(&root)
        .args(["test", "./gen/suite"])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        output.status.success(),
        "go test failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn utf16_and_utf32_comparisons_use_the_runtime_helpers() {
    let src = r#"
a :: package {

same16 :: (a: Utf16, b: Utf16) -> Bool {
  a == b
}

less32 :: (a: Utf32, b: Utf32) -> Bool {
  a < b
}

  expose { less32, same16 }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(module.contains("return lt.Eq(a, b)"), "{module}");
    assert!(module.contains("return (lt.Cmp(a, b) < 0)"), "{module}");
    assert!(!module.contains("return (a == b)"), "{module}");
    assert!(!module.contains("return (a < b)"), "{module}");
}

#[test]
fn a_field_named_string_does_not_collide_with_the_generated_method() {
    let src = r#"
a :: package {

S :: struct {
  string: Utf8
}

f :: (s: S) -> Utf8 {
  s.string
}

  expose { f }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(module.contains("String_ lt.Utf8"), "{module}");
    assert!(!module.contains("String lt.Utf8"), "{module}");
    assert!(module.contains("func (self S) String() string"), "{module}");
}

#[test]
fn generated_import_names_are_escaped_against_user_bindings() {
    let src = r#"
a :: package {
  FMT: I64 :: 1
  M1: I64 :: 2

f :: (fmt: I64, m1: I64) -> Utf8 {
  `x${fmt}${m1}`
}

  expose { f }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(module.contains("var fmt_ int64 = int64(1)"), "{module}");
    assert!(module.contains("var m1_ int64 = int64(2)"), "{module}");
    assert!(
        module.contains("func Lt_AF(fmt__ int64, m1__ int64) lt.Utf8"),
        "{module}"
    );
}

#[test]
fn json_number_only_programs_select_the_option_runtime() {
    let src = r#"
a :: package {
  json { JsonNumber } :: use "std"

echo_num :: api (n: JsonNumber) -> JsonNumber { n }

  expose { echo_num }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    assert!(files
        .iter()
        .any(|file| file.path == Path::new("lt/json_number.go")));
    assert!(files
        .iter()
        .any(|file| file.path == Path::new("lt/option.go")));
}

#[test]
fn callback_signatures_contribute_runtime_domains() {
    let src = r#"
a :: package {
  dict { Dict } :: use "std"

apply :: api (f: (Decimal<2>) -> Dict<I128>) -> I64 {
  1
}

  expose { apply }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    for path in [
        "lt/decimal.go",
        "lt/decimal_fixed.go",
        "lt/dict.go",
        "lt/fixed.go",
        "lt/list.go",
        "lt/option.go",
    ] {
        assert!(
            files.iter().any(|file| file.path == Path::new(path)),
            "missing {path}"
        );
    }
}

#[test]
fn list_u8_display_is_distinct_from_bytes() {
    let src = r#"
a :: package {
  list { List }, display :: use "std"

S :: struct {
  raw: Bytes
  items: List<U8>
}

show :: (xs: List<U8>) -> Utf8 {
  display.to_string(xs)
}

show_nested :: (xs: List<List<U8>>) -> Utf8 {
  display.to_string(xs)
}

show_option :: (xs: Option<List<U8>>) -> Utf8 {
  display.to_string(xs)
}

show_struct :: (s: S) -> Utf8 {
  display.to_string(s)
}

E :: enum {
  Has(List<U8>)
  Empty
}

show_enum :: (e: E) -> Utf8 {
  display.to_string(e)
}

  expose { E, S, show, show_enum, show_nested, show_option, show_struct }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(module.contains("lt.DispDesc(xs, \"lp\")"), "{module}");
    assert!(module.contains("lt.DispDesc(xs, \"llp\")"), "{module}");
    assert!(module.contains("lt.DispDesc(xs, \"olp\")"), "{module}");
    assert!(
        module.contains("lt.DispDesc(self.Items, \"lp\")"),
        "{module}"
    );
    assert!(module.contains("lt.Disp(self.Raw)"), "{module}");
    assert!(
        module.contains("lt.DispDesc(e, \"e2:3:Has1:lp5:Empty0:\")"),
        "{module}"
    );
}

#[test]
fn recursive_enum_display_descriptor_uses_backreference() {
    let src = r#"
a :: package {
  list { List }, display :: use "std"

E :: enum {
  Raw(List<U8>)
  Next(E)
}

show :: (e: E) -> Utf8 {
  display.to_string(e)
}

  expose { E, show }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(
        module.contains("lt.DispDesc(e, \"e2:3:Raw1:lp4:Next1:#0:\")"),
        "{module}"
    );
}

#[test]
fn recursive_generic_enum_display_descriptor_tracks_args() {
    let src = r#"
a :: package {
  list { List }, display :: use "std"

K<T> :: enum {
  Marker(List<U8>)
  Raw(T)
  Next(K<List<T>>)
}

show :: (k: K<U8>) -> Utf8 {
  display.to_string(k)
}

  expose { K, show }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(
        module.contains(
            "lt.DispDesc(k, \"e3:6:Marker1:lp3:Raw1:p4:Next1:e3:6:Marker1:lp3:Raw1:lp4:Next1:p\")"
        ),
        "{module}"
    );
}

#[test]
fn utf16_and_utf32_boundary_parameters_are_copied() {
    let src = r#"
a :: package {

consume :: api (u: Utf16, p: Utf32) -> I64 {
  1
}

  expose { consume }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(module.contains("u = lt.Copy(u)"), "{module}");
    assert!(module.contains("p = lt.Copy(p)"), "{module}");
}

#[test]
fn generic_struct_display_descriptor_preserves_instantiated_fields() {
    let src = r#"
a :: package {
  list { List }, display :: use "std"

Box<T> :: struct { value: T }

show_box :: (b: Box<List<U8>>) -> Utf8 {
  display.to_string(b)
}

  expose { Box, show_box }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(
        module.contains("lt.DispDesc(b, \"t3:Box1:5:valuelp\")"),
        "{module}"
    );
}

#[test]
fn cross_package_struct_display_override_uses_the_declaring_module() {
    let files = emit(
        &[
            (
                "lib.lt",
                r#"
lib :: package {
  list { List } :: use "std"

Price :: struct { items: List<U8> }

to_string :: (p: Price) -> Utf8 { "price" }

  expose { Price }
}
"#,
            ),
            (
                "main.lt",
                r#"
main :: package {
  lib { Price } :: use
  display :: use "std"

  show :: (p: Price) -> Utf8 { display.to_string(p) }

  expose { show }
}
"#,
            ),
        ],
        "main.lt",
        false,
    );
    let module = find(&files, "gen/main/main.go");
    assert!(module.contains("\"p\""), "{module}");
    assert!(!module.contains("t5:Price"), "{module}");
}

#[test]
fn generated_temps_avoid_source_names() {
    let src = r#"
temps :: package {
  f :: (o: Option<I64>) -> I64 {
    match_value: I64 :: 9
    y :: match o {
      Some(n) => n
      None => 0
    }
    if y == 0 { match_value } else { match_value }
  }

  expose { f }
}
"#;
    let files = emit(&[("temps.lt", src)], "temps.lt", false);
    let module = find(&files, "gen/temps/temps.go");
    assert!(module.contains("matchValue := int64(9)"), "{module}");
    assert!(module.contains("matchValue_3 := o"), "{module}");
}

#[test]
fn generated_temps_do_not_shadow_module_functions() {
    let source = r#"
api_names :: package {
  match_value :: (v: I64) -> I64 { v }

  pick :: (o: Option<I64>) -> I64 {
    match o {
      Some(n) => match_value(n)
      None => 0
    }
  }

  expose { pick }
}
"#;
    let files = emit(&[("api_names.lt", source)], "api_names.lt", false);
    let module = find(&files, "gen/api_names/api_names.go");
    assert!(
        module.contains("func matchValue(v int64) int64"),
        "{module}"
    );
    assert!(module.contains("matchValue_2 := o"), "{module}");
    assert!(module.contains("matchValue(n)"), "{module}");
}

#[test]
fn a_direct_match_arm_is_block_scoped_for_shadowing() {
    let src = r#"
shadow_match :: package {
  shadow :: (c: Option<I64>) -> Option<I64> {
    other: Option<I64> := Some(1)
    match c {
      other => other
    }
  }

  expose { shadow }
}
"#;
    let files = emit(&[("shadow_match.lt", src)], "shadow_match.lt", false);
    let module = find(&files, "gen/shadow_match/shadow_match.go");
    assert!(module.contains("other := lt.Some("), "{module}");
    assert!(module.contains("matchValue := c"), "{module}");
    assert!(
        module.contains("{\n\t\tother := matchValue\n\t\treturn other\n\t}"),
        "{module}"
    );
}

#[test]
fn nested_patterns_keep_the_matched_flag() {
    let src = r#"
nested :: package {
  unwrap :: (x: Option<Option<I64>>) -> I64 {
    match x {
      Some(Some(n)) => n
      Some(None) => 1
      None => -1
    }
  }

  expose { unwrap }
}
"#;
    let files = emit(&[("nested.lt", src)], "nested.lt", false);
    let module = find(&files, "gen/nested/nested.go");
    assert!(module.contains("matched := false"), "{module}");
    assert!(module.contains("if !matched"), "{module}");
}

#[test]
fn an_irrefutable_arm_drops_later_arms() {
    let src = r#"
catch_all :: package {
  Color :: enum {
    Red
    Green
    Blue
  }

  pick :: (c: Color) -> I64 {
    match c {
      Color.Red => 1
      other => 2
      Color.Blue => 3
    }
  }

  expose { Color, pick }
}
"#;
    let files = emit(&[("catch_all.lt", src)], "catch_all.lt", false);
    let module = find(&files, "gen/catch_all/catch_all.go");
    assert_eq!(module.matches("matchValue.Tag ==").count(), 1, "{module}");
    assert!(!module.contains("else if"), "{module}");
    assert!(!module.contains("return int64(3)"), "{module}");
}

#[test]
fn an_unused_match_binding_is_not_declared() {
    // A compact arm only declares the payload bindings its body reads, so a
    // catch-all arm that ignores the value emits no dead local.
    let src = r#"
unused_binding :: package {
  Color :: enum {
    Red
    Green
  }

  pick :: (c: Color) -> I64 {
    match c {
      Color.Red => 1
      other => 2
    }
  }

  expose { Color, pick }
}
"#;
    let files = emit(&[("unused_binding.lt", src)], "unused_binding.lt", false);
    let module = find(&files, "gen/unused_binding/unused_binding.go");
    assert!(
        module.contains("if matchValue.Tag == \"Red\" {"),
        "{module}"
    );
    assert!(!module.contains("other := matchValue"), "{module}");
}

#[test]
fn a_compact_arm_renders_payloads_like_the_fallback_path() {
    // Both paths must hand the same value to the display runtime: the compact
    // arm knows the payload type, but the fallback path renders the body first,
    // so registering the type only in the compact path would turn `Bytes(...)`
    // into `List(...)` for a `List<U8>` payload.
    let src = r#"
payload_display :: package {
  list { List } :: use "std"

  Data :: enum {
    Raw(List<U8>)
    Empty
  }

  compact_text :: (d: Data) -> Utf8 {
    match d {
      Data.Raw(bytes) => `raw ${bytes}`
      Data.Empty => "empty"
    }
  }

  fallback_text :: (d: Data) -> Utf8 {
    match d {
      Data.Raw(bytes) if true => `raw ${bytes}`
      Data.Raw(_) => "other"
      Data.Empty => "empty"
    }
  }

  compact_catch_all :: (d: Data) -> Utf8 {
    match d {
      Data.Raw(_) => "raw"
      other => `other ${other}`
    }
  }

  fallback_catch_all :: (d: Data) -> Utf8 {
    match d {
      Data.Raw(_) if true => "raw"
      other => `other ${other}`
    }
  }

  expose { Data, compact_catch_all, compact_text, fallback_catch_all, fallback_text }
}
"#;
    let files = emit(&[("payload_display.lt", src)], "payload_display.lt", false);
    let module = find(&files, "gen/payload_display/payload_display.go");
    assert_eq!(module.matches("lt.Disp(bytes)").count(), 2, "{module}");
    assert!(!module.contains("DispDesc(lt.Copy(bytes)"), "{module}");
    assert!(
        module.contains("func Lt_PayloadDisplayCompactText"),
        "{module}"
    );
    assert!(
        module.contains("func Lt_PayloadDisplayFallbackText"),
        "{module}"
    );
    // A catch-all arm binds the whole enum. The fallback path remembers that
    // type before rendering its body, so the compact arm must match it.
    assert_eq!(module.matches("lt.DispDesc(other,").count(), 2, "{module}");
    assert!(!module.contains("lt.Disp(other)"), "{module}");
    assert!(
        module.contains("func Lt_PayloadDisplayCompactCatchAll"),
        "{module}"
    );
    assert!(
        module.contains("func Lt_PayloadDisplayFallbackCatchAll"),
        "{module}"
    );
}

#[test]
fn internal_reads_are_not_copied_but_api_bindings_stay_isolated() {
    let src = r#"
main :: package {
  list { List }, map { Map } :: use "std"

  SEED: List<I64> :: [1, 2]

  push_one :: (xs: List<I64>, value: I64) -> List<I64> {
    xs.push(value)
  }

  insert_one :: (m: Map<Utf8, I64>, key: Utf8, value: I64) -> Map<Utf8, I64> {
    m.insert(key, value)
  }

  api_seed :: api () -> List<I64> { SEED }

  expose { api_seed, insert_one, push_one }
}
"#;
    let files = emit(&[("main.lt", src)], "main.lt", false);
    let module = find(&files, "gen/main/main.go");
    assert!(module.contains("lt.ListPush(xs, value)"), "{module}");
    assert!(!module.contains("lt.Copy(xs)"), "{module}");
    assert!(module.contains("lt.MapInsert(m, key, value)"), "{module}");
    assert!(!module.contains("lt.Copy(m)"), "{module}");
    let seed_return = module
        .lines()
        .find(|line| line.contains("return") && line.contains("seed"))
        .expect("api_seed return line");
    assert!(seed_return.contains("lt.Copy("), "{module}");
}

const NATIVE_FS: &str = r#"
fs :: native {
  File :: struct {
    fd: I64
  }

  MAX_PATH: I64

  read :: (file: File, path: Utf8) -> Utf8
  close :: (file: File)

  expose { File, MAX_PATH, close, read }
}
"#;

#[test]
fn native_package_wrappers_call_impl_symbols() {
    let files = emit(&[("fs.lt", NATIVE_FS)], "fs.lt", false);
    let module = find(&files, "gen/fs/fs.go");
    assert!(
        module.contains("__lt_native_fs_read(file, path)"),
        "{module}"
    );
    assert!(module.contains("__lt_native_fs_close(file)"), "{module}");
    assert!(module.contains("__lt_native_get_fs_MAX_PATH()"), "{module}");
    assert!(!module.contains("func __lt_native_"), "{module}");
}

#[test]
fn native_contract_type_uses_the_wrapper_type_mapping() {
    let ir = lower(&[("fs.lt", NATIVE_FS)], "fs.lt");
    let module = ir.modules.iter().find(|m| m.name == "fs").unwrap();
    let file_ty = lt_hir::Ty::Named(
        lt_hir::TypeName {
            module: module.id,
            name: "File".to_string(),
        },
        Vec::new(),
    );
    assert_eq!(
        lt_emit_go::native_contract_type(&ir, module, &file_ty),
        "Lt_FsFile"
    );
    assert_eq!(
        lt_emit_go::native_contract_type(&ir, module, &lt_hir::Ty::Text(lt_hir::TextType::Utf8)),
        "lt.Utf8"
    );
}

const RUNTIME_CHECKS: &str = r#"
check_demo :: package {

Month :: refine U8 where self >= 1 && self <= 12

Range :: api struct {
  lo: I64
  hi: I64
} invariant lo <= hi

Small :: api struct {
  n: U8
} invariant self.n > 0 && n < 10

Signed :: api struct {
  n: I64
} invariant n >= 0

Color :: api enum {
  Red
  Green
} invariant self == Color.Red || self == Color.Green

Fallback :: refine U8 where if self > 0 { self <= 12 } else { false }

  expose { Color, Month, Range, Signed, Small }
}
"#;

#[test]
fn emits_runtime_check_constructors_for_refines_and_invariants() {
    let files = emit(&[("check_demo.lt", RUNTIME_CHECKS)], "check_demo.lt", false);
    let module = find(&files, "gen/check_demo/check_demo.go");
    assert!(
        module.contains("func Lt_CheckDemoCheckMonth(n uint8) lt.Variant {"),
        "{module}"
    );
    assert!(
        module.contains("if ((n >= uint8(1)) && (n <= uint8(12))) {"),
        "{module}"
    );
    assert!(module.contains("return lt.Some(n)"), "{module}");
    assert!(
        module.contains("func CheckRange(lo int64, hi int64) lt.Variant {"),
        "{module}"
    );
    assert!(module.contains("selfValue := NewRange(lo, hi)"), "{module}");
    assert!(module.contains("if (lo <= hi) {"), "{module}");
    assert!(
        module.contains("func CheckSmall(n uint8) lt.Variant {"),
        "{module}"
    );
    assert!(
        module.contains("if ((selfValue.N > uint8(0)) && (n < uint8(10))) {"),
        "{module}"
    );
    assert!(
        module.contains("func CheckSigned(n int64) lt.Variant {"),
        "{module}"
    );
    assert!(module.contains("if (n >= int64(0)) {"), "{module}");
    assert!(
        module.contains("func CheckColor(value lt.Variant) lt.Variant {"),
        "{module}"
    );
    assert!(
        module.contains("if (lt.Eq(value, ColorRed) || lt.Eq(value, ColorGreen)) {"),
        "{module}"
    );
    assert!(
        module.contains("func checkFallback(n uint8) lt.Variant {"),
        "{module}"
    );
    assert!(
        module.contains("// Unsupported refine predicate for `Fallback`"),
        "{module}"
    );
    let fallback = module
        .split("func checkFallback")
        .nth(1)
        .expect("fallback check");
    let fallback = fallback.split("\n}\n").next().expect("fallback body");
    assert!(fallback.contains("return lt.None()"), "{fallback}");
    assert!(!fallback.contains("lt.Some"), "{fallback}");
}
