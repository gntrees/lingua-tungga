# Packages and files

A file contains **only package declarations**, one or more of them. The package
header is `name :: package { ... }`; the package name is what imports refer to,
and the file name is free.

```lt
money :: package {
  export Price :: struct {
    amount: Decimal<2>
    currency: Utf8
  }
}
```

Rules:

- A file may declare one or more `package` blocks; each block is an independent module. Bare declarations and top-level imports are compile errors.
- A package declaration takes no `export`, no `api`, and no `:=` (compile error).
- The package name and file names are `lowercase_snake` (`[a-z][a-z0-9_]*`). Structs, enums, handles, variants, and type parameters are `PascalCase`; functions, fields, parameters, locals, destructuring aliases, and test names are `snake_case`; package-level bindings are `UPPER_SNAKE_CASE`.
- Package identity is `(dependency, package name)`, not the file path. Names are unique inside one dependency. Two dependencies may both declare a package named `user`; importing both requires `from` and/or different bindings.
- Type identity is nominal per loaded module. `money.Price` and `user.Price` never unify, even with identical fields.
- Package-scope uniqueness is **casefold + underscore-insensitive**: `MAX_AMOUNT`, `MaxAmount`, and `Max_Amount` cannot coexist. The rule covers package items, package bindings, imports, and test names (tests share the package namespace).
- `Title_Snake` type names are deferred; types remain strict `PascalCase`.
- The package name, not the file name, determines the output module.

## Visibility

`export` is per declaration. Without it, a declaration is private to its package.

```lt
money :: package {
  export format_price :: (p: Price) -> Utf8 { … }

  round_to_cents :: (n: Decimal<2>) -> Decimal<2> { n }   // private
}
```

Privacy applies to every call path: a plain name, a qualified path, and receiver sugar. Another package cannot reach `round_to_cents` through `money.round_to_cents`, and cannot call it as a receiver.

## Imports

Imports are declarations **inside** the package block, before the first
non-import item. They name a package, never a file. The grammar is:

```text
binding [{ item | local :: source, ... }] :: import [source] [from "key"]
```

If `source` is omitted it defaults to `binding`. If the local binding differs
from the source package, write the source package on the right.

```lt
checkout :: package {
  money { Price, format_price } :: import
  cash { P :: Price } :: import money from "wallet"

  export total :: (p: Price) -> Utf8 { … }
}
```

- Only whole packages are imported, never individual files or symbols.
- The first identifier is the local qualifier/binding (`lowercase_snake` or `snake_case`); the optional source package name is checked for existence in the target dependency.
- Import item aliases are written `local :: source`: `fmt :: format`, `P :: Price`. Alias casing follows the bound declaration kind: type aliases are `PascalCase`, value/function aliases are `snake_case`.
- Destructuring is optional and may only name `export`ed declarations (or names the target package explicitly re-exports). It does not remove the qualifier: `money { Price } :: import` may still use `money.format(...)`.
- An empty destructuring list `{}` is an error. `:=` on an import is a compile error.
- One import is one declaration. `import (...)` groups are removed; the formatter places imports at the top of the package, one per line, sorted as before, preserving blank-line subgroups. Item lists keep source order.
- A package in the same file is imported like any other: `sibling :: import` (explicit; there is no implicit visibility).
- File paths and URL specifiers are removed in v4; `lt migrate` rewrites them.
- Import cycles are compile errors and the message shows the cycle.
- An import that is never used is a compile error, checked per package.
- Imports are not re-exported implicitly.

## External imports

External dependencies are declared in `lt.toml` at the project root:

```toml
[dependencies]
acme  = { git = "https://github.com/acme/lt-lib", version = "^1.2" }
utils = { path = "../utils" }
money = { registry = "main", version = "^1.2" }
```

An external import selects the dependency with `from "<key>"`:

```lt
blog_client :: package {
  post { Post } :: import from "blog"
}
```

`<key>` must be a key in `[dependencies]` of the importing project's manifest. Sources are `git`, `path`, and optional `registry` (a named registry from user config). See [Packages and dependencies](../package-manager.md), the [dependency management v2 design](../design/dependency-v2.md), and the [import v4 design note](../import-v4.md).

## Re-export

A package can expose imported names as part of its own API:

```lt
facade :: package {
  export money { P :: Price } :: import from "wallet"
}
```

- The item list is mandatory; wildcards and the bare form are rejected.
- `export` keeps its prefix position before the binding/import declaration.
- The re-exported name must be public in the source package.
- A re-export does not create a new type: `facade.P` and `money.Price` are the same nominal type.
- Re-exports do not propagate implicitly. Only the names listed are exposed; the package qualifier is not.

## Commands

```sh
lt add foo --git https://github.com/foo/bar --version "^1.2"
lt add utils --path ../utils
lt add money --registry main --version "^1.2"
lt remove foo
lt update foo
lt update --all
lt vendor
lt publish --registry main
lt yank money@1.2.0 --registry main
```

`lt add` writes `lt.toml`; `lt update` resolves and writes `lt.lock`; `lt build` and `lt check` never write the lock. An incomplete lock or a v1 lock is an error; run `lt update --all` to rewrite lock v2. `lt vendor` copies locked git and registry sources into `vendor/` for `--offline` builds. Workspaces share one root `lt.lock` across `[workspace] members`. `lt publish` and `lt yank` manage immutable registry packages; see [Command line](../cli.md) and [Packages and dependencies](../package-manager.md). `lt migrate --write` rewrites v3 imports to v4 (keeps multi-package files; `--split` opts into one file per package). The one-off `scripts/migrate_syntax.py` rewrites pre-cut declaration/binding/test/import syntax to the current Jai-style forms.

## Complete example

```lt
{{#include ../../playground/cases/imports/qualified.lt}}
```

The support file imported by this case:

```lt
{{#include ../../playground/cases/imports/_wallet.lt}}
```
