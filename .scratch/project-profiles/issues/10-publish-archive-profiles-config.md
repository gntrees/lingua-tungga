# 10: Publish and archive with profiles and executable config

**What to build:** `lt publish` validates every profile and relevant command context and publishes an archive that includes profile definitions and `.lt` config files.

**Blocked by:** 04 (Per-profile dependency graphs and `lt.lock` v3), 09 (`.lt` profile files, member `lt.config.lt`, and full config type-check).

**Status:** resolved

- [x] `lt publish` accepts profile selection plumbing and validates every defined profile, not only the selected one.
- [x] Published packages reject any profile whose effective config has path or git dependencies (or other non-registry dependencies), with clear errors naming the profile and dependency.
- [x] Config `.lt` files and profiles are evaluated for all relevant command contexts (at least `build` and `test`) to verify determinism and registry-only dependencies.
- [x] Publish archive includes `lt.toml`, `lt.config.lt`, and `lt.profiles/**` alongside existing package files, while excluding build/native output artifacts as before.
- [x] Publishing metadata remains global identity; profile selection does not change package name/version/license.
- [x] Behaviour is covered at the CLI end-to-end seam with archive inspection and rejection cases.
