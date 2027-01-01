# 04: Hex and base64 Std packages

**What to build:** Explicit **Std package**s `hex` and `base64` expose `encode(Bytes) -> Utf8` and `decode(Utf8) -> Option<Bytes>` with strict, portable rules across all five **Target**s and the pure interpreter.

**Blocked by:** None (can start immediately)

**Status:** resolved

- [x] `hex.encode` emits lowercase hex text; `hex.decode` accepts lowercase and uppercase digits, returns `Some(empty)` for empty input, and returns `None` for odd length, invalid characters, whitespace, or `0x`/`0X` prefixes.
- [x] `base64.encode` uses the standard RFC 4648 alphabet (`A-Za-z0-9+/`) with canonical `=` padding; `base64.decode` is strict (requires valid padding, rejects whitespace, URL-safe characters, extra padding, and non-zero trailing padding bits) and returns `None` on invalid input.
- [x] Both packages require their Use declarations, are registered in the Std catalog, and have explicit interpreter and verification support status (ticket 09 classifies `hex`/`base64` as host-only: supported in the shared verifier IR interpreter and explicit `unknown: unsupported-construct` in target-generated harnesses). `Bytes.encode()`/`Utf8.decode()` receiver sugar resolves to `hex` or `base64` only when exactly one of those packages is used in the current package (package aliases and item lists count): using both is an ambiguity compile error, using neither is a missing-use/no-method compile error, and explicit qualified calls remain available.
- [x] Behavior is identical across all five Targets and the interpreter; conformance, CLI/crate tests, and spec/stdlib docs cover the rules.
