use std::path::PathBuf;

use lt_hir::{check_entries, MapLoader};

/// Wrap a package body in `<name> :: package { … }`.
fn pkg(name: &str, body: &str) -> String {
    format!("{name} :: package {{\n{body}\n}}\n")
}

/// A file with imports scoped to its single package block.
fn file(imports: &str, name: &str, body: &str) -> String {
    format!("{name} :: package {{\n{imports}\n\n{body}\n}}\n")
}

fn run(files: &[(&str, String)], entry: &str) -> Vec<String> {
    let mut loader = MapLoader::new();
    for (path, source) in files {
        loader.add(path, source);
    }
    let out = check_entries(&[PathBuf::from(entry)], &mut loader);
    out.diagnostics
        .iter()
        .map(|file| file.diagnostic.message.clone())
        .collect()
}

fn assert_ok(files: &[(&str, String)], entry: &str) {
    let messages = run(files, entry);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:#?}");
}

fn assert_has(files: &[(&str, String)], entry: &str, needle: &str) {
    let messages = run(files, entry);
    assert!(
        messages.iter().any(|message| message.contains(needle)),
        "expected a diagnostic containing `{needle}`, got {messages:#?}"
    );
}

fn one(name: &str, body: &str) -> Vec<(&'static str, String)> {
    // Callers pass a fixed file name; leaks are fine in a test binary.
    let path: &'static str = Box::leak(format!("{name}.lt").into_boxed_str());
    vec![(path, pkg(name, body))]
}

const USER: &str = r#"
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
    Role.Member(n) => `member-${n}`
    Role.Guest => "guest"
  }
}

anonymous :: () -> User {
  User(name: "?", age: 0, role: Role.Guest)
}

expose { Role, User, anonymous, greet, label, older }
"#;

#[test]
fn package_with_struct_enum_and_functions() {
    assert_ok(&[("models.lt", pkg("models", USER))], "models.lt");
}

#[test]
fn receiver_sugar_calls_package_function() {
    let body = r#"
Point :: struct {
  x: I64
  y: I64
}

len :: (p: Point) -> Result<I64, NumError> {
  p.x + p.y
}

use_it :: (p: Point) -> Result<I64, NumError> {
  p.len()
}

expose { Point, len, use_it }
"#;
    assert_ok(&one("geo", body), "geo.lt");
}

#[test]
fn receiver_function_must_take_its_type_first() {
    let body = r#"
Point :: struct {
  x: I64
}

len :: (n: I64) -> I64 {
  n
}

use_it :: (p: Point) -> I64 {
  p.len()
}

expose { Point, len, use_it }
"#;
    assert_has(&one("geo", body), "geo.lt", "has no function `len`");
}

#[test]
fn construction_requires_named_arguments() {
    let body = r#"
Point :: struct {
  x: I64
}

origin :: () -> Point {
  Point(0)
}

expose { Point, origin }
"#;
    assert_has(&one("geo", body), "geo.lt", "named arguments");
}

#[test]
fn construction_requires_every_field() {
    let body = r#"
Point :: struct {
  x: I64
  y: I64
}

origin :: () -> Point {
  Point(x: 0)
}

expose { Point, origin }
"#;
    assert_has(&one("geo", body), "geo.lt", "missing field `y`");
}

#[test]
fn construction_rejects_unknown_field() {
    let body = r#"
Point :: struct {
  x: I64
}

origin :: () -> Point {
  Point(x: 0, z: 1)
}

expose { Point, origin }
"#;
    assert_has(&one("geo", body), "geo.lt", "has no field `z`");
}

#[test]
fn duplicate_field_is_reported() {
    let body = r#"
Point :: struct {
  x: I64
  x: Utf8
}

expose { Point }
"#;
    assert_has(&one("geo", body), "geo.lt", "duplicate field `x`");
}

#[test]
fn one_namespace_per_package() {
    let body = r#"
Data :: struct {
  value: I64
}

data :: (d: Data) -> I64 {
  d.value
}

expose { Data, data }
"#;
    assert_has(&one("shapes", body), "shapes.lt", "declared more than once");
}

#[test]
fn type_names_are_pascal_case() {
    let body = "user :: struct {\n  name: Utf8\n}\n\nexpose { user }\n";
    assert_has(&one("shapes", body), "shapes.lt", "PascalCase");
}

#[test]
fn value_names_are_snake_case() {
    let body = "DoThing :: () -> I64 {\n  1\n}\n\nexpose { DoThing }\n";
    assert_has(&one("shapes", body), "shapes.lt", "snake_case");
}

#[test]
fn package_binding_names_are_upper_snake_case() {
    let body = r#"
MAX_AMOUNT: I64 :: 1_000_000

read :: () -> I64 {
  MAX_AMOUNT
}

expose { read }
"#;
    assert_ok(&one("money", body), "money.lt");

    for name in ["limit", "maxAmount", "max_amount", "__", "_1", "_FOO"] {
        let body = format!("{name} :: 1\n");
        let messages = run(&one("money", &body), "money.lt");
        assert!(
            messages
                .iter()
                .any(|message| message.contains("UPPER_SNAKE_CASE")),
            "{name}: {messages:#?}"
        );
    }
}

#[test]
fn package_names_collide_casefolded_and_without_underscores() {
    let body = r#"
MAX_AMOUNT :: 1
MaxAmount :: struct {
  value: I64
}
Max_Amount :: struct {
  value: I64
}

expose { MaxAmount, Max_Amount }
"#;
    let messages = run(&one("shapes", body), "shapes.lt");
    let collisions = messages
        .iter()
        .filter(|message| message.contains("declared more than once"))
        .count();
    assert_eq!(collisions, 2, "{messages:#?}");
}

#[test]
fn test_names_share_the_package_collision_namespace() {
    let body = r#"
expect :: use "std"

helper :: test {
  expect.true(true)
}

helper :: () -> I64 {
  1
}
"#;
    assert_has(
        &one("dup", body),
        "dup.lt",
        "`helper` is declared more than once in this package",
    );

    let body = r#"
expect :: use "std"

max_amount :: test {
  expect.true(true)
}

MAX_AMOUNT :: 1
"#;
    assert_has(
        &one("dup", body),
        "dup.lt",
        "`MAX_AMOUNT` is declared more than once in this package",
    );
}

#[test]
fn derived_enum_variant_target_collides_with_binding() {
    let body = r#"
Role :: enum {
  Admin
  Member(I64)
  Guest
}

ROLE_ADMIN :: 1

expose { ROLE_ADMIN, Role }
"#;
    let messages = run(&one("roles", body), "roles.lt");
    assert!(
        messages.iter().any(|message| {
            message.contains("Role_Admin")
                && message.contains("Role.Admin")
                && message.contains("ROLE_ADMIN")
                && message.contains("collides")
        }),
        "expected an enum-variant derived collision, got {messages:#?}"
    );

    // The same collision is reported when the binding comes first.
    let body = r#"
ROLE_ADMIN :: 1

Role :: enum {
  Admin
}

expose { ROLE_ADMIN, Role }
"#;
    let messages = run(&one("roles", body), "roles.lt");
    assert!(
        messages.iter().any(|message| {
            message.contains("ROLE_ADMIN")
                && message.contains("Role_Admin")
                && message.contains("Role.Admin")
                && message.contains("collides")
        }),
        "expected an enum-variant derived collision in reverse order, got {messages:#?}"
    );
}

#[test]
fn test_target_name_collides_with_binding_and_function() {
    let body = r#"
expect :: use "std"

x :: test {
  expect.true(true)
}

TEST_X :: 1
"#;
    let messages = run(&one("tests", body), "tests.lt");
    assert!(
        messages.iter().any(|message| {
            message.contains("test_x")
                && message.contains("test `x`")
                && message.contains("TEST_X")
                && message.contains("collides")
        }),
        "expected a test target collision with a binding, got {messages:#?}"
    );

    let body = r#"
expect :: use "std"

x :: test {
  expect.true(true)
}

test_x :: () -> I64 {
  1
}
"#;
    let messages = run(&one("tests", body), "tests.lt");
    assert!(
        messages.iter().any(|message| {
            message.contains("test_x")
                && message.contains("test `x`")
                && message.contains("function `test_x`")
                && message.contains("collides")
        }),
        "expected a test target collision with a function, got {messages:#?}"
    );
}

#[test]
fn derived_enum_variant_targets_are_normalized() {
    let body = r#"
Code :: enum {
  A_B
  AB
}

expose { Code }
"#;
    let messages = run(&one("codes", body), "codes.lt");
    assert!(
        messages.iter().any(|message| {
            message.contains("Code_AB")
                && message.contains("Code_A_B")
                && message.contains("collides")
        }),
        "expected `A_B` and `AB` variants to collide, got {messages:#?}"
    );
}

#[test]
fn exported_enum_variant_prefixed_go_target_collides_with_type() {
    let body = r#"
Color :: enum {
  Red
}

Lt_MoneyColorRed :: struct {
  value: I64
}

expose { Color }
"#;
    let messages = run(&one("money", body), "money.lt");
    assert!(
        messages.iter().any(|message| {
            message.contains("Lt_MoneyColorRed")
                && message.contains("Color.Red")
                && message.contains("collides")
        }),
        "expected prefixed Go enum target collision, got {messages:#?}"
    );
}

#[test]
fn local_names_are_snake_case() {
    let body = r#"
f :: () -> I64 {
  Bad_Name :: 2
  Bad_Name
}

expose { f }
"#;
    assert_has(
        &one("locals", body),
        "locals.lt",
        "variable `Bad_Name` must be `snake_case`",
    );
}

#[test]
fn for_error_text_names_set() {
    let body = r#"
f :: () -> I64 {
  for x in 1 {
  }
  0
}

expose { f }
"#;
    assert_has(
        &one("loops", body),
        "loops.lt",
        "`for` needs a `List`, `Set`, `Map`, or `Dict`",
    );
}

#[test]
fn an_inferred_option_cannot_hold_a_function() {
    let body = r#"
f :: () -> I64 {
  g :: Some((x: I64) => x + 1)
  1
}

expose { f }
"#;
    assert_has(
        &one("functions", body),
        "functions.lt",
        "a function cannot be stored inside a collection or `Option`/`Result`",
    );
}

#[test]
fn an_inferred_list_cannot_hold_a_function() {
    let body = r#"
f :: () -> I64 {
  gs :: [(x: I64) => x + 1]
  1
}

expose { f }
"#;
    assert_has(
        &one("functions", body),
        "functions.lt",
        "a function cannot be stored inside a collection or `Option`/`Result`",
    );
}

#[test]
fn an_annotated_function_container_reports_once() {
    let body = r#"
f :: () -> I64 {
  g: Option<(I64) -> I64> :: Some((x: I64) => x + 1)
  1
}

expose { f }
"#;
    let messages = run(&one("functions", body), "functions.lt");
    assert_eq!(messages.len(), 1, "{messages:#?}");
    assert!(
        messages[0]
            .contains("a function cannot be stored inside a collection or `Option`/`Result`"),
        "{messages:#?}"
    );
}

#[test]
fn reading_a_function_container_does_not_report_again() {
    let body = r#"
f :: () -> I64 {
  gs :: [(x: I64) => x + 1]
  first :: gs[0]
  1
}

expose { f }
"#;
    let messages = run(&one("functions", body), "functions.lt");
    assert_eq!(messages.len(), 1, "{messages:#?}");
}

#[test]
fn an_inferred_nominal_cannot_hold_a_function() {
    let body = r#"
f :: () -> I64 {
  p :: Pair(first: (x: I64) => x + 1, second: 1)
  1
}

expose { f }
"#;
    assert_has(
        &one("functions", body),
        "functions.lt",
        "a nominal type cannot hold a function type argument",
    );
}

#[test]
fn an_unknown_annotated_container_reports_only_the_unknown_type() {
    let body = r#"
f :: () -> I64 {
  h: Option<Missing> :: Some((x: I64) => x + 1)
  1
}

expose { f }
"#;
    let messages = run(&one("functions", body), "functions.lt");
    assert_eq!(messages.len(), 1, "{messages:#?}");
    assert!(
        messages[0].contains("unknown type `Missing`"),
        "{messages:#?}"
    );
}

#[test]
fn lambda_parameters_are_snake_case() {
    let body = r#"
list { List } :: use "std"

f :: (xs: List<I64>) -> I64 {
  xs.map((Bad_Name) => Bad_Name).len()
}

expose { f }
"#;
    assert_has(
        &one("locals", body),
        "locals.lt",
        "variable `Bad_Name` must be `snake_case`",
    );
}

#[test]
fn every_local_binding_route_checks_snake_case() {
    let body = r#"
list { List } :: use "std"

Point :: struct {
  x: I64
}

f :: (xs: List<I64>, o: Option<I64>, p: Point) -> I64 {
  g :: (Bad_Cb: I64) => Bad_Cb
  Point { x as Bad_Alias } :: p
  for Bad_For in xs {
    unused :: Bad_For
  }
  match o {
    Some(Bad_Match) => Bad_Match
    None => 0
  }
}

expose { Point, f }
"#;
    let messages = run(&one("locals", body), "locals.lt");
    for name in ["Bad_Cb", "Bad_Alias", "Bad_For", "Bad_Match"] {
        let expected = format!("variable `{name}` must be `snake_case`");
        assert!(
            messages.iter().any(|message| message.contains(&expected)),
            "missing `{expected}` in {messages:#?}"
        );
    }
}

#[test]
fn destructured_import_requires_export() {
    let files = [
        (
            "models.lt",
            pkg("models", "User :: struct {\n  name: Utf8\n}"),
        ),
        (
            "app.lt",
            file(
                "models { User } :: use",
                "app",
                "f :: (u: User) -> Utf8 {\n  u.name\n}\n\nexpose { f }\n",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "`User` is private to package `models`");
}

#[test]
fn destructured_import_is_enough() {
    let files = [
        ("models.lt", pkg("models", USER)),
        (
            "app.lt",
            file(
                "models { User, greet } :: use",
                "app",
                "hello :: (u: User) -> Utf8 {\n  greet(u)\n}\n\nexpose { hello }\n",
            ),
        ),
    ];
    assert_ok(&files, "app.lt");
}

#[test]
fn qualified_paths_reach_types_functions_and_bindings() {
    let files = [
        (
            "models.lt",
            pkg(
                "models",
                "ORIGIN: Utf8 :: \"local\"\n\nUser :: struct {\n  name: Utf8\n}\n\nexpose { ORIGIN, User }\n",
            ),
        ),
        (
            "app.lt",
            file(
                "models :: use",
                "app",
                "make :: () -> models.User {\n  models.User(name: models.ORIGIN)\n}\n\nexpose { make }\n",
            ),
        ),
    ];
    assert_ok(&files, "app.lt");
}

#[test]
fn private_binding_is_not_reachable_by_qualifier() {
    let files = [
        ("models.lt", pkg("models", "ORIGIN: Utf8 :: \"local\"")),
        (
            "app.lt",
            file(
                "models :: use",
                "app",
                "read :: () -> Utf8 {\n  models.ORIGIN\n}\n\nexpose { read }\n",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "private to package `models`");
}

#[test]
fn import_must_name_a_package_that_exists() {
    let files = [
        (
            "alpha.lt",
            pkg("alpha", "f :: () -> I64 {\n  1\n}\n\nexpose { f }\n"),
        ),
        ("beta.lt", file("missing { f } :: use", "beta", "")),
    ];
    assert_has(&files, "beta.lt", "was not found in the root project");
}

#[test]
fn package_names_are_unique_per_build() {
    let files = [
        (
            "one/shared.lt",
            pkg("shared", "f :: () -> I64 {\n  1\n}\n\nexpose { f }\n"),
        ),
        (
            "two/shared.lt",
            pkg("shared", "g :: () -> I64 {\n  2\n}\n\nexpose { g }\n"),
        ),
        (
            "app.lt",
            file(
                "shared { f } :: use\nshared :: use",
                "app",
                "h :: () -> I64 {\n  f()\n}\n\nexpose { h }\n",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "already declared");
}

#[test]
fn import_may_not_shadow_a_local_declaration() {
    let files = [
        ("models.lt", pkg("models", USER)),
        (
            "app.lt",
            file(
                "models { User } :: use",
                "app",
                "User :: struct {\n  id: I64\n}\n\nmake :: () -> User {\n  User(id: 1)\n}\n\nexpose { User, make }\n",
            ),
        ),
    ];
    assert_has(
        &files,
        "app.lt",
        "`User` is declared in package `app`; an import may not shadow a local name",
    );
}

#[test]
fn import_qualifier_may_not_shadow_a_local_declaration() {
    let files = [
        ("models.lt", pkg("models", USER)),
        (
            "app.lt",
            file(
                "models :: use",
                "app",
                "models :: () -> I64 {\n  1\n}\n\nread :: () -> I64 {\n  models()\n}\n\nexpose { models, read }\n",
            ),
        ),
    ];
    assert_has(
        &files,
        "app.lt",
        "`models` is declared in package `app`; an import may not shadow a local name",
    );
}

#[test]
fn import_qualifier_and_uppercase_binding_may_differ_by_case() {
    let files = [
        (
            "models.lt",
            pkg("models", "current :: () -> I64 {\n  1\n}\n\nexpose { current }\n"),
        ),
        (
            "app.lt",
            file(
                "models :: use",
                "app",
                "MODELS: I64 :: 1\n\nread :: () -> Result<I64, NumError> {\n  models.current() + MODELS\n}\n\nexpose { read }\n",
            ),
        ),
    ];
    assert_ok(&files, "app.lt");
}

#[test]
fn one_name_cannot_be_imported_twice() {
    let files = [
        (
            "alpha.lt",
            pkg("alpha", "f :: () -> I64 {\n  1\n}\n\nexpose { f }\n"),
        ),
        (
            "beta.lt",
            file(
                "alpha { f, f as f } :: use",
                "beta",
                "g :: () -> I64 {\n  f()\n}\n\nexpose { g }\n",
            ),
        ),
    ];
    assert_has(
        &files,
        "beta.lt",
        "`f` is bound twice by use declarations in this file",
    );
}

#[test]
fn destructured_name_cannot_repeat_the_qualifier() {
    let files = [
        (
            "alpha.lt",
            pkg(
                "alpha",
                "alpha :: () -> I64 {\n  1\n}\n\nexpose { alpha }\n",
            ),
        ),
        (
            "beta.lt",
            file(
                "alpha { alpha } :: use",
                "beta",
                "g :: () -> I64 {\n  alpha()\n}\n\nexpose { g }\n",
            ),
        ),
    ];
    assert_has(
        &files,
        "beta.lt",
        "`alpha` is bound twice by use declarations in this file",
    );
}

#[test]
fn import_qualifier_and_imported_type_may_differ_by_case() {
    let files = [
        (
            "user.lt",
            pkg("user", "User :: struct { name: Utf8 }\n\nexpose { User }\n"),
        ),
        (
            "app.lt",
            file(
                "user { User } :: use",
                "app",
                "read :: (u: User) -> Utf8 {\n  u.name\n}\n\nexpose { read }\n",
            ),
        ),
    ];
    assert_ok(&files, "app.lt");
}

#[test]
fn import_qualifier_must_be_snake_case() {
    let files = [
        (
            "money.lt",
            pkg(
                "money",
                "Price :: struct { amount: I64 }\n\nexpose { Price }\n",
            ),
        ),
        (
            "app.lt",
            file(
                "money as Money :: use",
                "app",
                "read :: () -> I64 {\n  Money.Price(amount: 1).amount\n}\n\nexpose { read }\n",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "must be `snake_case`");
}

#[test]
fn import_aliases_follow_the_bound_declaration_kind() {
    let files = [
        (
            "money.lt",
            pkg(
                "money",
                "Price :: struct {\n  amount: I64\n}\n\nformat :: (p: Price) -> Utf8 {\n  \"x\"\n}\n\nMAX_AMOUNT: I64 :: 10\n\nexpose { MAX_AMOUNT, Price, format }\n",
            ),
        ),
        (
            "app.lt",
            file(
                "money { Price as P, format as fmt, MAX_AMOUNT } :: use",
                "app",
                "read :: (p: P) -> Utf8 {\n  fmt(p)\n}\n\nread_amount :: () -> I64 {\n  MAX_AMOUNT\n}\n\nexpose { read, read_amount }\n",
            ),
        ),
    ];
    assert_ok(&files, "app.lt");
}

#[test]
fn import_type_alias_must_be_pascal_case() {
    let files = [
        (
            "money.lt",
            pkg(
                "money",
                "Price :: struct { amount: I64 }\n\nexpose { Price }\n",
            ),
        ),
        (
            "app.lt",
            file(
                "money { Price as p } :: use",
                "app",
                "read :: () -> I64 {\n  1\n}\n\nexpose { read }\n",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "must be `PascalCase`");
}

#[test]
fn import_value_alias_must_be_snake_case() {
    let files = [
        (
            "money.lt",
            pkg(
                "money",
                "format :: () -> I64 {\n  1\n}\n\nexpose { format }\n",
            ),
        ),
        (
            "app.lt",
            file(
                "money { format as Format } :: use",
                "app",
                "read :: () -> I64 {\n  1\n}\n\nexpose { read }\n",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "must be `snake_case`");
}

#[test]
fn duplicate_import_items_are_checked_on_collision_key() {
    let files = [
        (
            "money.lt",
            pkg(
                "money",
                "Price :: struct { amount: I64 }\n\nCost :: struct { amount: I64 }\n\nexpose { Cost, Price }\n",
            ),
        ),
        (
            "app.lt",
            file(
                "money { Price as AB, Cost as A_B } :: use",
                "app",
                "read :: () -> I64 {\n  1\n}\n\nexpose { read }\n",
            ),
        ),
    ];
    assert_has(
        &files,
        "app.lt",
        "is bound twice by use declarations in this file",
    );
}

#[test]
fn to_string_override_is_used_by_interpolation() {
    let body = r#"
Price :: struct {
  amount: I64
}

to_string :: (p: Price) -> Utf8 {
  `${p.amount}`
}

show :: (p: Price) -> Utf8 {
  `price: ${p}`
}

expose { Price, show, to_string }
"#;
    assert_ok(&one("money", body), "money.lt");
}

#[test]
fn non_exhaustive_match_is_reported() {
    let body = r#"
Role :: enum {
  Admin
  Guest
}

label :: (r: Role) -> Utf8 {
  match r {
    Role.Admin => "admin"
  }
}

expose { Role, label }
"#;
    assert_has(&one("models", body), "models.lt", "not exhaustive");
}

#[test]
fn generic_struct_is_usable() {
    let body = r#"
Box<T> :: struct {
  value: T
}

unbox :: (b: Box<I64>) -> I64 {
  b.value
}

expose { Box, unbox }
"#;
    assert_ok(&one("box", body), "box.lt");
}

#[test]
fn package_level_bindings_are_inferred() {
    let body = r#"
LIMIT :: 10

at_limit :: (n: I64) -> Bool {
  n >= LIMIT
}

expose { at_limit }
"#;
    assert_ok(&one("config", body), "config.lt");
}

#[test]
fn bindings_are_immutable() {
    let files = [
        (
            "config.lt",
            pkg("config", "LIMIT :: 10\n\nexpose { LIMIT }\n"),
        ),
        (
            "app.lt",
            file(
                "config { LIMIT } :: use",
                "app",
                "bump :: () -> I64 {\n  LIMIT = 11\n  LIMIT\n}\n\nexpose { bump }\n",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "immutable");
}

#[test]
fn expect_is_only_available_in_tests() {
    let body = r#"
expect :: use "std"

f :: () -> I64 {
  expect.eq(1, 1)
  0
}

expose { f }
"#;
    assert_has(&one("app", body), "app.lt", "only available inside");
}

#[test]
fn test_declaration_uses_expect() {
    let body = r#"
expect :: use "std"

double :: (n: I64) -> Result<I64, NumError> {
  n * 2
}

doubles :: test {
  expect.eq(double(2), 4)
}

expose { double }
"#;
    assert_ok(&one("app", body), "app.lt");
}

#[test]
fn tagged_template_tag_is_a_package_function() {
    let body = r#"
list { List } :: use "std"

query :: (parts: List<Utf8>, values: List<I64>) -> Utf8 {
  "q"
}

find :: (id: I64) -> Utf8 {
  query`select ${id}`
}

expose { find, query }
"#;
    assert_ok(&one("sql", body), "sql.lt");
}

#[test]
fn jsx_tag_is_a_struct() {
    let body = r#"
list { List } :: use "std"

Element :: struct {
  tag: Utf8
  children: List<Utf8>
}

render :: () -> Element {
  <Element tag="div">hello</Element>
}

expose { Element, render }
"#;
    assert_ok(&one("view", body), "view.lt");
}

#[test]
fn jsx_rejects_unknown_tag() {
    let body = r#"
render :: () -> I64 {
  <Missing tag="div" />
  0
}

expose { render }
"#;
    assert_has(&one("view", body), "view.lt", "unknown struct `Missing`");
}

#[test]
fn jsx_empty_children_must_still_be_a_list() {
    let body = r#"
Label :: struct {
  text: Utf8
  children: Utf8
}

render :: () -> Label {
  <Label text="hello" />
}

expose { Label, render }
"#;
    assert_has(
        &one("view", body),
        "view.lt",
        "`children` of `Label` must be a `List<...>`, found `Utf8`",
    );
}

#[test]
fn jsx_empty_children_accepts_a_list() {
    let body = r#"
list { List } :: use "std"

Label :: struct {
  text: Utf8
  children: List<Utf8>
}

render :: () -> Label {
  <Label text="hello" />
}

expose { Label, render }
"#;
    assert_ok(&one("view", body), "view.lt");
}

#[test]
fn assigning_to_a_non_mut_local_is_reported() {
    let body = r#"
f :: () -> I64 {
  x :: 1
  x = 2
  x
}

expose { f }
"#;
    assert_has(&one("app", body), "app.lt", "immutable");
}

#[test]
fn mutable_destructuring_bindings_can_be_assigned() {
    let body = r#"
result :: use "std"

Point :: struct {
  x: I64
  y: I64
}

bump :: (p: Point) -> I64 {
  Point { x, y } := p
  x = result.unwrap_or(y + 1, 0)
  x
}

expose { Point, bump }
"#;
    assert_ok(&one("app", body), "app.lt");
}

#[test]
fn immutable_destructuring_bindings_reject_assignment() {
    let body = r#"
Point :: struct {
  x: I64
  y: I64
}

bump :: (p: Point) -> I64 {
  Point { x, y } :: p
  x = y + 1
  x
}

expose { Point, bump }
"#;
    assert_has(&one("app", body), "app.lt", "is immutable");
}

#[test]
fn struct_field_types_are_checked() {
    let body = r#"
Point :: struct {
  x: I64
}

bad :: () -> Point {
  Point(x: "no")
}

expose { Point, bad }
"#;
    assert_has(&one("geo", body), "geo.lt", "expected `I64`");
}

#[test]
fn importing_a_missing_name_is_reported() {
    let files = [
        (
            "models.lt",
            pkg("models", "f :: () -> I64 {\n  1\n}\n\nexpose { f }\n"),
        ),
        (
            "app.lt",
            file(
                "models { nowhere } :: use",
                "app",
                "g :: () -> I64 {\n  1\n}\n\nexpose { g }\n",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "package `models` has no `nowhere`");
}

#[test]
fn receiver_sugar_respects_export() {
    let files = [
        (
            "geo.lt",
            pkg(
                "geo",
                "Point :: struct {\n  x: I64\n}\n\nsecret :: (p: Point) -> I64 {\n  42\n}\n\nexpose { Point }\n",
            ),
        ),
        (
            "app.lt",
            file(
                "geo { Point } :: use",
                "app",
                "peek :: (p: Point) -> I64 {\n  p.secret()\n}\n\nexpose { peek }\n",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "`secret` is private to package `geo`");
}

#[test]
fn private_receiver_functions_work_inside_their_package() {
    let body = r#"
Point :: struct {
  x: I64
}

secret :: (p: Point) -> I64 {
  42
}

peek :: (p: Point) -> I64 {
  p.secret()
}

expose { Point, peek }
"#;
    assert_ok(&one("geo", body), "geo.lt");
}

#[test]
fn ordering_is_a_surface_type() {
    let body = "ord { Ordering } :: use \"std\"\n\ncompare :: (a: I64, b: I64) -> Ordering {\n  ord.cmp(a, b)\n}\n\nexpose { compare }\n";
    assert_ok(&one("compare", body), "compare.lt");
}

#[test]
fn embed_field_satisfies_the_base_parameter() {
    let body = r#"
TableInfo :: struct {
  name: Utf8
}

UsersTable :: struct {
  embed table_info: TableInfo
  id: IntColumn
}

IntColumn :: struct {
  name: Utf8
}

use_table :: (t: TableInfo) -> Utf8 {
  t.name
}

call_it :: (u: UsersTable) -> Utf8 {
  use_table(u)
}

expose { IntColumn, TableInfo, UsersTable, call_it, use_table }
"#;
    assert_ok(&one("tables", body), "tables.lt");
}

#[test]
fn unrelated_struct_does_not_satisfy_the_base_parameter() {
    let body = r#"
TableInfo :: struct {
  name: Utf8
}

OtherTable :: struct {
  embed table_info: String
}

IntColumn :: struct {
  name: Utf8
}

UsersTable :: struct {
  embed table_info: TableInfo
  id: IntColumn
}

use_table :: (t: TableInfo) -> Utf8 {
  t.name
}

call_it :: (u: UsersTable) -> Utf8 {
  use_table(u)
}

Unrelated :: struct {
  name: Utf8
}

bad :: (u: Unrelated) -> Utf8 {
  use_table(u)
}

expose { IntColumn, OtherTable, TableInfo, Unrelated, UsersTable, bad, call_it, use_table }
"#;
    let messages = run(&one("tables", body), "tables.lt");
    assert!(
        messages
            .iter()
            .any(|message| message.contains("expected `TableInfo`")),
        "{messages:#?}"
    );
}

#[test]
fn embed_does_not_promote_fields() {
    let body = r#"
TableInfo :: struct {
  name: Utf8
}

UsersTable :: struct {
  embed table_info: TableInfo
  id: I64
}

table_name :: (u: UsersTable) -> Utf8 {
  u.name
}

expose { TableInfo, UsersTable, table_name }
"#;
    assert_has(
        &one("tables", body),
        "tables.lt",
        "`UsersTable` has no field `name`",
    );
}

#[test]
fn embed_field_name_must_be_unique() {
    let body = r#"
TableInfo :: struct {
  name: Utf8
}

UsersTable :: struct {
  embed table_info: TableInfo
  table_info: Utf8
}

expose { TableInfo, UsersTable }
"#;
    assert_has(
        &one("tables", body),
        "tables.lt",
        "duplicate field `table_info`",
    );
}

#[test]
fn a_column_can_still_be_named_embed() {
    let body = r#"
Row :: struct {
  embed: Utf8
  id: I64
}

value :: (r: Row) -> Utf8 {
  r.embed
}

expose { Row, value }
"#;
    assert_ok(&one("rows", body), "rows.lt");
}

#[test]
fn embed_requires_a_struct_type() {
    let body = r#"
UsersTable :: struct {
  embed table_info: Utf8
  id: I64
}

expose { UsersTable }
"#;
    assert_has(
        &one("tables", body),
        "tables.lt",
        "embed field `table_info` must have a struct type",
    );
}

#[test]
fn embed_is_not_transitive() {
    let body = r#"
TableInfo :: struct {
  name: Utf8
}

UsersBase :: struct {
  embed table_info: TableInfo
  id: I64
}

UsersTable :: struct {
  embed users_base: UsersBase
  name: Utf8
}

use_table :: (t: TableInfo) -> Utf8 {
  t.name
}

bad :: (u: UsersTable) -> Utf8 {
  use_table(u)
}

expose { TableInfo, UsersBase, UsersTable, bad, use_table }
"#;
    let messages = run(&one("tables", body), "tables.lt");
    assert!(
        messages
            .iter()
            .any(|message| message.contains("expected `TableInfo`")),
        "{messages:#?}"
    );
}

#[test]
fn embed_does_not_widen_into_an_inference_variable() {
    let body = r#"
TableInfo :: struct {
  name: Utf8
}

UsersTable :: struct {
  embed table_info: TableInfo
  id: I64
}

pair<T> :: (a: T, b: T) -> T {
  a
}

call_it :: (t: TableInfo, u: UsersTable) -> TableInfo {
  pair(t, u)
}

expose { TableInfo, UsersTable, call_it, pair }
"#;
    let messages = run(&one("tables", body), "tables.lt");
    assert!(
        messages
            .iter()
            .any(|message| message.contains("expected `TableInfo`")),
        "{messages:#?}"
    );
}

#[test]
fn embed_does_not_widen_between_if_branches() {
    let body = r#"
Base :: struct {
  label: Utf8
}

Derived :: struct {
  embed base: Base
  count: I64
}

pick :: (flag: Bool) -> Base {
  if flag { Base(label: "a") } else { Derived(base: Base(label: "b"), count: 1) }
}

expose { Base, Derived, pick }
"#;
    assert_has(&one("pick", body), "pick.lt", "in this `else` branch");
}

#[test]
fn embed_does_not_widen_between_match_arms() {
    let body = r#"
Base :: struct {
  label: Utf8
}

Derived :: struct {
  embed base: Base
  count: I64
}

Flag :: enum {
  On
  Off
}

pick :: (flag: Flag) -> Base {
  match flag {
    Flag.On => Base(label: "a")
    Flag.Off => Derived(base: Base(label: "b"), count: 1)
  }
}

expose { Base, Derived, Flag, pick }
"#;
    assert_has(&one("pick", body), "pick.lt", "in this match arm");
}

#[test]
fn embed_allows_at_most_one_field() {
    let body = r#"
Base :: struct {
  label: Utf8
}

Derived :: struct {
  embed first: Base
  embed second: Base
}

expose { Base, Derived }
"#;
    assert_has(
        &one("tables", body),
        "tables.lt",
        "a struct can embed at most one field",
    );
}

#[test]
fn embed_cycles_are_an_error() {
    let body = r#"
A :: struct {
  embed b: B
}

B :: struct {
  embed a: A
}

expose { A, B }
"#;
    assert_has(&one("cycle", body), "cycle.lt", "embed cycle");
}

#[test]
fn embed_does_not_widen_into_the_error_type_of_try() {
    let body = r#"
Base :: struct {
  label: Utf8
}

Derived :: struct {
  embed base: Base
  count: I64
}

inner :: () -> Result<I64, Derived> {
  Err(Derived(base: Base(label: "x"), count: 1))
}

outer :: () -> Result<I64, Base> {
  inner()?
}

expose { Base, Derived, inner, outer }
"#;
    assert_has(
        &one("try_embed", body),
        "try_embed.lt",
        "as the error type of this method",
    );
}

#[test]
fn payload_wildcard_does_not_close_a_match() {
    let body = r#"
f :: (o: Option<I64>) -> I64 {
  match o {
    Some(_) => 1
  }
}

expose { f }
"#;
    assert_has(&one("opt", body), "opt.lt", "not exhaustive");
}

#[test]
fn nested_payload_pattern_does_not_close_a_match() {
    let body = r#"
f :: (o: Option<Option<I64>>) -> I64 {
  match o {
    Some(None) => 1
  }
}

expose { f }
"#;
    assert_has(&one("nested", body), "nested.lt", "not exhaustive");
}

#[test]
fn payload_wildcard_still_covers_its_variant() {
    let body = r#"
f :: (o: Option<I64>) -> I64 {
  match o {
    Some(_) => 1
    None => 0
  }
}

expose { f }
"#;
    assert_ok(&one("opt", body), "opt.lt");
}

#[test]
fn a_receiver_must_match_the_receiver_type() {
    let body = r#"
Box<T> :: struct {
  v: T
}

show :: (b: Box<I64>) -> Utf8 {
  "int"
}

g :: (b: Box<Utf8>) -> Utf8 {
  b.show()
}

expose { Box, g, show }
"#;
    assert_has(&one("box", body), "box.lt", "has no function `show`");
}

#[test]
fn receiver_generics_follow_the_parameter_order() {
    let body = r#"
Couple<A, B> :: struct {
  first: A
  second: B
}

swap<X, Y> :: (p: Couple<Y, X>) -> Couple<X, Y> {
  Couple(first: p.second, second: p.first)
}

swapped :: (p: Couple<I64, Utf8>) -> Couple<Utf8, I64> {
  p.swap()
}

expose { Couple, swap, swapped }
"#;
    assert_ok(&one("pair", body), "pair.lt");
}

#[test]
fn a_plain_generic_function_is_not_a_receiver() {
    let body = r#"
list { List } :: use "std"

Point :: struct {
  x: I64
}

wrap<T> :: (v: T) -> List<T> {
  [v]
}

f :: (p: Point) -> List<Point> {
  p.wrap()
}

expose { Point, f, wrap }
"#;
    assert_has(&one("point", body), "point.lt", "has no function `wrap`");
}

#[test]
fn a_receiver_generic_may_be_inferred_from_a_later_argument() {
    let body = r#"
Duo<A, B> :: struct {
  first: A
  second: B
}

with_value<X, Y> :: (p: Duo<X, X>, other: Y) -> Y {
  other
}

f :: (p: Duo<I64, I64>) -> I64 {
  p.with_value(5)
}

expose { Duo, f, with_value }
"#;
    assert_ok(&one("duo", body), "duo.lt");
}

#[test]
fn a_builtin_lambda_has_its_own_result_type() {
    let body = r#"
list { List } :: use "std"

g :: (xs: List<Option<I64>>) -> Option<List<I64>> {
  Some(xs.map((x) => x?))
}

expose { g }
"#;
    assert_has(&one("opt", body), "opt.lt", "as the lambda result");
}

#[test]
fn return_inside_a_builtin_lambda_binds_its_own_result() {
    let body = r#"
option, result :: use "std"

g :: (o: Option<I64>) -> Option<I64> {
  o.and_then((x) => {
    if x < 0 {
      return None
    }
    Some(result.unwrap_or(x + 1, 0))
  })
}

has_value :: (o: Option<I64>) -> Bool {
  option.is_some(o)
}

expose { g, has_value }
"#;
    assert_ok(&one("opt", body), "opt.lt");
}

#[test]
fn a_dict_field_is_instantiated_with_its_struct_generic() {
    let body = r#"
dict { Dict }, option :: use "std"

Box<T> :: struct {
  items: Dict<T>
}

g :: (b: Box<I64>) -> I64 {
  option.unwrap_or(b.items.get("a"), 0)
}

expose { Box, g }
"#;
    assert_ok(&one("box", body), "box.lt");
}

#[test]
fn a_function_typed_parameter_is_instantiated_with_its_generic() {
    let body = r#"
result :: use "std"

apply<T> :: (f: (T) -> T, x: T) -> T {
  f(x)
}

inc :: (v: I64) -> I64 {
  result.unwrap_or(v + 1, 0)
}

call_inc :: () -> I64 {
  apply(inc, 1)
}

call_lambda :: () -> I64 {
  apply((v: I64) => result.unwrap_or(v + 1, 0), 1)
}

call_inferred :: () -> I64 {
  apply((v) => v, 1)
}

expose { apply, call_inc, call_inferred, call_lambda, inc }
"#;
    assert_ok(&one("apply", body), "apply.lt");
}

#[test]
fn two_forward_referenced_bindings_may_meet() {
    let body = r#"
get :: () -> Result<I64, NumError> {
  TOTAL
}

TOTAL: Result<I64, NumError> :: A + B
A: I64 :: 1
B: I64 :: 2

expose { get }
"#;
    assert_ok(&one("order", body), "order.lt");
}

#[test]
fn a_forward_referenced_binding_may_be_a_receiver() {
    let body = r#"
Vec2 :: struct {
  x: I64
  y: I64
}

get_x :: () -> I64 {
  P.x
}

P :: Vec2(x: 1, y: 2)

expose { Vec2, get_x }
"#;
    assert_ok(&one("order", body), "order.lt");
}

#[test]
fn a_binding_cycle_is_reported() {
    let body = r#"
A: I64 :: B + 1
B: I64 :: A + 1
"#;
    assert_has(&one("cycle", body), "cycle.lt", "initialization cycle");
}

#[test]
fn a_binding_may_be_used_before_it_is_declared() {
    let body = r#"
result :: use "std"

read :: () -> I64 {
  TOTAL
}

TOTAL: I64 :: result.unwrap_or(BASE + 1, 0)
BASE: I64 :: 10

expose { read }
"#;
    let files = one("order", body);
    let mut loader = MapLoader::new();
    for (path, source) in &files {
        loader.add(path, source);
    }
    let out = check_entries(&[PathBuf::from("order.lt")], &mut loader);
    assert!(out.diagnostics.is_empty(), "{:#?}", out.diagnostics);
    let types: Vec<String> = out.program.modules[0]
        .bindings
        .iter()
        .map(|binding| binding.ty.to_string())
        .collect();
    assert_eq!(types, ["I64", "I64"], "both bindings must be fully typed");
}

#[test]
fn a_struct_pattern_field_name_does_not_shadow_a_binding() {
    let body = r#"
result :: use "std"

Point :: struct {
  x: I64
  y: I64
}

X: I64 :: 10
P :: Point(x: 1, y: 2)
TOTAL :: match P {
  Point { x: y } => result.unwrap_or(X + y, 0)
}

get :: () -> I64 {
  TOTAL
}

expose { Point, get }
"#;
    let files = one("pattern", body);
    let mut loader = MapLoader::new();
    for (path, source) in &files {
        loader.add(path, source);
    }
    let out = check_entries(&[PathBuf::from("pattern.lt")], &mut loader);
    assert!(out.diagnostics.is_empty(), "{:#?}", out.diagnostics);
    let total = out.program.modules[0]
        .bindings
        .iter()
        .find(|binding| binding.name == "TOTAL")
        .expect("TOTAL binding");
    assert_eq!(total.ty.to_string(), "I64");
}

#[test]
fn a_struct_pattern_must_name_the_matched_struct() {
    let body = r#"
Point :: struct {
  x: I64
}

Other :: struct {
  x: I64
}

f :: (p: Point) -> I64 {
  match p {
    Other { x } => x
  }
}

expose { Other, Point, f }
"#;
    assert_has(
        &one("pattern", body),
        "pattern.lt",
        "`Other` does not name the matched struct `Point`",
    );
}

#[test]
fn a_qualified_struct_pattern_must_name_the_matched_struct() {
    let files = [
        (
            "models.lt",
            pkg(
                "models",
                "Point :: struct {\n  x: I64\n}\n\nOther :: struct {\n  x: I64\n}\n\nexpose { Other, Point }\n",
            ),
        ),
        (
            "app.lt",
            file(
                "models { Point } :: use",
                "app",
                "good :: (p: Point) -> I64 {\n  match p {\n    models.Point { x } => x\n  }\n}\n\nbad :: (p: Point) -> I64 {\n  match p {\n    models.Other { x } => x\n  }\n}\n\nexpose { bad, good }\n",
            ),
        ),
    ];
    let messages = run(&files, "app.lt");
    assert_eq!(messages.len(), 1, "{messages:#?}");
    assert!(
        messages[0].contains("`models.Other` does not name the matched struct `Point`"),
        "{messages:#?}"
    );
}

#[test]
fn a_self_referential_binding_is_a_cycle() {
    let body = r#"
A :: A + 1

get :: () -> I64 {
  A
}

expose { get }
"#;
    assert_has(&one("cycle", body), "cycle.lt", "initialization cycle");
}

#[test]
fn a_binding_downstream_of_a_cycle_says_so() {
    let body = r#"
A: I64 :: B + 1
B: I64 :: A + 1
DEPENDENT: I64 :: A + 10
"#;
    assert_has(
        &one("cycle", body),
        "cycle.lt",
        "depends on an initialization cycle",
    );
}

#[test]
fn a_shorthand_struct_pattern_field_is_a_local() {
    let body = r#"
result :: use "std"

Point :: struct {
  x: I64
  y: I64
}

X: I64 :: result.unwrap_or(TOTAL + 1, 0)
P :: Point(x: 1, y: 2)
TOTAL :: match P {
  Point { x } => result.unwrap_or(x + 1, 0)
}

get :: () -> I64 {
  TOTAL
}

expose { Point, get }
"#;
    assert_ok(&one("pattern", body), "pattern.lt");
}

#[test]
fn a_local_ordering_uses_its_own_variants() {
    let body = r#"
ord { Ordering as StdOrdering } :: use "std"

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
    StdOrdering.Less => -1
    StdOrdering.Equal => 0
    StdOrdering.Greater => 1
  }
}

expose { Ordering, compare, rank }
"#;
    assert_ok(&one("ordering", body), "ordering.lt");
}

#[test]
fn a_package_binding_of_function_type_can_be_called() {
    let files = [
        (
            "s12lib.lt",
            pkg(
                "s12lib",
                "result :: use \"std\"\n\ninc :: (v: I64) -> I64 {\n  result.unwrap_or(v + 1, 0)\n}\n\nBUMP: (I64) -> I64 :: inc\n\nexpose { BUMP, inc }\n",
            ),
        ),
        (
            "app.lt",
            file(
                "s12lib :: use",
                "app",
                "run :: () -> I64 {\n  s12lib.BUMP(1)\n}\n\nexpose { run }\n",
            ),
        ),
    ];
    assert_ok(&files, "app.lt");
}

#[test]
fn a_private_package_binding_cannot_be_called_by_qualifier() {
    let files = [
        (
            "s12lib.lt",
            pkg(
                "s12lib",
                "result :: use \"std\"\n\ninc :: (v: I64) -> I64 {\n  result.unwrap_or(v + 1, 0)\n}\n\nBUMP: (I64) -> I64 :: inc\n\nexpose { inc }\n",
            ),
        ),
        (
            "app.lt",
            file(
                "s12lib :: use",
                "app",
                "run :: () -> I64 {\n  s12lib.BUMP(1)\n}\n\nexpose { run }\n",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "private to package `s12lib`");
}

#[test]
fn a_local_enum_can_use_value_name() {
    let body = r#"
Value :: enum {
  Num(I64)
  Text(Utf8)
}

make :: () -> Value {
  Value.Num(1)
}

number :: (v: Value) -> I64 {
  match v {
    Value.Num(n) => n
    Value.Text(_) => 0
  }
}

expose { Value, make, number }
"#;
    assert_ok(&one("local", body), "local.lt");
}

#[test]
fn core_pair_type_is_reserved_and_cannot_be_redeclared() {
    let body = r#"
Pair :: struct {
  first: I64
}

expose { Pair }
"#;
    assert_has(
        &one("local", body),
        "local.lt",
        "`Pair` is a reserved built-in type name",
    );
}

#[test]
fn a_block_ending_in_return_has_the_function_result_type() {
    let body = r#"
f :: (x: I64) -> I64 {
  return x
}

expose { f }
"#;
    assert_ok(&one("early", body), "early.lt");
}

#[test]
fn both_returning_if_branches_have_the_function_result_type() {
    let body = r#"
sign :: (x: I64) -> I64 {
  if x < 0 {
    return -1
  } else {
    return 1
  }
}

expose { sign }
"#;
    assert_ok(&one("early", body), "early.lt");
}

#[test]
fn a_returning_match_arm_does_not_constrain_the_other_arm() {
    let body = r#"
pick :: (o: Option<I64>) -> I64 {
  match o {
    Some(_) => { return 99 }
    None => 0
  }
}

expose { pick }
"#;
    assert_ok(&one("early", body), "early.lt");
}

#[test]
fn an_if_without_else_still_must_produce_the_function_result() {
    let body = r#"
f :: (x: I64) -> I64 {
  if x > 0 {
    return 1
  }
}

expose { f }
"#;
    assert_has(&one("early", body), "early.lt", "as the function result");
}

#[test]
fn re_export_makes_a_name_part_of_the_facade_api() {
    let files = [
        (
            "money.lt",
            pkg(
                "money",
                "Price :: struct {\n  amount: I64\n}\n\nexpose { Price }\n",
            ),
        ),
        (
            "facade.lt",
            file(
                "money { Price as P } :: use",
                "facade",
                "label :: () -> Utf8 {\n  \"facade\"\n}\n\nexpose { P, label }\n",
            ),
        ),
        (
            "app.lt",
            file(
                "facade { P } :: use",
                "app",
                "make :: () -> P {\n  P(amount: 1)\n}\n\nexpose { make }\n",
            ),
        ),
    ];
    assert_ok(&files, "app.lt");
}

#[test]
fn re_export_keeps_the_original_nominal_type() {
    let files = [
        (
            "money.lt",
            pkg(
                "money",
                "Price :: struct {\n  amount: I64\n}\n\nexpose { Price }\n",
            ),
        ),
        (
            "facade.lt",
            file(
                "money { Price as P } :: use",
                "facade",
                "id :: (p: P) -> P {\n  p\n}\n\nexpose { P, id }\n",
            ),
        ),
        (
            "app.lt",
            file(
                "money { Price } :: use\nfacade { P } :: use",
                "app",
                "same :: (p: Price) -> P {\n  facade.id(p)\n}\n\nexpose { same }\n",
            ),
        ),
    ];
    assert_ok(&files, "app.lt");
}

#[test]
fn re_export_cannot_expose_a_private_name() {
    let files = [
        (
            "money.lt",
            pkg("money", "Hidden :: struct {\n  amount: I64\n}"),
        ),
        (
            "facade.lt",
            file(
                "money { Hidden } :: use",
                "facade",
                "label :: () -> Utf8 {\n  \"facade\"\n}\n\nexpose { Hidden, label }\n",
            ),
        ),
    ];
    assert_has(&files, "facade.lt", "private to package `money`");
}

#[test]
fn a_file_may_declare_several_packages() {
    let files = [(
        "multi.lt",
        "alpha :: package {\n}\n\nbeta :: package {\n}\n".to_string(),
    )];
    assert_ok(&files, "multi.lt");

    let files = [("empty.lt", "".to_string())];
    assert_has(&files, "empty.lt", "at least one `package`");
}

#[test]
fn api_surface_accepts_scalars_records_enums_and_options() {
    let body = r#"
Book :: api struct {
  title: Utf8
  pages: I64
}

Genre :: api enum {
  Fiction
  Reference(I64)
}

parse :: api (s: Utf8) -> Option<Book> {
  None
}

label :: api (b: Book) -> Genre {
  Genre.Fiction
}

score :: api (g: Genre) -> Result<I64, Utf8> {
  match g {
    Genre.Fiction => Ok(1)
    Genre.Reference(n) => Ok(n)
  }
}

expose { parse }
"#;
    assert_ok(&one("shop", body), "shop.lt");
}

#[test]
fn api_struct_can_hold_a_collection() {
    let body = r#"
list { List } :: use "std"

Catalog :: api struct {
  books: List<I64>
}
"#;
    assert_ok(&one("shop", body), "shop.lt");
}

#[test]
fn api_signature_cannot_name_a_non_api_type() {
    let body = r#"
Book :: struct {
  title: Utf8
}

title :: api (b: Book) -> Utf8 {
  b.title
}

expose { Book }
"#;
    assert_has(&one("shop", body), "shop.lt", "which is not an `api` type");
}

#[test]
fn api_declarations_can_be_generic() {
    let body = r#"
identity<T> :: api (value: T) -> T {
  value
}
"#;
    assert_ok(&one("shop", body), "shop.lt");
}

#[test]
fn api_types_cannot_be_recursive() {
    let body = r#"
Node :: api struct {
  next: Node
}
"#;
    assert_has(&one("shop", body), "shop.lt", "is recursive");
}

#[test]
fn api_reference_to_a_recursive_type_is_not_itself_recursive() {
    let body = r#"
A :: api struct {
  b: B
}

B :: api struct {
  a: Option<A>
}

C :: api struct {
  b: B
}
"#;
    let messages = run(&one("shop", body), "shop.lt");
    let recursive: Vec<&String> = messages
        .iter()
        .filter(|message| message.contains("is recursive"))
        .collect();
    assert_eq!(recursive.len(), 2, "{messages:#?}");
    assert!(
        recursive.iter().any(|message| message.contains("`A`")),
        "{messages:#?}"
    );
    assert!(
        recursive.iter().any(|message| message.contains("`B`")),
        "{messages:#?}"
    );
    assert!(
        !recursive.iter().any(|message| message.contains("`C`")),
        "{messages:#?}"
    );
}

#[test]
fn api_recursion_through_generic_argument_is_rejected() {
    let body = r#"
Box<T> :: api struct {
  value: T
}

Node :: api struct {
  box: Box<Node>
}
"#;
    assert_has(&one("shop", body), "shop.lt", "is recursive");
}

#[test]
fn api_does_not_apply_to_bindings() {
    let body = "LIMIT :: api 10\n";
    assert_has(&one("shop", body), "shop.lt", "does not apply to bindings");
}

#[test]
fn api_without_export_is_allowed() {
    let body = r#"
secret :: api () -> I64 {
  1
}
"#;
    assert_ok(&one("shop", body), "shop.lt");
}

#[test]
fn array_literal_must_match_the_declared_length() {
    let body = r#"
bad :: api () -> I64[2] {
  [1, 2, 3]
}
"#;
    assert_has(&one("shop", body), "shop.lt", "fixes the length at 2");
}

#[test]
fn api_records_may_hold_fixed_arrays() {
    let body = r#"
Grid :: api struct {
  cells: I64[2]
}

cell :: api (g: Grid, i: U64) -> Option<I64> {
  g.cells[i]
}
"#;
    assert_ok(&one("shop", body), "shop.lt");
}

#[test]
fn one_file_may_declare_several_packages() {
    let body = "alpha :: package {\n  beta { tool } :: use\n\n  a :: () -> I64 {\n    tool()\n  }\n\n  expose { a }\n}\n\nbeta :: package {\n  tool :: () -> I64 {\n    1\n  }\n\n  expose { tool }\n}\n";
    assert_ok(&[("multi.lt", body.to_string())], "multi.lt");
}

#[test]
fn a_package_in_another_file_is_addressed_by_name() {
    let files = [
        (
            "alpha.lt",
            pkg(
                "alpha",
                "beta { tool } :: use\n\na :: () -> I64 {\n  tool()\n}\n\nexpose { a }\n",
            ),
        ),
        (
            "beta.lt",
            pkg("beta", "tool :: () -> I64 {\n  1\n}\n\nexpose { tool }\n"),
        ),
    ];
    assert_ok(&files, "alpha.lt");
}

#[test]
fn api_structs_accept_runtime_free_function_pointers() {
    let body = r#"
Handler :: api struct {
  tag: I64
  run: (I64, I64) -> I64
  maybe: Option<(I64) -> I64>
  many: (I64) -> I64[2]
}

apply :: api (h: Handler, x: I64) -> I64 {
  h.run(h.tag, x)
}

make :: api (tag: I64, f: (I64, I64) -> I64) -> Handler {
  Handler(tag: tag, run: f, maybe: None, many: zero)
}

zero :: api (x: I64) -> I64[2] {
  [x, x]
}
"#;
    assert_ok(&one("ffi", body), "ffi.lt");
}

#[test]
fn api_function_pointers_allow_option_result_and_fixed_arrays() {
    let body = r#"
Callbacks :: api struct {
  maybe: Option<(I64) -> I64>
  outcome: Result<(I64) -> I64, Utf8>
  many: (I64) -> I64[2]
}
"#;
    assert_ok(&one("ffi", body), "ffi.lt");
}

#[test]
fn api_function_pointers_allow_collection_parameters() {
    let body = r#"
list { List } :: use "std"

Callbacks :: api struct {
  run: (List<I64>) -> I64
}
"#;
    assert_ok(&one("bad", body), "bad.lt");
}

#[test]
fn api_function_pointers_reject_non_api_named_types() {
    let body = r#"
Private :: struct {
  value: I64
}

Bad :: api struct {
  run: (Private) -> I64
}
"#;
    assert_has(&one("bad", body), "bad.lt", "which is not an `api` type");
}

#[test]
fn ordinary_structs_still_reject_function_fields() {
    let body = "Holder :: struct {\n  run: (I64) -> I64\n}\n";
    assert_has(&one("plain", body), "plain.lt", "cannot hold a function");
}

#[test]
fn contract_function_pointers_need_an_api_function() {
    let body = r#"
Handler :: api struct {
  run: (I64) -> I64
}

helper :: (x: I64) -> I64 {
  x
}

make :: api () -> Handler {
  Handler(run: helper)
}
"#;
    assert_has(
        &one("ffi", body),
        "ffi.lt",
        "declare it `api helper :: ...`",
    );
}

#[test]
fn contract_function_pointers_cannot_be_compared_or_displayed() {
    let body = r#"
Handler :: api struct {
  run: (I64) -> I64
}

same :: api (a: Handler, b: Handler) -> Bool {
  a == b
}

show :: api (h: Handler) -> Utf8 {
  h.to_string()
}
"#;
    let messages = run(&one("ffi", body), "ffi.lt");
    assert!(
        messages
            .iter()
            .any(|message| message.contains("cannot be compared")),
        "expected a comparison diagnostic, got {messages:#?}"
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("cannot be converted to `Utf8`")),
        "expected a display diagnostic, got {messages:#?}"
    );
}

#[test]
fn api_function_pointers_can_be_enum_payloads_and_called_after_matching() {
    let body = r#"
Action :: api enum {
  Skip
  Call((I64) -> I64)
}

run :: api (a: Action, x: I64) -> Option<I64> {
  match a {
    Action.Skip => None
    Action.Call(f) => Some(f(x))
  }
}
"#;
    assert_ok(&one("ffi", body), "ffi.lt");
}

#[test]
fn api_recursion_through_a_function_pointer_is_finite() {
    let body = r#"
Node :: api struct {
  next: () -> Node
}
"#;
    assert_ok(&one("ffi", body), "ffi.lt");
}

#[test]
fn api_function_pointers_can_be_wrapped_in_some_and_ok() {
    let body = r#"
Holder :: api struct {
  maybe: Option<(I64) -> I64>
  result: Result<(I64) -> I64, Utf8>
}

one :: api (x: I64) -> I64 {
  x
}

make :: api () -> Holder {
  Holder(maybe: Some(one), result: Ok(one))
}
"#;
    assert_ok(&one("ffi", body), "ffi.lt");
}

#[test]
fn handle_cannot_be_constructed() {
    let source = pkg(
        "h",
        "Catalog :: api handle\n\nmake :: api () -> Catalog { Catalog() }",
    );
    assert_has(&[("h.lt", source)], "h.lt", "opaque handle");
}

#[test]
fn handle_cannot_be_compared() {
    let source = pkg(
        "h",
        "Catalog :: api handle\n\nsame :: api (a: Catalog, b: Catalog) -> Bool { a == b }",
    );
    assert_has(&[("h.lt", source)], "h.lt", "cannot be compared");
}

#[test]
fn handle_declarations_are_separate_from_structs_and_keep_names() {
    let source = pkg(
        "h",
        "Store :: api handle\nInternal :: api handle\n\nexpose { Store }\n",
    );
    let mut loader = MapLoader::new();
    loader.add("h.lt", &source);
    let out = check_entries(&[PathBuf::from("h.lt")], &mut loader);
    assert!(
        out.diagnostics.is_empty(),
        "unexpected diagnostics: {:#?}",
        out.diagnostics
    );
    let module = &out.program.modules[0];
    assert!(module.structs.is_empty());
    let names: Vec<(&str, bool)> = module
        .handles
        .iter()
        .map(|handle| (handle.name.as_str(), handle.is_export))
        .collect();
    assert_eq!(names, [("Store", true), ("Internal", false)]);
    let store = lt_hir::TypeName {
        module: module.id,
        name: "Store".to_string(),
    };
    assert!(out.program.handle_of(&store).is_some());
    assert!(out.program.struct_of(&store).is_none());
}

#[test]
fn handle_identifier_stays_usable_in_bindings_fields_and_procedures() {
    assert_ok(
        &one(
            "h",
            r#"
HANDLE :: 1

read_handle :: () -> I64 {
  HANDLE
}

expose { read_handle }
"#,
        ),
        "h.lt",
    );
    assert_ok(
        &one(
            "h",
            r#"
handle :: () -> I64 {
  1
}

Box :: struct {
  handle: I64
}

make :: () -> Box {
  Box(handle: handle())
}

expose { Box, handle, make }
"#,
        ),
        "h.lt",
    );
}

#[test]
fn handle_is_allowed_in_fields_payloads_arrays_options_and_results() {
    let body = r#"
list { List } :: use "std"

Store :: api handle

Holder :: api struct {
  store: Store
  maybe: Option<Store>
  result: Result<Store, Utf8>
  arr: Store[2]
  list: List<Store>
}

Kind :: api enum {
  One(Store)
  Two(Option<Store>, Result<Store, Utf8>)
}

echo :: api (s: Store) -> Store { s }

pick :: api (o: Option<Store>) -> Option<Store> {
  match o {
    Some(s) => Some(s)
    None => None
  }
}

expose { Holder, Kind, Store, echo, pick }
"#;
    assert_ok(&one("h", body), "h.lt");
}

#[test]
fn handle_type_arguments_are_rejected() {
    let source = pkg(
        "h",
        "Store :: api handle\n\nbad :: api (s: Store<I64>) -> I64 { 1 }",
    );
    assert_has(
        &[("h.lt", source)],
        "h.lt",
        "an `api handle` takes no type arguments",
    );
}

#[test]
fn handle_containing_types_reject_equality_ordering_and_display() {
    let eq = pkg(
        "h",
        "Store :: api handle\nHolder :: api struct { s: Store }\nsame :: api (a: Holder, b: Holder) -> Bool { a == b }",
    );
    assert_has(&[("h.lt", eq)], "h.lt", "cannot be compared");

    let ord = pkg(
        "h",
        "Store :: api handle\nHolder :: api struct { s: Store }\nless :: api (a: Holder, b: Holder) -> Bool { a < b }",
    );
    assert_has(&[("h.lt", ord)], "h.lt", "cannot be ordered");

    let disp = pkg(
        "h",
        "display :: use \"std\"\n\nStore :: api handle\nHolder :: api struct { s: Store }\nshow :: api (a: Holder) -> Utf8 { display.to_string(a) }",
    );
    assert_has(&[("h.lt", disp)], "h.lt", "cannot be converted to `Utf8`");

    for ty in ["Option<Store>", "Store[2]"] {
        let source = pkg(
            "h",
            &format!("Store :: api handle\nsame :: api (a: {ty}, b: {ty}) -> Bool {{ a == b }}"),
        );
        assert_has(&[("h.lt", source)], "h.lt", "cannot be compared");
    }

    let result = pkg(
        "h",
        "Store :: api handle\nsame :: api (a: Result<Store, Utf8>, b: Result<Store, Utf8>) -> Bool { a == b }",
    );
    assert_has(
        &[("h.lt", result)],
        "h.lt",
        "Result operand must be handled",
    );

    let messages = run(&one("h", "read :: api () -> I64 { handle }"), "h.lt");
    assert!(
        messages
            .iter()
            .any(|message| message.contains("unknown variable `handle`")),
        "expected unknown-variable diagnostic, got {messages:#?}"
    );
    assert!(
        !messages
            .iter()
            .any(|message| message.contains("opaque handle")),
        "non-binding unresolved `handle` should not get the binding hint: {messages:#?}"
    );
}

#[test]
fn handle_cannot_use_reserved_builtin_type_names() {
    let source = pkg("h", "Utf8 :: api handle\n\nexpose { Utf8 }\n");
    assert_has(
        &[("h.lt", source)],
        "h.lt",
        "`Utf8` is a reserved built-in type name",
    );
}

#[test]
fn handle_containing_types_are_rejected_where_eq_ord_or_display_is_needed() {
    let sort = pkg(
        "h",
        "list { List } :: use \"std\"\n\nStore :: api handle\nf :: api (xs: List<Store>) -> List<Store> { xs.sort() }",
    );
    assert_has(&[("h.lt", sort)], "h.lt", "cannot be ordered");

    let contains = pkg(
        "h",
        "list { List } :: use \"std\"\n\nStore :: api handle\nf :: api (xs: List<Store>, s: Store) -> Bool { xs.contains(s) }",
    );
    assert_has(&[("h.lt", contains)], "h.lt", "cannot be compared");

    let index_of = pkg(
        "h",
        "list { List } :: use \"std\"\n\nStore :: api handle\nf :: api (xs: List<Store>, s: Store) -> Option<U64> { xs.index_of(s) }",
    );
    assert_has(&[("h.lt", index_of)], "h.lt", "cannot be compared");

    let sort_by = pkg(
        "h",
        "list { List } :: use \"std\"\n\nStore :: api handle\nf :: api (xs: List<Store>) -> List<Store> { xs.sort_by((s) => s) }",
    );
    assert_has(
        &[("h.lt", sort_by)],
        "h.lt",
        "orderable key, not a function or opaque handle",
    );

    let set = pkg(
        "h",
        "set { Set } :: use \"std\"\n\nStore :: api handle\nf :: api (s: Store) -> Set<Store> { set.empty() }",
    );
    assert_has(&[("h.lt", set)], "h.lt", "`Set` elements must support");

    let map = pkg(
        "h",
        "map { Map } :: use \"std\"\n\nStore :: api handle\nf :: api (s: Store) -> Map<Store, I64> { map.empty() }",
    );
    assert_has(&[("h.lt", map)], "h.lt", "`Map` keys must support");

    let interpolation = pkg(
        "h",
        "Store :: api handle\nf :: api (s: Store) -> Utf8 { `${s}` }",
    );
    assert_has(&[("h.lt", interpolation)], "h.lt", "cannot be interpolated");

    let expect = pkg(
        "h",
        "expect :: use \"std\"\n\nStore :: api handle\nnone :: api () -> Option<Store> { None }\nshow :: test { expect.eq(none(), None) }",
    );
    assert_has(&[("h.lt", expect)], "h.lt", "cannot be compared");

    let inferred_map = pkg(
        "h",
        "map :: use \"std\"\n\nStore :: api handle\nf :: api (s: Store) -> U64 {\n  m := map.empty()\n  x := m.insert(s, 1)\n  x.len()\n}",
    );
    assert_has(&[("h.lt", inferred_map)], "h.lt", "`Map` keys must support");

    let inferred_set = pkg(
        "h",
        "set :: use \"std\"\n\nStore :: api handle\nf :: api (s: Store) -> U64 {\n  m := set.empty()\n  x := m.insert(s)\n  x.len()\n}",
    );
    assert_has(
        &[("h.lt", inferred_set)],
        "h.lt",
        "`Set` elements must support",
    );
}

#[test]
fn handle_containing_values_still_work_without_traits() {
    let body = r#"
list { List }, map { Map } :: use "std"

Store :: api handle

xs :: api (s: Store) -> List<Store> { [s] }
m :: api () -> Map<Utf8, Store> { map.empty() }

expose { Store, m, xs }
"#;
    assert_ok(&one("h", body), "h.lt");
}

#[test]
fn receiver_method_on_handle_is_rejected() {
    let source = pkg(
        "h",
        "Catalog :: api handle\n\nuse_it :: api (c: Catalog) -> I64 { c.len() }",
    );
    assert_has(&[("h.lt", source)], "h.lt", "has no methods");
}

#[test]
fn unresolved_handle_binding_gets_an_opaque_handle_hint() {
    let source = pkg("h", "Store :: handle");
    assert_has(
        &[("h.lt", source)],
        "h.lt",
        "if you meant an opaque handle, write `api Name :: handle`",
    );
}

#[test]
fn unused_imports_are_checked_per_package() {
    let source = "a :: package {\n  b { helper } :: use\n\n  one :: () -> I64 { 1 }\n\n  expose { one }\n}\n\nb :: package {\n  helper :: () -> I64 { 2 }\n\n  expose { helper }\n}\n";
    assert_has(&[("two.lt", source.to_string())], "two.lt", "is never used");
}

#[test]
fn duplicate_test_titles_are_rejected() {
    let body = r#"
expect :: use "std"

duplicate_test :: test {
  expect.true(true)
}

duplicate_test :: test {
  expect.true(true)
}
"#;
    assert_has(
        &one("dup", body),
        "dup.lt",
        "`duplicate_test` is declared more than once in this package",
    );
}

#[test]
fn stdlib_namespace_calls_typecheck() {
    let body = r#"
array, dict { Dict }, display, list { List }, map { Map }, option, ord, result, set { Set }, utf8 :: use "std"

Point :: struct { x: I64 }
run :: (xs: List<I64>, m: Map<Utf8, I64>, d: Dict<I64>, s: Utf8, p: Point) -> Utf8 {
  a: I64[2] :: [1, 2]
  ys :: list.map(xs, (x) => result.unwrap_or(x + 1, 0))
  zero: I64 :: 0
  z :: list.fold(list.push(ys, array.get(a, 0).unwrap_or(0)), zero, (acc, x) => result.unwrap_or(acc + x, 0))
  v1 :: utf8.len(s)
  v2 :: utf8.slice(s, 0, 1)
  v3 :: option.unwrap_or(map.get(m, "k"), 0)
  v4 :: option.unwrap_or(dict.get(d, "k"), 0)
  empty_set: Set<I64> :: set.empty()
  v5 :: set.insert(empty_set, 1)
  ok: Result<I64, Utf8> :: Ok(1)
  v6 :: result.unwrap_or(result.map(ok, (x) => x), 0)
  v7 :: display.to_string(p)
  v8 :: ord.cmp(1, 2)
  display.to_string(z)
}

expose { Point, run }
"#;
    assert_ok(&one("canon", body), "canon.lt");
}

#[test]
fn canonical_namespace_rejects_wrong_receiver() {
    let body = "utf8 :: use \"std\"\n\nrun :: (x: I64) -> I64 { utf8.len(x) }\n\nexpose { run }\n";
    assert_has(&one("canon", body), "canon.lt", "needs `Utf8`");
    let body = "list { List }, utf8 :: use \"std\"\n\nrun :: (xs: List<I64>) -> Bool { utf8.contains(xs, \"a\") }\n\nexpose { run }\n";
    assert_has(&one("canon", body), "canon.lt", "needs `Utf8`");
}

#[test]
fn user_package_names_can_use_stdlib_names() {
    for name in [
        "list", "array", "display", "bytes", "utf8", "int", "decimal", "map", "dict", "set",
        "json", "value", "std",
    ] {
        let source = pkg(name, "one :: () -> I64 { 1 }\n\nexpose { one }\n");
        let path: &'static str = Box::leak(format!("{name}.lt").into_boxed_str());
        assert_ok(&[(path, source)], path);
    }
}

#[test]
fn utf8_literals_preserve_nul() {
    let source = one("canon", "f :: () -> Utf8 { \"\\u{0}\" }\n\nexpose { f }\n");
    assert_ok(&source, "canon.lt");
}

#[test]
fn bytes_stdlib_and_api_typecheck() {
    let body = r#"
bytes, display, option, result :: use "std"

run :: (b: Bytes, s: Utf8) -> Utf8 {
  empty :: bytes.empty()
  encoded :: bytes.from_utf8(s)
  n :: result.unwrap_or(bytes.len(encoded) + b.len(), 0)
  first :: option.unwrap_or(bytes.get(b, 0), 0)
  part :: bytes.slice(b, 0, n)
  joined :: bytes.concat(b.concat(encoded), part)
  same :: joined == empty
  ordered :: part < b
  text :: bytes.to_utf8(joined)
  if same && ordered && first >= 0 {
    display.to_string(text)
  } else {
    "none"
  }
}

Payload :: api struct {
  data: Bytes
}

Chunk :: api enum {
  Raw(Bytes)
}

echo_bytes :: api (b: Bytes) -> Bytes {
  bytes.concat(b, bytes.empty())
}

maybe_bytes :: api (b: Bytes) -> Option<Bytes> {
  Some(b)
}

expose { run }
"#;
    assert_ok(&one("bytes_ok", body), "bytes_ok.lt");
}

#[test]
fn bytes_reserved_type_name_and_generic_are_rejected() {
    let body = "Bytes :: struct {\n  x: I64\n}\n\nexpose { Bytes }\n";
    assert_has(
        &one("reserved_type", body),
        "reserved_type.lt",
        "reserved built-in type name",
    );
    let body = "Bytes :: enum {\n  A\n}\n\nexpose { Bytes }\n";
    assert_has(
        &one("reserved_enum", body),
        "reserved_enum.lt",
        "reserved built-in type name",
    );
    let body = "Box<Bytes> :: struct {\n  value: Bytes\n}\n\nexpose { Box }\n";
    assert_has(
        &one("reserved_generic", body),
        "reserved_generic.lt",
        "cannot be a type parameter",
    );
}

#[test]
fn type_parameters_must_be_pascal_case() {
    for body in [
        "Box<t> :: struct {\n  value: I64\n}\n\nexpose { Box }\n",
        "Maybe<t> :: enum {\n  Empty\n  Full(t)\n}\n\nexpose { Maybe }\n",
        "id<t> :: (value: t) -> t {\n  value\n}\n\nexpose { id }\n",
    ] {
        assert_has(
            &one("generics", body),
            "generics.lt",
            "type parameter `t` must be `PascalCase`",
        );
    }

    let body = r#"
Box<T> :: struct {
  value: T
}

identity<T> :: (value: T) -> T {
  value
}

expose { Box, identity }
"#;
    assert_ok(&one("generics", body), "generics.lt");
}

#[test]
fn bytes_misuse_and_json_are_rejected() {
    let body = "bytes, json :: use \"std\"\n\nf :: () -> Utf8 { json.stringify(bytes.empty()) }\n\nexpose { f }\n";
    assert_has(
        &one("bytes_json", body),
        "bytes_json.lt",
        "in `json.stringify`",
    );
    let body = "bytes :: use \"std\"\n\nf :: () -> Bytes { bytes.from_utf8(1) }\n\nexpose { f }\n";
    assert_has(
        &one("bytes_arg", body),
        "bytes_arg.lt",
        "in `bytes.from_utf8`",
    );
    let body =
        "bytes :: use \"std\"\n\nf :: () -> Bytes { bytes.empty().bogus() }\n\nexpose { f }\n";
    assert_has(
        &one("bytes_method", body),
        "bytes_method.lt",
        "`Bytes` has no method `bogus`",
    );
    let body = "bytes :: use \"std\"\n\nf :: () -> Bool { bytes.empty() < 1 }\n\nexpose { f }\n";
    assert_has(
        &one("bytes_ord", body),
        "bytes_ord.lt",
        "comparison needs both sides",
    );
}

#[test]
fn decimal_literals_and_primitive_type() {
    let files = one(
        "dec",
        r#"
rate :: () -> Decimal<2> {
  1_000.50
}

total :: () -> Decimal<3> {
  d: Decimal<3> :: 0.000
  d
}

expose { rate, total }
"#,
    );
    assert_ok(&files, "dec.lt");

    let bad = one(
        "bad_dec_scale",
        "f :: () -> Decimal<28> { 1.00000000000000000000000000001 }\n\nexpose { f }\n",
    );
    assert_has(&bad, "bad_dec_scale.lt", "non-zero digit beyond scale 28");

    let bare = one("bare_dec", "f :: () -> Decimal { 1.0 }\n\nexpose { f }\n");
    assert_has(&bare, "bare_dec.lt", "unknown type `Decimal`");
}

#[test]
fn decimal_namespace_and_operators_typecheck() {
    let files = one(
        "decops",
        r#"
decimal { Rounding }, utf8 :: use "std"

add :: (a: Decimal<2>, b: Decimal<2>) -> Result<Decimal<2>, NumError> {
  decimal.add(a, b)
}

nested :: (a: Decimal<2>, b: Decimal<2>, c: Decimal<2>) -> Result<Decimal<2>, NumError> {
  a / (b / c)
}

compare :: (a: Decimal<2>, b: Decimal<2>) -> Bool {
  a < b
}

rounded :: (a: Decimal<2>) -> Result<Decimal<1>, NumError> {
  decimal.round(a, Rounding.HalfEven)
}

parse :: (s: Utf8) -> Option<Decimal<2>> {
  utf8.parse_decimal(s)
}

widen :: (n: I64) -> Result<Decimal<2>, NumError> {
  decimal.from_I64(n)
}

expose { add, compare, nested, parse, rounded, widen }
"#,
    );
    assert_ok(&files, "decops.lt");

    let wrong_error = one(
        "dec_bad_result",
        r#"
decimal :: use "std"

f :: (a: Decimal<2>, b: Decimal<2>) -> Bool {
  (decimal.add(a, b)) == b
}

expose { f }
"#,
    );
    assert_has(
        &wrong_error,
        "dec_bad_result.lt",
        "expected `Bool` as the function result, found `Result<Bool, NumError>`",
    );

    let wrong_round = one(
        "dec_bad_round",
        "decimal :: use \"std\"\n\nf :: (a: Decimal<2>) -> Result<Decimal<2>, NumError> { decimal.round(a, 2, 3) }\n\nexpose { f }\n",
    );
    assert_has(&wrong_round, "dec_bad_round.lt", "expects 2 argument");
}

#[test]
fn int_eq_ord_namespaces_typecheck() {
    let files = one(
        "numops",
        r#"
eq, int, ord :: use "std"

add :: (a: I64, b: I64) -> Result<I64, NumError> {
  int.add(a, b)
}

negate :: (a: I64) -> Result<I64, NumError> {
  int.neg(a)
}

same :: (a: I64, b: I64) -> Bool {
  eq.eq(a, b)
}

ordered :: (a: I64, b: I64) -> Bool {
  ord.lt(a, b) && ord.ge(a, b)
}

differ :: (a: I64, b: I64) -> Bool {
  eq.ne(a, b)
}

expose { add, differ, negate, ordered, same }
"#,
    );
    assert_ok(&files, "numops.lt");

    let bad_int = one(
        "bad_int_arg",
        "int :: use \"std\"\n\nf :: () -> Result<I64, NumError> { int.add(1.5, 2) }\n\nexpose { f }\n",
    );
    assert_has(&bad_int, "bad_int_arg.lt", "needs a fixed-width integer");

    let bad_ord = one(
        "bad_ord_arg",
        "ord :: use \"std\"\n\nf :: () -> Bool { ord.lt(true, false) }\n\nexpose { f }\n",
    );
    assert_has(&bad_ord, "bad_ord_arg.lt", "ord.lt");
}

#[test]
fn mixed_int_decimal_collection_literals_typecheck() {
    let files = one(
        "mixed_collections",
        r#"
dict { Dict }, list { List } :: use "std"

decimal_list :: () -> List<Decimal<1>> {
  xs :: [1.0, 2.5]
  xs
}

decimal_list_reversed :: () -> List<Decimal<1>> {
  xs :: [2.5, 1.0]
  xs
}

decimal_dict :: () -> Dict<Decimal<1>> {
  d :: ["a": 1.0, "b": 2.5]
  d
}

decimal_dict_reversed :: () -> Dict<Decimal<1>> {
  d :: ["a": 2.5, "b": 1.0]
  d
}

typed_list :: () -> List<Decimal<1>> {
  xs: List<Decimal<1>> :: [1.0, 2.5]
  xs
}

typed_dict :: () -> Dict<Decimal<1>> {
  d: Dict<Decimal<1>> :: ["a": 1.0, "b": 2.5]
  d
}

expose { decimal_dict, decimal_dict_reversed, decimal_list, decimal_list_reversed, typed_dict, typed_list }
"#,
    );
    assert_ok(&files, "mixed_collections.lt");
}

#[test]
fn incompatible_collection_literals_are_rejected() {
    let bad_list = one(
        "bad_mixed_list",
        r#"
f :: () -> I64 {
  xs :: [1, "a"]
  0
}

expose { f }
"#,
    );
    assert_has(&bad_list, "bad_mixed_list.lt", "in this list element");

    let bad_dict = one(
        "bad_mixed_dict",
        r#"
f :: () -> I64 {
  d :: ["a": 1, "b": "x"]
  0
}

expose { f }
"#,
    );
    assert_has(&bad_dict, "bad_mixed_dict.lt", "in this dict value");
}

#[test]
fn result_operands_are_rejected_in_comparisons() {
    let operator_cases = [
        (
            "cmp_eq",
            "f :: () -> Bool { (1 + 2) == (2 + 1) }\n\nexpose { f }\n",
        ),
        (
            "cmp_ne",
            "f :: (a: I64, b: I64) -> Bool { (a + b) != 0 }\n\nexpose { f }\n",
        ),
        (
            "cmp_lt",
            "f :: (a: I64, b: I64) -> Bool { (a + b) < b }\n\nexpose { f }\n",
        ),
    ];
    for (name, body) in operator_cases {
        let files = one(name, body);
        assert_has(
            &files,
            &format!("{name}.lt"),
            "expected `Bool` as the function result, found `Result<Bool, NumError>`",
        );
    }
    let explicit_cases = [
        (
            "eq_eq",
            "f :: (r: Result<I64, NumError>, p: I64) -> Bool { eq.eq(r, p) }\n\nexpose { f }\n",
        ),
        (
            "eq_ne",
            "f :: (r: Result<I64, NumError>, s: Result<I64, NumError>) -> Bool { eq.ne(r, s) }\n\nexpose { f }\n",
        ),
        (
            "ord_cmp",
            "f :: (r: Result<I64, NumError>) -> Ordering { ord.cmp(r, 1) }\n\nexpose { f }\n",
        ),
        (
            "ord_cmp_mix",
            "f :: (r: Result<I64, NumError>) -> Ordering { ord.cmp(1.5, r) }\n\nexpose { f }\n",
        ),
        (
            "ord_lt",
            "f :: (r: Result<I64, NumError>, s: Result<I64, NumError>) -> Bool { ord.lt(r, s) }\n\nexpose { f }\n",
        ),
        (
            "ord_ge_mix",
            "f :: (r: Result<I64, NumError>) -> Bool { ord.ge(r, 1.5) }\n\nexpose { f }\n",
        ),
    ];
    for (name, body) in explicit_cases {
        let prefix = if body.contains("ord.") {
            "ord { Ordering } :: use \"std\"\n\n"
        } else {
            "eq :: use \"std\"\n\n"
        };
        let files = one(name, &format!("{prefix}{body}"));
        assert_has(
            &files,
            &format!("{name}.lt"),
            "Result operand must be handled",
        );
    }
}

#[test]
fn expect_eq_and_not_equal_still_unwrap_numeric_results() {
    let files = one(
        "expect_results",
        r#"
expect :: use "std"

double :: (n: I64) -> Result<I64, NumError> {
  n * 2
}

numeric_results :: test {
  expect.eq(double(2), 4)
  expect.not_equal(double(2), 5)
}

expose { double }
"#,
    );
    assert_ok(&files, "expect_results.lt");
}

#[test]
fn nested_match_exhaustiveness_is_required() {
    let missing_none = one(
        "nested_missing_none",
        r#"
f :: (o: Option<Option<I64>>) -> I64 {
  match o {
    Some(Some(n)) => n
    None => 0
  }
}

expose { f }
"#,
    );
    assert_has(&missing_none, "nested_missing_none.lt", "not exhaustive");

    let missing_some = one(
        "nested_missing_some",
        r#"
f :: (o: Option<Option<I64>>) -> I64 {
  match o {
    Some(None) => 0
    None => -1
  }
}

expose { f }
"#,
    );
    assert_has(&missing_some, "nested_missing_some.lt", "not exhaustive");

    let complete = one(
        "nested_complete",
        r#"
f :: (o: Option<Option<I64>>) -> I64 {
  match o {
    Some(Some(n)) => n
    Some(None) => 0
    None => -1
  }
}

expose { f }
"#,
    );
    assert_ok(&complete, "nested_complete.lt");

    let wildcard = one(
        "nested_wild",
        r#"
f :: (o: Option<Option<I64>>) -> I64 {
  match o {
    Some(_) => 1
    None => 0
  }
}

expose { f }
"#,
    );
    assert_ok(&wildcard, "nested_wild.lt");

    let struct_partial = one(
        "nested_struct",
        r#"
Box :: struct { inner: Option<I64> }
f :: (b: Box) -> I64 {
  match b {
    Box { inner: Some(n) } => n
  }
}

expose { f }
"#,
    );
    assert_has(&struct_partial, "nested_struct.lt", "not exhaustive");
}

#[test]
fn decimal_if_branch_and_min_literal() {
    let files = one(
        "dec_if_widen",
        r#"
choose_a :: (c: Bool) -> Decimal<1> {
  if c { 1.0 } else { 2.5 }
}

choose_b :: (c: Bool) -> Decimal<1> {
  if c { 2.5 } else { 1.0 }
}

min_dec :: () -> Decimal<1> {
  -17014118346046923173168730371588410572.8
}

nested :: (c: Bool, d: Bool) -> Decimal<1> {
  if c { 1.0 } else if d { 2.5 } else { 3.0 }
}

expose { choose_a, choose_b, min_dec, nested }
"#,
    );
    assert_ok(&files, "dec_if_widen.lt");

    let bad_positive = one(
        "dec_pos_min",
        "f :: () -> Decimal<1> { 17014118346046923173168730371588410572.8 }\n\nexpose { f }\n",
    );
    assert_has(
        &bad_positive,
        "dec_pos_min.lt",
        "does not fit in `Decimal<1, I128>`",
    );
}

#[test]
fn fixed_integer_literals_default_to_i64_and_contextually_type() {
    let body = r#"
defaulted :: () -> I64 {
  x :: 42
  x
}

narrow :: () -> U8 { 255 }
signed_min :: () -> I8 { -128 }
wide :: () -> U128 { 340282366920938463463374607431768211455 }

expose { defaulted, narrow, signed_min, wide }
"#;
    assert_ok(&one("fixed_literals", body), "fixed_literals.lt");
}

#[test]
fn fixed_integer_literals_outside_the_target_range_are_rejected() {
    let too_big = one(
        "fixed_range",
        "f :: () -> U8 { 256 }\ng :: () -> I8 { 128 }\n\nexpose { f, g }\n",
    );
    assert_has(&too_big, "fixed_range.lt", "does not fit in `U8`");
    assert_has(&too_big, "fixed_range.lt", "does not fit in `I8`");

    let negative_unsigned = one("fixed_neg", "f :: () -> U8 { -1 }\n\nexpose { f }\n");
    assert_has(
        &negative_unsigned,
        "fixed_neg.lt",
        "negative integer literal does not fit in `U8`",
    );
}

#[test]
fn fixed_integer_operations_require_matching_widths_and_u64_shifts() {
    let mixed = one(
        "fixed_mixed",
        "f :: (a: U8, b: U16) -> Result<U8, NumError> { a + b }\n\nexpose { f }\n",
    );
    assert_has(&mixed, "fixed_mixed.lt", "same fixed-width type");

    let bad_shift = one(
        "fixed_shift",
        "f :: (a: U8, s: U32) -> U8 { a << s }\n\nexpose { f }\n",
    );
    assert_has(&bad_shift, "fixed_shift.lt", "expected `U64`");
}

#[test]
fn fixed_integer_receiver_conversions_typecheck() {
    let body = r#"
bytes :: use "std"

wrap :: (x: I8) -> U16 { x.to_U16() }
checked :: (x: I8) -> Option<U16> { x.try_to_U16() }
endian :: (b: Bytes) -> Option<I64> { bytes.get_i64_be(b, 0) }
put :: (b: Bytes, v: U32) -> Option<Bytes> { bytes.put_u32_le(b, 0, v) }

expose { checked, endian, put, wrap }
"#;
    assert_ok(&one("fixed_conv", body), "fixed_conv.lt");
}

#[test]
fn local_binding_shadows_package_function_in_call_position() {
    let body = r#"
double :: (x: I64) -> I64 { x }
use_it :: () -> Utf8 {
  double: (I64) -> Utf8 :: (x) => `v${x}`
  double(2)
}

expose { double, use_it }
"#;
    assert_ok(&one("shadow_call", body), "shadow_call.lt");
}

#[test]
fn decimal_multiplication_keeps_literal_scale() {
    let body = r#"
mul_a :: (a: Decimal<2>) -> Result<Decimal<3>, NumError> { a * 1.5 }
mul_b :: (rate: Decimal<1>) -> Result<Decimal<3>, NumError> { rate * 0.25 }

expose { mul_a, mul_b }
"#;
    assert_ok(
        &one("decimal_literal_scale", body),
        "decimal_literal_scale.lt",
    );
}

#[test]
fn decimal_rounding_operands_share_width_and_contextualize_literals() {
    let ok = one(
        "decimal_round_ok",
        "decimal { Rounding } :: use \"std\"\n\nf :: (a: Decimal<2, I64>) -> Result<Decimal<2, I64>, NumError> {\n  decimal.add_round(a, 0.01, Rounding.HalfUp)\n}\n\nexpose { f }\n",
    );
    assert_ok(&ok, "decimal_round_ok.lt");

    let bad = one(
        "decimal_round_width",
        "decimal { Rounding } :: use \"std\"\n\nf :: (a: Decimal<2, I64>, b: Decimal<2, I128>) -> Result<Decimal<2, I128>, NumError> {\n  decimal.add_round(a, b, Rounding.HalfUp)\n}\n\nexpose { f }\n",
    );
    assert_has(&bad, "decimal_round_width.lt", "same Decimal width");
}

#[test]
fn local_values_can_use_stdlib_namespace_names() {
    let body = r#"
list, result :: use "std"

list_local :: () -> U64 {
  list :: [1, 2]
  list.len()
}
result_local :: () -> Bool {
  result: Result<I64, NumError> :: Ok(1)
  result.is_ok()
}

expose { list_local, result_local }
"#;
    assert_ok(&one("stdlib_local_names", body), "stdlib_local_names.lt");
}

#[test]
fn collection_keys_are_checked_after_declarations_resolve() {
    let body = r#"
map { Map } :: use "std"

Store :: api handle
Holder :: struct { store: Store }
keys :: (m: Map<Holder, I64>) -> U64 { m.len() }

expose { Holder, keys }
"#;
    assert_has(
        &one("late_map_key", body),
        "late_map_key.lt",
        "`Map` keys must support",
    );
}

#[test]
fn qualified_primitive_type_requires_a_known_package() {
    let body = "f :: (x: nowhere.U8) -> U8 { x }\n\nexpose { f }\n";
    assert_has(&one("qual_prim", body), "qual_prim.lt", "unknown");
}

#[test]
fn text_namespaces_accept_ascii_utf16_utf32_receivers() {
    let body = r#"
ascii, utf16, utf32 :: use "std"

a :: (s: Ascii) -> U64 { ascii.len(s) }
b :: (s: Utf16) -> U64 { utf16.len(s) }
c :: (s: Utf32) -> U64 { utf32.len(s) }

expose { a, b, c }
"#;
    assert_ok(&one("text_namespaces", body), "text_namespaces.lt");
}

#[test]
fn builtin_type_names_and_generics_are_reserved() {
    let struct_name = one(
        "reserved_builtin",
        "I64 :: struct { x: U8 }\n\nexpose { I64 }\n",
    );
    assert_has(
        &struct_name,
        "reserved_builtin.lt",
        "reserved built-in type name",
    );
    let generic_name = one(
        "reserved_generic",
        "Box<Bool> :: struct { x: Bool }\n\nexpose { Box }\n",
    );
    assert_has(
        &generic_name,
        "reserved_generic.lt",
        "reserved built-in type name",
    );
}

#[test]
fn return_only_generic_is_reported_without_partial_use_guard() {
    let body = "make<A, B> :: (a: A) -> B { a }\n\nexpose { make }";
    assert_has(
        &one("generic_ret", body),
        "generic_ret.lt",
        "appears only in the return type",
    );
}

#[test]
fn generic_struct_key_instantiation_is_checked() {
    let body = r#"
map { Map } :: use "std"

Store :: api handle
Box<T> :: struct { m: Map<T, I64> }
keys :: (b: Box<Store>) -> U64 { b.m.len() }

expose { Box, keys }
"#;
    assert_has(
        &one("generic_key", body),
        "generic_key.lt",
        "`Map` keys must support",
    );
}

#[test]
fn user_type_named_fn_is_not_a_function_type() {
    let body = r#"
fn :: struct {
  x: I64
}

id_fn :: (v: fn) -> fn {
  v
}

make :: () -> fn {
  fn(x: 1)
}

expose { id_fn, make }
"#;
    let messages = run(&one("fntype", body), "fntype.lt");
    // `fn` is a freed keyword, so the name-case rule is the only diagnostic;
    // resolution must treat it as the local struct, not as a function type.
    assert_eq!(messages.len(), 1, "{messages:#?}");
    assert!(messages[0].contains("PascalCase"), "{messages:#?}");
}

#[test]
fn native_packages_check_interface_without_bodies() {
    let native = r#"fs :: native {
  IoError :: enum {
    NotFound
    Denied
  }

  MAX_PATH: I64

  read :: (path: Utf8) -> Result<Utf8, IoError>
  open :: () -> I64

  expose { IoError, MAX_PATH, open, read }
}
"#;
    let app = r#"app :: package {
  fs :: use

  main :: () -> Result<Utf8, fs.IoError> {
    fs.read("x")
  }

  limit :: () -> I64 {
    fs.MAX_PATH
  }

  expose { limit, main }
}
"#;
    let messages = run(
        &[("fs.lt", native.to_string()), ("app.lt", app.to_string())],
        "app.lt",
    );
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:#?}");
}

#[test]
fn native_package_records_typed_signatures_and_impl_inventory() {
    let source = r#"fs :: native {
  IoError :: enum {
    NotFound
  }

  File :: struct {
    fd: I64
  }

  MAX_PATH: I64

  read :: (path: Utf8) -> Result<Utf8, IoError>
  close :: (file: File)
  size :: (file: File) -> I64

  expose { File, IoError, MAX_PATH, close, read, size }
}
"#;
    let mut loader = MapLoader::new();
    loader.add("fs.lt", source);
    let out = lt_hir::check_entries(&[PathBuf::from("fs.lt")], &mut loader);
    assert!(out.is_ok(), "{:#?}", out.diagnostics);
    let module = out
        .program
        .modules
        .iter()
        .find(|module| module.name == "fs")
        .expect("fs module");
    assert!(module.is_native);
    assert!(module.needs_provider());
    assert_eq!(
        module
            .impl_functions()
            .iter()
            .map(|function| function.name.as_str())
            .collect::<Vec<_>>(),
        vec!["read", "close", "size"]
    );
    assert_eq!(
        module
            .impl_bindings()
            .iter()
            .map(|binding| binding.name.as_str())
            .collect::<Vec<_>>(),
        vec!["MAX_PATH"]
    );

    let read = out.program.find_fn(module.id, "read").expect("read");
    assert_eq!(read.params.len(), 1);
    assert_eq!(read.params[0].0, "path");
    assert_eq!(read.params[0].1.to_string(), "Utf8");
    assert_eq!(read.ret.to_string(), "Result<Utf8, IoError>");
    let max = out
        .program
        .find_binding(module.id, "MAX_PATH")
        .expect("MAX_PATH");
    assert_eq!(max.ty.to_string(), "I64");
}

#[test]
fn type_only_and_empty_native_packages_need_no_provider() {
    let source = r#"types :: native {
  Box<T> :: struct {
    value: T
  }

  Mode :: enum {
    A
    B
  }

  Handle :: api handle

  expose { Box, Mode }
}
"#;
    let mut loader = MapLoader::new();
    loader.add("types.lt", source);
    let out = lt_hir::check_entries(&[PathBuf::from("types.lt")], &mut loader);
    assert!(out.is_ok(), "{:#?}", out.diagnostics);
    let module = out
        .program
        .modules
        .iter()
        .find(|module| module.name == "types")
        .expect("types module");
    assert!(module.is_native);
    assert!(!module.needs_provider());
    assert!(module.impl_functions().is_empty());
    assert!(module.impl_bindings().is_empty());

    let normal = "plain :: package {\n  Id :: struct { value: I64 }\n  f :: () -> I64 { 1 }\n  N: I64 :: 2\n\n  expose { Id, N, f }\n}\n";
    let mut loader = MapLoader::new();
    loader.add("plain.lt", normal);
    let out = lt_hir::check_entries(&[PathBuf::from("plain.lt")], &mut loader);
    assert!(out.is_ok(), "{:#?}", out.diagnostics);
    let module = out
        .program
        .modules
        .iter()
        .find(|module| module.name == "plain")
        .expect("plain module");
    assert!(!module.is_native);
    assert!(!module.needs_provider());
    assert!(module.impl_functions().is_empty());
    assert!(module.impl_bindings().is_empty());
}

#[test]
fn native_package_rejects_interface_violations() {
    let cases = [
        (
            "a :: native {\n  f :: () -> I64 { 1 }\n\n  expose { f }\n}\n",
            "cannot have a body",
        ),
        (
            "a :: native {\n  X: I64 :: 1\n\n  expose { X }\n}\n",
            "initializer",
        ),
        (
            "a :: native {\n  X :: 1\n\n  expose { X }\n}\n",
            "must have an explicit type",
        ),
        (
            "a :: native {\n  t :: test {}\n\n  expose { t }\n}\n",
            "`test` declarations are not allowed in a native package",
        ),
        (
            "a :: native {\n  f<T> :: (x: T) -> T\n\n  expose { f }\n}\n",
            "generic parameters are not allowed",
        ),
    ];
    for (source, needle) in cases {
        let messages = run(&[("a.lt", source.to_string())], "a.lt");
        assert!(
            messages.iter().any(|message| message.contains(needle)),
            "expected `{needle}` for {source:?}, got {messages:#?}"
        );
    }

    // The checker also rejects these rules when the parsed AST is supplied
    // directly, independent of parser diagnostics.
    for (source, needle) in [
        (
            "a :: native {\n  f :: () -> I64 { 1 }\n\n  expose { f }\n}\n",
            "cannot have a body",
        ),
        (
            "a :: native {\n  X: I64 :: 1\n\n  expose { X }\n}\n",
            "cannot have an initializer",
        ),
        (
            "a :: native {\n  t :: test {}\n\n  expose { t }\n}\n",
            "`test` declarations are not allowed",
        ),
        (
            "a :: native {\n  f<T> :: (x: T) -> T\n\n  expose { f }\n}\n",
            "generic parameters are not allowed",
        ),
    ] {
        let mut loader = MapLoader::new();
        loader.add("a.lt", source);
        let loaded = lt_hir::load(&[PathBuf::from("a.lt")], &mut loader);
        let (_, diagnostics, _, _) = lt_hir::check_program(loaded.program);
        assert!(
            diagnostics
                .iter()
                .any(|(_, diagnostic)| diagnostic.message.contains(needle)),
            "expected checker diagnostic `{needle}` for {source:?}, got {diagnostics:#?}"
        );
    }
}

// ---------------------------------------------------- import v5 / stdlib migration

#[test]
fn import_v5_multi_spec_aliases_items_and_receiver_sugar() {
    let body = r#"
list as arr { List as Items }, map as obj { Map as Lookup } :: use "std"

roundtrip :: (xs: Items<I64>, m: Lookup<Utf8, I64>) -> Items<I64> {
  ys :: xs.map((x) => x)
  obj.len(m)
  ys
}

expose { roundtrip }
"#;
    assert_ok(&one("import_v5", body), "import_v5.lt");
}

#[test]
fn import_alias_enables_receiver_sugar() {
    let body = r#"
list as arr :: use "std"

same :: (xs: arr.List<I64>) -> arr.List<I64> {
  xs.map((x) => x)
}

expose { same }
"#;
    assert_ok(&one("alias_receiver", body), "alias_receiver.lt");
}

#[test]
fn old_import_and_destructuring_forms_are_rejected() {
    let cases = [
        ("arr :: import list", "use source must come before `:: use`"),
        (
            "models { User } :: import from \"dep\"",
            "`from` was removed from use declarations",
        ),
        (
            "* :: import \"std\"",
            "wildcard use declarations are not supported",
        ),
        ("money { P :: Price } :: import", "old use item alias"),
        ("export money { P } :: import", "`export` was removed"),
    ];
    for (import, needle) in cases {
        let body = format!("{import}\n\nf :: () -> I64 {{ 1 }}\n\nexpose {{ f }}\n");
        assert_has(&one("old_import", &body), "old_import.lt", needle);
    }

    let body = r#"
Point :: struct { x: I64 }

f :: (p: Point) -> I64 {
  Point { horizontal :: x } :: p
  0
}

expose { Point, f }
"#;
    assert_has(
        &one("old_destructure", body),
        "old_destructure.lt",
        "old destructuring alias",
    );
}

#[test]
fn destructuring_alias_uses_as_and_match_patterns_keep_colons() {
    let body = r#"
Point :: struct {
  x: I64
  y: I64
}

sum_alias :: (p: Point) -> Result<I64, NumError> {
  Point { x as horizontal, y } :: p
  horizontal + y
}

bump_alias :: (p: Point) -> Point {
  Point { x as horizontal, y } := p
  horizontal = y
  Point(x: horizontal, y: y)
}

same_coords :: (p: Point) -> Bool {
  match p {
    Point { x: px, y } => px == y
  }
}

expose { Point, bump_alias, same_coords, sum_alias }
"#;
    assert_ok(&one("destructure_v5", body), "destructure_v5.lt");
}

#[test]
fn from_and_as_are_ordinary_identifiers() {
    let body = r#"
from :: () -> I64 { 1 }
as :: () -> I64 { 2 }

same :: () -> Bool {
  from() == as()
}

expose { as, from, same }
"#;
    assert_ok(&one("identifiers", body), "identifiers.lt");
}

#[test]
fn library_types_require_std_imports() {
    let cases = [
        ("List", "<I64>"),
        ("Map", "<Utf8, I64>"),
        ("Entry", "<Utf8, I64>"),
        ("Dict", "<I64>"),
        ("Set", "<I64>"),
        ("Array", "<I64>"),
        ("Ordering", ""),
        ("Rounding", ""),
        ("Value", ""),
        ("JsonNumber", ""),
    ];
    for (name, args) in cases {
        let body = format!("f :: (v: {name}{args}) -> I64 {{ 0 }}\n\nexpose {{ f }}\n");
        assert_has(
            &one("missing_type", &body),
            "missing_type.lt",
            &format!("unknown type `{name}`"),
        );
    }
}

#[test]
fn std_functions_require_std_imports() {
    let cases = [
        ("list", "xs :: [1, 2]\n  list.len(xs)"),
        ("map", "m :: map.empty()\n  0"),
        ("dict", "d :: [\"a\": 1]\n  dict.len(d)"),
        ("set", "s :: set.empty()\n  0"),
        ("array", "a :: [1, 2]\n  array.get(a, 0)\n  0"),
        ("option", "option.unwrap_or(Some(1), 0)"),
        ("result", "result.unwrap_or(Ok(1), 0)"),
        ("utf8", "utf8.len(\"x\")"),
        ("ascii", "ascii.len(\"x\")"),
        ("bytes", "bytes.empty()\n  0"),
        ("display", "display.to_string(1)"),
        ("json", "json.parse(\"{}\")\n  0"),
        ("decimal", "decimal.add(1.0, 1.0)\n  0"),
        ("int", "int.add(1, 2)\n  0"),
        ("eq", "eq.eq(1, 2)"),
        ("ord", "ord.cmp(1, 2)\n  0"),
        ("expect", "expect.true(true)\n  0"),
    ];
    for (package, expr) in cases {
        let body = format!("f :: () -> I64 {{\n  {expr}\n}}\n\nexpose {{ f }}\n");
        assert_has(
            &one("missing_std", &body),
            "missing_std.lt",
            &format!("unknown type or value `{package}`"),
        );
    }
}

#[test]
fn receiver_sugar_requires_home_package_import() {
    let body = r#"
f :: () -> I64 {
  xs :: [1, 2]
  ys :: xs.map((x) => x)
  0
}

expose { f }
"#;
    assert_has(
        &one("recv_list", body),
        "recv_list.lt",
        "add `list :: use \"std\"` to this package",
    );

    let body = r#"
f :: (o: Option<I64>) -> Option<I64> {
  o.map((x) => x)
}

expose { f }
"#;
    assert_has(
        &one("recv_option", body),
        "recv_option.lt",
        "add `option :: use \"std\"` to this package",
    );

    let body = r#"
f :: (s: Utf8) -> U64 {
  s.len()
}

expose { f }
"#;
    assert_has(
        &one("recv_utf8", body),
        "recv_utf8.lt",
        "add `utf8 :: use \"std\"` to this package",
    );

    let body = r#"
f :: (b: Bytes) -> U64 {
  b.len()
}

expose { f }
"#;
    assert_has(
        &one("recv_bytes", body),
        "recv_bytes.lt",
        "add `bytes :: use \"std\"` to this package",
    );

    let body = r#"
list { List } :: use "std"

f :: () -> List<I64> {
  xs :: [1, 2]
  xs.map((x) => x)
}

expose { f }
"#;
    assert_ok(&one("recv_enabled", body), "recv_enabled.lt");

    let body = r#"
option :: use "std"

f :: (o: Option<I64>) -> Option<I64> {
  if option.is_none(o) {
    None
  } else {
    o.map((x) => x)
  }
}

expose { f }
"#;
    assert_ok(&one("recv_option_enabled", body), "recv_option_enabled.lt");

    let body = r#"
a :: (x: I8) -> U16 { x.to_U16() }
b :: (x: I8) -> Option<U16> { x.try_to_U16() }
c :: (s: Utf8) -> Option<Bytes> { s.to_bytes() }
d :: (s: Utf8) -> Option<Ascii> { s.to_ascii() }
e :: (b: Bytes) -> Option<Utf8> { b.to_utf8() }

expose { a, b, c, d, e }
"#;
    assert_ok(&one("core_conversions", body), "core_conversions.lt");
}

#[test]
fn display_and_interpolation_follow_core_boundary() {
    let body = r#"
interpolate :: (n: I64) -> Utf8 {
  `n=${n}`
}

expose { interpolate }
"#;
    assert_ok(&one("interpolate", body), "interpolate.lt");

    let body = r#"
show :: (n: I64) -> Utf8 {
  display.to_string(n)
}

expose { show }
"#;
    assert_has(
        &one("display_missing", body),
        "display_missing.lt",
        "unknown type or value `display`",
    );

    let body = r#"
display :: use "std"

show :: (n: I64) -> Utf8 {
  display.to_string(n)
}

expose { show }
"#;
    assert_ok(&one("display_ok", body), "display_ok.lt");

    let body = r#"
show :: (n: I64) -> Utf8 {
  n.to_string()
}

expose { show }
"#;
    assert_has(
        &one("to_string_missing", body),
        "to_string_missing.lt",
        "`to_string` comes from std package `display`; add `display :: use \"std\"` to this package",
    );

    let body = r#"
display :: use "std"

show_direct :: (n: I64) -> Utf8 {
  display.to_string(n)
}

show_receiver :: (n: I64) -> Utf8 {
  n.to_string()
}

expose { show_direct, show_receiver }
"#;
    assert_ok(&one("display_both", body), "display_both.lt");

    let body = r#"
Price :: struct {
  amount: I64
}

to_string :: (p: Price) -> Utf8 {
  `price=${p.amount}`
}

show :: (p: Price) -> Utf8 {
  p.to_string()
}

expose { Price, show, to_string }
"#;
    assert_ok(&one("to_string_override", body), "to_string_override.lt");
}

#[test]
fn expect_requires_import_and_test_context() {
    let body = r#"
f :: () -> I64 {
  expect.true(true)
  0
}

expose { f }
"#;
    assert_has(
        &one("expect_no_import", body),
        "expect_no_import.lt",
        "unknown type or value `expect`",
    );

    let body = r#"
expect :: use "std"

f :: () -> I64 {
  expect.true(true)
  0
}

expose { f }
"#;
    assert_has(
        &one("expect_outside_test", body),
        "expect_outside_test.lt",
        "only available inside",
    );

    let body = r#"
expect :: use "std"

ok :: test {
  expect.true(true)
}
"#;
    assert_ok(&one("expect_in_test", body), "expect_in_test.lt");
}

#[test]
fn operators_work_without_packages_but_explicit_helpers_require_import() {
    let body = r#"
add :: (a: I64, b: I64) -> Result<I64, NumError> {
  a + b
}

same :: (a: I64, b: I64) -> Bool {
  a == b
}

less :: (a: I64, b: I64) -> Bool {
  a < b
}

expose { add, less, same }
"#;
    assert_ok(&one("operators_core", body), "operators_core.lt");

    let cases = [
        (
            "f :: (a: I64, b: I64) -> Result<I64, NumError> { int.add(a, b) }\n\nexpose { f }\n",
            "int",
        ),
        (
            "f :: (a: I64, b: I64) -> Bool { eq.eq(a, b) }\n\nexpose { f }\n",
            "eq",
        ),
        (
            "f :: (a: I64, b: I64) -> Bool { ord.lt(a, b) }\n\nexpose { f }\n",
            "ord",
        ),
    ];
    for (body, package) in cases {
        assert_has(
            &one("missing_helper", body),
            "missing_helper.lt",
            &format!("unknown type or value `{package}`"),
        );
    }
}

#[test]
fn std_items_can_be_re_exported_per_item() {
    let facade = r#"
facade :: package {
  json { Value as JSONValue, parse as parse_json }, utf8 { len as text_len } :: use "std"

  parse_len :: (s: Utf8) -> U64 {
    match parse_json(s) {
      Ok(_) => text_len(s)
      Err(_) => 0
    }
  }

  expose { JSONValue, parse_len, text_len }
}
"#;
    let app = r#"
app :: package {
  facade { JSONValue, text_len } :: use

  id :: (v: JSONValue) -> JSONValue {
    v
  }

  len_of :: (s: Utf8) -> U64 {
    text_len(s)
  }

  expose { id, len_of }
}
"#;
    let out = run(
        &[
            ("facade.lt", facade.to_string()),
            ("app.lt", app.to_string()),
        ],
        "app.lt",
    );
    assert!(out.is_empty(), "unexpected diagnostics: {out:#?}");

    let not_exported = r#"
app :: package {
  facade { parse_json } :: use

  f :: (s: Utf8) -> Utf8 {
    s
  }

  expose { f }
}
"#;
    let out = run(
        &[
            ("facade.lt", facade.to_string()),
            ("not_exported.lt", not_exported.to_string()),
        ],
        "not_exported.lt",
    );
    assert!(
        out.iter()
            .any(|message| message.contains("package `facade` has no `parse_json`")),
        "expected non-exported item rejection, got {out:#?}"
    );
}

#[test]
fn non_exported_item_in_a_mixed_export_import_stays_local() {
    let money = r#"
money :: package {
  Price :: struct { amount: I64 }
  format :: (p: Price) -> Utf8 { "x" }

  expose { Price, format }
}
"#;
    let facade = r#"
facade :: package {
  money { Price as P, format } :: use

  label :: (p: P) -> Utf8 {
    format(p)
  }

  expose { P, label }
}
"#;
    let app = r#"
app :: package {
  facade { P } :: use

  make :: () -> P {
    P(amount: 1)
  }

  expose { make }
}
"#;
    let out = run(
        &[
            ("money.lt", money.to_string()),
            ("facade.lt", facade.to_string()),
            ("app.lt", app.to_string()),
        ],
        "app.lt",
    );
    assert!(out.is_empty(), "unexpected diagnostics: {out:#?}");

    let bad_app = r#"
bad :: package {
  facade { format } :: use

  f :: () -> I64 { 1 }

  expose { f }
}
"#;
    let out = run(
        &[
            ("money.lt", money.to_string()),
            ("facade.lt", facade.to_string()),
            ("bad.lt", bad_app.to_string()),
        ],
        "bad.lt",
    );
    assert!(
        out.iter()
            .any(|message| message.contains("package `facade` has no `format`")),
        "expected local-only import item not re-exported, got {out:#?}"
    );
}

#[test]
fn unused_imports_are_checked_per_package_spec() {
    let body = r#"
list as arr, map as obj :: use "std"

f :: () -> U64 {
  xs :: [1, 2]
  arr.len(xs)
}

expose { f }
"#;
    let messages = run(&one("unused_spec", body), "unused_spec.lt");
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.contains("never used"))
            .count(),
        1,
        "{messages:#?}"
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("`obj` is never used")),
        "{messages:#?}"
    );

    let body = r#"
json { Value as JSONValue } :: use "std"

label :: () -> Utf8 {
  "x"
}

expose { JSONValue, label }
"#;
    assert_ok(&one("export_used", body), "export_used.lt");

    let body = r#"
json { Value, parse } :: use "std"

f :: (v: Value) -> Value {
  v
}

expose { f }
"#;
    assert_ok(&one("item_list_used", body), "item_list_used.lt");
}

#[test]
fn std_types_resolve_only_through_imports_and_qualifiers() {
    let body = r#"
decimal, json, list, map, ord :: use "std"

typed :: (
  xs: list.List<I64>,
  m: map.Map<Utf8, I64>,
  e: map.Entry<Utf8, I64>,
  o: ord.Ordering,
  r: decimal.Rounding,
  v: json.Value,
  n: json.JsonNumber,
) -> I64 { 0 }

expose { typed }
"#;
    assert_ok(&one("std_qualified_types", body), "std_qualified_types.lt");

    let body = r#"
decimal { Rounding }, json { Value, JsonNumber }, list { List }, map { Entry, Map }, ord { Ordering } :: use "std"

typed :: (
  xs: List<I64>,
  m: Map<Utf8, I64>,
  e: Entry<Utf8, I64>,
  o: Ordering,
  r: Rounding,
  v: Value,
  n: JsonNumber,
) -> I64 { 0 }

make_entry :: () -> Entry<Utf8, I64> {
  Entry(key: "a", value: 1)
}

expose { make_entry, typed }
"#;
    assert_ok(
        &one("std_destructured_types", body),
        "std_destructured_types.lt",
    );
}

#[test]
fn aliased_std_type_imports_work_in_annotations_and_patterns() {
    let body = r#"
json { Value as JSONValue }, list { List as Items }, map { Entry as PairEntry }, ord { Ordering as Cmp } :: use "std"

size :: (xs: Items<I64>) -> U64 {
  xs.len()
}

key :: (e: PairEntry<Utf8, I64>) -> Utf8 {
  e.key
}

make_entry :: () -> PairEntry<Utf8, I64> {
  PairEntry(key: "a", value: 1)
}

id_json :: (v: JSONValue) -> JSONValue {
  v
}

is_less :: (o: Cmp) -> Bool {
  match o {
    Cmp.Less => true
    Cmp.Equal => false
    Cmp.Greater => false
  }
}

expose { id_json, is_less, key, make_entry, size }
"#;
    assert_ok(&one("std_aliases", body), "std_aliases.lt");
}

#[test]
fn core_types_and_variants_need_no_import() {
    let body = r#"
typed :: (
  b: Bool,
  u8: U8,
  u16: U16,
  u32: U32,
  u64: U64,
  u128: U128,
  i8: I8,
  i16: I16,
  i32: I32,
  i64: I64,
  i128: I128,
  d: Decimal<2>,
  s: Ascii,
  t: Utf8,
  u16t: Utf16,
  u32t: Utf32,
  by: Bytes,
  o: Option<I64>,
  r: Result<I64, NumError>,
  p: Pair<I64, Utf8>,
) -> Option<I64> {
  Some(0)
}

ok :: (n: I64) -> Result<I64, NumError> {
  Ok(n)
}

none :: () -> Option<I64> {
  None
}

err :: () -> Result<I64, NumError> {
  Err(NumError.Overflow)
}

expose { err, none, ok, typed }
"#;
    assert_ok(&one("core_types", body), "core_types.lt");
}

#[test]
fn collection_literals_work_without_type_imports() {
    let body = r#"
f :: () -> I64 {
  xs :: [1, 2]
  d :: ["a": 1, "b": 2]
  0
}

expose { f }
"#;
    assert_ok(&one("literals", body), "literals.lt");
}

#[test]
fn user_package_named_list_is_distinct_from_std_list() {
    let files = [
        (
            "list.lt",
            pkg(
                "list",
                "List :: struct { raw: I64 }\n\nlen :: (l: List) -> I64 { l.raw }\n\nexpose { List, len }\n",
            ),
        ),
        (
            "app.lt",
            file(
                "list as user_list :: use\nlist as std_list :: use \"std\"",
                "app",
                "from_user :: (l: user_list.List) -> I64 {\n  user_list.len(l)\n}\n\nfrom_std :: (xs: std_list.List<I64>) -> U64 {\n  std_list.len(xs)\n}\n\nexpose { from_std, from_user }\n",
            ),
        ),
    ];
    assert_ok(&files, "app.lt");
}

#[test]
fn user_package_named_value_is_allowed_and_separate_from_hidden_prelude() {
    let files = [
        (
            "value.lt",
            pkg(
                "value",
                "Value :: enum { Mine }\n\ntag :: (v: Value) -> I64 {\n  match v {\n    Value.Mine => 1\n  }\n}\n\nexpose { Value, tag }\n",
            ),
        ),
        (
            "app.lt",
            file(
                "value :: use",
                "app",
                "run :: () -> I64 {\n  value.tag(value.Value.Mine)\n}\n\nexpose { run }\n",
            ),
        ),
    ];
    assert_ok(&files, "app.lt");
}

#[test]
fn stdlib_type_names_are_not_reserved_for_user_declarations() {
    for name in [
        "List",
        "Map",
        "Dict",
        "Set",
        "Entry",
        "Ordering",
        "Rounding",
        "Value",
        "JsonNumber",
        "Array",
    ] {
        let struct_body = format!("{name} :: struct {{ value: I64 }}\n\nexpose {{ {name} }}");
        assert_ok(
            &one("user_struct_type", &struct_body),
            "user_struct_type.lt",
        );
        let enum_body = format!("{name} :: enum {{ A }}\n\nexpose {{ {name} }}");
        assert_ok(&one("user_enum_type", &enum_body), "user_enum_type.lt");
    }
}

#[test]
fn core_type_names_are_reserved_builtins() {
    for name in [
        "Bool", "U8", "U16", "U32", "U64", "U128", "I8", "I16", "I32", "I64", "I128", "Decimal",
        "Ascii", "Utf8", "Utf16", "Utf32", "Bytes", "Option", "Result", "NumError", "Pair",
    ] {
        let body = format!("{name} :: struct {{ value: I64 }}\n\nexpose {{ {name} }}");
        assert_has(
            &one("reserved_core", &body),
            "reserved_core.lt",
            &format!("`{name}` is a reserved built-in type name"),
        );
    }
}

#[test]
fn re_exported_std_type_keeps_its_nominal_type() {
    let facade = r#"
facade :: package {
  json { Value as JSONValue } :: use "std"

  expose { JSONValue }
}
"#;
    let app = r#"
app :: package {
  json { Value } :: use "std"
  facade { JSONValue } :: use

  same :: (v: Value) -> JSONValue {
    v
  }

  expose { same }
}
"#;
    let out = run(
        &[
            ("facade.lt", facade.to_string()),
            ("app.lt", app.to_string()),
        ],
        "app.lt",
    );
    assert!(out.is_empty(), "unexpected diagnostics: {out:#?}");
}

#[test]
fn aliased_imported_struct_pattern_matches_its_type() {
    let files = [
        (
            "models.lt",
            pkg("models", "Point :: struct { x: I64 }\n\nexpose { Point }\n"),
        ),
        (
            "app.lt",
            file(
                "models { Point as P } :: use",
                "app",
                "read :: (p: P) -> I64 {\n  match p {\n    P { x } => x\n  }\n}\n\nexpose { read }\n",
            ),
        ),
    ];
    assert_ok(&files, "app.lt");
}

#[test]
fn array_has_no_imported_type_spelling() {
    let body = r#"
array :: use "std"
f :: (xs: array.Array<I64>) -> U64 { 0 }

expose { f }
"#;
    assert_has(
        &one("array_type", body),
        "array_type.lt",
        "unknown type `array.Array`",
    );

    let body = r#"
array { Array } :: use "std"
"#;
    assert_has(
        &one("array_item", body),
        "array_item.lt",
        "package `array` has no `Array`",
    );
}

#[test]
fn to_string_gate_prefers_display_for_collections() {
    let body = r#"
display :: use "std"
show :: () -> Utf8 { [1, 2].to_string() }

expose { show }
"#;
    assert_ok(&one("list_to_string", body), "list_to_string.lt");

    let body = r#"
show :: () -> Utf8 { [1, 2].to_string() }

expose { show }
"#;
    assert_has(
        &one("list_to_string_missing", body),
        "list_to_string_missing.lt",
        "`to_string` comes from std package `display`; add `display :: use \"std\"` to this package",
    );
}

#[test]
fn display_is_unused_when_user_to_string_override_handles_call() {
    let body = r#"
display :: use "std"

Point :: struct {
  x: I64
}

to_string :: (p: Point) -> Utf8 {
  `Point(${p.x})`
}

show :: (p: Point) -> Utf8 {
  p.to_string()
}

expose { Point, show, to_string }
"#;
    assert_has(
        &one("display_unused_override", body),
        "display_unused_override.lt",
        "use `display` is never used",
    );
}

#[test]
fn qualified_std_struct_patterns_work() {
    let body = r#"
map { Entry } :: use "std"

get_value :: (e: Entry<Utf8, I64>) -> I64 {
  match e {
    map.Entry { key, value } => value
  }
}

expose { get_value }
"#;
    assert_ok(&one("std_struct_pattern", body), "std_struct_pattern.lt");
}

#[test]
fn non_type_std_export_in_type_position_is_reported() {
    let body = r#"
json :: use "std"
f :: (v: json.parse) -> I64 { 0 }

expose { f }
"#;
    assert_has(
        &one("std_non_type", body),
        "std_non_type.lt",
        "unknown type `json.parse`",
    );
}

#[test]
fn std_catalog_accepts_real_bytes_and_decimal_exports() {
    let body = r#"
bytes { get_u8_be, put_u8_be }, decimal { from_json_number }, json { JsonNumber } :: use "std"

read_be :: (b: Bytes) -> Option<U8> { get_u8_be(b, 0) }
write_be :: (b: Bytes) -> Option<Bytes> { put_u8_be(b, 0, 1) }
parse_num :: (n: JsonNumber) -> Option<Decimal<2>> {
  from_json_number(n)
}

expose { parse_num, read_be, write_be }
"#;
    assert_ok(&one("std_bytes_decimal", body), "std_bytes_decimal.lt");
}

#[test]
fn destructuring_keyword_named_std_exports_works() {
    let body = r#"
expect { true as check_true } :: use "std"

passes :: test {
  check_true(true)
}
"#;
    assert_ok(&one("std_keyword_item", body), "std_keyword_item.lt");
}

#[test]
fn mismatched_to_string_override_still_credits_display_import() {
    let body = r#"
display :: use "std"

Point :: struct {
  x: I64
}

Line :: struct {
  y: I64
}

to_string :: (p: Point) -> Utf8 {
  `Point(${p.x})`
}

show :: (l: Line) -> Utf8 {
  l.to_string()
}

expose { Line, Point, show, to_string }
"#;
    assert_ok(
        &one("display_used_for_other_type", body),
        "display_used_for_other_type.lt",
    );
}

#[test]
fn specialized_generic_to_string_override_still_credits_display_for_other_instantiation() {
    let body = r#"
display :: use "std"

Box<T> :: struct {
  value: T
}

to_string :: (b: Box<I64>) -> Utf8 {
  "i64"
}

show :: (b: Box<Utf8>) -> Utf8 {
  b.to_string()
}

expose { Box, show, to_string }
"#;
    assert_ok(
        &one("generic_override_instantiation", body),
        "generic_override_instantiation.lt",
    );
}

#[test]
fn specialized_generic_to_string_override_falls_back_to_display_for_non_nominal_receiver() {
    let body = r#"
display :: use "std"

Box<T> :: struct {
  value: T
}

to_string :: (b: Box<I64>) -> Utf8 {
  "i64"
}

show :: (n: I64) -> Utf8 {
  n.to_string()
}

expose { Box, show, to_string }
"#;
    assert_ok(
        &one("generic_override_non_generic_fallback", body),
        "generic_override_non_generic_fallback.lt",
    );
}

#[test]
fn abi_surface_accepts_abi_safe_types() {
    let body = r#"
json { JsonNumber } :: use "std"

Store :: api abi handle

Label :: api abi enum {
  Empty
  Text(Utf8)
  Raw(Bytes)
}

Detail :: api abi struct {
  count: U32
  label: Label
}

Book :: api abi struct {
  title: Ascii
  title16: Utf16
  title32: Utf32
  pages: U64
  delta: I128
  small: I8
  active: Bool
  price: Decimal<2, I64>
  ratio: Decimal<2>
  json: JsonNumber
  data: Bytes
  flags: U8[4]
  detail: Detail
  label: Option<Label>
  score: Result<I64, NumError>
  callback: (I64) -> I64
  store: Store
}

apply :: api abi (f: (I64) -> I64, x: I64) -> I64 {
  f(x)
}

lookup :: api abi (id: I64, book: Option<Book>) -> Result<I64, NumError> {
  Ok(id)
}

pass_store :: api abi (s: Store) -> Store {
  s
}

ping :: api abi () {
}

expose { lookup }
"#;
    assert_ok(&one("ffi", body), "ffi.lt");
}

#[test]
fn abi_surface_rejects_collections_and_native_scalars() {
    for ty in ["List<I64>", "Map<Utf8, I64>", "Dict<I64>", "Set<I64>"] {
        let imports = match &ty[..ty.find('<').unwrap()] {
            "List" => "list { List } :: use \"std\"\n\n",
            "Map" => "map { Map } :: use \"std\"\n\n",
            "Dict" => "dict { Dict } :: use \"std\"\n\n",
            "Set" => "set { Set } :: use \"std\"\n\n",
            _ => "",
        };
        let body = format!("{imports}Bad :: api abi struct {{\n  value: {ty}\n}}\n");
        let messages = run(&one("ffi", &body), "ffi.lt");
        assert_eq!(messages.len(), 1, "{ty}: {messages:#?}");
        assert!(
            messages[0].contains(&format!("`{ty}` is native-only and not ABI-safe")),
            "{ty}: {messages:#?}"
        );
        assert!(
            messages[0].contains("collections are outside C ABI v1"),
            "{ty}: {messages:#?}"
        );
    }
}

#[test]
fn abi_surface_rejects_unsafe_types_nested_in_composites() {
    for ty in [
        "Option<List<I64>>",
        "Result<I64, Map<Utf8, I64>>",
        "List<I64>[2]",
        "(List<I64>) -> I64",
        "(I64) -> List<I64>",
    ] {
        let imports = if ty.contains("Map") {
            "map { Map } :: use \"std\"\n\n"
        } else {
            "list { List } :: use \"std\"\n\n"
        };
        let body = format!("{imports}Bad :: api abi struct {{\n  value: {ty}\n}}\n");
        let messages = run(&one("ffi", &body), "ffi.lt");
        assert_eq!(messages.len(), 1, "{ty}: {messages:#?}");
        assert!(
            messages[0].contains("is native-only and not ABI-safe"),
            "{ty}: {messages:#?}"
        );
    }
}

#[test]
fn abi_surface_rejects_generic_declarations() {
    for body in [
        "Box<T> :: api abi struct {\n  value: T\n}\n",
        "Either<T> :: api abi enum {\n  Empty\n  Just(T)\n}\n",
        "identity<T> :: api abi (value: T) -> T {\n  value\n}\n",
    ] {
        let messages = run(&one("ffi", body), "ffi.lt");
        assert_eq!(messages.len(), 1, "{body}: {messages:#?}");
        assert!(
            messages[0].contains("cannot be generic"),
            "{body}: {messages:#?}"
        );
        assert!(
            messages[0].contains("generic declarations are not ABI-safe"),
            "{body}: {messages:#?}"
        );
    }
}

#[test]
fn abi_recursive_by_value_types_are_rejected_once() {
    let body = "Node :: api abi enum {\n  Leaf\n  Next(Node)\n}\n";
    let messages = run(&one("ffi", body), "ffi.lt");
    assert_eq!(messages.len(), 1, "{messages:#?}");
    assert!(messages[0].contains("is recursive"), "{messages:#?}");
}

#[test]
fn abi_surface_rejects_api_types_not_marked_abi() {
    let body = r#"
Book :: api struct {
  title: Utf8
}

label :: api abi (b: Book) -> Utf8 {
  b.title
}
"#;
    let messages = run(&one("ffi", body), "ffi.lt");
    assert_eq!(messages.len(), 1, "{messages:#?}");
    assert!(
        messages[0].contains("`Book` is an `api` type but not ABI-safe"),
        "{messages:#?}"
    );
    assert!(
        messages[0].contains("declare it `api abi`"),
        "{messages:#?}"
    );
}

#[test]
fn abi_surface_rejects_non_api_types() {
    let body = r#"
Native :: struct {
  value: I64
}

read :: api abi (n: Native) -> I64 {
  n.value
}
"#;
    let messages = run(&one("ffi", body), "ffi.lt");
    assert_eq!(messages.len(), 1, "{messages:#?}");
    assert!(
        messages[0].contains("`Native` is not an `api abi` type"),
        "{messages:#?}"
    );
    assert!(
        messages[0].contains("declare `api abi Native :: struct`"),
        "{messages:#?}"
    );
}

#[test]
fn abi_surface_rejects_non_abi_handles() {
    let body = r#"
Store :: api handle

read :: api abi (s: Store) -> I64 {
  1
}
"#;
    let messages = run(&one("ffi", body), "ffi.lt");
    assert_eq!(messages.len(), 1, "{messages:#?}");
    assert!(
        messages[0].contains("`Store` is an `api` handle but not ABI-safe"),
        "{messages:#?}"
    );
    assert!(
        messages[0].contains("declare it `api abi Store :: handle`"),
        "{messages:#?}"
    );
}

#[test]
fn abi_procedures_reject_boundary_modes_and_native_packages() {
    let messages = run(
        &one("ffi", "f :: api(convert) abi () -> I64 { 1 }\n"),
        "ffi.lt",
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("cannot be combined with `abi`")),
        "{messages:#?}"
    );

    let messages = run(
        &[(
            "nat.lt",
            "nat :: native {\n  f :: api abi () -> I64\n}\n".to_string(),
        )],
        "nat.lt",
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("`api abi` is not supported in a `native` package")),
        "{messages:#?}"
    );
}

#[test]
fn nested_destructuring_reports_invalid_fields_and_paths() {
    let missing = r#"
Inner :: struct {
  x: I64
}
Outer :: struct {
  inner: Inner
  n: I64
}

bad :: (o: Outer) -> I64 {
  Outer { inner: Inner { missing }, n } :: o
  0
}

expose { Outer, bad }
"#;
    assert_has(
        &one("nested_missing", missing),
        "nested_missing.lt",
        "has no field `missing`",
    );

    let duplicate_field = r#"
Inner :: struct {
  x: I64
}
Outer :: struct {
  inner: Inner
  n: I64
}

bad :: (o: Outer) -> I64 {
  Outer { inner: Inner { x }, inner: Inner { x }, n } :: o
  0
}

expose { Outer, bad }
"#;
    assert_has(
        &one("nested_duplicate_field", duplicate_field),
        "nested_duplicate_field.lt",
        "field `inner` is destructured twice",
    );

    let non_struct = r#"
Inner :: struct {
  x: I64
}
Outer :: struct {
  inner: Inner
  n: I64
}

bad :: (o: Outer) -> I64 {
  Outer { n: Inner { x }, inner } :: o
  0
}

expose { Outer, bad }
"#;
    assert_has(
        &one("nested_non_struct", non_struct),
        "nested_non_struct.lt",
        "must be a struct, found `I64`",
    );

    let duplicate_binding = r#"
Inner :: struct {
  x: I64
}
Outer :: struct {
  inner: Inner
  n: I64
}

bad :: (o: Outer) -> I64 {
  Outer { inner: Inner { x }, n as x } :: o
  x
}

expose { Outer, bad }
"#;
    assert_has(
        &one("nested_duplicate_binding", duplicate_binding),
        "nested_duplicate_binding.lt",
        "`x` is already declared in this scope",
    );

    let wrong_path = r#"
Inner :: struct {
  x: I64
}
Other :: struct {
  x: I64
}
Outer :: struct {
  inner: Inner
  n: I64
}

bad :: (o: Outer) -> I64 {
  Outer { inner: Other { x }, n } :: o
  x
}

expose { Outer, bad }
"#;
    assert_has(
        &one("nested_wrong_path", wrong_path),
        "nested_wrong_path.lt",
        "nested destructuring type `Other` does not match field `inner` of type `Inner`",
    );
}

#[test]
fn expect_contains_rejects_bad_calls() {
    let arity = r#"
expect :: use "std"

bad :: test {
  expect.contains([1, 2])
}
"#;
    assert_has(
        &one("contains_arity", arity),
        "contains_arity.lt",
        "`expect.contains` expects 2 arguments",
    );

    let haystack = r#"
expect :: use "std"

bad :: test {
  expect.contains(1, 2)
}
"#;
    assert_has(
        &one("contains_haystack", haystack),
        "contains_haystack.lt",
        "`expect.contains` needs a List, Utf8, Map, Dict, or Set haystack",
    );

    let needle = r#"
expect :: use "std"

bad :: test {
  expect.contains([1, 2], "x")
}
"#;
    assert_has(
        &one("contains_needle", needle),
        "contains_needle.lt",
        "as the `expect.contains` needle",
    );

    let outside = r#"
expect :: use "std"

f :: () -> I64 {
  expect.contains([1], 1)
  0
}

expose { f }
"#;
    assert_has(
        &one("contains_outside", outside),
        "contains_outside.lt",
        "only available inside",
    );
}

#[test]
fn radix_literals_work_in_array_lengths_and_decimal_scale() {
    let body = r#"
Holder :: struct {
  cells: I64[0x4]
}

Money :: struct {
  amount: Decimal<0b10, I64>
}

read :: (h: Holder) -> Option<I64> {
  h.cells[0]
}

expose { Holder, Money, read }
"#;
    assert_ok(&one("radix_positions", body), "radix_positions.lt");

    let too_large = r#"
Bad :: struct {
  amount: Decimal<0x1D, I64>
}
"#;
    assert_has(
        &one("radix_scale", too_large),
        "radix_scale.lt",
        "scale must be an integer in 0..=28",
    );
}

#[test]
fn type_alias_is_transparent_and_generic_arity_is_checked() {
    let body = r#"
list { List } :: use "std"

Name :: Utf8
Rows<T> :: List<T>

make :: (s: Utf8) -> Name {
  s
}

read :: (rows: Rows<I64>) -> List<I64> {
  rows
}

expose { Name, Rows, make, read }
"#;
    assert_ok(&one("alias_basic", body), "alias_basic.lt");

    let bad_arity = r#"
list { List } :: use "std"

Rows<T> :: List<T>

f :: (rows: Rows<I64, I64>) -> List<I64> {
  rows
}

expose { Rows, f }
"#;
    assert_has(
        &one("alias_arity", bad_arity),
        "alias_arity.lt",
        "expects 1 type argument",
    );
}

#[test]
fn type_alias_names_require_pascal_case_with_lowercase() {
    assert_has(
        &one("alias_url", "URL :: Utf8\nexpose { URL }"),
        "alias_url.lt",
        "type alias `URL` must be `PascalCase` with at least one lowercase letter",
    );
    assert_has(
        &one("alias_id", "ID :: U64\nexpose { ID }"),
        "alias_id.lt",
        "type alias `ID` must be `PascalCase` with at least one lowercase letter",
    );

    let bindings = r#"
LIMIT :: 10
MAX_AMOUNT :: LIMIT

expose { LIMIT, MAX_AMOUNT }
"#;
    assert_ok(
        &one("alias_binding_disambiguation", bindings),
        "alias_binding_disambiguation.lt",
    );
}

#[test]
fn type_alias_cycles_are_rejected() {
    let direct = r#"
Loop :: Loop
expose { Loop }
"#;
    assert_has(
        &one("alias_direct_cycle", direct),
        "alias_direct_cycle.lt",
        "recursive",
    );

    let indirect = r#"
AliasA :: AliasB
AliasB :: AliasA
expose { AliasA, AliasB }
"#;
    assert_has(
        &one("alias_indirect_cycle", indirect),
        "alias_indirect_cycle.lt",
        "recursive",
    );
}

#[test]
fn type_alias_cycles_across_packages_are_rejected() {
    let a = file(
        "b :: use",
        "a",
        "AliasA :: b.AliasB\nshow :: (x: AliasA) -> AliasA { x }\nexpose { AliasA, show }",
    );
    let b = file(
        "a { AliasA } :: use",
        "b",
        "AliasB :: a.AliasA\nexpose { AliasB }",
    );
    assert_has(&[("a.lt", a), ("b.lt", b)], "a.lt", "cycle");
}

#[test]
fn type_alias_follows_exposure_and_re_exposure() {
    let private = [
        ("a.lt", pkg("a", "Secret :: Utf8")),
        (
            "b.lt",
            file(
                "a { Secret } :: use",
                "b",
                "read :: (s: Secret) -> Secret { s }\nexpose { read }",
            ),
        ),
    ];
    assert_has(&private, "b.lt", "private to package");

    let exported = [
        ("a.lt", pkg("a", "Name :: Utf8\nexpose { Name }")),
        (
            "b.lt",
            file(
                "a { Name } :: use",
                "b",
                "read :: (s: Name) -> Utf8 { s }\nexpose { Name, read }",
            ),
        ),
        (
            "c.lt",
            file(
                "b { Name } :: use",
                "c",
                "keep :: (s: Name) -> Name { s }\nexpose { keep }",
            ),
        ),
    ];
    assert_ok(&exported, "c.lt");
}

#[test]
fn literal_pattern_bool_exhaustiveness_and_guards() {
    let ok = r#"
label :: (b: Bool) -> Utf8 {
  match b {
    true => "yes"
    false => "no"
  }
}

expose { label }
"#;
    assert_ok(&one("lit_bool_ok", ok), "lit_bool_ok.lt");

    let missing = r#"
label :: (b: Bool) -> Utf8 {
  match b {
    true => "yes"
  }
}

expose { label }
"#;
    assert_has(
        &one("lit_bool_missing", missing),
        "lit_bool_missing.lt",
        "not exhaustive",
    );

    let guarded = r#"
label :: (b: Bool, flag: Bool) -> Utf8 {
  match b {
    true if flag => "yes"
    false => "no"
  }
}

expose { label }
"#;
    assert_has(
        &one("lit_bool_guarded", guarded),
        "lit_bool_guarded.lt",
        "not exhaustive",
    );
}

#[test]
fn literal_patterns_are_contextually_typed_and_checked() {
    let ok = r#"
pick :: (n: I8) -> Utf8 {
  match n {
    -128 => "min"
    -1 => "neg"
    0 => "zero"
    127 => "max"
    _ => "other"
  }
}

money :: (d: Decimal<2, I64>) -> Utf8 {
  match d {
    1.50 => "one-fifty"
    -0.25 => "neg"
    _ => "other"
  }
}

bytes_kind :: (b: Bytes) -> Utf8 {
  match b {
    b"\x00\xff" => "magic"
    _ => "other"
  }
}

text_kind :: (s: Utf8) -> Utf8 {
  match s {
    "hello" => "greeting"
    _ => "other"
  }
}

expose { pick, money, bytes_kind, text_kind }
"#;
    assert_ok(&one("lit_typed_ok", ok), "lit_typed_ok.lt");

    let out_of_range = r#"
pick :: (n: U8) -> Utf8 {
  match n {
    256 => "bad"
    _ => "ok"
  }
}

expose { pick }
"#;
    assert_has(
        &one("lit_range", out_of_range),
        "lit_range.lt",
        "does not fit in `U8`",
    );

    let mismatch = r#"
pick :: (n: I64) -> Utf8 {
  match n {
    "text" => "bad"
    _ => "ok"
  }
}

expose { pick }
"#;
    assert_has(
        &one("lit_mismatch", mismatch),
        "lit_mismatch.lt",
        "cannot match",
    );

    let decimal_scale = r#"
money :: (d: Decimal<2, I64>) -> Utf8 {
  match d {
    1.505 => "bad"
    _ => "ok"
  }
}

expose { money }
"#;
    assert_has(
        &one("lit_decimal_scale", decimal_scale),
        "lit_decimal_scale.lt",
        "scale",
    );
}

#[test]
fn literal_patterns_reject_duplicates_and_unreachable_arms() {
    let duplicate = r#"
pick :: (n: I64) -> Utf8 {
  match n {
    1 => "one"
    1 => "uno"
    _ => "other"
  }
}

expose { pick }
"#;
    assert_has(
        &one("lit_duplicate", duplicate),
        "lit_duplicate.lt",
        "duplicate literal pattern",
    );

    let unreachable = r#"
pick :: (n: I64) -> Utf8 {
  match n {
    _ => "other"
    1 => "one"
  }
}

expose { pick }
"#;
    assert_has(
        &one("lit_unreachable", unreachable),
        "lit_unreachable.lt",
        "unreachable",
    );

    let or_duplicate = r#"
pick :: (n: I64) -> Utf8 {
  match n {
    1 | 1 => "one"
    _ => "other"
  }
}

expose { pick }
"#;
    assert_has(
        &one("lit_or_duplicate", or_duplicate),
        "lit_or_duplicate.lt",
        "duplicate literal pattern",
    );
}

#[test]
fn comparison_auto_propagates_num_error_results() {
    let ok = r#"
compare_sum :: (a: I64, b: I64, c: I64, d: I64) -> Result<Bool, NumError> {
  a + b > c + d
}

same :: (a: I64, b: I64) -> Result<Bool, NumError> {
  a + 1 == b + 1
}

plain :: (a: I64, b: I64) -> Bool {
  a < b
}

expose { compare_sum, same, plain }
"#;
    assert_ok(&one("cmp_prop_ok", ok), "cmp_prop_ok.lt");

    let logic = r#"
bad :: (a: I64, b: I64) -> Bool {
  a + b > 0 && true
}

expose { bad }
"#;
    assert_has(&one("cmp_logic", logic), "cmp_logic.lt", "Bool");

    let arbitrary = r#"
fail :: () -> Result<I64, Utf8> {
  Err("no")
}

check :: () -> Bool {
  fail() == 1
}

expose { fail, check }
"#;
    assert_has(
        &one("cmp_arbitrary", arbitrary),
        "cmp_arbitrary.lt",
        "Result operand must be handled",
    );
}

#[test]
fn wave2_helpers_require_use_and_check_context() {
    let ok = r#"
utf8, option, result, hex, base64, expect :: use "std"

parse_i8 :: (s: Utf8) -> Option<I8> {
  utf8.parse(s)
}

parse_u8 :: (s: Utf8) -> Option<U8> {
  s.parse()
}

parse_bool :: (s: Utf8) -> Option<Bool> {
  utf8.parse_bool(s)
}

hex_enc :: (b: Bytes) -> Utf8 {
  hex.encode(b)
}

hex_dec :: (s: Utf8) -> Option<Bytes> {
  hex.decode(s)
}

b64_enc :: (b: Bytes) -> Utf8 {
  base64.encode(b)
}

b64_dec :: (s: Utf8) -> Option<Bytes> {
  base64.decode(s)
}

opt_chain :: (o: Option<I64>) -> Result<I64, Utf8> {
  o.filter((x) => x > 0).ok_or("bad")
}

opt_lazy :: (o: Option<I64>) -> Option<I64> {
  o.or_else(() => Some(1))
}

res_chain :: (r: Result<I64, Utf8>) -> I64 {
  r.or_else((e) => Err("bad")).unwrap_or_else((e) => 0)
}

expect_shapes :: test {
  o: Option<I64> :: Some(1)
  r: Result<I64, Utf8> :: Ok(2)
  expect.some(o)
  expect.ok(r)
}

expose { parse_i8, parse_u8, opt_chain, res_chain }
"#;
    assert_ok(&one("wave2_helpers", ok), "wave2_helpers.lt");

    let missing_context = r#"
utf8 :: use "std"

bad :: (s: Utf8) -> I64 {
  match utf8.parse(s) {
    _ => 0
  }
}

expose { bad }
"#;
    assert_has(
        &one("parse_no_context", missing_context),
        "parse_no_context.lt",
        "`Utf8.parse` needs a contextual fixed-width integer",
    );

    let expect_outside = r#"
expect :: use "std"

bad :: () -> I64 {
  expect.some(Some(1))
  0
}

expose { bad }
"#;
    assert_has(
        &one("expect_shape_outside", expect_outside),
        "expect_shape_outside.lt",
        "only available inside",
    );

    let wrong_shape = r#"
expect :: use "std"

bad :: test {
  expect.some(42)
}
"#;
    assert_has(
        &one("expect_shape_wrong", wrong_shape),
        "expect_shape_wrong.lt",
        "needs an `Option` value",
    );
}

#[test]
fn receiver_sugar_hex_base64_resolves_single_import_and_rejects_ambiguity() {
    let hex_only = r#"
expect, hex as h :: use "std"

roundtrip :: test {
  expect.eq(b"\x00\xff".encode(), "00ff")
  expect.eq("00FF".decode(), Some(b"\x00\xff"))
  expect.eq("0".decode(), None)
}
"#;
    assert_ok(&one("hex_receiver_only", hex_only), "hex_receiver_only.lt");

    let base64_only = r#"
expect, base64 { encode, decode } :: use "std"

roundtrip :: test {
  expect.eq(b"foobar".encode(), "Zm9vYmFy")
  expect.eq("Zm9vYmFy".decode(), Some(b"foobar"))
  expect.eq("Zg=".decode(), None)
}
"#;
    assert_ok(
        &one("base64_receiver_only", base64_only),
        "base64_receiver_only.lt",
    );

    let no_import = r#"
f :: (b: Bytes) -> Utf8 {
  b.encode()
}

expose { f }
"#;
    assert_has(
        &one("hex_receiver_missing", no_import),
        "hex_receiver_missing.lt",
        "add `hex :: use \"std\"` or `base64 :: use \"std\"` to this package",
    );

    let no_import_decode = r#"
f :: (s: Utf8) -> Option<Bytes> {
  s.decode()
}

expose { f }
"#;
    assert_has(
        &one("base64_receiver_missing", no_import_decode),
        "base64_receiver_missing.lt",
        "add `hex :: use \"std\"` or `base64 :: use \"std\"` to this package",
    );

    let ambiguous = r#"
hex, base64 :: use "std"

f :: (b: Bytes) -> Utf8 {
  b.encode()
}

expose { f }
"#;
    let messages = run(
        &one("hex_base64_ambiguous", ambiguous),
        "hex_base64_ambiguous.lt",
    );
    assert!(
        messages.iter().any(|message| {
            message.contains("ambiguous")
                && message.contains("`hex`")
                && message.contains("`base64`")
        }),
        "expected ambiguity diagnostic naming both packages, got {messages:#?}"
    );

    let ambiguous_decode = r#"
hex, base64 :: use "std"

f :: (s: Utf8) -> Option<Bytes> {
  s.decode()
}

expose { f }
"#;
    assert_has(
        &one("hex_base64_ambiguous_decode", ambiguous_decode),
        "hex_base64_ambiguous_decode.lt",
        "ambiguous",
    );
}

#[test]
fn or_else_rejects_mismatched_payload_types() {
    let option_bad = r#"
option :: use "std"

bad :: () -> Option<I64> {
  Some(1).or_else(() => Some("x"))
}

expose { bad }
"#;
    assert_has(
        &one("or_else_option_mismatch", option_bad),
        "or_else_option_mismatch.lt",
        "`or_else` needs a lambda returning `Option<I64>`",
    );

    let result_bad = r#"
result :: use "std"

bad :: (r: Result<I64, Utf8>) -> Result<I64, Utf8> {
  r.or_else((e) => Ok("x"))
}

expose { bad }
"#;
    assert_has(
        &one("or_else_result_mismatch", result_bad),
        "or_else_result_mismatch.lt",
        "`or_else` needs a lambda returning `Result<I64, _>`",
    );
}

#[test]
fn list_slice_take_drop_check_receiver_and_namespace_calls() {
    let body = r#"
list { List } :: use "std"

f :: (xs: List<I64>) -> List<I64> {
  a :: list.slice(xs, 0, 2)
  b :: xs.take(1)
  c :: list.drop(xs, 1)
  a.concat(b).concat(c)
}

expose { f }
"#;
    assert_ok(&one("list_helpers_ok", body), "list_helpers_ok.lt");
}

#[test]
fn list_slice_take_drop_report_argument_diagnostics() {
    let cases = [
        ("list.slice(xs, 0)", "`List.slice` expects 2 arguments"),
        ("list.take(xs, 0, 1)", "`List.take` expects 1 argument"),
        ("list.drop(xs)", "`List.drop` expects 1 argument"),
        (
            "list.slice(xs, \"a\", 1)",
            "expected `U64` in `List.slice`, found `Utf8`",
        ),
        ("xs.take(n)", "expected `U64` in `List.take`, found `I64`"),
        (
            "list.drop(xs, true)",
            "expected `U64` in `List.drop`, found `Bool`",
        ),
    ];
    for (expr, needle) in cases {
        let body = format!(
            "list {{ List }} :: use \"std\"\n\nf :: () -> List<I64> {{\n  xs :: [1, 2, 3]\n  n: I64 :: 1\n  ys :: {expr}\n  xs\n}}\n\nexpose {{ f }}\n"
        );
        assert_has(
            &one("list_helpers_bad_args", &body),
            "list_helpers_bad_args.lt",
            needle,
        );
    }
}

#[test]
fn list_slice_take_drop_receiver_sugar_requires_std_import() {
    for expr in ["xs.slice(0, 1)", "xs.take(1)", "xs.drop(1)"] {
        let body = format!(
            "f :: () -> I64 {{\n  xs :: [1, 2]\n  ys :: {expr}\n  0\n}}\n\nexpose {{ f }}\n"
        );
        assert_has(
            &one("list_helpers_no_import", &body),
            "list_helpers_no_import.lt",
            "add `list :: use \"std\"` to this package",
        );
    }
}

#[test]
fn list_flat_map_unique_min_max_check_calls() {
    let body = r#"
list { List } :: use "std"

flat :: (xs: List<I64>) -> List<I64> {
  list.flat_map(xs, (x) => [x, x])
}

flat_receiver :: (xs: List<I64>) -> List<I64> {
  xs.flat_map((x) => [x])
}

uniq :: (xs: List<I64>) -> List<I64> {
  list.unique(xs)
}

uniq_receiver :: (xs: List<I64>) -> List<I64> {
  xs.unique()
}

minimum :: (xs: List<I64>) -> Option<I64> {
  list.min(xs)
}

maximum :: (xs: List<I64>) -> Option<I64> {
  xs.max()
}

expose { flat, flat_receiver, maximum, minimum, uniq, uniq_receiver }
"#;
    assert_ok(&one("list_more_ok", body), "list_more_ok.lt");
}

#[test]
fn list_flat_map_unique_min_max_report_argument_diagnostics() {
    let cases = [
        ("list.flat_map(xs)", "`List.flat_map` expects 1 argument"),
        ("list.flat_map(xs, 1)", "`flat_map` needs a lambda argument"),
        (
            "list.flat_map(xs, (a, b) => [a])",
            "`flat_map` lambda expects 1 parameter(s), found 2",
        ),
        (
            "list.flat_map(xs, (x) => x)",
            "`List.flat_map` needs a lambda returning `List<_>`, found `I64`",
        ),
        (
            "list.unique(xs, 1)",
            "`unique` expects 0 argument(s), found 1",
        ),
        ("xs.unique(1)", "`unique` expects 0 argument(s), found 1"),
        ("list.min(xs, 1)", "`min` expects 0 argument(s), found 1"),
        ("xs.max(1)", "`max` expects 0 argument(s), found 1"),
    ];
    for (expr, needle) in cases {
        let body = format!(
            "list {{ List }} :: use \"std\"\n\nf :: () -> List<I64> {{\n  xs :: [1, 2, 3]\n  ys :: {expr}\n  xs\n}}\n\nexpose {{ f }}\n"
        );
        assert_has(
            &one("list_more_bad_args", &body),
            "list_more_bad_args.lt",
            needle,
        );
    }
}

#[test]
fn list_flat_map_unique_min_max_receiver_sugar_requires_std_import() {
    for expr in [
        "xs.flat_map((x) => [x])",
        "xs.unique()",
        "xs.min()",
        "xs.max()",
    ] {
        let body = format!(
            "f :: () -> I64 {{\n  xs :: [1, 2]\n  ys :: {expr}\n  0\n}}\n\nexpose {{ f }}\n"
        );
        assert_has(
            &one("list_more_no_import", &body),
            "list_more_no_import.lt",
            "add `list :: use \"std\"` to this package",
        );
    }
}

#[test]
fn list_unique_min_max_reject_handle_and_function_elements() {
    let handle_cases = [
        (
            "unique",
            "list.unique(xs)",
            "List<Store>",
            "cannot be compared",
        ),
        ("min", "list.min(xs)", "Option<Store>", "cannot be ordered"),
        ("max", "xs.max()", "Option<Store>", "cannot be ordered"),
    ];
    for (name, expr, ret_ty, needle) in handle_cases {
        let body = format!(
            "list {{ List }} :: use \"std\"\n\nStore :: api handle\n\nf :: api (xs: List<Store>) -> {ret_ty} {{\n  {expr}\n}}\n"
        );
        assert_has(
            &one(&format!("list_{name}_handle"), &body),
            &format!("list_{name}_handle.lt"),
            needle,
        );
    }

    let unique_fn = r#"
list { List } :: use "std"

Handler :: api struct {
  run: (I64) -> I64
}

f :: (xs: List<Handler>) -> List<Handler> {
  list.unique(xs)
}

expose { f }
"#;
    assert_has(
        &one("list_unique_fn", unique_fn),
        "list_unique_fn.lt",
        "cannot be compared",
    );

    let min_fn = r#"
list { List } :: use "std"

Handler :: api struct {
  run: (I64) -> I64
}

f :: (xs: List<Handler>) -> Option<Handler> {
  list.min(xs)
}

expose { f }
"#;
    assert_has(
        &one("list_min_fn", min_fn),
        "list_min_fn.lt",
        "cannot be ordered",
    );
}
