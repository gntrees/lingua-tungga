# 04: Bytes literal `b"..."`

**What to build:** Add a core `b"..."` literal producing `Bytes` without a Use declaration. It accepts printable ASCII and `\\`, `\"`, `\n`, `\r`, `\t`, `\xHH`, rejects raw non-ASCII/`\u{...}`/other escapes, formats idempotently to one canonical spelling, and emits the existing `Bytes` representation on all five targets.

**Blocked by:** None (can start immediately)

**Status:** resolved

- [x] `b"..."` is accepted wherever an expression is allowed and has type `Bytes` without importing `bytes`.
- [x] Raw non-ASCII, `\u{...}`, unknown escapes, and invalid `\xHH` forms are rejected with clear diagnostics.
- [x] Formatter canonicalizes bytes idempotently: printable ASCII preserved, standard escapes for control characters, lowercase `\xhh` for other bytes.
- [x] Lowering/emission use the existing `Bytes` runtime on TypeScript, Python, Go, C, and Rust; equality, ordering, and Display stay unchanged.
- [x] Interpreter/verification status for `Bytes` literals is explicit and consistent with the deferred host-only value-model decision.
- [x] Conformance and formatter tests prove five-target behavior and canonical round-tripping.
