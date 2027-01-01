# Packages and files

A file contains **only package declarations**, one or more of them. The package
header is `name :: package { ... }`; the package name is what use declarations
refer to, and the file name is free.

```lt
money :: package {
  Price :: struct {
    amount: Decimal<2, I64>
    currency: Utf8
  }

  expose { Price }
}
```

Rules:

- A file may declare one or more `package` blocks; each block is an independent module. Bare declarations and top-level use declarations are compile errors.
- A package declaration takes no `export`, no `api`, and no `:=` (compile error).
- The package name and file names are `lowercase_snake` (`[a-z][a-z0-9_]*`). Structs, enums, handles, variants, and type parameters are `PascalCase`; functions, fields, parameters, locals, destructuring aliases, and test names are `snake_case`; package-level bindings are `UPPER_SNAKE_CASE`.
- Package identity is `(dependency, package name)`, not the file path. Names are unique inside one dependency. Two dependencies may both declare a package named `user`; using both requires the trailing dependency key and/or different local bindings via `as`.
- Type identity is nominal per loaded module. `money.Price` and `user.Price` never unify, even with identical fields.
- Package-scope uniqueness is **casefold + underscore-insensitive**: `MAX_AMOUNT`, `MaxAmount`, and `Max_Amount` cannot coexist. The rule covers package items, package bindings, use declarations, and test names (tests share the package namespace).
- `Title_Snake` type names are deferred; types remain strict `PascalCase`.
- The package name, not the file name, determines the output module.

## Visibility and Exposure

Visibility is **Exposure**: one or more `expose` clauses at the end of the package
block, after all non-exposure items. It is the single source of LT visibility; a
declaration not listed is private to its package.

```lt
money :: package {
  Price :: struct { amount: I64 }

  format_price :: (p: Price) -> Utf8 { `${p.amount}` }

  round_to_cents :: (n: Decimal<2, I64>) -> Decimal<2, I64> { n }   // private

  expose { Price, format_price }
}
```

- **Public exposure** — `expose { Name, ... }` is visible to any **Package** that
  uses the exposing **Package**. Every **Package** is in its **Effective audience**.
- **Qualified exposure** — `expose { Name, ... } to billing, wallet/audit` is
  visible only to the listed **Audience** **Package**s. Same-dependency audiences
  use the package name (`billing`); cross-dependency audiences use
  `dependency/package` (`wallet/audit`). Audience references are symbolic and do
  not require loading or importing the target **Package**.
- Items are local identifiers only. No wildcards, no `as` aliases, no empty lists,
  and no comments inside item or audience lists. A trailing comma is allowed in the
  item list, not in the `to` audience list. Tests and package qualifiers cannot be
  exposed; exposed names must be unique across all clauses of a package.
- Qualified exposure is enforced by the LT checker, not host artifacts: exposed
  symbols are still emitted host-visible so allowed consumer packages can use them.
  `api` remains the host contract, independent of exposure.

Privacy applies to every call path: a plain name, a qualified path, and receiver
sugar. Another package cannot reach `round_to_cents` through `money.round_to_cents`,
and cannot call it as a receiver.

## Use declarations

**Use declarations** are declarations **inside** the package block, before the
first non-use item. They bind packages, never files. `use` is source-first:

```text
use_decl = use_spec { "," use_spec } "::" "use" [ STRING ]
use_spec = package_name [ "as" binding ] [ "{" use_item { "," use_item } "}" ]
use_item = name [ "as" alias ]
```

```lt
checkout :: package {
  money as cash { Price as P } :: use
  map { Map } :: use "std"

  total :: (p: P, prices: Map<Utf8, Decimal<2, I64>>) -> Utf8 { … }

  expose { total }
}
```

- **Source first.** The package name comes first; `as` writes the local qualifier
  (`source as local`). Use item aliases also use `source as local`
  (`Price as P`, `format as fmt`). `as` is contextual only in alias positions
  (use package bindings, use item aliases, destructuring field aliases).
- **One dependency per declaration.** Every comma-separated spec on one line shares
  the trailing dependency string. `:: use` resolves in the same dependency;
  `:: use "key"` selects that dependency key; `:: use "std"` selects the built-in
  standard library key. Local/external or different-key use declarations need
  separate declarations.
- **No wildcard.** `* :: use ...` and empty item lists `{}` are compile errors.
  A trailing comma is allowed in a use item list (but not in an exposure `to`
  audience list); the formatter removes the redundant comma from its one-line
  output. `import` and `export` are ordinary identifiers;
  old `:: import` and per-item `export` spellings are rejected with migration
  diagnostics.
- **Destructuring and aliases.** The optional item list may only name declarations
  that are exposed by the target package (public or qualified to this consumer) or
  names the target package explicitly re-exposes. It does not remove the qualifier:
  `money { Price } :: use` may still use `money.format(...)`. Alias casing follows
  the bound declaration kind: type aliases are `PascalCase`; value/function/package
  aliases are `snake_case`.
- **Re-exposure uses `expose`.** Import with `:: use`, then list the local binding in
  the package's trailing `expose` block. The package qualifier is never re-exposed.
- `:=` on a use declaration is a compile error. `use (...)` groups do not exist.
  Comments attach only at the start of a declaration line; comments between comma
  specs or between items are rejected.
- **Canonical formatter.** One use declaration per line (comma multi-import stays on
  one line). Specs within a declaration are sorted alphabetically by source package
  name and separated by `, `. Item order is preserved and each item renders as
  `name as alias` with `alias` only when different. Use declarations remain sorted by
  dependency/source package, preserving blank-line subgroups. Formatting is
  idempotent.
- A package in the same file is used like any other: `sibling :: use` (explicit;
  there is no implicit visibility).
- File paths and URL specifiers are removed; `lt migrate` rewrites them and renders
  v6 `use` syntax (and trailing `expose` clauses for migrated re-exports). Old
  v4/v5 source spellings are rejected, not migrated.
- Use cycles are compile errors and the message shows the cycle.
- **Unused use declarations are compile errors, checked per package spec.** In
  `list as arr, map as obj :: use "std"`, using only `arr` reports `map as obj` as
  unused. A spec is used when its qualifier binding is referenced, any destructured
  item binding is referenced, or any listed item is re-exposed through the package's
  `expose` block. Item lists are checked at declaration level:
  `json { Value, parse }` is used when at least one binding is referenced;
  re-exposed items are always used.
- Use declarations are not visible to other packages implicitly.

## External dependencies and `std`

External dependencies are declared in `lt.toml` at the project root:

```toml
[dependencies]
acme  = { git = "https://github.com/acme/lt-lib", version = "^1.2" }
utils = { path = "../utils" }
money = { registry = "main", version = "^1.2" }
```

An external use declaration selects the dependency with a trailing key string:

```lt
blog_client :: package {
  post { Post } :: use "blog"

  expose { Post }
}
```

`<key>` must be a key in `[dependencies]` of the importing project's manifest;
`std` is reserved and built in. Sources are `git`, `path`, and optional
`registry` (a named registry from user config).

The standard library is used from the built-in `std` dependency key:

```lt
report :: package {
  list, map, utf8 :: use "std"

  lookup :: (xs: list.List<Utf8>) -> map.Map<Utf8, U64> {
    map.from(list.map(xs, (s) => map.Entry(key: s, value: utf8.len(s))))
  }

  expose { lookup }
}
```

Types can be destructured too, e.g. `list { List }, map { Map, Entry }, utf8 :: use "std"`.

`std` needs no `lt.toml` entry, no `lt.lock` entry, no network access, and no
vendoring; it is the only reserved dependency key. It is still explicit: every
stdlib type/function and every stdlib receiver call requires its package use
declaration (using `as` still enables receiver sugar). There are no ambient
pseudo-packages and no hidden `value` prelude. See
[Standard library](../stdlib.md).

See [Packages and dependencies](../package-manager.md), the
[dependency management v2 design](../design/dependency-v2.md), the
[language specification](../spec.md) for v6 syntax, the
[import v5 design note](../import-v5.md) for historical syntax, and the
[import v4 design note](../import-v4.md) for package identity and addressing.

## Re-exposure

A package can re-expose imported local bindings through its trailing `expose`
block. **Re-exposure** preserves the **Originating package** and nominal identity:

```lt
money :: package {
  Price :: struct { amount: I64 }

  expose { Price }
}

facade :: package {
  money { Price as P } :: use

  expose { P }
}
```

- `facade { P } :: use` and `facade.P` work for permitted consumers, and `facade.P`
  is the same nominal type as `money.Price`.
- A re-exposure may not widen the declaration's **Effective audience**: a qualified
  item cannot be publicly re-exposed, and every destination of a qualified
  re-exposure must be in the original effective audience. Public exposure has every
  package in its effective audience.
- Only listed bindings are re-exposed; the package qualifier (`money`, or an alias
  such as `cash`) is never re-exposed.
- The re-exposed name must be visible in the source package (or itself re-exposed).
- Re-exposures do not propagate implicitly. Only names listed in the `expose` block
  are visible to consumers.
- Name conflicts with local declarations or another re-exposure are compile errors.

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

Layered per-run configuration uses **Project profiles** and optional pure-LT config overlays; see [Project profiles](profiles.md). `lt add` writes `lt.toml`; `lt update` resolves and writes `lt.lock`; `lt build` and `lt check` never write the lock. An older or incomplete lock is an error; run `lt update --all` to rewrite `lt.lock` v3. `lt vendor` copies locked git and registry sources into `vendor/` for `--offline` builds. Workspaces share one root `lt.lock` across `[workspace] members`. `lt publish` and `lt yank` manage immutable registry packages; see [Command line](../cli.md) and [Packages and dependencies](../package-manager.md). `lt migrate --write` rewrites v3 imports to v6 `use` syntax (keeps multi-package files; `--split` opts into one file per package) and does not migrate old v4/v5 source spellings. The one-off `scripts/migrate_syntax.py` rewrites pre-cut declaration/binding/test syntax; old spellings are rejected with diagnostics pointing at the v6 form (see the [specification](../spec.md) §13 and [ADR 0009](../adr/0009-exposure-use-syntax-v6.md)).

## Complete example

```lt
{{#include ../../playground/cases/imports/qualified.lt}}
```

The support file imported by this case:

```lt
{{#include ../../playground/cases/imports/_wallet.lt}}
```
