# LT import v4 — Decision Ledger

> **Status: historical syntax; current semantics for identity and addressing.**
> Package identity, dependency loading, addressing, and re-export semantics from
> this document remain in effect. The v4 import *syntax* is historical and was
> superseded by import v5 in 0.18.0; do not use the old spellings in new code.
> The historical v5 import spelling is recorded in [`import-v5.md`](./import-v5.md);
> the current v6 spelling is `spec [as local] { items } :: use ["key"]` with trailing
> `expose { ... }` blocks for **Re-exposure** ([`spec.md`](./spec.md) §6.8/§13,
> [`adr/0009-exposure-use-syntax-v6.md`](./adr/0009-exposure-use-syntax-v6.md)).
> All old spellings in the historical sections below are rejected under v6. It supersedes the
> import-addressing parts of [`import-v3.md`](./import-v3.md); the dependency,
> manifest, and lock design from v3 is superseded by
> [`design/dependency-v2.md`](./design/dependency-v2.md).

The change in one sentence: **a package is addressed by
`(dependency, package name)` instead of `(dependency, file path)`, imports are
scoped to a package block, and a file may declare several packages.**

---

## 1. Problem

v3 made a file the package boundary: exactly one `package` per file, and an
import specifier was a file path. That couples package identity to layout:

- moving or renaming a file changes every import that reaches it;
- a file cannot hold several small related packages;
- an import path is ambiguous once a file declares more than one package.

v4 keeps the v3 dependency model (`lt.toml`, lock, `_deps`) but removes the file
from package identity and import syntax.

## 2. Decisions

| # | Decision | Rationale |
|---|---|---|
| 1 | **Identity** is `(dependency, package name)`. Names are unique per dependency. | The name is what source already writes; paths add no information. Moving a file no longer breaks imports. |
| 2 | A file may declare **one or more** `name :: package { ... }` blocks. Each block is a module. | Small related packages no longer need separate files. |
| 3 | Imports live **inside** the importing package block, before the first non-import item. Top-level imports are removed. | A package is self-contained; its import table is private to it. |
| 4 | Root import resolves inside the same dependency. Dependency import selects a key from the importing package's manifest. When the local binding differs from the source package, write `source as local`. Import v5 spells these `shop { Book } :: import`, `shop { Book } :: import "acme"`, and `money as cash { Price as P } :: import "wallet"`. | The dependency key separates the dependency namespace from the package name; manifest keys match `[a-z][a-z0-9_]*` and cannot contain `/`. |
| 5 | Imports are **package-addressed**; file paths and URL specifiers are removed. | The path is what becomes ambiguous with multi-package files. |
| 6 | Sibling packages in one file are imported explicitly (`sibling :: import`), never implicitly. | One rule for every package; dependency edges stay visible and cycle checking stays complete. |
| 7 | An **entry file** contributes every package it declares; all loaded packages are emitted and tested. | A file is the compilation unit; there is no package selector on the CLI. |
| 8 | **Output paths** keep mirroring the declaring file's directory plus the package name. | Emitters and `_deps` layout stay unchanged; the path is not identity. |
| 9 | v3 syntax is a **clean break**. A dependency that still uses file-level/path imports fails to load and must be republished as v4. | v4 is a 0.9.0 breaking release; no dual grammar or edition mode. |
| 10 | `lt migrate` keeps multi-package files by default and moves imports into the package that uses them. `--split` opts into one file per package. | The default must not undo the feature; `--split` preserves the old migration path. |

## 3. Historical v4 syntax (rejected by import v5)

> The v4 spellings in this section are **historical** and rejected by current
> compilers. Current import v5 syntax is in [`import-v5.md`](./import-v5.md) and
> [`spec.md`](./spec.md) §13. Package identity and addressing below remain in
> effect.

Historical v4 name-first form:

```text
import_decl  = binding [ "{" import_item,* "}" ] "::" "import" [ source ] [ "from" STRING ]
import_item  = Identifier [ "::" Identifier ]        // local :: source
```

```lt
app :: package {
  util { twice } :: import                                   // same dependency
  post { Post } :: import from "blog"                        // dependency key
  cash { P :: Price } :: import money from "wallet"          // local binding differs from source
  export money { P :: Price } :: import from "wallet"        // re-export keeps prefix
}
```

- The LHS `binding` was the local qualifier/binding name (`lowercase_snake` /
  `snake_case`). `source` was the source package name; if omitted it defaulted
  to `binding`.
- `from "<key>"` selected the dependency key declared by the importing package's
  manifest. Import v5 uses a trailing string after `:: import` instead.
- Import item aliases used `local :: source` (`fmt :: format`, `P :: Price`).
  Import v5 uses `source as local`. Alias casing follows the bound declaration
  kind: type aliases `PascalCase`, value/function aliases `snake_case`.
- `import (...)` groups are removed: one import is one declaration. `:=` on an
  import is a compile error. The formatter gathers imports at the top of the
  package, sorted, preserving blank-line subgroups; item lists preserve source
  order.
- Destructuring, re-exports, unused-import errors, and cycle errors are checked
  per package; v5 updates per-item `export` and per-spec unused checking.
- Path/URL forms are rejected.

## 4. Loading

1. A file is parsed into one module per `name :: package` block; modules share
   the file path and source.
2. A dependency is indexed by scanning its `.lt` files once, mapping package
   name to declaring file. Duplicate names inside one dependency are reported.
3. An import spec resolves the source package in the same dependency, or a
   trailing dependency key string first resolves that key through the manifest
   (or the built-in `std` catalog) and then looks up that dependency's index.
4. Modules are registered before their imports are resolved, so same-file and
   circular imports do not recurse. A DFS after loading reports cycles.
5. The hidden prelude (`value :: package`) was loaded last in v4; import v5
   removes the prelude. Stdlib packages resolve through the built-in `std`
   dependency key only when imported.

## 5. Output

The output module name remains `<relative directory>/<package name>`; a file
with several packages produces several modules in the same directory. Type and
value identity remains per module. Go still gets one directory per package.

## 6. Migration

`lt migrate --write`:

- moves each file-level import into every package block that references it and
  emits the current name-first import v5 declaration;
- rewrites a local path import to the package name;
- rewrites a v3 dependency path import to a package import with the trailing
  dependency key when the key is in the manifest;
- rewrites a GitHub raw URL import with a tag or commit
  (`https://raw.githubusercontent.com/<owner>/<repo>/<tag-or-commit>/<path>`)
  by adding the dependency to `lt.toml` and emitting the trailing dependency key;
- keeps all packages in the file unless `--split` is passed.

Current migration limitations:

- Plain `github.com/...` URLs and branch refs are not migrated; update the
  manifest and import by hand.

v3 dependency repositories cannot be migrated by the consumer: their commits
are pinned. They must be republished with current import v5 syntax before a
consumer can depend on them.

The one-off Jai-style syntax migration (`scripts/migrate_syntax.py`) separately
rewrote pre-cut declaration, binding, procedure, and test spellings. Old v4
import spellings are rejected by import v5 compilers (see
[`import-v5.md`](./import-v5.md)).

## 7. Breaking changes recorded for 0.9.0

- File-level imports are errors.
- Path and URL import specifiers are errors.
- Package identity is `(dependency, package name)`, not the file path.
- A dependency must use v4 import syntax.
- `lt migrate` now defaults to keeping multi-package files; `--split` is new.

## 8. Historical breaking changes in the Jai-style syntax cut (superseded by v5)

- Import declarations are name-first, live inside the package block before the
  first non-import item, and map one import declaration to one line.
- `import (...)` groups are removed; `import` at file level is rejected.
- Import v5 uses source-first specs with `source as local`; package binding
  aliases and destructuring field aliases also use `as`.
- Import v5 replaces the old prefix re-export with per-item `export`:
  `money { export Price as P } :: import "wallet"`.
- `:=` on imports is rejected.
