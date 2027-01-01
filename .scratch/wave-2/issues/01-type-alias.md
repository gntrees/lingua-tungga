# 01: Type alias declarations

**What to build:** A **Type alias** is a transparent, non-nominal package-level declaration `Name [<Generics>] :: Type` that names another type (including generic aliases), works through normal **Exposure**/**Re-exposure**, expands in **Api** manifests and all five **Target**s, and preserves the alias name in source tooling.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] `Name [<Generics>] :: Type` parses and formats canonically, follows type naming rules, and is distinct from Use declaration aliases and destructuring aliases.
- [ ] Alias and underlying type are identical for checking, equality, ordering, and values; generic aliases check explicit arity.
- [ ] Direct and indirect alias cycles, including cycles across imported packages, are compile errors with clear diagnostics.
- [ ] Aliases follow normal Exposure/Re-exposure rules; `api` and `api abi` modifiers on a Type alias are rejected with a clear diagnostic.
- [ ] `lt api` manifests and generated output on all five Targets expand aliases to the underlying type with no new nominal or runtime artifact.
- [ ] LSP hover, definition, and rename preserve the alias name and link to its declaration.
- [ ] Spec, grammar, guides, and public crate/CLI/conformance tests cover the behavior at the approved seams.
