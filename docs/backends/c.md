# C

C is the plain-ABI target. Status: **shipped**; `api` types are ordinary C aggregates. The runtime is not only
for text, containers, and JSON: generated scalar code calls fixed-width checked helpers
(`lt_u8_*`/`lt_i64_*`/… and `lt_i128_*`/`lt_u128_*`), `Decimal<S,W>` helpers, `lt_panic` for
traps, and the `lt_disp_*` display helpers. A scalar `api` that does arithmetic still links
`lt_runtime.c`.

## Layout

| File | Contents |
|---|---|
| `out/c/lt_api.h` | every type definition, metadata prototype, and function declaration |
| `out/c/lt_gen.c` | metadata functions (equality, ordering, display), user code, tests |
| `out/c/lt_json.c` | JSON parse/stringify over the `json` package's `Value` enum, when used |
| `out/c/lt_runtime.h` / `.c` | umbrella header + arena/core, with per-domain headers `lt_{core,int,list,utf8,display,map,dict,set,expect}.h`; `lt_runtime.c` holds the shared implementation |
| `out/c/lt_bytes.h` / `.c` | `lt_bytes` struct and arena-backed byte helpers, emitted only when `Bytes` is used (and included by `lt_runtime.h` then) |
| `out/c/lt_decimal.h` / `.c` | fixed-scale `Decimal<S,W>` helper routines and named `int64`/128 coefficient structs, emitted when `Decimal` is used |
| `out/c/lt_json_number.h` / `.c` | `lt_json_number` lexeme type and validation helpers, emitted when JSON numbers are used |
| `out/c/Makefile` | build rules for `liblt.a` (`CC ?= cc`, `AR ?= ar`, `CFLAGS ?= -std=c11 -O2 -Wall -Wextra`) |
| `out/c/gen/<module>/<package>.h` | thin header that includes `lt_api.h`; `<module>` keeps source directories and `_deps/<key>/…` |
| `out/c/tests.c` | test entry point, when tests are emitted |

The umbrella header keeps declaration order simple: all types are topologically sorted and
defined once, so a consumer includes `lt_api.h` (or any package header). Link `lt_gen.c`,
`lt_runtime.c`, `lt_json.c` when JSON is used, and `-lm`; the generated `Makefile` builds
`liblt.a`.

`lt test -t c --usage` writes one self-contained example per package: fixed-width integers
and `Bool` print with `printf`, a text or composite value prints through the runtime
`lt_print` helper (using the generated `LtDisp_*` for composite values), and the example
declares its own locals in one scope instead of nesting a block per test. It copies only the
generated lambda/adaptor helpers its body actually calls, and `Utf8` literals use the
length-prefixed text runtime. A scalar comparison is a native C operator when the width
matches and goes through checked helpers otherwise.

## Types

| LT | C |
|---|---|
| `U8`/`U16`/`U32` | `uint8_t`/`uint16_t`/`uint32_t` + checked/mask helpers |
| `U64` | `uint64_t` + checked helpers |
| `I8`/`I16`/`I32` | `int8_t`/`int16_t`/`int32_t` + checked/sign helpers |
| `I64` | `int64_t` + checked helpers |
| `I128` | multi-limb `lt_i128` (no `__int128` dependency) |
| `U128` | multi-limb `lt_u128` |
| `Decimal<S,W>` | named monomorphized struct per `(S,W)` holding an `int64_t` (`W=I64`) or `lt_i128` (`W=I128`) coefficient; checked helpers return out-param + `lt_num_error` |
| `JsonNumber` | `lt_json_number { const uint8_t *data; size_t len; }` from `lt_json_number.h` |
| `Ascii` | `lt_ascii { const uint8_t *data; size_t len; }` (bytes `0x00..=0x7F`) |
| `Utf8` | `lt_utf8 { const uint8_t *data; size_t len; }` (valid UTF-8) |
| `Utf16` | `lt_utf16 { const uint16_t *data; size_t len; }` (unpaired surrogates allowed) |
| `Utf32` | `lt_utf32 { const uint32_t *data; size_t len; }` (valid scalar values) |
| `Bytes` | `lt_bytes { const uint8_t *data; size_t len; }` from `lt_bytes.h`; arena-backed immutable data |
| `List<T>` | `lt_list` (byte buffer, element size) |
| `Map<K,V>`, `Dict<V>`, `Set<T>` | `lt_map`, `lt_dict`, `lt_set` (`Dict` keys are `Utf8`) |
| `Option<T>`, `Result<T,E>` | generated tagged structs, except `Option<(..) -> ..>` and `Option<handle>`, which are nullable pointers (`NULL` = `None`); text `Option` types are ordinary tagged structs |
| `struct` | plain `struct` |
| `enum` | `uint8_t tag` + `union` of payloads |
| `T[N]` | generated wrapper struct `{ T v[N]; }` |
| `(..) -> ..` | non-`api`: `{ void *env; R (*fn)(void *, ..); }`; `api`: thin `typedef R (*Lt_fp_...)(..)` |
| `Handle` (`Name :: handle`) | `void *` |
| `Option<Handle>` | `void *` (`NULL` = `None`) |

Arrays and function values use generated named wrappers so they can be passed and returned
by value. `Option`/`Result`/enum types are monomorphized: each concrete instantiation gets
its own C type and its own equality, ordering, and display functions. The exception is
`Option<(..) -> ..>` and `Option<handle>`, which are emitted as nullable pointers with no
generated struct or metadata. A handle is an opaque host-owned value, not a pointer or an
integer ID; the host creates, owns, and frees it, while LT only stores, passes, returns,
and hands it to host callbacks. Types containing a handle lose `Eq`/`Ord`/`Display`, and C
emits no `LtEq_*`, `LtCmp_*`, or `LtDisp_*` helpers for handles or types containing them.
`const char *` is **not** an LT language type; C text values
use the length-prefixed structs above, and `const char *` interop is limited to boundary
helpers (`utf8_to_cstr`, `utf8_from_cstr`) that do not carry NUL.

## Contract names and ownership

`api` declarations keep their stable names (`shop_Book`, `shop_parse`). Everything else,
including an `export` without `api`, is prefixed `Lt_<package>_<name>` so it is not
mistaken for the contract. Package-level bindings keep `UPPER_SNAKE_CASE` (`MAX_AMOUNT`, or
prefixed `Lt_money_MAX_AMOUNT` as applicable). Host-reserved identifiers, including source
names matching freed keywords such as `static`, are escaped. Structural types keep
generated names such as `Lt_o_n_shop_Book` for `Option<Book>`; the mangle is deterministic
per type. An `api handle` is emitted as `void *` with a convenience `typedef void * <pkg>_<Handle>;`
in the header; contract signatures still spell `void *`, and `Option<handle>` uses the same
nullable `void *` representation (`NULL` = `None`).

`api(convert)`/`api(trap)` per-procedure boundary modes default to `lt.toml` `[api]
boundary = "convert"`. Convert mode truncates fractions toward zero and wraps low bits for
fixed widths, replaces unpaired surrogates in `Utf8`/`Utf32` with U+FFFD (preserving them in
`Utf16` and `Bytes`), maps out-of-range `Ascii` code points/surrogates to `?`, and wraps
out-of-`W` `Decimal` coefficients to low bits; `trap` replaces those lossy cases with
`lt_panic`. Conversions across domains (C `const char *` to `Bytes`, `Utf8` to `JsonNumber`,
`Utf8` to `Decimal`) stay explicit functions.

Values that allocate text or containers are arena-backed. They stay valid until
`lt_arena_reset()`; call it between independent batches and only after the previous batch
has been consumed. The arena is per thread, so separate threads do not share lifetimes.

`lt_map`, `lt_dict`, and `lt_list` grow geometrically and reuse their spare
capacity for the in-place `lt_*_mut` helpers, so building `n` entries costs
`O(n)` arena bytes instead of `O(n²)` (before this, a 16k-entry `Dict` build
peaked around 1.4 GB). Because the arena never frees on its own, watch it:

| Function | Meaning |
|---|---|
| `lt_arena_used()` | live arena bytes since the last reset |
| `lt_arena_peak()` | high-water mark since the last reset |
| `lt_arena_set_limit(bytes)` | abort with a message once `used + request` exceeds `bytes`; `0` disables |
| `lt_arena_limit()` | the configured limit (`0` = unlimited) |

The limit is opt-in and also seeds from `LT_ARENA_LIMIT_BYTES` once per process,
which turns an out-of-memory kill into a diagnostic that names
`lt_arena_reset()`. `lt_list_push_mut` is the only helper that reuses capacity;
the persistent `lt_list_push`, `lt_map_insert`, and `lt_dict_insert` still copy,
because a value may be shared by a caller.
`examples/c/consumer.c` shows the rule from a plain C program:

```sh
bash scripts/example-c.sh
```

## Running conformance

```sh
bash scripts/conformance-c.sh
```

The script emits every `tests/conformance/*.lt` entry, compiles with
`cc -std=c11 -Wall -Wextra`, and runs the binary. `LT_BIN` selects a prebuilt `lt` binary
for CI.

## Limitations

- Duplicate package names across the unified C namespace (including dependency packages) are rejected.
- Recursive non-`api` structs laid out by value are rejected.
- 128-bit fixed-width arithmetic/bitwise/shifts/endian and `Decimal` coefficient operations use the portable multi-limb runtime, not `__int128`.
- C text types are length-prefixed aggregates, so `Option<Utf8>` and other text options are tagged structs, not null-pointer niches.

## Notes

- Containers are immutable and copy-on-write; a value copy never observes a later mutation of the source.
- `Map` keys and `Set` elements are kept in `Ord` order; `Dict` keeps insertion order.
- The C backend has no per-package `.c`; the flat `lt_gen.c` is intentional so topological type ordering and cross-package instances stay in one place.
- Text values preserve U+0000 and are length-prefixed. The legacy `Str` type (and `lt_str`) was removed in 0.17.0; C text values now use `lt_ascii`/`lt_utf8`/`lt_utf16`/`lt_utf32`. Dynamic values are arena-allocated and valid until `lt_arena_reset()`. `api` entry points convert or trap according to their `convert`/`trap` mode; `Option<handle>` still uses a nullable pointer while `Option<(..) -> ..>` remains a nullable function pointer.
- `Bytes` is an immutable `lt_bytes { data, len }` value backed by the arena, emitted with `lt_bytes.h`/`lt_bytes.c` only when the domain is used. `Eq`/`Ord` compare unsigned bytes lexicographically and `Display` is `Bytes(1, 2)`. `api` entry points do not validate `Bytes`; embedded NUL and arbitrary binary data are preserved. `bytes.to_utf8` returns `None` for invalid UTF-8 (and preserves NUL in valid text), while `bytes.from_utf8` copies UTF-8 bytes including NUL.
