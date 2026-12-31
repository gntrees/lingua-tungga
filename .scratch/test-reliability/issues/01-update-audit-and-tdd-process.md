# 01: Update audit and TDD process docs

**What to build:** The repository process docs describe the 14-unit **Code audit** roster in the agreed risk order, require every accepted `blocker`/`should` finding to leave a regression test at an **Approved seam**, and record the lightweight TDD evidence expected in behaviour-change PRs without adding a new CI gate.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] The audit guide lists all 14 units in the agreed risk order and the regression-test rule for accepted `blocker`/`should` findings.
- [ ] The TDD/review docs or PR template record that behaviour changes name the **Approved seam** and test path/name, and that review verifies the test would fail without the production change.
- [ ] No new CI gate or coverage threshold is introduced.
- [ ] Documentation checks pass, and the updated docs reference the existing ADR/glossary vocabulary.
