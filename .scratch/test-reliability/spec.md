# Test reliability and audit program

Status: ready-for-agent
ADR: `docs/adr/0006-incremental-audit-and-tdd-for-change.md`

## Problem Statement

Lingua Tungga already has a substantial test suite, five-target **Conformance**, and a
**Code audit** program, but the repository still cannot honestly claim its tests are
reliable and represent the project:

- post-0.18.0 features (import v5, explicit std packages, native packages, and `api
  abi`) made the last audit pass stale for the core compiler, emitters, CLI, and
  packaging units;
- two workspace crates, `lt-interp` and `lt-verify`, are outside the audit roster;
- some front-end and IR tests assert internal shapes, golden snapshots are sometimes
  treated as behaviour proof, and `lt-interp` and `lt-wasm` have thin direct seam
  coverage;
- the team wants the confidence benefits of TDD without the risk of rewriting a
  working five-target compiler TDD-first.

## Solution

Run an incremental reliability program instead of a rewrite. Keep the existing code,
tests, and conformance corpus. Extend the **Code audit** roster to all 14 crates in
risk order, require every accepted `blocker`/`should` finding to leave a regression
test at an **Approved seam**, add targeted seam suites for `lt-interp` and `lt-wasm`,
migrate structure-coupled tests when touched, and enforce TDD with lightweight review
evidence for every behaviour change. Finish only when the audit is current, findings
are pinned by tests, and the full gate and five-target **Conformance** are green.

## User Stories

1. As a compiler maintainer, I want all 14 crate units audited against the current
   post-0.18.0 tree, so that stale audit history cannot hide latent bugs.
2. As a compiler maintainer, I want every accepted `blocker` and `should` finding
   proven by a regression test at an **Approved seam**, so that a fixed bug cannot
   silently return.
3. As a compiler maintainer, I want audit reports to stay read-only and fixes to be
   ordinary reviewed changes, so that investigation and repair remain traceable.
4. As a reviewer, I want each audit fix to identify its seam and regression test, so
   that I can check the test would fail without the production change.
5. As a contributor, I want a clear 14-unit audit order, so that the riskiest layers
   are examined first and work can be scheduled predictably.
6. As a contributor adding a feature or fixing a bug, I want to write one failing test
   at a pre-agreed **Approved seam** before implementation, so that behaviour drives
   the code rather than the reverse.
7. As a contributor, I want the existing test suite grandfathered, so that I only
   migrate a structure-coupled test when I touch it instead of rewriting tests
   wholesale.
8. As a contributor, I want `lt-interp` to have a direct public-seam suite, so that
   its shared runtime and `lt call --target` behaviour are represented without relying
   only on crate-internal tests or CLI indirect coverage.
9. As a contributor, I want `lt-wasm` to have a public-seam test beyond its internal
   unit tests, so that browser-facing behaviour is protected at its contract.
10. As a project user, I want **Conformance** to remain the primary oracle for
    observable language behaviour across all five **Targets**, so that passing tests
    mean identical expected values on every target.
11. As a project user, I want golden snapshots to stay regression aids rather than
    the only proof of behaviour, so that test updates do not mask semantic changes.
12. As a release maintainer, I want the program's exit criteria to require a green
    full gate, zero open `blocker`/`should` findings, and no repeated audit findings,
    so that "tests are reliable" is verifiable rather than a slogan.
13. As a future maintainer, I want the decision against a TDD-first rewrite recorded
    in an ADR, so that the trade-off and its alternatives remain visible.
14. As a future agent, I want the audit and review rules updated in repository
    documentation, so that the new standard is enforced through existing workflows
    without adding a new CI gate.
15. As a maintainer of a problematic component, I want incremental replacement by
    exception with characterization tests and strangler-style rollout, so that a
    local rewrite remains possible without a repo-wide big bang.
16. As a contributor, I want test-quality expectations stated as behaviour and
    structure-insensitivity rather than a numeric coverage target, so that effort
    goes to meaningful oracles instead of coverage chasing.

## Implementation Decisions

- Keep the current codebase and test suite. Do not perform a repo-wide TDD rewrite.
  A component rewrite is allowed only by exception, after characterization tests pin
  its observable contract and the replacement lands incrementally while the system
  stays green and releasable.
- The **Code audit** roster is all 14 workspace crates in this risk order: `lt-hir`,
  `lt-ir`, `lt-interp`, `lt-emit-go`, `lt-emit-py`, `lt-emit-ts`, `lt-cli`, `lt-pkg`,
  `lt-syntax`, `lt-playground`, `lt-wasm`, `lt-emit-c`, `lt-emit-rs`, `lt-verify`.
  Runtime code consumed as target contracts is covered by its owning emitter unit.
- Audit sessions remain read-only and run one unit per session after the unit's
  checks are green. The audit report is recorded separately from code review.
- Every accepted `blocker` and `should` finding requires a regression test at an
  **Approved seam** that fails before the fix. Its name/path is recorded with the
  finding. `nit` findings do not require a regression test.
- Fixes are grouped one PR per audit unit with one commit and regression test per
  finding; an urgent `blocker` may ship in its own PR first.
- The three **Approved seams** remain: (1) `.lt` source plus the `lt` CLI and
  five-target **Conformance**; (2) Rust public crate APIs; (3) target contract
  surfaces (native packages, provider protocol, C ABI, handles, and `lt call`).
  Prefer the highest existing seam and avoid new seams.
- Tests assert observable behaviour through public interfaces, use independent
  expected values from literals, worked examples, or the specification, mock only
  system boundaries, and never use internal collaborators or snapshots as the only
  proof. Structure-insensitive tests are preferred; existing structure-coupled tests
  migrate when touched.
- Behaviour changes follow vertical slices: one seam, one failing test, one minimal
  implementation per cycle, with refactoring handled in review rather than inside the
  red-green loop.
- Behaviour-change PRs state the **Approved seam** and test path/name in the PR body.
  Review verifies the test would fail without the production change. No new CI gate
  or separate red-commit requirement is introduced because PRs squash-merge.
- Add targeted public-seam coverage for `lt-interp` (including `lt call --target`
  parity) and `lt-wasm`; other structure-coupled or golden-only areas migrate on
  touch.
- Update the audit documentation with the 14-unit roster and the regression-test rule,
  and update the TDD/review documentation or PR template with the lightweight
  evidence line. Do not create a new automated TDD gate.
- No numeric coverage target; optional mutation or fault spot-checks are diagnostic
  signals per audit unit, not gates.
- Program completion requires: all 14 units current; zero open `blocker`/`should`
  (or declined with evidence); every fix has a named seam regression test; targeted
  `lt-interp` and `lt-wasm` seam suites exist; the full gate and five-target
  **Conformance** pass; no audit finding repeats a previously fixed bug; process docs
  are updated.

## Testing Decisions

Good tests verify observable external behaviour through public interfaces, remain
insensitive to internal structure changes, fail for the right reason before the
implementation, and use independent expected values. Mocks are limited to system
boundaries; project crates and internal helpers are never mocked. Snapshot/golden
output is a regression aid, not behaviour proof.

Seams under test, in preference order:

1. **Language and CLI end to end (primary):** `.lt` source plus the `lt` binary
   (`check`, `build`, `test`, `run`, `call`, `verify`, `api`, `add`, `vendor`) and
   five-target **Conformance** executed with real host toolchains.
2. **Rust public crate APIs (fast inner loop):** public entry points for parsing,
   checking, lowering, emitting, packaging, and interpreting; assert diagnostics,
   formatted text, emitted files, manifests, and other observable results.
3. **Target contract surfaces:** native package/provider protocol, C ABI, handles,
   and `lt call` host runners; compile and execute emitted output with real tools or
   local fixtures at boundaries.

Prior art in the repository: `tests/conformance/*.lt` for cross-target observable
behaviour, `lt-cli` integration tests for CLI outcomes, emitter regression tests that
compile and execute generated code, and public crate API tests. Structure-coupled
lexer/parser/AST/IR tests and golden snapshots are grandfathered and migrate when
touched.

Modules covered: all 14 workspace crates plus the target runtime files owned by the
emitters. New direct seam suites are required for `lt-interp` and `lt-wasm`; all other
units are exercised through the existing seams while their audits run.

## Out of Scope

- Rewriting the compiler, emitters, or test suite TDD-first.
- Adding `editors/`, `site/`, `bench/`, or `spikes/` to the code-audit roster; they
  remain covered by their own checks when touched.
- New CI gates, coverage thresholds, or required red-commit evidence.
- Feature work deferred by project status (manual `equals`, external schema codegen,
  target expansion) and documentation-only mismatches unrelated to compiler behaviour.
- A general performance or architecture refactor unrelated to an accepted audit
  finding.

## Further Notes

Research basis: `engineering/tdd-audit-strategy-research.md` (Matt Pocock's current TDD
skill rules, legacy/refactoring primary sources, and the repo reality check). Process
detail lives in `engineering/audit/README.md` and `CODING_STANDARDS.md`; this spec is
planned to run through the local `.scratch/test-reliability/` tracker and the
`after-grill` pipeline when execution starts.
