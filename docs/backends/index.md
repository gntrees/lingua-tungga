# Backends

Every target receives the same typed IR and emits an ordinary library. The build output for one package is:

| Target | Module | Runtime |
|---|---|---|
| TypeScript | `out/ts/src/<package>.ts` | `out/ts/_lingua_rt/{core,num,decimal,option,result,str,bytes,list,set,map,dict,json,ord,expect}.ts` + `index.ts` |
| Python | `out/py/gen/<package>.py` | `out/py/lt_runtime/{core,num,decimal,display,option,result,list,set,map,dict,str,bytes,json,ord,expect}.py` + `__init__.py` |
| Go | `out/go/gen/<package>/<package>.go` | `out/go/lt/{core,num_error,decimal,option,result,list,set,map,dict,str,bytes,json,expect}.go` |
| C | `out/c/lt_api.h` (types and declarations) + `out/c/lt_gen.c` | `out/c/lt_runtime.{h,c}` + `lt_{core,int,list,str,display,map,dict,set,expect}.h`, plus `lt_bytes.{h,c}`/`lt_decimal.{h,c}` when used |
| Rust | `out/rs/src/lib.rs` + `out/rs/Cargo.toml` | inline `lt::*` domain modules in `src/lib.rs` |

The package name, not the file name, determines the module. A file may declare one or more packages. For TypeScript, Python, and Go, external dependency packages are emitted under `_deps/<key>/`; C and Rust use their unified output. Dependency packages do not expose their tests.

## Shared mapping

| LT | TypeScript | Python | Go | C | Rust |
|---|---|---|---|---|---|
| `Int` | `bigint` + checked i64 helpers | `int` + 64-bit range checks | `int64` | `int64_t` + checked helpers | `i64` + checked helpers |
| `Decimal` | `lt.Decimal` | `_lt.Decimal` | `lt.Decimal` | `lt_decimal` | `crate::lt::Decimal` |
| `Str` | `string` | `str` | `string` | `const char *` (UTF-8, NUL-terminated) | `String` |
| `Bytes` | `Uint8Array` | `bytes` | `[]byte` | `lt_bytes` (`lt_bytes.h`) | `Vec<u8>` |
| `Bool` | `boolean` | `bool` | `bool` | `bool` | `bool` |
| `List<T>` | `readonly T[]` | `list[T]` | `[]T` | `lt_list` | `Vec<T>` |
| `Map<K,V>` | `Map<K,V>` (primitive keys) / `lt.LMap` fallback | `dict[K,V]` (primitive hashable keys) / `_lt.LMap` fallback | `map[K]V` (primitive comparable keys) / `lt.Map` fallback | `lt_map` | `BTreeMap<K,V>` |
| `Dict<V>` | `Map<string,V>` | `dict[str,V]` | `lt.Dict[V]` | `lt_dict` | `LtDict<V>` |
| `Set<T>` | `Set<T>` (primitive elements) / `lt.LSet` fallback | `set[T]` (primitive hashable elements) / `_lt.LSet` fallback | `map[T]struct{}` (primitive comparable elements) / `lt.Set` fallback | `lt_set` | `BTreeSet<T>` |
| `Option<T>` | tagged union | `Opt` | `Variant` | tagged struct* | `Option<T>` / tagged struct* |
| `Result<T,E>` | tagged union | `Res` | `Variant` | tagged struct | `Result<T,E>` / tagged struct |
| `struct` | readonly class | frozen dataclass | struct + constructor | plain struct | struct + derives |
| `enum` | tagged union | frozen dataclass | `Variant` | tag + union | native enum / tag + union |

\* `Option<(..) -> ..>` and `Option<handle>` are nullable pointers in C and Rust, not tagged structs.

`Int` arithmetic and `Decimal` arithmetic call checked runtime helpers and return `Result<_, NumError>`; `NumError` and `Rounding` are built-in prelude enums. `Value` also has `Value.Decimal(Decimal)` for exact JSON numbers.

Names follow the host convention: `camelCase` in TypeScript, `snake_case` in Python, `PascalCase` for exported and `camelCase` for private Go names, package-prefixed `snake_case` symbols in C, and ordinary Rust item names inside package modules for both `api` and non-`api`. Package-level bindings declared `UPPER_SNAKE_CASE` stay `MAX_AMOUNT` in TypeScript, Python, C, and Rust; Go emits exported `MaxAmount` and private `maxAmount` (never `MAXAMOUNT`). Host-reserved identifiers, including source names matching freed keywords (`let`, `fn`, `mut`, `as`, `class`, `pub`, `static`, `self`), are escaped per target. `api` keeps the stable contract name; `export` without `api` is visible to LT imports and generated tests but renamed (`_lt_<pkg>_<name>` in TS/Python, `Lt_<Package><Name>` in Go, `Lt_<package>_<name>` in C) so it is not mistaken for the contract. `api` and non-`api` share the target-native representation; a C-compatible FFI profile is a separate future adapter. Private declarations remain callable from the same package's tests; in the TypeScript test tree they are exported for that reason, while `lt build` leaves them module-local.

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