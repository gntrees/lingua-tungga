# 02: List flat_map, unique, min, and max helpers

**What to build:** `list.flat_map(xs, f)`, `list.unique(xs)`, `list.min(xs)`,
and `list.max(xs)` work end to end in the `list` Std package with receiver
sugar and Use-declaration gating. `flat_map` takes `f: (T) -> List<U>` and
preserves input and produced-list order; `unique` requires `Eq` and keeps the
first occurrence in original order; `min`/`max` require `Ord`, return `None`
for an empty list, and return the first occurrence on ties. Behavior is
identical across all five Targets, the shared interpreter, and the verification
helper catalog.

**Blocked by:** 01 (List slice, take, and drop helpers — same shared list-helper
surface and sequential lane)

**Write scope:** `crates/lt-hir`, `crates/lt-ir`, `crates/lt-emit-ts`,
`crates/lt-emit-py`, `crates/lt-emit-go`, `crates/lt-emit-c`,
`crates/lt-emit-rs`, `crates/lt-interp`, `crates/lt-verify`, `runtimes/*`,
`tests/conformance`.

**Status:** ready-for-agent

- [ ] `list.flat_map` type-checks the lambda as `(T) -> List<U>`, preserves order, and handles empty input and empty produced lists on all five Targets and the interpreter/verifier.
- [ ] `list.unique` requires `Eq`, preserves first-occurrence order, and rejects function-containing or handle values with a compile-time diagnostic.
- [ ] `list.min` and `list.max` require `Ord`, return `None` for empty lists, and return the first occurrence on ties on all five Targets and the interpreter/verifier.
- [ ] Conformance coverage exercises all four helpers and their edge cases through all five Targets, and interpreter/verifier support tests cover the new helpers at the approved seams.
- [ ] Wrong arity, wrong lambda shape, and missing `Eq`/`Ord` diagnostics are covered by tests.
