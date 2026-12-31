# 01: Profile manifest model, discovery, validation, and effective merge

**What to build:** Projects can define **Project profiles** inline (`[profiles.<name>]`) and in `lt.profiles/<name>.toml`, compose them through `extends`, merge/remove config deterministically, select them via repeatable `--profile`, `LT_PROFILE`, or `[profile] default`, and have commands use the effective merged config. Config parsing is strict and identity sections are protected. Profile overrides of `[dependencies]` are rejected with a clear temporary error until ticket 04 adds per-profile graphs.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [ ] Inline and `lt.profiles/<name>.toml` profiles parse and merge in order: base → `extends` chain (depth-first, declaration order) → selected profiles in CLI/env/default order.
- [ ] `extends` resolves only within the same manifest; multiple extends are deterministic; missing/cyclic extends produce clear errors.
- [ ] Merge rules: maps deep-merge, scalars and arrays replace, `remove = ["dotted.path", ...]` removes map/table paths after the layer merge; set and remove of the same path in one layer errors; identity paths (`package.*`, `workspace.*`) cannot be removed or overridden.
- [ ] Profile names follow `[a-z][a-z0-9_-]*`; duplicate definitions for one name in one manifest (inline + file) error; strict unknown-field validation applies to `lt.toml` and all profile files except user-keyed maps.
- [ ] Selection: repeatable `--profile`, comma-separated `LT_PROFILE` fallback, root `[profile] default` fallback; CLI overrides env which overrides default; no selection is valid and uses base config.
- [ ] Explicit CLI flags (`-t`, `--out`, `--no-ownership`) override merged config without conflict errors.
- [ ] `lt build` uses effective `[build] out`/single-entry target from the selected profile; profile changes to `[dependencies]` fail loudly with a temporary unsupported error until ticket 04.
- [ ] Behaviour is covered at the CLI end-to-end seam and the `lt-pkg` public API seam.
