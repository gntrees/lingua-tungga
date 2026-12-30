# Target readiness gate

Status: source of truth for expanding Lingua Tungga beyond the current five
targets. Last updated: 2026-12-30.

## Current scope: catch-up only

The immediate scope is catch-up work only:

- release `0.18.0`;
- settle the status of `feat/api-abi-contract`;
- sync repository and site documentation;
- update the portability matrix;
- write this readiness gate.

No new target is planned, selected, or scheduled. The current targets remain
TypeScript, Python, Go, C, and Rust. The five-target subset is the baseline for
conformance and verification evidence.

Current baseline facts:

- `0.18.0` is the release baseline with import v5, explicit `std` packages,
  native packages/plugins, v5 low-level types, and target-native `api`.
- The D12 verification pilot gate is complete: commit `2b0092d` in this repo and
  `gntrees-sql-builder` PR #60 (merged as `0a87a38`, evidence in that repo's
  `engineering/verify-pilot.md`).
- The overall feature freeze / pilot-driven policy is **not lifted**
  ([`PLAN.md`](../PLAN.md) §9/§9b). The sql-builder
  `pilot-findings-legacy-2026-12-22.md` document still records the freeze in
  effect. Completing D12 validates the verification feature; it is not a
  decision to reopen feature or target work.

## `feat/api-abi-contract` status

At the 2026-12-30 audit, `feat/api-abi-contract` is an unmerged branch:

- 8 commits ahead of `main` and 30 commits behind `main`;
- about 20 conflicting files against `main`;
- proposes `api abi` as an opt-in C ABI refinement.

Decision for catch-up: **do not merge now**. Keep it as a deferred feature
candidate, record its status here, and do not delete the remote branch.

If it is merged later, `api abi` is an opt-in refinement; default `api` stays
target-native. For future target readiness, parse/type-check support and
manifest metadata are required for every target, while full C ABI artifacts are
required only for targets that claim runtime-free/ABI support.

## Entry prerequisites before starting any target addition

All of these must hold and be recorded before a target addition may start:

1. An explicit freeze/pilot decision authorizes target expansion, with the
   rationale recorded against the current policy.
2. The released surface is stable: the current release is cut and there is no
   pending breaking redesign.
3. Repository and site docs are synced with the released surface.
4. The portability matrix is current with the language semantics it scores.
5. `api abi` is decided: either merged as an opt-in feature with its scope
   recorded, or explicitly kept deferred with that status recorded.

## Future target definition of done

A future target is done only when every item below is satisfied. The counts and
subset names refer to the current five-target baseline and must be refreshed if
the suite grows first.

- [ ] Full parity on the conformance suite: all 51 conformance files (183
      `:: test` declarations at the 0.18.0 baseline) pass on the target's native
      runner.
- [ ] `api` manifest and native API emission match the current contract surface.
- [ ] Boundary `convert`/`trap` behavior matches current `api(convert)` and
      `api(trap)` semantics; cross-domain conversions stay explicit.
- [ ] Low-level types match current v5 semantics: fixed-width integers with
      checked `Result<T, NumError>` arithmetic, `Ascii`/`Utf8`/`Utf16`/`Utf32`/
      `Bytes`, `Decimal<S, W>`, `JsonNumber`, `Handle`, thin `FnPtr`, fixed
      arrays, and the `Eq`/`Ord`/`Display` restrictions for handles and function
      pointers.
- [ ] Ownership differential passes: default ownership rewriting and
      `--no-ownership` produce equivalent behavior.
- [ ] The `[native]` plugin provider protocol supports the target key, including
      contract generation, staging, validation, and failure behavior.
- [ ] The target's static checker/linter gate runs on emitted output and passes.
- [ ] `lt-verify` has a Tier 1 native harness matching the current five-target
      subset; documented fallback gaps remain explicit rather than silent.
- [ ] CI runs the target conformance, static checker, native-API tests, and
      verification harness gates.
- [ ] Backend documentation, README target table, `docs/SUMMARY.md`, site copy,
      and playground evidence are updated for the target.
- [ ] The new emitter/runtime audit unit is complete under
      [`engineering/audit/README.md`](audit/README.md) with findings closed.
- [ ] Unmappable constructs are compile errors, not silently unsupported output.

## Deferred and not scheduled

Nothing in this section is scheduled. It is a checklist of what must be decided
or built only after the entry prerequisites pass.

- **Candidate and profile selection.** No candidate target is chosen. For any
  candidate, first choose the promised profile: managed-tier parity or
  runtime-free/FFI support. The [portability matrix](../docs/design/portability-matrix.md)
  is analysis input, not a selection or schedule.
- **Spikes and ABI probes.** Probe checked arithmetic mapping, `Utf8` ownership
  and boundary representation, by-value ABI layout, and any candidate-specific
  C export or runtime-free claim. Deferred.
- **Infrastructure and CI.** Target toolchains, conformance runners, static
  checkers, verification harnesses, release packaging, and audit units.
  Deferred.
- **Target documentation.** Backend guide page, README target table,
  `docs/SUMMARY.md`, site pages, and playground evidence. Deferred.

Future compiler features may be added before any target expansion. When that
happens, re-sync the repository docs, site docs, portability matrix, and this
readiness gate before treating target readiness as current.
