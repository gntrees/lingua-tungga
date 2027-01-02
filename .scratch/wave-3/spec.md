# Wave 3 — List helper completion and per-package target conflict validation

Status: ready-for-agent

## Problem Statement

Lingua Tungga's deferred backlog still contains small but concrete gaps that block
everyday authoring and reliable multi-target builds:

- Common list operations (`slice`, `take`, `drop`, `flat_map`, `unique`, `min`,
  `max`) are missing from the explicit `list` **Std package**, so portable code
  falls back to manual folds and index juggling.
- `[build.packages]` can assign a **Target** to each **Build entry**, and `lt
  build` groups configured entries by target, but the compiler does not reject a
  closure where one **Package** is configured for a different **Target** than
  the one currently being built. That lets accidental cross-target imports look
  successful until the generated modules are consumed by another host language.

## Solution

Deliver a focused Wave 3 with two independent workstreams:

1. Complete the requested `list` helper subset with deterministic, trap-free
   semantics across all five **Target**s, the shared interpreter, and the
   verification support catalog: `list.slice`, `list.take`, `list.drop`,
   `list.flat_map`, `list.unique`, `list.min`, and `list.max`.
2. Make `lt build` reject a target selection whose loaded import closure
   contains a **Package** explicitly configured in `[build.packages]` for a
   different **Target**, while keeping unconfigured shared packages and explicit
   `-t/--target` overrides working as specified.

All user-facing specification, stdlib, CLI, research-note, and changelog updates
land in a final documentation sweep after both workstreams are integrated.

## User Stories

1. As an LT author, I want `list.slice(xs, start, end)` so that I can take a
   contiguous sublist by `U64` indices without manual index loops.
2. As an LT author, I want `list.slice` to clamp `start` and `end` to the list
   length and return an empty list when `start > end`, matching the saturating
   slice behavior already used by text and bytes helpers.
3. As an LT author, I want `list.take(xs, n)` so that I can get at most the
   first `n` elements, with `n` clamped to the list length.
4. As an LT author, I want `list.drop(xs, n)` so that I can skip at most the
   first `n` elements, with `n` clamped to the list length.
5. As an LT author, I want `take` and `drop` to be pure and return new lists so
   that immutable value semantics and ownership behavior stay unchanged.
6. As an LT author, I want `list.flat_map(xs, f)` with `f: (T) -> List<U>` so
   that mapping each element to a list and concatenating the results preserves
   source order without manual folds.
7. As an LT author, I want `list.flat_map` on an empty list to return an empty
   list and on overlapping/non-contiguous results to preserve the exact order of
   inputs and each produced list.
8. As an LT author, I want `list.unique(xs)` to return a list containing the
   first occurrence of each value while preserving original order.
9. As an LT author, I want `list.unique` to require `Eq` and report a compile-time
   error for values that cannot be compared, including function-containing types
   and handles.
10. As an LT author, I want `list.min(xs)` and `list.max(xs)` to return
    `Option<T>` so that empty lists are handled without traps.
11. As an LT author, I want `list.min` and `list.max` to require `Ord`, return
    `None` for empty input, and return the first occurrence when several
    elements are equally minimal or maximal so that results are deterministic.
12. As an LT author, I want all seven helpers to work through receiver sugar
    (`xs.slice(...)`, `xs.flat_map(...)`, etc.) and require the `list` **Std
    package** through a **Use declaration**, consistent with existing `list.*`
    helpers.
13. As an LT author, I want the helpers to behave identically on TypeScript,
    Python, Go, C, and Rust so that the five-target parity invariant holds.
14. As a tooling user, I want the seven helpers to work in the shared interpreter
    and verification support catalog rather than reporting spurious `unknown`
    results, so that `lt call`, pure-LT config overlays, and `lt verify`
    disagree with host targets only where genuinely unsupported.
15. As an LT author, I want clearer compile-time diagnostics when a helper is
    called with the wrong arity, wrong index type, wrong lambda shape, or a type
    without the required `Eq`/`Ord` capability, so that misses are caught early.
16. As a project maintainer, I want `lt build` to fail when a package in the
    loaded import closure is explicitly configured in `[build.packages]` for a
    different target than the active build target, so that accidental
    cross-target imports cannot silently produce mixed-language expectations.
17. As a project maintainer, I want the conflict error to name the package
    identity, its configured target, and the active target so that I can fix the
    manifest or choose the right build entry.
18. As a project maintainer, I want an unconfigured shared library package to
    stay usable by build entries with different targets, compiling separately
    into each selected target because it has no fixed target of its own.
19. As a project maintainer, I want an explicit `-t/--target` flag to keep
    overriding configured targets for that invocation without producing a
    configuration-conflict error, preserving the documented override precedence.
20. As a project maintainer, I want `lt check`, `lt test`, `lt api`, and `lt
    verify` to keep ignoring `[build.packages]` as documented, with conflict
    validation scoped to `lt build`.
21. As a contributor, I want the specification, stdlib docs, CLI docs, per-package
    target research note, and changelog to describe the new helpers and conflict
    validation accurately after implementation.
22. As a contributor, I want conformance and CLI integration tests to cover the
    new behavior at approved seams so that future changes cannot silently drift.

## Implementation Decisions

### List helper surface

- The `list` Std package adds exactly seven exported helpers for this wave:
  `slice`, `take`, `drop`, `flat_map`, `unique`, `min`, and `max`. No other
  collection helpers or packages are added.
- `slice(xs, start, end) -> List<T>` takes `start` and `end` as `U64`, clamps
  both to the list length, and yields an empty list when `start > end`.
- `take(xs, n) -> List<T>` and `drop(xs, n) -> List<T>` take `n: U64`, clamp it
  to the list length, and return new lists (`take` keeps the prefix, `drop`
  returns the suffix).
- `flat_map(xs, f) -> List<U>` takes a lambda `f: (T) -> List<U>` and preserves
  the order of inputs and of each produced list.
- `unique(xs) -> List<T>` requires `Eq` and keeps the first occurrence of each
  value in original order.
- `min(xs) -> Option<T>` and `max(xs) -> Option<T>` require `Ord`, return `None`
  for an empty list, and return the first occurrence on ties.
- All helpers use the existing list receiver-sugar and Use-declaration gating
  rules; the checker rejects wrong arity, wrong argument types, and missing
  `Eq`/`Ord` capabilities, and values containing function pointers or handles
  cannot be compared.

### Helper implementation parity

- Every helper is represented in the target-neutral IR and lowered with the same
  contextual argument types as existing `list` helpers; lambdas receive the same
  parameter context as `list.map`.
- All five target emitters and their runtimes implement identical behavior,
  including clamping, empty input, tie-breaking, and order preservation. The
  helpers return fresh values rather than mutating inputs.
- `unique`, `min`, and `max` use the structural `Eq`/`Ord` behavior already
  shared by `Map`, `Set`, `sort`, and comparison operators; no override
  mechanism is introduced.
- The shared interpreter and verification support catalog recognize all seven
  helpers with the same semantics, so portable code in `lt call`, config
  overlays, and verification contracts does not degrade to unsupported results.
- Helper additions are covered by a new conformance suite exercising normal and
  edge cases across all five targets, plus focused interpreter/verifier support
  tests where the existing suites live.

### Cross-import per-package target conflict validation

- Validation runs during `lt build` after the build closure is loaded and
  checked. For the active build target, each loaded non-`std` package is mapped
  to its build-entry identity (`<package>` for root packages or
  `<dependency>/<package>` for dependency packages).
- If a loaded package has an explicit `[build.packages]` entry whose target
  differs from the active target, the build fails with an error naming the
  package identity, configured target, and active target.
- Packages without a `[build.packages]` entry inherit the active target and are
  allowed in closures for any target; one unconfigured shared package may still
  be compiled separately for different entry targets.
- An explicit `-t/--target` flag overrides configured targets for that
  invocation, so closure conflict validation is skipped when the override is in
  effect. Without `-t`, the target chosen from the entry's configured target,
  `[build] target`, or the default participates in validation.
- Validation applies to grouped builds (no entry argument) and single-entry
  builds by path or identity when no explicit target override is given.
- `lt check`, `lt test`, `lt api`, and `lt verify` keep ignoring
  `[build.packages]` and are unchanged.

### Documentation and record keeping

- The final documentation sweep updates the language specification, stdlib
  reference, CLI reference, per-package target research note status/decisions,
  and the changelog.
- No new ADR or glossary term is required: the decisions extend existing
  specified behavior (`Build entry`, `Target`, `Std package`, `Use declaration`)
  and do not introduce a hard-to-reverse architectural trade-off.

## Testing Decisions

- Tests assert observable behavior only at the repository's approved seams.
- Primary seam: language/CLI end-to-end. A new conformance `.lt` suite proves
  all seven list helpers and edge cases through all five targets; CLI project
  integration tests prove `lt build` target-conflict success and failure cases,
  including grouped builds, single-entry selection, explicit `-t` override,
  unconfigured shared packages, and exact diagnostic content.
- Supporting seam: existing Rust public crate test surfaces for the shared
  interpreter and verifier helper catalog, used only to confirm the new helpers
  are recognized and evaluated consistently with host targets.
- Expected values are literal worked examples from the specification, not
  recomputed by the implementation. Tests should fail for the right reason if a
  helper is missing, skips clamping, breaks order, ignores empty input, drops
  `Eq`/`Ord` diagnostics, or misses a target-conflict closure.

## Out of Scope

- Extra collection helpers beyond the seven listed, and `map`/`set`/`dict`
  helper additions.
- Other deferred backlog items: list/tuple/parameter/assignment destructuring,
  `Map`/`Set` literals, relaxing inline-comment policy, tooling polish,
  stdlib-in-LT architecture, portable Unicode case mapping, manual
  `equals`/`Ord` override, external schema codegen, `api abi` v2, native
  provider ergonomics, multi-version dependency Phase 5, executable/main,
  verification completeness, OS keychain integration, and target expansion.
- Cross-target runtime interop, per-member workspace target configuration, or
  changes to `lt test`, `lt api`, `lt verify`, or `lt check` target selection.
- No ADR or glossary changes.

## Further Notes

- The specification and grammar already define `list` helpers as Std-package
  functions requiring a Use declaration and supporting receiver sugar; this wave
  follows the same pattern.
- The cross-import conflict rule follows the feasibility research for
  per-package build targets and preserves explicit CLI `-t` as the documented
  override.
