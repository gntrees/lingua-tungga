# Standard library

The standard library ships with the compiler as the built-in dependency key `std`.
It is **not** ambient: every stdlib package must be used explicitly from `std`:

```lt
list, map, utf8 :: use "std"
```

Item lists and re-exposure use source-first **Use declarations** too; re-exposure is
listed in the trailing `expose` block:

```lt
json { Value as JSONValue, parse as parse_json }, utf8 { len as text_len } :: use "std"
expose { JSONValue }
```

`std` needs no `lt.toml` entry, no lock entry, no network access, and no vendoring;
it is the only reserved dependency key. A user package may still be named `list`,
`map`, `json`, `std`, or `value` — `(root, list)` and `(std, list)` are distinct
packages. There are no ambient pseudo-packages and no hidden `value` prelude.

## Core vs library types

Core types and protocols are always available and never need a use declaration:

- Types: `Bool`, `U8`, `U16`, `U32`, `U64`, `U128`, `I8`, `I16`, `I32`, `I64`,
  `I128`, `Decimal<S, W>`, `Ascii`, `Utf8`, `Utf16`, `Utf32`, `Bytes`,
  `Option<T>`, `Result<T, E>`, `NumError`, `Pair<A, B>`.
- Constructors `Some`, `None`, `Ok`, `Err` are core expression/pattern syntax.
- Core syntax and protocols: literals (`[...]` produces `List`, `[:]` / `["k": v]`
  produces `Dict`), checked arithmetic and bitwise/shift operators, comparisons,
  `?`, `match`, patterns, indexing `xs[i]`, numeric conversion receivers
  `x.to_<T>()` / `x.try_to_<T>()`, text/bytes conversion receivers
  (`x.to_utf8()`, `x.to_ascii()`, `x.to_utf16[_le|_be]()`,
  `x.to_utf32[_le|_be]()`, `x.to_bytes[_le|_be]()`), and template interpolation
  `${...}` using the core `Display` protocol.

Library types are owned by `std` packages and must be brought in with a use
declaration (or qualified) when named in a type annotation:

| Type | `std` package |
|---|---|
| `List<T>` | `list` |
| `Map<K, V>`, `Entry<K, V>` | `map` |
| `Dict<V>` | `dict` |
| `Set<T>` | `set` |
| `Ordering` | `ord` |
| `Rounding` | `decimal` |
| `Value`, `JsonNumber` | `json` |

For example, an annotation `List<Utf8>` needs `list { List } :: use "std"`
(or `list.List<Utf8>`), and `Map<K, V>` needs `map { Map } :: use "std"`
(or `map.Map<K, V>`). Literals `[...]` and `[:]` still produce the library
`List`/`Dict` types even before their type names are in scope.

## Package map

`Home for` is the built-in receiver type whose receiver functions live in that
package. Renaming a package with `as` or destructuring does not change which
receiver functions it enables.

| `std` package | Home for | Exported types | Exported functions |
|---|---|---|---|
| `display` | — | — | `to_string(value)` |
| `int` | — | — | `add`, `sub`, `mul`, `div`, `rem`, `neg`, `abs` on fixed-width integers |
| `decimal` | — | `Rounding` | `add`, `sub`, `mul`, `div`, `rem`, `neg`, `abs`, `round`, `add_round`, `sub_round`, `mul_round`, `div_round`, `from_<fixedint>`, `from_json_number` |
| `utf8` | `Utf8` | — | `len`, `byte_len`, `utf16_len`, `get`, `trim`, `trim_indent`, `lower`, `upper`, `split`, `starts_with`, `ends_with`, `contains`, `find`, `lines`, `repeat`, `replace`, `slice`, `chars`, `parse_int`, `parse_decimal`, `parse`, `parse_bool` |
| `ascii` | `Ascii` | — | `len`, `get`, `slice`, `chars` |
| `utf16` | `Utf16` | — | `len`, `get`, `slice`, `chars` |
| `utf32` | `Utf32` | — | `len`, `get`, `slice`, `chars` |
| `bytes` | `Bytes` | — | `empty`, `from_utf8`, `from_ascii`, `from_utf16_le`, `from_utf16_be`, `from_utf32_le`, `from_utf32_be`, `to_utf8`, `to_ascii`, `to_utf16_le`, `to_utf16_be`, `to_utf32_le`, `to_utf32_be`, `len`, `get`, `slice`, `concat`, endian `get_*`/`put_*` helpers for `u`/`i` × `8/16/32/64/128` |
| `hex` | — | — | `encode(Bytes) -> Utf8`, `decode(Utf8) -> Option<Bytes>` |
| `base64` | — | — | `encode(Bytes) -> Utf8`, `decode(Utf8) -> Option<Bytes>` |
| `list` | `List<T>` | `List<T>` | `len`, `get`, `push`, `pop`, `map`, `filter`, `fold`, `any`, `all`, `sort`, `sort_by`, `reverse`, `enumerate`, `zip`, `concat`, `contains`, `index_of`, `join`, `slice`, `take`, `drop`, `flat_map`, `unique`, `min`, `max` |
| `map` | `Map<K, V>` | `Map<K, V>`, `Entry<K, V>` | `empty`, `from`, `len`, `get`, `insert`, `remove`, `keys`, `values`, `entries`, `contains_key` |
| `dict` | `Dict<V>` | `Dict<V>` | `empty`, `len`, `get`, `insert`, `remove`, `keys`, `values`, `entries`, `contains_key` |
| `set` | `Set<T>` | `Set<T>` | `empty`, `len`, `insert`, `remove`, `contains`, `union`, `intersect`, `difference`, `is_subset`, `is_superset`, `symmetric_difference` |
| `array` | `T[N]` (core syntax) | — | `len`, `get` |
| `option` | `Option<T>` | — | `is_some`, `is_none`, `unwrap_or`, `map`, `and_then`, `ok_or`, `filter`, `or_else` |
| `result` | `Result<T, E>` | — | `is_ok`, `is_err`, `unwrap_or`, `map`, `map_err`, `and_then`, `or_else`, `unwrap_or_else` |
| `eq` | — | — | `eq`, `ne` |
| `ord` | — | `Ordering` | `cmp`, `lt`, `le`, `gt`, `ge` |
| `json` | — | `Value`, `JsonNumber` | `parse`, `stringify`, `pretty`, `number` |
| `expect` | — | — | `eq`, `not_equal`, `true`, `false`, `contains`, `some`, `none`, `ok`, `err` (valid only in tests) |

## Tooling support status

The shared pure Rust interpreter (`lt-interp`, used by `lt call`, config
overlay evaluation, and verifier execution) implements all Wave 1 and Wave 2
helpers, the Wave 3 `list` helpers (`slice`, `take`, `drop`, `flat_map`,
`unique`, `min`, `max`), plus host-only `Decimal`, `Bytes`, and `JsonNumber`
values: JSON,
decimal arithmetic/rounding/parsing, bytes operations including endian helpers
and text conversions, `hex`/`base64`, the Option/Result combinators,
`utf8.parse`/`utf8.parse_bool`, and `expect.*` shape predicates. Canonical JSON
for `lt call --json` stays unchanged (Decimal as a canonical string, `Bytes` as
byte integers, `JsonNumber` as its exact lexeme). Pure-LT config overlays accept
this same host-only surface; `std.fs`, `std.net`, `std.env`, and other
unavailable packages remain preflight errors with file/line diagnostics.

The `lt verify` shared support catalog drives both the verifier IR interpreter
and the five native tier-1 harness generators. Portable Wave 1 helpers, the
Wave 2 option/result combinators, `utf8.parse`, `utf8.parse_bool`,
`expect.some`/`none`/`ok`/`err`, and the Wave 3 `list` helpers execute with
runtimes-matching semantics in both. Host-only values (`Decimal`, `Bytes`,
`JsonNumber`, `utf8.parse_decimal`, and `hex`/`base64` calls requiring `Bytes`)
work through the shared verifier IR
interpreter; target-generated harnesses keep an explicit
`unknown: unsupported-construct` status for them rather than diverging. See
`crates/lt-verify/README.md` for the exact supported-fragment list.

## Receiver sugar

A receiver call `xs.map(f)` is sugar for the canonical `list.map(xs, f)` call,
but only when the receiver type's home package is used in the current
package:

```lt
report :: package {
  list, utf8 :: use "std"

  lengths :: (rows: list.List<Utf8>) -> list.List<U64> { rows.map((r) => utf8.len(r)) }

  expose { lengths }
}
```

- `xs.map(f)` requires `list`; `m.get(k)` requires `map`; `s.len()` requires
  `utf8`; `b.get(i)` requires `bytes`; `o.is_some()` requires `option`;
  `x.to_string()` requires `display` unless the receiver's own package declares
  a user `to_string`.
- Using an alias still enables receiver sugar:
  `list as rows :: use "std"` enables `xs.map(f)`. Destructuring does not
  restrict which receiver functions are enabled once the package is used.
- `Bytes.encode()` and `Utf8.decode()` resolve to `hex` or `base64` when exactly
  one of those two packages is used in the current package (package aliases and
  item lists count). Using both is an ambiguity compile error; using neither is
  a missing-use/no-method compile error. Explicit `hex.encode`/`hex.decode` and
  `base64.encode`/`base64.decode` calls remain available.
- Missing the home package is a compile error with a suggested fix, e.g.
  `add list :: use "std" to this package`.
- User receiver procedures on user types keep the same-package rule.
- Core conversion receivers (`x.to_U8()`, `x.to_utf8()`, `x.to_bytes_le()`)
  stay available without use declarations.

## Display, interpolation, and `expect`

- `${expr}` template interpolation uses the core `Display` protocol and needs
  no use declaration. A user-defined receiver `to_string` in the receiver type's package
  overrides the derived `Display`, including inside interpolation.
- `display.to_string(v)` requires using `display` from `std`.
- `x.to_string()` requires `display`, unless the receiver's own package declares
  a user `to_string` override.
- `expect.*` assertions are valid only inside a `test` block and require
  using `expect` from `std`.

## Use declarations, unused checks, and formatting

- There is no wildcard use declaration: `*` is not a valid source package and
  `* :: use ...` is a compile error. `import` and `export` are ordinary identifiers;
  old syntax is rejected with migration diagnostics.
- Unused checking is strict and **per package spec**: in
  `list as arr, map as obj :: use "std"`, using only `arr` reports
  `map as obj` as unused. A spec is used when its qualifier binding is
  referenced, any destructured item binding is referenced, or any listed item is
  re-exposed through the package's `expose` block.
- The item list is checked at declaration level: `json { Value, parse } :: use "std"`
  is considered used when at least one of its bindings is referenced; there is
  no per-item unused error for non-re-exposed items. Re-exposed items are
  always considered used.
- Canonical formatter: one use declaration per line (comma multi-import
  stays on one line), specs separated by `, ` and sorted alphabetically by
  source package name, item order preserved, and items rendered
  `name as alias` with alias only when different.
  Use declarations remain sorted by dependency/source package, preserving
  blank-line subgroups. Comments attach at the start of a declaration line
  only; comments between comma specs or between items are rejected by the
  parser/formatter. Formatting twice is byte-identical.

## Universal (`display`)

| Call | Result |
|---|---|
| `display.to_string(value)` | `Utf8` for every value with `Display`; receiver sugar `value.to_string()` requires `display` (or a user override) |
| user `to_string(receiver)` | overrides derived `Display`, including inside `${…}` |

## Fixed-width integers (`int`)

`U8`, `U16`, `U32`, `U64`, `U128`, `I8`, `I16`, `I32`, `I64`, and `I128` are
core checked two's-complement primitives. Integer literals are contextually
typed and default to `I64`; a literal outside the target type's range is a
compile error. There is no implicit conversion between fixed-width types.
Canonical stdlib sizes are `U64` for lengths and indices, `U8` for byte values,
and `U32` for code points.

Arithmetic operators and conversions are core and need no use declaration. The explicit
function forms below require `int :: use "std"`:

| Call (`int.*`) | Result |
|---|---|
| `add(a, b)`, `sub(a, b)`, `mul(a, b)`, `div(a, b)`, `rem(a, b)` | `Result<T, NumError>` for fixed-width operand type `T` |
| `neg(a)` | `Result<T, NumError>`; minimum value is `Err(Overflow)` |
| `abs(a)` | `Result<T, NumError>`; unsigned returns `Ok(a)`, signed minimum returns `Err(Overflow)` |

`+ - * / %` and unary `-` are sugar for these functions. Overflow (including
`MIN / -1`) is `Err(Overflow)`; `/0` and `%0` are `Err(DivisionByZero)`;
`MIN % -1` is `Ok(0)`. Division truncates toward zero and `%` follows the
dividend's sign. Bitwise `& | ^ ~` operates on the same fixed-width type;
`<< >>` take a `U64` count and use `n % width`, with arithmetic right shift for
signed and logical right shift for unsigned.

| Core conversion | Result |
|---|---|
| `x.to_<T>()` | fixed-width `T`; wraps/truncates to the low bits |
| `x.try_to_<T>()` | `Option<T>`; `Some` only when representable |
| `bytes` endian helpers | little- and big-endian encode/decode for every width, including 128-bit |

There are no `to_int` or `from_int` helpers.

## `Decimal<S, W>` (`decimal`)

`Decimal<S, W>` is a core exact fixed-scale base-10 type: the runtime value is
the coefficient of width `W` (`I64` or `I128`), and scale `S` (`0..=28`) is in
the type. `Decimal<S>` is sugar for `Decimal<S, I128>`. Scale and width out of
range are compile errors. `Eq`/`Ord` compare values of the same `(S, W)` and
`Display` renders the fixed scale with zero padding. Built-in
`Display`/`Eq`/`Ord` cannot be overridden.

Decimal literals are contextually typed; unconstrained, the scale is the written
fractional digit count and `W = I128`. Non-zero digits beyond `S` are a compile
error; excess trailing zeros may be trimmed. Fixed-width integers do not
implicitly convert to Decimal. The `Rounding` type and all explicit decimal
functions require `decimal :: use "std"` (or destructuring/qualification).

| Call (`decimal.*`) | Result |
|---|---|
| `add(a, b)`, `sub(a, b)`, `div(a, b)`, `rem(a, b)` | `Result<Decimal<S, W>, NumError>`; operands same `(W, S)` |
| `mul(a, b)` | `Result<Decimal<S1 + S2, W>, NumError>`; `S1 + S2 > 28` is a compile error |
| `neg(a)`, `abs(a)` | `Result<Decimal<S, W>, NumError>`; coefficient minimum is `Err(Overflow)` |
| `round(d, mode)` | `Result<Decimal<S, W>, NumError>`; target `S/W` from context |
| `add_round(a, b, mode)`, `sub_round(a, b, mode)`, `mul_round(a, b, mode)`, `div_round(a, b, mode)` | `Result<Decimal<S, W>, NumError>`; target `S/W` from context; distinct names avoid same-name overloading |
| `from_<fixedint>(x)` | `Result<Decimal<S, W>, NumError>` for every fixed-width integer type; `S/W` from context |
| `from_json_number(n)` | `Option<Decimal<S, W>>` exact-only from `JsonNumber`; `S/W` from context; `None` when unrepresentable at the target `(S, W)` |

`Decimal` arithmetic is exact-only and never rounds silently: `add`/`sub` use
checked coefficients; `div` is exact at scale `S` (`DivisionByZero`,
`NonTerminating`, `ScaleOverflow`, `Overflow`); `rem` stays at scale `S` with
the dividend's sign and zero divisor error; `neg`/`abs` report `Overflow` at the
coefficient minimum. Operations only combine the same `(W, S)`. Cross-scale or
cross-width conversion is explicit: widening is checked for overflow, narrowing
is exact-only, and rounding goes through the explicit rounding functions. A
rounding call needs a contextual target `(S, W)`; without context it is a
compile error.

Explicit rounding functions return a value exactly at the contextual target
scale and auto-propagate numeric `Result` arguments. `Rounding` is exposed by
`decimal`: `HalfEven`, `HalfUp` (ties away from zero), `Trunc` (toward zero),
`Floor` (`-infinity`), and `Ceil` (`+infinity`).

Arithmetic operators `+ - * / %` and unary `-` are core sugar for these functions
and return `Result<T, NumError>`, auto-propagating `Result<T, NumError>`
operands at expression level (evaluate left to right, return the first `Err`
directly, otherwise unwrap and compute). No auto-propagation applies to user
functions or other error types.

`NumError` is a core enum: `DivisionByZero`, `Overflow`, `ScaleOverflow`,
`NonTerminating`. `InvalidScale` is removed because scale is a compile-time type
parameter. `NumError` has no payload or message function; `Display` is
deterministic structural data.

Comparisons `== != < <= > >=` are core sugar for `eq.eq`/`eq.ne` and
`ord.lt`/`ord.le`/`ord.gt`/`ord.ge` (`ord.cmp` remains). Plain operands return
`Bool`. If any operand is `Result<T, NumError>`, operands evaluate left to right,
the first `Err` is returned directly, and a successful comparison yields
`Result<Bool, NumError>`; `&&`, `||`, `!`, and `if` conditions remain `Bool`.
Ordering accepts fixed-width integers of the same type, `Decimal` of the same
`(S, W)`, text types, and `Bytes`; a type without `Eq`/`Ord` is a compile error.
The explicit `eq`/`ord` functions accept plain values only and require using
those packages.

## Text types and `utf8`, `ascii`, `utf16`, `utf32`

`Ascii`, `Utf8`, `Utf16`, and `Utf32` are core immutable text types. `Utf8` is
valid UTF-8 and supports all full text operations through the `utf8` package.
`Ascii` (bytes `0x00..=0x7F`), `Utf16` (16-bit code units, unpaired surrogates
allowed), and `Utf32` (Unicode scalar values) support unit-level operations
through their packages and explicit conversions. `Utf8` and `Utf32` reject lone
surrogates; `Utf16` and `Bytes` preserve them. All text types allow U+0000,
string literals produce `Utf8`, `\u{0}` is allowed, templates/interpolation
produce `Utf8`, and `Dict` keys are `Utf8`. Conversions between text types and
`Bytes` are explicit core conversion receivers; `bytes` package functions
`bytes.to_utf8` and `bytes.from_utf8` replace the old string byte conversions.

The table below requires using `utf8` from `std` (as a qualifier, `utf8 :: use "std"`, or with an item list):

| Method (`utf8.*`) | Result |
|---|---|
| `len(s)` | `U64`, number of Unicode scalar values |
| `byte_len(s)` | `U64`, number of UTF-8 bytes (NUL counts) |
| `utf16_len(s)` | `U64`, number of UTF-16 code units (astral scalar = 2) |
| `get(s, i)` | `Option<Utf8>`, one Unicode scalar value at index `U64` |
| `trim(s)` | `Utf8`, trims only ASCII whitespace `' '`, `\t`, `\n`, `\r` |
| `trim_indent(s)` | `Utf8`, canonical Unicode White_Space dedent: drop one leading empty line and trailing whitespace-only lines, then remove the minimum leading White_Space scalar count from each remaining line; content-line trailing spaces are preserved |
| `lower(s)`, `upper(s)` | `Utf8`, ASCII-only case mapping; non-ASCII scalar values unchanged |
| `split(s, sep)`, `lines(s)` | `List<Utf8>`; `lines` splits on LF, strips one trailing CR per line, drops a final empty element for LF-terminated input, and maps empty input to `[]` |
| `starts_with(s, prefix)`, `ends_with(s, suffix)`, `contains(s, needle)` | `Bool` |
| `find(s, needle)` | `Option<U64>`, first scalar-value index; empty needle is `Some(0)` |
| `repeat(s, n)` | `Utf8`, `n` copies; `n = 0` is empty; results over `2^53-1` bytes fail deterministically with `utf8.repeat length overflow` |
| `replace(s, from, to)` | `Utf8` |
| `slice(s, start, end)` | `Utf8`, scalar-value indices |
| `chars(s)` | `List<Utf8>` |
| `parse_int(s)` | `Option<I64>`: ASCII whitespace trim, optional sign, ASCII digits only, no underscores, leading zeros/`-0`; out-of-range or malformed is `None` |
| `parse(s)` | `Option<T>` for contextual fixed-width integer `T`: ASCII whitespace trim, optional `+`/`-` for signed types, optional `+` and no `-`/`-0` for unsigned types, ASCII digits only, no underscores, leading zeros allowed; out-of-range or malformed is `None`; missing or non-integer context is a compile error |
| `parse_bool(s)` | `Option<Bool>`: ASCII whitespace trim, exactly lowercase `true` or `false`; anything else is `None` |
| `parse_decimal(s)` | `Option<Decimal<S, W>>`: no surrounding whitespace, optional sign, digits, fraction, optional exponent; no underscores; rejects invalid, out-of-range, and unrepresentable values without rounding; excess trailing zeros trimmed only as above; target `S/W` from context |

The other text packages expose unit-level operations after using them from
`std`:

| Package | Functions |
|---|---|
| `ascii` | `len`, `get`, `slice`, `chars` on `Ascii` |
| `utf16` | `len`, `get`, `slice`, `chars` on `Utf16` |
| `utf32` | `len`, `get`, `slice`, `chars` on `Utf32` |

## `Bytes` (`bytes`)

`Bytes` is a core immutable byte sequence with no encoding or NUL invariant.
It has a core literal `b"..."` whose content is printable ASCII, `\`, `\"`,
`\n`, `\r`, `\t`, or `\xHH` escapes; raw non-ASCII and other escapes are
rejected, and the formatter canonicalizes `\xHH` to lowercase. Equality and
ordering compare unsigned bytes lexicographically; `Display` is `Bytes(1, 2)`
(`Bytes()` when empty). `Bytes` is not JSON data. The functions below require
`bytes :: use "std"` (or a qualifier/item use declaration).

| Method (`bytes.*`) | Result |
|---|---|
| `empty()` | `Bytes`, empty sequence |
| `from_utf8(s)` | `Bytes`, UTF-8 bytes of `Utf8` |
| `from_ascii(s)`, `from_utf16_le(s)`, `from_utf16_be(s)`, `from_utf32_le(s)`, `from_utf32_be(s)` | `Bytes` |
| `to_utf8(b)` | `Option<Utf8>`: `Some` only for valid UTF-8; NUL is preserved |
| `to_ascii(b)`, `to_utf16_le(b)`, `to_utf16_be(b)`, `to_utf32_le(b)`, `to_utf32_be(b)` | `Option<...>` / `Result` validation of the target encoding |
| `len(b)` | `U64`, byte count; receiver sugar `b.len()` |
| `get(b, i)` | `Option<U8>`, unsigned byte 0..255; out of range is `None` |
| `slice(b, start, end)` | `Bytes`, byte indices; receiver sugar `b.slice(...)` |
| `concat(a, b)` | `Bytes`, concatenation; receiver sugar `a.concat(b)` |
| endian helpers | little-/big-endian read and build for every fixed width, including 128-bit |

`b.to_utf8()` (core conversion) and `b.get(i)` (receiver sugar from the `bytes`
package) are valid under the same rules. `Bytes` is comparable and works as a
`Map` key or `Set` element; it cannot contain function values and has no user
`to_string` override.

## `hex` and `base64`

Both packages require `hex :: use "std"` / `base64 :: use "std"` for their
qualified calls and support receiver sugar (`b.encode()`, `s.decode()`).
Receiver sugar resolves to `hex` or `base64` only when exactly one of the two
packages is used in the current package (aliases and item lists count): using
both is an ambiguity compile error (`... is ambiguous: both std packages hex and
base64 are imported`), and using neither reports a missing-use/no-method
diagnostic. Explicit qualified calls (`hex.encode(b)`, `base64.decode(s)`)
remain available.

| Call | Result |
|---|---|
| `hex.encode(b)` | `Utf8`, lowercase hexadecimal (`00`..`ff`); empty bytes encode to `""` |
| `hex.decode(s)` | `Option<Bytes>`; accepts lowercase and uppercase digits, returns `Some(empty)` for `""`, and returns `None` for odd length, invalid characters, whitespace, or `0x`/`0X` prefixes |
| `base64.encode(b)` | `Utf8`, standard RFC 4648 alphabet `A-Za-z0-9+/` with canonical `=` padding |
| `base64.decode(s)` | `Option<Bytes>`; strict: requires canonical padding and alphabet, rejects whitespace, URL-safe characters, extra padding, and non-zero trailing padding bits |

## `List<T>` (`list`)

`List<T>` is exposed by `list`; annotations naming `List` need the `list`
use declaration (or `list.List`). All functions below require
`list :: use "std"`.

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
| `slice(xs, start, end)` | `List<T>`; `start`/`end: U64`, both clamped to the list length; returns an empty list when `start > end` |
| `take(xs, n)` | `List<T>`; `n: U64` clamped to the list length; returns a new prefix list |
| `drop(xs, n)` | `List<T>`; `n: U64` clamped to the list length; returns a new suffix list |
| `flat_map(xs, f)` | `List<U>`; `f: (T) -> List<U>`; preserves source and produced-list order |
| `unique(xs)` | `List<T>`; requires `Eq`; keeps the first occurrence of each value in original order |
| `min(xs)` | `Option<T>`; requires `Ord`; `None` for empty input; returns the first occurrence on ties |
| `max(xs)` | `Option<T>`; requires `Ord`; `None` for empty input; returns the first occurrence on ties |

`slice`, `take`, `drop`, `flat_map`, and `unique` return fresh lists and never
mutate their input. `unique`, `min`, and `max` reject values containing
function values or opaque handles at compile time because such values lack
`Eq`/`Ord`. All seven helpers support receiver sugar (`xs.slice(...)`,
`xs.take(...)`, `xs.drop(...)`, `xs.flat_map(...)`, `xs.unique()`, `xs.min()`,
`xs.max()`) and require the `list` use declaration.

## Fixed-size arrays (`array`)

`T[N]` is core array syntax; its receiver functions belong to the `array`
package (`array :: use "std"`). Indexing `xs[i]` is core.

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

## `Map<K, V>` (`map`) and `Set<T>` (`set`)

`Map` is ordered by key and `Set` by element. Build one from `map.empty()` /
`set.empty()`; there is no literal. `Map`, `Entry`, and their functions require
`map :: use "std"`; `Set` and its functions require `set :: use "std"`.

| `Map<K, V>` (`map.*`) | Result |
|---|---|
| `empty()` | `Map<K, V>` |
| `from(entries)` | `Map<K, V>` from `List<Entry<K, V>>` |
| `len(m)` | `U64` |
| `get(m, key)` | `V?` |
| `insert(m, key, value)` | `Map<K, V>` |
| `remove(m, key)` | `Map<K, V>` |
| `keys(m)` | `List<K>` |
| `values(m)` | `List<V>` |
| `entries(m)` | `List<Pair<K, V>>` |
| `contains_key(m, key)` | `Bool` |

`Entry<K, V> { key: K, value: V }` is exposed by `map` (use `map { Entry }`
or qualify `map.Entry` after using `map`). It is not a prelude type.

| `Set<T>` (`set.*`) | Result |
|---|---|
| `len(s)` | `U64` |
| `insert(s, value)` | `Set<T>` |
| `remove(s, value)` | `Set<T>` |
| `contains(s, value)` | `Bool` |
| `union(a, b)`, `intersect(a, b)`, `difference(a, b)` | `Set<T>` |
| `is_subset(a, b)`, `is_superset(a, b)` | `Bool` |
| `symmetric_difference(a, b)` | `Set<T>` |

## `Dict<V>` (`dict`)

`Dict` is exposed by `dict` and requires `dict :: use "std"` for the type
name and operations. It has `Utf8` keys and preserves insertion order. It is
built from a core literal: `["a": 1, "b": 2]`, or `[:]` for empty.

| Method (`dict.*`) | Result |
|---|---|
| `empty()` | `Dict<V>`, element type from context |
| `len(d)` | `U64` |
| `get(d, key)` | `V?` |
| `insert(d, key, value)` | `Dict<V>` |
| `remove(d, key)` | `Dict<V>` |
| `keys(d)` | `List<Utf8>` |
| `values(d)` | `List<V>` |
| `entries(d)` | `List<Pair<Utf8, V>>` |
| `contains_key(d, key)` | `Bool` |

Equality ignores order; display and iteration follow insertion order. Inserting an
existing key keeps its position and replaces the value.

## `Option<T>` (`option`) and `Result<T, E>` (`result`)

`Option`/`Result` types, `T?`, `Some`, `None`, `Ok`, and `Err` are core. The
helper functions below require `option :: use "std"` or
`result :: use "std"` (receiver sugar is gated the same way).

| `Option<T>` (`option.*`) | Result |
|---|---|
| `is_some(o)`, `is_none(o)` | `Bool` |
| `unwrap_or(o, default)` | `T` |
| `map(o, f)` | `Option<U>` |
| `and_then(o, f)` | `Option<U>`; the lambda must return an `Option` |
| `ok_or(o, err)` | `Result<T, E>`; `Some(v)` maps to `Ok(v)`, `None` to `Err(err)` with eager `err` |
| `filter(o, pred)` | `Option<T>`; keeps `Some(v)` only when `pred(v)` is true, and leaves `None` as `None` |
| `or_else(o, f)` | `Option<T>`; `f: () -> Option<T>` is evaluated only for `None` |

There is no `option.unwrap`.

| `Result<T, E>` (`result.*`) | Result |
|---|---|
| `is_ok(r)`, `is_err(r)` | `Bool` |
| `unwrap_or(r, default)` | `T` |
| `map(r, f)` | `Result<U, E>` |
| `map_err(r, f)` | `Result<T, F>` |
| `and_then(r, f)` | `Result<U, E>`; the lambda must return a `Result` |
| `or_else(r, f)` | `Result<T, F>`; `f: (E) -> Result<T, F>` is evaluated only for `Err` |
| `unwrap_or_else(r, f)` | `T`; returns the `Ok` value, or evaluates `f: (E) -> T` for `Err` |

There is no `result.unwrap`; use `match`, `?`, or `unwrap_or`.

## `json`

All JSON types and functions require using `json` from `std` (either as a
qualifier, `json :: use "std"`, or with an item list such as
`json { Value, JsonNumber } :: use "std"`).

| Call (`json.*`) | Result |
|---|---|
| `parse(text)` | `Result<Value, Utf8>` (`text: Utf8`) |
| `stringify(value)` | `Utf8` |
| `pretty(value, indent)` | `Utf8` (`indent: U64`) |
| `number(text)` | `Option<JsonNumber>`; validates a JSON number lexeme |

`JsonNumber` is exposed by `json` and stores the exact JSON number lexeme
(including `1.50`, `-0`, and `1e2`) and accepts the full JSON number grammar
including exponents. `json.parse` classifies number tokens by lexeme: an integer
token fitting `I64` becomes `Value.Int(I64)`; every other valid number token
becomes `Value.Number(JsonNumber)`, and numeric range is never a parse error.
`\u0000` is accepted and preserved in `Utf8` strings. Objects become
`Value.Object(Dict<Value>)`, preserving key order. Malformed JSON, invalid
strings, trailing garbage, and nesting deeper than 128 fail.

`json.stringify` writes compact JSON and `JsonNumber` lexemes verbatim, escapes
`\u0000`, preserves object key order, and writes non-ASCII text as-is.
`json.stringify` accepts only `Value`; `json.parse` never returns `Bytes`;
`Bytes` is not JSON data.

`Value` is the enum exposed by the `json` package:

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

Conversion from `JsonNumber` to `Decimal<S, W>` is exact-only with the same rules
as `utf8.parse_decimal`: optional fraction/exponent normalized exactly, excess
trailing zeros trimmed minimally, no rounding, and `None` when the value cannot
be represented at the contextual `(S, W)`.

## `eq` and `ord`

`eq.eq(a, b)` and `eq.ne(a, b)` are the generic equality operations and always
return `Bool`; the operators `==` and `!=` are core sugar and work without an
use declaration. Explicit calls require `eq :: use "std"`. `ord.cmp(a, b)` requires
`ord :: use "std"` and returns `Ordering`, an enum exported by `ord`;
`Ordering.Less`, `Ordering.Equal`, and `Ordering.Greater` are values.
`ord.lt`/`le`/`gt`/`ge(a, b)` return `Bool` and back the comparison operators;
explicit calls require `ord`. Explicit `eq`/`ord` calls accept plain values only and
require the corresponding built-in trait (`Eq` or `Ord`). Comparison operators
return `Bool` for plain operands and auto-propagate any `Result<T, NumError>`
operand to `Result<Bool, NumError>`; other `Result` error types must go through
`match`/`?` first. `sort`, `Map`, and `Set` use the same `Ordering` type internally.

## Enums: core vs imported

- Core: `NumError` (`DivisionByZero`, `Overflow`, `ScaleOverflow`,
  `NonTerminating`) is always available; `Option`/`Result` constructors are core.
- Imported:
  - `Ordering` (`Less`, `Equal`, `Greater`) from `ord`;
  - `Rounding` (`HalfEven`, `HalfUp`, `Trunc`, `Floor`, `Ceil`) from `decimal`;
  - `Value` (`Null`, `Bool`, `Int`, `Number`, `Str`, `Array`, `Object`) from
    `json`;
  - `JsonNumber` (nominal type) from `json`.

`NumError` has no payload or message function; its `Display` is deterministic
structural data. There is no hidden `value` prelude.

## `expect`

Only valid inside a `test` block, and the package must use `expect :: use "std"`:

| Call | Meaning |
|---|---|
| `expect.eq(a, b)` | values are equal; one `Result<T, NumError>` operand is unwrapped (`Err` fails the test), while two `Result` operands compare as values |
| `expect.not_equal(a, b)` | values differ; same `Result<T, NumError>` operand rule as `expect.eq` |
| `expect.true(x)` | value is `true` |
| `expect.false(x)` | value is `false` |
| `expect.contains(haystack, needle)` | `List<T>`/`Set<T>` membership (Eq), `Utf8` substring, or `Map`/`Dict` key presence; failure message names the missing value |
| `expect.some(o)` | `o` is `Some`; deterministic failure message includes the observed value |
| `expect.none(o)` | `o` is `None`; deterministic failure message includes the observed value |
| `expect.ok(r)` | `r` is `Ok`; deterministic failure message includes the observed value |
| `expect.err(r)` | `r` is `Err`; deterministic failure message includes the observed value |

## Reserved names

- No package name is reserved: user packages named `list`, `map`, `json`,
  `value`, `std`, etc. are allowed; `(root, list)` and `(std, list)` are
  distinct. The dependency key `std` is reserved and cannot be declared in
  `lt.toml`.
- Core type names are reserved built-ins: `Bool`, `U8`, `U16`, `U32`, `U64`,
  `U128`, `I8`, `I16`, `I32`, `I64`, `I128`, `Decimal`, `Ascii`, `Utf8`,
  `Utf16`, `Utf32`, `Bytes`, `Option`, `Result`, `NumError`, `Pair`.
- Imported stdlib type names (`List`, `Map`, `Dict`, `Set`, `Entry`,
  `Ordering`, `Rounding`, `Value`, `JsonNumber`) are **not** reserved; they are
  ordinary exported names of their packages.
- Active syntax keywords are `package`, `expose`, `use`, `api`, `abi`, `struct`,
  `enum`, `test`, `break`, `continue`, `return`, `if`, `else`, `for`, `in`,
  `while`, `match`, plus `true`, `false`, `None`, `_`. `to` is contextual only in
  exposure clauses; `as` is contextual only in alias positions; `from`, `import`, and
  `export` are ordinary identifiers.

## Complete example

```lt
ledger :: package {
  list { List }, utf8 :: use "std"

  total :: api (amounts: List<Decimal<2, I64>>) -> Result<Decimal<2, I64>, NumError> {
    list.fold(amounts, 0.00, (sum, amount) => sum + amount)
  }

  parse_total :: api (text: Utf8) -> Option<Decimal<2, I64>> {
    utf8.parse_decimal(text)
  }

  expose { parse_total, total }
}
```
