; Canonical highlight query. Copied into editors/{zed,neovim,helix,emacs}
; so the four editors highlight the same way.

(comment) @comment

(identifier) @variable

(parameter name: (identifier) @variable.parameter)
(lambda_parameter name: (identifier) @variable.parameter)
(named_argument name: (identifier) @variable.parameter)
(binding_statement name: (identifier) @variable)
(binding_declaration name: (identifier) @variable)
(destructure_item source: (identifier) @variable)
(destructure_item local: (identifier) @variable)
(destructure_item source: (identifier) @property)
(for_statement name: (identifier) @variable)
(assignment target: (identifier) @variable)
(field name: (identifier) @property)
(field_pattern name: (identifier) @property)
(jsx_attribute name: (identifier) @property)

(function_declaration name: (identifier) @function)
(test_declaration name: (identifier) @function)
(call_expression (identifier) @function)
(call_expression (field_expression field: (identifier) @function))
(field_expression field: (identifier) @property)
(use_spec package: (identifier) @variable.import)
(use_spec binding: (identifier) @variable.import)
(use_item name: (identifier) @variable.import)
(use_item alias: (identifier) @variable.import)
(exposure_item name: (identifier) @variable.import)
(exposure_item name: "in" @variable.import)
(use_item name: "in" @variable.import)
(audience_ref dependency: (identifier) @variable.import)
(audience_ref package: (identifier) @variable.import)
(audience_ref dependency: "in" @variable.import)
(audience_ref package: "in" @variable.import)

(struct_declaration name: (identifier) @type)
(enum_declaration name: (identifier) @type)
(handle_declaration name: (identifier) @type)
(named_type (type_path (identifier) @type))
(generic_type (type_path (identifier) @type))
(generics (identifier) @type.parameter)
(variant name: (identifier) @constructor)
(jsx_element (type_path (identifier) @type))
(variant_pattern (pattern_path (identifier) @constructor))
(struct_pattern (pattern_path (identifier) @type))
(wildcard_pattern) @variable.builtin

(primitive_type) @type.builtin
(decimal_type "Decimal" @type.builtin)
(boolean) @constant.builtin
(none) @constant.builtin
(integer) @number
(decimal) @number
(string) @string
(interpolation "${" @punctuation.special)

[
  "package"
  "expose"
  "use"
  "api"
  "abi"
  "struct"
  "enum"
  "return"
  "if"
  "else"
  "for"
  "in"
  "while"
  "match"
] @keyword

(test_declaration "test" @keyword)
(handle_declaration "handle" @keyword)
(exposure_declaration "to" @keyword)
(use_spec "as" @keyword)
(use_item "as" @keyword)
(destructure_item "as" @keyword)
(api_modifier "convert" @constant.builtin)
(api_modifier "trap" @constant.builtin)
(embed) @keyword

(break_statement) @keyword
(continue_statement) @keyword

["->" "=>" "?" "::" ":=" "="] @operator
["+" "-" "*" "/" "%" "==" "!=" "<" "<=" ">" ">=" "&&" "||" "!" "|" "&" "^" "~" "<<" ">>"] @operator

["(" ")" "{" "}" "[" "]" "<" ">"] @punctuation.bracket
["," "." ":"] @punctuation.delimiter
