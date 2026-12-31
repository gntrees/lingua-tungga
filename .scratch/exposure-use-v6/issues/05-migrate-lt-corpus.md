# 05: Migrate the `.lt` corpus to v6 syntax

**What to build:** All LT source files in the repository—conformance suites, playground cases, fixtures, and examples—use the v6 spelling: name-first RHS `api`/`abi`, `spec :: use`, and trailing `expose` blocks. The existing five-target behavior remains identical.

**Blocked by:** 01 — RHS contract modifiers; 02 — Use declarations; 03 — Public Exposure block; 04 — Qualified Exposure and re-exposure

**Status:** resolved

- [x] Every repository `.lt` source uses RHS `api`/`abi` placement; no old prefix contract modifiers remain.
- [x] Every repository `.lt` source uses `use` declarations; no old `import` keyword remains.
- [x] Every repository `.lt` source expresses visibility through trailing `expose` blocks (including re-exposure); no inline `export` remains.
- [x] Existing conformance expectations and fixture semantics are preserved; no test is weakened or deleted to pass migration.
- [x] CLI/conformance checks remain green after the corpus migration.
