# 07: Extra expect predicates

**What to build:** `expect.some(Option<T>)`, `expect.none(Option<T>)`, `expect.ok(Result<T, E>)`, and `expect.err(Result<T, E>)` inside `test` bodies, with deterministic failure messages and identical behavior across all five **Target** test runners and interpreter/test tooling.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] The four predicates are accepted only inside `test` bodies; use outside tests is a compile error.
- [ ] `expect.some`/`expect.none` pass/fail on the matching `Option` shape and `expect.ok`/`expect.err` pass/fail on the matching `Result` shape.
- [ ] Failures report deterministic messages that include the observed value.
- [ ] No other `expect` predicates are added; helpers require the `expect` Use declaration.
- [ ] Behavior is identical across all five Targets and interpreter/test tooling; conformance, crate/CLI tests, and spec/stdlib docs cover it.
