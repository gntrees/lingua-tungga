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
user :: package {

export Role :: enum {
  Admin
  Member(I64)
  Guest
}

export User :: struct {
  name: Utf8
  age: I64
  role: Role
}

export greet :: (u: User) -> Utf8 {
  `Hi ${u.name}, you are ${u.age}`
}

export older :: (u: User) -> Result<I64, NumError> {
  u.age + 1
}

export label :: (u: User) -> Utf8 {
  match u.role {
    Role.Admin => "admin"
    Role.Member(n) => `member-${n}`
    Role.Guest => "guest"
  }
}

export anonymous :: () -> User {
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

    let runtime = find(&files, "_lingua_rt/core.ts");
    assert!(runtime.contains("export function disp"));
    assert!(runtime.contains("BigInt.asIntN(64"));
    let list = find(&files, "_lingua_rt/list.ts");
    assert!(list.contains("export function listLen"));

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
    assert!(
        user.contains("lt.fixedAddBig(64, true, u.age, 1n)"),
        "{user}"
    );
    assert!(user.contains("export function _lt_user_anonymous(): _lt_user_User"));
    assert!(user.contains("new _lt_user_User({ name: \"?\", age: 0n, role: _lt_user_Role.Guest })"));
    assert!(user.contains("__lt_eq(other: unknown): boolean"));
    assert!(user.contains("if (!__Matched"));
    assert!(user.contains(".tag === \"Admin\""));
    assert!(user.contains("import * as lt from \"../_lingua_rt/index\";"));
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
validator :: package {
  user { User } :: import

export check :: (u: User) -> Result<User, Utf8> {
  if u.age < 0 {
    return Err("age must be >= 0")
  }
  Ok(u)
}

export describe :: (u: User) -> Utf8 {
  match check(u) {
    Ok(valid) => valid.greet()
    Err(message) => `invalid: ${message}`
  }
}

export all :: (users: List<User>) -> List<Result<User, Utf8>> {
  users.map((u) => check(u))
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
    assert!(validator.contains("lt.listMap(lt.listCopy(users"));
    assert!(validator.contains("=> _lt_validator_check(u))"));
    assert!(validator.contains("lt.unreachable()"), "{validator}");
}

#[test]
fn try_operator_returns_early() {
    let src = r#"
main :: package {

go :: (x: Option<I64>) -> Option<I64> {
  value :: x?
  Some(value)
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
main :: package {

total :: (xs: List<I64>) -> I64 {
  xs.fold(0, (acc, x) => x)
}

names :: (xs: List<Utf8>) -> Utf8 {
  xs.join(", ")
}

}
"#;
    let files = emit(&[("main.lt", src)], "main.lt");
    let main = find(&files, "src/main.ts");
    assert!(main.contains("(acc: bigint, x: bigint)"), "{main}");
    assert!(main.contains("lt.listFold("), "{main}");
    assert!(main.contains("lt.listJoin(lt.listCopy(xs"), "{main}");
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
a :: package {

f :: (x: I64) -> Utf8 {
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
a :: package {

export MaybeBox<T> :: enum {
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

}
"#;

#[test]
fn empty_collection_types_settle_before_emission() {
    // `map.empty()` is recorded before `.insert` fixes its type parameters; the
    // checker resolves the recorded type afterwards, so the emitter must never
    // print `unknown` here.
    let source = r#"
infer :: package {
  export build :: () -> Map<Utf8, I64> {
    map.empty().insert("a", 1)
  }
}
"#;
    let files = emit(&[("infer.lt", source)], "infer.lt");
    let module = find(&files, "src/infer.ts");
    assert!(module.contains("lt.mapEmpty<string, bigint>()"), "{module}");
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
guard :: package {
  export Tagged :: enum {
    Labeled(Utf8)
    Plain
  }

  export pick :: (k: I64, t: Tagged) -> Utf8 {
    match t {
      Tagged.Labeled(label) if ((_x: I64) => k)(0) == k => label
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
unit :: package {
  tick :: (x: I64) {
    y :: x
  }

  export apply :: (f: (I64)) -> I64 {
    f(1)
    0
  }

  export by_ref :: () -> I64 {
    apply(tick)
  }

  export by_lambda :: () -> I64 {
    f :: (x: I64) => tick(x)
    f(1)
    0
  }

  export by_block :: () -> I64 {
    f :: (x: I64) => { tick(x) }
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
    // names in fields, parameters, and locals and must not collapse to one
    // TypeScript identifier. Package-scope names no longer differ only by
    // underscores or case under the HIR collision rule.
    let source = r#"
names :: package {
  export Pair :: struct {
    foo: I64
    foo_: I64
  }

  export pick :: (_foo: I64, __foo: I64) -> I64 {
    if _foo == __foo { _foo } else { __foo }
  }

  count :: () -> I64 {
    1
  }

  BONUS: I64 :: 2

  export tails :: () -> I64 {
    a_1 :: 1
    a1 :: 2
    if a_1 == a1 { count() } else { BONUS }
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
    assert!(module.contains("function _count(): bigint"), "{module}");
    assert!(!module.contains("export function _count"), "{module}");
    assert!(module.contains("const _BONUS: bigint = 2n;"), "{module}");
    assert!(!module.contains("export const _BONUS"), "{module}");
}

#[test]
fn build_hides_private_declarations_and_test_output_exports_them() {
    let source = r#"
priv :: package {
  Point :: struct {
    x: I64
  }

  Kind :: enum {
    A
  }

  helper :: () -> I64 {
    1
  }

  SECRET: I64 :: 2

  export total :: (p: Point, k: Kind) -> I64 {
    if helper() < SECRET { p.x } else { 0 }
  }

  total_2 :: test {
    expect.eq(total(Point(x: 1), Kind.A), 1)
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
    assert!(module.contains("const _SECRET: bigint = 2n;"), "{module}");
    assert!(!module.contains("export const _SECRET"), "{module}");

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
        module.contains("export const _SECRET: bigint = 2n;"),
        "{module}"
    );
}

#[test]
fn a_local_named_lt_does_not_shadow_the_runtime() {
    // S6: `lt` is the runtime import, so a parameter of that name is escaped.
    let source = r#"
shadow :: package {
  export f :: (lt: I64) -> I64 {
    match lt + 1 {
      Ok(value) => value
      Err(_) => lt
    }
  }
}
"#;
    let files = emit(&[("shadow.lt", source)], "shadow.lt");
    let module = find(&files, "src/shadow.ts");
    assert!(module.contains("(lt$: bigint): bigint"), "{module}");
    assert!(
        module.contains("lt.fixedAddBig(64, true, lt$, 1n)"),
        "{module}"
    );
}

#[test]
fn a_let_may_shadow_a_parameter() {
    // S18: TypeScript rejects a `const` that repeats a parameter's name.
    let source = r#"
shadow :: package {
  export f :: (x: I64) -> I64 {
    x :: x
    x
  }
}
"#;
    let files = emit(&[("shadow.lt", source)], "shadow.lt");
    let module = find(&files, "src/shadow.ts");
    assert!(module.contains("const x_2: bigint = x;"), "{module}");
    assert!(module.contains("return x_2;"), "{module}");
}

#[test]
fn globals_are_reached_through_the_runtime() {
    // S19: a user `BigInt` or `Error` shadows the global in its own module,
    // so generated code goes through the runtime instead.
    let source = r#"
globals :: package {
  BigInt :: struct {
    x: I64
  }

  Error :: struct {
    x: I64
  }

  export size :: (xs: I64[3]) -> U64 {
    xs.len()
  }

  export pick :: (o: Option<I64>) -> I64 {
    match o {
      Some(n) => n
      None => 0
    }
  }
}
"#;
    let files = emit(&[("globals.lt", source)], "globals.lt");
    let module = find(&files, "src/globals.ts");
    assert!(module.contains("lt.intOf("), "{module}");
    assert!(module.contains("lt.unreachable()"), "{module}");
    assert!(!module.contains("BigInt(xs.length)"), "{module}");
    assert!(!module.contains("new Error("), "{module}");
}

#[test]
fn an_empty_enum_is_never() {
    // S12: an enum with no variants would emit an empty union.
    let source = r#"
empty :: package {
  export Nothing :: enum {
  }

  export count :: (value: Nothing) -> I64 {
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
fn ordering_operators_use_the_runtime() {
    // S20: raw `<` orders UTF-16 code units; the runtime orders code points
    // and keeps `NaN` unordered.
    let source = r#"
cmp :: package {
  export before :: (a: Utf8, b: Utf8) -> Bool {
    a < b
  }

  export after :: (a: Utf8, b: Utf8) -> Bool {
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
    let files = emit(
        &[(
            "a.lt",
            "a :: package {\nexport size :: (s: Utf8) -> U64 { utf8.len(s) }\n}\n",
        )],
        "a.lt",
    );
    let runtime = find(&files, "_lingua_rt/core.ts");
    let str = find(&files, "_lingua_rt/utf8.ts");
    assert!(str.contains("parsed > (1n << 63n) - 1n"), "{str}");
    assert!(
        str.contains("separator === \"\" ? [...value] : value.split(separator)"),
        "{str}"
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
shadow :: package {
  E :: enum {
    A(I64)
    B
  }

  export f :: (e: E) -> I64 {
    match e {
      E.A(x) => {
        x :: x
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
    assert!(module.contains("const x_2: bigint = x;"), "{module}");
    assert!(module.contains("return x_2;"), "{module}");
}

#[test]
fn generated_temps_do_not_collide_with_source_names() {
    // A local may be spelled like a lower-case temp; generated temps use a
    // capitalised prefix that `snake_case` cannot reach.
    let source = r#"
temps :: package {
  export f :: (o: Option<I64>) -> I64 {
    __match1: I64 :: 9
    y :: match o {
      Some(n) => n
      None => 0
    }
    __match1
  }
}
"#;
    let files = emit(&[("temps.lt", source)], "temps.lt");
    let module = find(&files, "src/temps.ts");
    assert!(module.contains("const __match1: bigint = 9n;"), "{module}");
    assert!(module.contains("const __Match2"), "{module}");
    assert!(module.contains("return __match1;"), "{module}");
}

#[test]
fn upper_snake_bindings_stay_uppercase_and_test_labels_humanise() {
    let lib = r#"
money :: package {
  export MAX_AMOUNT: I64 :: 1_000_000
  LIMIT: I64 :: 42

  export read :: () -> I64 {
    if MAX_AMOUNT == LIMIT { MAX_AMOUNT } else { LIMIT }
  }

  reads_binding :: test {
    expect.eq(MAX_AMOUNT + LIMIT, 1_000_042)
  }
}
"#;
    let app = r#"
app :: package {
  money :: import

  export total :: () -> I64 {
    money.MAX_AMOUNT
  }
}
"#;
    let files = emit(&[("money.lt", lib), ("app.lt", app)], "app.lt");
    let money = find(&files, "src/money.ts");
    assert!(
        money.contains("export const _lt_money_MAX_AMOUNT: bigint = 1000000n;"),
        "{money}"
    );
    assert!(money.contains("const _LIMIT: bigint = 42n;"), "{money}");
    assert!(!money.contains("max_amount"), "{money}");
    assert!(
        money.contains("if ((_lt_money_MAX_AMOUNT === _LIMIT))"),
        "{money}"
    );
    let app = find(&files, "src/app.ts");
    assert!(app.contains("return m1._lt_money_MAX_AMOUNT;"), "{app}");

    let with_tests = emit_with_tests(&[("money.lt", lib)], "money.lt");
    let tests = find(&with_tests, "tests/money.test.ts");
    assert!(tests.contains("it(\"reads binding\""), "{tests}");
    assert!(tests.contains("m0._lt_money_MAX_AMOUNT"), "{tests}");
}

#[test]
fn freed_keywords_escape_where_typescript_reserves_them() {
    let src = r#"
keywords :: package {
  S :: struct {
    let: I64
    class: I64
    static: I64
    self: I64
  }

  class :: (let: I64) -> I64 {
    let :: let
    let
  }

  export run :: () -> I64 {
    s :: S(let: 1, class: 2, static: 3, self: 4)
    if class(1) == s.class { class(1) } else { s.class }
  }
}
"#;
    let files = emit(&[("keywords.lt", src)], "keywords.lt");
    let module = find(&files, "src/keywords.ts");
    assert!(module.contains("readonly let$: bigint;"), "{module}");
    assert!(module.contains("readonly class$: bigint;"), "{module}");
    assert!(module.contains("readonly static$: bigint;"), "{module}");
    assert!(module.contains("readonly self: bigint;"), "{module}");
    assert!(
        module.contains("function _class$(let$: bigint): bigint"),
        "{module}"
    );
    assert!(module.contains("const let$_2: bigint = let$;"), "{module}");
}
