# Expressions and statements

## Statements

Statements are separated by newlines. A semicolon is rejected, and two statements on one line are a compile error. Integer literals accept `0x`/`0b`/`0o` prefixes, and `b"..."` is a `Bytes` literal. An expression may continue onto the next line inside `(`, `[`, `<`, `{`, after a binary operator, or before a postfix `.` or `?`. A binding, destructuring, or assignment value must begin on the same line as its `::`, `:=`, or `=` operator.

Statements: immutable binding `x :: expr` or `x: T :: expr`, mutable local `x := expr` or `x: T := expr`, destructuring with `::` or `:=` (flat or nested struct fields such as `Tagged { point: Point { x as px }, y }`), assignment `=` to a mutable local, `return`, `if`, `for`, `while`, `break`, `continue`, and expressions.

```lt
point :: Point(x: 1, y: 2)
Point { x as pt_x, y } :: point
total := 0
match total + pt_x {
  Ok(next) => { total = next }
  Err(_) => {}
}
```

- `::` is an immutable binding/definition; it may hold a runtime expression.
- `:=` declares a mutable local variable and is legal only for local declarations (including destructuring), never at package scope.
- `=` is assignment only and only to mutable locals.
- Destructuring aliases use the same `source as local` direction as **Use declarations**: `Point { x as horizontal, y } :: p` and `Point { x as horizontal, y } := p`. `match` struct patterns are unchanged and keep `field: pattern` (`Point { x: px, y }`) because the right side is a subpattern, not an alias.

Checked fixed-width and `Decimal<S, W>` arithmetic operators return `Result<T, NumError>`; fixed-width bitwise/shift operators return plain values. Arithmetic operators accept `T` or
`Result<T, NumError>` operands at expression level, evaluating left to right and returning
the first `Err` operand directly before computing. This auto-propagation is expression-level
only; user functions and other error types do not auto-propagate.

Only the body of a procedure, an `if` branch, and a `match` branch evaluates to their last expression. Braces appear only as declaration, control-flow, branch, loop, test, or lambda bodies; there is no standalone block statement and `x :: { … }` is illegal. Lambdas are written `(x) => expr` or `(x) => { ... }`.

## `match`

`match` must be exhaustive through nested patterns. Patterns are `_`, `None`, a variant, or a variant with nested patterns (`Some(Some(x))`, `Ok(Value.Int(n))` — `Value` comes from `json { Value } :: use "std"`). Literal patterns are allowed for `Bool`, fixed-width integers (including negative literals), `Decimal`, `Utf8` strings, and `Bytes` literals; they are contextually typed by the scrutinee, and duplicate or redundant literal arms are errors. A complete `true`/`false` pair may close a Bool match; every other literal kind still needs a catch-all or irrefutable arm, and guarded arms never count toward exhaustiveness. Struct patterns are allowed for struct scrutinees: `Point { x, y }` binds fields by name, and `Point { x: px, y }` renames. Match struct patterns keep `field: pattern`; only statement destructuring uses `as`.

```lt
match role {
  Role.Admin     => "admin"
  Role.Member(n) => `member-${n}`
  Role.Guest     => "guest"
}
```

- Literal patterns match `Bool`, fixed-width integers (including negative literals), `Decimal`, `Utf8` strings, and `Bytes` literals. A complete `true`/`false` pair may close a Bool match; every other literal kind needs a catch-all or irrefutable arm.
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

A plain template interpolates any value with `Display`; interpolation uses the core `Display` protocol and needs no import. A user receiver `to_string` override wins, including inside `${…}`. The explicit function is `display.to_string(v)`, which requires `display :: use "std"`; `v.to_string()` requires `display` unless the receiver's own package declares a user `to_string`.

```lt
`Hi ${user.name}, total ${total}`
```

Multiline templates are verbatim: newlines and indentation are preserved. To remove indentation, use `utf8 :: use "std"` and `utf8.trim_indent(s)` (or receiver `s.trim_indent()`).

A **tagged template** calls a package-level function with signature `(List<Utf8>, List<T>) -> R` (the package uses `list` from `std` for the `List` annotations):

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
