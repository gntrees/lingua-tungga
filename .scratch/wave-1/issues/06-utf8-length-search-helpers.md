# 06: Utf8 length, search, and line helpers

**What to build:** Add `utf8.byte_len`, `utf8.utf16_len`, `utf8.find`, `utf8.lines`, and `utf8.repeat` to the `utf8` Std package with receiver sugar, explicit interpreter/verification status, docs, and five-target conformance coverage.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] `utf8.byte_len(s) -> U64` counts UTF-8 bytes; `utf8.utf16_len(s) -> U64` counts UTF-16 code units (astral scalar = 2); both count NUL and support receiver sugar.
- [ ] `utf8.find(s, needle) -> Option<U64>` returns the first scalar-value index; empty needle → `Some(0)`; not found → `None`.
- [ ] `utf8.lines(s) -> List<Utf8>` splits on LF, strips one trailing CR per line, drops a trailing empty element when input ends with LF, and maps empty input to `[]`.
- [ ] `utf8.repeat(s, n: U64) -> Utf8` repeats `n` times; `n = 0` gives empty.
- [ ] All helpers are registered in the Std catalog, type-checked, lowered/emitted on all five targets, and have explicit interpreter/verification support or documented unsupported status.
- [ ] Docs and conformance tests cover all five targets, including malformed/unsupported paths for tooling.
