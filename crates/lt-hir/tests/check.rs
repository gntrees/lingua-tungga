use std::path::PathBuf;

use lt_hir::{check_entries, MapLoader};

/// Wrap a package body in `package <name> { … }`.
fn pkg(name: &str, body: &str) -> String {
    format!("package {name} {{\n{body}\n}}\n")
}

/// A file with imports scoped to its single package block (v4).
fn file(imports: &str, name: &str, body: &str) -> String {
    format!("package {name} {{\n{imports}\n\n{body}\n}}\n")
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

export fn older(u: User) -> Result<Int, NumError> {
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
"#;

#[test]
fn package_with_struct_enum_and_functions() {
    assert_ok(&[("models.lt", pkg("models", USER))], "models.lt");
}

#[test]
fn receiver_sugar_calls_package_function() {
    let body = r#"
export struct Point {
  x: Int
  y: Int
}

export fn len(p: Point) -> Result<Int, NumError> {
  p.x + p.y
}

export fn use_it(p: Point) -> Result<Int, NumError> {
  p.len()
}
"#;
    assert_ok(&one("geo", body), "geo.lt");
}

#[test]
fn receiver_function_must_take_its_type_first() {
    let body = r#"
export struct Point {
  x: Int
}

export fn len(n: Int) -> Int {
  n
}

export fn use_it(p: Point) -> Int {
  p.len()
}
"#;
    assert_has(&one("geo", body), "geo.lt", "has no function `len`");
}

#[test]
fn construction_requires_named_arguments() {
    let body = r#"
export struct Point {
  x: Int
}

export fn origin() -> Point {
  Point(0)
}
"#;
    assert_has(&one("geo", body), "geo.lt", "named arguments");
}

#[test]
fn construction_requires_every_field() {
    let body = r#"
export struct Point {
  x: Int
  y: Int
}

export fn origin() -> Point {
  Point(x: 0)
}
"#;
    assert_has(&one("geo", body), "geo.lt", "missing field `y`");
}

#[test]
fn construction_rejects_unknown_field() {
    let body = r#"
export struct Point {
  x: Int
}

export fn origin() -> Point {
  Point(x: 0, z: 1)
}
"#;
    assert_has(&one("geo", body), "geo.lt", "has no field `z`");
}

#[test]
fn duplicate_field_is_reported() {
    let body = r#"
export struct Point {
  x: Int
  x: Str
}
"#;
    assert_has(&one("geo", body), "geo.lt", "duplicate field `x`");
}

#[test]
fn one_namespace_per_package() {
    let body = r#"
export struct Data {
  value: Int
}

export fn data(d: Data) -> Int {
  d.value
}
"#;
    assert_has(&one("shapes", body), "shapes.lt", "declared more than once");
}

#[test]
fn type_names_are_pascal_case() {
    let body = "export struct user {\n  name: Str\n}\n";
    assert_has(&one("shapes", body), "shapes.lt", "PascalCase");
}

#[test]
fn value_names_are_snake_case() {
    let body = "export fn DoThing() -> Int {\n  1\n}\n";
    assert_has(&one("shapes", body), "shapes.lt", "snake_case");
}

#[test]
fn local_names_are_snake_case() {
    let body = r#"
export fn f() -> Int {
  let Bad_Name = 2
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
export fn f() -> Int {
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
export fn f() -> Int {
  let g = Some(fn(x: Int) => x + 1)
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
export fn f() -> Int {
  let gs = [fn(x: Int) => x + 1]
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
export fn f() -> Int {
  let g: Option<fn(Int) -> Int> = Some(fn(x: Int) => x + 1)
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
export fn f() -> Int {
  let gs = [fn(x: Int) => x + 1]
  let first = gs[0]
  1
}
"#;
    let messages = run(&one("functions", body), "functions.lt");
    assert_eq!(messages.len(), 1, "{messages:#?}");
}

#[test]
fn an_inferred_nominal_cannot_hold_a_function() {
    let body = r#"
export fn f() -> Int {
  let p = Pair(first: fn(x: Int) => x + 1, second: 1)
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
export fn f() -> Int {
  let h: Option<Missing> = Some(fn(x: Int) => x + 1)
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
export fn f(xs: List<Int>) -> Int {
  xs.map(fn(Bad_Name) => Bad_Name).len()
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
export struct Point {
  x: Int
}

export fn f(xs: List<Int>, o: Option<Int>, p: Point) -> Int {
  let g = fn(Bad_Cb: Int) => Bad_Cb
  let Point { x as Bad_Alias } = p
  for Bad_For in xs {
    let unused = Bad_For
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
        ("models.lt", pkg("models", "struct User {\n  name: Str\n}")),
        (
            "app.lt",
            file(
                "import models { User }",
                "app",
                "export fn f(u: User) -> Str {\n  u.name\n}",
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
                "import models { User, greet }",
                "app",
                "export fn hello(u: User) -> Str {\n  greet(u)\n}",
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
                "export let origin: Str = \"local\"\n\nexport struct User {\n  name: Str\n}",
            ),
        ),
        (
            "app.lt",
            file(
                "import models",
                "app",
                "export fn make() -> models.User {\n  models.User(name: models.origin)\n}",
            ),
        ),
    ];
    assert_ok(&files, "app.lt");
}

#[test]
fn private_binding_is_not_reachable_by_qualifier() {
    let files = [
        ("models.lt", pkg("models", "let origin: Str = \"local\"")),
        (
            "app.lt",
            file(
                "import models",
                "app",
                "export fn read() -> Str {\n  models.origin\n}",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "private to package `models`");
}

#[test]
fn import_must_name_a_package_that_exists() {
    let files = [
        ("alpha.lt", pkg("alpha", "export fn f() -> Int {\n  1\n}")),
        ("beta.lt", file("import missing { f }", "beta", "")),
    ];
    assert_has(&files, "beta.lt", "was not found in the root project");
}

#[test]
fn package_names_are_unique_per_build() {
    let files = [
        (
            "one/shared.lt",
            pkg("shared", "export fn f() -> Int {\n  1\n}"),
        ),
        (
            "two/shared.lt",
            pkg("shared", "export fn g() -> Int {\n  2\n}"),
        ),
        (
            "app.lt",
            file(
                "import shared { f }\nimport shared",
                "app",
                "export fn h() -> Int {\n  f()\n}",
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
                "import models { User }",
                "app",
                "export struct User {\n  id: Int\n}\n\nexport fn make() -> User {\n  User(id: 1)\n}",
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
                "import models",
                "app",
                "let models: Int = 1\n\nexport fn read() -> Int {\n  models\n}",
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
fn one_name_cannot_be_imported_twice() {
    let files = [
        ("alpha.lt", pkg("alpha", "export fn f() -> Int {\n  1\n}")),
        (
            "beta.lt",
            file(
                "import alpha { f, f as f }",
                "beta",
                "export fn g() -> Int {\n  f()\n}",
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
            pkg("alpha", "export fn alpha() -> Int {\n  1\n}"),
        ),
        (
            "beta.lt",
            file(
                "import alpha { alpha }",
                "beta",
                "export fn g() -> Int {\n  alpha()\n}",
            ),
        ),
    ];
    assert_has(&files, "beta.lt", "`alpha` is imported twice in this file");
}

#[test]
fn to_string_override_is_used_by_interpolation() {
    let body = r#"
export struct Price {
  amount: Int
}

export fn to_string(p: Price) -> Str {
  `${p.amount}`
}

export fn show(p: Price) -> Str {
  `price: ${p}`
}
"#;
    assert_ok(&one("money", body), "money.lt");
}

#[test]
fn non_exhaustive_match_is_reported() {
    let body = r#"
export enum Role {
  Admin
  Guest
}

export fn label(r: Role) -> Str {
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
export struct Box<T> {
  value: T
}

export fn unbox(b: Box<Int>) -> Int {
  b.value
}
"#;
    assert_ok(&one("box", body), "box.lt");
}

#[test]
fn package_level_bindings_are_inferred() {
    let body = r#"
let limit = 10

export fn at_limit(n: Int) -> Bool {
  n >= limit
}
"#;
    assert_ok(&one("config", body), "config.lt");
}

#[test]
fn bindings_are_immutable() {
    let files = [
        ("config.lt", pkg("config", "export let limit = 10")),
        (
            "app.lt",
            file(
                "import config { limit }",
                "app",
                "export fn bump() -> Int {\n  limit = 11\n  limit\n}",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "immutable");
}

#[test]
fn expect_is_only_available_in_tests() {
    let body = r#"
export fn f() -> Int {
  expect.eq(1, 1)
  0
}
"#;
    assert_has(&one("app", body), "app.lt", "only available inside");
}

#[test]
fn test_declaration_uses_expect() {
    let body = r#"
export fn double(n: Int) -> Result<Int, NumError> {
  n * 2
}

test "doubles" {
  expect.eq(double(2), 4)
}
"#;
    assert_ok(&one("app", body), "app.lt");
}

#[test]
fn tagged_template_tag_is_a_package_function() {
    let body = r#"
export fn query(parts: List<Str>, values: List<Int>) -> Str {
  "q"
}

export fn find(id: Int) -> Str {
  query`select ${id}`
}
"#;
    assert_ok(&one("sql", body), "sql.lt");
}

#[test]
fn jsx_tag_is_a_struct() {
    let body = r#"
export struct Element {
  tag: Str
  children: List<Str>
}

export fn render() -> Element {
  <Element tag="div">hello</Element>
}
"#;
    assert_ok(&one("view", body), "view.lt");
}

#[test]
fn jsx_rejects_unknown_tag() {
    let body = r#"
export fn render() -> Int {
  <Missing tag="div" />
  0
}
"#;
    assert_has(&one("view", body), "view.lt", "unknown struct `Missing`");
}

#[test]
fn jsx_empty_children_must_still_be_a_list() {
    let body = r#"
export struct Label {
  text: Str
  children: Str
}

export fn render() -> Label {
  <Label text="hello" />
}
"#;
    assert_has(
        &one("view", body),
        "view.lt",
        "`children` of `Label` must be a `List<...>`, found `Str`",
    );
}

#[test]
fn jsx_empty_children_accepts_a_list() {
    let body = r#"
export struct Label {
  text: Str
  children: List<Str>
}

export fn render() -> Label {
  <Label text="hello" />
}
"#;
    assert_ok(&one("view", body), "view.lt");
}

#[test]
fn assigning_to_a_non_mut_local_is_reported() {
    let body = r#"
export fn f() -> Int {
  let x = 1
  x = 2
  x
}
"#;
    assert_has(&one("app", body), "app.lt", "immutable");
}

#[test]
fn struct_field_types_are_checked() {
    let body = r#"
export struct Point {
  x: Int
}

export fn bad() -> Point {
  Point(x: "no")
}
"#;
    assert_has(&one("geo", body), "geo.lt", "expected `Int`");
}

#[test]
fn importing_a_missing_name_is_reported() {
    let files = [
        ("models.lt", pkg("models", "export fn f() -> Int {\n  1\n}")),
        (
            "app.lt",
            file(
                "import models { nowhere }",
                "app",
                "export fn g() -> Int {\n  1\n}",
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
                "export struct Point {\n  x: Int\n}\n\nfn secret(p: Point) -> Int {\n  42\n}",
            ),
        ),
        (
            "app.lt",
            file(
                "import geo { Point }",
                "app",
                "export fn peek(p: Point) -> Int {\n  p.secret()\n}",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "`secret` is private to package `geo`");
}

#[test]
fn private_receiver_functions_work_inside_their_package() {
    let body = r#"
export struct Point {
  x: Int
}

fn secret(p: Point) -> Int {
  42
}

export fn peek(p: Point) -> Int {
  p.secret()
}
"#;
    assert_ok(&one("geo", body), "geo.lt");
}

#[test]
fn ordering_is_a_surface_type() {
    let body = "export fn compare(a: Int, b: Int) -> Ordering {\n  ord.cmp(a, b)\n}\n";
    assert_ok(&one("compare", body), "compare.lt");
}

#[test]
fn embed_field_satisfies_the_base_parameter() {
    let body = r#"
export struct TableInfo {
  name: Str
}

export struct UsersTable {
  embed table_info: TableInfo
  id: IntColumn
}

export struct IntColumn {
  name: Str
}

export fn use_table(t: TableInfo) -> Str {
  t.name
}

export fn call_it(u: UsersTable) -> Str {
  use_table(u)
}
"#;
    assert_ok(&one("tables", body), "tables.lt");
}

#[test]
fn unrelated_struct_does_not_satisfy_the_base_parameter() {
    let body = r#"
export struct TableInfo {
  name: Str
}

export struct OtherTable {
  embed table_info: String
}

export struct IntColumn {
  name: Str
}

export struct UsersTable {
  embed table_info: TableInfo
  id: IntColumn
}

export fn use_table(t: TableInfo) -> Str {
  t.name
}

export fn call_it(u: UsersTable) -> Str {
  use_table(u)
}

export struct Unrelated {
  name: Str
}

export fn bad(u: Unrelated) -> Str {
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
export struct TableInfo {
  name: Str
}

export struct UsersTable {
  embed table_info: TableInfo
  id: Int
}

export fn table_name(u: UsersTable) -> Str {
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
export struct TableInfo {
  name: Str
}

export struct UsersTable {
  embed table_info: TableInfo
  table_info: Str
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
export struct Row {
  embed: Str
  id: Int
}

export fn value(r: Row) -> Str {
  r.embed
}
"#;
    assert_ok(&one("rows", body), "rows.lt");
}

#[test]
fn embed_requires_a_struct_type() {
    let body = r#"
export struct UsersTable {
  embed table_info: Str
  id: Int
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
export struct TableInfo {
  name: Str
}

export struct UsersBase {
  embed table_info: TableInfo
  id: Int
}

export struct UsersTable {
  embed users_base: UsersBase
  name: Str
}

export fn use_table(t: TableInfo) -> Str {
  t.name
}

export fn bad(u: UsersTable) -> Str {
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
export struct TableInfo {
  name: Str
}

export struct UsersTable {
  embed table_info: TableInfo
  id: Int
}

export fn pair<T>(a: T, b: T) -> T {
  a
}

export fn call_it(t: TableInfo, u: UsersTable) -> TableInfo {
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
export struct Base {
  label: Str
}

export struct Derived {
  embed base: Base
  count: Int
}

export fn pick(flag: Bool) -> Base {
  if flag { Base(label: "a") } else { Derived(base: Base(label: "b"), count: 1) }
}
"#;
    assert_has(&one("pick", body), "pick.lt", "in this `else` branch");
}

#[test]
fn embed_does_not_widen_between_match_arms() {
    let body = r#"
export struct Base {
  label: Str
}

export struct Derived {
  embed base: Base
  count: Int
}

export enum Flag {
  On
  Off
}

export fn pick(flag: Flag) -> Base {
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
export struct Base {
  label: Str
}

export struct Derived {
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
export struct A {
  embed b: B
}

export struct B {
  embed a: A
}
"#;
    assert_has(&one("cycle", body), "cycle.lt", "embed cycle");
}

#[test]
fn embed_does_not_widen_into_the_error_type_of_try() {
    let body = r#"
export struct Base {
  label: Str
}

export struct Derived {
  embed base: Base
  count: Int
}

export fn inner() -> Result<Int, Derived> {
  Err(Derived(base: Base(label: "x"), count: 1))
}

export fn outer() -> Result<Int, Base> {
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
export fn f(o: Option<Int>) -> Int {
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
export fn f(o: Option<Option<Int>>) -> Int {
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
export fn f(o: Option<Int>) -> Int {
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
export struct Box<T> {
  v: T
}

export fn show(b: Box<Int>) -> Str {
  "int"
}

export fn g(b: Box<Str>) -> Str {
  b.show()
}
"#;
    assert_has(&one("box", body), "box.lt", "has no function `show`");
}

#[test]
fn receiver_generics_follow_the_parameter_order() {
    let body = r#"
export struct Couple<A, B> {
  first: A
  second: B
}

export fn swap<X, Y>(p: Couple<Y, X>) -> Couple<X, Y> {
  Couple(first: p.second, second: p.first)
}

export fn swapped(p: Couple<Int, Str>) -> Couple<Str, Int> {
  p.swap()
}
"#;
    assert_ok(&one("pair", body), "pair.lt");
}

#[test]
fn a_plain_generic_function_is_not_a_receiver() {
    let body = r#"
export struct Point {
  x: Int
}

export fn wrap<T>(v: T) -> List<T> {
  [v]
}

export fn f(p: Point) -> List<Point> {
  p.wrap()
}
"#;
    assert_has(&one("point", body), "point.lt", "has no function `wrap`");
}

#[test]
fn a_receiver_generic_may_be_inferred_from_a_later_argument() {
    let body = r#"
export struct Duo<A, B> {
  first: A
  second: B
}

export fn with_value<X, Y>(p: Duo<X, X>, other: Y) -> Y {
  other
}

export fn f(p: Duo<Int, Int>) -> Int {
  p.with_value(5)
}
"#;
    assert_ok(&one("duo", body), "duo.lt");
}

#[test]
fn a_builtin_lambda_has_its_own_result_type() {
    let body = r#"
export fn g(xs: List<Option<Int>>) -> Option<List<Int>> {
  Some(xs.map(fn(x) => x?))
}
"#;
    assert_has(&one("opt", body), "opt.lt", "as the lambda result");
}

#[test]
fn return_inside_a_builtin_lambda_binds_its_own_result() {
    let body = r#"
export fn g(o: Option<Int>) -> Option<Int> {
  o.and_then(fn(x) => {
    if x < 0 {
      return None
    }
    Some(result.unwrap_or(x + 1, 0))
  })
}
"#;
    assert_ok(&one("opt", body), "opt.lt");
}

#[test]
fn a_dict_field_is_instantiated_with_its_struct_generic() {
    let body = r#"
export struct Box<T> {
  items: Dict<T>
}

export fn g(b: Box<Int>) -> Int {
  b.items.get("a").unwrap_or(0)
}
"#;
    assert_ok(&one("box", body), "box.lt");
}

#[test]
fn a_function_typed_parameter_is_instantiated_with_its_generic() {
    let body = r#"
export fn apply<T>(f: fn(T) -> T, x: T) -> T {
  f(x)
}

export fn inc(v: Int) -> Int {
  result.unwrap_or(v + 1, 0)
}

export fn call_inc() -> Int {
  apply(inc, 1)
}

export fn call_lambda() -> Int {
  apply(fn(v: Int) => result.unwrap_or(v + 1, 0), 1)
}

export fn call_inferred() -> Int {
  apply(fn(v) => v, 1)
}
"#;
    assert_ok(&one("apply", body), "apply.lt");
}

#[test]
fn two_forward_referenced_bindings_may_meet() {
    let body = r#"
export fn get() -> Result<Int, NumError> {
  total
}

let total = a + b
let a = 1
let b = 2
"#;
    assert_ok(&one("order", body), "order.lt");
}

#[test]
fn a_forward_referenced_binding_may_be_a_receiver() {
    let body = r#"
export struct Vec2 {
  x: Int
  y: Int
}

export fn get_x() -> Int {
  p.x
}

let p = Vec2(x: 1, y: 2)
"#;
    assert_ok(&one("order", body), "order.lt");
}

#[test]
fn a_binding_cycle_is_reported() {
    let body = r#"
let a: Int = b + 1
let b: Int = a + 1
"#;
    assert_has(&one("cycle", body), "cycle.lt", "initialization cycle");
}

#[test]
fn a_binding_may_be_used_before_it_is_declared() {
    let body = r#"
export fn read() -> Int {
  total
}

let total = result.unwrap_or(base + 1, 0)
let base = 10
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
    assert_eq!(types, ["Int", "Int"], "both bindings must be fully typed");
}

#[test]
fn a_struct_pattern_field_name_does_not_shadow_a_binding() {
    let body = r#"
export struct Point {
  x: Int
  y: Int
}

let x = 10
let p = Point(x: 1, y: 2)
let total = match p {
  Point { x: y } => result.unwrap_or(x + y, 0)
}

export fn get() -> Int {
  total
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
        .find(|binding| binding.name == "total")
        .expect("total binding");
    assert_eq!(total.ty.to_string(), "Int");
}

#[test]
fn a_struct_pattern_must_name_the_matched_struct() {
    let body = r#"
export struct Point {
  x: Int
}

export struct Other {
  x: Int
}

export fn f(p: Point) -> Int {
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
                "export struct Point {\n  x: Int\n}\n\nexport struct Other {\n  x: Int\n}",
            ),
        ),
        (
            "app.lt",
            file(
                "import models { Point }",
                "app",
                "export fn good(p: Point) -> Int {\n  match p {\n    models.Point { x } => x\n  }\n}\n\nexport fn bad(p: Point) -> Int {\n  match p {\n    models.Other { x } => x\n  }\n}",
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
let a = a + 1

export fn get() -> Int {
  a
}
"#;
    assert_has(&one("cycle", body), "cycle.lt", "initialization cycle");
}

#[test]
fn a_binding_downstream_of_a_cycle_says_so() {
    let body = r#"
let a: Int = b + 1
let b: Int = a + 1
let dependent: Int = a + 10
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
export struct Point {
  x: Int
  y: Int
}

let x: Int = result.unwrap_or(total + 1, 0)
let p = Point(x: 1, y: 2)
let total = match p {
  Point { x } => result.unwrap_or(x + 1, 0)
}

export fn get() -> Int {
  total
}
"#;
    assert_ok(&one("pattern", body), "pattern.lt");
}

#[test]
fn a_local_ordering_uses_its_own_variants() {
    let body = r#"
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
                "export fn inc(v: Int) -> Int {\n  result.unwrap_or(v + 1, 0)\n}\n\nexport let bump: fn(Int) -> Int = inc",
            ),
        ),
        (
            "app.lt",
            file(
                "import s12lib",
                "app",
                "export fn run() -> Int {\n  s12lib.bump(1)\n}",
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
                "fn inc(v: Int) -> Int {\n  result.unwrap_or(v + 1, 0)\n}\n\nlet bump: fn(Int) -> Int = inc",
            ),
        ),
        (
            "app.lt",
            file(
                "import s12lib",
                "app",
                "export fn run() -> Int {\n  s12lib.bump(1)\n}",
            ),
        ),
    ];
    assert_has(&files, "app.lt", "private to package `s12lib`");
}

#[test]
fn a_local_enum_shadows_the_prelude() {
    let body = r#"
export enum Value {
  Num(Int)
  Text(Str)
}

export fn make() -> Value {
  Value.Num(1)
}

export fn number(v: Value) -> Int {
  match v {
    Value.Num(n) => n
    Value.Text(_) => 0
  }
}
"#;
    assert_ok(&one("local", body), "local.lt");
}

#[test]
fn a_local_struct_shadows_the_prelude() {
    let body = r#"
export struct Pair {
  first: Int
}

export fn make() -> Pair {
  Pair(first: 1)
}

export fn first(p: Pair) -> Int {
  p.first
}
"#;
    assert_ok(&one("local", body), "local.lt");
}

#[test]
fn a_block_ending_in_return_has_the_function_result_type() {
    let body = r#"
export fn f(x: Int) -> Int {
  return x
}
"#;
    assert_ok(&one("early", body), "early.lt");
}

#[test]
fn both_returning_if_branches_have_the_function_result_type() {
    let body = r#"
export fn sign(x: Int) -> Int {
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
export fn pick(o: Option<Int>) -> Int {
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
export fn f(x: Int) -> Int {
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
            pkg("money", "export struct Price {\n  amount: Int\n}"),
        ),
        (
            "facade.lt",
            file(
                "export import money { Price as P }",
                "facade",
                "export fn label() -> Str {\n  \"facade\"\n}",
            ),
        ),
        (
            "app.lt",
            file(
                "import facade { P }",
                "app",
                "export fn make() -> P {\n  P(amount: 1)\n}",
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
            pkg("money", "export struct Price {\n  amount: Int\n}"),
        ),
        (
            "facade.lt",
            file(
                "export import money { Price as P }",
                "facade",
                "export fn id(p: P) -> P {\n  p\n}",
            ),
        ),
        (
            "app.lt",
            file(
                "import money { Price }\nimport facade { P }",
                "app",
                "export fn same(p: Price) -> P {\n  facade.id(p)\n}",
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
            pkg("money", "struct Hidden {\n  amount: Int\n}"),
        ),
        (
            "facade.lt",
            file(
                "export import money { Hidden }",
                "facade",
                "export fn label() -> Str {\n  \"facade\"\n}",
            ),
        ),
    ];
    assert_has(&files, "facade.lt", "private to package `money`");
}

#[test]
fn a_file_may_declare_several_packages() {
    let files = [(
        "multi.lt",
        "package alpha {\n}\n\npackage beta {\n}\n".to_string(),
    )];
    assert_ok(&files, "multi.lt");

    let files = [("empty.lt", "".to_string())];
    assert_has(&files, "empty.lt", "at least one `package`");
}

#[test]
fn api_surface_accepts_scalars_records_enums_and_options() {
    let body = r#"
api struct Book {
  title: Str
  pages: Int
}

api enum Genre {
  Fiction
  Reference(Int)
}

export api fn parse(s: Str) -> Option<Book> {
  None
}

api fn label(b: Book) -> Genre {
  Genre.Fiction
}

api fn score(g: Genre) -> Result<Int, Str> {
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
api struct Catalog {
  books: List<Int>
}
"#;
    assert_ok(&one("shop", body), "shop.lt");
}

#[test]
fn api_signature_cannot_name_a_non_api_type() {
    let body = r#"
export struct Book {
  title: Str
}

api fn title(b: Book) -> Str {
  b.title
}
"#;
    assert_has(&one("shop", body), "shop.lt", "which is not an `api` type");
}

#[test]
fn api_declarations_can_be_generic() {
    let body = r#"
api fn identity<T>(value: T) -> T {
  value
}
"#;
    assert_ok(&one("shop", body), "shop.lt");
}

#[test]
fn api_types_cannot_be_recursive() {
    let body = r#"
api struct Node {
  next: Node
}
"#;
    assert_has(&one("shop", body), "shop.lt", "is recursive");
}

#[test]
fn api_recursion_through_generic_argument_is_rejected() {
    let body = r#"
api struct Box<T> {
  value: T
}

api struct Node {
  box: Box<Node>
}
"#;
    assert_has(&one("shop", body), "shop.lt", "is recursive");
}

#[test]
fn api_does_not_apply_to_bindings() {
    let body = "api let limit = 10\n";
    assert_has(&one("shop", body), "shop.lt", "does not apply to bindings");
}

#[test]
fn api_without_export_is_allowed() {
    let body = r#"
api fn secret() -> Int {
  1
}
"#;
    assert_ok(&one("shop", body), "shop.lt");
}

#[test]
fn array_literal_must_match_the_declared_length() {
    let body = r#"
api fn bad() -> Int[2] {
  [1, 2, 3]
}
"#;
    assert_has(&one("shop", body), "shop.lt", "fixes the length at 2");
}

#[test]
fn api_records_may_hold_fixed_arrays() {
    let body = r#"
api struct Grid {
  cells: Int[2]
}

api fn cell(g: Grid, i: Int) -> Option<Int> {
  g.cells[i]
}
"#;
    assert_ok(&one("shop", body), "shop.lt");
}

#[test]
fn one_file_may_declare_several_packages() {
    let body = "package alpha {\n  import beta { tool }\n\n  export fn a() -> Int {\n    tool()\n  }\n}\n\npackage beta {\n  export fn tool() -> Int {\n    1\n  }\n}\n";
    assert_ok(&[("multi.lt", body.to_string())], "multi.lt");
}

#[test]
fn a_package_in_another_file_is_addressed_by_name() {
    let files = [
        (
            "alpha.lt",
            pkg(
                "alpha",
                "import beta { tool }\n\nexport fn a() -> Int {\n  tool()\n}",
            ),
        ),
        ("beta.lt", pkg("beta", "export fn tool() -> Int {\n  1\n}")),
    ];
    assert_ok(&files, "alpha.lt");
}

#[test]
fn api_structs_accept_runtime_free_function_pointers() {
    let body = r#"
api struct Handler {
  tag: Int
  run: fn(Int, Int) -> Int
  maybe: Option<fn(Int) -> Int>
  many: fn(Int) -> Int[2]
}

api fn apply(h: Handler, x: Int) -> Int {
  h.run(h.tag, x)
}

api fn make(tag: Int, f: fn(Int, Int) -> Int) -> Handler {
  Handler(tag: tag, run: f, maybe: None, many: zero)
}

api fn zero(x: Int) -> Int[2] {
  [x, x]
}
"#;
    assert_ok(&one("ffi", body), "ffi.lt");
}

#[test]
fn api_function_pointers_allow_option_result_and_fixed_arrays() {
    let body = r#"
api struct Callbacks {
  maybe: Option<fn(Int) -> Int>
  outcome: Result<fn(Int) -> Int, Str>
  many: fn(Int) -> Int[2]
}
"#;
    assert_ok(&one("ffi", body), "ffi.lt");
}

#[test]
fn api_function_pointers_allow_collection_parameters() {
    let body = r#"
api struct Callbacks {
  run: fn(List<Int>) -> Int
}
"#;
    assert_ok(&one("bad", body), "bad.lt");
}

#[test]
fn api_function_pointers_reject_non_api_named_types() {
    let body = r#"
struct Private {
  value: Int
}

api struct Bad {
  run: fn(Private) -> Int
}
"#;
    assert_has(&one("bad", body), "bad.lt", "which is not an `api` type");
}

#[test]
fn ordinary_structs_still_reject_function_fields() {
    let body = "struct Holder {\n  run: fn(Int) -> Int\n}\n";
    assert_has(&one("plain", body), "plain.lt", "cannot hold a function");
}

#[test]
fn contract_function_pointers_need_an_api_function() {
    let body = r#"
api struct Handler {
  run: fn(Int) -> Int
}

fn helper(x: Int) -> Int {
  x
}

api fn make() -> Handler {
  Handler(run: helper)
}
"#;
    assert_has(&one("ffi", body), "ffi.lt", "declare it `api fn`");
}

#[test]
fn contract_function_pointers_cannot_be_compared_or_displayed() {
    let body = r#"
api struct Handler {
  run: fn(Int) -> Int
}

api fn same(a: Handler, b: Handler) -> Bool {
  a == b
}

api fn show(h: Handler) -> Str {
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
            .any(|message| message.contains("cannot be converted to `Str`")),
        "expected a display diagnostic, got {messages:#?}"
    );
}

#[test]
fn api_function_pointers_can_be_enum_payloads_and_called_after_matching() {
    let body = r#"
api enum Action {
  Skip
  Call(fn(Int) -> Int)
}

api fn run(a: Action, x: Int) -> Option<Int> {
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
api struct Node {
  next: fn() -> Node
}
"#;
    assert_ok(&one("ffi", body), "ffi.lt");
}

#[test]
fn api_function_pointers_can_be_wrapped_in_some_and_ok() {
    let body = r#"
api struct Holder {
  maybe: Option<fn(Int) -> Int>
  result: Result<fn(Int) -> Int, Str>
}

api fn one(x: Int) -> Int {
  x
}

api fn make() -> Holder {
  Holder(maybe: Some(one), result: Ok(one))
}
"#;
    assert_ok(&one("ffi", body), "ffi.lt");
}

#[test]
fn handle_cannot_be_constructed() {
    let source = pkg(
        "h",
        "api handle Catalog\n\napi fn make() -> Catalog { Catalog() }",
    );
    assert_has(&[("h.lt", source)], "h.lt", "opaque handle");
}

#[test]
fn handle_cannot_be_compared() {
    let source = pkg(
        "h",
        "api handle Catalog\n\napi fn same(a: Catalog, b: Catalog) -> Bool { a == b }",
    );
    assert_has(&[("h.lt", source)], "h.lt", "cannot be compared");
}

#[test]
fn unused_imports_are_checked_per_package() {
    let source = "package a {\n  import b { helper }\n\n  export fn one() -> Int { 1 }\n}\n\npackage b {\n  export fn helper() -> Int { 2 }\n}\n";
    assert_has(&[("two.lt", source.to_string())], "two.lt", "is never used");
}

#[test]
fn duplicate_test_titles_are_rejected() {
    let body = r#"
test "same title" {
  expect.true(true)
}

test "same title" {
  expect.true(true)
}
"#;
    assert_has(
        &one("dup", body),
        "dup.lt",
        "test title `same title` is used more than once in this package",
    );
}

#[test]
fn canonical_pseudo_package_calls_typecheck() {
    let body = r#"
export struct Point { x: Int }
export fn run(xs: List<Int>, m: Map<Str, Int>, d: Dict<Int>, s: Str, p: Point) -> Str {
  let a: Int[2] = [1, 2]
  let ys = list.map(xs, fn(x) => result.unwrap_or(x + 1, 0))
  let z = list.fold(list.push(ys, array.get(a, 0).unwrap_or(0)), 0, fn(acc, x) => result.unwrap_or(acc + x, 0))
  let v1 = str.len(s)
  let v2 = str.slice(s, 0, 1)
  let v3 = option.unwrap_or(map.get(m, "k"), 0)
  let v4 = option.unwrap_or(dict.get(d, "k"), 0)
  let empty_set: Set<Int> = set.empty()
  let v5 = set.insert(empty_set, 1)
  let ok: Result<Int, Str> = Ok(1)
  let v6 = result.unwrap_or(result.map(ok, fn(x) => x), 0)
  let v7 = display.to_string(p)
  let v8 = ord.cmp(1, 2)
  display.to_string(z)
}
"#;
    assert_ok(&one("canon", body), "canon.lt");
}

#[test]
fn canonical_namespace_rejects_wrong_receiver() {
    let body = "export fn run(x: Int) -> Int { str.len(x) }";
    assert_has(&one("canon", body), "canon.lt", "needs `Str`");
    let body = "export fn run(xs: List<Int>) -> Bool { str.contains(xs, \"a\") }";
    assert_has(&one("canon", body), "canon.lt", "needs `Str`");
}

#[test]
fn reserved_pseudo_package_names_are_rejected() {
    for name in ["str", "list", "array", "display", "bytes"] {
        let source = pkg(name, "export fn one() -> Int { 1 }");
        let path: &'static str = Box::leak(format!("{name}.lt").into_boxed_str());
        assert_has(
            &[(path, source)],
            path,
            "is reserved for the standard library namespace",
        );
    }
}

#[test]
fn json_parse_rejects_nul_at_runtime_contract() {
    // The checker accepts the source; the runtime test in conformance covers
    // the returned `Err`. Here we only ensure the literal escape is rejected.
    let source = one("canon", "export fn f() -> Str { \"\\u{0}\" }");
    assert_has(&source, "canon.lt", "NUL (U+0000) is not allowed");
}

#[test]
fn bytes_stdlib_and_api_typecheck() {
    let body = r#"
export fn run(b: Bytes, s: Str) -> Str {
  let empty = bytes.empty()
  let encoded = bytes.from_str(s)
  let n = result.unwrap_or(bytes.len(encoded) + b.len(), 0)
  let first = option.unwrap_or(bytes.get(b, 0), 0)
  let part = bytes.slice(b, 0, n)
  let joined = bytes.concat(b.concat(encoded), part)
  let same = joined == empty
  let ordered = part < b
  let text = bytes.to_str(joined)
  if same && ordered && first >= 0 {
    display.to_string(text)
  } else {
    "none"
  }
}

api struct Payload {
  data: Bytes
}

api enum Chunk {
  Raw(Bytes)
}

api fn echo_bytes(b: Bytes) -> Bytes {
  bytes.concat(b, bytes.empty())
}

api fn maybe_bytes(b: Bytes) -> Option<Bytes> {
  Some(b)
}
"#;
    assert_ok(&one("bytes_ok", body), "bytes_ok.lt");
}

#[test]
fn bytes_reserved_type_name_and_generic_are_rejected() {
    let body = "export struct Bytes {\n  x: Int\n}\n";
    assert_has(
        &one("reserved_type", body),
        "reserved_type.lt",
        "reserved built-in type name",
    );
    let body = "export enum Bytes {\n  A\n}\n";
    assert_has(
        &one("reserved_enum", body),
        "reserved_enum.lt",
        "reserved built-in type name",
    );
    let body = "export struct Box<Bytes> {\n  value: Bytes\n}\n";
    assert_has(
        &one("reserved_generic", body),
        "reserved_generic.lt",
        "cannot be a type parameter",
    );
}

#[test]
fn bytes_misuse_and_json_are_rejected() {
    let body = "export fn f() -> Str { json.stringify(bytes.empty()) }\n";
    assert_has(
        &one("bytes_json", body),
        "bytes_json.lt",
        "in `json.stringify`",
    );
    let body = "export fn f() -> Bytes { bytes.from_str(1) }\n";
    assert_has(
        &one("bytes_arg", body),
        "bytes_arg.lt",
        "in `bytes.from_str`",
    );
    let body = "export fn f() -> Bytes { bytes.empty().bogus() }\n";
    assert_has(
        &one("bytes_method", body),
        "bytes_method.lt",
        "`Bytes` has no method `bogus`",
    );
    let body = "export fn f() -> Bool { bytes.empty() < 1 }\n";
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
export fn rate() -> Decimal {
  1_000.50
}

export fn total() -> Decimal {
  let d: Decimal = 0.000
  d
}
"#,
    );
    assert_ok(&files, "dec.lt");

    let bad = one(
        "bad_dec_scale",
        "export fn f() -> Decimal { 1.00000000000000000000000000001 }",
    );
    assert_has(&bad, "bad_dec_scale.lt", "more than 28 fractional digits");
}

#[test]
fn decimal_namespace_and_operators_typecheck() {
    let files = one(
        "decops",
        r#"
export fn add(a: Decimal, b: Decimal) -> Result<Decimal, NumError> {
  decimal.add(a, b)
}

export fn mixed(a: Int, b: Decimal) -> Result<Decimal, NumError> {
  a + b
}

export fn nested(a: Decimal, b: Decimal, c: Decimal) -> Result<Decimal, NumError> {
  a / (b / c)
}

export fn compare(a: Int, b: Decimal) -> Bool {
  a < b
}

export fn rounded(a: Decimal) -> Result<Decimal, NumError> {
  decimal.round(a, 2, Rounding.HalfEven)
}

export fn parse(s: Str) -> Option<Decimal> {
  str.parse_decimal(s)
}

export fn widen(n: Int) -> Decimal {
  let d: Decimal = n
  d
}
"#,
    );
    assert_ok(&files, "decops.lt");

    let wrong_error = one(
        "dec_bad_result",
        r#"
export fn f(a: Decimal, b: Decimal) -> Bool {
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
        "export fn f(a: Decimal) -> Result<Decimal, NumError> { decimal.round(a, 2, 3) }",
    );
    assert_has(&wrong_round, "dec_bad_round.lt", "expected `Rounding`");
}

#[test]
fn int_eq_ord_namespaces_typecheck() {
    let files = one(
        "numops",
        r#"
export fn add(a: Int, b: Int) -> Result<Int, NumError> {
  int.add(a, b)
}

export fn negate(a: Int) -> Result<Int, NumError> {
  int.neg(a)
}

export fn same(a: Int, b: Decimal) -> Bool {
  eq.eq(a, b)
}

export fn ordered(a: Int, b: Decimal) -> Bool {
  ord.lt(a, b) && ord.ge(a, b)
}

export fn differ(a: Int, b: Int) -> Bool {
  eq.ne(a, b)
}
"#,
    );
    assert_ok(&files, "numops.lt");

    let bad_int = one(
        "bad_int_arg",
        "export fn f() -> Result<Int, NumError> { int.add(1.5, 2) }",
    );
    assert_has(&bad_int, "bad_int_arg.lt", "needs `Int`");

    let bad_ord = one(
        "bad_ord_arg",
        "export fn f() -> Bool { ord.lt(true, false) }",
    );
    assert_has(&bad_ord, "bad_ord_arg.lt", "ord.lt");
}

#[test]
fn mixed_int_decimal_collection_literals_typecheck() {
    let files = one(
        "mixed_collections",
        r#"
export fn decimal_list() -> List<Decimal> {
  let xs = [1, 2.5]
  xs
}

export fn decimal_list_reversed() -> List<Decimal> {
  let xs = [2.5, 1]
  xs
}

export fn decimal_dict() -> Dict<Decimal> {
  let d = ["a": 1, "b": 2.5]
  d
}

export fn decimal_dict_reversed() -> Dict<Decimal> {
  let d = ["a": 2.5, "b": 1]
  d
}

export fn typed_list() -> List<Decimal> {
  let xs: List<Decimal> = [1, 2.5]
  xs
}

export fn typed_dict() -> Dict<Decimal> {
  let d: Dict<Decimal> = ["a": 1, "b": 2.5]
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
export fn f() -> Int {
  let xs = [1, "a"]
  0
}
"#,
    );
    assert_has(&bad_list, "bad_mixed_list.lt", "in this list element");

    let bad_dict = one(
        "bad_mixed_dict",
        r#"
export fn f() -> Int {
  let d = ["a": 1, "b": "x"]
  0
}
"#,
    );
    assert_has(&bad_dict, "bad_mixed_dict.lt", "in this dict value");
}

#[test]
fn result_operands_are_rejected_in_comparisons() {
    let cases = [
        ("cmp_eq", "export fn f() -> Bool { (1 + 2) == (2 + 1) }"),
        (
            "cmp_ne",
            "export fn f(a: Int, b: Int) -> Bool { (a + b) != 0 }",
        ),
        (
            "cmp_lt",
            "export fn f(a: Int, b: Int) -> Bool { (a + b) < b }",
        ),
        (
            "eq_eq",
            "export fn f(r: Result<Int, NumError>, p: Int) -> Bool { eq.eq(r, p) }",
        ),
        (
            "eq_ne",
            "export fn f(r: Result<Int, NumError>, s: Result<Int, NumError>) -> Bool { eq.ne(r, s) }",
        ),
        (
            "ord_cmp",
            "export fn f(r: Result<Int, NumError>) -> Ordering { ord.cmp(r, 1) }",
        ),
        (
            "ord_cmp_mix",
            "export fn f(r: Result<Int, NumError>) -> Ordering { ord.cmp(1.5, r) }",
        ),
        (
            "ord_lt",
            "export fn f(r: Result<Int, NumError>, s: Result<Int, NumError>) -> Bool { ord.lt(r, s) }",
        ),
        (
            "ord_ge_mix",
            "export fn f(r: Result<Int, NumError>) -> Bool { ord.ge(r, 1.5) }",
        ),
    ];
    for (name, body) in cases {
        let files = one(name, body);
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
export fn double(n: Int) -> Result<Int, NumError> {
  n * 2
}

test "numeric results" {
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
export fn f(o: Option<Option<Int>>) -> Int {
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
export fn f(o: Option<Option<Int>>) -> Int {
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
export fn f(o: Option<Option<Int>>) -> Int {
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
export fn f(o: Option<Option<Int>>) -> Int {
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
struct Box { inner: Option<Int> }
export fn f(b: Box) -> Int {
  match b {
    Box { inner: Some(n) } => n
  }
}
"#,
    );
    assert_has(&struct_partial, "nested_struct.lt", "not exhaustive");
}

#[test]
fn decimal_if_branch_widening_and_min_literal() {
    let files = one(
        "dec_if_widen",
        r#"
export fn choose_a(c: Bool) -> Decimal {
  if c { 1 } else { 2.5 }
}

export fn choose_b(c: Bool) -> Decimal {
  if c { 2.5 } else { 1 }
}

export fn choose_c(c: Bool) -> Decimal {
  if c { 1 } else { 2 }
}

export fn min_dec() -> Decimal {
  -17014118346046923173168730371588410572.8
}

export fn nested(c: Bool, d: Bool) -> Decimal {
  if c { 1 } else if d { 2.5 } else { 3 }
}
"#,
    );
    assert_ok(&files, "dec_if_widen.lt");

    let bad_positive = one(
        "dec_pos_min",
        "export fn f() -> Decimal { 17014118346046923173168730371588410572.8 }",
    );
    assert_has(
        &bad_positive,
        "dec_pos_min.lt",
        "does not fit in a signed 128-bit coefficient",
    );
}
