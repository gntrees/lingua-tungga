# Project status

Current state and work order for Lingua Tungga. Historical plans and decision
ledgers live in [`engineering/archive/`](archive/); the language specification is
[`docs/spec.md`](../docs/spec.md).

## Snapshot (2027-01-02, 0.20.0 plus Wave 2 unreleased)

- **Wave 2** is implemented on the integration branch: transparent erased
  **Type alias** declarations, literal `match` patterns, comparison
  auto-propagation for numeric `Result` operands, `hex`/`base64`, Option/Result
  combinators, contextual `utf8.parse`/`utf8.parse_bool`, extra `expect` shape
  predicates, host-only `Decimal`/`Bytes`/`JsonNumber` values in `lt call` and
  pure-LT config overlays, and shared-catalog verification helper/host-value
  parity across the verifier interpreter and five target harness generators.
- `0.20.0` is the release baseline: breaking v6 **Exposure**/**Use
  declaration**/RHS contract modifiers, **Project profile**s with **Config
  overlay**s and `lt.lock` v3, `lt run` project scripts, `lt call` (interpreter
  plus `--target ts|py|go|c|rs` host runners via the shared `lt-interp` crate),
  explicit stdlib packages, native packages/plugins, v5 low-level types, and the
  opt-in `api abi` C ABI v1 refinement.
- All five targets pass conformance, and the D12 verification pilot gate is
  complete (`2b0092d`; `gntrees-sql-builder` PR #60).
- The feature freeze / pilot-driven policy was **lifted on 2026-12-31**; the
  pilot remains the first real user and useful validation input, not a gate.
- Target expansion is allowed by policy but not planned or selected; see
  [`engineering/target-readiness.md`](target-readiness.md).
- The post-0.18.0 test-reliability program closed on 2026-12-31: all 14
  workspace crates had current audit reports at that tree, every accepted
  `blocker`/`should` finding is covered by a regression test at an **Approved
  seam**, and the `lt-interp`/`lt-wasm` direct seam suites plus the
  TDD-for-change evidence rules are in place (`engineering/audit/README.md`).
  Project profiles and v6 landed after that audit pass, so the units they
  changed are due for another audit pass under the same policy.
- Dependency management v2 (backtracking resolver, sparse registry with trust
  hooks, workspaces) shipped in #195; Project profiles extended the lockfile to
  v3 with one graph per effective profile stack. Multi-version per source
  remains deferred to Phase 5.

## Component status

| Layer | Condition |
|---|---|
| `lt-syntax` — lexer, AST, parser, formatter | done (v6 syntax) |
| `lt-hir` — package = module, checker, privacy, exposure, naming | done (v6 Exposure) |
| `lt-ir` — struct/function/binding/test | done |
| `lt-emit-ts` / `lt-emit-py` / `lt-emit-go` / `lt-emit-c` / `lt-emit-rs` | done; emit + golden + runners |
| `lt-cli` — commands, profile selection, output naming, `api` manifest, LSP | done |
| `lt-interp` — shared IR interpreter + JSON codec | done (#251) |
| `lt-pkg` — manifest, profiles, pure-LT config, resolution, lock v3, registry/trust, workspace, vendor, scripts | done |
| `lt-playground` / `lt-wasm` — gallery, browser compiler | done |
| `lt-verify` — Tier 1–4, native five-target harnesses | done; pilot-validated |
| Corpus — conformance, examples, playground, golden | migrated to v6 |
| Local gate (`scripts/check.sh --full`) | green: fmt, clippy, workspace tests, five-target conformance, C/Rust consumers, playground + diagnostics |

## Remaining work order

1. **Rerun affected code audits.** Project profiles and v6 changed the syntax,
   checker, IR, emitters, package/lock, CLI, playground, wasm, and verification
   surfaces after the 2026-12-31 audit pass; rerun those units per
   [`engineering/audit/README.md`](audit/README.md) before relying on that
   baseline for the next feature cycle.
2. **Dependency management v2 Phase 5.** Multi-version per source remains an
   outline pending real demand.
3. **Feature candidates (open).** Manual `equals` override (`Eq`/`Ord` are
   locked as non-overridable) and external schema codegen remain unshipped.
   With the freeze lifted, new feature proposals are allowed; stale candidates
   removed after the 0.17.2 audit already ship (`Ordering`, qualified builtin
   calls, `enum Value` + `json`, nested `match` patterns, `Map`/`Set` in the
   API surface, `api abi` in 0.19.0).
4. **Target expansion (allowed, not planned).** Entry prerequisites and the
   future definition of done are in
   [`engineering/target-readiness.md`](target-readiness.md).

## Locked direction

1. **The first user is the author.** Pilot project: SQL builder in
   `gntrees-sql-builder`, rewritten in `.lt` on a new branch for the
   TS/Python/Go targets only; `main` in that repo keeps the old generated
   languages. The pilot is pinned to `0.17.3` (#55).
2. **Feature work is driven by concrete gaps or proposals**, with pilot
   findings as useful validation input rather than a gate.
3. **Compatibility: no promise until 1.0.** After 1.0, released feature meaning
   is locked and additions go into minor versions. Before 1.0, semantic changes
   are allowed but must be recorded in `CHANGELOG.md` and reflected in
   playground evidence.
