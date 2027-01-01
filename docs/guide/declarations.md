# Declarations

Every package item is name-first with `::`, and contract modifiers follow `::`:

```lt
Name [<Generics>] :: [api [abi] | api(convert) | api(trap)] <struct|enum|handle|binding|procedure|test>
Name [<Generics>] :: api abi <struct|enum|handle|procedure>   // C ABI v1 refinement
Name [<Generics>] :: Type                                    // transparent Type alias
```

`api` and `api abi` are the canonical contract modifiers after `::`, with `api` before
`abi` (`abi` is an active keyword and is never accepted without `api`). Procedures may
write `api(convert)` or `api(trap)` to override the boundary mode. Visibility is never
inline: list exposed names in a trailing `expose { ... } [to ...]` block (§6.8 of the
[specification](../spec.md)). **Use declarations** have their own source-first syntax
inside the package block ([Packages and files](packages.md#use-declarations)). Types
(`struct`, `enum`, `handle`, enum variants), type parameters, and use type aliases use
`PascalCase`; type alias declarations additionally require at least one lowercase letter
(`Url`, not `URL` or `ID`, which stay reserved for `UPPER_SNAKE_CASE` bindings). Functions,
fields, parameters, locals, and use value aliases use `snake_case`; package-level bindings
use `UPPER_SNAKE_CASE`.

## Contract surface (`api`)

`api` marks the declarations that generated target code exposes as its stable
contract. It is independent of **Exposure**:

```lt
book_api :: package {
  parse :: api (s: Utf8) -> Option<Book>   // contract + exposed to LT imports
  encode :: api (b: Book) -> Utf8          // contract, LT-private
  helper :: (b: Book) -> I64               // LT-only, not contract
  scratch :: () {}                         // private to the package

  expose { helper, parse }
}
```

- `api` applies to `struct`, `enum`, `handle`, procedures, refinements, and verification
  models. `api` bindings, `api` tests, and `api` use declarations do not exist. Tests
  reject `api` and cannot be listed in an `expose` block. Procedures may write
  `api(convert)` or `api(trap)` to set the parameter boundary mode; bare `api` uses the
  `[api] boundary` default from `lt.toml`.
- `api` is the public target-native surface. Its signatures may use core types,
  `std` types brought in with a use declaration (or qualified), fixed arrays, generics,
  function values, `api handle`, and other `api`-marked types; every named user type in a
  signature, field, or payload must itself be declared `api` (explicit closure).
- Recursive `api` type graphs remain rejected by the checker, except through a
  function pointer signature where the pointer breaks the by-value cycle. A
  target that cannot represent a construct (for example a generic `api`
  declaration in C) reports a target-specific diagnostic instead of silently
  dropping it.
- An exposed declaration without `api` remains visible to other LT packages, but target
  code renames it out of the contract namespace. Run `lt api <entry>` to print the
  canonical manifest of `api` declarations.

### C ABI contract (`api abi`)

`api abi` is an opt-in refinement of `api` for a self-contained C ABI v1. The only
accepted syntax is `Name [<Generics>] :: api abi ...` (`Name` first, `api abi` after
`::`); `abi` must follow bare `api`. Old prefix forms (`export api abi Name :: ...`,
`api abi Name :: ...`), bare `abi`, `api ffi_safe`, `api(convert) abi`, `api(trap) abi`,
`api abi(convert)`, `api abi(trap)`, and `abi` on bindings, tests, use declarations, or
`native { ... }` packages are compile errors. Listing a declaration in `expose` remains
LT import visibility; `api abi` is contract membership plus ABI export. It has no
convert/trap mode. C ABI v1 is export-only: importing C foreign functions into LT,
collections across the ABI, and per-symbol symbol versioning are deferred beyond v1.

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

ABI-safe types are nominal and opt-in:

- Allowed: fixed-width integers (`I8`..`I128`, `U8`..`U128`), `Bool`,
  `Decimal<S, W>`, `Ascii`/`Utf8`/`Utf16`/`Utf32`/`Bytes`, `JsonNumber`,
  fixed arrays `T[N]`, thin function pointers `(A, ...) -> R`, `NumError`,
  no-result procedures, and handles declared `api abi`. `Option`, `Result`,
  `struct`, and `enum` built from ABI-safe types are allowed.
- Rejected in ABI positions: `List`/`Map`/`Dict`/`Set`, closures, generic
  declarations, recursive by-value types, and any named user type not itself
  declared `api abi` (explicit nominal closure). Procedure bodies stay
  unrestricted.

Layout v1 uses explicit tag plus payload for `Option`, `Result`, handles, and
thin function pointers in fields and array elements; there is no NULL/pointer
niche optimization, including for `Option<handle>` and
`Option<(A, ...) -> R>`. Every ABI procedure returns `lt_status`; a procedure with a
result writes it through out-parameter(s), and top-level `Option`/`Result` use
the status for `Some`/`None` and `Ok`/`Err`. Nested values stay tagged structs.

Procedures returning or emitting dynamically allocated data take a trailing
`lt_ctx *ctx` parameter; scalar/POD procedures do not. The caller never manages
a native TLS arena; the ABI implementation isolates runtime allocation per call
and restores the caller's state. The caller creates, resets, and frees the
context via `lt_ctx_new`, `lt_ctx_reset`, and `lt_ctx_free`. The boundary is
always strict: no convert/trap, no panic/abort across FFI, and invalid inputs
return negative `LT_ABI_ERR_*` status codes. Status `0` (`LT_ABI_OK`) is
`Some`/`Ok`, status `1` (`LT_ABI_NONE`/`LT_ABI_ERR`, interpreted by the
signature and layout) is `None`/`Err`, and negative values are boundary errors.

`api abi` compiles on all five targets and every target marks the manifest with
`"abi": true` and top-level `"abi_version": 1`. Only C emits separate
`out/c/lt_abi.h`, `out/c/liblt_abi.a`, `out/c/liblt_abi.so`, and
`out/c/lt_abi_layout.json` alongside the existing native `lt_api.h` output; the
other targets emit it as ordinary native `api` and do not emit these C
artifacts. ABI version 1 is exposed as `LT_ABI_VERSION 1u`,
`uint32_t lt_abi_version(void)`, and shared soname major `1`; symbol names stay
package-prefixed and unmangled (for example `shop_lookup`). See the
[C ABI design note](../design/c-abi.md) and the [C backend](../backends/c.md).

## Structs

```lt
User :: struct {
  name: Utf8
  age: I64
  address: Address?
}
```

- Fields are immutable. There are no private fields; construction across packages must be able to fill every field.
- Construction uses named arguments and requires every field: `User(name: "Ada", age: 36, address: None)`. Order is free.
- There is no constructor, inheritance, `override`, or `abstract`.
- An empty struct is valid and useful as a marker: `Marker :: struct {}`. There is no
  built-in `Unit` source type; a user struct named `Unit` is an ordinary nominal type.
- Generics attach to the name: `Box<T> :: struct { value: T }`.
- At most one field may be `embed`; see [Types](types.md#widening-with-embed).

## Handles

A handle is an opaque host-owned value, not a pointer and not an integer ID.
It is declared with `api`:

```lt
Store :: api handle
```

- Syntax is `Name :: api handle` (or `Name :: api abi handle` for an ABI-safe handle).
  `api` is required: `Name :: handle` without `api` is an ordinary binding, not a handle
  declaration. `handle` is contextual, not a reserved keyword, and remains usable as an
  ordinary identifier; only `N :: api handle` declares a handle.
- A handle has no fields, no constructor, and no generics. The host creates,
  owns, and frees it; LT never allocates or frees it.
- LT can store a handle in fields, payloads, arrays, `Option`, and `Result`,
  select, pass, and return it, and hand it to host callbacks (function
  pointers). LT cannot inspect, compare, order, or display it, and types
  containing a handle lose `Eq`/`Ord`/`Display`.
- In the target-native `api` surface, `Option<Store>` is the nullable form
  (`None` means no handle). The `api abi` layout v1 uses explicit tag plus
  payload with no null-pointer niche.

| Target | `Handle` | `Option<Handle>` |
|---|---|---|
| C | `void *` | `void *` (`NULL` = `None`) |
| Rust | `*mut core::ffi::c_void` | `Option<*mut core::ffi::c_void>` |
| TypeScript | `unknown` | `lt.Opt<unknown>` |
| Python | `object` | `_lt.Opt[object]` |
| Go | `any` | `lt.Variant` |

The nullable-pointer optimization applies only to C and Rust; TypeScript,
Python, and Go use their tagged `Option` runtime. The manifest lists the
declaration as `kind: "handle"` and references the type as `handle(Name)`.

A short C host example:

```lt
shop :: package {
  Store :: api handle

  describe :: api (s: Option<Store>, label: (Store) -> Utf8) -> Utf8 {
    match s {
      None => "no store"
      Some(store) => label(store)
    }
  }

  expose { Store, describe }
}
```

In generated C, both `Store` and `Option<Store>` are `void *` (`NULL` is
`None`), `(Store) -> Utf8` is a thin `lt_utf8 (*)(void *)` function-pointer
typedef, and `shop_describe` returns `lt_utf8`. The host defines and owns the
backing object:

```c
#include "lt_api.h"
#include <stddef.h>
#include <stdint.h>
#include <string.h>

struct Store { const char *name; };

static lt_utf8 label_store(void *handle) {
  const struct Store *store = handle;
  return (lt_utf8){
    .data = (const uint8_t *)store->name,
    .len = strlen(store->name),
  };
}

int main(void) {
  struct Store store = { .name = "Main St" };
  lt_utf8 some = shop_describe(&store, label_store); /* Some(Store) */
  lt_utf8 none = shop_describe(NULL, label_store);   /* None */
  return (int)(some.len + none.len);
}
```

## Enums

```lt
Role :: enum {
  Admin
  Member(I64)
  Guest
}
```

- A variant may have no payload or one or more payload types.
- An enum without payloads is a typed constant.
- Enums have no fields. Behavior lives in package-level functions that take the enum as a parameter; receiver sugar works (`role.label()` ≡ `label(role)`).
- Variants are referenced as `Role.Member(3)`, or with a qualifier from another package (`models.Role.Member(3)`).

## Type aliases

`Name [<Generics>] :: Type` declares a transparent **Type alias** (for example
`PairOf<T> :: Pair<T, T>` or `Url :: Utf8`). Alias names are `PascalCase` with at least
one lowercase letter; uppercase-only names such as `URL` or `ID` are rejected because they
are reserved for `UPPER_SNAKE_CASE` bindings. Aliases behave identically to their
underlying type, follow normal Exposure/Re-exposure, expand in `lt api` manifests and
generated output, reject `api`/`api abi` modifiers, and cannot be recursive. See
[Types](types.md#type-aliases) and the [specification](../spec.md) §5.0.

## Procedures and receivers

Named procedures use the same `(...) -> Ret { ... }` form as procedure types;
there is no `fn` keyword. `-> Ret` is optional; omitting it declares a no-result procedure.

```lt
add :: (c: Catalog, b: Book) -> Catalog {
  Catalog(books: c.books.push(b))
}

// c.add(b) is add(c, b)

empty :: () -> Catalog { Catalog(books: []) }

expose { add, empty }
```

A receiver procedure is an ordinary procedure whose **first parameter** has a
struct or enum type. There is no `self` keyword and no marker. (The names
`fn`, `let`, `mut`, `as`, `class`, `pub`, `static`, and `self` are ordinary
identifiers now, not reserved words.)

Rules:

- The sugar `value.f(args)` applies only when a procedure `f` exists in the package where the value's type is declared. There is no dynamic dispatch. For stdlib receiver functions, the receiver type's home package must be used from `std` (for example `list` for `xs.map(f)`); using an alias still enables the sugar, and missing the home package is a compile error naming the missing use declaration. `Bytes.encode()`/`Utf8.decode()` resolve to `hex` or `base64` only when exactly one of those packages is used in the current package; using both is an ambiguity compile error and using neither is a missing-use/no-method error.
- A receiver procedure must live in the same package as its receiver type.
- Overloading is allowed only when the receiver type differs. Overloading by name or arity is forbidden.
- Parameters have nominal or primitive types. No varargs and no default values.
- A procedure whose parameters are not struct-typed is an ordinary procedure: call `empty()`, not `catalog.empty()`.

## Package-level bindings

```lt
money :: package {
  map { Map } :: use "std"

  DEFAULT_CURRENCY :: "IDR"
  LOOKUP: Map<Utf8, I64> :: map.empty()

  expose { DEFAULT_CURRENCY }
}
```

`::` declares an immutable binding or definition. It may contain a runtime
expression (`p :: Price(...)` is valid); there is no compile-time-only
evaluator and no comptime. Bindings are eager and parameterless. They may refer
to other bindings in the same package as long as no cycle forms. Listing a binding in the
package's `expose` block makes it available as `money.DEFAULT_CURRENCY` or through
destructuring. Use `UPPER_SNAKE_CASE` for package-level bindings.

## Tests

```lt
money :: package {
  expect :: use "std"

  formats_with_currency :: test {
    p :: Price(amount: 12.50, currency: "IDR")
    expect.eq(format_price(p), "12.50 IDR")
  }
}
```

A test is a package item with a single `snake_case` identifier name; it has no
string title, rejects `api`, and cannot be listed in an `expose` block. Test names share
the package namespace and its collision rule. Tests are not emitted by `lt build`; only
`lt test` produces native test files. A test body is a normal statement block with no
parameters and no return type, and it may use private declarations. `expect.*`
assertions are valid only in tests and require `expect :: use "std"`.

## Complete example

```lt
{{#include ../../playground/cases/functions/receiver.lt}}
```
