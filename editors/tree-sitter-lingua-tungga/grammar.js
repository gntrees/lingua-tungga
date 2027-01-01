// Tree-sitter grammar for Lingua Tungga.
//
// Kept inside the compiler workspace so the same corpus that the conformance
// suite runs (`tests/`, `examples/`, `playground/cases`, `bench/`) can be parsed
// as a drift check — see `editors/README.md`.
//
// Note: Lingua Tungga has contextual keywords (`in` is a legal declaration/
// field/binding name, `to` is contextual only in exposure clauses, `as` is
// contextual only in use/destructuring alias positions, and `test`/`handle`
// are contextual after `::`), so this grammar does *not* declare
// `word: $ => $.identifier`. Tree-sitter lexes state-dependently, which lets
// an identifier be read as a keyword only where the keyword is expected.
// `from`, `import`, `export`, `let`, `fn`, `mut`, `class`, `pub`, `static` and
// `self` are ordinary identifiers. Old `:: import` and prefix `export` forms
// are deliberately not accepted.

module.exports = grammar({
  name: "lingua_tungga",

  extras: ($) => [/\s/, $.comment],

  conflicts: ($) => [
    [$.return_statement],
    [$.api_modifier],
    [
      $.use_spec,
      $.struct_declaration,
      $.enum_declaration,
      $.handle_declaration,
      $.type_alias_declaration,
      $.function_declaration,
      $.binding_declaration,
      $.test_declaration,
      $.refine_declaration,
      $.model_declaration,
      $.ghost_declaration,
    ],
    [$._primary, $.lambda_parameter],
    [$._primary, $.type_path],
    [$.parameter, $.lambda_parameter],
    [$.type_path, $.lambda_parameter],
    [$.type_path, $._primary, $.lambda_parameter],
  ],

  rules: {
    source_file: ($) => repeat($.package_declaration),

    comment: ($) =>
      token(
        choice(
          seq("//", /.*/),
          seq("/*", /[^*]*\*+([^/*][^*]*\*+)*/, "/"),
        ),
      ),

    identifier: ($) => /[A-Za-z_][A-Za-z0-9_]*/,

    // ------------------------------------------------------------- uses
    // Source-first Use declaration, inside a package block:
    //   user :: use
    //   user { User, format as fmt } :: use
    //   money as cash { Price as P } :: use "wallet"
    //   json { Value as JSONValue, parse } :: use "std"
    use_declaration: ($) =>
      seq(
        commaSep1($.use_spec),
        "::",
        "use",
        optional(field("dependency", $.string)),
      ),

    use_spec: ($) =>
      seq(
        field("package", $.identifier),
        optional(seq("as", field("binding", $.identifier))),
        optional($.use_items),
      ),

    use_items: ($) =>
      seq(
        "{",
        $.use_item,
        repeat(seq(",", $.use_item)),
        optional(","),
        "}",
      ),

    use_item: ($) =>
      seq(
        field("name", choice($._soft_name, "true", "false")),
        optional(seq("as", field("alias", $.identifier))),
      ),

    _soft_name: ($) => choice($.identifier, "in"),

    // --------------------------------------------------------- exposures
    // Trailing visibility block at the end of a package/native block:
    //   expose { Price, format }
    //   expose { Price } to billing, wallet/audit
    exposure_declaration: ($) =>
      seq(
        "expose",
        "{",
        $.exposure_item,
        repeat(seq(",", $.exposure_item)),
        optional(","),
        "}",
        optional(seq("to", $.audience_ref, repeat(seq(",", $.audience_ref)))),
      ),

    exposure_item: ($) => field("name", $._soft_name),

    audience_ref: ($) =>
      choice(
        seq(field("dependency", $._soft_name), "/", field("package", $._soft_name)),
        field("package", $._soft_name),
      ),

    // --------------------------------------------------------------- packages
    package_declaration: ($) =>
      seq(
        field("name", $.identifier),
        "::",
        choice("package", "native"),
        "{",
        repeat($.use_declaration),
        repeat($._package_item),
        repeat($.exposure_declaration),
        "}",
      ),

    type_alias_declaration: ($) =>
      seq(
        field("name", $.identifier),
        optional($.generics),
        "::",
        field("type", $._type),
      ),

    _package_item: ($) =>
      choice(
        $.struct_declaration,
        $.enum_declaration,
        $.handle_declaration,
        $.type_alias_declaration,
        $.function_declaration,
        $.binding_declaration,
        $.test_declaration,
        $.refine_declaration,
        $.model_declaration,
        $.ghost_declaration,
      ),

    struct_declaration: ($) =>
      seq(
        field("name", $.identifier),
        optional($.generics),
        "::",
        optional($.api_modifier),
        "struct",
        "{",
        repeat($.field),
        "}",
        optional(seq("invariant", $._expression)),
      ),

    // `embed` is only a marker when another field name follows it; a field
    // literally named `embed` is written `embed: Type`. Keeping the marker as
    // an identifier alias lets the parser use the following token to decide,
    // instead of the lexer eagerly turning `embed` in `embed: Type` into a
    // keyword token.
    field: ($) =>
      choice(
        seq(alias($.identifier, $.embed), field("name", $.identifier), ":", field("type", $._type)),
        seq(field("name", $.identifier), ":", field("type", $._type)),
      ),

    generics: ($) => seq("<", commaSep1($.identifier), ">"),

    enum_declaration: ($) =>
      seq(
        field("name", $.identifier),
        optional($.generics),
        "::",
        optional($.api_modifier),
        "enum",
        "{",
        repeat($.variant),
        "}",
        optional(seq("invariant", $._expression)),
      ),

    variant: ($) => seq(field("name", $.identifier), optional(seq("(", commaSep($._type), ")"))),

    handle_declaration: ($) =>
      seq(
        field("name", $.identifier),
        "::",
        $.api_modifier,
        "handle",
      ),

    // `api(convert)` / `api(trap)` is valid on procedures only; bare `api`
    // uses the `[api] boundary` default from lt.toml. `api abi` is the
    // self-contained C ABI v1 refinement and takes no convert/trap mode.
    api_modifier: ($) =>
      seq(
        "api",
        optional(choice("abi", seq("(", choice("convert", "trap"), ")"))),
      ),

    function_declaration: ($) =>
      seq(
        field("name", $.identifier),
        optional($.generics),
        "::",
        optional($.api_modifier),
        "(",
        commaSep($.parameter),
        ")",
        optional(seq("->", field("return_type", $._type))),
        optional($.clauses),
        optional($.block),
      ),

    clauses: ($) =>
      repeat1(
        choice(
          seq("requires", $._expression),
          seq("ensures", $._expression),
          seq("assume", $._expression),
          seq("decreases", $._expression),
        ),
      ),

    parameter: ($) => seq(field("name", $.identifier), ":", field("type", $._type)),

    binding_declaration: ($) =>
      seq(
        field("name", $.identifier),
        optional(seq(":", field("type", $._type))),
        optional(seq("::", field("value", $._expression))),
      ),

    test_declaration: ($) =>
      seq(
        field("name", $.identifier),
        "::",
        "test",
        $.block,
      ),

    refine_declaration: ($) =>
      seq(
        field("name", $.identifier),
        optional($.generics),
        "::",
        optional("api"),
        "refine",
        field("base", $._type),
        "where",
        field("predicate", $._expression),
      ),

    model_declaration: ($) =>
      seq(
        field("name", $.identifier),
        "::",
        optional("api"),
        "verify",
        ".",
        "model",
        "{",
        repeat($.model_field),
        "}",
      ),

    model_field: ($) =>
      seq(field("name", $.identifier), ":", $._expression),

    ghost_declaration: ($) =>
      seq(
        field("name", $.identifier),
        "::",
        "spec",
        "(",
        commaSep($.parameter),
        ")",
        optional(seq("->", field("return_type", $._type))),
        optional($.clauses),
        optional($.block),
      ),

    // ------------------------------------------------------------------ types
    _type: ($) =>
      choice(
        $.function_type,
        $.optional_type,
        $.array_type,
        $.decimal_type,
        $.generic_type,
        $.named_type,
        $.primitive_type,
      ),

    // Built-in fixed-scale Decimal syntax, not general const generics:
    //   Decimal<2>        // Decimal<2, I128>
    //   Decimal<2, I64>
    decimal_type: ($) =>
      seq(
        "Decimal",
        "<",
        field("scale", $.integer),
        optional(seq(",", field("width", choice("I64", "I128")))),
        ">",
      ),

    primitive_type: ($) =>
      choice(
        "U8", "U16", "U32", "U64", "U128",
        "I8", "I16", "I32", "I64", "I128",
        "Ascii", "Utf8", "Utf16", "Utf32",
        "Bool", "Bytes",
      ),

    named_type: ($) => prec(-1, $.type_path),

    type_path: ($) => seq($.identifier, repeat(seq(".", $.identifier))),

    generic_type: ($) =>
      prec(1, seq($.type_path, "<", commaSep1($._type), ">")),

    array_type: ($) =>
      prec(2, seq(choice($.named_type, $.generic_type, $.primitive_type, $.array_type, $.function_type), "[", $.integer, "]")),

    optional_type: ($) =>
      prec(2, seq(choice($.named_type, $.generic_type, $.primitive_type, $.array_type, $.function_type), "?")),

    function_type: ($) =>
      prec(3, seq("(", commaSep($._type), ")", optional(seq("->", field("return_type", $._type))))),

    // ------------------------------------------------------------- statements
    block: ($) => seq("{", repeat($._statement), "}"),

    _statement: ($) =>
      choice(
        $.binding_statement,
        $.assignment,
        $.return_statement,
        $.break_statement,
        $.continue_statement,
        $.for_statement,
        $.while_statement,
        $.expression_statement,
      ),

    binding_statement: ($) =>
      seq(
        choice(
          seq(
            field("name", $.identifier),
            optional(seq(":", field("type", $._type))),
          ),
          $.destructure_binding,
        ),
        field("operator", choice("::", ":=")),
        field("value", $._expression),
      ),

    destructure_binding: ($) =>
      seq(
        field("type", $.type_path),
        "{",
        commaSep($.destructure_item),
        "}",
      ),

    destructure_item: ($) =>
      choice(
        seq(
          field("source", $.identifier),
          ":",
          field("type", $.type_path),
          "{",
          commaSep($.destructure_item),
          "}",
        ),
        seq(
          field("source", $.identifier),
          optional(seq("as", field("local", $.identifier))),
        ),
      ),

    assignment: ($) => prec(-1, seq(field("target", $.identifier), "=", field("value", $._expression))),

    return_statement: ($) => seq("return", optional($._expression)),

    break_statement: ($) => "break",

    continue_statement: ($) => "continue",

    for_statement: ($) =>
      seq("for", field("name", $.identifier), "in", field("iterable", $._expression), $.block),

    while_statement: ($) => seq("while", field("condition", $._expression), $.block),

    expression_statement: ($) => $._expression,

    // ------------------------------------------------------------ expressions
    _expression: ($) =>
      choice(
        $.lambda_expression,
        $.match_expression,
        $.if_expression,
        $._binary,
        $.unary_expression,
        $.field_expression,
        $.call_expression,
        $.index_expression,
        $.try_expression,
        $.tagged_template,
        $._primary,
      ),

    _primary: ($) =>
      choice(
        $.decimal,
        $.integer,
        $.bytes,
        $.string,
        $.boolean,
        $.none,
        $.identifier,
        $.list_literal,
        $.dict_literal,
        $.parenthesized,
        $.template,
        $.jsx_element,
      ),

    decimal: ($) => token(prec(1, /[0-9][0-9_]*\.[0-9][0-9_]*/)),

    integer: ($) =>
      choice(
        token(prec(1, /0x[0-9a-fA-F][0-9a-fA-F_]*/)),
        token(prec(1, /0b[01][01_]*/)),
        token(prec(1, /0o[0-7][0-7_]*/)),
        token(/[0-9][0-9_]*/),
      ),

    boolean: ($) => choice("true", "false"),

    none: ($) => "None",

    bytes: ($) => token(prec(1, seq('b', '"', repeat(choice(/[^"\\]/, /\\./)), '"'))),

    string: ($) => token(seq('"', repeat(choice(/[^"\\]/, /\\./)), '"')),

    list_literal: ($) => seq("[", commaSep($._expression), "]"),

    dict_literal: ($) =>
      seq(
        "[",
        choice(
          ":",
          seq(
            $.string,
            ":",
            $._expression,
            repeat(seq(",", $.string, ":", $._expression)),
            optional(","),
          ),
        ),
        "]",
      ),

    parenthesized: ($) => seq("(", $._expression, ")"),

    template: ($) =>
      seq(
        "`",
        repeat(choice($._template_text, $._template_escape, $.interpolation)),
        "`",
      ),

    _template_text: ($) => token(prec(-1, /[^`$\\]+/)),

    _template_escape: ($) => token(prec(-1, seq("\\", /./))),

    interpolation: ($) => seq("${", $._expression, "}"),

    tagged_template: ($) =>
      prec(4, seq(choice($.identifier, $.field_expression), $.template)),

    field_expression: ($) =>
      prec.left(12, seq($._expression, ".", field("field", $.identifier))),

    call_expression: ($) =>
      prec.left(
        12,
        seq(
          $._expression,
          "(",
          commaSep(choice($.named_argument, $._expression)),
          ")",
        ),
      ),

    named_argument: ($) => seq(field("name", $.identifier), ":", $._expression),

    index_expression: ($) =>
      prec.left(12, seq($._expression, "[", $._expression, "]")),

    try_expression: ($) => prec.left(13, seq($._expression, "?")),

    // Precedence low to high: ||, &&, == !=, < <= > >=, |, ^, &, << >>,
    // + -, * / %, unary ! - ~, postfix.
    _binary: ($) =>
      choice(
        ...binary($, "||", 1),
        ...binary($, "&&", 2),
        ...binary($, "==", 3),
        ...binary($, "!=", 3),
        ...binary($, "<", 4),
        ...binary($, "<=", 4),
        ...binary($, ">", 4),
        ...binary($, ">=", 4),
        ...binary($, "|", 5),
        ...binary($, "^", 6),
        ...binary($, "&", 7),
        ...binary($, "<<", 8),
        ...binary($, ">>", 8),
        ...binary($, "+", 9),
        ...binary($, "-", 9),
        ...binary($, "*", 10),
        ...binary($, "/", 10),
        ...binary($, "%", 10),
      ),

    unary_expression: ($) =>
      prec(11, seq(choice("!", "-", "~"), $._expression)),

    lambda_expression: ($) =>
      seq(
        "(",
        commaSep($.lambda_parameter),
        ")",
        "=>",
        choice($._expression, $.block),
      ),

    lambda_parameter: ($) => seq(field("name", $.identifier), optional(seq(":", field("type", $._type)))),

    match_expression: ($) =>
      seq("match", $._expression, "{", repeat($.match_arm), "}"),

    match_arm: ($) =>
      seq(
        $.pattern,
        repeat(seq("|", $.pattern)),
        optional(seq("if", $._expression)),
        "=>",
        choice($._expression, $.block),
      ),

    pattern: ($) =>
      choice(
        $.wildcard_pattern,
        $.none,
        $.boolean,
        $.integer,
        $.decimal,
        $.bytes,
        $.string,
        seq("-", choice($.integer, $.decimal)),
        $.struct_pattern,
        $.variant_pattern,
      ),

    wildcard_pattern: ($) => "_",

    variant_pattern: ($) =>
      prec(1, seq($.pattern_path, optional(seq("(", commaSep($.pattern), ")")))),

    struct_pattern: ($) =>
      prec(2, seq($.pattern_path, "{", commaSep($.field_pattern), "}")),

    field_pattern: ($) =>
      seq(field("name", $.identifier), optional(seq(":", $.pattern))),

    pattern_path: ($) => seq($.identifier, repeat(seq(".", $.identifier))),

    if_expression: ($) =>
      seq(
        "if",
        $._expression,
        $.block,
        optional(seq("else", choice($.block, $.if_expression))),
      ),

    jsx_element: ($) =>
      seq(
        "<",
        $.type_path,
        repeat($.jsx_attribute),
        choice(
          "/>",
          seq(
            ">",
            repeat(choice(seq("{", $._expression, "}"), $.jsx_element)),
            "</",
            $.type_path,
            ">",
          ),
        ),
      ),

    jsx_attribute: ($) =>
      seq(field("name", $.identifier), "=", choice($.string, seq("{", $._expression, "}"))),
  },
});

function commaSep(rule) {
  return optional(seq(rule, repeat(seq(",", rule)), optional(",")));
}

function commaSep1(rule) {
  return seq(rule, repeat(seq(",", rule)), optional(","));
}

function binary($, operator, precedence) {
  return [
    prec.left(
      precedence,
      seq(
        field("left", $._expression),
        field("operator", operator),
        field("right", $._expression),
      ),
    ),
  ];
}
