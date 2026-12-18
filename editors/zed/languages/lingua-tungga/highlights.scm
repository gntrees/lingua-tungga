; Canonical highlight query. Copied into editors/{zed,neovim,helix,emacs}
; so the four editors highlight the same way.

(comment) @comment

(identifier) @variable

(parameter (identifier) @variable.parameter)
(lambda_parameter (identifier) @variable.parameter)
(named_argument (identifier) @variable.parameter)
(let_statement (identifier) @variable)
(for_statement (identifier) @variable)
(destructure_pattern (identifier) @variable)
(field (identifier) @property)
(field_pattern (identifier) @property)
(jsx_attribute (identifier) @property)

(function_declaration (identifier) @function)
(call_expression (identifier) @function)
(call_expression (field_expression (identifier) @function))
(field_expression (identifier) @property)
(import_items (identifier) @variable.import)

(struct_declaration (identifier) @type)
(enum_declaration (identifier) @type)
(named_type (type_path (identifier) @type))
(generic_type (type_path (identifier) @type))
(variant (identifier) @constructor)
(jsx_element (type_path (identifier) @type))
(variant_pattern (pattern_path (identifier) @constructor))
(struct_pattern (pattern_path (identifier) @type))
(wildcard_pattern) @variable.builtin

(primitive_type) @type.builtin
(boolean) @constant.builtin
(none) @constant.builtin
(integer) @number
(decimal) @number
(string) @string
(interpolation "${" @punctuation.special)

[
  "package"
  "import"
  "export"
  "struct"
  "enum"
  "fn"
  "test"
  "let"
  "mut"
  "return"
  "if"
  "else"
  "for"
  "in"
  "while"
  "match"
  "as"
  "from"
] @keyword

(break_statement) @keyword
(continue_statement) @keyword

["->" "=>" "?"] @operator
["+" "-" "*" "/" "%" "==" "!=" "<" "<=" ">" ">=" "&&" "||" "!" "|"] @operator

["(" ")" "{" "}" "[" "]" "<" ">"] @punctuation.bracket
["," "." ":"] @punctuation.delimiter
