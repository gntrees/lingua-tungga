# Native packages and compiler plugins

> **Status: implemented on main; first released in 0.18.0.** This document is
> the source of truth for `name :: native { ... }` declarations and the
> per-package plugin protocol. It builds on the v6 package/**Use declaration**/
> **Exposure** model in [`../spec.md`](../spec.md) §6/§13 (package identity and
> addressing remain [`../import-v4.md`](../import-v4.md), and the historical v5
> import ledger is [`../import-v5.md`](../import-v5.md)) and the `api` contract in
> [`api-surface.md`](api-surface.md), [`c-abi.md`](c-abi.md), and
> [`native-types.md`](native-types.md). Examples below use v6 syntax: contract
> modifiers after `::` and trailing `expose` blocks.

The change in one sentence: **a package written as `name :: native { ... }`
declares only interfaces, and a root-configured subprocess plugin supplies its
implementation for each target while the compiler keeps ownership of types,
public wrappers, mangling, and `api` boundaries.**

## 1. Scope

In scope:

- Syntax and semantics of `name :: native { ... }` packages.
- The implication that a native package has no LT bodies.
- Provider configuration in the root `lt.toml`, including dependency declarations
  approved into root as managed provider entries.
- Synchronization of dependency `[native]` declarations by `lt add`/`lt update`,
  cleanup by `lt remove`, and provider working-directory selection.
- Publishing and distribution of native plugin assets under `native/**`.
- The per-package plugin invocation protocol (`--contract`, `--out`,
  `result.json`), staging, validation, and failure behavior.
- Interaction with `check`, `fmt`, LSP, `api`, `build`, `test`, imports,
  type-only native packages, and native importing native packages.

Out of scope for this version (explicitly deferred):

- Whole-module override (plugin replacing the compiler's public module file).
- Plugin execution during `lt check`, `lt fmt`, LSP, or `lt api`.
- Automatic execution of dependency-declared providers without an explicit root
  entry.
- Provider declarations from transitive dependencies (only direct dependencies
  are supported).
- An `lt install` command (none exists; `lt add`/`lt update` synchronize
  declarations and `lt remove` cleans them).
- Cross-build plugin caches, plugin entries in `lt.lock`, or output hashes in the
  lockfile.
- OS/WASM sandboxing of plugins; batching several packages into one plugin
  invocation.
- Generic parameters on native procedures or bindings.
- Mixing bodyless declarations and LT-bodied declarations inside one package.
- Async runtime operations; `native package` is the general build-time mechanism
  async support can later layer on.

## 2. Decisions

| # | Decision | Rationale |
|---|---|---|
| N1 | A package is either `name :: package { ... }` or `name :: native { ... }`. Files may contain several blocks of either kind. `native { ... }` nested inside a `package` is rejected. | One package = one kind; keeps file/package scope rules unchanged and avoids item-level mixed emission. |
| N2 | A `native` package is **interface-only**: procedures (including receiver functions) have no body; `struct`/`enum`/`handle` are declared normally and emitted by the compiler; bindings are typed with no initializer and supplied by the plugin. No LT-bodied declaration may appear in a native package. Helpers live in ordinary packages. | Clear boundary between compiler-owned declarations and plugin-owned implementation. |
| N3 | Plugin model is **impl-fill per package**: the compiler emits target types, skeleton/header, public wrappers, mangling, and `api` boundary conversion/validation. The plugin writes internal implementation symbols only. Whole-module override is deferred. | Naming, visibility, and ABI stay compiler-owned; plugins cannot drift from the contract surface. |
| N4 | Plugins are **subprocess commands** invoked per `(package, target)`. Dynamic libraries and WASM sandboxes are deferred. | Language-agnostic, no unstable ABI, testable as a plain CLI. |
| N5 | Only the **root project `lt.toml`** is executable provider configuration, under `[native]`, keyed by package identity. Values are argv arrays or inline provider tables (`argv`, optional `cwd`, optional `managed`), never shell strings. A dependency manifest may declare `[native."<pkg>"]` only for its own native packages as passive metadata; the compiler NEVER reads or executes dependency `[native]` during `lt check`, `lt fmt`, LSP, `lt api`, `lt build`, or `lt test` resolution. | Root approval is required before dependency-declared build-time commands execute; explicit argv avoids shell quoting hazards. |
| N6 | `lt check`, `lt fmt`, LSP, and `lt api` never execute plugins. Build/test execute providers only from explicit root entries for native packages in the emitted program for the selected target. A missing provider is a compile error naming package + target. | Fast, safe checking and editor support; no surprise code execution. |
| N7 | If a native package has no impl-bearing items (types only), no provider is required and no plugin is invoked. | Nothing for a plugin to implement. |
| N8 | Provider commands are trusted build commands. Compiler enforces acceptance of output only inside a staging directory; it does not OS-sandbox the process. | Honest trust model; sandboxing is a later feature. |
| N9 | Each plugin writes into its own package-target staging directory, reports generated files and diagnostics in `result.json`; the compiler validates and commits the package output atomically. Fail-fast on the first failing package. | No partial package output; failed builds never publish half-written files. |
| N10 | Compiler fixes every impl symbol name and exposes it in the contract. Plugins MUST define those exact symbols and MUST NOT rename them or overwrite compiler-owned skeleton/wrapper files. | Wrappers can call a deterministic contract; plugins cannot break mangling/visibility. |
| N11 | Native bindings are emitted as immutable accessors calling a plugin-supplied zero-argument getter. The plugin guarantees the returned value is stable and side-effect-free. | Avoids cross-target static initialization/eager-order problems (Rust/C/Go) while keeping immutable LT binding semantics. |
| N12 | Type parameters are allowed on native `struct`/`enum` (compiler-emitted) and forbidden on bodyless native procedures/bindings. Receiver functions are allowed. Exposure and `api` use normal rules; the compiler wrapper owns `api` boundary conversion/validation. | Keeps v1 scope bounded while matching existing LT type and contract rules. |
| N13 | There is no persistent plugin-output cache and no lockfile provider/plugin-output entry in v1: the provider runs on every build/test for each required `(package, target)`. The lockfile still hashes dependency source files, including `native/**` plugin assets. | Correctness first; caching is a later optimization once measured. |
| N14 | A native package may import ordinary and native packages normally. Emission is topological; the contract lists target module paths and the compiler skeleton exposes the exact target names of imported public declarations; plugins may call public symbols of already-emitted packages. | Same import/cycle rules; no special case beyond requiring providers for impl-bearing native imports. |
| N15 | The contract is a versioned, fully resolved JSON model (no raw AST/source parsing required). `protocol_version` is mandatory and checked on both sides. | Plugins do not duplicate the LT front end; schema can evolve explicitly. |
| N16 | Cross-boundary host payloads are not part of this spec; plugins emit target code directly. | Plugin protocol handles compile-time implementation; runtime async is a future layer. |
| N17 | Root `lt add` and `lt update` synchronize valid direct-dependency `[native]` declarations into root `lt.toml` as managed provider entries (`[native."<key>/<package>"]` with `managed = true` and `cwd = "dependency"`); `lt update --all` syncs all effective direct dependencies; workspace members write providers into the workspace root `lt.toml`. Managed entries are added, updated, and removed as dependency declarations change; manual entries (`managed` absent/false) are never modified or removed and win conflicts. `lt remove <key>` deletes all `[native."<key>/*"]` entries. There is NO `lt install` command. Malformed dependency `[native]` declarations or keys not naming a native package in the dependency's `.lt` files make `lt add`/`lt update` fail with no partial manifest/lock changes; stale managed entries are removed on update. | Explicit root approval without silent execution; add/update stay the only manifest sync operations, matching the existing command surface. |
| N18 | Only direct dependencies are supported (`<dependency>/<package>` keys). Native impl-bearing packages coming from transitive dependencies fail with an actionable error telling the user to declare that dependency directly at root. | Keeps root approval and provider identity to one explicit hop; recursive trust is deferred. |
| N19 | A provider runs in the root project directory by default (`cwd = "root"`) or in the dependency package root when `cwd = "dependency"` is set (valid only for `<dependency>/<package>` keys). The environment is inherited unchanged; no new environment variables are introduced, and contract JSON v1 has no new fields. | Relative plugin paths resolve where the asset lives without inventing a new environment or contract surface. |
| N20 | Registry package archives include `lt.toml`, `.lt` files, and all regular non-hidden files under `native/**` recursively (archived with mode `0644`; plugin commands should use interpreters). Lock `files` hashes include `native/**` for git/registry nodes. `lt publish` validates local `[native]` keys name native packages and rejects existing relative provider file path args located outside `native/`. Existing git locks may need `lt update` if a dependency contains `native/`. | Plugin assets ship reproducibly with the package while permissions and arbitrary-file leakage stay bounded. |

## 3. Syntax

### 3.1 Package form

A file contains one or more package blocks, each either normal or native:

```lt
fs :: native {
  IoError :: enum { NotFound, Denied }

  MAX_PATH: U64

  read :: (path: Utf8) -> Result<Utf8, IoError>
  write :: (path: Utf8, text: Utf8) -> Result<Bool, IoError>

  expose { IoError, MAX_PATH, read, write }
}
```

- `name` follows the existing package-name rule (`lowercase_snake`).
- The package-kind keyword is `native` in place of `package`. Both forms share
  namespace, visibility/Exposure, **Use declaration**, re-exposure, naming, and cycle rules.
- `native { ... }` nested inside a normal `package` block, or any other nested
  package form, is a compile error.
- A file may contain both normal and native blocks; each block is an independent
  module with its own namespace, as today.

### 3.2 Native package items

Allowed items:

- **Use declarations and re-exposure** — normal v6 **Use declaration** syntax
  (`pkg { items } :: use "key"`) and rules, including unused-use errors and cycles.
  Re-exposed names are listed in the trailing `expose` block and do not require
  plugin implementation.
- **Types** — `struct`, `enum`, and `handle` declarations, with the same syntax,
  field/variant rules, RHS `api`/`api abi` modifiers, and generic rules as ordinary
  packages. The compiler emits these types for the target.
- **Procedures** — RHS `api` / `api(convert)` / `api(trap)` modifiers as allowed on
  procedures normally; receiver functions allowed; a body is forbidden. The declaration
  ends after the return type:

  ```lt
  read :: (path: Utf8) -> Result<Utf8, IoError>
  ```

  Type parameters on a native procedure are a compile error in v1.
- **Bindings** — typed, uppercase, immutable, with no initializer:

  ```lt
  MAX_PATH: U64
  ```

  `api` is not valid on bindings (existing rule). `:=` and initializers are
  compile errors in a native package. A binding's type may be any ordinary LT
  type; no type parameters are introduced by the binding itself.

Forbidden in a native package:

- Any procedure or binding with a body/initializer (`{ ... }` or `:: expr`).
- `test` declarations (tests belong to ordinary packages).
- Generic parameters on procedures or bindings.
- Nested package blocks of any kind.

Declarations with bodies, tests, or initializers are rejected during type
checking (and by the parser/formatter in practice).

### 3.3 Visibility and contract

Exposure and `api` keep their meanings:

- The trailing `expose` block controls whether other LT packages and the target
  public surface see the declaration (public or qualified by audience; imported
  bindings may be re-exposed).
- `api` marks the target-facing contract surface; only `struct`, `enum`,
  `handle`, and procedures may carry it, under the existing `api` rules (`api abi`
  is rejected in native packages for v1).
- For native procedures marked `api`, the compiler-emitted wrapper performs the
  boundary conversion/validation/trap behavior exactly as for an ordinary
  package. The plugin implementation receives and returns the internal LT
  representation for the target, not the host-facing `api` shape.

### 3.4 Use declarations

Native packages use normal package-addressed **Use declarations**, including
external dependencies via a trailing key string such as `pkg { items } :: use "key"`.
Use resolution, visibility/Exposure, and cycle checking are identical to ordinary
packages. A native package may use another native package.

## 4. Provider configuration

### 4.1 Location and shape

Only the root project's `lt.toml` is read as executable provider configuration.
The table key is the package identity:

- root project package: `[native."<package>"]`
- direct external dependency: `[native."<dependency_key>/<package>"]`

Each key maps target names to provider commands. A target value is either a
plain argv array or an inline provider table:

```toml
[native."fs"]
ts = ["node", "native/fs-plugin.mjs"]       # argv shorthand: cwd="root", managed=false
py = { argv = ["python3", "native/fs_plugin.py"], cwd = "root", managed = false }

[native."acme/fs"]
ts = { argv = ["node", "native/fs-plugin.mjs"], cwd = "dependency", managed = true }
rs = { argv = ["cargo", "run", "--quiet", "--manifest-path", "native/fs-plugin/Cargo.toml", "--"], cwd = "dependency", managed = false }
```

Rules:

- Target keys are exactly `ts`, `py`, `go`, `c`, `rs`.
- A provider value is either an argv array of non-empty strings (shorthand for
  `{ argv = [...], cwd = "root", managed = false }`) or an inline table with
  required `argv` (non-empty array of non-empty strings), optional `cwd` equal
  to `"root"` or `"dependency"` (default `"root"`), and optional `managed`
  boolean (default `false`).
- A bare string, empty argv, non-string/empty argv element, unknown target key,
  unknown provider-table field, invalid `cwd`, or non-boolean `managed` is a
  manifest error.
- `cwd = "dependency"` is valid only for `[native."<dependency_key>/<package>"]`
  keys; setting it on a `[native."<package>"]` root key is a manifest error.
- `managed = true` marks a root entry as owned by `lt add`/`lt update`
  synchronization (§4.2). Entries without `managed = true` are manual: they are
  never modified or removed by add/update, and a manual entry wins on conflict.
- A `[native]` root key MUST name an existing native package in the root
  project's `.lt` files; a dependency key MUST name a declared direct dependency
  and, when that dependency's package is loaded, must name a native package in
  that dependency. Missing package, non-native package, missing or transitive
  dependency, or malformed identity is an error. Keys for other project native
  packages do not block building or checking a single entry.
- Declaring only some targets is valid. A target with no configured provider is
  not a manifest error; using that target for a program that needs the package's
  implementation is a build/test error.
- Dependency manifests may declare `[native."<package>"]` for their OWN native
  packages as passive metadata only. The compiler NEVER reads or executes
  dependency `[native]` tables during `lt check`, `lt fmt`, LSP, `lt api`, build,
  or test provider resolution; root `lt.toml` remains the only executable
  provider authority. Dependency declarations are read only when explicitly
  synchronized by `lt add`/`lt update` (§4.2).
- The same argv may be configured for several native packages. The compiler
  still invokes it once per `(package, target)`.
- The environment is inherited unchanged; no new environment variables are
  introduced. Working directory is the root project directory by default and
  the dependency package root for `cwd = "dependency"` entries (§6.1).

### 4.2 Dependency declarations and synchronization

Dependency manifests may contain `[native."<package>"]` entries for native
packages defined in their own `.lt` files. They use §4.1's target keys and argv
shape, but may not set `cwd = "dependency"` or `managed = true`. They are passive
metadata only: they never supply provider authority until explicit root approval
copies them into root `lt.toml`. Dependency-prefixed entries in a dependency
manifest are that project's own root provider configuration (for its
dependencies), not declarations for its consumers, and are ignored when syncing.
`lt add` and `lt update` perform that synchronization; no `lt install` command
exists.

Rules:

- `lt add <key>` synchronizes only the newly added dependency `<key>`.
- `lt update <key>` synchronizes providers only for `<key>` (the resolver still
  resolves its transitive closure as today, but those dependencies are not
  synchronized).
- `lt update --all` synchronizes every effective direct dependency and removes
  stale managed entries whose dependency key is no longer declared.
- `lt remove <key>` deletes all `[native."<key>/*"]` entries for that dependency
  key, whether managed or manual.
- In a workspace, synchronization writes providers into the workspace root
  `lt.toml`; member manifests never receive synchronized `[native]` entries.
- Each synchronized dependency declaration becomes a root
  `[native."<key>/<package>"]` entry with `managed = true` and
  `cwd = "dependency"`, preserving the declared target names and argv. Only
  direct dependencies are supported; root keys use `<dependency>/<package>`.
- `managed = true` entries are owned by synchronization: they are added,
  updated, and removed as dependency declarations change. Stale managed entries
  are removed on update. Manual entries (without `managed = true`) are never
  modified or removed by `lt add`/`lt update`, and a manual entry wins on
  conflict for the same target.
- Malformed dependency `[native]` metadata (bad shape, target, argv, or fields)
  or local keys not naming a native package in that dependency's `.lt` files
  make `lt add`/`lt update` fail with no partial manifest or lock changes.
- Transitive dependencies are not synchronized. A native impl-bearing package
  required from a transitive dependency cannot be addressed by a root
  `<dependency>/<package>` key; build/test fails with an actionable error
  telling the user to declare that dependency directly at root.

### 4.3 When a provider is required

For a selected target, let *required native packages* be the native packages in
the program emitted for that target that contain at least one impl-bearing item
(bodyless procedure or binding). Every such package MUST have a provider for
that target in root `lt.toml` (root package key or direct dependency key).

Provider resolution/validation happens before target build artifacts or tests
are generated/run. A missing provider fails the command and names the package
and target. A required impl-bearing package coming only from a transitive
dependency fails with the direct-dependency actionable error (§4.2).
`lt check`/`lt fmt`/LSP/`lt api` never require or execute providers.

### 4.4 Publishing and distribution

- A registry package archive contains `lt.toml`, all `.lt` files, and all
  regular non-hidden files under `native/**` recursively. Directory entries and
  files use deterministic modes (`0755` directories, `0644` files); plugin
  commands should invoke an interpreter (`node`, `python3`, `cargo run`, ...)
  instead of relying on executable bits. Hidden files/directories, symlinks,
  and skipped directories (`.git/`, `target/`, `out/`, `node_modules/`, the
  configured build output, and top-level `vendor/`) are excluded everywhere,
  including inside `native/**`.
- Lock `files` hashes include regular non-hidden files under `native/**` for
  git/registry nodes (in addition to `lt.toml` and `.lt` files), so changing
  plugin assets invalidates lock verification. Existing git locks created before
  this rule may need `lt update` when a dependency contains `native/`.
- `lt publish` validates that local `[native]` keys name native packages in the
  published `.lt` files and rejects existing relative provider file path
  arguments whose target is located outside `native/`. Provider files outside
  `native/` must be moved under `native/` (or the entry updated) before publish.

## 5. Compilation model

### 5.1 Front end (`check`, `fmt`, LSP)

The parser/AST/HIR/checker treat native packages as modules with a native kind:

- No body/initializer is required for declaration validity.
- Types, signatures, use declarations, visibility/Exposure, `api` constraints, naming, and cycles
  are checked normally, so callers type-check against the interface without any
  plugin execution.
- The checker records the impl-bearing items (procedures, bindings) and their
  source spans for the contract and diagnostics.
- The formatter knows the native package form and bodyless procedure/typed
  binding syntax.

### 5.2 Build/test pipeline

For each selected target and each required native package, in topological order:

1. Validate provider presence for the target (fail early if missing).
2. Emit the compiler-owned **type skeleton** for the package into a private
   staging directory for that package-target. The skeleton contains the target
   declarations of all compiler-emitted types and signature information needed
   by the plugin and wrappers. Exact file names are backend-defined and listed
   in the contract.
3. Invoke the provider command with the contract and staging paths (§6).
4. Validate `result.json`, output paths, and diagnostics (§7).
5. Emit the compiler-owned **public wrapper** into staging. The wrapper exposes
   exposed/`api`/private surfaces according to existing naming/mangling rules
   and calls the plugin-provided impl symbols. Bindings are emitted as immutable
   accessors calling the plugin getter (`N11`).
6. Commit the package's staging directory to the target output atomically
   (rename/replace). `result.json` itself is not copied to the final output.
7. Continue to the next package.

Failure behavior (`N9`):

- Non-zero exit, missing/invalid contract, missing/invalid `result.json`,
  validation error, or error diagnostics: the command fails, the failing
  package's staging is discarded, existing output for that package is untouched,
  and no later package is processed.
- Packages already committed earlier in the same build are not rolled back;
  whole-build transactionality is deferred. (Avoid relying on partial output
  after a failed build.)
- `lt test -t <target>` with or without `--run` follows the same preflight:
  missing provider/plugin build failure aborts before executing any test.

### 5.3 Compiler-owned symbols and wrappers

- The compiler assigns each impl-bearing item an internal `impl_name` and puts it
  in the contract. The naming scheme is fixed by the compiler (illustratively
  `__lt_native_<package>_<name>` for procedures and
  `__lt_native_get_<module_slug>_<NAME>` for bindings), adjusted as needed to be unique in
  the program/output, and is authoritative in the contract.
- The plugin MUST define the exact impl symbols with the contract's target
  signatures. It MUST NOT define, replace, or rename compiler-owned public
  symbols, skeleton types, or wrapper files.
- Receiver functions keep the receiver as their first parameter in the logical
  impl signature; the contract states whether the function is a receiver and
  lists the receiver as the first parameter.
- Binding impl getters take no parameters and return the binding's target type.
  The plugin MUST return a stable value with no observable side effects; the
  accessor may be called on every read. Reads therefore behave as an immutable
  value binding.
- The wrapper owns all escaping, exposed/`api` naming and mangling, boundary
  conversion, invariant checks, and traps. The plugin lives entirely in the
  internal target representation.
- The target skeleton contains all target type declarations referenced by the
  package signatures, including imported types as resolved by the target
  module imports. The plugin MUST import/include the skeleton rather than
  redeclaring the types.

### 5.4 Type-only native packages

A native package whose items are only types/imports/re-exports has no
impl-bearing items: no provider is required for any target, no plugin is
invoked, and the compiler emits the normal type declarations for it.

### 5.5 Native packages importing other packages

- Normal import/cycle rules apply; native packages may import ordinary
  packages and other native packages.
- Topological order ensures an imported package (and its types, skeleton, and
  public wrapper) is processed before the importer. The contract lists each
  resolved import's target module path so the plugin can reference the imported
  package's public symbols.
- For an imported **ordinary** package, the compiler's skeleton imports the
  emitted target declaration surface and exposes imported types plus the exact
  target names of exposed imported declarations (including compiler-mangled
  names for exposed non-`api` declarations). Plugins MUST reference those compiler-provided
  names from the skeleton/contract; they MUST NOT re-derive mangling or call
  private declarations.
- Every imported native package with impl-bearing items still requires its own
  provider for that target; duplication or merging of providers is not implicit.
- An impl-bearing native package imported through a transitive dependency has no
  `<dependency>/<package>` root key; build/test fails with the actionable error
  to declare that dependency directly at root (§4.2).
- A plugin may call public symbols of an imported package that have been emitted
  in that target's output. It MUST NOT depend on another package's internal
  impl symbols.

## 6. Plugin invocation protocol

### 6.1 Command line

The compiler executes the configured argv (no shell) with two additional
arguments, in order:

```text
<argv...> --contract <absolute-contract-json-path> --out <absolute-staging-dir>
```

- Working directory: the root project directory for `[native."<package>"]`
  entries and dependency entries with `cwd = "root"` (the default); the
  dependency package root for `cwd = "dependency"` entries (valid only for
  `[native."<dependency_key>/<package>"]` keys).
- Environment: inherited unchanged; no new environment variables are added.
- Contract JSON: unchanged v1 fields (§6.2); `cwd` and `managed` are
  manifest-only fields and do not appear in the contract.
- stdin: closed/empty (not part of the protocol).
- stdout/stderr: captured by the compiler; on failure, the compiler reports the
  tail of stderr and stdout for diagnosis. They are not machine-read.
- Exit code 0 is required for success. Any non-zero exit fails the build even if
  `result.json` exists.
- The plugin MUST only write inside `--out`.

### 6.2 Contract JSON

The contract is written by the compiler (e.g. under a temporary build directory)
and is fully resolved; plugins do not parse `.lt` source. Required top-level
fields:

```json
{
  "protocol_version": 1,
  "target": "ts",
  "package": {
    "name": "fs",
    "dependency": "root",
    "dependency_key": null,
    "is_root": true,
    "output_module": "fs"
  },
  "staging_dir": "/abs/.../native/fs/ts",
  "skeleton_files": [
    { "role": "types", "path": "/abs/.../fs.types.ts" }
  ],
  "imports": [
    {
      "binding": "other",
      "package": "other",
      "dependency": "acme",
      "target_module": "../_deps/acme/other"
    }
  ],
  "types": [
    {
      "kind": "enum",
      "name": "IoError",
      "target_name": "IoError",
      "generics": [],
      "is_export": true,
      "is_api": true
    }
  ],
  "functions": [
    {
      "name": "read",
      "impl_name": "__lt_native_fs_read",
      "is_export": true,
      "is_api": true,
      "is_receiver": false,
      "params": [
        { "name": "path", "lt_type": "Utf8", "target_type": "string" }
      ],
      "ret": { "lt_type": "Result<Utf8, IoError>", "target_type": "lt.Res<string, IoError>" },
      "span": { "file": "src/fs.lt", "line": 8, "column": 3 }
    }
  ],
  "bindings": [
    {
      "name": "MAX_PATH",
      "impl_name": "__lt_native_get_fs_MAX_PATH",
      "is_export": true,
      "lt_type": "U64",
      "target_type": "bigint",
      "span": { "file": "src/fs.lt", "line": 4, "column": 3 }
    }
  ]
}
```

Field semantics:

- `protocol_version`: integer, currently `1`. Plugins MUST reject unsupported
  versions; the compiler rejects missing/other result versions.
- `target`: one of `ts`, `py`, `go`, `c`, `rs`.
- `package`: package identity plus `dependency`/`dependency_key` (`"root"` and
  `null` for the root project), `is_root`, and the output module name/path.
- `staging_dir`: absolute staging directory passed via `--out`.
- `skeleton_files`: compiler-generated, read-only files for the target; `role`
  distinguishes types/header/signature files. Plugins MUST NOT modify them.
- `imports`: resolved imports with the local binding name and target module path
  or include path needed to reference imported public declarations.
- `types`: compiler-emitted type declarations (struct/enum/handle) with LT name,
  target name, generics, and exposed/`api` flags. Field/variant details are in
  the skeleton file.
- `functions`: every bodyless native procedure with `impl_name`, modifiers,
  receiver flag, parameters (receiver first when `is_receiver`), return type,
  both LT and target type spellings, and source span.
- `bindings`: every native binding with `impl_name`, modifiers, LT/target type,
  and source span.
- Target type spellings are authoritative for the impl symbol signatures; the
  LT type strings are descriptive for diagnostics/plugin logic.
- Unknown/extra fields must be ignored by consumers for forward compatibility;
  missing required fields are contract errors.

The compiler may include additional metadata fields later without bumping
`protocol_version` when they are additive and optional.

### 6.3 Staging layout and entry file (implementation convention)

- `--out` is a fresh staging directory representing the package's target output
  directory (`package.output_dir`). Files listed in `result.json` are relative
  to that staging directory and are committed beneath
  `<target-out>/<package.output_dir>/`.
- `skeleton_files[].path` points at compiler-owned read-only copies in a
  temporary skeleton tree (mirroring the target output layout) that the plugin
  may read to see types, signatures, and imports. `skeleton_files[].relative`
  is the path relative to the target output root.
- The **first entry in `files`** is the implementation entry file for targets
  whose wrapper must import/include plugin code (`ts`, `py`, `rs`). The CLI
  records it as the compiled `native_impl_entry` used by the emitter; for
  `ts`/`py` it must be a direct child of the staging directory, for `rs` it may
  be any path beneath the staging (`src/`) directory, and `go` plugin files
  must be direct children of the package directory. `c` files are compiled
  together with the generated C sources and need no entry import.
- Impl-bearing packages must list at least one file; `result.json` itself is
  never copied to the final output.
- For `ts`/`py` the skeleton file is the same generated wrapper module; plugins
  that import wrapper types at runtime under Python should use postponed
  annotations (`from __future__ import annotations`) or `TYPE_CHECKING`.
  A types-only skeleton file is a follow-up. Removed/renamed plugin outputs are
  not yet reconciled against a previous build; output cleanup is a follow-up.

### 6.4 Plugin output and `result.json`

The plugin writes generated implementation/helper files inside `--out` and a
manifest `result.json` at the staging root:

```json
{
  "protocol_version": 1,
  "files": ["impl.ts"],
  "diagnostics": [
    {
      "severity": "error",
      "code": "E001",
      "message": "unable to implement read",
      "item": "read"
    }
  ]
}
```

Rules:

- Required: `protocol_version`, `files`. `files` is an array of relative paths
  (POSIX `/` separators) of regular files inside the staging directory.
- Optional: `diagnostics` (default empty). Each diagnostic may have `severity`
  (`"error"` default or `"warning"`), required `code` and `message`, and optional
  `item` (declaration name) and extra fields ignored by the compiler.
- Validation rejects: unknown `protocol_version`; absolute paths or `..`;
  duplicate paths; symlinks or real paths escaping staging; missing files;
  non-regular files; `result.json` itself or any compiler-owned skeleton/wrapper
  path listed or overwritten; malformed JSON.
- `files` may be empty when the package needs no implementation code (for
  example, a type-only edge case or empty native package), though normally a
  package with impl-bearing items will list at least one file.
- `severity: "error"` diagnostics fail the build after all diagnostics are
  reported; `"warning"` diagnostics are printed but do not fail.
- Exit code non-zero is fatal regardless of `result.json` contents.
- `result.json` is consumed by the compiler and is not copied to the final
  package output.

## 7. Diagnostics and failures

- Manifest/provider errors (bad `[native]` shape, target key, argv, `cwd`,
  `managed`, unknown package identity, non-native target, transitive
  dependency) are reported before any plugin runs.
- Dependency `[native]` metadata errors (malformed declaration or key not
  naming a native package in the dependency's `.lt` files) make `lt add`/`lt
  update` fail before partial manifest or lock changes.
- Missing provider for a required package-target is reported before build/test
  artifacts or test execution, naming the package and target; an impl-bearing
  package available only through a transitive dependency reports the actionable
  error to declare that dependency directly at root.
- Plugin diagnostics are mapped to compiler diagnostics naming the package and,
  when `item` is known, the declaration and source span from the contract (or
  package-level if no span exists).
- Plugin process failures report exit status and captured stderr/stdout tail.
- Contract/result validation errors report the offending path/field and fail the
  package build.

## 8. Trust model

- Providers run as trusted root-configured build commands with the user's
  privileges and the selected working directory (`cwd = "root"` or
  `cwd = "dependency"`), with the environment inherited unchanged; the process
  is not OS-sandboxed in v1 and can read/access anything the user can, including
  the network, if it chooses.
- The compiler only enforces the acceptance boundary: generated files are
  accepted solely from the staging directory through the validated `result.json`
  list. A plugin writing elsewhere violates the protocol but cannot be prevented
  by the compiler without sandboxing.
- Dependency `[native]` declarations are passive metadata and are NEVER executed
  automatically. Automatic execution of dependency-declared providers without an
  explicit root entry stays forbidden. Only `lt add`/`lt update` copy valid
  dependencies' declarations into root `lt.toml` as managed provider entries,
  which the user can inspect, edit, or remove; manual root entries always win.
- Providers from transitive dependencies are unsupported: an impl-bearing native
  package from a transitive dependency fails and requires declaring that
  dependency directly at root.
- There is no persistent plugin cache or lockfile plugin-output/provider entry
  in v1. Every build/test invocation runs the provider for each required
  package-target. The lockfile still hashes dependency source files, including
  `native/**` plugin assets for git/registry nodes.
- Publishing validates local `[native]` keys and provider file path arguments,
  ships regular non-hidden `native/**` assets with mode `0644` (no executable
  bits), and relies on archive checksums plus lock `files` hashes for integrity.
- WASM/sandboxed plugins, plugin output caching, and lock/attestation integration
  are future work.

## 9. Implementation touchpoints

- **`lt-syntax`**: parse `name :: native { ... }`, bodyless native procedures,
  typed bindings without initializer, reject nesting/body/initializer/generic
  procedure rules; formatter and grammar docs.
- **`lt-hir`**: native module kind; checker rules for interface-only content,
  imports/visibility/`api` restrictions, impl-bearing item inventory and spans;
  caller type-checking unchanged; `lt check`/LSP path never resolves providers.
- **`lt-ir`**: lower bodyless procedures/bindings as declarations; carry native
  package metadata through to emitters; accessor lowering for bindings.
- **`lt-pkg` / `lt-cli`**: read and validate root `[native]` table (argv arrays
  and inline `{ argv, cwd, managed }` tables, `cwd="dependency"` restricted to
  dependency keys); package identity lookup; provider presence/gating including
  transitive-dependency actionable error; command invocation with root or
  dependency cwd, staging, `result.json` validation, atomic commit, fail-fast
  sequencing; diagnostics mapping; build/test preflight; passive dependency
  `[native]` parsing and `lt add`/`lt update` managed-entry synchronization
  (workspace root writes, stale removal, manual-wins conflicts, atomic failure)
  and `lt remove` cleanup; `lt publish` archive inclusion/validation for
  `native/**`; lock hashing for `native/**`.
- **Emitters**: emit target type skeletons/headers before plugin call; contract
  target type spellings and impl symbol names; emit public wrappers after plugin
  validation, including `api` boundary conversion and immutable binding
  accessors; include plugin files in package output; keep compiler-owned
  skeleton/wrapper names unavailable to plugins.
- **Tests**: syntax/checker tests for allowed/forbidden native forms; provider
  manifest validation (argv/inline table/cwd/managed); missing-provider gating
  matrix; `check`/`fmt`/LSP do not execute provider (assert via plugin
  side-effect canary); staging/path/result validation; diagnostics mapping;
  type-only native package skip; native importing native topological order;
  atomic commit/failure behavior; add/update sync (managed vs manual, stale
  cleanup, workspace root, malformed dependency atomic failure), `lt remove`
  cleanup, `cwd="dependency"` execution, transitive-dependency error, publish
  `native/**` archive/validation and lock hash coverage; fixture plugins for
  each target or at minimum TS plus C/Rust.

## 10. Open follow-ups

- Whole-module override plugin mode.
- Provider caching keyed by contract/argv hash and lockfile integration.
- WASM-sandboxed plugins.
- Providers from transitive dependencies with explicit root approval (direct
  dependencies already sync through `lt add`/`lt update`).
- Generic native procedures/bindings and monomorphization contract.
- Batch invocation across packages for performance.
- Types-only skeleton files for plugins and cleanup of stale plugin outputs
  after a rename.
- Async runtime support layered on top of native packages and the runtime
  `schedule/spawn/defer/cancel` contract (separate design).
