# C

C is the plain-ABI target. `api` types are ordinary C aggregates. The runtime is
not only for strings, containers, and JSON: generated scalar code calls
`lt_iadd`/`lt_isub`/`lt_imul`/`lt_idiv`/`lt_irem`/`lt_ineg`, `lt_fdiv`, the
`lt_math_*` helpers, `lt_panic` for traps, and the `lt_disp_*` display helpers.
A scalar `api` that does arithmetic still links `lt_runtime.c`.

## Layout

| File | Contents |
|---|---|
| `out/c/lt_api.h` | every type definition, metadata prototype, and function declaration |
| `out/c/lt_gen.c` | metadata functions (equality, ordering, display), user code, tests |
| `out/c/lt_json.c` | JSON parse/stringify over the `value` prelude, when used |
| `out/c/lt_runtime.h` / `.c` | arena, strings, containers, numeric and math helpers |
| `out/c/Makefile` | build rules for `liblt.a` (`CC ?= cc`, `AR ?= ar`, `CFLAGS ?= -std=c11 -O2 -Wall -Wextra`) |
| `out/c/gen/<module>/<package>.h` | thin header that includes `lt_api.h`; `<module>` keeps source directories and `_deps/<key>/…` |
| `out/c/tests.c` | test entry point, when tests are emitted |

The umbrella header keeps declaration order simple: all types are topologically
sorted and defined once, so a consumer includes `lt_api.h` (or any package
header). Link `lt_gen.c`, `lt_runtime.c`, `lt_json.c` when JSON is used, and
`-lm`; the generated `Makefile` builds `liblt.a`.

`lt test -t c --usage` writes one self-contained example per package: `Int` and
`Bool` print with `printf`, a string or composite value prints through a small
`print_text` helper emitted only when the example calls it (falling back to the
generated `LtDisp_*` for composite values), and the example declares its own
locals in one scope instead of nesting a block per test. It
copies only the generated lambda/adaptor helpers its body actually calls, and a
template without an interpolation is a plain string literal. A scalar
comparison is a native C operator and a negative Int literal is folded, so the
`main` of an example calls no `lt_runtime` function.

## Types

| LT | C |
|---|---|
| `Int` | `int64_t` with wrapping helpers |
| `Float` | `double` |
| `Str` | `lt_str` (`const char *ptr; size_t bytes`) |
| `List<T>` | `lt_list` (byte buffer, element size) |
| `Map<K,V>`, `Dict<V>`, `Set<T>` | `lt_map`, `lt_dict`, `lt_set` |
| `Option<T>`, `Result<T,E>` | generated tagged structs, except `Option<fn>` and `Option<handle>`, which are nullable pointers |
| `struct` | plain `struct` |
| `enum` | `uint8_t tag` + `union` of payloads |
| `T[N]` | generated wrapper struct `{ T v[N]; }` |
| `fn(..) -> ..` | non-`api`: `{ void *env; R (*fn)(void *, ..); }`; `api`: thin `typedef R (*Lt_fp_...)(..)` |
| `api handle` | `void *`; `Option<handle>` is nullable |

Arrays and function values use generated named wrappers so they can be passed
and returned by value. `Option`/`Result`/enum types are monomorphized: each
concrete instantiation gets its own C type and its own equality, ordering, and
display functions. The exception is `Option<fn>` and `Option<handle>`, which are
emitted as nullable pointers with no generated struct or metadata.

## Contract names and ownership

`api` declarations keep their stable names (`shop_Book`, `shop_parse`).
Everything else, including an `export` without `api`, is prefixed
`Lt_<package>_<name>` so it is not mistaken for the contract. Structural types
keep generated names such as `Lt_o_n_shop_Book` for `Option<Book>`; the mangle
is deterministic per type. An `api handle` is emitted as `void *` with no named
C type.

Values that allocate strings or containers are arena-backed. They stay valid
until `lt_arena_reset()`; call it between independent batches and only after
the previous batch has been consumed. The arena is per thread, so separate
threads do not share lifetimes. `examples/c/consumer.c` shows the rule from a
plain C program:

```sh
bash scripts/example-c.sh
```

## Running conformance

```sh
bash scripts/conformance-c.sh
```

The script emits every `tests/conformance/*.lt` entry, compiles with
`cc -std=c11 -Wall -Wextra`, and runs the binary. `LT_BIN` selects a prebuilt
`lt` binary for CI.

## Limitations

- Duplicate package names across the unified C namespace (including dependency
  packages) are rejected.
- Recursive non-`api` structs laid out by value are rejected.

## Notes

- Containers are immutable and copy-on-write; a value copy never observes a
  later mutation of the source.
- `Map` keys and `Set` elements are kept in `Ord` order; `Dict` keeps insertion
  order.
- The C backend has no per-package `.c`; the flat `lt_gen.c` is intentional so
  topological type ordering and cross-package instances stay in one place.
