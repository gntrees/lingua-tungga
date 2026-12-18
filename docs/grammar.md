# Grammar

The formal grammar is [`grammar.ebnf`](grammar.ebnf). It covers the lexical layer and the surface syntax of the current language (spec v3.0 with Jai-style declarations).

```ebnf
{{#include grammar.ebnf}}
```

The grammar describes syntax only. Type checking, naming rules, exhaustiveness, visibility, and import resolution are specified in the [language specification](spec.md).
