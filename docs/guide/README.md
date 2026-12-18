# Language guide

This guide is task-oriented: it shows the shape of the language and the rules you need while writing a package. The normative description, including every edge case, is the [specification](../spec.md).

## The model

Lingua Tungga compiles **pure libraries**. There is no `main`, no IO, no exceptions as control flow, and no shared mutable state. The host language owns effects and wiring.

- **Values are immutable.** `:=` declares a mutable local variable; fields, parameters, and collection elements never are. `::` declares an immutable binding or definition.
- **Evaluation is eager and left to right.** `&&` and `||` short-circuit.
- **Nominal types.** Two structs with identical fields are different types. Identity is the pair `(package, name)`.
- **One package, one host module.** The package name, not the file name, determines the output module.

## Read next

- [Packages and files](packages.md) — package blocks, imports, visibility, naming.
- [Types](types.md) — primitives, collections, `Option`, `Result`, structs, enums, generics.
- [Declarations](declarations.md) — structs, enums, procedures, receivers, bindings, tests.
- [Expressions and statements](expressions.md) — `match`, loops, templates, tagged templates, JSX.
- [Errors](errors.md) — `?`, traps, and what must stay in the host language.
- [Tests](tests.md) — `test`, `expect`, and the conformance suite.

## A complete package

```lt
{{#include ../../playground/cases/functions/receiver.lt}}
```
