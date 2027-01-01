# Target readiness gate

Status: source of truth for expanding Lingua Tungga beyond the current five
targets. Last updated: 2027-01-01.

## Current scope: no target expansion planned

Catch-up (`0.18.0`, docs sync, portability matrix, readiness gate), the opt-in
`api abi` C ABI v1 refinement (`0.19.0`), and the `0.20.0` baseline (v6
Exposure/Use, Project profiles, pure-LT config overlays, and `lt.lock` v3) are
complete. No new target is planned, selected, or scheduled. The current targets
remain TypeScript, Python, Go, C, and Rust. The five-target subset is the
baseline for conformance and verification evidence.

Current baseline facts:

- `0.20.0` is the release baseline: v6 **Exposure** and **Use declaration**s
  with RHS contract modifiers, **Project profile**s and **Config overlay**s
  (`lt.lock` v3), `lt run`/`lt call`, explicit `std` packages, native
  packages/plugins, v5 low-level types, target-native `api`, and the opt-in
  `api abi` C ABI v1 refinement.
- The D12 verification pilot gate is complete: commit `2b0092d` in this repo and
  `gntrees-sql-builder` PR #60 (merged as `0a87a38`, evidence in that repo's
  `engineering/verify-pilot.md`).
- The feature freeze / pilot-driven policy was **lifted on 2026-12-31**
  ([`status.md`](status.md)). Feature work is no longer gated on pilot
  evidence; the pilot remains the first real user and useful validation input.

## `api abi` status

Decision updated 2026-12-30: **ship** `api abi` C ABI v1. The old unmerged
`feat/api-abi-contract` branch was ported to the current surface on
`feat/api-abi-v1` and shipped in `0.19.0`; the old branch and PR were closed and
deleted after that release.

Scope is export-only v1: `api abi` is an opt-in refinement of `api`, default
`api` stays target-native, all five targets parse/type-check and record
`abi`/`abi_version` in the manifest, and C emits `lt_abi.h`, `liblt_abi.a`,
`liblt_abi.so` (soname `liblt_abi.so.1`), and `lt_abi_layout.json`. `api abi` is
rejected in `native` packages for v1. Foreign C imports, collections across the
ABI, and per-symbol symbol versioning are deferred.

For future target readiness, parse/type-check support and manifest metadata are
required for every target, while full C ABI artifacts are required only for
targets that claim runtime-free/ABI support.

## Entry prerequisites before starting any target addition

All of these must hold and be recorded before a target addition may start:

1. An explicit owner decision authorizes target expansion and records the
   candidate/profile choice (the 2026-12-31 freeze lift removed the policy
   block, but target selection is still required).
2. The released surface is stable: the current release is cut and there is no
   pending breaking redesign.
3. Repository and site docs are synced with the released surface.
4. The portability matrix is current with the language semantics it scores.
5. `api abi` is decided and merged as an opt-in C ABI v1 feature with its scope
   recorded (`0.19.0`).

As of `0.20.0`, prerequisites 2–5 hold: the released surface is cut with no
pending breaking redesign, repository and site docs are synced, the portability
matrix matches current semantics, and `api abi` is merged. Only prerequisite 1
(explicit owner target selection) remains for any future target addition.

## Future target definition of done

A future target is done only when every item below is satisfied. The counts and
subset names refer to the current five-target baseline and must be refreshed if
the suite grows first.

- [ ] Full parity on the conformance suite: all 51 conformance files (183
      `:: test` declarations at the current five-target baseline) pass on the
      target's native runner.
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
