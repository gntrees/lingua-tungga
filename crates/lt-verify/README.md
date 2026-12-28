# lt-verify

Pure-Rust, std-only port of the LT verification spike (`spikes/verify/`), covering
Tiers 1–4 of `engineering/formal-verification-design.md`:

- **Tier 1 — contracts → seeded property tests**: deterministic per-file+procedure
  seed (`SHA-256(file|procedure|idx)` → low 32 bits LE → mulberry32), type-directed
  sampling, accepted-count accounting (`--seeds`, `--fuzz`, default budget 1000),
  greedy shrinking, `tested`/`failed`/`unknown` statuses (`no_accepted_samples`,
  `under-sampled`), and `witness_input` for `api` procedures.
- **Tier 2 — explicit-state model checking**: BFS over `verify.model`, canonical
  state deduplication, shortest action trace, `max_states`/`max_depth` limits,
  `called_procedures` / `model_only`, fuel exhaustion (`unknown: fuel`), and
  `model_error` for malformed models (e.g. non-`Option` `step`).
- **Tier 3 — symbolic execution + builtin linear solver**: exact rational
  Fourier–Motzkin over DNF (sound/incomplete with integer counterexample search),
  truncating constant `/` and `%`, only integral linear symbolic division (else
  `unknown: division`), loop invariants (`#loop[line].entry|preserve|exit`),
  recursion (`unknown: recursion`), missing loop invariant (`unknown: loop`),
  inlining budget (`unknown: inlining`), nonlinear preconditions reported unknown,
  requires vacuity (`unsatisfiable_requires`), and `assume` propagation
  (`assumed` + locations).
- **Tier 4 — refinement types**: `refine Base where pred`, runtime-generated
  `check_<type>` constructors returning `Option` (also for struct/enum
  invariants), return refinement obligations (`#refine[ret]`, empty body →
  `no_return_path`), refined parameter predicates assumed in proofs, and `api`
  parameter rejection (`refined_param_rejected`) for refined/invariant-bearing
  types transitively.

The crate is standalone: its `Cargo.toml` includes an empty `[workspace]` table
so it builds inside the repo before being wired into the root workspace. It has
no external dependencies and needs no `z3` binary (`--solver builtin` implements
the spike's linear solver).

## CLI

```sh
cargo run --manifest-path crates/lt-verify/Cargo.toml -- [verify] \
  [-t ts] [--out DIR] [--strict|--allow-unproven] \
  [--level contracts|model|smt|all] [--solver builtin] \
  [--seeds N] [--fuzz] [--json] [--emit-tests] <file...>
```

Defaults: `--level` runs `contracts` + `model`; Tier 1 attempts = 1000;
`min_accepted = min(100, max(1, floor(attempts/10)))`. `--level smt`/`all`
requires `--solver builtin` (otherwise exit 2, no silent downgrade).
`--strict` and `--allow-unproven` are mutually exclusive (exit 2). Exit codes:
`0` no error-level obligation, `1` at least one error-level obligation after
flag handling, `2` usage/internal/solver error.

Receipt JSON mirrors the spike: `version`, `sources[]` (`path`, `sha256`,
`spec_sha256`), `target_semantics`, `targets[]`, `solver`, `model_checker`,
`witness_input`, and `obligations[]` with qualified ids, statuses,
`trivially_satisfied`, counterexamples, assumptions, reasons, and Tier 1
per-target entries (`seed`, `attempts`, `accepted`, `min_accepted`,
`shrunk_input`).

### `--emit-tests`

Writes `out/verify_<sanitized-file>.test.ts` per input. The generated file is a
`node --test` test that invokes the built `lt-verify` binary with
`--json --level contracts` (plus any `--seeds`/`--fuzz` flags used at emit
time) and asserts exit code 0 (so a failing contract makes the generated test
fail). It defaults to the emitting binary's absolute path; override with
`LT_VERIFY_BIN=/path/to/lt-verify`.

```sh
cargo build --manifest-path crates/lt-verify/Cargo.toml
crates/lt-verify/target/debug/lt-verify --emit-tests -t ts --out /tmp/vt \
  spikes/verify/examples/refine.lt
node --test /tmp/vt/verify_refine_lt.test.ts
```

## Tests

```sh
cargo test --manifest-path crates/lt-verify/Cargo.toml
```

`tests/verify.rs` ports all 13 scenarios from
`spikes/verify/test/verify.test.ts` using fixtures copied into
`tests/fixtures/`; core tests are pure Rust. The generated-TS test is exercised
under `node --test` only when `node` is available.

## Deliberate limits (same as the spike)

- LT-shaped subset, not full LT: one package per file, no imports/generics/
  handles/match/`?`/JSX/templates; unbounded `i64` values (fixed-width overflow
  side conditions from D2 are not encoded).
- `spec_sha256` hashes the whole file with `//` comments and whitespace collapsed
  (conservative, matching the spike).
- Symbolic narrowing of `check_<type>` calls is not modeled (only parameter
  predicates and path conditions); struct/enum construction-site obligations are
  not emitted separately.
- `assume` is conjoined into preconditions and marks passing obligations
  `assumed`; private-only enforcement is not type-checked.
- `decreases` is accepted syntax but not discharged; recursion is
  `unknown: recursion`.
- `--emit-tests` generates a single TypeScript target invoking the built binary,
  not five-target source emission; external z3 is not wired (`--solver builtin`
  only).
