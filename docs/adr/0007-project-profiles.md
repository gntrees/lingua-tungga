# Project profiles are layered and override all non-identity config

A project may need different configs for different builds, environments, or targets. We decided that named **Project profiles** live in the root and member manifests (inline `[profiles.<name>]` or `lt.profiles/<name>.toml`/`.lt`) and may override all non-identity config — `[build]`, `[dependencies]`, `[native]`, `[scripts]`, `[api]` — while `[package]` and `[workspace]` stay global.

Profiles compose with multiple `extends` within the same manifest, deterministic deep merge of maps with explicit `remove` paths, and scalar/array replacement. Selection is repeatable `--profile`, falling back to `LT_PROFILE`, then `[profile] default`; selecting nothing is valid and uses base config. Every config-reading command accepts profiles, and explicit CLI flags (`-t`, `--out`, `--no-ownership`) override merged config. `lt.toml` stays TOML-only with strict unknown-field errors. `lt.lock` becomes version 3 with a resolved graph per effective profile stack; there is no v2 migration path (pre-1.0 breaking change). Workspace profile names are global across root and members; member profiles override only their own manifest. `lt publish` validates every profile and relevant command context against registry-only dependencies.

## Considered Options

- **Build-only profiles** (`packages`→Targets): rejected because dependencies, scripts, providers, and boundary modes also vary per build.
- **JSON/YAML manifests**: rejected because they add no expressive power for layered profiles and break every existing manifest, archive, and lock.
- **Separate lockfile per profile**: rejected because one namespace graph file stays easier to commit, vendor, and verify.
- **Error when `--profile` meets `-t`**: rejected in favor of CLI-overrides-config flexibility.

## Consequences

`lt add`/`remove`/`update` become profile-aware, older lock versions are simply unsupported, and publishing a project with a profile that references path/git dependencies is rejected.
