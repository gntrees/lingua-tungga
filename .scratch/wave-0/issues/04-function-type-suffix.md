# 04: Support grouped function-type suffixes

**What to build:** Parse and format `((A) -> B)[N]` for fixed arrays of thin function pointers and `((A) -> B)?` as optional sugar, accepting them in `api` positions and rejecting the optional form outside `api` with a clear diagnostic.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] `lt check` accepts `((A) -> B)[N]` in an `api` position and the type behaves as an array of function pointers.
- [ ] `lt check` accepts `((A) -> B)?` in an `api` position as the nullable function pointer form.
- [ ] `lt check` rejects `((A) -> B)?` outside an `api` position with the existing function-type optional diagnostic.
- [ ] `((A) -> B)[N]` and `((A) -> B)?` format round-trip and re-parse correctly.
- [ ] `docs/spec.md`, `docs/grammar.ebnf`, and the guide's function-pointer section document the syntax.
- [ ] New behavior tests fail before the change and pass after at the CLI/public API seams.
