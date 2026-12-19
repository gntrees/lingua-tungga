# Types

## Primitives

| Type | Semantics |
|---|---|
| `U8`, `U16`, `U32`, `U64`, `U128` | Fixed-width unsigned integers, two's complement bit patterns. Arithmetic is checked and returns `Result<T, NumError>`. |
| `I8`, `I16`, `I32`, `I64`, `I128` | Fixed-width signed integers, two's complement. Arithmetic is checked and returns `Result<T, NumError>`. |
| `Decimal<S, W>` | Exact fixed-scale base-10 value: coefficient of width `W` (`I64` or `I128`) with compile-time scale `S` in `0..=28`. `Decimal<S>` is sugar for `Decimal<S, I128>`. |
| `Bool` | `true` or `false`. |
| `Ascii` | Immutable ASCII text: bytes `0x00..=0x7F`; U+0000 is allowed. |
| `Utf8` | Immutable valid UTF-8 text (Unicode scalar values); U+0000 is allowed. String literals, templates, `Display`, JSON strings, and `Dict` keys use `Utf8`. |
| `Utf16` | Immutable sequence of 16-bit code units; unpaired surrogates are allowed. |
| `Utf32` | Immutable sequence of Unicode scalar values; lone surrogates are rejected. |
| `Bytes` | Immutable arbitrary byte sequence with no encoding or NUL invariant and no literal syntax. |
| `JsonNumber` | Validated nominal JSON number lexeme (for example `1.50`, `-0`, `1e2`); constructed with `json.number(Utf8) -> Option<JsonNumber>`. |

`Int`, `Str`, and dynamic `Decimal` are gone; there are no compatibility aliases. `Float`
and `math` remain removed: there is no binary floating-point primitive and no exponent
literal in source.

## Fixed-width integers

`U8`, `U16`, `U32`, `U64`, `I8`, `I16`, `I32`, `I64`, `I128`, and `U128` are nominal.
Integer literals are contextually typed: a literal takes the fixed-width type expected by
its context, must be in range for that type (otherwise a compile error), and defaults to
`I64` when unconstrained. There is no implicit conversion between different fixed-width
types, even for variables of the same signedness. A leading `-` on a literal folds into
the literal, including `-128` for `I8` and `-9223372036854775808` for `I64`.

Canonical stdlib sizes: lengths and indices are `U64`, byte values are `U8`, and Unicode
code points are `U32`.

Checked arithmetic `+ - * / %` and unary `-` return `Result<T, NumError>`: overflow is
`Err(Overflow)`, division or remainder by zero is `Err(DivisionByZero)`, `MIN / -1` is
`Err(Overflow)`, and `MIN % -1` is `Ok(0)`. Division truncates toward zero; the remainder
follows the sign of the dividend. Bitwise operators `& | ^ ~` operate on the same
fixed-width type. Shifts `<< >>` take a `U64` count and use an effective shift of
`n % width`; `>>` is arithmetic for signed types and logical for unsigned types.

Conversions are receiver built-ins, not implicit coercions:

- `x.to_<T>()` wraps or truncates to the low bits of `T` (for example `x.to_U8()`).
- `x.try_to_<T>() -> Option<T>` returns `Some` only when the value is representable in
  `T`, otherwise `None`.
- There are no `to_int` or `from_int` helpers.

`Bytes` provides little- and big-endian helpers for every width, including 128-bit
integers; decoding validates the byte length and range as `Option`/`Result`.

## Text types

| Type | Invariant | Unit | U+0000 |
|---|---|---|---|
| `Ascii` | bytes `0x00..=0x7F` | byte | allowed |
| `Utf8` | valid UTF-8 / Unicode scalar values | byte / text | allowed |
| `Utf16` | 16-bit code units; unpaired surrogates allowed | code unit | allowed |
| `Utf32` | valid Unicode scalar values; lone surrogates rejected | scalar | allowed |
| `Bytes` | arbitrary bytes, no encoding | byte | allowed |

`Utf8`/`Utf32` reject lone surrogates; `Utf16` and `Bytes` preserve them. There is no
`Str`, `CStr`, `Text`, or `ZStr`. String literals and template interpolation produce
`Utf8`, and `\u{0}` is allowed. `Dict` keys are `Utf8`. Full text operations live on
`Utf8` in the `utf8.*` namespace; `Ascii`/`Utf16`/`Utf32` expose unit-level operations and
explicit conversions only. Every conversion is explicit (`Option`/`Result`) and never
replaces or rounds invalid input: no lossy text substitution happens inside the language.

`Bytes` conversions use `bytes.to_utf8` / `bytes.from_utf8`; the old `to_str`/`from_str`
names are gone. C `const char *` interop is boundary helpers only (`utf8_to_cstr`,
`utf8_from_cstr`), not a language type.

## Fixed-scale Decimal

Only `Decimal<S, W>` exists. `S` is a compile-time scale in `0..=28` and `W` is a signed
coefficient width, `I64` or `I128`; `Decimal<S>` is sugar for `Decimal<S, I128>`. A
coefficient-only form is stored at runtime; scale lives in the type. `Eq` and `Ord` compare
values of the same `(S, W)`, and `Display` renders exactly the type's scale (zero-padded).
Built-in `Display`, `Eq`, and `Ord` cannot be overridden.

`Decimal` syntax is a built-in special case (a constant scale plus default width), not
general const generics or default type parameters. Decimal literals are contextually
typed: unconstrained, the scale defaults to the written fractional digit count and
`W` defaults to `I128`. A non-zero digit beyond the target `S` is a compile error; excess
trailing zeros may be trimmed. Fixed-width integers do not implicitly convert to
`Decimal`; use `decimal.from_<T>(x) -> Result<Decimal<S, W>, NumError>` where `S/W` come
from context.

Operations only combine the same `(W, S)`:

- `+ -`: checked coefficient in `Decimal<S, W>`; overflow is `Err(Overflow)`.
- `*`: same `W`, result `Decimal<S1 + S2, W>`; `S1 + S2 > 28` is a compile error and
  coefficient overflow is `Err(Overflow)`.
- `/`: exact-only at scale `S`; non-terminating quotients are `Err(NonTerminating)`,
  terminating results needing more than `S` digits are `Err(ScaleOverflow)`, and a zero
  divisor is `Err(DivisionByZero)`.
- `%`: same `(W, S)`, result scale `S`, sign follows the dividend; a zero divisor is an
  error.
- Unary `-` and `abs`: checked overflow at the coefficient minimum.

Explicit rounding only: `decimal.round`, `decimal.add_round`, `decimal.sub_round`,
`decimal.mul_round`, and `decimal.div_round` return `Result<Decimal<S, W>, NumError>`
with the target `S/W` taken from context; if no context determines `S/W` it is a compile
error. Conversion between Decimal scales or widths is explicit: widening is checked for
overflow, narrowing is exact-only, and rounding must go through the explicit rounding
functions.

`utf8.parse_decimal(Utf8) -> Option<Decimal<S, W>>` and conversion from `JsonNumber` to
`Decimal<S, W>` are exact-only. They accept an optional sign, digits, a fraction, and an
optional exponent (no underscores), trim excess trailing zeros minimally, never round,
and return `None` on invalid syntax, overflow, or any non-zero digit beyond `S`.

`NumError` is a built-in enum with no payload and deterministic structural `Display`:

```lt
NumError :: enum {
  DivisionByZero
  Overflow
  ScaleOverflow
  NonTerminating
}
```

`InvalidScale` is removed because scale is part of the type and checked at compile time.
`Rounding` is a built-in enum: `HalfEven`, `HalfUp` (ties away from zero), `Trunc` (toward
zero), `Floor` (`-infinity`), and `Ceil` (`+infinity`).

Arithmetic operator operands may be `T` or `Result<T, NumError>`; operands evaluate left
to right, the first `Err` is returned directly, and otherwise operands are unwrapped and
computed. Auto-propagation is expression-level and does not apply to user functions or
other error types.

## JSON and `JsonNumber`

`Value` is the prelude enum:

```lt
Value :: enum {
  Null
  Bool(Bool)
  Int(I64)
  Number(JsonNumber)
  Str(Utf8)
  Array(List<Value>)
  Object(Dict<Value>)
}
```

`JsonNumber` stores the exact JSON number lexeme and accepts the full JSON number grammar,
including exponents. `json.number(Utf8) -> Option<JsonNumber>` validates a lexeme.
`json.parse(text: Utf8) -> Result<Value, Utf8>` turns integer tokens fitting `I64` into
`Value.Int`, every other valid number token into `Value.Number` (numeric range is never a
parse error), and accepts and preserves `\u0000` in strings. Malformed JSON, invalid
strings, trailing garbage, and nesting deeper than 128 still fail. `json.stringify(Value) ->
Utf8` writes `JsonNumber` lexemes verbatim, escapes `\u0000`, and preserves object key
order. `Bytes` is not JSON data.

## Collections

| Type | Order | Literal |
|---|---|---|
| `List<T>` | insertion order | `[1, 2, 3]` |
| `Map<K, V>` | sorted by `K` (`Ord`) | none; build with `map.empty()` |
| `Dict<V>` | insertion order, `Utf8` keys | `["a": 1, "b": 2]`, empty `[:]` |
| `Set<T>` | sorted by `T` | none; build with `set.empty()` |

All collection operations return a new value. Lengths and indices are `U64`. Indexing is
partial and returns `Option<T>`:

```lt
xs[0]      // Option<T>, None when out of bounds
m[key]     // Option<V>
d["name"]  // Option<V>
s[1]       // Option<Utf8>, one Unicode scalar value
```

`Map` requires `K: Eq + Ord`. Its iteration order is the sorted key order, which keeps
output identical across targets. `Dict` ignores order for equality but preserves it for
display and iteration.

## Fixed-size arrays

`T[N]` is an array whose length is part of its type. Dimensions are written outermost
first, so `I64[2][4]` is two rows of four.

```lt
Point :: struct {
  coords: I64[2]
}

grid: I64[2][2] :: [[1, 2], [3, 4]]
```

- A literal must have exactly `N` elements; `[1, 2, 3]` does not fit `I64[2]`.
- `xs.len()` is `U64`; `xs[i]` is `Option<T>`, `None` when out of bounds.
- `push`, `map`, `filter`, and `for` do not apply to arrays. Use `len` with an index, or a
  `List` when the length is dynamic.
- `Eq`, `Ord`, and `Display` are structural; arrays display as `Array(1, 2)`.
- In an `api` position the array is a plain host array where the target supports it.

## Structs and enums

A `struct` is a nominal record with named fields. An `enum` is a nominal sum type whose
variants may carry payloads.

```lt
export User :: struct {
  name: Utf8
  age: I64
}

export Role :: enum {
  Admin
  Member(I64)
  Guest
}
```

Two structs with the same fields are still different types. A struct and an enum never
unify. Type identity is nominal per loaded module; two packages with the same name in
different dependencies are different types. Types, enum variants, and type parameters are
`PascalCase`.

### Widening with `embed`

A struct may embed exactly one other struct:

```lt
export TableInfo :: struct {
  name: Utf8
  columns: List<ColumnInfo>
}

export UsersTable :: struct {
  embed table_info: TableInfo
  id: I64
}
```

`UsersTable` can be used where `TableInfo` is expected, because the embedded field has
exactly that type. The relation is one step only and applies to arguments, returns,
annotated bindings, and collection elements. It does not become covariance for `List`,
`Map`, `Dict`, `Option`, or `Result`. The embedded field remains an ordinary field:
construct it by name, read it as `users.table_info`, and compare it structurally.

## Option and Result

```lt
Option<T>     // Some(T) | None
Result<T, E>  // Ok(T) | Err(E)
```

`T?` is sugar for `Option<T>`. `Some`, `None`, `Ok`, and `Err` are always in scope.

## Procedures as values

Function types are written `(A, B) -> R`. Anonymous procedure values use the
`(x: I64) => expr` or `(x: I64) => { ... }` form (no `fn` keyword); parameter types may
be inferred from context.

- A procedure value can live in a local, parameter, return value, or package binding, and is called as `f(x)`.
- Closures cannot be stored in struct fields, enum payloads, or collections.
- In an `api` position, `(A, B) -> R` is a **thin C function pointer** instead: no captured
  environment, valid `api` parameters and result, and a plain host function pointer across the
  contract boundary. It may appear in an `api struct` field, an `api enum` payload, an array,
  `Option`, `Result`, or an `api` procedure signature. Only a top-level `api` procedure can be used as its
  value; a lambda is rejected.
- `Option<(A, B) -> R>` is nullable: `None` is `NULL` and `Some` is the pointer
  in both C and Rust. A bare function pointer is never null.
- A struct or enum containing a function pointer has no `Eq`, `Ord`, or `Display`.
- Functions cannot be compared or converted with `to_string`.
- A lambda captures values; later mutations of an outer `:=` local are invisible inside it.
- A generic procedure cannot be used as a value. Wrap it in a concrete lambda.

## Generics

Generics are available on structs, enums, and procedures. Generic parameters attach to the
name (`Box<T> :: struct`, `map<T, U> :: (...)`), not as Jai `$T`. Constraints are limited
to the built-in traits `Eq`, `Ord`, and `Display`; `Map<K, V>` requires `K: Eq + Ord`.
There are no higher-kinded types, associated types, or default type parameters.

```lt
identity<T> :: (value: T) -> T { value }

same :: (value: I64) -> I64 { identity(value) }
```

## Complete example

```lt
account :: package {
  export api Balance :: struct {
    cents: Decimal<2, I64>
    label: Utf8
  }

  export api describe :: (b: Balance) -> Utf8 {
    `${b.label}: ${b.cents}`
  }

  total :: (amounts: List<Decimal<2, I64>>) -> Result<Decimal<2, I64>, NumError> {
    amounts.fold(0.00, (sum, amount) => sum + amount)
  }
}
```
