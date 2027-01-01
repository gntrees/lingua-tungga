# Project scripts and pure-code invocation — locked design & implementation plan

> Status: **implemented** (see §11 for implementation notes/deviations).
> This note records the decisions agreed in the design grilling. It covers
> `[scripts]` project scripts (`lt run`), symbol invocation (`lt call`), the
> host backend for native packages (`lt call --target`), and the extraction of
> the shared interpreter crate (`lt-interp`).

## 1. Scope

- `[scripts]` in `lt.toml` plus `lt run <script>` — project workflow commands,
  npm-style but argv-only and explicit (no hooks, no dependency scripts).
- `lt call <selector>` — invoke a Lingua Tungga function or evaluate a
  package-level binding through the pure Rust interpreter over the compiler IR.
- `lt call --target <t>` — host backend for all five targets (`ts`, `py`, `go`,
  `c`, `rs`): emit the selected target, run configured `[native]` providers,
  emit a runner harness, invoke the host toolchain. Supports native packages
  and full target fidelity (including Decimal, JSON, Bytes, arrays).
- Extract the shared interpreter into a new crate `lt-interp`, used by both
  `lt-verify` and `lt-cli`.

No language changes: LT stays a pure library language with no IO and no `main`.
No provider-protocol changes. No new dependency for `lt-pkg`; scripts and
selectors stay in tooling.

### Deferred / non-goals

- `lt eval` (expression string) and `lt repl`.
- Positional arguments to `lt call` (named JSON only in v1).
- Generic functions, function-typed parameters, and `handle` values in
  `lt call` (clear errors in v1).
- Contract (`requires`/`ensures`) enforcement in `lt call`; `--check-contracts`
  is deferred. Default does not check contracts.
- Script `env` table, shell-string script syntax, `pre*`/`post*` hooks, and
  automatic script hooks in other commands.
- Workspace script selection flags (`-w`/`--workspace`) and root/member script
  merging.
- `--out` for `lt call --target` (artifacts are ephemeral temp dirs only).
- Moving the AST/spec evaluator (contract/spec expressions, solver inputs) out
  of `lt-verify`; only the IR interpreter and shared value core move.
- Native execution inside the interpreter (no FFI/WASM/RPC bridge).

## 2. Locked CLI surface

### 2.1 `lt run` — project scripts

```text
lt run                                list scripts (stdout, exit 0)
lt run --list                         same as bare `lt run`
lt run <script> [-- <arg>...]         run one script from [scripts]
```

- `lt run` resolves `[scripts]` from the **nearest** `lt.toml` walking up from
  the current directory (root manifest at root, member manifest inside a
  workspace member). No merge and no fallback to the workspace root's scripts.
- Working directory of the child process is the directory containing that
  manifest (not the caller's cwd).
- Arguments after `--` are appended verbatim to the script's argv array.
  Document the `sh -c` nuance: appended arguments become `$0`, `$1`, …; write
  `["sh", "-c", "...", "sh"]` when `$1` should be the first extra argument.
- Standard input/output/error are inherited. The parent environment is
  inherited, plus one variable: `LT_ROOT` = the manifest directory.
- No banner on stdout. Listing prints script names and optional descriptions to
  stdout, exit `0`.
- Exit codes:
  - child exit code is propagated unchanged (including signals as the host
    reports them);
  - spawn failure (executable not found, permission denied) → exit `1` with a
    clear stderr message;
  - unknown script name → exit `2` and print available scripts to stderr;
  - `lt run` is a pure dispatcher: it does not run check/type-check/resolve
    dependencies, does not read or write `lt.lock`, and works even when the
    project does not type-check.

Example:

```sh
lt run
lt run ci -- --watch
```

### 2.2 `lt call` — invoke a symbol

```text
lt call <selector> [--args <json|@file|->] [--arg name=<json>]...
        [--json] [--fuel N] [--entry <file>]... [--offline]
        [--target ts|py|go|c|rs] [--keep]

lt call --list [package]
```

- Default backend (no `--target`): in-process `lt-interp` IR interpreter over
  the project loaded via the existing `prepare()` pipeline (`Mode::Locked`).
- `--target <t>` (alias `-t <t>`): host backend (see §6.2). Supported values:
  `ts`, `py`, `go`, `c`, `rs`.
- `--list [package]`: list packages and callable items (functions with
  signatures, package bindings with types). Exit `0`.
- Flags:
  - `--args <json|@file|->`: one JSON object whose keys are parameter names
    (`@file` reads a file; `-` reads stdin).
  - `--arg name=<json>`: repeatable named argument. Combining `--args` and
    `--arg` is a usage error (exit `2`).
  - Names must be parameter names; every parameter is required; zero-parameter
    functions need no args.
  - `--json`: machine-readable output (§5). Default is `pretty(val)`.
  - `--fuel N`: interpreter step budget, positive integer, default `1_000_000`.
    Ignored by `--target` (host runtime has its own execution model).
  - `--entry <file>`: repeatable override for source discovery.
  - `--offline`: forwarded to locked dependency/provider resolution like
    `lt build --offline`.
  - `--target` on `lt call` always means the host backend, even for pure items
    (full target fidelity).
  - `--keep`: host-backend only (usage error, exit `2`, without `--target`).
    Keeps the temporary build directory after the run and prints its path to
    stderr (`lt: kept build at <path>`). Without `--keep`, the temp directory
    is always removed (§6.2).
- Exit codes:
  - `0` success, including when the returned value is `Result.Err` / `None` /
    `Err(..)` (it is a value, not a process failure);
  - `1` runtime/evaluation failure (fuel exhausted, unsupported construct,
    native item under the interpreter, compile/target diagnostics under
    `--target`, missing toolchain, runner runtime failure);
  - `2` usage error, unknown/ambiguous selector, JSON argument mismatch with
    parameter types, invalid `--args` JSON.
- stdout contains only the result; all diagnostics, warnings, compiler and
  toolchain output go to stderr.

### 2.3 Source discovery for `lt call`

- Default: scan all `*.lt` files under the root manifest directory, skipping
  `out/`, the configured `[build] out` directory, `vendor/`, `target/`,
  `.git/`, `_deps/`, and `node_modules/`. Nested directories that contain their
  own `lt.toml` are skipped unless listed in the root manifest's
  `[workspace] members`. Every discovered root package is loaded as an entry.
- `--entry <file>` (repeatable) overrides the scan and loads only those entry
  files (plus their imports), matching `build`/`test` semantics.
- Normal HIR/parse diagnostics are reported and exit `1`; duplicate package
  names follow existing loader rules.

## 3. `[scripts]` manifest schema

```toml
[scripts]
check = ["lt", "check", "src"]
fmt = ["lt", "fmt", "src"]
ci = { argv = ["sh", "-c", "lt fmt --check src && lt check src"], description = "fmt + check" }
```

Rules:

- Array form is shorthand for `{ argv = [...] }`.
- Table form fields:
  - `argv`: required, non-empty array of non-empty strings; stored as argv
    tokens (never a shell string).
  - `cwd`: optional relative path, resolved against the directory of the
    manifest owning the script; defaults to that directory.
  - `description`: optional string shown by `lt run` listing.
- Any unknown field, non-array/non-table value, invalid name, or invalid `argv`
  is a manifest parse error naming the script/field (same style as
  `[native]` validation).
- Script names: `[a-z][a-z0-9:_-]*` — lowercase letters, digits, `_`, `:`,
  `-`; no dots (keeps script namespace visually distinct from `pkg.item`
  selectors). Unique within a manifest (TOML duplicate keys are already an
  error).
- No shell interpretation: pipes/`&&`/redirection must go through an explicit
  shell (`["sh", "-c", "..."]` or `["cmd", "/C", "..."]`). No `env` table in
  v1; extra environment comes from the parent process or an explicit shell
  invocation.
- Validation lives in `lt-pkg` alongside existing manifest parsing. Unknown
  top-level keys are already ignored by `ManifestFile`, so older `lt` binaries
  tolerate `[scripts]`; `lt add`/`remove`/`update` and `lt publish` preserve
  `[scripts]` untouched.
- Trust boundary:
  - Scripts are executable only from local project manifests: root project and
    workspace members. `[scripts]` inside dependency manifests (git/registry)
    is never executed and is ignored by resolution.
  - No lifecycle hooks; other commands never invoke scripts implicitly.
  - `[scripts]` and `[native]` providers remain independent; scripts never
    execute providers automatically, and providers never run scripts.
- Workspace behavior: manifest-nearest only, as in §2.1; no `-w` flag in v1.
- `lt init` output is unchanged (no scripts scaffolded in v1).

## 4. `lt call` selectors and resolution

Selector grammar:

| Form | Meaning |
|---|---|
| `pkg.fn` | ordinary function in root project package `pkg` |
| `pkg.Definition` | package-level binding (`UPPER_SNAKE_CASE`) in package `pkg` |
| `pkg.Type.fn` | receiver function whose first parameter type is `Type` |
| `dep::pkg.item` | item in package `pkg` from dependency key `dep` |
| `dep::pkg.Type.fn` | receiver function in a dependency |

Resolution rules:

- Root packages are matched by package name; a dependency-qualified selector
  resolves against the dependency key from `lt.toml` (package names alone can
  collide across dependencies).
- Unqualified `pkg.fn` works for a receiver function when exactly one function
  with that name exists. When multiple overloads exist (differing only by
  receiver type), `pkg.Type.fn` is required; otherwise error with the list of
  candidate signatures.
- Functions and bindings share lookup by name; a collision (not normally
  possible due to casing conventions) is reported as an error with both
  declarations.
- Private items are callable (like tests); there is no `--export-only` flag in
  v1. Public/private visibility does not affect resolution.
- Generic functions, parameters of function type, and `handle` types are
  rejected with a clear error in v1 (host backend also rejects them unless
  representable through the JSON contract; handles are rejected).
- Native items: see §6.1 and §6.2.

## 5. Value and JSON contract

All argument decoding and result encoding is **type-directed** from the
declared `Ty` (IR/HIR). Both backends share the same JSON contract.

| LT type | JSON encoding | Decoding accepts |
|---|---|---|
| `Unit` | `null` | only `null` |
| `Bool` | `true` / `false` | JSON booleans only |
| `Int`, fixed-width ints | decimal **string** (e.g. `"42"`) | exact JSON number or decimal string; must fit the type's exact range |
| `Float` | JSON number; non-finite as `"NaN"`, `"Infinity"`, `"-Infinity"` | JSON number or those strings |
| `Decimal<S,W>` | exact decimal string (e.g. `"12.50"`) | decimal string or exact JSON number; no silent rounding |
| `Str`, `Utf8`, `Ascii`, `Utf16`, `Utf32` | JSON string | JSON string |
| `Bytes` | array of integer bytes (0–255) | array of exact integers 0–255 |
| `List<T>`, `T[N]`, `Set<T>` | JSON array of encoded elements | JSON array, element-wise type-directed |
| `Map<K,V>` | array of `[key, value]` pairs in typed order | array of 2-element arrays |
| `Dict<V>` | JSON object (string keys) | JSON object |
| `Pair<A,B>` | `[a, b]` | 2-element array |
| `struct` | JSON object of source field names → encoded fields | object; every field required, unknown/missing field = error |
| `enum` | no payload: `"Variant"`; one payload: `{"Variant": v}`; several: `{"Variant": [p1, p2]}` | same shapes; wrong variant/arity = error |
| `Option<T>` | `null` = `None`; `Some(x)` = encoding of `x`. If `T` itself encodes `null` (`Option<...>` or `Unit`), `Some` is wrapped as `{"some": enc(x)}`; `None` stays `null` | same; untagged non-null for ordinary `T`, tagged form where required |
| `Result<T,E>` | `{"ok": v}` or `{"err": e}` | exactly one of those wrappers |
| function values, `handle` | not representable | rejected with clear error |

- Decoding is strict: missing/extra struct fields, out-of-range ints,
  malformed decimals, wrong JSON kinds are argument errors (exit `2`), reported
  with the JSON path of the offending value.
- `--json` output uses the same table in reverse, with integers/fixed-width and
  Decimal as strings (matching the existing `value_to_json` convention in
  `lt-verify` for precision safety).
- Default output is `pretty(val)` from the existing interpreter pretty-printer
  (e.g. `[1, 2]`, `User(name: "Ana", age: 30, role: User.Role.Guest)`,
  `Some(3)`), printed with a trailing newline.
- `--target` backend: `lt call` validates/canonicalizes args on the Rust side
  using this contract before invoking the toolchain (type errors exit `2`;
  no compiler run for bad args). The runner decodes the canonical JSON using
  the same rules and prints canonical result JSON; the CLI validates that
  result against the return type, then prints it raw (`--json`) or decodes to
  `Val` and pretty-prints (default).

## 6. Execution model

### 6.1 Interpreter backend (default)

- Executes through the shared `lt-interp` IR interpreter (`ir_interp`), the
  same engine used by `lt verify` Tier 1/Tier 2 (A8: no second interpreter).
- `Runtime` runs with `collecting = false`, `spec_mode = false`; no contract
  evaluation by default. Bindings evaluate with the existing cache and cycle
  detection; pure/immutable semantics make lazy evaluation equivalent to eager
  module load.
- Fuel: `--fuel N` (default `1_000_000` steps); recursion-depth cap remains the
  interpreter's existing limit (`128`). Exhaustion is a runtime error (exit
  `1`) with a clear message.
- Native packages:
  - Type-only native packages (no implementation-bearing procedures/bindings;
    N7) work fully: their structs/enums are constructed/matched like ordinary
    types. `handle` values cannot be produced or serialized and are rejected as
    parameter/return types.
  - Implementation-bearing native items have no LT body. Calling one returns a
    structured error carrying module, item, and kind (`procedure` or
    `binding`), the interpreter call stack (`pkg.a -> pkg.b -> fs.read`), and
    hints to use `lt call --target <t>` or configure a provider for that
    target.
  - A selector that resolves directly to a native procedure/binding is rejected
    in preflight before any execution. A package that merely imports a native
    package runs until an actual native call is reached (branches that do not
    call native succeed).
  - The interpreter backend never reads or executes `[native]` providers.

### 6.2 Host backend (`lt call --target <t>`)

Purpose: execute anything the interpreter cannot — native packages and full
target fidelity (Decimal, JSON, Bytes, arrays) — by using the real emitters.

Pipeline:

1. Parse CLI and validate selector/args (selector resolution and JSON arg
   validation happen in Rust before any provider/toolchain runs).
2. `prepare()`-like load: project root, dependency graph in `Mode::Locked`,
   `check_entries_with_dependencies`, `lower_program_with_ownership`; provider
   resolution uses the existing rules (root `[scripts]` irrelevant; `[native]`
   only from root manifest, direct dependencies only, missing provider = error
   naming package and target; `--offline` respected).
3. Emit the selected target into a fresh temporary directory, reusing the
   existing native-provider orchestration (`emit_with_native` path, tests off,
   usage off).

   **Temp directory location and lifetime.**

   - Root comes from `std::env::temp_dir()` — `$TMPDIR` on Linux/macOS
     (normally `/tmp`), `%TEMP%`/`%TMP%` on Windows.
   - Directory name: `lt-call-<target>-<pid>-<nanos>` (e.g.
     `/tmp/lt-call-ts-48213-1767225600123456789`); create exclusively
     (retry with a new suffix on collision) so parallel invocations never
     share state.
   - Layout mirrors `lt build`'s `out/<target>` tree under
     `<temp>/<target>/` (e.g. `<temp>/ts/…`, `<temp>/py/…`), plus the runner
     file (`runner.ts`, `runner.py`, `runner.go`, C runner source/binary,
     Rust runner source + `Cargo.toml`) and native-provider staging under the
     same temp root. Provider `--out` points inside the temp root and produced
     files are committed into `<temp>/<target>/`, never into the repo.
   - For `rs`, `cargo run` executes in the temp directory so its build
     artifacts land in `<temp>/target/` (not in the project and not in the
     user's `CARGO_TARGET_DIR`). For `c`, the compiled runner binary/objects
     also live in `<temp>`. For `ts`/`py`/`go`, the temp dir holds the emitted
     package files plus the runner.
   - Created only after selector resolution and argument validation pass: an
     exit-`2` arg error creates no temp dir and runs no provider/toolchain.
   - Removed after the run on both success and failure via an RAII guard;
     best-effort cleanup on SIGINT/SIGTERM. A `kill -9` may leave a directory
     behind for the OS temp cleaner. With `--keep`, the directory is retained
     and its path printed to stderr; otherwise it is always deleted.
   - `[build] out` in `lt.toml` is not consulted; nothing is written under the
     project's `out/` or repo tree.
4. Generate a **runner harness** for the resolved item in the target language
   via a new `emit_runner` entry point on each `lt-emit-*` crate, alongside the
   emitted package files. The runner:
   - has the selector and concrete parameter/return types baked in at
     generation time (no runtime selector/type parsing);
   - reads one canonical JSON args object from stdin, decodes it to target
     values, calls the target function (or reads the target binding getter),
     encodes the result as canonical JSON on stdout;
   - never prints anything else to stdout.
5. Invoke the host toolchain similarly to `lt test --run`:
   - `ts`: `node --experimental-strip-types` (Node 22.12+; existing harness
     convention);
   - `py`: `python3` with the emitted output root on `sys.path`;
   - `go`: `go run` over the emitted module/runner;
   - `c`: `cc -std=c11 -I. ... -lm -o runner && ./runner`;
   - `rs`: emit runner as a `Cargo` example/bin and `cargo run --quiet` (in the
     temp dir).
   Compiler/toolchain output goes to stderr. A missing toolchain or failed
   compile is exit `1` with a clear message. `--offline` is passed through to
   dependency resolution; toolchains themselves are local commands.
6. Map runner result: stdout canonical JSON → validate/decode against return
   type → print raw (`--json`) or pretty (`Val`); runner nonzero exit / runtime
   failure → exit `1` with stderr context.

Runner placement: `emit_runner` lives in each `lt-emit-*` crate (near
`emit_usage`/package emission), because each emitter owns target type names,
runtime helpers, and JSON codecs for its language. `lt-cli` stays the thin
orchestrator.

All five targets (`ts`, `py`, `go`, `c`, `rs`) are in scope and share the same
JSON contract and tests. Target-specific runner tests use the same fixture
shape as `crates/lt-cli/tests/native_packages.rs` (a small provider plugin per
target) so pure and native calls are both verified.

### 6.3 Error reporting

- CLI diagnostics are English, matching existing `lt` output, prefixed
  `lt: `; usage/parse errors include the offending flag/selector/value.
- Native interpreter error example:

  ```text
  lt: cannot execute `fs.read`: package `fs` is native and has no LT body
    called from: app.build_greeting -> fs.read
  help: type-only native packages work in `lt call`
  help: run the host backend instead: lt call --target ts app.build_greeting --args '...'
  ```

- Ambiguous selector errors list candidate signatures, e.g.
  `pkg.len` → candidates `len(p: Point) -> I64` (use `pkg.Point.len`) and
  `len(s: Shape) -> I64` (use `pkg.Shape.len`).

## 7. `lt-interp` extraction

Goal: one interpreter, shared by verifier and CLI, with `lt-verify` no longer
owning the execution core.

- New workspace crate `crates/lt-interp` (library name `lt_interp`), std-only,
  depending on `lt-hir` and `lt-ir` (and no emitters).
- Moves (minimal shared core):
  - `Val` and value helpers (`pretty`, `canonical`, `val_cmp`, map/dict/set
    helpers, `value_to_json` and the new type-directed JSON codec, value
    equality);
  - `int.rs` (`IntValue`, `IntType`, checked arithmetic, `NumError` helpers);
  - `CallCtx`, `Flow`, `Env` bindings needed by the IR interpreter, binding
    cache;
  - `ir_interp.rs` (IR execution over `IrProgram`: functions, closures,
    `match`, `?`, structs/enums, collections, generated `check_<type>`),
    plus public API: invoke function by module+name, evaluate binding by
    module+name, body/item resolvers, structured `EvalError`
    (`Native { module, item, kind }`, `Unsupported`, `Fuel`, `Recursion`,
    `Runtime`), all with call-stack context;
  - type-directed JSON encode/decode over `Ty` and conversion helpers required
    by the interpreter boundary.
- Stays in `lt-verify`: the AST/spec evaluator (`runtime.rs`'s
  `eval_expr`/`eval_stmts`/contract evaluation over the verifier AST), solver,
  harnesses, CLI. `lt-verify` depends on `lt-interp`; its `Runtime`/AST
  evaluator imports `Val`/`IntValue`/helpers from `lt_interp`, and keeps
  `lt_verify` re-exports for internal/test compatibility where practical.
- `lt-cli` depends on `lt-interp` (and keeps `lt-verify` for `lt verify`).
- No behavior changes in `lt verify`: this is a pure refactor with all existing
  workspace tests green; no second interpreter is introduced.

## 8. PR / milestone plan

Repo workflow: every change goes through a PR; local gate per
`engineering/agent-skills.md` (`./scripts/check.sh` for code changes; docs-only
fast path for the plan/CLI docs where applicable). Integration tests use
`std::process::Command` with `CARGO_BIN_EXE_lt` and temp dirs, matching
`crates/lt-cli/tests/*.rs` (no new dev-dependencies).

| PR | Scope | Main paths | Exit criteria |
|---|---|---|---|
| 1 | `[scripts]` manifest + `lt run` | `crates/lt-pkg/src/lib.rs`, `crates/lt-cli/src/main.rs`, `crates/lt-cli/tests/run_scripts.rs`, `docs/cli.md`, `docs/package-manager.md` | §9 scripts tests pass; `lt run` list/execute/args/exit codes/cwd/trust rules verified |
| 2 | Extract `lt-interp` (pure refactor) | new `crates/lt-interp`, `crates/lt-verify`, `Cargo.toml`, `crates/lt-cli/Cargo.toml` | no behavior change; existing workspace tests and `lt verify` tests green |
| 3 | `lt call` interpreter backend | `crates/lt-interp` public API + JSON codec, `lt-cli` `call` command, tests, `docs/cli.md` | §9 interpreter tests pass for selectors, args, output, fuel, native errors |
| 4 | Host runner foundation + `ts` | `lt-emit-ts::emit_runner`, `lt-cli` host orchestration (temp dirs, provider reuse, stdin/stdout protocol), tests | pure + native TS call works; JSON parity verified; temp cleanup; `out/` untouched |
| 5 | `py` runner | `lt-emit-py::emit_runner`, tests | python3 host call works incl. native fixture |
| 6 | `go` runner | `lt-emit-go::emit_runner`, tests | go host call works incl. native fixture |
| 7 | `c` runner | `lt-emit-c::emit_runner`, tests | C compile/run works incl. native fixture |
| 8 | `rs` runner | `lt-emit-rs::emit_runner`, tests | cargo run works incl. native fixture |

PRs 4–8 all belong to the same milestone; the `--target` milestone is complete
only when all five targets pass the common runner test suite.

## 9. Test plan

### Scripts (`lt run`)

- Manifest parsing/validation: shorthand array, table with `cwd`/`description`,
  invalid name (uppercase, dot, empty), empty argv/non-string argv, unknown
  table field, `cwd` resolution relative to manifest.
- `lt run` / `--list`: prints names/descriptions to stdout, exit 0; no script
  banner/extra output.
- Execution: argv tokens passed exactly (spaces preserved, no shell
  interpretation); `--` appends args; stdin/stdout/stderr inherited; `LT_ROOT`
  set to manifest dir; child cwd = manifest dir including when invoked from a
  subdirectory; child nonzero exit code propagated; spawn failure exit 1;
  unknown script exit 2 listing available names.
- Workspace: member script resolves from member manifest only (root script not
  visible from member, member script not visible from root); no merge/fallback.
- Trust: `[scripts]` in dependency manifest is ignored (path dependency with a
  script defined cannot be invoked); no script runs implicitly during
  `lt check`/`lt build`/`lt test`/`lt add`/`lt update`.
- Dispatcher purity: `lt run` succeeds in a project whose `.lt` sources fail to
  type-check, and does not create/modify `lt.lock` or `out/`.

### `lt-interp` extraction

- Workspace `cargo test` green, including `lt-verify` Tier 1–4 suites and
  `crates/lt-verify/tests/ir_interpreter_a8.rs`; no test edits that weaken
  behavior.
- `lt verify` output/behavior unchanged on existing fixtures.

### `lt call` interpreter backend

- Selectors: root function, root binding, dependency function
  (`dep::pkg.fn`), dependency binding, receiver function via `pkg.Type.fn`,
  overload ambiguity error listing candidates, unknown package/item error,
  private item callable.
- Args: `--args` object, `@file`, stdin `-`, repeatable `--arg`, combined
  `--args`+`--arg` rejected, missing/extra parameter errors, invalid JSON.
- Type codec tests per type in §5: Unit, Bool, ints (range, number/string
  input, string output), fixed-width, Float (incl. non-finite), Decimal
  (string precision), Str/Utf8/Ascii/Utf16/Utf32, Bytes, List/array/Set,
  Map (ordering), Dict, Pair, struct (required fields, extra/missing field),
  enum (0/1/multi payload), Option (None/Some/nested tagged), Result ok/err,
  function/handle rejection.
- Output: default pretty vs `--json`; stdout only result; Result.Err exits 0.
- Runtime: fuel exhaustion exit 1; recursion limit; runtime error message
  includes call stack.
- Native: direct selector on native procedure/binding rejected in preflight
  with hint; ordinary function that calls native fails at call time with
  structured error + call stack + hint; branch that avoids the native call
  succeeds; type-only native package struct/enum round-trips; interpreter mode
  never executes provider (assert no provider side-effect file created).
- Discovery: auto-scan root project skipping `out/`, `vendor/`, `target/`,
  `.git/`, `_deps/`, configured build out; `--entry` override loads only given
  entries; broken sources report HIR diagnostics exit 1.
- `--list`: lists packages/items/signatures/bindings, exit 0.

### `lt call --target` (per target)

- Pure function and binding calls through the host runner return the same
  values as the interpreter for every §5 type (Decimal, JSON `Value`, Bytes,
  arrays included) — JSON output equality and pretty output equality.
- Native package with provider fixture (mirroring
  `native_packages.rs` plugin fixtures): function call and binding getter work;
  captured arguments/return match; provider only executed for `--target`;
  missing provider error naming package and target; transitive-dependency
  native error preserved.
- Provider/compile/toolchain failures: compile error exit 1 with diagnostics on
  stderr; missing toolchain exit 1 with clear message; runner runtime failure
  exit 1.
- Process hygiene: artifacts go to `std::env::temp_dir()` under
  `lt-call-<target>-<pid>-<nanos>/<target>/`; the directory is removed after
  success and failure; `--keep` retains it and prints its path to stderr;
  `--keep` without `--target` exits 2; no files written under `out/` or the
  project root; stdout contains only result JSON/pretty output (toolchain
  output on stderr).
- Arg validation runs before temp-dir creation and toolchain invocation
  (invalid arg exits 2 without creating a temp dir, running a provider, or
  compiling).
- `--offline` honored for dependency resolution like `lt build --offline`.
- Parity suite shared across all five targets; milestone complete when all five
  pass.

## 10. Deferred items (explicit)

- `lt eval '<expr>'` and persistent `lt repl`.
- `lt call` positional args; generic type arguments; function-valued
  arguments; `--check-contracts`.
- `lt call --target` for handle values or other non-JSON-representable types.
- Script `env` table, string shell shorthand, `pre*`/`post*` hooks, `-w`/
  `--workspace` script selection, `lt init` script scaffold.
- Moving AST/spec evaluator into `lt-interp`; using `lt-interp` from
  `lt-wasm`/playground for browser evaluation.
- FFI/WASM/RPC runtime bridge for native packages inside the interpreter.

## 11. Implementation notes / deviations

- Shared interpreter extracted to `crates/lt-interp` (`lt-interp`); `lt-verify`
  keeps the AST/spec evaluator and solver and depends on `lt-interp`. `lt-cli`
  depends on both for `lt verify` and `lt call`.
- Source-level receiver function overloading remains rejected by `lt-hir` /
  `lt-ir`: all five emitters key function symbols by bare name, so accepting
  overloads produced duplicate/invalid target output. `lt call` keeps
  `pkg.Type.fn` receiver-type selectors and ambiguity diagnostics for when
  overload support lands, but tests use single receiver functions per name.
- Host runners live in each `lt-emit-*` crate as `emit_runner(program, module,
  RunnerTarget)` returning the fixed runner paths (`_lt_runner/runner.ts`,
  `runner.py`, `_lt_runner/main.go`, `_lt_runner/runner.c`,
  `examples/lt_runner.rs`); `emit_package_for_call` exposes private call
  targets (no-op for C/Rust, whose declarations are already reachable).
- `lt call --target` temp dirs live under `std::env::temp_dir()` as
  `lt-call-<target>-<pid>-<nanos>` with layout `<temp>/<target>/...`, created
  only after selector/arg/target validation, cleaned via RAII and an
  async-signal-safe SIGINT/SIGTERM pipe dispatcher; `--keep` retains and prints
  the path. Nothing is written under the project's `out/`.
- `Option<Unit>` is handled structurally in the runners/tagging rule, but
  cannot currently be spelled in LT source (`Unit` is not a type name).
- Added `RunnerTarget` in `lt-ir`; `lt call` target validation reuses
  `target_validation` for C/Rust before host execution.
- The default interpreter backend rejects host-only types (`Decimal`,
  `Bytes`, `JsonNumber`) with a clear error; the host backend supports them
  and prints canonical JSON for host-only return types in default mode. Both
  behaviours are documented in `docs/cli.md`.
- Source discovery uses the nearest `lt.toml` directory (matching `lt run`),
  not the root manifest directory described in §2.3. `--list` lists functions
  and bindings only and accepts `--target` as a no-op.
- `lt run` maps a signalled child to exit code `128 + signal`; on Windows the
  temp-directory signal cleanup is a no-op.
- `lt-verify` re-exports remain, but the shared `Json::RawNum` variant and
  `Val::Fn(HostFn)` payload are deliberate internal API changes.
- Known follow-ups: uniform five-target parity/SIGINT tests, terminating
  active children on signal cleanup, Windows host-toolchain names, and the
  TypeScript emitter prelude-domain expansion/dead overload helpers.
