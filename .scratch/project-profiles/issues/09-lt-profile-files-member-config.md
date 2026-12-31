# 09: `.lt` profile files, member `lt.config.lt`, and full config type-check

**What to build:** Profiles can be defined in `lt.profiles/<name>.lt`, member manifests can carry `lt.config.lt`, and `lt check` type-checks every config `.lt` file before any command uses it.

**Blocked by:** 03 (Per-entry Target mapping and multi-entry profile build), 08 (Pure-LT config overlay core).

**Status:** ready-for-agent

- [ ] `lt.profiles/<name>.lt` exports `profile :: ConfigContext -> ConfigOverlay` and is evaluated as that profile's layer in the same-manifest `extends`/selection order.
- [ ] Duplicate definitions between `<name>.toml` and `<name>.lt` error clearly.
- [ ] Member manifests may define `lt.profiles/` and `lt.config.lt`; member config overlay applies before workspace merge, while root `lt.config.lt` remains the final workspace layer.
- [ ] `lt check` type-checks all `lt.config.lt` and profile `.lt` files for base and every manifest, even when a different profile is selected for source checking.
- [ ] `lt add`/`lt remove` reject generated `.lt` profile definitions with an actionable file-pointing error.
- [ ] Config `.lt` in workspace members can compute non-identity config under `ConfigContext` with correct current profile name and active profile list.
- [ ] Behaviour is covered at the CLI end-to-end seam, including workspace fixture and type-error diagnostics.
