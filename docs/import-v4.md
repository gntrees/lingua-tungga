# LT import v4 — Decision Ledger

> **Status: in effect** (0.9.0). This document is the source of truth for the
> v4 import design. It supersedes the import-addressing parts of
> [`import-v3.md`](./import-v3.md); the dependency/manifest and lock design from
> v3 is unchanged.
>
> **Syntax update (pre-1.0 Jai-style cut):** the import *semantics* and
> addressing decisions below are unchanged, but the import *spelling* is now
> name-first inside the package block:
> `binding [{ item | local :: source }] :: import [source] [from "key"]`.
> Earlier v4 entries such as `import money { Price }` and `import ( ... )`
> groups are superseded; the historical ledger below keeps the rationale, while
> current examples use the new form. See §3 and [`spec.md`](./spec.md) §13.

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
| 4 | Root import: `shop { Book } :: import`. Dependency import: `shop { Book } :: import from "acme"`. Source defaults to the local binding; a differing local binding writes the source on the right: `cash { P :: Price } :: import money from "wallet"`. | `from "<key>"` separates the dependency namespace from the package name; manifest keys match `[a-z][a-z0-9_]*` and cannot contain `/`. |
| 5 | Imports are **package-addressed**; file paths and URL specifiers are removed. | The path is what becomes ambiguous with multi-package files. |
| 6 | Sibling packages in one file are imported explicitly (`sibling :: import`), never implicitly. | One rule for every package; dependency edges stay visible and cycle checking stays complete. |
| 7 | An **entry file** contributes every package it declares; all loaded packages are emitted and tested. | A file is the compilation unit; there is no package selector on the CLI. |
| 8 | **Output paths** keep mirroring the declaring file's directory plus the package name. | Emitters and `_deps` layout stay unchanged; the path is not identity. |
| 9 | v3 syntax is a **clean break**. A dependency that still uses file-level/path imports fails to load and must be republished as v4. | v4 is a 0.9.0 breaking release; no dual grammar or edition mode. |
| 10 | `lt migrate` keeps multi-package files by default and moves imports into the package that uses them. `--split` opts into one file per package. | The default must not undo the feature; `--split` preserves the old migration path. |

## 3. Syntax

Current name-first form:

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

- The LHS `binding` is the local qualifier/binding name (`lowercase_snake` /
  `snake_case`). `source` is the source package name; if omitted it defaults to
  `binding`.
- `from "<key>"` selects the dependency key declared by the importing package's
  manifest.
- Import item aliases use `local :: source` (`fmt :: format`, `P :: Price`).
  Alias casing follows the bound declaration kind: type aliases `PascalCase`,
  value/function aliases `snake_case`.
- `import (...)` groups are removed: one import is one declaration. `:=` on an
  import is a compile error. The formatter gathers imports at the top of the
  package, one per line, sorted as before, preserving blank-line subgroups;
  item lists preserve source order.
- Destructuring, `export import` re-exports, unused-import errors, and cycle
  errors keep their v3 semantics, now checked per package.
- A trailing string is not valid current import syntax; path/URL forms are
  rejected.

## 4. Loading

1. A file is parsed into one module per `name :: package` block; modules share
   the file path and source.
2. A dependency is indexed by scanning its `.lt` files once, mapping package
   name to declaring file. Duplicate names inside one dependency are reported.
3. An import binding (with optional explicit source) resolves the package in
   the same dependency, or `from "key"` first resolves the key through the
   manifest and then looks up that dependency's index.
4. Modules are registered before their imports are resolved, so same-file and
   circular imports do not recurse. A DFS after loading reports cycles.
5. The prelude (`value :: package`) is loaded last, as before.

## 5. Output

The output module name remains `<relative directory>/<package name>`; a file
with several packages produces several modules in the same directory. Type and
value identity remains per module. Go still gets one directory per package.

## 6. Migration

`lt migrate --write`:

- moves each file-level import into every package block that references it and
  emits the name-first v4 import declaration;
- rewrites a local path import to the package name;
- rewrites a v3 dependency path import to a package import with `from "<key>"`
  when the key is in the manifest;
- rewrites a GitHub raw URL import with a tag or commit
  (`https://raw.githubusercontent.com/<owner>/<repo>/<tag-or-commit>/<path>`)
  by adding the dependency to `lt.toml` and emitting `from "<key>"`;
- keeps all packages in the file unless `--split` is passed.

Current migration limitations:

- Plain `github.com/...` URLs and branch refs are not migrated; update the
  manifest and import by hand.

v3 dependency repositories cannot be migrated by the consumer: their commits
are pinned. They must be republished with v4 syntax before a v4 project can
depend on them.

The one-off Jai-style syntax migration (`scripts/migrate_syntax.py`) separately
rewrites old declaration, binding, procedure, test, and import spellings
(`import money { Price as P } from "wallet"` becomes
`cash { P :: Price } :: import money from "wallet"` when qualified).

## 7. Breaking changes recorded for 0.9.0

- File-level imports are errors.
- Path and URL import specifiers are errors.
- Package identity is `(dependency, package name)`, not the file path.
- A dependency must use v4 import syntax.
- `lt migrate` now defaults to keeping multi-package files; `--split` is new.

## 8. Breaking changes in the Jai-style syntax cut

- Import declarations are name-first, live inside the package block before the
  first non-import item, and map one import to one declaration.
- `import (...)` groups are removed; `import` at file level is rejected.
- Aliases use `local :: source`; a local binding that differs from the source
  package writes the source on the right.
- `export` keeps its prefix: `export money { P :: Price } :: import ...`.
- `:=` on imports is rejected.
