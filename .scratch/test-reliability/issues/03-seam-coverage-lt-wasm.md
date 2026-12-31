# 03: Seam coverage for lt-wasm

**What to build:** Public-seam coverage for `lt-wasm` beyond its internal unit tests, proving the browser-facing contract and diagnostics behaviour through the crate's public boundary.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Behaviour tests exercise the public wasm API/contract rather than private helpers, covering the observable compile/diagnostic path used by the playground.
- [ ] Tests use independent expected values and do not rely only on internal structures or snapshots.
- [ ] The covering tests and `cargo test -p lt-wasm` pass in the repo's supported environment.
