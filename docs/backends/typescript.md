# TypeScript Backend

First target, used to validate the IR and semantics. Status: **shipped**;
`tsc --strict` is the static gate and the full conformance suite runs in `vitest`.

## Representation

| LT | TypeScript |
|---|---|
| `U8`/`U16`/`U32` | `number` + mask helper (`& 0xff`, `& 0xffff`, unsigned mask for 32-bit) |
| `U64` | `bigint` + `asUintN(64)` helper |
| `I8`/`I16`/`I32` | `number` + sign helper |
| `I64` | `bigint` + `asIntN(64)` helper |
| `I128` | `bigint` + `asIntN(128)` helper |
| `U128` | `bigint` + `asUintN(128)` helper |
| `Decimal<S,W>` | `bigint` coefficient native; `S/W` compile-time; checked helpers return `Res<bigint, NumError>` |
| `JsonNumber` | branded `string` storing the exact JSON number lexeme |
| `Ascii` | `string` native in `api`; invariant enforced at conversion/boundary |
| `Utf8` | `string` native in `api`; valid UTF-8 scalar text |
| `Utf16` | `string` (JavaScript UTF-16 code units; unpaired surrogates preserved) |
| `Utf32` | `string` native; valid Unicode scalar values at boundaries |
| `Bytes` | `Uint8Array`; immutable helpers live in `_lingua_rt/bytes.ts`, with copies at value boundaries |
| `Bool` | `boolean` |
| `List<T>` | `readonly T[]` (native array, branded via `WeakSet` helpers) |
| `Map<K,V>` | native `Map<K,V>` with sorted-key helpers for primitive keys; `lt.LMap<K,V>` ordered-entry fallback for composite/object keys |
| `Dict<V>` | native `Map<string,V>` (`Utf8` keys, insertion order) |
| `(A) -> R` | `(a: A) => R`; a lambda becomes an arrow function |
| `Value` | enum exported by the `json` package (`json { Value } :: use "std"`), rendered like a regular enum with `Int(I64)`, `Number(JsonNumber)`, and `Str(Utf8)` (the variant name `Str` is historical; its payload is the current `Utf8` type); `json.parse/stringify` in `lt` |
| `Set<T>` | native `Set<T>` with sorted helpers for primitive elements; `lt.LSet<T>` ordered-entry fallback for composite/object elements |
| `Option<T>` | `lt.Opt<T>` = union `{tag:"some"\|"none", values, __lt_meta}` |
| `Result<T,E>` | `lt.Res<T,E>` = union `{tag:"ok"\|"err", …}` |
| `Handle` (`Name :: handle`) | `unknown` |
| `Option<Handle>` | `lt.Opt<unknown>` |
| `enum` | a single identifier: `export type Enum` + `export const Enum`, variants called as `Enum.Variant(...)`; variant order & display live in the shared `Enum_variant` |
| `struct` | `class` with `readonly` fields, object constructor `{ field: … }`, `__lt_eq`, `__lt_cmp`, `__lt_to_string`; `embed` fields remain regular fields and widens to `users.tableInfo` |
| package-level functions | `export function name(...)` for `api`; `export function _lt_<pkg>_name(...)` for exposed without `api` |
| private functions | `function _name(...)` in `lt build`; the `lt test` tree adds `export` so the separate test files can call it |
| exposed types without `api` | renamed to `_lt_<pkg>_<Name>`; only `api` keeps the stable name |
| `api` boundary mode | `api(convert)` / `api(trap)` wrappers around exported parameters; default from `lt.toml` `[api] boundary` |
| package bindings | `export const MAX_AMOUNT: T = …` (uppercase `UPPER_SNAKE_CASE` kept; private: `_MAX_AMOUNT`, not exported by `lt build`) |
| `package` | one module file: `src/<package>.ts` |
| receiver functions | remain module functions; `p.len()` is lowered to `len(p)` |
| `Display` | `lt.disp(value)` (including `Bytes(1, 2)` for `Uint8Array` and fixed-scale `Decimal` rendering); native `List(...)` and fixed `Array(...)` are distinguished by the `WeakSet` brand, and branded native maps distinguish sorted `Map(...)` from insertion-ordered `Dict(...)`. Text display uses `Utf8`. The owning package's `to_string` is called by `__lt_to_string`; generated classes, enum values, and `Opt`/`Res` carry `toString()` so `String(value)` matches. A usage example imports `_lingua_contract.ts` (re-exporting `Opt`, `Res`, `Some`, `None`, `Ok`, `Err`) instead of `_lingua_rt` |
| `Eq` / `Ord` | `lt.eq(a, b)` / `lt.cmp(a, b)`; fixed-width values compare through their width semantics, `Decimal<S,W>` compares coefficients |
| `?` on `Result`/`Option` | `const t = …; if (t.tag === "err"/"none") return t;` |
| template | concatenation `+ lt.disp(...)`; result `Utf8` (`string` native) |
| tagged template | call to a package-level function with `readonly string[]` + `readonly T[]`; values are not `disp`ed |
| `match` | `switch (value.tag)` |
| JSX | `new Struct({ field: …, children: lt.list([...]) })` |
| `expect.eq` etc. | `lt.expectEqual` / `expectNotEqual` / `expectTrue` / `expectFalse` |
| `name :: test` | `it("humanized name", …)` in `tests/<package>.test.ts`; the display label humanises underscores to spaces (`formats_with_currency` → `formats with currency`) and identifiers/functions keep the source identifier |

`Handle` is an opaque host-owned value, not a pointer or an integer ID; the host creates,
owns, and frees it. TypeScript uses the tagged `Option` runtime (`lt.Opt<unknown>`) for
`Option<Handle>`, not the nullable-pointer optimization; types containing a handle lose
`Eq`/`Ord`/`Display`.

`number` is used only for widths up to 32 bits and `bigint` for 64/128-bit widths; there is
no automatic `number` ↔ `bigint` conversion at the `api` boundary. `Decimal<S,W>` uses a
`bigint` coefficient, so the boundary receives a coefficient integer, never a floating-point
scale. Boundary conversions follow `api(convert)`/`api(trap)`: default `convert` truncates
fractions toward zero and wraps low bits for fixed integers (NaN/±Infinity trap), replaces
unpaired surrogates in `Utf8` with U+FFFD (`Utf32` likewise; `Utf16` preserves them), maps
out-of-range `Ascii` code points/surrogates to `?`, and wraps out-of-`W` `Decimal`
coefficients to low bits; `trap` mode traps on each lossy case.

### Native collections and fallbacks

`List<T>` is a native `readonly T[]`, `Dict<V>` is a native `Map<string,V>`, and
primitive-key `Map`/`Set` values are native `Map`/`Set` values that stay sorted in storage
and through helpers. A `WeakSet` brand records the LT kind without adding properties to host
objects, so `disp`, `eq`, and `cmp` keep the `List`/`Array` and `Map`/`Dict`/`Set`
distinctions after type erasure. `lt.LMap` and `lt.LSet` are minimal ordered-entry fallbacks
used only when the key/element type is composite or an object (the JS `Map`/`Set` would
compare by identity instead of LT structural `Eq`/`Ord`). API parameters and returned
values are copied recursively on the boundary; value reads from package bindings and record
fields are copied as well.

## Package structure

```
out/ts/
  _lingua_rt/          per-domain runtime modules + index.ts (only used domains emitted)
  package.json
  tsconfig.json        strict, ES2022, noEmit
  src/<package>.ts     one file per LT package
  tests/<package>.test.ts  only from `lt test`
```

Cross-package imports use the namespace `m<id>` (`import * as m1 from "./user"`), so names
never collide. The runtime alias is always `lt`, and a user declaration named `lt` is
mangled to `lt_`.

`lt build` emits host `export` for `api` declarations and declarations listed in the
package's trailing `expose` block. Other declarations stay module-local: no other LT
package can name them. `lt test` emits the same modules with host `export` on every
declaration, because generated tests live in `tests/<package>.test.ts` and the language
allows tests to call private declarations. That test tree is an artifact, not the
publishable package.

## Naming

- fields, functions, parameters, local variables: `snake_case` → `camelCase`
- package-level bindings: keep `UPPER_SNAKE_CASE` (`MAX_AMOUNT`); private bindings get the `_` prefix
- private functions/bindings: `_` prefix (`_doubleTwice`)
- structs, enums, variants, type parameters: keep `PascalCase`
- TypeScript keywords and freed-keyword source names that the host reserves get a `_` suffix
- test names derive from the `snake_case` identifier; the `it(...)` display label humanises underscores to spaces and identifiers/functions keep the source identifier

## Test

```sh
lt test -t ts tests/conformance/*.lt --out out/conformance --run
```

`--run` runs `vitest`. `tsconfig.json` includes `tests/**/*.ts`, so `tsc --strict` also
checks the test files.

## Limitations

- Collection and text functions accept both canonical package-qualified calls (`list.map(xs, …)`, `utf8.len(s)`) and receiver sugar (`xs.map(…)`, `s.len()`); both require importing the home package from `std`. The legacy `Str` type was removed in 0.17.0 and replaced by `Ascii`/`Utf8`/`Utf16`/`Utf32`/`Bytes`. `Utf8` is a native `string` on this target, so UTF-8 validity is enforced at explicit conversions and `api` boundaries rather than stored in the runtime representation.
- TypeScript `string` is UTF-16 natively; `Utf16` can carry unpaired surrogates, while `Utf8` conversions reject them explicitly.
