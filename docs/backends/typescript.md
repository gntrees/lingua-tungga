# TypeScript Backend

First target, used to validate the IR and semantics. Status: **v2 — verified**;
`tsc --strict` is clean and the full conformance suite passes in `vitest`.

## Representation

| LT | TypeScript |
|---|---|
| `Int` (i64) | `bigint` + checked helpers `lt.intAdd/intSub/intMul/intDiv/intRem/intNeg` returning `Res<bigint, NumError>` |
| `Decimal` | `lt.Decimal` (`bigint` coefficient + scale 0..=28); `lt.decimal*` helpers return `Res<Decimal, NumError>` |
| `Str` | `string`; index/len are counted per code point (`[...s]`) |
| `Bytes` | `Uint8Array`; immutable helpers live in `_lingua_rt/bytes.ts`, with copies at value boundaries |
| `Bool` | `boolean` |
| `List<T>` | `readonly T[]` (native array, branded via `WeakSet` helpers) |
| `Map<K,V>` | native `Map<K,V>` with sorted-key helpers for `Int`/`Bool`/`Str` keys; `lt.LMap<K,V>` ordered-entry fallback for composite/object keys |
| `Dict<V>` | native `Map<string,V>` (insertion order) |
| `(A) -> R` | `(a: A) => R`; a lambda becomes an arrow function |
| `Value` | prelude enum `value`, rendered like a regular enum (including `Decimal(Decimal)`); `json.parse/stringify` in `lt` |
| `Set<T>` | native `Set<T>` with sorted helpers for `Int`/`Bool`/`Str` elements; `lt.LSet<T>` ordered-entry fallback for composite/object elements |
| `Option<T>` | `lt.Opt<T>` = union `{tag:"some"\|"none", values, __lt_meta}` |
| `Result<T,E>` | `lt.Res<T,E>` = union `{tag:"ok"\|"err", …}` |
| `enum` | a single identifier: `export type Enum` + `export const Enum`, variants called as `Enum.Variant(...)`; variant order & display live in the shared `Enum_variant` |
| `struct` | `class` with `readonly` fields, object constructor `{ field: … }`, `__lt_eq`, `__lt_cmp`, `__lt_to_string`; `embed` fields remain regular fields and widens to `users.tableInfo` |
| package-level functions | `export function name(...)` for `api`; `export function _lt_<pkg>_name(...)` for `export` without `api` |
| private functions | `function _name(...)` in `lt build`; the `lt test` tree adds `export` so the separate test files can call it |
| `export` types without `api` | renamed to `_lt_<pkg>_<Name>`; only `api` keeps the stable name |
| package bindings | `export const MAX_AMOUNT: T = …` (uppercase `UPPER_SNAKE_CASE` kept; private: `_MAX_AMOUNT`, not exported by `lt build`) |
| `package` | one module file: `src/<package>.ts` |
| receiver functions | remain module functions; `p.len()` is lowered to `len(p)` |
| `Display` | `lt.disp(value)` (including `Bytes(1, 2)` for `Uint8Array`); native `List(...)` and fixed `Array(...)` are distinguished by the `WeakSet` brand, and branded native maps distinguish sorted `Map(...)` from insertion-ordered `Dict(...)`. The owning package's `to_string` is called by `__lt_to_string`; generated classes, enum values, and `Opt`/`Res` carry `toString()` so `String(value)` matches. A usage example imports `_lingua_contract.ts` (re-exporting `Opt`, `Res`, `Some`, `None`, `Ok`, `Err`) instead of `_lingua_rt` |
| `Eq` / `Ord` | `lt.eq(a, b)` / `lt.cmp(a, b)` |
| `?` on `Result`/`Option` | `const t = …; if (t.tag === "err"/"none") return t;` |
| template | concatenation `+ lt.disp(...)` |
| tagged template | call to a package-level function with `readonly string[]` + `readonly T[]`; values are not `disp`ed |
| `match` | `switch (value.tag)` |
| JSX | `new Struct({ field: …, children: lt.list([...]) })` |
| `expect.eq` etc. | `lt.expectEqual` / `expectNotEqual` / `expectTrue` / `expectFalse` |
| `name :: test` | `it("humanized name", …)` in `tests/<package>.test.ts`; the display label humanises underscores to spaces (`formats_with_currency` → `formats with currency`) and identifiers/functions keep the source identifier |

### Native collections and fallbacks

`List<T>` is a native `readonly T[]`, `Dict<V>` is a native `Map<string,V>`,
and primitive-key `Map`/`Set` values are native `Map`/`Set` values that stay
sorted in storage and through helpers. A `WeakSet` brand records the LT kind
without adding properties to host objects, so `disp`, `eq`, and `cmp` keep the
`List`/`Array` and `Map`/`Dict`/`Set` distinctions after type erasure.
`lt.LMap` and `lt.LSet` are minimal ordered-entry fallbacks used only when the
key/element type is composite or an object (the JS `Map`/`Set` would compare
by identity instead of LT structural `Eq`/`Ord`). API parameters and returned
values are copied recursively on the boundary; value reads from package
bindings and record fields are copied as well.

## Package structure

```
out/ts/
  _lingua_rt/          per-domain runtime modules + index.ts (only used domains emitted)
  package.json
  tsconfig.json        strict, ES2022, noEmit
  src/<package>.ts     one file per LT package
  tests/<package>.test.ts  only from `lt test`
```

Cross-package imports use the namespace `m<id>` (`import * as m1 from "./user"`), so
names never collide. The runtime alias is always `lt`, and a user declaration named `lt` is
mangled to `lt_`.

`lt build` emits `export` only for declarations that carry `export` in the source.
Declarations without it stay module-local: no `import` can name them. `lt test` emits
the same modules with `export` on every declaration, because generated tests live in
`tests/<package>.test.ts` and the language allows tests to call private declarations.
That test tree is an artifact, not the publishable package.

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

`--run` runs `vitest`. `tsconfig.json` includes `tests/**/*.ts`, so `tsc --strict`
also checks the test files.

## Limitations

- Collection and string builtins accept both canonical pseudo-package calls (`list.map(xs, …)`, `str.len(s)`) and receiver sugar (`xs.map(…)`, `s.len()`). `Str` values are free of U+0000.
