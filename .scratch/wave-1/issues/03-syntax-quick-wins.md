# 03: Syntax quick wins — precedence, integer radix literals, trailing comma Use

**What to build:** Deliver three small syntax wins with canonical formatting and five-target proof: bitwise operators bind tighter than comparisons; integer literals accept `0x`/`0b`/`0o`; and `use { ... }` item lists accept a trailing comma.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Precedence low→high is `||`, `&&`, `== !=`, `< <= > >=`, `|`, `^`, `&`, `<< >>`, `+ -`, `* / %`, unary, postfix; match-arm `|` is unaffected.
- [ ] `0x`, `0b`, `0o` literals parse with underscores only between digits, case-insensitive hex digits, invalid-prefix/digit diagnostics, no octal leading-zero form, and existing contextual range/width and leading-minus behavior.
- [ ] Literal parsing is shared consistently by parser/checker/lowering/interpreter/verifier; formatter preserves source radix and emitters normalize numeric values.
- [ ] `use { a, b, }` is accepted; exposure audience lists keep their existing comma rules; formatter emits canonical one-line Use without trailing comma.
- [ ] Spec/grammar/docs and parser/formatter/conformance tests cover all three changes.
