# 13: Audit and fix lt-playground

**What to build:** Complete the read-only **Code audit** for `lt-playground` on the current tree, record its findings, and fix every accepted `blocker`/`should` with a regression test at an **Approved seam**.

**Blocked by:** 01

**Status:** ready-for-agent

- [ ] `cargo test -p lt-playground` is green before the audit starts.
- [ ] The audit report records rounds, reviewer model, findings/severity/evidence, and resolved/declined outcomes.
- [ ] Every accepted `blocker` and `should` has a named regression test at an **Approved seam** that fails before the fix and passes after it.
- [ ] Fixes are grouped per unit (urgent blockers may ship first), `cargo test -p lt-playground` is green, and affected **Conformance** is checked.
