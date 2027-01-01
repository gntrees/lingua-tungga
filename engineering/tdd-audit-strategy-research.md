# TDD and whole-repo audit strategy — research note

Status: research note for the question "should we audit the whole repo and make all
code use Matt Pocock TDD, or what?". Not a decision record. Sources retrieved
2026-12-31 with `curl`; every external URL below was checked live (HTTP 200 unless
noted). Repo facts are from the working tree on `docs/agent-workflow-tdd` at
`a37612a`.

## Executive answer

**Do not rewrite the repository TDD-first. Audit the existing code, keep the
existing suite, apply TDD to all behaviour changes, and use targeted
characterization/regression tests to harden stale or structure-coupled areas.**

Three findings drive that recommendation:

1. **The repo already adopted the substance of Matt Pocock's TDD policy.** Commit
   `a37612a` added `CODING_STANDARDS.md`, whose rules match his current `tdd`
   skill almost line for line: vertical slices, pre-agreed seams, independent
   expected values, no internal mocks, and refactoring kept out of the red →
   green loop. It also explicitly grandfathers existing tests ("Do not rewrite the
   suite wholesale"). The gap is enforcement and test quality in legacy areas,
   not a missing methodology.
2. **Matt Pocock's own primary sources describe TDD as a feature/bug-change loop,
   not as a whole-codebase rewrite method.** His architecture skill is explicitly
   "a survey, not a rescue" on an old codebase
   (`mattpocock/skills` README), and his `tdd` skill is a "reference, not a
   driver" used inside `implement` for concrete behaviours.
3. **The legacy-code literature and compiler reality point the same way.** Feathers
   frames legacy work as avoiding the "hugely expensive task of rewriting all
   existing code"; Fowler's refactoring, strangler-fig, branch-by-abstraction, and
   legacy-displacement material all favour small, behaviour-preserving steps with
   seams and tests as the safety net, not a big-bang rewrite. This repo already
   has 1,243 Rust tests, five-target conformance suites, and an audit program with
   two completed passes; the immediate risk is the **open post-0.18.0 audit
   backlog**, not the absence of TDD history.

The rest of this note gives the primary-source evidence, a repo reality check, a
staged plan with exit criteria, and risks.

## 1. What Matt Pocock TDD actually means

### Which primary sources exist

Matt Pocock does not have a TDD book. His methodology is published as an agent
skill and supporting pages:

- The skill source, in his public skills repo:
  `skills/engineering/tdd/SKILL.md`, plus `tests.md` and `mocking.md`
  <https://github.com/mattpocock/skills/blob/main/skills/engineering/tdd/SKILL.md>
- A longer explanation page written by him: "The /tdd Skill"
  <https://www.aihero.dev/skills-tdd>
- An earlier article by him: "My Skill Makes Claude Code GREAT At TDD"
  <https://www.aihero.dev/skill-test-driven-development-claude-code>
- The skill's design notes: `docs/engineering/tdd.md`
  <https://github.com/mattpocock/skills/blob/main/docs/engineering/tdd.md>
- The surrounding workflow: `skills/engineering/implement/SKILL.md`,
  `skills/engineering/improve-codebase-architecture/SKILL.md`, and the repo
  `README.md`
  <https://github.com/mattpocock/skills/blob/main/README.md>

Note: `https://www.mattpocock.com/skills-tdd` and
`https://www.mattpocock.com/skill-test-driven-development-claude-code` returned
HTTP 404 on 2026-12-31; the live copies are on `aihero.dev`. The GitHub raw files
are the canonical current text.

### Confirmed rules from the current skill

From `SKILL.md`, `tests.md`, and `mocking.md`:

- **Behaviour through public interfaces, not implementation details.** "Tests
  verify behavior through public interfaces, not implementation details. Code can
  change entirely; tests shouldn't." Tests should read like a specification
  (`tests.md`, "Good Tests").
- **Seams, pre-agreed.** "A seam is the public boundary you test at... Tests live
  at seams, never against internals." "Test only at pre-agreed seams. Before
  writing any test, write down the seams under test and confirm them with the
  user. No test is written at an unconfirmed seam" (`SKILL.md`). The adjacent
  `to-spec` skill adds: prefer existing seams, use the highest seam possible, and
  "The fewer seams across the codebase, the better - the ideal number is one"
  <https://github.com/mattpocock/skills/blob/main/skills/engineering/to-spec/SKILL.md>.
- **Vertical slices, one at a time.** "One slice at a time. One seam, one test,
  one minimal implementation per cycle"; the first cycle is a tracer bullet
  (`SKILL.md`). "Horizontal slicing" — writing all tests then all code — is an
  explicit anti-pattern because "Bulk tests verify imagined behavior" and commit
  you to a test structure before understanding the implementation.
- **Red before green.** "Write the failing test first, then only enough code to
  pass it. Don't anticipate future tests or add speculative features"
  (`SKILL.md`).
- **Refactoring is outside the loop in the current skill.** "Refactoring is not
  part of the loop. It belongs to the review stage (see the `code-review` skill),
  not the red → green implementation cycle" (`SKILL.md`). His page explains the
  removal: "There is no refactor phase. The skill dropped it in June 2026 because
  agents almost never performed it, and because review and implementation work
  better as separate sessions. Refactoring belongs to `code-review`"
  <https://www.aihero.dev/skills-tdd>. The description still says
  "red-green-refactor" for trigger compatibility; the mismatch is his open issue
  #589.
- **Four anti-patterns.** Implementation-coupled (mocks internal collaborators,
  tests private methods, side-channel verification), tautological assertions
  (recompute the expected value the way the code does), mock drift (a boundary
  mock behaves unlike the real dependency), and horizontal slicing (`SKILL.md`).
  Expected values must come from "a known-good literal, a worked example, the
  spec" (`tests.md`).
- **Mock only system boundaries.** "Mock at system boundaries only: External APIs,
  databases (sometimes — prefer test DB), time/randomness, file system
  (sometimes). Don't mock: your own classes/modules, internal collaborators,
  anything you control" (`mocking.md`).
- **The skill is a reference, not a runner.** `tdd` "documents the methodology";
  `implement` drives `tdd` per ticket and closes with `code-review`; `to-spec`
  agrees seams up front; `code-review` checks only agreed seams were used and owns
  refactoring <https://www.aihero.dev/skills-tdd>.
- **Scope warning.** `docs/engineering/tdd.md` acknowledges an open gap (#746):
  nothing in the skill decides *whether* a change is worth the loop, and running
  it where no independent source of truth exists produces tautological tests. It
  also notes the most-reported friction is choosing a seam (#607) and that agents
  sometimes write implementation before the test despite the instruction
  <https://www.aihero.dev/skills-tdd>.

### Evolution / inconsistency to be aware of

The earlier AI Hero article (still live) describes **three** phases — RED, GREEN,
REFACTOR — and a planning phase ("What interface changes are needed? Which
behaviors matter most? Can we design for deep modules? Can we design for
testability?") <https://www.aihero.dev/skill-test-driven-development-claude-code>.
The current `SKILL.md` has dropped the refactor phase and notes in the same body
that `codebase-design` carries the interface-design vocabulary
<https://github.com/mattpocock/skills/blob/main/docs/engineering/tdd.md>. Cite the
current `SKILL.md` when encoding rules; treat the older article as context, not
normative. In this repo, `CODING_STANDARDS.md` already matches the current
version: "Refactoring belongs to the review stage, not inside the red → green
loop."

### What Matt Pocock's primary sources do **not** say

- **No primary source found recommends rewriting an existing codebase TDD-first.**
  His TDD material is framed around "building a feature or fixing a bug
  test-first" and concrete behaviours with defined inputs/outputs. `to-spec` and
  `to-tickets` assume a new change; `to-tickets` mentions prefactoring and
  expand–contract for wide refactors, but not rewriting a working system
  <https://github.com/mattpocock/skills/blob/main/skills/engineering/to-tickets/SKILL.md>.
- **His own architecture guidance warns against treating a survey as a rescue.**
  "It is a survey, not a rescue: on a genuinely old codebase it will find real
  candidates, but it won't untangle the mud for you" (`README.md`). That is the
  closest primary statement on old codebases and it argues for incremental
  candidates, not a rewrite.
- **He warns that TDD is about tests worth keeping, not test purity.** The `tdd`
  page says agents violate strict red-first sometimes and the loop is still worth
  running; it also says browser/E2E tests usually should come *after* the
  behaviour works because they are too slow for red-green feedback
  <https://www.aihero.dev/skills-tdd>.

## 2. Evidence on existing/legacy codebases and full rewrites

- **Michael Feathers, *Working Effectively with Legacy Code* (2004).** The
  publisher's description says the book shows how to handle legacy code "without
  having to go through the hugely expensive task of rewriting all existing code"
  and "teaches developers to write tests that can be used to ensure they are not
  unintentionally changing the application as they optimize it." Its table of
  contents includes ch. 4 "The Seam Model" and ch. 13 "I Need To Make a Change
  but I Don't Know What Tests To Write" — the characterization-test material
  <https://www.informit.com/store/working-effectively-with-legacy-code-9780131177055>
  (also <https://archive.org/details/working-effectively-with-legacy-code>).
  Characterization tests pin *current observable behaviour* before you change
  code; they are not TDD's "write the new behaviour first" cycle, they are how you
  make existing behaviour safe to refactor.
- **Fowler on seams quotes Feathers directly.** "Michael Feathers coined the term
  'seam' in the context of legacy systems in his book *Working Effectively with
  Legacy Code*. His definition: 'a seam is a place where you can alter behavior in
  your program without editing in that place'." Fowler adds that legacy
  displacement is "founded on introducing seams into the legacy system, and using
  them to gradually move behavior into a more modern environment"
  <https://martinfowler.com/bliki/LegacySeam.html>.
- **Fowler on refactoring existing code.** "Refactoring is a controlled technique
  for improving the design of an existing code base. Its essence is applying a
  series of small behavior-preserving transformations... By doing them in small
  steps you reduce the risk of introducing errors... allows you to gradually
  refactor a system over an extended period of time"
  <https://martinfowler.com/books/refactoring.html>.
- **Fowler on TDD.** His canonical description still includes Refactor as the
  third step and says "The most common way that I hear to screw up TDD is
  neglecting the third step," and he lists test cases before picking one to drive
  <https://martinfowler.com/bliki/TestDrivenDevelopment.html>. This is broadly
  compatible with Matt Pocock's red-green slice loop, except that Pocock moves
  refactoring into review. Both agree test-first is a design and feedback
  technique, not a migration strategy.
- **Fowler on gradual replacement.** Strangler Fig: begin with "small additions,
  often new features, that are built on top of, yet separate to the legacy code
  base," then "move bits of behavior from the legacy system into the new code
  base", using seams
  <https://martinfowler.com/bliki/StranglerFigApplication.html>. Branch By
  Abstraction is "making a large-scale change to a software system in gradual way
  that allows you to release the system regularly while the change is still
  in-progress" <https://martinfowler.com/bliki/BranchByAbstraction.html>.
- **Fowler et al. on big-bang failure.** "Patterns of Legacy Displacement"
  describes the "Legacy Replacement Treadmill": organizations repeatedly launch
  large replacements; with a "waterfall 'big bang' approach" they abandon most of
  the work, and even incremental-looking programmes often cannot decommission the
  legacy stack. Their alternative is recognising outcomes, breaking the problem
  into parts, delivering the parts incrementally, and changing the organisation
  <https://martinfowler.com/articles/patterns-legacy-displacement/>.
- **Kent Beck's test desiderata give a quality rubric better than "TDD purity".**
  Tests should be *Behavioral* ("sensitive to changes in the behavior of the code
  under test") and *Structure-insensitive* ("should not change their result if
  the structure of the code changes"), alongside readable, specific, fast,
  deterministic, predictive, inspiring
  <https://kentbeck.github.io/TestDesiderata/>. That directly supports grading a
  legacy suite and migrating tests on touch rather than rewriting everything.
- **Coverage and TDD are not sufficient by themselves.** Fowler: "Test coverage
  is a useful tool for finding untested parts of a codebase. Test coverage is of
  little use as a numeric statement of how good your tests are"; "TDD is a very
  useful, but certainly not sufficient, tool to help you get good tests"; expect
  upper 80s/90s when testing thoughtfully, and be suspicious of 100%
  <https://martinfowler.com/bliki/TestCoverage.html>.
- **Test-shape caution.** Google's testing blog argues a strategy built mostly
  around end-to-end tests fails in practice
  <https://testing.googleblog.com/2015/04/just-say-no-to-more-end-to-end-tests.html>.
  For this repo that means conformance suites are the authoritative top-level
  oracle, but the inner loop should stay at fast crate/CLI seams rather than
  turning every check into a five-toolchain build.
- **Mocks couple tests to implementation when overused.** Fowler's classic piece
  distinguishes mockist vs classical TDD and discusses how mock objects encourage
  behaviour verification at the cost of coupling tests to implementations
  <https://martinfowler.com/articles/mocksArentStubs.html>. This aligns with
  Pocock's "mock only system boundaries" rule.
- **Kent Beck's AI-coding experiment uses TDD as one feedback loop, with
  intervention.** In his B+Tree "augmented coding" project he notes early attempts
  accumulated complexity and stalled until he intervened more on design and tried
  to keep the model from coding ahead; he also used a full rewrite of one language
  implementation via an agent when stuck. That is a small personal case study,
  not evidence that repo-wide TDD rewrites work
  <https://newsletter.kentbeck.com/p/augmented-coding-beyond-the-vibes>.

**Synthesis:** the primary literature does not support "rewrite a working
codebase so every line is TDD-born." It supports: keep behaviour under test
(characterization/conformance), introduce seams, change behaviour in small
TDD/red-green slices, refactor under existing tests, and replace components
incrementally only when a concrete outcome justifies it.

## 3. Repo reality check

### What exists already

- **Policy:** `CODING_STANDARDS.md` already states vertical slices, agreed seams,
  independent expected values, no tautological tests, no internal mocks, and
  "Existing tests are grandfathered. Do not rewrite the suite wholesale." It also
  defines three approved seams: (1) `.lt` source + `lt` CLI end-to-end and
  five-target conformance, (2) Rust public crate APIs, (3) target contract
  surfaces (native packages, C ABI, `lt call`, real host toolchains). This matches
  Matt Pocock's "prefer the highest existing seam" guidance.
- **Workflow:** `docs/agents/workflow.md` wires `tdd` into the after-grill
  pipeline (`to-spec` agrees seams → `to-tickets` vertical slices → `implement`
  invokes `tdd` per ticket → `code-review`; docs-only fast path). `implement` and
  `code-review` correspond closely to Pocock's chain.
- **Test suite:** 14 crates, **1,243 `#[test]` annotations** across 73 files:
  1,131 in `crates/*/tests` integration files and 112 in `src` unit modules.
  Per-crate highlights: `lt-cli` 265, `lt-hir` 266, `lt-syntax` 213, `lt-pkg`
  122 (56 src + 66 integration), `lt-verify` 136, emitters 15–57 each,
  `lt-wasm` 22 src-only, `lt-interp` 9 src-only.
- **Conformance:** 51 `.lt` programs in `tests/conformance/` (194 `.lt` files repo-
  wide) compiled and executed through host toolchains for TS, Python, Go, C, and
  Rust (`scripts/conformance*.sh`, `lt test -t <target>`); golden emitted-file
  snapshots: 17 files across emitters. Playground and diagnostics corpora add
  further execution.
- **Gate:** `scripts/check.sh` runs `cargo fmt --all --check`, clippy with
  `-D warnings`, and `cargo test --workspace`; `--full` adds ownership
  differential, C/Rust consumers, and playground/five-target conformance.
- **Audit program:** `engineering/audit/README.md` governs existing-code review
  per unit; two complete passes (2026-12 and 2026-12-21/22) audited all 12 units
  with findings recorded in `engineering/audit/2026-12.md` and nearly all fixed.
  `README.md` notes the *2026-12 audit found bugs the gate did not catch* — a
  direct signal that seam/regression tests were missing, not that existing tests
  are useless.

### Gaps relevant to "tests unreliable / don't represent the project"

1. **Stale audit backlog is the top risk.** `engineering/status.md` and
   `engineering/audit/README.md` both record that import v5, explicit stdlib
   packages, native packages/plugins, and `api abi` changed `lt-hir`, `lt-ir`,
   the five emitters, `lt-cli`, and `lt-pkg` after the last audit pass; those
   units need reruns, and `lt-syntax`, `lt-playground`, `lt-wasm` need a coverage
   confirmation. The work order puts audit reruns first.
2. **Structure-coupled tests exist and are numerous in the front end.** Many
   `lt-syntax` tests assert lexer token kinds/AST node fields directly (a grep of
   `tests/*.rs` for AST/token/internal patterns matches 176 lines in `lexer.rs`
   and 82 lines in `parser.rs`), and `lt-ir`
   regression tests inspect `IrExpr`/`IrStmt` shapes. Testing the public parse API
   is legitimate at the crate seam, but these tests are structure-sensitive by
   Kent Beck's rubric and implementation-coupled by Pocock's: they will break on
   internal AST/IR refactors even when observable behaviour is unchanged.
3. **Golden snapshots are regression tools, not behaviour proof.** 17 golden
   files compare whole emitted source text. They catch drift and are useful to
   review, but a snapshot is not an independent expected value and is sensitive
   to formatting/unrelated emitter structure. Pocock's rule says no snapshots as
   the only proof; the host-executed conformance suite is the real oracle.
4. **Some seams are unevenly covered.** `lt-interp` (new in #251) has 9 `#[test]`
   in `src` and no `tests/` directory; its behaviour is partially exercised
   through `lt-cli` `call*.rs` integration tests but has no direct seam-level
   interpreter suite. `lt-wasm` is unit-only (22 tests). Emitters' plain `api`
   lowering and runtime/ABI interactions have historically been where audits
   found gate-escaping bugs (audit README explicitly says rerun after runtime,
   ABI, or plain `api` changes).
5. **The audit loop produces repros, but not a systematic characterization
   layer.** The audit rules say a `blocker` must be proven with a small test or
   `.lt` file before recording, and fixes are ordinary reviewed PRs. That is good,
   but the program does not currently require a seam-level regression test for
   every fixed `should`/`blocker`, nor does it track test-quality metrics or
   exit criteria beyond "all findings fixed/declined."
6. **TDD compliance is policy, not yet evidenced per change.** `code-review`
   checks test quality, but the workflow does not ask PRs to show red-before-green
   evidence or name the pre-agreed seam. Given Pocock's own note that agents
   sometimes skip red-first, this is an enforcement gap, not a reason to rewrite.

## 4. Recommended staged plan

**Guiding split:** *audit* is for code that already exists; *TDD* is for behaviour
you are changing; *characterization tests* are the bridge. Do not run a TDD loop
over unchanged code — there is no failing test to write for behaviour that
already works unless you are pinning it for a change.

### Stage 0 — Lock the scope (now)

- Reject "rewrite all code with TDD." Keep `CODING_STANDARDS.md` as the change
  policy and its grandfather clause.
- Adopt the audit backlog in `engineering/status.md` as the immediate work order.
- Record a one-page success definition (below) so "tests are reliable and
  represent the project" is measurable rather than a rewrite slogan.

### Stage 1 — Finish the stale audit reruns (highest priority)

Per `engineering/audit/README.md`, one unit per session, risk order:
`lt-hir` → `lt-ir` → emitters (`lt-emit-go`, `lt-emit-py`, `lt-emit-ts`,
`lt-emit-c`, `lt-emit-rs`) → `lt-cli` → `lt-pkg`, then confirm `lt-syntax`,
`lt-playground`, `lt-wasm` coverage.

Tighten the existing audit procedure slightly:

- Still run `cargo test -p <crate>` first; a red unit stops the audit.
- For every accepted `blocker` **and** `should`, require a failing regression test
  at an approved seam before the fix (CLI + `.lt`, public crate API, or
  conformance/host-toolchain). Record the test name/path in the audit row. This is
  characterization of the bug's behaviour plus red→green for the fix.
- Prefer a new `tests/conformance/*.lt` case for cross-target semantic bugs; prefer
  a crate public-API test for front-end/diagnostic bugs; avoid adding new
  AST/IR-field assertions unless the internal shape is itself the contract.
- After each unit, rerun the five-target conformance (`./scripts/check.sh --full`
  at the end of a batch or CI) so the "five-target parity invariant" is checked.

### Stage 2 — Apply TDD to every behaviour change (ongoing, already policy)

- Every new feature, bug fix, or diagnostic/output change: agree seams in the spec
  (`to-spec`), cut vertical slices (`to-tickets`), and run one test → minimal
  implementation per cycle (`tdd`).
- Enforce in `code-review`: check the agreed seam was used, expected values are
  literals/spec-derived (not recomputed), mocks are absent around internal crates
  (real host toolchains/fixtures at boundaries), and snapshots are not the only
  proof. A lightweight PR line naming the seam and the failing-test-first evidence
  is enough; no new heavy tooling.
- Prefer the fast inner loop (`lt-emit-ts` or a crate public API) and leave
  five-target conformance to the end/CI, matching Pocock's caution about slow E2E
  loops and Google's test-shape warning.

### Stage 3 — Targeted characterization and test migration on touch

- When a change touches a structure-coupled or golden-only test, move it to the
  highest feasible seam (CLI/`.lt` observable result, or public crate API result)
  rather than expanding internals assertions (`CODING_STANDARDS.md` already allows
  this).
- Before any refactor of a stale module (emitter runtime, `lt-pkg` lock/registry,
  LSP), add characterization tests around the behaviour you are about to move;
  refactor under those tests in `code-review` rather than inside the red→green
  loop.
- Add a direct `lt-interp` seam suite if `lt-interp` becomes a load-bearing public
  contract; cover both interpreter semantics and `lt call --target` parity with
  emitted targets where already supported.

### Stage 4 — Rewrite only by exception, never repo-wide

If a module keeps producing audit `blocker`s that the gate and seams cannot catch,
write a spec that proposes an incremental replacement of **that module**:

- Freeze its observable contract with characterization + existing conformance.
- Use strangler-fig/branch-by-abstraction or expand–contract (`to-tickets`'s wide
  refactor pattern) so `main` stays green and releasable.
- Delete the old path only after parity evidence across the five targets and the
  audit unit's rerun are clean.

No wholesale rewrite of the compiler, the suite, or the emitters.

### Metrics and exit criteria

Use these to decide when the effort is done; do not use a coverage percentage as
the goal (Fowler: coverage finds untested parts, it is not a quality score).

| Dimension | Exit criterion |
|---|---|
| Audit backlog | All 12 units current for the post-0.18.0/import-v5/native-packages/`api abi` tree; `lt-syntax`, `lt-playground`, `lt-wasm` coverage confirmed; 0 open `blocker`/`should` or explicitly declined with evidence. |
| Audit fixes pinned | Every fixed `blocker`/`should` has a named regression test at an approved seam; the test fails on the pre-fix commit and passes after (recorded in `engineering/audit/<YYYY-MM>.md`). |
| Behaviour changes | New/changed features and bug fixes have spec-agreed seams, red-before-green evidence, and independent expected values; `code-review` reports no open `blocker`/`should` test findings. |
| Structure-insensitivity | No growth in new AST/IR-field-shape assertions or golden-only proofs for changed behaviour; touched structure-coupled tests migrated to public-seam assertions where feasible. |
| Gate health | `./scripts/check.sh --full` green; five-target conformance green; CI required checks green; no audit round repeats a bug previously fixed. |
| Reliability signal | Seeded/targeted fault check: if an emitter/checker behaviour is deliberately changed, at least one seam test fails (spot-check per audit unit, not a numeric target). |

## 5. Risks and counter-arguments

- **Full TDD rewrite risks regressions and stalls.** A working compiler with
  1,243 tests and five-target conformance is valuable behaviour-capture; a
  big-bang rewrite discards provenance and audit history. Fowler's legacy
  replacement treadmill documents exactly this failure mode; Feathers explicitly
  frames legacy work as avoiding expensive full rewrites.
- **TDD is not a guarantee of good tests.** Tautological tests, mock drift,
  horizontal batch tests, and implementation-coupled assertions all pass a naïve
  "we do TDD" check. The current `CODING_STANDARDS.md` already names these; the
  remedy is review enforcement and seam discipline, not more tests written in
  bulk.
- **Agents do not follow red-first perfectly.** Pocock's own documentation says
  strict adherence is not guaranteed; requiring red-first evidence at review and
  keeping slices small is more realistic than assuming the skill enforces it.
- **Pre-agreed seams can bottleneck.** Pocock's most-reported friction is seam
  choice. This repo reduces that by fixing three approved seams in
  `CODING_STANDARDS.md` and preferring the highest existing one; keep using them
  rather than inventing per-ticket seams.
- **Conformance is slow as an inner loop.** Do not turn every regression into a
  five-toolchain run; use crate/CLI seams for the fast loop and conformance as the
  final oracle, consistent with Pocock's E2E caution and Google's test-shape
  guidance.
- **Golden tests can give false confidence or churn.** They are useful for
  reviewing emitter output changes; keep them as regression aids, but require
  host-executed expected-literal assertions for behaviour. Do not treat golden
  update as proof.
- **Coverage chasing substitutes for thought.** Fowler's coverage note warns that
  high coverage is easy with low-quality tests; use coverage only to locate
  untested paths during audit.
- **Uncertainty about "Matt Pocock TDD":** his current skill and older article
  disagree on the Refactor phase, and neither addresses legacy rewrites. The
  recommendation relies on the current `SKILL.md` for rules and on the
  legacy/refactoring primary sources for migration strategy; it does not attribute
  a rewrite position to Pocock.

## 6. Sources

All verified live on 2026-12-31 unless marked.

Matt Pocock primary sources:

- `mattpocock/skills` — `tdd/SKILL.md`:
  <https://github.com/mattpocock/skills/blob/main/skills/engineering/tdd/SKILL.md>
- `tdd/tests.md`:
  <https://github.com/mattpocock/skills/blob/main/skills/engineering/tdd/tests.md>
- `tdd/mocking.md`:
  <https://github.com/mattpocock/skills/blob/main/skills/engineering/tdd/mocking.md>
- `docs/engineering/tdd.md`:
  <https://github.com/mattpocock/skills/blob/main/docs/engineering/tdd.md>
- `implement/SKILL.md`:
  <https://github.com/mattpocock/skills/blob/main/skills/engineering/implement/SKILL.md>
- `to-spec/SKILL.md`:
  <https://github.com/mattpocock/skills/blob/main/skills/engineering/to-spec/SKILL.md>
- `to-tickets/SKILL.md`:
  <https://github.com/mattpocock/skills/blob/main/skills/engineering/to-tickets/SKILL.md>
- `improve-codebase-architecture/SKILL.md`:
  <https://github.com/mattpocock/skills/blob/main/skills/engineering/improve-codebase-architecture/SKILL.md>
- Repo README (skills rationale and "survey, not a rescue"):
  <https://github.com/mattpocock/skills/blob/main/README.md>
- AI Hero, "The /tdd Skill":
  <https://www.aihero.dev/skills-tdd>
- AI Hero, "My Skill Makes Claude Code GREAT At TDD" (older RED/GREEN/REFACTOR
  description):
  <https://www.aihero.dev/skill-test-driven-development-claude-code>
- mattpocock.com (profile; skill slugs under this domain return 404):
  <https://www.mattpocock.com/>

Legacy-code, refactoring, and testing primary sources:

- Michael Feathers, *Working Effectively with Legacy Code* (Pearson/InformIT,
  2004), publisher page and TOC:
  <https://www.informit.com/store/working-effectively-with-legacy-code-9780131177055>
- Internet Archive record for the book:
  <https://archive.org/details/working-effectively-with-legacy-code>
- Martin Fowler, "Legacy Seam":
  <https://martinfowler.com/bliki/LegacySeam.html>
- Martin Fowler, "Refactoring" (book page):
  <https://martinfowler.com/books/refactoring.html>
- Martin Fowler, "Test Driven Development":
  <https://martinfowler.com/bliki/TestDrivenDevelopment.html>
- Martin Fowler, "Strangler Fig":
  <https://martinfowler.com/bliki/StranglerFigApplication.html>
- Martin Fowler, "Branch By Abstraction":
  <https://martinfowler.com/bliki/BranchByAbstraction.html>
- Ian Cartwright, Rob Horn, James Lewis, "Patterns of Legacy Displacement":
  <https://martinfowler.com/articles/patterns-legacy-displacement/>
- Martin Fowler, "Test Coverage":
  <https://martinfowler.com/bliki/TestCoverage.html>
- Martin Fowler, "Mocks Aren't Stubs":
  <https://martinfowler.com/articles/mocksArentStubs.html>
- Kent Beck, "Test Desiderata":
  <https://kentbeck.github.io/TestDesiderata/>
- Kent Beck, "Augmented Coding: Beyond the Vibes":
  <https://newsletter.kentbeck.com/p/augmented-coding-beyond-the-vibes>
- Google Testing Blog, "Just Say No to More End-to-End Tests":
  <https://testing.googleblog.com/2015/04/just-say-no-to-more-end-to-end-tests.html>

Repo sources (working tree, `a37612a`):

- `CODING_STANDARDS.md`
- `engineering/audit/README.md`, `engineering/audit/2026-12.md`
- `engineering/status.md`
- `docs/agents/workflow.md`
- `scripts/check.sh`, `scripts/conformance*.sh`
- `tests/conformance/*.lt`, `crates/*/tests/`
