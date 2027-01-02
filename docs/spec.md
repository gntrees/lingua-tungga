# Lingua Tungga — Language Specification v6.0 (Exposure and Use declarations)

Status: **v6.0 current specification — breaking pre-1.0 Exposure, Use declaration, and RHS contract-modifier cut.** It builds on v5.0's low-level types (shipped in 0.17.0: fixed-width integers `U8`–`U128`, explicit text types `Ascii`/`Utf8`/`Utf16`/`Utf32`/`Bytes`, fixed-scale `Decimal<S, W>`, `JsonNumber`, bitwise/shift operators, receiver conversions, and `api(convert)`/`api(trap)` boundary modes) and the 0.18.0/0.19.0 additions (explicit `std` packages, native packages and compiler plugins, `lt verify`, and the opt-in `api abi` C ABI v1 refinement). v6 makes declarations name-first with contract modifiers after `::` (`Name [<Generics>] :: api [abi] <RHS>`, including `api(convert)`/`api(trap)`), centralizes visibility in trailing `expose` clauses (`expose { ... }` public, `expose { ... } to billing, wallet/audit` qualified), replaces `import` with **Use declarations** (`spec :: use ["key"]`), and frees `import`/`export` as ordinary identifiers with targeted old-syntax diagnostics and no dual grammar or auto-migrator. 0.20.0 adds **Project profiles**, pure-LT **Config overlay**s, and `lt.lock` v3 without changing the language semantics above (§13). See the [v6 Exposure/Use ADR](adr/0009-exposure-use-syntax-v6.md), [design/native-packages.md](design/native-packages.md), [cli.md](cli.md), [design/c-abi.md](design/c-abi.md), and [formal verification design](../engineering/archive/formal-verification-design.md).

History: v5.0 replaced legacy `Int`/`Str` and dynamic `Decimal` with fixed-width integers, explicit text types, `Bytes`, fixed-scale `Decimal<S, W>`, and `JsonNumber`. v4.0 is a breaking numeric redesign: arithmetic is checked and returns `Result<T, NumError>`, `option.unwrap`/`result.unwrap` are removed, and `match` exhaustiveness is checked through nested patterns. The pre-1.0 Jai-style syntax cut changed declaration, binding, procedure, test, dependency, naming, and keyword syntax as described below: `name :: package { ... }` headers, name-first items with `::`, immutable bindings/definitions, `:=` mutable locals, `=` assignment only, no `let`/`fn` keywords, identifier-named tests, and package-scoped **Use declarations**. `Float` and the `math` package remain removed. v3.0 removed `Float` and `math` in 0.16.0 and rejected decimal literals; v4.0 restored exact decimal literals without binary floating point, and v5.0 replaced dynamic `Decimal` with fixed-scale `Decimal<S, W>`. The import v3 amendments in §1, §6.1, §13, §15, and §16 were implemented in 0.7.0; v2.2 added the `api` contract surface (§6.7) and fixed-size arrays (§5.2a) in 0.8.0; v2.3 replaced import v3 with import v4 in 0.9.0 (package-addressed dependencies scoped to a package block, several packages per file). Import v5 (historical syntax, [`import-v5.md`](./import-v5.md)) introduced source-first specs, contextual `as`, comma multi-import, a trailing dependency key string, and explicit `std` package imports; package identity and addressing remain the import v4 model. v6 supersedes the use spelling and visibility model with **Use declarations** and centralized `expose` clauses. v2.4 adds C as a first-class target in 0.10.0, with plain-ABI api types and a thread-local arena for runtime values. v2.5 adds Rust in 0.11.0: idiomatic native Rust for both `api` and non-`api` declarations, native generics, and target-native `api` surfaces (Rust/Go emit native types; TS/Python/C use their host types with runtime fallbacks). The opt-in `api abi` refinement defines a self-contained C ABI v1 ([design/c-abi.md](./design/c-abi.md)); `api` remains the target-native surface. v2.6 adds function pointers in `api` positions (0.12.0) and opaque `api handle` values (0.13.0). Wave 2 adds transparent erased **Type alias** declarations, literal `match` patterns, comparison auto-propagation for numeric `Result` operands, the `hex`/`base64` packages, Option/Result combinators, wider `utf8` parse helpers, extra `expect` shape predicates, and host-only `Decimal`/`Bytes`/`JsonNumber` values in the pure interpreter. Wave 3 adds the `list.slice`/`take`/`drop`/`flat_map`/`unique`/`min`/`max` helpers and cross-import `[build.packages]` target conflict validation in `lt build`. The source of truth for package identity and addressing is [`import-v4.md`](./import-v4.md); current syntax is in §6, §6.8, §13, and §17. The dependency, manifest, and lock design is in [`design/dependency-v2.md`](./design/dependency-v2.md) (with [`import-v3.md`](./import-v3.md) as the historical v3 record). The rationale for `api` is in [`design/api-surface.md`](./design/api-surface.md). The rationale for the v2 changes is in [`v2-decisions.md`](../engineering/archive/v2-decisions.md). Formal grammar: [`grammar.ebnf`](./grammar.ebnf). Project status: [`../engineering/status.md`](../engineering/status.md); historical plan: [`../engineering/archive/PLAN.md`](../engineering/archive/PLAN.md).

Biggest change from v5.0: **centralized Exposure, Use declarations, and RHS contract modifiers**. Package items are `Name [<Generics>] :: api [abi] <RHS>` (with `api(convert)`/`api(trap)` on procedures). Visibility is a trailing `expose` block at the end of each **Package** or native block: `expose { ... }` is **Public exposure**, and `expose { ... } to billing, wallet/audit` is **Qualified exposure** to listed **Audience** **Package** identities. **Re-exposure** is listed in the same block and preserves the **Originating package** and nominal identity without widening the **Effective audience**. `use` replaces `import` as the dependency-binding keyword while keeping source-first specs, aliases, comma multi-import, item lists, a trailing dependency key string, and explicit `std` imports. `expose`, `use`, `api`, and `abi` are active keywords; `to` is contextual only in exposure clauses; `from` remains an ordinary identifier; `import` and `export` are freed ordinary identifiers with targeted old-syntax diagnostics and no dual grammar or auto-migrator. Numeric types, `api` boundary/ABI semantics, stdlib contents, and verification semantics are preserved.

Biggest change from v4.0: **low-level value types**. `Int` and `Str` are gone in favor of
ten fixed-width integer types and five explicit text/byte types; `Decimal` is parameterized
by compile-time scale and coefficient width (`Decimal<S, W>`); JSON numbers preserve their
exact lexeme in `JsonNumber`; fixed-width bitwise/shift and receiver conversions are
explicit; and `api` procedures choose `convert` or `trap` parameter conversion per function
(global default in `lt.toml`). There is no compatibility layer for `Int`, `Str`, or dynamic
`Decimal`. `Float` and `math` remain removed.

The 0.16.x line made the default `api` surface target-native for all five targets, added the
`Bytes` primitive and canonical type-scoped stdlib calls (`list.map`, `bytes.from_utf8`, …),
and split generated runtime helpers into per-domain modules; v5.0 makes those packages
explicit dependencies from the built-in `std` dependency (§13, §17). See
[`design/native-types.md`](./design/native-types.md).

The `api abi` refinement adds an opt-in self-contained C ABI v1: ABI-safe nominal types,
explicit tag-plus-payload layout, caller-owned `lt_ctx` for dynamic results instead of the
caller managing a TLS arena, strict negative error statuses, and one global ABI version
starting at 1. C emits `lt_abi.h`, `liblt_abi.a`/`liblt_abi.so`, and `lt_abi_layout.json`
alongside the native `lt_api.h` output; all five targets record `"abi": true` and
top-level `"abi_version": 1` in the manifest, while the other targets emit ordinary
native `api` and do not emit the C artifacts. See §6.7 and
[`design/c-abi.md`](./design/c-abi.md).

Biggest change from v0.1: **`class` is removed**. The single container is `package`; a package
contains `struct`s, `enum`s, functions, and immutable bindings. Methods become functions with an
explicit receiver.

Biggest change from v2.0: **dependencies become manifest-driven**. External dependencies are
declared in `lt.toml`; the lock is no longer written by the build.

Biggest change from v2.2: **dependencies are package-addressed and package-scoped**.
A file may declare several packages; a use declaration names a package, not a file, and
lives inside the using package block.

Biggest change from v2.1: **the target contract is explicit**. `api` marks the
declarations generated code promises, with a target-native shape; visibility alone
is no longer the contract. Fixed-size arrays `T[N]` let the contract carry
bounded data without a runtime collection.

---

## 1. Scope

Lingua Tungga is a pure logic language compiled into TypeScript, Python, Go,
C, and Rust libraries.

**What exists in v6 (current)**

- `package` (nominal namespace; one or more per file, with package-scoped **Use declarations** and trailing `expose` clauses) and `native` interface-only packages supplied by root-configured providers ([design/native-packages.md](design/native-packages.md))
- `struct` (nominal record) and `enum` (sum type)
- Package-level functions, including receiver functions (replacement for methods)
- Core types: fixed-width integers `U8`/`U16`/`U32`/`U64`/`U128` and `I8`/`I16`/`I32`/`I64`/`I128`; fixed-scale `Decimal<S, W>`; `Bool`; text types `Ascii`/`Utf8`/`Utf16`/`Utf32`; `Bytes`; fixed-size arrays `T[N]`; `Option`, `Result`, `NumError`, `Pair`; checked numeric arithmetic and bitwise/shift operators returning `Result`
- Imported stdlib types from explicit `std` packages: `List`, `Map`, `Entry`, `Dict`, `Set`, `Ordering`, `Rounding`, `Value`, `JsonNumber`
- Generics on `struct`s, `enum`s, and functions
- Package-level bindings (immutable)
- Template literals, tagged templates, JSX (struct literal)
- Package-addressed **Use declarations** (`:: use`) scoped to the package block: source-first specs with contextual `as`, comma multi-import, item lists, a trailing dependency key string, and explicit `std` imports; external dependencies through `lt.toml`
- Trailing **Exposure** clauses: **Public exposure** (`expose { ... }`) and **Qualified exposure** (`expose { ... } to billing, wallet/audit`), including no-widening **Re-exposure** of imported local bindings
- Name-first declarations with contract modifiers after `::`: `Name [<Generics>] :: api [abi] <RHS>`, including procedure boundary modes `api(convert)` and `api(trap)`
- `test` declarations inside a package
- Verification ghost syntax (`requires`/`ensures`/`assume`/`decreases`, loop and struct/enum `invariant`, `refine`, `verify.model`, and `spec` helpers) consumed by `lt verify` and erased from generated libraries (§18)

**What does not exist and never will**

Unrestricted `null`, exceptions as normal flow, inheritance, user-defined interfaces/traits,
typeclasses, higher-kinded types, shared mutable state, `Dynamic`/`any` types, pointers, IO, async,
concurrency, macros, per-target conditional code.

**What is deferred**

External schema codegen and executable/`main`.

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
- Comments: `//` to end of line, `/* ... */` is not nested. Inline comments sharing a line
  with code are rejected by the compiler; put comments on their own line.
- Statements are separated by **newline**; semicolons `;` are **rejected**. An expression may
  continue onto the next line only if it is inside `(`, `[`, `<`, `{`, after a binary operator, or
  before a postfix `.` or `?`. A binding, destructuring, or assignment value must begin on the
  same line as its `::`, `:=`, or `=` operator.
- Number literals: decimal integers (`1_000_000`), hexadecimal (`0x1f`, `0xFF`), binary (`0b1010`), and octal (`0o755`) integers, plus decimal literals (`1.5`, `1_000.50`); `_` may be used only between digits. Radix prefixes are lowercase (`0x`, `0b`, `0o`); hex digits are case-insensitive, `_` cannot follow the prefix or end the literal, and a prefix without digits or an invalid digit is an error. There is no leading-zero octal form and no exponent literal (`1e3` is rejected). `1.` is field access, not a decimal literal; `.5` is invalid. Integer literals are contextually typed: a literal takes the fixed-width integer type expected by its context and must be in range for it (an out-of-range literal is a compile error); unconstrained integer literals default to `I64`. Radix literals follow the same width, leading-minus, and range rules as decimal integers, and formatters preserve the source radix while target emitters normalize to numeric values. Decimal literals are contextually typed as `Decimal<S, W>`: unconstrained, `S` is the written fractional digit count (excess trailing zeros may be trimmed minimally) and `W` defaults to `I128`; a non-zero digit beyond `S` is a compile error and is never rounded. A leading `-` on a numeric literal is folded into that literal (`-1` defaults to `I64`, `-1.5` to `Decimal<1>`, and `-128` fits `I8`); it is not a `Result`-returning negation. Unary `-` on a non-literal operand is checked and returns `Result`.
- Boolean: `true`, `false`.
- `None` is a literal keyword, not an identifier.
- String escapes: `\n`, `\t`, `\r`, `\\`, `\"`, `` \` ``, `\$`, `\u{...}`. Any other escape =
  compile error. String literals produce `Utf8`; `\u{0}` is allowed.
- Bytes literals: `b"..."` produces core `Bytes` without a Use declaration. They accept
  printable ASCII (`0x20..=0x7E`) and the escapes `\\`, `\"`, `\n`, `\r`, `\t`, and
  `\xHH`; raw non-ASCII characters, `\u{...}`, and other escapes are rejected. Formatters
  emit printable ASCII as-is, standard escapes for control characters, and lowercase
  `\xhh` for other bytes. There is no `Ascii` literal.
- Punctuation/operator tokens include `:` (type annotation), `::` (immutable definition/binding), `:=` (mutable local declaration), `=` (assignment only), `->` (procedure/function result), `=>` (lambda body/match arm), arithmetic `+ - * / %`, bitwise/shift `& | ^ ~ << >>`, comparison `== != < <= > >=`, and logical `&& || !`. `:` / `::` / `:=` lex by longest match. Operator precedence is specified in §8 and `grammar.ebnf`.
- Indentation has no syntactic meaning.
- Statements are separated by newlines: two statements on the same line are a compile error.

**Active keywords:** `package`, `expose`, `use`, `api`, `abi`, `struct`,
`enum`, `test`, `break`, `continue`, `return`, `if`, `else`, `for`, `in`, `while`,
`match`, `true`, `false`, `None`, `_`. `abi` is active only as the `api abi`
refinement; bare `abi` is not a declaration modifier. `expose` and `use` are active
keywords in v6. `import` and `export` are freed ordinary identifiers, not active
keywords; old syntax using them is rejected with targeted diagnostics.

**Contextual keywords and freed identifiers:** `as` is contextual only in alias
positions: use package bindings (`list as arr :: use "std"`), use item aliases
(`Value as JSONValue`), and destructuring field aliases (`Point { x as horizontal, y }`).
Elsewhere `as` is an ordinary identifier; it is not in the active keyword list. `to` is
contextual only in exposure clauses (`expose { ... } to billing`); everywhere else it is
an ordinary identifier, including fields, parameters, bindings, and calls. `from` remains
an ordinary identifier; `let`, `fn`, `mut`, `class`, `pub`, `static`, and `self` are also
ordinary identifiers, and `import`/`export` join them as freed identifiers usable as
declaration, field, parameter, and expression names. There are no reserved-word errors
or parser special-casing for the old syntax. `test` and `handle` are contextual after
`::` (`name :: test { ... }`; only `api ... :: handle` declares a handle, so
`Store :: api handle` is a handle declaration while `Name :: handle` without `api` is an
ordinary binding and `handle` remains usable as an ordinary identifier). `native` is
contextual after `::` in a package header, and `convert`/`trap` are contextual only inside
`api(...)`.

**Soft keywords.** A keyword may become a *name* when the position is unambiguously a name:

- After `.`, **all** keywords are allowed: `b.from`, `b.match`, `b.class`.
- Field names, named-argument labels, parameters, and JSX attributes may be **any** keyword, because
  their position is always followed by `:` (or `=`): `Range :: struct { from: I64 }`, `Range(from: 1)`.
- Procedure names, bindings, pattern bindings, `for` variables, assignment targets, package names,
  test names, as well as use bindings/items and exposure items may use `in` in addition to
  ordinary identifiers. `in` remains soft-name capable in name positions; `from`, `import`,
  `export`, and the other freed identifiers are ordinary `Identifier`s. So
  `from :: (r: Range) -> I64 { ... }`, `import :: () -> I64 { 1 }`, and `r.from()` are valid,
  whereas a name equal to an active non-soft keyword such as `match` is not.
- Type/struct/enum/variant names do not change: they must be `PascalCase`, and the only capitalized
  keyword is `None`. Type alias names must be `PascalCase` with at least one lowercase letter (for
  example `Url`); uppercase-only names such as `URL` or `ID` are rejected as reserved for
  `UPPER_SNAKE_CASE` bindings.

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
| type aliases | `PascalCase` with at least one lowercase letter (e.g. `Url`); uppercase-only `URL`/`ID` rejected |
| functions/procedures, fields, parameters, local variables, destructuring aliases | `snake_case` |
| package-level bindings | `UPPER_SNAKE_CASE` |
| use declaration qualifier/package binding | `lowercase_snake` / `snake_case` |
| use item alias | by bound kind: type `PascalCase`, value/function `snake_case` |
| type parameters | `PascalCase` |
| package names, file names | `lowercase_snake` (`[a-z][a-z0-9_]*`); files `lowercase_snake.lt` |
| test names | `snake_case` identifier |

`Title_Snake` type names are deferred; types remain strict `PascalCase` for now. The
checker stays conservative and does not add a new rule for primitive/builtin type names.

**Casefold + underscore-insensitive uniqueness:** within one package, two names collide when
their normalized forms match after casefolding and removing underscores (`MAX_AMOUNT`,
`MaxAmount`, and `Max_Amount` cannot coexist). This covers package items, package bindings,
use declarations, and test names (tests share the package namespace with all other package items).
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
- **Use declarations** are sorted at the top of the package, preserving blank-line
  subgroups; one use declaration per line (comma multi-import stays on one line, not
  exploded). A trailing comma is accepted in a Use item list, matching Exposure item
  lists; audience `to` lists do not accept a trailing comma, and the formatter omits
  redundant trailing commas in its one-line Use output. Specs within a declaration are separated by `, ` and sorted alphabetically
  by source package name. Item order inside `{ ... }` is preserved; each item renders as
  `name as alias` with `alias` only when different. Comments attach at the start of a
  declaration line only; comments between comma specs or between items are rejected.
  `use (...)` groups do not exist.
- **Exposure clauses** are emitted at the end of each package/native block after all
  non-exposure items. Public exposure comes first, then qualified clauses sorted by
  audience (dependency/package), and items inside each clause are sorted alphabetically.
  Standard multiline/trailing-comma behavior applies. Comments before an exposure clause
  or before the closing brace are preserved; comments inside item or audience lists are
  rejected.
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
- **Inline** comments (sharing a line with code, e.g. `x: I64 // note`) are rejected by the
  compiler and `lt fmt` with a clear message; move them to their own line.
- `/* ... */` is normalized to the form `/*`, ` * ...`, ` */`. `///` is preserved.
- Comments inside expressions (e.g. between arguments) also attach to the next construct/end of
  the body; their order is preserved but their horizontal position may shift.

---

## 5. Types

### 5.0 Type aliases

A package-level declaration `Name [<Generics>] :: Type` declares a **Type alias**:
a transparent, non-nominal name for another type, including generic aliases such as
`PairOf<T> :: Pair<T, T>`. A Type alias is distinct from a Use declaration alias and a
destructuring alias. The name follows type naming (`PascalCase` with at least one lowercase
letter, e.g. `Url`; uppercase-only names such as `URL`/`ID` are rejected as reserved for
`UPPER_SNAKE_CASE` bindings) and cannot collide with another type or package item. Aliases expand to their underlying type for checking,
equality, ordering, layout, `lt api` manifests, and all five Targets; no runtime artifact
is generated. Generic aliases require explicit arity and matching arguments. Direct and
indirect alias cycles, including cycles across imported packages, are compile errors.
Aliases participate in normal **Exposure** and **Re-exposure**. `api`, `api abi`, and
`api(convert)`/`api(trap)` modifiers are rejected on a Type alias. Source tooling (LSP
hover, definition, rename, completion, and symbols) preserves the alias name; see
[ADR-0011](adr/0011-transparent-erased-type-aliases.md).

### 5.1 Core primitives

| Type | Semantics |
|---|---|
| `U8`, `U16`, `U32`, `U64`, `U128` | Fixed-width unsigned two's-complement integers. Arithmetic is **checked** and returns `Result<T, NumError>` (§5.1a, §5.1c). |
| `I8`, `I16`, `I32`, `I64`, `I128` | Fixed-width signed two's-complement integers. Arithmetic is **checked** and returns `Result<T, NumError>` (§5.1a, §5.1c). |
| `Decimal<S, W>` | Exact fixed-scale base-10 value: signed coefficient of width `W` (`I64` or `I128`) times `10^-S`, with compile-time scale `S` in `0..=28`. `Decimal<S>` is sugar for `Decimal<S, I128>` (§5.1b). |
| `Bool` | `true`/`false`. |
| `Ascii` | Immutable ASCII text: bytes `0x00..=0x7F`; U+0000 is allowed. |
| `Utf8` | Immutable **valid UTF-8** text (Unicode scalar values); U+0000 is allowed. Full text operations live on `Utf8` in the `utf8` package; string literals, templates, `Display`, JSON strings, and `Dict` keys use `Utf8`. |
| `Utf16` | Immutable sequence of 16-bit code units; unpaired surrogates are allowed. |
| `Utf32` | Immutable sequence of Unicode scalar values; lone surrogates are rejected. |
| `Bytes` | Immutable byte sequence with no encoding or NUL invariant; the literal form is `b"..."` (printable ASCII and `\\`, `\"`, `\n`, `\r`, `\t`, `\xHH` escapes). The `bytes` package `len(b)` counts bytes, equality/ordering compare unsigned bytes lexicographically, and `Display` is `Bytes(1, 2)` (`Bytes()` when empty). `Bytes` is not JSON data. |

Core types are `Bool`, `U8`–`U128`, `I8`–`I128`, `Decimal<S, W>`, `Ascii`, `Utf8`,
`Utf16`, `Utf32`, `Bytes`, fixed-size arrays `T[N]`, `Option<T>`, `Result<T, E>`,
`NumError`, and `Pair<A, B>`;
`Some`, `None`, `Ok`, and `Err` are core expression/pattern syntax. They are always
available and never imported. There is no source-level `Unit` type: a procedure or
function type with an omitted result is a **no-result** declaration, and the
checker/emitters use an empty result type internally. A user may still declare an
ordinary nominal struct named `Unit`.

Library types are **not** core: `List<T>` (package `list`),
`Map<K, V>`/`Entry<K, V>` (`map`), `Dict<V>` (`dict`), `Set<T>` (`set`), `Ordering`
(`ord`), `Rounding` (`decimal`), and `Value`/`JsonNumber` (`json`) must be imported from
`std` (or qualified such as `json.Value`) when named in annotations or path positions
(§5.2, §13, §17).

`JsonNumber`, owned by `std` package `json`, is a validated nominal JSON number type
storing the exact lexeme (for example `1.50`, `-0`, `1e2`); it is constructed with
`json.number(Utf8) -> Option<JsonNumber>` after importing `json`.

`Int`, `Str`, and dynamic `Decimal` are removed; there are no legacy aliases. There is no
`CStr`, `Text`, or `ZStr`. `Float` and the `math` package remain removed: there is no binary
floating-point primitive, no source exponent literal, and no implicit conversion between
numeric types.

### 5.1a Fixed-width integers

The fixed-width integer types are `U8`, `U16`, `U32`, `U64`, `U128` and `I8`, `I16`,
`I32`, `I64`, `I128`. They are nominal and two's complement; there is no implicit
conversion between different widths or signedness, including between variables.

- Integer literals are contextually typed. In a context expecting a fixed-width type, the
  literal takes that type and must be in range; unconstrained literals default to `I64`.
  A literal outside its target type's range is a compile error. Negative literals fold
  into the literal (so the minimum value of each signed type is writable), while unary `-`
  on a non-literal operand is a checked operation returning `Result<T, NumError>`.
- Checked operators `+ - * / %` and unary `-` return `Result<T, NumError>`. Overflow is
  `Err(Overflow)`; `/0` and `%0` are `Err(DivisionByZero)`; `MIN / -1` is
  `Err(Overflow)`; `MIN % -1` is `Ok(0)`. Division truncates toward zero and the remainder
  follows the dividend's sign. No integer operation wraps.
- Bitwise operators `& | ^ ~` operate on the same fixed-width type. Shifts `<< >>` take a
  `U64` shift count and use an effective count of `n % width`; `>>` is arithmetic for
  signed types and logical for unsigned types. The result has the left operand's type.
- Canonical stdlib sizes: lengths and indices are `U64`, byte values are `U8`, and Unicode
  code points are `U32`.
- Conversions are receiver built-ins: `x.to_<T>()` wraps/truncates to the low bits of `T`,
  and `x.try_to_<T>() -> Option<T>` returns `Some` only when the value is representable in
  `T`. There are no `to_int`/`from_int` helpers.
- `Bytes` provides endian helpers through the `bytes` package for every width, including
  128-bit: little- and big-endian encoding of fixed-width integers to bytes and decoding
  back to integers. The helpers require `bytes :: use "std"` and follow the width and
  range rules of the target type, returning `Option`/`Result` for length/range failures.

### 5.1b Fixed-scale Decimal

Only `Decimal<S, W>` exists; `Decimal<S>` is sugar for `Decimal<S, I128>`.

- `S` is a compile-time scale in `0..=28`; an out-of-range scale is a compile error.
- `W` is a signed coefficient width, only `I64` or `I128`; any other width is a compile
  error.
- The runtime value is the coefficient only; the scale is in the type, not stored at
  runtime. `Decimal<S, W>` values with the same `(S, W)` compare exactly, and `Display`
  renders the fixed scale with zero padding (`Decimal<2, I128>` displays `1.50`, `Decimal<0, I128>`
  displays `5`). Built-in `Display`, `Eq`, and `Ord` cannot be overridden.
- `Decimal` is a built-in special syntax (a constant scale plus default width), not general
  const generics or default type parameters.
- Decimal literals are contextually typed. Unconstrained, the scale defaults to the written
  fractional digit count and `W` defaults to `I128`. A non-zero digit beyond `S` is a
  compile error; excess trailing zeros may be trimmed. Fixed-width integers do **not**
  implicitly convert to `Decimal`; use `decimal.from_<fixedint>(x)` (requires importing
  `decimal` from `std`) where the `<fixedint>` name selects a fixed-width integer type.
- The host parameter representation of a `Decimal<S, W>` is its coefficient integer:
  TypeScript/Python `bigint`/`int`; Go/C use a monomorphized named coefficient type per
  `(S, W)`; Rust uses the `Decimal<S, W>` newtype around `i64`/`i128`.
- All operations combine only the same `(W, S)`. Cross-scale or cross-width operations
  require an explicit conversion.

Operations (exact-only; no silent rounding):

| Operation | Rule |
|---|---|
| `+`, `-` | Checked coefficient in `Decimal<S, W>`; overflow is `Err(Overflow)`. |
| `*` | Same `W`; result type `Decimal<S1 + S2, W>`. If `S1 + S2 > 28` it is a compile-time error; coefficient overflow is `Result` `Err(Overflow)`. |
| `/` | Exact-only at scale `S`: a non-terminating base-10 quotient is `Err(NonTerminating)`; a terminating result needing more than `S` fractional digits is `Err(ScaleOverflow)`; division by zero is `Err(DivisionByZero)`; coefficient overflow is `Err(Overflow)`. |
| `%` | Same `(W, S)`, result scale `S`, sign follows the dividend; a zero divisor is `Err(DivisionByZero)`. |
| unary `-`, `abs` | Checked coefficient; overflow at the coefficient minimum is `Err(Overflow)`. |

Explicit rounding is the only place rounding occurs. `decimal.round`, `decimal.add_round`,
`decimal.sub_round`, `decimal.mul_round`, and `decimal.div_round` require importing
`decimal` from `std` and return `Result<Decimal<S, W>, NumError>`; the target `S`/`W`
comes from context, and a call with no context determining `S`/`W` is a compile error.
Numeric `Result` arguments auto-propagate, and rounding mode is a `Rounding` value
(imported from `decimal`).

Converting between Decimal scales or widths is explicit: widening is checked for overflow,
narrowing is exact-only, and rounding must go through the explicit rounding functions.
`decimal.from_<fixedint>(x) -> Result<Decimal<S, W>, NumError>` is fallible because
`x * 10^S` may overflow the coefficient width.

`utf8.parse_decimal` (requires importing `utf8` from `std`) and conversion from
`JsonNumber` (requires importing `json`) to `Decimal<S, W>` are exact-only: optional sign,
digits, fraction, and exponent (no underscore separators); excess trailing zeros are
trimmed minimally; a non-zero digit beyond `S`, coefficient overflow, or invalid syntax
gives `None`. They never round. `S`/`W` come from context.

`NumError` is a core enum `{ DivisionByZero, Overflow, ScaleOverflow, NonTerminating }`;
`InvalidScale` is removed. `Rounding` is exposed by the `std` package `decimal` and is
`{ HalfEven, HalfUp, Trunc, Floor, Ceil }`.

### 5.1c Checked numeric arithmetic and errors

Arithmetic is checked and returns `Result<T, NumError>`; there is no wrapping anywhere.
Operators `+ - * / %` and unary `-` are core and are sugar for canonical checked
functions; explicit calls require importing the corresponding `std` package:

- `int.add`, `int.sub`, `int.mul`, `int.div`, `int.rem`, `int.neg`, `int.abs` (import `int`) →
  `Result<T, NumError>` for the fixed-width operand type `T`.
- `decimal.add`, `decimal.sub`, `decimal.mul`, `decimal.div`, `decimal.rem`,
  `decimal.neg`, `decimal.abs` (import `decimal`) → `Result<Decimal<S, W>, NumError>`
  for the fixed-scale Decimal type.

Both operands of a numeric operator must have the same fixed-width type or the same
`Decimal<S, W>` type (after contextual literal typing). There is no mixed-width arithmetic
and no fixed-integer-to-Decimal widening; convert explicitly first.

`Decimal` rules (exact-only; no silent rounding) are in §5.1b. Fixed-width rules:
overflow (including `MIN / -1`) is `Err(Overflow)`; `/0` and `%0` are
`Err(DivisionByZero)`; `MIN % -1` is `Ok(0)`; division truncates toward zero and remainder
has the sign of the dividend. No fixed-width operation wraps.

Operands of numeric operators may be `T` or `Result<T, NumError>`. Evaluation is left to
right; the first `Err` operand is returned directly; otherwise operands are unwrapped and
the operation is computed. Auto-propagation is expression-level only and applies to numeric
operators and explicit rounding functions, not to user functions or other error types.

Equality `== !=` is core sugar for `eq.eq`/`eq.ne`, and ordering `< <= > >=` is core
sugar for `ord.lt`/`ord.le`/`ord.gt`/`ord.ge`; the ordering sugar accepts fixed-width
integer operands of the same type, `Decimal<S, W>` operands of the same type, text types,
and `Bytes`, while derived `Ord` on structs/enums is consumed through `ord.cmp`, `sort`,
`Map`, and `Set`. The explicit `eq`/`ord` functions require importing those packages from
`std`; operators work without an import. Explicit `eq`/`ord` calls accept plain values
only and require `Eq`/`Ord`; `ord.cmp` remains the generic `Ord` comparison. Plain
comparison operands yield `Bool`. If any operand is `Result<T, NumError>` (of any type
accepted by the comparison), the comparison auto-propagates like numeric arithmetic:
operands evaluate left to right, the first `Err` is returned directly, and a successful
comparison yields `Result<Bool, NumError>`. Other `Result` error types are not
auto-propagated and must be handled with `?` or `match`. `&&`, `||`, `!`, and `if`
conditions remain `Bool`, so callers consume a propagated comparison with `?` or
`match`. Using a type without the required trait is a compile error.

Core error enum (always available, no import; no payload and no message function;
`Display` is deterministic structural):

```lt
NumError :: enum {
  DivisionByZero
  Overflow
  ScaleOverflow
  NonTerminating
}
```

`Rounding` is exposed by `std` package `decimal` (use `decimal` to name it or its
variants):

```lt
Rounding :: enum {
  HalfEven
  HalfUp
  Trunc
  Floor
  Ceil
}
```

`HalfUp` rounds ties away from zero; `HalfEven` rounds ties to even; `Trunc` rounds toward
zero; `Floor` toward `-infinity`; `Ceil` toward `+infinity`. Explicit rounding functions
require importing `decimal` from `std`, return `Result<Decimal<S, W>, NumError>`,
auto-propagate numeric `Result` arguments, and take the target `S`/`W` from context:

- `decimal.round(d, mode)`
- `decimal.add_round(a, b, mode)`, `decimal.sub_round(a, b, mode)`,
  `decimal.mul_round(a, b, mode)`, `decimal.div_round(a, b, mode)`

These names use distinct suffixes to avoid same-name overloading, which the language only
allows when receiver types differ.

### 5.2 Collections

The collection types below are exposed by `std` packages; naming a type in an
annotation requires importing its package (or qualifying it, e.g. `list.List<T>`).
Literals `[...]` and `[:]` are core syntax and still produce `List`/`Dict` values.

| Type | Owner | Notes |
|---|---|---|
| `List<T>` | `list` | Ordered, immutable. Operations return a new list. Literal: `[1, 2]`. |
| `Map<K, V>` | `map` | Keys must have `Eq` + `Ord`. Iteration order = sorted key order (`Ord`), **not** insertion/hash order — so output is deterministic and identical across all targets. No literal; build from `map.empty()`. Key lookup uses binary search and duplicates are discarded in one pass after sorting. |
| `Dict<V>` | `dict` | Key is always `Utf8`, iteration order = **insertion order** (`Dict` has no visible `Ord`; its `cmp` is canonical so that `Eq ⇔ cmp == 0`). Literal: `["a": 1, "b": 2]`, empty `[:]`. |
| `Set<T>` | `set` | Like `Map`, elements sorted. |

Indexing: `xs[i]`, `s[i]`, `m[k]`, and `d["k"]` are partial lookups and always
return `Option<T>`; an out-of-bounds index or a missing key becomes `None` (not a
panic). Lengths and indices are `U64`. For `Utf8`, indexing counts Unicode scalar values and
costs O(n); `Ascii`/`Utf16`/`Utf32` expose unit-level operations and explicit
conversions. `Bytes` is not indexed with `b[i]`; use `bytes.get(b, i)` (returning
`Option<U8>`). `Set` cannot be indexed. `[` only attaches to an expression on the same
line — `xs` followed by `[0]` on the next line is two statements.

Standard-library operations have a canonical type-scoped form
`utf8.len(s)`, `list.map(xs, f)`, `map.get(m, k)`, `option.unwrap_or(o, d)`,
`display.to_string(v)`, and so on; each requires importing its `std` package.
Receiver sugar (`s.len()`, `xs.map(f)`, `m.get(k)`) desugars to the same operation
and is available only when the receiver type's home package is imported (an alias
still enables it). String literals produce `Utf8`; `Dict` keys are `Utf8`.

`Dict` ignores order when compared (`["a": 1, "b": 2]` = `["b": 2, "a": 1]`), but
its `Display` follows the written order. `keys()`/`values()` also follow that order.
Inserting an existing key preserves its position and overwrites its value.

`map.from(entries)` builds a `Map<K, V>` with a single sort from `List<Entry<K, V>>`;
`Entry<K, V> { key: K, value: V }` is exposed by `std` package `map` (use
`map { Entry }` or qualify `map.Entry`), not by a prelude.

### 5.2a Fixed-size arrays

`T[N]` is core array syntax; its receiver functions belong to `std` package
`array` (`array :: use "std"`), and there is no separate `Array<T, N>` type
name. The length is part of the type. Dimensions are written outermost first: `I64[2][4]` is two rows of four.
`N` is an integer literal (decimal or lowercase `0x`/`0b`/`0o`) and must be at
least 1; the formatter preserves its written spelling.

```lt
Point :: struct {
  coords: I64[2]
}

grid: I64[2][2] :: [[1, 2], [3, 4]]
```

- A literal must have exactly `N` elements; the element type is checked in each
  position.
- `array.len(xs)` (or receiver `xs.len()` after `array :: use "std"`) is
  `U64`; `xs[i]` is a partial lookup returning `Option<T>`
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
tables :: package {
  list { List } :: use "std"

  TableInfo :: struct {
    name: Utf8
    columns: List<ColumnInfo>
  }

  UsersTable :: struct {
    embed table_info: TableInfo
    id: IntColumn
    name: Utf8Column
  }

  expose { TableInfo, UsersTable }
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
  `embed: Utf8`.



### 5.4b Procedures as values

Procedure and function types are written `(A, B) -> R`, with no `fn` keyword. The lambda
`(x: I64) => x + 1` (or `(x) => …` when the type can be inferred from context) produces a value
of function type, and that value can be stored in a local (`::` or `:=`), parameter, procedure
result, or package binding and called as `f(x)`. Named procedures use
`name [<Generics>] :: (params) -> Ret { ... }`; `-> Ret` is optional, and omitting it declares a no-result procedure.

Restrictions that keep `Eq`/`Ord` total:

- Closures **must not** be stored in struct fields, enum payloads, or inside
  `List`/`Set`/`Map`/`Dict`/`Option`/`Result`.
- In an `api` position, `(A, B) -> R` instead means a **thin C function
  pointer**: no captured environment, parameters and result are `api`-legal types (and
  ABI-safe types when refined as `api abi`), and the value crosses the contract boundary
  as a plain host function pointer. In the target-native `api` surface,
  `Option<(A, B) -> R>` is a nullable pointer: `None` is `NULL` and `Some` is the
  pointer, in both C and Rust; in `api` positions `((A, B) -> R)?` is accepted as the same
  optional construct, and `((A, B) -> R)[N]` is a fixed array of thin function pointers.
  Grouped function-type suffixes are rejected outside `api` positions. The `api abi` layout v1 uses an explicit tag plus payload
  with no NULL niche (§6.7). A non-`Option` pointer is never null. Only a top-level `api` procedure can be used as such a value.
- Functions cannot be compared (`==`, `<`) or `to_string`-ed; a struct or
  enum that contains a function pointer loses `Eq`/`Ord`/`Display`.
- A lambda captures **values** at the time the lambda is created, including mutable `:=` locals: later changes
  are invisible inside the lambda, and mutations inside the lambda do not leak out.
- Generic functions cannot be used as values; wrap them in a concrete lambda.
- `?` inside a lambda returns from the lambda, and the lambda's result type determines it.

### 5.5 Generics

- Only on `struct`s, `enum`s, and procedures.
- Generic parameters attach to the name: `Box<T> :: struct`, `map<T, U> :: (...)`; type parameters are `PascalCase`. Jai `$T` syntax is not used.
- Generic declarations list type parameter names only (`<K, V>`); there is no
  user-written bound syntax.
- Requirements are limited to the built-in traits `Eq`, `Ord`, and `Display`. The
  checker requires these structurally where an operation needs them and propagates
  the requirement to generic callers; for example, `Map<K, V>` requires its key type
  `K` to satisfy `Eq` and `Ord`.
- No higher-kinded types, no associated types, no default type parameters.

---

## 6. Declarations

A file contains only package declarations. Every value-bearing package item is name-first with
`::`, and contract modifiers go after `::`:

```lt
Name [<Generics>] :: [api [abi] | api(convert) | api(trap)] <RHS>
```

`struct`, `enum`, `handle`, bindings, procedures, tests, refinements, verification models, and
ghost `spec` helpers are the allowed package-item RHS declaration forms. Visibility is never
written inline on an item; it comes from the trailing `expose` block (§6.8). **Use declarations**
have their own source-first syntax (§13). The C ABI refinement is written
`Name :: api abi ...` only: `abi` is an active keyword and must follow bare `api`. Old prefix
spellings (`export Name :: ...`, `api Name :: ...`, `api abi Name :: ...`), bare `abi`,
`api ffi_safe`, `api(convert) abi`, `api(trap) abi`, `api abi(convert)`, and `api abi(trap)`
are compile errors with migration diagnostics, as is `api`/`abi` on bindings, tests, or use
declarations. An `api` procedure may write `api(convert)` or `api(trap)` to override the
boundary mode (§6.7). `api abi` has no convert/trap mode and applies only to non-generic
`struct`, `enum`, `handle`, and procedure declarations whose signatures satisfy the ABI-safe
rules (§6.7). Struct, enum, refinement, model, and handle declarations use bare `api` or, where
allowed, `api abi`; handles require `api`.

### 6.1 Package

```lt
// src/money.lt
money :: package {
  Price :: struct {
    amount: Decimal<2, I128>
    currency: Utf8
  }

  format :: (p: Price) -> Utf8 {
    `${p.amount} ${p.currency}`
  }

  helper :: () -> I64 { 0 }   // private: not listed in the expose block

  expose { Price, format }
}
```

Rules:

- `name :: package { ... }` **must** wrap all declarations. There are no bare declarations at file
  top level, no top-level use declarations, and no nested `package`.
- Package declarations take no `export`, no `api`, and no `:=` (compile error). Package names are
  `lowercase_snake` (`[a-z][a-z0-9_]*`).
- A file may declare **one or more** package declarations. Each block is an independent module;
  a file without a package declaration is a compile error. Package order is preserved by the
  formatter.
- **Use declarations** belong inside the package block and precede the first non-use item (§13).
  File-level use declarations are rejected.
- Package names must be unique within one dependency; two different dependencies may use the
  same name. Package identity is `(dependency, package name)`. Type identity remains nominal
  per loaded module, not determined by package name.
- The file path is not part of package identity. Output paths still mirror the declaring
  file's directory (§16).
- Package contents: `struct`s, `enum`s, `handle`s, procedures, package-level bindings, `test`s,
  use declarations, and trailing `expose` clauses. No classes, no methods inside types.
- Contract modifiers (`api`, `api abi`, `api(convert)`, `api(trap)`) follow `::`; `abi` is an
  active keyword and is accepted only as the `api abi` refinement. `api` applies only to
  `struct`, `enum`, `handle`, procedures, refinements, and verification models (not bindings,
  tests, or use declarations). Procedures may qualify `api` with `(convert)` or `(trap)`; this
  mode is not valid on types, bindings, tests, use declarations, or ABI declarations (§6.7).
  Old prefix forms and combinations such as `api(convert) abi`, `api(trap) abi`,
  `api abi(convert)`, `api abi(trap)`, or `api`/`abi` on bindings, tests, use declarations, or
  `native` packages are compile errors. Exposure is declared only by the trailing `expose`
  block (§6.8); inline `export` and per-item export in use lists are rejected.
- Visibility inside LT is determined by the trailing **Exposure** clauses (§6.8); the implicit
  default is private (visible only in that package). This rule applies to **every** call path:
  bare names, qualified paths, and receiver sugar `p.f()` — a private procedure cannot be called
  from another package through any path. **Public exposure** is visible to every importing
  **Package**; **Qualified exposure** is visible only to listed **Audience** **Package**s.
- The target contract is determined by `api`, independently of **Exposure** (§6.7). An exposed
  declaration without `api` remains visible to LT imports but is renamed out of the contract
  namespace in generated code.
- Package-level bindings use `::` (immutable), are evaluated eagerly, and must not form cycles.
  `::` may contain a runtime expression; there is no comptime evaluator.
- **Native packages.** A package may instead be written `name :: native { ... }`
  (interface-only). `struct`, `enum`, `handle`, use declarations, and trailing `expose` clauses
  keep their normal form; procedures are bodyless signatures
  (`read :: (path: Utf8) -> Result<Utf8, IoError>`, or with a contract modifier
  `read :: api (path: Utf8) -> Result<Utf8, IoError>`) and bindings are typed without an
  initializer (`MAX_PATH: I64`). Tests, procedure bodies, binding initializers, and generic
  parameters on procedures or bindings are compile errors. `api abi` is rejected in native
  packages for ABI v1. A `native { ... }` block cannot be nested. Type checking and callers are
  unchanged; per-target implementations come from root-configured `[native]` providers and the
  compiler keeps ownership of exposed names, wrappers, and `api` boundaries. The
  provider/plugin protocol and staging rules are specified in
  [`design/native-packages.md`](design/native-packages.md).

### 6.2 Struct

```lt
User :: struct {
  name: Utf8
  age: I64
  address: Address?
}
```

- Fields are immutable and read-only from outside. There are no private fields: named-argument
  construction across packages must be able to fill every field.
- Construction **requires named arguments**, all fields required, order free:
  `User(name: "Ana", age: 30, address: None)`.
- No constructor, no inheritance, no `override`, no `abstract`.
- One field may be marked `embed` (see §5.4a). That is not inheritance: the field remains an
  ordinary member and widening is only one step to that field's type.
- An empty `struct` is valid, useful as a marker: `Marker :: struct {}`.
- Generics attach to the name (`Box<T> :: struct`): `Box<T> :: struct { value: T }`.
- Struct names are `PascalCase`; fields are `snake_case`.

### 6.3 Procedures & receivers

Named procedures and procedure types have no `fn` keyword:

```lt
catalog :: package {
  list :: use "std"

  empty :: () -> Catalog { Catalog(books: []) }

  add :: (c: Catalog, b: Book) -> Catalog {
    Catalog(books: list.push(c.books, b))
  }

  size :: (c: Catalog) -> U64 { list.len(c.books) }

  expose { add, empty, size }
}
```

`c.add(b)` ≡ `add(c, b)`; `c.size()` ≡ `size(c)`. `-> Ret` is optional; omitting it declares a no-result procedure.
Anonymous procedure values use `(x) => expr` or `(x) => { ... }`; `(I64) -> Utf8` is a
function type. `=>` also remains the match-arm arrow and is disambiguated by position.

Rules:

- A receiver procedure is an ordinary procedure whose **first parameter** has a `struct`/`enum` type.
  No special marker, no `self` (which is an ordinary identifier again).
- The sugar `value.f(args)` only applies when a procedure named `f` exists in the package where the
  value's type is declared. There is no dynamic dispatch; the result is always `f(value, args)`.
  For stdlib receiver functions the receiver type's home package must be used in the
  current package (e.g. `list` for `xs.map(f)`); using an alias still enables the
  sugar, and destructuring does not restrict enabled receiver functions. Missing the home
  package is a compile error naming the missing use declaration. Core conversion receivers
  (`x.to_U8()`, `x.to_utf8()`, `x.to_bytes_le()`) need no use declaration.
- A receiver procedure **must** be in the same package as its receiver type
  (coherence). This is also what makes mapping to Go methods valid.
- Overloading is only valid when the **receiver type** differs: `len :: (p: Point) -> ...` and
  `len :: (s: Shape) -> ...` may coexist. Overloading by name or arity is forbidden.
- Parameters may only have nominal/primitive types; no varargs, no default values.
- A procedure without a struct-typed parameter is an ordinary procedure (`catalog.empty()` only if
  `empty` takes a receiver; otherwise call `empty()`).
- Procedure names are `snake_case`; generics attach to the name (with
  `list { List } :: use "std"` in the package for the `List` annotation):
  `map<T, U> :: (xs: List<T>, f: (T) -> U) -> List<U> { ... }`.

### 6.4 Enum

```lt
Role :: enum {
  Admin
  Member(I64)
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
  map { Map } :: use "std"

  DEFAULT_CURRENCY :: "IDR"
  LOOKUP: Map<Utf8, I64> :: map.empty()

  expose { DEFAULT_CURRENCY }
}
```

- Declared with `::` (not `:=` and not `=`), immutable, eager, without parameters.
- `::` may contain a runtime expression; it is an immutable definition, not a comptime constant.
- Typed package binding: `LOOKUP: Map<Utf8, I64> :: map.empty()`.
- Package-level bindings are `UPPER_SNAKE_CASE`.
- May refer to other bindings in the same package as long as no cycle is formed.
- Exposed by listing the binding in the package's `expose` block, then accessed as
  `money.DEFAULT_CURRENCY` or through destructuring.
- `:=` is rejected at package scope and on package declarations/items/use declarations.

### 6.6 Test

```lt
money :: package {
  expect :: use "std"

  formats_with_currency :: test {
    p :: Price(amount: 12.50, currency: "IDR")
    expect.eq(format(p), "12.50 IDR")
  }
}
```

- `name :: test { ... }` is a package item with a single identifier name; there is no string title.
- Test names are `snake_case`, share the package namespace and collision rules with all package
  items (casefold + underscore-insensitive), and must be unique per package.
- Tests cannot be exposed: listing a test name in an `expose` block is a compile error and tests
  stay package-private. `api` is rejected on tests.
- Not emitted into the library package (`lt build`); only `lt test` produces test files.
- Target test function names derive from the identifier. TypeScript `it(...)` display labels
  humanise underscores to spaces (`formats with currency`); identifiers and functions keep the
  source identifier.
- The test body is a normal statement block; no parameters, no return type.
- Tests may use any declaration in their package, including private ones.

---

### 6.7 Contract surface (`api`)

`api` marks the declarations that generated target code promises. It is
orthogonal to **Exposure**:

```lt
book_api :: package {
  parse :: api (s: Utf8) -> Option<Book>   // contract + exposed to LT imports
  encode :: api (b: Book) -> Utf8          // contract, LT-private
  helper :: (b: Book) -> I64               // LT-only, not contract
  scratch :: () {}                         // private to the package

  expose { helper, parse }                 // encode stays LT-private
}
```

`api` composes only with `struct`, `enum`, `handle`, procedures, refinements, and verification
models. `api` bindings, `api` tests, and `api` use declarations do not exist: a binding cannot
be expressed in a target header without an init function, and a facade package cannot mint a
new contract declaration by importing or re-exposing an item. A procedure may write
`api(convert)` or `api(trap)` to override the boundary mode; a bare `api` uses the project
default.

**Surface rule.** `api` is the public target-native surface, not a C ABI; the opt-in
`api abi` refinement below adds the self-contained C ABI v1 contract. Every
named user type in an `api` signature, field, or payload must itself be declared
`api` (explicit closure); core types (`Bool`, fixed-width integers, `Decimal<S, W>`,
text types, `Bytes`, fixed-size arrays `T[N]`, `Option`, `Result`, `NumError`, `Pair`)
are always allowed. Imported stdlib types (`List`, `Map`, `Set`, `Dict`, `Entry`,
`Ordering`, `Rounding`, `Value`, `JsonNumber`) must be used from `std` in the package when
named (or qualified), just like any other type annotation. Collections, fixed-width
integers, text types, `Decimal<S, W>`, `JsonNumber`, `Bytes`, generics, fixed arrays,
function values, and `api handle` may appear in `api` declarations. Each target emits its own native
representation: Rust uses nominal low-level types plus `Vec`/`BTreeMap`/`BTreeSet`/
`Option`/`Result`; TypeScript uses native `number`/`bigint`/`string`/`Uint8Array`
for primitives/text/`Bytes`, readonly arrays, `Map`/`Set`, Python uses native `int`/
`str`/`bytes` (`Utf16` wrapper), `list`/`dict`/`set`, and Go uses fixed-width
scalars or `lt.I128`/`lt.U128`, defined text types, slices, and native primitive-key
`map`s — each with minimal ordered-entry wrappers only for composite keys, unhashable
values, Go's insertion-ordered `Dict`, and sum types where the host lacks them. C uses
plain C aggregates plus its runtime: fixed-width `stdint` types or portable
`lt_i128`/`lt_u128`, length-prefixed `lt_ascii`/`lt_utf8`/`lt_utf16`/`lt_utf32` text
structs, `lt_bytes`, and `lt_json_number`. An `api` type graph must still be acyclic
where a target lays types out by value; recursion is rejected with a diagnostic.

**Opaque handles.** A handle is an opaque host-owned value, not a pointer and not an integer
ID. Only `Name :: api handle` (for example `Store :: api handle`) declares a handle. `handle`
is contextual, not a reserved keyword, remains usable as an ordinary identifier, and
`Name :: handle` without `api` is an ordinary binding. A handle has no fields, no constructor,
and no generics. The host creates, owns, and frees it; LT never allocates or frees it. LT can
store a handle in fields, payloads, arrays, `Option`, and `Result`, select, pass, and return
it, and hand it to host callbacks (function pointers), but cannot inspect, compare, order, or
display it. Types containing a handle lose `Eq`/`Ord`/`Display`. `Option<Handle>` is the
nullable form.

| Target | `Handle` | `Option<Handle>` |
|---|---|---|
| C | `void *` | `void *` (`NULL` = `None`) |
| Rust | `*mut core::ffi::c_void` | `Option<*mut core::ffi::c_void>` |
| TypeScript | `unknown` | `lt.Opt<unknown>` |
| Python | `object` | `_lt.Opt[object]` |
| Go | `any` | `lt.Variant` |

The nullable-pointer optimization applies only to C and Rust; TypeScript, Python, and Go
use their tagged `Option` runtime. The manifest lists the declaration as `kind: "handle"`
and references the type as `handle(Name)`. The C emitter emits no `LtEq_*`, `LtCmp_*`, or
`LtDisp_*` helpers for handles or types containing handles, matching the spec and the other
targets.

**Boundary mode (`convert` vs `trap`).** The global default is declared in `lt.toml`:

```toml
[api]
boundary = "convert"
```

Per-procedure overrides are written `api(convert)` or `api(trap)`. The mode applies only
to `api` **parameters** (host → LT); return values are valid by construction. It is not used
for implicit conversions inside LT. Only conversions within the same domain are allowed:
numeric host values to fixed integers/Decimal coefficients, and host strings to text
encodings. Cross-domain conversions such as host string → `Bytes`, `Utf8` → `JsonNumber`,
or `Utf8` → `Decimal` are not implicit boundary conversions and stay explicit language
functions.

Default `convert` lossy rules:

- Fixed-width integer: fractions truncate toward zero; overflow wraps to the low bits of
  the target width; NaN and ±Infinity trap even in convert mode.
- `Utf8`: an unpaired surrogate code unit becomes U+FFFD; NUL is preserved.
- `Ascii`: a code point above `0x7F` or a surrogate becomes `?`; NUL is preserved.
- `Utf32`: an unpaired surrogate becomes U+FFFD; NUL is preserved.
- `Decimal<S, W>`: the host passes a coefficient integer; a coefficient outside `W` wraps
  to the low `W` bits. There is no fractional host input at this boundary.
- `Utf16` and `Bytes` preserve code units/bytes including unpaired surrogates and NUL.

`trap` mode replaces every lossy rule above with a host trap. Remaining traps are host-level
only: trap-mode boundary violations, non-convertible domains/NaN/Infinity, invalid handles,
stack overflow, out-of-memory, FFI misuse, and test-runner `expect.*` assertions.

**Emission.** `api` declarations keep stable target names and use the same
representation as non-`api` declarations. An exposed declaration without `api` stays visible
to LT imports and generated tests but leaves the contract namespace:
`_lt_<package>_<name>` in TypeScript/Python, `Lt_<Package><Name>` in Go.
Package bindings follow the `UPPER_SNAKE_CASE` target mapping in §4. Freed-keyword
identifiers are escaped when a host target reserves them.
`lt api <entry>` prints the canonical semantic manifest as deterministic JSON;
the manifest lists only `api` declarations, with `"abi": true` on `api abi` items and
top-level `"abi_version": 1` when any ABI declaration is present. Generated boundary
wrappers implement each procedure's effective `convert`/`trap` mode rather than applying
a global string validation. The opt-in `api abi` refinement below is the self-contained
C ABI v1 contract over this manifest, not part of the default native output.

**Native scalar representations.** Fixed-width integers map to `number` (≤32-bit) or
`bigint` (`asIntN`/`asUintN`, 64/128-bit) in TypeScript, `int` with masks/sign helpers in
Python, native fixed-width types plus portable `lt.I128`/`lt.U128` in Go, fixed-width C
types plus portable `lt_i128`/`lt_u128` in C, and native Rust integers. Text maps to
`string` (with `Utf16` as UTF-16 code units) in TypeScript, `str` (`Utf16` wrapper) in
Python, defined `Ascii`/`Utf8`/`Utf16 []uint16`/`Utf32 []rune` in Go, length-prefixed
`lt_*` structs in C, and nominal newtypes in Rust, with `string`/`str` native only in
TypeScript/Python `api` signatures. `Decimal<S, W>` uses the host coefficient integer in
TypeScript/Python, a monomorphized named `int64`/128 coefficient type per `(S, W)` in
Go/C, and the `Decimal<S, W>` newtype in Rust; the scale is never stored at runtime.
`JsonNumber` maps to a branded `string`, Python `NewType(str)`, Go
`type JsonNumber string`, C `lt_json_number {ptr,len}`, and a Rust newtype. Core enum
`NumError` and imported enum `Rounding` (from `std` package `decimal`) also require target
mappings when they appear in `api` signatures or in `Result<T, NumError>` values across
the contract. Text `Option` types are ordinary tagged optionals; in the target-native
`api` surface of C and Rust, `Option<handle>` and nullable function pointers use
null-pointer representations, while TypeScript, Python, and Go use their tagged `Option`
runtime. The `api abi` layout v1 uses explicit tag-plus-payload values instead (§6.7).

#### `api abi` — self-contained C ABI v1

`api abi` is an opt-in refinement of `api`, not a separate declaration kind and not the
native `api` surface. Syntax is `Name [<Generics>] :: api abi ...` only (with `Name` first and
`api abi` after `::`); `abi` is an active keyword and must follow bare `api`. Old prefix
spellings (`export api abi Name :: ...`, `api abi Name :: ...`), bare `export abi`/bare `abi`,
`api ffi_safe`, `api(convert) abi`, `api(trap) abi`, `api abi(convert)`, `api abi(trap)`, and
`abi` on bindings, tests, use declarations, or `native` packages are compile errors. Listing a
declaration in `expose` keeps LT import visibility; `api abi` is contract membership plus ABI
export.

**ABI-safe types.** ABI safety is nominal and opt-in. Allowed built-ins are fixed-width
integers (`I8`..`I128`, `U8`..`U128`), `Bool`, `Decimal<S, W>`, `Ascii`/`Utf8`/`Utf16`/
`Utf32`/`Bytes`, `JsonNumber`, fixed arrays `T[N]`, thin function pointers `(A, ...) -> R`,
`NumError`, no-result procedures, and handles declared `api abi`. `Option`, `Result`,
`struct`, and `enum` composed from ABI-safe types are allowed. Rejected in ABI positions:
`List`/`Map`/`Dict`/`Set`, closures, generic declarations, recursive by-value types, and
any named user type not itself declared `api abi` (explicit nominal closure). Procedure
bodies remain unrestricted.

**Layout v1.** The C emitter owns layout. Enums, `Option`, `Result`, handles, and thin
function pointers use explicit tag-plus-payload representations in fields, array elements,
and payloads; there is no NULL/pointer niche optimization, including for `Option<handle>`
and `Option<(A, ...) -> R>`. Every ABI procedure returns `lt_status`; a procedure with a
result writes it through out-parameter(s), and top-level `Option`/`Result` use the status to
carry `Some`/`None` and `Ok`/`Err`. Nested `Option`/`Result` stay tagged structs. Sizes,
alignments, offsets, and tags are recorded in `lt_abi_layout.json`.

**Ownership.** The caller never manages a native TLS arena. ABI procedures that return or
emit dynamically allocated data take a trailing `lt_ctx *ctx` parameter; scalar and
plain-old-data procedures do not. The ABI implementation isolates the runtime allocation
state per call and restores the caller's state on return. The caller creates, resets, and
frees the context: `lt_ctx *lt_ctx_new(void)`, `void lt_ctx_reset(lt_ctx *)`,
`void lt_ctx_free(lt_ctx *)`. Returned data remains valid until reset/free.

**Strict boundary.** There is no convert/trap mode and no panic/abort across FFI. Invalid
UTF-8/ASCII/UTF-32, invalid enum/`Option`/`Result` tags, `Bool` values other than `0`/`1`,
invalid pointers/lengths, invalid handles/function pointers, and allocation failures
return stable status codes. Fixed-scale `Decimal<S, W>` has no invalid coefficient
encoding; `LT_ABI_ERR_INVALID_DECIMAL` is a frozen reserved v1 code and is not emitted. `LT_ABI_OK` (`0`) means success
(`Some`/`Ok`), `LT_ABI_NONE`/`LT_ABI_ERR` (`1`) mean absence/domain result (interpreted
by the procedure signature and layout), and negative `LT_ABI_ERR_*` values are stable
boundary error codes (defined in `lt_abi.h`). No value out-parameter is valid on negative
status.

**Targets and emission.** `api abi` parses, type-checks, and compiles on all five targets
without error; every target records `"abi": true` on each ABI declaration and top-level
`"abi_version": 1` when any ABI declaration is present. Only C emits separate
self-contained ABI artifacts alongside existing native output:
`out/c/lt_abi.h`, `out/c/liblt_abi.a`, `out/c/liblt_abi.so` (soname
`liblt_abi.so.1`), and `out/c/lt_abi_layout.json`; the native `lt_api.h`/`liblt.a` output
is unchanged. TypeScript, Python, Go, and Rust emit `api abi` as ordinary native `api`
declarations and do not emit the C ABI artifacts.

**Versioning.** One global integer ABI version starts at `1`, independent of compiler
and package semver. Headers define `LT_ABI_VERSION 1u` and declare
`uint32_t lt_abi_version(void)`; the shared soname has major `1` (`liblt_abi.so.1`).
Any breaking layout, signature, or semantic change bumps the integer. Symbol names stay
package-prefixed and unmangled (for example `shop_parse`); v1 has no per-symbol ELF
symbol versioning. C ABI v1 is export-only: importing C foreign functions into LT,
collections across the ABI, and per-symbol symbol versioning are deferred beyond v1.
See [`design/c-abi.md`](./design/c-abi.md).

### 6.8 Exposure

Each `package { ... }` and `native { ... }` block may end with one or more `expose`
clauses. All exposure clauses must follow all non-exposure items; the block is the single
source of truth for LT visibility (there is no inline `export`). **Exposure** is visibility,
not ownership.

```lt
money :: package {
  Price :: struct { amount: I64 }
  format :: (p: Price) -> Utf8 { `Rp${p.amount}` }
  secret :: () -> I64 { 1 }

  expose { Price, format }                    // public exposure
  expose { secret } to billing, wallet/audit  // qualified exposure
}
```

- **Public exposure.** `expose { Name, ... }` is visible to any **Package** that uses the
  exposing **Package**. Every **Package** is in the **Effective audience** of a public
  exposure.
- **Qualified exposure.** `expose { Name, ... } to billing, wallet/audit` is visible only to
  the listed **Audience** **Package**s. Same-dependency audiences are written as package names
  (`billing`); cross-dependency audiences are written `dependency/package`
  (`wallet/audit`). Audience references are symbolic and do not require importing or loading
  the target **Package** at declaration time. Duplicate audiences, an empty `to` list, and
  exposing to the containing **Package** itself are compile errors.
- **Exposed names.** Items are local identifiers only: no wildcard (`*`), no `as` alias, no
  empty list, and no comments inside item or audience lists (comments before a clause or
  before the closing brace are allowed). Every exposed name must be a non-test local
  declaration or an imported local binding (including a `use` alias); package qualifiers and
  tests cannot be exposed. Every exposed name may appear at most once across all exposure
  clauses of a package; duplicates are compile errors. A trailing comma is accepted in the
  item list and rejected in the `to` audience list.
- **Re-exposure.** Listing an imported local binding in an `expose` clause re-exposes the same
  item; it preserves the **Originating package** and nominal identity (no new type, no
  ownership transfer). A re-exposure may not widen the declaration's **Effective audience**:
  a qualified item cannot be publicly re-exposed, and every destination of a qualified
  re-exposure must be in the original declaration's effective audience. Public exposure has
  every **Package** as its effective audience, so public items may be re-exposed freely.
  Package qualifiers are never re-exposed; only listed bindings are.
- **Enforcement boundary.** The LT checker enforces private, public, and qualified visibility
  for every access path (bare names, qualified paths, and receiver sugar). Host emitters still
  emit exposed symbols host-visible so allowed consumer **Package**s can use them; qualified
  **Exposure** is not a host security or ABI boundary, and `api` remains the host contract.
- **Formatting.** Canonical formatting emits public exposure first, then qualified clauses
  sorted by audience, with items sorted alphabetically inside each clause; standard
  multiline/trailing-comma behavior applies and output is idempotent. Comments attach before
  a clause or before the closing brace, never inside an item or audience list.
- **Diagnostics.** Empty lists, wildcards, aliases in exposure lists, duplicate items,
  duplicate audiences, self-audiences, exposing tests or unknown/non-local names, exposure
  before non-exposure items, and mixing old inline `export` with an `expose` block are compile
  errors with targeted diagnostics.

---

## 7. Statements & Expressions

**Statements:** local binding `x :: expr` or `x: T :: expr` (immutable), mutable local
`x := expr` or `x: T := expr`, destructuring (`Point { x as horizontal, y } :: p` or
`:= p`), assignment `=` (only to mutable locals), `return`, `if`, `for`, `while`,
`break`, `continue`, expressions. Two statements on the same line = compile error.

Local forms:

| Form | Meaning |
|---|---|
| `x :: expr` | immutable binding, inferred |
| `x: Type :: expr` | immutable binding, typed |
| `x := expr` | mutable local variable, inferred |
| `x: Type := expr` | mutable local variable, typed |
| `x = expr` | assignment (only to mutable variables) |

Destructuring follows the same operators and alias direction `source as local` as
**Use declarations**: `Point { x as horizontal, y } :: p` binds local `horizontal` from field `x`;
the `:=` form makes the local bindings mutable. Shorthand `Point { x, y } :: p` is
unchanged. `::` and `:=` after the braces remain the binding mode, not alias syntax.
`match` struct patterns are unchanged and keep `field: pattern` (`Point { x: px }`,
`Tagged { point: Point { x, y } }`) because the right side is a subpattern, not merely
an alias. Statement destructuring also supports recursive nested struct fields with an
explicit nested type path: `Tagged { point: Point { x as px, y }, label } :: t` (and
`:=`); the source expression is evaluated once, `as` applies at leaf bindings, and
nested fields are irrefutable struct projections. `::` bindings cannot be assigned. `:=` is legal only for local declarations
and is rejected at package scope, on package items, on use declarations, and on package
declarations. `=` remains assignment only.

**Expressions:** literal, identifier, struct construction, procedure call, receiver call
(including conversion calls `x.to_<T>()` / `x.try_to_<T>()`), field access, qualified path,
`[]` list literal, `[:]`/`["k": v]` dict literal, `match`, `if` expression, lambda,
template, tagged template, JSX, `?`, and bitwise/shift expressions (§8).

**Blocks:** only procedure, lambda, `if`/`match` branch, loop, and test bodies are blocks.
Only procedure, `if`, and `match` bodies evaluate to their last expression. There is no
standalone block statement; `x :: { … }` is illegal.

**Lambda:** `(x) => expr` or `(x) => { ... }` (no `fn` keyword). A lambda captures values
only (no mutable closures). `?` and `return` inside a lambda apply to the lambda; its
result type must match the propagated `Option`/`Result`.

**`match`** must be exhaustive through nested patterns. Patterns: `_`, `None`, `Variant`,
`Variant(p, ...)` where `p` may be another pattern — so `Ok(Value.Int(n))` and `Some(Some(x))` are valid.
Literal patterns are allowed for `Bool`, fixed-width integers (including a leading `-`
folded into the literal), `Decimal`, `Utf8` strings, and `Bytes` literals; they are
contextually typed by the scrutinee type and enforce the same literal range and shape
rules as expressions. Only a complete `true`/`false` pair can close a Bool match by
itself; every other literal kind requires a catch-all (`_`) or irrefutable arm. Duplicate
or redundant literal arms are compile errors, and there are no range patterns. Struct
patterns are also allowed when the scrutinee is a struct: `Point { x, y }` and
`Tagged { point: Point { x, y } }`; a field written without `:` binds a field of that name.
A struct pattern whose fields are all bindings/wildcards is irrefutable, and `match` still
needs one irrefutable arm. Alternatives may be combined with `|`
(`E.A(n) | E.B(n)`) as long as they all bind the same names and types. Guards are written `pat if cond => …`, evaluated after binding, and a guarded arm
**does not** count as closing exhaustiveness.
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
qualifier from a `use` declaration**. If a name matches in more than one category = error, not silent
resolution.

---

## 8. Operator Semantics

Precedence from lowest to highest: `||`, `&&`, `== !=`, `< <= > >=`, `|`, `^`, `&`,
`<< >>`, `+ -`, `* / %`, unary `! - ~`, postfix (`.`, call, index, `?`). `|` also separates
match-arm alternatives; the parser disambiguates by position.

| Operator | Rule |
|---|---|
| `+ - * / %` (fixed-width) | Both operands have the same fixed-width type `T`; sugar for `int.add/sub/mul/div/rem`, returning `Result<T, NumError>`. Overflow (including `MIN / -1`) is `Err(Overflow)`; `/0` and `%0` are `Err(DivisionByZero)`; `MIN % -1` is `Ok(0)`. Division truncates toward zero (`-7 / 2 == Ok(-3)`) and `%` follows the sign of the dividend (`-7 % 2 == Ok(-1)`). No wrapping. |
| `-` unary (fixed-width) | On non-literal operands, sugar for `int.neg`, returning `Result<T, NumError>`; minimum value is `Err(Overflow)`. A negative integer literal is folded and takes its contextual fixed type. |
| `&`, `\|`, `^` (fixed-width) | Same fixed-width operand type `T`; result `T` (no coercion). |
| `~` (fixed-width) | Bitwise complement of a fixed-width value; result has the operand's type. |
| `<<`, `>>` (fixed-width) | Left operand fixed-width `T`; shift count is `U64`; effective count is `n % width`; result `T`. `>>` is arithmetic for signed and logical for unsigned types. |
| `+ - / %` (Decimal) | Operands have the same `Decimal<S, W>` type; sugar for `decimal.add/sub/div/rem`, returning `Result<Decimal<S, W>, NumError>`. Exact-only rules are in §5.1b; `/0` and `%0` are `Err(DivisionByZero)`, non-terminating division is `Err(NonTerminating)`, excess scale is `Err(ScaleOverflow)`, coefficient overflow is `Err(Overflow)`. |
| `*` (Decimal) | Operands have the same `Decimal<S, W>` but may differ in scale: result is `Decimal<S1 + S2, W>`. `S1 + S2 > 28` is a compile error; coefficient overflow is `Err(Overflow)`. |
| `-` unary (Decimal) and `decimal.abs` | Checked coefficient, returning `Result<Decimal<S, W>, NumError>`; coefficient minimum is `Err(Overflow)`. A negative decimal literal is folded and stays at its contextual Decimal type. |
| `Result<T, NumError>` operands | Numeric operators accept `T` or `Result<T, NumError>`. Operands are evaluated left to right; the first `Err` operand is returned directly, otherwise operands are unwrapped and computed. Auto-propagation is expression-level only. |
| `== !=` | Plain operands yield `Bool`; core sugar for generic `eq.eq`/`eq.ne` (explicit calls require importing `eq` from `std` and accept plain values only). If any operand is `Result<T, NumError>`, the result is `Result<Bool, NumError>` with left-to-right first-`Err` propagation. Requires `Eq`. Struct/enum: structural by content; fixed-width: same type and bits; `Decimal` same `(S, W)` and coefficient; text types: content; `Bytes`: byte-for-byte; `JsonNumber`: exact lexeme. |
| `< <= > >=` | Plain operands yield `Bool`; core sugar for `ord.lt`/`ord.le`/`ord.gt`/`ord.ge` (explicit calls require importing `ord` from `std` and accept plain values only). If any operand is `Result<T, NumError>`, the result is `Result<Bool, NumError>` with left-to-right first-`Err` propagation. Requires `Ord`. Fixed-width operands must have the same type and compare numerically (signed or unsigned); `Decimal` operands must have the same `(S, W)`; text types compare lexicographically by scalar/unit; `Bytes` compares as unsigned byte sequences. Mixed fixed widths and mixed Decimal scales require explicit conversion. Derived `Ord` on structs/enums is consumed via `ord.cmp`, `sort`, `Map`, and `Set`. |
| `&& \|\|` | `Bool`, short-circuit. |
| `!` | `Bool`. |

Mapping note: Python's `//` rounds down and its `%` follows the divisor, and Python/Go/C
bit shifts differ on negative or over-wide counts. The emitter **must** wrap arithmetic,
division/remainder, bitwise, and shift operations so results are identical to the rules
above. Checked fixed-width and `Decimal` failures must return `Err`, never raise a host panic.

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

Fixed-width integers, `Decimal<S, W>`, the text types (`Ascii`/`Utf8`/`Utf16`/`Utf32`), `Bytes`, and `JsonNumber` have built-in `Display`, `Eq`, and `Ord`; `to_string` cannot be overridden for them. `Decimal` compares exactly within the same `(S, W)` and displays its fixed scale with zero padding (`1.50` for `Decimal<2, I128>`, `5` for `Decimal<0, I128>`); `Bytes` displays as `Bytes(1, 2)` (empty `Bytes()`) and orders by unsigned byte value. `JsonNumber` displays its exact lexeme.

- **`Eq` and `Ord` cannot be overridden.** Both are used by `sort`, `Map`, and `Set`, and all
  targets implement them through different paths (`sort.Slice`, `__lt__`, a C comparator); allowing
  them to be overridden would break parity.
- **`Display` can be overridden** by declaring a receiver procedure named `to_string` in the
  package where the type is declared:
  `to_string :: (p: Price) -> Utf8 { … }` (list it in the package's `expose` block if another
  package needs it). The canonical call is
  `display.to_string(v)` (requires `display :: use "std"`); `v.to_string()` is
  receiver sugar and requires `display` unless the receiver's own package declares a user
  `to_string` override.
- Every value that has `Display` works inside `${…}` interpolation without any import
  (core `Display` protocol); `display.to_string(v)` is the explicit conversion function.
  A user `to_string` wins over the built-in version, **including inside `${…}`
  interpolation**.
- `Ordering` is exposed by `std` package `ord`: after using `ord`,
  `Ordering.Less`, `Ordering.Equal`, and `Ordering.Greater` are values, and `ord.cmp`
  returns `Ordering` (`ord.cmp` itself requires the `ord` use declaration). `sort`, `Map`, and
  `Set` use it internally. `NumError` is a core enum; `Rounding` is exposed by `std`
  package `decimal` (§5.1c). `NumError` has no payload or message function and displays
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
  I(I64)
  S(Utf8)
}

q :: query`SELECT * FROM users WHERE id = ${SqlArg.I(id)}`
```

- In a **plain template**, `${expr}` must have a type that has `Display`, and the result is always
  `Utf8`. A no-result expression may not be interpolated. Interpolation uses the core `Display` protocol
  and requires no import. The `Display` used is the derived version or the user's
  `to_string` version if one exists.
- Multiline is **verbatim**: newlines and indentation inside the backticks are preserved as-is.
  There is no auto-dedent; use `utf8.trim_indent(s)` (or receiver `s.trim_indent()`) after
  importing `utf8` from `std`.
- **Tagged template**: the tag must be a path pointing to a **package-level function** (e.g. `query`,
  `sql.query`), with signature `(List<Utf8>, List<T>) -> R` (the package uses `list`
  from `std` for the `List` annotations). `T` is written concretely and must not use a type
  parameter.
- Every `${expr}` in a tagged template must be **exactly** of type `T`; there is no `Display`
  conversion, no implicit `Some` wrapping, no automatic variant selection. The value
  is passed as-is, so the tag can inspect it through `match`.
- Mixed-type values are expressed with a user enum used as `T`.
- The invariant remains `parts.len() == values.len() + 1`. There is no built-in tag and no automatic
  escaping.
- To convert a value to `Utf8` in a `${…}` position where `T = Utf8`, use
  `display.to_string(v)` (requires importing `display` from `std`) or a user receiver
  `v.to_string()` override from the value's own package.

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
- Plain text between tags = one `Utf8` child. Allowed only if the `children` field is of type
  `List<Utf8>` (or `List<T>` with `T` = `Utf8`).
- `<X />` = no children.
- The opening and closing tags must match exactly.
- JSX is an **ordinary value construct**: `<Element …>` ≡ `Element(…)`. No lifecycle,
  no render, no framework.

---

## 13. Use declarations and Re-exposure

**Use declarations** bind dependency **Package**s inside the package block, before the first
non-use item. They are source-first and package-addressed:

```text
use_decl   = use_spec { "," use_spec } "::" "use" [ STRING ]
use_spec   = package_name [ "as" binding ] [ "{" use_item { "," use_item } "}" ]
use_item   = name [ "as" alias ]
```

```lt
app :: package {
  // same dependency
  util { twice } :: use

  // external dependency key after :: use
  post { Post } :: use "blog"

  // local qualifier differs from source: source as local
  money as cash { Price as P } :: use "wallet"

  // comma multi-import sharing one dependency key (built-in std)
  list, map :: use "std"
  json { Value as JSONValue, parse as parse_json }, utf8 { len as text_len } :: use "std"
}
```

- **Source first.** The package name comes first. `as` is the only alias marker and writes
  `source as local`: `money as cash { Price as P } :: use "wallet"`. Old
  `binding :: import source` and `local :: source` item alias forms are removed. `as` is
  contextual only in alias positions (use package binding, use item alias, destructuring field
  alias); it is not an active keyword.
- **`use` is the keyword.** `use` is an active keyword. `import` is no longer a keyword: it is
  an ordinary identifier, and old `:: import` syntax is rejected with a targeted migration
  diagnostic. `from` remains an ordinary identifier and is not part of use syntax.
- **One dependency per declaration.** Every spec on one line shares the trailing dependency
  string. `:: use` without a string resolves in the same dependency; `:: use "key"` selects
  that dependency key. `:: use "std"` selects the built-in stdlib dependency key. Local and
  external dependencies, or two different dependency keys, need separate declarations.
- **No wildcard.** `*` is not a valid source package and `* :: use ...` is a compile error. An
  empty item list `{}`, a leading `export` in a use item, and trailing commas in `to`
  audience lists are compile errors; a Use item list accepts one trailing comma. A use item alias is `source as alias`; old `alias :: source` item syntax
  is rejected with a diagnostic naming the v6 form.
- **Item names and aliases.** Use item names include the keyword-named `true`/`false` functions
  exported by the standard `expect` package. Use binding/alias casing follows the bound
  declaration kind: package bindings are `lowercase_snake`/`snake_case`, type aliases are
  `PascalCase`, and value/function aliases are `snake_case`. Source names are only checked for
  existence in the target package.
- Only **packages** can be addressed, not files and not loose symbols. The package name is
  written explicitly and verified to exist in the target dependency.
- Use declarations live **inside the using package block** and must precede the first non-use
  item. A package's dependency table is private to it; top-level use declarations are rejected.
  `use (...)` groups do not exist, and `:=` on a use declaration is a compile error.
- **Addressing.** A use spec without a dependency string resolves inside the same dependency.
  `... :: use "<key>"` resolves the dependency key `<key>` from the using package's manifest,
  except `"std"`, which is the built-in stdlib dependency key (no `lt.toml` entry, no lock
  entry, no network, no vendoring). File paths are never part of a use declaration.
- **Package identity** is `(dependency, package name)`. Package names must be unique within one
  dependency; two dependencies may both declare a package named `user`, disambiguated by the
  trailing dependency key and/or a different local binding via `as`.
- **Item lists.** The item list `{ … }` is optional and may only name declarations that are
  exposed by the target package (public or qualified to the consuming package) or names the
  target package explicitly re-exposes. If omitted, the package is bound as a qualifier.
  Destructuring does **not** disable the qualifier: `money { Price } :: use` may still use
  `money.format(...)`. Items are `name` or `source as alias`; exposed items are local bindings
  that can themselves be listed in this package's trailing `expose` block for **Re-exposure**
  (same nominal type, no new type). Non-exposed items are local-only bindings.
- **Collisions.** Duplicate local binding names in a declaration or across declarations are
  compile errors under the existing collision rules (there is no "local wins" rule). Use item
  bindings participate in the casefold + underscore-insensitive package collision check; a
  package qualifier is a source-only name and uses exact source-name uniqueness (so
  `user { User } :: use` remains valid).
- **No path use declarations.** The v3 path/URL forms are rejected. `lt migrate` rewrites local
  paths to package names and GitHub URLs to a manifest key, rendering v6 `use` syntax and
  trailing `expose` clauses for re-exposed legacy items.
- A package declared in the same file as the user is addressed like any other package:
  `sibling :: use` (explicit; there is no implicit visibility inside a file).
- Using a type/procedure/binding from a package that is not used = compile error, including
  stdlib types/functions and missing receiver home packages.
- **Unused use declarations.** An unused package spec = **compile error**, checked strictly per
  package spec: in `list as arr, map as obj :: use "std"`, using only `arr` reports
  `map as obj` as unused. A spec is used when its qualifier binding is referenced, any
  destructured item binding is referenced, or any listed item is re-exposed through this
  package's `expose` block. The item list is checked at declaration level:
  `json { Value, parse } :: use "std"` is used when at least one binding is referenced; there
  is no per-item unused error for non-re-exposed items. Re-exposed items are always considered
  used.
- Use cycles = compile error, with a message showing the cycle.
- **Comments.** Comments attach at the start of a use declaration line only; comments between
  comma specs or between items are rejected by the parser/formatter.
- **Formatter.** One use declaration per line (comma multi-import stays on one line, not
  exploded). Specs within one declaration are separated by `, ` and sorted alphabetically by
  source package name. Item order inside `{ ... }` is preserved; each item renders as
  `name as alias` with `alias` only when different. Use declarations remain sorted by
  dependency/source package, preserving blank-line subgroups. Output is idempotent.

### Re-exposure

In v6, **Re-exposure** is declared only by the trailing `expose` block; per-item `export` inside
use item lists is removed:

```lt
money :: package {
  Price :: struct { amount: I64 }

  expose { Price }
}

facade :: package {
  money { Price as P } :: use

  expose { P }   // Re-exposure; facade.P and money.Price are the same nominal type
}
```

- The form is `expose { P }` (public) or `expose { P } to audience` (qualified) at the end of
  the package block. The listed name must be an imported local binding (including a `use` alias
  such as `Price as P`) or a local declaration. Tests and package qualifiers cannot be listed.
- A **Re-exposure** preserves the **Originating package** and nominal identity: it does not
  create a new type or transfer ownership. `facade.P` and `money.Price` are the same nominal
  type, and the emitter refers to the originating package.
- A re-exposed name must be within the originating declaration's **Effective audience**: a
  private name is an error; a qualified item cannot be publicly re-exposed; and every
  destination of a qualified re-exposure must be in the original effective audience. A
  re-exposure may not widen the **Effective audience**. Public exposure has every **Package**
  in its effective audience.
- Only listed bindings are re-exposed. The package qualifier (`money`, or an alias such as
  `cash`) is never re-exposed.
- A name conflict with a local declaration or another re-exposure result is a compile error.
- Re-exposure does not propagate implicitly; only names listed in an `expose` clause are
  visible to consumers. Consumers write `facade { P } :: use` or `facade.P` when permitted.

### Rejected old forms and migration diagnostics

There is no dual-grammar compatibility flag and no v5→v6 auto-migrator. Old v5 spellings are
compile errors with targeted diagnostics naming the v6 form; `import` and `export` themselves
are ordinary identifiers in v6:

| Rejected old spelling | v6 replacement / diagnostic |
|---|---|
| `export f :: () -> I64 { 1 }` | `f :: () -> I64 { 1 }` plus `expose { f }`; diagnostic: "`export` was removed; expose package items in a trailing `expose { ... }` block" |
| `export api parse :: ...` / `api encode :: ...` | `parse :: api ...` / `encode :: api ...`; diagnostic: "contract modifiers go after `::`: write `Name :: api ...`" |
| `export api abi Book :: ...` / `api abi Book :: ...` | `Book :: api abi ...`; old prefix forms are rejected and `abi` requires `api` after `::` |
| `util :: import`, `post { Post } :: import "blog"` | `util :: use`, `post { Post } :: use "blog"`; diagnostic: "`import` was replaced by `use`; write `:: use`" |
| per-item `export` in a use list (`json { export Value as JSONValue } :: use "std"`) | import with `use` and list the local binding in the trailing `expose { ... }` block; diagnostic: "per-item `export` was removed; import the binding with `use` and list it in the trailing `expose { ... }` block" |
| `... :: import from "blog"` / `... :: use from "blog"` | `... :: use "blog"`; diagnostic: "`from` was removed from use declarations; write the dependency key directly after `use`, e.g. `:: use "blog"`" |
| `arr :: import list`, `{ P :: Price }`, `local :: source` item alias | `list as arr :: use`, `{ Price as P }`, `source as local`; diagnostics name the source-first v6 form |
| wildcard `* :: import ...` / `*` in a list | explicit package/item names; wildcard imports and exposure are compile errors |

Destructuring `Point { horizontal :: x } :: p` is also rejected with a diagnostic naming
`Point { x as horizontal } :: p`. `lt check`/`lt fmt` reject inline `export` mixed with an
`expose` block (`cannot mix inline `export` with an `expose` block`). `import` and `export` can
now be declared and used as ordinary identifiers (for example a procedure named `import` or a
field named `export`). The existing `lt migrate` v3 path/URL migration remains supported and
renders v6 `use` syntax (and trailing `expose` clauses for migrated re-exports) in its output;
it does not attempt to migrate old v4/v5 source spellings. The legacy v3 reader is kept only
for that migration path, not for normal compilation.

### Manifest

External dependencies are declared in `lt.toml` at the project root, together
with optional build/boundary, package, workspace, and native provider config:

```toml
[build]
out = "dist"
target = "ts"

[build.packages]
app = "go"
"utils/math" = "py"

[dependencies]
acme  = { git = "https://github.com/acme/lt-lib", version = "^1.2", root = "." }
utils = { path = "../utils" }
money = { registry = "main", version = "^1.2" }

[package]
name = "money"
version = "1.2.0"
license = "MIT"

[workspace]
members = ["packages/app", "packages/lib"]

[native."fs"]
ts = ["node", "native/fs-plugin.mjs"]
```

- Dependency keys follow `[a-z][a-z0-9_]*` and are used as the trailing string in `:: use "<key>"`; keys cannot contain `/`. The key `std` is reserved for the built-in standard library and cannot be declared as a user dependency; it has no manifest, lock, network, or vendor entry.
- `version` accepts an extended semver range (`^`, `~`, `=`, `*`, `>=`, `<=`, `>`, `<`, `!=`, combined with comma-separated AND), an exact tag, or a 40-hex commit. Branches are rejected. Pre-release versions match only when the requirement names a pre-release.
- `root` is optional (default `"."`): the subdirectory inside the checkout that becomes the dependency's package root and must contain that dependency's `lt.toml`.
- `[package]` is all-or-nothing: when present, `name`, `version` (semver), and `license` are required for publishing.
- `[workspace] members` lists relative member directories inside the workspace root; member `[dependencies]` tables merge with the root table (conflicting specs for one key are an error), and one `lt.lock` lives at the workspace root.
- `[native]` is root-only executable provider configuration for `name :: native { ... }` packages: `<package>` or `<dependency>/<package>` keys map `ts`/`py`/`go`/`c`/`rs` to argv arrays or tables with `argv` and optional `cwd`/`managed` (§13, [cli.md](cli.md), [design/native-packages.md](design/native-packages.md)).
- `[build] out` is optional and relative to the project root; it sets the default output root for `lt build`/`lt test`, and `--out` overrides it. Absolute paths and `..` are rejected. `[api] boundary` sets the default boundary mode (§6.7).
- `[build] target` is optional and names the default Target (`ts`, `py`, `go`, `c`, or `rs`) for `lt build`, `lt test`, `lt api`, and `lt verify` when no explicit `-t` is given. Explicit `-t` overrides it.
- `[build.packages]` maps a **Build entry** identity `<package>` or `<dependency>/<package>` to one Target. Keys follow package naming (`[a-z][a-z0-9_]*`); `std` is forbidden, dependency entries must name direct dependencies, and native packages cannot be build entries. Manifest loading validates target names and key shape; `lt build` resolves package existence and direct-dependency membership.
- With no entry argument, `lt build` builds every configured `[build.packages]` entry, grouped by target in first-appearance target order, and stops at the first failed target group. An explicit entry file or package identity uses its configured `[build.packages]` target when available, then `[build] target`, then `ts`; an explicit `-t` overrides all configured targets.
- Unless an explicit `-t/--target` is given, `lt build` validates the loaded non-`std` package closure against explicit `[build.packages]` targets for grouped builds and single-entry builds by path or identity: if a loaded package has a configured Target different from the active target, the build fails with an error naming the package identity (`<package>` or `<dependency>/<package>`), its configured target, and the active target. Packages without a `[build.packages]` entry inherit the active target and may be shared across closures built for different targets. An explicit `-t/--target` overrides configured targets and skips this conflict validation for that invocation. `lt check` is target-independent, and `lt test`, `lt api`, and `lt verify` use `[build] target` only; all four ignore `[build.packages]`.
- Profiles may override, extend, or remove `[build]` fields, including `target` and `packages`; Config overlays expose the same fields through `ConfigBuild`.
- The project root is the nearest ancestor of the entry that has an `lt.toml`. Without `lt.toml`, only local use declarations are allowed.

### Project profiles and config overlays

- A **Project profile** is a named configuration layer defined inline under `[profiles.<name>]`, in `lt.profiles/<name>.toml`, or in a pure-LT `lt.profiles/<name>.lt` file; each profile name has exactly one definition per manifest. `[profile] default` in the workspace root selects the default profile.
- Profiles compose with `extends` inside the same manifest (no cycles or cross-manifest extension). Maps deep-merge, scalars and arrays replace, and `remove = ["section.path"]` removes dotted paths after the layer applies; setting and removing the same path in one layer is an error. Profiles may override `[build]`, `[dependencies]`, `[native]`, `[scripts]`, and `[api]`; `[package]` and `[workspace]` are identity sections and cannot be overridden or removed. Unknown profile fields are errors.
- Selection is repeatable `--profile <name>`, then comma-separated `LT_PROFILE`, then root `[profile] default`; an explicit `--profile` replaces the lower-precedence selection, and no selection uses base config. Explicit CLI flags (`-t`, `--out`, `--no-ownership`) override merged config. Manifest-aware commands accept profile selection; `fmt` and `init` remain profile-agnostic, and `migrate` follows the selected manifest config. `lt run` reads `[scripts]` from effective config and exports the active profile list as `LT_PROFILE` to child processes.
- Workspace profile names are global across root and members. Root profiles apply workspace-wide; a same-named member profile overrides only that member manifest before the workspace merge. Only the root may set `[profile] default`.
- `lt.config.lt` and profile `.lt` files are optional **Config overlay**s: pure, `std`-only LT packages exporting `config` or `profile` of type `(ctx: ConfigContext) -> ConfigOverlay`. They have no filesystem, IO, network, or environment access. `ConfigContext` carries `command`, `profiles`, `profile`, absolute `root`, and `vars` from repeatable `--config-var key=value` inputs. An overlay cannot define profiles or change identity sections. `lt check` type-checks all config and profile `.lt` files even when unselected; the shared interpreter supports host-only `Decimal`, `Bytes`, and `JsonNumber` values, `decimal.*`, `bytes.*`, `json.*`, `utf8.parse_decimal`, and `hex`/`base64`. Config overlays are validated before evaluation: non-`std` imports and unavailable packages (for example `std.fs`, `std.net`, and `std.env`), `native` packages, and invalid overlay signatures are rejected with clear file/line diagnostics, so any accepted overlay is evaluable and deterministic for identical context. Member overlays apply before the workspace merge and the root config overlay applies last workspace-wide.
- `lt add` and `lt remove` edit the base manifest without a profile, edit an inline or TOML profile with exactly one `--profile`, reject generated `.lt` profile edits, and require `--base` when multiple profiles are selected. `lt update --all` refreshes every profile graph and `lt vendor --all-profiles` vendors every graph. `lt publish` validates every profile and relevant command context, requires registry-only dependencies in every profile, and archives `lt.toml`, `lt.config.lt`, and `lt.profiles/**`.

### Dependency resolution

- `std` is built in and never resolved, locked, fetched, or vendored; only used `std` packages are loaded from the compiler-shipped catalog.
- Resolution is **transitive**: each dependency's manifest is also read.
- The resolver backtracks with extended semver ranges, prefers locked versions when they still satisfy all requirements and are not movable, otherwise tries the highest version, and reports conflict traces naming every involved parent, source, and range. Pre-release matching is opt-in through the requirement. One version per source per build is enforced; multi-version per source is deferred to Phase 5.
- Sources are `git` (`https`/`ssh`), local `path`, and optional `registry` (a named registry from user config). `git` candidates are semver tags, exact tags, or 40-hex commits; branches are rejected. Path dependencies are not pinned to a commit; always live, while their transitive dependencies enter the lock.
- Transport: git `https`/`ssh` (plain `http://` only for loopback) and local paths. Registry indexes allow `file://` for local/test use and plain `http://` only on loopback or with `LT_ALLOW_INSECURE_REGISTRY=1`. URL dependencies do not exist. Registry archives are immutable per version, SHA-256 verified, and safely extracted.

### Lockfile

- `lt.lock` is `version = 3`: one `[[graph]]` per effective profile stack (`profiles = []` for base) with `[[graph.root]]` root dependency key-to-node mappings and shared `[[package]]` nodes. Nodes have stable IDs (`git+<canonical-source>#<commit>`, `registry+<canonical-index>#<package>@<version>`, `path+<relative-path>`), canonical source/version/checksum metadata, per-file SHA-256 hashes (including `native/**` assets for git/registry nodes), stable edges, and optional attestation/yanked fields. The built-in `std` dependency has no lock entry. One version per source applies within each graph.
- `lt.lock` must be committed. Lock v1 or v2 or an incomplete lock is rejected with `lt update --all` as the regeneration command; there is no migration path.
- **Build, check, test, and vendor never write the lock.** Only `lt add`, `lt remove`, and `lt update` write `lt.lock`; `lt update <key>` re-resolves that key and its closure in the selected profile graph, and `lt update --all` re-resolves every profile graph. `lt add` writes the manifest and lock; `lt remove` prunes unreachable lock entries from every graph.
- Source order during build: `vendor/` → cache → fetch the locked commit. `--offline` forbids network entirely. The default cache is `$XDG_CACHE_HOME/lt` or `~/.cache/lt`; `LT_CACHE_DIR` overrides it. `lt vendor` copies locked git and registry sources into `vendor/`; path dependencies are not vendored.
- `lt migrate [--write]` migrates local path specifiers, v3 dependency paths whose first segment is a manifest key, GitHub raw URLs with a tag or commit, and multi-package files, rendering v6 `use` syntax and trailing `expose` clauses for migrated re-exports. Dry-run is the default. Old v4/v5 source spellings are diagnosed, not migrated.
- Native provider metadata and `native/**` archive/locking rules are specified in [design/dependency-v2.md](design/dependency-v2.md) and [design/native-packages.md](design/native-packages.md); operational details are in [package-manager.md](package-manager.md).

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
- Assertions only through the `expect` package from `std`: `expect.eq(a, b)`,
  `expect.not_equal(a, b)`, `expect.true(x)`, `expect.false(x)`,
  `expect.contains(haystack, needle)`, `expect.some(option)`, `expect.none(option)`,
  `expect.ok(result)`, and `expect.err(result)`. The package must use `expect :: use "std"`, and
  `expect.*` is valid only inside a `test` block. When exactly one operand of
  `expect.eq`/`expect.not_equal` has type `Result<T, NumError>`, it is unwrapped; an
  `Err` fails the test. If both operands are `Result<T, NumError>`, they are compared as
  values. `expect.contains` supports `Utf8` substrings, `List<T>`/`Set<T>` membership with
  `Eq`, and `Map`/`Dict` key presence, returning no result and failing with a deterministic
  message naming the missing value. `expect.some`/`none`/`ok`/`err` assert the matching
  `Option`/`Result` shape and fail with a deterministic message including the observed value.
- No mocking, no setup/teardown, no parallel tests. All tests must be
  deterministic and pure.
- A target passes only if the **entire** conformance suite passes on that target.

---

## 15. Errors & Traps

**Compile error** (rejected by the compiler): every violation in this document, including naming,
duplicate package names within one dependency, use cycles, unused use declarations, a lock
that does not satisfy the manifest, `?` in the wrong context, non-exhaustive `match` at any
pattern depth, unknown types, paths longer than 3 segments, lowercase JSX tags, fixed-width
integer literals outside the target type's range, a `Decimal` scale outside `0..=28`, a
`Decimal` coefficient width other than `I64`/`I128`, `Decimal` multiplication whose summed
scale exceeds 28, a `Decimal` literal with a non-zero digit beyond its target scale, a
`Decimal` rounding call with no contextual target `(S, W)`, an invalid boundary mode, and
invalid **Exposure** syntax/rules (empty lists, wildcards, aliases in exposure lists,
duplicate exposed items, duplicate/self audiences, tests or unknown names exposed, exposure
clauses before non-exposure items, or widening a **Re-exposure**). Old v5 syntax (prefix
`export`, prefix `api`/`abi`, `:: import`, per-item `export`, `from "key"`) is rejected with
targeted migration diagnostics; there is no dual grammar or auto-migrator.

LT-level operations have no traps. Arithmetic failures are `Result<T, NumError>` values,
absence and partial lookups are `Option`, and a missing `match` arm is a compile error.
There is no `option.unwrap`/`result.unwrap`, no arithmetic trap, and no runtime
unmatched-match trap.

**Trap** (host failure outside language semantics; the program stops and cannot be caught
from LT):

- `api(trap)` boundary violations, and non-convertible boundary inputs even under
  `api(convert)` (cross-domain values, NaN/Infinity for fixed widths, invalid handles)
- Unbounded recursion (stack overflow); the maximum depth differs per host and is not
  guaranteed to be uniform
- Out-of-memory
- FFI misuse
- Test-runner `expect.*` assertion failures (reported by the test harness)

Default `api(convert)` conversion is lossy according to §6.7 and is not a trap. The
`api abi` C ABI boundary is always strict: invalid inputs and failures (including
allocation failure) return negative status codes instead of trapping, and no panic or
abort crosses FFI (§6.7). Collection
index out of bounds does **not** trap: `xs[i]`, `m[k]`, `d["k"]`, and `s[i]` return `None`.
Traps are mapped to the target's native mechanism (panic/exception) but are **never** used as
normal flow.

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
- **Naming.** `api` declarations keep a stable target name. An exposed declaration without
  `api` is renamed to `_lt_<package>_<name>` in TypeScript/Python and `Lt_<Package><Name>` in
  Go; C uses `Lt_<package>_<name>` for exposed non-api declarations and private declarations.
  Private declarations use the target's private convention (`_name` in Python/TypeScript,
  lowercase in Go). In the TypeScript `lt test` tree private declarations are exported so
  generated tests can call them; `lt build` keeps them module-local.
- **Contract shape.** `api` and non-`api` declarations use the same target-native
  representation. Rust uses nominal low-level types (`u8`..`i128`, `Ascii`/`Utf8`/`Utf16`/
  `Utf32`/`Bytes` newtypes, `Decimal<S,W>`, `JsonNumber`) plus `Vec`/`BTreeMap`/`BTreeSet`/
  `Option`/`Result` and native structs/enums/arrays inside package modules; there is no
  default C header or staticlib contract. Go uses native fixed-width types plus portable
  `lt.I128`/`lt.U128`, defined `Ascii`/`Utf8`/`Utf16`/`Utf32` text types, native slices
  (`[]T`), primitive-key `map[K]V`/`map[T]struct{}` plus `lt.Map`/`lt.Set` ordered-entry
  fallbacks for composite or non-comparable keys/elements, the generated `lt.Dict`
  insertion-order wrapper, `lt.JsonNumber`, and `lt.Variant` for sums (no
  `*Impl`/`LtTo*`/`LtFrom*` boundary). TypeScript uses `number`/`bigint` with mask/sign and
  `asIntN`/`asUintN` helpers, `string` native for `Ascii`/`Utf8`/`Utf16`/`Utf32`,
  `Uint8Array` for `Bytes`, branded string `JsonNumber`, native readonly arrays (`List`),
  native `Map` for `Dict` (keys `Utf8`) and primitive-key `Map`, native `Set` for
  primitive-element `Set`, and `lt.LMap`/`lt.LSet` ordered-entry fallbacks for
  composite/object keys or elements. Python uses `int` with masks/sign helpers, `str` native
  for `Ascii`/`Utf8`/`Utf32`, an `Utf16` wrapper, `bytes` for `Bytes`, `NewType(str)` for
  `JsonNumber`, and native `list`/`dict`/`set` with ordered-entry fallbacks for
  composite/unhashable keys or elements. Both distinguish `List`/array and `Map`/`Dict`
  display kinds through type-aware helpers/metadata, and copy collections at value boundaries.
  C uses plain structs, length-prefixed `lt_ascii`/`lt_utf8`/`lt_utf16`/`lt_utf32`/`lt_bytes`/
  `lt_json_number` structs, fixed-width C integers plus portable `lt_i128`/`lt_u128`, named
  monomorphized `Decimal<S,W>` coefficient structs, array wrappers, tag-plus-payload enums,
  and runtime containers; in the target-native `api` surface of C, `Option<(..) -> ..>`
  and `Option<handle>` are nullable pointers, while text options are tagged structs and
  TS/Python/Go use their tagged `Option` runtime; the `api abi` v1 layout uses explicit
  tag-plus-payload values instead (§6.7). `Decimal<S, W>` stores only its coefficient
  (`bigint`/`int` on TypeScript/Python, monomorphized named `int64`/128 type on Go/C,
  newtype on Rust), with `S/W` compile-time. `JsonNumber` preserves the exact lexeme on all
  targets. Boundary `convert`/`trap` modes determine parameter coercion/validation per
  procedure (§6.7), not a global string validation rule. `api abi` declarations compile on
  all targets; only C additionally emits the self-contained `out/c/lt_abi.h`,
  `out/c/liblt_abi.a`, `out/c/liblt_abi.so`, and `out/c/lt_abi_layout.json` ABI artifacts,
  while the other targets emit ordinary native `api` output and mark the manifest with
  `abi` markers and `abi_version`. ABI v1 procedures return `lt_status`, use out-parameters
  for results, and take trailing `lt_ctx *ctx` for dynamic outputs instead of the native
  runtime arena (§6.7).
- Every output tree has a self-contained runtime split into per-domain modules (only the used domains plus core are emitted, including `utf8`, `bytes`, fixed-width/128-bit helpers when used, `decimal` when `Decimal<S,W>` is used, and `json_number` when `JsonNumber` is used): TypeScript `_lingua_rt/`, Python `lt_runtime/`, Go `lt/*.go`, C `lt_runtime.{h,c}` with per-domain headers and `lt_bytes.{h,c}` / `lt_decimal.{h,c}` / `lt_json_number.{h,c}`, and inline `lt::*` modules in the Rust crate.
- Type & construction mapping table: see [design/low-level-types.md](design/low-level-types.md) and the per-backend pages.
- User code must pass `tsc --strict`, `mypy --strict`, as well as `go vet` and an empty `gofmt -l`.
  Canonical formatter: `lt fmt`.
- Concrete mapping per backend: [`backends/typescript.md`](backends/typescript.md),
  [`backends/python.md`](backends/python.md),
  [`backends/go.md`](backends/go.md).

---

## 17. Stdlib

The standard library ships as the built-in dependency key `std`. Every stdlib package
must be used explicitly from `std` with a **Use declaration**; there are no ambient
pseudo-packages and no hidden `value` prelude:

```lt
app :: package {
  list, map :: use "std"
  json { Value as JSONValue, parse as parse_json }, utf8 { len as text_len } :: use "std"

  expose { JSONValue }
}
```

`std` needs no `lt.toml` entry, no lock entry, no network access, and no vendoring; it
is the only reserved dependency key. A user package may be named `list`, `map`, `json`,
`std`, or `value`; `(root, list)` and `(std, list)` are distinct. Calls use the
qualified form `package.function(receiver, …)` after using the package:

```lt
// in a package that uses the corresponding std packages
utf8.len(s)             list.map(xs, (x) => x + 1)     map.get(m, k)
dict.get(d, "k")        set.union(a, b)                array.len(a)
option.unwrap_or(o, d)  result.map(r, f)                display.to_string(v)
decimal.round(d, Rounding.HalfEven)                     int.div(a, b)
ord.cmp(a, b)           eq.eq(a, b)                     json.parse(text)
bytes.len(b)
```

**Core vs library types.** Core types are always available without a use declaration: `Bool`,
`U8`–`U128`, `I8`–`I128`, `Decimal<S, W>`, `Ascii`, `Utf8`, `Utf16`, `Utf32`, `Bytes`,
`Option<T>`, `Result<T, E>`, `NumError`, and `Pair<A, B>`; `Some`, `None`, `Ok`, and
`Err` are core expression/pattern syntax. Core operators, `?`, `match`, indexing,
numeric/text/bytes conversion receivers, and `${...}` interpolation require no use declaration.
Library types are owned by `std` packages and must be brought in with a `use` declaration or
qualified when named: `List`→`list`, `Map`/`Entry`→`map`, `Dict`→`dict`, `Set`→`set`,
`Ordering`→`ord`, `Rounding`→`decimal`, and `Value`/`JsonNumber`→`json`. Fixed-size arrays use
core `T[N]` syntax; `array` owns only their receiver functions. Literals
`[...]` and `[:]` still produce `List`/`Dict` values even before their type names are
in scope.

**Receiver sugar.** Receiver sugar (`s.len()`, `xs.map(f)`, `m.get(k)`, `v.to_string()`)
is a pure desugaring to the corresponding qualified call and is available only when the
receiver type's home package is present in the current package's use declarations. Using an
alias still enables it (`list as arr :: use "std"`), and destructuring does not restrict
which receiver functions are enabled. Missing the home package is a compile error naming
the missing use declaration, e.g. `add list :: use "std" to this package`. For
`Bytes.encode()`/`Utf8.decode()`, receiver sugar resolves to `hex` or `base64` only when
exactly one of those std packages is used in the current package (package aliases and item
lists count); using both is an ambiguity compile error, and using neither reports the
missing-use/no-method diagnostic. Explicit qualified calls remain available. User receiver
procedures keep the same-package rule. Core conversion receivers (`x.to_U8()`,
`x.to_utf8()`, `x.to_bytes_le()`) need no use declaration.

**Display, interpolation, and `expect`.** Plain `${expr}` interpolation uses the core
`Display` protocol and needs no use declaration; a user receiver `to_string` override still
wins, including inside interpolation. `display.to_string(v)` requires using `display` from
`std`; `x.to_string()` requires `display` unless the receiver's own package declares a
user `to_string`. `expect.*` assertions are valid only inside a `test` block and require
using `expect` from `std`.

**Unused use declarations, wildcard, and formatter.** Unused checking is strict per package
spec: in `list as arr, map as obj :: use "std"`, using only `arr` reports `map as obj` as
unused. A spec is used when its qualifier binding is referenced, any destructured item
binding is referenced, or any listed item is re-exposed through the package's `expose`
block. Item lists are checked at declaration level (`json { Value, parse }` is used when one
binding is referenced), and re-exposed items are always used. There is no wildcard use
declaration. The formatter keeps one use declaration per line (comma multi-import stays on
one line), sorts specs alphabetically by source package, preserves item order, renders items
as `name as alias`, and rejects comments inside comma/item lists.

| Surface | Contents |
|---|---|
| `display` | `to_string(value) -> Utf8` for every value with `Display`; user receiver `to_string` wins, including in interpolation; requires `display` except for a user override |
| `int` | `add`/`sub`/`mul`/`div`/`rem`/`neg`/`abs` for fixed-width operand types `T`, returning `Result<T, NumError>`; checked with no wrapping, unsigned `abs` returns `Ok(x)`, signed minimum returns `Err(Overflow)`. Conversion receivers `x.to_<T>()` (low-bit wrap/truncate) and `x.try_to_<T>() -> Option<T>` (range-checked) are core |
| `decimal` | Exports `Rounding`. `add`, `sub`, `mul`, `div`, `rem`, `neg`, `abs` → `Result<Decimal<S, W>, NumError>`; `round(d, mode)`, `add_round`/`sub_round`/`mul_round`/`div_round(a, b, mode)` → `Result<Decimal<S, W>, NumError>` with target `S/W` from context; `from_<fixedint>(x) -> Result<Decimal<S, W>, NumError>`; `from_json_number(n) -> Option<Decimal<S, W>>` |
| `utf8` | Home for `Utf8`. `len`, `byte_len`, `utf16_len`, `get`, `trim`, `trim_indent`, `lower`, `upper`, `split`, `starts_with`, `ends_with`, `contains`, `find`, `lines`, `repeat`, `replace`, `slice`, `chars`, `parse_int`, `parse_decimal`, `parse`, `parse_bool` |
| `ascii` | Home for `Ascii`. `len`, `get`, `slice`, `chars` |
| `utf16` | Home for `Utf16`. `len`, `get`, `slice`, `chars` |
| `utf32` | Home for `Utf32`. `len`, `get`, `slice`, `chars` |
| `bytes` | Home for `Bytes`. `empty() -> Bytes`, `from_utf8(Utf8) -> Bytes`, `from_ascii`, `from_utf16_le`/`_be`, `from_utf32_le`/`_be`, `to_utf8(Bytes) -> Option<Utf8>`, `to_ascii`/`to_utf16_*`/`to_utf32_*`, `len(Bytes) -> U64`, `get(Bytes, U64) -> Option<U8>`, `slice(Bytes, U64, U64) -> Bytes`, `concat(Bytes, Bytes) -> Bytes`, endian `get_*`/`put_*` helpers for `u`/`i` × `8/16/32/64/128` |
| `hex` | `encode(Bytes) -> Utf8` (lowercase hex) and `decode(Utf8) -> Option<Bytes>` (strict: lowercase/uppercase digits, even length, no whitespace and no `0x` prefix) |
| `base64` | `encode(Bytes) -> Utf8` (standard RFC 4648 alphabet with canonical `=` padding) and `decode(Utf8) -> Option<Bytes>` (strict padding, alphabet, and trailing-bit validation) |
| `list` | Exports `List<T>`, home for `List<T>`. `len -> U64`, `get(U64) -> T?`, `push`, `pop`, `map`, `filter`, `fold`, `any`, `all`, `sort`, `sort_by(Key)`, `enumerate() -> List<Pair<U64, T>>`, `zip(List<U>) -> List<Pair<T, U>>`, `reverse`, `concat`, `contains`, `index_of -> Option<U64>`, `join(Utf8) -> Utf8` (only `List<Utf8>`), `slice(U64, U64) -> List<T>` (clamped indices, empty when `start > end`), `take(U64) -> List<T>` and `drop(U64) -> List<T>` (clamped count), `flat_map((T) -> List<U>) -> List<U>` (source and produced-list order), `unique() -> List<T>` (requires `Eq`, first occurrence order), `min() -> Option<T>` and `max() -> Option<T>` (require `Ord`, `None` when empty, first occurrence on ties) |
| `map` | Exports `Map<K, V>`, `Entry<K, V>`, home for `Map<K, V>`. `empty()`, `from(List<Entry<K, V>>)`, `len`, `get(K) -> V?`, `insert`, `remove`, `keys`, `values`, `entries() -> List<Pair<K, V>>`, `contains_key` |
| `dict` | Exports `Dict<V>`, home for `Dict<V>`. `empty()`, `len`, `get(Utf8) -> V?`, `insert(Utf8, V)`, `remove(Utf8)`, `keys() -> List<Utf8>`, `values() -> List<V>`, `entries() -> List<Pair<Utf8, V>>`, `contains_key(Utf8)`; also built from the literal `["k": v]` |
| `set` | Exports `Set<T>`, home for `Set<T>`. `empty()`, `len`, `insert`, `remove`, `contains`, `union`, `intersect`, `difference`, `is_subset`, `is_superset`, `symmetric_difference` |
| `array` | Home for fixed-size arrays `T[N]`. `len -> U64`, `get(U64) -> T?` (fixed-size arrays; indexing also works) |
| `option` | Home for `Option<T>`. `is_some`, `is_none`, `unwrap_or`, `map`, `and_then`, `ok_or`, `filter`, `or_else` |
| `result` | Home for `Result<T, E>`. `is_ok`, `is_err`, `unwrap_or`, `map`, `map_err`, `and_then`, `or_else`, `unwrap_or_else` |
| `eq` | `eq(A, A) -> Bool`, `ne(A, A) -> Bool` (generic, requires `Eq`) |
| `ord` | Exports `Ordering`. `cmp(A, A) -> Ordering` (generic, requires `Ord`); `lt`/`le`/`gt`/`ge(A, A) -> Bool` for same-type fixed-width integers, same-type `Decimal<S,W>`, text types, and `Bytes` |
| `json` | Exports `Value`, `JsonNumber`. `parse(Utf8) -> Result<Value, Utf8>`, `stringify(Value) -> Utf8`, `pretty(Value, U64) -> Utf8`, `number(Utf8) -> Option<JsonNumber>` |
| `expect` | `eq`, `not_equal`, `true`, `false`, `contains`, `some`, `none`, `ok`, `err` (only valid inside a `test`, requires importing `expect`) |

`hex`/`base64` are not receiver-type home packages; `Bytes.encode()`/`Utf8.decode()` receiver sugar resolves only when exactly one of the two packages is used in the current package (aliases and item lists count), is an ambiguity compile error when both are used, and reports a missing-use/no-method compile error when neither is used. Explicit `hex.*`/`base64.*` calls remain available.

`Value` is exposed by `json`: `Null`, `Bool(Bool)`, `Int(I64)`, `Number(JsonNumber)`,
`Str(Utf8)`, `Array(List<Value>)`, `Object(Dict<Value>)`. Core enum `NumError` is always
available; `Ordering` (from `ord`), `Rounding` (from `decimal`), and `Value`/`JsonNumber`
(from `json`) require their package use declarations. The `value` prelude is removed.

### Numbers

Fixed-width arithmetic operators `+ - * / %` and unary `-` are core and return
`Result<T, NumError>`: overflow (including `MIN / -1`) is `Err(Overflow)`; `/0` and `%0` are
`Err(DivisionByZero)`; `MIN % -1` is `Ok(0)`. Division truncates toward zero and `%`
follows the sign of the dividend. No operation wraps. Bitwise `& | ^ ~` are core and use the
same fixed-width type; `<< >>` take `U64` counts and use `n % width`, with arithmetic right
shift for signed and logical right shift for unsigned. Explicit `int.add/sub/mul/div/rem/neg/abs`
require importing `int` from `std`. Conversions use core receivers `x.to_<T>()` and
`x.try_to_<T>()`; there are no `to_int`/`from_int` helpers.

`Decimal<S, W>` arithmetic operators are core sugar for `decimal.add/sub/mul/div/rem/neg/abs`
(explicit functions require importing `decimal`) and return
`Result<Decimal<S, W>, NumError>`, never rounding silently: `add`/`sub` use checked
coefficients; `mul` produces `Decimal<S1 + S2, W>` (a sum above 28 is a compile error) with
coefficient overflow as `Err(Overflow)`; `div` is exact-only at scale `S`
(`Err(DivisionByZero)`, `Err(NonTerminating)`, `Err(ScaleOverflow)`, `Err(Overflow)`);
`rem` stays at scale `S` and uses integer remainder with the dividend's sign; `neg`/`abs`
report `Err(Overflow)` at the coefficient minimum. Operations only combine the same
`(W, S)`. There is no implicit fixed-width integer → `Decimal` conversion; use
`decimal.from_<fixedint>(x)` and `decimal.from_json_number(n)` (requires importing
`decimal`).

`decimal.round(d, mode)` and `decimal.add_round`/`sub_round`/`mul_round`/`div_round(a, b,
mode)` require importing `decimal`, perform explicit rounding, and return
`Result<Decimal<S, W>, NumError>`; the target `S`/`W` comes from context, and a call
without contextual `S`/`W` is a compile error. The result has exactly the target scale
(zero-padded). Numeric `Result` arguments auto-propagate; these distinct names avoid
same-name overloading, since the language only allows overloading by receiver type. Import
`Rounding` from `decimal` to name it; `Rounding.HalfUp` rounds ties away from zero,
`HalfEven` rounds ties to even, `Trunc` rounds toward zero, `Floor` toward `-infinity`, and
`Ceil` toward `+infinity`. `InvalidScale` is removed because scale is a compile-time type
parameter. Conversion between Decimal scales/widths is explicit: widening is checked for
overflow, narrowing is exact-only, and rounding goes through the explicit rounding functions.

`utf8.parse_decimal(s) -> Option<Decimal<S, W>>` (requires importing `utf8`) accepts an
optional sign, digits, a fraction, and an optional exponent, with no underscore separators
and no surrounding whitespace. It rejects invalid syntax, coefficient overflow, and values
unrepresentable at the contextually expected `(S, W)`, and never rounds: excess trailing
zeros are trimmed minimally, while any non-zero digit beyond `S` gives `None`. `JsonNumber`
(from `json`) to `Decimal<S, W>` follows the same exact-only rules. `utf8.parse_int(s) ->
Option<I64>` trims only ASCII whitespace (space, tab, LF, CR), accepts an optional leading
`+`/`-`, ASCII digits only, no underscores, and leading zeros/`-0`; malformed or out-of-range
input returns `None`. `utf8.trim` also trims only that ASCII whitespace set. `utf8.lower` and
`utf8.upper` perform ASCII-only case mapping; non-ASCII scalar values are unchanged (a
portable Unicode case-mapping design is deferred). `utf8.trim_indent` uses Unicode
White_Space: split on LF, drop one leading empty line and trailing whitespace-only lines,
remove the minimum leading White_Space scalar count across remaining non-blank lines from
each remaining line, and preserve trailing spaces on content lines (see ADR-0010).

Comparisons `== != < <= > >=` are core sugar for `eq.eq`/`eq.ne` and `ord.lt`/`ord.le`/
`ord.gt`/`ord.ge`. Plain operands return `Bool`; if any operand is `Result<T, NumError>`,
operands evaluate left to right and the first `Err` is returned directly, otherwise they
are unwrapped and compared to yield `Result<Bool, NumError>`. `&&`, `||`, `!`, and `if`
conditions remain `Bool`. Explicit calls remain plain-only and require importing `eq`/`ord`.
The ordering sugar accepts same-type fixed-width integers, same-type `Decimal<S,W>`, text
types, and `Bytes`; fixed widths and Decimal scales do not mix implicitly. Derived `Ord`
on structs/enums is consumed through `ord.cmp`, `sort`, `Map`, and `Set`.

### Text

`Utf8` is immutable valid UTF-8 text (Unicode scalar values); U+0000 is allowed and string
literals containing `\u{0}` are accepted. `Ascii` is bytes `0x00..=0x7F`; `Utf16` is
16-bit code units and preserves unpaired surrogates; `Utf32` is Unicode scalar values and
rejects lone surrogates; `Bytes` is arbitrary bytes. Full text operations live on `Utf8`
in the `utf8` package (import `utf8` from `std`); the other text types use `ascii`,
`utf16`, and `utf32` packages for unit-level operations plus explicit core conversions.
Encoding conversions return `Option`/`Result` and never substitute or round invalid input.

`utf8.len` returns a `U64` scalar-value count; `utf8.byte_len` returns the UTF-8 byte count
and `utf8.utf16_len` returns the UTF-16 code-unit count (astral scalar = 2), both counting
U+0000; `slice` and list/index lengths and indices use `U64`; byte values use `U8`; code
points use `U32`. `utf8.chars` returns `List<Utf8>`; `utf8.find(s, needle) ->
Option<U64>` returns the first scalar-value index (`Some(0)` for an empty needle);
`utf8.lines(s) -> List<Utf8>` splits on LF, strips one trailing CR per line, drops a final
empty element when the input ends with LF, and maps empty input to `[]`; `utf8.repeat(s,
n) -> Utf8` repeats `s` `n` times (`n = 0` gives empty); a result whose UTF-8
byte length would exceed `2^53-1` is rejected before allocation with the
deterministic out-of-memory-class failure `utf8.repeat length overflow`.
`bytes.from_utf8`/`bytes.to_utf8` (requiring `bytes :: use "std"`) replace the old
`from_str`/`to_str`; `to_utf8` returns `Some` only for valid UTF-8 and preserves NUL. C
`const char *` interop is limited to boundary helpers (`utf8_to_cstr`, `utf8_from_cstr`),
not a language type.

### JSON

All JSON types and functions require importing `json` from `std` (as a qualifier,
`json :: use "std"`, or with an item list, e.g. `json { Value, JsonNumber } :: use "std"`).
`json.parse(text: Utf8) -> Result<Value, Utf8>` classifies number tokens by lexeme:

- An integer token fitting `I64` becomes `Value.Int(I64)`.
- Every other valid number token becomes `Value.Number(JsonNumber)`; numeric range is never
  a parse error because `JsonNumber` stores the exact lexeme.
- `\u0000` is accepted and preserved in `Utf8` strings.
- Malformed JSON, invalid strings, trailing garbage, and depth over 128 fail.

`json.number(Utf8) -> Option<JsonNumber>` validates the full JSON number grammar including
exponents. `json.stringify(Value) -> Utf8` writes `JsonNumber` lexemes verbatim, escapes
`\u0000`, preserves object key order, and writes compact JSON; `json.pretty(value, indent)`
keeps the same value and number rules with indentation. `Bytes` is not JSON data and
`json.stringify` accepts only `Value`; `Value.Str` uses `Utf8`.

### Option, Result, and reserved names

`Option`/`Result`, `T?`, `Some`, `None`, `Ok`, and `Err` are core and need no import. The
helper functions (`option.unwrap_or`, `result.map`, …) require importing `option`/`result`
from `std`; receiver sugar is gated the same way. There is no `option.unwrap` or
`result.unwrap`. Handle absence and errors with `match`, `?`, or `unwrap_or`.

Reserved names:

- No package name is reserved: user packages named `list`, `map`, `json`, `value`, `std`,
  etc. are allowed; `(root, list)` and `(std, list)` are distinct. The dependency key `std`
  is reserved and cannot be declared in `lt.toml`.
- Core type names are reserved built-ins: `Bool`, `U8`, `U16`, `U32`, `U64`, `U128`,
  `I8`, `I16`, `I32`, `I64`, `I128`, `Decimal`, `Ascii`, `Utf8`, `Utf16`, `Utf32`,
  `Bytes`, `Option`, `Result`, `NumError`, `Pair`.
- Imported stdlib type names (`List`, `Map`, `Dict`, `Set`, `Entry`, `Ordering`,
  `Rounding`, `Value`, `JsonNumber`) are not reserved; they are ordinary exported names
  of their packages. Fixed-size arrays are core `T[N]` syntax.
- Active syntax keywords are `package`, `expose`, `use`, `api`, `abi`, `struct`, `enum`,
  `test`, `break`, `continue`, `return`, `if`, `else`, `for`, `in`, `while`, `match`,
  plus `true`, `false`, `None`, `_`. `to` is contextual only in exposure clauses; `as` is
  contextual only in alias positions; `from`, `import`, and `export` are ordinary identifiers.

Within a spec version, stdlib additions are not breaking changes as long as old signatures
are preserved; v5.0 was a breaking low-level-types redesign that removes `Int`, `Str`,
dynamic `Decimal`, and `NumError.InvalidScale`; v6.0 is a breaking Exposure/Use/RHS
contract-modifier cut.


## 18. Verification (ghost syntax)

`lt verify` consumes real `.lt` files through the compiler front-end and
supports Tier 1 contracts, Tier 2 explicit-state models, Tier 3 linear/SMT
obligations, and Tier 4 refinements; usage and flags are in [cli.md](cli.md).
The source forms are ghost-only and erased from generated libraries:

- Procedure clauses: newline-separated `requires`, `ensures`, `assume`, and
  `decreases` clauses after the return type (`out` names the return value).
- `spec` helpers: `name :: spec (params) -> Ret { ... }` ghost procedures.
- Loop clauses: `invariant P` and optional `decreases M` before a loop body.
- Struct/enum invariants: trailing `invariant P` after the closing `}`.
- Refinements: `Name [<Generics>] :: api refine BaseType where predicate`
  (with runtime `check_<name>` constructors and `Option` narrowing); `api` is optional and
  exposure is listed in the trailing `expose` block when needed.
- Models: `name :: api verify.model { state: T, action: A, init: ..., actions: ...,
  step: ..., check: ... }`; `api` is optional and exposure is listed in the trailing
  `expose` block when needed.

Obligation semantics, statuses, receipts, and the verifier subset are defined
in [`../engineering/archive/formal-verification-design.md`](../engineering/archive/formal-verification-design.md).
The verification helper support catalog is shared by the verifier IR interpreter
and the five native tier-1 harness generators: Wave 1 helpers (`utf8.byte_len`,
`utf8.utf16_len`, `utf8.find`, `utf8.lines`, `utf8.repeat`, `dict.empty`,
`set.is_subset`/`is_superset`/`symmetric_difference`, `int.abs`, `expect.contains`)
portable Wave 2 helpers (`option`/`result` combinators, `utf8.parse_bool`,
contextual `utf8.parse`, and `expect.some`/`none`/`ok`/`err`), and the Wave 3
`list` helpers (`slice`, `take`, `drop`, `flat_map`, `unique`, `min`, `max`)
execute with semantics matching the runtimes. Host-only values (`Decimal`,
`Bytes`, `JsonNumber`, and `utf8.parse_decimal`, plus `hex`/`base64` helpers
that require `Bytes`) run in the
shared verifier IR interpreter, while target-generated harnesses report explicit
`unknown: unsupported-construct` instead of diverging. Unsupported forms always carry
an explicit `unknown` reason. Docs for the exact harness fragment are in
[`../crates/lt-verify/README.md`](../crates/lt-verify/README.md).
