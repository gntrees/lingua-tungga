# Standard library

The standard library is built into the compiler. There is no import and no package to install. Every utility has a **canonical type-scoped path**: `str.len(s)`, `list.map(xs, f)`, `map.get(m, k)`, `option.unwrap_or(o, d)`, `display.to_string(v)`, `decimal.round(d, 2, Rounding.HalfEven)`.

Receiver sugar (`xs.map(…)`, `s.len()`, `m.get(k)`, `o.is_some()`) is a pure desugaring to the same canonical call. The qualified form accepts the receiver as its first positional argument (`list.map(xs, …)`, `str.len(s)`).

Pseudo-package names are reserved: `int`, `decimal`, `eq`, `ord`, `str`, `list`, `map`, `dict`, `set`, `array`, `option`, `result`, `display`, `json`, `expect`, `bytes` (and `value` for the prelude).

## Universal

| Call | Result |
|---|---|
| `display.to_string(value)` | `Str` for every value with `Display`; receiver sugar `value.to_string()` |
| user `to_string(receiver)` | overrides derived `Display`, including inside `${…}` |

## `Int` and `Decimal`

`Int` is checked i64; `Decimal` is an exact base-10 value with a signed `i128` coefficient
(full range, including `i128::MIN`) and `scale` in `0..=28`. Scale is preserved per value:
`Eq`/`Ord` compare numeric value ignoring scale, while `Display` keeps stored scale
(`1.50` displays `1.50`, `5.0` displays `5.0`). Built-in `Display`/`Eq`/`Ord` cannot be
overridden. `Int` widens implicitly to `Decimal` where `Decimal` is expected; there is no
`Decimal` → `Int` implicit conversion. `Float` and `math` remain removed.

Decimal literals are `digits.digits` with optional `_` separators inside digit runs
(`1.5`, `1_000.50`); there is no exponent literal. `1.` is `Int` field access, not a
literal, and `.5` is invalid. Raw input with more than 28 fractional digits trims only
excess trailing zeros minimally to reach scale 28; any non-zero digit beyond scale 28 is
rejected (compile error for literals, `None` for `str.parse_decimal`, `Err` for
`json.parse`), never rounded.

| Call (`int.*`) | Result |
|---|---|
| `add(a, b)`, `sub(a, b)`, `mul(a, b)`, `div(a, b)`, `rem(a, b)` | `Result<Int, NumError>`; checked, no wrapping |
| `neg(a)` | `Result<Int, NumError>`; `-Int.min` is `Err(Overflow)` |

`Int` overflow (including `Int.min / -1`) is `Err(Overflow)`; `/0` and `%0` are
`Err(DivisionByZero)`; `Int.min % -1` is `Ok(0)`. Division truncates toward zero and `%`
follows the dividend's sign.

| Call (`decimal.*`) | Result |
|---|---|
| `add(a, b)`, `sub(a, b)`, `mul(a, b)`, `div(a, b)`, `rem(a, b)` | `Result<Decimal, NumError>`; exact-only, no silent rounding |
| `neg(a)`, `abs(a)` | `Result<Decimal, NumError>`; `Err(Overflow)` on `i128::MIN` |
| `round(d, scale, mode)` | `Result<Decimal, NumError>` |
| `add_round(a, b, scale, mode)`, `sub_round(a, b, scale, mode)`, `mul_round(a, b, scale, mode)`, `div_round(a, b, scale, mode)` | `Result<Decimal, NumError>`; distinct names avoid same-name overloading |
| `from_int(Int)` | `Decimal` (total, scale 0) |
| `scale(Decimal)` | `Int`, stored scale |
| `to_int(Decimal)` | `Option<Int>`: `Some` only for an exact integer fitting `i64` |

`Decimal` arithmetic rules: `add`/`sub` align to the maximum scale and report `Overflow` if
the coefficient does not fit `i128`; `mul` uses the exact coefficient product with
`ScaleOverflow` above scale 28 and `Overflow` on coefficient overflow; `div` is exact-only
(`DivisionByZero`, `NonTerminating`, `ScaleOverflow`, `Overflow`; scale starts at
`max(operand scales)` and extends minimally until the remainder is 0); `rem` aligns to
`max(sa, sb)` (scaling may overflow), uses integer remainder truncating toward zero with
the dividend's sign, and keeps that scale (`5.50 % 2.0 = 1.50`, `-7.0 % 2.0 = -1.0`).

Explicit rounding functions require `scale` in `0..=28` else `Err(InvalidScale)`, return a
stored value at exactly the requested scale (padding zeros), and auto-propagate numeric
`Result` arguments. `Rounding` is `HalfEven`, `HalfUp` (ties away from zero), `Trunc`
(toward zero), `Floor` (`-infinity`), and `Ceil` (`+infinity`).

Arithmetic operators `+ - * / %` and unary `-` are sugar for these functions: two `Int`
operands use `int.*`, otherwise `decimal.*` with widening. Operators return
`Result<T, NumError>` and auto-propagate `Result<T, NumError>` operands at expression level
(evaluate left to right, return the first `Err` directly, otherwise unwrap and compute).
No auto-propagation applies to user functions or other error types.

`NumError` is a built-in enum: `DivisionByZero`, `Overflow`, `ScaleOverflow`,
`NonTerminating`, `InvalidScale`. It has no payload or message function; `Display` is
deterministic structural data. `Rounding` is also a built-in enum.

Comparisons `== != < <= > >=` always return `Bool` and are sugar for `eq.eq`/`eq.ne` and
`ord.lt`/`ord.le`/`ord.gt`/`ord.ge` (`ord.cmp` remains). They accept plain values only;
handle a `Result` operand first with `?` or `match`. A type without `Eq`/`Ord` is a compile
error.

## `Str`

`Str` is immutable UTF-8 text measured in Unicode code points and free of U+0000.
String literals containing `\u{0}` are rejected, and `json.parse` rejects `\u0000`.

| Method (`str.*`) | Result |
|---|---|
| `len(s)` | `Int`, number of Unicode code points |
| `trim(s)`, `trim_indent(s)` | `Str` |
| `lower(s)`, `upper(s)` | `Str` |
| `split(s, sep)` | `List<Str>` |
| `starts_with(s, prefix)`, `ends_with(s, suffix)`, `contains(s, needle)` | `Bool` |
| `replace(s, from, to)` | `Str` |
| `slice(s, start, end)` | `Str`, code-point indices |
| `chars(s)` | `List<Str>` |
| `parse_int(s)` | `Option<Int>` |
| `parse_decimal(s)` | `Option<Decimal>`: optional sign, digits, fraction, optional exponent; no underscores; rejects invalid, out-of-range, and unrepresentable values without rounding; excess trailing zeros trimmed only as above |

## `Bytes`

`Bytes` is an immutable byte sequence with no encoding or NUL invariant and no
literal syntax. Equality and ordering compare unsigned bytes lexicographically;
`Display` is `Bytes(1, 2)` (`Bytes()` when empty). `Bytes` is not JSON data.

| Method (`bytes.*`) | Result |
|---|---|
| `empty()` | `Bytes`, empty sequence |
| `from_str(s)` | `Bytes`, UTF-8 bytes of `Str` |
| `to_str(b)` | `Option<Str>`: `Some` only for valid UTF-8 without U+0000; `None` otherwise |
| `len(b)` | `Int`, byte count; receiver sugar `b.len()` |
| `get(b, i)` | `Option<Int>`, unsigned byte 0..255; negative or out of range is `None` |
| `slice(b, start, end)` | `Bytes`, byte indices; negative counts from end and clamps like `str.slice`; receiver sugar `b.slice(...)` |
| `concat(a, b)` | `Bytes`, concatenation; receiver sugar `a.concat(b)` |

`b.to_str()` and `b.get(i)` are receiver sugar for the same canonical calls. `Bytes`
is comparable and hashable, so it works as a `Map` key or `Set` element; it cannot
contain function values and has no user `to_string` override.

## `List<T>`

| Method (`list.*`) | Result |
|---|---|
| `len(xs)` | `Int` |
| `get(xs, index)` | `T?` |
| `push(xs, value)` | `List<T>` |
| `pop(xs)` | `T?` |
| `map(xs, f)` | `List<U>` |
| `filter(xs, f)` | `List<T>` |
| `fold(xs, initial, f)` | accumulator type |
| `any(xs, f)`, `all(xs, f)` | `Bool` |
| `sort(xs)`, `reverse(xs)` | `List<T>` |
| `sort_by(xs, f)` | `List<T>` |
| `enumerate(xs)` | `List<Pair<Int, T>>` |
| `zip(xs, other)` | `List<Pair<T, U>>` |
| `concat(xs, other)` | `List<T>` |
| `contains(xs, value)` | `Bool` |
| `index_of(xs, value)` | `Int?` |
| `join(xs, sep)` | `Str`, only for `List<Str>` |

## Fixed-size arrays

| Method (`array.*`) | Result |
|---|---|
| `len(xs)` | `Int` |
| `get(xs, index)` | `T?` (same as `xs[index]`) |

## Collection representations

Semantics are identical across targets, while generated libraries use native
host containers where the host preserves them. `List<T>` is a readonly array in
TypeScript, `list` in Python, and `[]T` in Go; `Dict<V>` is a native `Map` /
`dict` in TypeScript and Python and an insertion-ordered `lt.Dict` wrapper in
Go. Primitive-key `Map`/`Set` values use native `Map`/`Set` (TypeScript),
`dict`/`set` (Python), or `map` (Go) with sorted helpers; composite or
unhashable/non-comparable keys and elements use the minimal ordered-entry
fallback wrappers (`lt.LMap`/`lt.LSet`, `_lt.LMap`/`_lt.LSet`,
`lt.Map`/`lt.Set`). Display, `Eq`, and `Ord` keep `List` versus fixed `Array`,
sorted `Map`/`Set` versus insertion-ordered `Dict`, and structural key
semantics on every target. See [native-types.md](design/native-types.md).

## `Map<K, V>` and `Set<T>`

`Map` is ordered by key and `Set` by element. Build one from `map.empty()` / `set.empty()`; there is no literal.

| `Map<K, V>` (`map.*`) | Result |
|---|---|
| `len(m)` | `Int` |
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
| `len(s)` | `Int` |
| `insert(s, value)` | `Set<T>` |
| `remove(s, value)` | `Set<T>` |
| `contains(s, value)` | `Bool` |
| `union(a, b)`, `intersect(a, b)`, `difference(a, b)` | `Set<T>` |

## `Dict<V>`

`Dict` has `Str` keys and preserves insertion order. It is built from a literal: `["a": 1, "b": 2]`, or `[:]` for empty.

| Method (`dict.*`) | Result |
|---|---|
| `len(d)` | `Int` |
| `get(d, key)` | `V?` |
| `insert(d, key, value)` | `Dict<V>` |
| `remove(d, key)` | `Dict<V>` |
| `keys(d)` | `List<Str>` |
| `values(d)` | `List<V>` |
| `entries(d)` | `List<Pair<Str, V>>` |
| `contains_key(d, key)` | `Bool` |

Equality ignores order; display and iteration follow insertion order. Inserting an existing key keeps its position and replaces the value.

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
| `json.parse(text)` | `Result<Value, Str>` |
| `json.stringify(value)` | `Str` |
| `json.pretty(value, indent)` | `Str` |

`json.parse` keeps `Result<Value, Str>` and classifies number tokens by lexeme. A plain
integer token (no `.` and no `e`/`E`) becomes `Value.Int` if it fits `i64`; a plain integer
outside `i64` is accepted as `Value.Decimal` at scale 0 if it fits `Decimal` (i128
coefficient at scale 0), else `Err`. A token containing `.` or `e`/`E` becomes
`Value.Decimal` if exactly representable: the exponent normalizes to coefficient and scale,
excess trailing zeros beyond 28 fractional digits are trimmed only minimally, no rounding
is allowed, and anything unrepresentable is `Err`. Objects become
`Value.Object(Dict<Value>)`, preserving key order. `\u0000` is rejected because `Str`
forbids U+0000; duplicate keys keep the last value; trailing garbage, `\u0000`, and
nesting deeper than 128 are errors. `Bytes` is not JSON data.

`json.stringify` writes compact JSON, follows `Dict` key order, and leaves non-ASCII text
as-is. `Value.Int` stringifies as a plain integer. `Value.Decimal` with scale > 0
stringifies with a decimal point preserving the stored scale; `Value.Decimal` with scale 0
stringifies with `e0` appended (for example `1000e0`), so JSON round-trips both type and
scale. `json.stringify` accepts only `Value`.

`Value` is the prelude enum (declared in package `value`):

```lt
Value :: enum {
  Null
  Bool(Bool)
  Int(Int)
  Decimal(Decimal)
  Str(Str)
  Array(List<Value>)
  Object(Dict<Value>)
}
```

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
(`DivisionByZero`, `Overflow`, `ScaleOverflow`, `NonTerminating`, `InvalidScale`), and
`Rounding` (`HalfEven`, `HalfUp`, `Trunc`, `Floor`, `Ceil`) come from the prelude.
`NumError` has no payload or message function; its `Display` is deterministic structural
data.

## `expect`

Only valid inside a `test` block:

| Call | Meaning |
|---|---|
| `expect.eq(a, b)` | values are equal; one `Result<T, NumError>` operand is unwrapped (`Err` fails the test), while two `Result` operands compare as values |
| `expect.not_equal(a, b)` | values differ; same `Result<T, NumError>` operand rule as `expect.eq` |
| `expect.true(x)` | value is `true` |
| `expect.false(x)` | value is `false` |

## Reserved names

Pseudo-package names are reserved keywords, so declaring your own `str :: package { … }` is
a compile error. They are `int`, `decimal`, `eq`, `ord`, `str`, `list`, `map`, `dict`,
`set`, `array`, `option`, `result`, `display`, `json`, `expect`, `bytes` (and `value` for
the prelude). Reserved built-in type names are `Decimal`, `NumError`, `Rounding`, and
`Bytes`.

Within a spec version, stdlib additions are not breaking changes as long as old signatures
are preserved; v4.0 is a breaking redesign that removes `option.unwrap`/`result.unwrap`
and changes numeric arithmetic to return `Result`.

## Complete example

```lt
{{#include ../playground/cases/collections/list_query.lt}}
```
