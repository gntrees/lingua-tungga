# LT dependency management v2 — decision ledger and plan

> **Historical lock note:** This design records the `lt.lock` v2 format.
> Project profiles (0.20.0) extended the lockfile to version 3 with a resolved
> graph per effective profile stack; see [Project profiles](project-profiles.md)
> and [ADR 0007](../adr/0007-project-profiles.md).
>
> **Status: in effect; Phases 1–4 shipped in 0.17.2, Phase 5 is not implemented.**
> This document supersedes the dependency, manifest, and lock design in
> [`docs/import-v3.md`](../import-v3.md). Current dependency-binding syntax is the
> v6 **Use declaration** (`spec, spec :: use ["key"]`, [spec.md](../spec.md) §13;
> historical v5 ledger: [`import-v5.md`](../import-v5.md)); package identity and
> addressing remain the v4 model ([`import-v4.md`](../import-v4.md)):
> `(dependency, package name)`, package-scoped dependency declarations inside
> package blocks, and file paths/URLs rejected. Native package provider metadata
> and `native/**` archive/lock handling are also implemented; see
> [`native-packages.md`](native-packages.md).

The change in one sentence: **keep the v1 discipline (one version per source,
read-only lock, offline-first) and add a backtracking resolver, lock v2 with
stable node IDs, an optional sparse registry, workspace support, and the trust
hooks needed for a public registry later.**

## 1. Scope and non-goals

In scope (Phases 1–4):

1. **Phase 1 — Resolver + lock v2:** PubGrub-equivalent backtracking resolver,
   richer semver ranges, pre-release opt-in, clear conflict traces, lock v2
   with stable node IDs, read-only build/check preserved.
2. **Phase 2 — Registry:** static sparse HTTP registry protocol, client fetch,
   `lt publish`, `lt yank`, content-addressed cache, `[package]` metadata,
   registry source in `lt.toml`, vendor/offline support.
3. **Phase 3 — Trust:** optional attestation digest in the registry index and
   lock, OIDC trusted-publishing token exchange, optional transparency-log
   client check, all without a mandatory central authority.
4. **Phase 4 — Workspace:** `[workspace] members` in the root manifest, shared
   lock at the workspace root, merged dependency table across members.

Out of scope / explicitly deferred:

- Production registry server. This repo contains the protocol specification,
  the client, and a local in-process/file-based test registry only.
- Build scripts/hooks, per-target code, feature flags, optional dependencies.
- Multi-version per source in this roadmap (Phase 5 outline + go/no-go only).
- OS keychain integration, `lt search`, `lt info`, `lt login`, `lt unyank`.
- Deleting a published version (yank only).

## 2. Decisions

| # | Decision | Rationale |
|---|---|---|
| D1 | Full phased roadmap; one minor release per phase; every phase is standalone shippable with changelog + docs + tests. | Lets each phase land through the normal PR gate. |
| D2 | Breaking changes to `lt.lock`/`lt.toml` are allowed pre-1.0 with explicit schema bump and repair path. Import v4 syntax was unchanged at this stage (later spellings moved to import v5 and then v6 `use`; identity/addressing stayed v4). | Lock v2 changes node identity once; no long-lived dual format. |
| D3 | One version per source per build stays. Multi-version is deferred to Phase 5 and then only for semver-incompatible majors. | Keeps type identity/output simple; avoids duplicate-version hazards. |
| D4 | Registry is optional; `git` and `path` remain first-class sources. | Offline and private-code workflows do not need a registry. |
| D5 | Non-goals are locked: no build scripts/hooks, no feature flags/optional deps, no workspace in Phase 1. | Keeps the dependency graph small and hermetic. |
| D6 | Priority order is reproducibility/security → resolver quality → registry/publishing → cache/workspace. | This is a portable library language; deterministic output matters most. |
| D7 | Resolver uses PubGrub semantics (backtracking + conflict explanation), preferring the highest version satisfying all requirements, with exact tags/commits/path live preserved. | Existing behavior is kept, but unsolvable graphs now backtrack and explain conflicts. |
| D8 | Semver ranges support `^`, `~`, `=`, `*`, `>=`, `<=`, `>`, `<`, `!=`, comma-separated AND. Pre-release versions match only when the requirement itself names a pre-release; no global flag. | Standard semver behavior; avoids accidental unstable picks. |
| D9 | Lock v1 is rejected with `run lt update --all`; lock v2 is written by `lt add/remove/update` only. Build/check stay read-only. | Preserves the lock's meaning. |
| D10 | Lock v2 uses stable node IDs and edges pointing at node IDs. IDs: `git+<canonical-source>#<commit>`, `registry+<canonical-index>#<package>@<version>`, `path+<relative-path>`. | Ready for Phase 5 multi-version without another lock format bump. |
| D11 | Yanked versions are excluded from fresh resolution/update, still accepted when already locked (with a warning), and rejected for new exact pins. | Matches Cargo's safety model. |
| D12 | Registry protocol is static sparse HTTP: per-package JSON index at `<index>/<package>.json`, immutable `.tar.gz` archives at `<index>/<package>/<version>.tar.gz`, publish/yank API endpoints. | Mirrors Cargo sparse registry; easy to mirror and test. |
| D13 | Registry packages are immutable per version; republish is rejected; no delete, only yank. Attestation/OIDC/transparency log are optional Phase 3 extensions. | Reproducible source with a clear trust boundary. |
| D14 | One registry package version is one dependency instance containing `lt.toml` + one or more packages. Name `[a-z][a-z0-9_]*`; `[package]` requires `name`, `version`, `license`. Archive contains `lt.toml`, all `.lt` files, and all regular non-hidden files under top-level `native/**` recursively (mode `0644`; no executable bits, so plugin commands should use interpreters) at the package root; hidden dirs/files, symlinks anywhere, and skipped directories (`.git/`, `target/`, `out/`, `node_modules/`, configured build output, top-level `vendor/`) are excluded everywhere including under `native/**`; no include/exclude globs. `lt publish` validates local `[native]` keys name native packages and rejects existing relative provider path args outside `native/` or through symlinks. | Matches existing package model and keeps archives deterministic while shipping dependency plugin assets reproducibly. |
| D15 | Published packages may only depend on registry packages (version requirements); publishing a package with `path` or `git` dependencies is rejected. Local projects may mix all source kinds. | Makes the registry graph self-contained. |
| D16 | Named registries live in user config `[registries]` with optional default; `lt.toml` always writes the explicit registry name; lock stores the canonical index URL. Credentials come from env or a `0600` user credentials file; OS keychain is deferred. | No secrets or machine-local URLs in committed files. |
| D17 | CLI additions: Phase 2 `lt add <key> --registry <name> --version <req>`, `lt publish`, `lt yank <pkg>@<version>`. Phase 1 adds no new command. | Minimal surface; other discovery/auth commands wait for demand. |
| D18 | Registry sources are vendored and usable with `--offline`; cache is content-addressed by SHA-256. | Offline-first invariant applies to both sources. |
| D19 | `docs/design/dependency-v2.md` is the source of truth; `docs/import-v3.md` is marked superseded for dependency/lock; `package-manager.md` and `cli.md` are updated per phase. | One ledger, no drift. |
| D20 | Workspace MVP: root `[workspace] members = ["..."]`; member manifests' `[dependencies]` are merged into the workspace dependency table (conflicting key specs are an error); one `lt.lock` at the workspace root. | Useful monorepo support without changing package identity or loader semantics. |
| D21 | Phase 5 is outline + go/no-go only: only semver-incompatible majors may coexist; output would live under `_deps/<key>/<version>/...`. | Avoids splitting type identity unless real demand appears. |

## 3. Manifest (`lt.toml`)

```toml
[package]
name = "money"
version = "1.2.0"
license = "MIT"

[workspace]
members = ["packages/app", "packages/lib"]

[dependencies]
acme  = { git = "https://github.com/acme/lt-lib", version = "^1.2" }
utils = { path = "../utils" }
money = { registry = "main", version = "^1.2" }
```

Rules:

- Dependency key: `[a-z][a-z0-9_]*`. Exactly one source:
  `git` (requires `version`), `path` (relative), or `registry` (requires
  `version`; registry name from user config, `[a-z][a-z0-9_-]*`).
- `root` remains an optional subdirectory for git/path sources.
- `[package]` is all-or-nothing: when present, `name`, `version` (semver), and
  `license` are required; `name` uses the package-name grammar.
- `[workspace] members` are relative paths inside the workspace root; each
  member must contain `lt.toml`; absolute paths and `..` escapes are rejected.
- `[build] out` and `[api] boundary` keep their current semantics.
- `lt add` writes explicit `registry = "name"`; no URL is written in the
  manifest.

## 4. Lock v2 (`lt.lock`)

```toml
version = 2

[[root]]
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
sha256 = "…"

[[package.dependencies]]
key = "bar"
id = "registry+https://registry.example/index#bar@2.0.0"
requirement = "^2.0"
registry = "https://registry.example/index" # only when different from parent

[[package]]
id = "git+github.com/acme/lt-lib#<40-hex commit>"
source = "git+github.com/acme/lt-lib"
kind = "git"
url = "https://github.com/acme/lt-lib"
commit = "<40-hex commit>"
version = "1.4.0"
root = "."
...
```

Rules:

- `version = 2`; any other/no version is rejected with `run lt update --all`.
- `id` is unique; `root` maps root dependency keys to node IDs; every edge
  points to an existing node ID.
- Git node IDs are content-addressed by commit. Registry node IDs include the
  canonical index URL, package name, and version. Path nodes are live
  (`commit`/`checksum` absent, files not verified) and still appear in the
  graph for pruning.
- `files` lists `lt.toml`, every `.lt` file, and every regular non-hidden file
  under `native/**` (hidden dirs/files, `.git`, `target/`, `vendor/` skipped;
  symlinks skipped) with SHA-256 for git/registry nodes. Changing a `native/**`
  plugin asset invalidates lock verification; existing git locks may need
  `lt update` if a dependency contains `native/`. Path nodes stay live and store
  no hashes.
- `checksum` is the archive SHA-256 for registry nodes; `url` keeps the actual
  clone/download base URL; `source` is transport-independent.
- A yanked registry version already present in the lock stays usable in
  `Locked` mode with a warning; `Update` / fresh resolution skips yanked
  versions unless the requirement is an exact version that is already locked.
- Only `lt add`, `lt remove`, and `lt update` write `lt.lock`. `lt build`,
  `lt check`, `lt test`, and `lt vendor` never modify it.

## 5. Registry protocol v1

Base URL from user config (`registries.<name>.index`, e.g.
`https://registry.example/index`). `file://` is allowed for local/test
registries; plain `http://` only on loopback (`localhost`, `127.0.0.1`,
`[::1]`) or when `LT_ALLOW_INSECURE_REGISTRY=1` for tests.

### Read endpoints (static, mirrorable)

- `GET <index>/<package>.json` — JSON metadata:

```json
{
  "format": 1,
  "name": "money",
  "versions": [
    {
      "version": "1.2.0",
      "checksum": "<sha256 hex of archive>",
      "yanked": false,
      "dependencies": [
        { "name": "decimal", "requirement": "^1.0", "registry": "https://registry.example/index" }
      ],
      "attestation": "https://registry.example/attestations/money-1.2.0.json",
      "attestation_sha256": "<optional sha256>"
    }
  ]
}
```

- `GET <index>/<package>/<version>.tar.gz` — immutable gzip-compressed tar
  archive of the package source. Only regular files and directories are
  allowed (no absolute paths, `..`, symlinks, hardlinks, devices). The archive
  root contains `lt.toml`, the `.lt` source tree, and regular non-hidden files
  under `native/**` (files archived with mode `0644`, directories `0755`,
  deterministic order and mtime).

### Write endpoints (authenticated)

- `POST <index>/api/publish/<package>/<version>` with body = `.tar.gz` bytes.
  The server validates metadata, checksum, naming, and immutability; returns
  `201` on create, `409` if the version exists, `401/403` on auth failure.
- `POST <index>/api/yank/<package>/<version>` with body
  `{"yanked":true}`/`{"yanked":false}`; returns `200`.

Authentication v1: `Authorization: Bearer <token>`. Token lookup order:
`LT_TOKEN_<REGISTRY_NAME_UPPER>` env var, then
`~/.config/lt/credentials.toml` (`[registries] name = "token"`), file mode
checked to be `0600`. The token is never written to `lt.toml` or `lt.lock`.

Config file (`~/.config/lt/config.toml`, `XDG_CONFIG_HOME` respected,
`LT_CONFIG` overrides path):

```toml
default = "main" # optional; used by `lt add` when --registry is omitted

[registries.main]
index = "https://registry.example/index"
transparency_log = "https://registry.example/log" # optional Phase 3
```

### Integrity and cache

- The client verifies the archive SHA-256 against the index checksum before
  extraction, rejects unsafe tar entries, and extracts into a temporary dir
  moved atomically into the cache. Lock verification re-hashes `lt.toml`, `.lt`
  files, and regular non-hidden `native/**` files for git/registry nodes against
  `files`; archive checksums cover the whole `.tar.gz`.
- Cache layout: archive blobs at `cache/blobs/sha256/<first2>/<sha256>`
  (content-addressed); extracted registry trees at
  `cache/registry/src/<sha256>/`. Git checkouts stay at
  `cache/checkouts/<source-hash>/<commit>/`.
- `lt vendor` copies locked git and registry sources under `vendor/`; with
  `--offline`, vendor and cache are the only allowed sources.
- `lt publish` rejects `path`/`git` dependencies, requires `[package]`,
  validates local `[native]` keys name native packages and rejects existing
  relative provider file path args located outside `native/`, adds only
  `lt.toml`, `.lt` files, and regular non-hidden files under `native/**` to the
  archive, and sends the archive only when `--publish`/`lt publish` is
  explicitly invoked. No `lt publish` from `lt build`.

## 6. Resolver and semver

- A source's candidate set:
  - `path`: single live manifest.
  - `git`: tags from `git ls-remote --tags` (semver tags, exact tags, or
    40-hex commits); branches remain rejected.
  - `registry`: versions from the sparse index metadata.
- Backtracking search tries candidates in preference order: locked version if
  it satisfies all requirements and is not movable, otherwise highest version
  first. When a candidate's dependency requirements contradict earlier choices,
  backtrack; when no solution exists, report every involved parent, source,
  and range (plus whether a yanked/pre-release version would have matched).
- `lt update <key>` only moves that key and its transitive closure; all other
  locked sources stay pinned unless their requirement makes the pin invalid.
  `lt update --all` re-resolves everything.
- `Locked` mode never selects a version: it verifies the lock satisfies the
  manifest and the files/checksums match, otherwise it errors with the repair
  command.
- Semver ranges: current `^`, `~`, `=`, `*`, exact tags/commits, plus
  comparators `>=`, `<=`, `>`, `<`, `!=` and comma-separated AND. Pre-release
  identifiers are parsed and compared per semver ordering; a pre-release only
  matches a range when some comparator in that range mentions a pre-release
  (or the requirement itself is that pre-release). Invalid range syntax is a
  manifest error, never silently treated as an exact tag.

## 7. Workspace (Phase 4)

- Root `lt.toml` may declare `[workspace] members = ["path", ...]`.
- Effective workspace dependency table = root `[dependencies]` merged with
  each member manifest's `[dependencies]`. Same key + same spec is accepted;
  same key with different spec is an error naming both manifests.
- One `lt.lock` lives at the workspace root. `lt update --all`, `lt update
  <key>`, `lt add`, and `lt remove` operate on the merged table and write the
  root lock.
- Running `lt check/build/test/vendor` from inside a member or with an entry
  under the workspace root discovers the workspace root and its lock. Member
  `.lt` files are loaded as part of the root dependency tree (local imports
  and package-name imports work as today); no per-member lock is written.
- No member publishing metadata inheritance beyond `[package]` in the member
  manifest.

## 8. Phase 5 outline (not implemented)

- Trigger/go-no-go: real ecosystem demand for two semver-incompatible majors of
  the same source in one build, with no viable upgrade/re-export path.
- Rule: only different major versions may coexist; at most one version per
  major. Node IDs/lock v2 already allow multiple nodes per source.
- Output names would become `_deps/<key>/<major>/...` (version namespace);
  resolver would choose a set of versions and type identity stays nominal per
  module.

## 9. Phase plan and PR slices

### Phase 1 — Resolver + lock v2

| Slice | Files | Work |
|---|---|---|
| P1.1 | `crates/lt-pkg/src/` (semver/resolver modules), `crates/lt-pkg/tests/` | Extended semver parser/matcher + pre-release handling; property/integration tests for diamond, backtracking, conflict messages, exact tags/commits. |
| P1.2 | `crates/lt-pkg/src/lib.rs`, tests | Lock v2 data model, serialization/validation, node IDs, registry/git/path node kinds, v1 rejection; update `Manager` locked verification and pruning. |
| P1.3 | `crates/lt-pkg/src/`, `crates/lt-cli/src/main.rs` (if message/flag needed) | Backtracking resolution with locked preference/update-key closure; yanked warning behavior; tests for update-all/update-key/preference. |
| P1.4 | `docs/design/dependency-v2.md`, `docs/import-v3.md`, `docs/package-manager.md`, `CHANGELOG.md` | Mark v1 lock rejected, document ranges/resolver/lock v2. |

Acceptance: `./scripts/check.sh`; new tests cover range operators, prerelease,
backtracking diamond, conflict trace, lock v1 rejection, locked read-only,
update-key pinning; existing git/path tests updated to lock v2.

### Phase 2 — Registry

| Slice | Files | Work |
|---|---|---|
| P2.1 | `crates/lt-pkg/src/registry.rs` (or equivalent), `Cargo.toml`/`Cargo.lock` | Registry config + credentials + sparse index HTTP/file client, archive verify/extract, content-addressed cache, test registry server helper. |
| P2.2 | `crates/lt-pkg/src/lib.rs`, tests | `registry` dependency source in manifest/lock/resolver, publishing metadata validation, registry graph resolution, vendor/offline for registry, yanked behavior. |
| P2.3 | `crates/lt-cli/src/main.rs`, `crates/lt-cli/Cargo.toml` | `lt add --registry`, `lt publish [--registry] [--attestation]`, `lt yank <pkg>@<version>`, usage text, errors/exit codes. |
| P2.4 | `crates/lt-pkg/tests/registry.rs`, `docs/package-manager.md`, `docs/cli.md`, `CHANGELOG.md` | Local HTTP registry tests (publish → index → add/fetch/lock → offline/vendor; immutable conflict; yank; path/git publish rejection; unsafe archive rejection; cache blob reuse). |

Acceptance: `./scripts/check.sh`; local HTTP registry tests do not touch the
network; `lt build --offline` works after `lt vendor`; registry archive
checksum mismatch fails; published package `path`/`git` deps rejected.

### Phase 3 — Trust

| Slice | Files | Work |
|---|---|---|
| P3.1 | `crates/lt-pkg/src/registry.rs`, tests | Optional attestation bundle: `lt publish --attestation <file>` uploads digest/URL, index/lock store `attestation` digest, client verifies bundle bytes if configured. |
| P3.2 | `crates/lt-pkg/src/registry.rs`, `crates/lt-cli/src/main.rs`, tests | OIDC trusted publishing exchange: `lt publish --oidc` reads `LT_OIDC_TOKEN` (or GitHub Actions `ACTIONS_ID_TOKEN_REQUEST_URL`/`TOKEN`), POSTs token to `<index>/api/oidc/exchange`, uses returned short-lived token. Test registry implements exchange. |
| P3.3 | `crates/lt-pkg/src/registry.rs`, tests | Optional transparency log client: when `transparency_log` configured, fetch entry/proof for published/updated registry nodes and verify hash-chain inclusion against a checkpoint stored in config/lock; document optional nature. |
| P3.4 | docs + changelog | Document trust extensions and security model. |

Acceptance: tests for attestation digest mismatch, OIDC exchange token flow
(no long-lived token), transparency check pass/fail with local test server.

### Phase 4 — Workspace

| Slice | Files | Work |
|---|---|---|
| P4.1 | `crates/lt-pkg/src/lib.rs`, tests | Parse/validate `[workspace]`, merge member dependency tables with conflict errors, workspace root/lock discovery. |
| P4.2 | `crates/lt-cli/src/main.rs`, tests | Commands from member/workspace root use shared lock; `lt update --all`/`update <key>`/`add`/`remove` operate on merged table; usage/docs. |
| P4.3 | tests + docs + changelog | Workspace fixture tests (two members, shared lock, conflict, update, offline check), docs update. |

Acceptance: `./scripts/check.sh`; workspace tests; no member-local lock created.

## 10. Risks and mitigations

- **Backtracking complexity / infinite loops:** cache candidate manifests and
  index metadata; bound search by visited states; deterministic ordering;
  property tests for termination.
- **Git candidate resolution requires fetching tags/commits:** keep existing
  `git` CLI transport/cache; offline errors instruct `lt update`; never write
  the lock in build/check.
- **Registry supply chain:** immutable archives + SHA-256 verification +
  safe extraction; no archive execution; publish rejects path/git deps;
  attestation/OIDC/transparency log are opt-in.
- **Path/URL leakage:** lock stores canonical index/source URLs without
  credentials; credentials stay in env/config; git identity strips userinfo.
- **Windows path/line endings:** lock paths remain `/`-separated; git checkout
  forces LF as today; cache temp moves are atomic.
- **Breaking lock migration:** v1 lock is rejected with one clear repair
  command; `lt update --all` rewrites v2; docs/changelog call it out.
- **Workspace manifest merge ambiguity:** duplicate key with different spec is
  a hard error naming both files; no silent precedence.
- **Test isolation:** registry tests use local loopback HTTP/file registry and
  `LT_CONFIG`/`LT_CACHE_DIR` overrides; no test reaches the public network.

## 11. Phase 5 go/no-go checklist

- At least one real downstream project needs two semver-incompatible majors of
  the same source in one build and cannot solve it with upgrade/re-export.
- Output/type-identity review accepted; emitter tests across all five targets
  cover `_deps/<key>/<major>/...`.
- Lock v2 reserved node ordering already supports multiple nodes per source;
  no new lock version required.
