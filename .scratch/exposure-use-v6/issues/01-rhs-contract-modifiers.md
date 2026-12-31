# 01: RHS contract modifiers (`api`/`abi`)

**What to build:** Authors can write name-first contract declarations with `api` and `abi` immediately after `::`, including per-procedure boundary modes, for every declaration form that supports `api`. `lt check` accepts the new forms and rejects invalid combinations, and `lt fmt` renders them canonically. The old prefix forms remain temporarily accepted so the existing suite stays green until the final v6 contract ticket.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] `Name [<Generics>] :: api <RHS>` works for structs, enums, handles, procedures, refinements, and verification models.
- [ ] `Name [<Generics>] :: api abi <RHS>` works only with `api` before `abi`; invalid `abi` placement/combinations remain compile errors.
- [ ] `Name :: api(convert) ...` and `Name :: api(trap) ...` remain valid procedure-only boundary modes.
- [ ] `api` remains invalid on bindings, tests, and dependency declarations.
- [ ] Contract flags behave identically to the previous prefix spelling for checking and emission, including handles, ABI, and boundary modes.
- [ ] `lt fmt` emits the canonical RHS placement and is idempotent.
- [ ] CLI end-to-end tests cover accepted forms, canonical formatting, and invalid-combination diagnostics.
