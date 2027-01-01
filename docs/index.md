# Lingua Tungga

One source for pure logic and data models that behave **identically** in TypeScript, Python, Go, C, and Rust.

```lt
money :: package {
  Price :: struct {
    amount: Decimal<2, I64>
    currency: Utf8
  }

  format :: (p: Price) -> Utf8 {
    `${p.amount} ${p.currency}`
  }

  expose { Price, format }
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

- **One behavior.** Checked fixed-width integer and `Decimal<S, W>` arithmetic, comparison, display, and JSON follow one specification in every target.
- **Ordinary output.** TypeScript, Python, Go, C, and Rust get ordinary modules, packages, headers, or crates with native host containers where the target has them. You import them like code you wrote.
- **Explicit std packages.** Bind library packages from the built-in `std` dependency with **Use declarations** (`list, map, utf8 :: use "std"`); canonical qualified calls (`utf8.len`, `list.map`, `bytes.from_utf8`) and receiver sugar (gated on using the receiver's home package) lower to the same builtin, including `Bytes` for raw binary data.
- **No drift.** The conformance suite runs the same `.lt` tests against all five targets.
- **Jai-style declarations.** Packages are `name :: package { ... }`, items are name-first with `::` and contract modifiers after it (`Name :: api ...`), visibility is a trailing `expose` block (public or qualified by audience), `:=` declares mutable locals, and `=` is assignment only.
- **Native packages and plugins.** A package may be declared `name :: native { ... }` as an interface-only contract; root-configured subprocess providers supply per-target implementations while the compiler keeps types, names, and `api` boundaries.
- **Verification.** `lt verify` checks contracts, explicit-state models, SMT obligations, and refinements on real `.lt` source; ghost specifications are erased from the generated libraries.

## Status

Experimental. There is no compatibility promise before 1.0; the language specification is versioned, and the compiler tracks it.

| | |
|---|---|
| Phase | 0.20.x — v6 Exposure/Use syntax, Project profiles, explicit `std` packages, native packages, verification, `lt run`/`lt call`, and `api abi` C ABI v1 |
| Language | `.lt` |
| Compiler | Rust, binary `lt` |
| Targets | TypeScript, Python, Go, C, Rust |
| Conformance | 100% in all five targets |
| Verification | `lt verify` — contracts, models, SMT, refinements |
| License | MIT |

## Where to go next

- [Install](install.md) the compiler.
- Build [your first project](getting-started.md).
- Read the [language guide](guide/README.md) or the normative [specification](spec.md).
- Try the [playground](/playground) without installing anything.
