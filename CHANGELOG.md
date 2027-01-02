# Changelog

## Unreleased

### Added

- **Wave 3 list helpers and build target conflict validation.** The `list` Std
  package adds `slice`, `take`, `drop`, `flat_map`, `unique`, `min`, and `max`
  with receiver sugar and Use-declaration gating across all five targets, the
  shared interpreter, and the verification support catalog: `slice`, `take`,
  and `drop` take `U64` indices clamped to the list length (`slice` is empty
  when `start > end`); `flat_map` preserves source and produced-list order;
  `unique` requires `Eq` and keeps first occurrences in order; `min`/`max`
  require `Ord`, return `None` for empty lists, and return the first occurrence
  on ties. `lt build` now rejects a loaded non-`std` package whose explicit
  `[build.packages]` target differs from the active target (naming the package
  identity, configured target, and active target) for grouped and single-entry
  builds, while allowing unconfigured shared packages and skipping the check
  when an explicit `-t/--target` override is present; `lt check`, `lt test`,
  `lt api`, and `lt verify` continue to ignore `[build.packages]`.
- **Wave 2 syntax, stdlib, interpreter, and verification parity.** Transparent
  erased **Type alias** declarations (`Name [<Generics>] :: Type`, including
  generic aliases, normal Exposure/Re-exposure, cycle and `api`-modifier
  rejection, and source-tooling name preservation; alias names require
  `PascalCase` with at least one lowercase letter, rejecting uppercase-only
  names such as `URL`/`ID`; see ADR-0011); literal `match`
  patterns for `Bool`, fixed-width integers (including negative literals),
  `Decimal`, `Utf8`, and `Bytes` with contextual typing, duplicate/redundant
  arm errors, and compile-time exhaustiveness (only a complete `true`/`false`
  pair closes a Bool match); and comparison auto-propagation of
  `Result<T, NumError>` through `==`, `!=`, `<`, `<=`, `>`, `>=` (returning
  `Result<Bool, NumError>` left-to-right while plain comparisons stay `Bool`).
- **Stdlib completion.** New `hex` and `base64` packages with strict
  `encode(Bytes) -> Utf8` / `decode(Utf8) -> Option<Bytes>` and receiver sugar
  (`Bytes.encode()`/`Utf8.decode()`) that resolves only when exactly one of the
  two packages is used (using both is an ambiguity diagnostic); `option.ok_or`,
  `option.filter`, `option.or_else`, `result.or_else`, and
  `result.unwrap_or_else`; contextual `utf8.parse` for every fixed-width
  integer plus `utf8.parse_bool`; and `expect.some`/`none`/`ok`/`err` shape
  predicates valid only inside tests.
- **Host-only values in the pure interpreter and config overlays.** The shared
  `lt-interp` value model and `lt call` evaluate `Decimal<S, W>`, `Bytes`, and
  `JsonNumber` end to end, including `decimal.*`, `bytes.*` (endian helpers and
  text conversions), `json.parse`/`stringify`/`pretty`/`number`,
  `utf8.parse_decimal`, and `hex`/`base64`. Canonical `--json` wire encoding is
  unchanged; default output uses structural `Display`. Pure-LT config overlay
  preflight accepts this host-only surface while still rejecting unavailable or
  non-`std` packages, `native` packages, and invalid overlay signatures before
  evaluation.
- **Verification helper and host-value parity.** Verification now uses one
  shared helper catalog (`lt-verify/src/support.rs`) for method arity, std
  module/alias/re-export resolution, and host-only classification. All portable
  Wave 1 helpers and the Wave 2 Option/Result combinators, `utf8.parse`,
  `utf8.parse_bool`, and `expect` shape predicates work in the shared verifier
  IR interpreter and all five target harness generators. Host-only `Decimal`,
  `Bytes`, `JsonNumber`, `utf8.parse_decimal`, and `hex`/`base64` work in the
  shared verifier IR interpreter while target harnesses keep explicit
  `unknown: unsupported-construct` status.
- **Wave 1 syntax and helpers.** Integer literals accept `0x`/`0b`/`0o` (`_` between
  digits, lowercase prefixes); `b"..."` is a core `Bytes` literal with ASCII/`\xHH`
  escapes; nested struct destructuring supports `Outer { inner: Inner { x as ox }, y }`;
  Use item lists accept a trailing comma. `utf8` gains `byte_len`, `utf16_len`, `find`,
  `lines`, and `repeat`; `dict.empty()`, `set.is_subset`/`is_superset`/
  `symmetric_difference`, `int.abs`, and `expect.contains` are available.
- **Portable helper semantics and config preflight.** `utf8.trim`/`parse_int` trim ASCII
  whitespace only, `parse_decimal` rejects surrounding whitespace, `lower`/`upper` are
  ASCII-only, and `trim_indent` uses canonical Unicode White_Space rules across targets and
  verification harnesses (ADR-0010). It now includes the full Wave 2 host-only
  interpreter surface (see above).

- **Grouped function-type suffixes in `api` positions.** `((A) -> B)[N]` is a fixed
  array of thin function pointers and `((A) -> B)?` is the optional form; both are
  rejected outside `api` positions, and the grammar, guide, and tree-sitter grammar
  document them.

### Changed

- **Bitwise operators bind above comparisons.** Operator precedence is now `||`, `&&`,
  `== !=`, `< <= > >=`, `|`, `^`, `&`, `<< >>`, `+ -`, `* / %`, unary, postfix (matching
  Rust/Go placement).
- **Inline comments are rejected by the compiler.** `lt check`, `lt build`, `lt test`,
  and `lt fmt` now agree that comments sharing a line with code (for example
  `x: I64 // note`) are compile errors; comments on their own line remain valid.
- **Newline continuation rules are explicit.** Postfix `.` and `?` expressions may continue
  on a new line, while binding, destructuring, and assignment values must begin on the same
  line as their `::`, `:=`, or `=` operator.

## 0.20.0 — 2027-01-01

### Breaking changes

- **v6 Exposure, Use declarations, and RHS contract modifiers.** This is a
  breaking syntax and visibility cut with no dual grammar and no v5→v6
  auto-migrator:
  - Declarations are name-first with contract modifiers after `::`:
    `Name [<Generics>] :: api [abi] <RHS>`, retaining procedure-only boundary
    modes `api(convert)` and `api(trap)`. Old prefix forms (`export ...`,
    `api Name :: ...`, `api abi Name :: ...`) are compile errors with
    diagnostics naming the v6 placement; `abi` still requires `api` before it
    and remains rejected on bindings, tests, use declarations, and `native`
    packages.
  - LT visibility is a trailing `expose` block at the end of each
    `package`/`native` block: `expose { Name, ... }` is **Public exposure** and
    `expose { Name, ... } to billing, wallet/audit` is **Qualified exposure** to
    listed **Audience** **Package**s (same-dependency names or
    `dependency/package`). Exposure lists are local identifiers or imported
    local bindings; wildcards, aliases, empty lists, duplicate items/audiences,
    self-audiences, tests, comments inside lists, and clauses before
    non-exposure items are compile errors. **Re-exposure** preserves the
    **Originating package** and nominal identity and may not widen the
    **Effective audience**; qualified exposure is enforced by the LT checker
    (emitted host symbols stay host-visible, and `api` remains the host
    contract). Canonical formatting emits public exposure first, then qualified
    clauses sorted by audience, with sorted items.
  - `use` replaces `import` in the existing source-first structure:
    `spec, spec :: use ["key"]` with aliases, comma multi-import, item lists, a
    trailing dependency key, same-dependency default, explicit `std` imports,
    unused-binding errors, and cycle rejection. Per-item `export` in use lists
    is removed; re-expose imported bindings through the trailing `expose` block.
    `expose`, `use`, `api`, and `abi` are active keywords; `to` is contextual
    only in exposure clauses; `as` stays contextual in alias positions; `from`
    remains an ordinary identifier; `import` and `export` are freed as ordinary
    identifiers. Old `:: import`, per-item `export`, `from "key"`, prefix
    `export`, and old v4/v5 spellings are compile errors with targeted migration
    diagnostics. `lt fmt` emits only canonical v6 syntax; `lt migrate` keeps the
    v3 path/URL migration and now renders v6 `use` declarations (and trailing
    `expose` clauses for migrated re-exports).
  - Specification (`docs/spec.md`, `docs/grammar.ebnf`), guides, README,
    playground/site metadata, editor/tree-sitter grammars, and the `.lt` corpus
    are updated to v6. `api` boundary/ABI semantics, numeric types, stdlib
    contents, and verification semantics are preserved.
- **C symbol component escaping.** C generated symbols now escape underscores
  in package and item components by doubling them (`foo_bar` → `foo__bar`,
  `pkg` + `foo_bar` → `pkg_foo__bar`), making joins injective against names
  like `pkg_foo` + `bar` and keyword-prefix colliding identifiers. Update C
  consumers that link generated `api` symbols whose package or item names
  contain underscores.
- **Rust function values use `Rc<dyn Fn>`.** Non-`api` `(..) -> ..` values are
  now emitted as `std::rc::Rc<dyn Fn(...) -> ...>` instead of
  `Box<dyn Fn(...) -> ...>` so function values are `Clone` and can be passed
  or reassigned multiple times; `api` function types remain thin function
  pointers.
- **`lt.lock` version 3.** Project profiles store a resolved dependency graph
  per effective profile stack, so `lt.lock` is now version 3 with no v2
  migration path. Older lock versions are rejected; run `lt update --all` to
  regenerate the lockfile. Existing projects without profiles must also
  regenerate `lt.lock` once.

### Added

- **Project profiles and pure-LT config overlays.** `lt.toml` may define
  layered **Project profiles** inline, in `lt.profiles/<name>.toml`, or as
  pure-LT `lt.profiles/<name>.lt`; profiles compose with `extends` and explicit
  `remove` paths and override `[build]`, `[dependencies]`, `[native]`,
  `[scripts]`, and `[api]`, while `[package]` and `[workspace]` stay global.
  Selection is repeatable `--profile`, then `LT_PROFILE`, then
  `[profile] default`. Optional `lt.config.lt` overlays are pure, `std`-only
  LT functions (`ConfigContext -> ConfigOverlay`) evaluated above static TOML
  layers, with host-dependent values supplied only through explicit inputs,
  scripts, or providers.
- **Project scripts and pure-code invocation.** `[scripts]` in `lt.toml` runs argv-only project commands through `lt run`, and `lt call` invokes Lingua Tungga functions or bindings through the shared IR interpreter (`lt-interp`), with optional `--target ts|py|go|c|rs` host runners.

### Fixed

- **Post-0.18.0 code-audit fixes across all workspace crates.** Hardened
  checker/IR/lowering recursion, visibility, naming, and diagnostics; profile
  and lock handling; CLI/LSP and verification harnesses; playground/wasm symlink
  and prelude handling; and emitter/runtime edge cases across all five targets.
  Every accepted `blocker`/`should` finding has a regression test at an approved
  seam (details in `engineering/audit/2026-12.md`).

## 0.19.0 — 2026-12-30

### Added

- **Self-contained C ABI v1 (`api abi`).** New opt-in refinement `[export] api abi Name :: ...` for ABI-safe `struct`, `enum`, `handle`, and procedures (`abi` is an active keyword; `api abi` is rejected in `native` packages for v1). It adds nominal ABI-safe types, explicit tag-plus-payload layout with no NULL/pointer niche optimization, strict `lt_status` validation with out-parameters and trailing `lt_ctx *ctx` for dynamic results, and global ABI version `1` (`LT_ABI_VERSION 1u`, `uint32_t lt_abi_version(void)`, shared soname major `1`). All five targets parse/type-check it and record `abi`/`abi_version` in the manifest; C also emits `lt_abi.h`, `liblt_abi.a`/`liblt_abi.so`, and `lt_abi_layout.json` alongside the native `lt_api.h` output. C ABI v1 is export-only; foreign C imports, collections across the ABI, and per-symbol symbol versioning remain deferred. See `docs/design/c-abi.md`, spec §6.7, and `docs/backends/c.md`.

## 0.18.0 — 2026-12-30

### Breaking changes — import v5 and explicit standard library

- **Import v5 syntax.** Imports are source-first with contextual `as`,
  comma-separated multi-imports, a shared trailing dependency key string, and
  per-item `export` inside braces:
  `json { export Value as JSONValue, parse as parse_json }, utf8 { len as text_len } :: import "std"`.
  `from` is removed and freed as an identifier; `export` before an import
  declaration is removed; wildcard imports (`*`) are rejected. Old v4 import
  spellings are compile errors with new-form diagnostics (clean break, no
  v4→v5 migrator; `lt migrate` v3 still works and renders v5 syntax).
- **Destructuring aliases use `as`.** `Point { x as horizontal, y } :: p`
  (source field first); `match` struct patterns keep `field: pattern` and `::`
  remains the definition/binding operator.
- **Explicit standard library packages.** `std` is the built-in dependency key
  (no `lt.toml`/lock/network). Stdlib functions and library types are imported
  per package (`list`, `map`, `dict`, `set`, `array`, `option`, `result`, `utf8`,
  `ascii`, `utf16`, `utf32`, `bytes`, `display`, `int`, `decimal`, `eq`, `ord`,
  `json`, `expect`), e.g. `list { List }, utf8 :: import "std"`. Core types and
  syntax stay implicit (`Bool`, fixed ints, `Decimal<S,W>`, text types, `Bytes`,
  `Option`, `Result`, `NumError`, `Pair`, literals, operators, `?`, patterns,
  conversion receivers, interpolation).
- **Type ownership and prelude dissolution.** `List`/`Map`/`Dict`/`Set` are
  owned by their packages (`list`, `map`, `dict`, `set`); `Entry` by `map`;
  `Ordering` by `ord`; `Rounding` by `decimal`; `Value` and `JsonNumber` by
  `json`. Fixed-size arrays use core `T[N]` syntax; `array` owns only their
  receiver functions (`len`/`get`). The hidden `value` prelude package is no longer user
  visible; user packages may be named `list`, `map`, `std`, `value`, etc. Only
  core syntax keywords/literals/core type names and dependency key `std` remain
  reserved.
- **Receiver sugar and protocols.** Receiver calls (`xs.map`, `s.len`,
  `m.get`, …) require importing the receiver type's home package (aliases
  still enable sugar); missing imports report the package to add. Core
  conversion receivers (`x.to_*`/`x.try_to_*`) stay available without import.
  `display.to_string(v)` and `x.to_string()` require `display` unless overridden
  by a user receiver; interpolation `${x}` remains import-free; `expect.*`
  requires `expect` and stays test-only.
- **Unused imports and formatting.** Unused checking is strict per package spec
  in a multi-import (item lists remain declaration-level, exported items are
  always used); receiver-method use counts for the owning package. The
  formatter emits one line per import declaration, sorts comma specs by source
  package, preserves item order, and writes `export name as alias`.

### Added

- **Verification TS harness runs on Node 22.12+.** `lt verify` invokes
  generated TypeScript harnesses with `node --experimental-strip-types --test`
  so pinned Node 22.12 CI runners (which do not enable type stripping by
  default) run them correctly instead of reporting `runner-error`.

- **Generic procedure contracts report `unknown: generic` (D11).**
  `lt-verify` detects generic procedures and contract contexts calling them
  (including helper bodies/decreases), emits `unknown` obligations with
  normalized reason `unknown: generic` for every requires/ensures clause on
  all levels, and skips Tier 1/SMT/native harness verification for them
  without guessing trait axioms; `--strict` escalates as unknown. Added D11
  regression tests plus wave-13 same-named enum differing variant/payload
  contract regression coverage.

- **Native Tier 1 generics, cross-module, recursive types and contract
  blocks.** Five-target harness generators now support monomorphized generic
  type instantiations, imported cross-module named types/refines, depth-bounded
  recursive/nested types, multi-statement if/match value blocks, lambdas with
  captured bindings, pure/spec helper inlining, and text/list callbacks;
  fixtures cover golden candidate sequences, shrinking and native staging
  across all five toolchains with remaining gaps documented in README.

- **Native Tier 1 contract expressions and C Ascii.** All five target
  harnesses now evaluate `match` (guards/bindings/nested/or patterns), `?`
  Option/Result propagation in contracts, `map.from`, struct constructors,
  field access and enum variants; C harnesses support `Ascii` with length-aware
  NUL-preserving strings and 0x00..=0x7F validation. Fixture
  `tier1_contract_exprs.lt` covers golden candidates, cross-target statuses,
  shrinking and native staging; remaining fallback gaps (generic/cross-module/
  recursive types, unsupported IR types, complex contract blocks/lambdas) are
  documented in README.

- **Native Map/Dict/Set Tier 1 harness coverage.** All five target harnesses
  now sample/shrink/compare/format/order Map, Dict, and Set (Map/Set by LT
  declaration-order Ord, Dict insertion order) and support collection contract
  expressions (.len/index/get/contains/keys/values/entries/insert/remove/set
  ops/dict literals/Option predicates); native staging replaces Rust fallback
  for these procedures with golden cross-target candidate sequences and
  fixture `tier1_collections.lt`.

- **Composite coverage in native Tier 1 harnesses.** All five target
  harnesses now sample, shrink, compare, format JSON, and call compiled LT
  functions for 128-bit ints, `Option`/`Result`, `List`, and concrete user
  structs/enums (plus built-in NumError/Rounding) with a golden cross-target
  candidate sequence and native staging in `lt verify --level contracts`.
  Map/Dict/Set, C Ascii, generic/recursive/cross-module types, unsupported IR
  types, and non-subset contract expressions remain documented fallbacks.

- **Single Rust IR interpreter for verification (A8).** `lt-verify` now
  lowers checked programs through `lt-ir` and executes compiled IR functions,
  model callbacks (`init`/`actions`/`step`/`check`), Tier 1 procedure calls,
  and Tier 4 runtime checks through one interpreter with D2 checked
  fixed-width semantics (truncating div, dividend-sign rem, MIN/-1, MIN%-1)
  and generated `check_<type>` constructors. Ghost contract/spec expressions
  remain on the AST spec evaluator because `lt-ir` erases ghost forms.

- **Native five-target Tier 1 verification harnesses.** `lt-verify` now emits
  native ts/py/go/c/rs harnesses containing the shared PRNG/sampler/shrinker
  logic and calling compiled LT package output directly; harnesses emit
  `LT_VERIFY_RESULT` JSON lines parsed into receipts, support golden
  cross-target candidate-sequence conformance, and map missing toolchain/crash
  to `unknown: runner-unavailable`/`runner-error`. Native coverage is scalar;
  composite-type procedures fall back to the Rust property engine.

- **Verification Tier 4 narrowing/construction obligations and reason
  contract.** `lt-verify` symbolically narrows `check_<type>` calls
  (match/if is_some/is_none/==None) with refined predicate assumptions and
  emits `#constructs[line]` obligations for let/assign/return/args/returns/
  fields/constructors; structured reason codes (unsupported-predicate,
  unsupported-generic, refined_param_rejected, unsupported-construct,
  runner-error, runner-unavailable) render consistently with scoped
  error/unknown statuses and strict/allow exit behavior.

- **Verification A7 constructs, ghost-only spec hash, and visible predicate
  errors.** `lt-verify` now lowers/executes `match`, `?`, package bindings,
  `for`/`break`/`continue`, indexing and destructuring, degrades unmodeled
  symbolic constructs to `unknown: unsupported-construct`, and hashes only
  ghost spec forms into `spec_sha256`. `lt-hir`/`lt-ir` reject public
  (`api`/export) refine/invariant predicates outside the emitter subset with
  `unsupported-predicate`, reject public generic refine/invariants with
  `unsupported-generic`, and keep the private defensive stub only.

- **Verification unified front-end.** `crates/lt-verify` now parses and
  type-checks real `.lt` files through `lt-syntax`/`lt-hir`; its old subset
  lexer/parser was deleted. The adapter lowers declarations, contracts,
  models, refines, fixed-width ints, Option/Result/List/Map, lambdas,
  control flow and imports into the existing verifier engine; constructs not
  yet lowered surface as `unknown: unsupported-construct` rather than parse
  failures. Existing tests migrated + new frontend tests added.

- **Verification completion: five-target Tier 1 harness emission and all-target
  runtime checks.** `lt verify --emit-tests` now accepts repeatable `-t
  ts|py|go|c|rs` / `-t all` and writes per-target harnesses under
  `<out>/<target>/` invoking the verifier and failing on failed obligations;
  Go/C/Rust emitters now emit runtime `check_<type>` constructors for
  refinements and invariant structs/enums (matching TS/Python, with safe stubs
  for unsupported predicates and documented generic/C limits); HIR resolves
  generated `check_<type>` calls (signatures, imports/re-exports, qualified
  calls, collision reservation). All emitters/verifier tests pass.

- **Verification fixed-width semantics and runtime check constructors.**
  `crates/lt-verify` now models fixed-width `U8…I128` checked arithmetic
  (`int.add/sub/mul/div/rem/neg` returning Result, truncating division,
  dividend-sign remainder, `MIN / -1` overflow, `MIN % -1 == Ok(0)`) and emits
  D2 overflow/divisor side-condition obligations (`#overflow[line]`). IR keeps
  refinement/invariant metadata and TypeScript/Python emitters generate
  `check_<type>` runtime constructors for refinements, invariant structs, and
  invariant enums (unsupported predicates emit a safe stub). Other emitters
  and HIR resolution of generated check names remain follow-ups.

- **Verification follow-ups: external z3 adapter and contract type-checking.**
  `lt verify --solver z3|PATH` now encodes Tier 3/4 obligations to SMT-LIB2
  (`QF_LIA`), invokes an external z3-compatible solver with a 10s timeout,
  parses sat/unsat/models, records the solver version in the receipt, and maps
  missing/errored solvers to exit 2 or `unknown` (never a false proof).
  `lt check` now type-checks `requires`/`ensures`/`assume`/`decreases` clauses,
  struct/enum `invariant`s, `refine` bases/predicates (erased to base types),
  `verify.model` callbacks, loop invariants, and ghost `spec` procedures, with
  span diagnostics; ghost declarations remain erased from codegen.

- **Verification syntax and Rust verification engine (Tiers 1–4 prototype).**
  `lt-syntax` now parses and formats ghost forms from
  `engineering/formal-verification-design.md`: inline `requires`/`ensures`/
  `assume`/`decreases`, struct/enum `invariant`, `spec` helper procedures,
  `refine Base where predicate`, `verify.model` blocks, and loop
  `invariant`/`decreases`; HIR/IR erase all ghost forms from codegen. New crate
  `lt-verify` ports the verification spike engine to std-only Rust (Tier 1
  seeded property tests + shrinking, Tier 2 BFS model checker with shortest
  traces, Tier 3 symbolic execution + linear solver, Tier 4 refinements), and
  `lt verify` exposes the same CLI/receipt/exit-code surface. This is still the
  verification subset: no external z3 adapter, no five-target test emission,
  no fixed-width overflow side conditions yet.

- **Native packages and compiler plugins.** `name :: native { ... }` declares an
  interface-only package whose `struct`/`enum`/`handle` declarations are still
  emitted by the compiler, while bodyless procedures and initializer-less typed
  bindings are implemented per target by a root-configured subprocess provider
  (`[native."pkg"]` / `[native."dep/pkg"]` in `lt.toml`). The compiler keeps
  ownership of public names, mangling, `api` boundary conversion, and wrapper
  emission, invokes providers with a versioned contract JSON (`--contract`,
  `--out`), validates `result.json` paths and diagnostics, and commits package
  output atomically. `lt check`/`lt fmt`/LSP never execute providers; missing
  providers fail build/test before artifacts or tests run. Impl symbol naming,
  staging/entry conventions, and the full plugin protocol are specified in
  `docs/design/native-packages.md`; covered by syntax, manifest, emitter, and
  end-to-end CLI fixture tests across all five targets.
- **Dependency-declared native providers and native plugin packaging.**
  Dependency manifests may declare `[native."<pkg>"]` for their own native
  packages as passive metadata; the compiler never executes dependency
  `[native]` tables. Root `lt add`/`lt update` sync direct dependency
  declarations into root `lt.toml` as `managed = true` provider entries (with
  `cwd = "dependency"`), manual entries are preserved and win conflicts, and
  `lt remove` deletes all `[native."<key>/*"]` entries. Only direct dependencies
  are supported; impl-bearing native packages from transitive dependencies fail
  with an actionable error. Registry archives include `lt.toml`, `.lt` files,
  and regular non-hidden `native/**` assets (mode 0644), `lt publish` validates
  local `[native]` keys and rejects provider file args outside `native/`, and
  git/registry lock `files` hashes include `native/**` (existing git locks may
  need `lt update`). No `lt install` command is added.

### Changed

- **Build-up loops mutate in place instead of copying.** A new conservative
  ownership pass in `lt-ir` rewrites `x = x.push(v)`, `x = m.insert(...)`,
  `x = m.remove(...)`, `x = d.insert(...)`, and `x = d.remove(...)` to in-place
  `*Mut` builtins when `x` is a mutable local that provably owns its collection
  and no alias was created, so `List`/`Map`/`Dict` build-up loops stay linear
  on all five targets. Every runtime gained the matching helper
  (`listPushMut`, `mapInsertMut`, `mapRemoveMut`, `dictInsertMut`,
  `dictRemoveMut`; Python `*_mut`, Go `*Mut`, C `lt_*_mut`, Rust moves the
  value), the C list helper reuses arena capacity, and Go `Dict` updates its
  entries and index incrementally. `lt build`/`lt test` accept
  `--no-ownership` to emit the copying form, and conformance runs both forms.
- **Maps sort lazily on read.** Python `dict` and TypeScript `Map` backing
  `Map<K, V>` are kept in insertion order on `insert`/`remove`/`map.from` and
  sorted only when `keys`, `values`, `entries`, equality, ordering, or display
  are observed; boundary copies (`_copy_desc`/`mapCopy`) still sort keys so
  host-visible `Map` order is unchanged, and `Dict` insertion order is
  unchanged.
- **Generated TS and Go code stops copying values on internal reads.** Variable,
  field, call-result, and builtin-result reads no longer wrap values in
  `listCopy`/`mapCopy`/`dictCopy` (TS) or `lt.Copy` (Go); value isolation
  remains at `api` boundaries and on package-binding reads.
  `docs/design/native-types.md` updated.
- **Benchmark covers every target.** `bench/bench.lt` is migrated to the current
  syntax, adds explicit `list_push_loop` and `map_insert_loop` workloads at
  1,000 and 2,000 iterations, and `scripts/bench.sh` now times `rs` and `c`
  alongside `ts`, `py`, and `go`; `docs/bench.md` records the baseline.
- **Unguarded simple matches emit compact dispatch.** Generated code for matches
  without guards whose arms only bind/wildcard or match top-level variant tags
  now uses one `if`/`else` chain (and a native `match` with inline arms for Rust)
  instead of a `matched` flag, per-arm assignments, and an unreachable fallback.
  Guarded and nested-pattern matches keep the existing fallback behavior.

### Fixed

- **C containers grow in place, so arena use is linear instead of quadratic.**
  `lt_map`/`lt_dict` grew their key and value arrays on every insert, and the C
  arena never frees before a reset, so a 16k-entry `Dict` build left ~1.4 GB of
  garbage behind. Both now keep a geometric `cap` and the `lt_*_mut` helpers
  reserved capacity and shift the tail with `memmove`; the persistent
  `lt_map_insert`/`lt_dict_insert` still copy. New `lt_arena_used()`,
  `lt_arena_peak()`, `lt_arena_set_limit()`, and `lt_arena_limit()` expose the
  arena, and `LT_ARENA_LIMIT_BYTES` (or a non-zero limit) turns an out-of-memory
  kill into a diagnostic that names `lt_arena_reset()`. Growth and the guard are
  covered by `c_container_growth_uses_linear_arena_and_the_limit_guard_trips`.
- **Rust `Map.get`/`Dict.get` no longer copy the whole collection.** `Map.get`
  now borrows the map (`.get(&k).cloned()`) instead of cloning it per lookup, and
  `Dict.get` reads through the new `LtDict::get_cloned` instead of consuming an
  entry via `take`, so `Dict` reads no longer remove keys. Read-only builtins
  (`len`, `get`, `keys`, `values`, `entries`, `contains*`, `join`, bytes and
  text reads) also borrow a plain local instead of cloning it, and
  `List.get`/`List.pop` borrow instead of cloning/`swap_remove`. `map_lookup`
  at n=32000 went from 17.4 s to 3.9 ms and is now linear.
- **Release script bumps install doc version.** `scripts/release.sh` phase one now
  updates the `LT_VERSION` example in `docs/install.md` along with README and
  release docs, and stages the file in the release PR.

## 0.17.3 — 2026-12-22

### Changed

- **Generated code uses readable local names.** Usage programs, packages, and
  tests across all five targets no longer expose compiler temporaries such as
  `__Match1`, `__Matched2`, `__Try1`, or `__exp_ok1`. Locals now read like
  hand-written code in each target's style (`matchValue`/`match_value`,
  `matched`, `okValue`/`ok_value`, `errValue`/`err_value`, `tryValue`,
  `capturedValue`/`captured_value`, ...), enum constructor parameters are named `value0`,
  `value1`, ..., and C/Rust inline helpers use readable snake_case names, while
  still avoiding collisions with source identifiers.

### Fixed

- **TypeScript type-only imports.** Generated TypeScript runtime files now import
  type-only symbols with `import type`, and generated packages enable
  `verbatimModuleSyntax`, so emitted packages typecheck under strict module-syntax
  checking.
- **Relative entry paths resolve consistently.** `lt build`, `check`, `test`,
  `api`, and `ir` now resolve relative entry paths against the working
  directory before computing project roots and output names, so entries in
  subdirectories behave the same as absolute paths instead of failing with
  `is outside the entry directory`.

## 0.17.2 — 2026-12-22

### Fixed

- **Playground/WebAssembly compiler audit fixes.** C packages and usage examples now come from one emission so generated examples compile against the returned package; virtual `lt.toml` `[api] boundary` and nested `[build] out` roots are honored; dependency packages are emitted under `_deps/<key>/`; and path dependencies resolve transitive manifests from their own roots, apply `root`, and reject absolute paths.
- **lt-pkg audit hardening.** Lock verification now hashes `lt.toml` and
  compares the complete loader-visible file set, strips or rejects symlinks
  that could escape package roots, validates locked git and registry URLs,
  attestation digests, and transparency checkpoints, enforces configured
  transparency checkpoints as trust anchors, verifies cached attestations on
  locked builds, derives stable path dependency sources inside fetched
  packages, detects workspaces with invalid root manifests, clears and
  restores resolution caches on remove, keeps exact prerelease comparators,
  and escapes control characters when saving manifests. Lock files written
  before this change must be regenerated with `lt update --all` because
  verification now includes `lt.toml` and the full loader-visible file set.

### Dependency management v2

- **Manifest and workspace support.** `lt.toml` now accepts `[package]`
  (`name`, `version`, `license`), optional `[workspace] members`, and
  `registry` dependencies alongside `git` and `path`. Workspaces share one
  root `lt.lock`; member dependency tables merge and conflicting specs are
  errors naming both manifests.
- **Lock v2 with stable node IDs (breaking).** `lt.lock` is now
  `version = 2` with stable node IDs (`git+<source>#<commit>`,
  `registry+<index>#<package>@<version>`, `path+<path>`), per-file SHA-256
  entries, dependency edges by node ID, and optional registry attestation
  digests. Version 1 locks are rejected; run `lt update --all` to rewrite the
  lock and continue. Build, check, test, and vendor remain read-only.
- **Backtracking resolver and richer semver ranges.** Resolution now
  backtracks with PubGrub-style conflict traces, supports `^`, `~`, `=`, `*`,
  `>=`, `<=`, `>`, `<`, `!=`, and comma-separated AND ranges, opts into
  pre-release versions only when the requirement names one, and keeps one
  version per source per build.
- **Optional sparse registry, publishing, and yanking.** User config
  (`~/.config/lt/config.toml`, `LT_CONFIG`) defines named registries and a
  default; `lt add --registry`, `lt publish [--registry] [--attestation]
  [--oidc]`, and `lt yank <pkg>@<version>` use immutable checksum-verified
  archives, content-addressed cache entries, and `vendor/`/`--offline`
  support. Yanked versions are skipped by fresh resolution/update and warn
  when already locked. Attestation digests, OIDC trusted publishing, and
  optional transparency-log checks are opt-in; attestation bundles are
  verified against the index digest during resolution, and tokens stay out of
  `lt.toml` and `lt.lock`. Published packages may depend only on registry
  packages; path and git dependencies are rejected at publish time.
- **Multi-version per source remains deferred (Phase 5).** Lock v2 node IDs
  reserve room for semver-incompatible majors, but one version per source is
  still enforced.
### Fixed

- **Playground audit fixes.** Duplicate case ids across `cases/` and
  `diagnostics/` are rejected with both file paths; private-usage checks cover
  match patterns and binding-pattern types; exported declarations are marked
  covered only by same-module calls; `api` Go usage checks for `*Impl`
  identifier tokens rather than any `Impl` substring; invalid case kinds and
  lowering failures report explicit errors; and only imported `_*.lt` helpers
  are included in generated case files.

## 0.17.1 — 2026-12-22

### Fixed

- **Syntax frontend audit fixes.** The formatter preserves trailing comments in
  calls, lambdas, handles, list/dict literals, and parameter lists; line-wrapped
  `<` comparisons and generic types no longer lex as JSX; keyword path segments
  and JSX closing tags parse correctly; function types no longer collide with a
  user type named `fn`; and `api(...)`, import-source, integer-exponent, and
  deep-nesting diagnostics are accurate and non-recursive.
- **CLI and LSP audit fixes.** LSP now records type-name uses for rename,
  references, highlights and definition with import-aware fallbacks and
  declaration-name targets; Go and Rust API manifests qualify cross-package
  nominal types; `lt test -t c --usage --run` deduplicates native sources and
  skips usage examples; relative entries resolve the enclosing project manifest;
  and `lt migrate` leaves unchanged manifests untouched and counts only rewritten
  files.
- **TypeScript emitter and runtime audit fixes.** Legacy `Str` receivers route to
  code-point runtime helpers, match bindings honor collision-renamed declarations,
  private handles stay module-local, erased enum equality/ordering compares variant
  type brands, and fixed-decimal parsing emits the fixed-width runtime helper.
- **Go recursive enum display descriptors.** Self-referencing enums now encode named descriptor back-references so nested payloads such as `List<U8>` render with their typed display instead of falling back to dynamic `Bytes` display.
- **Python emitter and runtime audit fixes.** `JsonNumber`-only programs select `option`,
  `Utf16` supports all ordering comparisons, generic `to_string` overrides match exact
  receiver instantiations, shadowed match/lambda bindings restore their outer types, and
  handle-bearing api records copy mutable container fields at boundaries.
- **Rust emitter and runtime audit fixes.** Fixed-scale decimal division rounds
  correctly with a negative denominator, `Bytes` is a distinct `lt::Bytes` newtype
  with nested display, `trim_indent` is Unicode-safe, generic `to_string` overrides
  and generic-body trait bounds/clone reads are emitted correctly (Rust rejects
  specialized generic overrides), boundary function-pointer impls cover 12
  arguments, host type names are fully qualified, and `crate::` path stripping
  respects identifier boundaries.

## 0.17.0 — 2026-12-21

This release rolls up all changes since `0.15.0`, including the unpublished `0.16.0` work. Where earlier entries mention the intermediate `Int`/`Str`/`Float`/dynamic `Decimal` surface, the low-level types breaking-change entries below supersede them.

### Breaking changes — low-level types

- **C runtime output is gated by used domains.** `lt_fixed.h/c`, `lt_utf8.h`, `lt_decimal.h/c`,
  `lt_bytes.h/c`, and `lt_json_number.h/c` are emitted only when a package uses the
  corresponding domain (plus dependencies in the Makefile), while shared types and the
  buffer API live in `lt_core.h`. The legacy `lt_str.h` and dead `Str`/infix-`Int`/dynamic
  `Decimal` runtime shims (`lt_str_*`, `lt_validate_str`, `lt_disp_str`, `lt_iadd...`,
  `lt_bytes_from_str/to_str`, legacy `expect_str`) are removed. C `Utf16`/`Utf32` literals
  now emit real encoded static arrays instead of empty values, the legacy `lt_str` C type
  mapping is removed, and C consumer scripts/tests compile every emitted `.c` file rather
  than hardcoding gated runtime sources.
- **The specification, grammar, guides, and backend mapping documentation move to the
  low-level types design in `docs/design/low-level-types.md`.** The four implementation
  phases landed for `0.17.0`; audit and hardening follow-ups remain in
  `engineering/audit/README.md`.
- **`Int` and `Str` are removed.** Fixed-width integers are `U8`/`U16`/`U32`/`U64`/`U128`
  and `I8`/`I16`/`I32`/`I64`/`I128` (two's complement, checked `Result<T, NumError>`
  arithmetic, bitwise `& | ^ ~` and shifts `<< >>` with `U64` counts and `n % width`,
  contextual literals defaulting to `I64`, and `to_<T>`/`try_to_<T>` receiver
  conversions). Text types are `Ascii`, `Utf8`, `Utf16`, `Utf32`, and `Bytes` with NUL
  allowed, explicit non-lossy conversions, `utf8.*` replacing `str.*`, and
  `bytes.to_utf8`/`bytes.from_utf8` replacing the old `Str` byte conversions. String
  literals, templates, `Display`, JSON strings, and `Dict` keys use `Utf8`; lengths and
  indices use `U64`, byte values `U8`, and code points `U32`.
- **Dynamic `Decimal` is replaced by fixed-scale `Decimal<S, W>`.** `S` is compile-time
  scale `0..=28`, `W` is `I64` or `I128` (`Decimal<S>` means `Decimal<S, I128>`), literals
  are contextually typed with `W=I128` default, fixed-width integers no longer widen
  implicitly, arithmetic is exact-only per `(S, W)` (multiplication may add scales up to
  28), rounding is explicit with contextual target `S/W` via `decimal.round` and
  `*_round`, and `decimal.from_<fixedint>` is fallible. `NumError.InvalidScale` is removed
  because invalid scales/widths are compile errors.
- **JSON uses `JsonNumber`.** `Value` becomes `Null`, `Bool(Bool)`, `Int(I64)`,
  `Number(JsonNumber)`, `Str(Utf8)`, `Array(List<Value>)`, `Object(Dict<Value>)`;
  `JsonNumber` stores the exact JSON number lexeme, `json.number(Utf8) -> Option<JsonNumber>`
  validates it, `json.parse(Utf8) -> Result<Value, Utf8>` classifies only `I64`-fitting
  integers as `Value.Int` (other valid numbers are `Value.Number`), accepts `\u0000`, and
  `json.stringify` writes exact lexemes verbatim while escaping `\u0000`. `Bytes` remains
  non-JSON data.
- **`api(convert)` and `api(trap)` boundary modes replace global string validation.** The
  default is `[api] boundary = "convert"` in `lt.toml`; per-procedure `api(trap)` traps
  instead of applying the documented lossy rules (fixed-width truncation/wrapping,
  surrogate replacement/`?` substitutions, `Decimal` coefficient wrapping). The mode
  applies to host → LT parameters only, and cross-domain conversions (`string` → `Bytes`,
  `Utf8` → `JsonNumber`, `Utf8` → `Decimal`) stay explicit.
- **Documentation and syntax updated:** `docs/spec.md`, `docs/grammar.ebnf`,
  `docs/grammar.md`, `docs/guide/*`, `docs/stdlib.md`, `docs/backends/*`, and the
  tree-sitter grammar/highlights describe the v5.0 type names, `Decimal<S[,W]>` built-in
  syntax, bitwise/shift operators and precedence, and `api(convert|trap)` modifiers.

### Breaking changes — Jai-style declaration syntax

- **Top-level form is `name :: package { ... }`.** A file contains only package
  declarations (one or more per file); bare top-level items and top-level
  imports are compile errors. Package declarations take no `export`, no `api`,
  and no `:=`; package names are `lowercase_snake`. Package order is preserved
  by the formatter.
- **Package items are name-first with `::`:**
  `[export] [api] Name [<Generics>] :: <struct|enum|handle|binding|procedure|test|import>`.
  `export`/`api` remain prefix modifiers in the canonical order `export api`;
  `api` applies to `struct`, `enum`, `handle`, and procedures, not bindings,
  tests, or imports. `handle` is contextual after `::`
  (`export api Store :: handle`).
- **Bindings and mutation use `::`, `:=`, and `=`.** `::` is an immutable
  binding/definition and may hold runtime expressions (there is no comptime
  evaluator); `:=` declares a mutable local variable; `=` is assignment only.
  Local forms are `x :: e`, `x: T :: e`, `x := e`, `x: T := e`; destructuring
  uses the same operators and alias direction `local :: source`
  (`Point { h :: x, y } :: p` and `:= p`). `:=` is rejected at package scope,
  on package declarations/items, and on imports. `let`/`let mut` are removed.
- **Procedures, lambdas, and function types no longer use `fn`.** Named and
  typed procedures are `f [<Generics>] :: (params) -> Ret { ... }` (`-> Ret`
  optional for `Unit`); expression/block procedure values are
  `(x) => expr|block`; function types are `(A) -> B`. Generics stay on the
  name (`Box<T> :: struct`, `map<T, U> :: (...)`); type parameters remain
  `PascalCase`.
- **Tests are `name :: test { ... }` with a `snake_case` identifier.** String
  titles are removed; tests reject `export`/`api`, share the package namespace
  and collision rules, and derive target test function names from the
  identifier. TypeScript `it(...)` display labels humanise underscores to
  spaces (`formats with currency`); identifiers/functions keep the source
  identifier. CLI target-specific test-title slug collision validation is
  removed.
- **Imports are name-first declarations inside the package block, before the
  first non-import item:**
  `binding [{ item | local :: source }] :: import [source] [from "key"]`.
  Source defaults to the binding; a differing local binding writes the source
  on the right (`cash { P :: Price } :: import money from "wallet"`).
  `export` keeps its prefix; aliases are `local :: source`; `from` selects
  the dependency key. `import (...)` groups and top-level imports are removed;
  `:=` on imports is rejected. The formatter gathers imports at the top of the
  package, one per line, sorted, preserving blank-line subgroups and item
  source order.
- **Naming and collision rules tightened.** Types, variants, handles, and type
  parameters are `PascalCase`; functions, fields, parameters, locals,
  destructuring aliases, and tests are `snake_case`; package-level bindings
  are `UPPER_SNAKE_CASE`; package/file names are `lowercase_snake`; import
  aliases follow the bound declaration kind. Package-scope collision
  normalization is now casefold + remove underscores: `MAX_AMOUNT`,
  `MaxAmount`, and `Max_Amount` cannot coexist across package items, package
  bindings, imports, and test names. `Title_Snake` type names remain deferred.
- **Emitter mapping for `UPPER_SNAKE_CASE` bindings.** TypeScript, Python, C,
  and Rust keep `MAX_AMOUNT` (with existing export/private prefixes where
  applicable); Go emits exported `MaxAmount` and private `maxAmount`, never
  `MAXAMOUNT`. Python preserves uppercase instead of `snake()`-converting.
- **Freed keywords.** `let`, `fn`, `mut`, `as`, `class`, `pub`, `static`, and
  `self` are ordinary identifiers again, and emitters escape them when a host
  target reserves them (for example Python `self` and Rust/TS/Go/C host
  keywords). Active keywords are `package`, `import`, `from`, `export`, `api`,
  `struct`, `enum`, `test`, `break`, `continue`, `return`, `if`, `else`, `for`,
  `in`, `while`, `match`, `true`, `false`, `None`, `_`; `from`/`in` remain
  soft-name capable, and `test`/`handle` are contextual after `::`. There are
  no parser legacy-syntax hints or special diagnostics; old syntax is rejected
  normally.
- **Migration.** The one-off `scripts/migrate_syntax.py` rewrites the old
  forms: package headers, struct/enum/handle/procedure declarations, `let`
  bindings and destructuring, `fn` lambdas/function types, test titles
  (slugified to snake_case identifiers with collision deduplication), and
  import declarations/groups/aliases. It preserves comments and is not shipped
  in the `lt` binary; package-level bindings must still be renamed to
  `UPPER_SNAKE_CASE` (and normalized collisions resolved) after migration.
  `lt migrate` still rewrites v3 path/URL imports to v4 package addressing.
  Docs, examples, tests, playground, and conformance sources move to the new
  syntax.

### Removed

- **`Float` is gone from the language and all five targets.** No `Float` type,
  decimal literals, floating-point operators, `Float` in `api`/`ApiTy`, or
  float helpers in the generated runtimes.
- **`math` package removed** (`abs`, `min`, `max`, `floor`, `ceil`, `round`,
  `sqrt`, `pow`, `pi`).
- **`str.parse_float()` removed**; use `utf8.parse_int()` or `utf8.parse_decimal()`.
- **`Value.Float` removed.** Non-integer JSON numbers use
  `Value.Number(JsonNumber)` and I64-fitting integers use `Value.Int(I64)`.
- Constructor `Float` is not reserved as a name; old code using it gets the
  standard unknown-type/member error. Decimal literals produce a dedicated
  diagnostic.

### Migration

- Use fixed-width integers (`I64` by default) or fixed-scale `Decimal<S, W>` for
  exact values; the intermediate `Int`/`Str` surface is gone in `0.17.0`.
- Parse integer and decimal text with `utf8.parse_int()` and `utf8.parse_decimal()`;
  there is no `Float` or floating-point package.
- Replace `math.*` calls with explicit fixed-width or `Decimal` arithmetic, or
  host logic.
- JSON values use `Value.Int(I64)`, `Value.Number(JsonNumber)`, and `Value.Str(Utf8)`;
  exact number lexemes are preserved by `JsonNumber`.
- This is a breaking change with no compatibility shims or auto-migration. See
  `docs/guide/types.md` (Fixed-width integers, Text types, Fixed-scale Decimal,
  JSON and `JsonNumber`) and `docs/spec.md` §5.1.

### Added

- **Exact `Decimal` primitive and checked numeric arithmetic (spec v4.0).**
  `Decimal` is an exact base-10 value with a signed 128-bit coefficient and
  per-value scale `0..=28` (full `i128` range), preserved on display and
  compared numerically; `Int` widens to `Decimal` implicitly. Decimal literals
  (`1.5`, `1_000.50`, no exponent literal) return with excess trailing-zero
  trimming only and no rounding. Arithmetic operators and `int.*`/`decimal.*`
  functions are checked and return `Result<T, NumError>` with expression-level
  auto-propagation of `Result<_, NumError>` operands; `NumError` and `Rounding`
  are built-in enums, `int.*`, `decimal.*`, `eq.*`, and `ord.*` are canonical
  namespaces, and `Int` no longer wraps. Explicit rounding is available via
  `decimal.round` and `decimal.{add,sub,mul,div}_round`. `str.parse_decimal`
  exists, `option.unwrap`/`result.unwrap` are removed, and non-exhaustive
  `match` at nested pattern depth is a compile error. JSON gains
  `Value.Decimal(Decimal)`: fractional/exponent numbers and integers beyond
  i64 parse exactly when representable, and `json.stringify` preserves scale
  (`e0` for scale 0). Negative numeric literals fold to `Int`/`Decimal`
  constants (`-1`, `-1.5`) rather than `Result` values.

- **Native host collections for TypeScript, Python, and Go.** `List<T>` is a
  readonly native array / `list` / `[]T`; `Dict<V>` is a native `Map` / `dict`
  in TypeScript/Python and the generated insertion-ordered `lt.Dict[V]`
  wrapper in Go; primitive-key `Map`/`Set` use native `Map`/`Set`, `dict`/`set`,
  or `map[K]V`/`map[T]struct{}` with sorted helpers. Composite, unhashable, or
  non-comparable keys/elements use minimal ordered-entry fallbacks
  (`lt.LMap`/`lt.LSet`, `_lt.LMap`/`_lt.LSet`, `lt.Map`/`lt.Set`). Display,
  equality, and ordering keep `List`/array, sorted `Map`/`Set`, and
  insertion-ordered `Dict` semantics, API boundaries copy mutable collections,
  and `lt api --target` maps the new representations consistently. Existing
  `Bytes` and M1-M5 behavior are unchanged.
- **Canonical type-scoped stdlib calls.** `str.len(s)`, `list.map(xs, f)`,
  `map.get(m, k)`, `dict.get(d, k)`, `set.*`, `array.len/get`, `option.*`,
  `result.*`, `display.to_string(v)`, and `ord.cmp` are accepted alongside
  receiver sugar, which lowers to the same builtin.
- **`Bytes` builtin primitive and `bytes.*` namespace.** Immutable byte
  sequences with no literal syntax and no UTF-8/NUL invariant; native
  representations are `Vec<u8>` in Rust, `bytes` in Python, `Uint8Array` in
  TypeScript, `[]byte` in Go, and `lt_bytes` in C (`lt_bytes.{h,c}` emitted
  selectively). Calls: `bytes.empty`, `bytes.from_str`, `bytes.to_str`,
  `bytes.len`, `bytes.get`, `bytes.slice`, `bytes.concat`, with receiver sugar
  where applicable. Structural `Eq`/`Ord` compare unsigned bytes, `Display` is
  `Bytes(1, 2)` (`Bytes()` empty), and `Bytes` is accepted in `api`
  parameters, fields, payloads, and returns. `Bytes` and `bytes` are reserved
  type/namespace names; `Bytes` is not JSON data and cannot contain functions.
- **Pseudo-package names are reserved** (`str`, `list`, `map`, `dict`, `set`,
  `array`, `option`, `result`, `display`, `ord`, `json`, `expect`, `bytes`, `value`).
- **Native `api` for Rust and Go.** Rust `api` items are ordinary native Rust
  items inside package modules (`String`/`Vec`/`BTreeMap`/`BTreeSet`/`Option`/
  `Result`); the C header, `LtStr`, and `staticlib` ABI are removed from default
  Rust output. Go `api` and non-`api` now share one representation; the old
  `Impl`/`LtTo*`/`LtFrom*` dual shape is removed.
- **C `Str` is native `const char *`** (UTF-8, NUL-terminated); generated C uses
  ordinary string literals and no longer emits `LT_STR` or `lt_str` structs.
- **`api` accepts collections and generics** (explicit `api` type closure
  remains; recursive `api` graphs are still rejected).
- **`Str` forbids U+0000 globally**: lexer rejects `\u{0}`, all five runtimes
  reject JSON `\u0000` in `json.parse`.
- **`api` boundary validation**: generated `api` entry points trap on host
  `Str` values carrying U+0000 or invalid UTF-8/lone surrogates; C
  `Option<Str>` uses the null niche (`NULL` = `None`).

- **The playground is an ordered tutorial.** `playground/curriculum.toml` sequences every
  case into eleven chapters from hello world through tests and diagnostics; `lt playground`
  emits the curriculum and rejects unknown, duplicate, or missing case ids. Case metadata
  accepts optional `try` and `docs` prompts, and new starter cases cover `basics/hello`,
  `basics/arithmetic`, and `control/if_else`.

- **The playground catalog covers the remaining language surface.** New cases exercise
  import aliases and facades, opaque handles, destructuring, lambda captures, guards,
  alternative patterns, the list/map/set APIs, `ord`, option predicates,
  `Result.and_then`, JSON formatting, `while`, and test blocks.

- **C and Rust emit runnable usage examples.** `lt test --usage` writes
  `usage/<package>.c` for C and `examples/<package>.rs` for Rust, replaying every
  `test` block in order. The playground runs all five examples, records their stdout,
  and fails when any target's output differs.

### Changed

- **`api handle` declarations are first-class instead of empty structs.** Handle
  declarations now flow through the AST, HIR, IR, and LSP as their own kind. The
  parser requires `api` (`export api Name :: handle`) and keeps `handle` usable
  as an ordinary identifier; `Name :: handle` without `api` is a binding, and an
  unresolved `handle` gets a checker hint to write `api Name :: handle`. The C
  emitter no longer emits dead `LtEq_*`/`LtCmp_*`/`LtDisp_*` helpers for handles
  or types containing handles. Docs clarify that a handle is an opaque
  host-owned value, not a pointer or an integer ID, with per-target `Handle` /
  `Option<Handle>` mappings; the manifest surface is unchanged (`kind: "handle"`,
  type string `handle(Name)`).
- **Runtime output is split per domain and emitted selectively** (TypeScript
  `_lingua_rt/`, Python `lt_runtime/`, Go `lt/*.go`, C per-domain headers with
  `lt_runtime.c` with selective `lt_bytes.{h,c}`, Rust inline `lt::*` modules);
  only used domains plus core are emitted.
- **`lt api --target <ts|py|go|c|rs>`** emits per-target mapped names/types;
  default remains the canonical semantic manifest.
- **Dead C-ABI helper code removed** from the Rust and Go emitters; the blanket
  `#![allow(dead_code)]` suppressions are gone.

- **The playground sidebar teaches in order.** The tree lists numbered lessons under
  chapter headings, tracks visited lessons, opens lesson 1 by default, and shows a lesson
  panel with the explanation, a "Try it" prompt, a docs link, previous/next navigation,
  and a "Reset code" button; per-target status dots are gone from the tree.

- **The site ships the complete Solid UI component set.** Every registry
  component on solid-ui.com (76 files) is installed under
  `site/src/components/ui`. The docs-only recipes are implemented from those
  primitives as well: Date Picker (`Popover` + `Calendar`) and AI Elements
  File Tree (`Collapsible` + `Button`), which now drives the playground file
  browsers; landing and recorded-output code samples use the built-in Code
  Block instead of custom markup.

- **Usage examples drop the generated banner.** The `--usage` output of all
  five targets (TypeScript, Python, Go, C, Rust) now begins directly with its
  imports or `package`/`main` definition; generated library modules keep the
  `Generated by Lingua Tungga` header.

- **The documentation site is rebuilt with Solid UI.** The docs, landing, and
  playground pages use Solid UI components (Solid 2.0 + UI SDK + Tailwind CSS
  v4): a collapsible Sidebar, Command search dialog, Tree-based case and file
  browsers, ToggleGroup target picker, Alerts, Cards, Tabs, Empty states, and
  light/dark tokens, with a monochrome shadcn-style layout.

- **Usage examples carry no scaffolding.** C emits no local `print_text` helper:
  string and composite output calls the runtime `lt_print`, and literal strings
  use `LT_STR("…")` (on both the C and Rust `lt_api.h` headers). Rust drops the
  `#![allow(…)]` header, builds plain string literals with `lt_str("…")` instead
  of `LtStr::from(…)`, and no longer clones `Copy` values (scalars, `LtStr`, api
  structs/enums and plain option/result/array wrappers); examples compile
  warning-free, using `let` only when a binding is reassigned and no redundant
  parentheses around call arguments. Python usage examples drop
  `from __future__ import annotations` (generated modules keep it).

- **The playground tree has three sections.** `features.toml` gives every feature a
  `group` — `basic`, `advanced`, or `debugging` — and the site groups its feature
  folders under those headings. `lt playground` rejects a missing or unknown group.

- **Usage examples import no runtime module.** TypeScript and Python expose the
  contract `Option`/`Result` types through a generated `_lingua_contract.ts` /
  `gen.contract` module, Go through `gen/contract` (`DispFloat`), and Rust only
  imports `lingua_tungga_out::*` (plus `BTreeMap`/`CmpOrdering` when used). No
  usage program contains `import … _lingua_rt`, `import lt_runtime`, a
  `linguatungga/lt` import, `use …::lt::*`, or a `lt_runtime` call in `main`
  (C examples call only the generated contract plus the runtime `lt_print`
  printer); the remaining runtime references were replaced by native scalar
  comparisons and compile-time folding of negative Int literals, plus corpus
  changes that move the last Option/Result/container/template operations behind
  `api` functions.

- **Scalar equality and ordering compile to native operators.** `==`, `!=`, `<`,
  `<=`, `>`, and `>=` on Int, Bool, Str, and Float emit the host operator on
  TypeScript, Python, Go, and C (BigInt/Float `NaN` rules match), and a negative
  Int literal folds at compile time instead of calling `ineg`. A C template
  without interpolation is a plain `LT_STR` literal instead of a runtime buffer.

- **Usage examples print with the target language's own printer.** `lt.print`/`_lt.print_value`/
  `lt.Print`/`lt_print`/`.lt_disp()` are replaced by `console.log(String(x))`, `print(x)`,
  `fmt.Println(x)`, `printf(...)`/`lt_print(...)` and `println!("{x}")`; generated
  Go types implement `fmt.Stringer`, Rust types implement `Display`, Python classes and
  runtime values implement `__str__`, and TypeScript classes, enum values, containers and
  `Opt`/`Res` implement `toString()`. The runtime import in a usage example is now
  emitted only when the body still needs a helper (`lt.iadd`, option constructors,
  container literals in a test body, float formatting): TypeScript 28/84, Python 23/84,
  Go 16/84, Rust 4/84 remain.

- **Rust usage examples import only the contract crate.** The per-package glob,
  `std::rc::Rc`, and `std::cell::RefCell` are gone; `std::cmp::Ordering`,
  `std::collections::BTreeMap`, `lt::LtDisp`, and `lt::LtDict` are emitted only when the
  body uses them, and `lt_disp_f64` gives Float printing a crate-root helper.

- **Python usage examples run as `python -m usage.<module>`.** The generated
  `sys.path.insert` header (and its `sys`/`pathlib` imports) is gone; the runner
  (`scripts/playground.sh`, `scripts/bench.sh`) runs the module from the output root.

- **C usage examples are compact.** Each test no longer wraps its statements in a
  `{ … }` block (locals get unique names instead), `Int`/`Bool` print with `printf`,
  string literals use `LT_STR("…")`, string/composite output calls `lt_print`,
  and a usage file copies only the generated lambda/adaptor helpers its body calls
  instead of every lambda in the program (the average preamble drops from ~360
  lines to 0).

- **Every playground example is a consumer of the `api` contract.** All 84 cases now
  declare the surface a host program sees as `api`; where a feature cannot cross the
  contract (a `List`/`Map`/`Set`/`Dict` signature, a generic, a lambda, or JSX children),
  the case keeps that work in a private helper and exposes a plain entry point. Usage
  programs therefore contain no `_lt_…` name in TypeScript or Python, no `*Impl` in Go,
  and no `Lt_<pkg>_<name>` call in C; `bindings/export_let` exposes its package bindings
  through `api` functions for the same reason.

- **Rust `api` values carry the idiomatic value traits.** A plain `api` struct, enum,
  `Option`, `Result`, and fixed-array wrapper implement `PartialEq`/`Ord`/`Debug`/
  `LtDisp` when their payloads do, `lt_str("…")` builds a zero-copy string literal,
  `LtStr` converts through `from_string`/`as_str`, and
  each plain container gained `from_native`/`to_native` plus `some`/`none`/`ok`/`err`
  constructors. An `api` function body now works on the plain shape and converts around
  calls into ordinary Rust code, so `cargo test` compiles and runs for every converted
  case.

- **Go usage examples call the `api` contract.** `lt test -t go --usage` now reaches
  `api` declarations by their public name — `api_struct.Format(p)`,
  `api_struct.NewPrice(1250, "IDR")`, `api_array.First(g)` — instead of the `*Impl`
  runtime entry points, and writes plain `Option`/`Result` values with their typed tags
  (`LtOptInt{Tag: LtOptIntSome, Value: 3}`, `LtOptInt{}`). Generated plain `api` types
  gained `LtEq`, `LtCmp`, and `LtDisplay`, so an example can print and compare them like
  any runtime value. A module that declares no `api` surface keeps the runtime shape.

- **`types/int_wrapping` and `enums/exhaustive` declare `api`**, so the playground shows
  the contract names for them on every target.

- **Usage examples call modules by name.** The `--usage` example imports its module
  as `exportFn` in TypeScript and `export_fn` in Go and Python, then replays every
  `test` block in one `main` instead of aliasing declarations under `m0` or importing
  them by name. Calls read `exportFn._lt_export_fn_greet("Ada")`,
  `export_fn.Lt_ExportFnGreet("Ada")`, and `export_fn._lt_export_fn_greet("Ada")`.
  A local binding that would shadow an import name gets a numeric suffix.

### Fixed

- **IR lowering regressions (2026-12 audit).** Prelude references inside match
  guards and builtin result types are detected; generic receiver calls infer
  their type arguments from the concrete receiver type.
- **HIR checker ordering and declaration validation (2026-12 audit).** Local
  variables and lambdas now shadow package functions and stdlib namespace names
  in call position; fixed-scale `Decimal` multiplication keeps a literal's own
  scale; decimal rounding requires matching operand widths and contextualizes
  literal operands; `Set`/`Map` key comparability is checked after declarations
  resolve; qualified primitive types, reserved builtin names, text namespaces,
  and return-only generic parameters are validated correctly.
- **C container ordering and display overrides are fixed.** `Map`, `Set`, and `Dict`
  compare by their canonical orders instead of stubbing `return 0`; generic `to_string`
  overrides instantiate per receiver type while specialized overrides only match their exact
  receiver type arguments; and C reads through `T const *` so handle collections compile
  cleanly under `-Werror`.
- **Go emitter and runtime audit fixes.** `Utf16`/`Utf32` comparisons route through
  runtime helpers and boundary values are deep-copied, struct fields named `string` and
  user names matching `fmt`/`m<id>` imports are escaped, `JsonNumber`-only programs
  select `option`, callback signatures contribute runtime domains, `List<U8>` displays
  distinctly from `Bytes` via typed descriptors, and generic `api(trap)` validation
  rejects invalid `JsonNumber` values.
- **Enum `to_string` overrides now win for Display.** A receiver `to_string`
  declared for an enum is honored by `display.to_string`, `${…}` interpolation,
  and derived display in all five targets.
- **Nested `api` strings are validated recursively** across `Option`, `Result`,
  collections, arrays, structs, and enums; opaque `handle` leaves are skipped.
- **`json.parse` rejects unpaired surrogate escapes** consistently in all five
  runtimes instead of emitting invalid `Str` values or diverging.
- **Stale playground hints point at `./scripts/playground.sh --refresh`.**
  `lt playground` and the stale-evidence error no longer tell the reader to run
  the script bare, which now verifies read-only and exits non-zero.

- **Native paths exposed by the playground now match the other targets.** Rust
  `List.get`/`Map.get` no longer require `T: Clone`; `api` declarations are constructed
  and compared through their C-ABI shape in Rust tests and examples; JSON parse errors
  carry the same message and offset on C and Rust; and `List` displays as `List(...)`
  in C and Rust instead of `Array(...)`.

## 0.15.0 — 2026-12-10

### Added

- **The playground covers the contract surface.** New cases exercise `api struct`,
  `api enum`, runtime-free function pointers, fixed-size arrays, and `embed` widening,
  so rules shipped between 0.6.0 and 0.12.0 appear in the site catalog with recorded
  output on TypeScript, Python, and Go.

### Changed

- **TypeScript build output keeps private declarations module-local.** `lt build -t ts`
  no longer writes `export` for declarations without `export`; `lt test` still exports
  them in its test tree so generated tests can call private helpers.

- **The contract modifier follows visibility: `export api`.** Every declaration
  spelling is now `export api fn`, `export api struct`, `export api enum`, and
  `export api handle`. The old `api export …` order is a syntax error whose
  diagnostic names the canonical spelling.

- **The playground lives only on the docs site.** `lt playground` now writes
  `out/corpus.json` — case sources, feature coverage, per-target status, and recorded
  stdout — instead of a static `out/playground/index.html`. The site renders the case
  catalog natively beside the WebAssembly editor, `/examples` redirects to
  `/playground`, and `scripts/docs-examples.py` is gone.

### Removed

- **Static gallery generator and iframe.** `crates/lt-playground/src/html.rs`, the
  `site/public/gallery` copy, and the `examples.json` manifest are removed; generated
  code is compiled on demand in the browser, so the corpus carries sources only.

## 0.14.1 — 2026-12-08

### Changed

- **Release artifacts come from CI for five targets.** A `v*` tag now builds and
  uploads `x86_64`/`aarch64` Linux, `x86_64` Windows, and `aarch64`/`x86_64`
  macOS archives with a matching `.sha256`; `scripts/install.sh` accepts the
  aarch64 Linux archive. The local `scripts/release.sh --finish` remains the
  fallback.

### Fixed

- **The Emacs mode loads on Emacs 30.1.** `treesit` is required explicitly, so
  `treesit-font-lock-rules` is defined when the mode is loaded.

## 0.14.0 — 2026-12-08

### Fixed

- **Rust closures can write a captured `let mut`.** A snapshot that the closure
  body assigns is stored in `Rc<RefCell<T>>` (reads borrow-clone, writes
  borrow-mut, nested closures share the same `Rc`), so `let mut total` captured
  by a lambda compiles and keeps the language's snapshot semantics. Snapshots
  that are never assigned keep the plain representation; `api`/plain and
  function-pointer paths are unchanged.

## 0.13.3 — 2026-12-08

### Fixed

- **Lockfile and vendoring hardening.** Full-hash validation for lock commits,
  atomic vendor copies, unique checkout temporaries, symlink-safe hashing and
  vendoring, `/`-separated lock paths, correct 0.x caret/tilde precision,
  credentials stripped from source identity and clone URL, and `.git` kept in
  clone URLs.
- **Gallery generation rejects bad input.** Corrupt or unreadable evidence and
  usage files are reported instead of treated as absent, a missing emitter
  output fails generation instead of shipping an empty pane, a case file with
  more than one package is rejected, and a diagnostic block no longer renders a
  literal `undefined`.
- **Polish across the toolchain.** Syntax: JSX/formatter/comment edge cases from
  the audit nits. Package manager: cache and lock edge cases. Playground:
  remaining gallery-edge nits. WASM: the browser entry point's diagnostic range
  and four small edge cases.

## 0.13.2 — 2026-12-08

### Fixed

- **The resolver converges on the real graph.** Requirements are reset for each
  resolution pass, and a source pinned lower by a later root has its manifest
  re-read before convergence. A resolvable diamond is no longer rejected with a
  bogus conflict, and the lock no longer keeps a version chosen from an
  abandoned candidate.
- **The playground escapes its data blob.** `<`, `>`, `&`, U+2028 and U+2029
  are written as `\u` escapes, so a case whose source, output or metadata
  contains `</script>` no longer blanks the gallery.

## 0.13.1 — 2026-12-07

### Changed

- **C and Rust builds no longer emit tests.** `lt build` writes the library
  only, dependency output excludes tests, and `lt test -t c`/`-t rs` uses a
  separate emission path that includes them.
- **The playground records all five targets.** `scripts/playground.sh` runs the
  five conformance suites once and records `c` and `rs` in
  `playground/evidence.json`; `--usage` stays managed-tier only (`ts`, `py`,
  `go`).
- **Unsupported native usage is rejected.** `lt test --usage` fails for C and
  Rust instead of writing Go example files, and duplicate flattened package
  names are diagnosed for Rust as well as C.

### Fixed

- **Duplicate or colliding test names are rejected.** Test titles must be unique
  per package, and colliding mangled Go/Python test names are reported before
  emission.
- **Unused imports are checked per package.** A name used by a sibling package
  in the same file no longer hides an unused import.
- **`lt migrate` rewrites v3 dependency-path imports** to the package form
  (`from "<key>"`) instead of leaving an unresolvable path.
- **Closure captures are taken at creation.** A block-bodied lambda no longer
  re-snapshots its captures on every call, a write to a captured `let mut`
  stays inside the lambda, and a capture used by an `if`, `match`, `while` or
  `for` condition is declared before the construct.
- **Conditions keep their statements.** `else if`, `while`, and `&&`/`||`
  evaluate any prelude (a nested `if`, `?`, or `match`) in the right place on
  the Go, Python and TypeScript targets, so a loop condition is re-evaluated
  and a short-circuited right operand is not evaluated at all.
- **Go generics and Unit values.** Generic constructors and calls emit explicit
  type arguments when an argument erases the type parameter, and a `Unit`
  value in `let`/`return`/lambda position is emitted as a statement.
- **Go package structure.** A string that merely contains `lt.` or `math.` no
  longer adds an import, a package binding whose value needs statements is
  wrapped in an initializer function, and a `to_string` override is used for
  `Display`.
- **Display overrides are used on every target.** `${...}` interpolation and
  `Display` call the `to_string` receiver instead of a generated default on
  Go, Python, TypeScript, C and Rust.
- **Negative `str.slice` indices count from the end** on the Go, C and Rust
  targets, matching TypeScript and Python.
- **JSON surrogate pairs decode to one code point** in the Go and Python
  runtimes; `math.round` exists in Python and returns a `Float`.
- **Package bindings follow their dependencies.** The IR orders bindings after
  the bindings they read, so no target evaluates one before it is defined;
  Python emits package functions before bindings.
- **TypeScript match arms are tried in order.** A guard that fails no longer
  falls through into another variant's arm, and a `break` inside an arm exits
  the surrounding loop. A nullary variant of an enum with several type
  parameters type-checks, and `&&`/`||` no longer evaluate the right operand's
  statements when the left side decides the result.
- **The LSP answers from the requested document.** Hover, definition,
  references, rename, formatting and the other position requests use the
  analysis of their own `textDocument.uri` instead of whichever file was
  checked last.
- **Locally shadowed builtins no longer break generated code.** Go escapes
  predeclared identifiers in local names (`len`, `string`, `int64`, ...), and
  Python calls `len`/`abs`/`min`/`max`/`round` and the `math` module through a
  module alias, so a local or parameter of that name cannot shadow them.
- **`json.stringify` does not HTML-escape.** The Go runtime writes `<`, `>`,
  `&`, U+2028 and U+2029 raw, matching the other targets.
- **A nested JSX element keeps its own type**, so an embedded child widens into
  a `children: List<Base>` field instead of being constructed as `Base`.
- **Generated temporaries never collide with user names.** Snapshot, destructure
  and match temps skip any identifier the module source already uses.
- **Python math and parsing match the other targets.** `floor`/`ceil`/`round`
  stay `Float` (Inf/NaN pass through), `sqrt`/`pow` return IEEE NaN on domain
  errors, `%` on floats keeps remainder semantics, and NaN never compares equal
  inside collections. `json.parse` rejects trailing text, `parse_int` accepts
  ASCII digits only, `parse_float` rejects underscores, and `split("")`
  returns code points.
- **Python names stay distinct.** Leading underscores are preserved in emitted
  functions, bindings, parameters and fields; a private `lt` no longer
  overwrites the runtime import; a `lt_cmp` field no longer hides the
  comparator; lambda parameters shadow correctly; a Unit `if`/`match` binds its
  result; a guarded irrefutable arm no longer leaves the result unbound.
- **Go name hygiene and structure.** Local names escape predeclared identifiers;
  user `init`, colliding field/method names, `api` type names containing `_`,
  and a package named `main` are emitted in a form Go accepts. A shadowed
  variable no longer suppresses the unused-declaration check, and `--usage`
  no longer copies private helpers or leaves an unused dot-import.
- **Go match guards.** A guarded irrefutable arm no longer suppresses the
  fallback, and a guarded arm in statement position uses the same fallback.
- **TypeScript types and names agree.** `Unit` is `void` in every type position
  (declarations, function values, lambdas), result temps pass definite
  assignment, and an empty enum emits a valid union. `camel` is injective and
  escapes `lt`; parameter/`let` collisions, and user `Math`/`BigInt`/`Error`,
  no longer break emitted code.
- **Syntax edge cases.** JSX is lexed in any expression position and at
  statement start, a leading `(` on a new line starts a statement, indexing
  continues across lines, a trailing comment is not duplicated at EOF, package
  imports stay grouped and sorted, and comments survive on arguments,
  parameters, lambdas and import entries.
- **TypeScript parsing and ordering.** `parse_int` rejects values outside i64,
  `parse_float` accepts decimal forms only, `split("")` returns code points,
  strings compare by code point, and `disp`/`json.stringify` format floats and
  `-0.0` like the other targets.
- **LSP positions and files.** Positions are UTF-16 and URIs are
  percent-encoded/decoded (including Windows paths); code actions, symbols and
  document links use the requested package; rename and unused-import fixes stay
  inside the current package; highlights use the precise declaration span; the
  single-entry import edit keeps the package name.
- **CLI paths and scans.** `lt build` no longer rejects test-title collisions it
  does not emit, `lt vendor <dir>` vendors that directory, `lt migrate --split`
  keeps comments outside package spans, and `lt fmt` exits 2 on an empty scan.
- **Manifest integrity.** `lt add` validates and resolves before writing
  `lt.toml`, so a failed add leaves no key and cannot persist a manifest that
  later fails to load. `update_key` re-resolves every root that shares the
  touched dependency and reports a conflict instead of silently overwriting a
  sibling's pin.

## 0.13.0 — 2026-12-06

### Added

- **`api handle`.** An opaque, consumer-owned pointer type in the contract
  surface: `api handle Catalog` can appear in fields, payloads, arrays,
  `Option`/`Result`, parameters, and results. It is `void *` in C, `*mut c_void`
  in Rust, and an opaque host value in TypeScript/Python/Go. Handles cannot be
  constructed, compared, ordered, or displayed; `Option<Handle>` is `NULL`.

## 0.12.2 — 2026-12-06

### Fixed

- **C target validation.** `lt build`/`lt test -t c` now rejects two packages
  with the same basename (colliding C symbols) and recursive non-`api` types
  laid out by value, instead of emitting C that cannot link or compile.

## 0.12.1 — 2026-12-06

### Fixed

- **Rust `api` enum matching.** A `match` on an `api enum` inside an `api fn`
  body now lowers to tag/union checks instead of native Rust patterns, so the
  generated crate compiles. The C consumer exercises both variants against the
  C emitter and the Rust staticlib.

## 0.12.0 — 2026-12-06

### Added

- **Runtime-free function pointers in `api`.** `fn(A, B) -> R` in an `api`
  position now resolves to a thin C function pointer (`Ty::FnPtr`) instead of
  a closure. It is allowed in `api struct` fields, `api enum` payloads, fixed
  arrays, `Option`/`Result`, and `api fn` parameters and results; parameters
  and result must themselves be `ApiTy`. Only a top-level `api fn` can be used
  as the value; lambdas are rejected. C emits
  `typedef R (*Lt_fp_...)(A, B);`, Rust emits `extern "C" fn`, and
  TypeScript/Python/Go use the host function value. `Option<fn(...) -> R>` is
  the nullable form (`NULL` = `None` in C and Rust), and any type containing a
  function pointer loses `Eq`/`Ord`/`Display`. A C consumer now
  compiles and runs against both the C and Rust `api` surfaces with a callback
  field.

## 0.11.0 — 2026-12-06

### Added

- **Rust target.** `lt build`/`lt test -t rs` emit an idiomatic Rust crate
  with native generics, `Vec`/`BTreeMap`/`BTreeSet`/`LtDict`, boxed closures,
  and a hand-written JSON layer, plus `#[repr(C)]` tag-plus-union `api`
  types and `#[no_mangle] extern "C"` functions. A plain C caller links the
  generated staticlib through `lt_api.h`. 98/98 conformance tests pass on all
  five targets.

## 0.10.0 — 2026-12-06

### Added

- **C target.** `lt build`/`lt test -t c` emit a plain-ABI C11 library:
  package-prefixed symbols, structs, tag-plus-union enums, monomorphized
  `Option`/`Result`, fixed-size array wrappers, closures, containers, and JSON
  over the `value` prelude. Runtime values live in a thread-local arena reset
  with `lt_arena_reset()`. `scripts/conformance-c.sh` and
  `scripts/example-c.sh` run in CI; all 98 conformance tests pass on all four
  targets.

## 0.9.0 — 2026-12-06

### Changed

- **Import v4: package-addressed, package-scoped imports.** An import names a
  package, not a file: `import shop { Book }` inside the same dependency,
  `import shop { Book } from "acme"` for a dependency key. Imports live inside
  the importing `package` block; file-level imports and path/URL specifiers are
  removed. Package identity is `(dependency, package name)`.
- **Several packages per file.** A file may declare one or more `package`
  blocks; each block is an independent module, and an entry file contributes all
  of them to the build. Output paths remain `<directory>/<package name>`.
- **`lt migrate` targets v4.** It moves imports into the package blocks that use
  them and rewrites paths to package names, keeping multi-package files by
  default. `--split` opts into one file per package.
- **Breaking for v3 dependencies.** A pinned dependency that still uses v3
  import syntax fails to load; it must be republished as v4.

## 0.8.0 — 2026-12-06

### Added

- **`api` contract surface.** `api` (alone or as `api export`) marks the
  declarations generated target code promises: non-generic, non-recursive
  types built from scalars, `Option`, `Result`, fixed-size arrays, and other
  `api` records/enums. `api let`/`api test`/`api import` do not exist. The
  surface is printed by `lt api <entry>` as deterministic JSON and checked
  against the emitted TS, Python, and Go modules.
- **Fixed-size arrays.** `T[N]` is part of the type, including nested
  dimensions (`Int[2][4]`). Elements must be `ApiTy` in an `api` position.
  Indexing is `Option<T>`; `len()` is `Int`; `Eq`/`Ord`/`Display` are
  structural and display as `Array(1, 2)`. `push`/`map`/`filter`/`for` do not
  apply.

### Changed

- **`export` is no longer the contract.** Only `api` declarations stay under
  their stable target name. `export` without `api` is still importable from LT
  and visible to generated tests, but is renamed out of the contract namespace:
  `_lt_<pkg>_<name>` in TypeScript/Python, `Lt_<Package><Name>` in Go.
- **Go api positions are runtime-free.** An `api struct` is emitted as a plain
  struct plus a runtime `*Impl` used by LT code; an `api fn` is a plain wrapper
  over `*Impl`; `Option`/`Result` instantiations used in api positions get
  generated `LtOpt…`/`LtRes…` structs; `api enum`s get a tag plus typed payload
  fields. Public signatures contain no `lt.Variant`, `lt.List`, or `[]any`.

## 0.7.2 — 2026-12-05

### Added

- **`lt init`**: creates a new LT project in the current directory or in a named directory —
  `lt.toml`, `src/<package>.lt`, and `.gitignore`. The package name is derived from the
  directory name and normalised to `lowercase_snake_case`; `--name` overrides it, `--force`
  overwrites existing files.

### Fixed

- **Lambda captures in guards do not leak into later arms**: the guard is lowered before the
  arm body and its captured snapshot is hoisted in front of `match`. Previously the guard used
  a name newly declared in a later arm, so TypeScript threw a `ReferenceError`.

## 0.7.1 — 2026-12-04

### Fixed

- **Byte-exact dependency checkout on every platform**: pinned commits are checked out with
  `core.autocrlf=false` and `core.eol=lf`. Previously Git on Windows wrote CRLF, so the
  per-file sha256 in `lt.lock` did not match a lock created on another platform.

## 0.7.0 — 2026-12-04

### Changed

- **Import v3 — package-first with a manifest.** Import specifiers no longer carry an
  extension (`import money { Price } "./wallet/money"`); external dependencies move to
  `lt.toml` and are imported as `<key>/<path>`; package names are unique per dependency,
  not per build; a file contains exactly one package; `export import` adds an explicit
  re-export; an unused import becomes a compile error.
- **The lock is read-only during builds.** `lt build`/`lt check` never write `lt.lock`; only
  `lt add` and `lt update <key>|--all` resolve it again. The lock is now a graph with commits,
  per-file sha256, and requirement edges; v1 sources are git and path dependencies.
- **New dependency commands:** `lt add`, `lt remove`, `lt migrate`. `lt update` and `lt vendor`
  no longer accept a file entry.

### Fixed

- **The ban on functions in collections/`Option` also applies to inferred results**:
  `Some(fn(x: Int) => x + 1)` and `[fn(x: Int) => x + 1]` are now rejected, just like the
  annotation `Option<fn(Int) -> Int>`. Previously only `resolve_type` checked it, so inferred
  result types slipped through.
- **The `for` error message mentions `Set`**: `for` does accept `List`, `Set`, `Map`, and `Dict`;
  the error message now lists `Set` too, not only `List`, `Map`, and `Dict`.
- **Local names are checked for `snake_case`**: `let Bad_Name = 2` no longer passes. `for`
  variables, lambda parameters, `match` bindings, and destructuring results now use the same
  rule as functions, package bindings, fields, and ordinary parameters.
- **LSP references from local declarations**: local declarations are now recorded as references
  to themselves, so a `let total` that is never read is still recognised and
  `textDocument/references` no longer points at a same-named top-level binding by mistake.
- **Struct patterns must name the struct being matched**: `match p { Other { x } => … }` on
  `p: Point` is now rejected instead of silently reading `Point`'s field. A `package.Struct`
  path is compared with the scrutinee type, not just the field name.
- **LSP picks the right package within one file**: hover, definition, highlight, completion,
  and rename now use the `package` block containing the cursor, not the first module with the
  same path. The second and later packages in one file no longer lose position features.
- **JSX `children` must be `List` even when empty**: `<Label />` with `children: Str` no longer
  passes and then emits `NewLabel("hello", lt.NewList([]any{}))` into a string field. The
  `children` field type is now checked whether or not a child is present.
- **Exported function bindings can be called through the package qualifier**: `lib.bump(1)` is
  no longer rejected with ``package `lib` has no `bump` ``; the checker and lowerer now
  recognise bindings of type `fn(…)` as callable package members, just like local bindings.
- **Local types win over the prelude**: an `enum Value` or `struct Pair` in the package itself
  is now used for construction and patterns, instead of being shadowed by a built-in type of
  the same name. Resolution follows the same order as type annotations: local, destructuring
  import, then prelude.
- **A local enum named `Ordering` uses its own variants**: `match` over a local enum is no
  longer given the `Less`/`Equal`/`Greater` variants just because it is named `Ordering`.
  `ord.cmp` still returns the prelude `Ordering`, and the checker and lowerer now match
  variants from the actual type, not from the name alone.
- **A block ending in `return` is no longer typed `Unit`**: `fn f(x: Int) -> Int { return x }`
  and `if`/`match` branches that all `return` now pass, while a function that can still fall
  through to the end of the block is still rejected.
- **Named functions used as values use their own name**: `apply(inc, 1)` no longer produces
  `Apply(inc, …)` in Go, and in Python/TypeScript a cross-package reference no longer loses
  the module prefix or the `_` prefix for non-exported functions. A function reference now has
  its own IR node, so every target uses the same naming rules as an ordinary call.
- **`match` patterns emitted to Python and Go**: a named catch-all arm no longer produces
  wrong Python indentation, and a struct pattern inside an enum payload no longer reads fields
  directly from `any` in Go.
- **Bindings may be used before they are declared**: bindings are checked in dependency order, so
  `export fn read() -> Int { total }` with `let total = base + 1` below it is typed correctly,
  not as an `Error` that merges with any type. Initialisation cycles are now reported as an error.
- **`Dict` and `fn` generics are now instantiated**: `struct Box<T> { items: Dict<T> }` and
  `fn(T) -> T` parameters use concrete types, so `apply(fn(v: Int) => v + 1, 1)` passes and the Go
  emitter no longer prints `func(v T) T` in a non-generic function.
- **Lambdas in built-in methods have their own result type**: `?` inside `xs.map(fn(x) => …)` is no
  longer checked against the result type of the enclosing function, so a program that used to pass
  and then produced invalid Go is now rejected by the checker.
- **Receiver functions only match when the receiver type matches**: `Box<Str>.show()` no longer
  calls `fn show(b: Box<Int>)`, and receiver generics are bound through unification of the first
  parameter (`fn swap<X, Y>(p: Couple<Y, X>)`), not positional zip.
- **`match` with a wildcard payload is no longer considered exclusive**: `match o { Some(_) => 1 }`
  over `Option<Int>` is now rejected with `missing None`, instead of being accepted and then
  panicking at runtime. A named catch-all arm (`other => …`) also no longer produces a Go type
  assertion on a non-interface value.

## 0.6.1 — 2026-12-02

### Added

- **LSP: rename fields, enum variants, and import aliases**: the checker's reference table now
  records field access (`p.x`) and variant uses in values and `match` patterns, so `rename` also
  updates the declaration and all its uses — including same-named fields in other structs
  that must not be touched. An import alias (`import lib as l`) is replaced locally in that file
  together with every `l.` qualifier.
- **LSP: `textDocument/documentLink`** makes `https://` imports clickable in editors that
  support it.
- **`scripts/release.sh` manages versions**: bumps `Cargo.toml`, moves `## Unreleased`
  to `## X.Y.Z — date`, updates the example commands in `README.md` and
  `engineering/release.md`, runs the gate, then commits and creates an annotated tag. `--dry-run`
  prints the plan without touching files; `--publish` now also pushes `main` and the tag.

### Fixed

- **Neovim never loaded its LSP**: the ftplugin file was named `lingua_tungga.lua`, while its
  filetype is `lingua-tungga`, so Neovim did not find it and `lt lsp` never started.
  The file was renamed and verified headless with Neovim 0.12.7 (filetype detected,
  client attached, `prepareRename` answers).

## 0.6.0 — 2026-12-02

### Added

- **`embed` field and one-step widening**: a struct with an `embed name: Base` field
  (at most one, whose type must be a struct) can be used in a position that expects `Base`.
  Widening is not transitive, not covariant, and adds no field promotion: `users.name`
  remains a field of `users`, while metadata remains at `users.table_info`. In IR the coercion
  is lowered to an ordinary field access (`users.tableInfo` / `users.table_info` / `users.TableInfo`)
  so TypeScript, Python, and Go stay static, without interfaces or dynamic dispatch.
  Construction stays named-arg and `Eq`/`Ord`/`Display` follow the ordinary field list.
  Widening applies only in positions whose lowering projects a field: function arguments,
  annotated bindings, `return`, struct field values, and list/dict elements. In other positions
  (`if`/`match` branches, index keys, `ord.cmp`, tagged-template values, `fold` results, and the
  error type of `?`) it remains
  a compile error, because there the projection cannot be inserted and the host code would be mistyped.
  Design: [`docs/design/struct-subtyping.md`](docs/design/struct-subtyping.md).

## 0.5.5 — 2026-12-02

### Added

- **LSP: rename and import quick fix**: `textDocument/rename` (plus `prepareRename`) replaces
  a declaration's name across every file that uses it through the checker's reference table — cross-file,
  safe against shadowing, and rejects keywords and names that violate the
  `PascalCase`/`snake_case` rules with an error message. `textDocument/codeAction` offers
  **"Import `X` from `pkg`"** for the `unknown type`, `unknown function`, and
  `unknown variable` diagnostics whose names are `export`ed by another module in the graph; if the file
  already imports that module, the name is added to the parenthesised list instead of writing a second
  import line (which would be a compile error).

## 0.5.4 — 2026-12-02

### Added

- **LSP: completion, signature help, references, workspace symbol**: completion v1
  (keywords, parameters/locals, module functions/structs/enums/bindings, variants after `Enum.`),
  signature help from declarations resolved by `Refs`, cross-file `textDocument/references`,
  and `workspace/symbol`. Measured: `lt check` on a 1,500-line file ≈ 220 ms (including process
  start).
- **LSP: diagnostics no longer block typing**: `didChange` hands the check to a single
  worker thread and returns immediately; the worker waits 150 ms, merges every job that arrives
  (the last text per path wins), then checks and publishes. Frames are serialised by a mutex
  so the `Content-Length` header and body are never interleaved, and results are used only
  when the document generation matches. `shutdown`/`exit` send a stop signal and join.
  `didOpen` stays synchronous so hover is correct from the moment a file is opened.
- **LSP: workspace & editor features**: imports are resolved through the loader overlay (an open
  buffer wins over disk), `textDocument/formatting` uses the in-process formatter,
  `textDocument/documentSymbol`, `textDocument/documentHighlight`, and definitions/highlights
  based on the checker's reference table (not name matching), so cross-file and shadowing are
  correct. The integration harness `crates/lt-cli/tests/lsp.rs` runs a real JSON-RPC session in CI.

- **More complete LSP**: hover now recognises parameters, `for` variables, `match` bindings,
  lambda parameters, and destructuring results (not just expressions); diagnostics use the original
  `span` range so the underline lands exactly on the token, and they are published per file.
- **Highlighting**: tree-sitter queries capture method names, fields, and function calls;
  the VS Code TextMate grammar colours ordinary identifiers and field access (previously white).

- **Editor support** in `editors/`: a tree-sitter grammar
  (`editors/tree-sitter-lingua-tungga`) with highlight/locals/injections/brackets queries,
  a VS Code package (TextMate + LSP client + `lt fmt` + snippets), Zed, Neovim, Helix, and Emacs
  (tree-sitter + Eglot). All of them use the existing `lt lsp`/`lt fmt`.
- **`scripts/grammar-drift.sh`** parses every `*.lt` in the repo with the grammar and fails
  on any `ERROR` node, so the grammar cannot fall behind the compiler syntax.

### Note

- **Editor package status: not fully verified.** What has been proven is only the tree-sitter grammar
  (generate + drift check + queries compile), the VS Code extension (compiles, packages,
  activates on `.lt`, runs `lt lsp`), and grammar loading in Zed 1.30. Zed's Rust lib has not
  been loaded through the UI, and Neovim/Helix/Emacs have never been run. This release does **not** claim
  official support for those editors; verification is tracked as an issue.
- The grammar was tested on the development machine: `tree-sitter generate` succeeds,
  `scripts/grammar-drift.sh` parses 114 files (1 documented exception in
  `known-failures.txt`), all queries compile, and the VS Code TextMate grammar was tested through
  vscode-textmate. The VS Code extension compiles, packages, activates on `.lt` files, and
  runs `lt lsp --stdio`. Zed 1.30 loads the language and its grammar (without query errors);
  the LSP server in Zed is not yet possible because it requires a Rust extension. Neovim/Helix/Emacs
  have not been run; the verification steps are in `editors/README.md`.
- **`scripts/grammar-wasm.sh`** builds the grammar to wasm for Zed/Helix, using the wasi-sdk
  downloaded by tree-sitter (a workaround for `tree-sitter build --wasm` failing in CLI 0.27).
- **Rust extension for Zed** (`editors/zed/src/lib.rs`): answers
  `language_server_command` with `lt lsp`. `scripts/zed-dev-extension.sh` builds the wasm,
  creates a local grammar repo, and prepares `out/zed-extension` for installation through
  `zed: install dev extension`. The crate compiles; loading the lib through the Zed UI has not
  been verified (see `editors/README.md`).

## 0.5.3 — 2026-11-29

### Added

- **Struct patterns in `match`**: `Point { x, y }`, including nested ones
  (`Tagged { point: Point { x, y } }`); `match` accepts a struct scrutinee and requires one
  irrefutable arm. Conformance `struct_patterns.lt`.
- **Real-world example** `examples/words.lt`: a word-frequency report with `Dict`, first-class
  functions, `sort_by`, `Value`, and `json`; a conformance copy `words_case.lt`.
- **Benchmark** `bench/bench.lt` + `scripts/bench.sh`: the cost of `Map`/`Dict`/sort/json measured
  across three targets (best of 3).

## 0.5.2 — 2026-11-29

### Added

- **Snapshot capture**: a lambda may capture a `let mut`; the value is copied when the lambda
  is created, so later mutations are not visible inside the lambda.
- **`lt lsp`**: a minimal LSP server over stdio — diagnostics (`didOpen`/`didChange` →
  `publishDiagnostics`), type hover, and go-to-definition for top-level declarations. Imports are not yet
  resolved (one document is checked at a time).

## 0.5.1 — 2026-11-29

### Added

- **`Pair` + collections**: `Pair<A, B>`, plus `List.enumerate()`, `List.zip()`,
  `Map.entries()`, `Dict.entries()` returning `Pair`/`Entry`.
- **`let` destructuring**: `let Point { x, y as vertical } = p`.

## 0.5.0 — 2026-11-29

### Added

- **Indexing**: `xs[i]`, `m[k]`, and `d["k"]` as partial lookups that return
  `Option<T>`; an out-of-bounds index or a missing key becomes `None`, and `Set` cannot
  be indexed. `[` only attaches to an expression on the same line.
- **`pkg.Enum.Variant`** in expressions and patterns, plus **`<pkg.Component />`** in JSX. The prefix
  on a pattern is now verified against the enum being matched, not ignored.
- **`Value` + `json`**: the prelude enum `Value` (`Null`, `Bool`, `Int`, `Float`, `Str`,
  `Array(List<Value>)`, `Object(Dict<Value>)`) which is visible without an import, plus
  `json.parse(Str) -> Result<Value, Str>` and `json.stringify(Value) -> Str`. Integral numbers
  stay `Int`, objects use `Dict` so key order is preserved, and integral floats are printed
  with `.0` so `Int`/`Float` do not blur.
- Statements must now start on a new line; `xs[0]` is no longer silently parsed as two
  statements.
- Playground cases `collections/index`, `types/json`, `modules/qualified` and conformance
  `indexing.lt`, `qualified.lt`, `json.lt`.

### Added

- **Nested patterns**: `Ok(Value.Int(n))`, `Some(Some(x))`, and other nested patterns are now
  accepted to arbitrary depth. Exhaustiveness is checked only at the top variant level; an arm
  that does not match falls through to the next arm, and when nothing matches the runtime reports
  `unreachable`.
- **`break` / `continue`** as statements, valid only inside the nearest loop.
- **`for` over `Map`/`Dict`** iterates keys (`for k in m`), not only `List`.
- **`map.from(List<Entry<K, V>>)`** builds a map in a single sort; `Entry<K, V>` comes
  from the prelude and is visible without an import.
- The `value` prelude is emitted only when a module actually mentions `Value`/`Entry`
  (`json.*`/`map.from`), so builds that do not touch it are unchanged.
- Playground cases `control/loops` and `types/nested_match`, conformance
  `control_flow.lt`, `map_from.lt`, `nested_patterns.lt`.

### Added

- **Benchmark** `bench/bench.lt` + `scripts/bench.sh`: the cost of `Map`/`Dict`/sort/json
  measured across three targets (best of 3), with the note that the TS numbers are dominated by
  `vite-node` startup.
- **Real-world example** `examples/words.lt`: a word-frequency report using `Dict`, first-class
  functions, `sort_by`, `Value`, and `json`. Its conformance copy (`words_case`) also runs
  across the three targets.
- **Struct patterns in `match`**: `Point { x, y }`, including nested ones
  (`Tagged { point: Point { x, y } }`); `match` accepts a struct scrutinee and requires one
  irrefutable arm. Conformance `struct_patterns.lt`.
- **`lt lsp`** — a minimal LSP server over stdio: diagnostics (`didOpen`/`didChange` →
  `publishDiagnostics`), type hover, and go-to-definition for declarations. Imports are not yet
  resolved (one document is checked at a time).
- **Snapshot capture**: a lambda may now capture a `let mut`; the value is copied when the lambda
  is created, so later mutations are not visible inside the lambda. Previously this case was rejected.
- Conformance `closures.lt`.
- **`let` destructuring**: `let Point { x, y as py } = p` binds struct fields; the value
  is evaluated once. Struct patterns in `match` are not supported yet.
- **`Pair<A, B>`** in the prelude, plus `list.enumerate()`, `list.zip(ys)`, `map.entries()`, and
  `dict.entries()`. The runtime accepts the `Pair` constructor from the prelude module, so no tuple
  type needs to be added.
- Conformance `pairs.lt`.
- **`list.sort_by(fn(x) => key)`** sorts by an arbitrary key (the key may not be a function).
- **`ord.cmp(a, b) -> Ordering`** exposes the `Ordering` enum (`Less`, `Equal`, `Greater`) from the prelude
  for use in `match`.
- Conformance `sort_by.lt`.
- **First-class functions**: the type `fn(A, B) -> R`, lambdas as values (`let f = fn(x: Int) => …`),
  calls through a function value `f(x)`, lambda parameters either annotated or inferred from
  context, and `?` inside a lambda returns from the lambda. Functions are disallowed in struct fields, enum
  payloads, and inside collections/Option/Result so that `Eq`/`Ord` stay total; functions cannot
  be compared; lambdas may not capture a `let mut`; generic functions cannot be values.
- Playground case `functions/first_class`, diagnostic `function_in_struct`, and conformance
  `functions.lt`.
- **`Str` indexing**: `s[i]` returns `Option<Str>` containing one code point (O(n)).
- **`for` over `Set`** iterates elements in `Ord` order.
- **Or-patterns** (`E.A(n) | E.B(n) => …`) and **guards** (`Some(n) if n > 0 => …`). Every
  alternative must bind the same names and types; a guarded arm does not count as
  closing exhaustiveness.
- **`json.pretty(Value, Int)`** prints indented JSON (`0` = compact).
- Conformance cases `guards.lt`, `str_and_set.lt`, and `json_pretty.lt`.

## 0.4.0 — 2026-11-28

### Added

- **`Dict<V>`**: a `Str`-keyed map with the literal `["a": 1, "b": 2]` (empty `[:]`), insertion
  order, last-wins on duplicate keys without shifting position, and seven methods with the same
  shape as `Map` (`len`, `get`, `insert`, `remove`, `keys`, `values`,
  `contains_key`). Its `Eq` ignores order while `Display` follows write order;
  its `cmp` is canonical so a `Dict` can still be a `Map`/`Set` key.
- Playground case `collections/dict` and conformance `tests/conformance/dicts.lt`.

### Fixed

- Historical documents (`PLAN.md`, `engineering/v2-decisions.md`) were given a pointer that the syntax
  in them is not the latest specification, and examples in the spec now use `map.empty()` (not
  `Map.empty()`).

### Changed

- `List`/`Set`/`Map`/`Dict` now have lexicographic comparison, replacing the display-string
  comparison fallback that made `[10]` sort before `[2]`.
- Inferred result types are now resolved after the body has been checked, so
  `map.empty().insert(k, v)` emits a concrete `LMap<K, V>`, not `unknown`. If
  inference truly runs out of hints (`let m = map.empty()`), the compiler reports the error
  "cannot infer this type; annotate the binding" instead of letting the host compiler target
  fail.
- An empty `import ()` is now an error ("an empty import group does nothing; remove it").
- `Map` is faster: dedup went from O(n²) to a single O(n) pass (adaptive sort on a nearly
  sorted array makes `insert`/`remove` effectively linear in TypeScript and Python), and
  `get`/`contains_key` use O(log n) binary search.

## 0.3.1 — 2026-11-28

### Added

- Keywords are now **soft** in positions that are definitely names: after `.` every
  keyword is allowed (`b.from`, `b.match`), and likewise field names, labels,
  parameters, and JSX attributes; function/`let`/binding/package names and import items
  accept `from`, `as`, and `in`. Thus `fn from(r: Range)` + `r.from()` is valid,
  and `from` may also be a package name. Other keywords are still rejected with
  a message suggesting a `_` suffix (e.g. `match_`).

## 0.3.0 — 2026-11-28 (breaking: import syntax, enum output)

### Added

- The playground shows a **usage program** below each language's output: for
  each target, the page contains a program that imports the emitted module and
  calls its API, plus the actual stdout from running that program. The program
  is derived from IR (tests are replayed with `expect.*` replaced by `print`), so
  it cannot go stale against API changes.
- `lt test --usage` emits a usage program together with the package + tests.
- New playground cases about functions and variables: `functions/export_fn`,
  `functions/receiver`, `functions/lambda`, `functions/mutual`,
  `functions/generic`, `bindings/export_let`, `bindings/local_let`.
- New gate: executable cases must have at least one `export` declaration and
  at least one `test` block; `scripts/playground.sh` runs every usage program
  on all three targets and writes `playground/usage.json`.

### Changed

- `import` syntax is trimmed to follow Go: `from` is removed and the path moves to
  the end (`import money { Price, format } "./wallet/money.lt"`), plus
  `import ( … )` blocks with one entry per line and no commas. Package names are still
  written explicitly and still verified; destructuring, aliases, and qualifiers
  are unchanged. `lt fmt` now sorts imports by path per block and
  preserves blank lines as sub-block separators.
- `import . "path"` (dot import) and `import _ "path"` (blank import) are rejected
  with a dedicated message; an empty `{}` in an import is also an error. The `from` keyword
  stays reserved even though it is no longer used.
- Spec §13 clarified: destructuring does **not** disable qualifiers — the
  loader behaved this way all along; the document was wrong.
- The spec §13 rule that was previously only written in the document is now enforced:
  an import name (qualifier or destructured result) that clashes with that package's
  declaration, or that is imported twice, becomes a compile error.
- The playground corpus (50 cases) and all sidecar metadata are now in English.
- The 24 cases that previously contained only `test`s now export the function that
  their test calls, so the output panel is no longer empty.
- `enum` output in all three backends is now **one name per enum**: variants are called
  as `Shape.Circle(...)` (`Shape.Point` for a variant without a payload), no longer
  as separate symbols `Shape_Circle`/`shape_circle`/`ShapeCircle`. The per-enum display
  function is removed; display and variant order become metadata shared by all values,
  so an enum value carries only its payload.
  - TypeScript: `export type Shape` + `export const Shape` (two namespaces, one
    identifier), `lt.VariantMeta` per variant, 3 properties per value.
  - Python: constructors become `@staticmethod`/`ClassVar` inside the enum class,
    `_shape_display` is removed. A variant without a payload stays a value (`Shape.Point`).
  - Go: `lt.Variant` loses the `Display` field and gains `Type`; `LtDisplay`
    renders `Type.Tag(payload)` structurally, so `ShapeDisplay` is gone.
    Constructors remain package-level functions because Go does not allow generic
    function values.

## 0.2.1 — 2026-11-27 (breaking: v2)

Decision and rationale ledger: [`engineering/v2-decisions.md`](engineering/v2-decisions.md). New specification:
[`docs/spec.md`](docs/spec.md).

### Removed

- `class` is removed. The single container is now `package`. `class`, `pub`, `static`, and `self`
  stay reserved as keywords; using them produces an error that names
  their replacement.
- `test class` and `test fn` are removed, replaced by `test "title" { … }` inside a package.
- `Expect` as a class is removed, replaced by the pseudo-package `expect`.
- The "no free functions" rule is revoked; package-level functions are now the only form of code.

### Added

- `package name { … }` as the nominal unit and the import unit. One file may contain more than
  one package; one package = one host module = one Go package directory.
- `struct` as a data type; methods become explicit receiver functions
  (`fn len(p: Point)`, called as `p.len()`).
- `export` replaces `pub`, and applies to `struct`, `enum`, functions, and bindings.
- Package-level bindings (immutable, eager) that can be accessed through a path (`money.default_currency`).
- Qualified paths of at most 3 segments: `package.Type`, `package.Type.Variant`, `package.fn`.
- Package-first imports with destructuring and aliases:
  `import money { Price as P } from "./money.lt"`.

### Changed (breaking)

- Package names must be unique per build; two files with the same package name = compile error.
- Names within one package must be unique regardless of case.
- Naming rules are now actually enforced by the compiler (previously only documented).
- Shadowing an import name with a local declaration = compile error (previously the local won).
- Stdlib pseudo-class names become lowercase pseudo-packages: `math`, `map`, `set`, `json`,
  `expect`, `str`, `list`, `option`, `result`.
- `Eq` and `Ord` cannot be overridden; only `Display` (through the receiver function `to_string`).
- `${…}` interpolation now respects the user's `to_string`. Previously the override applied only
  to explicit `.to_string()` calls, differing from what `docs/spec.md` promised.
- JSX: the tag name is a `struct` name; a lowercase tag = compile error.
- A path prefix on a `match` pattern is no longer silently ignored.
- Output is determined by the package name, not the `.lt` file name.

### Not changed (and why)

- `mut`, assignment, `while`, `for`, `break`, `continue` are **kept**. Removing them would demand
  changes in five layers, recursion-depth guards in every emitted function, the loss of the
  early-exit pattern, and slower Python output — without serving the goal of removing `class`.
- Nominal typing, no `null`, `Int` = wrapping i64, `Str` per code point, ordered `Map`/`Set`:
  all are kept because this is what makes three-target parity guaranteeable.

### Tagged templates & enums (previously under `Unreleased`)

#### Changed (breaking)

- Tagged templates now pass `values` with their static type, not their
  `Display` result. The tag signature becomes `(List<Str>, List<T>) -> R`, and every
  `${expr}` must have exactly type `T`. There is no longer an implicit
  `Display` → `Str` conversion for tagged templates.
- Mixed-type values are expressed through a user enum, for example
  `enum SqlArg { I(Int), S(Str) }`, and the tag then takes `List<SqlArg>`.
- `${expr}` in a plain template is now actually type-checked, and `Unit`
  is rejected in an interpolation position.
- `to_string() -> Str` is available for every value of type `Display`. Use
  this (or an umbrella enum) as the migration path for old tags of type `List<Str>`.
  A user-defined `to_string` method wins over the built-in version.

#### Fixed

- `${expr}` interpolation in a tagged template was previously never
  type-checked; unknown variables or wrong types could pass `lt check`.
- Generic enums produced invalid Go when the payload used a type
  parameter. Constructors are now generic and call sites send explicit type
  arguments.
- A nullary variant on a generic enum produced `const X<T>`, which is illegal in
  TypeScript; the type parameter is removed and the value is given type `any`.
