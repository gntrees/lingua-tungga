# Design note: native types, canonical namespaces, and target-native `api`

Status: **implemented through M5 plus `Bytes`, M3 native host collections,
and spec v4 `Decimal` / checked numeric `Result` across all five targets** (M1 canonical namespace, M2 per-domain runtime
modules + selective emit, M3 native host collections with documented fallbacks,
native `api`, C `const char*` / `Option<Str>` niche, recursive boundary
validation, `Bytes` native type, and M5 test coverage; remaining follow-ups
listed under [Implementation status](#implementation-status)).
Companion to [api-surface.md](api-surface.md). This note supersedes the
C-ABI-driven parts of `api-surface.md` for the default build. The deferred
C-compatible FFI profile is specified separately in
[c-abi.md](c-abi.md) as the opt-in `api abi` C ABI v1 refinement.

> **Historical scope note (current state: 0.20.x).** This document records the
> original M1–M5 native-types design. Its `Int`, `Str`, dynamic `Decimal`
> mapping tables, ambient lowercase pseudo-package calls, and `Str` NUL-free
> invariant are historical: 0.17.0 replaced those types with fixed-width
> integers, `Ascii`/`Utf8`/`Utf16`/`Utf32`/`Bytes`, `Decimal<S, W>`, and
> `JsonNumber` (see [low-level-types.md](low-level-types.md) and spec §5/§6.7);
> 0.18.0 moved stdlib types and functions to explicit `std` imports (see
> [stdlib-packages.md](stdlib-packages.md)) and added native packages and
> plugins (see [native-packages.md](native-packages.md)). C text values now use
> length-prefixed `lt_*` structs, not `const char *`. The opt-in `api abi`
> C ABI v1 refinement shipped in 0.19.0 and is specified in [c-abi.md](c-abi.md);
> the default `api` surface remains target-native as summarized in spec §6.7 and
> [backends/index.md](../backends/index.md).

> **v6 syntax note.** Current declarations use RHS contract modifiers
> (`Name :: api [abi] <RHS>`), **Use declarations** (`:: use`), and trailing
> `expose { ... } [to ...]` **Exposure** blocks (see [spec.md](../spec.md) §6/§13 and
> [ADR 0009](../adr/0009-exposure-use-syntax-v6.md)). Prefix `export`/`api` spellings
> and older type names in this historical note are superseded.

## Implementation status

Landed in the tree at the time of this note (historical M1–M5 record; see the
current-state note above):

- **M1 canonical namespace**: lowercase pseudo-package calls resolve to the
  same `Builtin` as receiver sugar (`str.len`, `list.map`, `map.get`,
  `dict.get`, `set.*`, `array.len/get`, `option.*`, `result.*`,
  `display.to_string`); receiver sugar remains valid; pseudo-package names were
  reserved then (0.18.0 replaced ambient pseudo-packages with explicit `std`
  imports); formatter/parser need no new token.
- **Spec v4 numerics**: built-in `Decimal` primitive (signed 128-bit
  coefficient, scale `0..=28`, preserved scale, literals, `Int -> Decimal`
  widening), checked `Int`/`Decimal` arithmetic returning `Result<T, NumError>`
  with auto-propagation, `int.*`/`decimal.*`/`eq.*`/`ord.*` namespaces,
  `str.parse_decimal`, JSON `Value.Decimal`, and removal of
  `option.unwrap`/`result.unwrap`.
- **Str invariant**: lexer rejects `\u{0}` in string/template literals;
  `json.parse` rejects `\u0000` in all five runtimes.
- **Rust**: `api` emits ordinary native Rust items (`String`, `Vec`,
  `BTreeMap`, `BTreeSet`, `Option`, `Result`, native structs/enums/arrays,
  `fn` pointers) in package modules; `LtStr`, `lt_api.h`, C `staticlib`
  contract, and the plain conversion layer are gone from default output.
- **Go**: `api` and non-`api` share one representation; `*Impl`,
  `LtTo*`/`LtFrom*`, and plain contract helper types are gone from default
  output. `List<T>` is `[]T`; primitive-key `Map`/`Set` use `map[K]V` /
  `map[T]struct{}` with sorted helpers; composite or non-comparable keys and
  elements use the minimal `lt.Map`/`lt.Set` ordered-entry fallbacks; `Dict<V>`
  uses the generated insertion-ordered `lt.Dict[V]` wrapper and sums use
  `lt.Variant`.
- **M3 native host collections (TypeScript, Python, Go)**:
  - TypeScript: `List<T>` is `readonly T[]`, `Dict<V>` is `Map<string,V>`, and
    primitive-key `Map`/`Set` are native `Map`/`Set` with sorted helpers.
    `WeakSet` brands distinguish `List` from fixed arrays and sorted
    `Map`/`Set` from insertion-ordered `Dict` in `disp`/`eq`/`cmp` without
    mutating host objects. Composite/object keys and elements fall back to
    `lt.LMap`/`lt.LSet`.
  - Python: `List<T>` is native `list` (copy-on-boundary), `Dict<V>` is native
    `dict`, and hashable primitive-key `Map`/`Set` use `dict`/`set` with sorted
    helpers. Composite/unhashable keys and elements fall back to
    `_lt.LMap`/`_lt.LSet`. Generated type descriptors drive recursive display
    and boundary copying so nested collection kinds survive type erasure.
  - Go: `List<T>` is `[]T`, primitive-key `Map`/`Set` use `map` with sorted
    helpers, composite/non-comparable keys and elements fall back to
    `lt.Map`/`lt.Set`, and `Dict<V>` is the generated insertion-ordered
    `lt.Dict[V]` wrapper. Reflection-based `Disp`/`Eq`/`Cmp` and `Copy` keep
    slice/array/map/set distinctions and value isolation.
  - All three preserve value isolation by copying mutable collections at `api`
    boundaries (parameters and package-binding reads) instead of on every
    internal variable/field/call/builtin read: generated code shares values
    internally and the runtime helpers are pure. An ownership pass in `lt-ir`
    then rewrites `x = x.push(v)` / `map.insert` / `map.remove` / `dict.insert`
    / `dict.remove` into in-place `*Mut` builtins when `x` is a mutable local
    that provably owns its collection (freshly created, or fresh after an
    earlier rewrite), so a build-up loop stays linear without changing value
    semantics; `lt build/test --no-ownership` reconstructs the copying form
    and conformance treats the two runs as equivalent. They keep `List`/`Array` and
    `Map`/`Dict` display distinctions, and update `lt api --target` manifest
    mappings and conformance/native-api tests.
- **C**: `Str` is `const char *` (UTF-8, NUL-terminated); literals are ordinary
  C strings and `LT_STR` is gone from generated output; the public header uses
  `const char *` (the runtime keeps `typedef const char *lt_str` internally as
  an alias).
- **`api` restrictions**: collections, generics, and function values are
  accepted in `api` positions with the explicit `api` type-closure rule kept.
  Recursive `api` type graphs are still rejected by the checker until each
  target has its own recursion diagnostic.
- **C `Option<Str>`** uses the null niche (`NULL` = `None`, non-NULL pointer =
  `Some`, including `Some("")`); string literals are plain C literals and
  `LT_STR` is no longer emitted.
- **`api` boundary validation**: api entry points trap on host `Str` values
  that violate the invariant (Rust NUL, Go/C invalid UTF-8 + NUL, Python NUL /
  lone surrogate, TypeScript NUL / lone surrogate).
- **M5 coverage landed**: canonical conformance cases (astral code points,
  checked `Int` overflow, `Decimal`, `Some("")` vs `None`), native-api host
  tests for Rust/Go/Python/C value isolation and boundary validation,
  TypeScript typecheck + validation source check, and per-target golden
  signature checks in `crates/lt-cli/tests/api_surface.rs`.
- **`Bytes`**: builtin immutable byte-sequence primitive, canonical `bytes.*`
  namespace plus receiver sugar, native representations (`Vec<u8>`, `bytes`,
  `Uint8Array`, `[]byte`, C `lt_bytes` in selective `lt_bytes.h`), structural
  `Eq`/`Ord`/`Display`, API surface and manifest support, conformance and
  native-api host tests. The `Bytes` type name and `bytes` namespace are
  reserved.
- **Opaque handles**: `api Name :: handle` is a first-class declaration kind
  (AST/HIR/IR/LSP) instead of an empty struct. `handle` remains contextual and
  usable as an ordinary identifier; only `api ... :: handle` declares a handle,
  so `Name :: handle` without `api` is an ordinary binding with a checker hint
  to add `api`. Handles are opaque host-owned values, not pointers or integer
  IDs, with the per-target mapping below; types containing a handle lose
  `Eq`/`Ord`/`Display`, and C emits no dead `LtEq_*`/`LtCmp_*`/`LtDisp_*` helpers.

Still open / deliberate fallbacks:

- **Composite-key fallbacks** are intentional: TypeScript/Python `Map`/`Set`
  use `lt.LMap`/`lt.LSet` or `_lt.LMap`/`_lt.LSet` for object/composite keys
  and elements; Go uses `lt.Map`/`lt.Set` for non-comparable or composite keys
  and elements. Go `Dict` is always the insertion-order wrapper because native
  maps are unordered. These are the minimal generated-fallback branch of the
  native-where-possible rule; future typed-metadata codegen can shrink them
  further without changing semantics.
- Per-domain runtime modules and selective emit (M2) are implemented for
  TypeScript, Python, Go, C `lt_bytes`, and Rust (Rust still emits its full
  inline `lt::*` module set; C emits `lt_bytes.{h,c}` only when used and shares
  `lt_runtime.c`).
- `scripts/check.sh --full` passes with the local test environments.

## Problem

Today the standard library and `api` contract force two different things at
once:

1. Builtin operations are mostly receiver methods (`xs.map(f)`, `s.len()`,
   `m.get(k)`) and are recognized as `Builtin` variants by receiver type. The
   qualified forms (`list.map(xs, f)`) do not exist, and the only qualified
   surfaces are `map.*`, `set.empty`, `ord`, `json.*`, `expect.*`.
2. `api` means **C-compatible contract** (`ApiTy`): no `List`/`Map`/`Set`/
   `Dict`, no closures, no generics, no recursion, and a C-shaped
   `LtStr`/tagged-struct/`lt_api.h` surface even when the consumer is Rust,
   TypeScript, Python, or Go.

The result is generated code with dual representations (`String` vs `LtStr`,
`Vec`/`BTreeMap` vs runtime wrappers, `Impl` types and `LtTo*`/`LtFrom*`
boundaries) and a standard library whose shape follows target method syntax
instead of target data types.

## Goals

- Give every type and stdlib utility one canonical, type-scoped namespace
  without adding a new token to the language.
- Make `api` and non-`api` use the same **native representation** in each
  target: no conversion layer at the contract boundary.
- Keep the five targets behaviorally identical while allowing each target to
  use its own data types and idioms.
- Split generated helpers into per-domain modules that remain self-contained.
- Keep FFI safety out of the default design; reserve a clear extension point
  for a future C-compatible profile.

## Non-goals

- C-compatible ABI / `extern "C"` generation in the default build. FFI is a
  future adapter over the semantic `api` manifest.
- Changing `Str` invariants beyond the NUL-free UTF-8 text rule; binary data
  uses the separate `Bytes` primitive (see
  [Str invariant](#str-invariant-and-c-representation)).
- Changing numeric, collection, or `Option`/`Result` semantics except where
  explicitly listed in this note.

## Decisions

### 1. Source syntax: lowercase pseudo-package + `.`

`Type::fn` is not LT syntax. At the time of this decision `::` was not a token;
the pre-1.0 Jai-style syntax cut later introduced `::` for immutable
definitions/bindings and `:=` for mutable locals, and `(A) -> B` for function
types. Qualification and pseudo-package calls continue to use `.`
(`money.format`, `Role.Member`, `json.parse`, `map.empty`). The canonical source
form therefore extends the existing lowercase pseudo-package convention:

```lt
str.len(s)          str.slice(s, 0, 3)       str.parse_int(s)
list.map(xs, f)     list.fold(xs, init, f)   list.len(xs)
map.get(m, k)       map.insert(m, k, v)      map.empty()
dict.get(d, "key")  dict.insert(d, "k", v)
set.union(a, b)     set.contains(s, x)       set.empty()
array.len(a)        array.get(a, i)
option.unwrap_or(o, d)
result.map(r, f)    result.map_err(r, f)
display.to_string(v) ord.cmp(a, b)
json.parse(text)    json.stringify(v)            bytes.from_str(s)
bytes.empty()       bytes.len(b)                  bytes.slice(b, 0, 2)
```

Reserved pseudo-package names (user packages may not use them):

`str`, `list`, `map`, `dict`, `set`, `array`, `option`, `result`, `display`,
`ord`, `json`, `expect`, `bytes`

`value` remains reserved for the prelude package. `map.empty`, `map.from`,
`set.empty`, `json.*`, `ord.cmp`, and `expect.*` keep working with
the same rule.

Receiver sugar stays forever as a pure desugaring to the same canonical
operation:

```lt
s.len()        // str.len(s)
xs.map(f)      // list.map(xs, f)
m.get(k)       // map.get(m, k)
v.to_string()  // display.to_string(v)
```

`display.to_string` is the canonical display conversion; `Str::to_string` does
not exist. `Eq` stays operator-based (`==`, `!=`); `Ord` comparisons stay `<`,
`<=`, `>`, `>=` with `ord.cmp` as the explicit ordering helper. `Eq` and `Ord`
remain non-overridable; `Display` remains overridable through a receiver
`to_string` in the package that declares the type.

The compiler keeps its type-prefixed `Builtin` identities internally (for
example `StrLen`, `MapGet`); the source surface is the pseudo-package path.
No `::` token was added for this decision; the later Jai-style syntax cut adds
`::`/`:=` for declarations/bindings while pseudo-package calls stay `.`.

### 2. `api` becomes the public target-native surface

- `api` marks public target API; it is independent of `export`, as today.
- `ApiTy` restrictions are removed. `api` may name any `api`-marked type and
  any built-in/prelude type, including collections, function values, generics,
  `api handle`, and recursive types where the target can represent them.
- **Explicit closure:** every named user type in an `api` signature, field, or
  payload must itself be declared `api`. No non-`api` type is auto-exposed.
- The checker does not enforce a portable C subset. Each emitter either emits a
  native/fallback representation or reports a target-specific diagnostic when
  its host genuinely cannot represent the type (for example by-value recursive
  structs in C/Rust).
- Default targeted output no longer promises a C ABI. The old `LtStr`,
  `ApiTy` tagged forms, `lt_api.h` cross-language contract, and Go `Impl`
  boundary types are replaced by the native mapping below.
- `api handle` remains an opaque host-owned value, not a pointer or an integer
  ID, with no constructor, fields, generics, `Eq`, `Ord`, or `Display`; types
  containing a handle lose `Eq`/`Ord`/`Display`. LT never allocates or frees it:
  the host creates, owns, and frees it, while LT stores, selects, passes,
  returns, and hands it to host callbacks. Current per-target mapping: C
  `void *` (`Option<Handle>`: `void *`, `NULL` = `None`); Rust
  `*mut core::ffi::c_void` (`Option<*mut core::ffi::c_void>`); TypeScript
  `unknown` (`lt.Opt<unknown>`); Python `object` (`_lt.Opt[object]`); Go `any`
  (`lt.Variant`). Only C and Rust use the nullable-pointer optimization;
  TypeScript, Python, and Go use their tagged `Option` runtime. The manifest
  stays `kind: "handle"` with type string `handle(Name)`.
- `lt api` keeps emitting a deterministic **canonical semantic manifest**
  (declarations and LT types only). `lt api --target <ts|py|go|c|rs>` emits the
  per-target mapped names/types; the canonical manifest remains the input for a
  later FFI profile.

### 3. Native representation per target

Non-`api` and `api` use the same representation per target. "Native" means:
use the host's own type when it can preserve LT semantics; use a minimal
generated helper type only when the host lacks a suitable type.

| LT | Rust | TypeScript | Python | Go | C |
|---|---|---|---|---|---|
| `Int` | `i64` + checked helpers returning `Result<i64, NumError>` | `bigint` + checked helpers returning `Res<bigint, NumError>` | `int` + checked helpers returning `Res[int, NumError]` | `int64` + checked helpers returning `lt.Variant` Result | `int64_t` + checked helpers |
| `Decimal` | `crate::lt::Decimal` (`i128` + scale) | `lt.Decimal` (`bigint` + scale) | `_lt.Decimal` (`int` + scale) | `lt.Decimal` (128-bit limbs + scale) | `lt_decimal` (limbs + scale) |
| `Bool` | `bool` | `boolean` | `bool` | `bool` | `bool` |
| `Str` | `String` | `string` | `str` | `string` | `const char *` (UTF-8, NUL-terminated) |
| `Bytes` | `Vec<u8>` | `Uint8Array` | `bytes` | `[]byte` | `lt_bytes { const uint8_t *data; size_t len; }` |
| `List<T>` | `Vec<T>` | `T[]` (read-only in signatures) | `list[T]` | `[]T` | `lt_list` |
| `Map<K,V>` | `BTreeMap<K,V>` | `Map<K,V>` + sorted helpers (see key rule) | `dict` + sorted helpers (see key rule) | `map[K]V` + sorted helpers (see key rule) | `lt_map` |
| `Dict<V>` | generated `lt::LtDict<V>` | `Map<string,V>` (insertion order) | `dict[str,V]` (insertion order) | generated `lt.Dict[V]` (insertion order) | `lt_dict` |
| `Set<T>` | `BTreeSet<T>` | `Set<T>` + sorted helpers (see key rule) | `set` + sorted helpers (see key rule) | `map[T]struct{}` + sorted helpers (see key rule) | `lt_set` |
| `Option<T>` | `Option<T>` | generated discriminated union (host-style) | generated frozen dataclass/union | generated `lt.Option[T]` | generated tagged struct; `Option<Str>` is nullable `const char *` |
| `Result<T,E>` | `Result<T,E>` | generated discriminated union | generated frozen dataclass/union | generated `lt.Result[T,E]` | generated tagged struct |
| `struct` | `struct` | class with `readonly` fields | frozen dataclass | struct + constructor | plain `struct` |
| `enum` | native `enum` | tagged union/const namespace | frozen dataclass/union | generated tag+payload type | tag + union |
| `T[N]` | `[T; N]` | read-only array/tuple | tuple | `[N]T` | generated wrapper struct around `T v[N]` |
| `(..) -> ..` | `Rc<dyn Fn(...) -> ...>` | function | callable | func | closure struct `{ void *env; R (*fn)(void *, ...); }` |
| `Handle` (`Name :: handle`) | `*mut core::ffi::c_void` | `unknown` | `object` | `any` | `void *` |
| `Option<Handle>` | `Option<*mut core::ffi::c_void>` | `lt.Opt<unknown>` | `_lt.Opt[object]` | `lt.Variant` | `void *` (`NULL` = `None`) |

`Option<Handle>` uses a nullable pointer only in C and Rust; TypeScript, Python, and Go use
their tagged `Option` runtime. A handle is an opaque host-owned value, not a pointer or an
integer ID; the host creates, owns, and frees it, and LT only stores, passes, returns, and
hands it to host callbacks. Types containing a handle lose `Eq`/`Ord`/`Display`, and C
emits no `LtEq_*`, `LtCmp_*`, or `LtDisp_*` helpers for handles or handle-containing types.

**Key semantics for native `Map`/`Set`.** Host hash maps do not all preserve
LT structural equality/order: JS `Map` compares object keys by identity,
Python `dict`/`set` require hashable keys, and Go `map` requires comparable
keys (slices/maps are not comparable). The implemented rule uses native
map/set storage only for primitive keys/elements: `Int`/`Bool`/`Str` in
TypeScript and Go, plus `Bytes` in Python; composite/object values fall back
to a generated ordered-entry map/set using `cmp` (the same fallback model as
`Dict`). `Map`/`Set` iteration sorts by `Ord`; `Dict` iteration preserves
insertion order. This fallback is an application of the native-where-possible
rule, not a separate contract.

**Value boundary (all targets).** LT values are immutable. `api` parameters
are treated as read-only/borrowed where the host supports it; return values
are owned by the caller and the host may mutate its copy without affecting LT
state; internal/package-binding/cached values are cloned or frozen before
crossing `api`; only `handle` intentionally represents mutable host state.

### 4. `Str` invariant and C representation

Chosen C representation: `const char *` (UTF-8, NUL-terminated). String
literals in generated C are ordinary C literals; `LT_STR` and `lt_str` are
removed from the default output.

Because C NUL-terminated strings cannot carry embedded `\0`, LT `Str` is
defined globally as **immutable UTF-8 text without U+0000**:

- The lexer rejects `\u{0}` in string/template literals.
- Every string operation preserves the invariant.
- `json.parse` returns `Err` for `\u0000`.
- `Str` values are never `NULL` in C; empty string is a non-NULL pointer
  (`lt_empty_str()` / `""`). `Option<Str>` uses the null niche: `NULL` is
  `None`, non-NULL is `Some`, including `Some("")`.
- At `api` boundaries, host-provided strings are validated and trap on:
  NUL in Rust/Python/TypeScript, invalid UTF-8 in Go/C, lone surrogates in
  TypeScript. Internal helpers trust the invariant and do not revalidate.
- Dynamic strings live in the C arena until `lt_arena_reset()`; all public
  positions use `const char *`, never mutable `char *`.
- Optimizations: `str.slice(s, start, str.len(s))` may return a suffix pointer
  into `s` with no copy; `str.slice(s, 0, len)` returns `s`; single-code-point
  results for ASCII use a static intern table.
- `Bytes` is the explicit-length binary primitive: `Vec<u8>` in Rust, `bytes`
  in Python, `Uint8Array` in TypeScript, `[]byte` in Go, and `lt_bytes` in C
  (`lt_bytes.h` emitted only when used). It preserves embedded NUL and invalid
  UTF-8 bytes; `bytes.to_str` returns `None` unless the bytes are valid UTF-8
  with no U+0000. Display is `Bytes(1, 2)` (`Bytes()` empty), and equality and
  ordering compare unsigned bytes lexicographically.

### 5. String complexity (consequence of native representation)

`Str::len` counts Unicode code points per the LT spec. Native string types
store different units, so complexity varies:

| Operation | C | Rust | Go | TypeScript | Python (CPython) |
|---|---|---|---|---|---|
| `str.len` (code points) | O(n) | O(n) | O(n) | O(n) | O(1) |
| `s[i]` / code-point index | O(n) | O(n) | O(n) | O(n) | O(1) |
| `str.slice` (code-point range, length k) | O(n+k), suffix zero-copy | O(n+k) | O(n+k) | O(n+k) | O(k) |
| `str.parse_int` / `str.parse_decimal` | O(n) | O(n) | O(n) | O(n) | O(n) |
| `Eq`/`Ord`/`contains` worst case | O(n) | O(n) | O(n) | O(n) | O(n) |
| `lower`/`upper`/`trim`/`split`/`replace` | O(n+output) | O(n+output) | O(n+output) | O(n+output) | O(n+output) |

Why: Rust `String` and Go `string` store UTF-8 bytes (length is byte length);
TypeScript `string` stores UTF-16 code units; C stores bytes without a length;
CPython stores a compact representation with length and character width, so
`len(s)` and indexing are O(1). Byte length is O(1) in Rust/Go/TS but O(n) in
C; it is not `Str::len`. Keeping code-point `str.len` O(1) on other targets
would require a wrapper/cache (`{ data: String, cp_len }`) or changing
`Str::len` semantics to bytes/UTF-16 units; both are rejected to preserve
native types and cross-target semantics. Constant literals may be folded by
the emitter as an optimization; dynamic strings remain O(n). An optional
future `str.byte_len`/`str.utf16_len` could expose native O(1) lengths where
available, with explicitly target-independent values, but is not in this plan.

### 6. Homogeneous `api` and non-`api`

Rust exposes `String`/`Vec`/`BTreeMap`/`BTreeSet`/`Option`/`Result` directly in
both modes; the Rust `api` C header and `LtStr` are gone by default. C exposes
native C aggregates and `const char *`; collections and sum types still use
generated C structs because C has no native equivalents. TypeScript, Python,
and Go use host types wherever semantics allow and minimal generated types for
sums/ordered wrappers.

### 7. Per-domain output modules

Runtime helpers are split by domain and emitted selectively inside a
self-contained output package (no external runtime dependency):

| Target | Layout |
|---|---|
| TypeScript | `out/ts/_lingua_rt/` modules (`core`, `option`, `result`, `str`, `bytes`, `list`, `set`, `map`, `dict`, `json`, `ord`, `expect`) + `index.ts`; only used domains plus core are emitted |
| Python | `out/py/lt_runtime/` package modules (`core`, `display`, `option`, `result`, `list`, `set`, `map`, `dict`, `str`, `bytes`, `json`, `ord`, `expect`) + `__init__.py`; only used domains plus core/display are emitted |
| Go | `out/go/lt/` package files (`core.go`, `option.go`, `result.go`, `list.go`, `set.go`, `map.go`, `dict.go`, `str.go`, `bytes.go`, `json.go`, `expect.go`); only used domains plus core are emitted |
| C | `out/c/lt_{core,int,list,str,display,map,dict,set,expect}.h` plus umbrella `lt_runtime.h` and shared `lt_runtime.c`; `lt_bytes.{h,c}` plus its umbrella include are emitted only when `Bytes` is used |
| Rust | inline modules inside the generated crate (`mod lt { mod core; mod array; mod list; ... mod bytes; ... }`); full set emitted |

Only used domains plus `core` are emitted. Existing single-file runtime names
(`_lingua_rt.ts`, `lt_runtime.py`, `lt/runtime.go`, `runtimes/c/*`,
`runtimes/ts/*`, etc.) are replaced; conformance scripts and usage examples
must be updated accordingly.

## Implementation plan

### M1 — Canonical namespace and builtin registry

1. Add lowercase pseudo-package resolution in `lt-hir` (`check.rs`) and
   `lt-ir` lowering (`lower.rs`): `str.len(s)`, `list.map(xs, f)`, etc.
   resolve to the same `Builtin` variants as receiver calls. Receiver sugar
   remains unchanged and lowers to the same variants.
2. Expand reserved pseudo-package names (`array`, `display`, plus existing)
   and reserve the `Bytes` type name (now implemented as a primitive). Add
   diagnostics explaining the canonical
   `pseudo_package.name(...)` spelling and suggesting `str` vs `Str`.
3. Centralize builtin metadata in `lt-ir/src/ir.rs` (or a sibling registry):
   canonical name, arity, parameter/return typing, and target-lowering tags.
   `Builtin::from_method` and pseudo-package resolution both consult the same
   table.
4. Update formatter, AST/parser tests, docs/spec/grammar, playground cases, and
   editor grammar/docs as needed. No `::` token was introduced for this change
   (the later Jai-style syntax cut adds `::`/`:=`).
5. Add tests: both spellings produce identical type-check results and
   diagnostics; formatter keeps receiver sugar valid; package name collision
   with reserved pseudo-packages is rejected.

### M2 — Per-domain helper modules

1. Split the runtime sources (`runtimes/ts/*.ts`, `runtimes/py/*.py`,
   `runtimes/go/*.go`, `runtimes/c/*.h` + `runtime.c`, `runtimes/rs/*.rs`)
   into the per-domain modules above.
2. Emit only used domains (`core` always) and update package emitters and
   generated build files (`tsconfig.json`, `pyproject.toml`, `go.mod`,
   `Makefile`, Cargo layout).
3. Route every builtin through canonical helper functions; remove any
   receiver-specific codegen in emitters. Verify that helper semantics
   (code-point string ops, checked `Int`/`Decimal`, ordering, display) are unchanged
   before changing representations.

### M3 — Native non-`api` representations

1. TypeScript/Python: replace `LList`/`LMap`/`LDict`/`LSet` with native
   host containers where key semantics allow, with generated ordered entries
   fallback for composite `Map`/`Set` keys; keep value boundary copying.
2. Go: map `List` to `[]T`, `Map` to `map[K]V` + sorted helpers (fallback for
   non-comparable keys), `Set` to `map[T]struct{}` + fallback, keep
   `lt.Dict[V]` for insertion order; replace `lt.Variant` internals for
   `Option`/`Result`/enums with the minimal generated generic/tagged types.
3. Rust: use `String`, `Vec`, `BTreeMap`, `BTreeSet`, native `Option`/`Result`,
   native structs/enums/arrays/closures; keep `lt::LtDict<V>` for insertion
   order.
4. C: replace `lt_str` with `const char *`; make `Str` NUL-free; remove
   `LT_STR`; implement empty-string sentinel, suffix slice optimization, ASCII
   intern table, UTF-8 validation at `api` entry, arena ownership; update C
   consumer example (`examples/c/consumer.c`) and headers.
5. Update all backend docs (`docs/backends/*.md`) and conformance tests for
   the new representations.

### M4 — Native `api` and manifest

1. Remove `ApiTy` restrictions from `lt-hir/src/check.rs`; keep the explicit
   `api` type-closure rule and add target-capability diagnostics in each
   emitter (e.g. by-value recursion where unsupported).
2. Emit unified representations: delete `LtStr` and Rust `api` header by
   default; delete Go `*Impl`/`LtTo*`/`LtFrom*` boundary types; delete C
   `api`-specific `LtStr` shape while keeping C's native header output.
3. Update `api handle` mapping per target; update `Option`/`Result`/enum
   representations for native `api` (C tagged structs, Go minimal types,
   TS/Python union/dataclass, Rust native).
4. Update CLI `lt api`: default canonical manifest; add `--target <id>` for
   per-target mapping; update `tests/surface/api.json` goldens and CLI tests.
5. Update `docs/design/api-surface.md` status/cross-reference, `docs/spec.md`
   §6.7, `docs/guide/declarations.md`, examples, usage emitters
   (`lt build --usage`), and playground evidence.

### M5 — Verification and release gate

1. Add the required conformance matrix to all five targets:
   - `Str` code-point `len`/`slice`/`chars` with emoji/astral characters;
   - rejection of `\u{0}` literals and `json.parse` of `\u0000`;
   - checked `Int` overflow and exact `Decimal` arithmetic;
   - `Map`/`Set` ordering and `Dict` insertion order;
   - host mutation of returned `api` values does not affect LT state;
   - `""` vs `None` (`Some("")` is not `None`);
   - invalid UTF-8/NUL at C/Rust/Go/Python/TS `api` boundaries;
   - golden native `api` signatures per target.
2. Run `./scripts/check.sh --full` (fmt, clippy, workspace tests, C/Rust
   consumers, five-target conformance, playground) and update `--refresh`
   artifacts.
3. Add release notes under the unreleased section of `CHANGELOG.md` and bump
   the spec section for the breaking changes below.

## Breaking changes (pre-1.0, allowed)

- Canonical source spellings move to lowercase pseudo-package paths; receiver
  sugar remains valid. New reserved pseudo-packages `array` and `display`
  (existing pseudo-packages were already reserved).
- `Str` forbids U+0000 globally; `json.parse` rejects `\u0000`; C output uses
  `const char *` instead of `lt_str` and `LT_STR`.
- `api` shape changes: no `ApiTy` restrictions, no default C ABI/`lt_api.h`
  cross-language contract, no `LtStr` in Rust, no `Impl`/conversion boundary
  types in Go.
- Runtime output is split into per-domain modules; generated imports and
  build files changed with M2. `bytes` is reserved as a pseudo-package and
  `Bytes` as a built-in type name; C `lt_bytes.{h,c}` is selective.
- `lt api` default manifest stays semantic/canonical; per-target mappings are
  available through `--target`.

## Deferred

- **FFI profile**: the opt-in `api abi` C ABI v1 refinement ([c-abi.md](c-abi.md))
  is shipped for export-only C consumers; broader C-compatible adapters over all
  native `api` constructs remain separate from the default contract.
- **String performance extras**: `str.byte_len`/`str.utf16_len` or cached
  code-point length wrappers if profiling shows a need.
- **Recursive-by-value representation strategy**: per target diagnostic in
  M4; a future boxed/pointer-backed type is a separate design.
