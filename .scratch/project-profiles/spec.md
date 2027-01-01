# Project profiles and pure-LT config overlays

Status: ready-for-agent
ADRs: `docs/adr/0007-project-profiles.md`, `docs/adr/0008-pure-lt-config-overlay.md`

## Problem Statement

Lingua Tungga projects currently have exactly one manifest configuration. Users who
need to build several entry **Packages** for different **Targets**, vary dependencies or
providers per release/CI environment, or compute configuration dynamically cannot
express that in `lt.toml`. They must maintain separate projects, duplicate manifests, or
wrap many manually chosen CLI invocations. The manifest is also intentionally static
data, so there is no typed, sandboxed way to generate configuration from a matrix or
other pure computation without adding ad-hoc scripts.

## Solution

Add layered **Project profiles** to `lt.toml` and an optional pure-LT config overlay.
The static `lt.toml` remains the mandatory TOML manifest for bootstrap, dependency
resolution, workspace discovery, lock verification, registry archives, and publishing.
Profiles may override every non-identity section (`[build]`, `[dependencies]`,
`[native]`, `[scripts]`, `[api]`); `[package]` and `[workspace]` stay global. Profiles
can be declared inline, in separate `lt.profiles/` TOML files, or in `.lt` config files,
compose through multiple `extends` within a manifest, merge deterministically with an
explicit `remove` list, and be selected repeatedly from the CLI, `LT_PROFILE`, or a
default. `lt.lock` version 3 stores a resolved graph per effective profile stack.
`lt.config.lt` and profile `.lt` files are pure, `std`-only typed LT functions merged on
top of static config, with host-dependent values supplied only through explicit config
inputs, scripts, or providers.

## User Stories

1. As a project author, I want to map several entry **Packages** to different **Targets**
   in one project, so that a TypeScript package and a Go package can be built from the
   same source tree.
2. As a project author, I want to define profiles inline under `[profiles.<name>]` in
   `lt.toml`, so that small variations stay in one file.
3. As a project author, I want to define a profile in `lt.profiles/<name>.toml`, so that
   large or team-specific variants stay out of the main manifest.
4. As a project author, I want to define a profile in `lt.profiles/<name>.lt`, so that I
   can compute its configuration with typed LT code.
5. As a project author, I want to select multiple profiles in order with repeatable
   `--profile`, so that composable base/CI/release layers can be stacked per invocation.
6. As a project author, I want profiles to compose through single or multiple `extends`
   within the same manifest, so that shared variants do not duplicate config.
7. As a project author, I want maps to deep-merge, scalars and arrays to replace, and an
   explicit `remove` list for dotted paths, so that inherited dependencies, scripts,
   providers, and build entries can be overridden or removed predictably.
8. As a project author, I want setting and removing the same path in one layer to be an
   error, so that merge intent is never ambiguous.
9. As a project author, I want identity paths such as `package.*` and `workspace.*` to be
   impossible to remove or override from profiles, so that package identity and workspace
   structure remain global.
10. As a project author, I want to select a default profile with `[profile] default`,
    so that common commands need no repeated `--profile`.
11. As a project author, I want `LT_PROFILE` to provide a comma-separated fallback
    selection, so that scripts and CI can default the profile without changing commands.
12. As a project author, I want an explicit `--profile` to replace env/default selection
    rather than stack on top of them, so that selection is deterministic.
13. As a project author, I want invoking a command without any profile to be valid and
    use base config, even when profiles exist, so that profiles remain optional.
14. As a project author, I want duplicate profile definitions for one name in one manifest
    (inline plus file, or `.toml` plus `.lt`) to be errors, so that there is one source of
    truth.
15. As a project author, I want profile names and all config fields strictly validated,
    with unknown fields rejected everywhere, so that typos surface immediately.
16. As a project author, I want profiles to override `[dependencies]`, `[native]`,
    `[scripts]`, `[api]`, and `[build]`, so that environment-specific dependency graphs,
    providers, scripts, boundary modes, and outputs are all expressible.
17. As a workspace maintainer, I want profile names to be global across the workspace
    root and its members, with root profiles applying workspace-wide and member profiles
    overriding only their own manifest, so that one `--profile ci` configures the whole
    workspace coherently.
18. As a workspace maintainer, I want `extends` to resolve only within the same manifest,
    so that profile scoping stays deterministic and does not create cross-member cycles.
19. As a workspace maintainer, I want only the workspace root to choose a default profile,
    so that default selection cannot conflict between members.
20. As a project author, I want a profile-scoped dependency graph to resolve and build
    correctly, so that different profiles can pin different versions or sources.
21. As a project author, I want `lt.lock` version 3 with a resolved graph per effective
    profile stack and shared nodes where identical, so that one committed lockfile covers
    every profile.
22. As a project author, I want an old `lt.lock` version to be unsupported with no
    migration path, so that this pre-1.0 format change stays simple.
23. As a project author, I want `lt add`/`lt remove` to edit the chosen profile layer or
    base explicitly (`--base`), and error on ambiguous multi-profile edits or generated
    `.lt` profiles, so that manifest rewrites remain intentional.
24. As a project author, I want `lt update --all` to refresh every profile graph and
    `lt remove` to prune unreachable keys from every graph, so that lock maintenance does
    not leave stale profile graphs.
25. As a project author, I want `lt vendor` to vendor sources for the active profile graph,
    and to support `--all-profiles`, so that offline builds work for any profile.
26. As a project author, I want `lt run` to use the merged `[scripts]` for the active
    profile and export `LT_PROFILE` to child processes, so that nested `lt` invocations
    inherit the same selection while dependency scripts stay ignored.
27. As a project author, I want `lt build --profile <name>` with no entry argument to build
    every configured entry Package grouped by Target, so that one command builds a mixed
    Target profile.
28. As a project author, I want an entry argument to `lt build` to accept either a file
    path or a Package identity (`pkg` or direct dependency `dep/pkg`), so that both root
    and direct dependency Packages can be built as entries.
29. As a project author, I want per-entry Target precedence `-t` > `[build.packages]` >
    `[build] target` > `ts`, so that explicit flags always win and defaults are useful.
30. As a project author, I want each Target group to be built together into
    `<out>/<target>/...` with root modules relative to the common entry root and dependency
    entries under `_deps/<key>/...`, stopping on the first group failure, so that outputs
    stay predictable.
31. As a project author, I want existing overwrite-only output behavior without automatic
    directory cleaning, so that profile builds remain consistent with current builds.
32. As a project author, I want explicit CLI flags (`-t`, `--out`, `--no-ownership`) to
    override merged config without conflict errors, so that one-off invocations remain
    flexible.
33. As a project author, I want `lt.config.lt` and `lt.profiles/<name>.lt` to import only
    `std` and be pure with no IO, filesystem, network, or environment access, so that
    configuration is deterministic, safe, and reproducible.
34. As a project author, I want `.lt` config functions to receive `ConfigContext` with the
    command, active profiles, current profile name, project root path, and config
    variables, so that computed configuration has explicit inputs rather than ambient
    state.
35. As a project author, I want `--config-var key=value` values available in config
    context, so that host/CI data can be injected explicitly.
36. As a project author, I want `.lt` config to return a `ConfigOverlay` for non-identity
    sections plus `remove`, and to be unable to define profiles dynamically or change
    identity, so that static bootstrap guarantees remain intact.
37. As a project author, I want config/profile `.lt` files type-checked with normal LT
    diagnostics, so that mistakes are caught before merge.
38. As a project author, I want `lt check` to validate schema/values of base and every
    profile and type-check every config `.lt`, while source resolution/type-checking uses
    the active profile unless `--all-profiles` is given, so that checks are strict but
    controllable.
39. As a project author, I want every manifest-aware command (`check`, `build`, `test`,
    `call`, `api`, `verify`, `run`, `add`, `remove`, `update`, `vendor`, `publish`,
    `playground`, `lsp`, plus `migrate` following the selected manifest) to accept
    `--profile`, while `fmt` and `init` remain profile-agnostic.
40. As a project author, I want `lt publish` to validate every profile and relevant command
    context, reject path/git dependencies in any profile, and archive `lt.toml`,
    `lt.config.lt`, and `lt.profiles/**`, so that every published profile is reproducible
    for consumers.
41. As a project author, I want profile-specific `[native]` provider and `[api]` boundary
    config to take effect during build/test and be validated for the active profile, so
    that providers and API contracts follow the selected environment.
42. As a project author, I want a clear error when a profile references a missing entry
    Package, invalid Target, invalid profile name, missing `std` import, or unknown config
    key, so that misconfiguration never silently builds the wrong thing.
43. As a project author, I want a `.lt` profile file that cannot be auto-edited by
    `lt add`/`lt remove` to produce an explicit error pointing at the file, so that
    generated config is not silently rewritten.
44. As a project author, I want workspace merge conflicts (same dependency key with
    different specs per effective profile) to remain errors naming both manifests, so that
    profile layering does not weaken workspace safety.
45. As a project author, I want `lt lsp` to receive the active profile through startup
    arguments or initialization options, so that editor analysis matches a selected
    environment.

## Implementation Decisions

- Static manifest remains `lt.toml` in TOML only; no JSON/JSONC/YAML manifest support.
  Strict unknown-field validation applies to all parsed config sections, including the
  top-level manifest, except user-keyed maps such as dependencies, scripts, build entry
  packages, and native package/target tables.
- Effective config layering order per manifest: base `lt.toml` → `extends` chains
  (depth-first, declaration order, later wins) → selected profiles in CLI/env/default
  order → root/member `lt.config.lt` overlay (root overlay is the final workspace layer;
  member overlay applies before workspace merge).
- Profile config sources per manifest: inline `[profiles.<name>]`, flat
  `lt.profiles/<name>.toml`, and flat `lt.profiles/<name>.lt`. Each contains the overlay
  schema directly (no `[profiles.<name>]` wrapper). One definition per name per manifest;
  duplicates are errors. Names follow `[a-z][a-z0-9_-]*`; `default` is not reserved.
- Merge rules per layer: deep-merge maps/tables, replace scalars and arrays, then apply
  that layer's `remove = ["dotted.path", ...]`. Segments use TOML-style dotted-key
  quoting where needed. Removing a map/table path is allowed; removing array elements and
  identity paths is rejected; setting and removing the same path in one layer is an error.
- Profile override scope: `[build]`, `[dependencies]`, `[native]`, `[scripts]`, `[api]`.
  `[package]` and `[workspace]` are global. Member manifests do not inherit global
  `package`/`workspace` identity from profiles.
- Selection: repeatable `--profile <name>`; fallback `LT_PROFILE` comma-separated; fallback
  `[profile] default = "<name>"` at the workspace root only; explicit CLI replaces env and
  default. No selected profile is valid and uses base config. Default profile selection is
  not part of the config layer stack.
- `[build]` contract: optional `out` (default `out`), optional `target` default Target
  (fallback `ts`), and optional `packages` map from entry Package identity (`pkg` for a
  root Package, `dep/pkg` for a direct dependency Package; `std` and Native packages are
  rejected) to a Target. Entry resolution scans the owning manifest's declared `.lt`
  Packages; unknown entry Packages are errors.
- `lt build` with no entry and non-empty effective `[build.packages]` builds every
  configured entry grouped by Target; each Target group is prepared/emitted together into
  `<out>/<target>/...`; root modules are named relative to the common entry root,
  dependency entries stay under `_deps/<key>/...`, the command stops on the first failed
  group, and stale files are not cleaned. `lt build <entry>` accepts a file path or Package
  identity and chooses Target by `-t` > configured entry Target > `[build] target` > `ts`.
- Lockfile becomes version 3 with a resolved graph per effective profile stack; identical
  package nodes may be shared across graphs; one version per source per graph; older lock
  versions are unsupported with no migration path. Lock writes remain exclusive to
  `lt add`/`lt remove`/`lt update`; `lt update --all` rewrites all graphs; `lt remove`
  prunes unreachable keys from all graphs; `lt vendor` supports active-profile and
  `--all-profiles` vendoring.
- `lt add`/`lt remove` edit target resolution: no profile → base; exactly one `--profile`
  → that profile's inline/TOML definition; `.lt` profile → error; multiple profiles →
  error unless `--base` is given; manifest rewrites preserve comments/structure as much as
  the existing writer allows.
- Profile-aware commands: `check`, `build`, `test`, `call`, `api`, `verify`, `run`, `add`,
  `remove`, `update`, `vendor`, `publish`, `playground`, `lsp`; `fmt`/`init` remain
  profile-agnostic; `migrate` follows the selected manifest config. Explicit CLI flags
  (`-t`, `--out`, `--no-ownership`) are the highest precedence and override merged config.
- `[scripts]` for `lt run` come from effective merged config; dependency scripts remain
  ignored; `lt run` exports `LT_PROFILE` as the comma-separated active profile list to the
  child process so nested `lt` calls inherit selection.
- `lt check` validates schema/values for base and every defined profile and type-checks all
  `lt.config.lt`/profile `.lt`; source dependency resolution/type-check uses the active
  profile, with `--all-profiles` checking every profile.
- `lt publish` validates every defined profile and every relevant command context (at
  least `build` and `test`) for determinism and registry-only dependencies, rejecting any
  profile with path/git dependency specs; archive includes `lt.toml`, `lt.config.lt`, and
  `lt.profiles/**`.
- Pure-LT config: `lt.config.lt` exports `config` and `lt.profiles/<name>.lt` exports
  `profile`, both of type `ConfigContext -> ConfigOverlay`. They may import only `std`
  and are pure (no IO/FS/network/env). `ConfigContext` carries command, active profile
  list, current profile name, project root path, and map of `--config-var key=value`
  values. Profiles are statically defined and cannot be generated dynamically; identity
  sections are unavailable in the overlay.
- Workspace: root and member manifests resolve same-named profiles independently before
  workspace merge; workspace merge retains dependency-key conflict errors. Root
  `lt.config.lt` is applied last workspace-wide; member `lt.config.lt` is applied before
  merge. Member `lt.profiles/` files are allowed; only root sets the default profile.
- `lt build` output naming reuses the existing entry-root/common-root rules and `_deps`
  namespace; profile `out` overrides `[build] out`; `--out` overrides both.

## Testing Decisions

- Tests assert observable behaviour at **Approved seams**, never private helper or internal
  struct shapes.
- Primary seam: `lt` CLI end-to-end with temporary project fixtures exercising profile
  discovery, inline/file/`.lt` definitions, `extends`, merge/`remove`, selection/precedence,
  strict errors, workspace composition, per-profile lock v3, add/remove/update/vendor,
  build entry/Target grouping, scripts/env, check/test/call/api/verify/run/playground/lsp,
  publish archive/validation, and CLI flag overrides. Assert diagnostics, exit codes,
  emitted files, manifest/lock text, and executed output values.
- Fast inner-loop seam: `lt-pkg` public APIs for manifest/profile parse, validation,
  merge/remove resolution, and save round-trip; assert public results and diagnostics, not
  internal AST/field shapes.
- Config `.lt` evaluation and type errors are proved through the CLI seam using real `.lt`
  fixtures, including std-only and IO-denied diagnostics.
- Host-toolchain checks where a build must be proven: compile/run emitted output for
  representative Targets (at least one managed target and one runtime-free target) using
  expected literal values.
- Prior art: CLI fixture tests in `crates/lt-cli/tests/` (e.g. CLI, scripts, native
  packages, publish/vendor), package parser/save tests in `crates/lt-pkg/tests/package.rs`,
  and conformance tests for emitted behaviour.

## Out of Scope

- Changing `lt.toml` from TOML to JSON/YAML or supporting multiple static manifest formats.
- Replacing `lt.toml` with an `.lt` manifest as the primary bootstrap/registry manifest.
- Cross-Target ordinary LT imports or target-specific semantic behavior (ADR-0002 still
  applies; use Native packages/Providers for target-specific implementations).
- Dynamic profile generation from config `.lt` files.
- Cross-manifest `extends` or workspace-wide profile inheritance beyond same-name
  composition.
- Profile overrides of `[package]` identity or `[workspace]` membership/structure.
- Lockfile v2 migration/repair path.
- Automatic cleaning of stale output files.
- Host IO/filesystem/environment access from config `.lt` files.
- New Target languages or emitter semantics; profile builds reuse existing emitters.
- Editing generated `.lt` profile files via `lt add`/`lt remove`.

## Further Notes

- ADR-0007 records project-profile scope/composition/lock decisions; ADR-0008 records the
  pure-LT overlay decision and consequences.
- Research notes: `engineering/per-package-target-research.md` and
  `engineering/config-format-research.md`.
- `GLOSSARY.md` now defines **Project profile**; use that term instead of "build profile".
- The implementation is expected to fan out across independent slices once the profile
  config core lands; profile graph resolution and pure-LT config evaluation are independent
  of build Target grouping and scripts.
