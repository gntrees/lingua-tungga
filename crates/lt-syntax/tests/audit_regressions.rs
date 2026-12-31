use lt_syntax::{format_file, parse, tokenize, Diagnostic, Span};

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
  export f :: (g: (I64) -> I64, total: I64) -> I64 {
    g((x) => {
      total = total + x
      -x
    })
    0
  }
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
  export f :: (x: I64) requires x >= 0 { x }
  ghost :: spec (x: I64) requires x >= 0 { x >= 0 }
}
"#;
    let file = parse_clean(src);
    let package = &file.packages[0];
    let functions: Vec<&lt_syntax::ast::FnDecl> = package
        .items
        .iter()
        .filter_map(|item| match item {
            lt_syntax::ast::PackageItem::Fn(decl) => Some(decl),
            _ => None,
        })
        .collect();
    assert!(
        functions.iter().any(|decl| decl.name == "f" && !decl.clauses.is_empty()),
        "f did not parse as a procedure with clauses: {functions:#?}"
    );
    assert!(
        functions.iter().any(|decl| decl.name == "ghost" && decl.ghost),
        "ghost helper did not parse as a spec function: {functions:#?}"
    );
}

#[test]
fn refine_declaration_allows_where_on_a_following_line() {
    let src = "p :: package {\n  Month :: refine U8\n    where self >= 1\n}\n";
    let file = parse_clean(src);
    let is_refine = file.packages[0].items.iter().any(|item| {
        matches!(item, lt_syntax::ast::PackageItem::Refine(decl) if decl.name == "Month")
    });
    assert!(is_refine, "expected Month to parse as a refine declaration");
}

#[test]
fn import_items_and_destructuring_aliases_reject_active_keywords() {
    let import = parse("p :: package {\n  pkg { match } :: import\n}\n");
    assert!(
        import
            .diagnostics
            .iter()
            .any(|diag| diag.message.contains("`match` is a keyword")),
        "import item should reject active keyword: {:#?}",
        import.diagnostics
    );

    let destructure = parse(
        "p :: package {\n  export P :: struct { x: I64 }\n  export f :: (p: P) -> I64 {\n    P { x as match } :: p\n    x\n  }\n}\n",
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
fn jsx_lookahead_ignores_comments_and_template_braces_in_attribute_values() {
    let src = r#"p :: package {
  export f :: (g: (I64) -> I64, x: I64) -> Element {
    g(1)
    <A value={x /* } */} label={`}`} />
  }
}
"#;
    let file = parse_clean(src);
    assert!(!file.packages[0].items.is_empty());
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
