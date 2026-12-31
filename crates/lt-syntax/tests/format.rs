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
        "users :: package {\n      export User :: struct {\n  name: Utf8\n  age:I64\n  }\n  export greet :: (u: User)->Utf8{`Hi ${u.name}`}\n}\n";
    let expected = "\
users :: package {
  export User :: struct {
    name: Utf8
    age: I64
  }

  export greet :: (u: User) -> Utf8 {
    `Hi ${u.name}`
  }
}
";
    assert_eq!(fmt(src), expected);
}

#[test]
fn formats_enum_compactly() {
    let src = "a :: package {\nexport Role :: enum {\nAdmin\n\n\nMember(I64)\n Guest\n}\n}\n";
    let expected = "\
a :: package {
  export Role :: enum {
    Admin
    Member(I64)
    Guest
  }
}
";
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
    let src = "c :: package {\n  b :: import\n  a { A } :: import\n\n  z :: import\n  y :: import\n\n  X: I64 :: 1\n}\n";
    let expected = "\
c :: package {
  a { A } :: import
  b :: import

  y :: import
  z :: import

  X: I64 :: 1
}
";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn import_groups_are_removed_and_subgroups_sorted() {
    let src = "c :: package {\n  b { M } :: import \"./m.lt\"\n  a :: import \"./a.lt\"\n\n  X: I64 :: 1\n}\n";
    let expected = "\
c :: package {
  a :: import \"./a.lt\"
  b { M } :: import \"./m.lt\"

  X: I64 :: 1
}
";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn keyword_names_round_trip() {
    let src = "\
keys :: package {
  export Range :: struct {
    from: I64
  }

  export from :: (r: Range) -> I64 {
    Range(from: r.from)
  }
}
";
    assert_eq!(fmt(src), src);
    assert_stable(src);
}

#[test]
fn dict_literals_round_trip() {
    let src = "a :: package {\n  export f :: () -> Dict<I64> {\n    [\"b\": 2, \"a\": 1]\n  }\n}\n";
    assert_eq!(fmt(src), src);
    assert_stable(src);
    let empty = "a :: package {\n  export f :: () -> Dict<I64> {\n    [:]\n  }\n}\n";
    assert_eq!(fmt(empty), empty);
    assert_stable(empty);
}

#[test]
fn comments_above_package_imports_stay_above_them() {
    let src = "\
// header
c :: package {
  // imports
  b :: import
  a :: import

  X: I64 :: 1
}
";
    let expected = "\
// header
c :: package {
  a :: import
  // imports
  b :: import

  X: I64 :: 1
}
";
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
models { User } :: import "./models/user"

export check :: (u: User) -> Result<User, Utf8> {
  if u.age < 0 {
    return Err("age must be >= 0")
  }
  if u.name.len() == 0 {
    return Err("name required")
  }
  Ok(u)
}

export check_all :: (users: List<User>) -> Result<List<User>, Utf8> {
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
    let src = "\
// file header

// the package
a :: package {
  b :: import

  // a struct
  A :: struct {
    // a member
    x: I64
  }

  // a function
  export f :: (a: A) -> I64 {
    // body comment
    a.x
  }
}
";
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
    let src = "app :: package {\n  z :: import\n  a { export A as B, C } :: import\n}\n";
    let expected = "\
app :: package {
  a { export A as B, C } :: import
  z :: import
}
";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn function_types_keep_their_arrow() {
    let src = "a :: package {\n  export apply<T> :: (f: (T) -> T, x: T) -> T {\n    f(x)\n  }\n}\n";
    let out = fmt(src);
    assert!(out.contains("(T) -> T"), "{out}");
    assert_stable(src);
}

#[test]
fn formats_export_before_api() {
    let src = "a :: package {\nexport api f :: (x: I64) -> I64 { x }\napi S :: struct {\n  n: I64\n}\n}\n";
    let expected = "\
a :: package {
  export f :: api (x: I64) -> I64 {
    x
  }

  S :: api struct {
    n: I64
  }
}
";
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
    let src = "\
a :: package {
  c :: import
  b { y } :: import
}
";
    let expected = "\
a :: package {
  b { y } :: import
  c :: import
}
";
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
    let src = "\
a :: package {
  // first
  b { y } :: import
  // second
  c { z } :: import
}
";
    let once = fmt_comments(src);
    assert_eq!(once, src);
    assert_eq!(once, fmt_comments(&once));
}

#[test]
fn a_blank_line_between_single_imports_is_kept() {
    let src = "c :: package {\n  b :: import\n\n  a :: import\n\n  X: I64 :: 1\n}\n";
    let expected = "\
c :: package {
  b :: import

  a :: import

  X: I64 :: 1
}
";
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
    let src = "\
shop :: package {
  export api Store :: handle

  LOOKUP :Map<Utf8,I64> :: map.empty()

  export MAX_AMOUNT :: 1_000_000

  HANDLER :: (x: I64) => x + 1

  f :: (p: Point) {
    x :I64 :: 1
    y := 2
    Point { x2 as horizontal, y2 } :: p
    Point { y2 } := p
  }

  formats_with_currency :: test {
    expect.eq(1, 1)
  }
}
";
    let expected = "\
shop :: package {
  export Store :: api handle

  LOOKUP: Map<Utf8, I64> :: map.empty()

  export MAX_AMOUNT :: 1_000_000

  HANDLER :: (x: I64) => x + 1

  f :: (p: Point) {
    x: I64 :: 1
    y := 2
    Point { x2 as horizontal, y2 } :: p
    Point { y2 } := p
  }

  formats_with_currency :: test {
    expect.eq(1, 1)
  }
}
";
    assert_eq!(fmt(src), expected);
    assert_eq!(fmt(expected), expected);
}

#[test]
fn formats_handle_declarations_and_handle_bindings() {
    let src = "\nshop :: package {\n  export api Store :: handle\n  api Internal :: handle\n  x :: handle\n  export y :: handle\n}\n";
    let expected = "\
shop :: package {
  export Store :: api handle

  Internal :: api handle

  x :: handle

  export y :: handle
}
";
    assert_eq!(fmt(src), expected);
    assert_stable(expected);
}

#[test]
fn formats_import_v5_aliases_sources_exports_and_dependencies() {
    let src = "\
app :: package {
  money as cash { Price as P } :: import \"wallet\"
  money { export Price as P } :: import \"wallet\"
  post { Post, format as fmt } :: import \"blog\"
  user :: import
}
";
    let expected = "\
app :: package {
  user :: import
  post { Post, format as fmt } :: import \"blog\"
  money { export Price as P } :: import \"wallet\"
  money as cash { Price as P } :: import \"wallet\"
}
";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn multi_import_stays_one_sorted_line_and_item_order_is_preserved() {
    let src = "\
app :: package {
  utf8 { len as text_len }, json { export Value as JSONValue, parse as parse_json } :: import \"std\"
  list as arr, dict as obj :: import \"std\"
}
";
    let expected = "\
app :: package {
  dict as obj, list as arr :: import \"std\"
  json { export Value as JSONValue, parse as parse_json }, utf8 { len as text_len } :: import \"std\"
}
";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
    assert_eq!(fmt(expected), expected);
}

#[test]
fn multi_import_blank_line_subgroups_and_sorting_are_stable() {
    let src = "\
app :: package {
  z, a :: import
  b :: import

  y as why { export Y as Y2, x as ex } :: import \"ext\"
  d, c :: import \"ext\"
}
";
    let expected = "\
app :: package {
  a, z :: import
  b :: import

  c, d :: import \"ext\"
  y as why { export Y as Y2, x as ex } :: import \"ext\"
}
";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn multiline_multi_import_collapses_to_one_canonical_line() {
    let src = "\
app :: package {
  utf8 { len as text_len },
  json { export Value as JSONValue, parse as parse_json } :: import \"std\"

  X: I64 :: 1
}
";
    let expected = "\
app :: package {
  json { export Value as JSONValue, parse as parse_json }, utf8 { len as text_len } :: import \"std\"

  X: I64 :: 1
}
";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn comment_before_a_multi_import_stays_before_the_line() {
    let src = "\
app :: package {
  // imports
  b, a :: import

  X: I64 :: 1
}
";
    let expected = "\
app :: package {
  // imports
  a, b :: import

  X: I64 :: 1
}
";
    assert_eq!(fmt_comments(src), expected);
    assert_eq!(fmt_comments(expected), expected);
}

#[test]
fn formatter_rejects_comments_inside_import_specs_and_items() {
    for src in [
        "a :: package {\n  list, // between specs\n  map :: import\n}\n",
        "a :: package {\n  list { A, // between items\n  B } :: import\n}\n",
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
    let src = "\
shop :: package {
  export Store ::
    // why
    api handle
}
";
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
    let src = "\
fs :: native {
    export MAX_PATH:I64
    export read :: (path:Utf8)->Result<Utf8, IoError>
  export close :: ()
    export low::() -> Unit
}
";
    let expected = "\
fs :: native {
  export MAX_PATH: I64

  export read :: (path: Utf8) -> Result<Utf8, IoError>

  export close :: ()

  export low :: () -> Unit
}
";
    assert_eq!(fmt(src), expected);
    assert_stable(src);
}

#[test]
fn native_and_normal_packages_round_trip_together() {
    let src = "\
util :: package {
  export twice :: (x: I64) -> I64 {
    x * 2
  }
}

fs :: native {
  util :: import

  export IoError :: enum {
    NotFound
  }

  export read :: (path: Utf8) -> Result<Utf8, IoError>
}
";
    assert_eq!(fmt(src), src);
    assert_stable(src);
}

#[test]
fn native_comments_are_preserved() {
    let src = "\
fs :: native {
  // constant
  export MAX_PATH: I64

  // reads a file
  export read :: (
    // path to read
    path: Utf8,
  ) -> Utf8
}
";
    let out = fmt_comments(src);
    assert!(out.contains("// constant"), "{out}");
    assert!(out.contains("// reads a file"), "{out}");
    assert!(out.contains("// path to read"), "{out}");
    let twice = fmt_comments(&out);
    assert_eq!(out, twice, "comment formatting is not idempotent");
}

#[test]
fn formats_abi_marker_canonically_and_idempotently() {
    let src = "\
a :: package {
  export S :: api abi struct {
    n: I64
  }

  E :: api abi enum {
    A
  }

  export H :: api abi handle

  f :: api abi (x: I64) -> I64 {
    x
  }
}
";
    assert_eq!(fmt(src), src);
    assert_stable(src);
}

#[test]
fn abi_formatting_never_prints_a_boundary_mode() {
    let out = parse("a :: package {\n  export api(convert) abi f :: () -> I64 { 1 }\n}\n");
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.message.contains("cannot be combined with `abi`")));
    let formatted = lt_syntax::format_file(&out.file);
    assert!(
        formatted.contains("export f :: api abi"),
        "expected canonical abi header, got:\n{formatted}"
    );
    assert!(!formatted.contains("convert"), "{formatted}");
}
