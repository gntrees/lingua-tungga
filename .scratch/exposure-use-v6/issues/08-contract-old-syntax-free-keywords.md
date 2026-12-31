# 08: Contract old syntax and free `import`/`export`

**What to build:** The compiler accepts only v6 syntax. `import` and `export` are ordinary identifiers, old v5 forms are rejected with targeted migration diagnostics, and there is no dual grammar or auto-migrator. `expose`, `use`, `api`, and `abi` remain active keywords; `to` stays contextual; `from` stays an ordinary identifier.

**Blocked by:** 05 — Migrate `.lt` corpus; 06 — Migrate frontend/CLI/verify tests; 07 — Migrate emitter/interp/playground tests

**Status:** ready-for-agent

- [ ] Prefix `export`, prefix `api`/`abi`, `:: import`, `::{import}` item export, and other old v5 spellings are compile errors with diagnostics naming the v6 replacement.
- [ ] `import` and `export` can be used as ordinary identifiers where identifier rules allow, including declarations/fields/parameters/expressions.
- [ ] `expose`/`use`/`api`/`abi` active-keyword behavior and `to` contextual behavior are enforced; `from` remains unaffected.
- [ ] Formatter only emits v6 canonical syntax and is idempotent on all repository `.lt` files.
- [ ] No transitional dual-grammar path remains.
- [ ] Full workspace tests and five-target conformance are green.
