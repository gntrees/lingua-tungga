# Go Backend

Third target. Status: **v2 — verified**; `go vet` is clean and the full conformance suite
passes in `go test`.

## Representation

| LT | Go |
|---|---|
| `Int` (i64) | `int64` + checked `lt.IntAdd/IntSub/IntMul/IntDiv/IntRem/IntNeg` returning `lt.Variant` Result |
| `Decimal` | `lt.Decimal` (`Lo uint64`, `Hi int64`, `Scale uint8`); `lt.Decimal*` helpers return `lt.Variant` Result |
| `Str` | `string`; code point operations use `lt.StrLen/StrSlice/StrChars/...` |
| `Bytes` | `[]byte`; helpers live in `lt/bytes.go`, with `lt.BytesCopy` for value isolation |
| `Bool` | `bool` |
| `List<T>` | `[]T` (native slice with runtime helpers) |
| `Map<K,V>` | `map[K]V` with sorted-key helpers for comparable primitive keys (`Int`/`Bool`/`Str`); `lt.Map[K,V]` ordered-entry fallback for non-comparable/composite keys |
| `Dict<V>` | `lt.Dict[V]` generated insertion-order wrapper (`Entries` plus exported `Index`) because Go maps do not preserve order |
| `(A) -> R` | `func(A) R`; a lambda becomes a func literal |
| `Value` | prelude enum `value` as `lt.Variant`; `lt.JSONParse/JSONStringify` + `lt.ValueFactory` |
| `Set<T>` | `map[T]struct{}` with sorted helpers for comparable primitive elements (`Int`/`Bool`/`Str`); `lt.Set[T]` ordered-entry fallback for non-comparable/composite elements |
| `Option<T>` / `Result<T,E>` | `lt.Variant` in both `api` and non-`api` positions |
| `enum` | `lt.Variant` with `Type` = enum name, `Package` = declaring package, and constructor `EnumVariant(...)` |
| `struct` | `struct` with exported fields + `NewUser(...)`; `api` and non-`api` use the same type (no `*Impl`/conversion layer) |
| package-level functions | `func Name(...)` for `api`, `func Lt_PkgName(...)` for `export` without `api`, `func name(...)` (camelCase) for private; `api` functions are emitted directly |
| package bindings | `UPPER_SNAKE_CASE` bindings map to exported `MaxAmount` or private `maxAmount` (never `MAXAMOUNT`) |
| `package` | one package directory: `gen/<package>/<package>.go` |
| receiver functions | remain package-level functions; `p.len()` becomes `len(p)` when lowering |
| `Display`/`Eq`/`Ord` | `lt.Disp`, `lt.Eq`, `lt.Cmp` via the `LtDisplay`/`LtEq`/`LtCmp` methods on structs; `lt.Variant` renders its own display from `Type`/`Tag`/`Values`; `[]byte` compares and displays through the bytes helpers |
| `?` | `if __try.Tag == "err"/"none" { return __try }` |
| `to_string()` | `lt.Disp(value)` |
| tagged template | call to a package-level function with `[]string` + `[]T` |
| `match` | `switch __m.Tag { case "Some": ... }` |
| JSX | call to `New<Struct>(...)` |
| `expect.eq` etc. | `lt.ExpectEqual` / `ExpectNotEqual` / `ExpectTrue` / `ExpectFalse` |
| `name :: test` | `func Test<Name>(t *testing.T)` derived from the `snake_case` test identifier, in `<package>_test.go`, **in the same package** |

Tests are emitted as `package <name>` (not `<name>_test`) so that private helpers in that package
remain callable — Go does not export lowercase identifiers to other packages.
Package-level bindings use `MaxAmount` for exported `MAX_AMOUNT`-style names and
`maxAmount` for private ones; host keywords and freed-keyword source names are escaped.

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

Only `api` declarations are the target contract. `export` without `api` keeps
working for LT imports and generated tests but is renamed out of the contract
namespace (`Lt_<Package><Name>`); `lt api` never lists it.

`api` declarations use the same representation as non-`api` declarations:
scalars, arrays, structs with exported fields, and package-level functions with
stable names (`type User struct { … }`, `func Greet(u User) string`). Lists are
native slices (`[]T`); primitive-key maps/sets are native `map[K]V` /
`map[T]struct{}` with sorted helpers; composite/non-comparable keys/elements
use the minimal `lt.Map`/`lt.Set` ordered-entry fallbacks. `Option`/`Result`,
enums with payloads, and insertion-ordered `Dict` use the minimal `lt.Variant`
and `lt.Dict` runtime types; `api` no longer emits the old
`*Impl`/`LtTo*`/`LtFrom*` dual shape. All generated types and functions carry
`LtEq`, `LtCmp`, `LtDisplay`, and `String` as appropriate. API parameters and
results are deep-copied at the boundary with `lt.Copy` (preserving opaque
pointer handles) and package-binding/field reads copy mutable values.

`lt test -t go --usage` calls the public names and prints with `fmt.Println`;
`lt` is imported when the example uses runtime `Option`/`Result` values.
`api` entry points validate host `Str` inputs (`lt.ValidateStr`: valid UTF-8,
no U+0000) and panic on invalid input; `Bytes` has no boundary validation and
accepts arbitrary byte slices.

## Test

```sh
lt test -t go tests/conformance/*.lt --out out/conformance --run
```

`--run` runs `go test ./...`. The `scripts/conformance-go.sh` script also runs
`go vet ./...` and uses the local toolchain at `/mnt/A29EE2F79EE2C341/tools/go` when `go` is not
on `PATH`.

## Limitations

- Enum/`Option`/`Result` payloads are stored as `any`; the emitter inserts type assertions it
  knows from the IR, so type errors still cannot come from an LT program that passed
  typecheck.
- Native `Map`/`Set` values require comparable primitive keys/elements. Composite
  keys/elements use the `lt.Map`/`lt.Set` ordered-entry fallbacks; `Dict` is
  always the generated `lt.Dict` wrapper because Go maps are unordered.
- Struct fields are exported to be idiomatic; immutability is enforced by the LT compiler, not Go.
- Generic parameters are erased from enum types (because enums use `lt.Variant`).
- Collection and string builtins accept both canonical pseudo-package calls (`list.map(xs, …)`, `str.len(s)`) and receiver sugar (`xs.map(…)`, `s.len()`). `Str` values are free of U+0000.

## Formatting

gofmt is context-sensitive (it removes spaces around `+` in call arguments but
keeps them in `return`), so the emitter does not mimic it byte for byte. Go output is formatted by
running `gofmt -w` during packaging; shipped packages must still produce empty `gofmt -l` output.
