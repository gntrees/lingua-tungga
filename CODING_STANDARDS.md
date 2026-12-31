# Coding standards

Standards that require judgement during implementation and review. Mechanical
rules already enforced by tooling (`cargo fmt`, `clippy`, conformance scripts,
CI policy) are not repeated here; the local gate is `./scripts/check.sh` and the
full gate is `./scripts/check.sh --full` (see `README.md`).

## Test-driven development

Behaviour changes (new features, bug fixes, output or diagnostic changes) use
the red → green loop from the `tdd` skill: write one failing test at an agreed
public seam, make the smallest implementation that passes it, then move on.
Refactoring belongs to the review stage, not inside the red → green loop.

- **Vertical slices, not horizontal batches.** One seam, one test, one minimal
  implementation per cycle. Do not write all tests first and then all code.
- **Seams are agreed per feature** in the spec before tests are written. Prefer
  the highest existing seam; propose a new seam only when unavoidable.
- **Expected values are independent.** Use literals, worked examples, or the
  spec — never recompute the expected value with the same logic as the code.
- **No tautological tests** that pass by construction, and no snapshots as the
  only proof of behaviour.
- **No mocking of internal collaborators.** Mock only system boundaries
  (external network, git/HTTP, external services); do not mock project crates,
  emitters, or internal helpers.
- **Existing tests are grandfathered.** Do not rewrite the suite wholesale.
  When touching a test that only pins internal shape or emitted substrings, move
  it to a public-seam behaviour test if that is feasible.
- **PR evidence for behaviour changes.** State the **Approved seam** and the test
  path/name in the PR body. Review verifies the test would fail without the
  production change. A separate red commit is not required because PRs squash
  merge, and there is no automated TDD gate.
- **Audit fixes carry regression tests.** Every accepted `blocker` and `should`
  finding from a **Code audit** must leave a regression test at an **Approved
  seam** that fails before its fix; record the test in the audit row. `nit`
  findings do not require one.

### Approved seams for this repository

1. **Language and CLI end-to-end (primary).** `.lt` source plus the `lt` binary
   (`check`, `build`, `test`, `run`, `call`, `verify`, `api`, `add`, `vendor`).
   Assert observable results: diagnostics, exit codes, emitted files, manifests,
   and real host-toolchain compilation/execution with expected literal values.
   Semantics are proven by `tests/conformance/*.lt` through the host toolchains.
2. **Rust public crate APIs (fast inner loop).** `parse`/`format_file`,
   `check_entries`, `lower_program`, `emit_package`, and the other public crate
   entry points. Assert observable results (diagnostics, formatted text, emitted
   files, manifests), not private functions or internal AST/IR field shapes.
3. **Target contract surfaces.** Native packages, provider protocol, C ABI
   (`api abi`), handles, `lt call --target`, and other host contracts: invoke
   real host toolchains or fixtures and compile/run the emitted output. Prefer
   local fixtures for filesystem/git/network boundaries.

### Inner loop and gates

- **Inner loop:** one reference target (TypeScript) or a crate public API.
- **Before finishing a change:** run the touched emitter target(s) plus the
  five-target conformance and consumers (`./scripts/check.sh --full` or CI).
- **Docs/site/rules fast path:** changes whose paths are all under `docs/**`,
  `site/**`, `*.md`, or `.github/**` skip TDD, the local gate, and review; run
  `python3 scripts/docs-check.py` or `./scripts/docs-build.sh` when useful.
- **Pure refactor:** behaviour is unchanged, so existing tests are the guard;
  no new behaviour may be smuggled in.

## Review standards

Reviewers apply these judgement calls on top of the documented process:

- Changes preserve the five-target parity invariant: a feature that cannot be
  mapped to a target is a compile error, never a silent target difference.
- Generated output stays readable and passes host checkers; runtime/ABI details
  follow the relevant design note.
- Scope matches the spec/ticket; speculative abstraction, unused parameters, and
  dead compatibility shims are flagged.
- Tests prove external behaviour at a seam, cover the changed edge cases, and
  fail for the right reason; missing or weak tests are reported.
- Mechanical style is left to tooling; reviewers focus on correctness,
  contracts, regressions, security/privacy, and maintainability.
