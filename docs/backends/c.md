# C

C is the plain-ABI target. Types reachable from `api` are ordinary C
aggregates; the runtime is only needed for strings, containers, JSON, and the
generated test harness.

## Layout

| File | Contents |
|---|---|
| `out/c/lt_api.h` | every type definition, metadata prototype, and function declaration |
| `out/c/lt_gen.c` | metadata functions (equality, ordering, display), user code, tests |
| `out/c/lt_json.c` | JSON parse/stringify over the `value` prelude, when used |
| `out/c/lt_runtime.h` / `.c` | arena, strings, containers, numeric helpers |
| `out/c/gen/<package>/<package>.h` | thin header that includes `lt_api.h` |
| `out/c/tests.c` | test entry point, when tests are emitted |

The umbrella header keeps declaration order simple: all types are topologically
sorted and defined once, so a consumer includes `lt_api.h` (or any package
header) and links `lt_gen.c` plus `lt_runtime.c`.

## Types

| LT | C |
|---|---|
| `Int` | `int64_t` with wrapping helpers |
| `Float` | `double` |
| `Str` | `lt_str` (`const char *ptr; size_t bytes`) |
| `List<T>` | `lt_list` (byte buffer, element size) |
| `Map<K,V>`, `Dict<V>`, `Set<T>` | `lt_map`, `lt_dict`, `lt_set` |
| `Option<T>`, `Result<T,E>` | generated tagged structs |
| `struct` | plain `struct` |
| `enum` | `uint8_t tag` + `union` of payloads |
| `T[N]` | generated wrapper struct `{ T v[N]; }` |
| `fn(..) -> ..` | `{ void *env; R (*fn)(void *, ..); }` |

Arrays and function values use generated named wrappers so they can be passed
and returned by value. `Option`/`Result`/enum types are monomorphized: each
concrete instantiation gets its own C type and its own equality, ordering, and
display functions.

## Contract names and ownership

`api` declarations keep their stable names (`shop_Book`, `shop_parse`).
Everything else, including an `export` without `api`, is prefixed
`Lt_<package>_<name>` so it is not mistaken for the contract. Structural types
keep generated names such as `Lt_o_n_shop_Book` for `Option<Book>`; the mangle
is deterministic per type.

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

## Notes

- Containers are immutable and copy-on-write; a value copy never observes a
  later mutation of the source.
- `Map` keys and `Set` elements are kept in `Ord` order; `Dict` keeps insertion
  order.
- The C backend has no per-package `.c`; the flat `lt_gen.c` is intentional so
  topological type ordering and cross-package instances stay in one place.
