# Code audit

`code-review` reviews **changes**. This document governs the opposite: reading code that
**already** exists, without a diff, to look for latent bugs. The `code-audit`
skill reads the unit order below and works on one unit per session.

An audit is **not** a substitute for `./scripts/check.sh` or conformance. It reads code,
not runs tests. A clean audit is not proof that the code is correct.

## Rules

- One unit per session. Do not combine two crates in one reviewer round.
- Run that unit's checks first (`cargo test -p <crate>`). If it is already red,
  report that — a red unit is not audit material.
- The reviewer is read-only, a single cheap reviewer model on the configured provider
  (see the Model policy in [`../docs/agents/workflow.md`](../docs/agents/workflow.md)), capped at 3 rounds per unit
  (5 only for security, data loss, or concurrency).
- `blocker` findings are proven first (a small test or an `.lt` file), then recorded.
- Every accepted `blocker` and `should` finding must leave a regression test at an
  **Approved seam** (see [`../../CODING_STANDARDS.md`](../../CODING_STANDARDS.md)) that
  fails before the fix and passes after it. Record the test's name/path with the
  finding. `nit` findings do not require a regression test.
- The audit session is read-only. Fixes are ordinary changes grouped per unit (one
  commit and regression test per finding); an urgent `blocker` may ship in its own
  PR first. The audit does not fix code during its session.
- Results are written to `engineering/audit/<YYYY-MM>.md` via a documentation PR.

## Unit order

The order follows the cost of a mistake: a bug in an upper layer escapes to all targets
at once, whereas lower layers have the densest tests.

| # | Unit | Path | ± LOC | Why it is risky | Check |
|---|---|---|---|---|---|
| 1 | `lt-hir` | `crates/lt-hir/src/{check,loader,program,types}.rs` | 5.4k | HIR decides what may be compiled: `embed` subtyping, privacy, package resolution, naming. A bug here accepts a wrong program or rejects a right one, and no layer above it can catch it. | `cargo test -p lt-hir` |
| 2 | `lt-ir` | `crates/lt-ir/src/{lower,ir}.rs` | 2.4k | The HIR → IR bridge: field projection, `embed` widening, `?` propagation. A projection mistake shows up as wrong output, not an error. | `cargo test -p lt-ir` |
| 3 | `lt-interp` | `crates/lt-interp/src/*.rs` | 2.4k | Shared IR interpreter and JSON codec behind `lt run` and `lt call`; an interpreter/runtime drift silently disagrees with the emitted targets. | `cargo test -p lt-interp` |
| 4 | `lt-emit-go` | `crates/lt-emit-go/src/go.rs` | 2.1k | The Go runtime has no null value equivalent to the other targets; a mapping mistake produces a panic or a behavioral difference between targets. | `cargo test -p lt-emit-go` |
| 5 | `lt-emit-py` | `crates/lt-emit-py/src/py.rs` | 1.7k | The largest emitter that produces typed code; golden tests cover the common shape, not edge cases. | `cargo test -p lt-emit-py` |
| 6 | `lt-emit-ts` | `crates/lt-emit-ts/src/ts.rs` | 1.6k | The reference target: a bug here is often taken as "correct behavior" by the other targets. | `cargo test -p lt-emit-ts` |
| 7 | `lt-cli` | `crates/lt-cli/src/{lsp,main}.rs` | 2.4k | The LSP uses the same reference table as the checker; rename and goto can point to the wrong symbol without an error. `main.rs` decides file names and exit codes. | `cargo test -p lt-cli` |
| 8 | `lt-pkg` | `crates/lt-pkg/src/lib.rs` | 0.4k | Lockfile and cache: a mistake here means a non-reproducible build, not a compilation error. | `cargo test -p lt-pkg` |
| 9 | `lt-syntax` | `crates/lt-syntax/src/{parser,lexer,format,ast}.rs` | 5.7k | The most tests, but also the most code; the formatter must be round-trip stable and the parser must not accept ambiguous programs. | `cargo test -p lt-syntax` |
| 10 | `lt-playground` | `crates/lt-playground/src/{lib,html}.rs` | 1.0k | Generates the static example gallery; HTML escaping and stale-evidence handling are surfaces rarely tested from Rust. | `cargo test -p lt-playground` |
| 11 | `lt-wasm` | `crates/lt-wasm/src/lib.rs` | 0.3k | The browser entry point: a panic or a wrong diagnostic range breaks the public playground without touching the CLI. | `cargo test -p lt-wasm` |
| 12 | `lt-emit-c` | `crates/lt-emit-c/src/{emit,lib,meta}.rs` | 3.1k | The newest emitter; closures, `Option`/`Result`, arrays, and the api ABI are hand-rolled C with no unit tests, so a mistake compiles on one input and breaks on another. | `cargo test -p lt-emit-c`, `scripts/conformance-c.sh` |
| 13 | `lt-emit-rs` | `crates/lt-emit-rs/src/lib.rs`, `runtimes/rs/lt.rs` | 2.7k | Mirrors every LT construct twice: the idiomatic module path and the plain `extern "C"` path. Plain api-body lowering is untested by conformance. | `cargo test -p lt-emit-rs`, `scripts/conformance-rs.sh` |
| 14 | `lt-verify` | `crates/lt-verify/src/*.rs` | 23k | Verification tiers decide whether contracts and models hold; a wrong obligation, solver result, or harness verdict gives false confidence without failing ordinary tests. | `cargo test -p lt-verify` |

`± LOC` is approximate and measured when the unit was queued, not a current count.

### Completed audits

| Unit | Date | Findings | Status |
|---|---|---|---|
| 1 `lt-hir` | 2026-12-02 | 18 | all fixed |
| 2 `lt-ir` | 2026-12-07 | 12 | all fixed |
| 3 `lt-emit-go` | 2026-12-07 | 26 | all fixed |
| 4 `lt-emit-py` | 2026-12-07 | 22 | all fixed |
| 5 `lt-emit-ts` | 2026-12-07 | 22 | all fixed |
| 6 `lt-cli` | 2026-12-07 | 13 | all fixed |
| 7 `lt-syntax` | 2026-12-07 | 15 | all fixed |
| 8 `lt-pkg` | 2026-12-07 | 16 | all fixed |
| 9 `lt-playground` | 2026-12-07 | 9 | all fixed |
| 10 `lt-wasm` | 2026-12-08 | 5 | all fixed |
| 11 `lt-emit-c` | 2026-12-06 | 17 | 16 fixed, 1 declined (no repro) |
| 12 `lt-emit-rs` | 2026-12-06 | 8 | all fixed |

The original 2026-12 pass audited every unit and fixed every finding, except
the one `lt-emit-c` finding declined as not reproducible (S8, 2026-12-06).
Rerun an emitter audit after a change to its runtime, ABI, or plain `api`
lowering: the 2026-12-06 findings were not caught by the gate.

### Post-low-level-types rerun (2026-12-21 … 2026-12-22)

After the v5 low-level types, fixed-scale `Decimal`, `JsonNumber`, boundary
modes, and `handle` work, every unit was audited again. Wave 1 covered the
units whose bugs escape into all targets first; wave 2 covered the frontend,
packaging, and browser surfaces, and also re-audited `lt-pkg` after
dependency management v2 (#195) rewrote its lock, registry, and workspace
code.

| Unit | Date | Findings | Status |
|---|---|---|---|
| 1 `lt-hir` | 2026-12-21 | 9 | all fixed (#180) |
| 2 `lt-ir` | 2026-12-21 | 4 | all fixed (#181, checker in #180) |
| 3 `lt-emit-go` | 2026-12-21 | 11 | 10 fixed (#183, S8 in #180), 1 declined nit (recursive enum descriptors) |
| 11 `lt-emit-c` | 2026-12-21 | 4 | 3 fixed (#182), 1 declined nit (coarse prelude gating) |
| 12 `lt-emit-rs` | 2026-12-21 | 21 | all fixed (#190) |
| 5 `lt-emit-ts` | 2026-12-21 | 6 | all fixed (#188) |
| 4 `lt-emit-py` | 2026-12-21 | 7 | all fixed (#189) |
| 6 `lt-cli` | 2026-12-21 | 7 | all fixed (#192) |
| 7 `lt-syntax` | 2026-12-22 | 10 | all fixed (#198) |
| 9 `lt-playground` | 2026-12-22 | 7 | all fixed (#199) |
| 10 `lt-wasm` | 2026-12-22 | 5 | all fixed (#200) |
| 8 `lt-pkg` | 2026-12-22 | 11 | all fixed (#201) |

All twelve units were rerun and every finding is fixed or declined with
evidence, so the audit backlog was empty for that 2026-12-22 tree. Findings and
their fixes are recorded per unit in `engineering/audit/2026-12.md`. Rerun the
relevant unit after a change to its runtime, ABI, plain `api` lowering, or
lock/registry format: those areas are where the 2026-12 passes found bugs the
gate did not catch.

## Post-0.18.0 rerun (2026-12-31, complete)

The 2026-12-31 rerun covered all 14 workspace crates after import v5, explicit
stdlib packages, native packages, v5 low-level types, and `api abi`:

| # | Unit | Date | Findings | Status |
|---|---|---|---|---|
| 1 | `lt-hir` | 2026-12-31 | 17 | 15 fixed, 2 declined with evidence (S12, S15) |
| 2 | `lt-ir` | 2026-12-31 | 9 | all fixed |
| 3 | `lt-interp` | 2026-12-31 | 5 | all fixed |
| 4 | `lt-emit-go` | 2026-12-31 | 11 | all fixed |
| 5 | `lt-emit-py` | 2026-12-31 | 13 | all fixed |
| 6 | `lt-emit-ts` | 2026-12-31 | 9 | all fixed |
| 7 | `lt-cli` | 2026-12-31 | 10 | all fixed |
| 8 | `lt-pkg` | 2026-12-31 | 5 | all fixed |
| 9 | `lt-syntax` | 2026-12-31 | 8 | all fixed |
| 10 | `lt-playground` | 2026-12-31 | 5 | all fixed |
| 11 | `lt-wasm` | 2026-12-31 | 3 | all fixed |
| 12 | `lt-emit-c` | 2026-12-31 | 10 | all fixed |
| 13 | `lt-emit-rs` | 2026-12-31 | 14 | all fixed |
| 14 | `lt-verify` | 2026-12-31 | 6 | all fixed |

All 125 findings are recorded in [`2026-12.md`](2026-12.md): 123 fixed and two
declined with evidence (`lt-hir` S12 and S15). Every accepted `blocker`/`should`
finding left a named regression test at an **Approved seam**; the direct seam
suites for `lt-interp` and `lt-wasm` are in place (`crates/lt-interp/tests/seam.rs`,
`crates/lt-wasm/tests/seam.rs`, with `lt call --target` parity pinned by
`crates/lt-cli/tests/interp_seam.rs`), and the process docs/PR template record the
TDD-for-change evidence rule.

Closeout (2026-12-31): `./scripts/check.sh --full` is green for the current tree
(fmt, clippy `-D warnings`, workspace tests, ownership differential on ts/py/go/c/rs,
C and Rust consumers, five-target conformance, and playground usage/evidence).
Follow-up gate fixes and review follow-ups included clippy cleanups,
keyword-named std imports (`expect.true`/`false`), C/Go Unit function-value
spelling, per-layer lambda capture snapshots, the `lt-hir` method-receiver
expectation fix (S17), public-seam package publish tests, mixed-clause
cross-target harness coverage, `lt call --target` seam parity, updated C
example symbol spelling, an exported handle in the playground `api/handle`
fixture, Rust match-guard prelude inlining, generic recursion structural growth bounds,
Tier 1 runtime-error failure handling, Python alias-renamed symbol allocation,
injective C keyword-prefix escaping, playground symlink skipping, and
CHANGELOG/backend-doc updates for C symbol escaping and Rust `Rc<dyn Fn>`
function values. The reviewer default was also synced to `router/auto` per the user's
model-policy decision.

Final combined review R1–R4: Standards and Risk APPROVE at head `2ba92f6`; Spec
APPROVE at `bf30784` with doc-only nits fixed in `e699f27`/`2ba92f6`. Retro held
2026-12-31: suggested adding a deterministic audit-doc consistency check (cited
test paths/names and per-unit counts), continuing to report the requested vs actual
reviewer model on every delegated review, and keeping heavy `--full` gates serialized
on the 2-vCPU host.

Project profiles and v6 Exposure/Use landed after this pass and changed
`lt-syntax`, `lt-hir`, `lt-ir`, `lt-pkg`, `lt-cli`, all five emitters,
`lt-playground`, `lt-wasm`, and `lt-verify`. Those units are due for another audit
pass under the rerun policy above; treat the 2026-12-31 reports as the last
complete baseline.

## Severity

| Label | Meaning |
|---|---|
| `blocker` | Wrong output, panic, or data loss for an `.lt` program a person would reasonably write. |
| `should` | A real bug users would hit on an uncommon path. |
| `nit` | The rest: style, rare cases, small performance cost, extra compatibility. |

## Out of scope

- Features that [`../engineering/status.md`](../engineering/status.md) deliberately defers or keeps unmerged: manual
  `equals` override, external schema codegen, the `feat/api-abi-contract` branch,
  and target expansion. `Ordering` and qualified stdlib calls already ship.
- Writing style and naming.
- Micro performance optimization.
- Documentation mismatches that do not concern compiler behavior — those are the job of
  ordinary documentation PRs.

## Report format

One file per month, one section per unit:

```
## lt-hir (2026-12-02, 2 rounds, deepseek-v4.1-flash)

| Id | Severity | Where | Finding | Status |
|---|---|---|---|---|
| S1 | should | `src/check.rs:412` | … | open |
```

Status: `open`, `fixed` (with the PR number), or `declined` (with a one-line
reason). Do not rewrite another unit's section when adding a new section.
