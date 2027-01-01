# Research: Dependency management in programming languages and its fit for LT

Research question: *which programming language has the best dependency
management, and can its features be implemented in LT?*

Source access date: 2026-12-21. Primary claims come from official toolchain
and registry documentation, not secondary articles.

## Executive summary

There is no single absolute "best" because each ecosystem optimizes different
constraints. Based on primary documentation:

| Criterion | Leader | Why |
|---|---|---|
| End-to-end integration (manifest, lock, resolver, workspace, publish) | **Cargo (Rust)** | One tool covers the whole cycle; the resolver backtracks/unifies and splits versions only when incompatible; workspaces share a lock and target directory. |
| Determinism and supply-chain security | **Go modules** | Deterministic MVS without a lock file; `go.sum` plus a checksum database as a transparency log; proxy protocol; graph pruning. |
| Modern resolver and universal lock | **uv (Python)** | PubGrub solver with human-readable conflict explanations; `uv.lock` is universal across platform markers and Python versions; aggressive caching. |
| Disk efficiency and dependency isolation | **pnpm (JS/TS)** | Content-addressable store with hardlinks; strict symlinked `node_modules` layout; versioned lockfile. |
| Hermeticity / cross-language reproducible builds | **Bazel / Nix** | Build-system layer rather than a language package manager; lock files store module resolution results and extensions. |

For LT, the best fit is not a raw copy of one ecosystem but a **hybrid model**:
Cargo-style lock/publish/workspace discipline, a backtracking resolver with
clear conflict errors in the PubGrub/uv style, Go-style integrity and
transparency, pnpm/uv-style content-addressed caching, and a universal lock
because LT targets multiple backends.

## Detailed comparison

### 1. Rust — Cargo

Strengths:

- `Cargo.lock` stores exact dependency versions and is recommended for commit
  to VCS ([Cargo Book: Cargo.toml vs Cargo.lock](https://doc.rust-lang.org/cargo/guide/cargo-toml-vs-cargo-lock.html)).
- The resolver uses backtracking, unifies versions where possible, and selects
  the highest matching version
  ([Cargo Book: Resolver](https://doc.rust-lang.org/cargo/reference/resolver.html)).
- Semver-incompatible versions may coexist; Cargo warns about the type hazards
  of duplicate crates
  ([Resolver § Version-incompatibility hazards](https://doc.rust-lang.org/cargo/reference/resolver.html)).
- Workspaces share one `Cargo.lock` and one `target` directory
  ([Cargo Book: Workspaces](https://doc.rust-lang.org/cargo/reference/workspaces.html)).
- The registry index stores the SHA-256 archive `cksum`, a `yanked` flag, and
  supports a per-file sparse HTTP protocol
  ([Cargo Book: Registry Index](https://doc.rust-lang.org/cargo/reference/registry-index.html)).

Note: the `checksum` in the index verifies crate contents, not global
transparency like `sum.golang.org`; public crates.io trust depends on registry
policy.

### 2. Go — Go modules

Strengths:

- **Minimal version selection (MVS)** is deterministic: start from the main
  module, walk `go.mod`, and select the highest required version per module.
  The build list is not stored in a lock file and does not change when new
  versions are released
  ([Go Modules Reference: Minimal version selection](https://go.dev/ref/mod#minimal-version-selection)).
- `go.sum` stores module hashes; if a hash is missing, `go` verifies through
  the default checksum database `sum.golang.org`, a Transparent Log/Merkle tree
  that detects even a lying proxy
  ([Go Modules Reference: Checksum database](https://go.dev/ref/mod#checksum-database)).
- Since v2, module paths require a major suffix (`/v2`, `/v3`, ...), so
  different major versions have different import paths and can be used
  together
  ([Go Modules Reference: Major version suffixes](https://go.dev/ref/mod#major-version-suffixes)).
- `go.work` supports multi-module workspaces; module graph pruning (Go 1.17+)
  trims the graph for faster builds and less interference
  ([Go Modules Reference: Workspaces](https://go.dev/ref/mod#workspaces)).
- A registry is optional: `GOPROXY` can point to a proxy, `direct`, or `off`
  ([Go Modules Reference: Communicating with proxies](https://go.dev/ref/mod#communicating-with-proxies)).

Weakness: MVS selects the *minimum* version that satisfies requirements, so
old versions persist unless explicitly upgraded; there is no lockfile beyond
`go.mod`/`go.sum` to freeze upgrade results.

### 3. Python — uv

Strengths:

- Default behavior picks the newest matching version; `--resolution lowest`
  picks the lowest version to test lower bounds
  ([uv Resolution](https://docs.astral.sh/uv/concepts/resolution/)).
- Uses the **PubGrub** solver (`pubgrub-rs`): on conflict, it derives
  incompatibilities and produces human-readable conflict traces
  ([uv Resolver internals](https://docs.astral.sh/uv/reference/internals/resolver/)).
- `uv.lock` is a universal cross-platform lockfile: it captures all OS,
  architecture, and Python-version markers, not only the current environment;
  it is committed to VCS
  ([uv Layout](https://docs.astral.sh/uv/concepts/projects/layout/)).
- The lockfile has a versioned schema; `uv sync` performs an exact sync and
  removes extra packages by default
  ([uv Sync](https://docs.astral.sh/uv/concepts/projects/sync/)).
- The cache deduplicates package contents, including hardlinking identical
  files across wheels
  ([uv Caching](https://docs.astral.sh/uv/concepts/cache/)).

Weakness: the Python ecosystem has dynamic/legacy metadata and must stay
compatible with `pip`; resolution quality depends on index metadata.

### 4. JavaScript/TypeScript — pnpm (and npm provenance)

Strengths:

- Content-addressable store: each package file is stored once and hardlinked or
  cloned on install; different versions store only changed files
  ([pnpm Motivation](https://pnpm.io/motivation)).
- Strictly symlinked `node_modules`: only direct dependencies appear at the
  root, preventing "phantom dependency" access
  ([pnpm Symlinked node_modules](https://pnpm.io/symlinked-node-modules-structure)).
- `pnpm-lock.yaml` defines the dependency graph, packages, and snapshots; its
  format is versioned ([pnpm Lockfile](https://pnpm.io/lockfile)).
- The npm ecosystem provides Sigstore/OIDC provenance attestations; trusted
  publishing produces automatic attestations without long-lived tokens
  ([npm Provenance](https://docs.npmjs.com/generating-provenance-statements)).

Weakness: the npm ecosystem is very heterogeneous, peer-dependency and
transitive resolution remain complex, and many legacy packages rely on
hoisting.

### 5. Others

- **PyPI trusted publishing** uses OpenID Connect to exchange a short-lived
  identity token between CI and PyPI, removing manual API tokens
  ([PyPI Trusted Publishers](https://docs.pypi.org/trusted-publishers/)).
- **Bazel** stores module resolution results and extension evaluation in
  `MODULE.bazel.lock` for reproducible builds
  ([Bazel Lockfile](https://bazel.build/external/lockfile)).
- **JSR** scopes package names and documents provenance/trust and immutability
  ([JSR Packages](https://jsr.io/docs/packages)); useful as a registry design
  reference, but not stronger than the four above for core
  resolver/lock needs.

## LT baseline at the time of research

From this repository:

- `lt.toml` had only `[dependencies]`; sources were only `git` and `path`;
  there was no registry, `[package]`, or workspace (`docs/import-v3.md` §5,
  §11; `docs/package-manager.md`).
- Versions were semver ranges `^`, `~`, `=`, `*`, exact tags, or 40-hex
  commits. The resolver collected requirements transitively and picked the
  highest version satisfying all of them, with **one version per source**;
  conflicts were errors (`docs/import-v3.md` §4.5, §2.10).
- `crates/lt-pkg/src/lib.rs` used fixed-point passes
  (`resolve_with_requirements`/`resolve_deep`) and did not yet backtrack or
  produce PubGrub-style conflict traces.
- `lt.lock` was already a versioned graph: canonical source, commit, root,
  per-file SHA-256, and requirement edges; `build`/`check` were read-only and
  only `add`/`remove`/`update` wrote the lock (`docs/import-v3.md` §4.6,
  §2.12).
- Package identity was `(dependencyId, packageName)`; dependency output used
  the `_deps/<key>/...` prefix; types were nominal per module
  (`docs/import-v4.md`; `crates/lt-hir/src/loader.rs`).
- Cache (`$LT_CACHE_DIR` / `$XDG_CACHE_HOME/lt` / `~/.cache/lt`), `vendor/`,
  and `--offline` already existed.
- The language design forbids build scripts/hooks (`engineering/archive/PLAN.md` decision 29),
  making supply chain and hermeticity much simpler than Rust/Python systems
  that execute code during builds.

Features explicitly deferred at that time: registry/publishing, multi-version
per source, workspace, custom signatures, and `[package]` (`docs/import-v3.md`
§11 and §2.24). These are addressed by the current
`docs/design/dependency-v2.md` roadmap.

## Feasibility of implementation in LT

| Feature | Feasibility | Main changes |
|---|---|---|
| Backtracking / PubGrub resolver with clear conflict errors | **High** | Only `lt-pkg`: replace fixed-point passes with a solver, extend `VersionReq`, keep the lock format for the one-version-per-source model. Does not touch syntax/emitters. |
| Registry + publishing | **Medium–high** | Add `registry` source kind, `[package]` metadata (name/version/license), index + immutable archive, auth, `lt publish`; lock stores archive checksum/registry source; requires HTTP/TLS + tar in Rust (at the time `lt-pkg` had only serde/toml/sha2 and shelled out to `git`). Includes hosting operations and namespace policy. |
| Integrity and supply chain | **Medium** | Per-file SHA-256 already existed; add archive checksum, immutable versions + yanked, verification on cache/vendor. OIDC trusted publishing + Sigstore-like attestation mimic npm/PyPI; a Go-style transparency log is optional and costlier to operate. |
| Universal lock across backends | **High (good fit)** | LT package models are pure source `.lt` files without per-platform wheels, so a uv-style universal lock is natural; just keep the lock independent of emitter target. |
| Content-addressed cache | **Medium–low** | Switch cache layout to SHA-256 blobs + hardlink/copy-on-write; does not change lock/manifest. |
| Workspace/monorepo | **Medium** | Add `[workspace] members`, shared root lock, `--workspace`, path dependencies already exist; the entry-based loader needs handling for colliding output names. |
| Multi-version per source | **High (breaking)** | Package identity must include version/instance: `(dependencyId, packageName)` → `(dependencyInstance, packageName)`; `by_name` loader, `DependencyId`, output directory `_deps/<key>/<version>/...`, lock v2 with more than one node per source, and a resolver that selects a set of versions. Nominal types are already separated per module, and Go's "one package per directory" constraint still holds if the version is a directory segment. |
| Feature flags / optional dependencies | **Low (not recommended early)** | Adds dimensions to resolution and feature combinations like Cargo; conflicts with LT's no-build-script design and goal of a simple graph. Better to defer or restrict to explicit optional dependencies. |

## Recommendations for LT

1. **Copy proven ideas, not complexity.** Adopt:
   - Cargo: committed lock, read-only during builds, workspaces, multi-version
     only for semver-incompatible majors.
   - uv/PubGrub: backtracking resolver with conflict explanations.
   - Go: immutable versions, checksums, optional transparency log; explicit
     version suffix for new majors.
   - pnpm/uv: content-addressed cache.
2. **Keep one version per source for the first registry release.** This keeps
   LT's lock and package identity model stable; finish the resolver and
   registry first.
3. **Suggested implementation order:**
   - **Phase 1:** upgrade the `lt-pkg` resolver (backtracking/PubGrub, broader
     ranges, conflict messages); add property tests for diamond dependencies.
   - **Phase 2:** registry v1 (static/HTTP index + immutable archives +
     checksum), `[package]`, `lt publish`, `lt add` by name/version, checksum
     verification, yanked; content-addressed cache.
   - **Phase 3:** OIDC trusted publishing + optional attestation/signatures;
     transparency log only once the registry is public and centrally managed.
   - **Phase 4:** workspace.
   - **Phase 5 (optional):** multi-version per source only for different
     majors, with lock v2 and versioned output namespace.

## Primary sources

- Cargo: [Cargo.toml vs Cargo.lock](https://doc.rust-lang.org/cargo/guide/cargo-toml-vs-cargo-lock.html),
  [Resolver](https://doc.rust-lang.org/cargo/reference/resolver.html),
  [Workspaces](https://doc.rust-lang.org/cargo/reference/workspaces.html),
  [Registry Index](https://doc.rust-lang.org/cargo/reference/registry-index.html)
- Go: [Go Modules Reference](https://go.dev/ref/mod) — MVS, checksum database,
  major version suffixes, workspaces, module graph pruning, proxies
- uv: [Resolution](https://docs.astral.sh/uv/concepts/resolution/),
  [Resolver internals](https://docs.astral.sh/uv/reference/internals/resolver/),
  [Project layout & uv.lock](https://docs.astral.sh/uv/concepts/projects/layout/),
  [Sync](https://docs.astral.sh/uv/concepts/projects/sync/),
  [Caching](https://docs.astral.sh/uv/concepts/cache/)
- pnpm/npm: [Motivation](https://pnpm.io/motivation),
  [Symlinked node_modules](https://pnpm.io/symlinked-node-modules-structure),
  [Lockfile](https://pnpm.io/lockfile),
  [npm Provenance](https://docs.npmjs.com/generating-provenance-statements)
- Other supply chain references: [PyPI Trusted Publishers](https://docs.pypi.org/trusted-publishers/),
  [Bazel Lockfile](https://bazel.build/external/lockfile),
  [JSR Packages](https://jsr.io/docs/packages)
- LT repository: `docs/import-v3.md`, `docs/import-v4.md`,
  `docs/design/dependency-v2.md`, `docs/package-manager.md`,
  `crates/lt-pkg/src/lib.rs`, `crates/lt-hir/src/loader.rs`, `engineering/archive/PLAN.md`
