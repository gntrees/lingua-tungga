# Pure-LT config overlays (`lt.config.lt`)

Root projects may add an optional `lt.config.lt` file. It is evaluated after
the static `lt.toml` base, `extends` chains, and selected project profiles, and
its result is merged with the same map/remove rules as TOML layers. The static
`lt.toml` remains mandatory and owns package/workspace identity, profiles, and
dependency bootstrap.

## Entry point and prelude types

`lt.config.lt` declares one `package` and exposes `config`:

```lt
config :: (ctx: ConfigContext) -> ConfigOverlay

expose { config }
```

The compiler provides these types to the config package; they do not need to
be imported. The standard `list`, `map`, and `utf8` packages may be used
when the config needs collection helpers or string functions.

```lt
ConfigContext :: struct {
  command: Utf8          // invoking command name, e.g. "build", "test", "run"
  profiles: List<Utf8>   // active profile list in selection order
  profile: Utf8          // current (last active) profile name, or "" if none
  root: Utf8             // absolute project root path
  vars: Map<Utf8, Utf8>  // repeatable --config-var key=value inputs
}

ConfigOverlay :: struct {
  build: ConfigBuild?
  dependencies: Map<Utf8, ConfigDependency>
  native: Map<Utf8, Map<Utf8, ConfigNativeCommand>>
  scripts: Map<Utf8, ConfigScript>
  api: ConfigApi?
  remove: List<Utf8>     // dotted paths removed after this layer merges
}

ConfigBuild :: struct {
  out: Utf8?
  target: Utf8?
  packages: Map<Utf8, Utf8>
}

ConfigDependency :: struct {
  git: Utf8?
  path: Utf8?
  registry: Utf8?
  version: Utf8?
  root: Utf8?
}

ConfigNativeCommand :: struct {
  argv: List<Utf8>
  cwd: Utf8?             // "root" or "dependency"
  managed: Bool
}

ConfigScript :: struct {
  argv: List<Utf8>
  cwd: Utf8?
  description: Utf8?
}

ConfigApi :: struct {
  boundary: Utf8?        // "convert" or "trap"
}
```

All struct fields are required; use `None` for absent options. Note that
`Map` values are built with the std `map` package (for example
`map.empty().insert(...)`), and an empty `List<Utf8>` annotation requires
`list { List } :: use "std"`.

Example:

```lt
lt_config :: package {
  map { Map } :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {
    out_dir: Utf8 :: match ctx.vars["out"] {
      Some(value) => value
      None => "out"
    }
    target: Utf8 :: if ctx.command == "test" { "py" } else { "ts" }
    scripts: Map<Utf8, ConfigScript> :: map.empty().insert(
      "hello",
      ConfigScript(argv: ["sh", "-c", "printf hi"], cwd: None, description: None)
    )
    deps: Map<Utf8, ConfigDependency> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    ConfigOverlay(
      build: Some(ConfigBuild(out: Some(out_dir), target: Some(target), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: ["scripts.obsolete"]
    )
  }

  expose { config }
}
```

## Pre-evaluation validation

Before evaluation, each config and profile overlay is validated: the file must
be a pure `std`-only package, so non-`std` or path imports and unavailable
packages (for example `std.fs`, `std.net`, and `std.env`) are rejected with
file/line diagnostics, `native` packages are rejected, and the file must declare
exactly one exported `config` or `profile` with signature
`(ctx: ConfigContext) -> ConfigOverlay` (missing, duplicate, or invalid overlay
exports/signatures are rejected with file/line diagnostics).

The shared interpreter then evaluates the overlay deterministically for
identical `ConfigContext` inputs, including host-only `Decimal<S, W>`, `Bytes`,
and `JsonNumber` values with `decimal.*`, `bytes.*` (endian helpers and text
conversions), `json.*`, `utf8.parse_decimal`, and `hex`/`base64`, together with
all Wave 1 and Wave 2 helpers. Canonical JSON and structural `Display` behavior
matches `lt call`.

## Purity and validation

- Config `.lt` files may use only packages from `std`. There are no filesystem, IO,
  network, or environment primitives; use declarations for local/dependency packages or
  unavailable `std` packages such as `fs`, `net`, or `env` are errors with
  file/line diagnostics.
- Config files are type-checked with normal LT diagnostics before evaluation
  and executed with the pure IR interpreter. Evaluation is deterministic for
  identical `ConfigContext` inputs.
- `ConfigOverlay` exposes only non-identity sections plus `remove`; dynamic
  profiles and identity overrides (`package.*`, `workspace.*`) are not part of
  the type. Unknown overlay fields are type errors, and invalid section values
  or remove paths fail the command clearly.

## CLI inputs

Manifest-aware commands accept repeatable `--config-var key=value` (and
`--config-var=key=value`) alongside `--profile`; later values for the same key
replace earlier ones. The command name, active profiles, current profile,
project root, and variables are passed to `config` as `ConfigContext`.
