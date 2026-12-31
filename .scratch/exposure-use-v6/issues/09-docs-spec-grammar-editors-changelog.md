# 09: Update docs, v6 spec, formal grammar, editors, and changelog

**What to build:** Public language documentation and tooling grammars describe v6 consistently: the specification and formal grammar, README and guide pages, playground/site corpus assets, tree-sitter and editor grammars, and the changelog all use **Exposure**, **Use declaration**, RHS contract modifiers, and the v6 keyword lifecycle.

**Blocked by:** 08 — Contract old syntax and free `import`/`export`

**Status:** ready-for-agent

- [ ] Specification is updated to v6 with Exposure, qualified Audience rules, no-widening Re-exposure, Use declarations, RHS contract modifiers, keyword lifecycle, and migration diagnostics.
- [ ] Formal grammar matches the final parser for packages, use declarations, exposure clauses, RHS `api`/`abi`, and soft/contextual keyword rules.
- [ ] README and guide/docs examples use v6 syntax and compile/check with the current compiler.
- [ ] Editor/tree-sitter grammars and related fixtures/tests highlight and parse v6 keywords and syntax.
- [ ] Playground/site assets or corpus reflect v6 syntax without stale v5 examples.
- [ ] Changelog records the breaking v6 syntax/visibility cut and migration-relevant diagnostics.
- [ ] Relevant docs checks/builds are green.
