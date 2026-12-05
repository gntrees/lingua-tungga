# Packages and files

A file is a sequence of `package` blocks. Each block is independent and becomes one module in every target.

```lt
package money {
  export struct Price {
    amount: Int
    currency: Str
  }
}

package tax {
  export fn rate() -> Int { 11 }
}
```

Rules:

- `package` is required. There are no top-level declarations outside a package.
- A package name is unique within one build (the whole import graph). Two files both declaring `package money` are a compile error.
- Type identity is `(package, name)`. `money.Price` and `user.Price` never unify, even with identical fields.
- Names are `snake_case` for packages, functions, fields, parameters, locals, and bindings; `PascalCase` for structs, enums, and variants. The compiler enforces this.
- Case-insensitive uniqueness applies inside a package: `Format` and `format` cannot coexist.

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

Imports name **packages**, not files or individual symbols. The path is required and the package name must exist in the target file.

```lt
// qualify: money.Price, money.format_price(…)
import money "./wallet/money.lt"

// destructure: Price and format_price become local names
import money { Price, format_price } "./wallet/money.lt"

// alias
import money as cash { Price as P } "./wallet/money.lt"

// group: one entry per line
import (
  money { Price }
  rates "./rates.lt"
)
```

- Destructuring is optional and may only name `export`ed declarations. It does not remove the qualifier.
- An import that collides with a local declaration is an error. There is no "local wins" rule.
- Using a declaration from a package you did not import is an error. There is no implicit resolution.
- Imports are not re-exported. A file that imports `money` does not pass it on to its own importers.
- Import cycles are compile errors and the message shows the cycle.

URL imports (`https://…`) are resolved by the package manager and pinned in `lt.lock`. See [Packages and URL imports](../package-manager.md).

## Complete example

```lt
{{#include ../../playground/cases/imports/qualified.lt}}
```

The support file imported by this case:

```lt
{{#include ../../playground/cases/imports/_wallet.lt}}
```
