use std::path::{Path, PathBuf};

use lt_emit_go::{emit_package, emit_package_with_tests, EmittedFile};
use lt_hir::{check_entries, MapLoader};
use lt_ir::lower_program;

fn emit(files: &[(&str, &str)], entry: &str, with_tests: bool) -> Vec<EmittedFile> {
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
package user {

export enum Role {
  Admin
  Member(Int)
  Guest
}

export struct User {
  name: Str
  age: Int
  role: Role
}

export fn greet(u: User) -> Str {
  `Hi ${u.name}`
}

export fn older(u: User) -> Int {
  u.age + 1
}

export fn label(u: User) -> Str {
  match u.role {
    Role.Admin => "admin"
    Role.Member(level) => `member-${level}`
    Role.Guest => "guest"
  }
}

export fn anonymous() -> User {
  User(name: "?", age: 0, role: Role.Admin)
}

}
"#;

#[test]
fn emits_a_go_package() {
    let files = emit(&[("user.lt", USER)], "user.lt", false);
    assert!(files.iter().any(|f| f.path == Path::new("go.mod")));
    assert!(files.iter().any(|f| f.path == Path::new("lt/runtime.go")));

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
    assert!(module.contains("\"Hi \" + lt.Disp(u.Name)"), "{module}");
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
package validator {
  import user { User }

export fn check(u: User) -> Result<User, Str> {
  if u.age < 0 {
    return Err("age must be >= 0")
  }
  Ok(u)
}

export fn describe(u: User) -> Str {
  match check(u) {
    Ok(valid) => valid.greet()
    Err(message) => `invalid: ${message}`
  }
}

export fn all(users: List<User>) -> List<Result<User, Str>> {
  users.map(fn(u) => check(u))
}

}
"#;

#[test]
fn option_and_result_use_variants() {
    let src = r#"
package main {

fn go(value: Option<Int>) -> Option<Int> {
  let inner = value?
  Some(inner + 1)
}

fn parse(text: Str) -> Result<Int, Str> {
  match text.parse_int() {
    Some(value) => Ok(value)
    None => Err("bad number")
  }
}

fn run() -> Result<Int, Str> {
  let number = parse("42")?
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
package main {

fn total(xs: List<Int>) -> Int {
  xs.fold(0, fn(acc, x) => acc + x)
}

fn doubled(xs: List<Int>) -> List<Int> {
  xs.map(fn(x) => x * 2)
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
package suite {

export fn add(a: Int, b: Int) -> Int { a + b }

test "adds" {
  expect.eq(add(1, 2), 3)
}

}
"#;
    let files = emit(&[("suite.lt", src)], "suite.lt", true);
    let tests = find(&files, "gen/suite/suite_test.go");
    assert!(tests.contains("package suite"), "{tests}");
    assert!(tests.contains("func TestAdds(t *testing.T)"), "{tests}");
    assert!(
        tests.contains("lt.ExpectEqual(Lt_SuiteAdd(int64(1), int64(2)), int64(3))"),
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
package a {

fn f(x: Int) -> Str {
  x.to_string()
}

}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a/a.go");
    assert!(module.contains("return lt.Disp(x)"), "{module}");
}

const GENERIC_ENUM: &str = r#"
package a {

export enum MaybeBox<T> {
  Empty
  Value(T)
}

fn make() -> MaybeBox<Int> {
  MaybeBox.Value(7)
}

fn unwrap(value: MaybeBox<Int>) -> Int {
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
package a {

export enum Color {
  Red
  Green
}

export fn pick(c: Color) -> Int {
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
package a {

export struct Point {
  x: Int
}

export fn pick(p: Point) -> Int {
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
package a {

export fn apply<T>(f: fn(T) -> T, x: T) -> T {
  f(x)
}

export fn main() -> Int {
  apply(fn(v) => v, 1)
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
package a {

export struct Point {
  x: Int
  y: Int
}

export enum Maybe {
  At(Point)
  Nowhere
}

export fn f(m: Maybe) -> Int {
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
package a {

export fn apply<T>(f: fn(T) -> T, x: T) -> T {
  f(x)
}

export fn inc(v: Int) -> Int {
  v + 1
}

export fn main() -> Int {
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
package a {

export enum Ordering {
  Low
  High
}

export fn rank(o: Ordering) -> Int {
  match o {
    Ordering.Low => 0
    Ordering.High => 1
  }
}

export fn compare(a: Int, b: Int) -> Int {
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
package s12lib {

export fn inc(v: Int) -> Int {
  v + 1
}

export let bump: fn(Int) -> Int = inc

}
"#;
    let app = r#"
package app {
  import s12lib

export fn run() -> Int {
  s12lib.bump(1)
}

}
"#;
    let files = emit(&[("s12lib.lt", lib), ("app.lt", app)], "app.lt", false);
    let module = find(&files, "gen/app/app.go");
    assert!(module.contains("m1.Lt_S12libBump(int64(1))"), "{module}");
    let library = find(&files, "gen/s12lib/s12lib.go");
    assert!(
        library.contains("var Lt_S12libBump func(int64) int64 = Lt_S12libInc"),
        "{library}"
    );
}
