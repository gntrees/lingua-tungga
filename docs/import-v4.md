# LT import v4 — Decision Ledger

> **Status: in effect** (0.9.0). This document is the source of truth for the
> v4 import design. It supersedes the import-addressing parts of
> [`import-v3.md`](./import-v3.md); the dependency/manifest and lock design from
> v3 is unchanged.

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
| 2 | A file may declare **one or more** `package` blocks. Each block is a module. | Small related packages no longer need separate files. |
| 3 | Imports live **inside** the importing `package` block. File-level imports are removed. | A package is self-contained; its import table is private to it. |
| 4 | Root import: `import shop { Book }`. Dependency import: `import shop { Book } from "acme"`. | `from "<key>"` separates the dependency namespace from the package name; manifest keys match `[a-z][a-z0-9_]*` and cannot contain `/`. |
| 5 | Imports are **package-addressed**; file paths and URL specifiers are removed. | The path is what becomes ambiguous with multi-package files. |
| 6 | Sibling packages in one file are imported explicitly (`import sibling`), never implicitly. | One rule for every package; dependency edges stay visible and cycle checking stays complete. |
| 7 | An **entry file** contributes every package it declares; all loaded packages are emitted and tested. | A file is the compilation unit; there is no package selector on the CLI. |
| 8 | **Output paths** keep mirroring the declaring file's directory plus the package name. | Emitters and `_deps` layout stay unchanged; the path is not identity. |
| 9 | v3 syntax is a **clean break**. A dependency that still uses file-level/path imports fails to load and must be republished as v4. | v4 is a 0.9.0 breaking release; no dual grammar or edition mode. |
| 10 | `lt migrate` keeps multi-package files by default and moves imports into the package that uses them. `--split` opts into one file per package. | The default must not undo the feature; `--split` preserves the old migration path. |

## 3. Syntax

```lt
package app {
  import util { twice }                 // same dependency
  import post { Post } from "blog"      // dependency key
  import money as cash { Price as P } from "wallet"

  import (
    util { twice }
    post { Post } from "blog"
  )
}
```

- `import <package>` resolves the package in the same dependency.
- `import <package> from "<key>"` resolves the dependency key declared by the
  importing package's manifest.
- Destructuring, aliases, groups, `export import`, unused-import errors, and
  cycle errors keep their v3 semantics, now checked per package.
- A trailing string is not valid v4 syntax. The parser keeps the v3 form only so
  `lt migrate` can rewrite it; `lt check` and `lt build` reject
  `import money "./wallet/money"` with a migration hint.

## 4. Loading

1. A file is parsed into one module per `package` block; modules share the file
   path and source.
2. A dependency is indexed by scanning its `.lt` files once, mapping package
   name to declaring file. Duplicate names inside one dependency are reported.
3. `import name` looks up the index; `from "key"` first resolves the key through
   the manifest, then looks up the index of that dependency.
4. Modules are registered before their imports are resolved, so same-file and
   circular imports do not recurse. A DFS after loading reports cycles.
5. The prelude (`package value`) is loaded last, as before.

## 5. Output

The output module name remains `<relative directory>/<package name>`; a file
with several packages produces several modules in the same directory. Type and
value identity remains per module. Go still gets one directory per package.

## 6. Migration

`lt migrate --write`:

- moves each file-level import into every package block that references it;
- rewrites a local path import (`"./wallet/money"`) to `import money`;
- rewrites a GitHub raw URL import with a tag or commit
  (`https://raw.githubusercontent.com/<owner>/<repo>/<tag-or-commit>/<path>`)
  by adding the dependency to `lt.toml` and emitting `from "<key>"`;
- keeps all packages in the file unless `--split` is passed.

Current migration limitations:

- A v3 dependency path import (`"acme/blog/post"`) is not rewritten yet; update
  it to `from "acme"` by hand. Tracked in
  [#96](https://github.com/gntrees/lingua-tungga/issues/96).
- Plain `github.com/...` URLs and branch refs are not migrated; update the
  manifest and import by hand.

v3 dependency repositories cannot be migrated by the consumer: their commits
are pinned. They must be republished with v4 syntax before a v4 project can
depend on them.

## 7. Breaking changes recorded for 0.9.0

- File-level imports are errors.
- Path and URL import specifiers are errors.
- Package identity is `(dependency, package name)`, not the file path.
- A dependency must use v4 import syntax.
- `lt migrate` now defaults to keeping multi-package files; `--split` is new.
