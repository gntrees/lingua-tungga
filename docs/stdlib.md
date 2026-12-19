# Standard library

The standard library is built into the compiler. There is no import and no package to
install. Every utility has a **canonical type-scoped path**: `utf8.len(s)`,
`list.map(xs, f)`, `map.get(m, k)`, `option.unwrap_or(o, d)`, `display.to_string(v)`,
`decimal.round(d, Rounding.HalfEven)`.

Receiver sugar (`xs.map(…)`, `s.len()`, `m.get(k)`, `o.is_some()`) is a pure desugaring to
the same canonical call. The qualified form accepts the receiver as its first positional
argument (`list.map(xs, …)`, `utf8.len(s)`).

Pseudo-package names are reserved: `int`, `decimal`, `eq`, `ord`, `utf8`, `list`, `map`,
`dict`, `set`, `array`, `option`, `result`, `display`, `json`, `expect`, `bytes` (and
`value` for the prelude). The old `str` namespace is gone.

## Universal

| Call | Result |
|---|---|
| `display.to_string(value)` | `Utf8` for every value with `Display`; receiver sugar `value.to_string()` |
| user `to_string(receiver)` | overrides derived `Display`, including inside `${…}` |

## Fixed-width integers

`U8`, `U16`, `U32`, `U64`, `U128`, `I8`, `I16`, `I32`, `I64`, and `I128` are checked
two's-complement primitives. Integer literals are contextually typed and default to `I64`;
a literal outside the target type's range is a compile error. There is no implicit
conversion between fixed-width types. Canonical stdlib sizes are `U64` for lengths and
indices, `U8` for byte values, and `U32` for code points.

| Call (`int.*`) | Result |
|---|---|
| `add(a, b)`, `sub(a, b)`, `mul(a, b)`, `div(a, b)`, `rem(a, b)` | `Result<T, NumError>` for fixed-width operand type `T` |
| `neg(a)` | `Result<T, NumError>`; minimum value is `Err(Overflow)` |

`+ - * / %` and unary `-` are sugar for these functions. Overflow (including `MIN / -1`)
is `Err(Overflow)`; `/0` and `%0` are `Err(DivisionByZero)`; `MIN % -1` is `Ok(0)`.
Division truncates toward zero and `%` follows the dividend's sign. Bitwise `& | ^ ~`
operates on the same fixed-width type; `<< >>` take a `U64` count and use `n % width`,
with arithmetic right shift for signed and logical right shift for unsigned.

| Conversion | Result |
|---|---|
| `x.to_<T>()` | fixed-width `T`; wraps/truncates to the low bits |
| `x.try_to_<T>()` | `Option<T>`; `Some` only when representable |
| `bytes` endian helpers | little- and big-endian encode/decode for every width, including 128-bit |

There are no `to_int` or `from_int` helpers.

## `Decimal<S, W>`

`Decimal<S, W>` is an exact fixed-scale base-10 value: the runtime value is the
coefficient of width `W` (`I64` or `I128`), and scale `S` (`0..=28`) is in the type.
`Decimal<S>` is sugar for `Decimal<S, I128>`. Scale and width out of range are compile
errors. `Eq`/`Ord` compare values of the same `(S, W)` and `Display` renders the fixed
scale with zero padding. Built-in `Display`/`Eq`/`Ord` cannot be overridden.

Decimal literals are contextually typed; unconstrained, the scale is the written
fractional digit count and `W = I128`. Non-zero digits beyond `S` are a compile error;
excess trailing zeros may be trimmed. Fixed-width integers do not implicitly convert to
Decimal.

| Call (`decimal.*`) | Result |
|---|---|
| `add(a, b)`, `sub(a, b)`, `div(a, b)`, `rem(a, b)` | `Result<Decimal<S, W>, NumError>`; operands same `(W, S)` |
| `mul(a, b)` | `Result<Decimal<S1 + S2, W>, NumError>`; `S1 + S2 > 28` is a compile error |
| `neg(a)`, `abs(a)` | `Result<Decimal<S, W>, NumError>`; coefficient minimum is `Err(Overflow)` |
| `round(d, mode)` | `Result<Decimal<S, W>, NumError>`; target `S/W` from context |
| `add_round(a, b, mode)`, `sub_round(a, b, mode)`, `mul_round(a, b, mode)`, `div_round(a, b, mode)` | `Result<Decimal<S, W>, NumError>`; target `S/W` from context; distinct names avoid same-name overloading |
| `from_<fixedint>(x)` | `Result<Decimal<S, W>, NumError>` for every fixed-width integer type; `S/W` from context |

`Decimal` arithmetic is exact-only and never rounds silently: `add`/`sub` use checked
coefficients; `div` is exact at scale `S` (`DivisionByZero`, `NonTerminating`,
`ScaleOverflow`, `Overflow`); `rem` stays at scale `S` with the dividend's sign and zero
divisor error; `neg`/`abs` report `Overflow` at the coefficient minimum. Operations only
combine the same `(W, S)`. Cross-scale or cross-width conversion is explicit: widening is
checked for overflow, narrowing is exact-only, and rounding goes through the explicit
rounding functions. A rounding call needs a contextual target `(S, W)`; without context
it is a compile error.

Explicit rounding functions return a value exactly at the contextual target scale and
auto-propagate numeric `Result` arguments. `Rounding` is `HalfEven`, `HalfUp` (ties away
from zero), `Trunc` (toward zero), `Floor` (`-infinity`), and `Ceil` (`+infinity`).

Arithmetic operators `+ - * / %` and unary `-` are sugar for these functions and return
`Result<T, NumError>`, auto-propagating `Result<T, NumError>` operands at expression level
(evaluate left to right, return the first `Err` directly, otherwise unwrap and compute).
No auto-propagation applies to user functions or other error types.

`NumError` is a built-in enum: `DivisionByZero`, `Overflow`, `ScaleOverflow`,
`NonTerminating`. `InvalidScale` is removed because scale is a compile-time type
parameter. `NumError` has no payload or message function; `Display` is deterministic
structural data. `Rounding` is also a built-in enum.

Comparisons `== != < <= > >=` always return `Bool` and are sugar for `eq.eq`/`eq.ne` and
`ord.lt`/`ord.le`/`ord.gt`/`ord.ge` (`ord.cmp` remains). They accept plain values only;
handle a `Result` operand first with `?` or `match`. Ordering accepts fixed-width integers
of the same type, `Decimal` of the same `(S, W)`, text types, and `Bytes`; a type without
`Eq`/`Ord` is a compile error.

## Text types and `utf8.*`

`Ascii`, `Utf8`, `Utf16`, and `Utf32` are immutable text types. `Utf8` is valid UTF-8 and
supports all full text operations through `utf8.*`. `Ascii` (bytes `0x00..=0x7F`),
`Utf16` (16-bit code units, unpaired surrogates allowed), and `Utf32` (Unicode scalar
values) support unit-level operations and explicit conversions. `Utf8` and `Utf32` reject
lone surrogates; `Utf16` and `Bytes` preserve them. All text types allow U+0000, string
literals produce `Utf8`, `\u{0}` is allowed, templates/interpolation produce `Utf8`, and
`Dict` keys are `Utf8`. Conversions between text types and `Bytes` are explicit
`Option`/`Result` operations and never substitute or round invalid data; `bytes.to_utf8`
and `bytes.from_utf8` replace the old string byte conversions.

| Method (`utf8.*`) | Result |
|---|---|
| `len(s)` | `U64`, number of Unicode scalar values |
| `trim(s)`, `trim_indent(s)` | `Utf8` |
| `lower(s)`, `upper(s)` | `Utf8` |
| `split(s, sep)` | `List<Utf8>` |
| `starts_with(s, prefix)`, `ends_with(s, suffix)`, `contains(s, needle)` | `Bool` |
| `replace(s, from, to)` | `Utf8` |
| `slice(s, start, end)` | `Utf8`, scalar-value indices |
| `chars(s)` | `List<Utf8>` |
| `parse_int(s)` | `Option<I64>` |
| `parse_decimal(s)` | `Option<Decimal<S, W>>`: optional sign, digits, fraction, optional exponent; no underscores; rejects invalid, out-of-range, and unrepresentable values without rounding; excess trailing zeros trimmed only as above; target `S/W` from context |

## `Bytes`

`Bytes` is an immutable byte sequence with no encoding or NUL invariant and no literal
syntax. Equality and ordering compare unsigned bytes lexicographically; `Display` is
`Bytes(1, 2)` (`Bytes()` when empty). `Bytes` is not JSON data. `bytes.get` returns `U8`.

| Method (`bytes.*`) | Result |
|---|---|
| `empty()` | `Bytes`, empty sequence |
| `from_utf8(s)` | `Bytes`, UTF-8 bytes of `Utf8` |
| `to_utf8(b)` | `Option<Utf8>`: `Some` only for valid UTF-8; NUL is preserved |
| `len(b)` | `U64`, byte count; receiver sugar `b.len()` |
| `get(b, i)` | `Option<U8>`, unsigned byte 0..255; out of range is `None` |
| `slice(b, start, end)` | `Bytes`, byte indices; receiver sugar `b.slice(...)` |
| `concat(a, b)` | `Bytes`, concatenation; receiver sugar `a.concat(b)` |
| endian helpers | little-/big-endian read and build for every fixed width, including 128-bit |

`b.to_utf8()` and `b.get(i)` are receiver sugar for the same canonical calls. `Bytes` is
comparable and works as a `Map` key or `Set` element; it cannot contain function values
and has no user `to_string` override.

## `List<T>`

| Method (`list.*`) | Result |
|---|---|
| `len(xs)` | `U64` |
| `get(xs, index)` | `T?` (`index: U64`) |
| `push(xs, value)` | `List<T>` |
| `pop(xs)` | `T?` |
| `map(xs, f)` | `List<U>` |
| `filter(xs, f)` | `List<T>` |
| `fold(xs, initial, f)` | accumulator type |
| `any(xs, f)`, `all(xs, f)` | `Bool` |
| `sort(xs)`, `reverse(xs)` | `List<T>` |
| `sort_by(xs, f)` | `List<T>` |
| `enumerate(xs)` | `List<Pair<U64, T>>` |
| `zip(xs, other)` | `List<Pair<T, U>>` |
| `concat(xs, other)` | `List<T>` |
| `contains(xs, value)` | `Bool` |
| `index_of(xs, value)` | `Option<U64>` |
| `join(xs, sep)` | `Utf8`, only for `List<Utf8>` |

## Fixed-size arrays

| Method (`array.*`) | Result |
|---|---|
| `len(xs)` | `U64` |
| `get(xs, index)` | `T?` (same as `xs[index]`) |

## Collection representations

Semantics are identical across targets, while generated libraries use native host
containers where the host preserves them. `List<T>` is a readonly array in TypeScript,
`list` in Python, and `[]T` in Go; `Dict<V>` is a native `Map` / `dict` in TypeScript and
Python and an insertion-ordered `lt.Dict` wrapper in Go. Primitive-key `Map`/`Set` values
use native `Map`/`Set` (TypeScript), `dict`/`set` (Python), or `map` (Go) with sorted
helpers; composite or unhashable/non-comparable keys and elements use the minimal
ordered-entry fallback wrappers (`lt.LMap`/`lt.LSet`, `_lt.LMap`/`_lt.LSet`,
`lt.Map`/`lt.Set`). Display, `Eq`, and `Ord` keep `List` versus fixed `Array`, sorted
`Map`/`Set` versus insertion-ordered `Dict`, and structural key semantics on every target.
See [native-types.md](design/native-types.md).

## `Map<K, V>` and `Set<T>`

`Map` is ordered by key and `Set` by element. Build one from `map.empty()` / `set.empty()`;
there is no literal.

| `Map<K, V>` (`map.*`) | Result |
|---|---|
| `len(m)` | `U64` |
| `get(m, key)` | `V?` |
| `insert(m, key, value)` | `Map<K, V>` |
| `remove(m, key)` | `Map<K, V>` |
| `keys(m)` | `List<K>` |
| `values(m)` | `List<V>` |
| `entries(m)` | `List<Pair<K, V>>` |
| `contains_key(m, key)` | `Bool` |

`map.from(entries)` builds a map from `List<Entry<K, V>>`. `Entry` comes from the prelude.

| `Set<T>` (`set.*`) | Result |
|---|---|
| `len(s)` | `U64` |
| `insert(s, value)` | `Set<T>` |
| `remove(s, value)` | `Set<T>` |
| `contains(s, value)` | `Bool` |
| `union(a, b)`, `intersect(a, b)`, `difference(a, b)` | `Set<T>` |

## `Dict<V>`

`Dict` has `Utf8` keys and preserves insertion order. It is built from a literal:
`["a": 1, "b": 2]`, or `[:]` for empty.

| Method (`dict.*`) | Result |
|---|---|
| `len(d)` | `U64` |
| `get(d, key)` | `V?` |
| `insert(d, key, value)` | `Dict<V>` |
| `remove(d, key)` | `Dict<V>` |
| `keys(d)` | `List<Utf8>` |
| `values(d)` | `List<V>` |
| `entries(d)` | `List<Pair<Utf8, V>>` |
| `contains_key(d, key)` | `Bool` |

Equality ignores order; display and iteration follow insertion order. Inserting an existing
key keeps its position and replaces the value.

## `Option<T>` and `Result<T, E>`

| `Option<T>` (`option.*`) | Result |
|---|---|
| `is_some(o)`, `is_none(o)` | `Bool` |
| `unwrap_or(o, default)` | `T` |
| `map(o, f)` | `Option<U>` |
| `and_then(o, f)` | `Option<U>`; the lambda must return an `Option` |

There is no `option.unwrap`.

| `Result<T, E>` (`result.*`) | Result |
|---|---|
| `is_ok(r)`, `is_err(r)` | `Bool` |
| `unwrap_or(r, default)` | `T` |
| `map(r, f)` | `Result<U, E>` |
| `map_err(r, f)` | `Result<T, F>` |
| `and_then(r, f)` | `Result<U, E>`; the lambda must return a `Result` |

There is no `result.unwrap`; use `match`, `?`, or `unwrap_or`.

## `json`

| Call (`json.*`) | Result |
|---|---|
| `json.parse(text)` | `Result<Value, Utf8>` (`text: Utf8`) |
| `json.stringify(value)` | `Utf8` |
| `json.pretty(value, indent)` | `Utf8` (`indent: U64`) |
| `json.number(text)` | `Option<JsonNumber>`; validates a JSON number lexeme |

`JsonNumber` stores the exact JSON number lexeme (including `1.50`, `-0`, and `1e2`) and
accepts the full JSON number grammar including exponents. `json.parse` classifies number
tokens by lexeme: an integer token fitting `I64` becomes `Value.Int(I64)`; every other
valid number token becomes `Value.Number(JsonNumber)`, and numeric range is never a parse
error. `\u0000` is accepted and preserved in `Utf8` strings. Objects become
`Value.Object(Dict<Value>)`, preserving key order. Malformed JSON, invalid strings,
trailing garbage, and nesting deeper than 128 fail.

`json.stringify` writes compact JSON and `JsonNumber` lexemes verbatim, escapes `\u0000`,
preserves object key order, and writes non-ASCII text as-is. `json.stringify` accepts only
`Value`; `json.parse` never returns `Bytes`; `Bytes` is not JSON data.

`Value` is the prelude enum (declared in package `value`):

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

Conversion from `JsonNumber` to `Decimal<S, W>` is exact-only with the same rules as
`utf8.parse_decimal`: optional fraction/exponent normalized exactly, excess trailing zeros
trimmed minimally, no rounding, and `None` when the value cannot be represented at the
contextual `(S, W)`.

## `eq` and `ord`

`eq.eq(a, b)` and `eq.ne(a, b)` are the generic equality operations and always return
`Bool`; the operators `==` and `!=` are sugar for them. `ord.cmp(a, b)` returns `Ordering`,
a prelude enum; `Ordering.Less`, `Ordering.Equal`, and `Ordering.Greater` are values.
`ord.lt`/`le`/`gt`/`ge(a, b)` return `Bool` and back the comparison operators. These
operations accept plain values only, require the corresponding built-in trait (`Eq` or
`Ord`), and go through `match`/`?` first when a value is a `Result`. `sort`, `Map`, and
`Set` use the same `Ordering` type internally.

## Built-in enums

`Ordering` (`Less`, `Equal`, `Greater`), `Value` (see above), `NumError`
(`DivisionByZero`, `Overflow`, `ScaleOverflow`, `NonTerminating`), and `Rounding`
(`HalfEven`, `HalfUp`, `Trunc`, `Floor`, `Ceil`) come from the prelude. `NumError` has no
payload or message function; its `Display` is deterministic structural data.

## `expect`

Only valid inside a `test` block:

| Call | Meaning |
|---|---|
| `expect.eq(a, b)` | values are equal; one `Result<T, NumError>` operand is unwrapped (`Err` fails the test), while two `Result` operands compare as values |
| `expect.not_equal(a, b)` | values differ; same `Result<T, NumError>` operand rule as `expect.eq` |
| `expect.true(x)` | value is `true` |
| `expect.false(x)` | value is `false` |

## Reserved names

Pseudo-package names are reserved keywords, so declaring your own `utf8 :: package { … }`
is a compile error. They are `int`, `decimal`, `eq`, `ord`, `utf8`, `list`, `map`, `dict`,
`set`, `array`, `option`, `result`, `display`, `json`, `expect`, `bytes` (and `value` for
the prelude). Reserved built-in type names are `U8`, `U16`, `U32`, `U64`, `U128`, `I8`,
`I16`, `I32`, `I64`, `I128`, `Decimal`, `Ascii`, `Utf8`, `Utf16`, `Utf32`, `Bytes`,
`JsonNumber`, `NumError`, and `Rounding`.

## Complete example

```lt
ledger :: package {
  export api total :: (amounts: List<Decimal<2, I64>>) -> Result<Decimal<2, I64>, NumError> {
    amounts.fold(0.00, (sum, amount) => sum + amount)
  }

  export api parse_total :: (text: Utf8) -> Option<Decimal<2, I64>> {
    utf8.parse_decimal(text)
  }
}
```
