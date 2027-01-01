# 08: Wave 1 docs, changelog, and full-gate sweep

**What to build:** Reconcile the published language and standard-library surface across spec, grammar, stdlib docs, guides, editors/playground examples if affected, and `CHANGELOG.md`; then run the full repository gate and fix integration drift.

**Blocked by:** 01, 02, 03, 04, 05, 06, 07

**Status:** ready-for-agent

- [ ] Spec, grammar, stdlib docs, and guides describe every accepted Wave 1 syntax/helper behavior and the updated portable helper contracts.
- [ ] `CHANGELOG.md` has an `## Unreleased` entry covering Wave 1 changes.
- [ ] Playground/editor/test fixtures compile and format with the new syntax and no stale examples remain.
- [ ] Five-target conformance and workspace tests pass, including the new edge cases.
- [ ] `./scripts/check.sh --full` passes or its exact remaining blocker is reported without papering over it.
