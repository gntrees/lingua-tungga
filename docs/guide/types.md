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
| `Bytes` | Immutable arbitrary byte sequence with no encoding or NUL invariant; literal `b"..."` accepts printable ASCII and `\\`, `\"`, `\n`, `\r`, `\t`, `\xHH`. |

`Int`, `Str`, and dynamic `Decimal` are gone; there are no compatibility aliases. `Float`
and `math` remain removed: there is no binary floating-point primitive and no exponent
literal in source.

## Core vs library types

Core types are always available without a use declaration: `Bool`, `U8`–`U128`, `I8`–`I128`,
`Decimal<S, W>`, `Ascii`, `Utf8`, `Utf16`, `Utf32`, `Bytes`, `Option<T>`,
`Result<T, E>`, `NumError`, and `Pair<A, B>`. Constructors `Some`, `None`, `Ok`, and
`Err` are core expression/pattern syntax. Core operators, `?`, `match`, indexing,
numeric/text/bytes conversion receivers, and `${…}` interpolation need no use declaration.

Library types are owned by `std` packages and must be brought in with a use declaration
(or qualified) when named in a type annotation:

| Type | `std` package |
|---|---|
| `List<T>` | `list` |
| `Map<K, V>`, `Entry<K, V>` | `map` |
| `Dict<V>` | `dict` |
| `Set<T>` | `set` |
| `Ordering` | `ord` |
| `Rounding` | `decimal` |
| `Value`, `JsonNumber` | `json` |

```lt
list { List }, map { Map, Entry }, json { Value, JsonNumber } :: use "std"
```

Literals `[...]` and `[:]` still produce the library `List`/`Dict` types even before
their type names are in scope. Receiver sugar is also gated on using the receiver
type's home package from `std` (an alias still enables it).

`JsonNumber`, owned by `json`, is a validated nominal JSON number lexeme (for example
`1.50`, `-0`, `1e2`); construct it with `json.number(Utf8) -> Option<JsonNumber>` after
using `json`.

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

`Bytes` provides little- and big-endian helpers (through the `bytes` package from
`std`) for every width, including 128-bit integers; decoding validates the byte length
and range as `Option`/`Result`. Core conversion receivers `x.to_utf8()`,
`x.to_ascii()`, `x.to_utf16[_le|_be]()`, `x.to_utf32[_le|_be]()`, and
`x.to_bytes[_le|_be]()` need no use declaration.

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
`Utf8` in the `utf8` package (`utf8 :: use "std"`); `Ascii`/`Utf16`/`Utf32` expose
unit-level operations through their `ascii`/`utf16`/`utf32` packages plus explicit core
conversions. Every conversion is explicit (`Option`/`Result`) and never replaces or
rounds invalid input: no lossy text substitution happens inside the language.

`bytes.to_utf8` / `bytes.from_utf8` (after using `bytes` from `std`) replace the old
`to_str`/`from_str` names. C `const char *` interop is boundary helpers only
(`utf8_to_cstr`, `utf8_from_cstr`), not a language type.

## Type aliases

A **Type alias** is a transparent package-level name for another type:
`Name [<Generics>] :: Type`. For example:

```lt
PairOf<T> :: Pair<T, T>
UserId :: U64
```

Alias names are `PascalCase` with at least one lowercase letter (for example
`Url`); uppercase-only names such as `URL` or `ID` are rejected with a diagnostic
because they are reserved for `UPPER_SNAKE_CASE` bindings. Aliases behave
identically to their underlying type for checking, equality, ordering, layout,
`lt api` manifests, and all five Targets; no runtime artifact is generated.
Generic aliases require explicit arity, direct and indirect cycles (including
across imported packages) are compile errors, and `api`/`api abi` modifiers are
rejected on an alias. Aliases follow normal Exposure/Re-exposure rules and are
distinct from Use and destructuring aliases. LSP hover, definition, and rename
keep the alias name.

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
`Decimal`; use `decimal.from_<T>(x) -> Result<Decimal<S, W>, NumError>` (requires using
`decimal` from `std`) where `S/W` come from context.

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
`decimal.mul_round`, and `decimal.div_round` (requiring `decimal :: use "std"`) return
`Result<Decimal<S, W>, NumError>` with the target `S/W` taken from context; if no context
determines `S/W` it is a compile error. Conversion between Decimal scales or widths is
explicit: widening is checked for overflow, narrowing is exact-only, and rounding must go
through the explicit rounding functions.

`utf8.parse_decimal(Utf8) -> Option<Decimal<S, W>>` (requires using `utf8`) and
conversion from `JsonNumber` (from `json`) to `Decimal<S, W>` are exact-only. They accept
an optional sign, digits, a fraction, and an optional exponent (no underscores), trim
excess trailing zeros minimally, never round, and return `None` on invalid syntax,
overflow, or any non-zero digit beyond `S`.
`utf8.parse_decimal` rejects surrounding whitespace. `utf8.parse_int(s) -> Option<I64>` trims
ASCII whitespace only, accepts an optional sign and ASCII digits, rejects underscores, and
maps malformed/out-of-range input to `None`. `utf8.parse(s) -> Option<T>` parses into any
contextually expected fixed-width integer `T` with the same ASCII whitespace, optional sign,
digits-only, no-underscore, and range rules (unsigned types reject `-`, including `-0`).
`utf8.parse_bool(s) -> Option<Bool>` trims ASCII whitespace and accepts only lowercase
`true`/`false`. `utf8.lower`/`upper` are ASCII-only, and `utf8.trim` trims ASCII whitespace
only. `Utf8` also exposes `byte_len`, `utf16_len`, `find`, `lines`, `repeat`, and canonical
`trim_indent` (Unicode White_Space rules; see the specification and ADR-0010).

`hex` and `base64` are explicit `std` packages, both with `encode(Bytes) -> Utf8` and
`decode(Utf8) -> Option<Bytes>`. Receiver sugar (`b.encode()`, `s.decode()`) resolves to
`hex` or `base64` only when exactly one of those packages is used in the current package
(aliases and item lists count); using both is an ambiguity compile error and using neither
is a missing-use/no-method compile error. Explicit `hex.*`/`base64.*` calls remain
available. Hex encoding is lowercase; decoding accepts lowercase/uppercase digits,
`Some(empty)` for empty input, and rejects odd length, invalid characters, whitespace, and
`0x`/`0X` prefixes. Base64 uses the standard RFC 4648 alphabet with canonical `=` padding
and strict decoding (no whitespace, URL-safe characters, extra padding, or non-zero
trailing padding bits).

`NumError` is a core enum with no payload and deterministic structural `Display`:

```lt
NumError :: enum {
  DivisionByZero
  Overflow
  ScaleOverflow
  NonTerminating
}
```

`InvalidScale` is removed because scale is part of the type and checked at compile time.
`Rounding` is exposed by `std` package `decimal` (use `decimal` to name it):
`HalfEven`, `HalfUp` (ties away from zero), `Trunc` (toward zero), `Floor` (`-infinity`),
and `Ceil` (`+infinity`).

Arithmetic operator operands may be `T` or `Result<T, NumError>`; operands evaluate left
to right, the first `Err` is returned directly, and otherwise operands are unwrapped and
computed. Auto-propagation is expression-level and does not apply to user functions or
other error types.

## JSON and `JsonNumber`

All JSON types and functions require using `json` from `std` (either as qualifier
`json :: use "std"` or with an item list such as `json { Value, JsonNumber } :: use "std"`).
`Value` and `JsonNumber` are exposed by `json`, not by a prelude. `Value` is:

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

| Type | Owner | Order | Literal |
|---|---|---|---|
| `List<T>` | `list` | insertion order | `[1, 2, 3]` |
| `Map<K, V>` | `map` | sorted by `K` (`Ord`) | none; build with `map.empty()` |
| `Dict<V>` | `dict` | insertion order, `Utf8` keys | `["a": 1, "b": 2]`, empty `[:]` |
| `Set<T>` | `set` | sorted by `T` | none; build with `set.empty()` |

Naming a collection type in an annotation requires its package use declaration (or
qualifier, e.g. `list.List<T>`); literals are core syntax. All collection operations
require the matching `std` package use declaration and return a new value. Lengths and
indices are `U64`.
Indexing is partial and returns `Option<T>`:

```lt
xs[0]      // Option<T>, None when out of bounds
m[key]     // Option<V>
d["name"]  // Option<V>
s[1]       // Option<Utf8>, one Unicode scalar value
```

`Map` requires its key type `K` to satisfy the built-in `Eq` and `Ord` traits (a
checker-enforced requirement, not declaration bound syntax). Its iteration order is the
sorted key order, which keeps output identical across targets. `Dict` ignores order for
equality but preserves it for display and iteration. `Entry<K, V> { key: K, value: V }`
is exposed by `map`.

## Fixed-size arrays

`T[N]` is core array syntax; its receiver functions (`len`/`get`) belong to the
`array` package (`array :: use "std"`). There is no separate `Array<T, N>`
type name. The length is part of the type. Dimensions
are written outermost first, so `I64[2][4]` is two rows of four.

```lt
Point :: struct {
  coords: I64[2]
}

grid: I64[2][2] :: [[1, 2], [3, 4]]
```

- A literal must have exactly `N` elements; `[1, 2, 3]` does not fit `I64[2]`.
- `array.len(xs)` (or receiver `xs.len()` after using `array`) is `U64`; `xs[i]` is
  `Option<T>`, `None` when out of bounds.
- `push`, `map`, `filter`, and `for` do not apply to arrays. Use `len` with an index, or a
  `List` when the length is dynamic.
- `Eq`, `Ord`, and `Display` are structural; arrays display as `Array(1, 2)`.
- In an `api` position the array is a plain host array where the target supports it.

## Structs and enums

A `struct` is a nominal record with named fields. An `enum` is a nominal sum type whose
variants may carry payloads.

```lt
User :: struct {
  name: Utf8
  age: I64
}

Role :: enum {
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
tables :: package {
  list { List } :: use "std"

  TableInfo :: struct {
    name: Utf8
    columns: List<ColumnInfo>
  }

  UsersTable :: struct {
    embed table_info: TableInfo
    id: I64
  }

  expose { TableInfo, UsersTable }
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

`T?` is sugar for `Option<T>`. `Option`/`Result`, `Some`, `None`, `Ok`, and `Err` are
core and always in scope. Helper methods such as `is_some()`, `unwrap_or`, `map`, and
`and_then` require using `option` or `result` from `std`; receiver sugar is gated on
that use declaration.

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
  in both C and Rust. In `api` positions `((A, B) -> R)?` is the same optional type,
  and `((A, B) -> R)[N]` is a fixed array of function pointers; those grouped suffixes
  are rejected outside `api` positions. A bare function pointer is never null.
- A struct or enum containing a function pointer has no `Eq`, `Ord`, or `Display`.
- Functions cannot be compared or converted with `to_string`.
- A lambda captures values; later mutations of an outer `:=` local are invisible inside it.
- A generic procedure cannot be used as a value. Wrap it in a concrete lambda.

## Generics

Generics are available on structs, enums, and procedures. Generic parameters attach to the
name (`Box<T> :: struct`, `map<T, U> :: (...)`), not as Jai `$T`. Declarations list parameter
names only; there is no bound syntax such as `T: Eq`. Requirements are limited to the
built-in traits `Eq`, `Ord`, and `Display`, which the checker enforces structurally where
needed and propagates to generic callers; for example, `Map<K, V>` requires its key type
`K` to satisfy `Eq` and `Ord`. There are no higher-kinded types, associated types, or
default type parameters.

```lt
identity<T> :: (value: T) -> T { value }

same :: (value: I64) -> I64 { identity(value) }
```

## Complete example

```lt
account :: package {
  list { List } :: use "std"

  Balance :: api struct {
    cents: Decimal<2, I64>
    label: Utf8
  }

  describe :: api (b: Balance) -> Utf8 {
    `${b.label}: ${b.cents}`
  }

  total :: (amounts: List<Decimal<2, I64>>) -> Result<Decimal<2, I64>, NumError> {
    list.fold(amounts, 0.00, (sum, amount) => sum + amount)
  }

  expose { Balance, describe, total }
}
```
