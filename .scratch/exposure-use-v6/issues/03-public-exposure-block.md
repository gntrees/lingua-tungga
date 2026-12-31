# 03: Public Exposure block as the single visibility source

**What to build:** Authors can declare a **Public exposure** block `expose { ... }` after all non-exposure items at the end of a **Package** or native package. The block is the single source of truth for visibility of local declarations and for public **Re-exposure** of imported local bindings, replacing inline `export` for new syntax. Invalid exposure lists are rejected and `lt fmt` renders the canonical block with canonical ordering.

**Blocked by:** 02 — Use declarations (`spec, spec :: use ["key"]`)

**Status:** resolved

- [x] `expose { Name, ... }` at the end of a package marks only the listed local items as publicly exposed; unlisted items stay private.
- [x] Imported local bindings (including aliases created by `use`) can be listed for public **Re-exposure** without changing nominal identity or the **Originating package**.
- [x] Exposure clauses are rejected before non-exposure items or outside package/native blocks.
- [x] Empty lists, wildcard entries, alias syntax inside the block, duplicate names across clauses, tests, and package qualifiers are rejected with clear diagnostics.
- [x] Comments inside item lists are rejected; comments before clauses and before the closing brace remain allowed.
- [x] `lt fmt` emits public exposure first, sorts items alphabetically, applies standard multiline/trailing-comma behavior, and is idempotent.
- [x] Existing inline `export` remains temporarily accepted; using both inline and block visibility for one package fails clearly until the final contract ticket removes inline syntax.
- [x] CLI end-to-end tests cover public exposure, private rejection, re-exposure, edge-case diagnostics, and formatting.
