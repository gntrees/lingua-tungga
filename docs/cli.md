# Command line

The binary is `lt`. `check`, `fmt`, and `migrate` accept files or directories; a directory is searched recursively for `*.lt`. `ast` accepts one or more files. `build`, `api`, `test`, and `ir` take entry files; `verify` takes one or more `.lt` files.

```text
lt help | -h | --help                                    show usage
lt init [dir] [--name <pkg>] [--force]                   create a package (cwd by default)
lt check [--offline] <path>...                           resolve use declarations and type check
lt run [--list]                                          list scripts from the nearest lt.toml
lt run <script> [-- <arg>...]                            run one script (argv-only, no shell)
lt call <selector> [--args <json|@file|->] [--arg name=<json>]...
        [--json] [--fuel N] [--entry <file>]... [--offline]
        [--target ts|py|go|c|rs] [--keep]
                                                          invoke a function or binding (interpreter default;
                                                          --target runs the host backend)
lt call --list [package]                                  list packages, functions, and bindings
lt fmt [--check] <path>...                               format in place, or check formatting
lt ast <path>...                                         dump the AST (debugging)
lt build -t ts|py|go|c|rs [--offline] [--no-ownership] <entry>
                                                          compile a package
lt api [--offline] [--target ts|py|go|c|rs] <entry>      print the `api` manifest as JSON
lt test -t ts|py|go|c|rs [--offline] [--no-ownership] <entry>...
                                                          emit and optionally run tests
lt verify [--level contracts|model|smt|all] [-t ts|py|go|c|rs|all]...
          [--solver builtin|z3|PATH] [--seeds N] [--fuzz]
          [--strict|--allow-unproven] [--json] [--emit-tests --out DIR]
                                                          verify contracts/models/refinements
lt ir <entry>                                            dump the typed IR (debugging)
lt add <key> --git <url> --version <req> [--root <dir>]
lt add <key> --path <dir> [--root <dir>]
lt add <key> --registry <name> --version <req>
lt remove <key>                                          remove a dependency
lt update <key>|--all                                    re-resolve dependencies, rewrite lt.lock
lt vendor [--offline] [path]...                          copy locked sources into vendor/
lt publish [--registry <name>] [--attestation <file>] [--oidc]  publish the current package
lt yank <pkg>@<version> [--registry <name>]              yank a published version
lt migrate [--write] [--split] [path]...                 migrate v3 imports to v6 `use` syntax
lt lsp                                                   LSP server over stdio
lt playground                                            write the playground corpus JSON
```

Manifest-aware commands also accept repeatable `--profile <name>` and
`--config-var key=value`; see [Project profiles and config inputs](#project-profiles-and-config-inputs).

## `lt init`

```sh
lt init                 # current directory
lt init money           # ./money
lt init money --name billing
lt init money --force
```

Creates `lt.toml`, `src/<package>.lt`, and `.gitignore` with `/out`. The package name is derived from the directory and normalized to `lowercase_snake`; `--name` overrides it. Existing files are not overwritten unless `--force` is given.

## `lt verify`

```sh
lt verify --level contracts --seeds 200 src/money.lt
lt verify --level model --json src/lock.lt
lt verify --level smt --solver builtin src/refine.lt
lt verify --emit-tests -t ts --out out/verify src/refine.lt
lt verify --level contracts -t all src/money.lt
```

Runs verification (Tiers 1–4: contracts, explicit-state models, symbolic/SMT
obligations, and refinements) over real `.lt` files through the compiler
front-end (`lt-syntax`/`lt-hir`). See `crates/lt-verify/README.md` and
[`../engineering/archive/formal-verification-design.md`](../engineering/archive/formal-verification-design.md).
Default levels are `contracts` and `model`; `--level` accepts a comma-separated
subset or `all`. Tier 1 harnesses are emitted and run natively for the selected
targets; TypeScript harnesses use `node --experimental-strip-types --test`
(requires Node 22.12+).

| Flag | Default | Meaning |
|---|---|---|
| `--level <levels>` | `contracts`, `model` | `contracts`, `model`, `smt`, a comma list, or `all` |
| `-t <target>` | `[build] target`, else `ts` | Tier 1 target: `ts`, `py`, `go`, `c`, `rs` (repeatable), or `all` |
| `--solver builtin\|z3\|PATH` | none | required for `--level smt`; `z3` looks up `z3` on `PATH`, other values are executable paths |
| `--seeds N` | `1000` | Tier 1 attempt budget |
| `--fuzz` | off | double the Tier 1 attempt budget |
| `--strict` | off | promote `unknown`/`assumed` obligations to errors |
| `--allow-unproven` | off | downgrade `failed` obligations to warnings; mutually exclusive with `--strict` |
| `--emit-tests` | off | generate Tier 1 property test harnesses |
| `--out DIR` | `out/verify` | output directory for `--emit-tests` |
| `--json` | off | print the receipt JSON |

Missing or failing solvers exit `2` or produce `unknown`, never a silent
downgrade. Exit codes: `0` no error-level obligation, `1` at least one
error-level obligation, `2` usage/solver error. Receipts (`--json`) use the
schema from `engineering/archive/formal-verification-design.md` §6.

## `lt check`

```sh
lt check src/
lt check --offline src/
```

Resolves the **Use declaration** graph and type-checks every entry. Diagnostics are printed with a source snippet. Exit code is `0` on success, `1` when any file fails, and `2` when the command line is invalid, a path does not exist, or no `.lt` file is found. `--offline` forbids network access; registry sources must already be in the cache or `vendor/`. An older lock version or an incomplete `lt.lock` is an error; run `lt update --all` to rewrite `lt.lock` v3. `--all-profiles` validates every defined project profile and config `.lt` file in addition to the selected profile.

## `lt run`

```sh
lt run                 # list scripts
lt run --list          # same as bare `lt run`
lt run check
lt run ci -- --watch
```

Runs project scripts declared in `[scripts]` of the **nearest** `lt.toml`, walking up
from the current directory (a workspace member's manifest wins inside that member;
there is no merge with or fallback to the workspace root). Scripts are executable
only from local project manifests: dependency `[scripts]` tables are ignored, and
no other command runs a script implicitly (no lifecycle hooks).

```toml
[scripts]
check = ["lt", "check", "src"]
ci = { argv = ["sh", "-c", "lt fmt --check src && lt check src"], cwd = ".", description = "fmt + check" }
```

- Array form is shorthand for `{ argv = [...] }`; table form requires non-empty
  `argv` of non-empty strings, with optional relative `cwd` and `description`.
  Script names match `[a-z][a-z0-9:_-]*`.
- `lt run` and `lt run --list` print script names (and descriptions) to stdout and
  exit `0`. No banner or extra output is printed.
- `argv` is passed directly to the OS, never through a shell: spaces are preserved
  and `$VAR`, globs, `&&`, and redirection are not interpreted. Use an explicit
  `["sh", "-c", "...", "sh"]` when shell syntax is needed. Arguments after `--` are
  appended verbatim to the script's argv; with `sh -c`, appended arguments become
  `$0`, `$1`, ..., so include the extra `"sh"` (`$0`) when the first extra argument
  should be `$1`.
- The child's working directory is the script's `cwd` resolved against the manifest
  directory, or the manifest directory itself when omitted. Standard streams are
  inherited; the environment is inherited plus `LT_ROOT` set to the manifest
  directory.
- The child exit code is propagated unchanged (signal termination maps to
  `128 + signal` on Unix). A spawn failure exits `1` with a stderr message. Unknown
  script names and usage errors (unknown flags, unexpected positional arguments,
  missing manifest) exit `2`, listing available scripts for unknown names.
- `lt run` is a pure dispatcher: it performs no resolution, type-checking, or
  compilation, never reads or writes `lt.lock`, and works when project sources fail
  to type-check.

## `lt call`

```sh
lt call app.greet --args '{"name": "Ana"}'
lt call app.greet --arg name='"Ana"' --json
lt call app.Point.len --args @args.json
lt call dep::math.add --args '{"a": 1, "b": 2}'
lt call app.ANSWER
lt call --list
lt call --list app
lt call --target ts app.greet --args '{"name": "Ana"}'
lt call --target py app.dec_echo --args '{"d": "12.50"}' --json
lt call --target go app.ANSWER --keep
```

Invokes a package function or evaluates a package-level binding. By default the
shared pure-Rust IR interpreter (`lt-interp`) executes the call. With
`--target <t>` (`-t <t>`) the host backend emits the selected target, runs the
configured `[native]` providers for that target, generates a runner harness,
and executes the result in the target toolchain. The host backend provides full
target fidelity (including `Decimal`, `Bytes`, `JsonNumber`, and arrays) and
supports native packages. All five targets are available: `ts`, `py`, `go`,
`c`, and `rs`.

Selectors:

| Selector | Meaning |
|---|---|
| `pkg.fn` | function in a root-project package |
| `pkg.BINDING` | package-level binding |
| `pkg.Type.fn` | receiver function whose first parameter type is `Type` |
| `dep::pkg.item` | function or binding in a dependency key from `lt.toml` |
| `dep::pkg.Type.fn` | receiver function in a dependency |

Private items are callable. `pkg.fn` works for a receiver function when exactly
one function with that name exists; `pkg.Type.fn` selects the receiver function
by its first parameter type. Ambiguous selectors exit `2` and list candidate
signatures. Generic functions, function-typed parameters/returns, and handles
are rejected with a clear error. The pure interpreter represents and evaluates
`Decimal<S, W>`, `Bytes`, and `JsonNumber` values end to end, including
`decimal.*`, `bytes.*`, `json.*`, `utf8.parse_decimal`, and `hex`/`base64`;
`lt call` accepts and returns them through the canonical JSON wire contract.

Flags:

| Flag | Default | Meaning |
|---|---|---|
| `--args <json\|@file\|->` | `{}` | one JSON object mapping parameter names to arguments; `@file` reads a file, `-` reads stdin |
| `--arg name=<json>` | — | repeatable named argument; cannot be combined with `--args` |
| `--json` | off | print the result using the type-directed JSON contract |
| `--fuel N` | `1000000` | interpreter step budget (positive integer); accepted and ignored by `--target` |
| `--entry <file>` | scan | repeatable entry override; loads only the given files plus dependencies |
| `--offline` | off | forbid network access during dependency resolution; also respected by host backend |
| `--target <t>`, `-t <t>` | interpreter | host backend target: `ts`, `py`, `go`, `c`, or `rs` |
| `--keep` | off | host backend only: retain the temporary build directory and print `lt: kept build at <path>` to stderr; requires `--target` (exit `2` otherwise) |
| `--list [package]` | — | list packages, callable functions with signatures, and bindings |

Without `--entry`, sources are discovered by scanning `*.lt` under the nearest
`lt.toml` directory, skipping `out/`, the configured `[build] out` directory,
`vendor/`, `target/`, `.git/`, `_deps/`, and `node_modules/`; nested directories
with their own `lt.toml` are skipped unless listed in the root manifest's
`[workspace] members`. `lt call` loads through the normal compiler front-end
(`Mode::Locked`) and never writes `lt.lock`. The interpreter never executes
`[native]` providers. The host backend executes `[native]` providers configured
in the root `lt.toml` for direct dependencies (the existing native-package
rules); a missing provider is an error naming the package and target.

Arguments are decoded strictly and type-directed from the declared parameter
types; the result is encoded the same way. Canonical JSON uses strings for
integers/fixed-width values and decimals, `{"ok": ...}`/`{"err": ...}` for
`Result`, `"[Variant]"` / `{"Variant": payload}` for enums, `[key, value]`
arrays in typed order for maps, arrays for fixed-size arrays and sets, and
`{"some": value}` for `Option` payloads whose inner type itself encodes `null`
(nested `Option` or a no-result representation). The host backend validates and canonicalizes
arguments on the Rust side before creating any temporary directory, running
providers, or invoking the toolchain, so argument errors exit `2` without side
effects. Default non-`--json` output uses the language structural `Display` format for
every value, including host-only `Decimal` (for example `1.50`), `Bytes` (for
example `Bytes(0, 1, 255)`), and `JsonNumber` (its exact lexeme). `--json`
always prints canonical JSON (`Decimal` as a canonical string, `Bytes` as a
byte-integer array, `JsonNumber` as its raw JSON number). Diagnostics go to
stderr; stdout carries only the result.

Host backend (`--target`): the temporary build directory lives under
`std::env::temp_dir()` (normally `/tmp`; `$TMPDIR` on Unix) with a name of the
form `lt-call-<target>-<pid>-<nanos>`, created exclusively and laid out like
`<temp>/<target>/...` plus runner sources and native-provider staging under the
same temp root. Nothing is written under the project's `out/` or configured
`[build] out`. The directory is removed after the run on both success and
failure, with best-effort cleanup on `SIGINT`/`SIGTERM`; `--keep` retains it and
prints its path to stderr. Each target invokes its toolchain from `PATH`:

| Target | Runner invocation |
|---|---|
| `ts` | `node --experimental-strip-types` (Node.js 22.12 or newer) |
| `py` | `python3 runner.py` |
| `go` | `go run ./_lt_runner` |
| `c` | `cc -std=c11 -O2 -I . <sources> -lm` then the compiled binary |
| `rs` | `cargo run --quiet --example lt_runner` (`CARGO_TARGET_DIR` inside the temp root) |

A missing toolchain or a runner/compile failure exits `1` with stderr
diagnostics and cleans the temporary directory.

Exit codes: `0` success (including a returned `Result.Err` or `None`), `1`
runtime/evaluation failure (fuel exhausted, recursion limit, unsupported
construct, native item under the interpreter, compile/target diagnostics,
missing toolchain, runner failure), `2` usage/selector error, ambiguous/unknown
selector, invalid `--args` JSON, or argument type mismatch.

Native packages under the interpreter: type-only native packages
(structs/enums with no implementation-bearing items) round-trip normally.
Selecting an implementation-bearing native procedure/binding directly fails in
preflight with a hint; an ordinary function that reaches a native call fails at
call time with the native module/item/kind, call stack
(`app.greet -> fs.echo`), and hints to use `lt call --target ts ...`. Branches
that avoid the native call succeed. Under `--target ts` the configured provider
is run and the call works normally.

## `lt fmt`

```sh
lt fmt src/ tests/
lt fmt --check src/
```

`lt fmt` rewrites files in the canonical form. `lt fmt --check` prints the files that differ and exits `1` without writing. Formatting is idempotent.

## `lt build`

```sh
lt build -t ts src/money.lt
lt build -t py src/money.lt --out out
lt build -t c  src/money.lt --out out
lt build -t rs src/money.lt --offline
```

| Flag | Default | Meaning |
|---|---|---|
| `-t`, `--target` | entry's `[build.packages]` target, else `[build] target`, else `ts` | `ts`, `py`, `go`, `c`, or `rs` |
| `--out` | `[build] out`, else `out` | output root; the target name is appended |
| `--offline` | off | forbid network access |
| `--no-ownership` | off | disable the ownership pass, so build-up loops copy |

`build` writes the library package only. Test declarations stay out of the output. It never writes `lt.lock`. With `--offline`, git and registry sources resolve only from `vendor/` or the cache.

With no entry argument, `lt build` builds every entry configured in `[build.packages]`, grouped by target in first-appearance target order, and stops on the first failed target group. An explicit entry can be a file path or a package identity (`<package>` or `<dependency>/<package>`); its configured `[build.packages]` target beats `[build] target`, and an explicit `-t` beats both. `[build.packages]` keys must name root packages or packages from direct dependencies, never `std` or native packages; manifest loading validates target names and key shape, while `lt build` resolves package existence and direct-dependency membership.

Unless an explicit `-t`/`--target` is given, `lt build` validates the loaded non-`std` package closure against explicit `[build.packages]` targets for both grouped builds and single-entry builds by file path or package identity: if a loaded package has a configured target different from the active target, the build fails with an error naming the package identity, its configured target, and the active target. Packages without a `[build.packages]` entry inherit the active target and may compile separately into closures for different targets. An explicit `-t`/`--target` overrides configured targets and skips this closure conflict validation. Closure conflict validation applies to `lt build` only; `lt check` remains target-independent, and `lt test`, `lt api`, and `lt verify` use `[build] target` and ignore `[build.packages]`.

## `lt api`

```sh
lt api src/money.lt
lt api --offline src/money.lt
lt api --target ts src/money.lt
```

Prints the `api` contract manifest as deterministic JSON. Only `api` declarations are listed; see [the API surface design](design/api-surface.md) for the manifest shape. `api abi` declarations additionally carry `"abi": true` and the program carries top-level `"abi_version": 1` when any ABI declaration is present, on every target including non-C targets that emit them as ordinary native `api` ([C ABI design](design/c-abi.md)).

| Flag | Default | Meaning |
|---|---|---|
| `--offline` | off | forbid network access |
| `--target` | `[build] target`, else canonical | `ts`, `py`, `go`, `c`, or `rs`: map names and types to that target |

Without `--target`, the manifest uses canonical source-level names and types. With `--target`, types are always mapped to the selected target; names are mapped where that target requires it (function/field/parameter names as appropriate; `UPPER_SNAKE_CASE` bindings map to `MAX_AMOUNT` in TypeScript/Python/C/Rust and `MaxAmount`/`maxAmount` in Go; Rust keeps canonical names; variant names remap for Python and Go). For C, item names use `<package>_<name>`, parameters use `l_*`, fields are unchanged, and types use `lt_*`/`Lt_*` spellings.

## `lt test`

```sh
lt test -t ts tests/*.lt --out out/conf --run
```

| Flag | Default | Meaning |
|---|---|---|
| `-t`, `--target` | `[build] target`, else `ts` | `ts`, `py`, `go`, `c`, or `rs` |
| `--out` | `[build] out`, else `out` | output root; the target name is appended |
| `--run` | off | run `vitest`, `pytest`, `go test`, the C test binary, or `cargo test` |
| `--usage` | off | emit a calling example per package (all five targets) |
| `--offline` | off | forbid network access |
| `--no-ownership` | off | disable the ownership pass (`scripts/ownership-differential.sh` compares both forms) |

Test declarations use a `snake_case` identifier name (`name :: test { ... }`, no string title) that shares the package namespace and collision rules; target test function names derive from that identifier, and TypeScript display labels humanise underscores to spaces.

`lt test` reads `[build] target` as its default target and ignores `[build.packages]`; pass `-t` to override it.

Without `--run`, the generated files are written and the command prints the native command to run. `--usage` is used by the playground corpus and works on every target: C writes `usage/<package>.c` and links the generated `liblt.a`; Rust writes `examples/<package>.rs` and runs with `cargo run --example`; Python writes `usage/<module>.py` and runs from the output root as `python -m usage.<module>` (so the example needs no `sys.path` setup of its own).

## Project profiles and config inputs

A **Project profile** is a named configuration layer declared inline as
`[profiles.<name>]`, in `lt.profiles/<name>.toml`, or in a pure-LT
`lt.profiles/<name>.lt` file. The static `lt.toml` stays mandatory, and each
profile name has one definition per manifest. Profiles compose with `extends`
within the same manifest; maps deep-merge, scalars and arrays replace, and
`remove = ["dotted.path"]` deletes inherited paths after the layer applies.
Profiles override `[build]`, `[dependencies]`, `[native]`, `[scripts]`, and
`[api]`; `[package]` and `[workspace]` stay global, and unknown fields are
errors.

Selection precedence is repeatable `--profile <name>`, then comma-separated
`LT_PROFILE`, then root `[profile] default`. An explicit `--profile` replaces
lower-precedence selection; selecting nothing uses base config. Explicit CLI
flags such as `-t`, `--out`, and `--no-ownership` override merged config.
Profile-aware commands are `check`, `build`, `test`, `call`, `api`, `verify`,
`run`, `add`, `remove`, `update`, `vendor`, `publish`, `playground`, and `lsp`;
`migrate` follows the selected manifest config. `fmt` and `init` remain
profile-agnostic. `lt run` reads scripts from effective config and exports the
active list as `LT_PROFILE` to child processes.

Profile names are global across a workspace root and its members: root profiles
apply workspace-wide, a same-named member profile overrides only that member
manifest before the workspace merge, `extends` stays manifest-local, and only
the root may set `[profile] default`.

`lt.config.lt` and profile `.lt` files are optional **Config overlay**s: pure,
`std`-only LT functions `config`/`profile :: (ctx: ConfigContext) -> ConfigOverlay`
evaluated above the static layers. `ConfigContext` carries the command, active
profiles, current profile, absolute project root, and repeatable
`--config-var key=value` inputs. Overlays cannot define profiles or change
identity sections. `lt check` type-checks every config and profile `.lt` file
even when unselected; `lt check --all-profiles` checks every profile,
`lt update --all` refreshes every profile dependency graph, and
`lt vendor --all-profiles` vendors all graphs. `lt publish` validates every
profile and relevant command context and archives `lt.toml`, `lt.config.lt`,
and `lt.profiles/**`.

The lockfile is version 3: `lt.lock` stores a resolved graph per effective
profile stack (`[[graph]]`, with `profiles = []` for base). See
[Project profiles guide](guide/profiles.md) and the
[Pure-LT config design](design/pure-lt-config.md).

## Dependencies

```sh
lt add foo --git https://github.com/foo/bar --version "^1.2"
lt add foo --git https://github.com/foo/bar --version "^1.2" --root packages/foo
lt add utils --path ../utils
lt add money --registry main --version "^1.2"
lt remove foo
lt update foo
lt update --all
lt vendor
lt vendor --offline
lt vendor packages/app
```

- `add` writes the dependency to `lt.toml`. `--root` selects a subdirectory inside the checkout. `--version` is required for `git` and `registry` sources, and `--registry <name>` selects a named registry from user config.
- `remove` deletes it from `lt.toml` and `lt.lock`.
- `update` resolves versions and rewrites `lt.lock`; `--all` walks every profile graph. `lt update --all` is also the repair command when an older `lt.lock` is rejected.
- Without a profile, `add` and `remove` edit the base manifest. With exactly one `--profile`, they edit that inline or TOML profile definition; generated `.lt` profiles cannot be rewritten, and multiple profiles require `--base` to force base editing.
- `vendor` copies locked git and registry sources into `vendor/` for offline builds. Positional paths select the project root; without them the current project is used. `--offline` allows only `vendor/` and the cache; `--all-profiles` vendors every profile graph.
- `build`, `check`, `test`, and `vendor` never write `lt.lock`; only `add`, `remove`, and `update` do.

### Registries and configuration

Named registries live in `~/.config/lt/config.toml` (`XDG_CONFIG_HOME` is respected and `LT_CONFIG` overrides the path):

```toml
default = "main"

[registries.main]
index = "https://registry.example/index"
transparency_log = "https://registry.example/log" # optional
transparency_checkpoint = "<seq:hash>" # optional
```

`lt add --registry`, `lt publish`, and `lt yank` use `--registry <name>`; when omitted they use the configured `default` registry. Registry names and canonical index URLs are stored in `lt.toml`/`lt.lock`; tokens never are. Authentication resolves from `LT_TOKEN_<REGISTRY_NAME_UPPER>` first, then `~/.config/lt/credentials.toml` (`[registries] name = "token"`), which must have mode `0600`. `file://` indexes are allowed for local/test registries; plain `http://` is allowed only on loopback (`localhost`, `127.0.0.1`, `[::1]`) or with `LT_ALLOW_INSECURE_REGISTRY=1`.

The sparse registry protocol uses `<index>/<package>.json` index metadata and immutable `<index>/<package>/<version>.tar.gz` archives; the client verifies the SHA-256 checksum and rejects unsafe archives. Archives contain `lt.toml`, `.lt` files, and all regular non-hidden files under `native/**` recursively at the package root, excluding `vendor/`, `.git`, hidden directories/files, symlinks, and build output. Registry archives are immutable; republishing an existing version is rejected.

### Resolution and lock v3

Semver requirements support `^`, `~`, `=`, `*`, `>=`, `<=`, `>`, `<`, and `!=`, combined with comma-separated AND, plus exact tags and 40-hex commits. Pre-release versions match only when the requirement names a pre-release. Resolution backtracks, prefers locked versions when they still satisfy all requirements and are not movable, and reports conflict traces naming every involved parent, source, and range. One version per source per effective profile graph is enforced; multi-version per source is deferred to Phase 5.

`lt.lock` is `version = 3` with stable node IDs (`git+<canonical-source>#<commit>`, `registry+<canonical-index>#<package>@<version>`, `path+<relative-path>`) and one `[[graph]]` per effective profile stack (`profiles = []` for base). Older lock versions (v1/v2) or an incomplete lock are rejected with `lt update --all` as the repair command. `lt update <key>` moves that key and its transitive closure in the selected profile graph; other locked sources stay pinned unless their requirement makes the pin invalid. Build, check, test, and vendor verify the lock and checksums without selecting versions or writing the lock.

### Workspaces

A root `lt.toml` may declare `[workspace] members = ["packages/lib", "packages/app"]`. Member `[dependencies]` tables merge with the root table; the same key with a different spec is an error naming both manifests. One `lt.lock` lives at the workspace root: `lt add`, `lt remove`, and `lt update` operate on the merged table and write the root lock, and no member-local lock is created. Running `lt check`, `lt build`, `lt test`, or `lt vendor` from a member or the workspace root discovers the workspace root and its lock.

See [Packages and dependencies](package-manager.md), the [language specification](spec.md) §13 for v6 **Use declarations** and **Exposure**, [import v4](import-v4.md) for package identity and addressing, the [import v3 dependency design](import-v3.md), and the [dependency management v2 design](design/dependency-v2.md).

## Native packages and provider configuration

A package may be declared `name :: native { ... }`; it is interface-only
(bodyless procedures and typed bindings without initializers), and the compiler
emits its types, public wrappers, names, and `api` boundary handling. When a
native package has implementation-bearing items, each selected target needs a
root-configured provider. Type-only native packages need no provider. The full
normative protocol is in [Native packages and compiler plugins](design/native-packages.md).

Providers are executable only from the root project's `lt.toml` under
`[native]`:

```toml
[native."fs"]
ts = ["node", "native/fs-plugin.mjs"]

[native."acme/fs"]
ts = { argv = ["node", "native/fs-plugin.mjs"], cwd = "dependency", managed = true }
py = { argv = ["python3", "native/fs_plugin.py"], cwd = "root" }
```

- Keys are `<package>` for a root package or `<dependency>/<package>` for a direct dependency.
- Target keys are `ts`, `py`, `go`, `c`, and `rs`. Values are argv arrays (never shell strings) or tables with `argv`, optional `cwd = "root"|"dependency"`, and optional `managed = true|false`. `cwd = "dependency"` is valid only for dependency keys.
- Only root `lt.toml` is executable provider configuration. Dependency `[native."<package>"]` entries are passive metadata; `lt add` and `lt update` synchronize valid direct-dependency declarations into root as `managed = true`, `cwd = "dependency"` entries, and `lt remove <key>` deletes all `[native."<key>/*"]` entries. Manual entries are never modified and win conflicts. There is no `lt install` command.
- `lt check`, `lt fmt`, LSP, and `lt api` never execute providers. `lt build` and `lt test` run the configured provider only for implementation-bearing native packages in the selected target; a missing provider is an error naming the package and target. Providers from transitive dependencies are unsupported; declare the dependency directly at root.
- Providers are invoked with `--contract <json>` and `--out <staging-dir>` and write `result.json`; generated files are validated and committed atomically. Publishing ships regular `native/**` assets and rejects provider path arguments outside `native/`.

## lt publish

```sh
lt publish
lt publish --registry main
lt publish --registry main --attestation dist/attestation.json
lt publish --registry main --oidc
```

Publishes the current project as an immutable registry package version.

| Flag | Default | Meaning |
|---|---|---|
| `--registry <name>` | configured default | named registry from user config |
| `--attestation <file>` | none | upload an optional attestation bundle and record its digest in the index and lock |
| `--oidc` | off | exchange an OIDC token (`LT_OIDC_TOKEN`, or GitHub Actions `ACTIONS_ID_TOKEN_REQUEST_URL`/`TOKEN`) for a short-lived publishing token |

- Requires `[package]` with `name`, `version`, and `license`.
- Rejects packages with `path` or `git` dependencies: published packages may depend only on registry packages with version requirements.
- Sends the archive only when `lt publish` is explicitly invoked; `lt build` and `lt check` never publish.
- Authentication uses the registry token described under [Registries and configuration](#registries-and-configuration); `--oidc` posts the token to `<index>/api/oidc/exchange` and uses the returned short-lived token.

## lt yank

```sh
lt yank money@1.2.0
lt yank money@1.2.0 --registry main
```

Marks a published registry version as yanked through `POST <index>/api/yank/<package>/<version>`. New resolution and `lt update` skip yanked versions; an existing lock entry that uses a yanked version stays usable in `Locked` mode with a warning, and a new exact pin to a yanked version is rejected. Deletion of published versions is not supported. Use `--registry <name>` or rely on the configured default registry.

## `lt migrate`

```sh
lt migrate              # report v3 imports that need rewriting
lt migrate --write      # rewrite them in place
lt migrate --write --split
lt migrate --write src/ # restrict the scan to src/
```

With no path, `migrate` scans the current directory and skips `target/`, `out/`, `vendor/`, and `.git/`. `--write` rewrites v3 file-path specifiers to package-addressed imports in v6 `use` syntax (and trailing `expose` clauses for migrated re-exports) and updates `lt.toml` when migration introduces a dependency. Old v4/v5 source spellings are diagnosed, not migrated. `--split` also splits a file that contains multiple packages into one file per package. Ambiguous cases are rejected.

## `lt ast` and `lt ir`

```sh
lt ast src/money.lt tests/conformance/basics.lt
lt ir src/money.lt
```

`ast` accepts one or more files; `ir` takes one entry. Both print a Rust debug representation to stdout. They are debugging aids, not a stable format.

## `lt lsp`

```sh
lt lsp
```

An LSP server over stdio: diagnostics, hover, definition, references, completion, signature help, symbols, highlights, formatting, rename, and use-declaration quick fixes.

## `lt playground`

```sh
lt playground
lt playground --root playground --out out/corpus.json
lt playground --allow-stale
```

Writes the playground corpus as one JSON document at `out/corpus.json`: every case's
sources and metadata, the tutorial curriculum order, feature coverage, per-target
status, and recorded stdout. The
documentation site consumes it from `site/public/assets/playground/corpus.json`; the
`content` script in `site/package.json` refreshes it with `--allow-stale`. `--allow-stale`
permits writing when `evidence.json` does not match the current cases.

Per-case status and usage output cover all five targets. `evidence.json` records the
conformance counts and the recorded case output for every target, so the site reports
the full five-target state. The site compiles sources itself with `lt-wasm`, so the
corpus carries no generated code. Usage examples appear under `usage/<target>/` and
`examples/`, outside the `[build] out` tree.

Each `[[feature]]` in `playground/features.toml` declares a `group` — `basic`
(core values, operators, bindings, functions, classes, enums, control flow),
`advanced` (collections, generics, closures, use declarations, JSON/JSX, `api` contracts),
or `debugging` (diagnostics and test assertions). A missing or unknown group is an error.

`playground/curriculum.toml` defines the tutorial order. Each `[[chapter]]` has an
`id`, `title`, optional `intro`, and an ordered `cases` list; `lt playground` rejects
unknown or duplicate case ids and requires every case to appear exactly once. A case's
sidecar `.toml` may add `try` (a hands-on prompt) and `docs` (a site path). The playground
tree shows the chapters with numbered lessons, visited progress, and previous/next
navigation.

In the playground, `lt.toml` is an editable virtual file: `[build] out` decides the
displayed output root, and `[dependencies]` resolves `path` entries from the same file
set. Git dependencies stay offline-only.

## Exit codes

| Code | Meaning |
|---|---|
| `0` | success |
| `1` | compilation, formatting, dependency, registry, or test failure; `lt run` spawn failures |
| `2` | invalid command line; `check`, `fmt`, and `migrate` also use `2` for a missing path or an empty scan; `lt run` also uses `2` for an unknown script or missing manifest |
