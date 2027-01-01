use std::path::{Path, PathBuf};
use std::process::Command;

use lt_emit_ts::{emit_package, emit_package_with_tests, emit_usage, EmittedFile};
use lt_hir::{check_entries, BoundaryMode, DecimalWidth, MapLoader, TextType, Ty};
use lt_ir::{lower_program, Builtin, IrBlock, IrExpr, IrFn, IrModule, IrParam, IrProgram, IrStmt};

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

const ALL_RUNTIME: &[(&str, &str)] = &[
    ("core", lt_emit_ts::RUNTIME_CORE),
    ("option", lt_emit_ts::RUNTIME_OPTION),
    ("result", lt_emit_ts::RUNTIME_RESULT),
    ("utf8", lt_emit_ts::RUNTIME_UTF8),
    ("bytes", lt_emit_ts::RUNTIME_BYTES),
    ("decimal", lt_emit_ts::RUNTIME_DECIMAL),
    ("num", lt_emit_ts::RUNTIME_NUM),
    ("list", lt_emit_ts::RUNTIME_LIST),
    ("set", lt_emit_ts::RUNTIME_SET),
    ("map", lt_emit_ts::RUNTIME_MAP),
    ("dict", lt_emit_ts::RUNTIME_DICT),
    ("json", lt_emit_ts::RUNTIME_JSON),
    ("json_number", lt_emit_ts::RUNTIME_JSON_NUMBER),
    ("ord", lt_emit_ts::RUNTIME_ORD),
    ("expect", lt_emit_ts::RUNTIME_EXPECT),
];

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-emit-ts-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let dir = std::env::temp_dir().join(unique);
    std::fs::create_dir_all(&dir).unwrap();
    dir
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
  `Hi ${u.name}, you are ${u.age}`
}

older :: (u: User) -> Result<I64, NumError> {
  u.age + 1
}

label :: (u: User) -> Utf8 {
  match u.role {
    Role.Admin => "admin"
    Role.Member(n) => `member-${n}`
    Role.Guest => "guest"
  }
}

anonymous :: () -> User {
  User(name: "?", age: 0, role: Role.Guest)
}

  expose { Role, User, anonymous, greet, label, older }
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
    assert!(user.contains("  Member: (value0: bigint): _lt_user_Role =>"));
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
    assert!(
        user.contains("if (matchValue.tag === \"Admin\") {"),
        "{user}"
    );
    assert!(!user.contains("let matched"), "{user}");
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
    assert!(
        validator.contains("if (matchValue.tag === \"ok\") {"),
        "{validator}"
    );
    assert!(validator.contains("} else {"), "{validator}");
    assert!(!validator.contains(".tag === \"err\""), "{validator}");
    assert!(
        validator.contains("const valid: m1._lt_user_User = matchValue.values[0];"),
        "{validator}"
    );
    assert!(
        validator.contains("return m1._lt_user_greet(valid);"),
        "{validator}"
    );
    assert!(validator.contains("lt.listMap(users"));
    assert!(validator.contains("=> _lt_validator_check(u))"));
    assert!(!validator.contains("let matched"), "{validator}");
    assert!(!validator.contains("lt.unreachable()"), "{validator}");
}

#[test]
fn unguarded_simple_result_match_emits_compact_if_else() {
    let source = r#"
compact :: package {
  unwrap_or :: (r: Result<I64, NumError>) -> I64 {
    match r {
      Ok(value) => value
      Err(_) => 0
    }
  }

  expose { unwrap_or }
}
"#;
    let files = emit(&[("compact.lt", source)], "compact.lt");
    let module = find(&files, "src/compact.ts");
    assert!(module.contains("const matchValue = r;"), "{module}");
    assert!(
        module.contains("if (matchValue.tag === \"ok\") {"),
        "{module}"
    );
    assert!(
        module.contains("const value: bigint = matchValue.values[0];"),
        "{module}"
    );
    assert!(module.contains("} else {"), "{module}");
    assert!(!module.contains("let matched"), "{module}");
    assert!(!module.contains("matched = true"), "{module}");
    assert!(!module.contains("lt.unreachable()"), "{module}");
}

#[test]
fn guarded_match_keeps_the_matched_flag_path() {
    let source = r#"
guarded :: package {
  classify :: (o: Option<I64>) -> I64 {
    match o {
      Some(n) if n > 0 => n
      Some(_) => 0
      None => -1
    }
  }

  expose { classify }
}
"#;
    let files = emit(&[("guarded.lt", source)], "guarded.lt");
    let module = find(&files, "src/guarded.ts");
    assert!(module.contains("let matched = false;"), "{module}");
    assert!(
        module.contains("if (!matched && matchValue.tag === \"some\") {"),
        "{module}"
    );
    assert!(module.contains("if (!matched) {"), "{module}");
    assert!(module.contains("lt.unreachable();"), "{module}");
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
        main.contains("if (tryValue.tag === \"none\") return tryValue;"),
        "{main}"
    );
    assert!(main.contains("tryValue.values[0]"), "{main}");
}

#[test]
fn errors_and_lists_render() {
    let src = r#"
main :: package {
  list { List } :: use "std"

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
    assert!(main.contains("lt.listJoin(xs"), "{main}");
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
  display { to_string } :: use "std"

f :: (x: I64) -> Utf8 {
  x.to_string()
}

}
"#;
    let files = emit(&[("a.lt", src)], "a.lt");
    let module = find(&files, "src/a.ts");
    // A value with a native spelling prints through `String`; the runtime
    // `disp` is still what the generated `__lt_to_string` methods call.
    assert!(module.contains("return lt.strOf(x);"), "{module}");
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
fn empty_collection_types_settle_before_emission() {
    // `map.empty()` is recorded before `.insert` fixes its type parameters; the
    // checker resolves the recorded type afterwards, so the emitter must never
    // print `unknown` here.
    let source = r#"
infer :: package {
  map { Map } :: use "std"

  build :: () -> Map<Utf8, I64> {
    map.empty().insert("a", 1)
  }

  expose { build }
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
        module.contains("Value: <T>(value0: T): _lt_a_MaybeBox<T> =>"),
        "{module}"
    );
}

#[test]
fn a_guard_lambda_snapshot_is_declared_inside_the_guard_after_scrutinee() {
    // A lambda in a guard snapshots its captures when the guard runs, after
    // the scrutinee and before the guard test, not in the next arm's body.
    let source = r#"
guard :: package {
  Tagged :: enum {
    Labeled(Utf8)
    Plain
  }

  pick :: (k: I64, t: Tagged) -> Utf8 {
    match t {
      Tagged.Labeled(label) if ((_x: I64) => k)(0) == k => label
      Tagged.Labeled(other) => other
      Tagged.Plain => "plain"
    }
  }

  expose { Tagged, pick }
}
"#;
    let files = emit(&[("guard.lt", source)], "guard.lt");
    let module = find(&files, "src/guard.ts");
    let snapshot = module
        .find("let capturedValue: bigint = k;")
        .unwrap_or_else(|| panic!("missing guard capture:\n{module}"));
    let scrutinee = module
        .find("const matchValue")
        .unwrap_or_else(|| panic!("missing match scrutinee:\n{module}"));
    assert!(
        snapshot > scrutinee,
        "capture must run after the scrutinee, inside the guard:\n{module}"
    );
    assert_eq!(
        module.matches("let capturedValue: bigint = k;").count(),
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

  apply :: (f: (I64)) -> I64 {
    f(1)
    0
  }

  by_ref :: () -> I64 {
    apply(tick)
  }

  by_lambda :: () -> I64 {
    f :: (x: I64) => tick(x)
    f(1)
    0
  }

  by_block :: () -> I64 {
    f :: (x: I64) => { tick(x) }
    f(1)
    0
  }

  expose { apply, by_block, by_lambda, by_ref }
}
"#;
    let files = emit(&[("unit.lt", source)], "unit.lt");
    let module = find(&files, "src/unit.ts");
    assert!(module.contains("(param0: bigint) => void"), "{module}");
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
  Record :: struct {
    foo: I64
    foo_: I64
  }

  pick :: (_foo: I64, __foo: I64) -> I64 {
    if _foo == __foo { _foo } else { __foo }
  }

  count :: () -> I64 {
    1
  }

  BONUS: I64 :: 2

  tails :: () -> I64 {
    a_1 :: 1
    a1 :: 2
    if a_1 == a1 { count() } else { BONUS }
  }

  expose { Record, pick, tails }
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
  expect :: use "std"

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

  total :: (p: Point, k: Kind) -> I64 {
    if helper() < SECRET { p.x } else { 0 }
  }

  total_2 :: test {
    expect.eq(total(Point(x: 1), Kind.A), 1)
  }

  expose { total }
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
  f :: (lt: I64) -> I64 {
    match lt + 1 {
      Ok(value) => value
      Err(_) => lt
    }
  }

  expose { f }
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
  f :: (x: I64) -> I64 {
    x :: x
    x
  }

  expose { f }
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
  array { len } :: use "std"

  BigInt :: struct {
    x: I64
  }

  Error :: struct {
    x: I64
  }

  size :: (xs: I64[3]) -> U64 {
    xs.len()
  }

  pick :: (o: Option<I64>) -> I64 {
    match o {
      Some(n) => n
      None => 0
    }
  }

  expose { pick, size }
}
"#;
    let files = emit(&[("globals.lt", source)], "globals.lt");
    let module = find(&files, "src/globals.ts");
    assert!(module.contains("lt.intOf("), "{module}");
    assert!(
        module.contains("if (matchValue.tag === \"some\") {"),
        "{module}"
    );
    assert!(!module.contains("let matched"), "{module}");
    assert!(!module.contains("lt.unreachable()"), "{module}");
    assert!(!module.contains("BigInt(xs.length)"), "{module}");
    assert!(!module.contains("new Error("), "{module}");
}

#[test]
fn an_empty_enum_is_never() {
    // S12: an enum with no variants would emit an empty union.
    let source = r#"
empty :: package {
  Nothing :: enum {
  }

  count :: (value: Nothing) -> I64 {
    match value {
    }
  }

  expose { Nothing, count }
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
  before :: (a: Utf8, b: Utf8) -> Bool {
    a < b
  }

  after :: (a: Utf8, b: Utf8) -> Bool {
    a >= b
  }

  expose { after, before }
}
"#;
    let files = emit(&[("cmp.lt", source)], "cmp.lt");
    let module = find(&files, "src/cmp.ts");
    assert!(module.contains("lt.order(a, b) < 0"), "{module}");
    assert!(module.contains("lt.order(a, b) >= 0"), "{module}");
}

#[test]
fn runtime_type_only_imports_use_import_type() {
    for (file, source) in ALL_RUNTIME {
        for line in source.lines() {
            let Some(rest) = line.strip_prefix("import {") else {
                continue;
            };
            let names = rest.split('}').next().unwrap_or("");
            for name in names.split(',') {
                let name = name.trim();
                assert!(
                    !matches!(
                        name,
                        "Opt"
                            | "Res"
                            | "VariantMeta"
                            | "Unit"
                            | "Displayable"
                            | "JsonNumber"
                            | "ValueFactory"
                            | "TextKind"
                            | "Endian"
                    ),
                    "{file}.ts imports type-only `{name}` as a value: {line}"
                );
            }
        }
    }

    let files = emit(
        &[("user.lt", USER), ("validator.lt", VALIDATOR)],
        "validator.lt",
    );
    let option = find(&files, "_lingua_rt/option.ts");
    assert!(
        option.contains("import { disp, order } from \"./core\";\nimport type { Opt, Res, VariantMeta } from \"./core\";"),
        "{option}"
    );
    let result = find(&files, "_lingua_rt/result.ts");
    assert!(
        result.contains("import { disp, order } from \"./core\";\nimport type { Res, VariantMeta } from \"./core\";"),
        "{result}"
    );
}

#[test]
fn generated_package_typechecks_with_verbatim_module_syntax() {
    let files = emit(
        &[("user.lt", USER), ("validator.lt", VALIDATOR)],
        "validator.lt",
    );
    let dir = temp_dir("verbatim");
    for file in &files {
        let path = dir.join(&file.path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, &file.contents).unwrap();
    }

    // Exercise every runtime module, not only the domains this fixture selects.
    for (name, source) in ALL_RUNTIME {
        let path = dir.join("_lingua_rt").join(format!("{name}.ts"));
        std::fs::write(&path, source).unwrap();
    }
    let mut index = String::from("// Generated by Lingua Tungga. Do not edit by hand.\n");
    for (name, _) in ALL_RUNTIME {
        index.push_str(&format!("export * from \"./{name}\";\n"));
    }
    std::fs::write(dir.join("_lingua_rt/index.ts"), index).unwrap();

    let tsconfig = find(&files, "tsconfig.json");
    assert!(
        tsconfig.contains("\"verbatimModuleSyntax\": true"),
        "{tsconfig}"
    );

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tsc = root.join("site/node_modules/.bin/tsc");
    if tsc.is_file() {
        let output = Command::new(&tsc)
            .args(["-p", "tsconfig.json", "--noEmit"])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "generated TS package did not typecheck under verbatimModuleSyntax:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn runtime_helpers_cover_the_audit_edges() {
    // S7, S9/S21, S10, S11 and S20 live in the inlined runtime.
    let files = emit(
        &[(
            "a.lt",
            "a :: package {\n  utf8 :: use \"std\"\nsize :: (s: Utf8) -> U64 { utf8.len(s) }\n\n  expose { size }\n}\n",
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

  f :: (e: E) -> I64 {
    match e {
      E.A(x) => {
        x :: x
        x
      }
      E.B => 0
    }
  }

  expose { f }
}
"#;
    let files = emit(&[("shadow.lt", source)], "shadow.lt");
    let module = find(&files, "src/shadow.ts");
    assert!(module.contains("const x: bigint = matchValue"), "{module}");
    assert!(module.contains("const x_2: bigint = x;"), "{module}");
    assert!(module.contains("return x_2;"), "{module}");
}

#[test]
fn generated_temps_do_not_collide_with_source_names() {
    // Generated temps use readable names, but a source binding with that
    // spelling wins: `match_value` camelCases to `matchValue`, so the match
    // scrutinee takes `matchValue_2`. Suffixes restart in the next function.
    let source = r#"
temps :: package {
  f :: (o: Option<I64>) -> I64 {
    __match1: I64 :: 9
    y :: match o {
      Some(n) => n
      None => 0
    }
    __match1
  }

  g :: (p: Option<I64>) -> I64 {
    match_value: I64 :: 9
    match p {
      Some(n) => n
      None => match_value
    }
  }

  expose { f, g }
}
"#;
    let files = emit(&[("temps.lt", source)], "temps.lt");
    let module = find(&files, "src/temps.ts");
    assert!(module.contains("const __match1: bigint = 9n;"), "{module}");
    assert!(module.contains("let matchValue!: bigint;"), "{module}");
    assert!(module.contains("const matchValue_2 = o;"), "{module}");
    assert!(module.contains("return __match1;"), "{module}");
    assert!(
        module.contains("const matchValue: bigint = 9n;"),
        "{module}"
    );
    assert!(module.contains("const matchValue_2 = p;"), "{module}");
}

#[test]
fn upper_snake_bindings_stay_uppercase_and_test_labels_humanise() {
    let lib = r#"
money :: package {
  expect :: use "std"

  MAX_AMOUNT: I64 :: 1_000_000
  LIMIT: I64 :: 42

  read :: () -> I64 {
    if MAX_AMOUNT == LIMIT { MAX_AMOUNT } else { LIMIT }
  }

  reads_binding :: test {
    expect.eq(MAX_AMOUNT + LIMIT, 1_000_042)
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

  run :: () -> I64 {
    s :: S(let: 1, class: 2, static: 3, self: 4)
    if class(1) == s.class { class(1) } else { s.class }
  }

  expose { run }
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

fn ir_fn(name: &str, params: Vec<(&str, Ty)>, ret: Ty, expr: IrExpr) -> IrFn {
    IrFn {
        name: name.to_string(),
        is_export: true,
        is_api: false,
        is_abi: false,
        is_native: false,
        boundary: BoundaryMode::Convert,
        generics: Vec::new(),
        params: params
            .into_iter()
            .map(|(name, ty)| IrParam {
                name: name.to_string(),
                ty,
            })
            .collect(),
        ret: ret.clone(),
        body: IrBlock {
            stmts: vec![IrStmt::Return(Some(expr))],
            ty: ret,
        },
        is_receiver: false,
    }
}

fn ir_builtin(kind: Builtin, recv: &str, recv_ty: Ty, args: Vec<IrExpr>, ty: Ty) -> IrExpr {
    IrExpr::Builtin {
        kind,
        receiver: Box::new(IrExpr::Var(recv.to_string())),
        recv_ty,
        args,
        ty,
    }
}

fn ir_module(name: &str, functions: Vec<IrFn>) -> IrProgram {
    IrProgram {
        modules: vec![IrModule {
            id: 0,
            name: name.to_string(),
            is_root: true,
            is_stdlib: false,
            is_prelude: false,
            is_native: false,
            native_impl_entry: None,
            structs: Vec::new(),
            enums: Vec::new(),
            handles: Vec::new(),
            functions,
            bindings: Vec::new(),
            tests: Vec::new(),
            refines: Vec::new(),
            capture_snapshots: Vec::new(),
        }],
        names: vec![name.to_string()],
    }
}

#[test]
fn legacy_str_receivers_select_and_use_the_text_runtime_helpers() {
    let str_ty = Ty::Str;
    let int_ty = Ty::Int;
    let list_str = Ty::list(Ty::Str);
    let opt_str = Ty::option(Ty::Str);
    let opt_int = Ty::option(Ty::Int);
    let functions = vec![
        ir_fn(
            "len",
            vec![("s", str_ty.clone())],
            int_ty.clone(),
            ir_builtin(
                Builtin::StrLen,
                "s",
                str_ty.clone(),
                Vec::new(),
                int_ty.clone(),
            ),
        ),
        ir_fn(
            "char",
            vec![("s", str_ty.clone()), ("i", int_ty.clone())],
            opt_str.clone(),
            ir_builtin(
                Builtin::StrChar,
                "s",
                str_ty.clone(),
                vec![IrExpr::Var("i".to_string())],
                opt_str.clone(),
            ),
        ),
        ir_fn(
            "trim_indent",
            vec![("s", str_ty.clone())],
            str_ty.clone(),
            ir_builtin(
                Builtin::StrTrimIndent,
                "s",
                str_ty.clone(),
                Vec::new(),
                str_ty.clone(),
            ),
        ),
        ir_fn(
            "split",
            vec![("s", str_ty.clone()), ("sep", str_ty.clone())],
            list_str.clone(),
            ir_builtin(
                Builtin::StrSplit,
                "s",
                str_ty.clone(),
                vec![IrExpr::Var("sep".to_string())],
                list_str.clone(),
            ),
        ),
        ir_fn(
            "replace",
            vec![
                ("s", str_ty.clone()),
                ("from", str_ty.clone()),
                ("to", str_ty.clone()),
            ],
            str_ty.clone(),
            ir_builtin(
                Builtin::StrReplace,
                "s",
                str_ty.clone(),
                vec![
                    IrExpr::Var("from".to_string()),
                    IrExpr::Var("to".to_string()),
                ],
                str_ty.clone(),
            ),
        ),
        ir_fn(
            "slice",
            vec![
                ("s", str_ty.clone()),
                ("start", int_ty.clone()),
                ("end", int_ty.clone()),
            ],
            str_ty.clone(),
            ir_builtin(
                Builtin::StrSlice,
                "s",
                str_ty.clone(),
                vec![
                    IrExpr::Var("start".to_string()),
                    IrExpr::Var("end".to_string()),
                ],
                str_ty.clone(),
            ),
        ),
        ir_fn(
            "chars",
            vec![("s", str_ty.clone())],
            list_str,
            ir_builtin(
                Builtin::StrChars,
                "s",
                str_ty.clone(),
                Vec::new(),
                Ty::list(Ty::Str),
            ),
        ),
        ir_fn(
            "parse_int",
            vec![("s", str_ty.clone())],
            opt_int,
            ir_builtin(
                Builtin::StrParseInt,
                "s",
                str_ty.clone(),
                Vec::new(),
                Ty::option(Ty::Int),
            ),
        ),
    ];
    let files = emit_package(&ir_module("legacy_str", functions));
    let runtime = find(&files, "_lingua_rt/utf8.ts");
    for helper in [
        "export function strLen(",
        "export function strChar(",
        "export const strTrimIndent =",
        "export const strSplit =",
        "export const strReplace =",
        "export function strSlice(",
        "export const strChars =",
        "export const strParseInt =",
    ] {
        assert!(runtime.contains(helper), "missing {helper}:\n{runtime}");
    }
    let module = find(&files, "src/legacy_str.ts");
    for call in [
        "lt.strLen(s)",
        "lt.strChar(s, i)",
        "lt.strTrimIndent(s)",
        "lt.strSplit(s, sep)",
        "lt.strReplace(s, from, to)",
        "lt.strSlice(s, start, end)",
        "lt.strChars(s)",
        "lt.strParseInt(s)",
    ] {
        assert!(module.contains(call), "missing {call}:\n{module}");
    }
}

#[test]
fn fixed_decimal_parse_uses_the_fixed_runtime_for_both_receiver_kinds() {
    let ret = Ty::option(Ty::DecimalFixed {
        scale: 2,
        width: DecimalWidth::I64,
    });
    let functions = vec![
        ir_fn(
            "parse_fixed",
            vec![("s", Ty::Str)],
            ret.clone(),
            ir_builtin(
                Builtin::StrParseDecimal,
                "s",
                Ty::Str,
                Vec::new(),
                ret.clone(),
            ),
        ),
        ir_fn(
            "parse_utf8_fixed",
            vec![("s", Ty::Text(TextType::Utf8))],
            ret.clone(),
            ir_builtin(
                Builtin::StrParseDecimal,
                "s",
                Ty::Text(TextType::Utf8),
                Vec::new(),
                ret,
            ),
        ),
    ];
    let files = emit_package(&ir_module("fixed_parse", functions));
    let module = find(&files, "src/fixed_parse.ts");
    assert_eq!(
        module.matches("lt.decimalFixedParse(s, 2, 64)").count(),
        2,
        "{module}"
    );
    assert!(!module.contains("lt.decimalParse("), "{module}");
}

#[test]
fn a_guard_resolves_the_pattern_binding_before_a_same_named_body_let() {
    let source = r#"
guard_shadow :: package {
  Kind :: enum {
    Value(I64)
    Other
  }

  pick :: (k: Kind) -> I64 {
    match k {
      Kind.Value(x) if x > 0 => {
        x :: x
        x
      }
      _ => 0
    }
  }

  expose { pick }
}
"#;
    let files = emit(&[("guard_shadow.lt", source)], "guard_shadow.lt");
    let module = find(&files, "src/guard_shadow.ts");
    assert!(module.contains("if ((x > 0n))"), "{module}");
    assert!(!module.contains("x_2 > 0"), "{module}");
    assert!(module.contains("const x_2: bigint = x;"), "{module}");
    assert!(module.contains("return x_2;"), "{module}");
}

#[test]
fn usage_match_bindings_use_the_declared_collision_free_name() {
    let source = r#"
usage :: package {
  expect :: use "std"

  Kind :: enum {
    Value(I64)
    Other
  }

  run :: test {
    k :: Kind.Value(5)
    n :: match k {
      Kind.Value(console) => console
      Kind.Other => 0
    }
    m :: match k {
      console => console
    }
    expect.eq(m, Kind.Value(5))
  }
}
"#;
    let ir = lower(&[("usage.lt", source)], "usage.lt");
    let files = emit_usage(&ir);
    let usage = find(&files, "src/usage.usage.ts");
    assert!(usage.contains("const console_2: bigint ="), "{usage}");
    assert!(!usage.contains("const console: bigint ="), "{usage}");
}

#[test]
fn private_handles_stay_module_local_in_package_builds() {
    let source = r#"
handles :: package {
  Store :: api handle
  Internal :: api handle

  expose { Store }
}
"#;
    let files = emit(&[("handles.lt", source)], "handles.lt");
    let module = find(&files, "src/handles.ts");
    assert!(module.contains("export type Store = unknown;"), "{module}");
    assert!(module.contains("type Internal = unknown;"), "{module}");
    assert!(!module.contains("export type Internal"), "{module}");
}

#[test]
fn enum_variant_metadata_carries_a_brand_for_erased_comparisons() {
    let source = r#"
brands :: package {
  First :: enum {
    Same(I64)
  }
  Second :: enum {
    Same(I64)
  }
}
"#;
    let files = emit(&[("brands.lt", source)], "brands.lt");
    let module = find(&files, "src/brands.ts");
    assert!(module.contains("brand: \"brands::First\""), "{module}");
    assert!(module.contains("brand: \"brands::Second\""), "{module}");
    let runtime = find(&files, "_lingua_rt/core.ts");
    assert!(
        runtime.contains("left.__lt_meta === right.__lt_meta"),
        "{runtime}"
    );
    assert!(
        runtime.contains("leftValue.__lt_meta.brand")
            && runtime.contains("rightValue.__lt_meta.brand")
            && runtime.contains("leftBrand !== rightBrand"),
        "{runtime}"
    );
}

#[test]
fn generated_temps_do_not_shadow_module_api_functions() {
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
    let files = emit(&[("api_names.lt", source)], "api_names.lt");
    let module = find(&files, "src/api_names.ts");
    assert!(
        module.contains("export function matchValue(v: bigint): bigint"),
        "{module}"
    );
    assert!(module.contains("const matchValue_2 = o;"), "{module}");
    assert!(module.contains("matchValue(n)"), "{module}");
}

#[test]
fn module_binding_preludes_share_one_generated_set() {
    let source = r#"
preludes :: package {
  FLAG: Bool :: true
  FIRST: I64 :: if FLAG { 1 } else { 2 }
  SECOND: I64 :: if FLAG { 3 } else { 4 }

  expose { FIRST, FLAG, SECOND }
}
"#;
    let files = emit(&[("preludes.lt", source)], "preludes.lt");
    let module = find(&files, "src/preludes.ts");
    assert_eq!(
        module.matches("let ifValue!: bigint;").count(),
        1,
        "{module}"
    );
    assert!(module.contains("let ifValue_2!: bigint;"), "{module}");
}

#[test]
fn a_direct_match_arm_is_block_scoped_for_shadowing() {
    let source = r#"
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
    let files = emit(&[("shadow_match.lt", source)], "shadow_match.lt");
    let module = find(&files, "src/shadow_match.ts");
    assert!(module.contains("let other: lt.Opt<bigint>"), "{module}");
    assert!(
        module.contains("{\n    const other: lt.Opt<bigint> = matchValue;"),
        "{module}"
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
    let files = emit(&[("nested.lt", source)], "nested.lt");
    let module = find(&files, "src/nested.ts");
    assert!(module.contains("let matched = false;"), "{module}");
    assert!(module.contains("if (!matched"), "{module}");
    assert!(!module.contains("} else {"), "{module}");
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
    let files = emit(&[("catch_all.lt", source)], "catch_all.lt");
    let module = find(&files, "src/catch_all.ts");
    assert_eq!(module.matches("matchValue.tag ===").count(), 1, "{module}");
    assert!(!module.contains("else if"), "{module}");
    assert!(!module.contains("return 3n;"), "{module}");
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
    let files = emit(&[("main.lt", src)], "main.lt");
    let main = find(&files, "src/main.ts");
    assert!(main.contains("lt.listPush(xs, value)"), "{main}");
    assert!(!main.contains("lt.listCopy(xs"), "{main}");
    assert!(main.contains("lt.mapInsert(m, key, value)"), "{main}");
    assert!(!main.contains("lt.mapCopy(m"), "{main}");
    let seed_return = main
        .lines()
        .find(|line| line.contains("return") && line.contains("_SEED"))
        .expect("api_seed return line");
    assert!(seed_return.contains("lt.listCopy("), "{main}");
}

const NATIVE_FS: &str = r#"
fs :: native {
  MAX_PATH: I64
  read :: (path: Utf8) -> Utf8

  expose { MAX_PATH, read }
}
"#;

#[test]
fn native_wrappers_call_impl_symbols_with_entry_import() {
    let mut ir = lower(&[("fs.lt", NATIVE_FS)], "fs.lt");
    let fs = ir
        .modules
        .iter_mut()
        .find(|module| module.name == "fs")
        .expect("fs module");
    assert!(fs.is_native);
    fs.native_impl_entry = Some("src/fs_impl.ts".to_string());

    let files = emit_package(&ir);
    let module = find(&files, "src/fs.ts");
    assert!(
        module.contains("import * as __lt_native_impl from \"./fs_impl\";"),
        "{module}"
    );
    assert!(
        module.contains("__lt_native_impl.__lt_native_fs_read(path)"),
        "{module}"
    );
    assert!(
        module.contains(
            "const _lt_fs_MAX_PATH: bigint = __lt_native_impl.__lt_native_get_fs_MAX_PATH();"
        ),
        "{module}"
    );
}

#[test]
fn native_skeleton_omits_impl_import_but_keeps_wrappers() {
    let ir = lower(&[("fs.lt", NATIVE_FS)], "fs.lt");
    let files = emit_package(&ir);
    let module = find(&files, "src/fs.ts");
    assert!(!module.contains("import * as __lt_native_impl"), "{module}");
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
    let ir = lower(&[("dep.lt", dep), ("fs.lt", fs)], "fs.lt");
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
        lt_emit_ts::native_contract_type(&ir, fs_module, ty),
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
    let files = emit(&[("check_demo.lt", RUNTIME_CHECKS)], "check_demo.lt");
    let module = find(&files, "src/check_demo.ts");
    assert!(
        module.contains("export function _lt_check_demo_checkMonth(n: number): lt.Opt<number> {"),
        "{module}"
    );
    assert!(
        module.contains("if (((n >= 1) && (n <= 12))) {"),
        "{module}"
    );
    assert!(module.contains("return lt.Some(n);"), "{module}");
    assert!(
        module.contains("export function checkRange(lo: bigint, hi: bigint): lt.Opt<Range> {"),
        "{module}"
    );
    assert!(
        module.contains("const selfValue = new Range({ lo: lo, hi: hi });"),
        "{module}"
    );
    assert!(module.contains("if ((lo <= hi)) {"), "{module}");
    assert!(
        module.contains("export function checkSmall(n: number): lt.Opt<Small> {"),
        "{module}"
    );
    assert!(
        module.contains("if (((selfValue.n > 0) && (n < 10))) {"),
        "{module}"
    );
    assert!(
        module.contains("export function checkSigned(n: bigint): lt.Opt<Signed> {"),
        "{module}"
    );
    assert!(module.contains("if ((n >= 0n)) {"), "{module}");
    assert!(
        module.contains("export function checkColor(value: Color): lt.Opt<Color> {"),
        "{module}"
    );
    assert!(
        module.contains("if ((lt.eq(value, Color.Red) || lt.eq(value, Color.Green))) {"),
        "{module}"
    );
    assert!(
        module.contains("function _checkFallback(n: number): lt.Opt<number> {"),
        "{module}"
    );
    assert!(
        module.contains("Unsupported refine predicate for `Fallback`"),
        "{module}"
    );
    let fallback = module
        .split("function _checkFallback")
        .nth(1)
        .expect("fallback check");
    let fallback = fallback.split("\n}\n").next().expect("fallback body");
    assert!(fallback.contains("return lt.None();"), "{fallback}");
    assert!(!fallback.contains("lt.Some"), "{fallback}");
}
