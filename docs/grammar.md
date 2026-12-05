# Grammar

The formal grammar is [`grammar.ebnf`](grammar.ebnf). It covers the lexical layer and the surface syntax of v2.

```ebnf
{{#include grammar.ebnf}}
```

The grammar describes syntax only. Type checking, naming rules, exhaustiveness, visibility, and import resolution are specified in the [language specification](spec.md).
