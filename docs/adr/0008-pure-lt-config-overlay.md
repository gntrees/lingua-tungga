# Pure-LT config overlay on top of the static manifest

We want Vite-style executable config flexibility without giving up the static manifest that bootstraps workspace discovery, dependency resolution, locking, registry archives, and publishing. We decided that optional `lt.config.lt` (project overlay) and `lt.profiles/<name>.lt` (profile overlay) are evaluated as pure LT functions exported as `config`/`profile` and merged above the static TOML layers.

Config LT may import only `std`, is pure (no IO, filesystem, network, or environment reads), receives a typed `ConfigContext` (command, active profiles, profile name, project root path, `--config-var` values), and returns a `ConfigOverlay` that cannot define profiles dynamically or change identity sections. Host-dependent values enter only through explicit inputs such as `--config-var`, `[scripts]`, or providers. `lt check` type-checks all config `.lt` files; `lt publish` evaluates all profiles and relevant command contexts, requires registry-only dependencies, and archives the config/profile files alongside `lt.toml`.

## Considered Options

- **`.lt` as the primary manifest**: rejected because package resolution, workspace discovery, lock verification, and registry archives need a static manifest before LT compilation.
- **No executable config**: rejected because computed profiles/targets and matrix generation are a major flexibility goal.
- **Executable config with host IO**: rejected for reproducibility, security, and the no-implicit-execution policy.
- **Another static format**: rejected in ADR-0007.

## Consequences

The toolchain needs a pure config evaluator and documented `ConfigContext`/`ConfigOverlay` types; publish must validate config across command contexts because config may branch on context.
