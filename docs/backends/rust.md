# Rust

Rust is the second native target. Both `api` and non-`api` code are idiomatic
Rust (`String`, `Vec`, `BTreeMap`, `BTreeSet`, `Option`, `Result`). A
C-compatible FFI profile is a future, separate adapter.

## Layout

| File | Contents |
|---|---|
| `out/rs/Cargo.toml` | standalone `rlib` crate |
| `out/rs/src/lib.rs` | full inline runtime domain set under `lt::*`, one module per package, tests |

The crate has no external dependencies. `lt test -t rs --run` runs
`cargo test`. `lt build -t rs` emits the library crate; tests are only emitted
by `lt test`.

## Types

| LT | Rust (`api` and non-`api`) |
|---|---|
| `Int` | `i64` (`checked_*` helpers returning `Result<i64, NumError>`) |
| `Decimal` | `crate::lt::Decimal` (`i128` coefficient + scale 0..=28); `decimal_*` helpers return `Result<Decimal, NumError>` |
| `Str` | `String` |
| `Bytes` | `Vec<u8>`; helpers live in `lt::bytes`, and `LtDisp for Vec<u8>` prints `Bytes(1, 2)` |
| `List<T>` | `Vec<T>` |
| `Map<K,V>` | `BTreeMap<K,V>` |
| `Dict<V>` | `crate::lt::LtDict<V>` (insertion order) |
| `Set<T>` | `BTreeSet<T>` |
| `Option<T>` | `Option<T>` |
| `Result<T,E>` | `Result<T,E>` |
| `struct` | `struct` + derives |
| `enum` | native `enum` |
| `T[N]` | `[T; N]` |
| `(..) -> ..` | `Box<dyn Fn(..) -> ..>`; in an `api` function type position it stays a thin function-pointer type |
| `api` handle (`Name :: handle`) | `*mut c_void`; `Option<handle>` is nullable |

Plain structs/enums/arrays carry derived `PartialEq`/`Eq`/`PartialOrd`/`Ord`/
`Debug` and the runtime `LtDisp`/`Display` when their fields do. `api` procedures
are ordinary `pub fn` items inside their package module; there is no C header
and no `LtStr` conversion layer. Package-level bindings keep `UPPER_SNAKE_CASE`
(`MAX_AMOUNT`), and source identifiers that collide with Rust keywords
(including freed-keyword names such as `fn`, `self`, `static`, `as`) are escaped.

`lt test -t rs --usage` emits an example that imports the package modules and
prints with `println!`; no example imports the `lt` module or calls `lt_disp`
directly. Examples compile without warnings.

## Runtime

The generated `lt` module provides the inline runtime domains (`core`, `array`,
`list`, `option`, `result`, `map`, `set`, `str`, `bytes`, `dict`, and `ord`),
including `LtDisp`, `LtDict`, Unicode-aware string helpers, byte helpers, and
numeric display. `Int` arithmetic is checked (`checked_*`) and returns `Result<i64, NumError>`; `Decimal` arithmetic returns `Result<Decimal, NumError>`. Generics are native Rust generics, closures are
`Box<dyn Fn>` captured by `move`, and JSON is a hand-written parser and
serializer over the generated `Value` enum. The runtime uses
`Option::is_some_and`, so the minimum toolchain is **rustc 1.70**.

`Str` is natively `String`; `Str` values are guaranteed to be free of U+0000 in
LT source and `json.parse` rejects `\u0000`. `api` entry points validate
host-provided `Str` values and panic on U+0000. `Bytes` is natively `Vec<u8>`
and has no boundary validation.

## Running conformance

```sh
bash scripts/conformance-rs.sh
bash scripts/example-rs.sh
```

The first emits every conformance entry and runs `cargo test`. The C consumer
script targets the C backend; Rust output is a native rlib without a C header.

## Limitations

- Single generated crate: packages are modules, not separate Cargo crates.
  Package names are flattened to the final path segment; duplicate names across
  dependencies are rejected.

## Notes

- Managed-profile targets (TypeScript/Python) remain heap-based by design; Rust
  follows the native profile.
- A future C-compatible FFI profile is a separate adapter over the canonical
  `api` manifest.
