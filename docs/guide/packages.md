# Packages and files

A file contains **only package declarations**, one or more of them. The package
header is `name :: package { ... }`; the package name is what imports refer to,
and the file name is free.

```lt
money :: package {
  export Price :: struct {
    amount: Decimal<2, I64>
    currency: Utf8
  }
}
```

Rules:

- A file may declare one or more `package` blocks; each block is an independent module. Bare declarations and top-level imports are compile errors.
- A package declaration takes no `export`, no `api`, and no `:=` (compile error).
- The package name and file names are `lowercase_snake` (`[a-z][a-z0-9_]*`). Structs, enums, handles, variants, and type parameters are `PascalCase`; functions, fields, parameters, locals, destructuring aliases, and test names are `snake_case`; package-level bindings are `UPPER_SNAKE_CASE`.
- Package identity is `(dependency, package name)`, not the file path. Names are unique inside one dependency. Two dependencies may both declare a package named `user`; importing both requires the trailing dependency key and/or different local bindings via `as`.
- Type identity is nominal per loaded module. `money.Price` and `user.Price` never unify, even with identical fields.
- Package-scope uniqueness is **casefold + underscore-insensitive**: `MAX_AMOUNT`, `MaxAmount`, and `Max_Amount` cannot coexist. The rule covers package items, package bindings, imports, and test names (tests share the package namespace).
- `Title_Snake` type names are deferred; types remain strict `PascalCase`.
- The package name, not the file name, determines the output module.

## Visibility

`export` is per declaration. Without it, a declaration is private to its package.

```lt
money :: package {
  export format_price :: (p: Price) -> Utf8 { … }

  round_to_cents :: (n: Decimal<2, I64>) -> Decimal<2, I64> { n }   // private
}
```

Privacy applies to every call path: a plain name, a qualified path, and receiver sugar. Another package cannot reach `round_to_cents` through `money.round_to_cents`, and cannot call it as a receiver.

## Imports

Imports are declarations **inside** the package block, before the first
non-import item. They name a package, never a file. Import v5 is source-first:

```text
import_decl = import_spec { "," import_spec } "::" "import" [ STRING ]
import_spec = package_name [ "as" binding ] [ "{" import_item { "," import_item } "}" ]
import_item = [ "export" ] name [ "as" alias ]
```

```lt
checkout :: package {
  money as cash { Price as P } :: import
  map { Map } :: import "std"

  export total :: (p: P, prices: Map<Utf8, Decimal<2, I64>>) -> Utf8 { … }
}
```

- **Source first.** The package name comes first; `as` writes the local qualifier
  (`source as local`). Import item aliases also use `source as local`
  (`Price as P`, `format as fmt`). `as` is contextual only in alias positions
  (import package bindings, import item aliases, destructuring field aliases).
- **One dependency per declaration.** Every comma-separated spec on one line shares
  the trailing dependency string. `:: import` resolves in the same dependency;
  `:: import "key"` selects that dependency key; `:: import "std"` selects the
  built-in standard library key. Local/external or different-key imports need
  separate declarations.
- **No wildcard.** `* :: import ...` and empty item lists `{}` are compile errors.
- **Destructuring and aliases.** The optional item list may only name `export`ed
  declarations (or names the target package explicitly re-exports). It does not
  remove the qualifier: `money { Price } :: import` may still use
  `money.format(...)`. Alias casing follows the bound declaration kind: type aliases
  are `PascalCase`; value/function/package aliases are `snake_case`.
- **Per-item `export`.** Re-export is written per item:
  `json { export Value as JSONValue, parse as parse_json } :: import "std"`.
  `export` applies only to that item; the package qualifier is never re-exported.
  Prefix `export ... :: import ...` is rejected.
- `:=` on an import is a compile error. `import (...)` groups are removed.
  Comments attach only at the start of a declaration line; comments between comma
  specs or between items are rejected.
- **Canonical formatter.** One import declaration per line (comma multi-import
  stays on one line). Specs within a declaration are sorted alphabetically by
  source package name and separated by `, `. Item order is preserved and each
  item renders as `export name as alias` with `export` first and alias only when
  different. Import declarations remain sorted by dependency/source package,
  preserving blank-line subgroups. Formatting is idempotent.
- A package in the same file is imported like any other: `sibling :: import`
  (explicit; there is no implicit visibility).
- File paths and URL specifiers are removed; `lt migrate` rewrites them and
  renders v5 syntax. Old v4 import spellings are rejected, not migrated.
- Import cycles are compile errors and the message shows the cycle.
- **Unused imports are compile errors, checked per package spec.** In
  `list as arr, map as obj :: import "std"`, using only `arr` reports `map as obj`
  as unused. A spec is used when its qualifier binding is referenced, any
  destructured item binding is referenced, or any item marked `export` is present.
  Item lists are checked at declaration level: `json { Value, parse }` is used
  when at least one binding is referenced; exported items are always used.
- Imports are not re-exported implicitly.

## External imports

External dependencies are declared in `lt.toml` at the project root:

```toml
[dependencies]
acme  = { git = "https://github.com/acme/lt-lib", version = "^1.2" }
utils = { path = "../utils" }
money = { registry = "main", version = "^1.2" }
```

An external import selects the dependency with a trailing key string:

```lt
blog_client :: package {
  post { Post } :: import "blog"
}
```

`<key>` must be a key in `[dependencies]` of the importing project's manifest;
`std` is reserved and built in. Sources are `git`, `path`, and optional
`registry` (a named registry from user config).

The standard library is imported from the built-in `std` dependency key:

```lt
report :: package {
  list, map, utf8 :: import "std"

  export lookup :: (xs: list.List<Utf8>) -> map.Map<Utf8, U64> {
    map.from(list.map(xs, (s) => map.Entry(key: s, value: utf8.len(s))))
  }
}
```

Types can be destructured too, e.g. `list { List }, map { Map, Entry }, utf8 :: import "std"`.

`std` needs no `lt.toml` entry, no `lt.lock` entry, no network access, and no
vendoring; it is the only reserved dependency key. It is still explicit: every
stdlib type/function and every stdlib receiver call requires its package import
(importing with `as` still enables receiver sugar). There are no ambient
pseudo-packages and no hidden `value` prelude. See
[Standard library](../stdlib.md).

See [Packages and dependencies](../package-manager.md), the
[dependency management v2 design](../design/dependency-v2.md), the
[import v5 design note](../import-v5.md), and the
[import v4 design note](../import-v4.md) for package identity and addressing.

## Re-export

A package can expose imported names as part of its own API by marking items
inside the item list with `export`:

```lt
facade :: package {
  money { export Price as P } :: import "wallet"
}
```

- The item list is mandatory and non-empty; wildcards and the bare form are
  rejected. `export` is written per item inside `{ ... }`; the old prefix form
  `export money { ... } :: import ...` is rejected.
- Only listed items can be re-exported. The package qualifier (`money`, or an
  alias such as `cash`) is never re-exported.
- `export Price as P` creates local binding `P` and exports `P` as part of this
  package's API; non-exported items such as `parse as parse_json` stay
  local-only bindings.
- The re-exported name must be public in the source package.
- A re-export does not create a new type: `facade.P` and `money.Price` are the
  same nominal type.
- Re-exports do not propagate implicitly. Only the names listed are exposed.
- Name conflicts with local declarations or another re-export result are compile
  errors.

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

`lt add` writes `lt.toml`; `lt update` resolves and writes `lt.lock`; `lt build` and `lt check` never write the lock. An incomplete lock or a v1 lock is an error; run `lt update --all` to rewrite lock v2. `lt vendor` copies locked git and registry sources into `vendor/` for `--offline` builds. Workspaces share one root `lt.lock` across `[workspace] members`. `lt publish` and `lt yank` manage immutable registry packages; see [Command line](../cli.md) and [Packages and dependencies](../package-manager.md). `lt migrate --write` rewrites v3 imports to v5 syntax (keeps multi-package files; `--split` opts into one file per package) and does not migrate old v4 import spellings. The one-off `scripts/migrate_syntax.py` rewrites pre-cut declaration/binding/test syntax; v4 import spellings are rejected with diagnostics pointing at the v5 form (see [Import v5](../import-v5.md)).

## Complete example

```lt
{{#include ../../playground/cases/imports/qualified.lt}}
```

The support file imported by this case:

```lt
{{#include ../../playground/cases/imports/_wallet.lt}}
```
