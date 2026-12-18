# Types

## Primitives

| Type | Semantics |
|---|---|
| `Int` | 64-bit signed, two's complement, wrapping overflow. The only numeric type. |
| `Bool` | `true` or `false`. |
| `Str` | Immutable UTF-8 Unicode text, without U+0000. Length and indexing count code points, not bytes or grapheme clusters. Canonical utilities use `str.*` (`str.len(s)`, `str.slice(s, 0, 2)`); receiver sugar `s.len()` is equivalent. |
| `Bytes` | Immutable byte sequence with no literal syntax. Canonical utilities use `bytes.*` (`bytes.from_str(s)`, `bytes.len(b)`, `bytes.slice(b, 0, 2)`, `bytes.concat(a, b)`); `Bytes` displays as `Bytes(1, 2)` and compares by unsigned byte order. |

## Numbers

`Int` is the only numeric type. `Float` was removed in 0.16.0 (spec v3.0) so every target keeps identical arithmetic, comparison and display behavior without IEEE-754 edge cases or per-target runtime shims.

- Decimal literals such as `1.5` are rejected with a lexical error; there is no implicit conversion.
- Represent money and other exact quantities as `Int` in minor units (cents, milliseconds, basis points) and format them at the edge.
- Parse decimal text manually with `parse_int()` after splitting or scaling; `str.parse_float()` no longer exists.
- The `math` package was removed with `Float`; there are no built-in floating-point functions or constants.
- JSON numbers are `Int` only: `json.parse` rejects fractions, exponents and values outside i64. `Value` has no `Float` variant.
- A future exact `Decimal` type, if needed, must be proposed separately; it is not part of this change.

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
