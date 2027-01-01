# Design note: low-level types, fixed-scale Decimal, and boundary conversion

Status: **implemented and shipped in 0.17.0; the post-0.18 audit pass closed on 2026-12-31, with affected units due for a rerun after v6 and Project profiles** ([audit status](../../engineering/audit/README.md)); maintained through 0.20.x. Target: post-v4, breaking before 1.0.

> **Current-state note (0.20.x).** The type system, Decimal, text types,
> boundary modes, and JSON/JsonNumber rules below remain current. On top of
> them, 0.18.0 adds explicit `std` package imports
> ([stdlib-packages.md](stdlib-packages.md)), native packages and compiler
> plugins ([native-packages.md](native-packages.md)), and `lt verify`. 0.19.0
> adds the opt-in `api abi` C ABI v1 refinement ([c-abi.md](c-abi.md)). 0.20.0
> adds v6 Exposure/Use syntax, Project profiles and pure-LT config overlays
> ([project-profiles.md](project-profiles.md)), and `lt.lock` v3 without
> changing the numeric, text, Decimal, or boundary semantics below.

This plan builds on spec v4 (`Decimal` + checked numeric `Result<T, NumError>`,
`unwrap` removal, nested match exhaustiveness) and keeps `api` as the host
contract marker separate from `export` (LT visibility).

## 1. Locked decisions

- Base semantics: v4 checked arithmetic; all arithmetic failures are
  `Result<T, NumError>`; `option.unwrap`/`result.unwrap` do not exist; `match`
  is exhaustive through nested patterns; indexing returns `Option`.
- `api` stays. `api` marks host contract declarations; `export` is LT package
  visibility. Existing closure/generic restrictions remain.
- Remove legacy `Int` and `Str`. Keep `Bytes`.
- All low-level types are nominal and have explicit mappings on all five
  targets.
- Breaking change against v4; no compatibility layer for `Int`/`Str`/dynamic
  `Decimal`.
- Core scope is immutable values only. Mutable buffers, pointers, borrowed
  views, layout, FFI profile, and fixed floats are a separate plan.

## 2. Fixed-width integers

### 2.1 Types

Public: `U8`, `U16`, `U32`, `U64`, `I8`, `I16`, `I32`, `I64`, `I128`, `U128`.

- Two's complement, checked operations: `+ - * / %` and unary `-` return
  `Result<T, NumError>`; overflow is `Err(Overflow)`, `/0` and `%0` are
  `Err(DivisionByZero)`, `MIN / -1` is `Err(Overflow)`, `MIN % -1` is `Ok(0)`.
  Division truncates toward zero; remainder sign follows the dividend.
- Bitwise `& | ^ ~ << >>`; shift count is `U64`, effective count is
  `n % width`; `>>` arithmetic for signed, logical for unsigned.
- Integer literals are contextually typed; default `I64`; literals outside a
  target type's range are compile errors. No implicit conversion between
  variables.
- Canonical stdlib sizes: lengths/indices `U64`, byte values `U8`, code points
  `U32`.
- Conversions are receiver built-ins: `x.to_<T>()` wraps/truncates low bits,
  `x.try_to_<T>() -> Option<T>` range-checks. No `to_int`/`from_int`.
- `Bytes` gets endian helpers for all widths, including 128-bit.

### 2.2 Mapping

| LT | TypeScript | Python | Go | C | Rust |
|---|---|---|---|---|---|
| `U8/U16/U32` | `number` + mask helper | `int` + mask | `uint8/16/32` | `uint8/16/32_t` + helper | `u8/u16/u32` |
| `U64` | `bigint` + `asUintN(64)` | `int` + mask 64 | `uint64` | `uint64_t` + helper | `u64` |
| `I8/I16/I32` | `number` + sign helper | `int` + sign helper | `int8/16/32` | `int8/16/32_t` + helper | `i8/i16/i32` |
| `I64` | `bigint` + `asIntN(64)` | `int` + mask 64 | `int64` | `int64_t` + helper | `i64` |
| `I128` | `bigint` + `asIntN(128)` | `int` + mask/sign 128 | multi-limb `lt.I128` | multi-limb `lt_i128` | `i128` |
| `U128` | `bigint` + `asUintN(128)` | `int` + mask 128 | multi-limb `lt.U128` | multi-limb `lt_u128` | `u128` |

C/Go use a portable multi-limb runtime (no `__int128` dependency) for
arithmetic, bitwise, shifts, comparison, display, conversions, and endian
helpers. TS/Python boundary conversion: `number` for ≤32-bit, `bigint` for
64/128-bit; no cross `number` ↔ `bigint` auto-conversion.

## 3. Text types

### 3.1 Types and invariants

| Type | Invariant | Unit | U+0000 |
|---|---|---|---|
| `Ascii` | bytes `0x00..0x7F` | byte | allowed |
| `Utf8` | valid UTF-8 / Unicode scalar values | byte/text | allowed |
| `Utf16` | 16-bit code units; unpaired surrogates allowed | code unit | allowed |
| `Utf32` | valid Unicode scalar values | scalar | allowed |
| `Bytes` | arbitrary bytes, no encoding | byte | allowed |

- `Utf8`/`Utf32` reject lone surrogates; `Utf16` and `Bytes` preserve them.
- `Str` legacy is removed. There is no `CStr`, `Text`, or `ZStr`.
- Full text operations live on `Utf8`; `Ascii`/`Utf16`/`Utf32` expose
  unit-level operations and explicit conversions.
- String literals produce `Utf8`; `\u{0}` is allowed. Templates/interpolation
  produce `Utf8`.
- `Dict` keys are `Utf8`; `Map`/`Set` stay generic over `Ord`.
- Namespace migration: `str.*` → `utf8.*`; `bytes.to_str/from_str` →
  `bytes.to_utf8/from_utf8`; `display.to_string -> Utf8`.
- Conversions are explicit `Option`/`Result`; no lossy replacement. Text
  encoding conversion never rounds or substitutes characters.
- C `const char *` interop is boundary helpers only (`utf8_to_cstr`,
  `utf8_from_cstr`), not a language type.

### 3.2 Mapping

| LT | TypeScript | Python | Go | C | Rust |
|---|---|---|---|---|---|
| `Ascii` | `string` native in `api` | `str` native in `api` | `type Ascii string` | `lt_ascii {ptr,len}` | newtype |
| `Utf8` | `string` native in `api` | `str` native in `api` | `type Utf8 string` | `lt_utf8 {ptr,len}` | newtype |
| `Utf16` | `string` (UTF-16 code units) | `lt.Utf16` wrapper | `type Utf16 []uint16` | `lt_utf16 {ptr,len}` | `Utf16(Vec<u16>)` |
| `Utf32` | `string` native | `str` native | `type Utf32 []rune` | `lt_utf32 {ptr,len}` | `Utf32(Vec<char>)` |
| `Bytes` | `Uint8Array` | `bytes` | `[]byte` | `lt_bytes {ptr,len}` | `Bytes(Vec<u8>)` |

TS/Python `api` signatures use native primitive/text types; C/Go/Rust keep
nominal/defined/newtype representations. Python `Utf16` uses a wrapper because
Python `str` is a code-point sequence, not UTF-16 code units.

## 4. Fixed-scale Decimal

Only `Decimal<S, W>` exists; `Decimal<S>` is sugar for `Decimal<S, I128>`.

- `S` is a compile-time scale `0..=28`; out of range is a compile error.
- `W` is a signed coefficient width, `I64` or `I128` only.
- Value is the coefficient only; scale is in the type, not stored at runtime.
- Syntax is a built-in `Decimal` special case (constant scale plus default
  `W=I128`), not general const generics/default type parameters.
- Decimal literals are contextually typed; unconstrained defaults to the
  written fractional digit count and `W=I128`. Non-zero digits beyond `S` are a
  compile error; excess trailing zeros may be trimmed. Fixed integers do not
  implicitly convert to Decimal.
- Host parameter is the coefficient integer: TS/Python `bigint`/`int`; Go/C
  monomorphized named coefficient type per `(S,W)`; Rust `Decimal<S,W>` newtype
  around `i64`/`i128`.
- All operations only for the same `(W,S)`; cross scale/width requires explicit
  conversion.

Operations:

- `+ -`: checked coefficient in `Decimal<S,W>`.
- `*`: same `W`, result `Decimal<S1+S2, W>`; `S1+S2 > 28` is a compile error;
  coefficient overflow is `Result` error.
- `/`: exact-only at scale `S`; non-terminating → `Err(NonTerminating)`;
  terminating but needing more than `S` digits → `Err(ScaleOverflow)`;
  division by zero → `Err(DivisionByZero)`.
- `%`: same `(W,S)`, result scale `S`, sign follows dividend, zero divisor
  error.
- Unary `-`/`abs`: checked overflow at coefficient MIN.
- Explicit rounding only: `decimal.round`, `decimal.add_round`,
  `sub_round`, `mul_round`, `div_round` return `Result<Decimal<S,W>, NumError>`;
  target `S/W` comes from context; no context is a compile error.
- Conversion between Decimal scales/widths: widening checked overflow;
  narrowing exact only; rounding goes through explicit functions.
- `decimal.from_<fixedint>(x) -> Result<Decimal<S,W>, NumError>` because
  `x * 10^S` may overflow.
- `utf8.parse_decimal` and `JsonNumber -> Decimal<S,W>` are exact-only:
  optional sign, digits, fraction, exponent (no underscores); excess trailing
  zeros trimmed minimally; non-zero beyond `S`, overflow, or invalid syntax
  gives `None`; never rounds. `S/W` comes from context.
- `NumError` is `{ DivisionByZero, Overflow, ScaleOverflow, NonTerminating }`;
  `InvalidScale` is removed. `Rounding` remains
  `{ HalfEven, HalfUp, Trunc, Floor, Ceil }`.

## 5. JSON and `JsonNumber`

Final prelude enum:

```lt
Value :: enum {
  Null
  Bool(Bool)
  Int(I64)
  Number(JsonNumber)
  Str(Utf8)
  Array(List<Value>)
  Object(Dict<Value>)
}
```

- `JsonNumber` is a validated nominal type storing the exact JSON number
  lexeme (including `1.50`, `-0`, `1e2`) and accepts the full JSON number
  grammar including exponents.
- Constructor: `json.number(Utf8) -> Option<JsonNumber>`.
- Mapping: TS branded string, Python `NewType(str)`, Go
  `type JsonNumber string`, C `lt_json_number {ptr,len}`, Rust newtype.
- `json.parse(text: Utf8) -> Result<Value, Utf8>`:
  - integer tokens fitting `I64` become `Value.Int(I64)`;
  - every other valid number token becomes `Value.Number(JsonNumber)`; numeric
    range is never a parse error;
  - `\u0000` is accepted and preserved in `Utf8` strings;
  - malformed JSON, invalid strings, trailing garbage, and depth >128 still
    fail.
- `json.stringify(Value) -> Utf8` writes `JsonNumber` lexemes verbatim, escapes
  `\u0000`, and preserves object key order. `Value.Str` uses `Utf8`; `Bytes`
  is not JSON data.

## 6. Complete type mapping

Primitives/text/Decimal use native spelling in TS/Python `api` signatures;
C/Go/Rust use nominal types. Composite types keep nominal wrappers/brands.

### 6.1 Scalar and nominal

| LT | TypeScript | Python | Go | C | Rust |
|---|---|---|---|---|---|
| `Bool` | `boolean` | `bool` | `bool` | `bool` | `bool` |
| no result (internal `Unit`) | `void` | `None` | `struct{}` | `void` | `()` |
| `Decimal<S,W>` | `bigint` native | `int` native | named `int64`/128 type | named `int64`/128 struct | `Decimal<S,W>` newtype |
| `JsonNumber` | branded `string` | `NewType(str)` | `type JsonNumber string` | `lt_json_number {ptr,len}` | newtype |
| `struct` | readonly class | frozen dataclass | struct + constructor | struct | struct |
| `enum` | tagged class/union | frozen dataclass/union | `lt.Variant`/tagged struct | tag + union | native enum |
| `Handle` (`Name :: handle`) | `unknown` | `object` | `any` | `void *` | `*mut core::ffi::c_void` |
| `Option<Handle>` | `lt.Opt<unknown>` | `_lt.Opt[object]` | `lt.Variant` | `void *` (`NULL` = `None`) | `Option<*mut core::ffi::c_void>` |
| `(A,B)->R` | `(a,b)=>R` | `Callable[[A,B],R]` | `func(A,B) R` | closure struct `{env,fn}` | `Rc<dyn Fn(A,B)->R>` |
| generic decl | generic | `Generic`/`TypeVar` | type parameter | closed monomorphization | generic |
| `Option<T>` | `lt.Opt<T>` | `lt.Opt[T]` | `lt.Opt[T]`/`lt.Variant` | tagged struct; `Option<handle>` and `Option<(..) -> ..>` are nullable pointers | `Option<T>` |
| `Result<T,E>` | `lt.Res<T,E>` | `lt.Res[T,E]` | `lt.Res[T,E]`/`lt.Variant` | tagged struct | `Result<T,E>` |

`Handle` is an opaque host-owned value, not a pointer or an integer ID; the host
creates, owns, and frees it, while LT only stores, passes, returns, and hands it
to host callbacks. Types containing a handle lose `Eq`/`Ord`/`Display`, and C
emits no `LtEq_*`/`LtCmp_*`/`LtDisp_*` helpers for handles or handle-containing
types. Only C and Rust use the nullable-pointer optimization for `Option<Handle>`;
TypeScript, Python, and Go use their tagged `Option` runtime.

### 6.2 Collections

| LT | TypeScript | Python | Go | C | Rust |
|---|---|---|---|---|---|
| `List<T>` | `LtList<T>` branded `readonly T[]` | `list[T]` | `lt.List[T]` | `lt_list` | `Vec<T>` |
| `T[N]` | `readonly [T, ...]` tuple | `tuple[T, ...]` | `[N]T` | wrapper `{T v[N];}` | `[T; N]` |
| `Map<K,V>` | `LtMap<K,V>` brand | `lt.Map[K,V]` | `lt.Map[K,V]` | `lt_map` | `BTreeMap<K,V>` |
| `Set<T>` | `LtSet<T>` brand | `lt.Set[T]` | `lt.Set[T]` | `lt_set` | `BTreeSet<T>` |
| `Dict<V>` | `LtDict<V>` brand | `lt.Dict[V]` | `lt.Dict[V]` | `lt_dict` | `lt::Dict<V>` |
| `Bytes` | `Uint8Array` | `bytes` | `[]byte` | `lt_bytes {ptr,len}` | `Bytes(Vec<u8>)` |

C generic declarations use closed monomorphization; hosts call concrete
symbols or concrete wrappers.

## 7. Boundary `api`: convert vs trap

- Global default in `lt.toml`:

  ```toml
  [api]
  boundary = "convert"
  ```

- Per-function overrides: `api(convert)` / `api(trap)`.
- Applies to `api` parameters (host → LT) only; return values are valid by
  construction. Not used for implicit LT conversions.
- Only converts within the same domain (numeric → fixed/Decimal coefficient,
  string → text encoding); cross-domain conversions such as `string` to
  `Bytes`, `Utf8` to `JsonNumber`, or `Utf8` to `Decimal` stay explicit
  functions.

Default `convert` lossy rules:

- Fixed integer: fractions truncate toward zero; overflow wraps low bits;
  NaN/±Infinity trap.
- `Utf8`: unpaired surrogate code unit → U+FFFD; NUL preserved.
- `Ascii`: code point > `0x7F` or surrogate → `?`; NUL preserved.
- `Utf32`: unpaired surrogate → U+FFFD.
- `Decimal<S,W>` coefficient outside `W` wraps low `W` bits; no fractional
  input because host passes a coefficient.
- `trap` mode replaces every lossy rule above with a trap.

Remaining traps are host-level only: trap-mode boundary violations,
non-convertible domains/NaN/Inf, invalid handles, stack overflow, OOM, FFI
misuse, and test-runner `expect.*` assertions.

## 8. Migration from v4

Breaking:

- `Int` removed: fixed-width types; default integer literal `I64`, `U64` for
  lengths/indices, `U8` byte values.
- `Str` removed: `Utf8`; `str.*` → `utf8.*`; `bytes.to_str/from_str` →
  `to_utf8/from_utf8`; templates/Display/JSON use `Utf8`.
- Dynamic `Decimal` removed: `Decimal<S,W>`; `Value` uses
  `Int(I64)`/`Number(JsonNumber)`/`Str(Utf8)`; `NumError.InvalidScale` removed;
  JSON accepts `\u0000`.
- Update spec, grammar, guide, backends, playground corpus, editor grammar,
  `lt api` manifest, and all conformance/fixture tests.

## 9. Implementation phases

1. **Phase 0 — Spec/grammar/fixtures**: type names, fixed-width syntax and
   receivers, text types, `Decimal<S,W>` built-in syntax, `api(convert)`/
   `api(trap)`, `JsonNumber`, conformance and native boundary fixtures.
2. **Phase 1 — Fixed-width integers**: checker/HIR/IR, 128-bit runtime C/Go,
   TS/Python helpers, bitwise/shift/endian, conversions, manifest.
3. **Phase 2 — Text types**: `Ascii`/`Utf8`/`Utf16`/`Utf32`, remove `Str`,
   `utf8.*` stdlib, C length-prefixed runtime, Python wrapper, nominal host
   mappings, template/Display/JSON string migration.
4. **Phase 3 — Fixed-scale Decimal + JsonNumber**: built-in Decimal type,
   contextual inference, checked operations/rounding/parse, JSON lexeme model,
   remove dynamic Decimal and `InvalidScale`.
5. **Phase 4 — Boundary config and hardening**: `convert`/`trap` emitters and
   runtime wrappers, cross-target conformance, strict host checkers, docs and
   playground update.

## 10. Repository touchpoints

- `crates/lt-syntax`: AST/parser/lexer (built-in type names, receiver
  conversions, `api(...)` modifier, Decimal special syntax, bitwise/shift).
- `crates/lt-hir`: type kinds, nominal identity, literal inference, checked
  operator/conversion rules, Decimal specialization, boundary-mode validation.
- `crates/lt-ir` and lowering: arithmetic/bitwise/shift/endian/text/Decimal/
  JSON/conversion builtins.
- `crates/lt-emit-{ts,py,go,c,rs}` and `runtimes/{ts,py,go,c,rs}`: mappings,
  128-bit runtimes, text wrappers, Decimal monomorphization, `JsonNumber`,
  convert/trap boundary wrappers.
- `crates/lt-cli`: `lt api` manifest, LSP hover/completion/diagnostics,
  `lt.toml` boundary config.
- `tests/conformance`, `tests/surface/api.json`, `tests/native_api`,
  `playground/`, docs and `docs/SUMMARY.md`.

## 11. Risks

- C/Go 128-bit division/remainder and endian helpers need full conformance.
- TS/Python native boundary signatures remove compile-time encoding/Decimal
  width distinction; runtime conversion must be consistent and documented.
- C/Go monomorphization per `(S,W)` increases symbol count; manifest and
  naming must stay deterministic.
- The v4 migration is broad; land in phases with the five-target gate.
