# Wave 1 — Quick wins, helper parity, and parser/helper completeness

Status: ready-for-agent

## Problem Statement

Lingua Tungga has a backlog of small, low-risk language and standard-library
improvements that were identified in the "Kekurangan sintaks LT" audit. Several
are quick ergonomic wins (`|`/`^`/`&` precedence, hex/binary/octal literals,
trailing commas in Use item lists, `Bytes` literals, nested struct
destructuring, `Utf8` length helpers), while others expose real gaps in the
standard library: parsing and text helpers are inconsistent across the five
targets, some helpers are missing, and config overlays accept packages or
helpers that the pure interpreter cannot actually evaluate. These gaps create
five-target parity risk and make otherwise portable code fail or behave
differently depending on the target or tooling path.

## Solution

Close the accepted Wave 1 scope in vertical slices:

- Settle and implement the agreed syntax changes with canonical formatting and
  five-target conformance coverage.
- Add the selected standard-library helpers (`utf8.byte_len`,
  `utf8.utf16_len`, `utf8.find`, `utf8.lines`, `utf8.repeat`, `dict.empty`,
  set-subset/superset/symmetric-difference, `int.abs`, and
  `expect.contains`), each with an explicit interpreter/verification support
  status.
- Make existing helper contracts portable: define exact semantics for
  whitespace, casing, and indentation; fix the C/host divergences; align the
  verification harnesses; and reject unsupported helper/type usage in config
  overlays before evaluation instead of failing after type-checking.

Wave 1 deliberately excludes larger deferred work: full interpreter support for
host-only types (`Decimal`, `Bytes`, `JsonNumber`), tooling polish, embedded
LT-source stdlib, hex/base64 packages, extra collection/option/result
combinators, wider parse helpers, portable Unicode case mapping, and extra
`expect` predicates beyond `contains`.

## User Stories

1. As an LT author, I want `|`, `^`, and `&` to bind tighter than comparisons
   so that conditions such as `(a & mask) == expected` can be written without
   extra parentheses, matching the placement used by Rust and Go.
2. As an LT author, I want integer literals in hex, binary, and octal forms so
   that bit masks and protocol constants are readable.
3. As an LT author, I want the formatter to preserve my chosen integer-literal
   radix and emit generated targets with normalized numeric values, so that
   source intent stays visible without changing target behavior.
4. As an LT author, I want trailing commas in `use { ... }` item lists just as
   in `expose { ... }`, so that long, multiline lists are easy to edit.
5. As an LT author, I want a `b"..."` literal for `Bytes` so that binary data
   and protocol constants can be written directly instead of calling
   `bytes.from_*` helpers.
6. As an LT author, I want `Bytes` literals to support ASCII text and `\xHH`
   escapes while rejecting ambiguous Unicode escapes, so that arbitrary byte
   values are expressible with one clear rule.
7. As an LT author, I want nested struct destructuring using the same shape as
   nested struct match patterns, so that nested product values can be unpacked
   in one declaration.
8. As an LT author, I want nested destructuring to evaluate its source exactly
   once, preserve immutable/mutable binding modes, and diagnose duplicate or
   missing fields, so that desugaring has no observable surprises.
9. As an LT author, I want `utf8.byte_len` and `utf8.utf16_len` helpers so that
   I can measure encoded size without manually converting to bytes or UTF-16.
10. As an LT author, I want `utf8.find`, `utf8.lines`, and `utf8.repeat` so that
    common text searches, line splitting, and repetition are available in the
    `utf8` Std package instead of ad-hoc loops.
11. As an LT author, I want `dict.empty()` so that empty dictionaries have the
    same constructor style as `map.empty()`, `set.empty()`, and `bytes.empty()`.
12. As an LT author, I want `set.is_subset`, `set.is_superset`, and
    `set.symmetric_difference` so that set algebra is complete for common
    comparisons and symmetric differences.
13. As an LT author, I want `int.abs` for every fixed-width integer type so
    that absolute values use checked arithmetic consistently with Decimal.
14. As an LT test author, I want `expect.contains` for common containers and
    text so that test failures report a missing value without extra match
    boilerplate.
15. As an LT author, I want `utf8.trim` and `utf8.parse_int` to trim the same
    explicit ASCII whitespace set on every target, so that parsing and trimming
    do not depend on host Unicode whitespace tables.
16. As an LT author, I want `utf8.parse_decimal` to remain strict about
    surrounding whitespace and explicitly documented, so that exact numeric
    parsing is deterministic.
17. As an LT author, I want `utf8.lower` and `utf8.upper` to perform the same
    ASCII-only case mapping on every target for now, so that five-target parity
    is preserved until a portable Unicode case-mapping design exists.
18. As an LT author, I want `utf8.trim_indent` to use one canonical Unicode
    whitespace rule across runtimes and verification harnesses, so that
    multiline templates are dedented identically everywhere.
19. As an LT author, I want standard-library helper behavior tested with edge
    cases (NUL, non-ASCII digits, signs, overflow, Unicode whitespace) across all
    five targets so that parity regressions are caught immediately.
20. As an LT author, I want new helpers to have an explicit interpreter and
    verification-harness support status, so that tooling never silently behaves
    differently from the host targets.
21. As a project maintainer using pure-LT config overlays, I want configs that
    use interpreter-unsupported types or helpers to be rejected before
    evaluation with clear file/line diagnostics, so that passing config
    validation guarantees deterministic execution.
22. As a language designer, I want the portable-helper trade-offs recorded in an
    ADR and the specification/grammar updated, so that future readers understand
    why host Unicode behavior was not inherited.
23. As an LT contributor, I want the selected helpers, syntax forms, and
    precedence documented in the specification, grammar, standard-library docs,
    and changelog, so that the published surface matches the implementation.

## Implementation Decisions

### Operator precedence

The expression precedence order from lowest to highest becomes: `||`, `&&`,
`== !=`, `< <= > >=`, `|`, `^`, `&`, `<< >>`, `+ -`, `* / %`, unary, postfix.
Bitwise operators move above comparisons while remaining below shifts; the
existing equality-versus-relational split is kept. The parser, formatter
precedence rendering, grammar, specification, and tests all use the same table.
Match-arm `|` disambiguation is unchanged.

### Integer literal radices

Integer literals accept lowercase prefixes `0x`, `0b`, and `0o`. Hex digits are
case-insensitive; octal accepts `0-7`; binary accepts `0-1`. Underscores are
allowed only between digits (not immediately after the prefix or at the end).
A prefix with no digits or an invalid digit is a lexer error. No leading-zero
octal syntax, no exponent, and no fractional form are added. Leading `-` folding,
contextual fixed-width typing, range checks, and arithmetic result semantics are
identical to decimal integer literals. A shared literal parser keeps the
checker, IR lowering, interpreter, and verifier consistent. The formatter
preserves the source spelling; emitters normalize to the numeric value in
generated targets.

### Trailing comma in Use item lists

The item list in a Use declaration accepts one trailing comma, matching the
Exposure item list. Exposure audience lists and comma-separated Use specs keep
their existing comma rules. The formatter still emits one Use declaration per
line and omits redundant trailing commas in canonical output. Comments inside
Use/Exposure lists remain rejected.

### Bytes literal

A new core literal `b"..."` produces `Bytes` without requiring a Use
declaration. No `Ascii` literal is added. The content allows printable ASCII
characters and the escapes `\\`, `\"`, `\n`, `\r`, `\t`, and `\xHH`; raw
non-ASCII characters, `\u{...}`, and other escapes are rejected. Arbitrary bytes
are expressible with `\xHH`. The formatter emits a canonical, idempotent form:
printable ASCII is kept, standard escapes represent control characters, and
other bytes use lowercase `\xhh`. The literal lowers through the IR and maps to
the existing `Bytes` runtime representation on all five targets; existing
equality, ordering, and Display behavior is unchanged.

### Nested struct destructuring

Statement destructuring mirrors match struct patterns and supports explicit
nested type paths recursively, for example
`Outer { inner: Inner { x as ox }, y } :: v` and its mutable `:=` form. The
nested type path is required (`field: TypePath { ... }`); aliases via `as` are
allowed only on leaf bindings, and shorthand fields remain supported. The source
expression is evaluated exactly once through a temporary binding in lowering.
All nested fields are struct fields and therefore irrefutable. Missing fields,
type mismatches, duplicate fields, and duplicate local bindings are diagnosed.
The mutable form makes every leaf binding mutable. List/tuple/parameter/
assignment destructuring remains out of scope.

### Utf8 length helpers

`utf8.byte_len(Utf8) -> U64` counts UTF-8 bytes, and
`utf8.utf16_len(Utf8) -> U64` counts UTF-16 code units (an astral scalar counts
as two). Both support receiver sugar and require the `utf8` Std package like
other `utf8` helpers. U+0000 counts as one byte/code unit. No `str` package or
type is reintroduced. They are implemented in the interpreter and target
runtimes, with verification-harness support updated or explicitly documented.

### Helper parity contract

Portable helper semantics are fixed as follows and must match across all five
targets, the interpreter, and verification harnesses:

- `utf8.trim` and `utf8.parse_int` trim only ASCII whitespace: space, tab, LF,
  and CR.
- `utf8.parse_int` accepts an optional leading `+`/`-`, ASCII digits only, no
  underscores, and returns `Option<I64>` (`None` when empty, malformed, or out
  of range). Leading zeros and `-0` are valid.
- `utf8.parse_decimal` accepts no surrounding whitespace and keeps its existing
  documented grammar: optional sign, digits, optional fraction, optional
  exponent, no underscores, exact representation at the contextual
  `Decimal<S, W>`, no silent rounding.
- `utf8.lower` and `utf8.upper` perform ASCII-only mapping (A-Z/a-z) and leave
  non-ASCII scalar values unchanged.
- `utf8.trim_indent` uses Unicode White_Space: split on LF, drop one leading
  empty first line, drop trailing whitespace-only lines, compute the minimum
  leading White_Space scalar count across remaining non-blank lines, and remove
  that many leading scalar values from every remaining line (including
  whitespace-only lines). Trailing spaces on content lines are preserved.
- `parse_decimal` remains explicitly unsupported in the pure interpreter and
  verification value model until host-only value support is designed; config
  overlays reject it statically.

Verification harnesses must not keep divergent copies of these semantics; their
target-side helper implementations and whitelist metadata are updated together.
The portable trade-off is recorded in ADR-0010.

### Selected helper additions

- `utf8.find(s, needle) -> Option<U64>` returns the first scalar-value index of
  `needle`; an empty needle returns `Some(0)` and not-found returns `None`.
- `utf8.lines(s) -> List<Utf8>` splits on LF, strips one trailing CR per line,
  drops the final empty element when the input ends with LF, and returns an
  empty list for empty input.
- `utf8.repeat(s, n: U64) -> Utf8` repeats `s` `n` times; `n = 0` gives empty.
- `dict.empty() -> Dict<V>` has its element type inferred from context.
- `set.is_subset(a, b) -> Bool`, `set.is_superset(a, b) -> Bool`, and
  `set.symmetric_difference(a, b) -> Set<T>`.
- `int.abs(x)` accepts every fixed-width integer type `T` and returns
  `Result<T, NumError>`; unsigned values return `Ok(x)`, while a signed minimum
  returns `Err(Overflow)`.
- `expect.contains(haystack, needle)` is valid only in test bodies and returns
  no result. It supports `List<T>` with `Eq`, `Utf8` substring search, `Map`
  and `Dict` key presence, and `Set` membership, failing with a deterministic
  message that includes the missing value.

Each new helper is registered in the Std catalog, type-checked, lowered, emitted
on all five targets, given conformance tests, and given an explicit interpreter
and verification-harness support status.

### Config overlay preflight

Before evaluating a Config overlay or profile overlay, the toolchain validates
that the source only uses types and helpers supported by the pure interpreter.
Use of unsupported operations or types — `Decimal`, `Bytes`, `JsonNumber`,
JSON/Decimal/Bytes packages and operations, and `utf8.parse_decimal` — produces
a clear file/line diagnostic before evaluation. File/uses validation and
interpreter capability are kept in sync so any accepted config can actually be
evaluated. No config-specific constructors or helper functions are added in
Wave 1. The supported pure-LT config surface is documented.

### Documentation and generated surface

The specification, grammar, standard-library docs, guides, editor/playground
corpus where examples are affected, and `CHANGELOG.md` are updated for the new
syntax and helpers. ADR-0010 records the portable helper contract decision.

## Testing Decisions

Good tests assert observable behavior at public seams, use independent expected
values from the specification or hand-worked literals, and avoid private helper
or AST-shape assertions. Existing tests that pin obsolete host-specific helper
behavior are updated only where the canonical contract changes.

Two approved seams are used:

1. **Language/CLI end-to-end (primary)** — `.lt` source through the `lt` binary
   (`check`, `fmt`, `build`, `test`, `run`, `call`) and the five-target
   **Conformance** suite. This covers parser diagnostics/acceptance, formatter
   idempotence and canonical output, helper runtime behavior on all five
   targets, `expect.contains` test failures, and config-overlay validation. It
   is the proof of five-target parity; it does not inspect internal AST or IR
   shapes.
2. **Rust public crate APIs (fast inner loop)** — `lt_syntax` parse/format
   public APIs for precedence, literal, destructuring, and trailing-comma
   round-trips; `lt_hir` check entry points for type/diagnostic behavior; and
   `lt_interp` public APIs for interpreter helper support and explicit
   unsupported diagnostics. This does not replace conformance runtime coverage.

Prior art: `tests/conformance/*.lt` for cross-target behavior, parser/formatter
integration tests in `lt-syntax`, CLI integration tests for config overlays and
`lt fmt`/`lt check`, and direct-seam tests for `lt-interp`. Every behavior
change follows red-green TDD at the agreed seam and leaves a regression test.

## Out of Scope

- Full interpreter/`lt-verify` support for host-only types (`Decimal`, `Bytes`,
  `JsonNumber`) and `lt call` host-only codec work (#16).
- Tooling polish: `lt doc`, linter, broader LSP code actions, `lt call` output
  polish (#17).
- Reimplementing standard-library packages in embedded LT source (#20).
- New `hex`/`base64` Std packages.
- Additional `option`/`result` combinators and broader collection helpers not
  listed above.
- Wider integer parsing helpers (other fixed widths/unsigned, `parse_bool`) and
  `parse_int` API redesign.
- Portable Unicode case mapping for `utf8.lower`/`utf8.upper`.
- Extra `expect` predicates beyond `contains`.
- Match literal patterns, type aliases, list/tuple/parameter/assignment
  destructuring, and other Wave 2/3 syntax items.
- New config-specific helper constructors or interpreter support for previously
  unsupported std packages.

## Further Notes

Deferred items are recorded in the "Kekurangan sintaks LT" roadmap thread:
host-only interpreter support, tooling polish, stdlib-in-LT, `hex`/`base64`,
additional option/result and collection helpers, wider parse helpers, portable
Unicode case mapping, broader verification-harness helper support, and extra
`expect` predicates. Wave 1 builds on the completed Wave 0 integration branch;
Wave 1 integration and item branches are kept separate from Wave 0 history.
