# Lingua Tungga

One source for pure logic and data models that behave **identically** in TypeScript, Python, Go, C, and Rust.

```lt
money :: package {
  export Price :: struct {
    amount: Int
    currency: Str
  }

  export format :: (p: Price) -> Result<Str, NumError> {
    whole :: (p.amount / 100)?
    cents :: (p.amount % 100)?
    Ok(`${whole}.${cents} ${p.currency}`)
  }
}
```

The same file compiles to five ordinary libraries. There is no runtime to install, no interop layer, and no generated code to edit:

```sh
lt build -t ts src/money.lt   # -> out/ts
lt build -t py src/money.lt   # -> out/py
lt build -t go src/money.lt   # -> out/go
lt build -t c  src/money.lt   # -> out/c
lt build -t rs src/money.lt   # -> out/rs
```

## What it is for

Lingua Tungga owns the part of a program that must agree everywhere: business rules, validation, money arithmetic, data models, and algorithms. It deliberately has **no** entry point, no UI, no IO, and no concurrency. The host language keeps those.

- **One behavior.** Checked `Int`/`Decimal` arithmetic, comparison, display, and JSON follow one specification in every target.
- **Ordinary output.** TypeScript, Python, Go, C, and Rust get ordinary modules, packages, headers, or crates with native host containers where the target has them. You import them like code you wrote.
- **One stdlib spelling.** Canonical type-scoped calls (`str.len`, `list.map`, `bytes.from_str`) and receiver sugar lower to the same builtin, including `Bytes` for raw binary data.
- **No drift.** The conformance suite runs the same `.lt` tests against all five targets.
- **Jai-style declarations.** Packages are `name :: package { ... }`, items are name-first with `::`, `:=` declares mutable locals, and `=` is assignment only.

## Status

Experimental. There is no compatibility promise before 1.0; the language specification is versioned, and the compiler tracks it.

| | |
|---|---|
| Phase | 0.17.x — exact Decimal and checked numeric Result |
| Language | `.lt` |
| Compiler | Rust, binary `lt` |
| Targets | TypeScript, Python, Go, C, Rust |
| Conformance | 100% in all five targets |
| License | MIT |

## Where to go next

- [Install](install.md) the compiler.
- Build [your first project](getting-started.md).
- Read the [language guide](guide/README.md) or the normative [specification](spec.md).
- Try the [playground](/playground) without installing anything.
