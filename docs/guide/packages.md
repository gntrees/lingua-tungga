# Packages and files

A file contains **one or more** `package` blocks. The package name is what imports refer to; the file name is free.

```lt
package money {
  export struct Price {
    amount: Int
    currency: Str
  }
}
```

Rules:

- A file without a `package` block is a compile error; several packages in one file are valid and each block is an independent module.
- The package name is `lowercase_snake_case`. Functions, fields, parameters, locals, and bindings are `snake_case`; structs, enums, and variants are `PascalCase`.
- Package identity is `(dependency, package name)`, not the file path. Names are unique inside one dependency. Two dependencies may both declare `package user`; importing both requires `from` and/or different aliases.
- Type identity is nominal per loaded module. `money.Price` and `user.Price` never unify, even with identical fields.
- Case-insensitive uniqueness applies inside a package: `Format` and `format` cannot coexist.
- The package name, not the file name, determines the output module.

## Visibility

`export` is per declaration. Without it, a declaration is private to its package.

```lt
package money {
  export fn format_price(p: Price) -> Str { … }

  fn round_to_cents(n: Int) -> Int { n }   // private
}
```

Privacy applies to every call path: a plain name, a qualified path, and receiver sugar. Another package cannot reach `round_to_cents` through `money.round_to_cents`, and cannot call it as a receiver.

## Imports

Imports live inside the importing package block. They name a package, never a file.

```lt
package checkout {
  import money { Price, format_price }
  import money as cash { Price as P } from "wallet"

  export fn total(p: Price) -> Str { … }
}
```

- Only whole packages are imported, never individual files or symbols.
- The package name is written explicitly and must exist in the target dependency.
- Destructuring is optional and may only name `export`ed declarations (or names the target package explicitly re-exports). It does not remove the qualifier: `import money { Price }` may still use `money.format(...)`.
- An empty destructuring list `{}` is an error.
- A package in the same file is imported like any other: `import sibling` (explicit; there is no implicit visibility).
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
```

An external import names the package and selects the dependency with `from "<key>"`:

```lt
package blog_client {
  import post { Post } from "blog"
}
```

`<key>` must be a key in `[dependencies]` of the importing project's manifest. See [Packages and dependencies](../package-manager.md) and the [import v4 design note](../import-v4.md).

## Re-export

A package can expose imported names as part of its own API:

```lt
package facade {
  export import money { Price as P } from "wallet"
}
```

- The item list is mandatory; wildcards and the bare form are rejected.
- The re-exported name must be public in the source package.
- A re-export does not create a new type: `facade.P` and `money.Price` are the same nominal type.
- Re-exports do not propagate implicitly. Only the names listed are exposed; the package qualifier is not.

## Commands

```sh
lt add foo --git https://github.com/foo/bar --version "^1.2"
lt add utils --path ../utils
lt remove foo
lt update foo
lt update --all
lt vendor
```

`lt add` writes `lt.toml`; `lt update` resolves and writes `lt.lock`; `lt build` and `lt check` never write the lock. An incomplete lock is an error. `lt migrate --write` rewrites v3 imports to v4 (keeps multi-package files; `--split` opts into one file per package).

## Complete example

```lt
{{#include ../../playground/cases/imports/qualified.lt}}
```

The support file imported by this case:

```lt
{{#include ../../playground/cases/imports/_wallet.lt}}
```
