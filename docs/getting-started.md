# Your first project

This page builds one package and imports it from TypeScript, Python, and Go. It takes a few minutes and needs no test runner.

## 1. Create the project

```sh
lt init money
cd money
```

`lt init` writes:

```
lt.toml
src/money.lt
.gitignore
```

The generated `src/money.lt` is a starting package. Replace it with:

```lt
money :: package {
  Price :: struct {
    amount: Decimal<2, I64>
    currency: Utf8
  }

  format_price :: (p: Price) -> Utf8 {
    `${p.amount} ${p.currency}`
  }

  add :: (a: Price, b: Price) -> Result<Price, NumError> {
    match a.amount + b.amount {
      Ok(amount) => Ok(Price(amount: amount, currency: a.currency))
      Err(err) => Err(err)
    }
  }

  expose { Price, add, format_price }
}
```

Rules that matter here:

- A file may declare one or more `name :: package { ... }` blocks. A file without one is a compile error; each block is an independent module.
- Fields are named at construction: `Price(amount: 12.50, currency: "IDR")` (`12.50` is `Decimal<2, I64>`, coefficient `1250`).
- `format_price` is a receiver procedure because its first parameter is a struct. `p.format_price()` is the same call.
- The trailing `expose { ... }` block is the single source of LT visibility: listed items are public, and unlisted declarations stay private. A qualified exposure restricts visibility to listed audience packages: `expose { Price } to billing, wallet/audit`. **Re-exposure** of imported bindings uses the same block and preserves the originating package and nominal identity.
- Contract modifiers follow `::`: `Name :: api ...` marks the host-facing contract (`api abi` is the opt-in C ABI v1 refinement; `api(convert)`/`api(trap)` override a procedure boundary mode). An exposed declaration without `api` stays LT-visible but is not the stable host contract.
- Use declarations live inside the package block, before the first non-use item, and are source-first: `book { Book } :: use` (same dependency), `book as b { Book } :: use` (alias), or `post { Post } :: use "blog"` (trailing dependency key). Standard-library packages are explicit too: `list, map, utf8 :: use "std"`, with no `lt.toml` entry or lock entry. Package-level bindings use `UPPER_SNAKE_CASE`; procedures, fields, parameters, and locals use `snake_case`.

`lt.toml` starts empty and holds external dependencies. It can also set the default
output root used by `lt build` and `lt test`:

```toml
[build]
out = "out"

[dependencies]
```

## 2. Check and build

```sh
lt check src/
lt fmt src/
lt build -t ts src/money.lt --out out
lt build -t py src/money.lt --out out
lt build -t go src/money.lt --out out
```

`lt check` resolves imports and type-checks the graph. `lt fmt` writes the canonical form. `lt build` and `lt check` never write `lt.lock`; `lt add`, `lt remove`, and `lt update` do.

The build writes one host module per package:

```
out/ts/src/money.ts
out/py/gen/money.py
out/go/gen/money/money.go
```

Each target also gets its per-domain runtime modules and project metadata. C and Rust follow the same package rule; see [Backends](backends/index.md) for their layout.

## 3. Call it from the host language

### TypeScript

```ts
import { Price, formatPrice } from "./out/ts/src/money";

const total = formatPrice(new Price({ amount: 1250n, currency: "IDR" }));
console.log(total); // 12.50 IDR
```

`Decimal<2, I64>` uses a coefficient integer (`bigint` in TypeScript); `snake_case` becomes `camelCase`.

### Python

```python
from gen.money import Price, format_price

total = format_price(Price(amount=1250, currency="IDR"))
print(total)  # 12.50 IDR
```

Run it with `out/py` on `PYTHONPATH`.

### Go

```go
package main

import (
	"fmt"
	money "linguatungga/gen/money"
)

func main() {
	total := money.FormatPrice(money.Price{Amount: 1250, Currency: "IDR"})
	fmt.Println(total) // 12.50 IDR
}
```

Go gets one package directory per LT package. Put the generated `out/go` module on your module path, or copy the packages into your project.

## 4. Add a dependency

External code is declared in `lt.toml`, then imported by key:

```sh
lt add foo --git https://github.com/foo/bar --version "^1.2"
lt update --all
```

```toml
[dependencies]
foo = { git = "https://github.com/foo/bar", version = "^1.2" }
```

```lt
user { User } :: use "foo"
```

See [Packages and dependencies](package-manager.md).

## 5. Next

- Add tests with `name :: test { … }` (snake_case identifier, no string title), use `expect` from `std`, and run them with `lt test -t <target> … --run`.
- Read the [language guide](guide/README.md) for types, `match`, `Option`, `Result`, **Exposure**, and **Use declarations**, and the [standard library](stdlib.md) for explicit `std` packages.
- Use the [playground](/playground) to try a snippet without a local toolchain.
