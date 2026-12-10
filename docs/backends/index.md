# Backends

Every target receives the same typed IR and emits an ordinary library. The build output for one package is:

| Target | Module | Runtime |
|---|---|---|
| TypeScript | `out/ts/src/<package>.ts` | `out/ts/_lingua_rt.ts` |
| Python | `out/py/gen/<package>.py` | `out/py/lt_runtime.py` |
| Go | `out/go/gen/<package>/<package>.go` | `out/go/lt/runtime.go` |
| C | `out/c/lt_api.h` (types and declarations) + `out/c/lt_gen.c` | `out/c/lt_runtime.{h,c}` |
| Rust | `out/rs/src/lib.rs` + `out/rs/Cargo.toml` | inline `lt` module in `src/lib.rs` |

The package name, not the file name, determines the module. A file may declare one or more packages. For TypeScript, Python, and Go, external dependency packages are emitted under `_deps/<key>/`; C and Rust use their unified output. Dependency packages do not expose their tests.

## Shared mapping

| LT | TypeScript | Python | Go | C | Rust |
|---|---|---|---|---|---|
| `Int` | `bigint` + i64 helpers | `int` + 64-bit mask | `int64` | `int64_t` + wrapping helpers | `i64` + `wrapping_*` |
| `Float` | `number` | `float` | `float64` | `double` | `f64` |
| `Str` | `string` | `str` | `string` | `lt_str` (pointer + length) | `String` / `LtStr` |
| `Bool` | `boolean` | `bool` | `bool` | `bool` | `bool` |
| `List<T>` | `LList<T>` | `LList` | `List[T]` | `lt_list` | `Vec<T>` |
| `Map<K,V>` | `LMap<K,V>` | `LMap` | `Map[K,V]` | `lt_map` | `BTreeMap<K,V>` |
| `Dict<V>` | `LDict<V>` | `LDict` | `Dict[V]` | `lt_dict` | `LtDict<V>` |
| `Set<T>` | `LSet<T>` | `LSet` | `Set[T]` | `lt_set` | `BTreeSet<T>` |
| `Option<T>` | tagged union | `Opt` | `Variant` | tagged struct* | `Option<T>` / tagged struct* |
| `Result<T,E>` | tagged union | `Res` | `Variant` | tagged struct | `Result<T,E>` / tagged struct |
| `struct` | readonly class | frozen dataclass | struct + constructor | plain struct | struct + derives |
| `enum` | tagged union | frozen dataclass | `Variant` | tag + union | native enum / tag + union |

\* `Option<fn>` and `Option<handle>` are nullable pointers in C and Rust, not tagged structs.

Names follow the host convention: `camelCase` in TypeScript, `snake_case` in Python, `PascalCase` for exported and `camelCase` for private Go names, package-prefixed `snake_case` symbols in C, and ordinary Rust item names with package-prefixed `extern "C"` symbols for `api`. `api` keeps the stable contract name; `export` without `api` is visible to LT imports and generated tests but renamed (`_lt_<pkg>_<name>` in TS/Python, `Lt_<Package><Name>` in Go) so it is not mistaken for the contract. Private declarations remain callable from the same package's tests; in the TypeScript test tree they are exported for that reason, while `lt build` leaves them module-local.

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