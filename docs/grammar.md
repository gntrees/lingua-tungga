# Grammar

The formal grammar is [`grammar.ebnf`](grammar.ebnf). It covers the lexical layer and the
surface syntax of the current specification (v5.0 low-level types on the Jai-style
declaration syntax): fixed-width integer and text type names, built-in `Decimal<S[,W]>`
syntax, bitwise/shift operators and precedence, `api(convert)`/`api(trap)` procedure
modifiers, the `api abi` self-contained C ABI v1 refinement (`abi` is an active
keyword; only `api abi` is accepted, never bare `export abi`), `name :: native { ... }`
package blocks, source-first import v5 syntax with explicit `std` packages, and the ghost
verification forms accepted by `lt verify`.

```ebnf
{{#include grammar.ebnf}}
```

The grammar describes syntax only. Type checking, naming rules, exhaustiveness, visibility,
boundary conversion rules, and import resolution are specified in the [language
specification](spec.md); verification obligations and receipts are specified in
[`../engineering/archive/formal-verification-design.md`](../engineering/archive/formal-verification-design.md)
and [cli.md](cli.md).
