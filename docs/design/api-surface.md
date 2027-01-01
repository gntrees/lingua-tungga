# Design note: `api` — the target-facing contract surface

Status: shipped, then partially superseded by
[native-types.md](native-types.md) and [low-level-types.md](low-level-types.md):
the default `api` surface is target-native for TypeScript, Python, Go, Rust,
and C (including native host collections with documented composite-key
fallbacks), and the type vocabulary uses fixed-width integers, text types,
`Decimal<S, W>`, and `JsonNumber` rather than the historical `Int`/`Str`. The
initial design landed through P3 (syntax, checker, manifest, TS/Python/Go
snapshots, Go plain types, target-name mangling); C and Rust followed in
0.10.0/0.11.0, runtime-free function pointers in 0.12.0, and opaque handles in
0.13.0. The opt-in `api abi` C ABI v1 refinement is specified in
[c-abi.md](c-abi.md); the default `api` surface remains target-native. C ABI v1
is export-only, rejected in `native { ... }` packages, and emits public C names
namespaced with `lt_abi_` (procedures `lt_abi_<package>_<name>`, user
types/handles `lt_abi_<package>_<Name>`, internal generated helpers `LtAbi*`)
so it coexists with unchanged native `api` output. Its wrappers perform strict
validation and never run `convert`/`trap` boundary conversion, and its
`Option`/`Result`/handle/function-pointer values use explicit tags with no NULL
niche.

> **Historical scope note (current state: 0.20.x).** The `ApiTy` subset,
> `Int`/`Str` spellings, C-ABI shape rules, Go monomorphisation plan, and
> `LtStr`/`lt_api.h` details below are the historical v2.2/v3 design record;
> current `api` rules and target-native mappings are in spec §6.7 and the
> [backend pages](../backends/index.md).

> **v6 syntax note.** Visibility is now the trailing `expose { ... }` block
> (§6.8 of the [specification](../spec.md)) and contract modifiers follow `::`:
> `Name [<Generics>] :: api [abi] <RHS>`. Outer `export` and old prefix `api`
> spellings below are historical v2.2 examples; they are rejected with
> migration diagnostics in v6.

## Problem

`export` today answers two different questions at once:

1. can another LT package reference this declaration? (`lt-hir` visibility)
2. will a consumer of the generated target code see it, and with what shape?

Those coincide today, and both leak the runtime into the consumer's view:

| Target | `export describe :: (b: Book) -> Str { ... }` | `export Catalog :: struct { books: List<Book> }` |
|---|---|---|
| TS | `export function describe(...)` | `readonly books: LList<Book>` |
| Python | `def describe(...)` | `books: LList[Book]` |
| Go | `func Describe(...)` | `Books lt.List[Book]` |

At the time of this early design, `LList`, `lt.List`, and `lt.Variant` were
runtime types and a C consumer would see `lt_list *`. Nothing in the language
said "this declaration is the ABI"; every `export` was treated as one, so the
API surface was whatever happened to be reachable. Current native shapes are
recorded in [native-types.md](native-types.md).

## Decision

Add one modifier, `api`. It marks the **contract** surface: stable name,
runtime-free shape, recorded in the surface manifest. `export` keeps its current
job — visibility between LT packages.

| Axis | Answers | Consequence |
|---|---|---|
| `api` | is this part of the target contract? | shape must satisfy `ApiTy`; stable name; in manifest/snapshot |
| `export` | can another LT package reference it? | decides target reachability (Go: capitalization) and the `_` prefix (TS/Py) |

The axes are independent:

```lt
export api parse :: (s: Str) -> Option<Book> { ... }   // contract + importable from LT
api encode :: (b: Book) -> Str { ... }                 // contract, LT-private (target entry point)
export helper :: (b: Book) -> Int { ... }              // LT-only, not contract
scratch :: () { ... }                                  // private to the package
```

`private` is **not** a keyword and no field visibility is added: a struct whose
fields cannot satisfy `ApiTy` simply cannot be `api`.

`api` on bindings does not exist. Package-level bindings are never contract,
because a non-literal initializer cannot be expressed in a C header without an
init function, and an init function is runtime.

`api` composes only with `struct`, `enum`, `handle`, and procedures. `export api`
imports do not exist: a facade package cannot re-export contract items;
consumers import the owning package.

## Shape rule: `ApiTy`

```
ApiTy ::= Int | Bool | Str | Unit
        | Option<ApiTy>
        | Result<ApiTy, ApiTy>
        | ApiTy[N]          (N is an integer literal >= 1)
        | (ApiTy, ...) -> ApiTy   (thin C function pointer, no environment)
        | api struct name   (every field is ApiTy, no type parameters)
        | api enum name     (every payload is ApiTy, no type parameters)
```

Rejected in an `api` position, with the error naming the offending type:

| Rejected | Reason |
|---|---|
| `List`, `Map`, `Set`, `Dict` | runtime type in the consumer's signature |
| `T[]` (no length) | a slice: pointer plus length is runtime; the length must be in the type |
| a closure (lambda outside an `api` position) | captures an environment = runtime; an `api`-position procedure type is the thin pointer instead |
| any non-`api` user type | closure rule: the contract must be closed under its own types |
| type parameters declared by the item (`api id<T> :: ...`) | ABI cannot promise all `T` |
| recursive `api` types (`api Expr :: enum { Add(Expr, Expr) }`) | by-value layout would be infinite; recursion needs a pointer = runtime |

Generics are therefore banned on `api` declarations only. `export id<T> :: ...` and
private generic declarations stay legal — this replaces the earlier
"no exported generics" decision and leaves `tests/conformance/{enums,
function_values,generic_enums,receivers}.lt` untouched.

Bodies are unrestricted: an `api` procedure may build `List`s internally, call private
helpers, and use generics; only its signature and any `api` type it names are
constrained.

### Function pointers

Inside an `api` position, `(A, B) -> R` is a thin, environment-free C
function pointer (`Ty::FnPtr`), not a closure:

- Parameters and result are `ApiTy`; the pointer may appear in a field, an
  enum payload, an array, `Option`/`Result`, and an `api` procedure parameter or
  return. A function pointer is a pointer, so recursion through its signature
  is finite (`api Node :: struct { next: () -> Node }` is layout-safe).
- Only a top-level `api` procedure may be used as the value; a lambda is rejected.
  This is the ABI boundary, not a general "functions in records" feature.
- In the default native `api` surface, `FnPtr` is non-null and
  `Option<FnPtr>` is the nullable form. C and Rust both use the null niche:
  `None` is `NULL`, `Some` is the pointer. Both are runtime-free and share one
  ABI shape. `api abi` C ABI v1 does not use a NULL niche;
  `Option<(A, ...) -> R>` is an explicit tagged value like every other ABI
  `Option`.
- Calling convention is the platform C ABI (`extern "C"`, cdecl); no
  `stdcall`/`fastcall`/variadic forms.
- Any type containing a function pointer loses `Eq`, `Ord`, and `Display`; the
  checker rejects those operations statically.
- Both directions work: a consumer may pass a C function into the field, and
  LT may put one of its `api` procedures there (C: the function address; Rust:
  `extern "C"` item; Go: `//export`; managed: the host function value).
- Representation: C `typedef R (*Lt_fp_...)(A, B);`, Rust
  `extern "C" fn(A, B) -> R`, TypeScript/Python/Go the host function value.
  Only C, Rust, C#, and (conditionally) Swift/Kotlin-Native/Dart/Julia/LuaJIT
  can promise the runtime-free C ABI; managed targets are parity-only.

## Emission and naming

| Declaration | Name in output | In surface manifest |
|---|---|---|
| `export api` | stable (`describe`, `Describe`) | yes |
| `api` | stable | yes |
| `export` | mangled: `_lt_<pkg>_<name>` (TS/Py), `Lt_<Pkg><Name>` (Go) | no (ABI-internal) |
| private | mangled as today | no |

"Not reachable" is impossible: in Go an identifier that another generated
package imports must be capitalised, and in TS every module member that another
module imports must be `export`ed. Mangling plus exclusion from the manifest is
the enforceable definition of "not API". Existing runtime hooks (`LtEq`,
`LtCmp`, `LtDisplay`, `__lt_*`) keep their names and stay outside the manifest;
`Lt_` joins that family.

`api` names still go through the existing collision rule (one mapping module;
two different `api` declarations claiming the same target name = compile error),
and may not shadow the runtime namespace (`lt`).

## Consequences

**Fixed-size arrays cross the boundary.** `Item[3]` has a direct host type in
every target, by value where the host has value aggregates: `struct Item
items[3]` (C), `[3]Item` (Go), `readonly Item[]` (TS), `tuple[Item, ...]`
(Python). Managed hosts hand out a heap object here exactly as they already do
for `api struct`, so the split is inherited, not widened. Dimensions are written outermost first, so
`Int[2][4]` is two rows of four. Elements must be `ApiTy`, `N >= 1`, and the
type graph stays acyclic (an array of itself is still infinite by value). The
array is the only collection that can be contract data, because its length is
part of the type; `List`/`Map`/`Set`/`Dict` remain runtime and cannot appear in
an `api` position.

Operations: `xs.len()` and `xs[i]` (an `Option`, like `List` indexing) work;
`push`/`map`/`filter`/`for` do not. `Eq`, `Ord`, and `Display` are structural
and lexicographic; `Display` is `Array(1, 2)`. Variable-length data uses fixed
capacity plus a count (`items: Item[100]`, `len: Int`) or a `Str` JSON payload.

**Stateful APIs use `api handle`.** A host object crosses as an opaque
host-owned value (not a pointer or integer ID): `export api Catalog :: handle`
with `api count :: (c: Catalog) -> Int { ... }`. The handle is consumer-owned;
the host creates, owns, and frees it, and LT never allocates or frees it, cannot
construct it, cannot compare or order it, and cannot display it; types
containing a handle lose `Eq`/`Ord`/`Display`. In the default native `api`
surface, `Option<Handle>` is the nullable form. Current per-target mapping: C
`void *` (`Option<Handle>`: `void *`, `NULL` = `None`); Rust
`*mut core::ffi::c_void` (`Option<*mut core::ffi::c_void>`);
TypeScript `unknown` (`lt.Opt<unknown>`); Python `object` (`_lt.Opt[object]`);
Go `any` (`lt.Variant`). Only C and Rust use the nullable-pointer optimization;
TypeScript, Python, and Go use their tagged `Option` runtime. `api abi` C ABI
v1 never uses a NULL niche for handles; it names them
`lt_abi_<package>_<Name>` and represents `Option<Handle>` as an explicit tagged
value. The manifest stays
`kind: "handle"` with type string `handle(Name)`; C emits no dead `LtEq_*`,
`LtCmp_*`, or `LtDisp_*` helpers for handles or handle-containing types.
Variable-length payloads still use `Str` (JSON) or a fixed capacity plus a count.
`examples/library/catalog.lt` stays an LT-to-LT library and is valid unchanged.

**Go must monomorphise `Option`, `Result`, and user enums** at `api` positions.
Today every one of them emits `lt.Variant` with `Values []any`
([go.rs:1100](../../crates/lt-emit-go/src/go.rs), [go.rs:1205](../../crates/lt-emit-go/src/go.rs), [core.go:15](../../runtimes/go/core.go)).
An `api` position instead needs a concrete struct per instantiation
(`LtOptBook`, `LtResBookStr`, `Shape`), including concrete forms of the builtins
that are currently generic calls (`lt.OptMap[T,U]`, `lt.Ok`, …). TS and Python
already emit host types and need no change.

**`Str` stays primitive** although its operations need helpers (`str.len` is
code points, `slice`, `cmp`): "runtime-free" constrains the types in the
signature, not the symbols the library links.

## Implementation plan

P0 — syntax, checker rules, manifest, failing snapshot (done):

1. `TokenKind::Api`, lexer keyword, `TokenKind::spelling`. Reserve `api`; no
   current source uses it (verified), so no migration.
2. `is_api: bool` beside `is_export` in `StructDecl`, `EnumDecl`, `FnDecl`
   ([ast.rs](../../crates/lt-syntax/src/ast.rs)), then `HirDecl`/`DeclInfo` and
   the IR decls.
3. Parser: `eat(Export)` before `eat(Api)` in `parse_package_item`; `api` on a
   binding or `test` is an error naming the allowed items.
4. Formatter: `export api` in that order, one canonical spelling.
5. Checker pass: collect `api` declarations, propagate "must be api" through
   field and payload types, then reject non-`ApiTy` leaves, generics, and
   recursion (type-graph cycle detection). One error type, one message.
6. Manifest: `api` items with their resolved signature; add a golden snapshot
   under `tests/surface/`, plus positive and negative fixtures under
   `tests/api/` (one collection field, one generic, one recursive, one
   non-api type reference).

P0.5 — fixed-size array (done): `T[N]` parses, resolves to `Ty::Array`, is
validated like any other `ApiTy`, and emits in all five targets with runtime
`Eq`/`Ord`/`Display`, length, and bounds-checked indexing.

P1/P2/P3 — snapshots (done): `crates/lt-cli/tests/api_surface.rs` runs
`lt api` and checks every manifest item against the emitted TS, Python, and Go
modules. The Go assertions also require public signatures and struct fields to
contain no `lt.*` and no `[]any`.

P3 — Go representation (done): every `api struct` is emitted twice —
`BookImpl` (runtime fields: `lt.Variant`, `lt.List`, …) for LT-internal code and
`Book` (plain fields) for consumers, with `LtToBook`/`LtFromBook` at the
boundary. An `api` procedure gets a `ParseImpl` body plus a plain `Parse` wrapper.
`Option`/`Result` instantiations used by an api position get one generated
plain struct (`LtOpt…`, `LtRes…`) in the module that owns the leftmost named
type, so a type used from two packages is still one Go type. User `api enum`s
become a tag plus typed payload fields.

Name mangling (done): `export` without `api` stays reachable for generated code
and LT imports but leaves the contract namespace: `_lt_<package>_<name>` in
TS/Python, `Lt_<Package><Name>` in Go. The manifest never lists these names.

## Deferred

- **`export api import`**: facade packages for the contract.
- **FFI profile**: a stricter subset for consumers that need trivially copyable
  layout (this early design names `Int`/`Bool`; current scalar names are
  fixed-width integers and `Bool`). Separate profile, not the default contract.
  The opt-in `api abi` C ABI v1 refinement is specified in
  [c-abi.md](c-abi.md): export-only v1 with `lt_abi_`-namespaced public C names,
  strict validation wrappers, `lt_ctx` ownership, explicit tags (no NULL niche),
  and no foreign imports, collections across the ABI, or symbol versioning.

## Breaking changes recorded for v2.2

- `api` becomes a reserved word.
- Contract surface no longer follows `export`; existing `export` declarations
  stop being API unless marked `api`.
- Exported generics remain legal; `api` declarations must be monomorphic.
