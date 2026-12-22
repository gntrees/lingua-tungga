# Design note: `api abi` — self-contained C ABI v1

Status: agreed design for Slice 1 (documentation contract). The compiler-side
implementation follows this note; `api` remains the target-native contract
surface of [api-surface.md](api-surface.md) and
[native-types.md](native-types.md). `api abi` is an opt-in refinement that adds
a self-contained C ABI without changing the default native output of any target.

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
[export] [api] abi Name :: ...
```

`abi` is a refinement of `api`, not a sibling modifier. `api` is required,
`abi` must follow it, and `export` remains first when present:

```lt
export api abi Book :: struct {
  title: Utf8
  price: Decimal<2>
}

export api abi lookup :: (id: U64) -> Option<Book> { ... }

api abi Store :: handle

api abi label :: (b: Book) -> Utf8 { ... }
```

`abi` is an active keyword. `api abi` applies only to `struct`, `enum`,
`handle`, and procedures. The following are compile errors:

- bare `export abi Name :: ...` (and bare `abi Name :: ...`);
- `export api ffi_safe` or any other third modifier name;
- `api(convert) abi`, `api(trap) abi`, and `api abi(convert)`/`api abi(trap)`;
- `api abi` on bindings, tests, and imports;
- `abi` on generic declarations (`api abi Box<T> :: ...`,
  `api abi id<T> :: (...)`).

`export` keeps its existing meaning: visibility to LT imports. `api` means
membership in the target contract. `abi` implies `api` contract membership and
adds ABI export plus the ABI-safe restrictions below. `export api abi` is
therefore both LT-importable and ABI-exported; `api abi` without `export` is
ABI-exported but LT-private.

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
- `Unit` and procedures with no result;
- handles declared `api abi ... :: handle`.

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
layout; they consume the emitted header, manifest, and layout metadata.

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
- **Top-level procedure returns.** Returning `Option<T>` or `Result<T, E>`
  directly from an ABI procedure lowers to an `lt_status` return plus
  out-parameter(s). `Option`/`Result` nested inside another ABI type stay
  tagged structs.
- Primitive representations are fixed-width two's-complement integers,
  `Bool`, decimal coefficients with compile-time `(S, W)`, length-prefixed
  text/byte descriptors, and JSON number lexeme descriptors. Exact generated
  C type names and field layouts are frozen by `lt_abi.h` and
  `lt_abi_layout.json`.

## Ownership and `lt_ctx`

The ABI path has **no TLS arena dependency**. The native C target keeps its
thread-local arena for ordinary `api`; `api abi` never uses it.

- Procedures that return or emit dynamically allocated data take a trailing
  `lt_ctx *ctx` parameter.
- Scalar and plain-old-data procedures that neither return nor emit dynamic
  data take no `ctx` parameter.
- The caller owns `ctx` and creates, resets, and frees it through the draft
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

Draft status model for ABI v1 (the implementation contract):

```c
typedef int32_t lt_status;

#define LT_OK   0   /* success; Option::Some and Result::Ok payload present */
#define LT_NONE 1   /* Option::None */
#define LT_ERR  1   /* Result::Err; error payload in the out-parameter */
/* Negative values are boundary errors; 0 and 1 above are fixed. */
```

The negative namespace is reserved for stable boundary error codes. Draft
categories the implementation must distinguish:

| Condition | Draft status family |
|---|---|
| null pointer with non-zero length, or invalid pointer/length pair | invalid pointer/length |
| invalid UTF-8 in `Utf8`, code point above `0x7F` in `Ascii`, invalid scalar/unpaired surrogate in `Utf32` | invalid text |
| `UTF-16` pointer/length invalid (unpaired surrogates themselves are allowed) | invalid pointer/length or invalid text |
| invalid `enum`, `Option`, or `Result` tag | invalid tag |
| `Bool` other than `0` or `1` | invalid bool |
| malformed or out-of-range `Decimal` input for its `(S, W)` | invalid decimal |
| invalid handle/function-pointer tag or value | invalid handle/pointer |
| allocation failure while producing a result | allocation failure (negative status, never abort) |

The exact negative constant names and integers are frozen in `lt_abi.h` by the
implementation slice. Validation never wraps, truncates, replaces invalid
characters, or calls `lt_panic`. On a negative status, value out-parameters
are not valid results.

## Targets and emission

`api abi` parses, type-checks, and compiles on all five targets. The ABI-safe
restrictions are language rules, so they are checked regardless of target.

| Target | Output for `api abi` |
|---|---|
| C | Normal native `lt_api.h`/`lt_gen.c`/`liblt.a` output stays, plus self-contained `out/c/lt_abi.h`, `out/c/liblt_abi.a`, `out/c/liblt_abi.so`, and `out/c/lt_abi_layout.json` |
| TypeScript, Python, Go, Rust | Emitted as an ordinary target-native `api` contract, with the declaration marked `abi` and carrying ABI layout metadata in the manifest; no C header or C library files |

The self-contained C ABI artifacts are independent of the native C runtime:

- `lt_abi.h` declares the ABI version, status constants, `lt_ctx`, ABI types,
  and unmangled package-prefixed procedure symbols. It does not include the
  native runtime headers.
- `liblt_abi.a` and `liblt_abi.so` contain the ABI procedures and ABI runtime,
  with no TLS arena dependency.
- `lt_abi_layout.json` is deterministic layout metadata emitted by the C
  emitter: ABI version, declarations, type sizes/alignments, field and payload
  offsets, and tag values. Other targets record the ABI marker and layout
  metadata in their manifest so tooling sees the same contract.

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
may stay on the same version. Symbol names stay package-prefixed and
unmangled, for example `shop_parse`, `shop_lookup`, and `shop_Book`-related
helpers. v1 has no per-symbol ELF versioning.

## Example

```lt
shop :: package {
  export api abi Book :: struct {
    title: Utf8
    price: Decimal<2>
  }

  export api abi lookup :: (id: U64) -> Option<Book> { ... }

  export api abi label :: (b: Book) -> Utf8 { ... }
}
```

Illustrative C consumer shape (final names and structs are frozen in
`lt_abi.h`):

```c
#include "lt_abi.h"

lt_ctx *ctx = lt_ctx_new();
shop_book book;
lt_status st = shop_lookup(42, &book, ctx); /* Option out-param + trailing ctx for dynamic result */
if (st == LT_OK) {
  lt_utf8 text;
  lt_status ls = shop_label(&book, &text, ctx); /* trailing ctx: dynamic Utf8 result */
  if (ls == LT_OK) {
    /* consume text.data[0..text.len] before reset/free */
  }
}
lt_ctx_reset(ctx);
lt_ctx_free(ctx);
```

## Deferred from v1

- Importing C foreign functions into LT.
- Collections (`List`, `Map`, `Dict`, `Set`) across the ABI.
- Per-symbol ELF symbol versioning.
- Convert/trap boundary modes on ABI procedures (the ABI is always strict).
