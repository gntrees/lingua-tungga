# 05: Nested struct destructuring

**What to build:** Support recursive nested struct destructuring that mirrors match struct patterns, in both immutable `::` and mutable `:=` forms. The source expression must be evaluated once, leaf aliases use `as`, and nested patterns use explicit type paths.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] `Outer { inner: Inner { x as ox }, y } :: v` and its `:=` form parse and type-check, including deeper nesting and shorthand leaves.
- [ ] Source expression evaluation happens exactly once through lowering's temporary binding.
- [ ] `:=` makes all leaf bindings mutable; immutable form rejects assignment to leaves.
- [ ] Missing fields, type mismatches, duplicate fields, and duplicate local bindings produce clear diagnostics.
- [ ] Formatter prints canonical nested destructuring and round-trips idempotently.
- [ ] Conformance and parser/checker tests cover nested immutable/mutable cases and failures; list/tuple/parameter/assignment destructuring remains rejected.
