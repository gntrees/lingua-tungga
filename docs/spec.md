# Lingua Tungga — Language Specification v3.0

Status: **v3.0 in effect**. v3.0 removes the `Float` primitive and the `math` package in 0.16.0: `Int` is the only numeric type, JSON numbers are integer-only, `Value.Float` and `str.parse_float` are gone, and decimal literals are rejected. The import v3 amendments in §1, §6.1, §13, §15, and §16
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

Biggest change from v2.6: **`Float` is removed**. `Int` is the only numeric primitive; decimal literals and the former `math` package no longer exist. JSON accepts integer numbers only.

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
- Primitive types `Int`, `Bool`, `Str`, `Bytes`; collections `List`, `Map`, `Set`; `Option`, `Result`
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
| Value mutability | All values are **immutable**. `mut` is only allowed on local variables (`let mut`), not on fields, parameters, collection elements, or package bindings. |
| Local mutability | A local `let mut` variable may be reassigned. This is the only form of mutation in the language. |
| Reference cycles | Impossible. A value cannot refer to itself; recursion only goes through bounded structures (`Option`, `List`). |
| Global state | No mutable globals. Package-level bindings are immutable, evaluated eagerly at load, and must not form initialization cycles. |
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
- Number literals: decimal integers, `_` may be used as a separator (`1_000_000`). No hex/octal/binary. Decimal literals such as `1.0` are rejected because `Float` has been removed.
- Boolean: `true`, `false`.
- `None` is a literal keyword, not an identifier.
- String escapes: `\n`, `\t`, `\r`, `\\`, `\"`, `` \` ``, `\$`, `\u{...}`. Any other escape =
  compile error.
- Indentation has no syntactic meaning.
- Statements are separated by newlines: two statements on the same line are a compile error.

**v2 keywords:** `package`, `api`, `export`, `struct`, `enum`, `fn`, `test`, `let`, `mut`,
`break`, `continue`, `return`, `if`, `else`, `for`, `in`, `while`, `match`, `import`,
`from`, `as`, `true`, `false`, `None`, `_`.

**Removed v1 keywords remain reserved:** `class`, `pub`, `static`, `self`. Using them
produces an error naming the replacement (`class` → `package` + `struct`, `pub` → `export`,
`self` → explicit receiver parameter).

**Soft keywords.** A keyword may become a *name* when the position is unambiguously a name:

- After `.`, **all** keywords are allowed: `b.from`, `b.match`, `b.class`.
- Field names, named-argument labels, parameters, and JSX attributes may be **any** keyword, because
  their position is always followed by `:` (or `=`): `struct Range { from: Int }`, `Range(from: 1)`.
- Function names, `let`, pattern bindings, `for` variables, assignment targets, package names, as
  well as import items and aliases may only use `from`, `as`, and `in` — the only keywords that
  cannot start a statement, expression, type, or item. So `fn from(r: Range)` and
  `r.from()` are valid, whereas `fn match(...)` is not.
- Type/struct/enum/variant names do not change: they must be `PascalCase`, and the only capitalized
  keyword is `None`.

Using a forbidden keyword in a name position produces an error suggesting a trailing `_`
(e.g. `` `match` is a keyword; rename it to `match_` ``). The host emitter mangles that name when
the target language requires it: the field `from` becomes `from` in TypeScript, `from_` in Python, and
`From` in Go.

---

## 4. Naming & Formatting

The compiler **rejects** naming violations (not a warning). These rules are enforced, not merely
documented.

| Entity | Style |
|---|---|
| `struct`, `enum`, enum variants | `PascalCase` |
| functions, fields, parameters, local variables, package bindings | `snake_case` |
| package names | `lowercase_snake_case` (`[a-z][a-z0-9_]*`) |
| file names | `snake_case.lt` |
| test titles | free-form string literal; no style rule |

**Case-insensitive uniqueness:** within one package, two names must not be equal regardless of
letter case (`Format` and `format` cannot coexist). The reason is the mapping to
Go: the function `format` becomes `Format`, which would collide with `struct Format`.

The formatter (`lt fmt`) produces the canonical form:

- 2-space indentation, no tabs.
- Maximum width 100 columns; containers exceeding the limit are split one item per line.
- Trailing commas on multiline arguments/lists.
- One blank line between package items; enum variants are written tightly.
- Imports are sorted by path. Multiple adjacent `import` entries
  form one sorted block; blank lines separate sub-blocks and
  each is sorted independently. Entries inside `import ( … )` remain in
  their block, one per line.
- Multiple `package` blocks in one file are separated by **one blank line**, and their order
  is preserved as in the source (the formatter does not reorder packages).
- Braces are always on the same line as the header (`fn f() {`).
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
| `Int` | i64, two's complement, **overflow wrapping**. The only numeric type. |
| `Bool` | `true`/`false`. |
| `Str` | Immutable **UTF-8** Unicode text, compared by code point (not bytes or grapheme clusters), **without U+0000**. `str.len(s)` counts code points; `\u{0}` and JSON `\u0000` are rejected. |
| `Bytes` | Immutable byte sequence with no encoding or NUL invariant and no literal syntax. `bytes.len(b)` counts bytes; equality and ordering compare unsigned bytes lexicographically; `Display` is `Bytes(1, 2)` (`Bytes()` when empty). `bytes.*` reads and builds values (`bytes.empty`, `bytes.from_str`, `bytes.to_str`, `bytes.get`, `bytes.slice`, `bytes.concat`); `Bytes` is not JSON data and cannot contain function values. |

There is no `Float` or other decimal type. Decimal literals are rejected at lex time; use `Int`, for example minor units for money.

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
`str.len(s)`, `list.map(xs, f)`, `map.get(m, k)`, `option.unwrap(o)`,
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
struct Point {
  coords: Int[2]
}

let grid: Int[2][2] = [[1, 2], [3, 4]]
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
export struct TableInfo {
  name: Str
  columns: List<ColumnInfo>
}

export struct UsersTable {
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



### 5.4b Functions as values

Function types are written `fn(A, B) -> R`. The lambda `fn(x: Int) => x + 1` (or `fn(x) => …` when the type
can be inferred from context) produces a value of function type, and that value can be stored in a
`let`, parameter, function result, or package binding and called as `f(x)`.

Restrictions that keep `Eq`/`Ord` total:

- Closures **must not** be stored in struct fields, enum payloads, or inside
  `List`/`Set`/`Map`/`Dict`/`Option`/`Result`.
- In an `api` position, `fn(A, B) -> R` instead means a **thin C function
  pointer**: no captured environment, parameters and result are `api`-legal types, and
  the value crosses the contract boundary as a plain host function pointer.
  `Option<fn(...) -> R>` is a nullable pointer: `None` is `NULL` and `Some`
  is the pointer, in both C and Rust. A non-`Option` pointer is never null. Only a top-level `api fn` can be used as such a value.
- Functions cannot be compared (`==`, `<`) or `to_string`-ed; a struct or
  enum that contains a function pointer loses `Eq`/`Ord`/`Display`.
- A lambda captures **values** at the time the lambda is created, including `let mut`: later changes
  are invisible inside the lambda, and mutations inside the lambda do not leak out.
- Generic functions cannot be used as values; wrap them in a concrete lambda.
- `?` inside a lambda returns from the lambda, and the lambda's result type determines it.

### 5.5 Generics

- Only on `struct`s, `enum`s, and functions.
- Constraints are only built-in traits: `Eq`, `Ord`, `Display`. `Map<K, V>` requires
  `K: Eq + Ord`.
- No higher-kinded types, no associated types, no default type parameters.

---

## 6. Declarations

### 6.1 Package

```lt
// src/money.lt
package money {
  export struct Price {
    amount: Int
    currency: Str
  }

  export fn format(p: Price) -> Str {
    `${p.amount / 100}.${p.amount % 100} ${p.currency}`
  }

  fn helper() -> Int { 0 }   // private: cannot be imported by another package
}
```

Rules:

- `package` **must** wrap all declarations. There are no bare declarations at file top level,
  and no nested `package`.
- A file may declare **one or more** `package` blocks. Each block is an independent module;
  a file without a package is a compile error.
- Imports belong to a package block (§13). File-level imports are the removed v3 form and are
  rejected; `lt migrate` moves them into the block that uses them.
- Package names must be unique within one dependency; two different dependencies may use the
  same name. Package identity is `(dependency, package name)`. Type identity remains nominal
  per loaded module, not determined by package name.
- The file path is not part of package identity. Output paths still mirror the declaring
  file's directory (§16).
- Package contents: `struct`s, `enum`s, functions, `let` bindings, and `test`s. No classes, no
  methods inside types.
- Visibility inside LT is determined by per-declaration `export`; default private (visible only in
  that package). This rule applies to **every** call path: bare names, qualified paths, and
  receiver sugar `p.f()` — a private function cannot be called from another package through any
  path.
- The target contract is determined by `api`, independently of `export` (§6.7). `export` alone
  remains visible to LT imports but is renamed out of the contract namespace in generated code.
- Package-level bindings are immutable, evaluated eagerly, and must not form cycles.

### 6.2 Struct

```lt
export struct User {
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
- An empty `struct` is valid (`export struct Unit {}`), useful as a marker.
- Generics attach to the struct: `export struct Box<T> { value: T }`.

### 6.3 Functions & receivers

```lt
export fn empty() -> Catalog { Catalog(books: []) }

export fn add(c: Catalog, b: Book) -> Catalog {
  Catalog(books: c.books.push(b))
}

export fn size(c: Catalog) -> Int { c.books.len() }
```

`c.add(b)` ≡ `add(c, b)`; `c.size()` ≡ `size(c)`.

Rules:

- A receiver function is an ordinary function whose **first parameter** has a `struct`/`enum` type.
  No special marker, no `self`.
- The sugar `value.f(args)` only applies when a function named `f` exists in the package where the
  value's type is declared. There is no dynamic dispatch; the result is always `f(value, args)`.
- A receiver function **must** be in the same package as its receiver type
  (coherence). This is also what makes mapping to Go methods valid.
- Overloading is only valid when the **receiver type** differs: `fn len(p: Point)` and `fn len(s: Shape)`
  may coexist. Overloading by name or arity is forbidden.
- Parameters may only have nominal/primitive types; no varargs, no default values.
- A function without a struct-typed parameter is an ordinary function (`catalog.empty()` only if
  `empty` takes a receiver; otherwise call `empty()`).

### 6.4 Enum

```lt
export enum Role {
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
package money {
  export let default_currency: Str = "IDR"
  let lookup: Map<Str, Int> = map.empty()
}
```

- Immutable, eager, without parameters.
- May refer to other bindings in the same package as long as no cycle is formed.
- Exposed through `export` and accessed as `money.default_currency` or through destructuring.

### 6.6 Test

```lt
package money {
  test "formats with currency" {
    let p = Price(amount: 1250, currency: "IDR")
    expect.eq(format(p), "12.50 IDR")
  }
}
```

- `test "title" { ... }` is a package item; titles are unique per package.
- Not emitted into the library package (`lt build`); only `lt test` produces test files.
- The test body is a normal statement block; no parameters, no return type.
- Tests may use any declaration in their package, including private ones.

---

### 6.7 Contract surface (`api`)

`api` marks the declarations that generated target code promises. It is
orthogonal to `export`:

```lt
export api fn parse(s: Str) -> Option<Book>   // contract + importable from LT
api fn encode(b: Book) -> Str                 // contract, LT-private
export fn helper() -> Int                     // LT-only, not contract
fn scratch()                                  // private to the package
```

`api` composes only with `struct`, `enum`, `handle`, and `fn`. `api let`, `api test`,
and `api import` do not exist: a binding cannot be expressed in a target header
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

**Opaque handles.** `api handle Name` declares a pointer-sized opaque value
owned by the host. It has no fields and no constructor; LT never allocates or
frees it. `Option<Handle>` is the nullable form (`NULL` in C). A handle
cannot be compared, ordered, or displayed, and a type containing one loses
`Eq`/`Ord`/`Display`. The manifest lists the declaration as `kind: "handle"` and
references the type as `handle(Name)`.

**Emission.** `api` declarations keep stable target names and use the same
representation as non-`api` declarations. `export` without `api` stays visible
to LT imports and generated tests but leaves the contract namespace:
`_lt_<package>_<name>` in TypeScript/Python, `Lt_<Package><Name>` in Go.
`lt api <entry>` prints the canonical semantic manifest as deterministic JSON;
the manifest lists only `api` declarations. At `api` entry points, host-provided
`Str` values are validated and trap on U+0000 (and on invalid UTF-8 or lone
surrogates where the target string type can carry them). A C-compatible FFI
profile is a separate future adapter over this manifest, not part of the
default output.

---

## 7. Statements & Expressions

**Statements:** `let`, destructuring `let` (`let Point { x, y as py } = p`), assignment (only
for `mut`), `return`, `if`, `for`, `while`, `break`, `continue`, expressions. Two statements on the same line = compile error.

**Expressions:** literal, identifier, struct construction, function call, receiver call,
field access, qualified path, `[]` list literal, `[:]`/`["k": v]` dict literal, `match`,
`if` expression, lambda, template,
tagged template, JSX, `?`.

**Blocks:** only the body of `fn`, `if` branches, and `match` branches evaluate to their
last expression. Standalone blocks are statement-only; `let x = { … }` is illegal.

**Lambda:** `fn(x) => expr` or `fn(x) => { ... }`. A lambda cannot `mut`-capture an outer
variable (no mutable closures). `?` and `return` inside a lambda apply to the lambda; its
result type must match the propagated `Option`/`Result`.

**`match`** must be exhaustive at the top variant level. Patterns: `_`, `None`, `Variant`,
`Variant(p, ...)` where `p` may be another pattern — so `Ok(Value.Int(n))` and `Some(Some(x))` are valid.
Struct patterns are also allowed when the scrutinee is a struct: `Point { x, y }` and
`Tagged { point: Point { x, y } }`; a field written without `:` binds a field of that name.
Because there are no literal patterns, a struct pattern whose fields are all bindings/wildcards is
irrefutable, and `match` still needs one irrefutable arm. Alternatives may be combined with `|`
(`E.A(n) | E.B(n)`) as long as they all bind the same names and types. Guards are written `pat if cond => …`, evaluated after binding, and a guarded arm
**does not** count as closing exhaustiveness. Literal patterns are not supported.
Nested pattern exhaustiveness is not checked; a non-matching arm falls through to the
next arm, and if none match the runtime reports `unreachable`.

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
local `let mut`.

**Qualified paths:** at most 3 segments.

| Segment | Form | Example |
|---|---|---|
| 2 | `package.{type\|function\|binding}` | `money.Price`, `money.format(p)`, `money.default_currency` |
| 3 | `package.Type.Variant` | `models.Role.Admin` |
| 4+ | none | `money.Price.field` = compile error |

Resolution of the first segment: **local binding** → **destructuring result name** → **package
qualifier from `import`**. If a name matches in more than one category = error, not silent
resolution.

---

## 8. Operator Semantics

| Operator | Rule |
|---|---|
| `+ - *` (Int) | Wrapping i64. |
| `/` (Int) | Integer division, **truncating toward zero** (`-7 / 2 == -3`). Divisor 0 = **trap**. |
| `%` (Int) | Remainder, **sign follows the dividend** (`-7 % 2 == -1`). Divisor 0 = trap. |
| `-` unary (Int) | Wrap: `-Int.min == Int.min`. |
| `== !=` | Value. Struct/enum: structural by content. `Bytes`: byte-for-byte. |
| `< <= > >=` | `Int`; `Str` (lexicographic per code point); `Bytes` (lexicographic unsigned byte sequence). Requires `Ord`. |
| `&& \|\|` | `Bool`, short-circuit. |
| `!` | `Bool`. |

Mapping note: Python rounds down for `//` and its `%` follows the divisor — the emitter
**must** wrap these operations so the result is identical to the rules above.

---

## 9. `?` — Propagation

- `expr?` on `Option<T>` is only valid in a function returning `Option<U>`.
- `?` must not be used inside a lambda: its `return` would exit the lambda, not the
  function.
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

`Bytes` has built-in `Display` (`Bytes(1, 2)`, empty `Bytes()`), `Eq`, and unsigned byte `Ord`; `to_string` cannot be overridden for `Bytes`.

- **`Eq` and `Ord` cannot be overridden.** Both are used by `sort`, `Map`, and `Set`, and all
  targets implement them through different paths (`sort.Slice`, `__lt__`, a C comparator); allowing
  them to be overridden would break parity.
- **`Display` can be overridden** by declaring a receiver function named `to_string` in the
  package where the type is declared:
  `export fn to_string(p: Price) -> Str { … }`. The canonical call is
  `display.to_string(v)`; `v.to_string()` is receiver sugar.
- Every value that has `Display` can be converted through `to_string()`. A user `to_string`
  wins over the built-in version, **including inside `${…}` interpolation**.
- `Ordering` is a prelude enum: `Ordering.Less`, `Ordering.Equal`, and
  `Ordering.Greater` are values, and `ord.cmp` returns `Ordering`. `sort`, `Map`,
  and `Set` use it internally.

Ord is used by `sort`, `Map`, and `Set`:
- struct: lexicographic over fields in declaration order (compared recursively with `Ord`).
- enum: declaration order of variants, then payload.
- `Option`/`Result`: fixed internal order (`none < some`, `ok < err`) for stability, not
  part of the public contract.

---

## 11. Templates & Tagged Templates

```lt
let s = `Hi ${user.name}, total ${n}`

enum SqlArg {
  I(Int)
  S(Str)
}

let q = query`SELECT * FROM users WHERE id = ${SqlArg.I(id)}`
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

```lt
package app {
  // same dependency: the package name is the address
  import util { twice }

  // external dependency: `from` names a key declared in lt.toml
  import post { Post } from "blog"

  // qualifier and aliases
  import money as cash { Price as P } from "wallet"

  // group: one entry per line, no commas
  import (
    util { twice }
    post { Post } from "blog"
  )
}
```

- Only **packages** can be imported, not files and not loose symbols. The package name is
  written explicitly and verified to exist in the target dependency.
- Imports live **inside the importing package block**. A package's import table is private to
  it; file-level imports are the removed v3 form and are rejected.
- **Addressing.** `import <package>` resolves inside the same dependency.
  `import <package> from "<key>"` resolves the dependency key `<key>` (declared by the
  importing package's manifest). File paths are never part of an import.
- **Package identity** is `(dependency, package name)`. Package names must be unique within one
  dependency; two dependencies may both declare `package user`, disambiguated by `from` and/or
  an alias.
- **Destructuring** (`{ … }`) is optional and may only name declarations that are `export`ed or
  names re-exported by the target package. If omitted, the package is bound as a qualifier.
  Destructuring does **not** disable the qualifier: `import money { Price }` may still use
  `money.format(...)`. An empty list `{}` = error.
- **Aliases** (`as`) are allowed on qualifiers and on destructured names.
- **Groups** `import ( … )` are equivalent to writing entries one by one; grouping only, with no
  additional meaning at the semantic level. Dot imports and blank imports are rejected: every
  name is always referred to through a qualifier.
- **No path imports.** The v3 forms `import money "./wallet/money"` and URL specifiers are
  rejected with a migration hint. `lt migrate` rewrites a local path to the target package name,
  and a GitHub URL to a manifest key plus `from`.
- A package declared in the same file as the importer is addressed like any other package:
  `import sibling` (explicit; there is no implicit visibility inside a file).
- An import name that clashes with a local declaration, or with another import name, = compile error
  (there is no "local wins" rule).
- Using a type/function from a package that is not imported = compile error.
- An unused import = **compile error**, checked per package. An entry is considered used when at
  least one of its bindings is referenced; `export import` is always considered used.
- Import cycles = compile error, with a message showing the cycle.

### Re-export

- The form is `export import money { Price as P } from "wallet"` (or without `from` inside the
  same dependency). A non-empty item list is required; wildcards and forms without a list are
  rejected.
- A re-exported name becomes part of this package's API: consumers can write
  `import facade { P }` or `facade.P`.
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
- `test` declarations are not emitted into the library package (`lt build`); only `lt test`
  produces test files.
- Test titles are unique per package. The emitter maps titles to native function names and
  **must** detect mangling collisions.
- Assertions only through the `expect` pseudo-package: `expect.eq(a, b)`, `expect.not_equal(a, b)`,
  `expect.true(x)`, `expect.false(x)`.
- No mocking, no setup/teardown, no parallel tests. All tests must be
  deterministic and pure.
- A target passes only if the **entire** conformance suite passes on that target.

---

## 15. Errors & Traps

**Compile error** (rejected by the compiler): every violation in this document, including naming,
duplicate package names within one dependency, import cycles, unused imports, a lock
that does not satisfy the manifest, `?` in the wrong context, non-exhaustive `match`, unknown
types, paths longer than 3 segments, lowercase JSX tags.

**Trap** (the program stops at runtime, cannot be caught from LT):

- `Int` division/remainder by zero
- Collection index out of bounds (`List.get` returns `Option`, so it does not trap)
- `unwrap()` on `None`/`Err`
- Unbounded recursion (stack overflow); the maximum depth differs per host and is not guaranteed
  to be uniform

Traps are mapped to the target's native mechanism (panic/exception) but are **never** used
as normal flow.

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
- Output file names remain `snake_case`. `struct`/`enum` identity remains `PascalCase`. Function/field
  names follow the target convention: `camelCase` in TypeScript, `snake_case` in Python, and
  `PascalCase` for exported Go names with `camelCase` for private ones.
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
  `Option<fn>`, `Option<handle>`, and `Option<Str>` are nullable pointers. Host strings crossing
  `api` are validated recursively for U+0000 and target-specific UTF-8/surrogate validity. A
  future C-compatible FFI profile is a separate adapter over the semantic manifest.
- Every output tree has a self-contained runtime split into per-domain modules (only the used domains plus core are emitted, including `bytes` when `Bytes` is used): TypeScript `_lingua_rt/`, Python `lt_runtime/`, Go `lt/*.go`, C `lt_runtime.{h,c}` with per-domain headers and `lt_bytes.{h,c}`, and inline `lt::*` modules in the Rust crate.
- Type & construction mapping table: see [PLAN.md §5](../PLAN.md).
- User code must pass `tsc --strict`, `mypy --strict`, as well as `go vet` and an empty `gofmt -l`.
  Canonical formatter: `lt fmt`.
- Concrete mapping per backend: [`backends/typescript.md`](backends/typescript.md),
  [`backends/python.md`](backends/python.md),
  [`backends/go.md`](backends/go.md).

---

## 17. Stdlib v2

v1 pseudo-classes become lowercase **pseudo-packages**, consistent with the package naming
rules. All are available without `import`. The canonical call form is
`pseudo_package.function(receiver, …)`:

```lt
str.len(s)          list.map(xs, fn(x) => x + 1)     map.get(m, k)
dict.get(d, "k")    set.union(a, b)                  array.len(a)
option.unwrap(o)    result.map(r, f)                 display.to_string(v)
ord.cmp(a, b)       json.parse(text)                 bytes.len(b)
```

Receiver sugar (`s.len()`, `xs.map(f)`, `m.get(k)`, `v.to_string()`) is a pure
desugaring to the same canonical operation and remains valid.

| Surface | Contents |
|---|---|
| `display` | `to_string(value) -> Str` for every value with `Display`; a user receiver `to_string` wins, including in interpolation |
| `str` | `len`, `trim`, `trim_indent`, `lower`, `upper`, `split`, `starts_with`, `ends_with`, `contains`, `replace`, `slice`, `chars`, `parse_int` |
| `bytes` | `empty() -> Bytes`, `from_str(Str) -> Bytes`, `to_str(Bytes) -> Option<Str>`, `len(Bytes) -> Int`, `get(Bytes, Int) -> Option<Int>`, `slice(Bytes, Int, Int) -> Bytes`, `concat(Bytes, Bytes) -> Bytes`; receiver sugar `b.len()`, `b.get(i)`, `b.slice(start, end)`, `b.concat(other)`, `b.to_str()` |
| `list` | `len`, `get(Int) -> T?`, `push`, `pop`, `map`, `filter`, `fold`, `any`, `all`, `sort`, `sort_by(Key)`, `enumerate() -> List<Pair<Int, T>>`, `zip(List<U>) -> List<Pair<T, U>>`, `reverse`, `concat`, `contains`, `index_of`, `join(Str) -> Str` (only `List<Str>`) |
| `map` | `empty()`, `from(List<Entry<K, V>>)`, `len`, `get(K) -> V?`, `insert`, `remove`, `keys`, `values`, `entries() -> List<Pair<K, V>>`, `contains_key` |
| `dict` | `len`, `get(Str) -> V?`, `insert(Str, V)`, `remove(Str)`, `keys() -> List<Str>`, `values() -> List<V>`, `entries() -> List<Pair<Str, V>>`, `contains_key(Str)`; built from the literal `["k": v]` |
| `set` | `empty()`, `len`, `insert`, `remove`, `contains`, `union`, `intersect`, `difference` |
| `array` | `len`, `get(Int) -> T?` (fixed-size arrays; indexing also works) |
| `option` | `is_some`, `is_none`, `unwrap`, `unwrap_or`, `map`, `and_then` |
| `result` | `is_ok`, `is_err`, `unwrap`, `unwrap_or`, `map`, `map_err`, `and_then` |
| `ord` | `cmp(A, A) -> Ordering` |
| `json` | `parse(Str) -> Result<Value, Str>`, `stringify(Value) -> Str`, `pretty(Value, Int) -> Str` |
| `Value` | built-in enum from the `value` prelude: `Null`, `Bool(Bool)`, `Int(Int)`, `Str(Str)`, `Array(List<Value>)`, `Object(Dict<Value>)` |
| `expect` | `eq`, `not_equal`, `true`, `false` (only valid inside a `test`) |
| Built-in enums | `Ordering` (`Less`, `Equal`, `Greater`) and `Value` (see the table above) — both from the prelude |

`json.parse` accepts integer numbers that fit in i64 as `Value.Int`; numbers containing a fraction or exponent, and integers outside i64, are errors. `\u0000` is rejected because `Str` forbids U+0000. Objects become `Value.Object(Dict<Value>)` so key order is preserved; duplicate keys: last wins; trailing garbage, `\u0000`, and depth over 128 are errors. `json.stringify` writes compact JSON without spaces, follows the `Dict` key order, and writes non-ASCII as-is. `Bytes` is not JSON data: `json.stringify` accepts only `Value`, and `json.parse` never returns `Bytes`. The package name `value` is reserved for the prelude.

Pseudo-package names are reserved keywords: declaring your own
`package str { … }` = compile error. They are `str`, `list`, `map`, `dict`,
`set`, `array`, `option`, `result`, `display`, `ord`, `json`, `expect`, `bytes`
(and `value` for the prelude). `Bytes` is also a reserved built-in type name.

Stdlib changes are not breaking changes as long as old signatures are preserved.
