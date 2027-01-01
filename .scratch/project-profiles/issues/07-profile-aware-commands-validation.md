# 07: Profile-aware command coverage and validation

**What to build:** Every manifest-aware command respects profile selection and effective profile config, including `check`, `test`, `call`, `api`, `verify`, `playground`, `lsp`, and `migrate`, while `fmt` and `init` remain profile-agnostic.

**Blocked by:** 04 (Per-profile dependency graphs and `lt.lock` v3).

**Status:** resolved

- [x] `lt check` validates schema/values for base and every defined profile; source dependency resolution and type-checking use the active profile, and `--all-profiles` checks every profile.
- [x] `lt test`, `lt call`, `lt api`, `lt verify`, and `lt playground` accept `--profile` and use the effective profile config for dependencies, target/native providers, and api boundary.
- [x] `lt [native]` provider selection and `[api] boundary` follow active profile effective config during build/test and are validated for that profile.
- [x] `lt lsp` receives the active profile through startup arguments or initialization options and analyzes with that profile's config.
- [x] `lt migrate` follows the selected manifest config; `lt fmt` and `lt init` remain profile-agnostic and reject/ignore profile selection consistently.
- [x] No-profile invocations continue to work on projects with profiles using base config.
- [x] Behaviour is covered at the CLI end-to-end seam for each command's observable behavior and diagnostics.
