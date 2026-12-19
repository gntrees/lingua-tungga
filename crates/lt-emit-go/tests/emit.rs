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

export Role :: enum {
  Admin
  Member(Int)
  Guest
}

export User :: struct {
  name: Str
  age: Int
  role: Role
}

export greet :: (u: User) -> Str {
  `Hi ${u.name}`
}

export older :: (u: User) -> Result<Int, NumError> {
  u.age + 1
}

export label :: (u: User) -> Str {
  match u.role {
    Role.Admin => "admin"
    Role.Member(level) => `member-${level}`
    Role.Guest => "guest"
  }
}

export anonymous :: () -> User {
  User(name: "?", age: 0, role: Role.Admin)
}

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
    assert!(module.contains("\tName string"), "{module}");
    assert!(module.contains("\tRole lt.Variant"), "{module}");
    assert!(
        module.contains("func NewLt_UserUser(name string, age int64, role lt.Variant) Lt_UserUser"),
        "{module}"
    );
    assert!(
        module.contains("func Lt_UserGreet(u Lt_UserUser) string"),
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
        module.contains("func Lt_UserRoleMember(_0 int64) lt.Variant"),
        "{module}"
    );
    assert!(
        module.contains("if !__matched") && module.contains(".Tag == \"Admin\" {"),
        "{module}"
    );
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
  user { User } :: import

export check :: (u: User) -> Result<User, Str> {
  if u.age < 0 {
    return Err("age must be >= 0")
  }
  Ok(u)
}

export describe :: (u: User) -> Str {
  match check(u) {
    Ok(valid) => valid.greet()
    Err(message) => `invalid: ${message}`
  }
}

export all :: (users: List<User>) -> List<Result<User, Str>> {
  users.map((u) => check(u))
}

}
"#;

#[test]
fn option_and_result_use_variants() {
    let src = r#"
main :: package {

go :: (value: Option<Int>) -> Option<Int> {
  inner :: value?
  Some(inner)
}

parse :: (text: Str) -> Result<Int, Str> {
  match text.parse_int() {
    Some(value) => Ok(value)
    None => Err("bad number")
  }
}

run :: () -> Result<Int, Str> {
  number :: parse("42")?
  Ok(number)
}

}
"#;
    let files = emit(&[("main.lt", src)], "main.lt", false);
    let main = find(&files, "gen/main/main.go");
    assert!(main.contains("if __try1.Tag == \"none\" {"), "{main}");
    assert!(main.contains(".Tag == \"err\" {"), "{main}");
}

#[test]
fn lambdas_carry_parameter_and_result_types() {
    let src = r#"
main :: package {

total :: (xs: List<Int>) -> Int {
  xs.fold(0, (acc, x) => x)
}

doubled :: (xs: List<Int>) -> List<Int> {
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

export add :: (a: Int, b: Int) -> Result<Int, NumError> { a + b }

adds :: test {
  expect.eq(add(1, 2), 3)
}

}
"#;
    let files = emit(&[("suite.lt", src)], "suite.lt", true);
    let tests = find(&files, "gen/suite/suite_test.go");
    assert!(tests.contains("package suite"), "{tests}");
    assert!(tests.contains("func TestAdds(t *testing.T)"), "{tests}");
    assert!(
        tests.contains("__match1 := Lt_SuiteAdd(int64(1), int64(2))"),
        "{tests}"
    );
    assert!(
        tests.contains("lt.ExpectEqual(ExpOk1_, int64(3))"),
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

f :: (x: Int) -> Str {
  x.to_string()
}

}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    // A value with `fmt.Stringer` prints through it; the runtime `Disp` is
    // still what the native `String` methods call.
    assert!(module.contains("return fmt.Sprint(x)"), "{module}");
}

const GENERIC_ENUM: &str = r#"
a :: package {

export MaybeBox<T> :: enum {
  Empty
  Value(T)
}

make :: () -> MaybeBox<Int> {
  MaybeBox.Value(7)
}

unwrap :: (value: MaybeBox<Int>) -> Int {
  match value {
    MaybeBox.Empty => 0
    MaybeBox.Value(n) => n
  }
}

}
"#;

#[test]
fn generic_enum_constructors_declare_type_parameters() {
    let files = emit(&[("a.lt", GENERIC_ENUM)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(
        module.contains("func Lt_AMaybeBoxValue[T any](_0 T) lt.Variant"),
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
    let body = r#"
a :: package {

export Color :: enum {
  Red
  Green
}

export pick :: (c: Color) -> Int {
  match c {
    Red => 1
    other => 2
  }
}

}
"#;
    let files = emit(&[("a.lt", body)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(
        !module.contains(".(lt.Variant)"),
        "a catch-all arm must not assert a non-interface value: {module}"
    );
    assert!(module.contains("other := __match"), "{module}");
}

#[test]
fn a_named_catch_all_arm_over_a_struct_binds_the_value_directly() {
    let body = r#"
a :: package {

export Point :: struct {
  x: Int
}

export pick :: (p: Point) -> Int {
  match p {
    Point { x } => x
    other => 0
  }
}

}
"#;
    let files = emit(&[("a.lt", body)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(module.contains("other := __match"), "{module}");
    assert!(
        !module.contains("__match1.(Point)"),
        "a struct scrutinee is already typed: {module}"
    );
}

#[test]
fn an_inferred_lambda_takes_the_concrete_parameter_type() {
    let body = r#"
a :: package {

export apply<T> :: (f: (T) -> T, x: T) -> T {
  f(x)
}

export main :: () -> Int {
  apply((v) => v, 1)
}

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

export Point :: struct {
  x: Int
  y: Int
}

export Maybe :: enum {
  At(Point)
  Nowhere
}

export f :: (m: Maybe) -> Int {
  match m {
    At(Point { x }) => x
    Nowhere => 0
  }
}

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

export apply<T> :: (f: (T) -> T, x: T) -> T {
  f(x)
}

export inc :: (v: Int) -> Int {
  v
}

export main :: () -> Int {
  apply(inc, 1)
}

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

export Ordering :: enum {
  Low
  High
}

export rank :: (o: Ordering) -> Int {
  match o {
    Ordering.Low => 0
    Ordering.High => 1
  }
}

export compare :: (a: Int, b: Int) -> Int {
  match ord.cmp(a, b) {
    Ordering.Less => -1
    Ordering.Equal => 0
    Ordering.Greater => 1
  }
}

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
    assert!(module.contains("__match1.Tag == \"Low\""), "{module}");
    assert!(module.contains("m1.Lt_ValueOrderingLess"), "{module}");
}

#[test]
fn a_package_binding_of_function_type_is_called_through_its_module() {
    let lib = r#"
s12lib :: package {

export inc :: (v: Int) -> Int {
  v
}

export BUMP: (Int) -> Int :: inc

}
"#;
    let app = r#"
app :: package {
  s12lib :: import

export run :: () -> Int {
  s12lib.BUMP(1)
}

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
  x: Int
}

f :: (p: P) -> Int {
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

export f :: (c: Bool) -> Int {
  x: Int :: 1
  if c {
    x: Int :: 2
    y: Int :: x
    y
  } else {
    0
  }
  0
}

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

export f :: (c: Bool) -> Int {
  x: Int :: 1
  if c {
    x: Int :: 2
    y: Int :: 1
    y
  } else {
    0
  }
  x
}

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

export f :: () -> Option<Int> {
  lt :: 3
  Some(1)
}

}
"#;
    let files = emit(&[("a.lt", runtime)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(module.contains("lt_ := int64(3)"), "{module}");
    assert!(module.contains("lt.Some(int64(1))"), "{module}");

    let type_name = r#"
a :: package {

Price :: struct {
  value: Int
}

export f :: () -> Int {
  _price :: Price(value: 1)
  xs: Price[1] :: [_price]
  xs.len()
}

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

init :: (x: Int) -> Int {
  x
}

export run :: () -> Int {
  init(1)
}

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
  lt_eq: Int
}

export f :: () -> Int {
  1
}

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

api Foo_Bar :: struct {
  x: Int
}

api make :: () -> Foo_Bar {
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

export f :: () -> Int {
  1
}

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

helper :: (x: Int) -> Int {
  x
}

export run :: () -> Int {
  1
}

call_helper :: test {
  expect.eq(helper(1), 1)
}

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

api Price :: struct {
  amount: Int
  currency: Str
}

api Mode :: enum {
  Exact
  Up(Int)
}

export api bump :: (p: Price, step: Int) -> Price {
  Price(amount: p.amount, currency: p.currency)
}

export api rank :: (r: Mode) -> Int {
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

}
"#;
    let ir = lower(&[("a.lt", src)], "a.lt");
    let files = emit_usage(&ir);
    let usage = files
        .iter()
        .find(|file| file.path == Path::new("usage/a/main.go"))
        .expect("usage program");
    for expected in [
        "a.NewPrice(int64(1), \"IDR\")",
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

export api present :: (value: Option<Int>) -> Bool {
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

export api some :: () -> Option<Int> {
  Some(1)
}

matches_a_returned_option :: test {
  match some() {
    None => expect.true(false)
    Some(_) => expect.true(true)
  }
}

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
        usage.contents.contains("__match1.Tag == \"none\""),
        "{}",
        usage.contents
    );
    assert!(!usage.contents.contains("Impl"), "{}", usage.contents);
}

#[test]
fn upper_snake_bindings_map_to_pascal_and_camel_case() {
    let lib = r#"
money :: package {
  export MAX_AMOUNT: Int :: 1_000_000
  LIMIT: Int :: 42

  export read :: () -> Int {
    if MAX_AMOUNT == LIMIT { MAX_AMOUNT } else { LIMIT }
  }
}
"#;
    let app = r#"
app :: package {
  money :: import

  export total :: () -> Int {
    money.MAX_AMOUNT
  }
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
    let: Int
    class: Int
    static: Int
    self: Int
  }

  fn :: (mut: Int) -> Int { mut }

  export run :: (class: Int, self: Int) -> Int {
    let :: if class == self { class } else { self }
    if S(let: let, class: class, static: let, self: self).let == fn(1) {
      S(let: let, class: class, static: let, self: self).let
    } else {
      fn(1)
    }
  }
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
  MAX_AMOUNT: Int :: 1_000_000

  export compute :: (max_amount: Int) -> Int {
    before :: if MAX_AMOUNT == max_amount { MAX_AMOUNT } else { max_amount }
    max_amount: Int :: 42
    after :: if MAX_AMOUNT == max_amount { MAX_AMOUNT } else { max_amount }
    if before == after { before } else { after }
  }

  export lambdas :: (xs: List<Int>) -> Int {
    xs.fold(0, (acc, max_amount) => if acc == max_amount { acc } else { max_amount })
  }

  export loops :: (xs: List<Int>) -> Int {
    total: Int := 0
    for max_amount in xs {
      total = if max_amount == MAX_AMOUNT { max_amount } else { total }
    }
    total
  }

  export matches :: (value: Option<Int>) -> Int {
    match value {
      Some(max_amount) => if max_amount == MAX_AMOUNT { max_amount } else { 0 }
      None => 0
    }
  }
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
    assert!(module.contains("before := __if1"), "{module}");
    assert!(module.contains("maxAmount__2 := int64(42)"), "{module}");
    assert!(
        module.contains("if maxAmount == maxAmount__2 {"),
        "{module}"
    );
    assert!(module.contains("after := __if2"), "{module}");
    assert!(
        module.contains("func(acc int64, maxAmount_ int64) int64"),
        "{module}"
    );
    assert!(
        module.contains("for _, maxAmount_ := range lt.Copy(xs)"),
        "{module}"
    );
    assert!(module.contains("maxAmount_ := __match"), "{module}");
}

#[test]
fn self_and_reserved_word_binding_targets_are_escaped() {
    let src = r#"
self_pkg :: package {
  SELF: Int :: 5
  TYPE: Int :: 6

  export from_param :: (self: Int, type: Int) -> Int {
    if SELF == TYPE {
      if self == type { self } else { type }
    } else {
      SELF
    }
  }

  export from_local :: () -> Int {
    self: Int :: 7
    type: Int :: 8
    if SELF == TYPE {
      if self == type { self } else { type }
    } else {
      SELF
    }
  }

  export lambdas :: (xs: List<Int>) -> Int {
    xs.fold(0, (acc, self) => if acc == SELF { self } else { SELF })
  }

  export matches :: (value: Option<Int>) -> Int {
    match value {
      Some(self) => if self == SELF { self } else { SELF }
      None => 0
    }
  }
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
    assert!(module.contains("self__ := __match"), "{module}");
}

#[test]
fn package_binding_targets_are_reserved_in_emitted_tests() {
    let src = r#"
suite :: package {
  MAX_AMOUNT: Int :: 1_000_000
  SELF: Int :: 1

  export combine :: (max_amount: Int, self: Int) -> Int {
    if MAX_AMOUNT == SELF {
      if max_amount == self { max_amount } else { self }
    } else {
      MAX_AMOUNT
    }
  }

  uses_bindings :: test {
    max_amount: Int :: 5
    self: Int :: 7
    expect.eq(
      combine(max_amount, self),
      if MAX_AMOUNT == SELF {
        if max_amount == self { max_amount } else { self }
      } else {
        MAX_AMOUNT
      },
    )
  }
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
  MAX_AMOUNT: Int :: 1_000_000
  SELF: Int :: 1

  export combine :: (max_amount: Int, self: Int) -> Int {
    before :: if MAX_AMOUNT == self { MAX_AMOUNT } else { self }
    max_amount: Int :: 42
    self: Int :: 7
    if before == self { SELF } else { max_amount }
  }

  uses_bindings :: test {
    max_amount: Int :: 5
    self: Int :: 8
    expect.eq(combine(max_amount, self), 42)
  }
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
