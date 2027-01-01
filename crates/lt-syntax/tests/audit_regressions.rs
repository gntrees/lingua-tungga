use lt_syntax::{
    format_file, format_file_with_comments, parse, tokenize, tokenize_full, Diagnostic, Span,
};

fn parse_clean(src: &str) -> lt_syntax::ast::File {
    let out = parse(src);
    assert!(
        out.diagnostics.is_empty(),
        "unexpected diagnostics: {:#?}",
        out.diagnostics
    );
    out.file
}

#[test]
fn block_inside_delimiters_keeps_its_own_statement_boundaries() {
    let src = r#"p :: package {
  f :: (g: (I64) -> I64, total: I64) -> I64 {
    g((x) => {
      total = total + x
      -x
    })
    0
  }

  expose { f }
}
"#;
    let file = parse_clean(src);
    let rendered = format_file(&file);
    assert!(
        rendered.lines().any(|line| line.trim() == "-x"),
        "second statement was swallowed:\n{rendered}"
    );
}

#[test]
fn procedures_with_clauses_and_no_return_type_are_recognized() {
    let src = r#"p :: package {
  f :: (x: I64) requires x >= 0 { x }
  ghost :: spec (x: I64) requires x >= 0 { x >= 0 }

  expose { f }
}
"#;
    let rendered = format_file(&parse_clean(src));
    assert!(
        rendered.contains("f :: (x: I64)\n    requires x >= 0\n  {\n    x\n  }\n"),
        "f was not formatted as a procedure with clauses:\n{rendered}"
    );
    assert!(
        rendered.contains("ghost :: spec (x: I64)\n    requires x >= 0\n  {\n    x >= 0\n  }"),
        "ghost helper was not formatted as a spec procedure:\n{rendered}"
    );
}

#[test]
fn refine_declaration_allows_where_on_a_following_line() {
    let src = "p :: package {\n  Month :: refine U8\n    where self >= 1\n}\n";
    let rendered = format_file(&parse_clean(src));
    assert!(
        rendered.contains("Month :: refine U8 where self >= 1"),
        "Month did not parse as a refine declaration:\n{rendered}"
    );
}

#[test]
fn import_items_and_destructuring_aliases_reject_active_keywords() {
    let import = parse("p :: package {\n  pkg { match } :: use\n}\n");
    assert!(
        import
            .diagnostics
            .iter()
            .any(|diag| diag.message.contains("`match` is a keyword")),
        "import item should reject active keyword: {:#?}",
        import.diagnostics
    );

    let destructure = parse(
        "p :: package {\n  P :: struct { x: I64 }\n  f :: (p: P) -> I64 {\n    P { x as match } :: p\n    x\n  }\n\n  expose { P, f }\n}\n",
    );
    assert!(
        destructure
            .diagnostics
            .iter()
            .any(|diag| diag.message.contains("`match` is a keyword")),
        "destructuring alias should reject active keyword: {:#?}",
        destructure.diagnostics
    );
}

#[test]
fn keyword_named_std_expect_imports_are_allowed() {
    let src = r#"p :: package {
  expect { true as check_true, false as check_false } :: use "std"
}
"#;
    let out = parse(src);
    assert!(
        out.diagnostics.is_empty(),
        "keyword-named std expect imports were rejected: {:#?}",
        out.diagnostics
    );
    let rendered = format_file(&out.file);
    assert!(
        rendered.contains("expect { true as check_true, false as check_false } :: use \"std\""),
        "import items were not formatted as source names:\n{rendered}"
    );
}

#[test]
fn jsx_lookahead_ignores_comments_and_template_braces_in_attribute_values() {
    let src = r#"p :: package {
  f :: (g: (I64) -> I64, x: I64) -> Element {
    g(1)
    <A
      value={
        x
        /* } */
      }
      label={`}`}
    />
  }

  expose { f }
}
"#;
    let rendered = format_file(&parse_clean(src));
    assert!(
        rendered.contains("    g(1)\n    <A value={x} label={`}`} />"),
        "JSX attributes with comments/template braces were not parsed:\n{rendered}"
    );
}

#[test]
fn invalid_escape_diagnostic_points_at_the_escape_character() {
    let src = r#"p :: package { A :: "\q" }"#;
    let (_, errors) = tokenize(src);
    let error = errors.first().expect("invalid escape diagnostic");
    let offset = src.find('q').expect("q offset");
    assert_eq!(error.span.start, offset, "diagnostic: {error:#?}");
    assert_eq!(
        error.col,
        src[..offset].chars().count() as u32 + 1,
        "diagnostic: {error:#?}"
    );
}

#[test]
fn diagnostic_caret_width_counts_characters_not_bytes() {
    let diag = Diagnostic::error("bad", Span::new(0, 2), 1, 1);
    let rendered = diag.render("x.lt", "éx");
    assert!(
        rendered.ends_with("| ^"),
        "multibyte token rendered wrong caret width:\n{rendered}"
    );
}

fn fmt_comments(src: &str) -> String {
    let lexed = tokenize_full(src);
    assert!(lexed.errors.is_empty(), "{:#?}", lexed.errors);
    let out = parse(src);
    assert!(out.diagnostics.is_empty(), "{:#?}", out.diagnostics);
    format_file_with_comments(&out.file, src, &lexed.comments)
        .unwrap_or_else(|error| panic!("{} at {}:{}", error.message, error.line, error.col))
}

#[test]
fn function_header_comments_are_preserved_before_the_body() {
    let src = "p :: package {\n  f :: () -> I64\n    // header note\n  {\n    1\n  }\n\n  expose { f }\n}\n";
    let out = fmt_comments(src);
    let comment = out.find("// header note").expect("header comment was lost");
    let body = out.find("\n    1\n").expect("body statement");
    assert!(comment < body, "comment moved past the body:\n{out}");

    let native = "fs :: native {\n  read :: (p: Utf8)\n    // note\n    -> Utf8\n}\n";
    let out = fmt_comments(native);
    assert!(
        out.contains("// note"),
        "native header comment was lost:\n{out}"
    );
    assert_eq!(
        out,
        fmt_comments(&out),
        "comment formatting is not idempotent"
    );
}
