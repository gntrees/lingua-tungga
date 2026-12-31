# 02: Direct seam suite for lt-interp

**What to build:** A public-seam test suite for `lt-interp` that proves interpreter semantics and `lt call --target` parity through an **Approved seam**, without relying only on crate-internal tests or indirect CLI coverage.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Behaviour tests exercise `lt-interp` through its public crate API and/or the `lt` CLI seam, covering core interpreter semantics and JSON codec behaviour with independent expected values.
- [ ] Parity coverage for `lt call --target` is included where the interpreter and host runners overlap.
- [ ] Tests assert observable results, do not mock internal collaborators, and fail for the right reason when behaviour changes.
- [ ] `cargo test -p lt-interp` and the relevant CLI tests pass.
