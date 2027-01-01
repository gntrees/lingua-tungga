# Rust

Rust is the second native target (shipped in 0.11.0). Status: **shipped**. Both `api` and non-`api` code are idiomatic Rust
(`Option`, `Result`, `Vec`, `BTreeMap`, `BTreeSet`) with nominal low-level types.
`api abi` is accepted and emitted as ordinary native `api` on Rust; the manifest marks
it with `"abi": true` and top-level `"abi_version": 1`, while the self-contained C ABI
artifacts (`lt_abi.h`, `liblt_abi.*`, `lt_abi_layout.json`) are C-only (`api abi` still
enforces the ABI-safe type rules during checking and is rejected in `native` packages
for v1).

## Layout

| File | Contents |
|---|---|
| `out/rs/Cargo.toml` | standalone `rlib` crate |
| `out/rs/src/lib.rs` | full inline runtime domain set under `lt::*`, one module per package, tests |

The crate has no external dependencies. `lt test -t rs --run` runs `cargo test`. `lt build
-t rs` emits the library crate; tests are only emitted by `lt test`.

## Types

| LT | Rust (`api` and non-`api`) |
|---|---|
| `U8`/`U16`/`U32`/`U64`/`U128` | `u8`/`u16`/`u32`/`u64`/`u128` with checked helpers returning `Result<T, NumError>` |
| `I8`/`I16`/`I32`/`I64`/`I128` | `i8`/`i16`/`i32`/`i64`/`i128` with checked helpers returning `Result<T, NumError>` |
| `Decimal<S,W>` | `crate::lt::Decimal<S,W>` newtype around `i64`/`i128` coefficient; `S/W` are type parameters; decimal helpers return `Result<Decimal<S,W>, NumError>` |
| `JsonNumber` | `lt::JsonNumber` newtype around the exact JSON number lexeme |
| `Ascii` | `lt::Ascii` newtype |
| `Utf8` | `lt::Utf8` newtype; full text operations live in `lt::utf8` |
| `Utf16` | `lt::Utf16(Vec<u16>)` |
| `Utf32` | `lt::Utf32(Vec<char>)` |
| `Bytes` | `lt::Bytes(Vec<u8>)`; helpers live in `lt::bytes`, and display prints `Bytes(1, 2)` |
| `List<T>` | `Vec<T>` |
| `Map<K,V>` | `BTreeMap<K,V>` |
| `Dict<V>` | `crate::lt::Dict<V>` (insertion order; keys are `Utf8`) |
| `Set<T>` | `BTreeSet<T>` |
| `Option<T>` | `Option<T>` |
| `Result<T,E>` | `Result<T,E>` |
| `struct` | `struct` + derives |
| `enum` | native `enum` |
| `T[N]` | `[T; N]` |
| `(..) -> ..` | `std::rc::Rc<dyn Fn(..) -> ..>`; in an `api` function type position it stays a thin function-pointer type |
| `Handle` (`Name :: handle`) | `*mut core::ffi::c_void` |
| `Option<Handle>` | `Option<*mut core::ffi::c_void>` |

Plain structs/enums/arrays carry derived `PartialEq`/`Eq`/`PartialOrd`/`Ord`/`Debug` and
the runtime `LtDisp`/`Display` when their fields do. A handle is an opaque host-owned value,
not a pointer or an integer ID; the host creates, owns, and frees it. The nullable-pointer
optimization applies to `Option<Handle>` as shown above, and types containing a handle lose
`Eq`/`Ord`/`Display`. `api` procedures are ordinary `pub fn`
items inside their package module; there is no C header and no legacy `LtStr` conversion layer (the pre-0.17 `Str` type was replaced by `Utf8` and the other low-level text types).
Fixed-width types are native Rust integers and checked arithmetic uses `checked_*` helpers;
`Decimal<S,W>` is a newtype so only the coefficient is stored. Package-level bindings keep
`UPPER_SNAKE_CASE` (`MAX_AMOUNT`), and source identifiers that collide with Rust keywords
(including freed-keyword names such as `fn`, `self`, `static`, `as`) are escaped.

`api(convert)`/`api(trap)` per-procedure boundary modes default to `lt.toml` `[api]
boundary = "convert"`. Convert mode truncates fractions toward zero and wraps low bits for
fixed widths (NaN/±Infinity trap), replaces unpaired surrogates with U+FFFD when producing
`Utf8`/`Utf32`, preserves them for `Utf16`/`Bytes`, maps out-of-range `Ascii` code points to
`?`, and wraps out-of-`W` `Decimal` coefficients to low bits; `trap` replaces those lossy
cases with a panic. Cross-domain conversions remain explicit functions.

`lt test -t rs --usage` emits an example that imports the package modules and prints with
`println!`; no example imports the `lt` module or calls `lt_disp` directly. Examples compile
without warnings.

## Runtime

The generated `lt` module provides the inline runtime domains (`core`, `array`, `list`,
`option`, `result`, `map`, `set`, `utf8`, `bytes`, `dict`, `json`, `decimal`, and `ord`),
including `LtDisp`, `Dict`, Unicode-aware `utf8` helpers, byte helpers, fixed-width 128-bit
helpers where needed, and numeric display. Fixed-width arithmetic is checked and returns
`Result<T, NumError>`; `Decimal<S,W>` arithmetic returns `Result<Decimal<S,W>, NumError>`.
Generics are native Rust generics, closures are `std::rc::Rc<dyn Fn>` captured by `move`
(captured snapshots that a closure mutates are wrapped in `std::rc::Rc<std::cell::RefCell<T>>`),
and JSON
is a hand-written parser and serializer over the generated `Value` enum exported by the
`json` package (`Int(I64)`, `Number(JsonNumber)`, and `Str(Utf8)`; the variant name `Str`
is historical while its payload is the current `Utf8` type). The runtime uses
`Option::is_some_and`, so the minimum
toolchain is **rustc 1.70**.

Text types are nominal newtypes so their invariants are explicit: `Utf8` is a valid UTF-8
wrapper, `Utf16` holds `Vec<u16>` and preserves unpaired surrogates, `Utf32` holds
`Vec<char>`, `Ascii` holds ASCII bytes, and `Bytes` holds arbitrary `Vec<u8>`. U+0000 is
allowed in all of them. `api` entry points convert or trap according to their boundary mode
rather than globally rejecting U+0000.

## Running conformance

```sh
bash scripts/conformance-rs.sh
bash scripts/example-rs.sh
```

The first emits every conformance entry and runs `cargo test`. The C consumer script
targets the C backend; Rust output is a native rlib without a C header.

## Limitations

- Single generated crate: packages are modules, not separate Cargo crates. Package names are flattened to the final path segment; duplicate names across dependencies are rejected.
- `Utf16` may contain unpaired surrogates and therefore is not representable as Rust `String`; `Utf8` always is.

## Notes

- Managed-profile targets (TypeScript/Python) remain heap-based by design; Rust follows the native profile.
- `api abi` emits ordinary native `api` on Rust; the self-contained C ABI files (`lt_abi.h`, `liblt_abi.a`/`liblt_abi.so`, `lt_abi_layout.json`) are emitted only by the C target.
