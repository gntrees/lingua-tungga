# Verification spike — Tiers 1–4 prototype

Standalone prototype of the verification design in
[`engineering/archive/formal-verification-design.md`](../../engineering/archive/formal-verification-design.md).
It lives under `spikes/` and does **not** modify the `lt` compiler, its
grammar, or the `lt` binary. It parses an LT-shaped core language with the
ghost forms from the design (`requires`, `ensures`, `decreases`, `assume`,
`invariant`, `spec`, `refine`, `verify.model`) and runs the four tiers with the
same statuses and receipt shape.

## Run

Requires Node 22 (runs `.ts` directly; no build step, no dependencies).

```sh
cd spikes/verify

# Tier 1 + Tier 2 by default
node src/cli.ts --json examples/contracts.lt

# Each tier
node src/cli.ts --level contracts --seeds 200 examples/contracts.lt
node src/cli.ts --level model examples/models.lt
node src/cli.ts --level smt --solver builtin examples/contracts.lt
node src/cli.ts --level smt --solver builtin examples/refine.lt

# Emit a target TypeScript property-test file and run it with node --test
node src/cli.ts --emit-tests -t ts --out /tmp/verify-tests examples/refine.lt
node --test /tmp/verify-tests/verify_refine_lt.test.ts

# Self-tests
node --test test/*.test.ts
```

Exit codes: `0` no error-level obligation, `1` at least one error-level
obligation (after `--strict` / `--allow-unproven`), `2` usage/solver error.

## Tier coverage

| Tier | Implementation | Files |
|---|---|---|
| 1 — contracts → property tests with shrinking | Deterministic seed per file+procedure (sha256 → mulberry32), accepted-count accounting (`--seeds`, `--fuzz`), `min_accepted = min(100, max(1, floor(attempts/10)))`, `under-sampled` = `unknown`, zero accepted = `failed` (`no_accepted_samples`), greedy shrinker, `tested` pass status (never `proven`), `witness_input`, `--emit-tests` target TS output | `src/property.ts` |
| 2 — model checking | Explicit-state BFS over `verify.model`, structural-equality visited set, shortest action trace, `proven` only on exhaustive exploration, limits (`max_states` default 100000, optional `max_depth`), `model_only` label, `called_procedures` from real package calls (including `init`), fuel exhaustion → `unknown: fuel`, compiler-side interpreter (`lt-ir` stand-in) | `src/model.ts`, `src/runtime.ts` |
| 3 — SMT discharging | Symbolic execution over contracts/functions with path conditions, loop invariants (entry/preserve/exit via havoc, ids `#loop[line].*`), pure non-recursive call inlining (budget → `unknown: inlining`), recursion → `unknown: recursion`, missing loop invariant → `unknown: loop`, truncating `/`/`%` only constant-folded or exact symbolic division (other symbolic division → `unknown: division`), vacuity check (`unsatisfiable_requires`), counterexamples. `--solver builtin` uses the spike's own quantifier-free linear integer solver (DNF + Fourier–Motzkin over rationals; integer counterexample search, otherwise `unknown` — sound, incomplete) | `src/solver.ts` |
| 4 — refinement types | `Name :: refine Base where pred`, generated `check_<type>` runtime constructor returning `Option`, return-position refinement obligation proved/disproved by Tier 3 (`#refine[ret]`; empty body → `unknown: no_return_path`), refined parameter predicates assumed for private proofs, no literal-pattern/match change, `api` parameter rejection (`refined_param_rejected`, including types transitively containing a refined or invariant-bearing type), enum/struct `invariant` parsing and runtime `check_<type>` validation. Symbolic narrowing of a `check_<type>` call itself is not modeled (only parameter predicates/path conditions) | `src/lang.ts`, `src/solver.ts`, `src/runtime.ts` |

The receipt uses the design's fields: `sources[]` with `sha256`/`spec_sha256`,
`targets[]`, `solver`, `model_checker`, `witness_input`, and obligations with
qualified ids (`#requires[n]`, `#ensures[n]`, `#loop[line].entry|preserve`,
`#refine[ret]`, `#param[name]`, `#model`), `status`, `trivially_satisfied`,
`counterexample`, `assumptions`, `reason`, plus Tier 1 `targets` entries
(`seed`, `attempts`, `accepted`, `min_accepted`, `shrunk_input`).

## Scope and deliberate limits of the spike

- The language subset is LT-shaped, not full LT: one package per file, no
  imports/generics/handles/match/`?`/JSX/templates, unbounded integers in the
  interpreter (fixed-width overflow side conditions from D2 are designed but
  not encoded in this prototype), structs/enums/Option/Result/List, `if`,
  `while`, lambdas, functions.
- Solver: the spike's `--solver builtin` is a sound but incomplete
  quantifier-free linear integer checker. External `z3` is not wired: passing
  `--level smt` without `--solver builtin` exits 2, matching D10's
  no-silent-downgrade rule. A compiler integration would swap the built-in
  solver call for the SMT-LIB encoder + external `z3`.
- Tier 2 interprets real package procedures through `src/runtime.ts`; compiler
  integration replaces it with the `lt-ir` interpreter from D4.
- `--emit-tests` writes a TS test that invokes the spike's Tier 1 runner for
  the file; it is not yet five-target emission.
- `assume` clauses are conjoined into proof preconditions and turn proven/
  tested obligations into `assumed` (listed in the receipt); private-only
  enforcement is not yet type-checked.
- `ensures true` is reported with `trivially_satisfied: true` and counted as a
  vacuous-contract warning; non-trivial contracts are not flagged.
- `spec_sha256` hashes the whole file with comments and whitespace removed
  (conservative: any spec edit changes it); compiler integration narrows it to
  ghost forms.
- Struct/enum `invariant` clauses are parsed and the generated `check_<type>`
  constructor validates them, and `api` parameters transitively containing one
  are rejected; construction-site proof obligations are not yet emitted
  separately.

These limits are the remaining compiler-integration work; the spike exists to
validate the algorithms, receipt shape, and agent feedback loop end to end.
