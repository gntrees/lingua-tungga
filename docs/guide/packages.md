# Packages and files

A file contains **exactly one** `package` block. The package name is what imports refer to; the file name is free.

```lt
package money {
  export struct Price {
    amount: Int
    currency: Str
  }
}
```

Rules:

- A file without a `package` block, or with more than one, is a compile error.
- The package name is `lowercase_snake_case`. Functions, fields, parameters, locals, and bindings are `snake_case`; structs, enums, and variants are `PascalCase`.
- Package identity is `(dependency, file path)`, not the name alone. Two dependencies may both declare `package user`; importing both into one file requires different aliases.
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

## Local imports

Local imports start with `./` or `../`. The specifier has **no** `.lt` extension; the loader appends it.

```lt
import money "./wallet/money"
import money { Price, format_price } "./wallet/money"
import money as cash { Price as P } "./wallet/money"
```

- Only whole packages are imported, never individual files or symbols.
- The package name is written explicitly and must exist in the target file.
- Destructuring is optional and may only name `export`ed declarations (or names the target package explicitly re-exports). It does not remove the qualifier: `import money { Price }` may still use `money.format(...)`.
- An empty destructuring list `{}` is an error.
- There are no directory imports and no `index` resolution.
- Import cycles are compile errors and the message shows the cycle.
- An import that is never used is a compile error.
- Imports are not re-exported implicitly.

## External imports

External dependencies are declared in `lt.toml` at the project root:

```toml
[dependencies]
acme  = { git = "https://github.com/acme/lt-lib", version = "^1.2" }
utils = { path = "../utils" }
```

An external import is `<dependency-key>/<package path>`:

```lt
import post "acme/blog/post"
```

The first segment must be a key in `[dependencies]`. The rest is the package path inside that dependency. See [Packages and dependencies](../package-manager.md) and the [import v3 design note](../import-v3.md).

## Re-export

A package can expose imported names as part of its own API:

```lt
export import money { Price as P } "./wallet/money"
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

`lt add` writes `lt.toml`; `lt update` resolves and writes `lt.lock`; `lt build` and `lt check` never write the lock. An incomplete lock is an error. `lt migrate --write` rewrites v2 imports to v3.

## Complete example

```lt
{{#include ../../playground/cases/imports/qualified.lt}}
```

The support file imported by this case:

```lt
{{#include ../../playground/cases/imports/_wallet.lt}}
```
