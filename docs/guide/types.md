# Types

## Primitives

| Type | Semantics |
|---|---|
| `Int` | 64-bit signed, two's complement. Arithmetic is checked and never wraps; arithmetic operators return `Result<Int, NumError>`. |
| `Decimal` | Exact base-10 value: signed `i128` coefficient (full range, including `i128::MIN`) × `10^-scale`, with `scale` in `0..=28`. Scale is preserved per value. `Eq`/`Ord` compare numeric value (ignoring scale); `Display` preserves stored scale (`1.50` displays `1.50`, `5.0` displays `5.0`). Built-in `Display`/`Eq`/`Ord` cannot be overridden. |
| `Bool` | `true` or `false`. |
| `Str` | Immutable UTF-8 Unicode text, without U+0000. Length and indexing count code points, not bytes or grapheme clusters. Canonical utilities use `str.*` (`str.len(s)`, `str.slice(s, 0, 2)`); receiver sugar `s.len()` is equivalent. |
| `Bytes` | Immutable byte sequence with no literal syntax. Canonical utilities use `bytes.*` (`bytes.from_str(s)`, `bytes.len(b)`, `bytes.slice(b, 0, 2)`, `bytes.concat(a, b)`); `Bytes` displays as `Bytes(1, 2)` and compares by unsigned byte order. `Bytes` is not JSON data. |

## Numbers

Spec v4 is a breaking numeric redesign. `Float` and the `math` package remain removed; there is no binary floating-point primitive, no exponent literal, and no per-target IEEE-754 behavior.

### Decimal values and literals

`Decimal` is an exact base-10 value with a signed `i128` coefficient (full range, including `i128::MIN`) and a stored scale in `0..=28`. It is `coefficient × 10^-scale`. Scale is not normalized away: `1.50` displays as `1.50` and `5.0` as `5.0`, while `Eq`/`Ord` compare numeric values (`1.50 == 1.5`). Built-in `Display`, `Eq`, and `Ord` are not overridable, like `Int` and `Bytes`.

Decimal literals are `digits.digits` with optional `_` separators inside digit runs (`1.5`, `1_000.50`). There is no exponent literal. `1.` is `Int` field access, not a decimal literal; `.5` is invalid. A leading `-` on a numeric literal folds into the literal (`-1` is `Int`, `-1.5` is `Decimal`), so negative constants do not produce `Result`. Raw input with more than 28 fractional digits is accepted only when trimming excess trailing zeros minimally reaches scale 28; any non-zero digit beyond scale 28 is rejected (compile error for literals, `None` for `str.parse_decimal`, `Err` for `json.parse`), never rounded.

`Int` widens implicitly to `Decimal` in any context expecting `Decimal`: mixed arithmetic operands, typed bindings, arguments, returns, and mixed collection literals. There is no `Decimal` → `Int` implicit conversion; use `decimal.to_int`. Two `Int` operands stay `Int`.

### Checked arithmetic

Arithmetic operators `+ - * / %` and unary `-` on non-literal operands are checked and return `Result<T, NumError>`. They are sugar for canonical functions: `int.add/sub/mul/div/rem/neg` → `Result<Int, NumError>`, and `decimal.add/sub/mul/div/rem/neg/abs` → `Result<Decimal, NumError>`. If both underlying operand types are `Int`, lowering uses `int.*`; otherwise it uses `decimal.*` with `Int` widening.

- `Int` overflow (including `-Int.min` and `Int.min / -1`) is `Err(Overflow)`; `/0` and `%0` are `Err(DivisionByZero)`; `Int.min % -1` is `Ok(0)`. Division truncates toward zero and `%` follows the sign of the dividend. No operation wraps.
- `Decimal` is exact-only without silent rounding. `add`/`sub` align to the maximum scale and report `Overflow` if the coefficient does not fit `i128`. `mul` takes the exact coefficient product; a result scale above 28 is `ScaleOverflow` and coefficient overflow is `Overflow`. `div` is exact-only: non-terminating base-10 quotients are `NonTerminating`, terminating results needing more than 28 fractional digits are `ScaleOverflow`, coefficient overflow is `Overflow`, and `/0` is `DivisionByZero`; the result scale starts at `max(operand scales)` and extends minimally until the remainder is 0. `rem` aligns to `max(sa, sb)` (scaling overflow is `Overflow`), uses integer remainder truncating toward zero with the dividend's sign, and keeps that scale (`5.50 % 2.0 = 1.50`, `-7.0 % 2.0 = -1.0`). `neg`/`abs` report `Overflow` on `i128::MIN`.
- Numeric operator operands may be `T` or `Result<T, NumError>`. Operands evaluate left to right; the first `Err` operand is returned directly, otherwise operands are unwrapped and the operation is computed. Auto-propagation is expression-level only and does not apply to user functions or other error types.

`NumError` is a built-in enum with no payload or message function and deterministic structural `Display`:

```lt
NumError :: enum {
  DivisionByZero
  Overflow
  ScaleOverflow
  NonTerminating
  InvalidScale
}
```

`Rounding` is a built-in enum: `HalfEven`, `HalfUp` (ties away from zero), `Trunc` (toward zero), `Floor` (`-infinity`), `Ceil` (`+infinity`). Explicit rounding functions return `Result`, auto-propagate numeric `Result` arguments, require `scale` in `0..=28` (else `Err(InvalidScale)`), and store the result with exactly the requested scale padding zeros: `decimal.round(d, scale, mode)` and `decimal.add_round`/`sub_round`/`mul_round`/`div_round(a, b, scale, mode)`. The distinct names avoid same-name overloading, which the language allows only by differing receiver types.

Other numeric helpers: `decimal.from_int(Int) -> Decimal` (total, scale 0), `decimal.scale(Decimal) -> Int`, `decimal.to_int(Decimal) -> Option<Int>` (`Some` only for exact integers fitting `i64`), and `str.parse_decimal(Str) -> Option<Decimal>` (optional sign, digits, fraction, optional exponent; no underscores; rejects invalid, out-of-range, and unrepresentable values without rounding; excess trailing zeros trimmed only as above). `str.parse_int` remains `Option<Int>`.

Comparisons `== != < <= > >=` always return `Bool` and are sugar for generic built-ins `eq.eq`/`eq.ne` and `ord.lt`/`ord.le`/`ord.gt`/`ord.ge` (`ord.cmp` remains). They accept plain values only; `Result` operands must be handled with `?` or `match` first. Using a type without `Eq`/`Ord` is a compile error.

`option.unwrap` and `result.unwrap` are removed; use `match`, `?`, or `unwrap_or`. Non-exhaustive `match` (including nested patterns) is a compile error, not a runtime trap. LT-level operations have no traps; arithmetic failures are `Result` values.

JSON integrates `Decimal`: `Value` gains a `Decimal(Decimal)` variant. `json.parse` classifies number tokens by lexeme: a plain integer (no `.`/`e`/`E`) becomes `Value.Int` if it fits `i64`, otherwise `Value.Decimal` at scale 0 if it fits Decimal, otherwise `Err`; a token containing `.` or `e`/`E` becomes `Value.Decimal` only when exactly representable (exponent normalizes to coefficient and scale, no rounding), otherwise `Err`. `Value.Decimal` with scale > 0 stringifies with a decimal point preserving stored scale; scale 0 appends `e0` (for example `1000e0`) so type and scale round-trip. Plain `Value.Int` stringifies as an integer. `json.parse` keeps `Result<Value, Str>`.

## Collections

| Type | Order | Literal |
|---|---|---|
| `List<T>` | insertion order | `[1, 2, 3]` |
| `Map<K, V>` | sorted by `K` (`Ord`) | none; build with `map.empty()` |
| `Dict<V>` | insertion order, `Str` keys | `["a": 1, "b": 2]`, empty `[:]` |
| `Set<T>` | sorted by `T` | none; build with `set.empty()` |

All collection operations return a new value. Indexing is partial and returns `Option<T>`:

```lt
xs[0]      // Option<T>, None when out of bounds
m[key]     // Option<V>
d["name"]  // Option<V>
s[1]       // Option<Str>, one code point
```

`Map` requires `K: Eq + Ord`. Its iteration order is the sorted key order, which keeps output identical across targets. `Dict` ignores order for equality but preserves it for display and iteration.

## Fixed-size arrays

`T[N]` is an array whose length is part of its type. Dimensions are written
outermost first, so `Int[2][4]` is two rows of four.

```lt
Point :: struct {
  coords: Int[2]
}

grid: Int[2][2] :: [[1, 2], [3, 4]]
```

- A literal must have exactly `N` elements; `[1, 2, 3]` does not fit `Int[2]`.
- `xs.len()` is `Int`; `xs[i]` is `Option<T>`, `None` when out of bounds.
- `push`, `map`, `filter`, and `for` do not apply to arrays. Use `len` with an
  index, or a `List` when the length is dynamic.
- `Eq`, `Ord`, and `Display` are structural; arrays display as `Array(1, 2)`.
- In an `api` position the array is a plain host array where the target supports it.

## Structs and enums

A `struct` is a nominal record with named fields. An `enum` is a nominal sum type whose variants may carry payloads.

```lt
export User :: struct {
  name: Str
  age: Int
}

export Role :: enum {
  Admin
  Member(Int)
  Guest
}
```

Two structs with the same fields are still different types. A struct and an enum never unify. Type identity is nominal per loaded module; two packages with the same name in different dependencies are different types. Types, enum variants, and type parameters are `PascalCase`.

### Widening with `embed`

A struct may embed exactly one other struct:

```lt
export TableInfo :: struct {
  name: Str
  columns: List<ColumnInfo>
}

export UsersTable :: struct {
  embed table_info: TableInfo
  id: IntColumn
}
```

`UsersTable` can be used where `TableInfo` is expected, because the embedded field has exactly that type. The relation is one step only and applies to arguments, returns, annotated bindings, and collection elements. It does not become covariance for `List`, `Map`, `Dict`, `Option`, or `Result`. The embedded field remains an ordinary field: construct it by name, read it as `users.table_info`, and compare it structurally.

## Option and Result

```lt
Option<T>     // Some(T) | None
Result<T, E>  // Ok(T) | Err(E)
```

`T?` is sugar for `Option<T>`. `Some`, `None`, `Ok`, and `Err` are always in scope.

## Procedures as values

Function types are written `(A, B) -> R`. Anonymous procedure values use the
`(x: Int) => expr` or `(x: Int) => { ... }` form (no `fn` keyword); parameter
types may be inferred from context.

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

Generics are available on structs, enums, and procedures. Generic parameters attach to the name (`Box<T> :: struct`, `map<T, U> :: (...)`), not as Jai `$T`. Constraints are limited to the built-in traits `Eq`, `Ord`, and `Display`; `Map<K, V>` requires `K: Eq + Ord`. There are no higher-kinded types, associated types, or default type parameters.

```lt
{{#include ../../playground/cases/functions/generic.lt}}
```

## Complete example

```lt
{{#include ../../playground/cases/collections/map.lt}}
```
