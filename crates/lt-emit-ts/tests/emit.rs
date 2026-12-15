use std::path::PathBuf;

use lt_emit_ts::{emit_package, emit_package_with_tests, EmittedFile};
use lt_hir::{check_entries, MapLoader};
use lt_ir::{lower_program, IrProgram};

fn lower(files: &[(&str, &str)], entry: &str) -> IrProgram {
    let mut loader = MapLoader::new();
    for (path, source) in files {
        loader.add(path, source);
    }
    let checked = check_entries(&[PathBuf::from(entry)], &mut loader);
    assert!(checked.is_ok(), "type errors: {:#?}", checked.diagnostics);

    let names = checked
        .program
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();

    let (ir, diagnostics) = lower_program(&checked.program, &checked.types, names);
    assert!(diagnostics.is_empty(), "lowering errors: {diagnostics:#?}");
    ir
}

fn emit(files: &[(&str, &str)], entry: &str) -> Vec<EmittedFile> {
    emit_package(&lower(files, entry))
}

fn emit_with_tests(files: &[(&str, &str)], entry: &str) -> Vec<EmittedFile> {
    emit_package_with_tests(&lower(files, entry))
}

fn find<'a>(files: &'a [EmittedFile], path: &str) -> &'a str {
    files
        .iter()
        .find(|file| file.path == std::path::Path::new(path))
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
  `Hi ${u.name}, you are ${u.age}`
}

export fn older(u: User) -> Int {
  u.age + 1
}

export fn label(u: User) -> Str {
  match u.role {
    Role.Admin => "admin"
    Role.Member(n) => `member-${n}`
    Role.Guest => "guest"
  }
}

export fn anonymous() -> User {
  User(name: "?", age: 0, role: Role.Guest)
}

}
"#;

#[test]
fn emits_a_typed_package() {
    let files = emit(&[("user.lt", USER)], "user.lt");
    assert!(files
        .iter()
        .any(|f| f.path == std::path::Path::new("package.json")));
    assert!(files
        .iter()
        .any(|f| f.path == std::path::Path::new("tsconfig.json")));
    assert!(files
        .iter()
        .any(|f| f.path == std::path::Path::new("src/user.ts")));

    let runtime = find(&files, "_lingua_rt.ts");
    assert!(runtime.contains("export function disp"));
    assert!(runtime.contains("export class LList"));
    assert!(runtime.contains("BigInt.asIntN(64"));

    let user = find(&files, "src/user.ts");
    assert!(user.contains("export type _lt_user_Role ="));
    assert!(user.contains("export const _lt_user_Role = {"));
    assert!(user.contains(
        "  Admin: { tag: \"Admin\", values: [], __lt_meta: _lt_user_Role_variant.Admin, toString(): string { return this.__lt_meta.display(this); } } as _lt_user_Role,"
    ));
    assert!(user.contains("  Member: (_0: bigint): _lt_user_Role =>"));
    assert!(user.contains("__lt_meta: _lt_user_Role_variant.Member"));
    assert!(!user.contains("Role_display"));
    assert!(user.contains("export class _lt_user_User"));
    assert!(user.contains("readonly age: bigint;"));
    assert!(user.contains("export function _lt_user_greet(u: _lt_user_User): string"));
    assert!(user.contains("lt.iadd(u.age, 1n)"), "{user}");
    assert!(user.contains("export function _lt_user_anonymous(): _lt_user_User"));
    assert!(user.contains("new _lt_user_User({ name: \"?\", age: 0n, role: _lt_user_Role.Guest })"));
    assert!(user.contains("__lt_eq(other: unknown): boolean"));
    assert!(user.contains("if (!__Matched"));
    assert!(user.contains(".tag === \"Admin\""));
    assert!(user.contains("import * as lt from \"../_lingua_rt\";"));
}

#[test]
fn imports_between_modules_are_relative() {
    let files = emit(
        &[("user.lt", USER), ("validator.lt", VALIDATOR)],
        "validator.lt",
    );
    let validator = find(&files, "src/validator.ts");
    assert!(
        validator.contains("import * as m1 from \"./user\";"),
        "{validator}"
    );
    assert!(validator.contains("export function _lt_validator_check(u: m1._lt_user_User)"));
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
fn option_and_result_use_runtime_tags() {
    let files = emit(
        &[("user.lt", USER), ("validator.lt", VALIDATOR)],
        "validator.lt",
    );
    let validator = find(&files, "src/validator.ts");
    assert!(
        validator.contains("return lt.Err(\"age must be >= 0\");"),
        "{validator}"
    );
    assert!(validator.contains(".tag === \"ok\""), "{validator}");
    assert!(validator.contains(".tag === \"err\""), "{validator}");
    assert!(
        validator.contains("return m1._lt_user_greet(valid);"),
        "{validator}"
    );
    assert!(validator.contains("users.map((u: m1._lt_user_User)"));
    assert!(validator.contains("=> _lt_validator_check(u))"));
    assert!(validator.contains("lt.unreachable()"), "{validator}");
}

#[test]
fn try_operator_returns_early() {
    let src = r#"
package main {

fn go(x: Option<Int>) -> Option<Int> {
  let value = x?
  Some(value + 1)
}

}
"#;
    let files = emit(&[("main.lt", src)], "main.lt");
    let main = find(&files, "src/main.ts");
    assert!(
        main.contains("if (__Try1.tag === \"none\") return __Try1;"),
        "{main}"
    );
    assert!(main.contains("__Try1.values[0]"), "{main}");
}

#[test]
fn errors_and_lists_render() {
    let src = r#"
package main {

fn total(xs: List<Int>) -> Int {
  xs.fold(0, fn(acc, x) => acc + x)
}

fn names(xs: List<Str>) -> Str {
  xs.join(", ")
}

}
"#;
    let files = emit(&[("main.lt", src)], "main.lt");
    let main = find(&files, "src/main.ts");
    assert!(
        main.contains("(acc: bigint, x: bigint)") && main.contains("lt.iadd(acc, x)"),
        "{main}"
    );
    assert!(main.contains("xs.join(\", \")"), "{main}");
}

#[test]
fn emission_is_deterministic() {
    let first = emit(&[("user.lt", USER)], "user.lt");
    let second = emit(&[("user.lt", USER)], "user.lt");
    assert_eq!(
        first.iter().map(|f| f.path.clone()).collect::<Vec<_>>(),
        second.iter().map(|f| f.path.clone()).collect::<Vec<_>>()
    );
    for (left, right) in first.iter().zip(second.iter()) {
        assert_eq!(left.contents, right.contents);
    }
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
    let files = emit(&[("a.lt", src)], "a.lt");
    let module = find(&files, "src/a.ts");
    // A value with a native spelling prints through `String`; the runtime
    // `disp` is still what the generated `__lt_to_string` methods call.
    assert!(module.contains("return String(x);"), "{module}");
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
fn empty_collection_types_settle_before_emission() {
    // `map.empty()` is recorded before `.insert` fixes its type parameters; the
    // checker resolves the recorded type afterwards, so the emitter must never
    // print `unknown` here.
    let source = r#"
package infer {
  export fn build() -> Map<Str, Int> {
    map.empty().insert("a", 1)
  }
}
"#;
    let files = emit(&[("infer.lt", source)], "infer.lt");
    let module = find(&files, "src/infer.ts");
    assert!(
        module.contains("lt.LMap.empty<string, bigint>()"),
        "{module}"
    );
    assert!(!module.contains("unknown"), "{module}");
}

#[test]
fn generic_enum_nullary_variant_is_not_generic() {
    let files = emit(&[("a.lt", GENERIC_ENUM)], "a.lt");
    let module = find(&files, "src/a.ts");
    assert!(
        module.contains("Empty: { tag: \"Empty\", values: [], __lt_meta: _lt_a_MaybeBox_variant.Empty, toString(): string { return this.__lt_meta.display(this); } } as _lt_a_MaybeBox<never>"),
        "{module}"
    );
    assert!(!module.contains("_lt_a_MaybeBox_Empty<T>"), "{module}");
    assert!(
        module.contains("Value: <T>(_0: T): _lt_a_MaybeBox<T> =>"),
        "{module}"
    );
}

#[test]
fn a_guard_lambda_snapshot_is_declared_before_the_match() {
    // A lambda in a guard snapshots its captures; that declaration belongs
    // before the guard, not in the next arm's body.
    let source = r#"
package guard {
  export enum Tagged {
    Labeled(Str)
    Plain
  }

  export fn pick(k: Int, t: Tagged) -> Str {
    match t {
      Tagged.Labeled(label) if (fn(_x: Int) => k + 1)(0) == k + 1 => label
      Tagged.Labeled(other) => other
      Tagged.Plain => "plain"
    }
  }
}
"#;
    let files = emit(&[("guard.lt", source)], "guard.lt");
    let module = find(&files, "src/guard.ts");
    let snapshot = module
        .find("let __capture1: bigint = k;")
        .unwrap_or_else(|| panic!("missing guard capture:\n{module}"));
    let scrutinee = module
        .find("const __Match")
        .unwrap_or_else(|| panic!("missing match scrutinee:\n{module}"));
    assert!(
        snapshot < scrutinee,
        "capture declared after the match:\n{module}"
    );
    assert_eq!(
        module.matches("let __capture1: bigint = k;").count(),
        1,
        "{module}"
    );
}

#[test]
fn unit_functions_and_lambdas_use_void() {
    // S4/S22: a Unit-returning declaration, function value and lambda must all
    // agree, so a block body without an explicit return and a Unit function
    // passed as a value both type-check.
    let source = r#"
package unit {
  fn tick(x: Int) {
    let y = x + 1
  }

  export fn apply(f: fn(Int)) -> Int {
    f(1)
    0
  }

  export fn by_ref() -> Int {
    apply(tick)
  }

  export fn by_lambda() -> Int {
    let f = fn(x: Int) => tick(x)
    f(1)
    0
  }

  export fn by_block() -> Int {
    let f = fn(x: Int) => { tick(x) }
    f(1)
    0
  }
}
"#;
    let files = emit(&[("unit.lt", source)], "unit.lt");
    let module = find(&files, "src/unit.ts");
    assert!(module.contains("(_p0: bigint) => void"), "{module}");
    assert!(module.contains("(x: bigint): void => _tick(x)"), "{module}");
    assert!(module.contains("return _tick(x);"), "{module}");
    assert!(!module.contains("lt.Unit"), "{module}");
}

#[test]
fn distinct_spellings_stay_distinct() {
    // S17: `foo`/`foo_`, `_foo`/`__foo` and `a_1`/`a1` are different source
    // names and must not collapse to one TypeScript identifier.
    let source = r#"
package names {
  export struct Pair {
    foo: Int
    foo_: Int
  }

  export fn pick(_foo: Int, __foo: Int) -> Int {
    _foo + __foo
  }

  fn foo() -> Int {
    1
  }

  let foo_: Int = 2

  export fn tails() -> Int {
    let a_1 = 1
    let a1 = 2
    a_1 + a1 + foo() + foo_
  }
}
"#;
    let files = emit(&[("names.lt", source)], "names.lt");
    let module = find(&files, "src/names.ts");
    assert!(module.contains("readonly foo: bigint;"), "{module}");
    assert!(module.contains("readonly foo_: bigint;"), "{module}");
    assert!(module.contains("(_foo: bigint, __foo: bigint)"), "{module}");
    assert!(module.contains("const a_1: bigint = 1n;"), "{module}");
    assert!(module.contains("const a1: bigint = 2n;"), "{module}");
    assert!(module.contains("function _foo(): bigint"), "{module}");
    assert!(!module.contains("export function _foo"), "{module}");
    assert!(module.contains("const _foo_: bigint = 2n;"), "{module}");
    assert!(!module.contains("export const _foo_"), "{module}");
}

#[test]
fn build_hides_private_declarations_and_test_output_exports_them() {
    let source = r#"
package priv {
  struct Point {
    x: Int
  }

  enum Kind {
    A
  }

  fn helper() -> Int {
    1
  }

  let secret: Int = 2

  export fn total(p: Point, k: Kind) -> Int {
    helper() + secret + p.x
  }

  test "total" {
    expect.eq(total(Point(x: 1), Kind.A), 4)
  }
}
"#;
    let build = emit(&[("priv.lt", source)], "priv.lt");
    let module = find(&build, "src/priv.ts");
    assert!(module.contains("class Point {"), "{module}");
    assert!(!module.contains("export class Point"), "{module}");
    assert!(module.contains("type Kind ="), "{module}");
    assert!(!module.contains("export type Kind"), "{module}");
    assert!(module.contains("const Kind = {"), "{module}");
    assert!(!module.contains("export const Kind"), "{module}");
    assert!(module.contains("function _helper(): bigint"), "{module}");
    assert!(!module.contains("export function _helper"), "{module}");
    assert!(module.contains("const _secret: bigint = 2n;"), "{module}");
    assert!(!module.contains("export const _secret"), "{module}");

    let test = emit_with_tests(&[("priv.lt", source)], "priv.lt");
    let module = find(&test, "src/priv.ts");
    assert!(module.contains("export class Point {"), "{module}");
    assert!(module.contains("export type Kind ="), "{module}");
    assert!(module.contains("export const Kind = {"), "{module}");
    assert!(
        module.contains("export function _helper(): bigint"),
        "{module}"
    );
    assert!(
        module.contains("export const _secret: bigint = 2n;"),
        "{module}"
    );
}

#[test]
fn a_local_named_lt_does_not_shadow_the_runtime() {
    // S6: `lt` is the runtime import, so a parameter of that name is escaped.
    let source = r#"
package shadow {
  export fn f(lt: Int) -> Int {
    lt + 1
  }
}
"#;
    let files = emit(&[("shadow.lt", source)], "shadow.lt");
    let module = find(&files, "src/shadow.ts");
    assert!(module.contains("(lt$: bigint): bigint"), "{module}");
    assert!(module.contains("lt.iadd(lt$, 1n)"), "{module}");
}

#[test]
fn a_let_may_shadow_a_parameter() {
    // S18: TypeScript rejects a `const` that repeats a parameter's name.
    let source = r#"
package shadow {
  export fn f(x: Int) -> Int {
    let x = x + 1
    x
  }
}
"#;
    let files = emit(&[("shadow.lt", source)], "shadow.lt");
    let module = find(&files, "src/shadow.ts");
    assert!(
        module.contains("const x_2: bigint = lt.iadd(x, 1n);"),
        "{module}"
    );
    assert!(module.contains("return x_2;"), "{module}");
}

#[test]
fn globals_are_reached_through_the_runtime() {
    // S19: a user `Math`, `BigInt` or `Error` shadows the global in its own
    // module, so generated code goes through the runtime instead.
    let source = r#"
package globals {
  struct Math {
    x: Int
  }

  struct BigInt {
    x: Int
  }

  struct Error {
    x: Int
  }

  export fn rounded() -> Float {
    math.round(1.5)
  }

  export fn size(xs: Int[3]) -> Int {
    xs.len()
  }

  export fn pick(o: Option<Int>) -> Int {
    match o {
      Some(n) => n
      None => 0
    }
  }
}
"#;
    let files = emit(&[("globals.lt", source)], "globals.lt");
    let module = find(&files, "src/globals.ts");
    assert!(module.contains("lt.mathRound(1.5)"), "{module}");
    assert!(module.contains("lt.intOf(xs.length)"), "{module}");
    assert!(module.contains("lt.unreachable()"), "{module}");
    assert!(!module.contains("Math.round"), "{module}");
    assert!(!module.contains("BigInt(xs.length)"), "{module}");
    assert!(!module.contains("new Error("), "{module}");
}

#[test]
fn an_empty_enum_is_never() {
    // S12: an enum with no variants would emit an empty union.
    let source = r#"
package empty {
  export enum Nothing {
  }

  export fn count(value: Nothing) -> Int {
    match value {
    }
  }
}
"#;
    let files = emit(&[("empty.lt", source)], "empty.lt");
    let module = find(&files, "src/empty.ts");
    assert!(
        module.contains("export type _lt_empty_Nothing = never;"),
        "{module}"
    );
    assert!(
        module.contains("export const _lt_empty_Nothing = {} as const;"),
        "{module}"
    );
}

#[test]
fn an_overflowing_float_literal_is_infinity() {
    // S8: `{:.1}` would print `inf`, which is not a TypeScript identifier.
    let source = r#"
package big {
  export fn huge() -> Float {
    1.0e400
  }
}
"#;
    let files = emit(&[("big.lt", source)], "big.lt");
    let module = find(&files, "src/big.ts");
    assert!(module.contains("return Infinity;"), "{module}");
    assert!(!module.contains("return inf;"), "{module}");
}

#[test]
fn ordering_operators_use_the_runtime() {
    // S20: raw `<` orders UTF-16 code units; the runtime orders code points
    // and keeps `NaN` unordered.
    let source = r#"
package cmp {
  export fn before(a: Str, b: Str) -> Bool {
    a < b
  }

  export fn after(a: Str, b: Str) -> Bool {
    a >= b
  }
}
"#;
    let files = emit(&[("cmp.lt", source)], "cmp.lt");
    let module = find(&files, "src/cmp.ts");
    assert!(module.contains("lt.order(a, b) < 0"), "{module}");
    assert!(module.contains("lt.order(a, b) >= 0"), "{module}");
}

#[test]
fn runtime_helpers_cover_the_audit_edges() {
    // S7, S9/S21, S10, S11 and S20 live in the inlined runtime.
    let files = emit(&[("a.lt", "package a {\n}\n")], "a.lt");
    let runtime = find(&files, "_lingua_rt.ts");
    assert!(runtime.contains("parsed > (1n << 63n) - 1n"), "{runtime}");
    assert!(runtime.contains("const DECIMAL_FLOAT ="), "{runtime}");
    assert!(
        runtime.contains("separator === \"\" ? [...value] : value.split(separator)"),
        "{runtime}"
    );
    assert!(
        runtime.contains("function floatText(value: number): string"),
        "{runtime}"
    );
    assert!(
        runtime.contains("export function strCmp(left: string, right: string): number"),
        "{runtime}"
    );
    assert!(
        runtime.contains("export function order(a: unknown, b: unknown): number"),
        "{runtime}"
    );
}

#[test]
fn a_let_may_shadow_a_match_binding() {
    // The pattern binding and a `let` of the same name in the arm body need
    // distinct TypeScript declarations, and the body reads the `let`.
    let source = r#"
package shadow {
  enum E {
    A(Int)
    B
  }

  export fn f(e: E) -> Int {
    match e {
      E.A(x) => {
        let x = x + 1
        x
      }
      E.B => 0
    }
  }
}
"#;
    let files = emit(&[("shadow.lt", source)], "shadow.lt");
    let module = find(&files, "src/shadow.ts");
    assert!(module.contains("const x: bigint = __Match"), "{module}");
    assert!(
        module.contains("const x_2: bigint = lt.iadd(x, 1n);"),
        "{module}"
    );
    assert!(module.contains("return x_2;"), "{module}");
}

#[test]
fn generated_temps_do_not_collide_with_source_names() {
    // A local may be spelled like a lower-case temp; generated temps use a
    // capitalised prefix that `snake_case` cannot reach.
    let source = r#"
package temps {
  export fn f(o: Option<Int>) -> Int {
    let __match1 = 9
    let y = match o {
      Some(n) => n
      None => 0
    }
    __match1 + y
  }
}
"#;
    let files = emit(&[("temps.lt", source)], "temps.lt");
    let module = find(&files, "src/temps.ts");
    assert!(module.contains("const __match1: bigint = 9n;"), "{module}");
    assert!(module.contains("const __Match2"), "{module}");
    assert!(module.contains("lt.iadd(__match1, y)"), "{module}");
}
