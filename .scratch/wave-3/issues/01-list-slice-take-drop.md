# 01: List slice, take, and drop helpers

**What to build:** `list.slice(xs, start, end)`, `list.take(xs, n)`, and
`list.drop(xs, n)` work end to end in the `list` Std package with receiver
sugar and Use-declaration gating. `slice` takes `U64` indices, clamps both to
the list length, and returns an empty list when `start > end`; `take`/`drop`
take `U64` and clamp to the list length. Behavior is identical across all five
Targets, the shared interpreter, and the verification helper catalog.

**Blocked by:** None (can start immediately)

**Write scope:** `crates/lt-hir`, `crates/lt-ir`, `crates/lt-emit-ts`,
`crates/lt-emit-py`, `crates/lt-emit-go`, `crates/lt-emit-c`,
`crates/lt-emit-rs`, `crates/lt-interp`, `crates/lt-verify`, `runtimes/*`,
`tests/conformance`.

**Status:** ready-for-agent

- [ ] `list.slice`, `list.take`, and `list.drop` type-check with `U64` arguments, support receiver sugar, and require the `list` Std package through a Use declaration.
- [ ] All five Targets emit and run the helpers with identical clamping, empty, and ordering behavior, returning fresh lists.
- [ ] The shared interpreter and verification support catalog recognize and evaluate all three helpers consistently.
- [ ] A new conformance suite covers normal and edge cases (`start`/`end`/`n` beyond length, reversed slice bounds, zero, empty list) through all five Targets, and interpreter/verifier support tests cover the new helpers at the approved seams.
- [ ] Wrong arity and non-`U64` argument diagnostics are covered by tests.
