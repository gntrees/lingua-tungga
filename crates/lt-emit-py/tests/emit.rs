use std::path::{Path, PathBuf};

use lt_emit_py::{emit_package, emit_package_with_tests, EmittedFile};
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
fn emits_a_python_package() {
    let files = emit(&[("user.lt", USER)], "user.lt", false);
    assert!(files
        .iter()
        .any(|file| file.path == Path::new("lt_runtime.py")));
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
    assert!(module.contains("    def member(_0: int) -> _lt_user_Role:"));
    assert!(module.contains("_lt_user_Role.admin = _lt_user_Role(\"Admin\", (), 0)"));
    assert!(module.contains("@dataclass(frozen=True)\nclass _lt_user_User:"));
    assert!(module.contains("    name: str\n"));
    assert!(module.contains("def _lt_user_greet(u: _lt_user_User) -> str:"));
    assert!(module.contains("lt.iadd(u.age, 1)"));
    assert!(module.contains("def to_display(self) -> str:"));
    assert!(module.contains("if not __matched") && module.contains("== \"Member\":"));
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
fn try_option_and_result_use_tags() {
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
    let main = find(&files, "gen/main.py");
    assert!(main.contains("if __try1.tag == \"none\":"), "{main}");
    // `Option` carries no error payload, so the early return is the shared
    // empty value; a `Result` returns the whole variant.
    assert!(main.contains("return _lt.None_()"), "{main}");
    assert_eq!(
        main.matches("return __try").count(),
        1,
        "only a Result early-return carries its payload: {main}"
    );
    assert!(main.contains(".tag == \"err\":"), "{main}");
    assert!(main.contains(".values[0]"), "{main}");
}

#[test]
fn tests_are_emitted_to_pytest_files() {
    let src = r#"
package suite {

export fn add(a: Int, b: Int) -> Int { a + b }

test "adds" {
  expect.eq(add(1, 2), 3)
}

}
"#;
    let files = emit(&[("suite.lt", src)], "suite.lt", true);
    let tests = find(&files, "tests/test_suite.py");
    assert!(tests.contains("import lt_runtime as _lt"), "{tests}");
    assert!(tests.contains("import gen.suite as m0"), "{tests}");
    assert!(tests.contains("def test_adds() -> None:"), "{tests}");
    assert!(
        tests.contains("_lt.expect_equal(m0._lt_suite_add(1, 2), 3)"),
        "{tests}"
    );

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
                "package app {\n  import user { User }\n\n\nexport struct App {\n  user: User\n}\n}\n",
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
package a {

fn f(x: Int) -> Str {
  x.to_string()
}

}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a.py");
    // A value with a native spelling prints through `str`; the runtime `disp`
    // is still what the generated `to_display` methods call.
    assert!(module.contains("return str(x)"), "{module}");
}

#[test]
fn a_named_catch_all_arm_keeps_the_body_at_the_binding_level() {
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
    let module = find(&files, "gen/a.py");
    assert!(
        module.contains("\n        return 2"),
        "the arm body must sit at the binding's level: {module}"
    );
}

#[test]
fn float_math_and_remainder_use_the_runtime() {
    let src = r#"
package a {

export fn run(x: Float, y: Float) -> Str {
  let floor: Float = math.floor(x)
  let ceil: Float = math.ceil(x)
  let round: Float = math.round(x)
  let root: Float = math.sqrt(x)
  let power: Float = math.pow(x, y)
  `${floor + ceil + round + root + power + (x % y)}`
}

}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a.py");
    for helper in [
        "math_floor",
        "math_ceil",
        "math_round",
        "math_sqrt",
        "math_pow",
    ] {
        assert!(
            module.contains(&format!("_lt.{helper}(")),
            "missing `{helper}`: {module}"
        );
    }
    assert!(
        module.contains("_lt.frem(x, y)"),
        "float remainder must not use Python `%`: {module}"
    );
}

#[test]
fn a_lambda_parameter_shadows_an_arm_binding() {
    let src = r#"
package a {

enum E { B(Int) }

export fn run(x: Int, e: E) -> List<Int> {
  match e {
    E.B(x) => [1, 2].map(fn(x: Int) => x)
  }
}

}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a.py");
    assert!(
        module.contains("def __lambda3(x: int) -> int:\n            return x\n"),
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
package a {

struct T {
  y: Int
}

fn lt() -> Int { 1 }

export fn run() -> Str {
  T(y: 1).to_string()
}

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
package a {

struct F {
  _z: Int
  z: Int
}

fn _foo() -> Int { 1 }

fn foo() -> Int { 2 }

let _bar: Int = 1

let bar: Int = 2

export fn fns() -> Int { _foo() + foo() }

export fn binds() -> Int { _bar + bar }

export fn params(_x: Int, x: Int) -> Int { _x + x }

export fn fields() -> Int {
  let f = F(_z: 1, z: 2)
  f._z + f.z
}

}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a.py");
    for expected in [
        "def __foo() -> int:",
        "\ndef _foo() -> int:",
        "__bar = 1",
        "\n_bar = 2",
        "def _lt_a_params(_x: int, x: int) -> int:",
        "    _z: int\n    z: int\n",
        "F(_z=1, z=2)",
    ] {
        assert!(module.contains(expected), "missing `{expected}`: {module}");
    }
}

#[test]
fn a_guarded_irrefutable_struct_arm_keeps_the_fallback() {
    let src = r#"
package a {

struct P {
  x: Int
}

export fn run(p: P) -> Int {
  let y = match p {
    P { x } if x > 0 => x
  }
  y
}

}
"#;
    let files = emit(&[("a.lt", src)], "a.lt", false);
    let module = find(&files, "gen/a.py");
    assert!(
        module.contains("    if not __matched"),
        "the guarded arm must not swallow the fallback: {module}"
    );
    assert!(
        module.contains("        raise AssertionError(\"unreachable\")"),
        "an unmatched guarded arm must raise: {module}"
    );
}

#[test]
fn a_field_named_lt_cmp_is_renamed() {
    let src = r#"
package a {

struct S {
  lt_cmp: Int
}

export fn run() -> List<S> {
  [S(lt_cmp: 2), S(lt_cmp: 10)].sort()
}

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
package a {

enum E { A B }

export fn if_value(flag: Bool) -> Bool {
  let x = if flag { } else { }
  x == x
}

export fn match_value(e: E) -> Bool {
  let y = match e {
    E.A => { }
    E.B => { }
  }
  y == y
}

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
        !module.contains("__if"),
        "a Unit if must not use a value temp: {module}"
    );
}
