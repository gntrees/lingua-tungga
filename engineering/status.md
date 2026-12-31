# Project status

Current state and work order for Lingua Tungga. Historical plans and decision
ledgers live in [`engineering/archive/`](archive/); the language specification is
[`docs/spec.md`](../docs/spec.md).

## Snapshot (2026-12-31, after 0.19.0 and #251)

- `0.19.0` is the release baseline: import v5 with explicit stdlib packages,
  native packages/plugins, v5 low-level types, and the opt-in `api abi` C ABI v1
  refinement. On `main` after `0.19.0`, `lt run` project scripts and `lt call`
  (interpreter plus `--target ts|py|go|c|rs` host runners via the shared
  `lt-interp` crate) landed in #251 under `CHANGELOG.md` `## Unreleased`.
- All five targets pass conformance, and the D12 verification pilot gate is
  complete (`2b0092d`; `gntrees-sql-builder` PR #60).
- The feature freeze / pilot-driven policy was **lifted on 2026-12-31**; the
  pilot remains the first real user and useful validation input, not a gate.
- Target expansion is allowed by policy but not planned or selected; see
  [`engineering/target-readiness.md`](target-readiness.md).
- Audit backlog is open after import v5, explicit stdlib packages, native
  packages, and `api abi`: `lt-hir`, `lt-ir`, the five emitters, `lt-cli`, and
  `lt-pkg` reruns are pending (`engineering/audit/README.md`). `lt-syntax`,
  `lt-playground`, and `lt-wasm` also need a coverage check for related edits.
- Dependency management v2 (lock v2, backtracking resolver, sparse registry with
  trust hooks, workspaces) shipped in #195; multi-version per source remains
  deferred to Phase 5.

## Component status

| Layer | Condition |
|---|---|
| `lt-syntax` — lexer, AST, parser, formatter | done |
| `lt-hir` — package = module, checker, privacy, naming | done |
| `lt-ir` — struct/function/binding/test | done |
| `lt-emit-ts` / `lt-emit-py` / `lt-emit-go` / `lt-emit-c` / `lt-emit-rs` | done; emit + golden + runners |
| `lt-cli` — commands, output naming, `api` manifest, LSP | done |
| `lt-interp` — shared IR interpreter + JSON codec | done (#251) |
| `lt-pkg` — manifest, resolution, lock v2, registry/trust, workspace, vendor, scripts | done |
| `lt-playground` / `lt-wasm` — gallery, browser compiler | done |
| `lt-verify` — Tier 1–4, native five-target harnesses | done; pilot-validated |
| Corpus — conformance, examples, playground, golden | migrated to v5 |
| Local gate (`scripts/check.sh --full`) | green: fmt, clippy, workspace tests, five-target conformance, C/Rust consumers, playground + diagnostics |

## Remaining work order

1. **Audit reruns.** Complete `code-audit` per stale unit in
   [`engineering/audit/README.md`](audit/README.md), starting with `lt-hir` and
   `lt-ir`, then emitters, `lt-cli`, and `lt-pkg`; one unit per session, fixes
   as ordinary reviewed PRs.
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
