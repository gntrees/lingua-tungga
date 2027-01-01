use lt_syntax::{format_file, parse};

fn fmt(src: &str) -> String {
    let out = parse(src);
    assert!(
        out.diagnostics.is_empty(),
        "expected clean parse, got {:#?}",
        out.diagnostics
    );
    format_file(&out.file)
}

fn assert_stable(src: &str) {
    let once = fmt(src);
    let twice = fmt(&once);
    assert_eq!(once, twice, "formatter is not idempotent");
}

#[test]
fn formats_a_struct_and_fn_canonically() {
    let src =
        "users :: package {\n      User :: struct {\n  name: Utf8\n  age:I64\n  }\n  greet :: (u: User)->Utf8{`Hi ${u.name}`}\n\n  expose { User, greet }\n}\n";
    let expected = "users :: package {\n  User :: struct {\n    name: Utf8\n    age: I64\n  }\n\n  greet :: (u: User) -> Utf8 {\n    `Hi ${u.name}`\n  }\n\n  expose { User, greet }\n}\n";
    assert_eq!(fmt(src), expected);
}

#[test]
fn formats_enum_compactly() {
    let src = "a :: package {\nRole :: enum {\nAdmin\n\n\nMember(I64)\n Guest\n}\n\n  expose { Role }\n}\n";
    let expected = "a :: package {\n  Role :: enum {\n    Admin\n    Member(I64)\n    Guest\n  }\n\n  expose { Role }\n}\n";
    assert_eq!(fmt(src), expected);
}

#[test]
fn empty_bodies_collapse() {
    let src = "a :: package {}\n\nb :: package { Empty :: struct {} }\n";
    let expected = "\
a :: package {}

b :: package {
  Empty :: struct {}
}
";
    assert_eq!(fmt(src), expected);
}

#[test]
fn imports_are_sorted_by_path() {
    let src = "c :: package {\n  b :: use\n  a { A } :: use\n\n  z :: use\n  y :: use\n\n  X: I64 :: 1\n}\n";
    let expected = "c :: package {\n  a { A } :: use\n  b :: use\n\n  y :: use\n  z :: use\n\n  X: I64 :: 1\n}\n";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn import_groups_are_removed_and_subgroups_sorted() {
    let src =
        "c :: package {\n  b { M } :: use \"./m.lt\"\n  a :: use \"./a.lt\"\n\n  X: I64 :: 1\n}\n";
    let expected =
        "c :: package {\n  a :: use \"./a.lt\"\n  b { M } :: use \"./m.lt\"\n\n  X: I64 :: 1\n}\n";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn keyword_names_round_trip() {
    let src = "keys :: package {\n  Range :: struct {\n    from: I64\n  }\n\n  from :: (r: Range) -> I64 {\n    Range(from: r.from)\n  }\n\n  expose { Range, from }\n}\n";
    assert_eq!(fmt(src), src);
    assert_stable(src);
}

#[test]
fn dict_literals_round_trip() {
    let src = "a :: package {\n  f :: () -> Dict<I64> {\n    [\"b\": 2, \"a\": 1]\n  }\n\n  expose { f }\n}\n";
    assert_eq!(fmt(src), src);
    assert_stable(src);
    let empty = "a :: package {\n  f :: () -> Dict<I64> {\n    [:]\n  }\n\n  expose { f }\n}\n";
    assert_eq!(fmt(empty), empty);
    assert_stable(empty);
}

#[test]
fn comments_above_package_imports_stay_above_them() {
    let src =
        "// header\nc :: package {\n  // imports\n  b :: use\n  a :: use\n\n  X: I64 :: 1\n}\n";
    let expected =
        "// header\nc :: package {\n  a :: use\n  // imports\n  b :: use\n\n  X: I64 :: 1\n}\n";
    assert_eq!(fmt_comments(src), expected);
    assert_eq!(fmt_comments(&fmt_comments(src)), expected);
}

#[test]
fn decimal_literals_round_trip() {
    let src = "a :: package {\n  f :: () -> Decimal {\n    1_000.50 + 0.25\n  }\n}\n";
    assert_eq!(fmt(src), src);
    assert_stable(src);
}

#[test]
fn preserves_operator_grouping() {
    let src = "a :: package {\n  f :: () -> I64 {\n    (1 + 2) * 3\n  }\n}\n";
    let out = fmt(src);
    assert!(out.contains("(1 + 2) * 3"), "{out}");
    assert_stable(src);
}

#[test]
fn breaks_long_calls_and_lists() {
    let long_args = (0..12)
        .map(|n| format!("argument_{n}"))
        .collect::<Vec<_>>()
        .join(", ");
    let src = format!("a :: package {{\n  f :: () {{\n    do_something({long_args})\n  }}\n}}\n");
    let out = fmt(&src);
    assert!(out.contains("do_something(\n"), "{out}");
    assert!(out.contains("argument_11,\n"), "{out}");
    assert_stable(&src);
}

#[test]
fn jsx_inline_and_multiline() {
    let inline = "v :: package {\n  f :: () -> Element {\n    <Element tag=\"div\" />\n  }\n}\n";
    let out = fmt(inline);
    assert!(out.contains("<Element tag=\"div\" />"), "{out}");

    let nested = "v :: package {\n  f :: () -> Element {\n    <Element tag=\"div\"><Element tag=\"span\">{name}</Element><Element tag=\"span\">{age}</Element></Element>\n  }\n}\n";
    let out = fmt(nested);
    assert!(out.contains("<Element tag=\"div\">\n"), "{out}");
    assert_stable(nested);
}

#[test]
fn match_arms_and_patterns_round_trip() {
    let src = "\
a :: package {
  f :: () -> I64 {
    match r {
      Role.Member(n) => n
      _ => -1
    }
  }
}
";
    assert_eq!(fmt(src), src);
    assert_stable(src);
}

#[test]
fn template_escaping_round_trips() {
    let src = "a :: package {\n  f :: () -> Utf8 {\n    `a\\nb \\${not} ${x}`\n  }\n}\n";
    let once = fmt(src);
    let twice = fmt(&once);
    assert_eq!(once, twice);
    assert!(once.contains("\\${not}"), "{once}");
}

#[test]
fn tagged_template_has_no_space() {
    let src = "a :: package {\n  f :: () -> Q {\n    sql.query`id=${id}`\n  }\n}\n";
    assert!(fmt(src).contains("sql.query`id=${id}`"));
}

#[test]
fn healthy_program_is_stable() {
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

loop_it :: (xs: List<I64>) -> I64 {
  total := 0
  for x in xs {
    if x > 0 {
      total = total + x
    } else {
      total = total - 1
    }
  }
  while total > 100 {
    total = total - 1
  }
  total
}

view :: (u: User) -> Element {
  <Element tag="div" class_name="user">
    <Element tag="span">{u.name}</Element>
  </Element>
}

checks_negative_age :: test {
  expect.true(check(User(name: "a", age: -1, role: Role.Guest, address: None)).is_err())
}

  expose { check, check_all }
}
"#;
    assert_stable(src);
    let once = fmt(src);
    assert!(once.contains("if u.age < 0 {"), "{once}");
    assert!(once.contains("} else {"), "{once}");
    assert!(once.contains("checks_negative_age :: test {"), "{once}");
}

#[test]
fn comments_are_reported_by_the_lexer() {
    let out = lt_syntax::tokenize_full("// hello\na :: package { X: I64 :: 1 }\n");
    assert_eq!(out.comments.len(), 1);
    let span = out.comments[0];
    assert_eq!(
        span.text("// hello\na :: package { X: I64 :: 1 }\n"),
        "// hello"
    );
}

fn fmt_comments(src: &str) -> String {
    let lexed = lt_syntax::tokenize_full(src);
    assert!(lexed.errors.is_empty(), "{:#?}", lexed.errors);
    let out = parse(src);
    assert!(out.diagnostics.is_empty(), "{:#?}", out.diagnostics);
    lt_syntax::format_file_with_comments(&out.file, src, &lexed.comments)
        .unwrap_or_else(|error| panic!("{} at {}:{}", error.message, error.line, error.col))
}

#[test]
fn keeps_comments_on_items_and_members() {
    let src = "// file header\n\n// the package\na :: package {\n  b :: use\n\n  // a struct\n  A :: struct {\n    // a member\n    x: I64\n  }\n\n  // a function\n  f :: (a: A) -> I64 {\n    // body comment\n    a.x\n  }\n\n  expose { f }\n}\n";
    let once = fmt_comments(src);
    assert!(once.contains("// file header"), "{once}");
    assert!(once.contains("// the package"), "{once}");
    assert!(once.contains("  // a struct"), "{once}");
    assert!(once.contains("    // a member"), "{once}");
    assert!(once.contains("  // a function"), "{once}");
    assert!(once.contains("    // body comment"), "{once}");
    assert_eq!(
        once,
        fmt_comments(&once),
        "comment formatting must be idempotent"
    );
}

#[test]
fn keeps_comments_before_enum_variants_and_match_arms() {
    let src = "\
a :: package {
  Role :: enum {
    // admins
    Admin
    // everyone else
    Guest
  }

  label :: (r: Role) -> Utf8 {
    match r {
      // the admin branch
      Role.Admin => \"a\"
      // the guest branch
      Role.Guest => \"g\"
    }
  }
}
";
    let once = fmt_comments(src);
    assert!(once.contains("    // admins\n    Admin"), "{once}");
    assert!(once.contains("      // the admin branch"), "{once}");
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn keeps_trailing_comments_before_closing_braces() {
    let src = "\
a :: package {
  A :: struct {
    x: I64
  }

  f :: (a: A) -> I64 {
    a.x
    // last thought
  }
  // end of package
}
";
    let once = fmt_comments(src);
    assert!(once.contains("// last thought"), "{once}");
    assert!(once.contains("// end of package"), "{once}");
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn normalizes_block_comments() {
    let src = "\
/*
   multi
   line
*/
a :: package {
  A :: struct {
    x: I64
  }
}
";
    let once = fmt_comments(src);
    assert!(once.starts_with("/*\n * multi\n * line\n */\n"), "{once}");
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn rejects_inline_comments() {
    let src = "a :: package { X: I64 :: 1 } // trailing\n";
    let lexed = lt_syntax::tokenize_full(src);
    let out = parse(src);
    let error = lt_syntax::format_file_with_comments(&out.file, src, &lexed.comments).unwrap_err();
    assert!(error.message.contains("inline comments"), "{error:?}");
}

#[test]
fn several_packages_in_one_file_are_separated_by_one_blank_line() {
    let src = "a :: package {A :: struct {x:I64}}b :: package {B :: struct {y:I64}}";
    let expected = "\
a :: package {
  A :: struct {
    x: I64
  }
}

b :: package {
  B :: struct {
    y: I64
  }
}
";
    assert_eq!(fmt(src), expected);
}

#[test]
fn formats_embed_marker_and_preserves_a_field_named_embed() {
    let src =
        "a :: package {\n  Row :: struct {\n embed table_info:TableInfo\nembed : Utf8\n }\n}\n";
    let expected = "\
a :: package {
  Row :: struct {
    embed table_info: TableInfo
    embed: Utf8
  }
}
";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn per_item_export_is_rendered_inside_the_item_list() {
    let src = "app :: package {\n  z :: use\n  a { A as B, C } :: use\n\n  expose { B }\n}\n";
    let expected = "app :: package {\n  a { A as B, C } :: use\n  z :: use\n\n  expose { B }\n}\n";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn function_types_keep_their_arrow() {
    let src = "a :: package {\n  apply<T> :: (f: (T) -> T, x: T) -> T {\n    f(x)\n  }\n\n  expose { apply }\n}\n";
    let out = fmt(src);
    assert!(out.contains("(T) -> T"), "{out}");
    assert_stable(src);
}

#[test]
fn formats_export_before_api() {
    let src = "a :: package {\nf :: api (x: I64) -> I64 { x }\nS :: api struct {\n  n: I64\n}\n\n  expose { f }\n}\n";
    let expected = "a :: package {\n  f :: api (x: I64) -> I64 {\n    x\n  }\n\n  S :: api struct {\n    n: I64\n  }\n\n  expose { f }\n}\n";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn api_export_is_a_syntax_error() {
    let out = parse("a :: package {\napi export f :: () -> I64 { 1 }\n}\n");
    assert!(!out.diagnostics.is_empty());
}

#[test]
fn formats_array_types() {
    let src = "a :: package {\n  S :: struct {\n    xs: I64 [ 3 ]\n    m: Utf8[2]?\n  }\n}\n";
    let expected = "\
a :: package {
  S :: struct {
    xs: I64[3]
    m: Utf8[2]?
  }
}
";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn a_comment_before_the_final_package_brace_is_not_duplicated() {
    let src = "a :: package {\n // c\n}";
    let once = fmt_comments(src);
    assert_eq!(once, "a :: package {\n  // c\n}\n");
    assert_eq!(once.matches("// c").count(), 1, "{once}");
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn package_imports_stay_sorted_one_per_line() {
    let src = "a :: package {\n  c :: use\n  b { y } :: use\n}\n";
    let expected = "a :: package {\n  b { y } :: use\n  c :: use\n}\n";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn comments_inside_a_call_stay_on_their_argument() {
    let src = "\
a :: package {
  f :: () {
    expect.eq(
      // first
      1,
      // second
      1,
    )
  }
}
";
    let once = fmt_comments(src);
    assert_eq!(once, src);
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn comments_inside_a_parameter_list_stay_on_their_parameter() {
    let src = "\
a :: package {
  f :: (
    // first
    x: I64,
    // second
    y: I64,
  ) -> I64 {
    x + y
  }
}
";
    let once = fmt_comments(src);
    assert_eq!(once, src);
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn comments_inside_package_imports_stay_on_their_entry() {
    let src = "a :: package {\n  // first\n  b { y } :: use\n  // second\n  c { z } :: use\n}\n";
    let once = fmt_comments(src);
    assert_eq!(once, src);
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn a_blank_line_between_single_imports_is_kept() {
    let src = "c :: package {\n  b :: use\n\n  a :: use\n\n  X: I64 :: 1\n}\n";
    let expected = "c :: package {\n  b :: use\n\n  a :: use\n\n  X: I64 :: 1\n}\n";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn empty_function_test_and_control_bodies_are_compact() {
    let src = "\
a :: package {
  f :: () {}

  t :: test {}

  g :: (x: I64) {
    if x > 0 {} else {}
    for i in [1] {}
    while false {}
    h :: () => {}
    h()
  }
}
";
    assert_eq!(fmt(src), src);
    assert_stable(src);
}

#[test]
fn one_blank_line_between_statements_is_kept() {
    let src = "a :: package {\n  f :: () {\n    x :: 1\n\n\n    y :: 2\n  }\n}\n";
    let expected = "a :: package {\n  f :: () {\n    x :: 1\n\n    y :: 2\n  }\n}\n";
    let once = fmt_comments(src);
    assert_eq!(once, expected);
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn a_comment_on_the_line_after_a_statement_gains_no_blank_line() {
    let src = "\
a :: package {
  f :: () {
    x :: 1
    // c
    y :: 2
  }
}
";
    assert_eq!(fmt_comments(src), src);
}

#[test]
fn empty_struct_patterns_are_compact() {
    let src =
        "a :: package {\n  f :: (x: P) {\n    match x {\n      P { } => None\n    }\n  }\n}\n";
    let expected = "\
a :: package {
  f :: (x: P) {
    match x {
      P {} => None
    }
  }
}
";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn formats_new_handle_binding_test_and_destructuring_forms() {
    let src = "shop :: package {\n  Store :: api handle\n\n  LOOKUP :Map<Utf8,I64> :: map.empty()\n\n  MAX_AMOUNT :: 1_000_000\n\n  HANDLER :: (x: I64) => x + 1\n\n  f :: (p: Point) {\n    x :I64 :: 1\n    y := 2\n    Point { x2 as horizontal, y2 } :: p\n    Point { y2 } := p\n  }\n\n  formats_with_currency :: test {\n    expect.eq(1, 1)\n  }\n\n  expose { MAX_AMOUNT, Store }\n}\n";
    let expected = "shop :: package {\n  Store :: api handle\n\n  LOOKUP: Map<Utf8, I64> :: map.empty()\n\n  MAX_AMOUNT :: 1_000_000\n\n  HANDLER :: (x: I64) => x + 1\n\n  f :: (p: Point) {\n    x: I64 :: 1\n    y := 2\n    Point { x2 as horizontal, y2 } :: p\n    Point { y2 } := p\n  }\n\n  formats_with_currency :: test {\n    expect.eq(1, 1)\n  }\n\n  expose { MAX_AMOUNT, Store }\n}\n";
    assert_eq!(fmt(src), expected);
    assert_eq!(fmt(expected), expected);
}

#[test]
fn formats_handle_declarations_and_handle_bindings() {
    let src = "\nshop :: package {\n  Store :: api handle\n  Internal :: api handle\n  x :: handle\n  y :: handle\n\n  expose { Store, y }\n}\n";
    let expected = "shop :: package {\n  Store :: api handle\n\n  Internal :: api handle\n\n  x :: handle\n\n  y :: handle\n\n  expose { Store, y }\n}\n";
    assert_eq!(fmt(src), expected);
    assert_stable(expected);
}

#[test]
fn formats_import_v5_aliases_sources_exports_and_dependencies() {
    let src = "app :: package {\n  money as cash { Price as P } :: use \"wallet\"\n  money { Price as P } :: use \"wallet\"\n  post { Post, format as fmt } :: use \"blog\"\n  user :: use\n\n  expose { P }\n}\n";
    let expected = "app :: package {\n  user :: use\n  post { Post, format as fmt } :: use \"blog\"\n  money { Price as P } :: use \"wallet\"\n  money as cash { Price as P } :: use \"wallet\"\n\n  expose { P }\n}\n";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn multi_import_stays_one_sorted_line_and_item_order_is_preserved() {
    let src = "app :: package {\n  utf8 { len as text_len }, json { Value as JSONValue, parse as parse_json } :: use \"std\"\n  list as arr, dict as obj :: use \"std\"\n\n  expose { JSONValue }\n}\n";
    let expected = "app :: package {\n  dict as obj, list as arr :: use \"std\"\n  json { Value as JSONValue, parse as parse_json }, utf8 { len as text_len } :: use \"std\"\n\n  expose { JSONValue }\n}\n";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
    assert_eq!(fmt(expected), expected);
}

#[test]
fn multi_import_blank_line_subgroups_and_sorting_are_stable() {
    let src = "app :: package {\n  z, a :: use\n  b :: use\n\n  y as why { Y as Y2, x as ex } :: use \"ext\"\n  d, c :: use \"ext\"\n\n  expose { Y2 }\n}\n";
    let expected = "app :: package {\n  a, z :: use\n  b :: use\n\n  c, d :: use \"ext\"\n  y as why { Y as Y2, x as ex } :: use \"ext\"\n\n  expose { Y2 }\n}\n";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn multiline_multi_import_collapses_to_one_canonical_line() {
    let src = "app :: package {\n  utf8 { len as text_len },\n  json { Value as JSONValue, parse as parse_json } :: use \"std\"\n\n  X: I64 :: 1\n\n  expose { JSONValue }\n}\n";
    let expected = "app :: package {\n  json { Value as JSONValue, parse as parse_json }, utf8 { len as text_len } :: use \"std\"\n\n  X: I64 :: 1\n\n  expose { JSONValue }\n}\n";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn comment_before_a_multi_import_stays_before_the_line() {
    let src = "app :: package {\n  // imports\n  b, a :: use\n\n  X: I64 :: 1\n}\n";
    let expected = "app :: package {\n  // imports\n  a, b :: use\n\n  X: I64 :: 1\n}\n";
    assert_eq!(fmt_comments(src), expected);
    assert_eq!(fmt_comments(expected), expected);
}

#[test]
fn formatter_rejects_comments_inside_import_specs_and_items() {
    for src in [
        "a :: package {\n  list,\n  // between specs\n  map :: use\n}\n",
        "a :: package {\n  list { A,\n  // between items\n  B } :: use\n}\n",
    ] {
        let lexed = lt_syntax::tokenize_full(src);
        let out = parse(src);
        let error =
            lt_syntax::format_file_with_comments(&out.file, src, &lexed.comments).unwrap_err();
        assert!(
            error.message.contains("comments inside an import"),
            "{error:?}"
        );
    }
    let inline = "a :: package {\n  list, // between specs\n  map :: use\n}\n";
    let lexed = lt_syntax::tokenize_full(inline);
    let out = parse(inline);
    let error =
        lt_syntax::format_file_with_comments(&out.file, inline, &lexed.comments).unwrap_err();
    assert!(
        error.message.contains("inline comments are not allowed"),
        "{error:?}"
    );
}

#[test]
fn trailing_comments_in_calls_and_empty_calls_are_preserved() {
    let src = "\
a :: package {
  f :: () {
    g(
      1,
      // tail
    )
    g(
      // no args
    )
  }
}
";
    let once = fmt_comments(src);
    assert_eq!(once, src);
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn comments_inside_list_and_dict_literals_stay_inside_them() {
    let src = "\
a :: package {
  f :: () {
    xs :: [
      // first
      1,
      // tail
    ]
    d :: [
      // key comment
      \"a\": 1,
      // dict tail
    ]
  }
}
";
    let once = fmt_comments(src);
    assert_eq!(once, src);
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn trailing_parameter_comments_stay_before_the_closing_paren() {
    let src = "\
a :: package {
  f :: (
    x: I64,
    // trailing parameter
  ) -> I64 {
    x
  }

  g :: () -> I64 {
    h((x: I64,
      // trailing lambda parameter
    ) => x)
  }
}
";
    let once = fmt_comments(src);
    assert!(once.contains("// trailing parameter"), "{once}");
    let fn_part = once.split("  g ::").next().unwrap_or("");
    assert!(
        fn_part.contains("// trailing parameter\n  ) -> I64"),
        "{once}"
    );
    assert!(once.contains("// trailing lambda parameter"), "{once}");
    let body_start = once.find("{\n    x\n  }").expect("function body");
    assert!(
        fn_part.find("// trailing parameter").unwrap() < body_start,
        "{once}"
    );
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn comments_in_handle_declarations_are_preserved() {
    let src =
        "shop :: package {\n  Store ::\n    // why\n    api handle\n\n  expose { Store }\n}\n";
    let once = fmt_comments(src);
    assert_eq!(once, src);
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn keyword_paths_and_fn_named_types_format_cleanly() {
    let src = "\
a :: package {
  fn :: struct {
    x: p.from
  }

  f :: (v: fn) -> fn {
    p.from { x } :: v2
    <pkg.from />
  }
}
";
    let once = fmt(src);
    assert_eq!(once, src);
    assert_stable(src);
}

#[test]
fn comment_inside_a_list_argument_is_not_deleted() {
    let src = "a :: package {\n  f :: () {\n    g([\n      // item\n      1,\n    ])\n  }\n}\n";
    let once = fmt_comments(src);
    let open = once.find('[').expect("list opener");
    let item = once.find("// item").expect("list comment");
    let one = once.find("1,").expect("list item");
    let close = once.find(']').expect("list closer");
    assert!(open < item && item < one && one < close, "{once}");
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn comments_after_lambda_arrow_stay_before_the_body() {
    let src = "\
a :: package {
  f :: () -> (I64) -> I64 {
    (x: I64) =>
      // why
      x
  }
}
";
    let once = fmt_comments(src);
    assert!(once.contains("=>\n      // why\n      x"), "{once}");
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn formats_native_package_bodyless_items() {
    let src = "fs :: native {\n    MAX_PATH:I64\n    read :: (path:Utf8)->Result<Utf8, IoError>\n  close :: ()\n    low ::() -> Unit\n\n  expose { MAX_PATH, close, low, read }\n}\n";
    let expected = "fs :: native {\n  MAX_PATH: I64\n\n  read :: (path: Utf8) -> Result<Utf8, IoError>\n\n  close :: ()\n\n  low :: () -> Unit\n\n  expose { MAX_PATH, close, low, read }\n}\n";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn native_and_normal_packages_round_trip_together() {
    let src = "util :: package {\n  twice :: (x: I64) -> I64 {\n    x * 2\n  }\n\n  expose { twice }\n}\n\nfs :: native {\n  util :: use\n\n  IoError :: enum {\n    NotFound\n  }\n\n  read :: (path: Utf8) -> Result<Utf8, IoError>\n\n  expose { IoError, read }\n}\n";
    assert_eq!(fmt(src), src);
    assert_stable(src);
}

#[test]
fn native_comments_are_preserved() {
    let src = "fs :: native {\n  // constant\n  MAX_PATH: I64\n\n  // reads a file\n  read :: (\n    // path to read\n    path: Utf8,\n  ) -> Utf8\n\n  expose { MAX_PATH, read }\n}\n";
    let out = fmt_comments(src);
    assert!(out.contains("// constant"), "{out}");
    assert!(out.contains("// reads a file"), "{out}");
    assert!(out.contains("// path to read"), "{out}");
    let twice = fmt_comments(&out);
    assert_eq!(out, twice, "comment formatting is not idempotent");
}

#[test]
fn formats_abi_marker_canonically_and_idempotently() {
    let src = "a :: package {\n  S :: api abi struct {\n    n: I64\n  }\n\n  E :: api abi enum {\n    A\n  }\n\n  H :: api abi handle\n\n  f :: api abi (x: I64) -> I64 {\n    x\n  }\n\n  expose { H, S }\n}\n";
    assert_eq!(fmt(src), src);
    assert_stable(src);
}

#[test]
fn abi_formatting_never_prints_a_boundary_mode() {
    let out =
        parse("a :: package {\n  f :: api(convert) abi () -> I64 { 1 }\n\n  expose { f }\n}\n");
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.message.contains("cannot be combined with `abi`")));
    let formatted = lt_syntax::format_file(&out.file);
    assert!(
        formatted.contains("f :: api abi") && formatted.contains("expose { f }"),
        "expected canonical abi header, got:\n{formatted}"
    );
    assert!(!formatted.contains("convert"), "{formatted}");
}

#[test]
fn radix_spelling_and_trailing_use_comma_format_canonically() {
    let src = "a :: package {\n  list { List, } :: use \"std\"\n  f :: () -> I64 {\n    0xFF + 0b1010 + 0o17\n  }\n\n  expose { f }\n}\n";
    let expected = "a :: package {\n  list { List } :: use \"std\"\n\n  f :: () -> I64 {\n    0xFF + 0b1010 + 0o17\n  }\n\n  expose { f }\n}\n";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn bitwise_precedence_parenthesizes_only_when_needed() {
    let src = "a :: package {\n  f :: (x: I64, y: I64) -> Bool {\n    x & y == 0\n  }\n}\n";
    assert_eq!(fmt(src), src);
    assert_stable(src);
}

#[test]
fn bytes_literals_format_canonically_and_idempotently() {
    let src = r#"a :: package {
  B :: b"\x41\n\xff"
}
"#;
    let expected = r#"a :: package {
  B :: b"A\n\xff"
}
"#;
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn nested_struct_destructuring_formats_canonically() {
    let src = "a :: package {\n  f :: (t: Tagged) {\n    Tagged { point: Point { x as px, y }, label } :: t\n  }\n}\n";
    assert_eq!(fmt(src), src);
    assert_stable(src);
}
