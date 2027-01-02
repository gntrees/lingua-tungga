# Wave 2 — Syntax ergonomics, stdlib completion, and host-only interpreter/verifier parity

Status: complete

## Problem Statement

Lingua Tungga still has a gap between its strict core language and everyday
authoring ergonomics, and between its pure interpreter and the values its
targets already support:

- Long or repeated type shapes cannot be named, and `match` cannot inspect
  literal values directly, forcing verbose helpers and workarounds.
- Checked arithmetic already auto-propagates `Result<T, NumError>` through
  numeric operators, but comparisons reject those operands, so mixed
  expressions still require manual unwrapping.
- The standard library is missing small, portable pieces that authors expect:
  hex/base64 packages, common `Option`/`Result` combinators, wider integer and
  boolean parsing, and `expect` predicates for `Option`/`Result`.
- The pure interpreter behind `lt call` and config overlays cannot represent
  `Decimal`, `Bytes`, or `JsonNumber`, so portable calls behave differently from
  host backends and config overlays reject otherwise pure values.
- The verification harness keeps a hardcoded, divergent helper list and
  intentionally leaves Wave 1 helpers unsupported instead of sharing one
  canonical support status.

## Solution

Deliver a focused Wave 2 of nine accepted roadmap items:

- Add transparent, erased **Type alias** declarations; literal patterns in
  `match` (Bool, fixed-width integer, `Decimal`, `Utf8`, `Bytes`); and
  auto-propagation of `Result<T, NumError>` through comparison operators.
- Complete the portable standard library with `hex`/`base64` packages, five
  `option`/`result` combinators, contextual fixed-width integer parsing plus
  `parse_bool`, and `expect.some`/`none`/`ok`/`err`.
- Extend the pure interpreter and `lt call` to host-only values (`Decimal`,
  `Bytes`, `JsonNumber`, plus `json.*` and `parse_decimal`), keep the canonical
  JSON wire contract, and keep pure-LT config overlay validation in sync with
  the new interpreter capability.
- Synchronize verification support with one shared helper catalog, support all
  portable Wave 1 and Wave 2 helpers in the verifier interpreter and five target
  harnesses, expose host-only values in the shared verifier IR interpreter, and
  keep unsupported target-harness constructs explicitly `unknown`.

The nine deferred roadmap items (portable Unicode case mapping, collection
helper bucket, manual `equals`/`Ord` override, external schema codegen,
`api abi` v2, native provider ergonomics, multi-version dependency Phase 5,
thin executable/`main`, verification completeness) stay outside Wave 2.

## User Stories

1. As an LT author, I want to declare a **Type alias** for a long or repeated
   type shape so that signatures and annotations stay readable without
   introducing a new nominal type.
2. As an LT author, I want generic type aliases so that parameterized types such
   as list or result shapes can be named once.
3. As an LT author, I want recursive type aliases rejected at compile time with
   a clear cycle diagnostic so that alias expansion always terminates.
4. As an LT author, I want aliases to follow normal **Exposure** and
   **Re-exposure** rules and to expand transparently in **Api** manifests and
   generated targets so that aliases never change identity or ABI.
5. As an LT author, I want `match` to test literal values (`Bool`, fixed-width
   integers including negative literals, `Decimal`, `Utf8` strings, and
   `Bytes`) so that simple value dispatch does not need helper procedures.
6. As an LT author, I want literal pattern typing to follow contextual literal
   typing and range rules so that out-of-range or mismatched patterns are
   compile errors.
7. As an LT author, I want match exhaustiveness to stay compile-time and
   trap-free: only a complete `true`/`false` pair may close a Boolean match,
   while every other literal pattern requires a catch-all or irrefutable arm.
8. As an LT author, I want duplicate or redundant literal arms diagnosed and
   guarded arms to keep not counting toward exhaustiveness so that match
   diagnostics stay strict.
9. As an LT author, I want comparisons (`==`, `!=`, `<`, `<=`, `>`, `>=`) to
   auto-propagate `Result<T, NumError>` operands just like numeric operators so
   that expressions such as `a + b > c + d` can return `Result<Bool, NumError>`
   without manual unwrapping.
10. As an LT author, I want plain comparison operands to keep yielding `Bool`
    and `&&`, `||`, `!`, and `if` conditions to stay `Bool`, so that existing
    control flow is unchanged.
11. As an LT author, I want `hex.encode(Bytes) -> Utf8` and
    `hex.decode(Utf8) -> Option<Bytes>` so that byte data round-trips through
    readable hex text.
12. As an LT author, I want hex encoding lowercase, decoding case-insensitive,
    and malformed input (odd length, invalid characters, whitespace, `0x`
    prefix) rejected as `None` so that hex behavior is deterministic.
13. As an LT author, I want `base64.encode(Bytes) -> Utf8` and strict padded
    standard-alphabet `base64.decode(Utf8) -> Option<Bytes>` so that protocol
    payloads round-trip identically on every target.
14. As an LT author, I want `option.ok_or`, `option.filter`, `option.or_else`,
    `result.or_else`, and `result.unwrap_or_else` so that common `Option`/`Result`
    chains do not need hand-written matches.
15. As an LT author, I want `utf8.parse(s)` to parse into any contextual
    fixed-width integer type and `utf8.parse_bool(s)` to parse lowercase
    `true`/`false` so that integer and boolean input parsing is complete.
16. As an LT author, I want existing `utf8.parse_int(s) -> Option<I64>` kept
    unchanged and all parse rules (ASCII whitespace trim, optional sign,
    unsigned `-` rejection, ASCII digits only, no underscores, range checks)
    documented so that parsing stays portable.
17. As an LT test author, I want `expect.some`, `expect.none`, `expect.ok`, and
    `expect.err` inside tests so that `Option` and `Result` failures report the
    actual value deterministically.
18. As a tooling user, I want `lt call` to evaluate portable procedures that
    return or accept `Decimal`, `Bytes`, and `JsonNumber` so that the pure
    interpreter matches the host backends for those values.
19. As a tooling user, I want `json.parse`, `json.stringify`, `json.pretty`,
    `json.number`, `utf8.parse_decimal`, `decimal.*`, and `bytes.*` to work in
    the interpreter so that host-only values are usable end to end.
20. As a tooling user, I want the canonical JSON wire contract for `--json` to
    stay unchanged while default output uses the language's structural Display
    format for host-only values so that scripts keep working and output is
    consistent with other types.
21. As a pure-LT config overlay author, I want config overlays to allow
    `Decimal`, `Bytes`, `JsonNumber`, `json`, `hex`/`base64`, and
    `parse_decimal` once the shared interpreter supports them, while
    pre-evaluation validation still rejects non-`std`/unavailable imports,
    `native` packages, and invalid overlay signatures/exports with clear
    diagnostics.
22. As a verification user, I want helper support status derived from one
    shared catalog instead of a duplicated hardcoded list so that verification
    cannot silently drift from runtime semantics.
23. As a verification user, I want all portable Wave 1 and Wave 2 helpers
    supported in the verifier interpreter and five target harnesses so that
    contracts using them produce real results instead of `unknown`.
24. As a verification user, I want host-only values (`Decimal`, `Bytes`,
    `JsonNumber`, `parse_decimal`) supported in the shared verifier IR
    interpreter after the interpreter value model lands, while the five target
    harnesses keep reporting explicit `unknown: unsupported-construct` for them.
25. As an LT contributor, I want every new syntax form, helper, interpreter
    capability, and verification status documented in the specification,
    grammar, standard-library docs, CLI docs, and changelog.

## Implementation Decisions

### Type alias

- A package-level declaration has the source form `Name [<Generics>] :: Type`.
  The alias name follows type naming rules: `PascalCase` with at least one
  lowercase letter (for example `Url`); uppercase-only names such as `URL`/`ID`
  are rejected with a diagnostic as reserved for `UPPER_SNAKE_CASE` bindings. It
  is a **Type alias**, distinct from a Use declaration alias and a destructuring
  alias.
- Aliases are **transparent**: the alias and its expanded type are identical for
  checking, equality, ordering, and values. They introduce no nominal type and
  no runtime representation.
- Generic aliases are supported with explicit arity checking.
- Alias expansion is non-recursive; direct or indirect cycles, including across
  imported packages, are compile errors.
- Aliases use normal **Exposure** and **Re-exposure** rules. They cannot carry
  an `api` or `api abi` contract modifier.
- **Api** manifests and all five target emitters expand aliases to the
  underlying type (aliases are erased in generated output). Source tooling
  preserves the alias name for hover, definition, and rename.
- Formatter emits canonical alias declarations and preserves source alias
  references.

### Literal patterns

- `match` patterns accept all expression literal forms: `Bool`, fixed-width
  integers (including leading `-` folded into the literal), `Decimal`, `Utf8`
  strings, and `Bytes` literals.
- Literal patterns are contextually typed by the scrutinee type and follow the
  same range and shape rules as expression literals; mismatches and out-of-range
  literals are compile errors.
- Exhaustiveness remains compile-time and trap-free. A match on `Bool` with
  both `true` and `false` arms may be exhaustive; every other literal pattern
  (integer, `Decimal`, `Utf8`, `Bytes`) never closes exhaustiveness and needs a
  catch-all (`_`) or irrefutable arm.
- Guarded arms still do not count toward exhaustiveness. Alternatives via `|`
  are allowed with the existing same-bindings rule.
- Duplicate or redundant literal arms are compile errors. Range patterns are
  not added.
- Patterns lower through the same layers as existing patterns, with matching
  behavior in all five targets, the interpreter, and verifier evaluation.

### Comparison auto-propagation

- The numeric `Result<T, NumError>` auto-propagation rule extends to
  comparison operators `==`, `!=`, `<`, `<=`, `>`, `>=`.
- When any operand is `Result<T, NumError>`, operands are evaluated left to
  right, the first `Err` is returned directly, and otherwise operands are
  unwrapped and compared; the expression type is `Result<Bool, NumError>`.
- When all operands are plain values, comparisons keep returning `Bool`.
- `&&`, `||`, `!`, and `if` conditions remain `Bool`; callers consume the
  resulting `Result<Bool, NumError>` with `?` or `match`.
- This applies only to the existing `NumError` auto-propagation rule, not to
  arbitrary `Result<T, E>` values or user functions.

### Hex and base64 packages

- New explicit **Std package**s `hex` and `base64` expose `encode(Bytes) -> Utf8`
  and `decode(Utf8) -> Option<Bytes>`, requiring their Use declarations like
  other standard packages and supporting receiver sugar. `Bytes.encode()` and
  `Utf8.decode()` resolve to `hex` or `base64` only when exactly one of those
  packages is used in the current package (package aliases and item lists
  count); importing both is an ambiguity compile error and importing neither is
  a missing-use/no-method compile error, while explicit qualified calls remain.
- Hex encoding is lowercase; decoding accepts lowercase and uppercase hex
  digits. Empty input decodes to `Some(empty)`. Odd length, invalid characters,
  whitespace, and `0x`/`0X` prefixes decode to `None`.
- Base64 uses the standard RFC 4648 alphabet (`A-Za-z0-9+/`) and canonical
  padded output. Decoding is strict: correct padding is required, whitespace
  and URL-safe alphabet characters are rejected, and non-zero trailing padding
  bits are rejected; invalid input decodes to `None`. URL-safe and unpadded
  variants are not added in Wave 2.

### Option and Result combinators

- Add exactly five helpers with the existing `option` and `result` packages:
  `option.ok_or(o, err) -> Result<T, E>`,
  `option.filter(o, pred)` where `pred: (T) -> Bool`,
  `option.or_else(o, f)` where `f: () -> Option<T>`,
  `result.or_else(r, f)` where `f: (E) -> Result<T, F>`,
  and `result.unwrap_or_else(r, f)` where `f: (E) -> T`.
- `or_else` and `unwrap_or_else` take closures so the fallback is lazy;
  `ok_or` takes an eager error value. No `option.ok_or_else`, `result.filter`,
  or other combinators are added in Wave 2.

### Parse helpers

- Add contextual `utf8.parse(s) -> Option<T>` where `T` is any fixed-width
  integer type determined by context, and `utf8.parse_bool(s) -> Option<Bool>`.
- Keep existing `utf8.parse_int(s) -> Option<I64>` unchanged.
- All integer parsing trims ASCII whitespace (`space`, `tab`, `LF`, `CR`),
  accepts an optional sign, requires ASCII digits only, rejects underscores,
  and returns `None` on malformed or out-of-range input. Unsigned types accept
  optional `+` but reject `-` (including `-0`); signed types accept both signs.
- `parse_bool` trims ASCII whitespace and accepts only lowercase `true` or
  `false`; anything else is `None`.
- `utf8.parse_decimal` keeps its existing strict no-surrounding-whitespace
  contract.

### Expect predicates

- Add exactly `expect.some(Option<T>)`, `expect.none(Option<T>)`,
  `expect.ok(Result<T, E>)`, and `expect.err(Result<T, E>)`.
- They are valid only inside `test` bodies and fail with deterministic messages
  that include the observed value. No other `expect` predicates are added.
- Behavior is identical across all five target test runners and interpreter/test
  tooling.

### Host-only values in `lt call` and config overlays

- The pure interpreter value model and runtime gain `Decimal<S, W>`, `Bytes`,
  and `JsonNumber`, including checked Decimal arithmetic/rounding/conversions,
  `utf8.parse_decimal`, `decimal.*`, `bytes.*` (including endian helpers and
  conversions), `json.parse`/`stringify`/`pretty`/`number`, and built-in
  `Display`/`Eq`/`Ord`.
- The existing canonical JSON wire contract is unchanged for `--json` input and
  output (Decimal as canonical string, Bytes as byte-integer array, JsonNumber
  as its exact lexeme).
- Default (non-`--json`) `lt call` output uses the language structural Display
  format for host-only values once the interpreter can represent them, matching
  other value types.
- Function values and handles remain unsupported by `lt call`.
- Pure-LT config overlay validation stays in sync with the interpreter: the
  shared interpreter evaluates `Decimal`, `Bytes`, `JsonNumber`, `json`
  operations, `hex`/`base64`, and `utf8.parse_decimal`, while pre-evaluation
  validation continues to reject non-`std`/unavailable imports (for example
  `std.fs`, `std.net`, and `std.env`), `native` packages, and invalid
  `config`/`profile` overlay signatures/exports with file/line diagnostics. The
  supported config surface is documented.

### Verification harness expansion

- Verification helper support is driven from one shared catalog/status source
  rather than duplicated hardcoded method/arity lists.
- All portable Wave 1 helpers (`utf8.byte_len`, `utf8.utf16_len`, `utf8.find`,
  `utf8.lines`, `utf8.repeat`, `dict.empty`, `set.is_subset`,
  `set.is_superset`, `set.symmetric_difference`, `int.abs`, `expect.contains`)
  and portable Wave 2 helpers (the five `option`/`result` combinators,
  contextual `utf8.parse`, `utf8.parse_bool`, and `expect.some`/`none`/`ok`/`err`
  where applicable) are supported by the shared verifier IR interpreter and
  the five target harness generators, with equivalent semantics to runtimes.
- Host-only values and Bytes-dependent helpers (`Decimal`, `Bytes`,
  `JsonNumber`, `parse_decimal`, and `hex`/`base64` `encode`/`decode`) are
  supported in the shared verifier IR interpreter through the shared interpreter
  value model. Target-generated harnesses keep reporting explicit
  `unknown: unsupported-construct` for host-only constructs (including
  Bytes-dependent `hex`/`base64`) and any helper outside the supported fragment;
  no silent fallback or divergent semantics.
- Solver/evaluator handling of helpers remains explicit: expressible helpers
  are encoded, unsupported forms report explicit `unknown` reasons.

### Documentation and generated surface

- Specification, grammar, standard-library docs, CLI docs, guides, editor and
  playground examples affected by the new syntax, and `CHANGELOG.md` are
  updated.
- `GLOSSARY.md` records **Type alias**, and ADR-0011 records the transparent,
  erased type-alias decision.

## Testing Decisions

Good tests assert observable behavior at public seams, use independent expected
values from the specification or hand-worked literals, and avoid private helper
or AST-shape assertions. Existing tests that pin obsolete behavior are updated
only where the new contract changes.

Two approved seams are used:

1. **Language/CLI end-to-end (primary)** — `.lt` source through the `lt` binary
   (`check`, `fmt`, `build`, `test`, `run`, `call`, `api`, `verify`) and the
   five-target **Conformance** suite. This covers alias diagnostics/formatting
   and expansion in `lt api`, literal-pattern matching and exhaustiveness,
   comparison auto-propagation, new helper runtime behavior, `lt call`
   host-only arguments/results/Display/canonical JSON and config overlay
   validation, and `lt verify` helper support/unknown status.
2. **Rust public crate APIs (fast inner loop)** — `lt_syntax` parse/format public
   APIs, `lt_hir` check entry points, and `lt_interp` public value/codec APIs
   for host-only values and interpreter helper support.

Prior art: conformance suites for cross-target behavior, parser/formatter
integration tests, CLI integration tests for `lt call`, `lt api`, `lt fmt`, and
config overlays, and direct-seam tests for `lt-interp`. Every behavior change
follows red-green TDD at the agreed seam and leaves a regression test. Every
new helper has explicit interpreter and verification support status tested on
the relevant seam.

## Out of Scope

- The nine deferred roadmap items: portable Unicode case mapping for
  `utf8.lower`/`utf8.upper` (`uc1`), collection helper bucket (`cl1`), manual
  `equals`/`Ord` override (`krh1`), external schema codegen (`krh2`),
  `api abi` v2 (`krh3`), native provider ergonomics (`krh4`), multi-version
  dependency per source Phase 5 (`krh5`), thin executable/`main` (`krh6`), and
  verification completeness beyond the shared helper/host-only value sync
  (`krh7`).
- Earlier deferred items: list/tuple/parameter/assignment destructuring,
  `Map`/`Set` literals, relaxing inline comments, tooling polish buckets,
  stdlib-in-LT, cross-import per-package target validation, OS keychain,
  credential integration, and target expansion beyond five.
- Range patterns or other new pattern forms; literal patterns beyond the five
  literal kinds listed above.
- URL-safe or unpadded base64 variants; lenient hex prefixes/whitespace.
- Combinators beyond the five listed; `parse_int` API redesign; parse helpers
  beyond contextual fixed-width integers and `parse_bool`.
- `expect` predicates beyond `some`, `none`, `ok`, `err`.
- Function values or handles through `lt call`; generic function
  support in `lt call` (existing restriction remains).
- Host-only value support in the five target-generated verification harnesses,
  including Bytes-dependent `hex`/`base64` (they remain explicit `unknown` in
  Wave 2).
- Any IO, environment, or filesystem access in pure-LT config overlays.

## Further Notes

Wave 2 is tracked on the "Kekurangan sintaks LT" roadmap; its nine deferred
items were moved out of Wave 2 to deferred/backlog and the interactive
visualization was updated. Wave 1 lives on `tmp/wave-1-integration` and must be
merged into `main` before Wave 2 implementation begins on
`tmp/wave-2-integration`; the branch is rebased onto `main` after the Wave 1
merge. All work is delivered as one integration branch and one pull request.
