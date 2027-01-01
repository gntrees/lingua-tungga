# Project profiles

A **Project profile** is a named configuration layer in `lt.toml`. Profiles let
one project build different entry **Package**s, **Target**s, dependency graphs,
native providers, scripts, or `api` boundaries for different runs without
duplicating manifests.

## Defining a profile

Profiles can live inline in `lt.toml`, in `lt.profiles/<name>.toml`, or in a
pure-LT `lt.profiles/<name>.lt` file. `lt.toml` remains the mandatory static
manifest; every profile name must be defined in exactly one place within a
manifest.

```toml
[build]
out = "dist"
target = "ts"

[build.packages]
app = "go"

[package]
name = "app"
version = "1.0.0"
license = "MIT"

[profile]
default = "dev"

[profiles.ci.build]
out = "dist-ci"
target = "py"

[profiles.ci.dependencies]
money = { path = "../money" }

[profiles.ci.scripts]
check = ["lt", "check", "src"]
```

A profile file in `lt.profiles/ci.toml` contains the override table directly:

```toml
extends = ["base"]

remove = ["scripts.obsolete"]

[build]
target = "go"
```

Profiles may override `[build]`, `[dependencies]`, `[native]`, `[scripts]`, and
`[api]`. `[package]` and `[workspace]` are identity sections and cannot be
overridden or removed by a profile. Unknown fields are rejected. `[build]`
includes `out`, `target`, and the `[build.packages]` Build-entry map; profiles
deep-merge `[build.packages]` and may remove `build.packages` or `build.target`.
`lt test`, `lt api`, and `lt verify` read `[build] target` but ignore
`[build.packages]`.

### Composition and merge

- `extends = [...]` composes other profiles from the **same manifest**. Cycles
  and cross-manifest extensions are errors.
- Maps deep-merge; scalars and arrays replace.
- `remove = ["section.path"]` removes dotted paths after the layer merges.
  Setting and removing the same path in one layer is an error.
- Duplicate definitions for one profile name across inline and file sources are
  errors.

## Selecting profiles

```sh
lt build --profile ci src/app.lt
lt test --profile base --profile ci -t py src/app.lt
LT_PROFILE=ci lt check src/
lt build --profile ci --config-var env=staging src/app.lt
```

Selection precedence is repeatable `--profile`, then the comma-separated
`LT_PROFILE` environment variable, then the root `[profile] default`. An
explicit `--profile` replaces the environment/default selection instead of
stacking on it. Selecting no profile uses the base manifest.

Manifest-aware commands accept profile selection: `check`, `build`, `test`,
`call`, `api`, `verify`, `run`, `add`, `remove`, `update`, `vendor`, `publish`,
`playground`, and `lsp`; `migrate` follows the selected manifest config.
`fmt` and `init` remain profile-agnostic. Explicit CLI flags such as `-t`,
`--out`, and `--no-ownership` override merged config. `lt run` exports the
active profile list as `LT_PROFILE` to child processes so nested `lt`
invocations inherit selection.

`lt check --all-profiles` validates every defined profile and config `.lt`
file. `lt update --all` refreshes every profile dependency graph, and
`lt vendor --all-profiles` vendors sources for all graphs.

## Workspaces

Profile names are global across the workspace root and its members. Root
profiles apply workspace-wide; a same-named member profile overrides only that
member's manifest before the workspace merge. `extends` still resolves only
within the same manifest. Only the workspace root may set `[profile] default`; a
member default is an error.

## Lockfile and dependency editing

`lt.lock` version 3 stores a resolved dependency graph per effective profile
stack, sharing package nodes when resolutions are identical. Older lock versions
are rejected with no migration path; run `lt update --all` to regenerate the
lockfile.

`lt add` and `lt remove` edit the base manifest when no profile is selected,
edit an inline or `lt.profiles/<name>.toml` definition when exactly one
`--profile` is passed, and error on multiple selected profiles unless `--base`
is given. Generated `.lt` profiles cannot be rewritten; edit them directly.
`lt publish` validates every profile and relevant command context, requires
registry-only dependencies in every profile, and archives `lt.toml`,
`lt.config.lt`, and `lt.profiles/**`.

## Pure-LT config overlays

An optional root `lt.config.lt` (applied after profile layers) or
`lt.profiles/<name>.lt` (a profile layer) can compute configuration with typed,
pure Lingua Tungga functions:

```lt
lt_config :: package {
  map { Map } :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {
    out_dir: Utf8 :: match ctx.vars["out"] {
      Some(value) => value
      None => "out"
    }
    deps: Map<Utf8, ConfigDependency> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    scripts: Map<Utf8, ConfigScript> :: map.empty()
    ConfigOverlay(
      build: Some(ConfigBuild(out: Some(out_dir), target: Some("ts"), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )
  }

  expose { config }
}
```

Config `.lt` files may import only `std` and are pure: no filesystem, network,
or environment access. `ConfigContext` carries the command, active profiles,
current profile, absolute project root, and `--config-var key=value` inputs.
`ConfigOverlay` cannot define profiles or change identity sections. `lt check`
type-checks every config and profile `.lt` file with normal diagnostics. See
[Pure-LT config overlays](../design/pure-lt-config.md) for the prelude types and
purity rules.
