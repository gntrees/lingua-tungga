# 01: Portable helper contracts and parity

**What to build:** Make existing `utf8` helpers follow one portable contract on all five targets, the interpreter, and verification harnesses: `trim`/`parse_int` trim only ASCII whitespace, `parse_decimal` rejects surrounding whitespace, `lower`/`upper` are ASCII-only, and `trim_indent` implements the canonical Unicode White_Space rule. Keep `parse_decimal`'s interpreter/verification status explicit and documented rather than silently divergent.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] `utf8.trim` and `utf8.parse_int` trim only space, tab, LF, and CR in every target, interpreter, and verification harness.
- [ ] `utf8.parse_int` accepts optional `+`/`-`, ASCII digits only, no underscores, leading zeros/`-0`, and rejects malformed or out-of-range input.
- [ ] `utf8.parse_decimal` rejects surrounding whitespace consistently and its documented grammar matches behavior.
- [ ] `utf8.lower` and `utf8.upper` map only ASCII A-Z/a-z and leave non-ASCII values unchanged in every target and harness.
- [ ] `utf8.trim_indent` follows the canonical Unicode White_Space edge-case rule across all runtimes and verification harnesses (`tests/verify.rs` expectations match runtime behavior).
- [ ] `utf8.parse_decimal` remains explicitly unsupported in the pure interpreter/verification value model with a clear documented status.
- [ ] Conformance/verification edge tests cover NUL, non-ASCII digits, Unicode whitespace, signs, `-0`, overflow, and non-ASCII casing.
- [ ] ADR-0010 is committed and the relevant docs reflect the portable helper contract.
