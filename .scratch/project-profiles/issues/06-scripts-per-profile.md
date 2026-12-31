# 06: Scripts per profile and `lt run`

**What to build:** `[scripts]` participate in profile merge/remove, `lt run` executes the active profile's scripts, and nested `lt` invocations inherit the active profile through `LT_PROFILE`.

**Blocked by:** 01 (Profile manifest model, discovery, validation, and effective merge).

**Status:** resolved

- [x] Effective `[scripts]` merges maps, replaces script bodies, and honors `remove` for inherited scripts.
- [x] `lt run` selects scripts from the active profile config; dependency scripts remain ignored.
- [x] `lt run --profile` overrides `LT_PROFILE` selection for that invocation.
- [x] `lt run` exports `LT_PROFILE` as the comma-separated active profile stack to the child process, and a nested `lt` command in that child uses the same profile selection.
- [x] Script `cwd` and `description` behavior continues to work with profile-selected entries.
- [x] Behaviour is covered at the CLI end-to-end seam using real script processes and observable env/output.
