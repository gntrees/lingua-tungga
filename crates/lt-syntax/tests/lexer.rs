use lt_syntax::{tokenize, TokenKind};

fn kinds(src: &str) -> Vec<TokenKind> {
    let (tokens, errors) = tokenize(src);
    assert!(errors.is_empty(), "unexpected lex errors: {errors:#?}");
    tokens
        .into_iter()
        .map(|t| t.kind)
        .filter(|k| *k != TokenKind::Eof)
        .collect()
}

fn text(s: &str) -> TokenKind {
    TokenKind::TemplateText(s.to_string())
}

#[test]
fn integers_with_separators() {
    assert_eq!(kinds("1 1_000_000 42"), vec![TokenKind::Int; 3]);
}

#[test]
fn decimal_literals() {
    for src in ["3.14", "1.0", "0.0", "1_000.50", "123_456.789_012"] {
        assert_eq!(kinds(src), vec![TokenKind::Decimal], "{src}");
    }
    assert_eq!(
        kinds("1.5 + 2.25"),
        vec![TokenKind::Decimal, TokenKind::Plus, TokenKind::Decimal]
    );
    // `1.` is not a decimal literal: the dot is field access.
    assert_eq!(
        kinds("1 .x"),
        vec![TokenKind::Int, TokenKind::Dot, TokenKind::Ident("x".into())]
    );
    assert_eq!(kinds("1."), vec![TokenKind::Int, TokenKind::Dot]);
    // `.5` is a dot followed by an integer, not a decimal literal.
    assert_eq!(kinds(".5"), vec![TokenKind::Dot, TokenKind::Int]);
}

#[test]
fn decimal_exponent_notation_is_rejected() {
    for src in ["1.0e10", "2.5E-3", "3.14e2", "1.0e", "1.0E+"] {
        let (tokens, errors) = tokenize(src);
        assert_eq!(errors.len(), 1, "{src}: {errors:#?}");
        assert!(
            errors[0]
                .message
                .contains("exponent notation is not allowed for Decimal literals"),
            "{src}: {:?}",
            errors[0]
        );
        assert_eq!(tokens[0].kind, TokenKind::Decimal, "{src}");
    }
}

#[test]
fn decimal_trailing_underscore_is_rejected() {
    for src in ["1.5_", "1_.5", "1.5__"] {
        let (_, errors) = tokenize(src);
        assert_eq!(errors.len(), 1, "{src}: {errors:#?}");
        assert!(
            errors[0].message.contains("may not end with `_`"),
            "{src}: {:?}",
            errors[0]
        );
    }
    let (_, errors) = tokenize("1_");
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(
        errors[0].message.contains("may not end with `_`"),
        "{:?}",
        errors[0]
    );
}

#[test]
fn punctuation_and_arrows() {
    assert_eq!(
        kinds("-> => == != ! <= >= < > && || ? . , : :: := = + - * / %"),
        vec![
            TokenKind::Arrow,
            TokenKind::FatArrow,
            TokenKind::EqEq,
            TokenKind::BangEq,
            TokenKind::Bang,
            TokenKind::LtEq,
            TokenKind::GtEq,
            TokenKind::Lt,
            TokenKind::Gt,
            TokenKind::AmpAmp,
            TokenKind::PipePipe,
            TokenKind::Question,
            TokenKind::Dot,
            TokenKind::Comma,
            TokenKind::Colon,
            TokenKind::ColonColon,
            TokenKind::ColonEq,
            TokenKind::Eq,
            TokenKind::Plus,
            TokenKind::Minus,
            TokenKind::Star,
            TokenKind::Slash,
            TokenKind::Percent,
        ]
    );
}

#[test]
fn keywords() {
    assert_eq!(
        kinds("package test enum return if else for in while match use expose api abi true false None"),
        vec![
            TokenKind::Package,
            TokenKind::Test,
            TokenKind::Enum,
            TokenKind::Return,
            TokenKind::If,
            TokenKind::Else,
            TokenKind::For,
            TokenKind::In,
            TokenKind::While,
            TokenKind::Match,
            TokenKind::Use,
            TokenKind::Expose,
            TokenKind::Api,
            TokenKind::Abi,
            TokenKind::True,
            TokenKind::False,
            TokenKind::NoneKw,
        ]
    );
}

#[test]
fn freed_keywords_are_ordinary_identifiers() {
    assert_eq!(
        kinds("let fn mut as class pub static self from import export"),
        vec![
            TokenKind::Ident("let".into()),
            TokenKind::Ident("fn".into()),
            TokenKind::Ident("mut".into()),
            TokenKind::Ident("as".into()),
            TokenKind::Ident("class".into()),
            TokenKind::Ident("pub".into()),
            TokenKind::Ident("static".into()),
            TokenKind::Ident("self".into()),
            TokenKind::Ident("from".into()),
            TokenKind::Ident("import".into()),
            TokenKind::Ident("export".into()),
        ]
    );
}

#[test]
fn identifiers_are_not_keywords_by_prefix() {
    assert_eq!(
        kinds("publisher classy _x _"),
        vec![
            TokenKind::Ident("publisher".into()),
            TokenKind::Ident("classy".into()),
            TokenKind::Ident("_x".into()),
            TokenKind::Underscore,
        ]
    );
}

#[test]
fn string_escapes() {
    assert_eq!(
        kinds(r#""a\nb\t\\\"\`\$\u{1F600}""#),
        vec![TokenKind::Str("a\nb\t\\\"`$😀".into())]
    );
}

#[test]
fn comments_are_skipped() {
    assert_eq!(
        kinds("// line\nx :: 1\n/* standalone */\n+ 2"),
        vec![
            TokenKind::Ident("x".into()),
            TokenKind::ColonColon,
            TokenKind::Int,
            TokenKind::Plus,
            TokenKind::Int,
        ]
    );
}

#[test]
fn inline_comments_are_rejected_and_standalone_comments_are_allowed() {
    for src in [
        "x :: 1 // trailing",
        "x :: 1 /* inline */ + 2",
        "a /*\n*/ <b",
        "/*\n*/ x",
        "a /* c1 */ /* c2 */ b",
    ] {
        let (_, errors) = tokenize(src);
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("inline comments are not allowed")),
            "expected inline comment error for {src:?}, got {errors:#?}"
        );
    }
    for src in [
        "// line\nx :: 1",
        "/* standalone */\nx :: 1",
        "x :: 1\n/* c1 */ /* c2 */\n",
        "x :: 1\n/*\nmulti\n*/\n",
    ] {
        let (_, errors) = tokenize(src);
        assert!(errors.is_empty(), "{src:?}: {errors:#?}");
    }
    let many = (0..600).map(|_| "/* c */").collect::<Vec<_>>().join(" ");
    let started = std::time::Instant::now();
    let (_, errors) = tokenize(&many);
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(
        started.elapsed().as_secs_f64() < 2.0,
        "many comments on one line took {:?}",
        started.elapsed()
    );
    let many_lines = "x :: 1 // c\n".repeat(2000);
    let started = std::time::Instant::now();
    let (_, errors) = tokenize(&many_lines);
    assert_eq!(errors.len(), 2000);
    assert!(
        started.elapsed().as_secs_f64() < 1.0,
        "many inline comments took {:?}",
        started.elapsed()
    );
    let many_inline = format!("{}x", "a /* c */ + ".repeat(600));
    let started = std::time::Instant::now();
    let (_, errors) = tokenize(&many_inline);
    assert_eq!(errors.len(), 600);
    assert!(
        started.elapsed().as_secs_f64() < 1.0,
        "many inline block comments took {:?}",
        started.elapsed()
    );
}

#[test]
fn empty_template() {
    assert_eq!(
        kinds("``"),
        vec![TokenKind::TemplateStart, TokenKind::TemplateEnd]
    );
}

#[test]
fn template_with_interpolation() {
    assert_eq!(
        kinds("`a ${x} b`"),
        vec![
            TokenKind::TemplateStart,
            text("a "),
            TokenKind::InterpStart,
            TokenKind::Ident("x".into()),
            TokenKind::InterpEnd,
            text(" b"),
            TokenKind::TemplateEnd,
        ]
    );
}

#[test]
fn nested_template() {
    assert_eq!(
        kinds("`a ${`b ${x}` } c`"),
        vec![
            TokenKind::TemplateStart,
            text("a "),
            TokenKind::InterpStart,
            TokenKind::TemplateStart,
            text("b "),
            TokenKind::InterpStart,
            TokenKind::Ident("x".into()),
            TokenKind::InterpEnd,
            TokenKind::TemplateEnd,
            TokenKind::InterpEnd,
            text(" c"),
            TokenKind::TemplateEnd,
        ]
    );
}

#[test]
fn template_escaped_dollar_is_text() {
    assert_eq!(
        kinds(r#"`cost: \${x}`"#),
        vec![
            TokenKind::TemplateStart,
            text("cost: ${x}"),
            TokenKind::TemplateEnd,
        ]
    );
}

#[test]
fn tagged_template() {
    assert_eq!(
        kinds("Sql.query`id=${id}`"),
        vec![
            TokenKind::Ident("Sql".into()),
            TokenKind::Dot,
            TokenKind::Ident("query".into()),
            TokenKind::TemplateStart,
            text("id="),
            TokenKind::InterpStart,
            TokenKind::Ident("id".into()),
            TokenKind::InterpEnd,
            TokenKind::TemplateEnd,
        ]
    );
}

#[test]
fn jsx_self_closing() {
    assert_eq!(
        kinds(r#"e :: <Element tag="div" />"#),
        vec![
            TokenKind::Ident("e".into()),
            TokenKind::ColonColon,
            TokenKind::JsxTagOpen,
            TokenKind::Ident("Element".into()),
            TokenKind::Ident("tag".into()),
            TokenKind::Eq,
            TokenKind::Str("div".into()),
            TokenKind::JsxTagSelfClose,
        ]
    );
}

#[test]
fn jsx_with_expression_child() {
    assert_eq!(
        kinds("e :: <Element tag=\"div\">{x}</Element>"),
        vec![
            TokenKind::Ident("e".into()),
            TokenKind::ColonColon,
            TokenKind::JsxTagOpen,
            TokenKind::Ident("Element".into()),
            TokenKind::Ident("tag".into()),
            TokenKind::Eq,
            TokenKind::Str("div".into()),
            TokenKind::JsxTagEnd,
            TokenKind::LBrace,
            TokenKind::Ident("x".into()),
            TokenKind::RBrace,
            TokenKind::JsxTagCloseOpen,
            TokenKind::Ident("Element".into()),
            TokenKind::JsxTagEnd,
        ]
    );
}

#[test]
fn jsx_text_child_and_nesting() {
    assert_eq!(
        kinds("x = <A>hello<B/></A>"),
        vec![
            TokenKind::Ident("x".into()),
            TokenKind::Eq,
            TokenKind::JsxTagOpen,
            TokenKind::Ident("A".into()),
            TokenKind::JsxTagEnd,
            TokenKind::JsxText("hello".into()),
            TokenKind::JsxTagOpen,
            TokenKind::Ident("B".into()),
            TokenKind::JsxTagSelfClose,
            TokenKind::JsxTagCloseOpen,
            TokenKind::Ident("A".into()),
            TokenKind::JsxTagEnd,
        ]
    );
}

#[test]
fn generic_arguments_are_not_jsx() {
    assert_eq!(
        kinds("x: List<I64> :: y"),
        vec![
            TokenKind::Ident("x".into()),
            TokenKind::Colon,
            TokenKind::Ident("List".into()),
            TokenKind::Lt,
            TokenKind::Ident("I64".into()),
            TokenKind::Gt,
            TokenKind::ColonColon,
            TokenKind::Ident("y".into()),
        ]
    );
}

#[test]
fn comparison_is_not_jsx() {
    assert_eq!(
        kinds("a < b"),
        vec![
            TokenKind::Ident("a".into()),
            TokenKind::Lt,
            TokenKind::Ident("b".into()),
        ]
    );
}

#[test]
fn jsx_is_allowed_after_return() {
    let ks = kinds("return <A/>");
    assert_eq!(ks[0], TokenKind::Return);
    assert_eq!(ks[1], TokenKind::JsxTagOpen);
}

#[test]
fn jsx_expression_with_nested_object_like_braces() {
    // `{ a { b } }` in an expression position must track brace depth.
    assert_eq!(
        kinds("x = <A>{ a { b } }</A>"),
        vec![
            TokenKind::Ident("x".into()),
            TokenKind::Eq,
            TokenKind::JsxTagOpen,
            TokenKind::Ident("A".into()),
            TokenKind::JsxTagEnd,
            TokenKind::LBrace,
            TokenKind::Ident("a".into()),
            TokenKind::LBrace,
            TokenKind::Ident("b".into()),
            TokenKind::RBrace,
            TokenKind::RBrace,
            TokenKind::JsxTagCloseOpen,
            TokenKind::Ident("A".into()),
            TokenKind::JsxTagEnd,
        ]
    );
}

#[test]
fn tracks_line_and_column() {
    let (tokens, errors) = tokenize("x :: 1\ny :: 2");
    assert!(errors.is_empty());
    let second = tokens
        .iter()
        .find(|t| t.kind == TokenKind::Ident("y".into()))
        .expect("second binding");
    assert_eq!((second.line, second.col), (2, 1));
    let one = &tokens[2];
    assert_eq!(one.kind, TokenKind::Int);
    assert_eq!((one.line, one.col), (1, 6));
}

#[test]
fn empty_source_has_only_eof() {
    let (tokens, errors) = tokenize("");
    assert!(errors.is_empty());
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::Eof);
}

#[test]
fn semicolon_is_lexed_so_the_parser_can_reject_it() {
    assert_eq!(
        kinds("x :: 1;"),
        vec![
            TokenKind::Ident("x".into()),
            TokenKind::ColonColon,
            TokenKind::Int,
            TokenKind::Semicolon,
        ]
    );
}

#[test]
fn error_unterminated_string() {
    let (_, errors) = tokenize("let s = \"abc");
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(errors[0].message.contains("unterminated string"));
    assert_eq!((errors[0].line, errors[0].col), (1, 9));
}

#[test]
fn error_invalid_escape() {
    let (_, errors) = tokenize(r#""a\qb""#);
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(errors[0].message.contains("invalid escape"));
}

#[test]
fn error_unterminated_template() {
    let (_, errors) = tokenize("`abc");
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(errors[0].message.contains("unterminated template"));
}

#[test]
fn error_unterminated_jsx() {
    let (_, errors) = tokenize("x = <A>");
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(errors[0].message.contains("unterminated JSX"));
}

#[test]
fn error_unterminated_block_comment() {
    let (_, errors) = tokenize("/* forever");
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(errors[0].message.contains("unterminated block comment"));
}

#[test]
fn error_unexpected_character() {
    let (_, errors) = tokenize("let x = @");
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(errors[0].message.contains("unexpected character"));
}

#[test]
fn single_ampersand_is_bitwise_and() {
    let (tokens, errors) = tokenize("a & b");
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(tokens.iter().any(|token| token.kind == TokenKind::Amp));
}

#[test]
fn diagnostic_renders_with_caret() {
    let src = "let s = \"abc";
    let (_, errors) = tokenize(src);
    let rendered = errors[0].render("main.lt", src);
    assert!(rendered.contains("main.lt:1:9"), "{rendered}");
    assert!(rendered.contains('^'), "{rendered}");
}

#[test]
fn jsx_starts_where_an_expression_starts() {
    for src in [
        "x = <A/>",
        "x == <A/>",
        "k: <A/>",
        "match <A/> {",
        "a\n<A/>",
    ] {
        let ks = kinds(src);
        assert!(
            ks.contains(&TokenKind::JsxTagOpen),
            "expected JSX in {src:?}, got {ks:?}"
        );
    }
}

#[test]
fn a_comparison_stays_a_comparison_on_the_same_line() {
    for src in ["a < b", "a<b", "List<I64>"] {
        let ks = kinds(src);
        assert!(
            !ks.contains(&TokenKind::JsxTagOpen),
            "expected no JSX in {src:?}, got {ks:?}"
        );
    }
}

#[test]
fn nul_is_allowed_in_string_and_template_literals() {
    let (tokens, errors) = tokenize("\"\\u{0}\"");
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(tokens
        .iter()
        .any(|token| token.kind == TokenKind::Str("\0".to_string())));
    let (_, template_errors) = tokenize("`\\u{0}`");
    assert!(template_errors.is_empty(), "{template_errors:#?}");
}

#[test]
fn line_wrapped_comparisons_stay_lt_tokens() {
    for src in [
        "(\n a\n <b\n)",
        "[\n a\n <b\n]",
        "`x ${a\n<b}`",
        "a\n/*\n*/\n<b",
    ] {
        let ks = kinds(src);
        assert!(
            !ks.contains(&TokenKind::JsxTagOpen),
            "expected no JSX in {src:?}, got {ks:?}"
        );
        assert!(
            ks.contains(&TokenKind::Lt),
            "expected Lt in {src:?}, got {ks:?}"
        );
    }
}

#[test]
fn line_wrapped_generic_type_is_not_jsx() {
    let ks = kinds("x: List\n<I64>");
    assert!(!ks.contains(&TokenKind::JsxTagOpen), "{ks:?}");
    assert!(ks.contains(&TokenKind::Lt), "{ks:?}");
}

#[test]
fn real_jsx_after_newline_still_lexes_as_jsx() {
    for src in ["a\n<A/>", "a\n<A></A>", "a\n<A tag=\"x\"></A>"] {
        let ks = kinds(src);
        assert!(
            ks.contains(&TokenKind::JsxTagOpen),
            "expected JSX in {src:?}, got {ks:?}"
        );
    }
}

#[test]
fn integer_exponent_notation_is_rejected() {
    for src in ["1e3", "2E+9", "3e-2", "1e"] {
        let (tokens, errors) = tokenize(src);
        assert_eq!(errors.len(), 1, "{src}: {errors:#?}");
        assert!(
            errors[0]
                .message
                .contains("exponent notation is not allowed for integer literals"),
            "{src}: {:?}",
            errors[0]
        );
        assert_eq!(tokens[0].kind, TokenKind::Int, "{src}");
        assert_eq!(tokens[0].span.text(src), src, "{src}");
    }
}

#[test]
fn a_long_run_of_unexpected_characters_does_not_overflow_the_stack() {
    let src = "@".repeat(100_000);
    let (tokens, errors) = tokenize(&src);
    assert_eq!(errors.len(), src.len());
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::Eof);
}

#[test]
fn abi_is_an_active_keyword() {
    assert_eq!(
        kinds("abi api expose use"),
        vec![
            TokenKind::Abi,
            TokenKind::Api,
            TokenKind::Expose,
            TokenKind::Use
        ]
    );
    assert_eq!(TokenKind::Abi.spelling(), "abi");
    assert!(TokenKind::Abi.is_keyword());
    assert_eq!(TokenKind::Abi.describe(), "`abi`");
}

#[test]
fn radix_integer_literals_lex_as_integers() {
    assert_eq!(
        kinds("0x1f 0b1010_0011 0o755 0xFF_FF"),
        vec![TokenKind::Int; 4]
    );
    for src in ["0x", "0b", "0o"] {
        let (_, errors) = tokenize(src);
        assert_eq!(errors.len(), 1, "{src}: {errors:#?}");
        assert!(
            errors[0].message.contains("missing digits"),
            "{src}: {:?}",
            errors[0]
        );
    }
    for src in ["0xG", "0b102", "0o8"] {
        let (_, errors) = tokenize(src);
        assert_eq!(errors.len(), 1, "{src}: {errors:#?}");
        assert!(
            errors[0].message.contains("invalid digit"),
            "{src}: {:?}",
            errors[0]
        );
    }
    for src in ["0x_1", "0x1_", "0b1__0"] {
        let (_, errors) = tokenize(src);
        assert_eq!(errors.len(), 1, "{src}: {errors:#?}");
        assert!(
            errors[0]
                .message
                .contains("may not start, end, or repeat `_`"),
            "{src}: {:?}",
            errors[0]
        );
    }
    for (src, expected) in [
        ("0X1", "lowercase `0x`"),
        ("0B1", "lowercase `0b`"),
        ("0O7", "lowercase `0o`"),
    ] {
        let (_, errors) = tokenize(src);
        assert_eq!(errors.len(), 1, "{src}: {errors:#?}");
        assert!(
            errors[0].message.contains(expected),
            "{src}: {:?}",
            errors[0]
        );
    }
}

#[test]
fn bytes_literals_lex_printable_ascii_and_escapes() {
    assert_eq!(
        kinds(r#"b"A\n\\\"\t\r\x00\xff""#),
        vec![TokenKind::Bytes(vec![
            b'A', b'\n', b'\\', b'"', b'\t', b'\r', 0, 255
        ])]
    );
    let (_, errors) = tokenize(r#"b"é""#);
    assert!(
        errors[0].message.contains("`\\xc3\\xa9`"),
        "{:?}",
        errors[0]
    );
    let (_, errors) = tokenize(r#"b"👍""#);
    assert!(
        errors[0].message.contains("`\\xf0\\x9f\\x91\\x8d`"),
        "{:?}",
        errors[0]
    );
    for src in [
        r#"b"é""#,
        r#"b"\u{41}""#,
        r#"b"\q""#,
        r#"b"\xG0""#,
        r#"b"\x1""#,
    ] {
        let (_, errors) = tokenize(src);
        assert!(!errors.is_empty(), "{src}: expected an error");
    }
}
