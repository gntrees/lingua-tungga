(function_declaration) @scope
(block) @scope
(lambda_expression) @scope
(match_arm) @scope

(parameter (identifier) @definition.parameter)
(lambda_parameter (identifier) @definition.parameter)
(let_statement (identifier) @definition.var)
(destructure_pattern (identifier) @definition.var)
(field_pattern (identifier) @definition.var)
(for_statement (identifier) @definition.var)
(variant_pattern (pattern_path (identifier) @reference))
(identifier) @reference
