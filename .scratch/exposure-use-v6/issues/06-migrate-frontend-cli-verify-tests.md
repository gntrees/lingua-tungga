# 06: Migrate frontend, CLI, and verification test sources to v6

**What to build:** Embedded LT source strings and expected formatted/diagnostic text in frontend, checker, CLI, packaging, and verification test suites use v6 syntax while preserving each test's observable intent. Structure-coupled tests touched by this migration move toward the CLI/public-behavior seam where feasible.

**Blocked by:** 01 — RHS contract modifiers; 02 — Use declarations; 03 — Public Exposure block; 04 — Qualified Exposure and re-exposure

**Status:** ready-for-agent

- [ ] Frontend/syntax parser and formatter test sources use v6 syntax and assert canonical v6 output.
- [ ] HIR checker, loader, dependency, and verification test sources use v6 syntax for imports, exposure, and contract modifiers.
- [ ] CLI, API-surface, boundary-mode, handle, native-package, and ABI test sources use v6 syntax.
- [ ] Packaging/migration tests expect v6 `use` output and v6 source forms.
- [ ] Tests that explicitly verify freed keywords or old-syntax behavior are preserved or adjusted only to match the transitional/final contract rules.
- [ ] Affected crate test suites and CLI tests pass.
