use lt_syntax::ast::*;
use lt_syntax::{format_file, parse};

fn parse_ok(src: &str) -> File {
    let out = parse(src);
    assert!(
        out.diagnostics.is_empty(),
        "expected no diagnostics, got:\n{:#?}",
        out.diagnostics
    );
    out.file
}

fn first_package(file: &File) -> &PackageDecl {
    file.packages.first().expect("expected a package")
}

fn first_struct(file: &File) -> &StructDecl {
    first_package(file)
        .items
        .iter()
        .find_map(|item| match item {
            PackageItem::Struct(decl) => Some(decl),
            _ => None,
        })
        .expect("expected a struct")
}

fn package_fn<'a>(package: &'a PackageDecl, name: &str) -> &'a FnDecl {
    package
        .items
        .iter()
        .find_map(|item| match item {
            PackageItem::Fn(decl) if decl.name == name => Some(decl),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no function {name}"))
}

fn body_stmts(package: &PackageDecl, name: &str) -> Vec<Stmt> {
    package_fn(package, name)
        .body
        .as_ref()
        .expect("expected a procedure body")
        .stmts
        .clone()
}

const USERS: &str = r#"
models :: package {
common { Address } :: use "./common"

Role :: enum {
  Admin
  Member(I64)
  Guest
}

User :: struct {
  name: Utf8
  age: I64
  role: Role
  address: Address?
}

greet :: (u: User) -> Utf8 {
  `Hi ${u.name}, you are ${u.age}`
}

label :: (u: User) -> Utf8 {
  match u.role {
    Role.Admin => "admin"
    Role.Member(n) => `member-${n}`
    Role.Guest => "guest"
  }
}

city :: (u: User) -> Utf8 {
  match u.address {
    Some(a) => a.city
    None => "-"
  }
}

anonymous :: () -> User {
  User(name: "?", age: 0, role: Role.Guest, address: None)
}

  expose { Role, User, anonymous, city, greet, label }
}
"#;

#[test]
fn empty_file() {
    let file = parse_ok("");
    assert!(file.imports.is_empty());
    assert!(file.packages.is_empty());
}

#[test]
fn imports() {
    let file = parse_ok("a :: package {\n  user :: use\n  post { Post as P } :: use \"blog\"\n}\n");
    let imports = &file.packages[0].imports;
    assert_eq!(imports.len(), 2);
    assert_eq!(imports[0].package, "user");
    assert!(imports[0].path.is_empty());
    assert!(imports[0].from.is_none());
    assert!(imports[0].items.is_empty());
    assert_eq!(imports[0].binding(), "user");
    assert_eq!(imports[1].items.len(), 1);
    assert_eq!(imports[1].items[0].name, "Post");
    assert_eq!(imports[1].items[0].binding(), "P");
    assert!(!imports[1].items[0].is_export);
    assert_eq!(imports[1].from.as_deref(), Some("blog"));
}

#[test]
fn package_with_struct_and_functions() {
    let file = parse_ok(
        r#"
models :: package {

User :: struct {
  name: Utf8
  age: I64
}

greet :: (u: User) -> Utf8 { "hi" }

unknown :: () -> Utf8 { "?" }

  expose { User, greet }
}
"#,
    );
    let package = first_package(&file);
    assert_eq!(package.name, "models");

    let user = first_struct(&file);
    assert!(user.is_export);
    assert_eq!(user.name, "User");
    assert_eq!(user.fields.len(), 2);
    assert_eq!(user.fields[0].name, "name");
    assert_eq!(user.fields[0].ty.name(), "Utf8");

    let greet = package_fn(package, "greet");
    assert!(greet.is_export);
    assert_eq!(greet.params.len(), 1);
    assert_eq!(greet.params[0].name, "u");
    assert_eq!(greet.ret.as_ref().map(Type::name), Some("Utf8".to_string()));

    let unknown = package_fn(package, "unknown");
    assert!(!unknown.is_export);
    assert!(unknown.params.is_empty());
}

#[test]
fn optional_type_sugar() {
    let file = parse_ok("a :: package {\n  A :: struct { maybe: I64? }\n}");
    let decl = first_struct(&file);
    assert!(decl.fields[0].ty.optional);
    assert_eq!(decl.fields[0].ty.name(), "I64");
}

#[test]
fn generic_struct_and_type_arguments() {
    let file = parse_ok(
        r#"
box :: package {

Box<T> :: struct {
  value: T
  all: List<T>
}

get :: (b: Box<T>) -> T { b.value }

  expose { Box, get }
}
"#,
    );
    let decl = first_struct(&file);
    assert_eq!(decl.generics, vec!["T".to_string()]);
    assert_eq!(decl.fields[1].ty.path, vec!["List".to_string()]);
    assert_eq!(decl.fields[1].ty.args.len(), 1);
}

#[test]
fn enum_with_payloads() {
    let file = parse_ok(
        r#"
shapes :: package {

Shape :: enum {
  Circle(I64)
  Rect(I64, I64)
  Point
}

  expose { Shape }
}
"#,
    );
    let PackageItem::Enum(decl) = &first_package(&file).items[0] else {
        panic!("expected enum");
    };
    assert_eq!(decl.variants.len(), 3);
    assert_eq!(decl.variants[0].name, "Circle");
    assert_eq!(decl.variants[0].payload.len(), 1);
    assert_eq!(decl.variants[1].payload.len(), 2);
    assert!(decl.variants[2].payload.is_empty());
}

#[test]
fn test_declaration() {
    let file = parse_ok(
        r#"
user_test :: package {

greet_format :: test {
  expect.eq(1, 1)
}

helper :: () -> I64 { 1 }
}
"#,
    );
    let package = first_package(&file);
    let PackageItem::Test(decl) = &package.items[0] else {
        panic!("expected a test declaration");
    };
    assert_eq!(decl.name, "greet_format");
    assert!(!decl.body.stmts.is_empty());

    let helper = package_fn(package, "helper");
    assert!(helper.params.is_empty());
}

#[test]
fn let_bindings_with_and_without_types() {
    let file = parse_ok(
        r#"
a :: package {
  f :: () {
    a :: 1
    b: I64 :: 2
    c := 3
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    match &stmts[0] {
        Stmt::Let {
            mutable, name, ty, ..
        } => {
            assert!(!mutable);
            assert_eq!(name, "a");
            assert!(ty.is_none());
        }
        other => panic!("unexpected {other:?}"),
    }
    match &stmts[1] {
        Stmt::Let { ty, .. } => assert_eq!(ty.as_ref().map(Type::name), Some("I64".into())),
        other => panic!("unexpected {other:?}"),
    }
    match &stmts[2] {
        Stmt::Let { mutable, .. } => assert!(mutable),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn assignment_is_its_own_statement() {
    let file = parse_ok(
        r#"
a :: package {
  f :: () {
    x := 1
    x = 2
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    assert!(matches!(&stmts[1], Stmt::Assign { name, .. } if name == "x"));
}

#[test]
fn if_else_chain_and_loops() {
    let file = parse_ok(
        r#"
a :: package {
  f :: (xs: List<I64>) -> I64 {
    total := 0
    for x in xs {
      if x > 0 {
        total = total + x
      } else if x == 0 {
        total = total
      } else {
        total = total - 1
      }
    }
    while total > 100 {
      total = total - 1
    }
    total
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    assert!(matches!(&stmts[1], Stmt::For { var, .. } if var == "x"));
    assert!(matches!(&stmts[2], Stmt::While { .. }));
}

#[test]
fn decimal_literals_parse_with_raw_text() {
    let file = parse_ok(
        r#"
a :: package {
  f :: () -> Decimal {
    1_000.50 + 0.25
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::Binary { op, lhs, rhs, .. }) = &stmts[0] else {
        panic!("expected binary expr, got {:?}", stmts[0]);
    };
    assert_eq!(*op, BinOp::Add);
    assert!(matches!(lhs.as_ref(), Expr::Decimal { raw, .. } if raw == "1_000.50"));
    assert!(matches!(rhs.as_ref(), Expr::Decimal { raw, .. } if raw == "0.25"));
}

#[test]
fn precedence_and_associativity() {
    let file = parse_ok(
        r#"
a :: package {
  f :: () -> I64 {
    1 + 2 * 3 - 4
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::Binary { op, lhs, rhs, .. }) = &stmts[0] else {
        panic!("expected binary expr, got {:?}", stmts[0]);
    };
    assert_eq!(*op, BinOp::Sub);
    assert!(matches!(rhs.as_ref(), Expr::Int { raw, .. } if raw == "4"));
    let Expr::Binary { op: inner, .. } = lhs.as_ref() else {
        panic!("expected nested binary");
    };
    assert_eq!(*inner, BinOp::Add);
}

#[test]
fn newline_ends_a_statement() {
    let file = parse_ok(
        r#"
a :: package {
  f :: () {
    x = a
    -b
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    assert_eq!(stmts.len(), 2, "{stmts:#?}");
    assert!(matches!(&stmts[0], Stmt::Assign { .. }));
    assert!(matches!(
        &stmts[1],
        Stmt::Expr(Expr::Unary { op: UnOp::Neg, .. })
    ));
}

#[test]
fn multiline_expressions_continue_inside_parens() {
    let file = parse_ok(
        r#"
a :: package {
  f :: () -> I64 {
    g(
      1 +
      2
    )
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::Call { args, .. }) = &stmts[0] else {
        panic!("expected call, got {stmts:?}");
    };
    let Args::Positional(items) = args else {
        panic!("expected positional args");
    };
    assert!(matches!(&items[0], Expr::Binary { op: BinOp::Add, .. }));
}

#[test]
fn named_and_positional_arguments() {
    let file = parse_ok(
        r#"
a :: package {
  f :: () {
    User(name: "a", age: 1)
    max(1, 2)
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::Call {
        args: Args::Named(items),
        ..
    }) = &stmts[0]
    else {
        panic!("expected named args, got {:?}", stmts[0]);
    };
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].name, "name");
    let Stmt::Expr(Expr::Call {
        args: Args::Positional(items),
        ..
    }) = &stmts[1]
    else {
        panic!("expected positional args");
    };
    assert_eq!(items.len(), 2);
}

#[test]
fn template_literal_parts() {
    let file = parse_ok(
        r#"
a :: package {
  f :: () -> Utf8 {
    `a ${x} b`
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::Template { parts, exprs, .. }) = &stmts[0] else {
        panic!("expected template");
    };
    assert_eq!(parts, &vec!["a ".to_string(), " b".to_string()]);
    assert_eq!(exprs.len(), 1);
    assert!(matches!(&exprs[0], Expr::Ident { name, .. } if name == "x"));
}

#[test]
fn tagged_template() {
    let file = parse_ok(
        r#"
a :: package {
  f :: () -> Query {
    Sql.query`id=${id}`
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::TaggedTemplate {
        tag, parts, exprs, ..
    }) = &stmts[0]
    else {
        panic!("expected tagged template");
    };
    assert!(matches!(tag.as_ref(), Expr::Field { name, .. } if name == "query"));
    assert_eq!(parts, &vec!["id=".to_string(), String::new()]);
    assert_eq!(exprs.len(), 1);
}

#[test]
fn jsx_element() {
    let file = parse_ok(
        r#"
v :: package {
  f :: () -> Element {
    <Element tag="div" class_name="user">
      <Element tag="span">{name}</Element>
    </Element>
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::Jsx(root)) = &stmts[0] else {
        panic!("expected jsx");
    };
    assert_eq!(root.path, vec!["Element".to_string()]);
    assert_eq!(root.attrs.len(), 2);
    assert!(matches!(&root.attrs[0].value, JsxAttrValue::Str(s) if s == "div"));
    assert_eq!(root.children.len(), 1);
    let JsxChild::Element(child) = &root.children[0] else {
        panic!("expected nested element");
    };
    assert_eq!(child.path, vec!["Element".to_string()]);
    assert!(matches!(&child.children[0], JsxChild::Expr(_)));
}

#[test]
fn match_arms_and_patterns() {
    let file = parse_ok(
        r#"
a :: package {
  f :: () -> I64 {
    match r {
      Role.Member(n) => n
      Role.Admin => 1
      None => 0
      _ => -1
    }
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::Match { arms, .. }) = &stmts[0] else {
        panic!("expected match");
    };
    assert_eq!(arms.len(), 4);
    assert!(
        matches!(&arms[0].pattern, Pattern::Variant { path, args, .. }
        if path == &vec!["Role".to_string(), "Member".to_string()] && args.len() == 1)
    );
    assert!(matches!(&arms[2].pattern, Pattern::NoneLit { .. }));
    assert!(matches!(&arms[3].pattern, Pattern::Wildcard { .. }));
}

#[test]
fn lambdas() {
    let file = parse_ok(
        r#"
a :: package {
  f :: (xs: List<I64>) {
    xs.map((x) => x + 1)
    xs.filter((x) => { x })
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::Call {
        args: Args::Positional(items),
        ..
    }) = &stmts[0]
    else {
        panic!("expected call");
    };
    let Expr::Lambda { body, .. } = &items[0] else {
        panic!("expected lambda");
    };
    assert!(matches!(body, LambdaBody::Expr(_)));

    let Stmt::Expr(Expr::Call {
        args: Args::Positional(items),
        ..
    }) = &stmts[1]
    else {
        panic!("expected call");
    };
    let Expr::Lambda { body, .. } = &items[0] else {
        panic!("expected lambda");
    };
    assert!(matches!(body, LambdaBody::Block(_)));
}

#[test]
fn try_operator_and_field_chains() {
    let file = parse_ok(
        r#"
a :: package {
  f :: () -> Result<I64, Utf8> {
    validate(u)?
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::Try { value, .. }) = &stmts[0] else {
        panic!("expected try expr");
    };
    assert!(matches!(value.as_ref(), Expr::Call { .. }));
}

#[test]
fn full_program_parses_cleanly() {
    let file = parse_ok(USERS);
    assert!(file.imports.is_empty());
    assert_eq!(file.packages.len(), 1);
    let package = first_package(&file);
    assert_eq!(package.name, "models");
    assert_eq!(package.imports.len(), 1);
    assert_eq!(package.imports[0].package, "common");
    assert_eq!(first_struct(&file).fields.len(), 4);
    let functions = package
        .items
        .iter()
        .filter(|item| matches!(item, PackageItem::Fn(_)))
        .count();
    assert_eq!(functions, 4);
}

#[test]
fn validation_example_parses_cleanly() {
    let src = r#"
validation :: package {
models { User } :: use "./models/user"

check :: (u: User) -> Result<User, Utf8> {
  if u.age < 0 {
    return Err("age must be >= 0")
  }
  if u.name.len() == 0 {
    return Err("name required")
  }
  Ok(u)
}

check_all :: (users: List<User>) -> Result<List<User>, Utf8> {
  users.map((u) => check(u))
}

  expose { check, check_all }
}
"#;
    let file = parse_ok(src);
    let package = first_package(&file);
    let check = package_fn(package, "check");
    assert_eq!(check.params.len(), 1);
    assert!(check.is_export);
}

#[test]
fn error_missing_field_colon() {
    let out = parse("a :: package {\n  A :: struct { name Utf8 }\n}");
    assert!(!out.diagnostics.is_empty());
    assert!(
        out.diagnostics[0].message.contains("expected"),
        "{:?}",
        out.diagnostics[0]
    );
}

#[test]
fn error_unclosed_class_body() {
    let out = parse("a :: package {\n  A :: struct {\n    name: Utf8\n");
    assert!(!out.diagnostics.is_empty());
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.message.contains("expected `}`")),
        "{:#?}",
        out.diagnostics
    );
}

#[test]
fn error_old_from_dependency_form_is_rejected() {
    let out = parse("a :: package {\n  User :: use from \"wallet\"\n}\n");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.message.contains("`from` was removed")),
        "{:#?}",
        out.diagnostics
    );
}

#[test]
fn imports_default_source_to_binding_and_keep_blank_subgroups() {
    let file = parse_ok("a :: package {\n  z :: use\n\n  b { B } :: use\n}\n");
    let imports = &file.packages[0].imports;
    assert_eq!(imports.len(), 2);
    assert_eq!(imports[0].package, "z");
    assert!(imports[0].group.is_none());
    assert!(!imports[0].blank_before);
    assert_eq!(imports[1].package, "b");
    assert!(imports[1].group.is_none());
    assert!(imports[1].blank_before);
    assert_eq!(imports[1].items[0].name, "B");
    assert_eq!(imports[1].items[0].binding(), "B");
}

#[test]
fn imports_parse_source_first_aliases_items_and_dependency() {
    let file = parse_ok(
        r#"a :: package {
  user :: use
  user { User, format as fmt } :: use
  money as cash { Price as P } :: use "wallet"
  money { Price as PublicPrice, format } :: use "wallet"

  expose { PublicPrice }
}"#,
    );
    let imports = &file.packages[0].imports;
    assert_eq!(imports.len(), 4);
    assert_eq!(imports[0].package, "user");
    assert_eq!(imports[0].binding(), "user");
    assert!(imports[0].alias.is_none());
    assert!(imports[0].items.is_empty());

    assert_eq!(imports[1].package, "user");
    assert_eq!(imports[1].binding(), "user");
    assert_eq!(imports[1].items[0].name, "User");
    assert!(imports[1].items[0].alias.is_none());
    assert_eq!(imports[1].items[1].name, "format");
    assert_eq!(imports[1].items[1].binding(), "fmt");

    assert_eq!(imports[2].package, "money");
    assert_eq!(imports[2].alias.as_deref(), Some("cash"));
    assert_eq!(imports[2].binding(), "cash");
    assert_eq!(imports[2].items[0].name, "Price");
    assert_eq!(imports[2].items[0].binding(), "P");
    assert_eq!(imports[2].from.as_deref(), Some("wallet"));
    assert!(!imports[2].items[0].is_export);

    assert_eq!(imports[3].package, "money");
    assert_eq!(imports[3].binding(), "money");
    assert!(imports[3].alias.is_none());
    assert_eq!(imports[3].items.len(), 2);
    assert_eq!(imports[3].items[0].name, "Price");
    assert_eq!(imports[3].items[0].binding(), "PublicPrice");
    assert!(imports[3].items[0].is_export);
    assert_eq!(imports[3].items[1].name, "format");
    assert!(imports[3].items[1].alias.is_none());
    assert!(!imports[3].items[1].is_export);
    assert_eq!(imports[3].from.as_deref(), Some("wallet"));
}

#[test]
fn error_top_level_import_is_rejected() {
    let out = parse("import user\n\napp :: package {}\n");
    assert!(
        out.diagnostics.iter().any(|d| d
            .message
            .contains("imports must be declared inside a package")),
        "{:#?}",
        out.diagnostics
    );
}

#[test]
fn error_import_groups_are_rejected() {
    let out = parse("app :: package {\n  import (\n    a\n  )\n}\n");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.message.contains("`import` was replaced by `use`")),
        "{:#?}",
        out.diagnostics
    );
}

#[test]
fn error_import_after_item_is_rejected() {
    let out = parse("a :: package {\n  A :: struct { x: I64 }\n  b :: use\n}\n");
    assert!(
        out.diagnostics.iter().any(|d| d
            .message
            .contains("use declarations must appear before the first non-use item")),
        "{:#?}",
        out.diagnostics
    );
}

#[test]
fn error_import_mutable_operator_is_rejected() {
    let out = parse("a :: package {\n  b := import\n}\n");
    assert!(
        out.diagnostics.iter().any(|d| d
            .message
            .contains("`:=` is not allowed on use declarations")),
        "{:#?}",
        out.diagnostics
    );
}

#[test]
fn error_dot_import() {
    let out = parse("a :: package {\n  .\n}\n");
    assert!(!out.diagnostics.is_empty());
}

#[test]
fn error_blank_import() {
    let out = parse("a :: package {\n  _ :: use\n}\n");
    assert!(!out.diagnostics.is_empty());
}

#[test]
fn error_empty_import_list() {
    let out = parse("a :: package {\n  a { } :: use\n}\n");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.message.contains("empty import list")),
        "{:#?}",
        out.diagnostics
    );
}

#[test]
fn error_empty_import_group() {
    let out = parse("a :: package {\n  import ()\n}\n");
    assert!(!out.diagnostics.is_empty());
}

#[test]
fn soft_keywords_can_name_declarations_and_members() {
    let file = parse_ok(
        r#"keys :: package {
  from :: use

  Range :: struct {
    from: I64
  }

  from :: (r: Range) -> I64 {
    r.from
  }

  build :: () -> Range {
    from :: 1
    Range(from: from)
  }

  expose { Range, build, from }
}"#,
    );
    let package = first_package(&file);
    assert_eq!(package.imports.len(), 1);
    assert_eq!(package.imports[0].package, "from");
    assert_eq!(package.name, "keys");
    assert_eq!(first_struct(&file).fields[0].name, "from");
    assert!(package_fn(package, "from").is_export);
}

#[test]
fn any_keyword_can_name_a_member() {
    // The position after `.` already proves this is a name, so even words that
    // can begin a statement are accepted there.
    let file = parse_ok(
        "a :: package {\n  f :: (b: Box) -> I64 {\n    b.match + b.class + b.fn + b.none\n  }\n\n  expose { f }\n}\n",
    );
    let package = first_package(&file);
    assert!(package_fn(package, "f").is_export);
}

#[test]
fn reserved_keyword_as_a_name_suggests_an_underscore() {
    let out =
        parse("a :: package {\n  match :: (x: I64) -> I64 {\n    x\n  }\n\n  expose { match }\n}");
    assert!(
        out.diagnostics.iter().any(|d| d
            .message
            .contains("`match` is a keyword; rename it to `match_`")),
        "{:#?}",
        out.diagnostics
    );
}

#[test]
fn dict_literals_keep_their_entries() {
    let file = parse_ok(
        "a :: package {\n  f :: () -> Dict<I64> {\n    [\"b\": 2, \"a\": 1]\n  }\n\n  expose { f }\n}\n",
    );
    let package = first_package(&file);
    let function = package_fn(package, "f");
    let body = function.body.as_ref().expect("expected a body");
    let Stmt::Expr(Expr::Dict { entries, .. }) = &body.stmts[0] else {
        panic!("expected a dict literal");
    };
    assert_eq!(entries.len(), 2);
    assert!(matches!(entries[0].0, Expr::Str { .. }));
    assert!(matches!(entries[1].0, Expr::Str { .. }));
}

#[test]
fn empty_dict_is_a_colon_in_brackets() {
    let file =
        parse_ok("a :: package {\n  f :: () -> Dict<I64> {\n    [:]\n  }\n\n  expose { f }\n}\n");
    let function = package_fn(first_package(&file), "f");
    let body = function.body.as_ref().expect("expected a body");
    let Stmt::Expr(Expr::Dict { entries, .. }) = &body.stmts[0] else {
        panic!("expected an empty dict literal");
    };
    assert!(entries.is_empty());
}

#[test]
fn dict_keys_must_be_string_literals() {
    let out = parse(
        "a :: package {\n  f :: () -> Dict<I64> {\n    [name: 1]\n  }\n\n  expose { f }\n}\n",
    );
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.message.contains("dict keys must be string literals")),
        "{:#?}",
        out.diagnostics
    );
}

#[test]
fn error_does_not_panic_on_garbage() {
    let out = parse("@@@@ class { fn } } }");
    assert!(!out.diagnostics.is_empty());
}

#[test]
fn diagnostic_renders_with_location() {
    let src = "a :: package {\n  A :: struct { name Utf8 }\n}";
    let out = parse(src);
    let rendered = out.diagnostics[0].render("main.lt", src);
    assert!(rendered.contains("main.lt:2:"), "{rendered}");
}

#[test]
fn method_chains_continue_across_lines() {
    let file = parse_ok(
        r#"
a :: package {
  f :: (xs: List<I64>) -> I64 {
    xs
      .filter((x) => x > 0)
      .map((x) => x * 2)
      .len()
  }
}
"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    assert_eq!(stmts.len(), 1, "a chain across newlines is one statement");
    assert!(matches!(&stmts[0], Stmt::Expr(Expr::Call { .. })));
}

#[test]
fn embed_marker_is_distinct_from_a_field_named_embed() {
    let file = parse_ok(
        "a :: package {\n  Row :: struct {\n    embed table_info: TableInfo\n    embed: Utf8\n  }\n}\n",
    );
    let decl = first_struct(&file);
    assert_eq!(decl.fields.len(), 2);
    assert_eq!(decl.fields[0].name, "table_info");
    assert!(decl.fields[0].is_embed);
    assert_eq!(decl.fields[1].name, "embed");
    assert!(!decl.fields[1].is_embed);
}

#[test]
fn per_item_export_parses_on_each_import_item() {
    let out = parse(
        "app :: package {\n  money { Price as P, format } :: use \"wallet\"\n  export_value :: use\n\n  expose { P }\n}\n",
    );
    assert!(out.diagnostics.is_empty(), "{:#?}", out.diagnostics);
    let imports = &out.file.packages[0].imports;
    assert_eq!(imports.len(), 2);
    let import = &imports[0];
    assert_eq!(import.package, "money");
    assert!(import.path.is_empty());
    assert_eq!(import.from.as_deref(), Some("wallet"));
    assert_eq!(import.items[0].name, "Price");
    assert_eq!(import.items[0].alias.as_deref(), Some("P"));
    assert!(import.items[0].is_export);
    assert_eq!(import.items[1].name, "format");
    assert!(!import.items[1].is_export);
}

#[test]
fn prefix_export_on_import_is_rejected() {
    let out = parse("app :: package {\n  export money { Price } :: use\n}\n");
    assert!(
        out.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("`export` was removed")),
        "{:#?}",
        out.diagnostics
    );
}

#[test]
fn export_import_cannot_be_grouped() {
    let out =
        parse("app :: package {\n  export import (\n    money { Price } \"./money\"\n  )\n}\n");
    assert!(!out.diagnostics.is_empty());
}

#[test]
fn parses_fixed_array_types() {
    use lt_syntax::ast::PackageItem;
    let out = parse("a :: package {\n  S :: struct {\n    xs: I64[3]\n    grid: I64[2][4]\n    maybe: Utf8[2]?\n  }\n}\n");
    assert!(out.diagnostics.is_empty(), "{:#?}", out.diagnostics);
    let PackageItem::Struct(decl) = &out.file.packages[0].items[0] else {
        panic!("expected a struct");
    };
    assert_eq!(decl.fields[0].ty.array_dims, vec![3]);
    assert_eq!(decl.fields[1].ty.array_dims, vec![2, 4]);
    assert_eq!(decl.fields[2].ty.array_dims, vec![2]);
    assert!(decl.fields[2].ty.optional);
}

#[test]
fn zero_length_arrays_are_rejected() {
    let out = parse("a :: package {\n  S :: struct {\n    xs: I64[0]\n  }\n}\n");
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.message.contains("at least 1")));
}

#[test]
fn a_paren_on_the_next_line_starts_a_statement() {
    let file = parse_ok(
        "a :: package {\n  twice :: (n: I64) -> I64 { n * 2 }\n  f :: () -> I64 {\n    g :: twice\n    g\n    (3)\n  }\n}\n",
    );
    let stmts = body_stmts(first_package(&file), "f");
    assert_eq!(stmts.len(), 3, "{stmts:#?}");
    assert!(matches!(&stmts[1], Stmt::Expr(Expr::Ident { name, .. }) if name == "g"));
    assert!(matches!(&stmts[2], Stmt::Expr(Expr::Int { raw, .. }) if raw == "3"));
}

#[test]
fn indexing_continues_inside_brackets() {
    let file = parse_ok(
        "a :: package {\n  f :: (xs: List<I64>) -> Option<I64> {\n    id(\n      xs\n      [0]\n    )\n  }\n}\n",
    );
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::Call {
        args: Args::Positional(items),
        ..
    }) = &stmts[0]
    else {
        panic!("expected a call, got {stmts:#?}");
    };
    assert!(matches!(&items[0], Expr::Index { .. }), "{items:#?}");

    let file = parse_ok(
        "a :: package {\n  f :: (xs: List<I64>) -> List<I64> {\n    [\n      xs\n      [0].unwrap_or(0)\n    ]\n  }\n}\n",
    );
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::List { items, .. }) = &stmts[0] else {
        panic!("expected a list, got {stmts:#?}");
    };
    assert!(matches!(&items[0], Expr::Call { .. }), "{items:#?}");
}

#[test]
fn a_soft_keyword_package_can_qualify_a_type_and_jsx_tag() {
    let file = parse_ok(
        "a :: package {\n  from :: use\n\n  f :: (x: from.T) -> from.T {\n    <from.Widget value={x} />\n  }\n}\n",
    );
    let package = first_package(&file);
    let decl = package_fn(package, "f");
    let qualified = vec!["from".to_string(), "T".to_string()];
    assert_eq!(decl.params[0].ty.path, qualified);
    assert_eq!(decl.ret.as_ref().expect("return type").path, qualified);
    let stmts = body_stmts(package, "f");
    let Stmt::Expr(Expr::Jsx(element)) = &stmts[0] else {
        panic!("expected jsx, got {stmts:#?}");
    };
    assert_eq!(element.path, vec!["from".to_string(), "Widget".to_string()]);
}

#[test]
fn jsx_closing_tag_mismatch_points_at_the_closing_name() {
    let src = "a :: package {\n  f :: () -> Element {\n    <A></B>\n  }\n}\n";
    let out = parse(src);
    let diagnostic = out
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.message.contains("does not match"))
        .unwrap_or_else(|| panic!("expected a mismatch diagnostic, got {:#?}", out.diagnostics));
    assert_eq!((diagnostic.line, diagnostic.col), (3, 10), "{diagnostic:?}");
    assert_eq!(
        diagnostic.span.start,
        src.find("</B>").expect("closing tag") + 2
    );
}

#[test]
fn array_lengths_accept_digit_separators() {
    let file = parse_ok("a :: package {\n  S :: struct {\n    xs: I64[1_0]\n  }\n}\n");
    assert_eq!(first_struct(&file).fields[0].ty.array_dims, vec![10]);
}

#[test]
fn array_lengths_accept_radix_and_formatter_preserves_spelling() {
    let file = parse_ok("a :: package {\n  S :: struct {\n    xs: I64[0x4][0b10][0o7]\n  }\n}\n");
    assert_eq!(first_struct(&file).fields[0].ty.array_dims, vec![4, 2, 7]);
    let formatted = format_file(&file);
    assert!(formatted.contains("I64[0x4][0b10][0o7]"), "{formatted}");
}

#[test]
fn jsx_braces_continue_expressions_across_lines() {
    let file = parse_ok(
        "a :: package {\n  f :: (a: Bool, b: Bool) -> Element {\n    <B value={a\n      && b}>{a\n      && b}</B>\n  }\n}\n",
    );
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::Jsx(element)) = &stmts[0] else {
        panic!("expected jsx, got {stmts:#?}");
    };
    assert!(matches!(
        &element.attrs[0].value,
        JsxAttrValue::Expr(Expr::Binary { .. })
    ));
    assert!(matches!(
        &element.children[0],
        JsxChild::Expr(Expr::Binary { .. })
    ));
}

#[test]
fn package_declaration_rejects_old_syntax_modifiers_and_mutable_op() {
    for src in [
        "package old {\n}\n",
        "a := package {}\n",
        "export a :: package {}\n",
        "api a :: package {}\n",
    ] {
        let out = parse(src);
        assert!(!out.diagnostics.is_empty(), "expected error for {src:?}");
    }
    let out = parse("a := package {}\n");
    assert!(
        out.diagnostics.iter().any(|d| d
            .message
            .contains("`:=` is not allowed on package declarations")),
        "{:#?}",
        out.diagnostics
    );
    let out = parse("export a :: package {}\n");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.message.contains("`export` was removed")),
        "{:#?}",
        out.diagnostics
    );
}

#[test]
fn package_bindings_starting_with_handle_expression_are_not_handles() {
    let file = parse_ok(
        r#"h :: package {
  H :: handle()
  J :: handle + 1
  Store :: api handle

  expose { Store }
}"#,
    );
    let package = first_package(&file);
    assert!(matches!(&package.items[0], PackageItem::Binding(binding) if binding.name == "H"));
    assert!(matches!(&package.items[1], PackageItem::Binding(binding) if binding.name == "J"));
    let PackageItem::Handle(handle) = &package.items[2] else {
        panic!("expected handle");
    };
    assert_eq!(handle.name, "Store");
    assert!(handle.is_export);
}

#[test]
fn multiple_packages_per_file_are_legal() {
    let file = parse_ok("money :: package {}\nuser :: package {}\n");
    assert_eq!(file.packages.len(), 2);
    assert_eq!(file.packages[0].name, "money");
    assert_eq!(file.packages[1].name, "user");
    assert!(file.imports.is_empty());
}

#[test]
fn package_items_export_api_handle_and_bindings() {
    let file = parse_ok(
        r#"shop :: package {
  Store :: api handle
  Role :: api enum {
    Admin
    Member(I64)
  }
  MAX_AMOUNT :: 1_000_000
  LOOKUP: Map<Utf8, I64> :: map.empty()
  run :: () {}

  expose { MAX_AMOUNT, Role, Store }
}"#,
    );
    let package = first_package(&file);
    assert_eq!(package.items.len(), 5);
    let PackageItem::Handle(handle) = &package.items[0] else {
        panic!("expected handle");
    };
    assert!(handle.is_export);
    assert_eq!(handle.name, "Store");
    let PackageItem::Enum(role) = &package.items[1] else {
        panic!("expected enum");
    };
    assert!(role.is_api && role.is_export);
    assert_eq!(role.name, "Role");
    let PackageItem::Binding(binding) = &package.items[2] else {
        panic!("expected binding");
    };
    assert!(binding.is_export);
    assert_eq!(binding.name, "MAX_AMOUNT");
    assert!(binding.ty.is_none());
    assert!(matches!(binding.value.as_ref(), Some(Expr::Int { raw, .. }) if raw == "1_000_000"));
    let PackageItem::Binding(typed) = &package.items[3] else {
        panic!("expected typed binding");
    };
    assert_eq!(typed.ty.as_ref().map(Type::name), Some("Map".into()));
    assert_eq!(typed.ty.as_ref().map(|t| t.args.len()), Some(2));
    let PackageItem::Fn(run) = &package.items[4] else {
        panic!("expected procedure");
    };
    assert!(run.ret.is_none());
    assert!(run.body.as_ref().expect("body").stmts.is_empty());
}

#[test]
fn handle_declarations_with_and_without_export_require_api() {
    let file = parse_ok(
        r#"h :: package {
  Store :: api handle
  Internal :: api handle

  expose { Store }
}"#,
    );
    let package = first_package(&file);
    let PackageItem::Handle(store) = &package.items[0] else {
        panic!("expected exported handle");
    };
    assert!(store.is_export);
    assert_eq!(store.name, "Store");
    let PackageItem::Handle(internal) = &package.items[1] else {
        panic!("expected private handle");
    };
    assert!(!internal.is_export);
    assert_eq!(internal.name, "Internal");
}

#[test]
fn bindings_named_like_handles_are_ordinary_bindings() {
    let file = parse_ok(
        r#"h :: package {
  handle :: 1
  x :: handle
  y :: handle
  H :: handle()
  J :: handle + 1

  expose { y }
}"#,
    );
    let package = first_package(&file);
    assert!(matches!(&package.items[0], PackageItem::Binding(b) if b.name == "handle"));
    assert!(matches!(&package.items[1], PackageItem::Binding(b) if b.name == "x"));
    let PackageItem::Binding(x) = &package.items[1] else {
        panic!("expected binding");
    };
    assert!(matches!(x.value.as_ref(), Some(Expr::Ident { name, .. }) if name == "handle"));
    let PackageItem::Binding(exported) = &package.items[2] else {
        panic!("expected exported binding");
    };
    assert!(exported.is_export);
    assert!(matches!(exported.value.as_ref(), Some(Expr::Ident { name, .. }) if name == "handle"));
    assert!(matches!(&package.items[3], PackageItem::Binding(b) if b.name == "H"));
    assert!(matches!(&package.items[4], PackageItem::Binding(b) if b.name == "J"));
}

#[test]
fn handle_stays_usable_as_binding_type_field_and_proc_identifier() {
    let file = parse_ok(
        r#"a :: package {
  handle :: 1
}

b :: package {
  handle :: struct {
    handle: I64
  }
}

c :: package {
  handle :: (x: handle) -> handle {
    x
  }
}"#,
    );
    assert_eq!(file.packages.len(), 3);
    assert!(
        matches!(&first_package(&file).items[0], PackageItem::Binding(b) if b.name == "handle")
    );
    let PackageItem::Struct(decl) = &file.packages[1].items[0] else {
        panic!("expected struct named handle");
    };
    assert_eq!(decl.name, "handle");
    assert_eq!(decl.fields[0].name, "handle");
    let PackageItem::Fn(decl) = &file.packages[2].items[0] else {
        panic!("expected proc named handle");
    };
    assert_eq!(decl.name, "handle");
    assert_eq!(decl.params[0].ty.name(), "handle");
    assert_eq!(decl.ret.as_ref().map(|ty| ty.name()), Some("handle".into()));
}

#[test]
fn handle_declaration_rejects_fields_generics_and_boundary_modes() {
    let fields = parse("h :: package {\n  Store :: api handle {\n    a: I64\n  }\n}\n");
    assert!(fields.diagnostics.iter().any(|d| d
        .message
        .contains("a handle has no fields; write `Name :: api handle`")));
    let generics = parse("h :: package {\n  Store<T> :: api handle\n}\n");
    assert!(generics
        .diagnostics
        .iter()
        .any(|d| d.message.contains("handles cannot take generic parameters")));
    let boundary = parse("h :: package {\n  Store :: api(convert) handle\n}\n");
    assert!(boundary.diagnostics.iter().any(|d| d
        .message
        .contains("`api(convert)`/`api(trap)` applies only to procedures")));
}

#[test]
fn named_procedures_generics_and_function_types() {
    let file = parse_ok(
        r#"lib :: package {
  map<T, U> :: (xs: List<T>, f: (T) -> U) -> List<U> {
    map(xs, f)
  }
  format_price :: api (p: Price) -> Utf8 {
    p.currency
  }

  expose { format_price }
}"#,
    );
    let package = first_package(&file);
    let map = package_fn(package, "map");
    assert_eq!(map.generics, vec!["T".to_string(), "U".to_string()]);
    assert_eq!(map.params.len(), 2);
    let f_ty = &map.params[1].ty;
    assert_eq!(f_ty.path, vec!["fn".to_string()]);
    assert_eq!(f_ty.args.len(), 1);
    assert_eq!(f_ty.ret.as_ref().map(|t| t.name()), Some("U".into()));
    let price = package_fn(package, "format_price");
    assert!(price.is_export && price.is_api);
    assert_eq!(price.ret.as_ref().map(Type::name), Some("Utf8".into()));
}

#[test]
fn function_types_may_omit_unit_return() {
    let file = parse_ok(
        r#"lib :: package {
  CALLBACK: (I64) :: (x) => x
}"#,
    );
    let package = first_package(&file);
    let PackageItem::Binding(binding) = &package.items[0] else {
        panic!("expected a binding");
    };
    let ty = binding.ty.as_ref().expect("typed binding");
    assert_eq!(ty.path, vec!["fn".to_string()]);
    assert_eq!(ty.args.len(), 1);
    assert!(ty.ret.is_none(), "omitted return means Unit");
}

#[test]
fn nested_parentheses_keep_procedure_lookahead() {
    let file = parse_ok(
        r#"a :: package {
  add_one :: (x: I64) -> I64 { x + 1 }
  make :: () -> (I64) -> I64 {
    ((x) => add_one(x))
  }
  run :: () -> I64 {
    make()(1)
  }

  expose { add_one, make }
}"#,
    );
    let package = first_package(&file);
    let make = package_fn(package, "make");
    let ret = make.ret.as_ref().expect("return type");
    assert_eq!(ret.path, vec!["fn".to_string()]);
    assert_eq!(ret.args.len(), 1);
    assert_eq!(ret.ret.as_ref().map(|t| t.name()), Some("I64".into()));
    assert_eq!(make.body.as_ref().expect("make body").stmts.len(), 1);
    let run = package_fn(package, "run");
    assert_eq!(run.body.as_ref().expect("run body").stmts.len(), 1);
}

#[test]
fn procedure_literals_and_block_bodies() {
    let file = parse_ok(
        r#"a :: package {
  HANDLER :: (u) => check(u)
  BLOCK :: (u: I64) => { u + 1 }
  TYPED: (I64) -> Utf8 :: (n) => "x"
}"#,
    );
    let package = first_package(&file);
    let PackageItem::Binding(handler) = &package.items[0] else {
        panic!("expected expression binding");
    };
    let Some(Expr::Lambda { params, body, .. }) = &handler.value else {
        panic!("expected lambda, got {:?}", handler.value);
    };
    assert_eq!(params.len(), 1);
    assert!(params[0].ty.is_none());
    assert!(matches!(body, LambdaBody::Expr(_)));

    let PackageItem::Binding(block) = &package.items[1] else {
        panic!("expected expression binding");
    };
    let Some(Expr::Lambda { params, body, .. }) = &block.value else {
        panic!("expected lambda");
    };
    assert!(params[0].ty.is_some());
    assert!(matches!(body, LambdaBody::Block(_)));

    let PackageItem::Binding(typed) = &package.items[2] else {
        panic!("expected typed procedure binding");
    };
    assert_eq!(
        typed.ty.as_ref().map(|t| t.path.clone()),
        Some(vec!["fn".to_string()])
    );
    assert!(matches!(typed.value, Some(Expr::Lambda { .. })));
}

#[test]
fn locals_typed_mutable_assignment_and_destructuring() {
    let file = parse_ok(
        r#"a :: package {
  f :: () {
    x :: 1
    y: I64 :: 2
    m := 3
    n: I64 := 4
    m = m + 1
    Point { x2 as horizontal, y2 } :: p
    Point { x3 as horizontal, y3 } := p
  }
}"#,
    );
    let stmts = body_stmts(first_package(&file), "f");
    assert!(matches!(&stmts[0], Stmt::Let { mutable: false, name, ty: None, .. } if name == "x"));
    assert!(
        matches!(&stmts[1], Stmt::Let { mutable: false, name, ty: Some(_), .. } if name == "y")
    );
    assert!(matches!(&stmts[2], Stmt::Let { mutable: true, name, ty: None, .. } if name == "m"));
    assert!(matches!(&stmts[3], Stmt::Let { mutable: true, name, ty: Some(_), .. } if name == "n"));
    assert!(matches!(&stmts[4], Stmt::Assign { name, .. } if name == "m"));
    let Stmt::LetDestructure {
        mutable: false,
        path,
        fields,
        ..
    } = &stmts[5]
    else {
        panic!("expected immutable destructure, got {:?}", stmts[5]);
    };
    assert_eq!(path, &vec!["Point".to_string()]);
    assert!(matches!(
        &fields[0],
        DestructureField::Binding { field, alias: Some(alias), .. }
            if field == "x2" && alias == "horizontal"
    ));
    assert!(matches!(
        &fields[1],
        DestructureField::Binding { field, alias: None, .. } if field == "y2"
    ));
    let Stmt::LetDestructure { mutable: true, .. } = &stmts[6] else {
        panic!("expected mutable destructure, got {:?}", stmts[6]);
    };
}

#[test]
fn package_scope_mutable_operator_and_old_binding_syntax_are_rejected() {
    for src in [
        "a :: package {\n  x := 1\n}\n",
        "a :: package {\n  x: I64 := 1\n}\n",
        "a :: package {\n  let x = 1\n}\n",
        "a :: package {\n  fn f() {}\n}\n",
    ] {
        let out = parse(src);
        assert!(!out.diagnostics.is_empty(), "expected error for {src:?}");
    }
    let out = parse("a :: package {\n  x := 1\n}\n");
    assert!(
        out.diagnostics.iter().any(|d| d
            .message
            .contains("`:=` is only allowed for local declarations")),
        "{:#?}",
        out.diagnostics
    );
}

#[test]
fn test_declarations_reject_export_and_api() {
    let file = parse_ok("a :: package {\n  greets :: test {}\n}\n");
    let PackageItem::Test(decl) = &first_package(&file).items[0] else {
        panic!("expected test");
    };
    assert_eq!(decl.name, "greets");

    for (src, needle) in [
        (
            "a :: package {\n  t :: test {}\n\n  expose { t }\n}\n",
            "tests cannot be exposed",
        ),
        (
            "a :: package {\n  t :: api test {}\n}\n",
            "`api` does not apply to tests",
        ),
    ] {
        let out = parse(src);
        assert!(
            out.diagnostics.iter().any(|d| d.message.contains(needle)),
            "expected {needle:?} for {src:?}, got {:#?}",
            out.diagnostics
        );
    }
}

#[test]
fn imports_accept_source_first_without_dependency() {
    let file = parse_ok("a :: package {\n  money as cash { Price as P } :: use\n}\n");
    let import = &file.packages[0].imports[0];
    assert_eq!(import.package, "money");
    assert_eq!(import.alias.as_deref(), Some("cash"));
    assert_eq!(import.items[0].name, "Price");
    assert_eq!(import.items[0].binding(), "P");
    assert!(import.from.is_none());
}

#[test]
fn imports_reject_mutable_items_and_old_dependency_form() {
    for src in [
        "a :: package {\n  user { P := Price } :: use\n}\n",
        "a :: package {\n  cash { P :: Price } := import money\n}\n",
    ] {
        let out = parse(src);
        assert!(
            out.diagnostics
                .iter()
                .any(|d| d.message.contains("`:=` is not allowed")),
            "expected mutable import rejection for {src:?}, got {:#?}",
            out.diagnostics
        );
    }
    let out = parse("a :: package {\n  User :: use from \"wallet\"\n}\n");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.message.contains("`from` was removed")),
        "{:#?}",
        out.diagnostics
    );
}

#[test]
fn line_wrapped_comparison_inside_brackets_is_not_jsx() {
    let src = "a :: package {\n  f :: (a: I64, b: I64) -> Bool {\n    (a\n    <b)\n  }\n}\n";
    let file = parse_ok(src);
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(expr) = &stmts[0] else {
        panic!("expected expression, got {stmts:#?}");
    };
    assert!(
        matches!(expr, Expr::Binary { op: BinOp::Lt, .. }),
        "{expr:#?}"
    );
}

#[test]
fn line_wrapped_generic_type_is_not_jsx() {
    let src = "a :: package {\n  S :: struct {\n    xs: List\n    <I64>\n  }\n}\n";
    let file = parse_ok(src);
    let field_ty = &first_struct(&file).fields[0].ty;
    assert_eq!(field_ty.path, vec!["List".to_string()]);
    assert_eq!(field_ty.args.len(), 1);
    assert_eq!(field_ty.args[0].path, vec!["I64".to_string()]);
    assert!(!field_ty.is_fn);
}

#[test]
fn keyword_segments_after_dot_are_member_names_in_paths_and_jsx() {
    let src = r#"a :: package {
  S :: struct {
    x: p.from
  }

  f :: (v: p.from) -> p.from {
    p.from { x } :: v2
    <pkg.match />
  }

  g :: () -> Element {
    <from.Widget></from.Widget>
  }
}"#;
    let file = parse_ok(src);
    let package = first_package(&file);
    assert_eq!(
        first_struct(&file).fields[0].ty.path,
        vec!["p".to_string(), "from".to_string()]
    );
    let stmts = body_stmts(package, "f");
    let Stmt::LetDestructure { path, .. } = &stmts[0] else {
        panic!("expected destructuring, got {stmts:#?}");
    };
    assert_eq!(path, &vec!["p".to_string(), "from".to_string()]);
    let Stmt::Expr(Expr::Jsx(element)) = &stmts[1] else {
        panic!("expected jsx, got {stmts:#?}");
    };
    assert_eq!(element.path, vec!["pkg".to_string(), "match".to_string()]);
    let g_stmts = body_stmts(package, "g");
    let Stmt::Expr(Expr::Jsx(element)) = &g_stmts[0] else {
        panic!("expected jsx, got {g_stmts:#?}");
    };
    assert_eq!(element.path, vec!["from".to_string(), "Widget".to_string()]);
}

#[test]
fn fn_is_a_legal_user_type_distinct_from_function_types() {
    let file = parse_ok(
        "a :: package {\n  fn :: struct { x: I64 }\n  f :: (v: fn) -> fn {\n    v\n  }\n  g :: (xs: fn[3]) -> fn[3] {\n    xs\n  }\n}\n",
    );
    let package = first_package(&file);
    let f = package_fn(package, "f");
    let param_ty = &f.params[0].ty;
    assert!(!param_ty.is_fn);
    assert_eq!(param_ty.path, vec!["fn".to_string()]);
    assert_eq!(
        f.ret.as_ref().map(|ty| (ty.is_fn, ty.path.clone())),
        Some((false, vec!["fn".to_string()]))
    );
    let g = package_fn(package, "g");
    assert!(!g.params[0].ty.is_fn);
    assert_eq!(g.params[0].ty.array_dims, vec![3]);

    let h = parse_ok("a :: package {\n  h :: (f: (I64) -> I64) -> I64 {\n    f(1)\n  }\n}\n");
    let h = package_fn(first_package(&h), "h");
    assert!(h.params[0].ty.is_fn);
    assert_eq!(h.params[0].ty.args.len(), 1);
}

#[test]
fn api_boundary_diagnostics_have_accurate_positions_and_no_bogus_mode() {
    let src = "h :: package {\n  f :: api(bogus) () -> I64 { 1 }\n}\n";
    let out = parse(src);
    let unknown: Vec<_> = out
        .diagnostics
        .iter()
        .filter(|d| d.message.contains("unknown api boundary mode"))
        .collect();
    assert_eq!(unknown.len(), 1, "{:#?}", out.diagnostics);
    assert_eq!((unknown[0].line, unknown[0].col), (2, 12));
    assert_eq!(unknown[0].span.text(src), "bogus");

    let out = parse("h :: package {\n  f :: api(123) () -> I64 { 1 }\n}\n");
    assert!(!out.diagnostics.is_empty(), "{:#?}", out.diagnostics);
    assert!(
        out.diagnostics
            .iter()
            .all(|d| !d.message.contains("unknown api boundary mode")),
        "{:#?}",
        out.diagnostics
    );

    let out = parse("h :: package {\n  f :: api() () -> I64 { 1 }\n}\n");
    assert!(!out.diagnostics.is_empty(), "{:#?}", out.diagnostics);
    assert!(
        out.diagnostics
            .iter()
            .all(|d| !d.message.contains("unknown api boundary mode")),
        "{:#?}",
        out.diagnostics
    );

    for (src, span_text, col) in [
        (
            "h :: package {\n  Store :: api(convert) handle\n}\n",
            "api(convert)",
            12,
        ),
        (
            "h :: package {\n  Role :: api(trap) struct { x: I64 }\n}\n",
            "api(trap)",
            11,
        ),
        (
            "h :: package {\n  Role :: api(convert) enum { A }\n}\n",
            "api(convert)",
            11,
        ),
    ] {
        let out = parse(src);
        let diagnostic = out
            .diagnostics
            .iter()
            .find(|d| d.message.contains("applies only to procedures"))
            .unwrap_or_else(|| panic!("expected boundary diagnostic, got {:#?}", out.diagnostics));
        assert_eq!(
            (diagnostic.line, diagnostic.col),
            (2, col),
            "{diagnostic:?}"
        );
        assert_eq!(diagnostic.span.text(src), span_text);
    }
}

#[test]
fn shorthand_struct_pattern_field_span_points_at_the_field() {
    let src = "a :: package {\n  f :: (p: P) -> I64 {\n    match p {\n      P { x } => x\n    }\n  }\n}\n";
    let file = parse_ok(src);
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::Match { arms, .. }) = &stmts[0] else {
        panic!("expected match, got {stmts:#?}");
    };
    let Pattern::Struct { fields, .. } = &arms[0].pattern else {
        panic!("expected struct pattern, got {:#?}", arms[0].pattern);
    };
    let (name, pattern) = &fields[0];
    assert_eq!(name, "x");
    assert_eq!(pattern.span().text(src), "x");
    assert_eq!(
        pattern.span().start,
        src.find("P { x }").expect("pattern") + 4
    );
}

#[test]
fn from_is_an_ordinary_identifier_in_imports_and_code() {
    let file = parse_ok("a :: package {\n  from as local_from :: use\n}\n");
    let import = &file.packages[0].imports[0];
    assert_eq!(import.package, "from");
    assert_eq!(import.binding(), "local_from");
    assert_eq!(import.alias.as_deref(), Some("local_from"));
    assert!(import.from.is_none());

    let file = parse_ok("a :: package {\n  from :: use \"key\"\n}\n");
    let import = &file.packages[0].imports[0];
    assert_eq!(import.package, "from");
    assert_eq!(import.binding(), "from");
    assert!(import.alias.is_none());
    assert_eq!(import.from.as_deref(), Some("key"));

    let file = parse_ok(
        "a :: package {\n  from :: struct { from: I64 }\n  f :: (from: from) -> I64 { from.from }\n}\n",
    );
    assert_eq!(first_struct(&file).fields[0].name, "from");
    assert_eq!(package_fn(first_package(&file), "f").params[0].name, "from");
}

#[test]
fn deeply_nested_parentheses_report_a_diagnostic_instead_of_overflowing() {
    let mut src = String::from("a :: package {\n  f :: () {\n    ");
    src.push_str(&"(".repeat(100_000));
    src.push('1');
    src.push_str(&")".repeat(100_000));
    src.push_str("\n  }\n}\n");
    let out = parse(&src);
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.message.contains("nested too deeply")),
        "expected a depth diagnostic"
    );
}

#[test]
fn export_api_boundary_diagnostic_points_at_api_modifier() {
    let src = "h :: package {\n  Store :: api(convert) handle\n\n  expose { Store }\n}\n";
    let out = parse(src);
    let diagnostic = out
        .diagnostics
        .iter()
        .find(|d| d.message.contains("applies only to procedures"))
        .unwrap_or_else(|| panic!("expected boundary diagnostic, got {:#?}", out.diagnostics));
    assert_eq!((diagnostic.line, diagnostic.col), (2, 12), "{diagnostic:?}");
    assert_eq!(diagnostic.span.text(src), "api(convert)");
}

#[test]
fn deeply_nested_control_flow_reports_a_diagnostic_instead_of_overflowing() {
    let mut src = String::from("a :: package {\n  f :: () {\n");
    for _ in 0..10_000 {
        src.push_str("while true {\n");
    }
    src.push_str("break\n");
    for _ in 0..10_000 {
        src.push('}');
    }
    src.push_str("\n  }\n}\n");
    let out = parse(&src);
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.message.contains("nested too deeply")),
        "expected a depth diagnostic"
    );
}

#[test]
fn native_package_parses_interface_items() {
    let file = parse_ok(
        r#"fs :: native {
  helper :: use

  IoError :: enum {
    NotFound
    Denied
  }

  File<T> :: struct {
    handle: I64
    value: T
  }

  Store :: api handle

  MAX_PATH: I64
  read :: (path: Utf8) -> Result<Utf8, IoError>
  write :: (path: Utf8, text: Utf8) -> Result<Unit, IoError>
  close :: (store: Store)
  open :: api(convert) (path: Utf8) -> I64

  expose { File, IoError, MAX_PATH, close, read, write }
}
"#,
    );
    let package = first_package(&file);
    assert_eq!(package.kind, PackageKind::Native);
    assert!(package.is_native());

    let PackageItem::Binding(binding) = package
        .items
        .iter()
        .find(|item| matches!(item, PackageItem::Binding(decl) if decl.name == "MAX_PATH"))
        .expect("expected binding")
    else {
        panic!("expected binding");
    };
    assert!(binding.is_export);
    assert_eq!(binding.name, "MAX_PATH");
    assert_eq!(binding.ty.as_ref().map(Type::name), Some("I64".to_string()));
    assert!(binding.value.is_none());

    let read = package_fn(package, "read");
    assert!(read.is_export);
    assert_eq!(read.params.len(), 1);
    assert_eq!(
        read.ret.as_ref().map(Type::name),
        Some("Result".to_string())
    );
    assert!(read.body.is_none());

    let write = package_fn(package, "write");
    assert!(write.body.is_none());

    let close = package_fn(package, "close");
    assert!(close.ret.is_none());
    assert!(close.body.is_none());

    let open = package_fn(package, "open");
    assert!(open.is_api);
    assert_eq!(open.boundary, Some(ApiBoundary::Convert));
    assert!(open.body.is_none());
}

#[test]
fn native_is_contextual_and_mixes_with_normal_packages() {
    let file = parse_ok(
        r#"native :: package {
  value :: () -> I64 { 42 }

  expose { value }
}

api_native :: native {
  get :: () -> I64

  expose { get }
}

native_name :: package {
  native :: () -> I64 { 1 }

  expose { native }
}
"#,
    );
    assert_eq!(file.packages.len(), 3);
    assert_eq!(file.packages[0].name, "native");
    assert_eq!(file.packages[0].kind, PackageKind::Package);
    assert_eq!(file.packages[1].name, "api_native");
    assert_eq!(file.packages[1].kind, PackageKind::Native);
    assert_eq!(file.packages[2].name, "native_name");
    assert!(package_fn(&file.packages[2], "native").body.is_some());
}

#[test]
fn native_package_rejects_nested_packages() {
    for src in [
        "a :: package {\n  b :: native {\n    X: I64\n  }\n}\n",
        "a :: native {\n  b :: native {\n    X: I64\n  }\n}\n",
        "a :: native {\n  b :: package {\n    X: I64 :: 1\n  }\n}\n",
        "a :: package {\n  b :: package {\n  }\n\n  expose { b }\n}\n",
    ] {
        let out = parse(src);
        assert!(
            out.diagnostics
                .iter()
                .any(|d| d.message.contains("packages cannot be nested")),
            "expected nesting diagnostic for {src:?}, got {:#?}",
            out.diagnostics
        );
    }
}

#[test]
fn native_package_rejects_bodies_initializers_tests_and_generics() {
    let cases = [
        (
            "a :: native {\n  f :: () -> I64 { 1 }\n\n  expose { f }\n}\n",
            "native procedures cannot have a body",
        ),
        (
            "a :: native {\n  X: I64 :: 1\n\n  expose { X }\n}\n",
            "native bindings have no initializer",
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
            "generic parameters are not allowed on native procedures",
        ),
        ("a :: native {\n  X<T>: T\n}\n", "generics are only allowed"),
    ];
    for (src, needle) in cases {
        let out = parse(src);
        assert!(
            out.diagnostics.iter().any(|d| d.message.contains(needle)),
            "expected `{needle}` for {src:?}, got {:#?}",
            out.diagnostics
        );
    }
}

#[test]
fn normal_packages_still_require_procedure_bodies_and_initializers() {
    let bodyless = parse("a :: package {\n  f :: () -> I64\n\n  expose { f }\n}\n");
    assert!(
        !bodyless.diagnostics.is_empty(),
        "ordinary procedures require bodies"
    );
    let uninitialized = parse("a :: package {\n  X: I64\n}\n");
    assert!(
        !uninitialized.diagnostics.is_empty(),
        "ordinary typed bindings require initializers"
    );
}

#[test]
fn multi_import_groups_specs_with_shared_metadata_and_spans() {
    let src = "a :: package {\n  list as arr, dict as obj :: use \"std\"\n\n  X: I64 :: 1\n}\n";
    let file = parse_ok(src);
    let imports = &file.packages[0].imports;
    assert_eq!(imports.len(), 2);
    assert_eq!(imports[0].package, "list");
    assert_eq!(imports[0].alias.as_deref(), Some("arr"));
    assert_eq!(imports[1].package, "dict");
    assert_eq!(imports[1].alias.as_deref(), Some("obj"));
    assert_eq!(imports[0].from.as_deref(), Some("std"));
    assert_eq!(imports[1].from.as_deref(), Some("std"));
    assert!(imports[0].group.is_some());
    assert_eq!(imports[0].group, imports[1].group);
    assert_eq!(imports[0].group_size, 2);
    assert_eq!(imports[1].group_size, 2);
    assert_eq!(imports[0].group_span, imports[1].group_span);
    assert_eq!(
        imports[0].group_span.unwrap().text(src),
        "list as arr, dict as obj :: use \"std\""
    );
    assert_eq!(imports[0].span.text(src), "list as arr");
    assert_eq!(imports[1].span.text(src), "dict as obj");
    assert!(!imports[0].blank_before);
    assert!(!imports[1].blank_before);

    let after = parse_ok("a :: package {\n  x :: use\n\n  p, q :: use\n}\n");
    let imports = &after.packages[0].imports;
    assert_eq!(imports.len(), 3);
    assert!(imports[0].group.is_none());
    assert!(imports[0].group_span.is_none());
    assert_eq!(imports[0].group_size, 0);
    assert_eq!(
        imports[0]
            .span
            .text("a :: package {\n  x :: use\n\n  p, q :: use\n}\n"),
        "x :: use"
    );
    assert!(imports[1].blank_before);
    assert!(!imports[2].blank_before);
}

#[test]
fn import_items_keep_order_re_exposure_aliases_and_spans() {
    let src = "a :: package {\n  json { Value as JSONValue, parse as parse_json, stringify } :: use \"std\"\n\n  expose { JSONValue }\n}\n";
    let file = parse_ok(src);
    let import = &file.packages[0].imports[0];
    assert_eq!(import.items.len(), 3);
    assert_eq!(import.items[0].name, "Value");
    assert_eq!(import.items[0].alias.as_deref(), Some("JSONValue"));
    assert!(import.items[0].is_export);
    assert_eq!(import.items[0].span.text(src), "Value as JSONValue");
    assert_eq!(import.items[1].name, "parse");
    assert_eq!(import.items[1].alias.as_deref(), Some("parse_json"));
    assert!(!import.items[1].is_export);
    assert_eq!(import.items[2].name, "stringify");
    assert_eq!(import.items[2].alias, None);
    assert!(!import.items[2].is_export);
}

#[test]
fn as_is_contextual_and_usable_as_an_identifier() {
    let file = parse_ok(
        "a :: package {\n  as :: struct { as: I64 }\n  f :: (as: as) -> I64 {\n    as :: 2\n    as + 1\n  }\n}\n",
    );
    assert_eq!(first_struct(&file).fields[0].name, "as");
    assert_eq!(package_fn(first_package(&file), "f").params[0].name, "as");
}

#[test]
fn imported_package_and_item_alias_direction_is_source_as_local() {
    let file = parse_ok(
        "a :: package {\n  list as arr, map as obj :: use\n  json { Value as JSONValue, parse as parse_json } :: use \"std\"\n}\n",
    );
    let imports = &file.packages[0].imports;
    assert_eq!(imports[0].package, "list");
    assert_eq!(imports[0].binding(), "arr");
    assert_eq!(imports[1].binding(), "obj");
    assert_eq!(imports[2].items[0].name, "Value");
    assert_eq!(imports[2].items[0].binding(), "JSONValue");
    assert_eq!(imports[2].items[1].name, "parse");
    assert_eq!(imports[2].items[1].binding(), "parse_json");
}

#[test]
fn old_import_spellings_are_rejected_with_new_form_examples() {
    let cases = [
        (
            "a :: package {\n  arr :: import list\n}\n",
            "use source must come before `:: use`",
        ),
        (
            "a :: package {\n  json :: import from \"wallet\"\n}\n",
            "`from` was removed from use declarations",
        ),
        (
            "a :: package {\n  cash { P :: Price } :: import money\n}\n",
            "Price as P",
        ),
        (
            "a :: package {\n  export money { Price } :: import\n}\n",
            "`export` was removed",
        ),
        (
            "a :: package {\n  f :: (p: Point) {\n    Point { horizontal :: x } :: p\n  }\n}\n",
            "x as horizontal",
        ),
    ];
    for (src, needle) in cases {
        let out = parse(src);
        assert!(
            out.diagnostics.iter().any(|d| d.message.contains(needle)),
            "expected {needle:?} for {src:?}, got {:#?}",
            out.diagnostics
        );
    }
}

#[test]
fn wildcard_export_star_and_export_without_name_are_rejected() {
    for (src, needle) in [
        (
            "a :: package {\n  * :: use \"std\"\n}\n",
            "wildcard use declarations are not supported",
        ),
        (
            "a :: package {\n  list { * } :: use \"std\"\n}\n",
            "wildcard imports are not supported",
        ),
        (
            "a :: package {\n  list { export * } :: use \"std\"\n}\n",
            "per-item `export` was removed",
        ),
        (
            "a :: package {\n  list { } :: use \"std\"\n}\n",
            "empty import list",
        ),
    ] {
        let out = parse(src);
        assert!(
            out.diagnostics.iter().any(|d| d.message.contains(needle)),
            "expected {needle:?} for {src:?}, got {:#?}",
            out.diagnostics
        );
    }
    let file = parse_ok("a :: package {\n  list { export, export as e } :: use \"std\"\n}\n");
    let imports = &file.packages[0].imports;
    assert_eq!(imports[0].items[0].name, "export");
    assert_eq!(imports[0].items[1].name, "export");
    assert_eq!(imports[0].items[1].alias.as_deref(), Some("e"));
}

#[test]
fn comments_inside_import_specs_and_items_are_rejected() {
    for src in [
        "a :: package {\n  list,\n  // src\n  map :: use\n}\n",
        "a :: package {\n  list { A,\n  // item\n  B } :: use\n}\n",
    ] {
        let out = parse(src);
        assert!(
            out.diagnostics.iter().any(|d| d
                .message
                .contains("comments are not allowed inside an import")),
            "expected comment rejection for {src:?}, got {:#?}",
            out.diagnostics
        );
    }
    let inline = parse("a :: package {\n  list, // src\n  map :: use\n}\n");
    assert_eq!(
        inline
            .diagnostics
            .iter()
            .filter(|d| d.message.contains("inline comments"))
            .count(),
        1,
        "{:#?}",
        inline.diagnostics
    );
    assert!(
        !inline
            .diagnostics
            .iter()
            .any(|d| d.message.contains("inside an import")),
        "{:#?}",
        inline.diagnostics
    );

    let inline_exposure =
        parse("a :: package {\n  A :: struct { x: I64 }\n  expose { A, // inline\n  }\n}\n");
    assert_eq!(
        inline_exposure
            .diagnostics
            .iter()
            .filter(|d| d.message.contains("inline comments"))
            .count(),
        1,
        "{:#?}",
        inline_exposure.diagnostics
    );
    assert!(
        !inline_exposure
            .diagnostics
            .iter()
            .any(|d| d.message.contains("inside an exposure")),
        "{:#?}",
        inline_exposure.diagnostics
    );
}

#[test]
fn destructuring_uses_as_for_field_aliases_and_rejects_old_form() {
    let src = "a :: package {\n  f :: (p: Point) {\n    Point { x as horizontal, y } :: p\n    Point { x as horizontal, y } := p\n  }\n}\n";
    let file = parse_ok(src);
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::LetDestructure {
        mutable: false,
        fields,
        ..
    } = &stmts[0]
    else {
        panic!("expected immutable destructure, got {:?}", stmts[0]);
    };
    assert!(matches!(
        &fields[0],
        DestructureField::Binding { field, alias: Some(alias), .. }
            if field == "x" && alias == "horizontal"
    ));
    assert!(matches!(
        &fields[1],
        DestructureField::Binding { field, alias: None, .. } if field == "y"
    ));
    let Stmt::LetDestructure {
        mutable: true,
        fields,
        ..
    } = &stmts[1]
    else {
        panic!("expected mutable destructure, got {:?}", stmts[1]);
    };
    assert!(matches!(
        &fields[0],
        DestructureField::Binding { field, alias: Some(alias), .. }
            if field == "x" && alias == "horizontal"
    ));

    for src in [
        "a :: package {\n  f :: (p: Point) {\n    Point { horizontal :: x, y } :: p\n  }\n}\n",
        "a :: package {\n  f :: (p: Point) {\n    Point { horizontal := x, y } :: p\n  }\n}\n",
    ] {
        let out = parse(src);
        assert!(
            out.diagnostics
                .iter()
                .any(|d| d.message.contains("`x as horizontal`")),
            "expected old alias diagnostic for {src:?}, got {:#?}",
            out.diagnostics
        );
    }
}

#[test]
fn match_struct_patterns_still_use_colon_and_subpatterns() {
    let src = "a :: package {\n  f :: (p: Point) -> I64 {\n    match p {\n      Point { x: px, y } => px\n    }\n  }\n}\n";
    let file = parse_ok(src);
    let stmts = body_stmts(first_package(&file), "f");
    let Stmt::Expr(Expr::Match { arms, .. }) = &stmts[0] else {
        panic!("expected match, got {stmts:#?}");
    };
    let Pattern::Struct { fields, .. } = &arms[0].pattern else {
        panic!("expected struct pattern, got {:#?}", arms[0].pattern);
    };
    assert_eq!(fields[0].0, "x");
    assert_eq!(fields[1].0, "y");
    assert!(
        matches!(&fields[0].1, Pattern::Variant { path, .. } if path == &vec!["px".to_string()])
    );
}

#[test]
fn abi_refines_api_on_struct_enum_handle_and_fn() {
    let file = parse_ok(
        r#"a :: package {
  ExportStruct :: api abi struct { x: I64 }
  PrivateStruct :: api abi struct { y: I64 }
  ExportEnum :: api abi enum { A B(I64) }
  PrivateEnum :: api abi enum { C }
  ExportHandle :: api abi handle
  PrivateHandle :: api abi handle
  export_fn :: api abi (x: I64) -> I64 { x }
  private_fn :: api abi () {}

  expose { ExportEnum, ExportHandle, ExportStruct, export_fn }
}"#,
    );
    let package = first_package(&file);
    let find_struct = |name: &str| {
        package.items.iter().find_map(|item| match item {
            PackageItem::Struct(decl) if decl.name == name => Some(decl),
            _ => None,
        })
    };
    let s = find_struct("ExportStruct").expect("export struct");
    assert!(s.is_export && s.is_api && s.is_abi);
    let s = find_struct("PrivateStruct").expect("private struct");
    assert!(!s.is_export && s.is_api && s.is_abi);

    let enumeration = |name: &str| {
        package.items.iter().find_map(|item| match item {
            PackageItem::Enum(decl) if decl.name == name => Some(decl),
            _ => None,
        })
    };
    let e = enumeration("ExportEnum").expect("export enum");
    assert!(e.is_export && e.is_api && e.is_abi);
    let e = enumeration("PrivateEnum").expect("private enum");
    assert!(!e.is_export && e.is_api && e.is_abi);

    let handle = |name: &str| {
        package.items.iter().find_map(|item| match item {
            PackageItem::Handle(decl) if decl.name == name => Some(decl),
            _ => None,
        })
    };
    let h = handle("ExportHandle").expect("export handle");
    assert!(h.is_export && h.is_abi);
    let h = handle("PrivateHandle").expect("private handle");
    assert!(!h.is_export && h.is_abi);

    let export_fn = package_fn(package, "export_fn");
    assert!(export_fn.is_export && export_fn.is_api && export_fn.is_abi);
    assert_eq!(export_fn.boundary, None);
    let private_fn = package_fn(package, "private_fn");
    assert!(!private_fn.is_export && private_fn.is_api && private_fn.is_abi);
    assert_eq!(private_fn.boundary, None);
}

#[test]
fn abi_modifier_errors_and_recovery() {
    let missing = parse("a :: package {\n  S :: abi struct { x: I64 }\n\n  expose { S }\n}\n");
    assert!(missing
        .diagnostics
        .iter()
        .any(|d| d.message.contains("`abi` requires `api`")));
    let PackageItem::Struct(decl) = &missing.file.packages[0].items[0] else {
        panic!("expected recovered struct");
    };
    assert!(decl.is_export && decl.is_api && decl.is_abi);

    for (src, needle) in [
        (
            "a :: package {\n  f :: abi () -> I64 { 1 }\n}\n",
            "`abi` requires `api`",
        ),
        (
            "a :: package {\n  S :: abi api struct { x: I64 }\n}\n",
            "`api` comes before `abi`",
        ),
        (
            "a :: package {\n  S :: api abi abi struct { x: I64 }\n}\n",
            "`abi` must be written once",
        ),
        (
            "a :: package {\n  x :: abi use\n}\n",
            "`abi` does not apply to use declarations",
        ),
        (
            "a :: package {\n  x :: abi 1\n}\n",
            "`abi` does not apply to bindings",
        ),
        (
            "a :: package {\n  t :: abi test {}\n}\n",
            "`abi` does not apply to tests",
        ),
    ] {
        let out = parse(src);
        assert!(
            out.diagnostics.iter().any(|d| d.message.contains(needle)),
            "expected {needle:?} for {src:?}, got {:#?}",
            out.diagnostics
        );
    }
}

#[test]
fn abi_rejects_boundary_modes_and_keeps_procedures_strict() {
    for (src, span_text) in [
        (
            "a :: package {\n  f :: api(convert) abi (x: I64) -> I64 { x }\n}\n",
            "api(convert)",
        ),
        (
            "a :: package {\n  f :: api(trap) abi (x: I64) -> I64 { x }\n}\n",
            "api(trap)",
        ),
    ] {
        let out = parse(src);
        let diagnostic = out
            .diagnostics
            .iter()
            .find(|d| d.message.contains("cannot be combined with `abi`"))
            .unwrap_or_else(|| {
                panic!("expected strict abi diagnostic, got {:#?}", out.diagnostics)
            });
        assert_eq!(diagnostic.span.text(src), span_text);
        let PackageItem::Fn(decl) = &out.file.packages[0].items[0] else {
            panic!("expected procedure");
        };
        assert!(decl.is_api && decl.is_abi);
        assert_eq!(decl.boundary, None);
    }

    for src in [
        "a :: package {\n  f :: api abi(convert) (x: I64) -> I64 { x }\n}\n",
        "a :: package {\n  f :: api abi(trap) (x: I64) -> I64 { x }\n}\n",
    ] {
        let out = parse(src);
        assert!(
            out.diagnostics
                .iter()
                .any(|d| d.message.contains("`abi` procedures are always strict")),
            "expected abi mode rejection for {src:?}, got {:#?}",
            out.diagnostics
        );
        let PackageItem::Fn(decl) = &out.file.packages[0].items[0] else {
            panic!("expected procedure");
        };
        assert!(decl.is_api && decl.is_abi);
        assert_eq!(decl.boundary, None);
    }
}

#[test]
fn native_package_rejects_api_abi_items() {
    for src in [
        "a :: native {\n  f :: api abi () -> I64\n}\n",
        "a :: native {\n  S :: api abi struct { x: I64 }\n}\n",
        "a :: native {\n  H :: api abi handle\n}\n",
    ] {
        let out = parse(src);
        assert!(
            out.diagnostics.iter().any(|d| d
                .message
                .contains("`api abi` is not supported in a `native` package")),
            "expected native abi rejection for {src:?}, got {:#?}",
            out.diagnostics
        );
    }
}

#[test]
fn export_api_ffi_safe_is_not_a_marker() {
    for src in [
        "a :: package {\n  export api ffi_safe S :: struct { x: I64 }\n}\n",
        "a :: package {\n  export api ffi_safe f :: () -> I64 { 1 }\n}\n",
    ] {
        let out = parse(src);
        assert!(
            !out.diagnostics.is_empty(),
            "expected `ffi_safe` marker to be rejected for {src:?}"
        );
    }
}

#[test]
fn bitwise_binds_tighter_than_comparison() {
    let bare = parse_ok(
        r#"
a :: package {
  f :: (a: I64, b: I64, c: I64) -> Bool {
    a & b == c
  }
}
"#,
    );
    let grouped = parse_ok(
        r#"
a :: package {
  f :: (a: I64, b: I64, c: I64) -> Bool {
    (a & b) == c
  }
}
"#,
    );
    assert_eq!(format_file(&bare), format_file(&grouped));
    assert!(format_file(&bare).contains("a & b == c"));
}

#[test]
fn radix_literals_preserve_source_spelling() {
    let file = parse_ok(
        r#"
a :: package {
  f :: () -> I64 {
    0xFF + 0b1010 + 0o17
  }
}
"#,
    );
    let formatted = format_file(&file);
    assert!(formatted.contains("0xFF + 0b1010 + 0o17"), "{formatted}");
}

#[test]
fn trailing_comma_is_allowed_in_use_item_lists() {
    let file = parse_ok("a :: package {\n  json { Value, parse, } :: use \"std\"\n}\n");
    let formatted = format_file(&file);
    assert!(
        formatted.contains("json { Value, parse } :: use \"std\""),
        "{formatted}"
    );
}

#[test]
fn bytes_literal_parses_to_bytes_expression() {
    let file = parse_ok("a :: package {\n  B :: b\"hi\\x00\"\n}\n");
    let formatted = format_file(&file);
    assert!(formatted.contains("b\"hi\\x00\""), "{formatted}");
}

#[test]
fn nested_struct_destructuring_parses_recursively() {
    let file = parse_ok(
        "a :: package {\n  f :: (t: Tagged) {\n    Tagged { point: Point { x as px, y }, label } :: t\n  }\n}\n",
    );
    let formatted = format_file(&file);
    assert!(
        formatted.contains("Tagged { point: Point { x as px, y }, label } :: t"),
        "{formatted}"
    );
}

#[test]
fn type_alias_parses_and_formats_canonically() {
    let file = parse_ok(
        r#"
a :: package {
  Name :: Utf8
  Rows<T> :: List<List<T>>
  Handler :: (I64, Utf8) -> Bool

  expose { Name, Rows, Handler }
}
"#,
    );
    let formatted = format_file(&file);
    assert!(formatted.contains("Name :: Utf8"), "{formatted}");
    assert!(
        formatted.contains("Rows<T> :: List<List<T>>"),
        "{formatted}"
    );
    assert!(
        formatted.contains("Handler :: (I64, Utf8) -> Bool"),
        "{formatted}"
    );
}

#[test]
fn type_alias_requires_a_lowercase_pascal_case_name() {
    for (src, name) in [("URL :: Utf8", "URL"), ("ID :: U64", "ID")] {
        let out = parse(&format!("a :: package {{\n  {src}\n}}\n"));
        assert!(
            out.diagnostics.iter().any(|d| {
                d.message.contains(&format!("type alias `{name}`"))
                    && d.message.contains("at least one lowercase letter")
            }),
            "expected alias naming diagnostic for {src:?}, got {:#?}",
            out.diagnostics
        );
    }

    let file = parse_ok(
        "a :: package {\n  LIMIT :: 10\n  MAX_AMOUNT :: LIMIT\n  HANDLER :: (x: I64) => x\n  expose { LIMIT, MAX_AMOUNT, HANDLER }\n}\n",
    );
    assert!(
        file.packages[0].items.iter().any(|item| matches!(
            item,
            PackageItem::Binding(decl) if decl.name == "MAX_AMOUNT" && decl.value.is_some()
        )),
        "uppercase-only bindings must stay bindings"
    );
}

#[test]
fn type_alias_rejects_api_modifiers() {
    for src in [
        "a :: package {\n  Name :: api Utf8\n}\n",
        "a :: package {\n  Name :: api abi Utf8\n}\n",
    ] {
        let out = parse(src);
        assert!(
            out.diagnostics
                .iter()
                .any(|d| d.message.contains("does not apply to type aliases")),
            "expected api rejection for {src:?}, got {:#?}",
            out.diagnostics
        );
    }
}

#[test]
fn literal_patterns_parse_and_format() {
    let file = parse_ok(
        r#"
a :: package {
  pick :: (x: I64) -> Utf8 {
    match x {
      true => "t"
      -5 => "neg"
      0x10 => "hex"
      1.50 => "dec"
      "hi" => "str"
      b"\x00\xff" => "bytes"
      _ => "other"
    }
  }

  expose { pick }
}
"#,
    );
    let formatted = format_file(&file);
    for needle in [
        "true => \"t\"",
        "-5 => \"neg\"",
        "0x10 => \"hex\"",
        "1.50 => \"dec\"",
        "\"hi\" => \"str\"",
        "b\"\\x00\\xff\" => \"bytes\"",
    ] {
        assert!(
            formatted.contains(needle),
            "missing {needle:?}:\n{formatted}"
        );
    }
}
