# 06: Audit and fix lt-interp

**What to build:** Complete the read-only **Code audit** for `lt-interp` on the current tree after its direct seam suite lands, record its findings, and fix every accepted `blocker`/`should` with a regression test at an **Approved seam**.

**Blocked by:** 01, 02

**Status:** resolved

- [x] `cargo test -p lt-interp` is green before the audit starts.
- [x] The audit report records rounds, reviewer model, findings/severity/evidence, and resolved/declined outcomes.
- [x] Every accepted `blocker` and `should` has a named regression test at an **Approved seam** that fails before the fix and passes after it.
- [x] Fixes are grouped per unit (urgent blockers may ship first), `cargo test -p lt-interp` is green, and affected **Conformance** is checked.
