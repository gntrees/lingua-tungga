# 03: Cross-import per-package target conflict validation

**What to build:** `lt build` rejects a build whose active target conflicts with
a package in the loaded import closure that has an explicit `[build.packages]`
target different from the active target. The error names the package identity,
configured target, and active target. Unconfigured shared packages remain
allowed across targets; explicit `-t/--target` overrides configured targets
without conflict errors; `lt check`, `lt test`, `lt api`, and `lt verify` remain
unchanged.

**Blocked by:** None (can start immediately)

**Write scope:** `crates/lt-cli` (build command and CLI integration tests).

**Status:** ready-for-agent

- [ ] Grouped `lt build` without an entry rejects a target group whose closure contains a package configured for a different target, with an error naming package identity, configured target, and active target.
- [ ] Single-entry `lt build` by path or identity rejects the same conflict when no explicit `-t/--target` is given.
- [ ] Unconfigured shared dependency packages are allowed and compile separately for entry targets.
- [ ] Explicit `-t/--target` overrides configured targets and does not raise a closure conflict error.
- [ ] `lt check`, `lt test`, `lt api`, and `lt verify` keep ignoring `[build.packages]`.
- [ ] CLI integration tests at the approved seam cover the success and failure cases above.
