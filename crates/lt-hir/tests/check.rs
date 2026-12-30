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
  `Hi ${u.name}`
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
"#;

#[test]
fn package_with_struct_enum_and_functions() {
    assert_ok(&[("models.lt", pkg("models", USER))], "models.lt");
}

#[test]
fn receiver_sugar_calls_package_function() {
    let body = r#"
export Point :: struct {
  x: I64
  y: I64
}

export len :: (p: Point) -> Result<I64, NumError> {
  p.x + p.y
}

export use_it :: (p: Point) -> Result<I64, NumError> {
  p.len()
}
"#;
    assert_ok(&one("geo", body), "geo.lt");
}

#[test]
fn receiver_function_must_take_its_type_first() {
    let body = r#"
export Point :: struct {
  x: I64
}

export len :: (n: I64) -> I64 {
  n
}

export use_it :: (p: Point) -> I64 {
  p.len()
}
"#;
    assert_has(&one("geo", body), "geo.lt", "has no function `len`");
}

#[test]
fn construction_requires_named_arguments() {
    let body = r#"
export Point :: struct {
  x: I64
}

export origin :: () -> Point {
  Point(0)
}
"#;
    assert_has(&one("geo", body), "geo.lt", "named arguments");
}

#[test]
fn construction_requires_every_field() {
    let body = r#"
export Point :: struct {
  x: I64
  y: I64
}

export origin :: () -> Point {
  Point(x: 0)
}
"#;
    assert_has(&one("geo", body), "geo.lt", "missing field `y`");
}

#[test]
fn construction_rejects_unknown_field() {
    let body = r#"
export Point :: struct {
  x: I64
}

export origin :: () -> Point {
  Point(x: 0, z: 1)
}
"#;
    assert_has(&one("geo", body), "geo.lt", "has no field `z`");
}

#[test]
fn duplicate_field_is_reported() {
    let body = r#"
export Point :: struct {
  x: I64
  x: Utf8
}
"#;
    assert_has(&one("geo", body), "geo.lt", "duplicate field `x`");
}

#[test]
fn one_namespace_per_package() {
    let body = r#"
export Data :: struct {
  value: I64
}

export data :: (d: Data) -> I64 {
  d.value
}
"#;
    assert_has(&one("shapes", body), "shapes.lt", "declared more than once");
}

#[test]
fn type_names_are_pascal_case() {
    let body = "export user :: struct {\n  name: Utf8\n}\n";
    assert_has(&one("shapes", body), "shapes.lt", "PascalCase");
}

#[test]
fn value_names_are_snake_case() {
    let body = "export DoThing :: () -> I64 {\n  1\n}\n";
    assert_has(&one("shapes", body), "shapes.lt", "snake_case");
}

#[test]
fn package_binding_names_are_upper_snake_case() {
    let body = r#"
MAX_AMOUNT: I64 :: 1_000_000

export read :: () -> I64 {
  MAX_AMOUNT
}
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
export MaxAmount :: struct {
  value: I64
}
export Max_Amount :: struct {
  value: I64
}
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
expect :: import "std"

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
expect :: import "std"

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
export Role :: enum {
  Admin
  Member(I64)
  Guest
}

export ROLE_ADMIN :: 1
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
export ROLE_ADMIN :: 1

export Role :: enum {
  Admin
}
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
expect :: import "std"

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
expect :: import "std"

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
export Code :: enum {
  A_B
  AB
}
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
export Color :: enum {
  Red
}

Lt_MoneyColorRed :: struct {
  value: I64
}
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
export f :: () -> I64 {
  Bad_Name :: 2
  Bad_Name
}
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
export f :: () -> I64 {
  for x in 1 {
  }
  0
}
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
export f :: () -> I64 {
  g :: Some((x: I64) => x + 1)
  1
}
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
export f :: () -> I64 {
  gs :: [(x: I64) => x + 1]
  1
}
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
export f :: () -> I64 {
  g: Option<(I64) -> I64> :: Some((x: I64) => x + 1)
  1
}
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
export f :: () -> I64 {
  gs :: [(x: I64) => x + 1]
  first :: gs[0]
  1
}
"#;
    let messages = run(&one("functions", body), "functions.lt");
    assert_eq!(messages.len(), 1, "{messages:#?}");
}

#[test]
fn an_inferred_nominal_cannot_hold_a_function() {
    let body = r#"
export f :: () -> I64 {
  p :: Pair(first: (x: I64) => x + 1, second: 1)
  1
}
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
export f :: () -> I64 {
  h: Option<Missing> :: Some((x: I64) => x + 1)
  1
}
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
list { List } :: import "std"

export f :: (xs: List<I64>) -> I64 {
  xs.map((Bad_Name) => Bad_Name).len()
}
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
list { List } :: import "std"

export Point :: struct {
  x: I64
}

export f :: (xs: List<I64>, o: Option<I64>, p: Point) -> I64 {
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
                "models { User } :: import",
                "app",
                "export f :: (u: User) -> Utf8 {\n  u.name\n}",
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
                "models { User, greet } :: import",
                "app",
                "export hello :: (u: User) -> Utf8 {\n  greet(u)\n}",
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
                "export ORIGIN: Utf8 :: \"local\"\n\nexport User :: struct {\n  name: Utf8\n}",
            ),
        ),
        (
            "app.lt",
            file(
                "models :: import",
                "app",
                "export make :: () -> models.User {\n  models.User(name: models.ORIGIN)\n}",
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
                "models :: import",
                "app",
                "export read :: () -> Utf8 {\n  models.ORIGIN\n}",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "private to package `models`");
}

#[test]
fn import_must_name_a_package_that_exists() {
    let files = [
        ("alpha.lt", pkg("alpha", "export f :: () -> I64 {\n  1\n}")),
        ("beta.lt", file("missing { f } :: import", "beta", "")),
    ];
    assert_has(&files, "beta.lt", "was not found in the root project");
}

#[test]
fn package_names_are_unique_per_build() {
    let files = [
        (
            "one/shared.lt",
            pkg("shared", "export f :: () -> I64 {\n  1\n}"),
        ),
        (
            "two/shared.lt",
            pkg("shared", "export g :: () -> I64 {\n  2\n}"),
        ),
        (
            "app.lt",
            file(
                "shared { f } :: import\nshared :: import",
                "app",
                "export h :: () -> I64 {\n  f()\n}",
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
                "models { User } :: import",
                "app",
                "export User :: struct {\n  id: I64\n}\n\nexport make :: () -> User {\n  User(id: 1)\n}",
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
                "models :: import",
                "app",
                "export models :: () -> I64 {\n  1\n}\n\nexport read :: () -> I64 {\n  models()\n}",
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
            pkg("models", "export current :: () -> I64 {\n  1\n}"),
        ),
        (
            "app.lt",
            file(
                "models :: import",
                "app",
                "MODELS: I64 :: 1\n\nexport read :: () -> Result<I64, NumError> {\n  models.current() + MODELS\n}",
            ),
        ),
    ];
    assert_ok(&files, "app.lt");
}

#[test]
fn one_name_cannot_be_imported_twice() {
    let files = [
        ("alpha.lt", pkg("alpha", "export f :: () -> I64 {\n  1\n}")),
        (
            "beta.lt",
            file(
                "alpha { f, f as f } :: import",
                "beta",
                "export g :: () -> I64 {\n  f()\n}",
            ),
        ),
    ];
    assert_has(&files, "beta.lt", "`f` is imported twice in this file");
}

#[test]
fn destructured_name_cannot_repeat_the_qualifier() {
    let files = [
        (
            "alpha.lt",
            pkg("alpha", "export alpha :: () -> I64 {\n  1\n}"),
        ),
        (
            "beta.lt",
            file(
                "alpha { alpha } :: import",
                "beta",
                "export g :: () -> I64 {\n  alpha()\n}",
            ),
        ),
    ];
    assert_has(&files, "beta.lt", "`alpha` is imported twice in this file");
}

#[test]
fn import_qualifier_and_imported_type_may_differ_by_case() {
    let files = [
        (
            "user.lt",
            pkg("user", "export User :: struct { name: Utf8 }"),
        ),
        (
            "app.lt",
            file(
                "user { User } :: import",
                "app",
                "export read :: (u: User) -> Utf8 {\n  u.name\n}",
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
            pkg("money", "export Price :: struct { amount: I64 }"),
        ),
        (
            "app.lt",
            file(
                "money as Money :: import",
                "app",
                "export read :: () -> I64 {\n  Money.Price(amount: 1).amount\n}",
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
                "export Price :: struct {\n  amount: I64\n}\n\nexport format :: (p: Price) -> Utf8 {\n  \"x\"\n}\n\nexport MAX_AMOUNT: I64 :: 10",
            ),
        ),
        (
            "app.lt",
            file(
                "money { Price as P, format as fmt, MAX_AMOUNT } :: import",
                "app",
                "export read :: (p: P) -> Utf8 {\n  fmt(p)\n}\n\nexport read_amount :: () -> I64 {\n  MAX_AMOUNT\n}",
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
            pkg("money", "export Price :: struct { amount: I64 }"),
        ),
        (
            "app.lt",
            file(
                "money { Price as p } :: import",
                "app",
                "export read :: () -> I64 {\n  1\n}",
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
            pkg("money", "export format :: () -> I64 {\n  1\n}"),
        ),
        (
            "app.lt",
            file(
                "money { format as Format } :: import",
                "app",
                "export read :: () -> I64 {\n  1\n}",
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
                "export Price :: struct { amount: I64 }\n\nexport Cost :: struct { amount: I64 }",
            ),
        ),
        (
            "app.lt",
            file(
                "money { Price as AB, Cost as A_B } :: import",
                "app",
                "export read :: () -> I64 {\n  1\n}",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "is imported twice in this file");
}

#[test]
fn to_string_override_is_used_by_interpolation() {
    let body = r#"
export Price :: struct {
  amount: I64
}

export to_string :: (p: Price) -> Utf8 {
  `${p.amount}`
}

export show :: (p: Price) -> Utf8 {
  `price: ${p}`
}
"#;
    assert_ok(&one("money", body), "money.lt");
}

#[test]
fn non_exhaustive_match_is_reported() {
    let body = r#"
export Role :: enum {
  Admin
  Guest
}

export label :: (r: Role) -> Utf8 {
  match r {
    Role.Admin => "admin"
  }
}
"#;
    assert_has(&one("models", body), "models.lt", "not exhaustive");
}

#[test]
fn generic_struct_is_usable() {
    let body = r#"
export Box<T> :: struct {
  value: T
}

export unbox :: (b: Box<I64>) -> I64 {
  b.value
}
"#;
    assert_ok(&one("box", body), "box.lt");
}

#[test]
fn package_level_bindings_are_inferred() {
    let body = r#"
LIMIT :: 10

export at_limit :: (n: I64) -> Bool {
  n >= LIMIT
}
"#;
    assert_ok(&one("config", body), "config.lt");
}

#[test]
fn bindings_are_immutable() {
    let files = [
        ("config.lt", pkg("config", "export LIMIT :: 10")),
        (
            "app.lt",
            file(
                "config { LIMIT } :: import",
                "app",
                "export bump :: () -> I64 {\n  LIMIT = 11\n  LIMIT\n}",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "immutable");
}

#[test]
fn expect_is_only_available_in_tests() {
    let body = r#"
expect :: import "std"

export f :: () -> I64 {
  expect.eq(1, 1)
  0
}
"#;
    assert_has(&one("app", body), "app.lt", "only available inside");
}

#[test]
fn test_declaration_uses_expect() {
    let body = r#"
expect :: import "std"

export double :: (n: I64) -> Result<I64, NumError> {
  n * 2
}

doubles :: test {
  expect.eq(double(2), 4)
}
"#;
    assert_ok(&one("app", body), "app.lt");
}

#[test]
fn tagged_template_tag_is_a_package_function() {
    let body = r#"
list { List } :: import "std"

export query :: (parts: List<Utf8>, values: List<I64>) -> Utf8 {
  "q"
}

export find :: (id: I64) -> Utf8 {
  query`select ${id}`
}
"#;
    assert_ok(&one("sql", body), "sql.lt");
}

#[test]
fn jsx_tag_is_a_struct() {
    let body = r#"
list { List } :: import "std"

export Element :: struct {
  tag: Utf8
  children: List<Utf8>
}

export render :: () -> Element {
  <Element tag="div">hello</Element>
}
"#;
    assert_ok(&one("view", body), "view.lt");
}

#[test]
fn jsx_rejects_unknown_tag() {
    let body = r#"
export render :: () -> I64 {
  <Missing tag="div" />
  0
}
"#;
    assert_has(&one("view", body), "view.lt", "unknown struct `Missing`");
}

#[test]
fn jsx_empty_children_must_still_be_a_list() {
    let body = r#"
export Label :: struct {
  text: Utf8
  children: Utf8
}

export render :: () -> Label {
  <Label text="hello" />
}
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
list { List } :: import "std"

export Label :: struct {
  text: Utf8
  children: List<Utf8>
}

export render :: () -> Label {
  <Label text="hello" />
}
"#;
    assert_ok(&one("view", body), "view.lt");
}

#[test]
fn assigning_to_a_non_mut_local_is_reported() {
    let body = r#"
export f :: () -> I64 {
  x :: 1
  x = 2
  x
}
"#;
    assert_has(&one("app", body), "app.lt", "immutable");
}

#[test]
fn mutable_destructuring_bindings_can_be_assigned() {
    let body = r#"
result :: import "std"

export Point :: struct {
  x: I64
  y: I64
}

export bump :: (p: Point) -> I64 {
  Point { x, y } := p
  x = result.unwrap_or(y + 1, 0)
  x
}
"#;
    assert_ok(&one("app", body), "app.lt");
}

#[test]
fn immutable_destructuring_bindings_reject_assignment() {
    let body = r#"
export Point :: struct {
  x: I64
  y: I64
}

export bump :: (p: Point) -> I64 {
  Point { x, y } :: p
  x = y + 1
  x
}
"#;
    assert_has(&one("app", body), "app.lt", "is immutable");
}

#[test]
fn struct_field_types_are_checked() {
    let body = r#"
export Point :: struct {
  x: I64
}

export bad :: () -> Point {
  Point(x: "no")
}
"#;
    assert_has(&one("geo", body), "geo.lt", "expected `I64`");
}

#[test]
fn importing_a_missing_name_is_reported() {
    let files = [
        (
            "models.lt",
            pkg("models", "export f :: () -> I64 {\n  1\n}"),
        ),
        (
            "app.lt",
            file(
                "models { nowhere } :: import",
                "app",
                "export g :: () -> I64 {\n  1\n}",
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
                "export Point :: struct {\n  x: I64\n}\n\nsecret :: (p: Point) -> I64 {\n  42\n}",
            ),
        ),
        (
            "app.lt",
            file(
                "geo { Point } :: import",
                "app",
                "export peek :: (p: Point) -> I64 {\n  p.secret()\n}",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "`secret` is private to package `geo`");
}

#[test]
fn private_receiver_functions_work_inside_their_package() {
    let body = r#"
export Point :: struct {
  x: I64
}

secret :: (p: Point) -> I64 {
  42
}

export peek :: (p: Point) -> I64 {
  p.secret()
}
"#;
    assert_ok(&one("geo", body), "geo.lt");
}

#[test]
fn ordering_is_a_surface_type() {
    let body = "ord { Ordering } :: import \"std\"\n\nexport compare :: (a: I64, b: I64) -> Ordering {\n  ord.cmp(a, b)\n}\n";
    assert_ok(&one("compare", body), "compare.lt");
}

#[test]
fn embed_field_satisfies_the_base_parameter() {
    let body = r#"
export TableInfo :: struct {
  name: Utf8
}

export UsersTable :: struct {
  embed table_info: TableInfo
  id: IntColumn
}

export IntColumn :: struct {
  name: Utf8
}

export use_table :: (t: TableInfo) -> Utf8 {
  t.name
}

export call_it :: (u: UsersTable) -> Utf8 {
  use_table(u)
}
"#;
    assert_ok(&one("tables", body), "tables.lt");
}

#[test]
fn unrelated_struct_does_not_satisfy_the_base_parameter() {
    let body = r#"
export TableInfo :: struct {
  name: Utf8
}

export OtherTable :: struct {
  embed table_info: String
}

export IntColumn :: struct {
  name: Utf8
}

export UsersTable :: struct {
  embed table_info: TableInfo
  id: IntColumn
}

export use_table :: (t: TableInfo) -> Utf8 {
  t.name
}

export call_it :: (u: UsersTable) -> Utf8 {
  use_table(u)
}

export Unrelated :: struct {
  name: Utf8
}

export bad :: (u: Unrelated) -> Utf8 {
  use_table(u)
}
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
export TableInfo :: struct {
  name: Utf8
}

export UsersTable :: struct {
  embed table_info: TableInfo
  id: I64
}

export table_name :: (u: UsersTable) -> Utf8 {
  u.name
}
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
export TableInfo :: struct {
  name: Utf8
}

export UsersTable :: struct {
  embed table_info: TableInfo
  table_info: Utf8
}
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
export Row :: struct {
  embed: Utf8
  id: I64
}

export value :: (r: Row) -> Utf8 {
  r.embed
}
"#;
    assert_ok(&one("rows", body), "rows.lt");
}

#[test]
fn embed_requires_a_struct_type() {
    let body = r#"
export UsersTable :: struct {
  embed table_info: Utf8
  id: I64
}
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
export TableInfo :: struct {
  name: Utf8
}

export UsersBase :: struct {
  embed table_info: TableInfo
  id: I64
}

export UsersTable :: struct {
  embed users_base: UsersBase
  name: Utf8
}

export use_table :: (t: TableInfo) -> Utf8 {
  t.name
}

export bad :: (u: UsersTable) -> Utf8 {
  use_table(u)
}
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
export TableInfo :: struct {
  name: Utf8
}

export UsersTable :: struct {
  embed table_info: TableInfo
  id: I64
}

export pair<T> :: (a: T, b: T) -> T {
  a
}

export call_it :: (t: TableInfo, u: UsersTable) -> TableInfo {
  pair(t, u)
}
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
export Base :: struct {
  label: Utf8
}

export Derived :: struct {
  embed base: Base
  count: I64
}

export pick :: (flag: Bool) -> Base {
  if flag { Base(label: "a") } else { Derived(base: Base(label: "b"), count: 1) }
}
"#;
    assert_has(&one("pick", body), "pick.lt", "in this `else` branch");
}

#[test]
fn embed_does_not_widen_between_match_arms() {
    let body = r#"
export Base :: struct {
  label: Utf8
}

export Derived :: struct {
  embed base: Base
  count: I64
}

export Flag :: enum {
  On
  Off
}

export pick :: (flag: Flag) -> Base {
  match flag {
    Flag.On => Base(label: "a")
    Flag.Off => Derived(base: Base(label: "b"), count: 1)
  }
}
"#;
    assert_has(&one("pick", body), "pick.lt", "in this match arm");
}

#[test]
fn embed_allows_at_most_one_field() {
    let body = r#"
export Base :: struct {
  label: Utf8
}

export Derived :: struct {
  embed first: Base
  embed second: Base
}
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
export A :: struct {
  embed b: B
}

export B :: struct {
  embed a: A
}
"#;
    assert_has(&one("cycle", body), "cycle.lt", "embed cycle");
}

#[test]
fn embed_does_not_widen_into_the_error_type_of_try() {
    let body = r#"
export Base :: struct {
  label: Utf8
}

export Derived :: struct {
  embed base: Base
  count: I64
}

export inner :: () -> Result<I64, Derived> {
  Err(Derived(base: Base(label: "x"), count: 1))
}

export outer :: () -> Result<I64, Base> {
  inner()?
}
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
export f :: (o: Option<I64>) -> I64 {
  match o {
    Some(_) => 1
  }
}
"#;
    assert_has(&one("opt", body), "opt.lt", "not exhaustive");
}

#[test]
fn nested_payload_pattern_does_not_close_a_match() {
    let body = r#"
export f :: (o: Option<Option<I64>>) -> I64 {
  match o {
    Some(None) => 1
  }
}
"#;
    assert_has(&one("nested", body), "nested.lt", "not exhaustive");
}

#[test]
fn payload_wildcard_still_covers_its_variant() {
    let body = r#"
export f :: (o: Option<I64>) -> I64 {
  match o {
    Some(_) => 1
    None => 0
  }
}
"#;
    assert_ok(&one("opt", body), "opt.lt");
}

#[test]
fn a_receiver_must_match_the_receiver_type() {
    let body = r#"
export Box<T> :: struct {
  v: T
}

export show :: (b: Box<I64>) -> Utf8 {
  "int"
}

export g :: (b: Box<Utf8>) -> Utf8 {
  b.show()
}
"#;
    assert_has(&one("box", body), "box.lt", "has no function `show`");
}

#[test]
fn receiver_generics_follow_the_parameter_order() {
    let body = r#"
export Couple<A, B> :: struct {
  first: A
  second: B
}

export swap<X, Y> :: (p: Couple<Y, X>) -> Couple<X, Y> {
  Couple(first: p.second, second: p.first)
}

export swapped :: (p: Couple<I64, Utf8>) -> Couple<Utf8, I64> {
  p.swap()
}
"#;
    assert_ok(&one("pair", body), "pair.lt");
}

#[test]
fn a_plain_generic_function_is_not_a_receiver() {
    let body = r#"
list { List } :: import "std"

export Point :: struct {
  x: I64
}

export wrap<T> :: (v: T) -> List<T> {
  [v]
}

export f :: (p: Point) -> List<Point> {
  p.wrap()
}
"#;
    assert_has(&one("point", body), "point.lt", "has no function `wrap`");
}

#[test]
fn a_receiver_generic_may_be_inferred_from_a_later_argument() {
    let body = r#"
export Duo<A, B> :: struct {
  first: A
  second: B
}

export with_value<X, Y> :: (p: Duo<X, X>, other: Y) -> Y {
  other
}

export f :: (p: Duo<I64, I64>) -> I64 {
  p.with_value(5)
}
"#;
    assert_ok(&one("duo", body), "duo.lt");
}

#[test]
fn a_builtin_lambda_has_its_own_result_type() {
    let body = r#"
list { List } :: import "std"

export g :: (xs: List<Option<I64>>) -> Option<List<I64>> {
  Some(xs.map((x) => x?))
}
"#;
    assert_has(&one("opt", body), "opt.lt", "as the lambda result");
}

#[test]
fn return_inside_a_builtin_lambda_binds_its_own_result() {
    let body = r#"
option, result :: import "std"

export g :: (o: Option<I64>) -> Option<I64> {
  o.and_then((x) => {
    if x < 0 {
      return None
    }
    Some(result.unwrap_or(x + 1, 0))
  })
}

export has_value :: (o: Option<I64>) -> Bool {
  option.is_some(o)
}
"#;
    assert_ok(&one("opt", body), "opt.lt");
}

#[test]
fn a_dict_field_is_instantiated_with_its_struct_generic() {
    let body = r#"
dict { Dict }, option :: import "std"

export Box<T> :: struct {
  items: Dict<T>
}

export g :: (b: Box<I64>) -> I64 {
  option.unwrap_or(b.items.get("a"), 0)
}
"#;
    assert_ok(&one("box", body), "box.lt");
}

#[test]
fn a_function_typed_parameter_is_instantiated_with_its_generic() {
    let body = r#"
result :: import "std"

export apply<T> :: (f: (T) -> T, x: T) -> T {
  f(x)
}

export inc :: (v: I64) -> I64 {
  result.unwrap_or(v + 1, 0)
}

export call_inc :: () -> I64 {
  apply(inc, 1)
}

export call_lambda :: () -> I64 {
  apply((v: I64) => result.unwrap_or(v + 1, 0), 1)
}

export call_inferred :: () -> I64 {
  apply((v) => v, 1)
}
"#;
    assert_ok(&one("apply", body), "apply.lt");
}

#[test]
fn two_forward_referenced_bindings_may_meet() {
    let body = r#"
export get :: () -> Result<I64, NumError> {
  TOTAL
}

TOTAL: Result<I64, NumError> :: A + B
A: I64 :: 1
B: I64 :: 2
"#;
    assert_ok(&one("order", body), "order.lt");
}

#[test]
fn a_forward_referenced_binding_may_be_a_receiver() {
    let body = r#"
export Vec2 :: struct {
  x: I64
  y: I64
}

export get_x :: () -> I64 {
  P.x
}

P :: Vec2(x: 1, y: 2)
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
result :: import "std"

export read :: () -> I64 {
  TOTAL
}

TOTAL: I64 :: result.unwrap_or(BASE + 1, 0)
BASE: I64 :: 10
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
result :: import "std"

export Point :: struct {
  x: I64
  y: I64
}

X: I64 :: 10
P :: Point(x: 1, y: 2)
TOTAL :: match P {
  Point { x: y } => result.unwrap_or(X + y, 0)
}

export get :: () -> I64 {
  TOTAL
}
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
export Point :: struct {
  x: I64
}

export Other :: struct {
  x: I64
}

export f :: (p: Point) -> I64 {
  match p {
    Other { x } => x
  }
}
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
                "export Point :: struct {\n  x: I64\n}\n\nexport Other :: struct {\n  x: I64\n}",
            ),
        ),
        (
            "app.lt",
            file(
                "models { Point } :: import",
                "app",
                "export good :: (p: Point) -> I64 {\n  match p {\n    models.Point { x } => x\n  }\n}\n\nexport bad :: (p: Point) -> I64 {\n  match p {\n    models.Other { x } => x\n  }\n}",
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

export get :: () -> I64 {
  A
}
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
result :: import "std"

export Point :: struct {
  x: I64
  y: I64
}

X: I64 :: result.unwrap_or(TOTAL + 1, 0)
P :: Point(x: 1, y: 2)
TOTAL :: match P {
  Point { x } => result.unwrap_or(x + 1, 0)
}

export get :: () -> I64 {
  TOTAL
}
"#;
    assert_ok(&one("pattern", body), "pattern.lt");
}

#[test]
fn a_local_ordering_uses_its_own_variants() {
    let body = r#"
ord { Ordering as StdOrdering } :: import "std"

export Ordering :: enum {
  Low
  High
}

export rank :: (o: Ordering) -> I64 {
  match o {
    Ordering.Low => 0
    Ordering.High => 1
  }
}

export compare :: (a: I64, b: I64) -> I64 {
  match ord.cmp(a, b) {
    StdOrdering.Less => -1
    StdOrdering.Equal => 0
    StdOrdering.Greater => 1
  }
}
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
                "result :: import \"std\"\n\nexport inc :: (v: I64) -> I64 {\n  result.unwrap_or(v + 1, 0)\n}\n\nexport BUMP: (I64) -> I64 :: inc",
            ),
        ),
        (
            "app.lt",
            file(
                "s12lib :: import",
                "app",
                "export run :: () -> I64 {\n  s12lib.BUMP(1)\n}",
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
                "result :: import \"std\"\n\nexport inc :: (v: I64) -> I64 {\n  result.unwrap_or(v + 1, 0)\n}\n\nBUMP: (I64) -> I64 :: inc",
            ),
        ),
        (
            "app.lt",
            file(
                "s12lib :: import",
                "app",
                "export run :: () -> I64 {\n  s12lib.BUMP(1)\n}",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "private to package `s12lib`");
}

#[test]
fn a_local_enum_can_use_value_name() {
    let body = r#"
export Value :: enum {
  Num(I64)
  Text(Utf8)
}

export make :: () -> Value {
  Value.Num(1)
}

export number :: (v: Value) -> I64 {
  match v {
    Value.Num(n) => n
    Value.Text(_) => 0
  }
}
"#;
    assert_ok(&one("local", body), "local.lt");
}

#[test]
fn core_pair_type_is_reserved_and_cannot_be_redeclared() {
    let body = r#"
export Pair :: struct {
  first: I64
}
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
export f :: (x: I64) -> I64 {
  return x
}
"#;
    assert_ok(&one("early", body), "early.lt");
}

#[test]
fn both_returning_if_branches_have_the_function_result_type() {
    let body = r#"
export sign :: (x: I64) -> I64 {
  if x < 0 {
    return -1
  } else {
    return 1
  }
}
"#;
    assert_ok(&one("early", body), "early.lt");
}

#[test]
fn a_returning_match_arm_does_not_constrain_the_other_arm() {
    let body = r#"
export pick :: (o: Option<I64>) -> I64 {
  match o {
    Some(_) => { return 99 }
    None => 0
  }
}
"#;
    assert_ok(&one("early", body), "early.lt");
}

#[test]
fn an_if_without_else_still_must_produce_the_function_result() {
    let body = r#"
export f :: (x: I64) -> I64 {
  if x > 0 {
    return 1
  }
}
"#;
    assert_has(&one("early", body), "early.lt", "as the function result");
}

#[test]
fn re_export_makes_a_name_part_of_the_facade_api() {
    let files = [
        (
            "money.lt",
            pkg("money", "export Price :: struct {\n  amount: I64\n}"),
        ),
        (
            "facade.lt",
            file(
                "money { export Price as P } :: import",
                "facade",
                "export label :: () -> Utf8 {\n  \"facade\"\n}",
            ),
        ),
        (
            "app.lt",
            file(
                "facade { P } :: import",
                "app",
                "export make :: () -> P {\n  P(amount: 1)\n}",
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
            pkg("money", "export Price :: struct {\n  amount: I64\n}"),
        ),
        (
            "facade.lt",
            file(
                "money { export Price as P } :: import",
                "facade",
                "export id :: (p: P) -> P {\n  p\n}",
            ),
        ),
        (
            "app.lt",
            file(
                "money { Price } :: import\nfacade { P } :: import",
                "app",
                "export same :: (p: Price) -> P {\n  facade.id(p)\n}",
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
                "money { export Hidden } :: import",
                "facade",
                "export label :: () -> Utf8 {\n  \"facade\"\n}",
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
api Book :: struct {
  title: Utf8
  pages: I64
}

api Genre :: enum {
  Fiction
  Reference(I64)
}

export api parse :: (s: Utf8) -> Option<Book> {
  None
}

api label :: (b: Book) -> Genre {
  Genre.Fiction
}

api score :: (g: Genre) -> Result<I64, Utf8> {
  match g {
    Genre.Fiction => Ok(1)
    Genre.Reference(n) => Ok(n)
  }
}
"#;
    assert_ok(&one("shop", body), "shop.lt");
}

#[test]
fn api_struct_can_hold_a_collection() {
    let body = r#"
list { List } :: import "std"

api Catalog :: struct {
  books: List<I64>
}
"#;
    assert_ok(&one("shop", body), "shop.lt");
}

#[test]
fn api_signature_cannot_name_a_non_api_type() {
    let body = r#"
export Book :: struct {
  title: Utf8
}

api title :: (b: Book) -> Utf8 {
  b.title
}
"#;
    assert_has(&one("shop", body), "shop.lt", "which is not an `api` type");
}

#[test]
fn api_declarations_can_be_generic() {
    let body = r#"
api identity<T> :: (value: T) -> T {
  value
}
"#;
    assert_ok(&one("shop", body), "shop.lt");
}

#[test]
fn api_types_cannot_be_recursive() {
    let body = r#"
api Node :: struct {
  next: Node
}
"#;
    assert_has(&one("shop", body), "shop.lt", "is recursive");
}

#[test]
fn api_reference_to_a_recursive_type_is_not_itself_recursive() {
    let body = r#"
api A :: struct {
  b: B
}

api B :: struct {
  a: Option<A>
}

api C :: struct {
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
api Box<T> :: struct {
  value: T
}

api Node :: struct {
  box: Box<Node>
}
"#;
    assert_has(&one("shop", body), "shop.lt", "is recursive");
}

#[test]
fn api_does_not_apply_to_bindings() {
    let body = "api LIMIT :: 10\n";
    assert_has(&one("shop", body), "shop.lt", "does not apply to bindings");
}

#[test]
fn api_without_export_is_allowed() {
    let body = r#"
api secret :: () -> I64 {
  1
}
"#;
    assert_ok(&one("shop", body), "shop.lt");
}

#[test]
fn array_literal_must_match_the_declared_length() {
    let body = r#"
api bad :: () -> I64[2] {
  [1, 2, 3]
}
"#;
    assert_has(&one("shop", body), "shop.lt", "fixes the length at 2");
}

#[test]
fn api_records_may_hold_fixed_arrays() {
    let body = r#"
api Grid :: struct {
  cells: I64[2]
}

api cell :: (g: Grid, i: U64) -> Option<I64> {
  g.cells[i]
}
"#;
    assert_ok(&one("shop", body), "shop.lt");
}

#[test]
fn one_file_may_declare_several_packages() {
    let body = "alpha :: package {\n  beta { tool } :: import\n\n  export a :: () -> I64 {\n    tool()\n  }\n}\n\nbeta :: package {\n  export tool :: () -> I64 {\n    1\n  }\n}\n";
    assert_ok(&[("multi.lt", body.to_string())], "multi.lt");
}

#[test]
fn a_package_in_another_file_is_addressed_by_name() {
    let files = [
        (
            "alpha.lt",
            pkg(
                "alpha",
                "beta { tool } :: import\n\nexport a :: () -> I64 {\n  tool()\n}",
            ),
        ),
        ("beta.lt", pkg("beta", "export tool :: () -> I64 {\n  1\n}")),
    ];
    assert_ok(&files, "alpha.lt");
}

#[test]
fn api_structs_accept_runtime_free_function_pointers() {
    let body = r#"
api Handler :: struct {
  tag: I64
  run: (I64, I64) -> I64
  maybe: Option<(I64) -> I64>
  many: (I64) -> I64[2]
}

api apply :: (h: Handler, x: I64) -> I64 {
  h.run(h.tag, x)
}

api make :: (tag: I64, f: (I64, I64) -> I64) -> Handler {
  Handler(tag: tag, run: f, maybe: None, many: zero)
}

api zero :: (x: I64) -> I64[2] {
  [x, x]
}
"#;
    assert_ok(&one("ffi", body), "ffi.lt");
}

#[test]
fn api_function_pointers_allow_option_result_and_fixed_arrays() {
    let body = r#"
api Callbacks :: struct {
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
list { List } :: import "std"

api Callbacks :: struct {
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

api Bad :: struct {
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
api Handler :: struct {
  run: (I64) -> I64
}

helper :: (x: I64) -> I64 {
  x
}

api make :: () -> Handler {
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
api Handler :: struct {
  run: (I64) -> I64
}

api same :: (a: Handler, b: Handler) -> Bool {
  a == b
}

api show :: (h: Handler) -> Utf8 {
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
api Action :: enum {
  Skip
  Call((I64) -> I64)
}

api run :: (a: Action, x: I64) -> Option<I64> {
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
api Node :: struct {
  next: () -> Node
}
"#;
    assert_ok(&one("ffi", body), "ffi.lt");
}

#[test]
fn api_function_pointers_can_be_wrapped_in_some_and_ok() {
    let body = r#"
api Holder :: struct {
  maybe: Option<(I64) -> I64>
  result: Result<(I64) -> I64, Utf8>
}

api one :: (x: I64) -> I64 {
  x
}

api make :: () -> Holder {
  Holder(maybe: Some(one), result: Ok(one))
}
"#;
    assert_ok(&one("ffi", body), "ffi.lt");
}

#[test]
fn handle_cannot_be_constructed() {
    let source = pkg(
        "h",
        "api Catalog :: handle\n\napi make :: () -> Catalog { Catalog() }",
    );
    assert_has(&[("h.lt", source)], "h.lt", "opaque handle");
}

#[test]
fn handle_cannot_be_compared() {
    let source = pkg(
        "h",
        "api Catalog :: handle\n\napi same :: (a: Catalog, b: Catalog) -> Bool { a == b }",
    );
    assert_has(&[("h.lt", source)], "h.lt", "cannot be compared");
}

#[test]
fn handle_declarations_are_separate_from_structs_and_keep_names() {
    let source = pkg("h", "export api Store :: handle\napi Internal :: handle");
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

export read_handle :: () -> I64 {
  HANDLE
}
"#,
        ),
        "h.lt",
    );
    assert_ok(
        &one(
            "h",
            r#"
export handle :: () -> I64 {
  1
}

export Box :: struct {
  handle: I64
}

export make :: () -> Box {
  Box(handle: handle())
}
"#,
        ),
        "h.lt",
    );
}

#[test]
fn handle_is_allowed_in_fields_payloads_arrays_options_and_results() {
    let body = r#"
list { List } :: import "std"

export api Store :: handle

export api Holder :: struct {
  store: Store
  maybe: Option<Store>
  result: Result<Store, Utf8>
  arr: Store[2]
  list: List<Store>
}

export api Kind :: enum {
  One(Store)
  Two(Option<Store>, Result<Store, Utf8>)
}

export api echo :: (s: Store) -> Store { s }

export api pick :: (o: Option<Store>) -> Option<Store> {
  match o {
    Some(s) => Some(s)
    None => None
  }
}
"#;
    assert_ok(&one("h", body), "h.lt");
}

#[test]
fn handle_type_arguments_are_rejected() {
    let source = pkg(
        "h",
        "api Store :: handle\n\napi bad :: (s: Store<I64>) -> I64 { 1 }",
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
        "api Store :: handle\napi Holder :: struct { s: Store }\napi same :: (a: Holder, b: Holder) -> Bool { a == b }",
    );
    assert_has(&[("h.lt", eq)], "h.lt", "cannot be compared");

    let ord = pkg(
        "h",
        "api Store :: handle\napi Holder :: struct { s: Store }\napi less :: (a: Holder, b: Holder) -> Bool { a < b }",
    );
    assert_has(&[("h.lt", ord)], "h.lt", "cannot be ordered");

    let disp = pkg(
        "h",
        "display :: import \"std\"\n\napi Store :: handle\napi Holder :: struct { s: Store }\napi show :: (a: Holder) -> Utf8 { display.to_string(a) }",
    );
    assert_has(&[("h.lt", disp)], "h.lt", "cannot be converted to `Utf8`");

    for ty in ["Option<Store>", "Store[2]"] {
        let source = pkg(
            "h",
            &format!("api Store :: handle\napi same :: (a: {ty}, b: {ty}) -> Bool {{ a == b }}"),
        );
        assert_has(&[("h.lt", source)], "h.lt", "cannot be compared");
    }

    let result = pkg(
        "h",
        "api Store :: handle\napi same :: (a: Result<Store, Utf8>, b: Result<Store, Utf8>) -> Bool { a == b }",
    );
    assert_has(
        &[("h.lt", result)],
        "h.lt",
        "Result operand must be handled",
    );

    let messages = run(&one("h", "api read :: () -> I64 { handle }"), "h.lt");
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
    let source = pkg("h", "export api Utf8 :: handle");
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
        "list { List } :: import \"std\"\n\napi Store :: handle\napi f :: (xs: List<Store>) -> List<Store> { xs.sort() }",
    );
    assert_has(&[("h.lt", sort)], "h.lt", "cannot be ordered");

    let contains = pkg(
        "h",
        "list { List } :: import \"std\"\n\napi Store :: handle\napi f :: (xs: List<Store>, s: Store) -> Bool { xs.contains(s) }",
    );
    assert_has(&[("h.lt", contains)], "h.lt", "cannot be compared");

    let index_of = pkg(
        "h",
        "list { List } :: import \"std\"\n\napi Store :: handle\napi f :: (xs: List<Store>, s: Store) -> Option<U64> { xs.index_of(s) }",
    );
    assert_has(&[("h.lt", index_of)], "h.lt", "cannot be compared");

    let sort_by = pkg(
        "h",
        "list { List } :: import \"std\"\n\napi Store :: handle\napi f :: (xs: List<Store>) -> List<Store> { xs.sort_by((s) => s) }",
    );
    assert_has(
        &[("h.lt", sort_by)],
        "h.lt",
        "orderable key, not a function or opaque handle",
    );

    let set = pkg(
        "h",
        "set { Set } :: import \"std\"\n\napi Store :: handle\napi f :: (s: Store) -> Set<Store> { set.empty() }",
    );
    assert_has(&[("h.lt", set)], "h.lt", "`Set` elements must support");

    let map = pkg(
        "h",
        "map { Map } :: import \"std\"\n\napi Store :: handle\napi f :: (s: Store) -> Map<Store, I64> { map.empty() }",
    );
    assert_has(&[("h.lt", map)], "h.lt", "`Map` keys must support");

    let interpolation = pkg(
        "h",
        "api Store :: handle\napi f :: (s: Store) -> Utf8 { `${s}` }",
    );
    assert_has(&[("h.lt", interpolation)], "h.lt", "cannot be interpolated");

    let expect = pkg(
        "h",
        "expect :: import \"std\"\n\napi Store :: handle\napi none :: () -> Option<Store> { None }\nshow :: test { expect.eq(none(), None) }",
    );
    assert_has(&[("h.lt", expect)], "h.lt", "cannot be compared");

    let inferred_map = pkg(
        "h",
        "map :: import \"std\"\n\napi Store :: handle\napi f :: (s: Store) -> U64 {\n  m := map.empty()\n  x := m.insert(s, 1)\n  x.len()\n}",
    );
    assert_has(&[("h.lt", inferred_map)], "h.lt", "`Map` keys must support");

    let inferred_set = pkg(
        "h",
        "set :: import \"std\"\n\napi Store :: handle\napi f :: (s: Store) -> U64 {\n  m := set.empty()\n  x := m.insert(s)\n  x.len()\n}",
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
list { List }, map { Map } :: import "std"

export api Store :: handle

export api xs :: (s: Store) -> List<Store> { [s] }
export api m :: () -> Map<Utf8, Store> { map.empty() }
"#;
    assert_ok(&one("h", body), "h.lt");
}

#[test]
fn receiver_method_on_handle_is_rejected() {
    let source = pkg(
        "h",
        "api Catalog :: handle\n\napi use_it :: (c: Catalog) -> I64 { c.len() }",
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
    let source = "a :: package {\n  b { helper } :: import\n\n  export one :: () -> I64 { 1 }\n}\n\nb :: package {\n  export helper :: () -> I64 { 2 }\n}\n";
    assert_has(&[("two.lt", source.to_string())], "two.lt", "is never used");
}

#[test]
fn duplicate_test_titles_are_rejected() {
    let body = r#"
expect :: import "std"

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
array, dict { Dict }, display, list { List }, map { Map }, option, ord, result, set { Set }, utf8 :: import "std"

export Point :: struct { x: I64 }
export run :: (xs: List<I64>, m: Map<Utf8, I64>, d: Dict<I64>, s: Utf8, p: Point) -> Utf8 {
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
"#;
    assert_ok(&one("canon", body), "canon.lt");
}

#[test]
fn canonical_namespace_rejects_wrong_receiver() {
    let body = "utf8 :: import \"std\"\n\nexport run :: (x: I64) -> I64 { utf8.len(x) }";
    assert_has(&one("canon", body), "canon.lt", "needs `Utf8`");
    let body = "list { List }, utf8 :: import \"std\"\n\nexport run :: (xs: List<I64>) -> Bool { utf8.contains(xs, \"a\") }";
    assert_has(&one("canon", body), "canon.lt", "needs `Utf8`");
}

#[test]
fn user_package_names_can_use_stdlib_names() {
    for name in [
        "list", "array", "display", "bytes", "utf8", "int", "decimal", "map", "dict", "set",
        "json", "value", "std",
    ] {
        let source = pkg(name, "export one :: () -> I64 { 1 }");
        let path: &'static str = Box::leak(format!("{name}.lt").into_boxed_str());
        assert_ok(&[(path, source)], path);
    }
}

#[test]
fn utf8_literals_preserve_nul() {
    let source = one("canon", "export f :: () -> Utf8 { \"\\u{0}\" }");
    assert_ok(&source, "canon.lt");
}

#[test]
fn bytes_stdlib_and_api_typecheck() {
    let body = r#"
bytes, display, option, result :: import "std"

export run :: (b: Bytes, s: Utf8) -> Utf8 {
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

api Payload :: struct {
  data: Bytes
}

api Chunk :: enum {
  Raw(Bytes)
}

api echo_bytes :: (b: Bytes) -> Bytes {
  bytes.concat(b, bytes.empty())
}

api maybe_bytes :: (b: Bytes) -> Option<Bytes> {
  Some(b)
}
"#;
    assert_ok(&one("bytes_ok", body), "bytes_ok.lt");
}

#[test]
fn bytes_reserved_type_name_and_generic_are_rejected() {
    let body = "export Bytes :: struct {\n  x: I64\n}\n";
    assert_has(
        &one("reserved_type", body),
        "reserved_type.lt",
        "reserved built-in type name",
    );
    let body = "export Bytes :: enum {\n  A\n}\n";
    assert_has(
        &one("reserved_enum", body),
        "reserved_enum.lt",
        "reserved built-in type name",
    );
    let body = "export Box<Bytes> :: struct {\n  value: Bytes\n}\n";
    assert_has(
        &one("reserved_generic", body),
        "reserved_generic.lt",
        "cannot be a type parameter",
    );
}

#[test]
fn type_parameters_must_be_pascal_case() {
    for body in [
        "export Box<t> :: struct {\n  value: I64\n}\n",
        "export Maybe<t> :: enum {\n  Empty\n  Full(t)\n}\n",
        "export id<t> :: (value: t) -> t {\n  value\n}\n",
    ] {
        assert_has(
            &one("generics", body),
            "generics.lt",
            "type parameter `t` must be `PascalCase`",
        );
    }

    let body = r#"
export Box<T> :: struct {
  value: T
}

export identity<T> :: (value: T) -> T {
  value
}
"#;
    assert_ok(&one("generics", body), "generics.lt");
}

#[test]
fn bytes_misuse_and_json_are_rejected() {
    let body = "bytes, json :: import \"std\"\n\nexport f :: () -> Utf8 { json.stringify(bytes.empty()) }\n";
    assert_has(
        &one("bytes_json", body),
        "bytes_json.lt",
        "in `json.stringify`",
    );
    let body = "bytes :: import \"std\"\n\nexport f :: () -> Bytes { bytes.from_utf8(1) }\n";
    assert_has(
        &one("bytes_arg", body),
        "bytes_arg.lt",
        "in `bytes.from_utf8`",
    );
    let body = "bytes :: import \"std\"\n\nexport f :: () -> Bytes { bytes.empty().bogus() }\n";
    assert_has(
        &one("bytes_method", body),
        "bytes_method.lt",
        "`Bytes` has no method `bogus`",
    );
    let body = "bytes :: import \"std\"\n\nexport f :: () -> Bool { bytes.empty() < 1 }\n";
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
export rate :: () -> Decimal<2> {
  1_000.50
}

export total :: () -> Decimal<3> {
  d: Decimal<3> :: 0.000
  d
}
"#,
    );
    assert_ok(&files, "dec.lt");

    let bad = one(
        "bad_dec_scale",
        "export f :: () -> Decimal<28> { 1.00000000000000000000000000001 }",
    );
    assert_has(&bad, "bad_dec_scale.lt", "non-zero digit beyond scale 28");

    let bare = one("bare_dec", "export f :: () -> Decimal { 1.0 }");
    assert_has(&bare, "bare_dec.lt", "unknown type `Decimal`");
}

#[test]
fn decimal_namespace_and_operators_typecheck() {
    let files = one(
        "decops",
        r#"
decimal { Rounding }, utf8 :: import "std"

export add :: (a: Decimal<2>, b: Decimal<2>) -> Result<Decimal<2>, NumError> {
  decimal.add(a, b)
}

export nested :: (a: Decimal<2>, b: Decimal<2>, c: Decimal<2>) -> Result<Decimal<2>, NumError> {
  a / (b / c)
}

export compare :: (a: Decimal<2>, b: Decimal<2>) -> Bool {
  a < b
}

export rounded :: (a: Decimal<2>) -> Result<Decimal<1>, NumError> {
  decimal.round(a, Rounding.HalfEven)
}

export parse :: (s: Utf8) -> Option<Decimal<2>> {
  utf8.parse_decimal(s)
}

export widen :: (n: I64) -> Result<Decimal<2>, NumError> {
  decimal.from_I64(n)
}
"#,
    );
    assert_ok(&files, "decops.lt");

    let wrong_error = one(
        "dec_bad_result",
        r#"
decimal :: import "std"

export f :: (a: Decimal<2>, b: Decimal<2>) -> Bool {
  (decimal.add(a, b)) == b
}
"#,
    );
    assert_has(
        &wrong_error,
        "dec_bad_result.lt",
        "Result operand must be handled",
    );

    let wrong_round = one(
        "dec_bad_round",
        "decimal :: import \"std\"\n\nexport f :: (a: Decimal<2>) -> Result<Decimal<2>, NumError> { decimal.round(a, 2, 3) }",
    );
    assert_has(&wrong_round, "dec_bad_round.lt", "expects 2 argument");
}

#[test]
fn int_eq_ord_namespaces_typecheck() {
    let files = one(
        "numops",
        r#"
eq, int, ord :: import "std"

export add :: (a: I64, b: I64) -> Result<I64, NumError> {
  int.add(a, b)
}

export negate :: (a: I64) -> Result<I64, NumError> {
  int.neg(a)
}

export same :: (a: I64, b: I64) -> Bool {
  eq.eq(a, b)
}

export ordered :: (a: I64, b: I64) -> Bool {
  ord.lt(a, b) && ord.ge(a, b)
}

export differ :: (a: I64, b: I64) -> Bool {
  eq.ne(a, b)
}
"#,
    );
    assert_ok(&files, "numops.lt");

    let bad_int = one(
        "bad_int_arg",
        "int :: import \"std\"\n\nexport f :: () -> Result<I64, NumError> { int.add(1.5, 2) }",
    );
    assert_has(&bad_int, "bad_int_arg.lt", "needs a fixed-width integer");

    let bad_ord = one(
        "bad_ord_arg",
        "ord :: import \"std\"\n\nexport f :: () -> Bool { ord.lt(true, false) }",
    );
    assert_has(&bad_ord, "bad_ord_arg.lt", "ord.lt");
}

#[test]
fn mixed_int_decimal_collection_literals_typecheck() {
    let files = one(
        "mixed_collections",
        r#"
dict { Dict }, list { List } :: import "std"

export decimal_list :: () -> List<Decimal<1>> {
  xs :: [1.0, 2.5]
  xs
}

export decimal_list_reversed :: () -> List<Decimal<1>> {
  xs :: [2.5, 1.0]
  xs
}

export decimal_dict :: () -> Dict<Decimal<1>> {
  d :: ["a": 1.0, "b": 2.5]
  d
}

export decimal_dict_reversed :: () -> Dict<Decimal<1>> {
  d :: ["a": 2.5, "b": 1.0]
  d
}

export typed_list :: () -> List<Decimal<1>> {
  xs: List<Decimal<1>> :: [1.0, 2.5]
  xs
}

export typed_dict :: () -> Dict<Decimal<1>> {
  d: Dict<Decimal<1>> :: ["a": 1.0, "b": 2.5]
  d
}
"#,
    );
    assert_ok(&files, "mixed_collections.lt");
}

#[test]
fn incompatible_collection_literals_are_rejected() {
    let bad_list = one(
        "bad_mixed_list",
        r#"
export f :: () -> I64 {
  xs :: [1, "a"]
  0
}
"#,
    );
    assert_has(&bad_list, "bad_mixed_list.lt", "in this list element");

    let bad_dict = one(
        "bad_mixed_dict",
        r#"
export f :: () -> I64 {
  d :: ["a": 1, "b": "x"]
  0
}
"#,
    );
    assert_has(&bad_dict, "bad_mixed_dict.lt", "in this dict value");
}

#[test]
fn result_operands_are_rejected_in_comparisons() {
    let cases = [
        ("cmp_eq", "export f :: () -> Bool { (1 + 2) == (2 + 1) }"),
        (
            "cmp_ne",
            "export f :: (a: I64, b: I64) -> Bool { (a + b) != 0 }",
        ),
        (
            "cmp_lt",
            "export f :: (a: I64, b: I64) -> Bool { (a + b) < b }",
        ),
        (
            "eq_eq",
            "export f :: (r: Result<I64, NumError>, p: I64) -> Bool { eq.eq(r, p) }",
        ),
        (
            "eq_ne",
            "export f :: (r: Result<I64, NumError>, s: Result<I64, NumError>) -> Bool { eq.ne(r, s) }",
        ),
        (
            "ord_cmp",
            "export f :: (r: Result<I64, NumError>) -> Ordering { ord.cmp(r, 1) }",
        ),
        (
            "ord_cmp_mix",
            "export f :: (r: Result<I64, NumError>) -> Ordering { ord.cmp(1.5, r) }",
        ),
        (
            "ord_lt",
            "export f :: (r: Result<I64, NumError>, s: Result<I64, NumError>) -> Bool { ord.lt(r, s) }",
        ),
        (
            "ord_ge_mix",
            "export f :: (r: Result<I64, NumError>) -> Bool { ord.ge(r, 1.5) }",
        ),
    ];
    for (name, body) in cases {
        let prefix = if body.contains("ord.") {
            "ord { Ordering } :: import \"std\"\n\n"
        } else if body.contains("eq.") {
            "eq :: import \"std\"\n\n"
        } else {
            ""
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
expect :: import "std"

export double :: (n: I64) -> Result<I64, NumError> {
  n * 2
}

numeric_results :: test {
  expect.eq(double(2), 4)
  expect.not_equal(double(2), 5)
}
"#,
    );
    assert_ok(&files, "expect_results.lt");
}

#[test]
fn nested_match_exhaustiveness_is_required() {
    let missing_none = one(
        "nested_missing_none",
        r#"
export f :: (o: Option<Option<I64>>) -> I64 {
  match o {
    Some(Some(n)) => n
    None => 0
  }
}
"#,
    );
    assert_has(&missing_none, "nested_missing_none.lt", "not exhaustive");

    let missing_some = one(
        "nested_missing_some",
        r#"
export f :: (o: Option<Option<I64>>) -> I64 {
  match o {
    Some(None) => 0
    None => -1
  }
}
"#,
    );
    assert_has(&missing_some, "nested_missing_some.lt", "not exhaustive");

    let complete = one(
        "nested_complete",
        r#"
export f :: (o: Option<Option<I64>>) -> I64 {
  match o {
    Some(Some(n)) => n
    Some(None) => 0
    None => -1
  }
}
"#,
    );
    assert_ok(&complete, "nested_complete.lt");

    let wildcard = one(
        "nested_wild",
        r#"
export f :: (o: Option<Option<I64>>) -> I64 {
  match o {
    Some(_) => 1
    None => 0
  }
}
"#,
    );
    assert_ok(&wildcard, "nested_wild.lt");

    let struct_partial = one(
        "nested_struct",
        r#"
Box :: struct { inner: Option<I64> }
export f :: (b: Box) -> I64 {
  match b {
    Box { inner: Some(n) } => n
  }
}
"#,
    );
    assert_has(&struct_partial, "nested_struct.lt", "not exhaustive");
}

#[test]
fn decimal_if_branch_and_min_literal() {
    let files = one(
        "dec_if_widen",
        r#"
export choose_a :: (c: Bool) -> Decimal<1> {
  if c { 1.0 } else { 2.5 }
}

export choose_b :: (c: Bool) -> Decimal<1> {
  if c { 2.5 } else { 1.0 }
}

export min_dec :: () -> Decimal<1> {
  -17014118346046923173168730371588410572.8
}

export nested :: (c: Bool, d: Bool) -> Decimal<1> {
  if c { 1.0 } else if d { 2.5 } else { 3.0 }
}
"#,
    );
    assert_ok(&files, "dec_if_widen.lt");

    let bad_positive = one(
        "dec_pos_min",
        "export f :: () -> Decimal<1> { 17014118346046923173168730371588410572.8 }",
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
export defaulted :: () -> I64 {
  x :: 42
  x
}

export narrow :: () -> U8 { 255 }
export signed_min :: () -> I8 { -128 }
export wide :: () -> U128 { 340282366920938463463374607431768211455 }
"#;
    assert_ok(&one("fixed_literals", body), "fixed_literals.lt");
}

#[test]
fn fixed_integer_literals_outside_the_target_range_are_rejected() {
    let too_big = one(
        "fixed_range",
        "export f :: () -> U8 { 256 }\nexport g :: () -> I8 { 128 }",
    );
    assert_has(&too_big, "fixed_range.lt", "does not fit in `U8`");
    assert_has(&too_big, "fixed_range.lt", "does not fit in `I8`");

    let negative_unsigned = one("fixed_neg", "export f :: () -> U8 { -1 }");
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
        "export f :: (a: U8, b: U16) -> Result<U8, NumError> { a + b }",
    );
    assert_has(&mixed, "fixed_mixed.lt", "same fixed-width type");

    let bad_shift = one(
        "fixed_shift",
        "export f :: (a: U8, s: U32) -> U8 { a << s }",
    );
    assert_has(&bad_shift, "fixed_shift.lt", "expected `U64`");
}

#[test]
fn fixed_integer_receiver_conversions_typecheck() {
    let body = r#"
bytes :: import "std"

export wrap :: (x: I8) -> U16 { x.to_U16() }
export checked :: (x: I8) -> Option<U16> { x.try_to_U16() }
export endian :: (b: Bytes) -> Option<I64> { bytes.get_i64_be(b, 0) }
export put :: (b: Bytes, v: U32) -> Option<Bytes> { bytes.put_u32_le(b, 0, v) }
"#;
    assert_ok(&one("fixed_conv", body), "fixed_conv.lt");
}

#[test]
fn local_binding_shadows_package_function_in_call_position() {
    let body = r#"
export double :: (x: I64) -> I64 { x }
export use_it :: () -> Utf8 {
  double: (I64) -> Utf8 :: (x) => `v${x}`
  double(2)
}
"#;
    assert_ok(&one("shadow_call", body), "shadow_call.lt");
}

#[test]
fn decimal_multiplication_keeps_literal_scale() {
    let body = r#"
export mul_a :: (a: Decimal<2>) -> Result<Decimal<3>, NumError> { a * 1.5 }
export mul_b :: (rate: Decimal<1>) -> Result<Decimal<3>, NumError> { rate * 0.25 }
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
        "decimal { Rounding } :: import \"std\"\n\nexport f :: (a: Decimal<2, I64>) -> Result<Decimal<2, I64>, NumError> {\n  decimal.add_round(a, 0.01, Rounding.HalfUp)\n}",
    );
    assert_ok(&ok, "decimal_round_ok.lt");

    let bad = one(
        "decimal_round_width",
        "decimal { Rounding } :: import \"std\"\n\nexport f :: (a: Decimal<2, I64>, b: Decimal<2, I128>) -> Result<Decimal<2, I128>, NumError> {\n  decimal.add_round(a, b, Rounding.HalfUp)\n}",
    );
    assert_has(&bad, "decimal_round_width.lt", "same Decimal width");
}

#[test]
fn local_values_can_use_stdlib_namespace_names() {
    let body = r#"
list, result :: import "std"

export list_local :: () -> U64 {
  list :: [1, 2]
  list.len()
}
export result_local :: () -> Bool {
  result: Result<I64, NumError> :: Ok(1)
  result.is_ok()
}
"#;
    assert_ok(&one("stdlib_local_names", body), "stdlib_local_names.lt");
}

#[test]
fn collection_keys_are_checked_after_declarations_resolve() {
    let body = r#"
map { Map } :: import "std"

api Store :: handle
export Holder :: struct { store: Store }
export keys :: (m: Map<Holder, I64>) -> U64 { m.len() }
"#;
    assert_has(
        &one("late_map_key", body),
        "late_map_key.lt",
        "`Map` keys must support",
    );
}

#[test]
fn qualified_primitive_type_requires_a_known_package() {
    let body = "export f :: (x: nowhere.U8) -> U8 { x }";
    assert_has(&one("qual_prim", body), "qual_prim.lt", "unknown");
}

#[test]
fn text_namespaces_accept_ascii_utf16_utf32_receivers() {
    let body = r#"
ascii, utf16, utf32 :: import "std"

export a :: (s: Ascii) -> U64 { ascii.len(s) }
export b :: (s: Utf16) -> U64 { utf16.len(s) }
export c :: (s: Utf32) -> U64 { utf32.len(s) }
"#;
    assert_ok(&one("text_namespaces", body), "text_namespaces.lt");
}

#[test]
fn builtin_type_names_and_generics_are_reserved() {
    let struct_name = one("reserved_builtin", "export I64 :: struct { x: U8 }");
    assert_has(
        &struct_name,
        "reserved_builtin.lt",
        "reserved built-in type name",
    );
    let generic_name = one("reserved_generic", "export Box<Bool> :: struct { x: Bool }");
    assert_has(
        &generic_name,
        "reserved_generic.lt",
        "reserved built-in type name",
    );
}

#[test]
fn return_only_generic_is_reported_without_partial_use_guard() {
    let body = "export make<A, B> :: (a: A) -> B { a }";
    assert_has(
        &one("generic_ret", body),
        "generic_ret.lt",
        "appears only in the return type",
    );
}

#[test]
fn generic_struct_key_instantiation_is_checked() {
    let body = r#"
map { Map } :: import "std"

api Store :: handle
export Box<T> :: struct { m: Map<T, I64> }
export keys :: (b: Box<Store>) -> U64 { b.m.len() }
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

export id_fn :: (v: fn) -> fn {
  v
}

export make :: () -> fn {
  fn(x: 1)
}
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
  export IoError :: enum {
    NotFound
    Denied
  }

  export MAX_PATH: I64

  export read :: (path: Utf8) -> Result<Utf8, IoError>
  export open :: () -> I64
}
"#;
    let app = r#"app :: package {
  fs :: import

  export main :: () -> Result<Utf8, fs.IoError> {
    fs.read("x")
  }

  export limit :: () -> I64 {
    fs.MAX_PATH
  }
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
  export IoError :: enum {
    NotFound
  }

  export File :: struct {
    fd: I64
  }

  export MAX_PATH: I64

  export read :: (path: Utf8) -> Result<Utf8, IoError>
  export close :: (file: File)
  export size :: (file: File) -> I64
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
  export Box<T> :: struct {
    value: T
  }

  export Mode :: enum {
    A
    B
  }

  api Handle :: handle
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

    let normal = "plain :: package {\n  export Id :: struct { value: I64 }\n  export f :: () -> I64 { 1 }\n  export N: I64 :: 2\n}\n";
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
            "a :: native {\n  export f :: () -> I64 { 1 }\n}\n",
            "cannot have a body",
        ),
        ("a :: native {\n  export X: I64 :: 1\n}\n", "initializer"),
        (
            "a :: native {\n  export X :: 1\n}\n",
            "must have an explicit type",
        ),
        (
            "a :: native {\n  export t :: test {}\n}\n",
            "`test` declarations are not allowed in a native package",
        ),
        (
            "a :: native {\n  export f<T> :: (x: T) -> T\n}\n",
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
            "a :: native {\n  export f :: () -> I64 { 1 }\n}\n",
            "cannot have a body",
        ),
        (
            "a :: native {\n  export X: I64 :: 1\n}\n",
            "cannot have an initializer",
        ),
        (
            "a :: native {\n  export t :: test {}\n}\n",
            "`test` declarations are not allowed",
        ),
        (
            "a :: native {\n  export f<T> :: (x: T) -> T\n}\n",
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
list as arr { List as Items }, map as obj { Map as Lookup } :: import "std"

export roundtrip :: (xs: Items<I64>, m: Lookup<Utf8, I64>) -> Items<I64> {
  ys :: xs.map((x) => x)
  obj.len(m)
  ys
}
"#;
    assert_ok(&one("import_v5", body), "import_v5.lt");
}

#[test]
fn import_alias_enables_receiver_sugar() {
    let body = r#"
list as arr :: import "std"

export same :: (xs: arr.List<I64>) -> arr.List<I64> {
  xs.map((x) => x)
}
"#;
    assert_ok(&one("alias_receiver", body), "alias_receiver.lt");
}

#[test]
fn old_import_and_destructuring_forms_are_rejected() {
    let cases = [
        ("arr :: import list", "source must come before `:: import`"),
        (
            "models { User } :: import from \"dep\"",
            "`from` was removed from imports",
        ),
        ("* :: import \"std\"", "wildcard imports are not supported"),
        ("money { P :: Price } :: import", "old import item alias"),
        (
            "export money { P } :: import",
            "no longer prefixes an import declaration",
        ),
    ];
    for (import, needle) in cases {
        let body = format!("{import}\n\nexport f :: () -> I64 {{ 1 }}");
        assert_has(&one("old_import", &body), "old_import.lt", needle);
    }

    let body = r#"
export Point :: struct { x: I64 }

export f :: (p: Point) -> I64 {
  Point { horizontal :: x } :: p
  0
}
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
export Point :: struct {
  x: I64
  y: I64
}

export sum_alias :: (p: Point) -> Result<I64, NumError> {
  Point { x as horizontal, y } :: p
  horizontal + y
}

export bump_alias :: (p: Point) -> Point {
  Point { x as horizontal, y } := p
  horizontal = y
  Point(x: horizontal, y: y)
}

export same_coords :: (p: Point) -> Bool {
  match p {
    Point { x: px, y } => px == y
  }
}
"#;
    assert_ok(&one("destructure_v5", body), "destructure_v5.lt");
}

#[test]
fn from_and_as_are_ordinary_identifiers() {
    let body = r#"
export from :: () -> I64 { 1 }
export as :: () -> I64 { 2 }

export same :: () -> Bool {
  from() == as()
}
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
        let body = format!("export f :: (v: {name}{args}) -> I64 {{ 0 }}");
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
        let body = format!("export f :: () -> I64 {{\n  {expr}\n}}");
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
export f :: () -> I64 {
  xs :: [1, 2]
  ys :: xs.map((x) => x)
  0
}
"#;
    assert_has(
        &one("recv_list", body),
        "recv_list.lt",
        "add `list :: import \"std\"` to this package",
    );

    let body = r#"
export f :: (o: Option<I64>) -> Option<I64> {
  o.map((x) => x)
}
"#;
    assert_has(
        &one("recv_option", body),
        "recv_option.lt",
        "add `option :: import \"std\"` to this package",
    );

    let body = r#"
export f :: (s: Utf8) -> U64 {
  s.len()
}
"#;
    assert_has(
        &one("recv_utf8", body),
        "recv_utf8.lt",
        "add `utf8 :: import \"std\"` to this package",
    );

    let body = r#"
export f :: (b: Bytes) -> U64 {
  b.len()
}
"#;
    assert_has(
        &one("recv_bytes", body),
        "recv_bytes.lt",
        "add `bytes :: import \"std\"` to this package",
    );

    let body = r#"
list { List } :: import "std"

export f :: () -> List<I64> {
  xs :: [1, 2]
  xs.map((x) => x)
}
"#;
    assert_ok(&one("recv_enabled", body), "recv_enabled.lt");

    let body = r#"
option :: import "std"

export f :: (o: Option<I64>) -> Option<I64> {
  if option.is_none(o) {
    None
  } else {
    o.map((x) => x)
  }
}
"#;
    assert_ok(&one("recv_option_enabled", body), "recv_option_enabled.lt");

    let body = r#"
export a :: (x: I8) -> U16 { x.to_U16() }
export b :: (x: I8) -> Option<U16> { x.try_to_U16() }
export c :: (s: Utf8) -> Option<Bytes> { s.to_bytes() }
export d :: (s: Utf8) -> Option<Ascii> { s.to_ascii() }
export e :: (b: Bytes) -> Option<Utf8> { b.to_utf8() }
"#;
    assert_ok(&one("core_conversions", body), "core_conversions.lt");
}

#[test]
fn display_and_interpolation_follow_core_boundary() {
    let body = r#"
export interpolate :: (n: I64) -> Utf8 {
  `n=${n}`
}
"#;
    assert_ok(&one("interpolate", body), "interpolate.lt");

    let body = r#"
export show :: (n: I64) -> Utf8 {
  display.to_string(n)
}
"#;
    assert_has(
        &one("display_missing", body),
        "display_missing.lt",
        "unknown type or value `display`",
    );

    let body = r#"
display :: import "std"

export show :: (n: I64) -> Utf8 {
  display.to_string(n)
}
"#;
    assert_ok(&one("display_ok", body), "display_ok.lt");

    let body = r#"
export show :: (n: I64) -> Utf8 {
  n.to_string()
}
"#;
    assert_has(
        &one("to_string_missing", body),
        "to_string_missing.lt",
        "`to_string` comes from std package `display`; add `display :: import \"std\"` to this package",
    );

    let body = r#"
display :: import "std"

export show_direct :: (n: I64) -> Utf8 {
  display.to_string(n)
}

export show_receiver :: (n: I64) -> Utf8 {
  n.to_string()
}
"#;
    assert_ok(&one("display_both", body), "display_both.lt");

    let body = r#"
export Price :: struct {
  amount: I64
}

export to_string :: (p: Price) -> Utf8 {
  `price=${p.amount}`
}

export show :: (p: Price) -> Utf8 {
  p.to_string()
}
"#;
    assert_ok(&one("to_string_override", body), "to_string_override.lt");
}

#[test]
fn expect_requires_import_and_test_context() {
    let body = r#"
export f :: () -> I64 {
  expect.true(true)
  0
}
"#;
    assert_has(
        &one("expect_no_import", body),
        "expect_no_import.lt",
        "unknown type or value `expect`",
    );

    let body = r#"
expect :: import "std"

export f :: () -> I64 {
  expect.true(true)
  0
}
"#;
    assert_has(
        &one("expect_outside_test", body),
        "expect_outside_test.lt",
        "only available inside",
    );

    let body = r#"
expect :: import "std"

ok :: test {
  expect.true(true)
}
"#;
    assert_ok(&one("expect_in_test", body), "expect_in_test.lt");
}

#[test]
fn operators_work_without_packages_but_explicit_helpers_require_import() {
    let body = r#"
export add :: (a: I64, b: I64) -> Result<I64, NumError> {
  a + b
}

export same :: (a: I64, b: I64) -> Bool {
  a == b
}

export less :: (a: I64, b: I64) -> Bool {
  a < b
}
"#;
    assert_ok(&one("operators_core", body), "operators_core.lt");

    let cases = [
        (
            "export f :: (a: I64, b: I64) -> Result<I64, NumError> { int.add(a, b) }",
            "int",
        ),
        ("export f :: (a: I64, b: I64) -> Bool { eq.eq(a, b) }", "eq"),
        (
            "export f :: (a: I64, b: I64) -> Bool { ord.lt(a, b) }",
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
  json { export Value as JSONValue, parse as parse_json }, utf8 { export len as text_len } :: import "std"

  export parse_len :: (s: Utf8) -> U64 {
    match parse_json(s) {
      Ok(_) => text_len(s)
      Err(_) => 0
    }
  }
}
"#;
    let app = r#"
app :: package {
  facade { JSONValue, text_len } :: import

  export id :: (v: JSONValue) -> JSONValue {
    v
  }

  export len_of :: (s: Utf8) -> U64 {
    text_len(s)
  }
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
  facade { parse_json } :: import

  export f :: (s: Utf8) -> Utf8 {
    s
  }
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
  export Price :: struct { amount: I64 }
  export format :: (p: Price) -> Utf8 { "x" }
}
"#;
    let facade = r#"
facade :: package {
  money { export Price as P, format } :: import

  export label :: (p: P) -> Utf8 {
    format(p)
  }
}
"#;
    let app = r#"
app :: package {
  facade { P } :: import

  export make :: () -> P {
    P(amount: 1)
  }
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
  facade { format } :: import

  export f :: () -> I64 { 1 }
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
list as arr, map as obj :: import "std"

export f :: () -> U64 {
  xs :: [1, 2]
  arr.len(xs)
}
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
json { export Value as JSONValue } :: import "std"

export label :: () -> Utf8 {
  "x"
}
"#;
    assert_ok(&one("export_used", body), "export_used.lt");

    let body = r#"
json { Value, parse } :: import "std"

export f :: (v: Value) -> Value {
  v
}
"#;
    assert_ok(&one("item_list_used", body), "item_list_used.lt");
}

#[test]
fn std_types_resolve_only_through_imports_and_qualifiers() {
    let body = r#"
decimal, json, list, map, ord :: import "std"

export typed :: (
  xs: list.List<I64>,
  m: map.Map<Utf8, I64>,
  e: map.Entry<Utf8, I64>,
  o: ord.Ordering,
  r: decimal.Rounding,
  v: json.Value,
  n: json.JsonNumber,
) -> I64 { 0 }
"#;
    assert_ok(&one("std_qualified_types", body), "std_qualified_types.lt");

    let body = r#"
decimal { Rounding }, json { Value, JsonNumber }, list { List }, map { Entry, Map }, ord { Ordering } :: import "std"

export typed :: (
  xs: List<I64>,
  m: Map<Utf8, I64>,
  e: Entry<Utf8, I64>,
  o: Ordering,
  r: Rounding,
  v: Value,
  n: JsonNumber,
) -> I64 { 0 }

export make_entry :: () -> Entry<Utf8, I64> {
  Entry(key: "a", value: 1)
}
"#;
    assert_ok(
        &one("std_destructured_types", body),
        "std_destructured_types.lt",
    );
}

#[test]
fn aliased_std_type_imports_work_in_annotations_and_patterns() {
    let body = r#"
json { Value as JSONValue }, list { List as Items }, map { Entry as PairEntry }, ord { Ordering as Cmp } :: import "std"

export size :: (xs: Items<I64>) -> U64 {
  xs.len()
}

export key :: (e: PairEntry<Utf8, I64>) -> Utf8 {
  e.key
}

export make_entry :: () -> PairEntry<Utf8, I64> {
  PairEntry(key: "a", value: 1)
}

export id_json :: (v: JSONValue) -> JSONValue {
  v
}

export is_less :: (o: Cmp) -> Bool {
  match o {
    Cmp.Less => true
    Cmp.Equal => false
    Cmp.Greater => false
  }
}
"#;
    assert_ok(&one("std_aliases", body), "std_aliases.lt");
}

#[test]
fn core_types_and_variants_need_no_import() {
    let body = r#"
export typed :: (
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

export ok :: (n: I64) -> Result<I64, NumError> {
  Ok(n)
}

export none :: () -> Option<I64> {
  None
}

export err :: () -> Result<I64, NumError> {
  Err(NumError.Overflow)
}
"#;
    assert_ok(&one("core_types", body), "core_types.lt");
}

#[test]
fn collection_literals_work_without_type_imports() {
    let body = r#"
export f :: () -> I64 {
  xs :: [1, 2]
  d :: ["a": 1, "b": 2]
  0
}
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
                "export List :: struct { raw: I64 }\n\nexport len :: (l: List) -> I64 { l.raw }",
            ),
        ),
        (
            "app.lt",
            file(
                "list as user_list :: import\nlist as std_list :: import \"std\"",
                "app",
                "export from_user :: (l: user_list.List) -> I64 {\n  user_list.len(l)\n}\n\nexport from_std :: (xs: std_list.List<I64>) -> U64 {\n  std_list.len(xs)\n}",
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
                "export Value :: enum { Mine }\n\nexport tag :: (v: Value) -> I64 {\n  match v {\n    Value.Mine => 1\n  }\n}",
            ),
        ),
        (
            "app.lt",
            file(
                "value :: import",
                "app",
                "export run :: () -> I64 {\n  value.tag(value.Value.Mine)\n}",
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
        let struct_body = format!("export {name} :: struct {{ value: I64 }}");
        assert_ok(
            &one("user_struct_type", &struct_body),
            "user_struct_type.lt",
        );
        let enum_body = format!("export {name} :: enum {{ A }}");
        assert_ok(&one("user_enum_type", &enum_body), "user_enum_type.lt");
    }
}

#[test]
fn core_type_names_are_reserved_builtins() {
    for name in [
        "Bool", "U8", "U16", "U32", "U64", "U128", "I8", "I16", "I32", "I64", "I128", "Decimal",
        "Ascii", "Utf8", "Utf16", "Utf32", "Bytes", "Option", "Result", "NumError", "Pair",
    ] {
        let body = format!("export {name} :: struct {{ value: I64 }}");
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
  json { export Value as JSONValue } :: import "std"
}
"#;
    let app = r#"
app :: package {
  json { Value } :: import "std"
  facade { JSONValue } :: import

  export same :: (v: Value) -> JSONValue {
    v
  }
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
            pkg("models", "export Point :: struct { x: I64 }"),
        ),
        (
            "app.lt",
            file(
                "models { Point as P } :: import",
                "app",
                "export read :: (p: P) -> I64 {\n  match p {\n    P { x } => x\n  }\n}",
            ),
        ),
    ];
    assert_ok(&files, "app.lt");
}

#[test]
fn array_has_no_imported_type_spelling() {
    let body = r#"
array :: import "std"
export f :: (xs: array.Array<I64>) -> U64 { 0 }
"#;
    assert_has(
        &one("array_type", body),
        "array_type.lt",
        "unknown type `array.Array`",
    );

    let body = r#"
array { Array } :: import "std"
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
display :: import "std"
export show :: () -> Utf8 { [1, 2].to_string() }
"#;
    assert_ok(&one("list_to_string", body), "list_to_string.lt");

    let body = r#"
export show :: () -> Utf8 { [1, 2].to_string() }
"#;
    assert_has(
        &one("list_to_string_missing", body),
        "list_to_string_missing.lt",
        "`to_string` comes from std package `display`; add `display :: import \"std\"` to this package",
    );
}

#[test]
fn display_is_unused_when_user_to_string_override_handles_call() {
    let body = r#"
display :: import "std"

export Point :: struct {
  x: I64
}

export to_string :: (p: Point) -> Utf8 {
  `Point(${p.x})`
}

export show :: (p: Point) -> Utf8 {
  p.to_string()
}
"#;
    assert_has(
        &one("display_unused_override", body),
        "display_unused_override.lt",
        "import `display` is never used",
    );
}

#[test]
fn qualified_std_struct_patterns_work() {
    let body = r#"
map { Entry } :: import "std"

export get_value :: (e: Entry<Utf8, I64>) -> I64 {
  match e {
    map.Entry { key, value } => value
  }
}
"#;
    assert_ok(&one("std_struct_pattern", body), "std_struct_pattern.lt");
}

#[test]
fn non_type_std_export_in_type_position_is_reported() {
    let body = r#"
json :: import "std"
export f :: (v: json.parse) -> I64 { 0 }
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
bytes { get_u8_be, put_u8_be }, decimal { from_json_number }, json { JsonNumber } :: import "std"

export read_be :: (b: Bytes) -> Option<U8> { get_u8_be(b, 0) }
export write_be :: (b: Bytes) -> Option<Bytes> { put_u8_be(b, 0, 1) }
export parse_num :: (n: JsonNumber) -> Option<Decimal<2>> {
  from_json_number(n)
}
"#;
    assert_ok(&one("std_bytes_decimal", body), "std_bytes_decimal.lt");
}

#[test]
fn destructuring_keyword_named_std_exports_works() {
    let body = r#"
expect { true as check_true } :: import "std"

passes :: test {
  check_true(true)
}
"#;
    assert_ok(&one("std_keyword_item", body), "std_keyword_item.lt");
}

#[test]
fn mismatched_to_string_override_still_credits_display_import() {
    let body = r#"
display :: import "std"

export Point :: struct {
  x: I64
}

export Line :: struct {
  y: I64
}

export to_string :: (p: Point) -> Utf8 {
  `Point(${p.x})`
}

export show :: (l: Line) -> Utf8 {
  l.to_string()
}
"#;
    assert_ok(
        &one("display_used_for_other_type", body),
        "display_used_for_other_type.lt",
    );
}

#[test]
fn specialized_generic_to_string_override_still_credits_display_for_other_instantiation() {
    let body = r#"
display :: import "std"

export Box<T> :: struct {
  value: T
}

export to_string :: (b: Box<I64>) -> Utf8 {
  "i64"
}

export show :: (b: Box<Utf8>) -> Utf8 {
  b.to_string()
}
"#;
    assert_ok(
        &one("generic_override_instantiation", body),
        "generic_override_instantiation.lt",
    );
}

#[test]
fn specialized_generic_to_string_override_falls_back_to_display_for_non_nominal_receiver() {
    let body = r#"
display :: import "std"

export Box<T> :: struct {
  value: T
}

export to_string :: (b: Box<I64>) -> Utf8 {
  "i64"
}

export show :: (n: I64) -> Utf8 {
  n.to_string()
}
"#;
    assert_ok(
        &one("generic_override_non_generic_fallback", body),
        "generic_override_non_generic_fallback.lt",
    );
}

#[test]
fn abi_surface_accepts_abi_safe_types() {
    let body = r#"
json { JsonNumber } :: import "std"

api abi Store :: handle

api abi Label :: enum {
  Empty
  Text(Utf8)
  Raw(Bytes)
}

api abi Detail :: struct {
  count: U32
  label: Label
}

api abi Book :: struct {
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

api abi apply :: (f: (I64) -> I64, x: I64) -> I64 {
  f(x)
}

export api abi lookup :: (id: I64, book: Option<Book>) -> Result<I64, NumError> {
  Ok(id)
}

api abi pass_store :: (s: Store) -> Store {
  s
}

api abi ping :: () {
}
"#;
    assert_ok(&one("ffi", body), "ffi.lt");
}

#[test]
fn abi_surface_rejects_collections_and_native_scalars() {
    for ty in ["List<I64>", "Map<Utf8, I64>", "Dict<I64>", "Set<I64>"] {
        let imports = match &ty[..ty.find('<').unwrap()] {
            "List" => "list { List } :: import \"std\"\n\n",
            "Map" => "map { Map } :: import \"std\"\n\n",
            "Dict" => "dict { Dict } :: import \"std\"\n\n",
            "Set" => "set { Set } :: import \"std\"\n\n",
            _ => "",
        };
        let body = format!("{imports}api abi Bad :: struct {{\n  value: {ty}\n}}\n");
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
            "map { Map } :: import \"std\"\n\n"
        } else {
            "list { List } :: import \"std\"\n\n"
        };
        let body = format!("{imports}api abi Bad :: struct {{\n  value: {ty}\n}}\n");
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
        "api abi Box<T> :: struct {\n  value: T\n}\n",
        "api abi Either<T> :: enum {\n  Empty\n  Just(T)\n}\n",
        "api abi identity<T> :: (value: T) -> T {\n  value\n}\n",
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
    let body = "api abi Node :: enum {\n  Leaf\n  Next(Node)\n}\n";
    let messages = run(&one("ffi", body), "ffi.lt");
    assert_eq!(messages.len(), 1, "{messages:#?}");
    assert!(messages[0].contains("is recursive"), "{messages:#?}");
}

#[test]
fn abi_surface_rejects_api_types_not_marked_abi() {
    let body = r#"
api Book :: struct {
  title: Utf8
}

api abi label :: (b: Book) -> Utf8 {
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

api abi read :: (n: Native) -> I64 {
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
api Store :: handle

api abi read :: (s: Store) -> I64 {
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
        &one("ffi", "api(convert) abi f :: () -> I64 { 1 }\n"),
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
            "nat :: native {\n  api abi f :: () -> I64\n}\n".to_string(),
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
