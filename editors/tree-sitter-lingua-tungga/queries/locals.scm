(function_declaration) @scope
(block) @scope
(lambda_expression) @scope
(match_arm) @scope

(parameter name: (identifier) @definition.parameter)
(lambda_parameter name: (identifier) @definition.parameter)
(binding_statement name: (identifier) @definition.var)
(binding_declaration name: (identifier) @definition.var)
(destructure_item source: (identifier) @definition.var)
(destructure_item local: (identifier) @definition.var)
(destructure_binding (type_path (identifier) @reference))
(field_pattern name: (identifier) @definition.var)
(import_spec binding: (identifier) @definition.var)
(import_item alias: (identifier) @definition.var)
(for_statement name: (identifier) @definition.var)
(variant_pattern (pattern_path (identifier) @reference))
(identifier) @reference
