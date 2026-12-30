# Formal verification for Lingua Tungga — locked design

Status: **locked design + pre-pilot amendment, implemented and pilot-validated**
(grilling 2026-12; amendment 2026-12-29; D12 pilot gate 2026-12-30). Implementation progress is tracked in the checklist at the end of
this file; prototypes do not count as complete until the native items checked
there pass. Target horizon: after the v5.0 low-level-types redesign, so the
spec fragment talks about fixed-width integers (`I64`, `U64`, …), not removed
`Int`.

Grounded in the current pipeline (`lt-syntax` → `lt-hir` → `lt-ir` → per-target
emitters), the `api` contract surface, `lt test` conformance, and the rule that
LT-level operations have no traps (§15). Prior art reviewed: Lean-style
dependent types, and Blood (<https://blood-lang.org>, pre-alpha) as the
pragmatic opposite pole. Blood's four verification layers — `where` refinement
types, runtime `requires`/`ensures`, the `pkg/verify` state-model checker, and
seeded property tests with shrinking — motivate D8/D9 and the tier order in §7.

Repo process constraint (§9b of PLAN.md): feature freeze / pilot-driven work.
This is a user-facing LT feature, but it must be validated first as an internal
tool on the pilot (`gntrees-sql-builder`) before it ships.

## 1. Problem

Tests only cover the inputs someone thought to write. An agent's typical
failure is plausible-looking code that is wrong on the unconsidered branch —
an off-by-one, an overflow, a violation of an invariant like
`parts.len() == values.len() + 1`, an unhandled `None`. Review catches some of
it; tests catch less.

Formal verification adds the missing feedback loop: the agent states the
property, the machine either proves it for all inputs or hands back a concrete
counterexample. That is a far better signal than "test failed".

LT is unusually well placed for this:

- **Checked arithmetic already** turns overflow into a `Result`, so there is a
  natural obligation to discharge instead of an assumption to make.
- **No traps in LT semantics** apart from host limits (§15), so the proof
  model matches the language.
- **One source, five targets** means a proof at LT level is paid once, not
  five times.
- **Conformance already** validates that the five backends agree; contract
  extraction can reuse that harness.

## 2. Why not Lean — and what to take from Blood

A dependently typed core with tactic proofs (Lean-style) is the wrong first
step here:

- Agents are unreliable at writing proofs and tactics; they hallucinate
  lemmas, and a failed proof gives poor repair signal compared to a solver
  counterexample.
- A proof kernel becomes a second trusted base on top of the type checker.
- Most of the properties that stop real bugs (bounds, length invariants,
  non-negativity, round-trip, sortedness, overflow-freedom) are decidable by
  an SMT solver over a small fragment, with no proof terms.
- The guarantee would still stop at the emitter boundary, so a big kernel buys
  little unless every backend's lowering is also verified.

Blood is the useful counter-example: it is *not* Lean-style. Its "built-in
verification" is four pragmatic layers:

| Blood layer | What it actually is |
|---|---|
| `where` refinement types (`type Month = u8 where …`) | guard narrowing; the checker proves what it can, otherwise the constructor traps or `Month.check` returns `Option` |
| `requires` / `ensures` | **runtime** entry/exit contracts that trap (`RequiresViolation` / `EnsuresViolation`); the docs call them "not a general static proof system"; they also feed the bounds prover and optimizer |
| `pkg/verify` (`verify.Model`, `try_explore`) | explicit-state model checking with an exhaustive verdict (`verify.Proof.Proved`) or the **shortest action trace** to a violation |
| `test "…" (seed, mut random: std.Tape)` + `--fuzz` | seeded property tests with shrinking to a minimal failing input |

What to take, adapted to LT's constraints:

- **Take**: models/refinements as ordinary source; model checking as a
  first-class verification path; shrinking in extracted property tests;
  shortest-trace counterexamples.
- **Reject**: trap-based contracts. Blood is native, no-GC, pre-alpha and treats
  violation as a trap. LT is five host libraries with no traps in LT semantics
  (§15) and parity as a hard rule. Every check moves to compile time or the
  generated test suite; nothing is emitted into `lt build` output.

So: **specifications are ordinary LT expressions in a pure, total subset**;
obligations are discharged by model checking, SMT, or conformance property
tests, plus a tiny proof escape hatch for the residual. Refinement types are a
candidate later layer (D8).

## 3. Design decisions

All decisions below are locked by the grilling rounds (ledger in §9).

### D1 — Spec is a ghost subset of LT, inline on procedures

Contracts are written with the same expressions, literals, `match`, struct/
enum constructors, `if`, and procedure calls as LT. A spec expression must
type-check under the *spec rules* (§5), which reuse ordinary LT expression
syntax and types but **override** partial operations: most importantly `xs[i]`
has result type `T` with the side condition `i < len` (ordinary LT gives
`Option<T>`), so no `?`/`match` is needed in a spec. Contract clauses are
attached inline to the procedure signature; `invariant` clauses attach to
`api struct`/`api enum` declarations or to a loop. No separate `.ltspec` files,
no separate DSL, no separate `contract { }` block.

Consequence: an agent already knows the syntax; no separate parser or
pretty-printer for specs; `lt fmt` formats them like any other expression.

### D2 — Spec integers are mathematical (`Z`), runtime integers are fixed-width

Inside `requires` / `ensures` (and, when Tier 5 arrives, proof blocks) and the
Tier 3 SMT solver, `+ - * / %` and comparisons on integer values are **total,
exact, unbounded integer arithmetic**. `/` truncates toward zero; `%` is the
truncated remainder with the dividend's sign — the same sign rule as runtime
LT (`-7 / 2 == -3`, `-7 % 2 == -1`; `docs/spec.md` §8). There is no `Result` in
spec arithmetic. Spec-only built-in names are `Z` and `Nat` (`Nat` is `Z` with
`>= 0`). They cannot appear in ordinary procedure signatures; only `spec`
helper signatures and spec expressions may use them. When implemented they are
added to the reserved built-in type names (`docs/spec.md` §17), so
`Z :: struct` and `Nat :: enum` stop being legal user declarations; until then
they are contextual spec names only.

Model checking (Tier 2) and property tests (Tier 1) operate on the runtime
fixed-width values as they are, not on `Z`.

The bridge back to runtime is an obligation, not a coercion:

- A spec expression may mention any fixed-width runtime value; reading it is
  total (`x: I64` is an exact `Z`).
- Writing back to a fixed-width position in the implementation creates an
  **overflow obligation**: the value is in range for the target type.
- Runtime checked operations are partial functions encoded with explicit side
  conditions over `Z`, and the spec can use the exact mathematical result only
  when those side conditions hold: `int.add/sub/mul(a, b) = Ok(r)` requires `r`
  in the target fixed-width range and `r == a + b` (resp. `-`, `*`);
  `int.neg(a) = Ok(r)` requires `a != MIN` and `r == -a`; `int.div(a, b) =
  Ok(q)` requires `b != 0`, not `(a == MIN && b == -1)`, and `q` in range with
  `q == a / b` (truncation toward zero); `int.rem(a, b) = Ok(m)` requires
  `b != 0` and `m == a % b` (dividend sign; `MIN % -1 == 0` is a valid
  remainder and is not an error).
  Where `MIN`/range differ per width, they are the bounds of the runtime type.

This is deliberate: proving that a checked operation never returns `Err` is one
of the highest-value properties an agent can establish.

### D3 — Erasure: generated code and the default API surface do not change

Specs are ghost code and are erased from codegen. No runtime assertion, no
extra parameter, no change to the target signature. This deliberately rejects
Blood-style trap semantics for `requires`/`ensures`: a failing contract is never
a runtime trap in generated code. Any assertion a contract implies exists only
in `lt test` output (extracted tests) or in the verifier's report. Consequences:

- A caller of an `api` procedure from another host language gets no check unless
  the host asks for one; D3 keeps the current "no runtime" promise intact.
- Contracts appear only in the verification receipt (§6), never in generated
  code and never in the `lt api` manifest in this scope. Extending `lt api` is
  a separate opt-in deferred with the badge.
- No `api(checked)` boundary mode and no `verified` badge in `lt api` in this
  scope. The receipt is a separate artifact linked from CI, not part of the
  manifest. Both are deferred until after the pilot.

### D4 — Verification lives before emit, and the guarantee is target-independent

The checking pass runs on the ordinary typed/lowered form in `lt-hir`/`lt-ir`,
after name resolution, type checking, and exhaustiveness, before any emitter.
A verified procedure is verified once for all five targets.

The guarantee is explicitly **conditional on backend faithfulness**. The trusted
base is:

1. lexer/parser/type checker (as today),
2. the spec-expression evaluator semantics (D2),
3. the compiler-side model interpreter over `lt-ir`: a pure, deterministic
   evaluator of runtime LT value semantics (checked fixed-width ops, `Decimal`,
   text/`Bytes`, collections, structs/enums, `match`, `Option`/`Result`) used
   by Tier 2; it must match backend semantics (covered by the conformance
   suite),
4. the external SMT solver and the obligation encoder (SMT-LIB) — Tiers 3–4
   only (Tier 4 inherits Tier 3's solver trust),
5. each backend's lowering of the *verified subset* (checked ops, `match`,
   indexing, collection length, field/constructor layout),
6. the test harness used for extracted tests.

(3) and (5) are exactly what the existing conformance suite is for; the plan is
to have it cover every construct in the verified subset, not to formalise the
emitters.

### D5 — Statuses; `tested` is not proof, failed `api` is

Verification is opt-in per package: a package opts in by containing at least
one ghost spec form (`requires`/`ensures`/`decreases`, an invariant clause,
`refine`, `verify.model`, or a `spec` helper). `lt verify` checks every opted-in
package in its scope and silently skips packages with no ghost spec form
(contracts still type-check in `lt check`). Once a procedure carries a contract,
a `failed` obligation is an **error-level** finding for `api`/`export` and
model obligations (blocking unless `--allow-unproven`) and a warning-level
finding for private procedures (`--allow-unproven` downgrades all `failed`
obligations to warnings). `--strict` does not change `failed`. Every obligation
reports one of:

| Status | Meaning | Compiler behaviour |
|---|---|---|
| `proven` | Model checker or SMT solver discharged it | pass |
| `tested` | Tier 1 property tests passed with at least `min_accepted` accepted samples (never a universal proof) | pass; not promoted to `proven` |
| `failed` | Solver/model checker found a counterexample; Tier 1 found zero accepted samples (`no_accepted_samples`); SMT proved `requires` unsatisfiable (`unsatisfiable_requires`) | **error** for `api`/`export` (and model obligations), warning for private; `--allow-unproven` downgrades all to warnings |
| `unknown` | Timeout, out of fragment, unsupported construct (`unknown: generic`, `unknown: loop`, `unknown: recursion`, `unknown: inlining`, `runner-unavailable`), under-sampled tests, hit model limit | warning; obligation is handed to test extraction (Tier 1); error with `--strict` |
| `assumed` | Explicit `assume`, including any obligation whose proof transitively relies on one | warning + listed in the receipt with the assumption location; error with `--strict` |

`--strict` turns every `unknown`/`assumed` obligation into an error (and every
`assume` anywhere, including private — see §4). `--allow-unproven` downgrades
`failed` contract/model obligations to warnings; it does not affect `tested`,
`unknown`/`assumed`. The two flags are mutually exclusive (using both is a
usage error, exit 2). There is no silent downgrade of `failed` to `unknown`,
and no silent downgrade of a requested SMT level to `unknown` when the solver
is missing (D10).

### D6 — Specs are frozen artifacts

The agent most likely to edit a spec is the agent that just failed to satisfy
it. Two mechanisms, both required:

- The receipt records `spec_sha256`: a hash of the normalised spec clauses of
  the file.
- CI compares the normalised spec against the PR base and labels the PR
  `contract-change` when specs changed. It does not auto-block, but the change
  must be reviewed as a contract change, not repaired silently.

The verifier itself never rewrites specs.

### D7 — Vacuity is reported

`ensures true` is trivially satisfied and proves nothing: it is reported as
`proven` with `trivially_satisfied: true` and a `vacuous contract` warning for
`api`/`export`. `requires false` is not a trivial pass; it is `failed` — as
`unsatisfiable_requires` when SMT proves it (Tier 3), or as
`no_accepted_samples` when Tier 1 exhausts its budget with zero accepted
samples (see Tier 1). Both are error-level for `api`/`export` and warnings for
private, downgradable with `--allow-unproven`. Every obligation carries
`trivially_satisfied: bool`. The receipt includes a `witness_input` per `api`
procedure where Tier 1 found an accepted sample.

### D8 — Refinement types are a static-only candidate (later tier)

Blood's `where` refinement has the right shape for LT data models (`Month` is
`1..=12`), but its constructor traps. Proposed LT form, name-first like every
LT declaration:

```lt
export Month :: refine U8 where self >= 1 && self <= 12
```

- **Allowed bases**: fixed-width integers (`U8…I64`, `U128`, `I128`),
  `Utf8`, `Ascii`, `Bytes`. Not `Bool`, not `Decimal<S, W>` (Tier 3 has no
  Decimal encoding yet), not `JsonNumber`, not collections, not structs
  (collections and structs use invariant clauses, §4).
- **Construction**: the fallible entry is a generated package-level procedure
  `check_month :: (n: U8) -> Option<Month>` in the refined type's package
  (snake_case `check_<type>`; a normal runtime function doing explicit
  validation, not a contract assertion). LT has no `Type.procedure` call and no
  positional `Month(n)`, so `check_month(n)` is the only public constructor.
  Inside a branch where the prover knows `n >= 1 && n <= 12`, `check_month(n)`
  narrows to `Some(n)`. An unproven construction is a verification error
  reported by `lt verify --level smt` (error-level for `api`/`export`, warning
  for private), not by `lt check`/`lt build`, which stay solver-free.
- LT has no literal patterns (`docs/spec.md` §7), so refinement does **not**
  change `match` exhaustiveness. The benefits are prover narrowing and checked
  construction.
- The refinement is erased (it is a `U8` at runtime, and in `Option` layout).
  A refined type is rejected in an `api` **parameter** position if the parameter
  type is or transitively contains one through struct fields, enum payloads,
  type arguments, or fixed arrays (all named `api` types close; hosts could pass
  invalid values otherwise). This holds in every boundary mode: `api(trap)`
  performs no user predicate check and does not lift it. Refined types may
  appear in `api` results; the validated constructor takes the base type and
  returns `Result`/`Option` of the refined type.
- This depends on the Tier 3 static prover and narrowing; it is a candidate,
  not a Tier-1 deliverable.

### D9 — Model checking is a first-class verification path

LT is pure and data-only, so finite-state models can be explored without an
SMT solver, and the counterexample is a **shortest action trace** an agent can
replay. Blood's `verify.Model` is trait/impl based; LT has no user-defined traits or
`impl` blocks (only the built-in `Eq`/`Ord`/`Display` traits), so the model is
an ordinary named package item of a ghost declaration form:

```lt
airlock :: verify.model {
  state: AirlockState
  action: Action
  init: [AirlockState(state: State(inner: Door.Shut, outer: Door.Shut))]
  actions: (s: AirlockState) -> List<Action>
  step: (s: AirlockState, a: Action) -> Option<AirlockState>
  check: (s: AirlockState) -> Bool
  limits: Limits(max_states: 50000)   // optional per-model override
}
```

Locked semantics:

- **The model exercises real code.** `step`/`check` are procedures or lambdas
  that may call package procedures, including `api` procedures. Execution runs
  in the compiler-side `lt-ir` interpreter (D4 item 3) — no target toolchain and
  no solver — whose semantics cover pure LT values and operations (fixed-width
  checked ops, `Decimal`, text/`Bytes`, collections, structs/enums, `match`,
  `Option`/`Result`). Models may execute any pure LT procedure over the model
  state/action types (recursion is allowed); each transition has a fixed step
  (fuel) budget, and exhaustion is `unknown: fuel`. The receipt records every
  non-ghost procedure called during exploration. A model that calls no
  non-ghost procedure is labelled `model-only`: it is a valid design model, but
  it does not count as proof of any `api` procedure.
- **State and actions** are structural `Eq` values without `Handle` or
  procedures. Collections are allowed; unbounded growth simply hits a limit.
- **A model is its own obligation**, id `<pkg>.<name>#model`; it does not mark
  the `api` procedures it calls `proven` (finite-state safety is not a
  universal contract). A model success is `proven` for the model obligation
  only. A `failed` model is error-level like an `api` failure (blocking unless
  `--allow-unproven`); a limit hit is `unknown` (error only with `--strict`).
- **Exhaustive exploration** of the reachable state graph: `proven` only when
  the whole reachable set was checked; `failed` carries the shortest trace
  (`["inner", "outer"]`), the violated `check` name, and the state; hitting a
  limit is `unknown` with the limit named, never `proven`.
- **Limits**: default `max_states = 100_000`, `max_depth` unlimited; per-model
  override inside `verify.model`. A truncated exploration is `unknown` and does
  not block unless `--strict`.
- Only ordinary LT values and procedures: no new trait, no `impl`, no solver
  dependency, erased from codegen like every other spec.
- `lt verify --level model` runs these; the receipt records `kind: "model"`,
  the called procedures, and a trace counterexample (§6). Suits state machines,
  validators, business rules, and the pilot's SQL-builder AST.

### D10 — CLI boundary: `lt check` is type-only, `lt verify` defaults solver-free

- `lt check` type-checks contracts and model declarations like any other
  syntax, but emits **no proof warnings**. Verification is opt-in via
  `lt verify`.
- `lt verify` default runs `contracts` + `model`. `--level smt` / `--level all`
  are opt-in (`all` = `contracts` + `model` + `smt`; Tier 4 refinement checks
  run as part of `smt` once implemented).
- Level→tier mapping: `contracts` = Tier 1 property tests; `model` = Tier 2;
  `smt` = Tier 3 (and Tier 4 when it exists). `contracts` requires executing
  generated tests for a target: `-t <target>` (repeatable) selects targets;
  when omitted, all five targets run. It invokes the `lt test` harness in run
  mode (`--run`) for each selected target; if a target runner is unavailable
  (e.g. missing `vitest`/`pytest`/`go`/`cc`/`cargo`), that target's obligations
  are `unknown` (`runner-unavailable`, error with `--strict`), never silently
  skipped. `--emit-tests` only generates the test files under
  `out/verify/<target>` and does not run them or produce a proof receipt.
- The core `lt` binary has **no solver dependency**. Tier 3 uses an external
  `z3` binary from `PATH` (`--solver PATH` overrides the path), and the receipt
  records its version.
- `--level smt` / `--level all` without a usable `z3` exits with code 2 and a
  clear message — never a silent downgrade to `unknown`.
- Tier 1–2 must work with no `z3` installed.

### D11 — Contracts on generic procedures report `unknown: generic`

Generic procedures may carry contracts and pass type checking. In the first
implementation **all** generic contracts report an obligation with status
`unknown` and reason `unknown: generic`, regardless of declared trait bounds;
no trait axioms are encoded in Tier 3, and Tier 1 does not generate tests for
them. The obligation still appears in the receipt, and `--strict` treats it like
any other unknown. Proper handling is deferred until after the pilot.

### D12 — Pilot gates before the feature counts as validated

The pilot gates apply to the feature after compiler integration/fan-out, not
to the initial single-target spike in §7. The feature counts as validated only
when all three gates are met (gate numbers, and the D7/D9 default sample/model
limits, may be tuned after the first spike, recorded in the PR):

1. At least one real bug in `gntrees-sql-builder` is caught by `lt verify`
   before merge (or an explicit, recorded zero-finding result).
2. At least 5 `api` procedures carry contracts and/or at least 1
   `verify.model` covers a validator/AST state machine.
3. Tier 1 verification (`lt verify --level contracts -t ts`, i.e. generated
   tests executed through the `lt test` harness) runs within the agreed time
   budget (initial: under 60 seconds per run), and the agent uses the receipt
   in at least 3 task loops.

## 4. Surface syntax (locked shape; not implemented)

Attached to the procedure, before `{`; each clause is an LT expression. Multiple
clauses are conjuncts, order preserved for diagnostics.

```lt
export api clamp :: (x: I64, lo: I64, hi: I64) -> I64
  requires lo <= hi
  ensures out >= lo && out <= hi
  ensures out == x || out == lo || out == hi
{
  if x < lo { lo } else if x > hi { hi } else { x }
}
```

- `out` names the return value inside `ensures`. It replaces the earlier
  `result` choice after a fact check: `result` is a reserved pseudo-package
  (`result.map`, `docs/spec.md` §17) and local bindings resolve ahead of
  pseudo-packages, so an implicit `result` return binding would shadow those
  calls inside every contract.
- `decreases` names a measure for recursive procedures and loops; it is
  optional and defaults to partial correctness. Tier 3 accepts the clause but
  does not discharge recursion: a recursive procedure with a contract is
  `unknown: recursion` (see §5 and Tier 5). The shape:

```lt
export api sum_to :: (n: U64) -> Result<U64, NumError>
  ensures match out { Ok(s) => s * 2 == n * (n + 1), Err(_) => false }
  decreases n
{
  ...
}
```

- `assume P` is an explicit unproven claim, allowed only on private contracts
  and ghost (`spec`) helper procedures — never directly on an `api`/`export`
  contract. Every `assume` appears in the receipt with its location. Any
  obligation whose proof transitively relies on an `assume` (including an `api`
  obligation discharged through a private helper) is reported `assumed` rather
  than `proven`, and `--strict` makes every such obligation an error, including
  private ones.
- `spec` helpers are ghost procedures usable only from spec expressions:
  `helper :: spec (params) -> Ret { ... }`; they are erased, cannot be `api`,
  and may contain `assume`. Their signatures and bodies use spec types (`Z`,
  `Nat`, runtime types); ordinary procedures cannot name `Z`/`Nat` (D2).
- Loop invariants: `while cond invariant P { ... }` and
  `for x in xs invariant P { ... }` (optional `decreases M` before `{`:
  `while cond invariant P decreases M { ... }`). Supported in Tier 3 with three
  obligations (holds on entry, preserved by the body, usable on exit);
  `decreases` is optional and not discharged in Tier 3 (partial correctness).
  Scope: `P` may mention `cond` locals/mutable locals in scope before the loop
  and, for `while`, the variables read by `cond`; for `for x in xs`, `x` is
  **not** in scope in `P` — only `xs`, mutable locals declared before the loop,
  and the collection being iterated are. A contract-bearing procedure whose
  body contains a loop without an `invariant` reports `unknown: loop`.
  Procedures without contracts are not verified, and Tier 1 generated tests
  execute loops normally without needing an invariant.
- Struct/enum invariants are an `invariant` clause on an `api struct`/`api enum`
  declaration (private structs/enums do not take contracts):

```lt
export api Range :: struct {
  lo: I64
  hi: I64
} invariant lo <= hi
```

  Every construction (named args, literal construction, procedure result, and
  validated constructor) carries the obligation to preserve the invariant.
  A type with an invariant is rejected in an `api` **parameter** position if
  the parameter type is or transitively contains one through struct fields,
  enum payloads, type arguments, or fixed arrays (all named `api` types close);
  this holds in every boundary mode — `api(convert)` and `api(trap)` cannot
  check a user predicate without emitting code (D3). It may appear in `api`
  results. The validated constructor (same `check_<type>` convention as D8) is
  a generated package procedure taking the base field types and returning
  `Option<Type>`, e.g. `check_range :: (lo: I64, hi: I64) -> Option<Range>`.
- Contracts are allowed on procedures, and on `api struct`/`api enum` as
  above — e.g. the template invariant `parts.len() == values.len() + 1`. This is
  the single most valuable place for contracts in this repo.
- Specs on `api` are the default target. Specs on private procedures are
  allowed for proof decomposition via ghost `spec` helpers (erased, spec-only).
- Refinements (D8): `Month :: refine U8 where self >= 1 && self <= 12`.
- Models (D9): `airlock :: verify.model { … }` as a named package item; the
  receipt id is `<pkg>.<name>#model`.
- In the current scope the new forms are: contract clauses, invariant clauses,
  `refine`, `verify.model`, and `spec` helpers; all are ghost and erased from
  codegen. The Tier 5 `proof`/`lemma` block is deferred and is not part of the
  current syntax.
- Generic procedures may carry contracts, but the verifier reports
  `unknown: generic` (D11).

## 5. Verification fragment (Tier 3 SMT)

Decidable fragment, SMT-friendly:

| Construct | In spec | Notes |
|---|---|---|
| `Z`, `Nat` | yes | unbounded; `Nat` is `Z` with `>= 0` |
| `Bool`, `U8…I128` values read as `Z` | yes | no runtime types constructed here |
| `Utf8`, `Ascii`, `Bytes` | yes | length, concatenation, equality, scalar read; no regex |
| `List`, `T[N]` fixed arrays, `Set`, `Map`, `Dict` | yes | `len`; indexing is partial in LT (`Option<T>`) and appears in specs only as a total operation under the explicit precondition `i < len`; `Set` is not indexable; membership; sortedness of `Map`/`Set` |
| `Option`, `Result` | yes | constructors and `match` |
| structs/enums | yes | field access, variant destructing; `struct` equality as `==` |
| `if`, `&&`, `||`, `!`, comparisons | yes | |
| pure total non-recursive procedures | yes | inlined up to a fixed budget; beyond budget = `unknown: inlining` |
| checked ops | yes | overflow is a side condition; never assumed away |
| generics | no | `unknown: generic` for all generic contracts, regardless of bounds (D11) |
| recursion | no | Tier 3 reports `unknown: recursion`; `decreases` is accepted syntax but not discharged; induction is Tier 5 only; bounded unrolling is not in Tier 3 |
| loops, mutation, `?` | no | spec expressions are pure and total; implementation loops need `invariant` (otherwise `unknown: loop`), and `decreases` is not discharged |
| quantified expressions | limited | only bounded over collection length when the solver can handle it; otherwise `unknown` |

A spec expression that uses an unsupported construct is an `unknown` with an
explicit reason (`unknown: recursion`, `unknown: generic`, `unknown: loop`,
`unknown: inlining`), not a compile error.

## 6. CLI and obligation model

```
lt verify [-t <target>]... [--out DIR] [--strict | --allow-unproven]
          [--level contracts|model|smt|all] [--solver PATH]
          [--seeds N] [--fuzz] [--json] [pattern…]
lt verify --emit-tests -t <target>... [--out DIR] [--seeds N] [--fuzz] [pattern…]
lt check      # type checking only; contracts type-check but no proof warnings (D10)
```

- Default `lt verify` level: `contracts` + `model`. `--level smt` / `all`
  require an external `z3` (`--solver PATH` overrides the path); missing
  solver = exit 2, no downgrade.
- `--allow-unproven` downgrades `failed` contract/model obligations to warnings
  (exit 0 if nothing else errors); `--strict` promotes every `unknown` and
  `assumed` obligation to an error. Using both is a usage error (exit 2).
- Level→tier mapping: `contracts` = Tier 1, `model` = Tier 2, `smt` = Tier 3
  (plus Tier 4 when it exists), `all` = all of them. `contracts` invokes the
  `lt test` harness in run mode (`--run`) for each selected `-t` target (all
  five when `-t` is omitted); a target whose runner is unavailable makes that
  target's obligations `unknown` (`runner-unavailable`, error with `--strict`),
  never silently skipped. `--out DIR` sets the generation root (default
  `out/verify`). `--emit-tests` is generation-only: it writes test files under
  `out/verify/<target>` and does not execute them or produce a proof receipt.
  Generated tests live outside the package and test namespaces: they do not
  collide with hand-written `test` items and do not join the default `lt test`
  suite.
- Packages with no ghost spec form are skipped (not opted in, D5).
- All selected patterns/files are checked in one invocation; the receipt has a
  `sources` array and per-target results.

Exit codes are computed **after** `--strict` / `--allow-unproven` handling:
`0` — no error-level obligation remains (warnings, `tested` passes, and skipped
packages are fine); `1` — at least one error-level obligation (a `failed` on
`api`/`export` or a model, or any `unknown`/`assumed` promoted by `--strict`);
`2` — usage/internal/solver error. A private `failed` without `--allow-unproven`
is a warning and does not make the run exit 1; `--strict` does not change
`failed`.

`--json` writes one receipt:

```json
{
  "version": 1,
  "sources": [
    { "path": "src/money.lt", "sha256": "…", "spec_sha256": "…" }
  ],
  "target_semantics": "lt-core-v5",
  "targets": ["ts"],
  "solver": { "name": "z3", "version": "4.13.0" },
  "model_checker": { "max_states": 100000, "max_depth": null },
  "witness_input": { "money.clamp": { "x": "0", "lo": "-1", "hi": "1" } },
  "obligations": [
    {
      "id": "money.clamp#ensures[0]",
      "file": "src/money.lt",
      "procedure": "money.clamp",
      "kind": "ensures",
      "line": 12,
      "status": "failed",
      "trivially_satisfied": false,
      "counterexample": { "x": "7", "lo": "0", "hi": "5" },
      "assumptions": [],
      "reason": null
    },
    {
      "id": "money.clamp#requires[0]",
      "file": "src/money.lt",
      "procedure": "money.clamp",
      "kind": "requires",
      "line": 10,
      "status": "tested",
      "trivially_satisfied": false,
      "targets": [
        { "target": "ts", "status": "tested", "seed": 17, "attempts": 1000,
          "accepted": 412, "min_accepted": 100 }
      ],
      "assumptions": [],
      "reason": null
    },
    {
      "id": "lock.airlock#model",
      "file": "src/lock.lt",
      "procedure": "lock.airlock",
      "kind": "model",
      "line": 40,
      "status": "failed",
      "trivially_satisfied": false,
      "counterexample": {
        "trace": ["inner", "outer"],
        "state": { "inner": "Open", "outer": "Shut" },
        "violated_check": "lock.airlock_check"
      },
      "called_procedures": ["lock.airlock_step", "lock.airlock_check"],
      "model_only": false,
      "assumptions": [],
      "reason": null
    }
  ]
}
```

- Ids are qualified: `<pkg>.<procedure>#requires[n]` / `#ensures[n]` /
  `#invariant[n]` for procedure clauses, `<pkg>.<Type>#invariant` for a struct/enum
  invariant, `<pkg>.<procedure>#constructs[line]` for a construction site,
  `<pkg>.<procedure>#loop[line].entry|preserve|exit` for loop invariants, and
  `<pkg>.<model>#model` for a model. `witness_input` is keyed by
  `<pkg>.<procedure>` and recorded when Tier 1 found an accepted sample.
- **Tier 1 aggregation** (target-dependent): each contract obligation carries a
  `targets` array with one entry per selected target plus a top-level `status`
  equal to the worst target result ranked `failed` > `unknown` > `tested`;
  `tested` is a pass verdict, never `proven`. A passing Tier 1 obligation is
  `tested` (or `assumed` if an `assume` is relied on). Model and SMT obligations
  are target-independent (`proven`/`failed`/`unknown`/`assumed`, no `targets`).
- A model is its own obligation `<pkg>.<model>#model`, never proof of the
  procedures it calls; `called_procedures` lists non-ghost procedures invoked
  during exploration and `model_only` is true when that list is empty.
  `counterexample` carries the shortest `trace`, the reachable `state`, and the
  `violated_check` procedure name.
- Tier 1 target entries record `seed`, `attempts`, `accepted`,
  `min_accepted`, and `shrunk_input` (the failing shrunk input, when failed);
  the top-level obligation's `kind` is its clause kind (`requires`, `ensures`,
  `invariant`).
- `assumptions` lists `{ "file", "line" }` locations of every `assume` the
  obligation's proof transitively relies on; non-empty means status `assumed`.
- `unknown` reasons name the cause: `unknown: recursion`, `unknown: generic`,
  `unknown: loop`, `unknown: inlining`, `runner-unavailable`, `under-sampled`,
  `limit: max_states`, `unknown: fuel`, etc. Failure reasons include
  `no_accepted_samples` and `unsatisfiable_requires` (Tier 3 only).

`spec_sha256` is per source file (D6): the hash of the canonical `lt fmt` form of
every ghost form in that file — contract and invariant clauses, `decreases`,
`refine`, `verify.model` blocks, `spec` helpers, and `assume` — with comments
and whitespace removed. Any edit to those forms changes the hash and the CI
`contract-change` label.

Receipts are the only verifier output the agent workflow depends on; human
diagnostics render the same obligations as `file:line: requires not proved`
with the counterexample.

## 7. Tiers

Each tier is independently useful. Tier 1 is built first as a spike; Tier 2 is
the cheapest high-value verifier and suits LT's pure data models. Tiers 3–4
need a solver; Tier 5 is deferred.

### Tier 1 — Contracts → conformance property tests with shrinking

No solver. `lt verify --level contracts` (or default `lt verify`) turns each
contract into a target-native test, drawing deterministic pseudo-random inputs
(seeded per file + obligation id), filtering by `requires`, calling the
procedure, and checking `ensures`; tests execute through the `lt test` harness
in run mode (`--run`) for the selected `-t` target(s) (all five when omitted;
missing runner → `unknown` with `runner-unavailable`). `--emit-tests` only
generates the files under `out/verify/<target>` and does not run them. A pass
is reported as `tested` (never `proven`), and per-target results aggregate to
the worst status (`failed` > `unknown` > `tested`).

- **Accepted-count accounting (D7)**: the test reports the number of **accepted**
  samples (inputs that satisfy `requires`), not attempts. `--seeds N` sets the
  per-obligation attempt budget `N` (default 1000); `--fuzz` doubles the budget
  once per invocation. `min_accepted = min(100, max(1, floor(N / 10)))`, so the
  default budget requires 100 accepted samples and smaller budgets scale
  proportionally. Fewer accepted than the minimum = `unknown` (`under-sampled`);
  zero accepted after the full budget = `failed` with reason
  `no_accepted_samples`. That is a sampling verdict, not proof of
  unsatisfiability; only Tier 3 SMT may report `unsatisfiable_requires`. Never
  silently green.
- **Shrinking**: a failing input is shrunk to a minimal reproducer in-target
  (Blood's `test (seed, mut random)` / `random.draw` / `--fuzz` model); the
  receipt records the seed, attempts, accepted count, and shrunk input so a
  failure is replayable. One accepted sample per `api` procedure is recorded as
  its `witness_input`. When no accepted sample exists, no witness is recorded.
- **Determinism across targets**: the PRNG, sampler, and shrink order are
  defined once as a written algorithm spec and emitted into each target's
  generated test file. A golden conformance test asserts that the same seed
  yields the identical candidate sequence on all five targets. Shrinking runs
  in-target.
- Generated tests use the existing `lt test` harness and the five-target
  conformance layout. Generic procedures get an `unknown` (`unknown: generic`)
  obligation in the receipt and no generated test (D11).
- Needs: a per-type sample generator and shrinker in each backend (fixed widths
  near boundaries, empty/one/many collections, all enum variants, `None`/`Err`),
  and name/mangling agreement with the emitters.
- **First spike**: `spikes/verify/` takes one pure procedure from the pilot
  `gntrees-sql-builder` (validator/AST), implements the generator + shrinker
  for **TypeScript only**, outside the compiler (`lt-syntax` untouched), and
  proves it can be invoked through the `lt test` harness. Fan-out to
  Python/Go/C/Rust and compiler integration happen only after the algorithm
  spec is stable and deterministic.

### Tier 2 — Model checking (D9)

No solver. `lt verify --level model` explores the reachable state graph of each
`verify.model`: exhaustive within the state/depth limits, `proven` only when
the whole reachable set was checked, `failed` with the shortest action trace
and violated `check`, `unknown` on limit. Each model is its own obligation
(`<pkg>.<name>#model`); it never marks called `api` procedures `proven`. Models
execute real package procedures (D9); a `model-only` model is labelled and does
not count as an `api` proof. A `failed` model is error-level (blocking unless
`--allow-unproven`); a limit hit is `unknown` (error only with `--strict`).
Limits: default `max_states = 100_000`, unlimited `max_depth`, per-model
override; truncation is `unknown` and never `proven`. Independent of contracts;
supplies the trace-replay counterexample shape agents repair best.

### Tier 3 — SMT discharging for the decidable fragment

Pass in `lt-hir`/`lt-ir`: spec expressions → SMT-LIB, implementation bodies as
symbolic paths (`if`, `match`, checked ops with overflow side conditions).
Report statuses and counterexamples. No proof terms. External `z3` from PATH
(D10); version recorded in the receipt; fragment per §5 (non-recursive total
specs, fixed inlining budget → `unknown: inlining`, bounded quantifiers only
over collection length, generics → `unknown: generic`, recursion →
`unknown: recursion`). `decreases` is accepted syntax but not discharged in
Tier 3; a recursive procedure with a contract reports `unknown: recursion`.
Loop obligations: entry, preservation, exit; `decreases` optional and not
discharged (partial correctness default); a contract-bearing procedure with a
loop and no invariant → `unknown: loop`. A contract `requires` proven
unsatisfiable is `failed` with reason `unsatisfiable_requires`.

### Tier 4 — Refinement types (D8, candidate)

Static-only `where` refinements with guard narrowing and `Option` constructors,
built on the Tier 3 prover (inherits its solver trust, D4). Bases: fixed-width
integers (`U8…I64`, `U128`, `I128`), `Utf8`, `Ascii`, `Bytes` (not `Decimal`
until Tier 3 has a Decimal encoding). Construction goes through the generated
package procedure `check_<type>` (e.g. `check_month :: (n: U8) -> Option<Month>`,
D8); an unproven construction is a verification error from `lt verify --level
smt`, while `lt check`/`lt build` stay solver-free and only type-check. No
literal patterns, no `match` exhaustiveness change. Erased to the base type.
Refined types (or types transitively containing one through fields, payloads,
type arguments, or arrays) are rejected in `api` parameter position in every
boundary mode (`api(trap)` checks no user predicate); they may appear in `api`
results, and validated constructors take the base type and return
`Result`/`Option` of the refined type.

### Tier 5 — Proof escape hatch (deferred)

For what SMT cannot do: recursion/induction, algebraic laws, quantified
properties over collections. A small `proof Name :: … { … }` block with
structured induction (a single fixed schema, not general tactics), checked by a
tiny kernel; lemmas are reusable across packages. `decreases` on recursive
procedures is only discharged here. Nothing in Tiers 1–4 needs it.

## 8. Agent workflow this enables

1. Agent reads task → writes or edits the spec clauses and/or `verify.model`
   first (they appear in the diff as a separate hunk for review; CI labels
   spec changes `contract-change`, D6).
2. `lt verify --json` → iterate on `failed` obligations using the counterexample:
   a concrete input (Tier 1/3) or a shortest replayable trace (Tier 2); `unknown`
   → run extracted tests / raise limits and record it. `--fuzz` for deeper Tier 1
   search when a failure is suspected.
3. `lt build` / `lt test` unchanged; `lt verify` replaces nothing, and no
   contract or model ever enters generated code (D3/D9).
4. Never auto-relax specs; the receipt hash and CI label prove they stayed fixed.

Vacuity and spec-frozen checks are what make "proved" actually mean something
when an agent drives the loop; without them, proofs reward weakening the spec.

## 9. Decision ledger

Grilling rounds 1–4 settled every question from the original §9 list. Decisions
live in §3 (D1–D12); the round ledger:

| Round | Settled |
|---|---|
| 1 | User-facing feature validated in pilot first; Tier 1 spike first; contracts inline on procedures, expressions subset LT, invariant clause on `api struct`/`enum`; LT-level guarantee only, erased, no codegen change; no proof language now; opt-in per package with `failed` = error-level for `api`/`export` when a contract exists (warning for private; `--allow-unproven` downgrades all to warnings); `lt verify` separate. D7 vacuity is also part of the baseline: `trivially_satisfied` flag, vacuous-contract warning for `ensures true`, `witness_input` from an accepted Tier 1 sample; `requires` unsatisfiable is error-level for `api`/`export` whether from SMT (`unsatisfiable_requires`) or Tier 1 zero-accepted (`no_accepted_samples`), and warning for private. |
| 2 | Models execute real procedures (`model-only` label otherwise); state/action structural `Eq`, no `Handle`/procedures; defaults `max_states = 100_000`, unlimited depth, per-model override, limit = `unknown`; `Z`/`Nat` only in contracts/SMT, runtime fixed-width in models/tests; Tier 1 counts accepted samples, min 100 scaled (`min(100, max(1, floor(N/10)))`), under-sampled = `unknown`, zero accepted = `failed` (`no_accepted_samples`), passing Tier 1 = `tested`; one PRNG/sampler/shrink algorithm spec, same seed same sequence across five targets verified by golden conformance; core `lt` solver-free, external `z3` from PATH with `--solver`, version in receipt; CI compares normalised spec against PR base and labels `contract-change`; pilot gates (≥1 real bug or recorded zero-finding, ≥5 `api` contracts and/or ≥1 `verify.model` covering a validator/AST state machine, <60s Tier 1 `lt verify --level contracts -t ts` + receipt used in ≥3 loops). |
| 3 | Struct/enum invariant clause on `api struct`/`api enum`; invariant types rejected in `api` parameter position (including types transitively containing one) in every boundary mode (validated `check_<type>` wrapper/result allowed; `api(trap)` checks no user predicate); `while`/`for` `invariant` with entry/preserve/exit and defined scope, optional `decreases`, loop without invariant = `unknown: loop`; refinement syntax/bases (`U8…I64`, `U128`, `I128`, `Utf8`, `Ascii`, `Bytes`; `Decimal` deferred), no literal patterns or `match` change, construction via `check_<type>` proven by Tier 3 or verification error, erased, parameter-position rejection; `assume` only private contracts and ghost `spec` helpers, never directly on `api`/`export`, listed in receipt, `--strict` errors everywhere, transitive reliance reported `assumed`; Tier 3 fragment non-recursive total, fixed inlining budget, bounded quantifiers, overflow side conditions; no `api(checked)` and no badge in `lt api` (deferred); return-value keyword initially chosen as `result`, corrected to `out` after fact check (see below); models are named package items `<pkg>.<name>#model`; generated tests under `out/verify/<target>` outside package/test namespaces. |
| 4 | `lt check` type-only with no proof warnings; contracts on generic procedures type-check but verify as `unknown: generic` (Tier 1 skips with warning, revisit post-pilot); default `lt verify` runs `contracts` + `model`, `--level smt`/`all` opt-in, missing `z3` = exit 2 with no downgrade; Tier 1 spike scope: one pure procedure from SQL-builder pilot, TypeScript only, `spikes/verify/` outside compiler, invoked via `lt test` harness, fan-out after algorithm spec locks. |

Post-review fact-check and review corrections (applied before merge, no
decision reversed):

- Return-value keyword is `out`, not `result`: `result` is a reserved
  pseudo-package (`result.map`, `docs/spec.md` §17) and local bindings resolve
  ahead of pseudo-packages, so it would shadow those calls inside `ensures`.
- Tier 1 passing verdict is `tested`, never `proven`; zero accepted samples
  uses reason `no_accepted_samples` (status still `failed`);
  `unsatisfiable_requires` is reserved for an SMT proof (Tier 3).
- Invariant/refinement types cannot cross by `api(trap)`: the erased predicate
  cannot be checked there without emitting code (D3); `api` parameter positions
  are rejected in every boundary mode, including types transitively containing
  one through fields/payloads/type arguments/arrays.
- Models are obligations of their own and never mark called `api` procedures
  `proven`; Tier 2 executes them in the compiler-side `lt-ir` interpreter
  (D4).
- Spec `/` and `%` use runtime truncation/dividend-sign semantics, not floor
  division, so checked ops map exactly with explicit side conditions.
- Refinement/invariant construction uses generated `check_<type>` package
  procedures; refinement bases exclude `Decimal` until Tier 3 encodes it.
- `spec` helper declarations (`name :: spec (params) -> Ret { … }`) are the
  ghost helper form and may use `Z`/`Nat`; `trusted` is not a construct, only
  `assume`.
- Multi-file/multi-target receipts use `sources` + `targets` and per-target
  entries; Tier 1 runs the `lt test` harness in `--run` mode and reports a
  missing runner as `unknown: runner-unavailable`.

Remaining open items are deliberately post-pilot, not unresolved design
blockers:

- `api(checked)` boundary checks and a `verified` badge in `lt api` (D3).
- Proof escape hatch / Tier 5 and refinement Tier 4 activation (after SMT).
- Proper generic contract verification (D11).
- Tuning pilot gate numbers (D12) and default Tier 1 sample / Tier 2 model
  limits (D7, D9) after the first spike; defaults are locked until then.


## 11. Pre-pilot amendment (grilling, 2026-12-29)

These decisions settle implementation scope before the D12 pilot. They do not
reopen D1–D12; they resolve how the locked design is finished.

### A1 — One front-end for `lt verify`

`lt verify` parses and type-checks real `.lt` files through `lt-syntax` and
`lt-hir` (the same resolver/type-checker as `lt check`). `crates/lt-verify`
depends on both and owns the adapter from typed AST/HIR into symbolic/model/
property verification, plus the engine itself. `lt-hir` never depends on
`lt-verify`; `lt-cli` is the only entry point. After the adapter passes the
behaviour tests, the subset lexer/parser/AST in `lt-verify` is deleted (no
dual parser behind a flag); existing engine tests migrate to `lt-syntax`/
`lt-hir` fixtures. `spikes/verify` stays as history only.

### A2 — Tier 1 final is native five-target

Tier 1 is complete only when the same PRNG/sampler/shrinker algorithm spec is
emitted into native harnesses for `ts`, `py`, `go`, `c`, and `rs` that import
the compiled `lt` package output and call the real `api` procedures, with a
golden conformance check that the same seed produces the same candidate
sequence on all five targets. Current `--emit-tests` harnesses that invoke the
`lt-verify` binary are a temporary bridge and do not check the Tier 1 box.

Harness output protocol: one line per obligation prefixed `LT_VERIFY_RESULT `
followed by JSON
`{obligation_id, target, status, seed, attempts, accepted, min_accepted, shrunk_input?, witness_input?, reason?}`.
`lt verify --level contracts` parses these lines into the receipt. A missing
line or harness crash maps to `unknown: runner-error`; missing toolchain maps
to `unknown: runner-unavailable`. True shrinking runs in-target.

### A3 — `spec_sha256` is ghost-only

The frozen spec hash is the canonical hash of parsed ghost forms only:
`requires`/`ensures`/`assume`/`decreases`, invariants, `refine`,
`verify.model`, `spec` helpers. Ordinary implementation edits do not change
`spec_sha256`; only spec changes do.

### A4 — Unsupported predicates and generic checks fail visibly

For `api`/export `refine` and invariant structs/enums, a predicate outside the
translatable subset is a verification/compile error (`failed`, reason
`unsupported-predicate`), never a silent `None` stub. Private items may report
`unknown` with that reason. Generic `refine`/invariant declarations are
rejected for `api` (`unsupported-generic`); generic procedure contracts remain
`unknown: generic` until post-pilot.

### A5 — Tier 4 activation scope

Tier 4 is active only with (a) symbolic narrowing of `check_<type>` calls and
(b) construction obligations on every path: `let`, assignment, return, call
argument, call return, struct field/constructor. `api` parameter-position
rejection is locked in D8/§4; `api` field-position rejection is additionally
implemented in #226. `Decimal`/`JsonNumber` refinements stay deferred until
the solver encodes them.

### A6 — Deferred items stay locked until after the pilot

`api(checked)` boundary checks, the `verified` badge in `lt api`, the Tier 5
proof escape hatch, full generic contract verification, and Decimal/JsonNumber
refinement encoding are not implemented before D12 passes; reopening them needs
a new decision after pilot evidence.

### A7 — Minimum language scope before the pilot

Verifier must support the constructs used by the pilot procedures:
package-qualified imports, structs/enums, `Option`/`Result`, `match`, `?`,
fixed-width integers, `Utf8`, `List`/`Map`, lambdas. Unsupported constructs
(`Decimal`/`JsonNumber`, bitwise/shift, handles) produce `unknown` with
`unsupported-construct`; they are never parse failures.

### A8 — One Rust interpreter over compiler IR

Tier 2 model execution and Tier 4 runtime/construction checks use one Rust
interpreter over the compiler IR with the D2 semantics (checked fixed-width
ops, truncating division, dividend-sign remainder, `MIN / -1` overflow,
`MIN % -1 == Ok(0)`). No second interpreter exists.

### A9 — Diagnostic reason contract

Structured reasons are part of the receipt contract:
`unsupported-predicate`, `unsupported-generic`, `refined_param_rejected`,
`unsupported-construct`, `runner-error`, `runner-unavailable`.
`unsupported-predicate`, `unsupported-generic`, and `refined_param_rejected`
are error-level `failed` for `api`/export (private cases may be warnings or
`unknown` per D5). `unsupported-construct`, `runner-error`, and
`runner-unavailable` remain `unknown` (warning, or error only with `--strict`
per D5), never `failed` on their own.

### A10 — Pilot gate measurement definitions

Wall clock `<60s` is measured per `lt verify --level contracts -t ts` run on
the pilot procedures on the pilot machine. "Receipt used in ≥3 loops" means
three distinct tasks/PRs attaching the receipt JSON or its summary as the
basis of a fix. Bug evidence is an issue/PR link in the pilot repo or an
explicit recorded zero-finding note. These definitions are fixed; only
threshold numbers may be tuned after the first run, recorded in the PR.

## 12. Implementation checklist

Updated by implementation PRs with test/PR evidence. A checkbox is `[x]` only
for the native item as specified; prototypes stay `[ ]` with a note.

Implemented:
- [x] Ghost syntax/AST/parser/formatter + erasure from HIR/IR/emitters
      (`lt-syntax`, `lt-hir`, `lt-ir`; #225).
- [x] Compiler-side type-check of clauses, invariants, refines, models,
      spec helpers, loop invariants; `assume` private-only; reserved names;
      refined/invariant `api` parameter/field rejection across modules/imports/
      re-exports/aliases (#226).
- [x] Rust verification engine Tier 1–4 on the subset: seeded property tests +
      shrinking, BFS model checker, symbolic execution + linear solver,
      refinements, receipt/CLI/exit codes (#225).
- [x] External z3 SMT-LIB2 adapter (`--solver z3|PATH`, timeout, model parsing,
      version in receipt, no false proofs) (#226).
- [x] Fixed-width D2 semantics + `#overflow[line]` side conditions, `Int`
      legacy unbounded, short-circuit guards, coercion obligations (#227).
- [x] Runtime `check_<type>` constructors in TS/Py/Go/C/Rust emitters + HIR
      resolution of generated check calls + target symbol resolution (#227,
      #228).
- [ ] Tier 1 five-target harness emission: temporary bridge exists (#228:
      per-target layout/CLI harnesses invoking the `lt-verify` binary) but it
      does not satisfy native Tier 1 and does not check this box.

Open before D12 pilot:
- [x] Unified front-end: `lt-verify` adapter consumes `lt-syntax`/`lt-hir`
      (`lt-verify` depends on them; `lt-hir` never depends on `lt-verify`;
      `lt-cli` is the only entry point); subset parser deleted; existing tests
      migrated (#230 follow-up). Note: A7 constructs not yet lowered (`match`,
      `?`, package bindings) still map to `unknown: unsupported-construct`.
- [x] Minimum language scope A7 supported at frontend/runtime (match, `?`,
      package bindings, for/break/continue, indexing, destructuring; unsupported
      constructs map to `unknown: unsupported-construct`, not parse error).
      Symbolic execution may still degrade new constructs to
      `unknown: unsupported-construct`; `while` invariants preserved while
      `for` remains runtime-only.
- [x] Single Rust interpreter over compiler IR with D2 semantics (A8):
      Tier 2 models, Tier 1 procedure calls, Tier 4 runtime checks execute
      compiled `lt-ir` via `ir_interp`; contract/spec/ghost expressions and
      symbolic solver still use the HIR/AST spec path by design (lt-ir erases
      ghost forms). Unsupported IR constructs map to `unknown: unsupported-construct`.
- [x] `spec_sha256` computed from parsed ghost forms only (A3); ordinary body,
      comment, and formatting edits leave the hash unchanged.
- [x] `unsupported-predicate` / `unsupported-generic` are visible `api`/export
      errors; no silent `None` stubs (A4); generic refine/invariant rejected
      for `api`. Private items keep the documented defensive stub (no private
      warning plumbing yet).
- [x] Generic procedure contracts report `unknown: generic` (D11) on all
      levels; Tier 1/SMT/native harness generation skips them without guessing
      trait axioms; `--strict` escalates as unknown. Generic calls outside
      contract contexts retain runtime behavior.
- [x] Tier 1 native five-target PRNG/sampler/shrinker in emitted harnesses
      calling compiled library output; `LT_VERIFY_RESULT ` JSON line protocol;
      golden cross-target candidate-sequence conformance; `runner-error` /
      `runner-unavailable` handling (A2). Native harnesses cover scalars plus
      128-bit, Option/Result, List, and concrete user structs/enums across all
      five targets, plus Map/Dict/Set with declaration-order Ord/insertion
      order and collection contract expressions, plus match/?, map.from,
      struct constructors/enum variants, and C Ascii with NUL-aware strings;
      native coverage now includes monomorphized generic type instantiations,
      cross-module named types, depth-bounded recursive types, multi-statement
      if/match contract blocks, lambdas, pure/spec helper inlining, and
      text/list methods. Remaining documented fallback gaps: generic procedure
      contracts (`unknown: generic`), explicit return/break/continue inside
      contract blocks/helpers, unsupported IR types
      (Decimal/JsonNumber/Bytes/Utf16/Utf32/arrays/callbacks/handles), and
      depth>8 artificial recursive values; C non-ASCII lower/upper in harness
      closures and GNU nested-function lambda warning remain target notes.
- [x] Tier 4 full activation: symbolic `check_<type>` narrowing (match/if
      is_some/is_none/==None) + construction obligations on
      let/assign/return/arg/return/field/constructor/enum payload paths (A5);
      complex match shapes degrade to `unknown`.
- [x] Diagnostic reason codes wired consistently in receipt/CLI/human output
      (A9): unsupported-predicate/unsupported-generic/refined_param_rejected
      error-level for api/export; unsupported-construct/runner-error/
      runner-unavailable unknown; no duplicate `unknown:` prefixes.
- [x] Large-report/test matrix for all five targets; workspace clippy/fmt
      (five-target native harness conformance tests + `./scripts/check.sh`
      gate passed in CI/local runs).
- [x] Tuned after the first pilot run (D7, D9, D12, A10): measured Tier 1
      0.312s / model 0.014s / strict all-level 0.252s on
      `gntrees-sql-builder` PR #60 (`engineering/verify-pilot.md` there);
      defaults kept (`seeds = 1000`, `min_accepted = min(100, max(1, N/10))`,
      `max_states = 100000`, unlimited `max_depth`) and the 60s gate threshold
      retained; measurement definitions unchanged.
- [x] D12 pilot gate evidence in `gntrees-sql-builder` (PR #60, merged as
      `0a87a38`; evidence in its `engineering/verify-pilot.md`): 5 `export api`
      contracts + 1 `verify.model` in `drizzle/src/verify_pilot.lt`; explicit
      zero-finding record; Tier 1 0.312s (<60s); receipts used in 3 verification
      loops (contracts, model, strict all-level) plus pin/differential loop;
      compiler pin bumped to `6035f66` (verification build) and differential
      oracle re-recorded (75 cases).

Locked deferred until after pilot:
- [ ] `api(checked)` boundary checks + `verified` badge in `lt api`.
- [ ] Tier 5 proof escape hatch (`decreases`/induction).
- [ ] Full generic procedure verification.
- [ ] Decimal/JsonNumber refinement encoding (A6).
