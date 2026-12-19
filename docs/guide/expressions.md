# Expressions and statements

## Statements

Statements are separated by newlines. A semicolon is rejected, and two statements on one line are a compile error. An expression may continue onto the next line inside `(`, `[`, `<`, `{`, or after a binary operator.

Statements: immutable binding `x :: expr` or `x: T :: expr`, mutable local `x := expr` or `x: T := expr`, destructuring with `::` or `:=`, assignment `=` to a mutable local, `return`, `if`, `for`, `while`, `break`, `continue`, and expressions.

```lt
point :: Point(x: 1, y: 2)
Point { pt_x :: x, y } :: point
total := 0
match total + pt_x {
  Ok(next) => { total = next }
  Err(_) => {}
}
```

- `::` is an immutable binding/definition; it may hold a runtime expression.
- `:=` declares a mutable local variable and is legal only for local declarations (including destructuring), never at package scope.
- `=` is assignment only and only to mutable locals.

Checked fixed-width and `Decimal<S, W>` arithmetic operators return `Result<T, NumError>`; fixed-width bitwise/shift operators return plain values. Arithmetic operators accept `T` or
`Result<T, NumError>` operands at expression level, evaluating left to right and returning
the first `Err` operand directly before computing. This auto-propagation is expression-level
only; user functions and other error types do not auto-propagate.

Only the body of a procedure, an `if` branch, and a `match` branch evaluates to their last expression. A standalone block is statement-only; `x :: { … }` is illegal. Lambdas are written `(x) => expr` or `(x) => { ... }`.

## `match`

`match` must be exhaustive through nested patterns. Patterns are `_`, `None`, a variant, or a variant with nested patterns (`Some(Some(x))`, `Ok(Value.Int(n))`). Struct patterns are allowed for struct scrutinees: `Point { x, y }` binds fields by name, and `Point { x: px, y }` renames.

```lt
match role {
  Role.Admin     => "admin"
  Role.Member(n) => `member-${n}`
  Role.Guest     => "guest"
}
```

- Alternatives may share an arm with `|` when they bind the same names and types.
- Guards use `pat if cond => …`, are evaluated after binding, and do not close exhaustiveness.
- A struct pattern with only bindings and wildcards is irrefutable.
- Exhaustiveness is checked recursively through nested patterns, including nested variant payloads and struct fields. A non-exhaustive `match` at any depth is a compile error; there is no runtime unmatched-match trap.

## Loops

```lt
for book in books { … }
for key in map { … }       // keys
for key in dict { … }      // keys
for item in set { … }      // sorted order
while ready { … }
```

`break` and `continue` apply to the nearest loop. Loop state changes only through a mutable local declared with `:=`.

## Templates

A plain template interpolates any value with `Display`:

```lt
`Hi ${user.name}, total ${total}`
```

Multiline templates are verbatim: newlines and indentation are preserved. Use `.trim_indent()` to remove indentation.

A **tagged template** calls a package-level function with signature `(List<Utf8>, List<T>) -> R`:

```lt
query :: sql`SELECT * FROM users WHERE id = ${Arg.I(id)}`
```

Every `${…}` must be exactly `T`. There is no implicit `Display`, no automatic `Some`, and no automatic variant selection. Mixed types use an enum as `T`. The invariant `parts.len() == values.len() + 1` always holds.

## JSX

JSX is an ordinary struct constructor:

```lt
<Element tag="div" class_name="user">
  <Element tag="span">{user.name}</Element>
</Element>
```

The tag name is a struct in scope and must be `PascalCase`. Attributes are named arguments. Children are collected into a `children` argument only when the struct declares that field. There is no lifecycle, render function, or framework.

## Complete example

```lt
{{#include ../../playground/cases/types/nested_match.lt}}
```
