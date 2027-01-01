# 07: Container, numeric, and test helper additions

**What to build:** Add `dict.empty`, `set.is_subset`, `set.is_superset`, `set.symmetric_difference`, `int.abs`, and test-only `expect.contains`, with explicit interpreter/verification status, docs, and five-target conformance tests.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] `dict.empty() -> Dict<V>` infers its element type from context, matching `map.empty()`/`set.empty()`.
- [ ] `set.is_subset(a, b) -> Bool`, `set.is_superset(a, b) -> Bool`, and `set.symmetric_difference(a, b) -> Set<T>` behave deterministically with sorted sets.
- [ ] `int.abs(x)` works for every fixed-width integer type, returning `Ok(x)` for unsigned values and `Err(Overflow)` for signed minimum.
- [ ] `expect.contains(haystack, needle)` is valid only in tests, returns no result, and supports `List<T>` with `Eq`, `Utf8` substring, `Map`/`Dict` key presence, and `Set` membership; failures are deterministic.
- [ ] Helpers are registered in the Std catalog, checked, lowered/emitted on all five targets, and have explicit interpreter/verification support or documented unsupported status.
- [ ] Docs and conformance tests cover accepted/rejected cases across the five targets.
