# Rust

Rust is the second native target. Non-`api` code is idiomatic Rust; `api`
declarations use the C-compatible shape so a plain C program can link the
generated staticlib.

## Layout

| File | Contents |
|---|---|
| `out/rs/Cargo.toml` | standalone crate (`staticlib`/`cdylib` when `api` exists) |
| `out/rs/src/lib.rs` | runtime module, one module per package, tests |
| `out/rs/lt_api.h` | C header for the `api` surface, when `api` declarations exist |

The crate has no external dependencies. `lt test -t rs --run` runs
`cargo test`. `lt build -t rs` currently emits the crate, its tests, and the
header; test emission from `build` and from dependency modules is tracked in
[#92](https://github.com/gntrees/lingua-tungga/issues/92).

## Types

| LT | Rust (non-`api`) | Rust (`api`) |
|---|---|---|
| `Int` | `i64` (`wrapping_*`) | `i64` |
| `Float` | `f64` | `f64` |
| `Str` | `String` | `LtStr { ptr, len }` |
| `List<T>` | `Vec<T>` | forbidden |
| `Map<K,V>` | `BTreeMap<K,V>` | forbidden |
| `Dict<V>` | `crate::lt::LtDict<V>` (insertion order) | forbidden |
| `Set<T>` | `BTreeSet<T>` | forbidden |
| `Option<T>` | `Option<T>` | tagged `Lt_o_*` struct, except `Option<fn>`/`Option<handle>`, which are plain nullable `Option<…>` |
| `Result<T,E>` | `Result<T,E>` | `Lt_r_*` struct `{ tag, ok, err }`, not a union |
| `struct` | `struct` + derives | `#[repr(C)]` struct |
| `enum` | native `enum` | tag + union |
| `T[N]` | `[T; N]` | `Lt_a_*` wrapper |
| `fn(..) -> ..` | `Box<dyn Fn(..) -> ..>` | `extern "C" fn(..) -> ..` |
| `api handle` | — | `*mut c_void`; `Option<handle>` is nullable |

`api` enums are emitted as tag-plus-union structs. `api` `Option` and `Result`
are explicit tag structs, not Rust `enum`s and not unions, so the layout does
not depend on `repr(C)` enum payload rules. `Option<fn>` and `Option<handle>`
are the exceptions: they are emitted as plain nullable `Option<extern "C" fn>` /
`Option<*mut c_void>` with no generated tag struct. `api` functions are
`#[no_mangle] pub extern "C"` with package-prefixed symbols (`shop_parse`);
`api` types keep stable names (`shop_Book`). Non-`api` exports are ordinary Rust
items and are not part of the contract.

## Runtime

The generated `lt` module provides `LtDisp`, `LtDict`, Unicode-aware string
helpers, and numeric display. `Int` arithmetic is `wrapping_*`; a debug build
must not panic. Generics are native Rust generics, closures are
`Box<dyn Fn>` captured by `move`, and JSON is a hand-written parser and
serializer over the generated `Value` enum. The runtime uses
`Option::is_some_and`, so the minimum toolchain is **rustc 1.70**.

## Running conformance

```sh
bash scripts/conformance-rs.sh
bash scripts/example-rs.sh
```

The first emits every conformance entry and runs `cargo test` (105 tests); the
second compiles the shared `examples/c/consumer.c` against the Rust staticlib
and the generated `lt_api.h`. Both run in CI.

## Limitations

- Single generated crate: packages are modules, not separate Cargo crates.
  Package names are flattened to the final path segment; duplicate names across
  dependencies are not diagnosed yet. Tracked in
  [#94](https://github.com/gntrees/lingua-tungga/issues/94).
- Current implementation: `lt build -t rs` includes test modules, and
  dependency tests are emitted too. Tracked in
  [#92](https://github.com/gntrees/lingua-tungga/issues/92).
- Current implementation: `--usage -t rs` writes Go example files under
  `out/rs/usage/`. Tracked in
  [#93](https://github.com/gntrees/lingua-tungga/issues/93).

## Notes

- `lt_arena_reset()` is exported as a no-op for source compatibility with the C
  consumer; Rust owns its data through normal values.
- Managed-profile targets (TypeScript/Python) remain heap-based by design; Rust
  follows the native profile.
