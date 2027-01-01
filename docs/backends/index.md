# Backends

All five targets are shipped and run the full conformance suite. Every target receives
the same typed IR and emits an ordinary library. The build output for one package is:

| Target | Module | Runtime |
|---|---|---|
| TypeScript | `out/ts/src/<package>.ts` | `out/ts/_lingua_rt/{core,num,decimal,option,result,utf8,bytes,list,set,map,dict,json,ord,expect}.ts` + `index.ts` |
| Python | `out/py/gen/<package>.py` | `out/py/lt_runtime/{core,num,decimal,display,option,result,list,set,map,dict,utf8,bytes,json,ord,expect}.py` + `__init__.py` |
| Go | `out/go/gen/<package>/<package>.go` | `out/go/lt/{core,num_error,decimal,option,result,list,set,map,dict,utf8,bytes,json,expect}.go` |
| C | `out/c/lt_api.h` (types and declarations) + `out/c/lt_gen.c` | `out/c/lt_runtime.{h,c}` + `lt_{core,int,list,utf8,display,map,dict,set,expect}.h`, plus `lt_bytes.{h,c}`, `lt_decimal.{h,c}`, and `lt_json_number.{h,c}` when used |
| C (`api abi`) | `out/c/lt_abi.h` + `out/c/lt_abi_layout.json` | self-contained `out/c/liblt_abi.a` / `out/c/liblt_abi.so` (soname `liblt_abi.so.1`); emitted alongside native C files when `api abi` is declared |
| Rust | `out/rs/src/lib.rs` + `out/rs/Cargo.toml` | inline `lt::*` domain modules in `src/lib.rs` |

The package name, not the file name, determines the module. A file may declare one or more packages. For TypeScript, Python, and Go, external dependency packages are emitted under `_deps/<key>/`; C and Rust use their unified output. Dependency packages do not expose their tests.

## Shared mapping

| LT | TypeScript | Python | Go | C | Rust |
|---|---|---|---|---|---|
| `U8`/`U16`/`U32` | `number` + mask helper | `int` + mask | `uint8`/`uint16`/`uint32` | `uint8_t`/`uint16_t`/`uint32_t` + helper | `u8`/`u16`/`u32` |
| `U64` | `bigint` + `asUintN(64)` | `int` + mask 64 | `uint64` | `uint64_t` + helper | `u64` |
| `I8`/`I16`/`I32` | `number` + sign helper | `int` + sign helper | `int8`/`int16`/`int32` | `int8_t`/`int16_t`/`int32_t` + helper | `i8`/`i16`/`i32` |
| `I64` | `bigint` + `asIntN(64)` | `int` + mask 64 | `int64` | `int64_t` + helper | `i64` |
| `I128` | `bigint` + `asIntN(128)` | `int` + mask/sign 128 | multi-limb `lt.I128` | multi-limb `lt_i128` | `i128` |
| `U128` | `bigint` + `asUintN(128)` | `int` + mask 128 | multi-limb `lt.U128` | multi-limb `lt_u128` | `u128` |
| `Decimal<S,W>` | `bigint` native | `int` native | named `int64`/128 type | named `int64`/128 struct | `Decimal<S,W>` newtype |
| `JsonNumber` | branded `string` | `NewType(str)` | `type JsonNumber string` | `lt_json_number {ptr,len}` | newtype |
| `Ascii` | `string` native in `api` | `str` native in `api` | `type Ascii string` | `lt_ascii {ptr,len}` | newtype |
| `Utf8` | `string` native in `api` | `str` native in `api` | `type Utf8 string` | `lt_utf8 {ptr,len}` | newtype |
| `Utf16` | `string` (UTF-16 code units) | `lt.Utf16` wrapper | `type Utf16 []uint16` | `lt_utf16 {ptr,len}` | `Utf16(Vec<u16>)` |
| `Utf32` | `string` native | `str` native | `type Utf32 []rune` | `lt_utf32 {ptr,len}` | `Utf32(Vec<char>)` |
| `Bytes` | `Uint8Array` | `bytes` | `[]byte` | `lt_bytes {ptr,len}` | `Bytes(Vec<u8>)` |
| `Bool` | `boolean` | `bool` | `bool` | `bool` | `bool` |
| no result (internal `Unit`) | `void` | `None` | `struct{}` | `void` | `()` |
| `List<T>` | `readonly T[]` | `list[T]` | `[]T` | `lt_list` | `Vec<T>` |
| `Map<K,V>` | `Map<K,V>` (primitive keys) / `lt.LMap` fallback | `dict[K,V]` (primitive hashable keys) / `_lt.LMap` fallback | `map[K]V` (primitive comparable keys) / `lt.Map` fallback | `lt_map` | `BTreeMap<K,V>` |
| `Dict<V>` | `Map<string,V>` (`Utf8` keys) | `dict[str,V]` (`Utf8` keys) | `lt.Dict[V]` | `lt_dict` | `lt::Dict<V>` |
| `Set<T>` | `Set<T>` (primitive elements) / `lt.LSet` fallback | `set[T]` (primitive hashable elements) / `_lt.LSet` fallback | `map[T]struct{}` (primitive comparable elements) / `lt.Set` fallback | `lt_set` | `BTreeSet<T>` |
| `T[N]` | `readonly [T, ...]` tuple | `tuple[T, ...]` | `[N]T` | wrapper `{ T v[N]; }` | `[T; N]` |
| `Option<T>` | `lt.Opt<T>` | `lt.Opt[T]` | `lt.Variant` / `lt.Opt[T]` | tagged struct; `Option<handle>` and `Option<(..) -> ..>` are nullable pointers | `Option<T>` / tagged struct* |
| `Result<T,E>` | `lt.Res<T,E>` | `lt.Res[T,E]` | `lt.Variant` / `lt.Res[T,E]` | tagged struct | `Result<T,E>` / tagged struct |
| `struct` | readonly class | frozen dataclass | struct + constructor | plain struct | struct + derives |
| `enum` | tagged union | frozen dataclass | `Variant` | tag + union | native enum / tag + union |
| `Handle` (`Name :: handle`) | `unknown` | `object` | `any` | `void *` | `*mut core::ffi::c_void` |
| `Option<Handle>` | `lt.Opt<unknown>` | `_lt.Opt[object]` | `lt.Variant` | `void *` (`NULL` = `None`) | `Option<*mut core::ffi::c_void>` |

\* This table is the target-native `api` mapping. `Option<(..) -> ..>` and `Option<handle>`
are nullable pointers in native C and Rust, not tagged structs; TypeScript, Python, and Go
use their tagged `Option` runtime for `Option<Handle>`. The `api abi` C layout v1 uses
explicit tag-plus-payload values with no null-pointer niche for all of these. A handle is an opaque host-owned value, not a pointer or an integer ID;
the host creates, owns, and frees it, while LT only stores, passes, returns, and hands it
to host callbacks. Types containing a handle lose `Eq`/`Ord`/`Display`, and C emits no
dead `LtEq_*`/`LtCmp_*`/`LtDisp_*` helpers for handles or handle-containing types.

C/Go use a portable multi-limb runtime (no `__int128` dependency) for 128-bit arithmetic, bitwise, shifts, comparison, display, conversions, and endian helpers. C text types are length-prefixed structs (`lt_ascii`/`lt_utf8`/`lt_utf16`/`lt_utf32`), not `const char *`; C interop uses boundary helpers only. TypeScript/Python `api` signatures use native primitive/text spellings (`number`/`bigint`, `string`/`str`); Go/C/Rust keep nominal/defined/newtype representations.

Fixed-width arithmetic and `Decimal<S,W>` arithmetic call checked runtime helpers and return `Result<_, NumError>`; `NumError` is a core enum and `Rounding` is exported by the `std` package `decimal`, and `NumError.InvalidScale` is removed. `Decimal<S,W>` stores only the coefficient; `S` and `W` are compile-time. `Value` and `JsonNumber` are exported by the `std` package `json`. `Value` uses the variants `Int(I64)`, `Number(JsonNumber)`, and `Str(Utf8)` (the variant name `Str` is historical; its payload is the current `Utf8` type). The legacy `Int`, `Str`, and dynamic `Decimal` types were removed in 0.17.0 and replaced by fixed-width integers, text types, `Decimal<S, W>`, and `JsonNumber`; collection/text functions require their explicit `std` package imports.

Names follow the host convention: `camelCase` in TypeScript, `snake_case` in Python, `PascalCase` for exported and `camelCase` for private Go names, package-prefixed `snake_case` symbols in C, and ordinary Rust item names inside package modules for both `api` and non-`api`. Package-level bindings declared `UPPER_SNAKE_CASE` stay `MAX_AMOUNT` in TypeScript, Python, C, and Rust; Go emits exported `MaxAmount` and private `maxAmount` (never `MAXAMOUNT`). Host-reserved identifiers, including source names matching freed keywords (`let`, `fn`, `mut`, `as`, `class`, `pub`, `static`, `self`, `import`, `export`), are escaped per target. `api` keeps the stable contract name; an exposed declaration without `api` is visible to LT imports and generated tests but renamed (`_lt_<pkg>_<name>` in TS/Python, `Lt_<Package><Name>` in Go, `Lt_<package>_<name>` in C) so it is not mistaken for the contract. `api` and non-`api` share the target-native representation. `api abi` is the opt-in self-contained C ABI v1 refinement: it compiles on all five targets and every target records `"abi": true` and top-level `"abi_version": 1` in the manifest, while only C emits `lt_abi.h`, `liblt_abi.a`/`liblt_abi.so`, and `lt_abi_layout.json`; the other targets emit ordinary native `api` without those C artifacts. It is rejected in `native` packages for v1 and is export-only (no foreign C imports, collections across the ABI, or per-symbol ELF versioning). Private declarations remain callable from the same package's tests; in the TypeScript test tree they are exported for that reason, while `lt build` leaves them module-local.

## C ABI (`api abi`)

`api abi` is an opt-in refinement of `api` written `Name [<Generics>] :: api abi ...` only
(`abi` is an active keyword; bare `api` is unchanged). Old prefix forms (`export api abi Name :: ...`,
`api abi Name :: ...`), bare `abi`/`export abi`, `api ffi_safe`, `api(convert) abi`,
`api(trap) abi`, `api abi(convert)`, `api abi(trap)`, and `abi` on bindings, tests, use
declarations, or `native` packages are rejected. Visibility for LT imports comes from the trailing
`expose` block.
It marks `struct`, `enum`, `handle`, and procedures with ABI-safe nominal types:
fixed-width integers, `Bool`, `Decimal<S,W>`, text/`Bytes`/`JsonNumber`, fixed arrays,
thin function pointers, `NumError`, no-result procedures (internal `Unit`), and `api abi` handles. `List`/`Map`/`Dict`/`Set`,
closures, generic declarations, recursive by-value types, and non-`api abi` named user
types are rejected in ABI positions.

ABI v1 uses explicit tag-plus-payload layout with no NULL/pointer niche optimization
(including `Option<handle>` and `Option<(A, ...) -> R>`), returns `lt_status` from every
procedure with out-parameter(s) for results (top-level `Option`/`Result` use the status
for `Some`/`None` and `Ok`/`Err`), and keeps the caller's native TLS arena out of the
ABI contract: dynamic procedures take trailing `lt_ctx *ctx` created/reset/freed by the
caller. The boundary is strict with no convert/trap mode and no panic/abort across FFI.
Status `0` is success (`LT_ABI_OK`/`Some`/`Ok`), `1` is `LT_ABI_NONE`/`LT_ABI_ERR`
(interpreted by the procedure signature and layout), and negative `LT_ABI_ERR_*` values
are boundary errors. One global integer ABI version starts at `1` (`LT_ABI_VERSION 1u`,
`uint32_t lt_abi_version(void)`, soname major `1`).

See [C backend](c.md) and [design/c-abi.md](../design/c-abi.md).

## Boundary `api`

`api` procedures accept an explicit boundary mode, `api(convert)` or `api(trap)`, with the default selected by `[api] boundary = "convert"` in `lt.toml`. The mode applies to `api` parameters crossing host → LT; return values are valid by construction. `convert` applies the documented lossy rules (truncating/wrapping fixed integers except NaN/±Infinity, replacing unpaired surrogates, `?` for out-of-range `Ascii`, wrapping `Decimal` coefficients), and `trap` replaces every lossy rule with a host trap. Conversions across domains (`string` → `Bytes`, `Utf8` → `JsonNumber`, `Utf8` → `Decimal`) are never implicit and stay explicit language functions.

## Test runners

| Target | `--run` runner | Static check (conformance scripts) |
|---|---|---|
| TypeScript | `vitest` | `tsc --strict` |
| Python | `pytest` | `mypy --strict` |
| Go | `go test` | `go vet` |
| C | `cc -std=c11` test binary | C11 compile warnings |
| Rust | `cargo test` | — |

`lt test … --run` starts only the runner; the repository's conformance scripts add the static check.

Read the target page for the exact representation, package layout, naming, and limitations:

- [TypeScript](typescript.md)
- [Python](python.md)
- [Go](go.md)
- [C](c.md)
- [Rust](rust.md)
