# Package manager

The dependency, manifest, resolver, registry, workspace, and lock design is
specified in [`design/dependency-v2.md`](design/dependency-v2.md); package
identity and addressing are in [`import-v4.md`](import-v4.md); current
dependency-binding syntax is the v6 **Use declaration** (`spec, spec :: use ["key"]`)
in the [language specification](spec.md) §13 (the [`import-v5.md`](import-v5.md)
ledger records the historical v5 spelling, and visibility/Exposure lives in the
trailing `expose` block). This page is the operational summary.

- External dependencies are declared in `lt.toml` (`[dependencies]`), not in
  use declarations. **Use declarations** name packages, not files: a local use
  names the package directly, and an external use adds a trailing dependency key
  string (for example `post { Post } :: use "blog"`).
- Sources are `git` (`https`/`ssh`), local `path`, and optional `registry`.
  `lt.lock` is version 2 and is written only by `lt add`, `lt remove`, and
  `lt update`; `lt build`, `lt check`, `lt test`, and `lt vendor` are read-only.
- The resolver backtracks with extended semver ranges, pre-release opt-in, and
  conflict explanations, while keeping one version per source per build.
  Multi-version per source is deferred to Phase 5.
- Cache: `$XDG_CACHE_HOME/lt` or `~/.cache/lt` (`LT_CACHE_DIR` overrides the
  cache root). `lt vendor` copies locked git and registry sources into
  `vendor/` for offline builds. `--offline` allows only `vendor/` and cache
  sources.
- Commands: `lt add`, `lt remove`, `lt update <key>|--all`, `lt vendor`,
  `lt publish`, and `lt yank`. See [`cli.md`](cli.md).
- Implementation-bearing native packages (`name :: native { ... }`) require
  root-configured provider entries under `[native]`; type-only native packages
  need no provider. Dependency-declared providers are passive metadata
  synchronized by `lt add`/`lt update`. See [Native packages and provider
  configuration](cli.md#native-packages-and-provider-configuration) and the
  [native packages design](design/native-packages.md).

## Manifest (`lt.toml`)

```toml
[package]
name = "money"
version = "1.2.0"
license = "MIT"

[workspace]
members = ["packages/app", "packages/lib"]

[scripts]
check = ["lt", "check", "src"]
ci = { argv = ["sh", "-c", "lt fmt --check src && lt check src"], description = "fmt + check" }

[dependencies]
acme = { git = "https://github.com/acme/lt-lib", version = "^1.2" }
utils = { path = "../utils" }
money = { registry = "main", version = "^1.2" }
```

Rules:

- A dependency key matches `[a-z][a-z0-9_]*` and names exactly one source:
  - `git` (`https` or `ssh`) requires `version`; optional `root` selects a
    subdirectory inside the checkout.
  - `path` is a relative directory; optional `root` selects a subdirectory.
  - `registry` requires `version` and a registry name (matching
    `[a-z][a-z0-9_-]*`) configured in the user config.
- `root` is supported for `git` and `path` sources.
- `[package]` is all-or-nothing: when present, `name`, `version` (semver), and
  `license` are required. The package name matches `[a-z][a-z0-9_]*`.
- `[workspace] members` lists relative paths inside the workspace root. Each
  member must contain `lt.toml`; absolute paths and `..` escapes are rejected.
- `[build] out` is the default output root for `lt build`/`lt test`; `--out` overrides it.
- `[build] target` is the default Target (`ts`, `py`, `go`, `c`, or `rs`) for
  `lt build`, `lt test`, `lt api`, and `lt verify` when no explicit `-t` is passed.
- `[build.packages]` maps a **Build entry** identity `<package>` or
  `<dependency>/<package>` to a Target. Dependencies must be direct and `std` and
  native packages are rejected. With no entry argument, `lt build` builds every
  configured entry grouped by target; an explicit entry uses its configured
  target, then `[build] target`, then `ts`, and an explicit `-t` wins. Manifest
  loading validates target names and key shape; `lt build` resolves package
  existence and direct-dependency membership. `lt test`, `lt api`, and `lt verify`
  use only `[build] target`.
- `[api] boundary` sets the default **Boundary mode**.
- `[scripts]` declares local project workflow commands run by `lt run`. Script
  names match `[a-z][a-z0-9:_-]*`; an entry is either an argv array (shorthand for
  `{ argv = [...] }`) or a table with required non-empty `argv` of non-empty
  strings, optional relative `cwd`, and optional `description`. Unknown fields or
  invalid values are manifest errors naming the script and field. Argv is passed
  directly to the OS with no shell interpretation. Scripts are executable only from
  local project manifests (workspace root or member; nearest manifest only, no
  merge); dependency `[scripts]` are ignored, there are no lifecycle hooks, and
  other commands never run scripts implicitly. `lt add`/`remove`/`update` preserve
  `[scripts]` when rewriting `lt.toml`, and `lt publish` archives the manifest
  as-is. Older `lt` binaries ignore the unknown `[scripts]` table.
- Project profiles may override `[build]`, `[dependencies]`, `[native]`,
  `[scripts]`, and `[api]` for a run; `[profile] default` selects the root
  default profile. See [Project profiles and pure-LT config](#project-profiles-and-pure-lt-config).
- `[native]` is root-only executable provider configuration. Keys are
  `"<package>"` for a root native package or `"<dependency>/<package>"` for a
  direct dependency; target keys are `ts`, `py`, `go`, `c`, and `rs`; values
  are argv arrays or tables with `argv`, optional `cwd = "root"|"dependency"`,
  and optional `managed`. Dependency manifests may declare `[native."<package>"]`
  as passive metadata only; `lt add`/`lt update` synchronize direct-dependency
  declarations into root as managed entries and `lt remove` cleans them.
- `lt add` writes explicit `registry = "name"`; no registry URL or credential
  is written to committed files. When `--registry` is omitted and a default
  registry is configured, `lt add` resolves that default and still writes the
  explicit name. From a workspace member, `lt add` updates that member's
  manifest; adding a key already declared in another workspace manifest is an
  error.

## Project profiles and pure-LT config

- A **Project profile** is a named layer declared inline under
  `[profiles.<name>]`, in `lt.profiles/<name>.toml`, or in a pure-LT
  `lt.profiles/<name>.lt` file. Each profile name has one definition per
  manifest; duplicate definitions are errors.
- Profiles may override `[build]`, `[dependencies]`, `[native]`, `[scripts]`,
  and `[api]`. `[package]` and `[workspace]` are identity sections and cannot be
  overridden or removed. Unknown fields are rejected.
- `extends = [...]` composes profiles inside the same manifest (no cycles, no
  cross-manifest extension). Maps deep-merge; scalars and arrays replace;
  `remove = ["section.path"]` removes dotted paths after the layer merges.
  Setting and removing the same path in one layer is an error.
- Selection is repeatable `--profile <name>`, then comma-separated
  `LT_PROFILE`, then root `[profile] default`; an explicit `--profile` replaces
  the lower-precedence selection, and no selection uses base config. Explicit
  CLI flags (`-t`, `--out`, `--no-ownership`) override merged config.
- Profile-aware commands are `check`, `build`, `test`, `call`, `api`, `verify`,
  `run`, `add`, `remove`, `update`, `vendor`, `publish`, `playground`, and `lsp`;
  `migrate` follows the selected manifest config, while `fmt` and `init` remain
  profile-agnostic. `lt run` reads `[scripts]` from effective config and exports
  the active list as `LT_PROFILE` to child processes.
- Workspace profile names are global across root and members. Root profiles
  apply workspace-wide; a same-named member profile overrides only that member
  manifest before the workspace merge. `extends` stays manifest-local, and only
  the root may set `[profile] default`.
- `lt add` and `lt remove` edit base config without a profile, edit an inline or
  TOML profile with exactly one `--profile`, reject generated `.lt` profile
  edits, and require `--base` when multiple profiles are selected.
- `lt.config.lt` and `lt.profiles/<name>.lt` are optional **Config overlay**s:
  pure, `std`-only LT functions `config`/`profile :: (ctx: ConfigContext) ->
  ConfigOverlay`. `ConfigContext` carries `command`, `profiles`, `profile`,
  `root`, and `vars` from repeatable `--config-var key=value` inputs. Overlays
  cannot define profiles or change identity sections; unavailable imports and
  impure std packages fail with file/line diagnostics. `lt check` type-checks all
  config and profile `.lt` files even when unselected. Member overlays apply
  before the workspace merge, and the root config overlay applies last
  workspace-wide.
- `lt check --all-profiles` checks every profile; `lt update --all` refreshes
  every profile graph; `lt vendor --all-profiles` vendors every graph.
  `lt publish` validates every profile and relevant command context, requires
  registry-only dependencies in every profile, and archives `lt.toml`,
  `lt.config.lt`, and `lt.profiles/**`.
- See the [Project profiles guide](guide/profiles.md) and the
  [Pure-LT config design](design/pure-lt-config.md).

## Workspaces

- The effective workspace dependency table is the root `[dependencies]` merged
  with each member manifest's `[dependencies]`. The same key with the same
  spec is accepted; the same key with different specs is an error naming both
  manifests.
- One `lt.lock` lives at the workspace root. `lt update --all`,
  `lt update <key>`, `lt add`, and `lt remove` operate on the merged table and
  write the root lock.
- Running `lt check`, `lt build`, `lt test`, or `lt vendor` from inside a
  member or with an entry under the workspace root discovers the workspace
  root and its lock. Member `.lt` files load as part of the root dependency
  tree; no per-member lock is written.
- Member publishing metadata is not inherited beyond each member manifest's
  own `[package]`.

## Resolver and semver

- A source's candidate set:
  - `path`: the single live manifest.
  - `git`: semver tags, exact tags, or 40-hex commits from
    `git ls-remote --tags`; branches are rejected.
  - `registry`: versions from the sparse index metadata.
- Semver ranges support `^`, `~`, `=`, `*`, `>=`, `<=`, `>`, `<`, and `!=`,
  combined with comma-separated AND. Exact tags and 40-hex commits remain
  valid. Pre-release versions match only when some comparator in the
  requirement names a pre-release (or the requirement itself is that
  pre-release). Invalid range syntax is a manifest error, never silently
  treated as an exact tag.
- Backtracking resolution prefers the locked version when it satisfies all
  requirements and is not movable; otherwise it tries the highest version
  first. Contradictory requirements backtrack. When no solution exists, the
  error reports every involved parent, source, and range, plus whether a
  yanked or pre-release version would have matched.
- `lt update <key>` moves only that key and its transitive closure; other
  locked sources stay pinned unless their requirement makes the pin invalid.
  `lt update --all` re-resolves the whole graph.
- `Locked` mode (build/check/test/vendor) never selects a version. It verifies
  that the lock satisfies the manifest and that files and checksums match;
  otherwise it errors with the repair command.
- One version per source per build stays enforced.

## Lock v3 (`lt.lock`)

```toml
version = 3

[[graph]]
profiles = []

[[graph.root]]
key = "money"
id = "registry+https://registry.example/index#money@1.2.0"

[[graph]]
profiles = ["ci"]

[[graph.root]]
key = "money"
id = "registry+https://registry.example/index#money@1.2.0"

[[package]]
id = "registry+https://registry.example/index#money@1.2.0"
source = "registry+https://registry.example/index#money"
kind = "registry"
registry = "https://registry.example/index"
version = "1.2.0"
checksum = "<sha256 of the .tar.gz archive>"
root = "."
yanked = false
attestation = "<sha256 of attestation bundle>" # optional

[[package.files]]
path = "src/money.lt"
sha256 = "..."

[[package.dependencies]]
key = "bar"
id = "registry+https://registry.example/index#bar@2.0.0"
requirement = "^2.0"
registry = "https://registry.example/index" # only when different from parent
```

Rules:

- `version = 3` is required. Any other version (including lock v1 and v2) is
  rejected with an error telling you to run `lt update --all`; there is no
  migration path.
- Each `[[graph]]` is keyed by its ordered effective profile stack
  (`profiles = []` for base; for example `profiles = ["base", "ci"]`). Its
  `[[graph.root]]` maps root dependency keys to node IDs. Package nodes are
  shared across graphs when resolutions are identical.
- Node IDs are stable:
  - `git+<canonical-source>#<commit>`
  - `registry+<canonical-index>#<package>@<version>`
  - `path+<relative-path>`
- Every dependency edge points to an existing node ID; `id` is unique, and one
  version per source applies within each graph.
- Git nodes are content-addressed by commit. Registry nodes include the
  canonical index URL, package name, version, archive `checksum`, and optional
  `attestation` digest. `url` keeps the actual clone/download base URL while
  `source` is transport-independent.
- Path nodes are live: `commit`/`checksum` are absent and their files are not
  verified, but they still appear in the graph for pruning.
- `files` lists every `.lt` file under the package root with its SHA-256.
  Hidden directories, `.git`, `target/`, `vendor/`, and symlinks are skipped.
- A yanked registry version already present in the lock stays usable in
  `Locked` mode with a warning. Fresh resolution and `lt update` skip yanked
  versions unless the requirement is an exact version that is already locked;
  new exact pins to yanked versions are rejected.
- Only `lt add`, `lt remove`, and `lt update` write `lt.lock`. `lt build`,
  `lt check`, `lt test`, and `lt vendor` never modify it.

## Registry and publishing

Named registries and an optional default live in the user config
(`~/.config/lt/config.toml`; `XDG_CONFIG_HOME` is respected and `LT_CONFIG`
overrides the path):

```toml
default = "main"

[registries.main]
index = "https://registry.example/index"
transparency_log = "https://registry.example/log" # optional
transparency_checkpoint = "<seq:hash>" # optional
```

- Registry names are configured locally; `lt.toml` and `lt.lock` store the
  registry name or canonical index URL, never credentials. Index cache entries
  are keyed by the canonical index URL as well as the package name.
- Authentication tokens resolve from `LT_TOKEN_<REGISTRY_NAME_UPPER>` first,
  then `~/.config/lt/credentials.toml` (`[registries] name = "token"`). The
  credentials file must have mode `0600` (no group/other permissions).
- The protocol is static sparse HTTP under the configured index URL:
  - `GET <index>/<package>.json`: `format: 1` index metadata with versions,
    archive `checksum`, `yanked`, dependency requirements, and optional
    attestation URL/digest.
  - `GET <index>/<package>/<version>.tar.gz`: immutable gzip tar archive.
  - `POST <index>/api/publish/<package>/<version>`: authenticated archive
    upload (`201` create, `409` existing version, `401`/`403` auth failure).
  - `POST <index>/api/yank/<package>/<version>`: authenticated yank toggle
    with body `{"yanked":true}` or `{"yanked":false}`.
  - `POST <index>/api/oidc/exchange`: authenticated OIDC token exchange.
- `file://` indexes are allowed for local/test registries. Plain `http://` is
  allowed only on loopback (`localhost`, `127.0.0.1`, `[::1]`) or with
  `LT_ALLOW_INSECURE_REGISTRY=1`.
- Registry packages are immutable per version: republishing is rejected and
  deleting a version is not supported; `lt yank` is the removal tool. One
  package version is one dependency instance containing `lt.toml` and all
  `.lt` files at the package root, excluding `vendor/`, `.git`, hidden
  directories, and build output; there are no include/exclude globs.
- The client verifies the archive SHA-256 against the index checksum before
  extraction and rejects unsafe archive entries (absolute paths, `..`,
  symlinks, hardlinks, devices). Archives extract into a temporary directory
  moved atomically into the content-addressed cache.
- `lt publish` requires `[package]` and rejects packages with `path` or `git`
  dependencies: published packages may depend only on registry packages with
  version requirements. Publishing sends an archive only when `lt publish` is
  explicitly invoked; `lt build` never publishes.
- Trust extensions are optional: `--attestation <file>` records a digest in
  the index and lock, and resolution fetches and verifies the attestation bundle
  when the index lists both its URL and SHA-256; local attestation inputs are
  validated before publishing, and a retry after a post-publish attestation
  failure reuses the immutable version. `--oidc` exchanges a short-lived OIDC
  token for a publishing token, and a configured transparency log can be checked
  against a stored checkpoint. No central authority is mandatory.
- Cache layout: archives at `cache/blobs/sha256/<first2>/<sha256>`, extracted
  registry trees at `cache/registry/src/<sha256>/`, and git checkouts at
  `cache/checkouts/<source-hash>/<commit>/`. `lt vendor` copies locked git and
  registry sources under `vendor/`; `--offline` makes `vendor/` and the cache
  the only allowed sources.

## Phase 5 (deferred)

Multi-version per source is not implemented. It remains conditional on real
ecosystem demand: only semver-incompatible majors may coexist, output would
live under `_deps/<key>/<major>/...`, and lock v3 node IDs already leave room
for multiple nodes per source without another lock version bump. See the
[decision ledger](design/dependency-v2.md) for details.
