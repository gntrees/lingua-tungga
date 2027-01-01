# C

C has two surfaces:

- **Native C target (`api`)** — the default plain-ABI target, status **shipped**. `api`
  types are ordinary C aggregates and use the generated runtime/arena (`lt_api.h`,
  `lt_gen.c`, `liblt.a`). The runtime is not only for text, containers, and JSON:
  generated scalar code calls fixed-width checked helpers (`lt_u8_*`/`lt_i64_*`/… and
  `lt_i128_*`/`lt_u128_*`), `Decimal<S,W>` helpers, `lt_panic` for traps, and the
  `lt_disp_*` display helpers. A scalar `api` that does arithmetic still links
  `lt_runtime.c`.
- **Self-contained C ABI v1 (`api abi`)** — an opt-in refinement of `api` that emits
  `lt_abi.h`, `liblt_abi.a`/`liblt_abi.so`, and `lt_abi_layout.json` alongside the native
  output. It has its own strict boundary, explicit layout, caller-owned `lt_ctx`, and
  global ABI version (`LT_ABI_VERSION 1u`). See
  [Self-contained C ABI](#self-contained-c-abi-api-abi).

## Layout

| File | Contents |
|---|---|
| `out/c/lt_api.h` | native target: every type definition, metadata prototype, and function declaration |
| `out/c/lt_gen.c` | metadata functions (equality, ordering, display), user code, tests |
| `out/c/lt_abi.h` | self-contained C ABI v1 header for `api abi`, when declared: version/status/ctx, ABI types, and `lt_abi_`-namespaced symbols (procedures `lt_abi_<package>_<name>`, user types/handles `lt_abi_<package>_<Name>`) |
| `out/c/lt_abi_layout.json` | deterministic ABI v1 layout metadata with `abi_version`, `assumption`, and `types` entries (`name`, `kind`, `size`, `align`, `fields`, `variants` with payloads in variant entries), when `api abi` is declared |
| `out/c/liblt_abi.a` / `out/c/liblt_abi.so` | self-contained ABI runtime and procedures with explicit caller-owned `lt_ctx` lifetime, shared soname major `1` (`liblt_abi.so.1`), when `api abi` is declared |
| `out/c/lt_json.c` | JSON parse/stringify over the `json` package's `Value` enum, when used |
| `out/c/lt_runtime.h` / `.c` | umbrella header + arena/core, with per-domain headers `lt_{core,int,list,utf8,display,map,dict,set,expect}.h`; `lt_runtime.c` holds the shared implementation |
| `out/c/lt_bytes.h` / `.c` | `lt_bytes` struct and arena-backed byte helpers, emitted only when `Bytes` is used (and included by `lt_runtime.h` then) |
| `out/c/lt_decimal.h` / `.c` | fixed-scale `Decimal<S,W>` helper routines and named `int64`/128 coefficient structs, emitted when `Decimal` is used |
| `out/c/lt_json_number.h` / `.c` | `lt_json_number` lexeme type and validation helpers, emitted when JSON numbers are used |
| `out/c/Makefile` | build rules for `liblt.a` and, when `api abi` is declared, `liblt_abi.a` / `liblt_abi.so` (`CC ?= cc`, `AR ?= ar`, `CFLAGS ?= -std=c11 -O2 -Wall -Wextra`) |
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
| `Option<T>`, `Result<T,E>` | generated tagged structs, except `Option<(..) -> ..>` and `Option<handle>`, which are nullable pointers (`NULL` = `None`) in the native target; text `Option` types are ordinary tagged structs |
| `struct` | plain `struct` |
| `enum` | `uint8_t tag` + `union` of payloads |
| `T[N]` | generated wrapper struct `{ T v[N]; }` |
| `(..) -> ..` | non-`api`: `{ void *env; R (*fn)(void *, ..); }`; `api`: thin `typedef R (*Lt_fp_...)(..)` |
| `Handle` (`Name :: handle`) | `void *` |
| `Option<Handle>` (native `api`) | `void *` (`NULL` = `None`) |

Arrays and function values use generated named wrappers so they can be passed and returned
by value. `Option`/`Result`/enum types are monomorphized: each concrete instantiation gets
its own C type and its own equality, ordering, and display functions. In the native target
the exception is `Option<(..) -> ..>` and `Option<handle>`, which are emitted as nullable
pointers with no generated struct or metadata. The `api abi` v1 layout does not use that
niche: it emits explicit tag-plus-payload values for `Option`/`Result`, handles, and
function pointers (see below). A handle is an opaque host-owned value, not a pointer or an
integer ID; the host creates, owns, and frees it, while LT only stores, passes, returns,
and hands it to host callbacks. Types containing a handle lose `Eq`/`Ord`/`Display`, and C
emits no `LtEq_*`, `LtCmp_*`, or `LtDisp_*` helpers for handles or types containing them.
`const char *` is **not** an LT language type; C text values
use the length-prefixed structs above, and `const char *` interop is limited to boundary
helpers (`utf8_to_cstr`, `utf8_from_cstr`) that do not carry NUL.

## Contract names and ownership

In the native target, `api` declarations keep their stable names (`shop_Book`,
`shop_parse`). Everything else, including an exposed declaration without `api`, is prefixed
`Lt_<package>_<name>` so it is not mistaken for the contract. In the `api abi`
surface, ABI-generated public C names are namespaced with `lt_abi_` to coexist
with native `lt_api.h` output: procedures use `lt_abi_<package>_<name>` (for
example `lt_abi_shop_parse`), user types and handles use
`lt_abi_<package>_<Name>` (for example `lt_abi_shop_Book`), and internal
generated helpers use the `LtAbi*` prefix. Default native `api` names stay
unchanged, and the native and ABI headers/libraries can coexist in one build.
Package-level bindings keep `UPPER_SNAKE_CASE` (`MAX_AMOUNT`, or
prefixed `Lt_money_MAX_AMOUNT` as applicable). Host-reserved identifiers, including source
names matching freed keywords such as `static`, are escaped. In the native target,
structural types keep generated names such as `Lt_o_n_shop_Book` for `Option<Book>`; the
mangle is deterministic per type. In the native target, an `api handle` is emitted as `void *` with a convenience
`typedef void * <pkg>_<Handle>;` in the header; contract signatures still spell `void *`,
and `Option<handle>` uses the same nullable `void *` representation (`NULL` = `None`).
Handles declared `api abi` use the `lt_abi_<package>_<Name>` public name and explicit
tag-plus-payload `Option` values instead of a nullable pointer.

`api(convert)`/`api(trap)` per-procedure boundary modes default to `lt.toml` `[api]
boundary = "convert"`. Convert mode truncates fractions toward zero and wraps low bits for
fixed widths, replaces unpaired surrogates in `Utf8`/`Utf32` with U+FFFD (preserving them in
`Utf16` and `Bytes`), maps out-of-range `Ascii` code points/surrogates to `?`, and wraps
out-of-`W` `Decimal` coefficients to low bits; `trap` replaces those lossy cases with
`lt_panic`. Conversions across domains (C `const char *` to `Bytes`, `Utf8` to `JsonNumber`,
`Utf8` to `Decimal`) stay explicit functions.

For the native `api` surface, values that allocate text or containers are
arena-backed. They stay valid until `lt_arena_reset()`; call it between independent
batches and only after the previous batch has been consumed. The arena is per
thread, so separate threads do not share lifetimes. (`api abi` procedures do not
use this arena; dynamic ABI results belong to the caller-owned `lt_ctx` described
below.)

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

## Self-contained C ABI (`api abi`)

`api abi` is the opt-in refinement of `api` for C consumers; syntax is
`Name [<Generics>] :: api abi ...` only (Name first, `api abi` after `::`; `abi` is an
active keyword and requires bare `api`). It marks `struct`, `enum`, `handle`, and
procedures. Old prefix forms (`export api abi Name :: ...`, `api abi Name :: ...`),
bare `abi`/`export abi`, `api ffi_safe`, `api(convert) abi`, `api(trap) abi`,
`api abi(convert)`, and `abi` on bindings, tests, use declarations, or `native { ... }`
packages are rejected. Listing a declaration in `expose` remains LT import visibility;
`api abi` is contract membership plus ABI export. There is no convert/trap mode. C ABI
v1 is export-only: importing C foreign functions into LT, collections across the ABI,
and per-symbol symbol versioning are deferred beyond v1.

### Types and layout v1

ABI safety is nominal and opt-in. Allowed types are fixed-width integers
(`I8`..`I128`, `U8`..`U128`), `Bool`, `Decimal<S,W>`, `Ascii`/`Utf8`/`Utf16`/
`Utf32`/`Bytes`, `JsonNumber`, fixed arrays `T[N]`, thin function pointers
`(A, ...) -> R`, `NumError`, no-result procedures (internal `Unit`), handles declared `api abi`, and
`Option`/`Result`/`struct`/`enum` built from those. Rejected in ABI positions:
`List`/`Map`/`Dict`/`Set`, closures, generic declarations, recursive by-value
types, and any named user type not itself `api abi`. Procedure bodies are
unrestricted.

The C emitter owns layout. Enums, `Option`, `Result`, handles, and thin function
pointers use explicit tag-plus-payload representations in fields, array elements,
and payloads. There is no NULL/pointer niche optimization, including for
`Option<handle>` and `Option<(A, ...) -> R>`. Every ABI procedure returns `lt_status`;
a procedure with a result writes it through out-parameter(s), and top-level
`Option<T>`/`Result<T,E>` use the status for `Some`/`None` and `Ok`/`Err`. Nested
`Option`/`Result` stay tagged structs. The header and `lt_abi_layout.json` freeze
sizes, alignments, field/payload offsets, and tag values. `lt_abi_layout.json`
has the shape `{ "abi_version": 1, "assumption": "...", "types": [ { "name",
"kind", "size", "align", "fields": [...], "variants": [...] } ] }`: field
entries carry `name`, `type`, and `offset` (arrays also `count`), and enum
payloads live in `variants` entries with `name`, `tag`, and `payload` entries
carrying `name`, `type`, and `offset`. Contents are deterministic, so
re-emitting the same program produces byte-identical JSON. Non-C targets only
mark the manifest with `"abi": true` and top-level `"abi_version": 1`.

### Ownership and `lt_ctx`

The caller never manages a native TLS arena. Procedures that return or emit
dynamically allocated data take a trailing `lt_ctx *ctx` parameter; scalar/POD
procedures do not. The ABI implementation isolates the runtime allocation state
per call and restores the caller's state on return. The caller owns the context:

```c
lt_ctx *lt_ctx_new(void);
void lt_ctx_reset(lt_ctx *ctx);
void lt_ctx_free(lt_ctx *ctx);
```

Returned dynamic values live until the caller resets or frees that context.

### Strict boundary and status

There is no `api(convert)` or `api(trap)` on ABI procedures, and no panic, host
exception, or abort may cross an ABI procedure boundary. Generated wrappers
perform strict validation of all incoming raw values and out-parameters before
calling the lowered procedure body; the body receives already-validated raw
values directly and never runs `convert`/`trap` boundary conversion. Invalid
inputs return stable negative status codes; validation is strict rather than
wrapping/truncating.
`lt_status` uses `LT_ABI_OK` (`0`) for success (`Some`/`Ok`), `LT_ABI_NONE`/`LT_ABI_ERR`
(`1`) for absence/domain result (`None`/`Err`, interpreted by the procedure
signature and layout), and negative `LT_ABI_ERR_*` values for boundary errors
(invalid UTF-8/ASCII/UTF-16/UTF-32, invalid enum/`Option`/`Result` tags, `Bool`
outside `0`/`1`, invalid pointer/length, invalid handle/function pointer,
allocation failure). The constants are frozen in `lt_abi.h`. Fixed-scale
`Decimal<S,W>` ABI values are width-sized coefficients (`int64_t` for `W=I64`,
`lt_i128` for `W=I128`) with compile-time `S`/`W`: there is no scale field and no
invalid coefficient bit pattern, so current fixed-width Decimal validation emits
no invalid-decimal error. `LT_ABI_ERR_INVALID_DECIMAL` is a frozen reserved v1
code.

### Versioning and symbols

One global integer ABI version starts at `1`, independent of compiler/package
semver. `lt_abi.h` defines `LT_ABI_VERSION 1u` and declares
`uint32_t lt_abi_version(void)`; the shared library has soname major `1`
(`liblt_abi.so.1`). Any breaking layout, signature, or semantic change bumps the
integer. Public ABI names are namespaced with `lt_abi_` to coexist with native
`lt_api.h` output: procedures use `lt_abi_<package>_<name>` (for example
`lt_abi_shop_parse`), user types and handles use `lt_abi_<package>_<Name>`
(for example `lt_abi_shop_Book`), and internal generated helpers use the
`LtAbi*` prefix. Default native `api` names stay unchanged, and both headers
and libraries can coexist in one build. v1 has no per-symbol ELF versioning.

### Native output alongside ABI

`api abi` does not change or replace the native `lt_api.h`/`lt_gen.c`/`liblt.a`
output. The C build emits `lt_abi.h`, `liblt_abi.a`, `liblt_abi.so` (soname
`liblt_abi.so.1`), and `lt_abi_layout.json` in addition when the package contains
`api abi` declarations. Because ABI public names use the `lt_abi_` namespace,
both sets of headers and libraries can coexist in the same build. Non-C targets compile `api abi` as ordinary native `api` and
mark the manifest with `"abi": true` and top-level `"abi_version": 1`; they do not
emit these C artifacts. See the [C ABI design note](../design/c-abi.md).

## Running conformance

```sh
bash scripts/conformance-c.sh
```

The script emits every `tests/conformance/*.lt` entry, compiles with
`cc -std=c11 -Wall -Wextra`, and runs the binary. `LT_BIN` selects a prebuilt `lt` binary
for CI.

## Limitations

- Duplicate package names across the unified C namespace (including dependency packages) are rejected.
- ABI v1 rejects `List`/`Map`/`Dict`/`Set`, closures, generic declarations, recursive by-value types, and non-`api abi` named user types in `api abi` positions; importing C foreign functions and collections across the ABI are deferred beyond v1.
- Recursive non-`api` structs laid out by value are rejected.
- 128-bit fixed-width arithmetic/bitwise/shifts/endian and `Decimal` coefficient operations use the portable multi-limb runtime, not `__int128`.
- C text types are length-prefixed aggregates, so `Option<Utf8>` and other text options are tagged structs, not null-pointer niches.

## Notes

- Containers are immutable and copy-on-write; a value copy never observes a later mutation of the source.
- `Map` keys and `Set` elements are kept in `Ord` order; `Dict` keeps insertion order.
- The C backend has no per-package `.c`; the flat `lt_gen.c` is intentional so topological type ordering and cross-package instances stay in one place.
- Text values preserve U+0000 and are length-prefixed. The legacy `Str` type (and `lt_str`) was removed in 0.17.0; C text values now use `lt_ascii`/`lt_utf8`/`lt_utf16`/`lt_utf32`. Native dynamic values are arena-allocated and valid until `lt_arena_reset()`; `api abi` dynamic values use `lt_ctx` instead. Native `api` entry points convert or trap according to their `convert`/`trap` mode, and native `Option<handle>`/`Option<(..) -> ..>` remain nullable pointers; `api abi` v1 uses explicit tag-plus-payload values and strict negative status codes.
- `Bytes` is an immutable `lt_bytes { data, len }` value backed by the arena, emitted with `lt_bytes.h`/`lt_bytes.c` only when the domain is used. `Eq`/`Ord` compare unsigned bytes lexicographically and `Display` is `Bytes(1, 2)`. `api` entry points do not validate `Bytes`; embedded NUL and arbitrary binary data are preserved. `bytes.to_utf8` returns `None` for invalid UTF-8 (and preserves NUL in valid text), while `bytes.from_utf8` copies UTF-8 bytes including NUL.
