# LT import v5 — Decision Ledger

> **Status: historical syntax; semantics retained under v6.** This ledger records
> the v5 import *syntax* (superseded in v6 by `spec [as local] { items } :: use ["key"]`
> and trailing `expose { ... }` blocks for re-exposure; see [`spec.md`](./spec.md)
> §6.8/§13 and [`adr/0009-exposure-use-syntax-v6.md`](./adr/0009-exposure-use-syntax-v6.md)).
> The explicit `std` packaging, `as` aliases, comma multi-import, item lists,
> trailing dependency key, and unused-check semantics below remain current. Old v5
> spellings in this document are rejected by the v6 compiler with migration diagnostics.
> Package identity, dependency loading, manifest/lock semantics, and addressing
> remain the v4 model ([`import-v4.md`](./import-v4.md)). The design rationale is in
> [`design/stdlib-packages.md`](./design/stdlib-packages.md).

The change in one sentence: **imports are source-first with comma-separated specs,
contextual `as`, per-item `export`, and a trailing dependency key string, and the
standard library is imported explicitly from the built-in `std` dependency.**

---

## 1. Decisions

| # | Decision | Rationale |
|---|---|---|
| 1 | **Source first.** An import spec is `source [as local] [{ items }]`. | The package being addressed is always first; local qualifiers are an explicit `as` alias. |
| 2 | **`as` is contextual.** It is a keyword only in alias positions: import package bindings, import item aliases, and destructuring field aliases. | Existing identifiers named `as` keep working; it is not added to the active keyword list. |
| 3 | **Comma multi-import.** One declaration is `spec, spec, ... :: import ["key"]`. | Related packages from the same dependency share a line without `import (...)` groups. |
| 4 | **Trailing dependency string.** `:: import` stays in the same dependency; `:: import "key"` selects that dependency key. `from` is removed and freed. | No keyword separator is needed; one dependency key per declaration keeps resolution unambiguous. |
| 5 | **Per-item `export`.** Re-exports are written `pkg { export Name as Alias } :: import "key"`. | Re-export applies to individual items; the package qualifier is never re-exported. Prefix `export pkg { ... }` is removed. |
| 6 | **No wildcard.** `* :: import ...` and `*` in an item list are compile errors. | Importing a package must be explicit; there are no wildcard collision or unused exceptions. |
| 7 | **Destructuring uses `source as local`.** `Point { x as horizontal, y } :: p`. `match` patterns keep `field: pattern`. | One alias direction everywhere; match patterns bind subpatterns, not aliases. |
| 8 | **Explicit `std` packages.** The standard library is a built-in dependency key `std`; packages are imported with `:: import "std"`. | No ambient pseudo-packages and no hidden `value` prelude; a missing import is a compile error with a suggested fix. |
| 9 | **Core stays implicit.** Core types and syntax (`Bool`, fixed ints, `Decimal<S, W>`, text types, `Bytes`, `Option`, `Result`, `NumError`, `Pair`, operators, `?`, `match`, conversion receivers, interpolation) need no import. | The core boundary is small and stable; library types and functions have explicit ownership. |
| 10 | **Library types have owners.** `List`→`list`, fixed-size arrays use core `T[N]` syntax (`array` owns receiver functions `len`/`get`), `Map`/`Entry`→`map`, `Dict`→`dict`, `Set`→`set`, `Ordering`→`ord`, `Rounding`→`decimal`, `Value`/`JsonNumber`→`json`. | The `value` prelude is dissolved; types are imported with the package that owns them. |
| 11 | **Receiver sugar is import-gated.** `xs.map(f)` requires importing `list` from `std`; an alias still enables sugar. | Receiver sugar remains a pure desugaring, but no implicit stdlib comes from nowhere. |
| 12 | **Unused per package spec.** Each comma-separated spec is checked independently; item lists are declaration-level. | `json { Value, parse }` is used when either binding is referenced; exported items are always used. |
| 13 | **Old forms are rejected.** No compatibility mode and no v4→v5 migrator. | v5 is a clean break; diagnostics point at the v5 spelling. |

## 2. Syntax

```text
import_decl  = import_spec { "," import_spec } "::" "import" [ STRING ]
import_spec  = package_name [ "as" binding ] [ "{" import_item { "," import_item } "}" ]
import_item  = [ "export" ] name [ "as" alias ]
```

```lt
util :: import
post { Post } :: import "blog"
money as cash { Price as P } :: import "wallet"
list as arr, dict as obj :: import "std"
json { Value as JSONValue, parse } :: import "std"
json { export Value as JSONValue, parse as parse_json }, utf8 { len as text_len } :: import "std"
```

## 3. `std` packages

`std` is a built-in dependency key: it needs no `lt.toml` entry, no lock entry, no
network access, and no vendoring. It is the only reserved dependency key. A user
package may still be named `list`, `map`, `json`, `std`, or `value`; `(root, list)`
and `(std, list)` are distinct.

All stdlib functions require importing their package from `std`:

```lt
list, map, utf8 :: import "std"
```

Core types and protocols never require an import: `Bool`, `U8`–`U128`, `I8`–`I128`,
`Decimal<S, W>`, `Ascii`, `Utf8`, `Utf16`, `Utf32`, `Bytes`, `Option<T>`,
`Result<T, E>`, `NumError`, `Pair<A, B>`, and the constructors `Some`, `None`, `Ok`,
`Err`. Operators, `?`, `match`, indexing, numeric/text/bytes conversion receivers,
and template interpolation (`${...}`) are core. `display.to_string(v)` requires
`display`; `expect.*` is valid only in tests and requires `expect`.

Receiver sugar resolves to a receiver function in the receiver type's home package
and is available only when that package is imported (aliasing still enables it).
The hidden `value` prelude and all ambient pseudo-packages are removed.

## 4. Rejected v4 spellings

The compiler accepts only the v5 spelling. These old forms are explicit compile
errors with a diagnostic showing the new form:

| Old / rejected v4 spelling | v5 form |
|---|---|
| `arr :: import list` | `list as arr :: import` |
| `post { Post } :: import from "blog"` | `post { Post } :: import "blog"` |
| `cash { P :: Price } :: import money from "wallet"` | `money as cash { Price as P } :: import "wallet"` |
| `export money { P :: Price } :: import from "wallet"` | `money { export Price as P } :: import "wallet"` |
| `Point { horizontal :: x } :: p` | `Point { x as horizontal } :: p` |

`from` is an ordinary identifier again. `as` is contextual only in alias
positions. There is no dual-grammar flag and no v4→v5 migrator; `lt migrate`'s v3
path/URL migration renders v5 syntax in its output and does not migrate v4 spellings.

## 5. Cross-references

- [`spec.md`](./spec.md) §13 (imports), §7 (statements), §17 (stdlib).
- [`grammar.ebnf`](./grammar.ebnf).
- [`stdlib.md`](./stdlib.md).
- [`import-v4.md`](./import-v4.md) — package identity and addressing.
- [`design/stdlib-packages.md`](./design/stdlib-packages.md) — full design.
