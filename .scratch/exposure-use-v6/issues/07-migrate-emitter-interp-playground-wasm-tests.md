# 07: Migrate emitter, interpreter, IR, playground, and wasm test sources to v6

**What to build:** Embedded LT source strings and expected outputs in emitter, interpreter, IR, playground, wasm, and Rust conformance test suites use v6 syntax while preserving each test's observable behavior across all five targets.

**Blocked by:** 01 — RHS contract modifiers; 02 — Use declarations; 03 — Public Exposure block; 04 — Qualified Exposure and re-exposure

**Status:** resolved

- [x] TypeScript, Python, Go, C, and Rust emitter test sources use v6 syntax and preserve expected emitted behavior.
- [x] Interpreter and IR test sources use v6 syntax and preserve runtime results.
- [x] Playground corpus and wasm/browser-facing test sources use v6 syntax.
- [x] Rust conformance test sources use v6 syntax and remain equivalent to the main conformance corpus.
- [x] Affected crate test suites and five-target conformance pass.
