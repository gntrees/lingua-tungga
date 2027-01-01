# 03: Align newline continuation rules

**What to build:** Permit `.` and `?` postfix continuation across lines as the spec's documented rule, and reject a newline immediately after `::`, `:=`, or `=` in local, destructuring, package-binding, and assignment contexts.

**Blocked by:** None (can start immediately)

**Status:** resolved

- [x] `lt check` accepts a multiline postfix `.` chain and a multiline `?` expression.
- [x] `lt check` rejects a binding, destructuring declaration, package binding, or assignment whose value begins on the next line after `::`, `:=`, or `=`.
- [x] `docs/spec.md` and expression guides state that `.`/`?` may continue at the start of a line and that binding/assignment values start on the operator's line.
- [x] Existing method-chain coverage remains green; new behavior tests fail before the change and pass after at the CLI seam.
