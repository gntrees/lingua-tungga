# Lingua Tungga — Language Specification v4.0

Status: **v4.0 in effect**. v4.0 is a breaking numeric redesign: `Decimal` joins `Int` as an exact primitive, arithmetic is checked and returns `Result<T, NumError>`, `option.unwrap`/`result.unwrap` are removed, and `match` exhaustiveness is checked through nested patterns. The pre-1.0 Jai-style syntax cut (Unreleased) changes declaration, binding, procedure, test, import, naming, and keyword syntax as described below: `name :: package { ... }` headers, name-first `[export] [api] Name [<Generics>] :: ...` items, `::` immutable bindings/definitions, `:=` mutable locals, `=` assignment only, no `let`/`fn` keywords, identifier-named tests, and name-first imports inside packages. `Float` and the `math` package remain removed. v3.0 removed `Float` and `math` in 0.16.0 and rejected decimal literals; v4.0 restores exact decimal literals and values as `Decimal` without binary floating point. The import v3 amendments in §1, §6.1, §13, §15, and §16
were implemented in 0.7.0; v2.2 added the `api` contract surface (§6.7) and
fixed-size arrays (§5.2a) in 0.8.0; v2.3 replaces import v3 with import v4 in
0.9.0: package-addressed imports scoped to a package block, and several packages
per file. v2.4 adds C as a first-class target in 0.10.0, with plain-ABI api
types and a thread-local arena for runtime values. v2.5 adds Rust in 0.11.0:
idiomatic Rust for non-`api` declarations, `#[repr(C)]` tag-plus-union shapes
for `api`, native generics, and target-native `api` surfaces (Rust/Go emit
native types; TS/Python/C use their host types with runtime fallbacks). A
future C-compatible FFI profile is separate. v2.6 adds function pointers in
`api` positions (0.12.0) and opaque
`api handle` values (0.13.0). The source of truth for package addressing is
[`import-v4.md`](./import-v4.md); the dependency, manifest, and lock design is in
[`import-v3.md`](./import-v3.md). The rationale for `api` is in
[`design/api-surface.md`](./design/api-surface.md). The rationale for the v2
changes is in [`v2-decisions.md`](../engineering/v2-decisions.md). Formal grammar:
[`grammar.ebnf`](./grammar.ebnf). Project plan: [`../PLAN.md`](../PLAN.md).

Biggest change from v3.0: **checked exact numeric arithmetic**. `Decimal` is a first-class primitive with exact base-10 values and `Int` widens into it, `Int` no longer wraps, arithmetic operators return `Result<T, NumError>`, explicit rounding functions are available, `unwrap` is removed from `Option`/`Result`, and non-exhaustive `match` is always a compile error. `Float` and `math` remain removed.

The Jai-style syntax cut removes `let`, `fn`, `mut`, `as`, `class`, `pub`, `static`, and `self` as keywords; those words are ordinary identifiers again. There are no parser legacy diagnostics for the old syntax; the one-off `scripts/migrate_syntax.py` and the changelog carry migration guidance.

The 0.16.x line also makes the default `api` surface target-native for all five targets, adds the `Bytes` primitive and canonical type-scoped stdlib calls (`str.len`, `list.map`, `bytes.from_str`, …), and splits generated runtime helpers into per-domain modules. See [`design/native-types.md`](./design/native-types.md).

Biggest change from v0.1: **`class` is removed**. The single container is `package`; a package
contains `struct`s, `enum`s, functions, and immutable bindings. Methods become functions with an
explicit receiver.

Biggest change from v2.0: **imports become package-first with a manifest**.
One file contains exactly one package; external dependencies are declared in
`lt.toml`; the lock is no longer written by the build.

Biggest change from v2.2: **imports are package-addressed and package-scoped**.
A file may declare several packages; an import names a package, not a file, and
lives inside the importing package block.

Biggest change from v2.1: **the target contract is explicit**. `api` marks the
declarations generated code promises, with a target-native shape; `export` alone
is no longer the contract. Fixed-size arrays `T[N]` let the contract carry
bounded data without a runtime collection.

---

## 1. Scope

Lingua Tungga is a pure logic language compiled into TypeScript, Python, Go,
C, and Rust libraries.

**What exists in v3**

- `package` (nominal namespace; one or more per file, with package-scoped imports)
- `struct` (nominal record) and `enum` (sum type)
- Package-level functions, including receiver functions (replacement for methods)
- Primitive types `Int`, `Decimal`, `Bool`, `Str`, `Bytes`; checked numeric arithmetic returning `Result`; collections `List`, `Map`, `Set`; `Option`, `Result`
- Generics on `struct`s, `enum`s, and functions
- Package-level bindings (immutable)
- Template literals, tagged templates, JSX (struct literal)
- Package-addressed imports scoped to the package block, external dependencies through
  `lt.toml`, with destructuring, aliases, and explicit re-export
- `test` declarations inside a package

**What does not exist and never will**

Unrestricted `null`, exceptions as normal flow, inheritance, user-defined interfaces/traits,
typeclasses, higher-kinded types, shared mutable state, `Dynamic`/`any` types, pointers, IO, async,
concurrency, macros, per-target conditional code.

**What is deferred**

External schema codegen, executable/`main`, LSP, a fourth target.

---

## 2. Execution Model

| Aspect | Rule |
|---|---|
| Evaluation | Eager, call-by-value. |
| Value mutability | All values are **immutable**. Mutability is only allowed on local variables declared with `:=`, not on fields, parameters, collection elements, or package bindings. |
| Local mutability | A local `x := expr` (or `x: T := expr`) variable may be reassigned with `=`. This is the only form of mutation in the language. |
| Local immutability | `x :: expr` (or `x: T :: expr`) declares an immutable binding; assignment to it is a compile error. |
| Reference cycles | Impossible. A value cannot refer to itself; recursion only goes through bounded structures (`Option`, `List`). |
| Global state | No mutable globals. Package-level bindings use `::`, are immutable, evaluated eagerly at load, and must not form initialization cycles. |
| Evaluation order | Arguments are evaluated left to right. |
| Short-circuit | `&&` and `\|\|` short-circuit. |

Consequence: mapping to Rust/Zig later does not require a GC, and `Option`/`List` may be recursive
without fear of cycles.

---

## 3. Lexical

- Encoding: UTF-8. BOM is rejected.
- Comments: `//` to end of line, `/* ... */` is not nested.
- Statements are separated by **newline**; semicolons `;` are **rejected**. An expression may
  continue onto the next line only if it is inside `(`, `[`, `<`, `{`, or after a binary operator.
- Number literals: decimal integers (`1_000_000`) and decimal literals (`1.5`, `1_000.50`); `_` may be used as a separator inside digit runs. No hex/octal/binary and no exponent literal (`1e3` is rejected). `1.` is `Int` field access, not a decimal literal; `.5` is invalid. A leading `-` on a numeric literal is folded into that literal (`-1` is `Int`, `-1.5` is `Decimal`), including `-9223372036854775808` for `Int`; it is not a `Result`-returning negation. A decimal literal with more than 28 fractional digits is accepted only when trimming excess trailing zeros minimally reaches scale 28; any non-zero digit beyond scale 28 is a compile error and is never rounded.
- Boolean: `true`, `false`.
- `None` is a literal keyword, not an identifier.
- String escapes: `\n`, `\t`, `\r`, `\\`, `\"`, `` \` ``, `\$`, `\u{...}`. Any other escape =
  compile error.
- Punctuation tokens include `:` (type annotation), `::` (immutable definition/binding), `:=` (mutable local declaration), `=` (assignment only), `->` (procedure/function result), and `=>` (lambda body/match arm). `:` / `::` / `:=` lex by longest match.
- Indentation has no syntactic meaning.
- Statements are separated by newlines: two statements on the same line are a compile error.

**Active keywords:** `package`, `import`, `from`, `export`, `api`, `struct`, `enum`,
`test`, `break`, `continue`, `return`, `if`, `else`, `for`, `in`, `while`, `match`,
`true`, `false`, `None`, `_`.

**Freed identifiers:** `let`, `fn`, `mut`, `as`, `class`, `pub`, `static`, `self` are no
longer keywords. They are ordinary identifiers and can be used as source names; there are
no reserved-word errors or parser special-casing for the old syntax. `test` and `handle`
are contextual after `::` (`name :: test { ... }`, `export api Store :: handle`).

**Soft keywords.** A keyword may become a *name* when the position is unambiguously a name:

- After `.`, **all** keywords are allowed: `b.from`, `b.match`, `b.class`.
- Field names, named-argument labels, parameters, and JSX attributes may be **any** keyword, because
  their position is always followed by `:` (or `=`): `Range :: struct { from: Int }`, `Range(from: 1)`.
- Procedure names, bindings, pattern bindings, `for` variables, assignment targets, package names,
  test names, as well as import bindings and items may use `from` and `in` in addition to ordinary
  identifiers. `from` and `in` remain soft-name capable in name positions; freed dead keywords are
  ordinary `Identifier`s. So `from :: (r: Range) -> Int { ... }` and `r.from()` are valid, whereas a
  name equal to an active non-soft keyword such as `match` is not.
- Type/struct/enum/variant names do not change: they must be `PascalCase`, and the only capitalized
  keyword is `None`.

Using a forbidden keyword in a name position produces an error suggesting a trailing `_`
(e.g. `` `match` is a keyword; rename it to `match_` ``). Host emitters must escape ordinary
identifiers named after the freed keywords when the target language reserves them (for
example Python `self` or host keywords in Rust/TypeScript/Go/C).

---

## 4. Naming & Formatting

The compiler **rejects** naming violations (not a warning). These rules are enforced, not merely
documented.

| Entity | Style |
|---|---|
| `struct`, `enum`, `handle`, enum variants | `PascalCase` |
| functions/procedures, fields, parameters, local variables, destructuring aliases | `snake_case` |
| package-level bindings | `UPPER_SNAKE_CASE` |
| import qualifier/package binding | `lowercase_snake` / `snake_case` |
| import item alias | by bound kind: type `PascalCase`, value/function `snake_case` |
| type parameters | `PascalCase` |
| package names, file names | `lowercase_snake` (`[a-z][a-z0-9_]*`); files `lowercase_snake.lt` |
| test names | `snake_case` identifier |

`Title_Snake` type names are deferred; types remain strict `PascalCase` for now. The
checker stays conservative and does not add a new rule for primitive/builtin type names.

**Casefold + underscore-insensitive uniqueness:** within one package, two names collide when
their normalized forms match after casefolding and removing underscores (`MAX_AMOUNT`,
`MaxAmount`, and `Max_Amount` cannot coexist). This covers package items, package bindings,
imports, and test names (tests share the package namespace with all other package items).
The reason includes host mapping: the function `format` becomes `Format` in Go, which would
collide with `struct Format`.

**Target mapping for `UPPER_SNAKE_CASE` bindings:** TypeScript keeps `MAX_AMOUNT` (the
usual export/private prefixes still apply); Python keeps `MAX_AMOUNT` (do not `snake()` it to
`max_amount`); Go emits exported `MaxAmount` and private `maxAmount` (never `MAXAMOUNT`); C
emits `MAX_AMOUNT` or the package-prefixed `Lt_money_MAX_AMOUNT` as applicable; Rust keeps
`MAX_AMOUNT`.

The formatter (`lt fmt`) produces the canonical form:

- 2-space indentation, no tabs.
- Maximum width 100 columns; containers exceeding the limit are split one item per line.
- Trailing commas on multiline arguments/lists.
- One blank line between package items; enum variants are written tightly.
- Imports are sorted at the top of the package, one per line, preserving blank-line subgroups;
  item lists preserve source order. `import (...)` groups are removed.
- Multiple `package` blocks in one file are separated by **one blank line**, and their order
  is preserved as in the source (the formatter does not reorder packages).
- Package headers use `name :: package {`; procedures use `name :: (...) -> Ret {`.
- Braces are always on the same line as the header.
- Empty bodies are written `{}`.
- Excess blank lines are collapsed into one.

`lt fmt` must be idempotent: `fmt(fmt(x)) == fmt(x)`.

**Comments:** `lt fmt` preserves comments and is idempotent with comments.

- `//` and `/* ... */` comments are attached to the next construct in the same body
  (file, package, block, or `match`). Comments after the last construct are printed before the
  closing `}`.
- **Inline** comments (sharing a line with code, e.g. `x: Int // note`) are rejected with a
  clear message; move them to their own line.
- `/* ... */` is normalized to the form `/*`, ` * ...`, ` */`. `///` is preserved.
- Comments inside expressions (e.g. between arguments) also attach to the next construct/end of
  the body; their order is preserved but their horizontal position may shift.

---

## 5. Types

### 5.1 Primitives

| Type | Semantics |
|---|---|
| `Int` | i64, two's complement. Arithmetic is **checked** and never wraps; arithmetic operators return `Result<Int, NumError>` (§5.1b). |
| `Decimal` | Exact base-10 value: signed `i128` coefficient (full range, including `i128::MIN`) × `10^-scale`, with `scale` in `0..=28`. Scale is preserved per value. `Eq`/`Ord` compare numeric value (ignoring scale); `Display` preserves stored scale (`1.50` displays `1.50`, `5.0` displays `5.0`). Built-in `Display`/`Eq`/`Ord` are not overridable (like `Int`/`Bytes`). |
| `Bool` | `true`/`false`. |
| `Str` | Immutable **UTF-8** Unicode text, compared by code point (not bytes or grapheme clusters), **without U+0000**. `str.len(s)` counts code points; `\u{0}` and JSON `\u0000` are rejected. |
| `Bytes` | Immutable byte sequence with no encoding or NUL invariant and no literal syntax. `bytes.len(b)` counts bytes; equality and ordering compare unsigned bytes lexicographically; `Display` is `Bytes(1, 2)` (`Bytes()` when empty). `bytes.*` reads and builds values (`bytes.empty`, `bytes.from_str`, `bytes.to_str`, `bytes.get`, `bytes.slice`, `bytes.concat`); `Bytes` is not JSON data and cannot contain function values. |

`Float` and the `math` package remain removed: there is no binary floating-point primitive, no exponent literal, and no implicit `Decimal` → `Int` conversion.

### 5.1a Decimal values, literals, and widening

A `Decimal` is an exact base-10 value represented as a signed coefficient `i128` (the full range, including `i128::MIN`) multiplied by `10^-scale`, where `scale` is an integer in `0..=28`. The scale is stored per value and preserved by `Display`; `Eq` and `Ord` compare numeric values and ignore scale, so `1.50 == 1.5` and `5.0` displays as `5.0`. `Decimal` has built-in `Display`, `Eq`, and `Ord` that cannot be overridden.

Decimal literals have the form `digits.digits` and allow `_` separators inside digit runs (`1.5`, `1_000.50`). There is no exponent literal. `1.` is `Int` field access, not a decimal literal; `.5` is invalid. When raw decimal input has more than 28 fractional digits (for literals, `str.parse_decimal`, or `json.parse`), only excess trailing zeros are trimmed minimally to reach scale 28; any non-zero digit beyond scale 28 is rejected as unrepresentable (compile error for literals, `None` for `str.parse_decimal`, `Err` for `json.parse`). Inputs are never rounded.

`Int` widens implicitly to `Decimal` in any context expecting `Decimal`: mixed arithmetic operands, typed bindings, arguments, returns, and mixed collection literals. There is no `Decimal` → `Int` implicit conversion; use `decimal.to_int`. Two `Int` operands stay `Int`.

### 5.1b Checked arithmetic and numeric errors

Arithmetic is checked and returns `Result<T, NumError>`; there is no wrapping anywhere. Operators `+ - * / %` and unary `-` are sugar for canonical functions:

- `int.add`, `int.sub`, `int.mul`, `int.div`, `int.rem`, `int.neg` → `Result<Int, NumError>`.
- `decimal.add`, `decimal.sub`, `decimal.mul`, `decimal.div`, `decimal.rem`, `decimal.neg`, `decimal.abs` → `Result<Decimal, NumError>`.

Operator lowering uses `int.*` when both underlying operand types are `Int`; otherwise it uses `decimal.*` with `Int` widening to `Decimal`.

`Int` rules: overflow (including `-Int.min` and `Int.min / -1`) is `Err(Overflow)`; `/0` and `%0` are `Err(DivisionByZero)`; `Int.min % -1` is `Ok(0)`; division truncates toward zero and remainder has the sign of the dividend. No `Int` operation wraps.

`Decimal` rules (exact-only; no silent rounding):

| Operation | Rule |
|---|---|
| `add`, `sub` | Align scales to the maximum operand scale; if the resulting coefficient does not fit `i128`, `Err(Overflow)`. |
| `mul` | Exact coefficient product; if resulting scale exceeds 28, `Err(ScaleOverflow)`; coefficient overflow is `Err(Overflow)`. |
| `div` | Exact quotient only: `Err(DivisionByZero)` for `/0`; if the quotient is not terminating in base 10, `Err(NonTerminating)`; if terminating but needs more than 28 fractional digits, `Err(ScaleOverflow)`; coefficient overflow is `Err(Overflow)`. The result scale starts at `max(operand scales)` and extends minimally until the remainder is 0. |
| `rem` | Align to `s = max(sa, sb)` (scaling may overflow → `Err(Overflow)`), take integer remainder truncating toward zero with the sign of the dividend, result scale `s`. Divisor 0 is `Err(DivisionByZero)`. For example `5.50 % 2.0 = 1.50` and `-7.0 % 2.0 = -1.0`. |
| `neg`, `abs` | `Err(Overflow)` on `i128::MIN` coefficient. |

Operands of numeric operators may be `T` or `Result<T, NumError>`. Evaluation is left to right; the first `Err` operand is returned directly; otherwise operands are unwrapped and the operation is computed. Auto-propagation is expression-level only and applies to numeric operators and explicit rounding functions, not to user functions or other error types.

Equality `== !=` always returns `Bool`, is sugar for `eq.eq`/`eq.ne`, and accepts any plain value with `Eq` (including structurally derived structs/enums). Ordering `< <= > >=` always returns `Bool` and is sugar for `ord.lt`/`ord.le`/`ord.gt`/`ord.ge`; the ordering sugar accepts primitive operands `Int`/`Decimal` (numeric, including mixed), `Str`, and `Bytes`, while derived `Ord` on structs/enums is consumed through `ord.cmp`, `sort`, `Map`, and `Set`. `ord.cmp` remains the generic `Ord` comparison. All comparisons accept plain values only; a `Result` operand must first be handled with `?` or `match`. Using a type without the required trait is a compile error.

Built-in error enum (prelude, no payload and no message function; `Display` is deterministic structural):

```lt
NumError :: enum {
  DivisionByZero
  Overflow
  ScaleOverflow
  NonTerminating
  InvalidScale
}
```

Built-in rounding enum:

```lt
Rounding :: enum {
  HalfEven
  HalfUp
  Trunc
  Floor
  Ceil
}
```

`HalfUp` rounds ties away from zero; `HalfEven` rounds ties to even; `Trunc` rounds toward zero; `Floor` rounds toward `-infinity`; `Ceil` rounds toward `+infinity`.

Explicit rounding functions are `Result`-returning, auto-propagate numeric `Result` arguments, require `scale` in `0..=28` (else `Err(InvalidScale)`), and store the result at exactly the requested scale with zero padding:

- `decimal.round(d, scale, mode)`
- `decimal.add_round(a, b, scale, mode)`, `decimal.sub_round(a, b, scale, mode)`, `decimal.mul_round(a, b, scale, mode)`, `decimal.div_round(a, b, scale, mode)`

These names use distinct suffixes to avoid same-name overloading, which the language only allows when receiver types differ.

### 5.2 Collections

| Type | Notes |
|---|---|
| `List<T>` | Ordered, immutable. Operations return a new list. Literal: `[1, 2]`. |
| `Map<K, V>` | Keys must have `Eq` + `Ord`. Iteration order = sorted key order (`Ord`), **not** insertion/hash order — so output is deterministic and identical across all targets. No literal; build from `map.empty()`. Key lookup uses binary search and duplicates are discarded in one pass after sorting. |
| `Dict<V>` | Key is always `Str`, iteration order = **insertion order** (`Dict` has no visible `Ord`; its `cmp` is canonical so that `Eq ⇔ cmp == 0`). Literal: `["a": 1, "b": 2]`, empty `[:]`. |
| `Set<T>` | Like `Map`, elements sorted. |

Indexing: `xs[i]`, `s[i]`, `m[k]`, and `d["k"]` are partial lookups and always
return `Option<T>`; an out-of-bounds index or a missing key becomes `None` (not a
panic). For `Str`, indexing counts code points and costs O(n). `Bytes` is not indexed with `b[i]`; use `bytes.get(b, i)`. `Set` cannot be indexed. `[` only attaches to an expression on the same line — `xs` followed by `[0]` on the
next line is two statements.

Standard-library operations have a canonical type-scoped form
`str.len(s)`, `list.map(xs, f)`, `map.get(m, k)`, `option.unwrap_or(o, d)`,
`display.to_string(v)`, and so on; receiver sugar (`s.len()`, `xs.map(f)`,
`m.get(k)`) desugars to the same operation.

`Dict` ignores order when compared (`["a": 1, "b": 2]` = `["b": 2, "a": 1]`), but
its `Display` follows the written order. `keys()`/`values()` also follow that order.
Inserting an existing key preserves its position and overwrites its value.

`map.from(entries)` builds a `Map<K, V>` with a single sort from `List<Entry<K, V>>`;
`Entry<K, V> { key: K, value: V }` comes from the prelude and is visible without import.

### 5.2a Fixed-size arrays

`T[N]` is an array whose length is part of its type. Dimensions are written
outermost first: `Int[2][4]` is two rows of four. `N` is a decimal integer
literal and must be at least 1.

```lt
Point :: struct {
  coords: Int[2]
}

grid: Int[2][2] :: [[1, 2], [3, 4]]
```

- A literal must have exactly `N` elements; the element type is checked in each
  position.
- `xs.len()` is `Int`; `xs[i]` is a partial lookup returning `Option<T>`
  (`None` when out of bounds), like `List`.
- `push`, `map`, `filter`, and `for` do not apply to arrays. Use `len` with an
  index, or `List` when the length is dynamic.
- `Eq`, `Ord`, and `Display` are structural and lexicographic; `Display` is
  `Array(1, 2)`.
- In an `api` position arrays are plain host arrays where the target supports them
  (§6.7).

### 5.3 Option & Result

```lt
Option<T>    // variants: Some(T) | None
Result<T, E> // variants: Ok(T) | Err(E)
```

Sugar: `T?` = `Option<T>`. `Some`, `None`, `Ok`, `Err` are available without import.

### 5.4 Nominal typing

Two `struct`s with identical fields are still different types. Likewise a `struct` and an `enum`.
Assigning between them = compile error. There is no structural typing.

Nominal identity is the pair **(package, name)**, not just the name: `money.Price` and
`user.Price` are two different types.

#### 5.4a Widening through `embed`

The only exception to nominal typing is a field marked `embed`:

```lt
export TableInfo :: struct {
  name: Str
  columns: List<ColumnInfo>
}

export UsersTable :: struct {
  embed table_info: TableInfo
  id: IntColumn
  name: StrColumn
}
```

- `UsersTable` can be used in positions expecting `TableInfo` — as a function argument,
  a `return` value, an annotated binding, a struct field value, or a list/dict element — because the
  `table_info` field has exactly type `TableInfo`.
- This relation is **one step** and only through the `embed` field: a `C` that embeds `D` cannot
  automatically be used as a type embedded by `D`. There is no covariance for
  `List`/`Map`/`Dict`/`Option`/`Result`.
- Widening does not apply to generic parameters that are still inference variables; give
  such a parameter the concrete type `Base` if you want to accept a derived type.
- An `embed` field remains an ordinary field: it must be filled by named argument at construction, participates in
  `Eq`/`Ord`/`Display`, and is read as `users.table_info` — **not** a promoted field.
  So `users.name` is always a field of `UsersTable`, not `TableInfo.name`.
- At most one `embed` field per struct, and its type must be a struct (not an enum, primitive,
  collection, or type parameter). Embed cycles = compile error.
- The name of the `embed` field is chosen by the author like an ordinary field and must be unique in that struct. Because
  the `embed` marker (not its name) carries the widening relation, the generator may choose any
  name that does not collide with any column; a column named `embed` can still be written
  `embed: Str`.



### 5.4b Procedures as values

Procedure and function types are written `(A, B) -> R`, with no `fn` keyword. The lambda
`(x: Int) => x + 1` (or `(x) => …` when the type can be inferred from context) produces a value
of function type, and that value can be stored in a local (`::` or `:=`), parameter, procedure
result, or package binding and called as `f(x)`. Named procedures use
`name [<Generics>] :: (params) -> Ret { ... }`; `-> Ret` is optional for `Unit`/no result.

Restrictions that keep `Eq`/`Ord` total:

- Closures **must not** be stored in struct fields, enum payloads, or inside
  `List`/`Set`/`Map`/`Dict`/`Option`/`Result`.
- In an `api` position, `(A, B) -> R` instead means a **thin C function
  pointer**: no captured environment, parameters and result are `api`-legal types, and
  the value crosses the contract boundary as a plain host function pointer.
  `Option<(A, B) -> R>` is a nullable pointer: `None` is `NULL` and `Some`
  is the pointer, in both C and Rust. A non-`Option` pointer is never null. Only a top-level `api` procedure can be used as such a value.
- Functions cannot be compared (`==`, `<`) or `to_string`-ed; a struct or
  enum that contains a function pointer loses `Eq`/`Ord`/`Display`.
- A lambda captures **values** at the time the lambda is created, including mutable `:=` locals: later changes
  are invisible inside the lambda, and mutations inside the lambda do not leak out.
- Generic functions cannot be used as values; wrap them in a concrete lambda.
- `?` inside a lambda returns from the lambda, and the lambda's result type determines it.

### 5.5 Generics

- Only on `struct`s, `enum`s, and procedures.
- Generic parameters attach to the name: `Box<T> :: struct`, `map<T, U> :: (...)`; type parameters are `PascalCase`. Jai `$T` syntax is not used.
- Constraints are only built-in traits: `Eq`, `Ord`, `Display`. `Map<K, V>` requires
  `K: Eq + Ord`.
- No higher-kinded types, no associated types, no default type parameters.

---

## 6. Declarations

A file contains only package declarations. Every value-bearing package item is name-first with
`::`, optionally prefixed by `export` and/or `api` in the canonical order `export api`:

```lt
[export] [api] Name [<Generics>] :: <struct|enum|handle|binding|procedure|test|import>
```

### 6.1 Package

```lt
// src/money.lt
money :: package {
  export Price :: struct {
    amount: Decimal
    currency: Str
  }

  export format :: (p: Price) -> Str {
    `${p.amount} ${p.currency}`
  }

  helper :: () -> Int { 0 }   // private: cannot be imported by another package
}
```

Rules:

- `name :: package { ... }` **must** wrap all declarations. There are no bare declarations at file
  top level, no top-level imports, and no nested `package`.
- Package declarations take no `export`, no `api`, and no `:=` (compile error). Package names are
  `lowercase_snake` (`[a-z][a-z0-9_]*`).
- A file may declare **one or more** package declarations. Each block is an independent module;
  a file without a package declaration is a compile error. Package order is preserved by the
  formatter.
- Imports belong inside the package block and precede the first non-import item (§13). File-level
  imports are rejected.
- Package names must be unique within one dependency; two different dependencies may use the
  same name. Package identity is `(dependency, package name)`. Type identity remains nominal
  per loaded module, not determined by package name.
- The file path is not part of package identity. Output paths still mirror the declaring
  file's directory (§16).
- Package contents: `struct`s, `enum`s, `handle`s, procedures, package-level bindings, `test`s,
  and `import`s. No classes, no methods inside types.
- `export` and `api` are prefix modifiers. `struct`, `enum`, `handle`, `binding`, `procedure`,
  `test`, and `import` are the allowed RHS declaration forms; `api` applies only to `struct`,
  `enum`, `handle`, and procedures (not bindings, tests, or imports).
- Visibility inside LT is determined by per-declaration `export`; default private (visible only in
  that package). This rule applies to **every** call path: bare names, qualified paths, and
  receiver sugar `p.f()` — a private procedure cannot be called from another package through any
  path.
- The target contract is determined by `api`, independently of `export` (§6.7). `export` alone
  remains visible to LT imports but is renamed out of the contract namespace in generated code.
- Package-level bindings use `::` (immutable), are evaluated eagerly, and must not form cycles.
  `::` may contain a runtime expression; there is no comptime evaluator.

### 6.2 Struct

```lt
export User :: struct {
  name: Str
  age: Int
  address: Address?
}
```

- Fields are immutable and read-only from outside. There are no private fields: named-argument construction across
  packages must be able to fill every field.
- Construction **requires named arguments**, all fields required, order free:
  `User(name: "Ana", age: 30, address: None)`.
- No constructor, no inheritance, no `override`, no `abstract`.
- One field may be marked `embed` (see §5.4a). That is not inheritance: the field remains an
  ordinary member and widening is only one step to that field's type.
- An empty `struct` is valid (`export Unit :: struct {}`), useful as a marker.
- Generics attach to the name (`Box<T> :: struct`): `export Box<T> :: struct { value: T }`.
- Struct names are `PascalCase`; fields are `snake_case`.

### 6.3 Procedures & receivers

Named procedures and procedure types have no `fn` keyword:

```lt
export empty :: () -> Catalog { Catalog(books: []) }

export add :: (c: Catalog, b: Book) -> Catalog {
  Catalog(books: c.books.push(b))
}

export size :: (c: Catalog) -> Int { c.books.len() }
```

`c.add(b)` ≡ `add(c, b)`; `c.size()` ≡ `size(c)`. `-> Ret` is optional for `Unit`/no result.
Anonymous procedure values use `(x) => expr` or `(x) => { ... }`; `(Int) -> Str` is a
function type. `=>` also remains the match-arm arrow and is disambiguated by position.

Rules:

- A receiver procedure is an ordinary procedure whose **first parameter** has a `struct`/`enum` type.
  No special marker, no `self` (which is an ordinary identifier again).
- The sugar `value.f(args)` only applies when a procedure named `f` exists in the package where the
  value's type is declared. There is no dynamic dispatch; the result is always `f(value, args)`.
- A receiver procedure **must** be in the same package as its receiver type
  (coherence). This is also what makes mapping to Go methods valid.
- Overloading is only valid when the **receiver type** differs: `len :: (p: Point) -> ...` and
  `len :: (s: Shape) -> ...` may coexist. Overloading by name or arity is forbidden.
- Parameters may only have nominal/primitive types; no varargs, no default values.
- A procedure without a struct-typed parameter is an ordinary procedure (`catalog.empty()` only if
  `empty` takes a receiver; otherwise call `empty()`).
- Procedure names are `snake_case`; generics attach to the name:
  `map<T, U> :: (xs: List<T>, f: (T) -> U) -> List<U> { ... }`.

### 6.4 Enum

```lt
export Role :: enum {
  Admin
  Member(Int)
  Guest
}
```

- Variants may have no payload or a payload (one or more types).
- An `enum` without payload equals a typed constant.
- No fields in an enum; behavior lives in package-level functions that take the enum as a
  parameter, and receiver sugar may be used (`role.label()` ≡ `label(role)`).
- A variant is referenced as `Role.Member(3)`; from another package with a qualifier
  (`models.Role.Member(3)`) or through destructuring.

### 6.5 Package-level bindings

```lt
money :: package {
  export DEFAULT_CURRENCY :: "IDR"
  LOOKUP: Map<Str, Int> :: map.empty()
}
```

- Declared with `::` (not `:=` and not `=`), immutable, eager, without parameters.
- `::` may contain a runtime expression; it is an immutable definition, not a comptime constant.
- Typed package binding: `LOOKUP: Map<Str, Int> :: map.empty()`.
- Package-level bindings are `UPPER_SNAKE_CASE`.
- May refer to other bindings in the same package as long as no cycle is formed.
- Exposed through `export` and accessed as `money.DEFAULT_CURRENCY` or through destructuring.
- `:=` is rejected at package scope and on package declarations/items/imports.

### 6.6 Test

```lt
money :: package {
  formats_with_currency :: test {
    p :: Price(amount: 12.50, currency: "IDR")
    expect.eq(format(p), "12.50 IDR")
  }
}
```

- `name :: test { ... }` is a package item with a single identifier name; there is no string title.
- Test names are `snake_case`, share the package namespace and collision rules with all package
  items (casefold + underscore-insensitive), and must be unique per package.
- `export` and `api` are rejected on tests; tests stay package-private.
- Not emitted into the library package (`lt build`); only `lt test` produces test files.
- Target test function names derive from the identifier. TypeScript `it(...)` display labels
  humanise underscores to spaces (`formats with currency`); identifiers and functions keep the
  source identifier.
- The test body is a normal statement block; no parameters, no return type.
- Tests may use any declaration in their package, including private ones.

---

### 6.7 Contract surface (`api`)

`api` marks the declarations that generated target code promises. It is
orthogonal to `export`:

```lt
export api parse :: (s: Str) -> Option<Book>   // contract + importable from LT
api encode :: (b: Book) -> Str                 // contract, LT-private
export helper :: () -> Int                     // LT-only, not contract
scratch :: () {}                               // private to the package
```

`api` composes only with `struct`, `enum`, `handle`, and procedures. `api` bindings,
`api` tests, and `api` imports do not exist: a binding cannot be expressed in a target header
without an init function, and a facade package cannot re-export contract items.

**Surface rule.** `api` is the public target-native surface, not a C ABI. Every
named user type in an `api` signature, field, or payload must itself be declared
`api` (explicit closure); built-ins and prelude types are always allowed.
Collections (`List`, `Map`, `Set`, `Dict`), `Bytes`, generics, fixed arrays, function
values, and `api handle` may appear in `api` declarations. Each target emits its
own native representation: Rust uses `String`/`Vec`/`BTreeMap`/`BTreeSet`/
`Option`/`Result`; TypeScript uses readonly arrays/`Map`/`Set`, Python uses
native `list`/`dict`/`set`, and Go uses slices plus native primitive-key
`map`s — each with minimal ordered-entry wrappers only for composite keys,
unhashable values, Go's insertion-ordered `Dict`, and sum types where the host
lacks them. C uses plain C aggregates plus its runtime for collections. An
`api` type graph must still be acyclic where a target lays types out by value;
recursion is rejected with a diagnostic.

**Opaque handles.** `Name :: handle` with `api` (for example `export api Store :: handle`)
declares a pointer-sized opaque value owned by the host. It has no fields and no constructor;
LT never allocates or frees it. `Option<Handle>` is the nullable form (`NULL` in C). A handle
cannot be compared, ordered, or displayed, and a type containing one loses
`Eq`/`Ord`/`Display`. The manifest lists the declaration as `kind: "handle"` and
references the type as `handle(Name)`.

**Emission.** `api` declarations keep stable target names and use the same
representation as non-`api` declarations. `export` without `api` stays visible
to LT imports and generated tests but leaves the contract namespace:
`_lt_<package>_<name>` in TypeScript/Python, `Lt_<Package><Name>` in Go.
Package bindings follow the `UPPER_SNAKE_CASE` target mapping in §4. Freed-keyword
identifiers are escaped when a host target reserves them.
`lt api <entry>` prints the canonical semantic manifest as deterministic JSON;
the manifest lists only `api` declarations. At `api` entry points, host-provided
`Str` values are validated and trap on U+0000 (and on invalid UTF-8 or lone
surrogates where the target string type can carry them). A C-compatible FFI
profile is a separate future adapter over this manifest, not part of the
default output.

**Native numeric representations.** `Decimal` is allowed anywhere in `api`
like `Int` and `Bytes` (fields, enum payloads, arrays, collections, function
signatures, and `Result`). Each target emits its native representation: Rust
`lt::Decimal` (i128 coefficient plus scale), TypeScript `lt.Decimal` immutable
helper (`bigint` coefficient plus scale), Python generated `lt.Decimal` helper
(not stdlib `decimal.Decimal`), Go `lt.Decimal` struct (128-bit coefficient
limbs plus scale), and C `lt_decimal` struct in the runtime header. A host that
constructs a `Decimal` manually must satisfy the invariant (`scale` in
`0..=28` and an exactly representable coefficient); an invalid value crossing
the `api` boundary is a host-contract failure (trap), not a language error.
Built-in enums `NumError` and `Rounding` also require target mappings when they
appear in `api` signatures or in `Result<T, NumError>` values across the
contract.

---

## 7. Statements & Expressions

**Statements:** local binding `x :: expr` or `x: T :: expr` (immutable), mutable local
`x := expr` or `x: T := expr`, destructuring (`Point { h :: x, y } :: p` or `:= p`),
assignment `=` (only to mutable locals), `return`, `if`, `for`, `while`, `break`,
`continue`, expressions. Two statements on the same line = compile error.

Local forms:

| Form | Meaning |
|---|---|
| `x :: expr` | immutable binding, inferred |
| `x: Type :: expr` | immutable binding, typed |
| `x := expr` | mutable local variable, inferred |
| `x: Type := expr` | mutable local variable, typed |
| `x = expr` | assignment (only to mutable variables) |

Destructuring follows the same operators and alias direction `local :: source`:
`Point { horizontal :: x, y } :: p` binds locals from fields; the `:=` form makes the
local bindings mutable. `::` bindings cannot be assigned. `:=` is legal only for local
declarations and is rejected at package scope, on package items, on imports, and on
package declarations. `=` remains assignment only.

**Expressions:** literal, identifier, struct construction, procedure call, receiver call,
field access, qualified path, `[]` list literal, `[:]`/`["k": v]` dict literal, `match`,
`if` expression, lambda, template,
tagged template, JSX, `?`.

**Blocks:** only the body of a procedure, `if` branches, and `match` branches evaluate to their
last expression. Standalone blocks are statement-only; `x :: { … }` is illegal.

**Lambda:** `(x) => expr` or `(x) => { ... }` (no `fn` keyword). A lambda captures values
only (no mutable closures). `?` and `return` inside a lambda apply to the lambda; its
result type must match the propagated `Option`/`Result`.

**`match`** must be exhaustive through nested patterns. Patterns: `_`, `None`, `Variant`,
`Variant(p, ...)` where `p` may be another pattern — so `Ok(Value.Int(n))` and `Some(Some(x))` are valid.
Struct patterns are also allowed when the scrutinee is a struct: `Point { x, y }` and
`Tagged { point: Point { x, y } }`; a field written without `:` binds a field of that name.
Because there are no literal patterns, a struct pattern whose fields are all bindings/wildcards is
irrefutable, and `match` still needs one irrefutable arm. Alternatives may be combined with `|`
(`E.A(n) | E.B(n)`) as long as they all bind the same names and types. Guards are written `pat if cond => …`, evaluated after binding, and a guarded arm
**does not** count as closing exhaustiveness. Literal patterns are not supported.
Exhaustiveness is checked recursively through nested patterns, including nested
variant payloads and struct fields; a non-exhaustive `match` at any depth is a compile
error. There is no runtime unmatched-match trap.

```lt
match role {
  Role.Admin     => "admin"
  Role.Member(n) => `member-${n}`
  Role.Guest     => "guest"
}
```

**Loops:** `for x in list`, `for x in set`, `for key in map`, and `for key in dict` — `Map`/`Dict`
are iterated through their keys (use `.values()` for the values), `Set` through its sorted elements. `while
cond`.
`break` and `continue` are only valid inside the nearest loop. Loop state changes only through
local mutable variables declared with `:=`.

**Qualified paths:** at most 3 segments.

| Segment | Form | Example |
|---|---|---|
| 2 | `package.{type\|procedure\|binding}` | `money.Price`, `money.format(p)`, `money.DEFAULT_CURRENCY` |
| 3 | `package.Type.Variant` | `models.Role.Admin` |
| 4+ | none | `money.Price.field` = compile error |

Resolution of the first segment: **local binding** → **destructuring result name** → **package
qualifier from `import`**. If a name matches in more than one category = error, not silent
resolution.

---

## 8. Operator Semantics

| Operator | Rule |
|---|---|
| `+ - * / %` (Int) | Checked; sugar for `int.add/sub/mul/div/rem`, returning `Result<Int, NumError>`. Overflow (including `-Int.min` and `Int.min / -1`) is `Err(Overflow)`; `/0` and `%0` are `Err(DivisionByZero)`; `Int.min % -1` is `Ok(0)`. Division truncates toward zero (`-7 / 2 == Ok(-3)`) and `%` follows the sign of the dividend (`-7 % 2 == Ok(-1)`). No wrapping. |
| `-` unary (Int) | On non-literal operands, sugar for `int.neg`, returning `Result<Int, NumError>`; `-Int.min` is `Err(Overflow)`. A negative integer literal is folded and stays `Int`. |
| `+ - * / %` (Decimal/mixed) | Sugar for `decimal.add/sub/mul/div/rem`, returning `Result<Decimal, NumError>`. If either underlying operand is `Decimal`, the other widens from `Int` to `Decimal`; two `Int` operands stay `Int`. Exact-only rules are in §5.1b; `/0` and `%0` are `Err(DivisionByZero)`, non-terminating division is `Err(NonTerminating)`, and scale/coefficient limits yield `Err(ScaleOverflow)`/`Err(Overflow)`. |
| `-` unary (Decimal/mixed) | On non-literal operands, sugar for `decimal.neg`, returning `Result<Decimal, NumError>`; `-i128::MIN` is `Err(Overflow)`. A negative decimal literal is folded and stays `Decimal`. |
| `Result<T, NumError>` operands | Numeric operators accept `T` or `Result<T, NumError>`. Operands are evaluated left to right; the first `Err` operand is returned directly, otherwise operands are unwrapped and computed. Auto-propagation is expression-level only. |
| `== !=` | Always `Bool`; sugar for generic `eq.eq`/`eq.ne`. Plain values only; a `Result` operand must be handled first. Requires `Eq`. Struct/enum: structural by content; `Bytes`: byte-for-byte; `Decimal`: numeric value (scale ignored). |
| `< <= > >=` | Always `Bool`; sugar for `ord.lt`/`ord.le`/`ord.gt`/`ord.ge`. Plain values only; requires `Ord`. Primitive operands: `Int` and `Decimal` (numeric value, mixed allowed), `Str` (lexicographic per code point), `Bytes` (lexicographic unsigned byte sequence). Derived `Ord` on structs/enums is consumed via `ord.cmp`, `sort`, `Map`, and `Set`. |
| `&& \|\|` | `Bool`, short-circuit. |
| `!` | `Bool`. |

Mapping note: Python rounds down for `//` and its `%` follows the divisor — the emitter
**must** wrap these operations so the result is identical to the rules above. Checked
`Int`/`Decimal` failures must return `Err`, never raise a host panic.

---

## 9. `?` — Propagation

- `expr?` on `Option<T>` is only valid in a function returning `Option<U>`.
- `?` inside a lambda returns from the lambda, not the enclosing procedure.
- `expr?` on `Result<T, E>` is only valid in a function returning `Result<U, E>`.
- `Option` and `Result` must not be mixed in one function.
- `None`/`Err` is `return`ed directly; otherwise the value is extracted.

---

## 10. Built-in Traits

Three traits are known to the compiler. All are **derived automatically** for every `struct` and
`enum`:

| Trait | Default behavior |
|---|---|
| `Display` | Structural format: `User(name: "Ana", age: 30)`, `Role.Member(3)`, `Bytes(1, 2)`. |
| `Eq` | Structural comparison of all fields/variants. |
| `Ord` | Lexicographic over fields in declaration order; enum variants sorted in declaration order. |

`Int`, `Decimal`, and `Bytes` have built-in `Display`, `Eq`, and `Ord`; `to_string` cannot be overridden for them. `Decimal` compares by numeric value (ignoring stored scale) and displays its stored scale (`1.50`, `5.0`); `Bytes` displays as `Bytes(1, 2)` (empty `Bytes()`) and orders by unsigned byte value.

- **`Eq` and `Ord` cannot be overridden.** Both are used by `sort`, `Map`, and `Set`, and all
  targets implement them through different paths (`sort.Slice`, `__lt__`, a C comparator); allowing
  them to be overridden would break parity.
- **`Display` can be overridden** by declaring a receiver procedure named `to_string` in the
  package where the type is declared:
  `export to_string :: (p: Price) -> Str { … }`. The canonical call is
  `display.to_string(v)`; `v.to_string()` is receiver sugar.
- Every value that has `Display` can be converted through `to_string()`. A user `to_string`
  wins over the built-in version, **including inside `${…}` interpolation**.
- `Ordering` is a prelude enum: `Ordering.Less`, `Ordering.Equal`, and
  `Ordering.Greater` are values, and `ord.cmp` returns `Ordering`. `sort`, `Map`,
  and `Set` use it internally. `NumError` and `Rounding` are built-in prelude enums
  as well (§5.1b); `NumError` has no payload or message function and displays
  deterministically as structural enum data.

Ord is used by `sort`, `Map`, and `Set`:
- struct: lexicographic over fields in declaration order (compared recursively with `Ord`).
- enum: declaration order of variants, then payload.
- `Option`/`Result`: fixed internal order (`none < some`, `ok < err`) for stability, not
  part of the public contract.

---

## 11. Templates & Tagged Templates

```lt
s :: `Hi ${user.name}, total ${n}`

SqlArg :: enum {
  I(Int)
  S(Str)
}

q :: query`SELECT * FROM users WHERE id = ${SqlArg.I(id)}`
```

- In a **plain template**, `${expr}` must have a type that has `Display`, and the result is always
  `Str`. `Unit` may not be interpolated. The `Display` used is the derived version or the
  user's `to_string` version if one exists.
- Multiline is **verbatim**: newlines and indentation inside the backticks are preserved as-is.
  There is no auto-dedent; use `.trim_indent()` from the stdlib.
- **Tagged template**: the tag must be a path pointing to a **package-level function** (e.g. `query`,
  `sql.query`), with signature `(List<Str>, List<T>) -> R`. `T` is written concretely and must
  not use a type parameter.
- Every `${expr}` in a tagged template must be **exactly** of type `T`; there is no `Display`
  conversion, no implicit `Some` wrapping, no automatic variant selection. The value
  is passed as-is, so the tag can inspect it through `match`.
- Mixed-type values are expressed with a user enum used as `T`.
- The invariant remains `parts.len() == values.len() + 1`. There is no built-in tag and no automatic
  escaping.
- To convert a value to `Str` in a `${…}` position where `T = Str`, use
  `to_string()`.

---

## 12. JSX

```lt
<Element tag="div" class_name="user">
  <Element tag="span">{user.name}</Element>
</Element>
```

- The tag name = the name of a `struct` visible in scope (local, destructuring result, or package
  qualifier). **A lowercase tag = compile error**, because type names must be `PascalCase` and Go
  only exports capitalized identifiers.
- Attributes = named arguments. Value: string literal or `{expr}`.
- An attribute may be named like a keyword, because its position is always followed by `=`
  (`<div class="x">`). An attribute name that is not a struct field is still a compile error like
  any ordinary named argument.
- Children are collected into the `children` argument **only if** the struct declares a
  `children` field. If there is no such field but there are children = compile error.
- Plain text between tags = one `Str` child. Allowed only if the `children` field is of type
  `List<Str>` (or `List<T>` with `T` = `Str`).
- `<X />` = no children.
- The opening and closing tags must match exactly.
- JSX is an **ordinary value construct**: `<Element …>` ≡ `Element(…)`. No lifecycle,
  no render, no framework.

---

## 13. Import

Imports are name-first declarations inside the package block, before the first non-import
item:

```text
import_decl = binding [ "{" import_item,* "}" ] "::" "import" [ source ] [ "from" STRING ]
import_item = Identifier [ "::" Identifier ]        // local :: source
```

```lt
app :: package {
  // same dependency: source defaults to the binding
  util { twice } :: import

  // external dependency: `from` names a key declared in lt.toml
  post { Post } :: import from "blog"

  // local binding differs from source: write source on the right
  cash { P :: Price } :: import money from "wallet"

  // re-export keeps the export prefix
  export money { P :: Price } :: import from "wallet"
}
```

- The LHS `binding` is the local qualifier/binding name (`lowercase_snake` / `snake_case`).
  `source` is the source package name; if omitted, source defaults to `binding`.
- If the LHS differs from the source, write the source on the right:
  `cash { P :: Price } :: import money from "wallet"`.
- The dependency key uses `from "key"` after the optional source.
- Import item aliases use `local :: source`: `fmt :: format`, `P :: Price`.
- Import binding/alias casing follows the bound declaration kind: type aliases are
  `PascalCase`, value/function aliases are `snake_case`. Source names are only checked for
  existence in the target package.
- Only **packages** can be imported, not files and not loose symbols. The package name is
  written explicitly and verified to exist in the target dependency.
- Imports live **inside the importing package block** and must precede the first non-import
  item. A package's import table is private to it; top-level imports are rejected.
- `import (...)` groups are removed: one import is one declaration. `:=` on an import is a
  compile error. The formatter gathers imports at the top of the package, one per line, sorted
  as today, preserving blank-line subgroups; item lists preserve source order.
- **Addressing.** `package { ... } :: import` resolves inside the same dependency.
  `... :: import from "<key>"` resolves the dependency key `<key>` (declared by the
  importing package's manifest). File paths are never part of an import.
- **Package identity** is `(dependency, package name)`. Package names must be unique within one
  dependency; two dependencies may both declare a package named `user`, disambiguated by `from`
  and/or a different local binding.
- **Destructuring** (`{ … }`) is optional and may only name declarations that are `export`ed or
  names re-exported by the target package. If omitted, the package is bound as a qualifier.
  Destructuring does **not** disable the qualifier: `money { Price } :: import` may still use
  `money.format(...)`. An empty list `{}` = error.
- Dot imports and blank imports are rejected: every name is always referred to through a
  qualifier.
- **No path imports.** The v3 forms and URL specifiers are rejected. `lt migrate` rewrites a
  local path to the target package name, and a GitHub URL to a manifest key plus `from`.
- A package declared in the same file as the importer is addressed like any other package:
  `sibling :: import` (explicit; there is no implicit visibility inside a file).
- An import name that clashes with a local declaration, or with another import binding name,
  = compile error (there is no "local wins" rule). Imported item bindings are emitted into the
  package namespace and participate in the casefold + underscore-insensitive package collision
  check; a qualifier is a source-only name and uses exact source-name uniqueness (so
  `user { User } :: import` remains valid).
- Using a type/procedure/binding from a package that is not imported = compile error.
- An unused import = **compile error**, checked per package. An import declaration is considered
  used when at least one of its bindings is referenced; `export` imports are always considered
  used.
- Import cycles = compile error, with a message showing the cycle.

### Re-export

- The form is `export money { P :: Price } :: import from "wallet"` (optionally with a source
  package or without `from` inside the same dependency). A non-empty item list is required;
  wildcards and forms without a list are rejected.
- A re-exported name becomes part of this package's API: consumers can write
  `facade { P } :: import` or `facade.P`.
- Re-export does not create a new type. `facade.P` and `money.Price` are the same nominal
  type; the emitter still refers to the originating package.
- A re-exported name must be part of the originating package's API: an `export`ed declaration or
  an explicit re-export result from that package. A private name = error.
- A name conflict with a local declaration or another re-export result = compile error.
- Re-export does not propagate implicitly: a package only exposes the names it explicitly
  re-exports. Package qualifiers are not re-exported.

### Manifest

External dependencies are declared in `lt.toml` at the project root:

```toml
[build]
out = "dist"

[dependencies]
acme  = { git = "https://github.com/acme/lt-lib", version = "^1.2", root = "." }
utils = { path = "../utils" }
```

- Dependency keys follow `[a-z][a-z0-9_]*` and are used in `from "<key>"`; keys cannot contain `/`.
- `version` accepts a semver range (`^`, `~`, `=`, `*` in v1), an exact tag, or a 40-hex
  commit. Branches are rejected.
- `root` is optional (default `"."`): the subdirectory inside the checkout that becomes the
  dependency's package root and must contain that dependency's `lt.toml`.
- `[build] out` is optional and relative to the project root; it sets the default output root
  for `lt build`/`lt test`, and `--out` overrides it. Absolute paths and `..` are rejected.
- Otherwise the v1 manifest only contains `[dependencies]`; `[package]`, workspaces, and publishing
  metadata are deferred.
- The project root = the nearest ancestor of the entry that has an `lt.toml`. Without `lt.toml`, only
  local imports are allowed.

### Dependency resolution

- Resolution is **transitive**: each dependency's manifest is also read.
- One version per source per build: the resolver picks the highest version satisfying all
  ranges. Ranges that cannot be reconciled = compile error, with the list of parents and their ranges.
- v1 sources: git (`https`/`ssh`) and local paths. No registry.
- Path dependencies are not pinned to a commit; always live. Their transitive dependencies still enter the lock.
- Transport: git `https`/`ssh` (plain `http://` only for loopback) and local paths. No raw-file
  transport; URL imports were removed. Authentication uses git credentials. No custom signatures in v1.

### Lockfile

- `lt.lock` is a versioned-format resolution graph: canonical source, commit, root, sha256 per
  file, and edge requirements. An entry's identity is `(source, commit)`, not content.
- `lt.lock` must be committed.
- **The build and check never write the lock.** A missing, incomplete, or unsatisfying lock (against the manifest
  ranges) = error telling you to run `lt update <key>` or `lt update --all`.
- `lt update <key>` re-resolves that key and its closure; `lt update --all` re-resolves
  the entire graph. `lt add` writes the manifest and lock; `lt remove` prunes the lock entries
  that are no longer reachable.
- Source order during build: `vendor/` → cache → fetch the locked commit. `--offline` forbids
  network entirely. The default cache is `$XDG_CACHE_HOME/lt` or `~/.cache/lt`;
  `LT_CACHE_DIR` overrides it.
- `lt vendor` copies the locked source tree into `vendor/`; path dependencies are not vendored.
- `lt migrate [--write]` migrates local path specifiers, v3 dependency paths
  whose first segment is a manifest key, GitHub raw URLs with a tag or commit,
  and multi-package files. Dry-run is the default.

---

## 14. Test

- `lt test -t <target>` generates native test files and then runs them: `vitest`, `pytest`,
  `go test`, a C test binary compiled with `cc`, and `cargo test` for Rust. For TypeScript,
  `lt test -t ts ... --run` runs `vitest`; without `--run` it only emits.
- `test` declarations are `name :: test { ... }` package items and are not emitted into the
  library package (`lt build`); only `lt test` produces test files.
- Test names are `snake_case` identifiers, unique per package, and share the package namespace
  and casefold + underscore-insensitive collision check with all other package items.
- Target test function names derive from the identifier. TypeScript display labels humanise
  underscores to spaces (`formats with currency`); identifiers and functions keep the source
  identifier. CLI target-specific title-slug collision validation is not needed.
- Assertions only through the `expect` pseudo-package: `expect.eq(a, b)`, `expect.not_equal(a, b)`,
  `expect.true(x)`, `expect.false(x)`. When exactly one operand of `expect.eq`/`expect.not_equal`
  has type `Result<T, NumError>`, it is unwrapped; an `Err` fails the test. If both operands are
  `Result<T, NumError>`, they are compared as values.
- No mocking, no setup/teardown, no parallel tests. All tests must be
  deterministic and pure.
- A target passes only if the **entire** conformance suite passes on that target.

---

## 15. Errors & Traps

**Compile error** (rejected by the compiler): every violation in this document, including naming,
duplicate package names within one dependency, import cycles, unused imports, a lock
that does not satisfy the manifest, `?` in the wrong context, non-exhaustive `match` at any
pattern depth, invalid Decimal literals (non-zero digits beyond scale 28), unknown
types, paths longer than 3 segments, lowercase JSX tags.

LT-level operations have no traps. Arithmetic failures are `Result<T, NumError>` values,
absence and partial lookups are `Option`, and a missing `match` arm is a compile error.
There is no `option.unwrap`/`result.unwrap`, no arithmetic trap, and no runtime
unmatched-match trap.

**Trap** (host failure outside language semantics; the program stops and cannot be caught
from LT):

- Invalid values at the `api` boundary: invalid UTF-8 or U+0000 in a host `Str`, an
  invalid host `Decimal` (for example `scale > 28` or a malformed coefficient), or another
  host value violating its target contract
- Unbounded recursion (stack overflow); the maximum depth differs per host and is not
  guaranteed to be uniform
- Out-of-memory
- Test-runner `expect.*` assertion failures (reported by the test harness)

Collection index out of bounds does **not** trap: `xs[i]`, `m[k]`, `d["k"]`, and `s[i]`
return `None`. Traps are mapped to the target's native mechanism (panic/exception) but are
**never** used as normal flow.

---

## 16. Output

- **One package → one host module.** The module path is the source path relative
  to the common root of the entry files, plus the package name. A lone
  `wallet/money.lt` has entry root `wallet/`, so it produces `out/ts/src/money.ts`,
  `out/py/gen/money.py`, and `out/go/gen/money/money.go`. C and Rust follow the
  package rule in [Backends](backends/index.md).
- For the module-per-package targets, external dependency packages are emitted
  under the `_deps` prefix: `out/ts/src/_deps/<key>/<dir>/<package>.ts`,
  `out/py/gen/_deps/<key>/<dir>/<package>.py`,
  `out/go/gen/_deps/<key>/<dir>/<package>/<package>.go`. `_deps` is reserved at
  the source root. C and Rust use their unified output; see
  [Backends](backends/index.md).
- If the common entry root is above the file's directory, that directory stays in
  the module name. Example: with an entry root above `collections/`,
  `collections/map.lt` with `package map_case` produces the module
  `collections/map_case`. A file with several packages produces one module per
  package, all in the same directory.
- Tests and usage are only emitted for packages owned by the root project, not for dependency
  packages.
- Output file names remain `snake_case`. `struct`/`enum` identity remains `PascalCase`. Procedure/field
  names follow the target convention: `camelCase` in TypeScript, `snake_case` in Python, and
  `PascalCase` for exported Go names with `camelCase` for private ones. Package-level bindings
  keep `UPPER_SNAKE_CASE` in TypeScript, Python, C, and Rust; Go emits `MaxAmount` for exported
  and `maxAmount` for private bindings. Identifiers named after freed keywords are escaped when
  the host reserves them.
- **Naming.** `api` declarations keep a stable target name. `export` without `api` is renamed to
  `_lt_<package>_<name>` in TypeScript/Python and `Lt_<Package><Name>` in Go; C uses
  `Lt_<package>_<name>` for non-api exports and private declarations. Private declarations use
  the target's private convention (`_name` in Python/TypeScript, lowercase in Go). In the
  TypeScript `lt test` tree private declarations are exported so generated tests can call them;
  `lt build` keeps them module-local.
- **Contract shape.** `api` and non-`api` declarations use the same target-native
  representation. Rust uses `String`/`Vec`/`BTreeMap`/`BTreeSet`/`Option`/`Result` and native
  structs/enums/arrays inside package modules; there is no default C header or staticlib
  contract. Go uses native slices (`[]T`), primitive-key `map[K]V`/`map[T]struct{}` plus
  `lt.Map`/`lt.Set` ordered-entry fallbacks for composite or non-comparable keys/elements, and
  the generated `lt.Dict` insertion-order wrapper plus `lt.Variant` for sums (no
  `*Impl`/`LtTo*`/`LtFrom*` boundary). TypeScript uses native readonly arrays (`List`), native
  `Map` for `Dict` and primitive-key `Map`, native `Set` for primitive-element `Set`, and
  `lt.LMap`/`lt.LSet` ordered-entry fallbacks for composite/object keys or elements; Python uses
  native `list`/`dict`/`set` with ordered-entry fallbacks for composite/unhashable keys or
  elements. Both distinguish `List`/array and `Map`/`Dict` display kinds through type-aware
  helpers/metadata, and copy collections at value boundaries. C uses plain structs,
  `const char *` strings, array wrappers, tag-plus-payload enums, and runtime containers;
  `Option<(..) -> ..>`, `Option<handle>`, and `Option<Str>` are nullable pointers. `Decimal` is
  represented by `lt::Decimal` (Rust), `lt.Decimal` (TypeScript/Python helpers, Go struct),
  and `lt_decimal` in the C runtime header, and is valid anywhere `Int`/`Bytes` is valid in
  an `api` surface. Host strings crossing `api` are validated recursively for U+0000 and
  target-specific UTF-8/surrogate validity; host `Decimal` values are validated for the
  scale `0..=28` and coefficient invariant. A future C-compatible FFI profile is a separate
  adapter over the semantic manifest.
- Every output tree has a self-contained runtime split into per-domain modules (only the used domains plus core are emitted, including `bytes` when `Bytes` is used and decimal helpers when `Decimal` is used): TypeScript `_lingua_rt/`, Python `lt_runtime/`, Go `lt/*.go`, C `lt_runtime.{h,c}` with per-domain headers and `lt_bytes.{h,c}`, and inline `lt::*` modules in the Rust crate.
- Type & construction mapping table: see [PLAN.md §5](../PLAN.md).
- User code must pass `tsc --strict`, `mypy --strict`, as well as `go vet` and an empty `gofmt -l`.
  Canonical formatter: `lt fmt`.
- Concrete mapping per backend: [`backends/typescript.md`](backends/typescript.md),
  [`backends/python.md`](backends/python.md),
  [`backends/go.md`](backends/go.md).

---

## 17. Stdlib

v1 pseudo-classes become lowercase **pseudo-packages**, consistent with the package naming
rules. All are available without `import`. The canonical call form is
`pseudo_package.function(receiver, …)`:

```lt
str.len(s)              list.map(xs, (x) => x + 1)     map.get(m, k)
dict.get(d, "k")        set.union(a, b)                  array.len(a)
option.unwrap_or(o, d)  result.map(r, f)                 display.to_string(v)
decimal.round(d, 2, Rounding.HalfEven)                  int.div(a, b)
ord.cmp(a, b)           eq.eq(a, b)                      json.parse(text)
bytes.len(b)
```

Receiver sugar (`s.len()`, `xs.map(f)`, `m.get(k)`, `v.to_string()`) is a pure
desugaring to the same canonical operation and remains valid.

| Surface | Contents |
|---|---|
| `display` | `to_string(value) -> Str` for every value with `Display`; a user receiver `to_string` wins, including in interpolation |
| `int` | `add(Int, Int)`, `sub(Int, Int)`, `mul(Int, Int)`, `div(Int, Int)`, `rem(Int, Int)`, `neg(Int)` → `Result<Int, NumError>`; checked with no wrapping |
| `decimal` | `add`, `sub`, `mul`, `div`, `rem`, `neg`, `abs` → `Result<Decimal, NumError>`; `round(Decimal, Int, Rounding)`, `add_round`/`sub_round`/`mul_round`/`div_round(Decimal, Decimal, Int, Rounding)` → `Result<Decimal, NumError>`; `from_int(Int) -> Decimal`, `scale(Decimal) -> Int`, `to_int(Decimal) -> Option<Int>` |
| `str` | `len`, `trim`, `trim_indent`, `lower`, `upper`, `split`, `starts_with`, `ends_with`, `contains`, `replace`, `slice`, `chars`, `parse_int`, `parse_decimal` |
| `bytes` | `empty() -> Bytes`, `from_str(Str) -> Bytes`, `to_str(Bytes) -> Option<Str>`, `len(Bytes) -> Int`, `get(Bytes, Int) -> Option<Int>`, `slice(Bytes, Int, Int) -> Bytes`, `concat(Bytes, Bytes) -> Bytes`; receiver sugar `b.len()`, `b.get(i)`, `b.slice(start, end)`, `b.concat(other)`, `b.to_str()` |
| `list` | `len`, `get(Int) -> T?`, `push`, `pop`, `map`, `filter`, `fold`, `any`, `all`, `sort`, `sort_by(Key)`, `enumerate() -> List<Pair<Int, T>>`, `zip(List<U>) -> List<Pair<T, U>>`, `reverse`, `concat`, `contains`, `index_of`, `join(Str) -> Str` (only `List<Str>`) |
| `map` | `empty()`, `from(List<Entry<K, V>>)`, `len`, `get(K) -> V?`, `insert`, `remove`, `keys`, `values`, `entries() -> List<Pair<K, V>>`, `contains_key` |
| `dict` | `len`, `get(Str) -> V?`, `insert(Str, V)`, `remove(Str)`, `keys() -> List<Str>`, `values() -> List<V>`, `entries() -> List<Pair<Str, V>>`, `contains_key(Str)`; built from the literal `["k": v]` |
| `set` | `empty()`, `len`, `insert`, `remove`, `contains`, `union`, `intersect`, `difference` |
| `array` | `len`, `get(Int) -> T?` (fixed-size arrays; indexing also works) |
| `option` | `is_some`, `is_none`, `unwrap_or`, `map`, `and_then` |
| `result` | `is_ok`, `is_err`, `unwrap_or`, `map`, `map_err`, `and_then` |
| `eq` | `eq(A, A) -> Bool`, `ne(A, A) -> Bool` (generic, requires `Eq`) |
| `ord` | `cmp(A, A) -> Ordering` (generic, requires `Ord`); `lt`/`le`/`gt`/`ge(A, A) -> Bool` for `Int`/`Decimal` (mixed allowed), `Str`, and `Bytes` |
| `json` | `parse(Str) -> Result<Value, Str>`, `stringify(Value) -> Str`, `pretty(Value, Int) -> Str` |
| `Value` | built-in enum from the `value` prelude: `Null`, `Bool(Bool)`, `Int(Int)`, `Decimal(Decimal)`, `Str(Str)`, `Array(List<Value>)`, `Object(Dict<Value>)` |
| `expect` | `eq`, `not_equal`, `true`, `false` (only valid inside a `test`) |
| Built-in enums | `Ordering` (`Less`, `Equal`, `Greater`), `Value`, `NumError` (`DivisionByZero`, `Overflow`, `ScaleOverflow`, `NonTerminating`, `InvalidScale`), and `Rounding` (`HalfEven`, `HalfUp`, `Trunc`, `Floor`, `Ceil`) — all from the prelude |

### Numbers

`Int` operations `int.add/sub/mul/div/rem/neg` are checked and return `Result<Int, NumError>`:
overflow (including `-Int.min` and `Int.min / -1`) is `Err(Overflow)`; `/0` and `%0` are
`Err(DivisionByZero)`; `Int.min % -1` is `Ok(0)`. Division truncates toward zero and `%`
follows the sign of the dividend. No operation wraps.

`Decimal` operations `decimal.add/sub/mul/div/rem/neg/abs` return `Result<Decimal, NumError>`
and never round silently: `add`/`sub` align scales and report `Err(Overflow)` if the
coefficient does not fit `i128`; `mul` reports `Err(ScaleOverflow)` if the result scale
exceeds 28 and `Err(Overflow)` on coefficient overflow; `div` is exact-only (`Err(DivisionByZero)`,
`Err(NonTerminating)`, `Err(ScaleOverflow)`, `Err(Overflow)`, with result scale starting at
`max(operand scales)` and extending minimally until the remainder is 0); `rem` aligns to
`max(sa, sb)` and uses integer remainder truncating toward zero with the dividend's sign;
`neg`/`abs` report `Err(Overflow)` on `i128::MIN`. `Int` widens to `Decimal` where a
`Decimal` is expected; there is no implicit `Decimal` → `Int`.

`decimal.round(d, scale, mode)` and `decimal.add_round`/`sub_round`/`mul_round`/`div_round(a, b, scale, mode)`
perform explicit rounding and return `Result<Decimal, NumError>`. The scale must be in
`0..=28`, else `Err(InvalidScale)`. The stored result has exactly the requested scale
(padding zeros as needed). Numeric `Result` arguments auto-propagate; these distinct
names avoid same-name overloading, since the language only allows overloading by
receiver type. `Rounding.HalfUp` rounds ties away from zero, `HalfEven` rounds ties to
even, `Trunc` rounds toward zero, `Floor` toward `-infinity`, and `Ceil` toward `+infinity`.

`decimal.from_int(Int) -> Decimal` is total (scale 0); `decimal.scale(Decimal) -> Int`
reports the stored scale; `decimal.to_int(Decimal) -> Option<Int>` returns `Some` only when
the value is an exact integer that fits in `i64` (otherwise `None`).

`str.parse_decimal(s) -> Option<Decimal>` accepts an optional sign, digits, a fraction,
and an optional exponent, with no underscore separators. It rejects invalid syntax,
out-of-range values, and values unrepresentable at scale 0..=28, and never rounds: excess
trailing zeros beyond 28 fractional digits are trimmed minimally, while any non-zero digit
beyond scale 28 gives `None`. `str.parse_int(s)` remains `Option<Int>`.

Comparisons `== != < <= > >=` are sugar for `eq.eq`/`eq.ne` and `ord.lt`/`ord.le`/`ord.gt`/`ord.ge`
and always return `Bool`; they accept plain values only, so `Result` operands must be
handled first with `?` or `match`. The ordering sugar accepts primitive `Int`/`Decimal`
(mixed allowed), `Str`, and `Bytes`; derived `Ord` on structs/enums is consumed through
`ord.cmp`, `sort`, `Map`, and `Set`.

### JSON

`json.parse` keeps its `Result<Value, Str>` signature and classifies numbers by lexeme:

- A plain integer token (no `.` and no `e`/`E`) becomes `Value.Int` when it fits `i64`; if
  it is outside `i64` but fits `Decimal` (i128 coefficient at scale 0), it becomes
  `Value.Decimal`; otherwise it is `Err`.
- A token containing `.` or `e`/`E` becomes `Value.Decimal` when exactly representable
  (the exponent normalizes to coefficient and scale; no rounding; the excess-trailing-zero
  rule of §5.1a applies), else `Err`.

`\u0000` is rejected because `Str` forbids U+0000. Objects become `Value.Object(Dict<Value>)`
so key order is preserved; duplicate keys: last wins; trailing garbage, `\u0000`, and depth
over 128 are errors. `Bytes` is not JSON data.

`json.stringify` writes compact JSON without spaces, follows `Dict` key order, and writes
non-ASCII as-is. `Value.Int` stringifies as a plain integer. `Value.Decimal` with scale > 0
stringifies with a decimal point preserving the stored scale; `Value.Decimal` with scale 0
stringifies with `e0` appended (for example `1000e0`), so JSON round-trips both type and
scale. `json.stringify` accepts only `Value`, and `json.parse` never returns `Bytes`.
`json.pretty(value, indent)` keeps the same value and number rules with indentation.

### Option and Result

There is no `option.unwrap` or `result.unwrap`. Handle absence and errors with `match`, `?`,
or `unwrap_or`.

### Reserved names

Pseudo-package names are reserved keywords: declaring your own `str :: package { … }` = compile
error. They are `int`, `decimal`, `eq`, `ord`, `str`, `list`, `map`, `dict`, `set`, `array`,
`option`, `result`, `display`, `json`, `expect`, `bytes` (and `value` for the prelude).
Reserved built-in type names are `Decimal`, `NumError`, `Rounding`, and `Bytes`. The package
name `value` is reserved for the prelude.

Within a spec version, stdlib additions are not breaking changes as long as old signatures
are preserved; v4.0 is a breaking redesign that removes `option.unwrap`/`result.unwrap` and
changes numeric arithmetic to return `Result`.
