# Spec v4: Decimal and checked numeric Result — locked design & plan

Status: **implemented and shipped** (breaking, shipped in 0.17.0); historical design and plan.

This note records the decisions agreed in the design grilling. It supersedes
the numeric, operator, error/trap, `Value`, and Decimal-related sections of
[`docs/spec.md`](../docs/spec.md) once v4 implementation lands. `Float` and the
`math` package stay removed.

## Locked design

### Decimal primitive

- `Decimal` is a built-in primitive: exact base-10 value
  `coefficient × 10^-scale`, with signed `i128` coefficient (full range,
  including `i128::MIN`) and per-value `scale` in `0..=28`.
- Scale is preserved per value. `Eq` and `Ord` compare numerical value; `Ord`
  ignores stored scale. `Display` preserves stored scale (`1.50` displays
  `1.50`, `5.0` displays `5.0`). `Display`, `Eq`, `Ord` are built-in and not
  overridable, like `Int` and `Bytes`.
- Literals: `digits.digits`, optional `_` separators inside digit runs
  (`1.5`, `1_000.50`). No exponent literal. `1.` remains `Int` field access;
  `.5` is invalid.
- Input with more than 28 fractional digits is handled without rounding:
  trim only excess trailing zeros to reach scale 28; any non-zero digit that
  still needs a scale above 28 is rejected (compile error for literals,
  `None` for `str.parse_decimal`, `Err` for `json.parse`).
- Widening: `Int` widens implicitly to `Decimal` wherever `Decimal` is
  expected (mixed operands, typed bindings, arguments, returns, mixed
  collection literals). No `Decimal -> Int` implicit conversion. Two `Int`
  operands stay `Int`.

### Numeric functions, Result, and auto-propagation

Arithmetic is checked and returns `Result<T, NumError>`. Operators are sugar
for canonical functions:

| Operator | Lowers to |
|---|---|
| `a + b`, `a - b`, `a * b`, `a / b`, `a % b`, `-a` | `int.add/sub/mul/div/rem/neg` when both underlying types are `Int`, else `decimal.*` with `Int -> Decimal` widening |
| `==`, `!=` | `eq.eq`, `eq.ne` (always `Bool`) |
| `<`, `<=`, `>`, `>=` | `ord.lt`, `ord.le`, `ord.gt`, `ord.ge` (always `Bool`) |

- Auto-propagation is expression-level and limited to numeric operations
  returning `Result<_, NumError>`: operands may be `T` or
  `Result<T, NumError>`, evaluated left-to-right; the first `Err` operand is
  returned directly. User-defined functions and other error types do not
  auto-propagate.
- Comparisons return plain `Bool`, accept plain `Eq`/`Ord` values only, and do
  not auto-propagate `Result` operands. Handle results with `?`/`match` first.
  Types without `Eq`/`Ord` are a compile error.

#### `Int` (checked, no wrapping)

- `int.add/sub/mul/neg`: `Err(Overflow)` on out-of-range, including
  `-Int.min`.
- `int.div`: truncating toward zero; `/ 0` -> `Err(DivisionByZero)`;
  `Int.min / -1` -> `Err(Overflow)`.
- `int.rem`: sign follows dividend; `% 0` -> `Err(DivisionByZero)`;
  `Int.min % -1` -> `Ok(0)`.

#### `Decimal` (exact-only; no silent rounding)

- `decimal.add/sub`: align scale to `max(sa, sb)`; coefficient outside `i128`
  -> `Err(Overflow)`.
- `decimal.mul`: exact product; result scale `sa + sb`; scale > 28 ->
  `Err(ScaleOverflow)`; coefficient overflow -> `Err(Overflow)`.
- `decimal.div`: exact quotient only. Non-terminating -> `Err(NonTerminating)`;
  terminating but needs > 28 fractional digits -> `Err(ScaleOverflow)`;
  coefficient overflow -> `Err(Overflow)`; divisor 0 ->
  `Err(DivisionByZero)`. When exact, result scale starts at
  `max(sa, sb)` and extends minimally until the remainder is 0.
- `decimal.rem`: align to `s = max(sa, sb)` (scaling overflow ->
  `Err(Overflow)`), integer remainder truncating toward zero with sign of
  dividend, result scale `s`; divisor 0 -> `Err(DivisionByZero)`. Example:
  `5.50 % 2.0 = 1.50`, `-7.0 % 2.0 = -1.0`.
- `decimal.neg/abs`: `Err(Overflow)` on `i128::MIN`.

### Errors and rounding

- Built-in enum `NumError { DivisionByZero, Overflow, ScaleOverflow,
  NonTerminating, InvalidScale }`. No payload/message function; deterministic
  structural `Display`.
- Built-in enum `Rounding { HalfEven, HalfUp, Trunc, Floor, Ceil }`:
  `HalfUp` away from zero on ties, `HalfEven` to even, `Trunc` toward zero,
  `Floor` toward -infinity, `Ceil` toward +infinity.
- Explicit rounding functions, all `Result<Decimal, NumError>` with numeric
  auto-propagation and scale in `0..=28` (otherwise `Err(InvalidScale)`):
  `decimal.round(d, scale, mode)`,
  `decimal.add_round/sub_round/mul_round/div_round(a, b, scale, mode)`.
  Results are stored with exactly the requested scale (zero-padded).
  `_round` names avoid same-name overloading; LT only allows overloading by a
  differing receiver type.
- Operators and non-`round` decimal functions never round silently.

### Stdlib surface

- `int.add`, `int.sub`, `int.mul`, `int.div`, `int.rem`, `int.neg`.
- `decimal.add`, `decimal.sub`, `decimal.mul`, `decimal.div`, `decimal.rem`,
  `decimal.neg`, `decimal.abs`, `decimal.round`,
  `decimal.add_round`, `decimal.sub_round`, `decimal.mul_round`,
  `decimal.div_round`.
- `decimal.from_int(Int) -> Decimal` (total),
  `decimal.scale(Decimal) -> Int`,
  `decimal.to_int(Decimal) -> Option<Int>` (only exact integers fitting i64).
- `str.parse_decimal(Str) -> Option<Decimal>`: optional sign, digits,
  fraction, optional exponent; no `_`; rejects invalid/out-of-range/
  unrepresentable values; trims only excess trailing zeros; never rounds.
- `str.parse_int(Str) -> Option<Int>` stays. `option.unwrap` and
  `result.unwrap` are removed; use `match`, `?`, or `unwrap_or`.
- Generic comparisons: `eq.eq`, `eq.ne`, `ord.lt/le/gt/ge`; `ord.cmp` stays.

### Traps

- No traps for LT-level operations: arithmetic failures are `Result`,
  indexing/parsing use `Option`/`Result`, `unwrap` is removed, and all
  non-exhaustive matches (including nested patterns) are compile errors.
- Host failures remain outside LT value semantics: invalid values at an `api`
  boundary, stack overflow/unbounded recursion, OOM, and `expect.*`
  test-runner failures.

### JSON and `Value`

- `Value.Decimal(Decimal)` added to the prelude `Value`.
- `json.parse` classifies by lexeme:
  - plain integer token (no `.` or `e/E`) -> `Value.Int` if it fits `i64`;
  - plain integer outside `i64` -> `Value.Decimal` (scale 0) if it fits
    `Decimal`, otherwise `Err`;
  - token containing `.` or `e/E` -> `Value.Decimal` if exactly representable
    (trailing-zero trimming rule applies; exponent normalized to
    coefficient + scale), otherwise `Err`.
- `json.stringify`: `Value.Decimal` with scale > 0 writes a decimal point
  preserving stored scale; scale 0 writes `e0` (e.g. `1000e0`) so type and
  scale round-trip; `Value.Int` writes a plain integer. `Bytes` remains
  non-JSON.
- `json.parse` error type stays `Result<Value, Str>`.

### `api` representations

| Target | `Decimal` |
|---|---|
| Rust | `lt::Decimal` (`i128` + scale) |
| TypeScript | `lt.Decimal` immutable helper (`bigint` + scale) |
| Python | generated `lt.Decimal` helper (not stdlib `decimal.Decimal`) |
| Go | `lt.Decimal` struct (128-bit coefficient limbs + scale) |
| C | `lt_decimal` struct in runtime header |

`Decimal` is allowed in `api` positions like `Int`/`Bytes`. Manual host
`Decimal` values are validated at boundaries (scale `<= 28`); violations
remain host-contract failures. `NumError` and `Rounding` are built-in enums
and need target mappings if they appear in `api` signatures or `Result`.

### Reserved names

- Pseudo-packages: add `int`, `decimal`, `eq` to the reserved list (`ord`,
  `str`, `list`, `map`, `dict`, `set`, `array`, `option`, `result`,
  `display`, `json`, `expect`, `bytes`, `value` already reserved).
- Built-in type names: add `Decimal`, `NumError`, `Rounding`.

## Implementation plan

### Wave 0 — baseline

Finish and commit in-flight `Bytes`/native-collections work first; start v4 on
a clean branch above it. This note is the design source of truth.

### Wave 1 — core language

- `crates/lt-syntax`: `TokenKind::Decimal`, `Expr::Decimal`, parser/formatter,
  lexer/parser/format tests.
- `crates/lt-hir`: `Ty::Decimal`; prelude `Decimal`, `NumError`, `Rounding`;
  namespaces `int.*`, `decimal.*`, `eq.*`, `ord.*`; widening `Int -> Decimal`;
  arithmetic result typing and auto-propagation; removal of `unwrap`;
  compile-time exhaustiveness incl. nested patterns; reserved names.
- `crates/lt-ir`: `IrTy::Decimal`; literal validation/parsing; operator
  lowering to builtin `Result`; auto-propagation lowering; checked builtins;
  new `decimal` runtime domain; JSON/Value helpers.
- Gate: `cargo test -p lt-syntax -p lt-hir -p lt-ir` plus compile fixtures
  covering every rule above.

### Wave 2 — runtimes and emitters

Reference order: Rust -> C -> Go -> Python -> TypeScript.

- Update `runtimes/{rs,c,go,py,ts}`: checked `Int` helpers (no wrapping),
  `decimal` modules (exact arithmetic, `rem`, rounding modes, 128-bit wide
  helpers, parse/format, JSON), `NumError`/`Rounding`, `Value.Decimal`,
  selective domain emission.
- Update each `crates/lt-emit-*` for representation, `Result`/auto-prop codegen,
  operator sugar, comparisons, JSON, API mapping, and golden tests.
- Gate per target, then the full five-target conformance matrix.

### Wave 3 — CLI, API, playground, conformance

- `crates/lt-cli`: `lt api --target` mappings for `Decimal`, `NumError`,
  `Rounding`; version 0.17.0; update `api_surface`/`native_api` tests.
- `crates/lt-playground`/wasm runtime bundling; regenerate evidence/usage.
- Migrate all conformance/playground cases that use direct `Int` arithmetic or
  `unwrap`; add Decimal/NumError/rounding/JSON/no-trap cases.
- Gate: `scripts/check.sh --full --refresh`.

### Wave 4 — docs, editors, release

- Update `docs/spec.md` (v4), guide pages, stdlib, grammar EBNF, backends,
  native-types/api-surface/portability notes, `README.md`, `CHANGELOG.md`,
  and add a v3 -> v4 migration guide.
- Update editor grammars/highlighters (Tree-sitter, VS Code, Neovim, Emacs)
  for decimal literals, `Decimal`, and new namespaces/enums.
- Release 0.17.0 after review and all gates pass.

## Open implementation note

The only naming adjustment from the design discussion is the `_round` suffix
on explicit rounding functions to respect LT's receiver-only overloading rule.
All other locked decisions stand as written above.


## Implementation addenda (agreed during rollout)

- Negative numeric literals (`-1`, `-1.5`, `-9223372036854775808`) are constant-folded
  literals and keep type `Int`/`Decimal`; unary `-` on a non-literal expression remains
  checked `int.neg`/`decimal.neg` returning `Result`.
- `expect.eq`/`expect.not_equal` accept a single `Result<T, NumError>` operand by unwrapping it
  (an `Err` fails the test); if both operands are `Result<_, NumError>`, they compare as values.
