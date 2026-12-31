# Exposure, Use, and RHS contract modifiers (v6)

Status: ready-for-agent
ADRs: `docs/adr/0009-exposure-use-syntax-v6.md`

## Problem Statement

Lingua Tungga's declaration surface puts visibility and contract keywords before the
declared name: `export api abi Name :: ...`. The language calls this syntax name-first,
but variable, type, and procedure names are visually pushed behind modifiers, and there
is no way to see a **Package**'s exposed surface in one place or to expose an item to a
specific **Package** audience.

Visibility is also limited to a single boolean per declaration: an item is either
private to its **Package** or visible to every importing **Package**. There is no
qualified **Exposure** comparable to Java module qualified exports, no single source of
truth for a **Package**'s public surface, and re-export is written inline inside import
item lists, mixing dependency binding with visibility.

Separately, the keywords `import` and `export` are long and do not clearly express the
language's visibility model; `export` suggests ownership transfer even though a
**Re-exposure** preserves the **Originating package** and nominal identity.

## Solution

Adopt a breaking v6 syntax cut with name-first declarations and centralized visibility:

- Contract modifiers move to the right-hand side of `::`:
  `Name [<Generics>] :: api [abi] <RHS>`, retaining `api(convert)`/`api(trap)`.
- A **Package** ends with one or more `expose` clauses:
  `expose { Name, ... }` for **Public exposure** and
  `expose { Name, ... } to billing, wallet/audit` for **Qualified exposure** to listed
  **Audience** **Package**s. Exposure is the single source of truth for LT visibility,
  including **Re-exposure** of imported local bindings.
- **Exposure** is a visibility model, not ownership. A **Re-exposure** keeps the
  **Originating package** and nominal identity and may not widen the **Effective
  audience**; qualified visibility is enforced by the LT checker, not host artifacts.
- `use` replaces `import` as the dependency-binding keyword while keeping the existing
  source-first import structure: `spec, spec :: use ["key"]`.
- `expose`, `use`, `api`, and `abi` are active keywords; `to` is contextual only in
  exposure clauses; `from` remains an ordinary identifier; `import` and `export` are
  freed as ordinary identifiers with migration diagnostics and no dual grammar or
  auto-migrator.

## User Stories

1. As an author, I want to write `Price :: api struct` so that the declared name is the
   first token of every package item.
2. As an author, I want to write `lookup :: api abi (...)` so that C ABI declarations are
   also name-first.
3. As an author, I want `api` to precede `abi` (`api abi`, never `abi api`) so that
   canonical order and diagnostics remain unambiguous.
4. As an author, I want `parse :: api(convert) (...)` and `parse :: api(trap) (...)` so
   that per-procedure boundary modes survive the syntax move.
5. As an author, I want `api` to remain valid on structs, enums, handles, procedures,
   refinements, and verification models, and invalid on bindings, tests, and imports, so
   that contract rules stay unchanged.
6. As an author, I want `api`/`abi` to stay orthogonal to exposure, so that an `api`
   declaration can remain LT-private and an exposed declaration can remain LT-only.
7. As an author, I want all `expose` clauses to appear after all non-exposure items at the
   end of a **Package**, so that the exposed surface is contiguous and easy to inspect.
8. As an author, I want `expose { Price, format }` to mean **Public exposure**, visible to
   any importing **Package**.
9. As an author, I want `expose { Price, format } to billing` to mean **Qualified
   Exposure** visible only to the listed **Audience** **Package**.
10. As an author, I want a single clause to list several audiences (`to billing, audit`),
    so that repeated clauses for one item are unnecessary.
11. As an author, I want same-dependency audiences written as `billing` and
    cross-dependency audiences written as `wallet/audit`, so that package identity is
    explicit without quotes.
12. As an author, I want exposure clauses to use braces so lists, multiline formatting,
    trailing commas, and the optional `to` clause are unambiguous.
13. As an author, I want no wildcard exposure and no `as` alias in an exposure list, so
    that every exposed item is explicit and aliases happen only at `use`.
14. As an author, I want an empty exposure list, empty `to` list, duplicate item, duplicate
    audience, and exposure to the containing **Package** itself to be compile errors.
15. As an author, I want every exposed name to appear at most once across all exposure
    clauses in a **Package**, so that its audience is unambiguous.
16. As an author, I want tests and package qualifiers to remain non-exposable, while all
    other value-bearing items that can currently be exported remain exposable.
17. As an author, I want imported local bindings (including aliases) to be exposable for
    **Re-exposure**, so that facade **Package**s work through the same exposure block.
18. As an author, I want **Re-exposure** to preserve the **Originating package** and
    nominal identity, so that consumers see the same type rather than a copy.
19. As an author, I want **Re-exposure** to be allowed only when every destination is in
    the declaration's **Effective audience**, so that qualified **Exposure** cannot be
    widened by an intermediary.
20. As an author, I want public **Exposure** to have every **Package** in its **Effective
    audience**, so that re-exposure of public items is unrestricted.
21. As an author, I want audience references to be symbolic and not require importing or
    loading the target **Package** at declaration time, so that libraries can name future
    consumers without reverse dependencies.
22. As an author, I want qualified **Exposure** enforced only by the LT checker, with host
    symbols still emitted host-visible for allowed consumers, so that the five-target
    output remains usable and the rule is not misrepresented as host security.
23. As an author, I want `use` to replace `import` in the existing source-first structure:
    `util :: use`, `post { Post } :: use "blog"`, `money as cash { Price as P } :: use
    "wallet"`, and `list, map :: use "std"`.
24. As an author, I want `use` declarations to remain inside the **Package** before the
    first non-use item, sharing one dependency key per declaration and rejecting unused
    bindings exactly as before.
25. As an author, I want per-item `export` inside use item lists to be removed, so that
    **Re-exposure** is declared only by the exposure block.
26. As an author, I want `use` to be an active keyword and `from` to remain an ordinary
    identifier, preserving the freed-keyword behavior for fields, parameters, `.from`,
    and user identifiers.
27. As an author, I want `to` to be contextual only in exposure clauses, so that it
    remains usable as an identifier elsewhere.
28. As an author, I want `import` and `export` freed as ordinary identifiers, with
    targeted diagnostics for old syntax, so that removed keywords do not stay reserved
    forever.
29. As an author, I want old v5 syntax to be rejected with actionable diagnostics naming
    the v6 form, with no dual grammar and no auto-migrator.
30. As an author, I want `lt fmt` to produce a canonical exposure layout: public clause
    first, qualified clauses sorted by audience, items sorted alphabetically inside each
    clause, standard multiline/trailing-comma behavior, and idempotent output.
31. As an author, I want comments inside exposure item/audience lists rejected, while
    comments before an exposure clause or before the closing brace remain allowed.
32. As a maintainer, I want `lt migrate` (the existing v3 path/URL migration) to render
    v6 `use` syntax so that its output is not stale.
33. As a maintainer, I want the specification, grammar, guide/docs, README examples,
    playground corpus, editor grammars, and conformance corpus updated to v6 so that
    every surface describes the same language.
34. As a maintainer, I want the parser, formatter, AST/HIR/IR, checker, emitters, LSP, and
    playground consumers updated consistently so that visibility is derived from the
    exposure list and contract modifiers from RHS positions.
35. As a maintainer, I want existing boundary, handle, ABI, native package, and
    five-target parity behavior preserved while migrating syntax, so that this change is
    a syntax and visibility-model cut rather than a semantic redesign.
36. As a maintainer, I want the breaking change recorded in the changelog and spec status,
    so that v6 expectations are explicit before 1.0.

## Implementation Decisions

- **Contract modifier placement:** declaration grammar becomes
  `Name [<Generics>] :: api [abi] <RHS>`. Both `api` and `abi` move to the right of `::`;
  `api` must precede `abi`; `api(convert)`/`api(trap)` remain procedure-only; modifiers
  are never written after a body or expression. This applies to declarations that accept
  `api`, including refinements and verification models.
- **Exposure block:** each `package { ... }` and `native { ... }` may end with one or more
  `expose` clauses containing a braced item list and an optional `to` audience list.
  `expose { ... }` is public; `expose { ... } to ...` is qualified. All exposure clauses
  must follow all non-exposure items.
- **Exposure syntax details:** audience references are same-dependency package names or
  `dependency/package` for cross-dependency references; items are local identifiers
  only; aliases are not allowed; wildcards are not allowed; empty lists are errors.
  Comments are rejected inside item/audience lists. `to` is contextual only there.
- **Exposure uniqueness and ordering:** every exposed name appears at most once across
  all clauses; duplicate names, duplicate audiences, self-audience, and empty `to` lists
  are compile errors. Canonical formatting places public exposure first, then qualified
  clauses sorted by audience, with items alphabetized within each clause.
- **Single source of truth:** inline declaration prefix `export` and per-item import
  `export` are removed. Exposure clauses determine LT visibility for declared and
  imported local bindings; tests and package qualifiers cannot be exposed.
- **Visibility model:** private is the implicit default; public and qualified exposures
  are the two explicit levels. Qualified **Exposure** is non-transitive unless the
  destination is in the original declaration's **Effective audience**. Re-exposure
  provenance follows the **Originating package**; public exposure has every **Package**
  as effective audience. Audience validation is symbolic and does not require loading or
  importing the target **Package**.
- **Enforcement boundary:** the LT checker enforces exposure; host emission still emits
  exposed symbols host-visible so allowed consumer **Package**s can import them.
  Qualified **Exposure** is not a host security/ABI boundary; `api` remains the host
  contract.
- **Use declarations:** replace only the keyword `import` with `use`, preserving
  source-first declaration order, `as` aliases, comma multi-import, item lists, trailing
  dependency key strings, same-dependency default, unused-binding errors, collision
  rules, and cycle rejection. `use` is an active keyword.
- **Keyword lifecycle:** `expose`, `use`, `api`, and `abi` are active keywords; `to` is
  contextual; `from` remains an ordinary identifier. `import` and `export` become
  ordinary identifiers. Old syntax forms are rejected with targeted migration
  diagnostics; there is no dual grammar and no auto-migrator.
- **Migration tool:** the existing v3 path/URL migration path emits v6 `use` syntax;
  no new v5-to-v6 auto-migrator is added.
- **Versioning and docs:** this is a breaking v6 syntax cut; update language
  specification, formal grammar, guide/docs, README examples, changelog, playground
  corpus, editor grammars, and conformance corpus. Keep `api` boundary semantics, ABI
  rules, handle rules, native package rules, and five-target parity unchanged.
- **Impacted modules:** syntax/lexer/parser/formatter/AST, HIR loader/checker/import
  model, IR/lowering, all emitters, CLI commands including migrate/LSP, playground
  corpus export, and editor grammar assets.

## Testing Decisions

- **Primary seam:** `lt` CLI end-to-end. New behavior tests assert observable
  diagnostics, exit codes, formatted files, and build/test outcomes through `lt check`,
  `lt fmt`/`lt fmt --check`, `lt build`, and `lt test`. No new test seam is introduced.
- **Regression/parity suite:** existing five-target **Conformance** through the full
  gate proves that syntax migration preserves target behavior and expected literal
  values.
- **Good tests:** test external behavior only (accepted/rejected source, diagnostic
  content, canonical formatted text, emitted result), use independent literal expected
  values, avoid internal AST/IR field assertions, and avoid snapshots as the only proof.
- **Coverage focus:** RHS `api`/`abi` placement and invalid combinations; exposure
  block placement/braces/sorting/idempotence; all exposure edge-case diagnostics;
  public vs qualified visibility; cross-dependency `dependency/package` audiences;
  re-exposure no-widening and provenance; orthogonality with `api`/`abi`; `use` import
  behavior unchanged; old-syntax migration diagnostics; freed `import`/`export`
  identifiers; `from` identifier preservation; and `lt migrate` output.
- **Prior art:** existing CLI parser/formatter/visibility tests, current conformance
  suites, and existing API/manifest tests for contract and boundary behavior.

## Out of Scope

- Automatic migration of v5 source files to v6 (`lt migrate` only keeps the existing v3
  migration path and emits v6 syntax).
- Dual grammar, compatibility flags, or aliases for old `export`/`import` syntax.
- Host-level enforcement of qualified **Exposure** or per-importer visibility in
  generated TypeScript/Python/Go/C/Rust artifacts.
- Transferring ownership of declarations across **Package**s or changing nominal type
  identity rules.
- Alias syntax in exposure lists, wildcard exposure, dependency-level audiences, or
  audience references that must be resolved/loaded at declaration time.
- Changing `api` contract semantics, boundary conversion rules, `api abi` layout, or
  native package/provider behavior beyond syntax placement.
- Releasing a specific version or opening a PR as part of this spec.

## Further Notes

- Vocabulary follows `GLOSSARY.md`: **Exposure**, **Public exposure**, **Qualified
  exposure**, **Re-exposure**, **Audience**, **Effective audience**, **Originating
  package**, **Use declaration**, **Api**, **Boundary mode**, **Package**.
- ADR: `docs/adr/0009-exposure-use-syntax-v6.md`.
- Existing tests and corpus using v5 syntax will be migrated as part of the v6 cut; this
  is expected churn, not compatibility behavior.
