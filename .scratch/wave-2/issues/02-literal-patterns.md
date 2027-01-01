# 02: Literal patterns in match

**What to build:** `match` accepts literal patterns for `Bool`, fixed-width integers (including negative literals), `Decimal`, `Utf8`, and `Bytes`, with contextual typing, compile-time exhaustiveness rules, duplicate diagnostics, and identical matching on all five Targets, the interpreter, and verifier evaluation.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Literal patterns parse and format for `Bool`, fixed-width integers (leading `-` folded into the literal), `Decimal`, `Utf8` strings, and `Bytes` literals.
- [ ] Literal patterns are contextually typed by the scrutinee type and enforce the same range and shape rules as expression literals; mismatches and out-of-range literals are compile errors.
- [ ] Exhaustiveness stays compile-time and trap-free: a complete `true`/`false` pair may close a Bool match; every other literal kind never closes exhaustiveness and requires a catch-all (`_`) or irrefutable arm.
- [ ] Guarded arms still do not count toward exhaustiveness; `|` alternatives keep the existing same-bindings rule.
- [ ] Duplicate or redundant literal arms are compile errors; no range patterns are added.
- [ ] Matching behavior is identical across the five Targets, the interpreter, and verifier evaluation; spec, grammar, guides, and conformance/crate tests cover it at the approved seams.
