# Your first project

This page builds one package and imports it from TypeScript, Python, and Go. It takes a few minutes and needs no test runner.

## 1. Write a package

Create `src/money.lt`:

```lt
package money {
  export struct Price {
    amount: Int
    currency: Str
  }

  export fn format_price(p: Price) -> Str {
    `${p.amount / 100}.${p.amount % 100} ${p.currency}`
  }

  export fn add(a: Price, b: Price) -> Price {
    Price(amount: a.amount + b.amount, currency: a.currency)
  }
}
```

Rules that matter here:

- A `package` wraps every declaration. One file may contain more than one package block.
- Fields are named at construction: `Price(amount: 1250, currency: "IDR")`.
- `format_price` is a receiver function because its first parameter is a struct. `p.format_price()` is the same call.
- `export` makes a declaration part of the package API. Without it, the declaration is private.

## 2. Check and build

```sh
lt check src/money.lt
lt fmt src/money.lt
lt build -t ts src/money.lt --out out
lt build -t py src/money.lt --out out
lt build -t go src/money.lt --out out
```

`lt check` resolves imports and type-checks the whole graph. `lt fmt` writes the canonical form.

The build writes one host module per package:

```
out/ts/src/money.ts
out/py/gen/money.py
out/go/gen/money/money.go
```

Each target also gets its inline runtime and project metadata. See [Backends](backends/index.md) for the exact layout.

## 3. Call it from the host language

### TypeScript

```ts
import { Price, formatPrice } from "./out/ts/src/money";

const total = formatPrice(new Price({ amount: 1250n, currency: "IDR" }));
console.log(total); // 12.50 IDR
```

`Int` maps to `bigint`; `snake_case` becomes `camelCase`.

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

## 4. Next

- Add tests with `test "…" { … }` and run them with `lt test -t <target> … --run`.
- Read the [language guide](guide/README.md) for types, `match`, `Option`, `Result`, and imports.
- Use the [playground](playground.md) to try a snippet without a local toolchain.
