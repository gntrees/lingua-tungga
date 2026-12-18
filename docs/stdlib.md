# Standard library

The standard library is built into the compiler. There is no import and no package to install. Every utility has a **canonical type-scoped path**: `str.len(s)`, `list.map(xs, f)`, `map.get(m, k)`, `option.unwrap(o)`, `display.to_string(v)`.

Receiver sugar (`xs.map(…)`, `s.len()`, `m.get(k)`, `o.is_some()`) is a pure desugaring to the same canonical call. The qualified form accepts the receiver as its first positional argument (`list.map(xs, …)`, `str.len(s)`).

Pseudo-package names are reserved: `str`, `list`, `map`, `dict`, `set`, `array`, `option`, `result`, `display`, `ord`, `json`, `expect`, `bytes`.

## Universal

| Call | Result |
|---|---|
| `display.to_string(value)` | `Str` for every value with `Display`; receiver sugar `value.to_string()` |
| user `to_string(receiver)` | overrides derived `Display`, including inside `${…}` |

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
| `unwrap(o)` | `T`, traps on `None` |
| `unwrap_or(o, default)` | `T` |
| `map(o, f)` | `Option<U>` |
| `and_then(o, f)` | `Option<U>`; the lambda must return an `Option` |

| `Result<T, E>` (`result.*`) | Result |
|---|---|
| `is_ok(r)`, `is_err(r)` | `Bool` |
| `unwrap(r)` | `T`, traps on `Err` |
| `unwrap_or(r, default)` | `T` |
| `map(r, f)` | `Result<U, E>` |
| `map_err(r, f)` | `Result<T, F>` |
| `and_then(r, f)` | `Result<U, E>`; the lambda must return a `Result` |

## `json`

| Call (`json.*`) | Result |
|---|---|
| `json.parse(text)` | `Result<Value, Str>` |
| `json.stringify(value)` | `Str` |
| `json.pretty(value, indent)` | `Str` |

`json.parse` reads integral numbers that fit in i64 as `Value.Int`, and objects as `Value.Object(Dict<Value>)`, preserving key order. Fractions, exponents, out-of-range integers, `\u0000`, trailing garbage, and nesting deeper than 128 are errors.

`json.stringify` writes compact JSON, follows `Dict` key order, and leaves non-ASCII text as-is.

`Value` is the prelude enum (declared in package `value`):

```lt
Value :: enum {
  Null
  Bool(Bool)
  Int(Int)
  Str(Str)
  Array(List<Value>)
  Object(Dict<Value>)
}
```

## `ord`

`ord.cmp(a, b)` returns `Ordering`, a prelude enum. `Ordering.Less`, `Ordering.Equal`, and `Ordering.Greater` are values; `sort`, `Map`, and `Set` use the same type internally.

## `expect`

Only valid inside a `test` block:

| Call | Meaning |
|---|---|
| `expect.eq(a, b)` | values are equal |
| `expect.not_equal(a, b)` | values differ |
| `expect.true(x)` | value is `true` |
| `expect.false(x)` | value is `false` |

## Complete example

```lt
{{#include ../playground/cases/collections/list_query.lt}}
```
