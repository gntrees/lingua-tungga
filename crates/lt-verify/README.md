# lt-verify

Pure-Rust, std-only port of the LT verification spike (`spikes/verify/`), covering
Tiers 1–4 of `engineering/archive/formal-verification-design.md`:

- **Tier 1 — contracts → seeded property tests**: deterministic per-file+procedure
  seed (`SHA-256(file|procedure|idx)` → low 32 bits LE → mulberry32), type-directed
  sampling, accepted-count accounting (`--seeds`, `--fuzz`, default budget 1000),
  greedy shrinking, `tested`/`failed`/`unknown` statuses (`no_accepted_samples`,
  `under-sampled`), and `witness_input` for `api` procedures. Tier 1 harnesses
  are emitted natively for `ts`, `py`, `go`, `c`, and `rs`: each contains the
  same PRNG/sampler/shrinker algorithm, calls the compiled LT package output
  (via the workspace emitters), evaluates contracts in-target, and emits
  `LT_VERIFY_RESULT {...}` JSON lines parsed by `lt verify --level contracts`.
- **Tier 2 — explicit-state model checking**: BFS over `verify.model`, canonical
  state deduplication, shortest action trace, `max_states`/`max_depth` limits,
  `called_procedures` / `model_only`, fuel exhaustion (`unknown: fuel`), and
  `model_error` for malformed models (e.g. non-`Option` `step`).
- **Tier 3 — symbolic execution + linear solver**: exact rational
  Fourier–Motzkin over DNF in the builtin solver (sound/incomplete with integer
  counterexample search), or an optional external z3 adapter (`--solver PATH` /
  `--solver z3`) that encodes quantifier-free linear integer constraints and
  boolean structure as SMT-LIB2 (`QF_LIA`), asserts path conditions ∧ ¬post,
  runs `check-sat`/`get-model`, and parses `sat`/`unsat`/`unknown` plus simple
  integer models. Truncating constant `/` and `%`, only integral linear symbolic
  division (else `unknown: division`), loop invariants
  (`#loop[line].entry|preserve|exit`), recursion (`unknown: recursion`), missing
  loop invariant (`unknown: loop`), inlining budget (`unknown: inlining`),
  nonlinear preconditions reported unknown, requires vacuity
  (`unsatisfiable_requires`), and `assume` propagation (`assumed` + locations).
- **Tier 4 — refinement types**: `refine Base where pred`, runtime-generated
  `check_<type>` constructors returning `Option` (also for struct/enum
  invariants), symbolic narrowing of `check_<type>` results (`match` `Some`/`None`,
  `if check_<type>(...).is_some()`, `.is_none()`, `== None`, `!= None`) that assumes
  the predicate on the refined/base value, return refinement obligations
  (`#refine[ret]`, empty body → `no_return_path`), construction obligations
  (`#constructs[line]`) for let/assign/return/call-argument/call-return/struct
  field/enum payload/constructor paths, refined parameter predicates assumed in
  proofs, and `api` parameter rejection (`refined_param_rejected`) for
  refined/invariant-bearing types transitively.

`lt-verify` consumes real `.lt` files through the workspace front-end:
`lt-syntax` parses and `lt-hir` resolves imports and type-checks, then
`src/frontend.rs` lowers the typed declarations into the verifier's internal
AST. The crate has no third-party crate dependencies and needs no `z3` binary
for default levels or `--solver builtin` (which implements the spike's linear
solver). External z3 is opt-in for Tier 3/4 via `--level smt` / `--level all`
and `--solver`.

## Compiler-IR interpreter (A8)

`src/ir_interp.rs` is the single Rust interpreter over the compiler IR
(`lt_ir::IrProgram` / `IrModule`): compiled procedure bodies, expressions,
statements, closures, `match`, `?`, collections, structs/enums, and D2
fixed-width semantics (`checked` add/sub/mul/div/rem/neg returning `Ok`/`Err`,
truncating division, dividend-signed remainder, `MIN / -1` overflow,
`MIN % -1 == Ok(0)`) execute over `lt-ir` rather than a duplicate verifier AST.
The frontend lowers the checked program to IR and attaches it to each package:

- Tier 1 property execution (`verify_contracts`) calls compiled procedures
  through the IR interpreter.
- Tier 2 model callbacks (`init`/`actions`/`step`/`check`) are lowered as
  synthetic zero-argument functions into the same IR program before lowering
  and executed through the same interpreter.
- Generated runtime `check_<type>` constructors for refinements and
  struct/enum invariants are evaluated from `IrRefine`/`IrStruct`/`IrEnum`
  metadata inside the interpreter when called by compiled code.

What remains on the AST evaluator in `src/runtime.rs` (and why):

- Contract/spec clause expressions (`requires`/`ensures`/`assume`), loop
  invariants/decreases, and ghost `spec` helpers: `lt-ir` erases ghost forms,
  so these stay on the D2 mathematical-`Z` spec-expression evaluator (the
  trusted spec semantics of D4 item 2).
- Lenient/unsupported sources where the frontend could not produce a clean
  compiler IR (type diagnostics tolerated by `parse_program_lenient`, or
  lowering diagnostics outside tolerated predicate-support messages): those
  packages have `ir_program == None` and fall back to the AST evaluator so they
  still surface `unknown: unsupported-construct` instead of parse failures.
- The symbolic solver operates on the verifier AST/HIR by design; it is not an
  execution engine.

The shared IR interpreter supports host-only `Decimal`, `Bytes`, and
`JsonNumber` values, `utf8.parse_decimal`, `hex`/`base64`, and the shared
decimal/bytes/JSON helpers. IR constructs outside the supported subset (native
calls, function values/handles, and unsupported predicate forms) return explicit
`unknown: unsupported-construct` errors rather than silently falling back.
Target-generated harnesses keep reporting explicit `unknown: unsupported-construct`
for host-only constructs instead of diverging.

The interpreter implements the verifier-fragment stdlib core over `Val`:

- Text (`Str`/`Utf8`/`Ascii`, code-point indexed): `len`, `get`/`char`,
  `chars`, `slice`, `trim`, `trim_indent`, `lower`, `upper`, `split`,
  `starts_with`, `ends_with`, `contains`, `replace`, `parse_int`, and
  `to_ascii`/`to_utf8`/`to_utf16`/`to_utf32` conversions (the `Option`
  conversion returns `None` for non-ASCII when targeting `Ascii`).
- List: `len`, `get`, `push`/`pop`, `map`, `filter`, `fold`, `any`, `all`,
  `sort`, `sort_by`, `enumerate`, `zip`, `reverse`, `concat`, `contains`,
  `index_of`, `join`, `slice`, `take`, `drop`, `flat_map`, `unique`, `min`,
  `max`.
- Map/Dict/Set and Option/Result methods used by the fragment (`.len`, `.get`,
  `.insert`, `.remove`, `.keys`, `.values`, `.entries`, `.contains`/
  `.contains_key`, set algebra, `is_some`/`is_none`/`is_ok`/`is_err`,
  `unwrap_or`, `map`/`map_err`/`and_then`).

`ord.cmp` and derived container/`sort` ordering use declaration order for
enum variants and struct fields from the attached IR metadata (`Grade { Low
Mid High }` compares `Low < Mid < High`, struct fields compare in source
declaration order). The shared support catalog (`src/support.rs`) is one source
of truth for helper method arity, std module resolution (including selective
imports, aliases, and re-exports), and host-only classification. The verifier IR
interpreter implements all portable Wave 1 helpers (`utf8.byte_len`,
`utf8.utf16_len`, `utf8.find`, `utf8.lines`, `utf8.repeat`, `dict.empty`,
`set.is_subset`, `set.is_superset`, `set.symmetric_difference`, `int.abs`,
`expect.contains`), Wave 2 helpers (the five Option/Result combinators,
contextual `utf8.parse`, `utf8.parse_bool`, and `expect.some`/`none`/`ok`/`err`),
and the Wave 3 list helpers (`slice`, `take`, `drop`, `flat_map`, `unique`,
`min`, `max`), which all five native Tier 1 harness generators also evaluate
with runtimes-matching semantics, plus host-only `Decimal`, `Bytes`, and
`JsonNumber` values through the shared
interpreter value model (`hex`/`base64`, decimal arithmetic/rounding/parsing,
bytes endian helpers and text conversions, JSON). Constructs outside the
supported subset (native calls, function values/handles, and unsupported
predicate forms) still return explicit `unknown: unsupported-construct`
errors instead of diverging.

## CLI

```sh
cargo run --manifest-path crates/lt-verify/Cargo.toml -- [verify] \
  [-t ts|py|go|c|rs|all]... [--out DIR] [--strict|--allow-unproven] \
  [--level contracts|model|smt|all] [--solver builtin|z3|PATH] \
  [--seeds N] [--fuzz] [--json] [--emit-tests] <file...>
```

Defaults: `--level` runs `contracts` + `model`; `-t` defaults to `ts`
(repeatable, `all` selects all five; runtime `contracts` execution runs the
native harnesses for every selected target and records one target entry per
target); Tier 1 attempts = 1000;
`min_accepted = min(100, max(1, floor(attempts/10)))`. `--level smt`/`all`
requires `--solver`: `builtin` picks the pure-Rust linear solver, `z3` looks up
`z3` on `PATH`, and any other value is treated as a path to an executable
solver binary. A missing or unexecutable solver exits 2 at startup (no silent
downgrade). Solver output that is malformed, errors, times out (10 s per
query), or reports `unknown` becomes an `unknown` obligation with an explicit
reason (`solver-timeout`, `solver-output`, `solver-exit`, …); only `unsat`
proves an obligation and `sat` reports a counterexample. `--strict` and
`--allow-unproven` are mutually exclusive (exit 2). Exit codes: `0` no
error-level obligation, `1` at least one error-level obligation after flag
handling, `2` usage/internal/solver error.

Receipt JSON mirrors the spike: `version`, `sources[]` (`path`, `sha256`,
`spec_sha256`), `target_semantics`, `targets[]`, `solver`, `model_checker`,
`witness_input`, and `obligations[]` with qualified ids, statuses,
`trivially_satisfied`, counterexamples, assumptions, reasons, and Tier 1
per-target entries (`seed`, `attempts`, `accepted`, `min_accepted`,
`shrunk_input`). When `--level smt` runs, `solver` is
`{name: "builtin-linear", version: "0.1"}` for the builtin solver or
`{name: "z3", version: <first line of `solver --version`, or "unknown">}` for an
external solver.

### `--emit-tests` and native Tier 1 harnesses

Writes one target-native harness per input file under `<out>/<target>/` for
the selected targets (default `ts`; `-t` is repeatable or `-t all`; all five
`ts|py|go|c|rs` are accepted) together with the compiled LT package files for
that input (the same layout `lt build -t <target>` produces): TypeScript
`_lingua_rt/` + `src/<module>.ts`, Python `lt_runtime/` + `gen/<module>.py`,
Go `go.mod` + `lt/` + `gen/<module>/<module>.go`, C `lt_api.h`/`lt_gen.c`/runtime
sources, and Rust `Cargo.toml` + `src/lib.rs`. The harness imports/calls the
compiled procedures directly; it never spawns `lt-verify`.

Each harness contains the shared mulberry32 PRNG, type-directed sampler, greedy
shrinker, accepted-count accounting, and per-obligation JSON output protocol:
one `LT_VERIFY_RESULT ` line per `requires`/`ensures` obligation (passing lines
included) with
`{obligation_id, target, status, seed, attempts, accepted, min_accepted,
shrunk_input?, witness_input?, reason?}`. Shrinking runs in-target. A golden
conformance hook prints the first `N` candidates when
`LT_VERIFY_DUMP_CANDIDATES=N` is set (`LT_VERIFY_CANDIDATE <json>` lines); the
cross-target test compares those sequences across all five targets against the
Rust sampler reference (`tests/fixtures/tier1_conformance.lt`).

`lt verify --level contracts` (without `--emit-tests`) stages each selected
target's compiled package and harnesses in a temporary directory, runs them,
and parses the result lines into receipt `targets[]` entries. A missing line,
crash, compile failure, or other runner failure maps to
`unknown: runner-error`; a missing target toolchain (`node`, `python3`, `go`,
`cc`, or `cargo`) maps to `unknown: runner-unavailable` (A9). Generated files
include deterministic target/seed comments and escaped paths/identifiers.

| target | harness filename (single input) | runner (from `<out>/<target>`) |
| --- | --- | --- |
| `ts` | `verify_<base>.test.ts` | `node --experimental-strip-types --test verify_<base>.test.ts` |
| `py` | `test_verify_<base>.py` | `python3 test_verify_<base>.py` |
| `go` | `verify_<base>_test.go` | `go test -v verify_<base>_test.go` |
| `c` | `verify_test.c` | `cc -std=c11 -I . verify_test.c lt_gen.c lt_runtime.c lt_fixed.c -lm -o verify_test && ./verify_test` (compile the emitted package `.c` files) |
| `rs` | `verify_test.rs` | `cargo test --test verify_test -- --nocapture` |

With multiple input files, `py`/`go` always include the sanitized base and
`c`/`rs` use `verify_<base>_test.c` / `verify_<base>_test.rs` to avoid
collisions. `--emit-tests` also appends `[[test]]` entries for each Rust harness
to the emitted `Cargo.toml`.

```sh
cargo build --manifest-path crates/lt-verify/Cargo.toml
crates/lt-verify/target/debug/lt-verify --emit-tests -t all --out /tmp/vt \
  crates/lt-verify/tests/fixtures/refine.lt
(cd /tmp/vt/ts && node --experimental-strip-types --test verify_refine_lt.test.ts)
(cd /tmp/vt/py && python3 test_verify_refine_lt.py)
(cd /tmp/vt/go && go test -v verify_refine_lt_test.go)
(cd /tmp/vt/c && cc -std=c11 -I . verify_test.c lt_gen.c lt_runtime.c lt_fixed.c -lm -o verify_test && ./verify_test)
(cd /tmp/vt/rs && cargo test --test verify_test -- --nocapture)
```

Native target harnesses (`ts`, `py`, `go`, `c`, `rs`) cover the Tier 1
composite subset used by the conformance fixtures:

- fixed-width integers `U8`..`U128` and `I8`..`I128` (including decimal
  equality/comparison of full-range `I128`/`U128` values without narrowing
  through `i64`), legacy `Int`/`Z`/`Nat`, `Bool`, `Utf8`/`Str`, `Ascii`
  (including length-prefixed C `lt_ascii` values with preserved NUL and
  `0x00..=0x7F` validation), and `Unit`;
- `Option<T>`, `Result<T, E>`, `List<T>`, `Map<K, V>`, `Dict<V>`, `Set<T>`,
  concrete user structs and enums (including monomorphized generic
  instantiations such as `Box<I64>`/`Maybe<U8>` with substituted fields,
  payloads, sampling, shrinking and JSON; cross-module named types from
  imported packages, including struct fields/enum payloads that reference
  imported types; and recursive named types through containers/enums with
  bounded-depth sampling and shrinking), built-in `NumError`/`Rounding` enums,
  and nested combinations of these (e.g. `Option<List<I64>>`,
  `List<Option<I64>>`, `Map<I64, List<U8>>`, `Dict<Set<I64>>`, struct fields
  with `Option`/`List`/`Map`/`Dict`/`Set`/enums), including same-package and
  cross-module calls with composite parameters and returns. `Map`/`Set` are
  ordered by LT declaration-order `Ord` (enum variants and struct fields
  compare in source declaration order, matching runtime `val_cmp_with_ir`
  metadata) and `Dict` preserves insertion order; structural
  equality/canonical JSON follow the runtime value semantics. Recursive type
  descriptors cut off expansion with a stop marker that forces enclosing
  `Option`/containers to `None`/empty and drops recursive-only enum variants
  at the depth limit; API recursive types remain rejected by the compiler's
  by-value layout check, so recursive harness coverage uses non-`api` types;
- type-directed sampling (identical mulberry32 candidate sequence across all
  five targets and the Rust reference), greedy shrinking (including nested
  list/option/result/struct/enum/map/dict/set values), structural equality,
  canonical JSON in `shrunk_input`/`witness_input` and candidate dumps, and
  refined scalar parameter predicates plus `assume` gating for procedures with
  composite and collection arguments;
- contract expressions over composites: arithmetic/comparison/boolean/`if`,
  equality/inequality, field projections, indexing (including `Option`-typed
  `Map`/`Dict` indexing), `.len()`, list and dict literals, `Some`/`None`,
  `Ok`/`Err`, user-enum variant constructors/constants (including qualified
  cross-module paths), struct constructors with named or positional fields
  (including cross-module/qualified paths), `map.from` over empty and
  `Entry`/pair lists, `match` and `if` expressions returning values
  (Option/Result/enum/struct patterns, pattern bindings, or-patterns, guards,
  and multi-statement arm/branch blocks whose final expression is the value;
  `let`/`::` bindings and sequential assignments are substituted/let-bound),
  `?` Option/Result propagation (Some/Ok unwraps; None/Err propagates a false
  clause), and inlineable pure user/`spec` helper calls (expression or
  block-bodied, including explicit single-expression `return` helpers;
  recursion is bounded and loops/mutation forms outside the block subset stay
  unsupported);
- lambdas with captured bindings (captured by value into a closure payload,
  including in nested closures) passed to list/Option/Result callback methods;
- collection methods `.get`, `.contains`/`.contains_key`, `.keys`, `.values`,
  `.entries`, `.insert`, `.remove`, `.push`, `.pop`, `.reverse`, `.concat`,
  `.index_of`, `.join`, `.map`, `.filter`, `.fold`, `.any`, `.all`, `.sort`,
  `.sort_by`, `.enumerate`, `.zip`, `.slice`, `.take`, `.drop`, `.flat_map`,
  `.unique`, `.min`, `.max`, set `union`/`intersect`/`difference` and
  `is_subset`/`is_superset`/`symmetric_difference`, Option/Result
  `is_some`/`is_none`/`is_ok`/`is_err`/`unwrap_or`/`map`/`map_err`/`and_then`/
  `ok_or`/`filter`/`or_else`/`unwrap_or_else`, text methods `.trim`/
  `.trim_indent`/`.lower`/`.upper`/`.chars`/`.slice`/`.split`/`.starts_with`/
  `.ends_with`/`.replace`/`.parse_int`/`.byte_len`/`.utf16_len`/`.find`/
  `.lines`/`.repeat`/`.parse_bool`/`.parse`/`.to_ascii`/`.to_utf8`/`.to_utf16`/
  `.to_utf32`, `int.abs`, std module helpers resolved through the shared
  catalog (aliases and re-exports included), `dict.empty`, and `expect.*`
  assertions including `some`/`none`/`ok`/`err`. Host-only helpers (`Decimal`,
  `Bytes`, `JsonNumber`, `utf8.parse_decimal`, and `hex`/`base64`) remain
  explicit `unknown: unsupported-construct` in target-generated harnesses
  rather than diverging; the shared verifier IR interpreter evaluates them.

Remaining native harness gaps are intentional and are reported per target
rather than executed by the generated harnesses: generic procedures report
`unknown: generic` (per D11), and contracts using host-only non-contract types
(`Decimal`, `JsonNumber`, `Bytes`, `hex`/`base64`, `utf8.parse_decimal`) or
other unsupported types/forms (`Utf16`/`Utf32`, arrays, functions/handles,
explicit `return`/`break`/`continue` inside contract blocks, loops, and
unsupported helpers/lambdas) produce per-target synthetic
`unknown: unsupported-construct` results for skipped contracts instead of
cloning a shared-interpreter/Rust baseline as `tested`. The shared verifier IR
interpreter still evaluates host-only contracts. `--emit-tests` still emits the
harness with only the supported procedures' obligations.

## Fixed-width integers and D2 overflow side conditions

`lt-verify` models the LT fixed-width integer types `U8`, `U16`, `U32`, `U64`,
`U128`, `I8`, `I16`, `I32`, `I64`, and `I128`:

- **Value-level checked semantics** (`lt_verify::int`, re-exported from
  `lt_verify::runtime`): `checked_add/sub/mul/div/rem/neg` operate on
  `(IntType, IntValue)` and return `Result<IntValue, NumError>` with
  `NumError::{DivisionByZero, Overflow}`. Division truncates toward zero,
  remainder follows the dividend sign, `MIN / -1` is `Overflow`, and
  `MIN % -1 == Ok(0)`. Literals use a sign-magnitude `IntLit`, so `I128::MIN`
  and `U128::MAX` parse and run losslessly.
- **Runtime interpreter**: parameters, typed `let`s, and returns coerce literal
  values to their declared fixed-width type into `Val::Fixed { ty, value }`.
  Explicit `int.add(a, b)`, `int.sub`, `int.mul`, `int.div`, `int.rem`, and
  `int.neg` return LT `Result` values (`Ok`/`Err(NumError.*)`) and propagate
  numeric `Result` operands left-to-right. Bare source operators `+ - * / %`
  and unary `-` on fixed-width operands are value-level checked: on success
  they yield the raw fixed-width value (preserving existing unannotated
  fixtures/scripts), and on overflow/division-by-zero they fail evaluation
  with `NumError.*` rather than wrapping or panicking. Contextual literal
  typing is applied where a fixed-width parameter/`let`/return annotation is
  present; an unconstrained literal defaults to legacy unbounded `Int`.
- **Tier 3/4 symbolic obligations**: symbolic values carry their fixed-width
  type, and implementation-body checked ops emit side-condition obligations
  with id `<proc>#overflow[<line>]` (kind `overflow`; repeated ops on one line
  add `.2`, `.3`, ...). Range bounds are derived from the operand type,
  division/remainder add `divisor != 0` and the signed `MIN / -1` exclusion
  (`MIN % -1` stays valid), and successful side conditions are assumed for
  following operations on the path. Fixed-width parameters are constrained to
  their type range as preconditions (except 128-bit bounds, below). Contract
  expressions (`requires`/`ensures`/`assume`/invariants/refinements) follow D2:
  their integer arithmetic is total mathematical `Z` with no overflow side
  conditions; reading a fixed-width value is exact and total.
- **Solver limits**: linear addition/subtraction, multiplication by constants,
  constant division/remainder, and `x % ±1` are encoded; variable-divisor
  division/remainder and nonlinear multiplication remain `unknown`. `U128`
  (whose max exceeds the solver's i128 rational constants) and `I128`
  (whose min/max boundary is not safe in i128 intermediate arithmetic) degrade
  checked-op range obligations to an `unknown: ..._range` reason instead of
  panicking; simple 128-bit contracts such as `out == x` still prove.

## Tests

```sh
cargo test --manifest-path crates/lt-verify/Cargo.toml
```

`tests/verify.rs` ports all 13 scenarios from
`spikes/verify/test/verify.test.ts` using fixtures copied into
`tests/fixtures/`; core tests are pure Rust. `tests/external_solver.rs` uses
temporary executable shell scripts as fake solvers (responding to `--version`
and reading SMT-LIB from stdin), so those tests need no real `z3` binary. Native
harness tests cover result-line protocol parsing (including Node TAP `\#`
escaping), `runner-error` / `runner-unavailable` mapping (via a fake/empty
`PATH`), emitted `ts`/`py`/`go`/`c`/`rs` harness execution, and the golden
cross-target candidate sequence (`tests/fixtures/tier1_conformance.lt`), using
each toolchain only when it is installed.

## Deliberate limits (same as the spike)

- Real `.lt` parsing/type-checking goes through `lt-syntax`/`lt-hir`
  (including package-qualified imports resolved from provided files). The
  shared IR interpreter and AST fallback support structs/enums, Option/Result
  constructors, fixed-width ints, `Utf8`, host-only `Decimal`/`Bytes`/
  `JsonNumber` (including `utf8.parse_decimal` and `hex`/`base64`), List/Map/Dict/
  Set literals and common methods (`.len`, `.get`, `.insert`, `.map`, `.filter`,
  `.sort_by`, `.enumerate`, `.zip`, text trim/slice/chars/split/parse_int/convert,
  …), lambdas, `if`/`while`/`for`, `match` (guards, or-patterns, struct/variant
  patterns), `?` propagation, destructuring `let`, indexing, and
  `let`/assign/return/break/continue. Constructs outside the supported fragment
  (`Utf16`/`Utf32`, bitwise/shift, handles, JSX, templates, generics, unsupported
  types, etc.) are lowered to explicit unsupported nodes and reported as
  `unknown: unsupported-construct` instead of failing to parse; target-generated
  harnesses likewise keep host-only constructs as explicit `unknown`.
- The symbolic solver remains the linear fragment: symbolic list/map/dict/
  record/lambda/`if`/field expressions become `unknown` (not `proven`), while
  `match`, `?`, index, destructuring, `for`, `break`, and `continue` are
  reported as `unknown: unsupported-construct`; bitwise/shift operators and
  explicit `int.*` calls inside specs are not modeled, and 128-bit extreme
  symbolic bounds degrade to `unknown`.
- `spec_sha256` is a ghost-only hash (A3): it hashes contract clauses
  (`requires`/`ensures`/`assume`), `decreases`, loop invariants/decreases with
  loop kind/condition/iterator and position, struct/enum invariants,
  `refine` predicates, `verify.model`, and `spec` helper signatures/bodies.
  Ordinary implementation bodies, signatures, formatting, and comments are
  excluded; changes inside ghost forms (including unsupported literals,
  templates, and type text) change the hash. The receipt's `sha256` remains the
  whole-file hash.
- Symbolic narrowing is implemented for the common `check_<type>` patterns
  (`match` on `Some`/`None`, `.is_some()`/`.is_none()`, `== None`/`!= None`);
  other `match` shapes and unsupported method calls degrade to `unknown`
  rather than unsound proof/failure. Construction obligations cover the paths
  listed above; later mutations/reassignments of nested struct fields remain out
  of the fragment. Structured A9 reasons (`unsupported-predicate`,
  `unsupported-generic`, `refined_param_rejected`, `unsupported-construct`,
  `runner-error`, `runner-unavailable`) are normalized in receipt JSON and
  human output without duplicated `unknown:` prefixes.
- `assume` is conjoined into preconditions and marks passing obligations
  `assumed`; private-only enforcement is not type-checked.
- `decreases` is accepted syntax but not discharged; recursion is
  `unknown: recursion`.
- Native Tier 1 harnesses cover the composite subset described under
  `--emit-tests` (128-bit integers, `Option`/`Result`/`List`/`Map`/`Dict`/`Set`,
  `Ascii` on all five targets including C `lt_ascii`, concrete and
  monomorphized generic user structs/enums, cross-module named types,
  bounded-depth recursive types, built-in `NumError`/`Rounding`, nested
  combinations, `match`/`if` value blocks, lambdas, inlined pure helpers,
  `?`, `map.from`, struct/variant constructors, and the listed text/list
  methods in contracts). Generic procedures, other unsupported types, and
  unsupported contract expression forms are skipped by the native harnesses and
  reported per target as synthetic `unknown: generic` or
  `unknown: unsupported-construct` results in runtime `--level contracts`
  receipts instead of cloning a baseline `tested` result. Harness result lines
  from Node's TAP reporter are escaped (`\#`) and are normalized by the parser.
- External solver support targets z3-compatible SMT-LIB2 `QF_LIA` with no
  incrementality: each vacuity/VC query starts a fresh process, `get-model` only
  decodes simple integer constant assignments, and the per-query timeout is a
  fixed 10 seconds. Unsupported encoding/operators or solver failures degrade
  to `unknown`, never `proven`.
