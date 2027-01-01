# Research: Configuration formats, structure, and config-as-LT

Status: research note for the build-profile and manifest-format question. Not a
decision record.
Research date: 2026-12-31. Repo snapshot: post-0.19.0 `main`
(`engineering/status.md:7-12`).

## Question

The design question under discussion is per-package/entry build targets via
named build profiles in `lt.toml`. Before deciding, this note asks:

1. What config formats and structures do real language/tool ecosystems use?
2. What properties do tool authors and users demonstrably value (grounded in
   official design rationale, not anecdote)?
3. Could Lingua Tungga use a `.lt` file as its project/build config, like
   `vite.config.ts`, instead of declarative `lt.toml`?
4. What should LT do for manifest format, profiles/defaults/inheritance, and
   an executable escape hatch?

Evidence labels used below: **fact** = documented in a primary source or repo
code; **opinion** = author recommendation; **speculation** = not verified.

## Executive summary

- **TOML is the strongest fit for `lt.toml`.** The ecosystem evidence favours a
  small, human-readable, comment-friendly, statically parseable data manifest
  for package/dependency metadata, with executable build logic kept in a
  separate, explicit escape hatch. Primary rationale: TOML's own goals and
  comparison with JSON, YAML, and legacy key-value formats (comments,
  unambiguous hash mapping, easy parsing), and PEP 518's explicit TOML choice
  ("human-usable", flexible,
  standardized, "not overly complex" unlike YAML).
- **Profiles, explicit inheritance, defaults, and overrides are the common
  structural pattern**, not executable config: Cargo profiles (`inherits`,
  per-package overrides), tsconfig `extends`, Cargo `.cargo/config.toml`
  parent-directory merging, MSBuild `Directory.Build.props`, Deno parent
  discovery, and Bun's local-over-global `bunfig.toml`.
- **Executable config is a deliberate split, not a replacement for the
  manifest.** Cargo keeps `Cargo.toml` static and offers `build.rs` as a
  separate compiled/executed script. Vite/Next/ESLint/Nox execute host-language
  config; those tools accept the cost of executing trusted code and are
  generally not package registries that must parse manifests server-side.
- **For LT, a `.lt` manifest is architecturally costly and conflicts with
  existing policy.** `lt.toml` is needed before dependency resolution,
  workspace-root discovery, lock verification, LSP/check, packaging, and
  registry metadata. LT has no IO in the language by design, `lt-interp` is a
  pure-IR interpreter that rejects native calls and cannot represent all
  types, and the repo explicitly forbids implicit build scripts/hooks and
  executes providers only from explicit root-approved entries.
- **Recommendation (opinion):** keep `lt.toml` as TOML; add static,
  data-only build profiles with explicit `inherits`, CLI `--profile` override,
  and per-package/entry overrides following Cargo/tsconfig patterns. If
  computation is needed, add an explicit script/generator escape hatch (reusing
  `[scripts]`/`lt run`, or a separately invoked `lt` command) rather than
  executing the manifest. Defer config-as-LT; if ever added, scope it as an
  optional local-only overlay after the static manifest is loaded, never as
  dependency/published metadata.

## 1. Ecosystem survey

### 1.1 Rust / Cargo — static manifest + separate executable build script

Facts (Cargo Book / TOML docs):

- `Cargo.toml` is TOML:
  [Cargo Book: The Manifest Format](https://doc.rust-lang.org/cargo/reference/manifest.html#the-manifest-format)
  ("It is written in the TOML format"). The manifest has `[package]`,
  `[dependencies]`, `[profile.*]`, `[workspace]`, and build metadata
  ([Cargo Book: Manifest Format §The `[profile.*]` sections](https://doc.rust-lang.org/cargo/reference/manifest.html#the-profile-sections)).
- Profiles are named built-ins (`dev`, `release`, `test`, `bench`) plus custom
  profiles that must name `inherits`; `--profile` selects one, and per-package
  overrides use `[profile.<name>.package.<pkg>]`
  ([Cargo Book: Profiles §Default profiles, §Custom profiles, §Profile selection, §Overrides](https://doc.rust-lang.org/cargo/reference/profiles.html)).
- Workspace inheritance is **explicit opt-in** in members:
  `version.workspace = true` pulls from `[workspace.package]`; dependency
  inheritance uses `[workspace.dependencies]` and `workspace = true` in member
  dependencies
  ([Cargo Book: Workspaces §The package table, §The dependencies table](https://doc.rust-lang.org/cargo/reference/workspaces.html)).
- `.cargo/config.toml` is TOML and is discovered from the current directory and
  all parents, with `$CARGO_HOME/config.toml` providing personal defaults;
  matching keys merge/are unified, and environment variables can override
  config keys ([Cargo Book: Configuration §Hierarchical structure, §Configuration format, §Environment variables](https://doc.rust-lang.org/cargo/reference/config.html)).
- `build.rs` is the executable escape hatch, kept out of the manifest's data
  model: "Placing a file named `build.rs` in the root of a package will cause
  Cargo to compile that script and execute it just before building the
  package"; `[package] build` selects another path or `build = false` disables
  it ([Cargo Book: Build Scripts §Life Cycle of a Build Script](https://doc.rust-lang.org/cargo/reference/build-scripts.html#life-cycle-of-a-build-script);
  [Cargo Book: Manifest Format §The build field](https://doc.rust-lang.org/cargo/reference/manifest.html#the-build-field)).

Illustrative structure:

```toml
[profile.release]
inherits = "dev"
lto = "thin"

[profile.release.package.foo]
opt-level = 3

[workspace.package]
edition = "2024"

[package]
name = "member"
version.workspace = true
```

### 1.2 JavaScript / TypeScript ecosystem — multiple formats, JS-config tools are common

Facts:

- **`package.json`** is JSON: npm's official reference lists fields such as
  `scripts`, `dependencies`, `exports`, `type`, `engines`, etc.
  ([npm Docs: package.json](https://docs.npmjs.com/cli/v11/configuring-npm/package-json)).
  JSON itself has no comment syntax in RFC 8259 §2
  ([RFC 8259: 2. JSON Grammar](https://www.rfc-editor.org/rfc/rfc8259#section-2)).
- **`tsconfig.json`** uses `extends` for inheritance; the value may be a string
  or array, and "when an array is provided, later configuration files override
  earlier ones" ([TSConfig Reference §Extends](https://www.typescriptlang.org/tsconfig/#extends)).
  The reference examples are published as `jsonc` code blocks, and the handbook
  documents a JSON Schema shipped with TypeScript 7.1+
  ([Using tsconfig.json §Schema](https://www.typescriptlang.org/docs/handbook/tsconfig-json.html#schema)).
- **Vite** auto-discovers `vite.config.js` (JS/TS extensions supported) and
  executes/bundles it; it supports `defineConfig` for TypeScript intellisense,
  conditional/async functions receiving `{ command, mode, isSsrBuild,
  isPreview }`, and `loadEnv`; JS config can import plugins and compute values
  ([Vite: Configuring Vite §Config Intellisense, §Conditional Config, §Async Config, §Using Environment Variables in Config](https://vite.dev/config/)).
  Modes and `.env` files are layered: dev defaults to `development`, build to
  `production`, loading `.env`, `.env.local`, `.env.[mode]`,
  `.env.[mode].local` in precedence order ([Vite: Env Variables and Modes §.env Files, §Modes](https://vite.dev/guide/env-and-mode.html)).
- **Next.js** config is `next.config.js` (ESM/TS variants documented) and can be
  a function `(phase, { defaultConfig }) => config`, async, with a `phase`
  field; it is code executed by Next.js
  ([Next.js: next.config.js §ECMAScript Modules, §Configuration as a Function, §Async Configuration, §Phase, §TypeScript](https://nextjs.org/docs/app/api-reference/config/next-config-js)).
- **Deno** reads `package.json` and/or `deno.json`/`deno.jsonc`; `deno.jsonc`
  explicitly supports comments and trailing commas, and Deno auto-detects it
  in the current or parent directories
  ([Deno Docs: Config files §package.json, §deno.json](https://docs.deno.com/runtime/fundamentals/configuration/)).
- **Bun** uses `bunfig.toml` only for Bun-specific settings and says it relies
  on pre-existing `package.json` and `tsconfig.json` where it can; local
  `bunfig.toml` overrides global, and CLI flags override bunfig
  ([Bun Docs: bunfig.toml §Global vs. local](https://bun.sh/docs/runtime/bunfig)).
- **ESLint flat config** is JavaScript/TypeScript (`eslint.config.js`, `.mjs`,
  `.cjs`, `.ts`, etc.) exporting an array of config objects, using native
  imports rather than `extends`
  ([ESLint Docs: Configuration Files §Configuration File, §Configuration Objects](https://eslint.org/docs/latest/use/configure/configuration-files)).
  ESLint's own retrospective says the old system accumulated complexity through
  incremental features (`extends`, personal configs, multiple formats, `root`,
  `overrides`); adding JS config alongside non-JS formats created an
  **incompatibility**, because arbitrary JS objects could bypass validation of
  the non-JS formats
  ([ESLint Blog: ESLint's new config system, Part 1 §Multiple config file formats, §The need for simplification](https://eslint.org/blog/2022/08/new-config-system-part-1/)).
  Flat config's stated goals included one way to define configs, runtime-native
  import resolution, and sensible defaults; `extends` became an explicit
  imported config inserted into a flat cascade where the last matching config
  wins ([ESLint Blog: Part 2 §The goals of flat config, §The new config file: eslint.config.js, §Goodbye extends, hello flat cascade](https://eslint.org/blog/2022/08/new-config-system-part-2/)).
- **Prettier** accepts configuration from `package.json`, JSON/YAML/JSON5,
  JS/TS/CJS/MJS, and TOML (`.prettierrc.toml`), searches upward, supports
  overrides and a published JSON Schema
  ([Prettier Docs: Configuration File §Configuration File, §Configuration Overrides, §Configuration Schema](https://prettier.io/docs/configuration)).

Illustrative structures:

```jsonc
// tsconfig.json (JSONC in TypeScript's own examples)
{
  "extends": ["@tsconfig/node24/tsconfig.json", "./tsconfig.base.json"],
  "compilerOptions": { "strict": true },
  "include": ["src/**/*"]
}
```

```ts
// vite.config.ts — conditional config is why Vite chose JS/TS
import { defineConfig, loadEnv } from "vite";
export default defineConfig(({ command, mode }) => {
  const env = loadEnv(mode, process.cwd());
  return { define: { __APP_ENV__: JSON.stringify(env.APP_ENV) } };
});
```

### 1.3 Python — `pyproject.toml` is the unified static standard

Facts:

- The packaging standard specifies `pyproject.toml` "is written in TOML" and
  defines `[build-system]`, `[project]`, `[dependency-groups]`, and `[tool]`;
  other tools are expected to place configuration under `[tool]`
  ([Python Packaging User Guide: pyproject.toml specification §The pyproject.toml file, §Arbitrary tool configuration](https://packaging.python.org/en/latest/specifications/pyproject-toml/)).
- PEP 518 gives explicit format rationale: TOML was chosen as "human-usable
  (unlike JSON), ... flexible enough (unlike configparser), stems from a
  standard (also unlike configparser), and ... not overly complex (unlike
  YAML)" ([PEP 518 §Specification (File Format)](https://peps.python.org/pep-0518/#file-format)).
- **tox** supports TOML and a deprecated key-value format, with discovery
  precedence across its legacy config file, `setup.cfg`, `pyproject.toml`
  (`[tool.tox]`), and `tox.toml`
  ([tox Docs: Configuration §Discovery and file types, §tox.toml](https://tox.wiki/en/latest/reference/config.html)).
- **nox** is executable Python: it looks for `noxfile.py` by default and
  defines sessions with Python functions and `@nox.session`
  ([Nox Docs: Configuration & API §Noxfile, §Defining sessions](https://nox.thea.codes/en/stable/config.html)).
  Here the split is visible in Python: declarative `pyproject.toml` for project
  metadata/tools, and a Python `noxfile.py` when workflows need programmability.

### 1.4 Go — a purpose-built line-oriented DSL

Facts:

- `go.mod` is a UTF-8 line-oriented directive file with a small custom grammar
  (`module`, `go`, `toolchain`, `require`, `replace`, `exclude`, `retract`,
  etc.); comments start with `//` and `/* */` is not allowed; "The go.mod file
  is designed to be human readable and machine writable"; the toolchain edits
  it through commands such as `go mod edit` and `golang.org/x/mod/modfile`
  ([Go Modules Reference: go.mod files §Lexical elements, §Grammar, §Automatic updates; §go mod edit](https://go.dev/ref/mod#go-mod-files)).
- `go.work` reuses the same lexical rules and directives (`go`, `toolchain`,
  `use`, `replace`) for multi-module workspaces; Go also notes committing
  `go.work` is "generally inadvisable" because it can override local
  workspaces/CI module selection
  ([Go Modules Reference: Workspaces §go.work files](https://go.dev/ref/mod#go-work-files)).
- Go splits: `go.mod`/`go.work` are static metadata; package-level build
  constraints live in source files and build flags/flags, not in the manifest.

### 1.5 Other notable designs (focused)

Facts:

- **Zig** uses `build.zig` — a program in Zig (`pub fn build(b: *std.Build)` with
  `b.addExecutable`, options via `b.option`, etc.) — alongside the data manifest
  `build.zig.zon`; Zig 0.14 added package identity rules for `build.zig.zon`
  (`name`, `version`, `fingerprint`) to support hashes, version selection, and
  lazy fetching
  ([Zig Build System §Simple Executable, §User-Provided Options](https://ziglang.org/learn/build-system/);
  [Zig 0.14.0 Release Notes §New Package Hash Format](https://ziglang.org/download/0.14.0/release-notes.html)).
- **C# / .NET** projects are MSBuild XML (`Project` root, SDK attribute, `.csproj`)
  ([.NET project SDKs §Project files](https://learn.microsoft.com/en-us/dotnet/core/project-sdk/overview);
  [MSBuild schema reference](https://learn.microsoft.com/en-us/visualstudio/msbuild/msbuild-project-file-schema-reference));
  folder-level defaults come from `Directory.Build.props` imported early by
  MSBuild ([Customize the build by folder §Directory.Build.props](https://learn.microsoft.com/en-us/visualstudio/msbuild/customize-by-directory)).
- **Kotlin Gradle DSL** uses compiled `build.gradle.kts` scripts with
  type-safe model accessors, IDE completion/refactoring, and compile-time
  warnings ([Gradle Kotlin DSL Primer §Kotlin DSL scripts, §IDE support, §Type-safe model accessors](https://docs.gradle.org/current/userguide/kotlin_dsl.html)).

## 2. What tool authors and users demonstrably value

These are documented design rationales and observable ecosystem choices, not a
survey of developer opinion.

| Valued property | Primary evidence | Honest trade-off |
|---|---|---|
| Comments and readable diffs | TOML README says TOML combines "comments (unlike JSON)" with "simplicity (unlike YAML)"; PEP 518 chose TOML as human-usable; Deno supports `.jsonc` comments and trailing commas. | JSON is simpler for machines but has no comments; JSONC is a non-standard extension. YAML allows comments but has implicit typing/anchors and a larger spec. |
| Minimal, unambiguous, machine-editable syntax | TOML goals: "minimal configuration file format ... easy to read due to obvious semantics ... map unambiguously to a hash table"; PEP 518 notes TOML is standardized and flexible; Go's `go.mod` is explicitly "human readable and machine writable". | TOML still has nesting/array-of-table syntax that can be awkward for deeply nested data; Go had to write a custom parser/formatter/editor API. |
| Static validation, schema, autocomplete | TypeScript documents a `tsconfig` JSON Schema; Prettier links a JSON Schema; Gradle Kotlin DSL offers compile-time typing and type-safe accessors; Cargo/uv/pyproject validate manifest fields without running project code. | Static formats need per-tool validators/schemas; executable config gets native language tooling but validation depends on the tool and may require running code. |
| Defaults + named profiles + overrides | Cargo has built-in profiles, `inherits`, `--profile`, and per-package overrides; Vite has modes and `.env.[mode]`; MSBuild has `Directory.Build.props`; Bun local overrides global and CLI overrides both. | More layers create precedence questions; Cargo/ESLint history shows features like `extends`/`overrides`/`root` can accumulate complexity (ESLint Part 1). |
| Explicit inheritance, not accidental magic | Cargo workspace inheritance is opt-in with `.workspace = true`; tsconfig `extends` accepts an array where later entries override earlier; Cargo `.cargo/config.toml` merges parent/local/user config. | Explicit opt-in is more verbose; implicit merging is shorter but harder to reason about (Go even discourages committing `go.work`). |
| Reuse existing config formats; add a tool-specific file only when needed | Bun uses `package.json`/`tsconfig.json` where possible and `bunfig.toml` only for Bun-specific settings; Deno supports both `package.json` and `deno.json[c]`; tox can live in `pyproject.toml` or `tox.toml`. | Multiple accepted locations/formats can confuse discovery; tox now has a five-location precedence chain and deprecates its legacy format. |
| Typed/executable escape hatch | Vite config is JS/TS with `defineConfig` types, conditional/async functions, and plugin imports; Next config is a JS/TS function with phases; ESLint flat config uses native JS imports; Python nox uses `noxfile.py`; Cargo uses `build.rs`. | Executable config is arbitrary trusted code: it can depend on environment/network, must be executed to be known, is harder for registries/static analysis, and creates trust/bootstrap issues. ESLint Part 1 explicitly reports the incompatibility that arose when JS objects bypassed non-JS validation. |
| Non-executable core + separate build script | Cargo keeps `Cargo.toml` data-only and runs optional `build.rs` before building; Zig keeps `build.zig.zon` metadata separate from `build.zig` program. | The escape hatch is still arbitrary code and needs its own sandbox/trust/permission story if dependencies can ship it. |

Notes on format pitfalls from primary specs:

- **JSON (RFC 8259):** grammar defines strings/numbers/objects/arrays/literals
  with no comment production; design goals are minimal, portable, textual, and
  a subset of JavaScript
  ([RFC 8259 §1, §2](https://www.rfc-editor.org/rfc/rfc8259#section-2)).
- **YAML 1.2:** design goals prioritize human readability, portability, native
  dynamic-language structures, generic tools, one-pass processing, and
  extensibility; it includes anchors/aliases and explicit "Loading Failure
  Points" (ill-formed streams, unidentified aliases, unresolvable/unknown tags,
  invalid content, non-unique keys, unavailable native types)
  ([YAML 1.2.2 §1.1 Goals, §3.2.2.2 Anchors and Aliases, §3.3 Loading Failure Points](https://yaml.org/spec/1.2.2/)).
  PEP 518's "not overly complex (unlike YAML)" is consistent with that larger
  surface area.
- **TOML:** explicitly "not intended for serializing arbitrary data
  structures"; top-level must be a table; unlike JSON it allows comments,
  unlike YAML it keeps simpler syntax, and unlike legacy key-value formats it
  has a standard and
  handles nesting
  ([TOML README §Objectives, §Comparison with Other Formats](https://github.com/toml-lang/toml#objectives)).

Survey data: I did not find a high-trust survey that directly measures
config-format preference. The Stack Overflow Developer Survey technology
section tracks languages/frameworks/databases/tools, not manifest formats
([Stack Overflow Developer Survey 2024: Technology](https://survey.stackoverflow.co/2024/technology)),
so no survey statistic is used as evidence here. The conclusions above rest on
official specifications, official docs, and first-party design blogs.

## 3. Feasibility of a `.lt` config in Lingua Tungga

### 3.1 How LT currently loads and uses manifests (facts)

- **Manifest is pure static TOML parsed by `lt-pkg`.** `ManifestFile` has
  `package`, `workspace`, `dependencies`, `native`, `scripts`, `build`, `api`
  (`crates/lt-pkg/src/lib.rs:227-243`); parsing calls `toml::from_str`
  (`crates/lt-pkg/src/lib.rs:299-306`); `lt-pkg` depends only on `toml`,
  `serde`, `semver`, etc., not on `lt-interp` or a compiler runtime
  (`crates/lt-pkg/Cargo.toml:9-18`). Loading also checks that every workspace
  member has `lt.toml` (`crates/lt-pkg/src/lib.rs:277-291`).
- **Discovery and workspace root happen before any compilation.** The CLI's
  `project_root` walks ancestors looking for `lt.toml`
  (`crates/lt-cli/src/main.rs:373-409`); the LSP finds the project root the
  same way (`crates/lt-cli/src/lsp.rs:557-582`); `lt run` finds the nearest
  `lt.toml` (`crates/lt-cli/src/main.rs:301-322`). `Manager::new` discovers the
  workspace root before loading the lock/manifest
  (`crates/lt-pkg/src/lib.rs:1604-1624`), and workspace discovery parses
  `lt.toml` structurally as TOML—even has a line-scan fallback for
  `[workspace]` if full TOML parsing fails
  (`crates/lt-pkg/src/lib.rs:3195-3237`).
- **Build/check load dependencies from the manifest before compiling anything.**
  `prepare_ex` resolves entries, finds the project root, constructs `Manager`
  (which loads the manifest/lock in `Mode::Locked`), then loads/checks sources
  with dependencies (`crates/lt-cli/src/main.rs:805-840`). `lt check` does the
  same (`crates/lt-cli/src/main.rs:193-202`); `lt build` calls `prepare` before
  emitting (`crates/lt-cli/src/main.rs:1373-1395`). `lt check` is
  target-independent and never executes providers.
- **Manifest is rewritten as data by package-manager commands.**
  `lt add`/`lt remove`/`lt update` operate on the parsed `Manifest`/`DepSpec`
  (`crates/lt-pkg/src/lib.rs:1982-2079,2082-2140`); `lt add`/`lt update`
  synchronize dependency `[native]` metadata into the root manifest
  (`docs/design/native-packages.md:71`). `Manifest::save` regenerates the whole
  TOML file from the struct and emits the header `# Generated by lt add`
  (`crates/lt-pkg/src/lib.rs:394-497`). It currently preserves known fields but
  not arbitrary comments/formatting/unknown structures; any new build/profile
  keys must be added there to survive rewrites (same constraint noted in
  `engineering/per-package-target-research.md:114-117`).
- **Manifest bytes are part of identity, locks, and archives.** Registry
  archives include `lt.toml` bytes read directly from disk
  (`crates/lt-pkg/src/lib.rs:5184-5205`); lock file hashes include `lt.toml`
  (`crates/lt-pkg/src/lib.rs:3388-3398`); publishing requires `[package]`
  metadata and rejects `path`/`git` dependencies
  (`crates/lt-pkg/src/lib.rs:2232-2275`); registry protocol archives require
  `lt.toml` at archive root and deterministic file modes
  (`docs/design/dependency-v2.md:194-199,238-243`).
- **User/registry config is also TOML.** Registry config is
  `~/.config/lt/config.toml` with `[registries]`, credentials are
  `credentials.toml` with mode `0600`
  (`crates/lt-pkg/src/registry.rs:68-121`; `docs/design/dependency-v2.md:209-223`).
  Lock v2 is TOML (`docs/package-manager.md:133-160`; parser/serializer in
  `crates/lt-pkg/src/lib.rs:1202-1270`).
- **LT language has no host IO, and the interpreter is pure/partial.**
  `docs/spec.md:97-101` lists IO, async, concurrency, macros, and per-target
  conditional code as things that "do not exist and never will". `lt-interp`
  is a pure-Rust IR interpreter that depends only on `lt-hir`/`lt-ir`
  (`crates/lt-interp/src/lib.rs:12-17`; `crates/lt-interp/Cargo.toml:9-12`);
  `lt call` (interpreter mode) never executes `[native]` providers
  (`docs/cli.md:200-207`), rejects generics/function-typed params/handles,
  cannot represent `Decimal`/`Bytes`/`JsonNumber`, and errors on native items
  (`docs/cli.md:154-181,246-256`).
- **Executable build commands are already an explicit, narrow escape hatch.**
  `[native]` providers are argv arrays (never shell strings), only root
  `lt.toml` entries execute, dependency entries are passive metadata, and
  `lt check`, `lt fmt`, LSP, and `lt api` never execute providers
  (`docs/design/native-packages.md:59-60`; `docs/cli.md:381-397`). Providers are
  subprocesses and are not OS-sandboxed in v1
  (`docs/design/native-packages.md:597-607`). `[scripts]` are local-only and
  `lt run` is a pure dispatcher that never resolves/compiles
  (`docs/package-manager.md:66-76`; `docs/cli.md:108-138`). Dependency v2 locks
  "no build scripts/hooks" as a non-goal (`docs/design/dependency-v2.md:51`).
- **Parity/no-target-specific behavior:** ADR-0002 requires identical
  observable behavior across TS/Python/Go/C/Rust
  (`docs/adr/0002-five-target-parity-invariant.md:1-5`), and per-target
  conditional code is a permanent non-goal (`docs/spec.md:97-101`).

### 3.2 What would be needed if `lt.toml` became `.lt` (analysis)

| Requirement | What config-as-LT would need | Feasibility / risk |
|---|---|---|
| Find project/workspace root before compilation | Parse/compile `.lt` at every ancestor or use a separate static marker; `structural_workspace_members` currently reads TOML text before full validation (`crates/lt-pkg/src/lib.rs:3195-3237`). | **High cost.** A `.lt` config may need std/dependencies/workspace to compile; workspace root is needed to find members/lock. Circular bootstrap. |
| Parse package/dependency metadata | Either a restricted data-only `.lt` subset or full compiler+interpreter in `lt-pkg`; `lt-pkg` currently has no interp dependency and `Manifest::save` writes data directly (`crates/lt-pkg/src/lib.rs:394-497`). | **High cost.** Full execution violates check/LSP safety; a restricted subset duplicates TOML-like data syntax in a language that already has no map/object literal config convention. |
| `lt add/remove/update` rewrite manifest | AST-level source editing or code generation that preserves user code/comments; arbitrary loops/conditionals cannot be safely round-tripped. | **High risk.** Today `Manifest::save` intentionally regenerates from data; generated `.lt` code would drift from user-written code and `managed` native entries would need code edits (`docs/design/native-packages.md:71`). |
| `lt check`/`lt fmt`/LSP/`lt api` | Must execute config code to know deps/build settings, or statically evaluate it. | **Conflicts with policy.** Repo rule: check/fmt/LSP/api never execute providers (`docs/design/native-packages.md:59-60`; `docs/cli.md:396`). Executing user config on editor open/check introduces arbitrary-code trust and performance costs. |
| Publish/registry/`lt.lock` | Registry server validates metadata, archives `lt.toml`, consumers hash `lt.toml` (`docs/design/dependency-v2.md:194-199,238-243`; `crates/lt-pkg/src/lib.rs:3388-3398,5184-5205`). A `.lt` manifest would need deterministic evaluation without executing untrusted code server-side, or registry spec changes. | **High cost / security risk.** Current archive/lock integrity assumes static bytes. `[package]` metadata and dependency graph must be readable without running code. |
| Computation/conditional config | LT language has no IO/async/concurrency (`docs/spec.md:97-101`); `lt-interp` rejects native calls and some types (`docs/cli.md:154-181,246-256`); host values (env/CI) would require new native/host APIs or a provider subprocess. | **High cost.** You would need to design a new config-execution API/trust model, sandboxing, deterministic env access, and interpreter coverage. |
| Cross-target/parity | If config can branch on target/env, behavior becomes non-portable; LT forbids per-target conditional code and guarantees five-target parity (`docs/adr/0002-five-target-parity-invariant.md:1-5`; `docs/spec.md:97-101`). | **Design tension.** Build orchestration may select targets, but config-as-code invites target-specific policy that conflicts with the parity model. |

Comparison with the two established patterns:

- **Vite/Next/ESLint execute JS/TS config.** Vite bundles/loads the config and
  exposes `defineConfig`, conditional/async config, modes/env
  ([Vite: Configuring Vite](https://vite.dev/config/)); Next executes a config
  function with phases ([Next.js: next.config.js](https://nextjs.org/docs/app/api-reference/config/next-config-js));
  ESLint evaluates `eslint.config.js` with native imports
  ([ESLint Docs: Configuration Files](https://eslint.org/docs/latest/use/configure/configuration-files)).
  These are host-language tools with a JS/TS runtime; their config is trusted
  local code. They are not package registries whose index server must parse
  published manifests as data, and ESLint's own retrospective shows the cost
  when JS and non-JS formats diverged
  ([ESLint Blog Part 1](https://eslint.org/blog/2022/08/new-config-system-part-1/)).
- **Cargo executes `build.rs` but keeps `Cargo.toml` static.** Cargo resolves
  dependencies, workspaces, and profiles from TOML, and runs `build.rs` only as
  an explicit additional build step
  ([Cargo Book: Build Scripts](https://doc.rust-lang.org/cargo/reference/build-scripts.html#life-cycle-of-a-build-script);
  [Cargo Book: Manifest Format](https://doc.rust-lang.org/cargo/reference/manifest.html#the-manifest-format)).
  Zig similarly separates `build.zig.zon` data from `build.zig` code
  ([Zig Build System](https://ziglang.org/learn/build-system/);
  [Zig 0.14.0 Release Notes](https://ziglang.org/download/0.14.0/release-notes.html)).
  LT already has this split conceptually via static `lt.toml` plus explicit
  `[scripts]`/`[native]` providers.

### 3.3 What is possible vs costly/risky

- **Possible with modest effort:** static TOML profiles/defaults/inheritance,
  CLI `--profile`, validation, and per-package overrides. No runtime, manifest
  schema redesign, or trust change needed; only `lt-pkg` parsing/saving,
  `lt-cli` selection, and docs/tests.
- **Possible but costly:** an optional local generator/overlay written in LT
  (or any language) invoked explicitly by the user/script to produce TOML or
  resolved settings. Because `[scripts]` already dispatches argv without
  implicit execution (`docs/cli.md:108-138`), a script can run an external
  generator; if LT itself is used, it must be invoked through `lt call`/a host
  target (which requires toolchain and has interpreter limitations) and cannot
  read env/files unless native providers or host APIs are added.
- **Costly/risky and not recommended:** making `.lt` the manifest itself before
  dependency resolution/workspace discovery. It breaks the static
  bootstrap/validation/publish/lock model and conflicts with the no-implicit-
  execution policy.
- **Speculation (not designed here):** a future "config overlay" feature where
  a static `lt.toml` is loaded first, then an optional local-only `.lt` file
  computes overrides with a restricted API (pure values + explicit inputs),
  cached and never shipped/published. This could be feasible but needs a new
  language-runtime host API, sandboxing/trust policy, LSP behavior, and
  reproducibility rules; it is not worth the cost for the current build-profile
  design.

## 4. Recommendations for Lingua Tungga

### Evidence-based conclusions

1. **Keep the manifest format TOML.** It matches TOML's stated design goals
   (comments, minimal syntax, unambiguous table mapping), PEP 518's explicit
   rationale, Cargo/uv/pyproject/tox/Bun precedent, and LT's existing parser,
   lock/config files, registry archives, and `lt add/update` rewrite path
   (`docs/design/dependency-v2.md:69-95,194-243`;
   `crates/lt-pkg/src/lib.rs:227-306,394-497`).
2. **Keep the manifest data-only and keep executable logic behind explicit
   commands.** Cargo's `build.rs`/Zig `build.zig` vs `build.zig.zon` split,
   LT's no-IO language core (`docs/spec.md:97-101`), and LT's existing
   root-only `[native]`/`[scripts]` policies
   (`docs/design/native-packages.md:59-60,597-607`; `docs/cli.md:381-397`)
   all support this.
3. **Use static profiles/defaults/inheritance/overrides.** Ecosystem patterns:
   Cargo `[profile.release] inherits = "dev"` and per-package overrides
   ([Cargo Book: Profiles](https://doc.rust-lang.org/cargo/reference/profiles.html)),
   tsconfig `extends` array with later-wins
   ([TSConfig Reference §Extends](https://www.typescriptlang.org/tsconfig/#extends)),
   Cargo config hierarchy
   ([Cargo Book: Configuration §Hierarchical structure](https://doc.rust-lang.org/cargo/reference/config.html)),
   and Bun local-over-global/CLI-over-config
   ([Bun Docs: bunfig.toml §Global vs. local](https://bun.sh/docs/runtime/bunfig)).

### Opinion: concrete shape for LT

These are recommendations, not decisions. They preserve current behavior when
no profiles are declared.

1. **Manifest stays `lt.toml` (TOML). Do not switch to JSON/YAML.** JSON lacks
   comments (RFC 8259 §2) and would make manual edits worse; YAML adds implicit
   typing/anchors/spec complexity (YAML 1.2.2 §1.1, §3.2.2.2, §3.3) and PEP 518
   already argued it is "overly complex" for this role. JSONC would require a
   custom dialect and still lacks TOML's table ergonomics; it is not worth
   churning the manifest/lock/user-config ecosystem.
2. **Put build profiles under the existing `[build]` table, as pure data.**
   Keep existing `[build] out`; add named profiles and a default selector with
   explicit `inherits`, mirroring Cargo's `inherits` and tsconfig `extends`.
   Example shape (illustrative, not final syntax):

   ```toml
   [build]
   out = "out"
   default_profile = "dev" # optional; CLI --profile wins

   [build.profiles.dev]
   target = "ts" # default target for entries/packages not listed

   [build.profiles.dev.packages]
   app = "ts"
   worker = "go"

   [build.profiles.release]
   inherits = "dev" # explicit; inherit dev then override

   [build.profiles.release.packages]
   app = "py"
   worker = "go"
   ```

   Rationale: nested TOML tables are already how LT models `[native]` and
   `[scripts]`; profiles are additive, statically validated, and survive
   `Manifest::save` if explicitly added to its writer
   (`crates/lt-pkg/src/lib.rs:394-497`). Keep profile values as data
   (targets/paths/booleans), not code; validate target names against
   `ts|py|go|c|rs` and reject unknown keys/conflicts with clear errors. Do not
   add implicit multi-level magic: either inherit base `[build]` defaults or an
   explicit `inherits` chain; if `inherits` is supported, make cycles an error
   and document precedence once (Cargo/tsconfig both document override order).

3. **Precedence (opinion):** explicit CLI flags > selected profile > inherited
   profile > base `[build]` defaults. This matches Vite/Next modes, Bun's
   CLI-over-config, Cargo's `--profile`, and LT's existing `--out`/`--target`
   behavior (`docs/cli.md:268-284`). Keep `lt check` target-independent and
   avoid executing anything for profile resolution; profile selection is
   needed only when a command actually emits/runs a target.
4. **Per-package targets should follow the existing per-package research
   boundary** (`engineering/per-package-target-research.md`): profiles select
   build roots/targets, but do not add cross-target imports or per-target
   conditional source behavior; missing native providers still error by
   package+target per current rules. A profile is orchestration, not a new
   language semantic.
5. **Escape hatch, not executable manifest (opinion):**
   - If a team needs computed paths/matrices, use an explicit `[scripts]` entry
     (or external CI tool) to generate/patch `lt.toml`, or pass CLI flags. This
     mirrors Cargo's `build.rs` separation without making every tool that reads
     `lt.toml` execute code.
   - If LT-based config computation becomes a real need, add a separate opt-in
     command/overlay (for example a local `lt config` helper after the static
     manifest loads), with documented trust, no dependency/publish execution,
     and no effect on `lt check`/LSP unless the user opts in. Defer this; the
     current profile design does not need it.
   - Do not allow dependency manifests to execute config/providers
     automatically; keep root-only executable entries and explicit approval
     (`docs/design/native-packages.md:59-71,597-612`).
6. **Workspace behavior:** keep current explicit merge rules (root `[build]`
   effective, member `[dependencies]` merged, conflicts errors;
   `docs/package-manager.md:91-105`; `docs/spec.md:1391`). If workspace
   inheritance of build settings is later desired, use explicit opt-in
   (`workspace = true` style) rather than silent member inheritance, matching
   Cargo's workspace table and avoiding precedence surprises. Keep `lt.lock`
   and user config (`~/.config/lt/config.toml`, `credentials.toml`) in TOML for
   consistency (`crates/lt-pkg/src/registry.rs:68-121`).
7. **Docs/policy checks:** all repo docs remain English per
   `docs/agents/domain.md:40-42`; any profile feature should update
   `docs/spec.md` §13 manifest, `docs/package-manager.md`, `docs/cli.md`,
   `CHANGELOG.md`, and tests at the existing manifest/CLI seams (similar to
   `engineering/per-package-target-research.md:196-214`). Respect ADR-0002 and
   the `docs/spec.md:97-101` non-goals; do not add per-target conditional code.

## Primary sources

Official docs and specifications (accessed 2026-12-31):

- TOML: <https://toml.io/en/>; TOML README §Objectives,
  §Comparison with Other Formats <https://github.com/toml-lang/toml#objectives>
- Rust/Cargo: [Manifest Format](https://doc.rust-lang.org/cargo/reference/manifest.html),
  [Profiles](https://doc.rust-lang.org/cargo/reference/profiles.html),
  [Workspaces](https://doc.rust-lang.org/cargo/reference/workspaces.html),
  [Build Scripts](https://doc.rust-lang.org/cargo/reference/build-scripts.html),
  [Configuration](https://doc.rust-lang.org/cargo/reference/config.html)
- JS/TS: [npm package.json](https://docs.npmjs.com/cli/v11/configuring-npm/package-json),
  [TSConfig Reference](https://www.typescriptlang.org/tsconfig/),
  [Using tsconfig.json](https://www.typescriptlang.org/docs/handbook/tsconfig-json.html),
  [Vite Configuring Vite](https://vite.dev/config/),
  [Vite Env Variables and Modes](https://vite.dev/guide/env-and-mode.html),
  [Next.js next.config.js](https://nextjs.org/docs/app/api-reference/config/next-config-js),
  [Deno Config files](https://docs.deno.com/runtime/fundamentals/configuration/),
  [Bun bunfig.toml](https://bun.sh/docs/runtime/bunfig),
  [ESLint Configuration Files](https://eslint.org/docs/latest/use/configure/configuration-files),
  [ESLint blog Part 1](https://eslint.org/blog/2022/08/new-config-system-part-1/),
  [ESLint blog Part 2](https://eslint.org/blog/2022/08/new-config-system-part-2/),
  [Prettier Configuration File](https://prettier.io/docs/configuration)
- Python: [pyproject.toml specification](https://packaging.python.org/en/latest/specifications/pyproject-toml/),
  [PEP 518](https://peps.python.org/pep-0518/),
  [tox configuration](https://tox.wiki/en/latest/reference/config.html),
  [Nox configuration](https://nox.thea.codes/en/stable/config.html)
- Go: [Go Modules Reference](https://go.dev/ref/mod) — go.mod files,
  go.work files, workspaces, go mod edit
- Other: [Zig Build System](https://ziglang.org/learn/build-system/),
  [Zig 0.14.0 Release Notes](https://ziglang.org/download/0.14.0/release-notes.html),
  [.NET project SDKs](https://learn.microsoft.com/en-us/dotnet/core/project-sdk/overview),
  [MSBuild schema reference](https://learn.microsoft.com/en-us/visualstudio/msbuild/msbuild-project-file-schema-reference),
  [Customize the build by folder](https://learn.microsoft.com/en-us/visualstudio/msbuild/customize-by-directory),
  [Gradle Kotlin DSL Primer](https://docs.gradle.org/current/userguide/kotlin_dsl.html)
- Format specs: [RFC 8259 JSON](https://www.rfc-editor.org/rfc/rfc8259),
  [YAML 1.2.2](https://yaml.org/spec/1.2.2/)
- Survey context (not used as config-format evidence):
  [Stack Overflow Developer Survey 2024: Technology](https://survey.stackoverflow.co/2024/technology)

Repository paths (line references in this note):

- `crates/lt-pkg/src/lib.rs` — `ManifestFile`, `Manifest::load/parse/save`,
  `Manager::new`, `add/remove`, `publish`, `hash_files`,
  `structural_workspace_members`, `discover_workspace_root`,
  `build_publish_archive`
- `crates/lt-pkg/src/registry.rs` — user config/credentials paths and TOML
  parsing
- `crates/lt-pkg/Cargo.toml` — `lt-pkg` dependencies (no interpreter)
- `crates/lt-cli/src/main.rs` — `cmd_check`, `project_root`, `prepare_ex`,
  `cmd_build`, `resolve_run_manifest`, manifest migration save
- `crates/lt-cli/src/lsp.rs` — project root/analysis load path
- `crates/lt-interp/src/lib.rs`, `crates/lt-interp/src/ir_interp.rs` — pure IR
  interpreter scope
- `docs/spec.md` §13 Manifest/Dependency resolution/Lockfile; §1 non-goals
- `docs/package-manager.md`, `docs/cli.md`,
  `docs/design/dependency-v2.md`, `docs/design/native-packages.md`,
  `docs/adr/0002-five-target-parity-invariant.md`,
  `docs/agents/domain.md`
- `engineering/per-package-target-research.md`, `engineering/status.md`
