# Per-package build targets in `lt.toml` — feasibility research

Status: research note for the per-package target build question. Not a decision record.
Repo snapshot: `f700be0` (post-0.19.0 main).

**Implementation update (Wave 3):** The manifest `[build] target` and
`[build.packages]` Build-entry selection from Option A are now implemented for
`lt build`, and Wave 3 added the cross-import closure conflict validation from
Option A step 4. Without an explicit `-t/--target`, grouped builds and
single-entry builds by path or identity validate the loaded non-`std` package
closure against explicit `[build.packages]` targets: a loaded package
configured for a different target fails the build with an error naming the
package identity, configured target, and active target. Unconfigured shared
packages remain allowed across target closures, and explicit `-t/--target`
overrides configured targets and skips conflict validation. The sections below
record the historical research snapshot at `f700be0` and the design rationale;
statements there about unimplemented behavior refer to that snapshot.

## Question and short answer

Research question (translated): can Lingua Tungga build individual packages for
different target languages, configured in `lt.toml` (for example, package A to
TypeScript and package B to Go)?

**No, not today.** The manifest has no target selection; `lt build`/`lt test`
take one CLI target for the whole invocation; and a build compiles the whole
entry import closure as one target program. Only `[native]` maps a package
identity to per-target provider commands.

**Feasible scope, with constraints.** A per-package target table is feasible as
build orchestration for **independent build roots** whose import closures do not
cross targets. A package that is imported by another package is compiled into
that consumer's target output (unconfigured shared packages naturally compile
into every target that imports them). A TypeScript package importing a Go-built
package is **not** feasible in the current package/import model; it would need a
host-language interop/ABI feature that does not exist for ordinary packages.

## 1. Current `lt build` / `lt check` / `lt test` flow

### Commands and target selection

- `lt check` is target-independent: it has no `-t/--target` flag and only
  resolves imports and type-checks entries (`crates/lt-cli/src/main.rs:167-217`;
  `docs/cli.md:90-97`).
- `lt build` takes exactly one entry path, defaults `-t/--target` to `ts`, and
  accepts only `ts|py|go|c|rs` (`crates/lt-cli/src/main.rs:1316-1371`;
  `docs/cli.md:268-284`). It loads `prepare(&[entry], ...)`, runs
  `target_validation` for that single target, then emits and writes that target
  (`crates/lt-cli/src/main.rs:1373-1403`).
- `lt test` defaults to `ts`, accepts multiple entries, emits tests for one
  target, and optionally runs one target's test runner (`crates/lt-cli/src/main.rs:962-1039,1041-1150`).
- `lt call --target <t>` selects a single host backend for the called program
  (`crates/lt-cli/src/call.rs:131-142,1399-1419`; `docs/cli.md:143-165`).
  `lt api --target` only maps names/types in the JSON
  manifest (`crates/lt-cli/src/main.rs:2219-2240`; `docs/cli.md:286-301`).
- `[build] out` is the only build configuration: output is
  `<out-or-flag>/<target>` and `--out` wins (`crates/lt-cli/src/main.rs:786-794,1384-1385`;
  `crates/lt-pkg/src/lib.rs:49-56`; `docs/spec.md:1393`).

### Package discovery and build root

- The project root is the nearest ancestor of the entries with `lt.toml`
  (`crates/lt-cli/src/main.rs:373-409`); the loader then loads each entry and
  follows its imports recursively (`crates/lt-hir/src/loader.rs:242-310`).
  Imports are resolved by package name through a per-dependency package index
  (`crates/lt-hir/src/loader.rs:630-665,667-700`). `lt build` does not build all
  `.lt` files in a project: only the entry's import closure is loaded.
- `Manager::new` may discover a workspace root above the nearest manifest and
  merges **dependencies** from member manifests; root `[build]` stays the
  effective build config (`crates/lt-pkg/src/lib.rs:1604-1610,1637-1681,1706-1708`).
- Output module names for root packages are the package path relative to the
  common root of the entries (`entry_root`), with the package name as the module
  name; external dependencies go under `_deps/<key>/...`
  (`crates/lt-cli/src/main.rs:812-819,843-907`; `docs/spec.md:1476-1488`).
  A root package located outside a single build entry's directory is a build
  error (`crates/lt-cli/src/main.rs:873-883`). C and Rust reject duplicate
  package names across the whole build because they use one C namespace/crate
  namespace (`crates/lt-cli/src/main.rs:487-503`).

### Output layout and emission

- One package produces one host module: `out/ts/src/<module>.ts`,
  `out/py/gen/<module>.py`, `out/go/gen/<module>/<module>.go`, C's flat
  `lt_api.h`/`lt_gen.c`, and Rust's single `src/lib.rs` with package modules
  (`docs/backends/index.md:8-18`; `docs/install.md:60-62`;
  `crates/lt-emit-c/src/lib.rs:6-8,1463-1479`; `crates/lt-emit-rs/src/lib.rs:1179-1230`).
- Each emitter loops over **every module in the one `IrProgram`** and emits it
  for its own target (`crates/lt-emit-ts/src/lib.rs:159-168`;
  `crates/lt-emit-py/src/lib.rs:170-187`;
  `crates/lt-emit-go/src/lib.rs:175-187`;
  `crates/lt-emit-rs/src/lib.rs:1212-1218`;
  `crates/lt-emit-c/src/lib.rs:1463-1479`). `IrModule` has `is_root` and
  `is_stdlib` flags but no per-module target
  (`crates/lt-ir/src/ir.rs:12-43`).
- Target validation is also whole-program: Go/C/Rust by-value recursion, C
  generic-`api` restrictions, and C/Rust duplicate package names
  (`crates/lt-cli/src/main.rs:449-512`).
- `write_output_files` overwrites files but does not clean stale files
  (`crates/lt-cli/src/main.rs:4534-4561`); stale native-plugin output cleanup is
  also an explicit follow-up (`docs/design/native-packages.md:536,671-673`).

## 2. What `lt.toml` supports today

- The manifest file struct knows only `package`, `workspace`, `dependencies`,
  `native`, `scripts`, `build`, and `api`
  (`crates/lt-pkg/src/lib.rs:227-243`). `BuildConfig` has only `out`
  (`crates/lt-pkg/src/lib.rs:49-56`), and parsing validates only `build.out`
  against absolute/`..`/empty paths (`crates/lt-pkg/src/lib.rs:304-319,1100-1117`).
- Docs list only `[build] out` plus `[api] boundary` under build/boundary
  settings (`docs/package-manager.md:65`; `docs/spec.md:1393`).
- Unknown serde fields are not denied on `ManifestFile`/`BuildConfig` (no
  `deny_unknown_fields`; `crates/lt-pkg/src/lib.rs:49-56,227-243`). The repo
  already treats additive tables this way: older binaries ignore the unknown
  `[scripts]` table (`docs/package-manager.md:66-76`). Future `[build]` keys
  should follow the same backward-compatible parsing, while new binaries must
  explicitly validate the known keys/values. There is no manifest schema
  version field; pre-1.0 schema changes are allowed with a repair path
  (`docs/design/dependency-v2.md:48`).
- `lt add`/`remove`/`update` rewrite `lt.toml` through `Manifest::save`, which
  currently renders only `build.out` (`crates/lt-pkg/src/lib.rs:394-415`).
  Any new build keys must be added there to survive manifest rewrites.
- The only existing package-identity→target mapping is `[native]`: keys are
  `<package>` or `<dependency>/<package>`, and inner keys are exactly
  `ts`/`py`/`go`/`c`/`rs`, mapping to provider argv/table values
  (`docs/design/native-packages.md:164-207`; `docs/package-manager.md:77-83`).
  It is root-only executable provider configuration, not a per-package build
  target selector (`docs/design/native-packages.md:59-60`; spec §13 at
  `docs/spec.md:1392`).

## 3. Package graph, imports, and why target is build-wide

- A package's identity is `(dependency, package name)`, and it becomes one host
  module (`GLOSSARY.md:8-10`; `docs/spec.md:648-651`). Imports name packages,
  not files; cycles are rejected, and package names are unique per dependency
  (`docs/guide/packages.md` "Imports"; `crates/lt-hir/src/loader.rs:667-700`).
- Cross-package calls in generated code are **same-language host imports**:
  - TypeScript imports sibling modules by `program.names[id]`
    (`crates/lt-emit-ts/src/ts.rs:333-351`).
  - Python imports `gen.<name> as m<id>` (`crates/lt-emit-py/src/py.rs:776-790`).
  - Go imports `linguatungga/gen/<name>` (`crates/lt-emit-go/src/go.rs:924-953`).
  - Rust emits every package as `pub mod <package>` in one crate and refers via
    `crate::<package>::...` (`crates/lt-emit-rs/src/lib.rs:1212-1241,1371-1376`).
  - C emits a single flat declaration/definition pair (`lt_api.h`/`lt_gen.c`)
    with package headers only wrapping it (`crates/lt-emit-c/src/lib.rs:1-8,1463-1479`).
- Therefore package A in one host language cannot import package B emitted in
  another host language through ordinary LT imports: there is no runtime bridge
  or type marshalling for an imported LT package across hosts.
- `api abi` is not a bridge: it is export-only C ABI v1 with no foreign C
  imports (`docs/design/c-abi.md:8,361`; `docs/spec.md:981-988`).
- The only target-specific implementation mechanism is a **native package**
  with a per-`(package, target)` provider (`docs/design/native-packages.md:51-68,164-193`).
  A native package imported by a TS build and a Go build still needs a
  provider/implementation for each target the program is emitted for; it does
  not let one target call another target's ordinary package. A plugin only
  imports symbols emitted in that same target's output
  (`docs/design/native-packages.md:371-392`).
- The five-target parity invariant requires identical observable behaviour on
  all five targets and makes unrepresentable constructs compile errors
  (`docs/adr/0002-five-target-parity-invariant.md:1-5`). The spec also says
  per-target conditional code is a permanent non-goal (`docs/spec.md:97-101`).
  Selecting a target per build/package is build orchestration and does not by
  itself violate parity, as long as every package can still be compiled for any
  target (for example via explicit `-t`); adding cross-target semantic interop
  or target-specific source behaviour would.

## 4. Existing partial support, plans, and history

- No per-package target feature exists in code, docs, `.scratch`, or git
  history; `.scratch` contains only the completed test-reliability program.
  The closest existing feature is `[native]` provider configuration by package
  identity and target (`docs/design/native-packages.md:164-207`).
- `engineering/status.md` lists open feature candidates (manual `equals`,
  external schema codegen) and target expansion as allowed/not planned, but no
  per-package target item; multi-version dependency Phase 5 is unrelated
  (`engineering/status.md:45-57`).
- Dependency v2 explicitly defers "per-target code" as a non-goal
  (`docs/design/dependency-v2.md:34-39`); this refers to target-conditional
  source semantics, not to a build-time target choice, but it is the closest
  policy statement and should be clarified in any proposal.
- Workaround available **today**: run separate `lt build -t <target> <entry>`
  commands (for example from `[scripts]` with `sh -c`, matching the script
  example at `docs/package-manager.md:42-44`). Each target writes its own
  `out/<target>/` with its own metadata/runtime (`docs/install.md:60-62`).
  This works only when the separate entry closures do not import each other
  across targets; shared packages are simply recompiled into each target
  closure. There is no config, conflict validation, or single build-all command.

## 5. Recommended config shape and design space

### Option A (recommended minimal): manifest target defaults + per-package table

```toml
[build]
out = "dist"
target = "ts"          # optional default; fallback remains "ts"

[build.packages]
core = "ts"            # root package identity
server = "go"
```

Recommended semantics (design proposal, not implemented):

1. `[build] target` is an optional default target in
   `ts|py|go|c|rs`. Invalid values are manifest errors.
2. `[build.packages]` maps a **root project package** name to one target
   string in `ts|py|go|c|rs`. Keys follow the package naming grammar
   (`[a-z][a-z0-9_]*`); resolve keys with the same package-identity convention
   as `[native]` (`docs/design/native-packages.md:164-193`). For v1, restrict to
   root project packages (no dependency prefix, no `std`), and validate
   existence against root project packages like `validate_native_manifest`
   (`crates/lt-cli/src/main.rs:3960-4075`). Dependency packages are compiled
   according to their consumer target; configuring them as build roots is a
   separate feature.
3. **Precedence:** explicit CLI `-t/--target` wins for that invocation and
   compiles the whole closure for that target (needed for parity/testing across
   all five targets, consistent with `--out` overriding `[build] out` at
   `crates/lt-cli/src/main.rs:786-794`). Without `-t`, select target from the
   entry package's `[build.packages]` entry; if an entry declares packages with
   conflicting targets, error; otherwise use `[build] target`, else `ts`.
4. **Closure rule:** after loading/checking, if any loaded package (other than
   `std`/prelude) has an explicit `[build.packages]` target different from the
   selected target, error naming the package, its configured target, and the
   active target. Unconfigured packages inherit the selected target. Shared
   unconfigured library packages therefore compile separately into each target
   that imports them, which is the desired pure-LT reuse model and does not
   require an array of targets per package.
5. **No semantic change to packages:** target assignment is build selection and
   validation, not package identity, not emitted metadata in source, and not an
   emitter/IR change. `lt check` remains target-independent but validates
   manifest target syntax and key existence at the same point native keys are
   validated (`crates/lt-cli/src/main.rs:204-208,838-841`).
6. **Save/rewrite:** add fields to `BuildConfig`, validate in
   `parse_with_config`, and render them in `Manifest::save`
   (`crates/lt-pkg/src/lib.rs:304-319,394-415`).

Tradeoffs: minimal code and no language/emitter changes; each `lt build` still
takes one entry and emits one target, so building all configured packages still
means multiple invocations (or a script). It gives automatic target selection
and catches accidental cross-target imports.

### Option B: `lt build --all` / `lt test --all` grouped by configured target

Build each configured root package group for its target in one command:
group configured packages by target, load each group's closure, reject a
closure containing a package configured to a different target, emit each target
into `out/<target>/`, and run tests per target sequentially when `--run` is
used. `prepare` already accepts multiple entries internally (`lt test` uses
that; `crates/lt-cli/src/main.rs:1007-1019`), but `cmd_build` currently enforces
exactly one entry (`crates/lt-cli/src/main.rs:1352-1357`) and output names depend
on the common entry root (`crates/lt-cli/src/main.rs:411-445,812-817`), so
multi-entry output naming must be defined carefully. `lt test` already runs one
target's runner per invocation (`crates/lt-cli/src/main.rs:1056-1145`), so
multi-target test orchestration is new CLI behavior. This is the natural next
phase if "one command builds every package" is required.

### Option C: cross-target LT imports / per-package host boundary

Not recommended and blocked by the compiler model (§3). If the real goal is
platform-specific implementations behind one LT interface, use a `native`
package with per-target providers (`[native."pkg"] ts = ...`, `go = ...`), which
already exists (`docs/design/native-packages.md:164-207`). Cross-language
runtime composition belongs at the host/API boundary (`api`/`api abi`), not in
ordinary LT imports.

### Why not other config shapes

- `[build.packages]` is preferred over a top-level `[targets]`: `[build]` is
  already the home of build output settings shared by build/test/playground
  (`crates/lt-pkg/src/lib.rs:49-56`), and the table matches the user's suggested
  shape and `[native]`'s package-identity key convention.
- Workspace **members** are manifests/directories, not LT packages
  (`GLOSSARY.md:8-10`; `docs/package-manager.md:91-105`). Today `Manager` merges
  only member `[dependencies]`; root `[build]` wins
  (`crates/lt-pkg/src/lib.rs:1637-1681`), and `root_project_packages` skips
  nested `lt.toml` directories (`crates/lt-cli/src/main.rs:3990-3993`). If
  per-member targets are wanted, define a workspace-aware key/validation scheme
  or merge member build settings first; do not silently pretend member paths are
  package names.

## 6. Edge cases and constraints checklist

| Case | Constraint / required behavior |
|---|---|
| Cross-target import (`A(ts)` imports `B(go)`) | Must be a compile error in config mode. All modules in one program are emitted for one target and cross-package calls are same-language host imports (`crates/lt-emit-ts/src/ts.rs:333-351`; `crates/lt-emit-go/src/go.rs:924-953`). |
| Shared unconfigured package imported by roots of different targets | Allowed: compile it into each target output (it has no fixed target until a build selects one). Shared package with an explicit conflicting target → error. |
| `std` packages | Never configurable: built-in reserved dependency key (`docs/spec.md:1387-1398`); stdlib is target-independent source inlined into each target runtime (`crates/lt-emit-ts/src/lib.rs:100-158`; `crates/lt-emit-py/src/lib.rs:102-168`). |
| Native packages / providers | Provider resolution is already per selected target (`crates/lt-cli/src/main.rs:4097-4123`); missing provider error names package + target (`docs/design/native-packages.md:199-215,360-392`). A shared native package compiled for two targets needs both providers; type-only native packages need none (`docs/design/native-packages.md:365-369`). |
| `lt call --target` | Explicit target compiles whole program to that target (`crates/lt-cli/src/call.rs:1399-1419`); must remain an explicit override and ignore per-package defaults. Interpreter mode is target-independent. |
| `lt test` | Single target per invocation, tests emitted only for root modules (`crates/lt-emit-ts/src/lib.rs:173-180`, similarly other emitters), `--run` invokes one target runner (`crates/lt-cli/src/main.rs:1056-1145`). Conflicting target entries in one invocation should error; `--all` needs sequential per-target runners. |
| Output collisions / stale files | `out/<target>` separates targets, but separate invocations into the same target directory overwrite only written files and leave stale ones (`crates/lt-cli/src/main.rs:4534-4561`). Build metadata (`package.json`, `go.mod`, `Cargo.toml`, etc.) is per target output (`docs/install.md:60-62`). |
| Entry root naming | Root module output path is relative to the common entry root; a root package outside a single entry's directory errors (`crates/lt-cli/src/main.rs:812-819,870-883`). Multi-entry `--all` must pin output root/naming. |
| Target validation | Whole-program target restrictions still apply per target group (`crates/lt-cli/src/main.rs:449-512`), including C/Rust duplicate package names and by-value recursion. |
| `lt check` / `lt api` / LSP | `check` stays target-independent (`docs/cli.md:90-97`); `api --target` stays explicit mapping (`docs/cli.md:296-301`); neither should emit target code. `lt check` can validate config syntax/key existence without choosing a target; key existence validation should run only for the root manifest, not dependency manifests. |
| Workspace | Root `[build]` is effective; member `[build]` is not merged (`crates/lt-pkg/src/lib.rs:1637-1681`); root package scan skips member dirs (`crates/lt-cli/src/main.rs:3990-3993`). Workspace per-member targets remain an open design question. |
| Manifest compatibility | Additive keys should be ignored by older binaries like `[scripts]` (`docs/package-manager.md:66-76`); new binaries validate known target keys/values; `Manifest::save` must preserve new keys (`crates/lt-pkg/src/lib.rs:394-415`). |

## 7. What would need to change (implementation outline)

**Phase 1 — manifest + selection/validation only (no emitters/HIR/IR):**

- `crates/lt-pkg/src/lib.rs`: add `target: Option<String>` and
  `packages: BTreeMap<String, String>` to `BuildConfig`; validate both target
  names and package-key grammar in `parse_with_config`; preserve in `save`
  (`crates/lt-pkg/src/lib.rs:49-56,304-319,394-415`).
- `crates/lt-cli/src/main.rs`: select target in `cmd_build`/`cmd_test` from
  explicit CLI flag or manifest (`1316-1371`, `962-1019`); add post-load
  validation against configured package targets and package existence
  (alongside `validate_native_manifest` at `204-208,3960-4075`); keep
  `target_validation` per selected target (`449-512`).
- Tests at approved seams: `crates/lt-pkg/tests/package.rs` for parse/error/save
  round-trip; `crates/lt-cli/tests/cli.rs` for default selection, CLI override,
  conflicting closure error, unknown package error, and target output paths.
- Docs: `docs/spec.md` §13 manifest, `docs/package-manager.md`,
  `docs/cli.md` (`lt build`/`lt test`), `CHANGELOG.md`.

**Phase 2 — optional `--all` orchestration:**

- Group root packages from `[build.packages]` by target, load each group's
  closure, reject cross-target conflicts, emit each target once, and add
  per-target test-runner orchestration. This is CLI-level work reusing
  `prepare_ex`/emitters; still no emitter/IR semantics change.

**Explicit non-goal:** cross-target ordinary LT imports or target-specific LT
source behavior. Use `native` providers or host APIs for target-specific
implementations (`docs/design/native-packages.md:51-68`), respecting ADR-0002
and the no-per-target-conditional-code rule (`docs/spec.md:97-101`).

## Primary sources

- `crates/lt-cli/src/main.rs` — `cmd_check`, `cmd_build`, `cmd_test`,
  `prepare_ex`, output naming, `configured_out`, `target_validation`,
  `validate_native_manifest`, `native_tasks`, `write_output_files`.
- `crates/lt-pkg/src/lib.rs` — `BuildConfig`, `ManifestFile`/`Manifest`,
  `parse_with_config`, `validate_out`, `Manager::new`, `Manifest::save`.
- `crates/lt-hir/src/loader.rs` — entry loading, import closure, package index.
- `crates/lt-ir/src/ir.rs` — target-neutral programs/modules.
- `crates/lt-emit-{ts,py,go,c,rs}` — whole-program emission and same-target
  cross-module imports.
- `crates/lt-cli/src/call.rs` — host backend target selection.
- `docs/spec.md` §1, §13, §16; `docs/design/dependency-v2.md`;
  `docs/design/native-packages.md`; `docs/adr/0002-five-target-parity-invariant.md`;
  `docs/package-manager.md`; `docs/cli.md`; `docs/backends/index.md`;
  `docs/install.md`; `GLOSSARY.md`.
- `engineering/status.md` — current work order and policy state.
