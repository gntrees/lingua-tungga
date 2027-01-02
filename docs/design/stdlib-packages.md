# Importable stdlib packages and import v5 syntax

> **Historical syntax note (v6).** This decision ledger records the v5
> **Use declaration**-predecessor import spelling and per-item `export`;
> v6 replaced it with `spec :: use ["key"]` and trailing `expose` blocks
> (see [`../spec.md`](../spec.md) §6.8/§13 and
> [`../adr/0009-exposure-use-syntax-v6.md`](../adr/0009-exposure-use-syntax-v6.md)).
> The stdlib package ownerships, explicit `std` dependency key, receiver-sugar
> gating, and unused-check semantics below remain current. Historical v5
> spellings in this document are not accepted by the v6 compiler.

> **Status: implemented and merged to `main` (PR #243, squash commit `27fe7d5`); first released in 0.18.0.**
> Implementation notes: the compiler keeps an internal core-prelude module for
> `Pair`/`NumError` and imported library types (`Ordering`, `Rounding`, `Entry`,
> `Value`), while the old user-visible `value` package is dissolved. When a user
> package is named `value`, the internal prelude is emitted under a non-colliding
> `lt_core` module name so generated targets never collide. Fixed-size array
> types use core `T[N]` syntax; `std` package `array` owns their receiver
> functions (`len`/`get`) and has no exported `Array<T, N>` type spelling.
> `decimal.from_json_number` is part of the public decimal surface.
> This document supersedes the earlier brainstorming mapping. Import *semantics*
> (package identity, dependency loading, re-exports) remain the v4 model from
> [`import-v4.md`](../import-v4.md); this document changes the import *spelling* and
> makes the standard library explicit importable packages.
>
> Path: `docs/design/stdlib-packages.md`. Prior-art research:
> [`engineering/stdlib-import-research.md`](../../engineering/stdlib-import-research.md).

## 1. Summary

LT moves from ambient stdlib pseudo-packages (`list.map`, `utf8.len`, `json.parse`, …)
and the hidden `value` prelude to explicit package imports from a built-in `std`
dependency:

```lt
app :: package {
  display, list { List }, utf8 :: import "std"
  json { export Value as JSONValue, parse as parse_json } :: import "std"

  export labels :: (xs: List<U64>) -> List<Utf8> {
    list.map(xs, (x) => utf8.len(display.to_string(x)) == 0)
  }
}
```

Import syntax changes are breaking for all code:

- source package is always first;
- aliases use `as` with direction `source as local`;
- multiple package specs are comma-separated on one `:: import` line;
- `from` is removed; an optional trailing string names the dependency key;
- `export` is written per imported item inside `{ ... }`;
- statement destructuring also uses `as` (`Point { x as horizontal, y } :: p`);
- old v4 import spellings (`arr :: import list`, `{ P :: Price }`, `from "key"`) and
  old destructuring alias (`{ h :: x }`) are rejected. There is no compatibility mode
  and no v4→v5 migrator.

There is **no wildcard import** (`* :: import "std"` is rejected). A source package must
be a real package name; explicit multi-import is the convenience path.

## 2. Import v5 syntax

```text
import_decl  = import_spec { "," import_spec } "::" "import" [ STRING ]
import_spec  = package_name [ "as" binding ] [ "{" import_item { "," import_item } "}" ]
import_item  = [ "export" ] name [ "as" alias ]
```

Examples:

```lt
util :: import
post { Post } :: import "blog"
money as cash { Price as P } :: import "wallet"
list as arr, dict as obj :: import "std"
json { Value as JSONValue, parse } :: import "std"
json { export Value as JSONValue, parse as parse_json }, utf8 { len as text_len } :: import "std"
```

Rules:

1. **Source first.** The package name comes first. `as` is the only alias marker:
   `source as local`. The old `binding :: import source` and `local :: source` item
   alias forms are removed.
2. **One dependency per declaration.** Every spec on one line shares the trailing
   dependency string. `:: import` without a string resolves in the same dependency;
   `:: import "key"` selects that dependency key. Local and external imports, or two
   different dependency keys, need separate declarations.
3. **`from` is gone.** It is no longer an active keyword and becomes an ordinary
   identifier. Its previous role is the trailing string after `:: import`.
4. **`as` is contextual.** It is a keyword only in alias positions (import package
   binding and import item alias, plus destructuring field alias). Elsewhere it remains
   an ordinary identifier; `as` is not added to the active keyword list.
5. **No wildcard.** `*` is not a valid source package and `* :: import ...` is a
   compile error. There are no wildcard collision or unused-import exceptions.
6. **Counts and spans.** Every spec/item has its own span for diagnostics. `:: import`
   declarations still live inside a package block before the first non-import item;
   imports may not appear at file scope.
7. **Duplicate/collision errors.** Duplicate local binding names in a declaration or
   across declarations are compile errors under the existing collision rules; the old
   "no local wins" rule applies. Package qualifiers are source-only names with exact
   source-name uniqueness.
8. **Private/unknown names.** The target package and every destructured item must
   exist and be exported/public. Importing a private item is an error.

### 2.1 Per-item `export`

`export` applies to one item, not to the whole declaration or package qualifier:

```lt
json { export Value as JSONValue, parse as parse_json }, utf8 { len as text_len } :: import "std"
```

- `export Value as JSONValue` creates local binding `JSONValue` **and** exports
  `JSONValue` as part of this package's API (same nominal type, no new type).
- `parse as parse_json` and `len as text_len` are local-only bindings; they are not
  exported.
- The package qualifier (`json`, `utf8`, or a package alias such as `json as j`) is
  never re-exported. Only listed items can be re-exported.
- A re-exported item must be public in the source package.
- The old prefix form `export pkg { Item } :: import "dep"` is removed and rejected.
- `export` without an item name, an empty item list, and `export *` are compile errors.
- Item alias casing still follows the bound declaration kind (types `PascalCase`,
  values/functions/packages `snake_case`).

## 3. Destructuring and `match` patterns

Statement destructuring uses the same `source as local` direction as imports:

```lt
Point { x as horizontal, y } :: p     // immutable locals
Point { x as horizontal, y } := p     // mutable locals
Point { x, y } :: p                   // shorthand unchanged
```

- `x as horizontal` binds field `x` to local `horizontal`.
- `::` and `:=` after the braces remain the binding mode; they are not alias syntax.
- `match` struct patterns are unchanged: `Point { x: px }` and nested
  `Tagged { point: Point { x, y } }` keep `field: pattern` because the right side is a
  subpattern, not merely an alias.
- `::` remains the immutable definition/binding operator everywhere else:
  `name :: package/struct/enum/fn/test`, `x :: expr`, `Point { ... } :: p`.

## 4. Core language (always available, never imported)

### 4.1 Core types

`Bool`, `U8`, `U16`, `U32`, `U64`, `U128`, `I8`, `I16`, `I32`, `I64`, `I128`,
`Decimal<S, W>`, `Ascii`, `Utf8`, `Utf16`, `Utf32`, `Bytes`, `T[N]` fixed arrays, `Option<T>`,
`Result<T, E>`, `NumError`, `Pair<A, B>`.

- `Option`/`Result` variants `Some`, `None`, `Ok`, `Err` are core expression/pattern
  syntax.
- `NumError` is core because checked arithmetic operators return
  `Result<T, NumError>`.
- `Pair<A, B>` stays core because multiple stdlib packages expose it in signatures and
  literals/annotations need a shared generic product type.
- Core type names are reserved built-ins and cannot be redeclared by user packages.

### 4.2 Core syntax and protocols

- Literals: integers, decimal, text, bytes, `List` literal `[...]`, `Dict` literal
  `[:]`/`["k": v]`, struct construction.
- Operators: checked `+ - * / %`, unary `-`, bitwise `& | ^ ~`, shifts `<< >>`,
  comparisons `== != < <= > >=`, logical `&& ||`. These work without importing
  `int`/`eq`/`ord`; their explicit function forms require the relevant package.
- `?` propagation, `match`, patterns, indexing `xs[i]`.
- Numeric conversion receivers `x.to_<T>()` and `x.try_to_<T>()`.
- Text/bytes conversion receivers `x.to_utf8()`, `x.to_ascii()`,
  `x.to_utf16[_le|_be]()`, `x.to_utf32[_le|_be]()`, `x.to_bytes[_le|_be]()`.
- Template interpolation `${...}` uses the core `Display` protocol and requires no
  import. User-defined receiver `to_string` overrides still work.
- `display.to_string(v)` requires the `display` package import; `x.to_string()` requires
  `display` unless the receiver's own package declares a user `to_string` override.
- `expect.*` assertions are valid only inside `test` and require importing `expect`.
- Literals `[...]` and `[:]` still produce the internal `List`/`Dict` types even when
  their type names are accessed through imports; annotations that name `List<T>`,
  `Map<K, V>`, etc. need the corresponding `std` package import/destructuring (or
  qualifier such as `list.List<T>`).

## 5. `std` package map and type ownership

`std` is a built-in dependency key: no `lt.toml` entry, no lock entry, no network, no
vendoring; it is the only reserved dependency key. The hidden `value` prelude package
is removed. A user package may be named `list`, `map`, `std`, `value`, `json`, etc.;
`(root, list)` and `(std, list)` are distinct.

### 5.1 Package map

`Home` is the built-in receiver type whose receiver functions live in that package.
`Types` are exported by the package and must be imported (or qualified) unless core.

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
| `hex` | — | — | `encode`, `decode` |
| `base64` | — | — | `encode`, `decode` |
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

### 5.2 Type ownership after dissolving `value`

| Current item | New home |
|---|---|
| `Ordering` | `std` package `ord` |
| `Pair<A, B>` | core |
| `Entry<K, V>` | `std` package `map` |
| `Value` | `std` package `json` |
| `JsonNumber` | `std` package `json` |
| `NumError` | core |
| `Rounding` | `std` package `decimal` |

`List`, `Map`, `Dict`, `Set`, `Entry`, `Ordering`, `Rounding`, `Value`,
`JsonNumber` are no longer reserved global type names; fixed-size arrays use core
`T[N]` syntax and the `array` package owns only their receiver functions. Core type names in §4.1 remain
built-in and reserved; package names such as `list`, `map`, `int`, `bool`, `decimal`,
`utf8`, `json` remain free (only the dependency key `std` is reserved), and `json`
owns `Value`/`JsonNumber`.

### 5.3 Receiver sugar

Receiver sugar resolves to a receiver function in the receiver type's home package and
is available only when that package is imported in the current package:

- `xs.map(f)` requires `std` package `list`; `m.get(k)` requires `map`; `s.len()` requires
  `utf8`; `b.get(i)` requires `bytes`; etc.
- Importing with an alias still enables receiver sugar (`arr :: import list` or
  `list as arr` enables `xs.map(f)`); destructuring does not restrict which receiver
  functions are enabled once the package is imported.
- Missing home package produces a diagnostic naming the missing import, e.g.
  `add list :: import "std" to this package`.
- User receiver procedures on user types keep the existing same-package rule.
- Core conversion receivers (`x.to_U8()`, `x.to_utf8()`, `x.to_bytes_le()`) stay
  available without imports.

## 6. Reserved names

Reserved after this change:

- Active syntax keywords (`package`, `import`, `export`, `api`, `struct`, `enum`,
  `test`, `break`, `continue`, `return`, `if`, `else`, `for`, `in`, `while`, `match`) and
  literals/identifiers `true`, `false`, `None`, `_`;
- contextual keywords only in their positions (`as` in alias positions; existing
  contextual `test`/`handle` behavior unchanged);
- core type names listed in §4.1.

No package name is reserved. No imported stdlib type name is reserved. The dependency
key `std` is reserved and cannot be declared as a user dependency. `from` is freed.

## 7. Unused imports, re-exports, and formatter

### 7.1 Unused imports

- Unused checking is per **package spec**: in
  `list as arr, map as obj :: import "std"`, each of `list as arr` and `map as obj` must
  be referenced independently. Only `arr` used → `map as obj` is an unused-import error
  pointing at that spec.
- A package spec is used when its qualifier binding is referenced, any of its
  destructured item bindings is referenced, or any item marked `export` is present.
- Item list is declaration-level as today: `json { Value, parse }` is considered used
  when at least one of its bindings is referenced; no per-item unused error for
  non-exported items.
- Items marked `export` are always considered used (same as export imports today).
- Cycles, duplicate bindings, private items, and unknown packages remain compile errors
  checked per package.

### 7.2 Canonical formatter

- One import declaration per line (multi-import stays one line; not exploded).
- Specs within one declaration are separated by `, ` and sorted alphabetically by
  source package name.
- Item order inside `{ ... }` is preserved; each item is rendered `export name as alias`
  with `export` first and alias only when different.
- Import declarations remain sorted by dependency/source package as today; blank-line
  subgroups are preserved.
- Comments are attached at the start of a declaration line only; comments between comma
  specs or between items are rejected by the parser/formatter rather than silently
  dropped.
- Output is idempotent (`lt fmt` twice is byte-identical).

## 8. Old syntax removal and migration

- The compiler accepts only the v5 spelling. Old forms are compile errors with a
  diagnostic and an example of the new form:
  - `arr :: import list` → `list as arr :: import`;
  - `... :: import from "wallet"` → `... :: import "wallet"`;
  - `P :: Price` in an import item → `Price as P`;
  - prefix `export money { P } :: import ...` → `money { export P } :: import ...`;
  - destructuring `Point { horizontal :: x } :: p` → `Point { x as horizontal } :: p`.
- There is no dual-grammar compatibility flag and no v4→v5 migrator.
- Existing `lt migrate` v3 path/URL migration remains supported and renders the new
  v5 import syntax in its output; it does not attempt to migrate old v4 import
  spellings.
- Existing `lt migrate`/legacy v3 reader is kept only for that migration path, not for
  normal compilation.

## 9. Implementation plan

### 9.1 Sequencing and branch policy

- This plan lives on its own branch/worktree (`feat/stdlib-imports-plan`) based on
  `main`; it is not mixed into the formal-verification worktree/branch.
- Implementation starts **after** the active formal-verification thread
  [`Fitur formal verification agen`](t3-thread://v2/7ddc28ce-6266-4e65-816b-a3bed570510d/32cc9926-7461-4b0c-adea-e91d504a7811)
  finishes its current work and its PRs are merged to `main` (minimum: the active
  Wave 8 / A2 branch merged and no pending `lt-syntax`/`lt-hir`/`lt-ir` work). Both
  efforts touch `lt-syntax`/`lt-hir` and concurrently editing them would cause
  rebase/conflict risk.
- After that, create one implementation branch/PR (or stacked commits on one feature
  branch) with the slices below, no compatibility mode on `main`, and full CI green
  before merge.

### 9.2 Slices

| Slice | Scope | Primary areas | Exit gate |
|---|---|---|---|
| S1 — Import v5 & destructuring syntax | AST/parser/formatter for source-first specs, multi-import, `as`, trailing dependency string, per-item `export`, no `from`, no wildcard, old-form diagnostics; statement destructuring `as`; keep match patterns unchanged | `crates/lt-syntax/src/{ast,parser,format}.rs`; `docs/grammar.ebnf` tests; parser/format tests | Parser accepts canonical forms; rejects all old forms, `from`, wildcard, empty/export-only lists, middle comments; formatter idempotent; destructuring tests pass |
| S2 — HIR import model | `ImportSpec`/`ImportItem` spans and export flags; dependency-key resolution including built-in `std`; remove ambient pseudo-package reserved-name checks; per-spec unused checks; collision/visibility/re-export rules; `expect`/`display` import gating; consume destructuring `as` | `crates/lt-hir/src/{loader,program,check}.rs`; `lt-ir` import metadata if needed; `crates/lt-syntax` AST consumers | HIR tests for syntax rejection, resolution, aliases, per-item export, unused per spec, private/unknown imports, user package `list`/`std`, dependency per declaration |
| S3 — Built-in `std` catalog | Compiler-shipped declaration catalog for all `std` packages in §5.1 with generic signatures, exports, owned types, home-package mapping, intrinsic lowering; no hidden prelude; load only when imported | `crates/lt-hir` checker/catalog module; intrinsic lowering paths now in `check.rs`; type table | Every §5.1 export resolves/type-checks only when imported; wrong/absent import errors with suggested import; catalog coverage tests |
| S4 — Core boundary & receiver sugar | Make core §4 types/syntax implicit; move library types `List`/`Map`/`Dict`/`Set`/`Entry`/`Ordering`/`Rounding`/`Value`/`JsonNumber` to imported ownership (fixed-size arrays stay core `T[N]`); dissolve `value` prelude; receiver lookup by home package gated on import; alias enables sugar; missing-import diagnostics; Display interpolation and user `to_string` override | `crates/lt-hir/src/{check,loader}.rs`; type display/diagnostics; prelude removal | Tests: unimported stdlib names/types/receivers fail; importing package enables qualified + receiver forms; core operators/`?`/patterns/conversions work without imports; `display`/`expect` rules |
| S5 — Emitters & runtime | Emit imported std type/function references and owned types across TS/Python/Go/C/Rust; preserve per-domain runtime helper emission; ensure API/boundary mappings for `Value`/`JsonNumber`/`Entry`/`Ordering`/`Rounding`; no ambient stdlib assumptions | `crates/lt-ir`, `crates/lt-emit-{ts,py,go,c,rs}`, runtime helper selection, tests | Workspace + 5-target conformance compile/run; API contract fixtures with std imports; deterministic output |
| S6 — CLI/LSP/tooling | Update `lt check`/import diagnostics, LSP completions/document links/unused quick fix/import parsing, contract import metadata, and `lt migrate` v3 renderer to emit v5 syntax; old v4 forms produce helpful diagnostics (not migrated) | `crates/lt-cli/src/{main,lsp}.rs`; `lt-pkg`/native integration if affected | CLI/LSP tests updated; migrate v3 golden outputs use new syntax; old-v4 diagnostics snapshot |
| S7 — Docs, examples, fixtures, changelog | Update `docs/spec.md` §13, `docs/stdlib.md`, `docs/guide/*`, `docs/import-v5.md` (new decision ledger) and `docs/import-v4.md` cross-link, `docs/tutorial.md`, `docs/getting-started.md`, playground cases, examples, conformance fixtures, bench, README/CHANGELOG; add stdlib/import-v5 coverage | `docs/`, `examples/`, `playground/`, `tests/conformance/`, `bench/`, `README.md`, `CHANGELOG.md` | No old import/destructuring spellings remain via grep; all docs examples parse/format; conformance suite passes |
| S8 — Final gate | Full workspace tests, clippy `-D warnings`, fmt, all 5 target conformance, catalog/unused/import negative tests, docs check; review ready | whole workspace | `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`, conformance all targets green; no compatibility flag |

Slice ordering: S1 → S2 → S3 → S4 → S5/S6 → S7 → S8. S5 and S6 can run in
parallel after S4 is stable. S7 fixture conversion can start once S1/S2 parser rules
are fixed but must be finished before S8.

### 9.3 Test matrix (minimum)

- **Syntax accept**: each §2 example, multi-import mixed with aliases/items, per-item
  export mix, same-dependency and external dependency, `as` contextual outside alias
  positions, destructuring `as` immutable/mutable, match patterns unchanged.
- **Syntax reject**: every §8 old form, `from`, wildcard `*`, empty item list,
  package-level `export import`, `export *`, `export` without name, duplicate bindings,
  comments inside comma/item list, `as` in non-contextual keyword use not breaking
  identifiers.
- **Names/ownership**: user package named `list`/`map`/`std`; imported std type aliases;
  `list.List<T>`, `json.Value`, `map.Entry`, `ord.Ordering`, `decimal.Rounding`,
  `json.JsonNumber`; core `Pair`/`Option`/`Result`/`NumError`; `value` prelude absent;
  `JsonNumber`/`Ordering`/`Rounding`/`Value`/`Entry` not globally available.
- **Imports**: dependencies per declaration, cycles, unused per package spec, export
  item always used, item list declaration-level unused, re-export privacy/alias,
  qualifier collision rules, `std` key reserved in manifest.
- **Runtime/emit**: all five targets compile and execute stdlib-importing programs,
  including optional types, `Result`, collections, decimal, text, bytes, JSON,
  `display`, tests with `expect`.
- **Formatter**: idempotence, sorted specs, preserved item order, comment policy,
  blank-line subgroups.
- **Migration/tooling**: `lt migrate` v3 legacy output uses v5 syntax; LSP features;
  old v4 diagnostics.

### 9.4 Risks / non-goals

- **Not a compatibility release**: all in-repo `.lt` files, examples, playground cases,
  docs snippets, and tests must be updated; external old-v4 files fail until edited by
  hand (Q11 = a).
- **Intrinsics remain compiler-implemented**: reconciling imports does not make stdlib
  bodies written in LT; a future project can replace intrinsic bodies with LT source
  behind the same catalog contract.
- **Receiver sugar is tied to imports**: `xs.map(f)` failing without `list` import is
  intentional and requires clear diagnostics/quick fixes.
- **No wildcard**: if a future proposal adds `*`, it must be designed separately with
  collision/unused/export rules; it is out of scope here.
- **UTF-8/ASCII/UTF-16/UTF-32 & Bytes conversion helpers** stay core conversion syntax;
  packages still own unit operations and `bytes.from_*`/`to_*` functions.

### 9.5 Implementation checklist

- [x] S1 import v5 AST/parser/formatter + destructuring `as`
- [x] S1 negative parser/formatter tests
- [x] S2 HIR import model + per-spec unused + re-export/per-item export
- [x] S2 `std` key resolution and old-form diagnostics
- [x] S3 built-in `std` catalog + intrinsic lowering + coverage tests
- [x] S4 core boundary, prelude dissolution, type ownership, receiver gating
- [x] S4 `display`/`expect`/conversion/operator semantics tests
- [x] S5 five-target emitters and runtime/conformance tests
- [x] S6 CLI/LSP/tooling updates and migrate v3 renderer
- [x] S7 spec/grammar/stdlib/guides/examples/playground/bench/docs/changelog
- [x] S8 full workspace/clippy/fmt/conformance gate
- [x] Review + PR + CI + merge after formal-verification thread settles

## 10. Acceptance gate

The design/plan is approved when this document is accepted by the user. Implementation
is complete only when S1–S8 are checked, `main` builds with all five targets and the
workspace test matrix above is green, no old import/destructuring forms remain in
first-party fixtures/docs, and the final branch is reviewed and merged after the
formal-verification thread's active branch has landed.
