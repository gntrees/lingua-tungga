// Tree-sitter grammar for Lingua Tungga.
//
// Kept inside the compiler workspace so the same corpus that the conformance
// suite runs (`tests/`, `examples/`, `playground/cases`, `bench/`) can be parsed
// as a drift check — see `editors/README.md`.
//
// Note: Lingua Tungga has contextual keywords (`from`, `to`, `in`, `as` are legal
// field, function and binding names), so this grammar does *not* declare
// `word: $ => $.identifier`. Tree-sitter lexes state-dependently, which lets an
// identifier be read as a keyword only where the keyword is expected.

module.exports = grammar({
  name: "lingua_tungga",

  extras: ($) => [/\s/, $.comment],

  conflicts: ($) => [
    [$.return_statement],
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

    // ---------------------------------------------------------------- imports
    _import: ($) =>
      seq(choice("import", seq("export", "import")), choice($.import_group, $.import_entry)),

    import_group: ($) => seq("(", repeat($.import_entry), ")"),

    import_entry: ($) =>
      seq(
        choice($.identifier, "."),
        optional(seq("as", $.identifier)),
        optional($.import_items),
        optional(seq("from", $.string)),
      ),

    import_items: ($) =>
      seq(
        "{",
        commaSep(seq($.identifier, optional(seq("as", $.identifier)))),
        "}",
      ),

    // --------------------------------------------------------------- packages
    package_declaration: ($) =>
      seq("package", $.identifier, "{", repeat(choice($._import, $._package_item)), "}"),

    _package_item: ($) =>
      choice(
        $.struct_declaration,
        $.enum_declaration,
        $.function_declaration,
        $.let_binding,
        $.test_declaration,
      ),

    struct_declaration: ($) =>
      seq(
        optional("export"),
        optional("api"),
        "struct",
        $.identifier,
        optional($.generics),
        "{",
        repeat($.field),
        "}",
      ),

    // `embed` is only a marker when another field name follows it; a field
    // literally named `embed` is written `embed: Type`.
    field: ($) => seq(optional("embed"), $.identifier, ":", $._type),

    generics: ($) => seq("<", commaSep1($.identifier), ">"),

    enum_declaration: ($) =>
      seq(
        optional("export"),
        optional("api"),
        "enum",
        $.identifier,
        optional($.generics),
        "{",
        repeat($.variant),
        "}",
      ),

    variant: ($) => seq($.identifier, optional(seq("(", commaSep($._type), ")"))),

    function_declaration: ($) =>
      seq(
        optional("export"),
        optional("api"),
        "fn",
        $.identifier,
        optional($.generics),
        "(",
        commaSep($.parameter),
        ")",
        optional(seq("->", $._type)),
        $.block,
      ),

    parameter: ($) => seq($.identifier, ":", $._type),

    let_binding: ($) =>
      seq(
        optional("export"),
        "let",
        optional("mut"),
        $.identifier,
        optional(seq(":", $._type)),
        "=",
        $._expression,
      ),

    test_declaration: ($) => seq("test", $.string, $.block),

    // ------------------------------------------------------------------ types
    _type: ($) =>
      choice(
        $.function_type,
        $.optional_type,
        $.array_type,
        $.generic_type,
        $.named_type,
        $.primitive_type,
      ),

    primitive_type: ($) => choice("Int", "Decimal", "Bool", "Str", "Bytes"),

    named_type: ($) => prec(-1, $.type_path),

    type_path: ($) => seq($.identifier, repeat(seq(".", $.identifier))),

    generic_type: ($) =>
      prec(1, seq($.type_path, "<", commaSep1($._type), ">")),

    array_type: ($) =>
      prec(2, seq(choice($.named_type, $.generic_type, $.primitive_type, $.array_type), "[", $.integer, "]")),

    optional_type: ($) =>
      prec(2, seq(choice($.named_type, $.generic_type, $.primitive_type, $.array_type), "?")),

    function_type: ($) =>
      prec(3, seq("fn", "(", commaSep($._type), ")", optional(seq("->", $._type)))),

    // ------------------------------------------------------------- statements
    block: ($) => seq("{", repeat($._statement), "}"),

    _statement: ($) =>
      choice(
        $.let_statement,
        $.assignment,
        $.return_statement,
        $.break_statement,
        $.continue_statement,
        $.for_statement,
        $.while_statement,
        $.expression_statement,
      ),

    let_statement: ($) =>
      seq(
        "let",
        optional("mut"),
        choice($.destructure_pattern, $.identifier),
        optional(seq(":", $._type)),
        "=",
        $._expression,
      ),

    destructure_pattern: ($) =>
      seq(
        $.identifier,
        "{",
        commaSep(seq($.identifier, optional(seq("as", $.identifier)))),
        "}",
      ),

    assignment: ($) => prec(-1, seq($.identifier, "=", $._expression)),

    return_statement: ($) => seq("return", optional($._expression)),

    break_statement: ($) => "break",

    continue_statement: ($) => "continue",

    for_statement: ($) =>
      seq("for", $.identifier, "in", $._expression, $.block),

    while_statement: ($) => seq("while", $._expression, $.block),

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

    integer: ($) => token(/[0-9][0-9_]*/),


    boolean: ($) => choice("true", "false"),

    none: ($) => "None",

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
      prec.left(9, seq($._expression, ".", $.identifier)),

    call_expression: ($) =>
      prec.left(
        8,
        seq(
          $._expression,
          "(",
          commaSep(choice($.named_argument, $._expression)),
          ")",
        ),
      ),

    named_argument: ($) => seq($.identifier, ":", $._expression),

    index_expression: ($) =>
      prec.left(9, seq($._expression, "[", $._expression, "]")),

    try_expression: ($) => prec.left(10, seq($._expression, "?")),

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
        ...binary($, "+", 5),
        ...binary($, "-", 5),
        ...binary($, "*", 6),
        ...binary($, "/", 6),
        ...binary($, "%", 6),
      ),

    unary_expression: ($) =>
      prec(7, seq(choice("!", "-"), $._expression)),

    lambda_expression: ($) =>
      seq(
        "fn",
        "(",
        commaSep($.lambda_parameter),
        ")",
        "=>",
        choice($._expression, $.block),
      ),

    lambda_parameter: ($) => seq($.identifier, optional(seq(":", $._type))),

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
        $.string,
        $.struct_pattern,
        $.variant_pattern,
      ),

    wildcard_pattern: ($) => "_",

    variant_pattern: ($) =>
      prec(1, seq($.pattern_path, optional(seq("(", commaSep($.pattern), ")")))),

    struct_pattern: ($) =>
      prec(2, seq($.pattern_path, "{", commaSep($.field_pattern), "}")),

    field_pattern: ($) =>
      seq($.identifier, optional(seq(":", $.pattern))),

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
      seq($.identifier, "=", choice($.string, seq("{", $._expression, "}"))),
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
