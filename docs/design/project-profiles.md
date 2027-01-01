# Project profiles

Status: shipped in 0.20.0. Decision records:
[ADR 0007](../adr/0007-project-profiles.md) and
[ADR 0008](../adr/0008-pure-lt-config-overlay.md).

Project profiles add layered configuration to `lt.toml` without replacing the
static manifest. `lt.toml` remains the mandatory bootstrap for workspace
discovery, dependency resolution, locks, archives, and publishing.

## Layering and merge

A profile can be declared inline under `[profiles.<name>]`, as
`lt.profiles/<name>.toml`, or as a pure-LT `lt.profiles/<name>.lt`. Every
profile name has one definition per manifest. Profiles compose with `extends`
inside the same manifest and merge deterministically: maps deep-merge, scalars
and arrays replace, and `remove = ["dotted.path"]` deletes inherited paths after
the layer applies. Setting and removing the same path in one layer is an error.

Profiles may override every non-identity section (`[build]`, `[dependencies]`,
`[native]`, `[scripts]`, `[api]`). `[package]` and `[workspace]` stay global.
Unknown fields and override or remove paths that touch identity sections are errors.

## Selection and workspaces

Selection is repeatable `--profile <name>`, falling back to comma-separated
`LT_PROFILE`, then root `[profile] default`. Explicit `--profile` replaces the
lower-precedence selection; selecting nothing uses base config. Explicit CLI
flags (`-t`, `--out`, `--no-ownership`) override merged config.

Profile names are global across a workspace root and its members. Root profiles
apply workspace-wide; a same-named member profile overrides only that member's
manifest before the workspace merge. Only the root sets the default profile, and
`extends` stays manifest-local.

## Dependency graphs and lock v3

`lt.lock` version 3 stores a resolved dependency graph per effective profile
stack in `[[graph]]` tables (`profiles = []` for base, otherwise the ordered
profile list), with each `[[graph.root]]` mapping dependency keys to shared
`[[package]]` nodes. Identical resolutions share package nodes. One version per
source applies within each graph. Older lock versions are rejected with no
migration path; `lt update --all` regenerates the lockfile.

`lt add` and `lt remove` edit the base manifest by default, edit an inline or
TOML profile when one `--profile` is selected, reject generated `.lt` profile
edits, and require `--base` when multiple profiles are selected. `lt update`
refreshes the selected profile graph, `lt update --all` refreshes every graph,
and `lt vendor` scopes to the selected graph or `--all-profiles`.

## Pure-LT config overlays

Optional `lt.config.lt` (project overlay) and `lt.profiles/<name>.lt` (profile
overlay) are evaluated as pure LT functions exported as `config` and `profile`
with type `ConfigContext -> ConfigOverlay`. They may import only `std` and have
no filesystem, IO, network, or environment primitives. Host-dependent values
enter only through `--config-var key=value`, `[scripts]`, or providers.

The root config overlay applies after all static/profile layers. Member config
and profile overlays merge before the workspace merge, and the root config
overlay applies last workspace-wide. The CST/type checks cover all config and
profile `.lt` files even when not selected; evaluation is deterministic for
identical `ConfigContext` inputs. See
[Pure-LT config overlays](pure-lt-config.md) for the prelude types and CLI
inputs.

## Publishing and editing

`lt publish` validates every defined profile and relevant command contexts,
requires registry-only dependencies in every profile, and archives `lt.toml`,
`lt.config.lt`, and `lt.profiles/**` alongside source files. Dependency edits
preserve unrelated profile content and comments as far as the manifest writer
allows.
