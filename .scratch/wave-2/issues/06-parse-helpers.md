# 06: Wider parse helpers

**What to build:** Contextual `utf8.parse(s) -> Option<T>` for every fixed-width integer type plus `utf8.parse_bool(s) -> Option<Bool>`, keeping `utf8.parse_int(s) -> Option<I64>` and `utf8.parse_decimal` contracts intact and portable across all five **Target**s and the interpreter.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] `utf8.parse(s)` infers the target fixed-width integer type from context and returns `None` when the input is malformed or out of range; a missing or non-integer context produces a clear compile diagnostic.
- [ ] Integer parsing trims ASCII whitespace (space, tab, LF, CR), accepts optional `+`/`-` for signed types, accepts optional `+` but rejects `-` (including `-0`) for unsigned types, allows ASCII digits only, rejects underscores and leading zeros per existing rules, and handles `-0`/leading zeros per documented rules.
- [ ] `utf8.parse_bool(s)` trims ASCII whitespace and accepts exactly lowercase `true` or `false`; everything else is `None`.
- [ ] Existing `utf8.parse_int` (`Option<I64>`) and strict no-surrounding-whitespace `utf8.parse_decimal` remain unchanged.
- [ ] Helpers require the `utf8` Use declaration, support receiver sugar, and have explicit interpreter and verification support status (full verification harness support lands in ticket 09).
- [ ] Behavior is identical across all five Targets and the interpreter; conformance, crate/CLI tests, and spec/stdlib docs cover the rules.
