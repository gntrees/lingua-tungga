# Design note: `api abi` — self-contained C ABI v1

Status: **shipped/implementation contract** for C ABI v1 as the opt-in `api abi`
surface (the current implementation target). `api` remains the target-native
contract surface of [api-surface.md](api-surface.md) and
[native-types.md](native-types.md). `api abi` is an opt-in refinement that adds
a self-contained C ABI without changing the default native output of any target.
C ABI v1 is export-only (LT declarations exported to C); importing C functions
into LT, collections across the ABI, and per-symbol ELF symbol versioning are
deferred beyond v1. `api abi` is rejected in `native { ... }` packages for v1.
The syntax below is v6: contract modifiers follow `::` and LT visibility comes
from the trailing `expose` block.

## Problem

The default `api` surface is target-native for all five targets. Native C
output still depends on the generated runtime (`lt_runtime.{h,c}`, the
thread-local arena, and the target's own helper headers), so it is not a
stable C consumer contract that can be linked independently of the compiler's
runtime layout.

A C consumer needs a smaller, explicit contract:

- only types with a portable, fully specified C layout;
- no runtime/arena dependency and no thread-local state;
- strict validation at the boundary instead of lossy conversion or host traps;
- a version number that changes only when the ABI itself breaks;
- artifacts that are self-contained and deterministic.

Collections, closures, and generic declarations would make that contract a
runtime ABI. They are left out of v1 instead of being approximated.

## Syntax and keyword

The only accepted spelling is:

```lt
Name [<Generics>] :: api abi ...
```

`abi` is a refinement of `api`, not a sibling modifier. `api` is required,
`api` must come before `abi`, and both follow `::` (after the declared name and
optional generics):

```lt
shop :: package {
  Book :: api abi struct {
    title: Utf8
    price: Decimal<2, I64>
  }

  lookup :: api abi (id: U64) -> Option<Book> { ... }

  Store :: api abi handle

  label :: api abi (b: Book) -> Utf8 { ... }

  expose { Book, Store, label, lookup }
}
```

`abi` is an active keyword. `api abi` applies only to `struct`, `enum`,
`handle`, and procedures. The following are compile errors:

- old prefix forms (`export api abi Name :: ...`, `api abi Name :: ...`) and
  bare `abi`/`export abi Name :: ...`;
- `api ffi_safe`/`export api ffi_safe` or any other modifier name;
- `api(convert) abi`, `api(trap) abi`, and `api abi(convert)`/`api abi(trap)`;
- `api abi` on bindings, tests, and use declarations;
- `api abi` in a `native { ... }` package (v1 is for ordinary `package` blocks);
- `abi` on generic declarations (`Box<T> :: api abi ...`, `id<T> :: api abi (...)`).

Listing a declaration in the trailing `expose` block gives it LT import
visibility. `api` means membership in the target contract. `abi` implies `api`
contract membership and adds ABI export plus the ABI-safe restrictions below. A
declaration with `expose` and `api abi` is therefore both LT-importable and
ABI-exported; `api abi` without exposure is ABI-exported but LT-private.

## ABI-safe types

ABI safety is nominal and opt-in. A declaration participates only when it is
written `api abi`. There is no implicit promotion of ordinary `api` types or
of non-`api` types.

Built-in ABI-safe types:

- fixed-width integers `I8`, `I16`, `I32`, `I64`, `I128`, `U8`, `U16`, `U32`,
  `U64`, `U128`;
- `Bool`;
- `Decimal<S, W>`;
- text and byte types `Ascii`, `Utf8`, `Utf16`, `Utf32`, `Bytes`;
- `JsonNumber`;
- fixed-size arrays `T[N]`;
- thin function pointers `(A, ...) -> R`;
- `NumError`;
- procedures with no result (internally a no-result type, never a source-level `Unit`);
- handles declared `Name :: api abi handle`.

Allowed composites are fixed arrays, `Option<T>`, `Result<T, E>`, `struct`s,
and `enum`s built from ABI-safe types, plus thin function pointers whose
parameters and result are ABI-safe.

Every named user type appearing in an `api abi` signature, field, or payload
must itself be declared `api abi` (explicit closure). Rejected in ABI
positions:

| Rejected | Reason |
|---|---|
| `List<T>`, `Map<K, V>`, `Dict<V>`, `Set<T>` | collection layout and ownership belong to the target runtime; deferred from ABI v1 |
| closures | a captured environment is a runtime value; only thin `(A, ...) -> R` function pointers are ABI-safe |
| generic declarations (`api abi` with type parameters) | one C ABI cannot promise every instantiation |
| recursive types laid out by value | the by-value layout would be infinite |
| any non-`api abi` named user type | nominal explicit-closure rule |

`api abi` procedure bodies are unrestricted: they may use collections,
generics, closures, and private helpers internally as long as the signature
and every contract type reachable from it satisfy the rules above. ABI
procedures cannot use `api(convert)`/`api(trap)`; the ABI boundary is always
strict.

## Layout and ABI v1

The C emitter owns the ABI layout. Other targets do not invent a parallel C
layout; they emit their own native `api` shape and mark the manifest with
`abi`/`abi_version`, while bindings consume the emitted C header and layout
metadata.

- Structs lay out their fields in declaration order with deterministic C
  alignment. Sizes, alignments, field offsets, enum tag values, and payload
  offsets are recorded in layout metadata.
- Fixed arrays `T[N]` are ABI aggregates with `N` elements, not pointers.
- Enums use an explicit numeric tag plus a payload union.
- `Option<T>` and `Result<T, E>` used as fields, array elements, or nested
  values use an explicit tag plus payload representation.
- Handles and thin function pointers used as fields, array elements, or
  payloads also use explicit tag-plus-payload ABI values.
- **No NULL/pointer niche optimization.** `Option<handle>` and
  `Option<(A, ...) -> R>` are tagged values like every other `Option`; their
  tag, not a null pointer, carries `None`.
- **Procedure returns.** Every ABI procedure returns `lt_status`. A procedure with a
  result writes it through a trailing out-parameter (`T *out`; for `Option<T>`
  `T *out`; for `Result<T, E>` `T *out_ok` and `E *out_err`). Top-level
  `Option<T>`/`Result<T, E>` use the status to carry `Some`/`None` and
  `Ok`/`Err`; negative status is always a boundary error. `Option`/`Result`
  nested inside another ABI type stay tagged structs.
- Primitive representations are fixed-width two's-complement integers,
  `Bool`, decimal coefficients with compile-time `(S, W)`, length-prefixed
  text/byte descriptors, and JSON number lexeme descriptors. Exact generated
  C type names and field layouts are frozen by `lt_abi.h` and
  `lt_abi_layout.json`.

`lt_abi_layout.json` is a deterministic JSON object with this shape:

```json
{
  "abi_version": 1,
  "assumption": "LP64: 64-bit pointers and size_t, 32-bit int/enum, max alignment 8",
  "types": [
    {
      "name": "...",
      "kind": "enum",
      "size": 0,
      "align": 0,
      "fields": [{ "name": "tag", "type": "uint8_t", "offset": 0 }],
      "variants": [
        {
          "name": "...",
          "tag": 0,
          "payload": [{ "name": "...", "type": "...", "offset": 0 }]
        }
      ]
    }
  ]
}
```

Top-level keys are `abi_version`, `assumption`, and `types`. Each `types` entry
has `name`, `kind`, `size`, `align`, `fields`, and `variants`; `kind` records
the entry category (for example `struct`, `enum`, `option`, `result`, `array`,
`fnptr`, `handle`, or `decimal`). Field entries record `name`, `type`, and
`offset`; array fields also record `count`. Struct and aggregate entries put
their fields in `fields` with an empty `variants` array. Enum payloads live in
the enclosing type's `variants` entries, which record `name`, `tag`, and an
optional `payload` array of `name`/`type`/`offset` entries.
Entries, names, tags, and offsets are emitted deterministically, so re-emitting
the same program produces byte-identical JSON. The `assumption` string records
the layout assumption (LP64).

## Ownership and `lt_ctx`

The caller never depends on a TLS arena. The native C target keeps its
thread-local arena for ordinary `api`; the ABI path owns results through an
explicit `lt_ctx` and isolates/restores the runtime's internal allocation state
for the duration of each call, so `lt_arena_reset` is never part of the ABI
contract.

- Procedures that return or emit dynamically allocated data take a trailing
  `lt_ctx *ctx` parameter.
- Scalar and plain-old-data procedures that neither return nor emit dynamic
  data take no `ctx` parameter.
- The caller owns `ctx` and creates, resets, and frees it through the ABI
  runtime API:

```c
lt_ctx *lt_ctx_new(void);
void lt_ctx_reset(lt_ctx *ctx);
void lt_ctx_free(lt_ctx *ctx);
```

Allocations returned through `ctx` stay valid across calls until the caller
resets or frees that context. Inputs supplied by the host are borrowed for the
duration of the call. Reset invalidates values allocated since the previous
reset; a context is not shared implicitly between threads.

## Strict boundary and status codes

`api abi` has no `convert` or `trap` boundary mode. Every ABI entry point
validates its inputs and returns a stable status; no LT panic, host exception,
or abort may cross an ABI procedure boundary.

The generated ABI wrapper is the strict boundary: it validates every incoming
raw ABI value and out-parameter (pointer/length, text, tag, numeric, handle,
and function-pointer invariants) before calling the lowered procedure body.
The procedure body then receives those already-validated raw values directly;
`api abi` wrappers never run `convert`/`trap` boundary conversion.

ABI v1 status model (the implementation contract):

```c
typedef int32_t lt_status;

#define LT_ABI_OK   ((lt_status)0) /* success; Option::Some / Result::Ok payload present */
#define LT_ABI_NONE ((lt_status)1) /* Option::None */
#define LT_ABI_ERR  ((lt_status)1) /* Result::Err; error payload in out_err */
/* Negative values are boundary errors; 0 and 1 above are fixed. */
#define LT_ABI_ERR_INVALID_UTF8        ((lt_status)-1)
#define LT_ABI_ERR_INVALID_ASCII       ((lt_status)-2)
#define LT_ABI_ERR_INVALID_UTF16       ((lt_status)-3)
#define LT_ABI_ERR_INVALID_UTF32       ((lt_status)-4)
#define LT_ABI_ERR_INVALID_JSON_NUMBER ((lt_status)-5)
#define LT_ABI_ERR_INVALID_BOOL        ((lt_status)-6)
#define LT_ABI_ERR_INVALID_TAG         ((lt_status)-7)
#define LT_ABI_ERR_INVALID_POINTER     ((lt_status)-8)
#define LT_ABI_ERR_INVALID_DECIMAL     ((lt_status)-9)
#define LT_ABI_ERR_INVALID_HANDLE      ((lt_status)-10)
#define LT_ABI_ERR_INVALID_FNPTR       ((lt_status)-11)
#define LT_ABI_ERR_OUT_OF_MEMORY       ((lt_status)-12)
```

The negative namespace is frozen by `lt_abi.h` for stable boundary error codes.
`LT_ABI_NONE` and `LT_ABI_ERR` share the numeric value `1`; the procedure
signature and layout determine whether it means `None` or `Err`.

| Condition | Status family |
|---|---|
| null pointer with non-zero length, or invalid pointer/length pair | invalid pointer/length |
| invalid UTF-8 in `Utf8`, code point above `0x7F` in `Ascii`, invalid scalar/unpaired surrogate in `Utf32` | invalid text |
| `UTF-16` pointer/length invalid (unpaired surrogates themselves are allowed) | invalid pointer/length or invalid text |
| invalid `enum`, `Option`, or `Result` tag | invalid tag |
| `Bool` other than `0` or `1` | invalid bool |
| fixed-scale `Decimal<S, W>` coefficient | no invalid encoding; `LT_ABI_ERR_INVALID_DECIMAL` is a frozen reserved v1 code, not emitted by current Decimal validation |
| invalid handle/function-pointer tag or value | invalid handle/pointer |
| allocation failure while producing a result | allocation failure (negative status, never abort) |

The fixed-scale `Decimal<S, W>` ABI representation is only a width-sized
coefficient (`int64_t` for `W = I64`, `lt_i128` for `W = I128`) with `S` and `W`
known at compile time: there is no scale field and every coefficient bit pattern
is valid. `LT_ABI_ERR_INVALID_DECIMAL` therefore remains frozen in `lt_abi.h` as
a reserved v1 status code and is not emitted by current fixed-width `Decimal`
validation.

The exact negative constant names and integers are frozen in `lt_abi.h`.
Validation never wraps, truncates, replaces invalid characters, or calls
`lt_panic`. On a negative status, value out-parameters are not valid results.

## Targets and emission

`api abi` parses, type-checks, and compiles on all five targets. The ABI-safe
restrictions are language rules, so they are checked regardless of target. All
five targets record `"abi": true` per ABI declaration and top-level
`"abi_version": 1` in the manifest when any ABI declaration is present; only C
emits the self-contained C ABI artifacts.

| Target | Output for `api abi` |
|---|---|
| C | Normal native `lt_api.h`/`lt_gen.c`/`liblt.a` output stays, plus self-contained `out/c/lt_abi.h`, `out/c/liblt_abi.a`, `out/c/liblt_abi.so`, and `out/c/lt_abi_layout.json` |
| TypeScript, Python, Go, Rust | Emitted as an ordinary target-native `api` contract; the manifest marks the declaration with `"abi": true` and the program with top-level `"abi_version": 1` when any ABI declaration is present; no C header or C library files |

The self-contained C ABI artifacts are independent of the native C runtime:

- `lt_abi.h` declares the ABI version, status constants, `lt_ctx`, ABI types,
  and `lt_abi_`-namespaced procedure symbols (`lt_abi_<package>_<name>`); user
  types and handles are `lt_abi_<package>_<Name>`, and internal generated
  helpers use the `LtAbi*` prefix. It does not include the native runtime
  headers.
- `liblt_abi.a` and `liblt_abi.so` (soname `liblt_abi.so.1`) contain the ABI
  procedures and ABI runtime; the caller-facing lifetime is owned by `lt_ctx`,
  never by `lt_arena_reset`.
- `lt_abi_layout.json` is deterministic layout metadata emitted by the C
  emitter with top-level `abi_version`, `assumption`, and `types`: each type
  entry records `name`, `kind`, `size`, `align`, `fields`, and `variants` (with
  enum payloads in variant entries). Non-C targets keep the `api` emission
  native and record only the `abi` marker and `abi_version` in the manifest.

The native `lt_api.h` surface and `liblt.a` remain the default C output and
keep their existing target-native representations, including nullable
`Option<handle>`/`Option<function pointer>` pointers.

## Versioning

There is one global ABI version integer, starting at `1`. It is independent of
the compiler and package semantic versions (`0.17.x` is not an ABI version).

```c
#define LT_ABI_VERSION 1u
uint32_t lt_abi_version(void);
```

The shared library has soname major `1` (`liblt_abi.so.1`). Any breaking
layout, signature, or semantic change bumps the integer; compatible additions
may stay on the same version.

ABI-generated public C names are namespaced with `lt_abi_` so they coexist
with native `lt_api.h` output: procedures are `lt_abi_<package>_<name>` (for
example `lt_abi_shop_lookup`) and user types/handles are
`lt_abi_<package>_<Name>` (for example `lt_abi_shop_Book`). Internal generated
helpers use the `LtAbi*` prefix. Default native `api` names stay unchanged
(for example `shop_parse` and `shop_Book`), and both headers and libraries can
coexist in the same build. v1 has no per-symbol ELF versioning.

## Example

```lt
shop :: package {
  Book :: api abi struct {
    title: Utf8
    price: Decimal<2, I64>
  }

  lookup :: api abi (id: U64) -> Option<Book> { ... }

  label :: api abi (b: Book) -> Utf8 { ... }

  expose { Book, label, lookup }
}
```

Illustrative C consumer shape (final names and structs are frozen in
`lt_abi.h`):

```c
#include "lt_abi.h"

lt_ctx *ctx = lt_ctx_new();
lt_abi_shop_Book book;
lt_status st = lt_abi_shop_lookup(42, &book, ctx); /* status + Option out-param + trailing ctx */
if (st == LT_ABI_OK) {
  lt_utf8 text;
  lt_status ls = lt_abi_shop_label(&book, &text, ctx); /* trailing ctx: dynamic Utf8 result */
  if (ls == LT_ABI_OK) {
    /* consume text.data[0..text.len] before reset/free */
  }
}
lt_ctx_reset(ctx);
lt_ctx_free(ctx);
```

## Deferred from v1

- Importing C foreign functions into LT (v1 is export-only).
- Collections (`List`, `Map`, `Dict`, `Set`) across the ABI.
- Per-symbol ELF symbol versioning.
- Convert/trap boundary modes on ABI procedures (the ABI is always strict).
