# Wave 0 — Spec, formatter, and build-config consistency

Status: ready-for-agent

## Problem Statement

The Lingua Tungga specification, grammar, guides, and implementation disagree in a
handful of places that are cheap to fix before feature work: the compiler accepts
inline comments that the formatter rejects, newline continuation rules differ from
the spec, `Unit` is described as a result type even though it is not a source type,
function types cannot spell array/optional suffixes that the checker and guides
describe, generic requirements look like declared bounds, the standalone-block
wording is ambiguous, a stale Rust closure note survives after the fix, and the
`[build] target` / `[build.packages]` manifest settings are implemented but
undocumented.

## Solution

Resolve each mismatch at its narrowest point: clarify docs where the spec is
descriptive, tighten the parser/lexer where the spec is already the intended
contract, and add the missing function-type suffix syntax. Add glossary terms for
the clarified domain language. Split the work into one docs-only change and three
small behavior changes, each tested at the approved public seams.

## User Stories

1. As an LT author, I want `lt check` to reject inline comments consistently with
   `lt fmt`, so that invalid source fails before formatting.
2. As an LT author, I want multiline `.` and `?` postfix chains to be valid
   according to the spec, so that readable chains pass `lt check`.
3. As an LT author, I want binding and assignment values to start on the same line
   as `::`, `:=`, or `=`, so that statement boundaries are unambiguous.
4. As an LT author, I want `Unit` described as an internal no-result representation
   rather than a source type, so that `-> Unit` and empty structs are not confused.
5. As an LT author writing an `api` contract, I want to spell array and optional
   thin function pointers directly (`((A) -> B)[N]` and `((A) -> B)?`), so that
   the grammar matches the checker and guides.
6. As an LT author, I want generic requirements explained as checker-enforced
   built-in traits rather than user-written bounds, so that I do not try to write
   `T: Eq` in a declaration.
7. As an LT author, I want the block rules stated without implying a standalone
   block statement exists, so that `x :: { ... }` is clearly illegal.
8. As an LT maintainer, I want the stale Rust mutable-capture closure note
   updated with the existing conformance evidence, so that the audit record
   matches the tree.
9. As an LT project author, I want `[build] target` and `[build.packages]`
   documented with their real validation and precedence rules, so that I can
   build several entry packages for different targets without reading the CLI
   source.
10. As an LT contributor, I want domain terms for built-in requirements, no-result
    procedures, and build entries in the glossary, so that specs and tests use one
    vocabulary.

## Implementation Decisions

- Inline comments: reject during lexing/parsing with the canonical rule message,
  so `lt check`, `lt build`, `lt test`, and `lt fmt` agree; update the formatter
  wording from "not supported yet" to the permanent rule.
- Newline continuation: the spec permits `.` and `?` postfix continuation at the
  start of a continuation line; binding/destructuring/assignment values must begin
  on the same line as their operator (`::`, `:=`, `=`).
- `Unit`: not a source type. Docs describe omitted results as no-result
  procedures/functions; design/backend notes mark `Unit` as the internal
  representation. The user-declared marker example uses `Marker :: struct {}`.
- Function types: parser and formatter accept grouped function-type suffixes:
  `((A) -> B)[N]` for an array and `((A) -> B)?` as `Option` sugar, which is legal
  only in `api` positions; outside `api`, the checker's existing diagnostic
  rejects an optional function type.
- Generics: no user-written bound syntax; `Eq`, `Ord`, and `Display` are built-in
  structural requirements enforced and propagated by the checker.
- Blocks: no standalone block statement; braces occur only as bodies of
  declarations/control-flow constructs.
- Rust closure note: close the already-fixed mutable-capture item with the
  existing conformance regression test; no code change.
- Build config docs describe the shipped behavior: `[build] target` is the default
  target for `lt build`, `lt test`, `lt api`, and `lt verify`; `[build.packages]`
  maps build entries (`<package>` or `<dependency>/<package>`, direct dependency
  only, never `std` or native packages) to targets. `lt build` with no entry builds
  all configured entries grouped by target; explicit `-t` wins, then the entry's
  configured target, then `[build] target`, then `ts`. Manifest parsing validates
  target names and key shape; `lt build` resolves package existence/direct
  dependency. `lt test`, `lt api`, and `lt verify` use only `[build] target`, not
  `[build.packages]`.
- Glossary adds **Built-in trait**, **No-result**, and **Build entry**; no new ADR.

## Testing Decisions

- Behavior tests use the primary approved seam: `.lt` source through the `lt` CLI
  (`lt check` for diagnostics/acceptance; `lt fmt` for comment rejection), asserting
  exit codes and diagnostics rather than internal parser shapes.
- Existing conformance test `audit_2026_12_rust_closures.lt` is the proof for the
  already-fixed Rust closure capture behavior.
- Documentation-only changes are verified with `python3 scripts/docs-check.py`.
- Existing lexer/formatter unit tests may be adjusted only when they pin obsolete
  behavior (for example an inline block comment used as skipped trivia).

## Out of Scope

- Adding literal patterns, type aliases, hex/bin/oct literals, build-time `lt check`
  validation for `[build.packages]` existence, or any Wave 1–3 item.
- Adding user-defined traits/bounds, standalone blocks, or changing `Unit` into a
  built-in type.
- Changing `lt test`/`lt api`/`lt verify` to honor `[build.packages]`.

## Further Notes

- The ruled decisions came from the Wave 0 grilling round; separate branches and
  commits are kept per theme: docs consistency, inline-comment enforcement,
  newline rules, and function-type suffixes.
- The repository standards require TDD red-green at an approved seam for each
  behavior change. Docs-only changes use the repository docs fast path.
