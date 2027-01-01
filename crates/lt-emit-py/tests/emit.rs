use std::path::{Path, PathBuf};

use lt_emit_py::{emit_package, emit_package_with_tests, emit_usage, EmittedFile};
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
                Some(dir) => format!(
                    "{}/{}",
                    dir.to_string_lossy().replace('\\', "/"),
                    module.name
                ),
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

fn emit_usage_files(files: &[(&str, &str)], entry: &str) -> Vec<EmittedFile> {
    let mut loader = MapLoader::new();
    for (path, source) in files {
        loader.add(path, source);
    }
    let checked = check_entries(&[PathBuf::from(entry)], &mut loader);
    assert!(checked.is_ok(), "{:#?}", checked.diagnostics);
    let names = checked
        .program
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();
    let (ir, diagnostics) = lower_program(&checked.program, &checked.types, names);
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    emit_usage(&ir)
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
fn emits_a_python_package() {
    let files = emit(&[("user.lt", USER)], "user.lt", false);
    assert!(files
        .iter()
        .any(|file| file.path == Path::new("lt_runtime/core.py")));
    assert!(files
        .iter()
        .any(|file| file.path == Path::new("pyproject.toml")));
    assert!(files
        .iter()
        .any(|file| file.path == Path::new("gen/__init__.py")));

    let module = find(&files, "gen/user.py");
    assert!(module.contains("from __future__ import annotations"));
    assert!(module.contains("import lt_runtime as _lt"));
    assert!(module.contains("from dataclasses import dataclass"));
    assert!(module.contains("@dataclass(frozen=True)\nclass _lt_user_Role:"));
    assert!(module.contains("    def member(value0: int) -> _lt_user_Role:"));
    assert!(module.contains("_lt_user_Role.admin = _lt_user_Role(\"Admin\", (), 0)"));
    assert!(module.contains("@dataclass(frozen=True)\nclass _lt_user_User:"));
    assert!(module.contains("    name: str\n"));
    assert!(module.contains("def _lt_user_greet(u: _lt_user_User) -> str:"));
    assert!(
        module.contains("_lt.fixed_add(u.age, 1, 64, True)"),
        "{module}"
    );
    assert!(module.contains("def to_display(self) -> str:"));
    assert!(module.contains("if match_value.tag == \"Admin\":"));
    assert!(module.contains("elif match_value.tag == \"Member\":"));
    assert!(module.contains("    else:\n        return \"guest\""));
    assert!(!module.contains("matched"));
    let label = module
        .split("def _lt_user_label")
        .nth(1)
        .expect("label function");
    assert!(
        !label.contains("AssertionError(\"unreachable\")"),
        "{label}"
    );
}

#[test]
fn imports_between_modules_are_absolute() {
    let files = emit(
        &[("user.lt", USER), ("validator.lt", VALIDATOR)],
        "validator.lt",
        false,
    );
    let validator = find(&files, "gen/validator.py");
    assert!(validator.contains("import gen.user as m1"), "{validator}");
    assert!(
        validator.contains("def _lt_validator_check(u: m1._lt_user_User) -> _lt.Res"),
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
fn try_option_and_result_use_tags() {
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
    let main = find(&files, "gen/main.py");
    assert!(main.contains("if try_value.tag == \"none\":"), "{main}");
    // `Option` carries no error payload, so the early return is the shared
    // empty value; a `Result` reconstructs `Err` so mypy sees the enclosing
    // result's Ok type.
    assert!(main.contains("return _lt.None_()"), "{main}");
    assert!(!main.contains("return try_value"), "{main}");
    assert_eq!(
        main.matches("return _lt.Err(try_value").count(),
        1,
        "only a Result early-return carries its payload: {main}"
    );
    assert!(main.contains(".tag == \"err\":"), "{main}");
    assert!(main.contains(".values[0]"), "{main}");
}

#[test]
fn tests_are_emitted_to_pytest_files() {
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
    let tests = find(&files, "tests/test_suite.py");
    assert!(tests.contains("import lt_runtime as _lt"), "{tests}");
    assert!(tests.contains("import gen.suite as m0"), "{tests}");
    assert!(tests.contains("def test_adds() -> None:"), "{tests}");
    assert!(
        tests.contains("match_value = m0._lt_suite_add(1, 2)"),
        "{tests}"
    );
    assert!(tests.contains("_lt.expect_equal(ok_value, 3)"), "{tests}");

    // `emit_package` alone never emits tests.
    let library = emit(&[("suite.lt", src)], "suite.lt", false);
    assert!(!library.iter().any(|file| file.path.starts_with("tests/")));
}

#[test]
fn nested_modules_get_init_files() {
    let files = emit(
        &[
            ("models/user.lt", USER),
            (
                "app.lt",
                "app :: package {\n  user { User } :: use\n\n\nApp :: struct {\n  user: User\n}\n\n  expose { App }\n}\n",
            ),
        ],
        "app.lt",
        false,
    );
    for path in [
        "gen/__init__.py",
        "gen/models/__init__.py",
        "gen/models/user.py",
        "gen/app.py",
    ] {
        assert!(
            files.iter().any(|file| file.path == Path::new(path)),
            "missing {path}"
        );
    }
    let app = find(&files, "gen/app.py");
    assert!(app.contains("import gen.models.user as m1"), "{app}");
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
    let module = find(&files, "gen/a.py");
    // A value with a native spelling prints through `str`; the runtime `disp`
    // is still what the generated `to_display` methods call.
    assert!(module.contains("return builtins.str(x)"), "{module}");
}

#[test]
fn a_named_catch_all_arm_keeps_the_body_at_the_binding_level() {
    let body = r#"
a :: package {

Color :: enum {
  Red
  Green
}

pick :: (c: Color) -> I64 {
  match c {
    Red => 1
    other => 2
  }
}

  expose { Color, pick }
}
"#;
    let files = emit(&[("a.lt", body)], "a.lt", false);
    let module = find(&files, "gen/a.py");
    assert!(
        module.contains("\n        return 2"),
        "the arm body must sit at the binding's level: {module}"
    );
}

#[test]
fn a_lambda_parameter_shadows_an_arm_binding() {
    let src = r#"
a :: package {
  list { List } :: use "std"

E :: enum { B(I64) }

run :: (x: I64, e: E) -> List<I64> {
  match e {
    E.B(x) => [1, 2].map((x: I64) => x)
  }
}

  expose { run }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a.py");
    assert!(
        module.contains("def closure(x: int) -> int:\n        return x\n"),
        "the lambda body must read its own parameter: {module}"
    );
    assert!(
        !module.contains("return x_2"),
        "the lambda body must not resolve the outer binding: {module}"
    );
}

#[test]
fn a_private_name_does_not_overwrite_the_runtime_import() {
    let src = r#"
a :: package {
  display { to_string } :: use "std"

T :: struct {
  y: I64
}

lt :: () -> I64 { 1 }

run :: () -> Utf8 {
  T(y: 1).to_string()
}

  expose { run }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a.py");
    assert!(
        module.contains("import lt_runtime as _lt"),
        "the runtime import must stay: {module}"
    );
    assert!(
        module.contains("def _lt_2() -> int:"),
        "a private `lt` must be renamed: {module}"
    );
    assert!(
        !module.contains("\ndef _lt()"),
        "a private `lt` must not shadow the runtime: {module}"
    );
}

#[test]
fn leading_underscores_keep_names_distinct() {
    let src = r#"
a :: package {

F :: struct {
  _z: I64
  z: I64
}

foo :: () -> I64 { 1 }

BAR: I64 :: 2

MAX_AMOUNT: I64 :: 1

fns :: () -> I64 { if foo() == BAR { BAR } else { MAX_AMOUNT } }

params :: (_x: I64, x: I64) -> I64 { if _x == x { _x } else { x } }

fields :: () -> I64 {
  f :: F(_z: 1, z: 2)
  _local: I64 :: 3
  if f._z == f.z { f._z } else { _local }
}

  expose { MAX_AMOUNT, fields, fns, params }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a.py");
    for expected in [
        "def _foo() -> int:",
        "_BAR = 2",
        "_lt_a_MAX_AMOUNT = 1",
        "def _lt_a_params(_x: int, x: int) -> int:",
        "    _z: int\n    z: int\n",
        "F(_z=1, z=2)",
        "_local: int = 3",
        "_BAR",
        "_lt_a_MAX_AMOUNT",
    ] {
        assert!(module.contains(expected), "missing `{expected}`: {module}");
    }
    assert!(!module.contains("max_amount"), "{module}");
}

#[test]
#[should_panic(expected = "not exhaustive")]
fn a_guarded_irrefutable_struct_arm_keeps_the_fallback() {
    let src = r#"
a :: package {

P :: struct {
  x: I64
}

run :: (p: P) -> I64 {
  y :: match p {
    P { x } if x > 0 => x
  }
  y
}

  expose { run }
}
"#;
    let _ = emit(&[("a.lt", src)], "a.lt", false);
}

#[test]
fn a_field_named_lt_cmp_is_renamed() {
    let src = r#"
a :: package {
  list { List } :: use "std"

S :: struct {
  lt_cmp: I64
}

run :: () -> List<S> {
  [S(lt_cmp: 2), S(lt_cmp: 10)].sort()
}

  expose { run }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a.py");
    assert!(
        module.contains("    lt_cmp_: int\n"),
        "the field must be renamed: {module}"
    );
    assert!(
        module.contains("def lt_cmp(self, other: \"S\") -> int:"),
        "the comparator must keep its name: {module}"
    );
    assert!(
        module.contains("S(lt_cmp_=2)"),
        "the constructor keyword must follow the field: {module}"
    );
}

#[test]
fn a_unit_if_and_match_bind_none() {
    let src = r#"
a :: package {

E :: enum { A B }

if_value :: (flag: Bool) -> Bool {
  x :: if flag { } else { }
  x == x
}

match_value :: (e: E) -> Bool {
  y :: match e {
    E.A => { }
    E.B => { }
  }
  y == y
}

  expose { if_value, match_value }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a.py");
    assert!(
        module.contains("x: None = None"),
        "a Unit if must bind its target: {module}"
    );
    assert!(
        module.contains("y: None = None"),
        "a Unit match must bind its target: {module}"
    );
    assert!(
        !module.contains("if_value:") && !module.contains("if_value ="),
        "a Unit if must not use a value temp: {module}"
    );
}

#[test]
fn generated_match_temp_avoids_a_source_local() {
    let src = r#"
a :: package {

E :: enum { A B }

run :: (e: E) -> I64 {
  match_value :: 7
  match e {
    E.A => { }
    E.B => { }
  }
  match_value
}

  expose { run }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a.py");
    assert!(
        module.contains("match_value: int = 7"),
        "the source local keeps the bare name: {module}"
    );
    assert!(
        module.contains("match_value_2 = e") && module.contains("if match_value_2.tag == \"A\":"),
        "the generated match temp must step past the source local: {module}"
    );
}

#[test]
fn simple_result_match_compacts_to_if_else() {
    let src = r#"
a :: package {

value :: () -> Result<I64, Utf8> { Ok(4) }

use_it :: () -> I64 {
  match value() {
    Ok(ok) => ok
    Err(err) => 0
  }
}

  expose { use_it, value }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a.py");
    let body = module
        .split("def _lt_a_use_it()")
        .nth(1)
        .expect("use_it function");
    assert!(
        body.contains("    match_value = _lt_a_value()\n    if match_value.tag == \"ok\":\n        ok: int = match_value.values[0]\n        return ok\n    else:\n        err: str = match_value.values[0]\n        return 0\n"),
        "{body}"
    );
    assert!(!body.contains("matched"), "{body}");
    assert!(!body.contains("unreachable"), "{body}");
}

#[test]
fn guarded_match_keeps_the_matched_flag() {
    let src = r#"
a :: package {

pick :: (o: Option<I64>) -> I64 {
  match o {
    Some(n) if n > 0 => n
    _ => 0
  }
}

  expose { pick }
}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a.py");
    assert!(module.contains("    matched = False\n"), "{module}");
    assert!(
        module.contains("if not matched and match_value.tag == \"some\":"),
        "{module}"
    );
    assert!(module.contains("matched = True"), "{module}");
    assert!(
        !module.contains("if match_value.tag == \"some\":"),
        "{module}"
    );
}

#[test]
fn upper_snake_bindings_keep_uppercase_and_references_agree() {
    let files = emit(
        &[
            (
                "money.lt",
                "money :: package {\n  MAX_AMOUNT: I64 :: 1_000_000\n  LIMIT: I64 :: 42\n\n  read :: () -> I64 {\n    if MAX_AMOUNT == LIMIT { MAX_AMOUNT } else { LIMIT }\n  }\n\n  expose { MAX_AMOUNT, read }\n}\n",
            ),
            (
                "app.lt",
                "app :: package {\n  money :: use\n\n  total :: () -> I64 {\n    money.MAX_AMOUNT\n  }\n\n  expose { total }\n}\n",
            ),
        ],
        "app.lt",
        false,
    );
    let money = find(&files, "gen/money.py");
    assert!(money.contains("_lt_money_MAX_AMOUNT = 1000000"), "{money}");
    assert!(money.contains("_LIMIT = 42"), "{money}");
    assert!(!money.contains("max_amount"), "{money}");
    assert!(
        money.contains("if (_lt_money_MAX_AMOUNT == _LIMIT):"),
        "{money}"
    );
    let app = find(&files, "gen/app.py");
    assert!(app.contains("return m1._lt_money_MAX_AMOUNT"), "{app}");
}

#[test]
fn freed_keywords_escape_python_keywords_and_self() {
    let src = r#"
keywords :: package {
  S :: struct {
    as: I64
    class: I64
    self: I64
  }

  class :: (as: I64) -> I64 { as }

  run :: (as: I64, class: I64, self: I64) -> I64 {
    let: I64 :: 1
    class :: if self == as { self } else { as }
    if S(as: as, class: class, self: class).self == let {
      S(as: as, class: class, self: class).self
    } else {
      let
    }
  }

  expose { run }
}
"#;
    let files = emit(&[("keywords.lt", src)], "keywords.lt", false);
    let module = find(&files, "gen/keywords.py");
    assert!(module.contains("    as_: int\n"), "{module}");
    assert!(module.contains("    class_: int\n"), "{module}");
    assert!(module.contains("    self_: int\n"), "{module}");
    assert!(module.contains("def _class_(as_: int) -> int:"), "{module}");
    assert!(
        module.contains("def _lt_keywords_run(as_: int, class_: int, self_: int) -> int:"),
        "{module}"
    );
    assert!(
        module.contains("if (self_ == as_):") && module.contains("class__2: int = if_value"),
        "{module}"
    );
    assert!(
        module.contains("S(as_=as_, class_=class__2, self_=class__2).self_"),
        "{module}"
    );
}

#[test]
fn generated_temps_do_not_shadow_module_functions() {
    let source = r#"
api_names :: package {
  match_value :: api (v: I64) -> I64 { v }

  pick :: (o: Option<I64>) -> I64 {
    match o {
      Some(n) => match_value(n)
      None => 0
    }
  }

  expose { match_value, pick }
}
"#;
    let files = emit(&[("api_names.lt", source)], "api_names.lt", false);
    let module = find(&files, "gen/api_names.py");
    assert!(
        module.contains("def match_value(v: int) -> int:"),
        "{module}"
    );
    assert!(module.contains("match_value_2 = o"), "{module}");
    assert!(module.contains("match_value(n)"), "{module}");
}

#[test]
fn a_lambda_parameter_is_visible_to_match_temps() {
    let source = r#"
lambda_param :: package {
  f :: (o: Option<I64>) -> I64 {
    g :: (match_value: I64) => {
      y :: match o {
        Some(n) => n
        None => match_value
      }
      if y == 0 { match_value } else { match_value }
    }
    g(1)
  }

  expose { f }
}
"#;
    let files = emit(&[("lambda_param.lt", source)], "lambda_param.lt", false);
    let module = find(&files, "gen/lambda_param.py");
    assert!(
        module.contains("def closure(match_value: int) -> int:"),
        "{module}"
    );
    assert!(
        module.contains("match_value_3 = captured_value"),
        "{module}"
    );
    assert!(module.contains("match_value_2 = match_value"), "{module}");
}

#[test]
fn usage_result_match_is_compact() {
    let src = r#"
compact :: package {
  expect :: use "std"

  pick :: api (o: Option<I64>) -> Result<I64, NumError> {
    Ok(match o {
      Some(value) => value
      None => 0
    })
  }

  checks :: test {
    expect.eq(pick(Some(3)), 3)
  }

  expose { pick }
}
"#;
    let files = emit_usage_files(&[("compact.lt", src)], "compact.lt");
    let usage = find(&files, "usage/compact.py");
    assert!(!usage.contains("matched"), "{usage}");
    assert!(!usage.contains("unreachable"), "{usage}");
    assert!(usage.contains("if match_value.tag == \"ok\":"), "{usage}");
    assert!(
        usage.contains("ok_value: int = match_value.values[0]"),
        "{usage}"
    );
    assert!(usage.contains("else:"), "{usage}");
    assert!(
        usage.contains("err_value: _lt.NumError = match_value.values[0]"),
        "{usage}"
    );
}

#[test]
fn nested_patterns_keep_the_matched_flag() {
    let source = r#"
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
    let files = emit(&[("nested.lt", source)], "nested.lt", false);
    let module = find(&files, "gen/nested.py");
    assert!(module.contains("matched = False"), "{module}");
    assert!(module.contains("if not matched"), "{module}");
}

#[test]
fn nested_literal_patterns_indent_their_bodies() {
    let source = r#"
nested_literal :: package {
  Bundle :: struct {
    text: Utf8
    count: I64
  }

  pick :: (o: Option<Utf8>) -> Utf8 {
    match o {
      Some("a") => "a"
      Some(_) => "some"
      None => "none"
    }
  }

  pick_bundle :: (b: Bundle) -> Utf8 {
    match b {
      Bundle { text: "a", count: 1 } => "exact"
      _ => "other"
    }
  }

  expose { Bundle, pick, pick_bundle }
}
"#;
    let files = emit(&[("nested_literal.lt", source)], "nested_literal.lt", false);
    let module = find(&files, "gen/nested_literal.py");
    assert!(
        module.contains(
            "    if not matched and match_value.tag == \"some\":\n        if match_value.values[0] == \"a\":\n            return \"a\""
        ),
        "{module}"
    );
    assert!(
        module.contains(
            "    if not matched:\n        if match_value.text == \"a\":\n            if match_value.count == 1:\n                return \"exact\""
        ),
        "{module}"
    );
}

#[test]
fn an_irrefutable_arm_drops_later_arms() {
    let source = r#"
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
    let files = emit(&[("catch_all.lt", source)], "catch_all.lt", false);
    let module = find(&files, "gen/catch_all.py");
    assert_eq!(module.matches("match_value.tag ==").count(), 1, "{module}");
    assert!(!module.contains("elif"), "{module}");
    assert!(!module.contains("return 3\n"), "{module}");
}

const NATIVE_FS: &str = r#"
fs :: native {
  MAX_PATH: I64
  read :: (path: Utf8) -> Utf8

  expose { MAX_PATH, read }
}
"#;

fn lower_native(files: &[(&str, &str)], entry: &str) -> lt_ir::IrProgram {
    let mut loader = MapLoader::new();
    for (path, source) in files {
        loader.add(path, source);
    }
    let checked = check_entries(&[PathBuf::from(entry)], &mut loader);
    assert!(checked.is_ok(), "{:#?}", checked.diagnostics);
    let names = checked
        .program
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();
    let (ir, diagnostics) = lower_program(&checked.program, &checked.types, names);
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    ir
}

#[test]
fn native_wrappers_call_impl_symbols_with_entry_import() {
    let mut ir = lower_native(&[("fs.lt", NATIVE_FS)], "fs.lt");
    let fs = ir
        .modules
        .iter_mut()
        .find(|module| module.name == "fs")
        .expect("fs module");
    assert!(fs.is_native);
    fs.native_impl_entry = Some("gen/fs_impl.py".to_string());

    let files = emit_package(&ir);
    let module = find(&files, "gen/fs.py");
    assert!(
        module.contains("from . import fs_impl as __lt_native_impl"),
        "{module}"
    );
    assert!(
        module.contains("__lt_native_impl.__lt_native_fs_read(path)"),
        "{module}"
    );
    assert!(
        module.contains("_lt_fs_MAX_PATH = __lt_native_impl.__lt_native_get_fs_MAX_PATH()"),
        "{module}"
    );
}

#[test]
fn native_skeleton_omits_impl_import_but_keeps_wrappers() {
    let ir = lower_native(&[("fs.lt", NATIVE_FS)], "fs.lt");
    let files = emit_package(&ir);
    let module = find(&files, "gen/fs.py");
    assert!(!module.contains("as __lt_native_impl"), "{module}");
    assert!(
        module.contains("__lt_native_impl.__lt_native_fs_read(path)"),
        "{module}"
    );
}

#[test]
fn native_contract_type_uses_cross_module_aliases() {
    let dep = r#"
dep :: package {
  Thing :: struct {
    x: I64
  }

  expose { Thing }
}
"#;
    let fs = r#"
fs :: native {
  dep { Thing } :: use

  use_thing :: (t: Thing) -> I64

  expose { use_thing }
}
"#;
    let ir = lower_native(&[("dep.lt", dep), ("fs.lt", fs)], "fs.lt");
    let fs_module = ir
        .modules
        .iter()
        .find(|module| module.name == "fs")
        .expect("fs module");
    let ty = &fs_module
        .functions
        .iter()
        .find(|function| function.name == "use_thing")
        .expect("use_thing")
        .params[0]
        .ty;
    let dep_id = ir
        .modules
        .iter()
        .find(|module| module.name == "dep")
        .expect("dep module")
        .id;
    assert_eq!(
        lt_emit_py::native_contract_type(&ir, fs_module, ty),
        format!("m{dep_id}._lt_dep_Thing")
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

Color :: api enum {
  Red
  Green
} invariant self == Color.Red || self == Color.Green

Fallback :: refine U8 where if self > 0 { self <= 12 } else { false }

  expose { Color, Month, Range, Small }
}
"#;

#[test]
fn emits_runtime_check_constructors_for_refines_and_invariants() {
    let files = emit(&[("check_demo.lt", RUNTIME_CHECKS)], "check_demo.lt", false);
    let module = find(&files, "gen/check_demo.py");
    assert!(
        module.contains("def _lt_check_demo_check_month(n: int) -> _lt.Opt[int]:"),
        "{module}"
    );
    assert!(
        module.contains("    if ((n >= 1) and (n <= 12)):"),
        "{module}"
    );
    assert!(module.contains("        return _lt.Some(n)"), "{module}");
    assert!(
        module.contains("def check_range(lo: int, hi: int) -> _lt.Opt[Range]:"),
        "{module}"
    );
    assert!(
        module.contains("    self_value = Range(lo, hi)"),
        "{module}"
    );
    assert!(module.contains("    if (lo <= hi):"), "{module}");
    assert!(
        module.contains("if ((self_value.n > 0) and (n < 10)):"),
        "{module}"
    );
    assert!(
        module.contains("def check_color(value: Color) -> _lt.Opt[Color]:"),
        "{module}"
    );
    assert!(
        module.contains("    if (_lt.eq(value, Color.red) or _lt.eq(value, Color.green)):"),
        "{module}"
    );
    assert!(
        module.contains("def _check_fallback(n: int) -> _lt.Opt[int]:"),
        "{module}"
    );
    assert!(
        module.contains("# Unsupported refine predicate for `Fallback`"),
        "{module}"
    );
    let fallback = module
        .split("def _check_fallback")
        .nth(1)
        .expect("fallback check");
    let fallback = fallback.split("\n\ndef ").next().expect("fallback body");
    assert!(fallback.contains("return _lt.None_()"), "{fallback}");
    assert!(!fallback.contains("_lt.Some"), "{fallback}");
    // Option runtime is selected for a module whose only `Option` use is the
    // generated check constructors.
    assert!(files
        .iter()
        .any(|file| file.path == Path::new("lt_runtime/option.py")));
}
