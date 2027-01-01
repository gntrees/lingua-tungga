# 10: Wave 2 docs, changelog, and full-gate sweep

**What to build:** Reconcile the published language and standard-library surface across spec, grammar, stdlib docs, CLI docs, guides, editors/playground examples if affected, and `CHANGELOG.md`; then run the full repository gate and fix integration drift.

**Blocked by:** 01, 02, 03, 04, 05, 06, 07, 08, 09

**Status:** ready-for-agent

- [ ] Spec, grammar, stdlib docs, CLI docs, and guides describe every accepted Wave 2 behavior: Type alias, literal patterns, comparison auto-propagation, hex/base64, combinators, parse helpers, expect predicates, host-only interpreter/config surface, and verification helper status.
- [ ] `GLOSSARY.md` includes **Type alias** and ADR-0011 records transparent, erased type aliases.
- [ ] `CHANGELOG.md` has an `## Unreleased` entry covering Wave 2 changes.
- [ ] Playground/editor/test fixtures compile and format with the new syntax and no stale examples remain.
- [ ] Five-target conformance and workspace tests pass, including the new edge cases.
- [ ] `./scripts/check.sh --full` passes or its exact remaining blocker is reported without papering over it.
