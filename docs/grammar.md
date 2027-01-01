# Grammar

The formal grammar is [`grammar.ebnf`](grammar.ebnf). It covers the lexical layer and the
surface syntax of the current specification (v6.0 Exposure, Use declarations, and RHS
contract modifiers): fixed-width integer and text type names, built-in `Decimal<S[,W]>`
syntax, bitwise/shift operators and precedence, name-first declarations with `api`/`abi`
and procedure boundary modes after `::`, trailing `expose { ... } [to ...]` clauses with
public and qualified **Exposure**, source-first **Use declarations** with explicit `std`
packages, `name :: native { ... }` package blocks, and the ghost verification forms
accepted by `lt verify`. `expose`, `use`, `api`, and `abi` are active keywords; `to` is
contextual only in exposure clauses, `as` in alias positions, and `from`, `import`, and
`export` are ordinary identifiers.

```ebnf
{{#include grammar.ebnf}}
```

The grammar describes syntax only. Type checking, naming rules, exhaustiveness, visibility
and **Exposure** rules, boundary conversion rules, and resolution of **Use declarations**
are specified in the [language specification](spec.md); verification obligations and
receipts are specified in
[`../engineering/archive/formal-verification-design.md`](../engineering/archive/formal-verification-design.md)
and [cli.md](cli.md).
