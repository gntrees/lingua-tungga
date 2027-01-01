# Go Backend

Third target. Status: **shipped**; `go vet` is the static gate and the full
conformance suite passes in `go test`.

## Representation

| LT | Go |
|---|---|
| `U8`/`U16`/`U32` | `uint8`/`uint16`/`uint32` |
| `U64` | `uint64` |
| `I8`/`I16`/`I32` | `int8`/`int16`/`int32` |
| `I64` | `int64` |
| `I128` | multi-limb `lt.I128` (portable, no `__int128`) |
| `U128` | multi-limb `lt.U128` |
| `Decimal<S,W>` | named monomorphized coefficient type per `(S,W)` backed by `int64` (`W=I64`) or `lt.I128` (`W=I128`); helper functions return `lt.Variant` Result |
| `JsonNumber` | `type JsonNumber string` storing the exact JSON number lexeme |
| `Ascii` | `type Ascii string` |
| `Utf8` | `type Utf8 string`; code-point operations use the `lt/utf8.go` helpers |
| `Utf16` | `type Utf16 []uint16` (unpaired surrogates preserved) |
| `Utf32` | `type Utf32 []rune` |
| `Bytes` | `[]byte`; helpers live in `lt/bytes.go`, with `lt.BytesCopy` for value isolation |
| `Bool` | `bool` |
| `List<T>` | `[]T` (native slice with runtime helpers) |
| `Map<K,V>` | `map[K]V` with sorted-key helpers for comparable primitive keys; `lt.Map[K,V]` ordered-entry fallback for non-comparable/composite keys |
| `Dict<V>` | `lt.Dict[V]` generated insertion-order wrapper (`Entries` plus exported `Index`) because Go maps do not preserve order; keys are `Utf8` |
| `(A) -> R` | `func(A) R`; a lambda becomes a func literal |
| `Value` | enum exported by the `json` package (`json { Value } :: use "std"`) as `lt.Variant` with `Int(I64)`, `Number(JsonNumber)`, and `Str(Utf8)` (the variant name `Str` is historical; its payload is the current `Utf8` type); `lt.JSONParse/JSONStringify` + `lt.ValueFactory` |
| `Set<T>` | `map[T]struct{}` with sorted helpers for comparable primitive elements; `lt.Set[T]` ordered-entry fallback for non-comparable/composite elements |
| `Option<T>` / `Result<T,E>` | `lt.Variant` (or `lt.Opt[T]`/`lt.Res[T,E]` aliases) in both `api` and non-`api` positions |
| `Handle` (`Name :: handle`) | `any` |
| `Option<Handle>` | `lt.Variant` |
| `enum` | `lt.Variant` with `Type` = enum name, `Package` = declaring package, and constructor `EnumVariant(...)` |
| `struct` | `struct` with exported fields + `NewUser(...)`; `api` and non-`api` use the same type (no `*Impl`/conversion layer) |
| package-level functions | `func Name(...)` for `api`, `func Lt_PkgName(...)` for exposed without `api`, `func name(...)` (camelCase) for private; `api` functions are emitted directly with boundary mode wrappers |
| package bindings | `UPPER_SNAKE_CASE` bindings map to exported `MaxAmount` or private `maxAmount` (never `MAXAMOUNT`) |
| `package` | one package directory: `gen/<package>/<package>.go` |
| receiver functions | remain package-level functions; `p.len()` becomes `len(p)` when lowering |
| `Display`/`Eq`/`Ord` | `lt.Disp`, `lt.Eq`, `lt.Cmp` via the `LtDisplay`/`LtEq`/`LtCmp` methods on structs; `lt.Variant` renders its own display from `Type`/`Tag`/`Values`; fixed-width 128-bit and text comparisons use `lt` helpers; `[]byte` compares and displays through the bytes helpers |
| `?` | `if __try.Tag == "err"/"none" { return __try }` |
| `to_string()` | `lt.Disp(value)` returning `Utf8` |
| template | concatenation; result `Utf8` |
| tagged template | call to a package-level function with `[]Utf8`/`[]string` + `[]T` |
| `match` | `switch __m.Tag { case "Some": ... }` |
| JSX | call to `New<Struct>(...)` |
| `expect.eq` etc. | `lt.ExpectEqual` / `ExpectNotEqual` / `ExpectTrue` / `ExpectFalse` |
| `name :: test` | `func Test<Name>(t *testing.T)` derived from the `snake_case` test identifier, in `<package>_test.go`, **in the same package** |

`Handle` is an opaque host-owned value, not a pointer or an integer ID; the host creates,
owns, and frees it. Go uses the tagged `lt.Variant` Option runtime for `Option<Handle>`,
not the nullable-pointer optimization; types containing a handle lose `Eq`/`Ord`/`Display`.

`api(convert)`/`api(trap)` are per-procedure boundary modes, defaulting to `lt.toml`
`[api] boundary = "convert"`. Convert mode truncates fractions toward zero and wraps low
bits for fixed widths (NaN/±Infinity trap), replaces unpaired surrogates with U+FFFD for
`Utf8`/`Utf32`, preserves them for `Utf16`, maps out-of-range `Ascii` code points to `?`,
and wraps out-of-`W` `Decimal` coefficients to low bits; `trap` replaces those lossy cases
with a trap. Cross-domain conversions such as `string`/`Utf8` to `Bytes`, `Utf8` to
`JsonNumber`, or `Utf8` to `Decimal` remain explicit functions.

Tests are emitted as `package <name>` (not `<name>_test`) so that private helpers in that
package remain callable — Go does not export lowercase identifiers to other packages.
Package-level bindings use `MaxAmount` for exported `MAX_AMOUNT`-style names and `maxAmount`
for private ones; host keywords and freed-keyword source names are escaped.

## Package structure

```
out/go/
  go.mod                    module linguatungga, go 1.22
  lt/                       per-domain runtime files (only used domains emitted)
  gen/<package>/<package>.go        one directory per LT package
  gen/<package>/<package>_test.go   only from `lt test`
```

Cross-package imports use the module path: `import m1 "linguatungga/gen/user"`.

## Contract names (`api`)

Only `api` declarations are the target contract. An exposed declaration without `api` keeps
working for LT imports and generated tests but is renamed out of the contract namespace
(`Lt_<Package><Name>`); `lt api` never lists it.

`api` declarations use the same representation as non-`api` declarations: scalars, arrays,
structs with exported fields, and package-level functions with stable names (`type User
struct { … }`, `func Greet(u User) Utf8`). Lists are native slices (`[]T`); primitive-key
maps/sets are native `map[K]V` / `map[T]struct{}` with sorted helpers;
composite/non-comparable keys/elements use the minimal `lt.Map`/`lt.Set` ordered-entry
fallbacks. `Option`/`Result`, enums with payloads, and insertion-ordered `Dict` use the
minimal `lt.Variant` and `lt.Dict` runtime types; `api` no longer emits the old
`*Impl`/`LtTo*`/`LtFrom*` dual shape. All generated types and functions carry `LtEq`,
`LtCmp`, `LtDisplay`, and `String` as appropriate. API parameters and results are deep-copied
at the boundary with `lt.Copy` (preserving opaque handles) and package-binding/field
reads copy mutable values. `api` parameters are validated/converted according to the
procedure's `convert`/`trap` mode; return values are valid by construction.

`lt test -t go --usage` calls the public names and prints with `fmt.Println`; `lt` is
imported when the example uses runtime `Option`/`Result` values.

## Test

```sh
lt test -t go tests/conformance/*.lt --out out/conformance --run
```

`--run` runs `go test ./...`. The `scripts/conformance-go.sh` script also runs `go vet
./...` and uses the local toolchain at `/mnt/A29EE2F79EE2C341/tools/go` when `go` is not on
`PATH`.

## Limitations

- Enum/`Option`/`Result` payloads are stored as `any`; the emitter inserts type assertions it knows from the IR, so type errors still cannot come from an LT program that passed typecheck.
- Native `Map`/`Set` values require comparable primitive keys/elements. Composite keys/elements use the `lt.Map`/`lt.Set` ordered-entry fallbacks; `Dict` is always the generated `lt.Dict` wrapper because Go maps are unordered.
- Struct fields are exported to be idiomatic; immutability is enforced by the LT compiler, not Go.
- Generic parameters are erased from enum types (because enums use `lt.Variant`).
- `I128`/`U128` use the portable `lt.I128`/`lt.U128` multi-limb runtime; there is no `__int128` requirement.
- Collection and text functions accept both canonical package-qualified calls (`list.map(xs, …)`, `utf8.len(s)`) and receiver sugar (`xs.map(…)`, `s.len()`); both require importing the home package from `std`. The legacy `Str` type was removed in 0.17.0 and replaced by `Ascii`/`Utf8`/`Utf16`/`Utf32`/`Bytes`.

## Formatting

gofmt is context-sensitive (it removes spaces around `+` in call arguments but keeps them
in `return`), so the emitter does not mimic it byte for byte. Go output is formatted by
running `gofmt -w` during packaging; shipped packages must still produce empty `gofmt -l`
output.
