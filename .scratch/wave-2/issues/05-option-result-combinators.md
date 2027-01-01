# 05: Option and Result combinators

**What to build:** Five combinators in the existing `option` and `result` packages: `option.ok_or`, `option.filter`, `option.or_else`, `result.or_else`, and `result.unwrap_or_else`, with closure-based lazy fallbacks and identical behavior across all five **Target**s and the interpreter.

**Blocked by:** None (can start immediately)

**Status:** resolved

- [x] `option.ok_or(o, err) -> Result<T, E>` maps `Some(v)` to `Ok(v)` and `None` to `Err(err)` with an eager error value.
- [x] `option.filter(o, pred)` maps `Some(v)` to `Some(v)` only when `pred(v)` is true, otherwise `None`, and leaves `None` as `None`.
- [x] `option.or_else(o, f)` with `f: () -> Option<T>` and `result.or_else(r, f)` with `f: (E) -> Result<T, F>` evaluate their closures only when needed.
- [x] `result.unwrap_or_else(r, f)` with `f: (E) -> T` returns the `Ok` value or computes the fallback from the `Err` value.
- [x] No additional combinators are added; helpers require their Use declarations, support receiver sugar, and have explicit interpreter and verification support status (full verification harness support lands in ticket 09).
- [x] Behavior is identical across all five Targets and the interpreter; conformance, crate/CLI tests, and spec/stdlib docs cover it.
