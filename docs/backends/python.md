# Python Backend

Second target. Status: **shipped**; `mypy --strict` is the static gate and the full
conformance suite passes in `pytest`.

## Representation

| LT | Python |
|---|---|
| `U8`/`U16`/`U32` | `int` + mask helper |
| `U64` | `int` + mask 64 |
| `I8`/`I16`/`I32` | `int` + sign helper |
| `I64` | `int` + mask/sign 64 |
| `I128` | `int` + mask/sign 128 |
| `U128` | `int` + mask 128 |
| `Decimal<S,W>` | `int` coefficient native; `S/W` compile-time; `_lt.decimal_*` return `Res[int, NumError]` |
| `JsonNumber` | `NewType("JsonNumber", str)` storing the exact lexeme |
| `Ascii` | `str` native in `api` |
| `Utf8` | `str` native in `api` (code-point sequence) |
| `Utf16` | `_lt.Utf16` wrapper over UTF-16 code units (unpaired surrogates preserved) |
| `Utf32` | `str` native (code points, valid scalar values at boundaries) |
| `Bytes` | `bytes`; helpers live in `lt_runtime/bytes.py` |
| `Bool` | `bool` |
| `List<T>` | native `list[T]` (copy-on-boundary for LT immutability) |
| `Map<K,V>` | native `dict[K,V]` with sorted-key helpers for hashable primitive keys; `_lt.LMap[K,V]` ordered-entry fallback for composite/unhashable keys |
| `Dict<V>` | native `dict[str,V]` (`Utf8` keys, insertion order) |
| `(A) -> R` | `Callable[[A], R]`; a lambda becomes a nested `def` |
| `Value` | enum exported by the `json` package (`json { Value } :: import "std"`) with `Int(I64)`, `Number(JsonNumber)`, and `Str(Utf8)` (the variant name `Str` is historical; its payload is the current `Utf8` type); `_lt.json_parse/json_stringify` |
| `Set<T>` | native `set[T]` with sorted helpers for hashable primitive elements; `_lt.LSet[T]` ordered-entry fallback for composite/unhashable elements |
| `Option<T>` | `_lt.Opt` (`tag` = `"some"`/`"none"`, `values` tuple) |
| `Result<T,E>` | `_lt.Res` (`tag` = `"ok"`/`"err"`) |
| `Handle` (`Name :: handle`) | `object` |
| `Option<Handle>` | `_lt.Opt[object]` |
| `enum` | `@dataclass(frozen=True)` with `tag`/`values`/`order`; variants are `Shape.circle(...)` (`@staticmethod`) and `Shape.Point` (`ClassVar`); display via `to_display` |
| `struct` | `@dataclass(frozen=True)`; fields become named constructor parameters, plus `lt_cmp` and `to_display`; `embed` fields remain regular fields and widens to `users.table_info` |
| package-level functions | `def name(...)` for `api`; `def _lt_<pkg>_name(...)` for `export` without `api`; `def _name(...)` for private |
| `api` boundary mode | `api(convert)` / `api(trap)` wrappers around exported parameters; default from `lt.toml` `[api] boundary` |
| package bindings | `MAX_AMOUNT = …` / `_MAX_AMOUNT = …` (uppercase `UPPER_SNAKE_CASE` preserved; not converted with `snake()`) |
| `package` | one module: `gen/<package>.py` |
| receiver functions | remain module functions; `p.len()` becomes `len(p)` when lowering |
| `Display` | `_lt.disp(value)` / type-directed `_lt.disp_desc` (including `Bytes(1, 2)` for `bytes`, fixed-scale `Decimal`, insertion-ordered `Dict(...)`, sorted `Map(...)`/`Set(...)`, and `List(...)` versus `Array(...)`). Text display uses `Utf8`. `to_display` calls the package's `to_string` when present, generated classes and `Opt`/`Res` define `__str__` so `print(value)` matches. A usage example imports `lt_runtime.contract` (re-exporting `Opt`, `Res`, `some`, `none`, `ok`, `err`) instead of `lt_runtime` directly, and omits `from __future__ import annotations` because it only annotates names imported above; generated modules keep the future import for self-referential annotations |
| `Eq` / `Ord` | `_lt.eq`, `@dataclass` `__eq__`, `_lt.cmp`; fixed-width values compare at their width semantics |
| `?` | `if t.tag == "err"/"none": return t` |
| template | concatenation `+ _lt.disp(...)`; result `Utf8` (`str` native) |
| tagged template | call to a package-level function with `list[str]` + `list[T]`; generic enum type arguments are erased to `Any` |
| `match` | `if/elif` chain on `value.tag` |
| JSX | constructor call with keyword arguments |
| `expect.eq` etc. | `_lt.expect_equal` / `expect_not_equal` / `expect_true` / `expect_false` |
| `name :: test` | `def test_<name>() -> None` in `tests/test_<package>.py`, derived from the `snake_case` test identifier |

`Handle` is an opaque host-owned value, not a pointer or an integer ID; the host creates,
owns, and frees it. Python uses the tagged `Option` runtime (`_lt.Opt[object]`) for
`Option<Handle>`, not the nullable-pointer optimization; types containing a handle lose
`Eq`/`Ord`/`Display`.

`Python int` is unbounded, so fixed-width helpers mask/sign-check operations to the declared
width; there are no implicit conversions between widths. `Decimal<S,W>` is an `int`
coefficient on the host, and boundary `convert` wraps the coefficient to the low `W` bits;
`trap` traps instead. Other boundary conversion rules match the plan: fixed widths truncate
fractions toward zero and wrap low bits (NaN/±Infinity trap), `Utf8`/`Utf32` replace lone
surrogates with U+FFFD, `Ascii` maps out-of-range code points/surrogates to `?`, and `Utf16`
preserves surrogates. Python `Utf16` needs a wrapper because Python `str` is a code-point
sequence, not UTF-16 code units.

**Builtin shadowing:** a package that declares a function named `int`/`str`/`list`/… makes
primitive annotations in that module written as `builtins.int` so `mypy --strict` stays
valid.

### Native collections and fallbacks

`List<T>` is a native `list`, `Dict<V>` is a native `dict`, and primitive-key `Map`/`Set`
values are native `dict`/`set` with sorted-key/element helpers. Native `Map` storage is
rebuilt in sorted key order, `Dict` preserves insertion order, and native `Set` uses sorted
helpers. `_lt.LMap` and `_lt.LSet` are minimal ordered-entry fallbacks used only for
composite or unhashable keys/elements where Python's hash/equality would not match LT
structural `Eq`/`Ord`. Display and equality use generated type descriptors (`_lt.disp_desc`,
`_lt.copy_desc`) so nested `Dict`/`Map`/`List`/array kinds stay distinct after type
erasure. API parameters and results are recursively copied at the boundary, and
package-binding/field reads copy mutable values.

## Package structure

```
out/py/
  lt_runtime/          per-domain runtime package (only used domains emitted)
  pyproject.toml          # pytest: pythonpath=["."], testpaths=["tests"]
  gen/__init__.py
  gen/<package>.py        # one module per LT package
  gen/<dir>/__init__.py   # for packages in subdirectories
  tests/test_<package>.py # only from `lt test`
```

Cross-package imports: `import gen.models.user as m1`; cross-module references use that
alias. Private helpers can still be called by tests through `m1._helper`. Package-level
bindings keep `UPPER_SNAKE_CASE` (`MAX_AMOUNT`), not `snake()`; identifiers named after host
keywords or freed-keyword source names such as `self` are escaped so they do not collide
with Python keywords or `self`.

## Test

```sh
lt test -t py tests/conformance/*.lt --out out/conformance --run
```

`--run` runs `python3 -m pytest -q`. The `scripts/conformance-py.sh` script creates a
virtualenv if none exists, runs `mypy --strict .`, then `pytest`; dependencies are
installed only if they are not already available.

## Limitations

- Generic type parameters are erased in Python (duck typing); generic structs/enums become regular classes.
- Fixed-width integers are represented by `int`; masking/sign application happens on emitted operations and at `api` boundaries.
- `Utf8`/`Ascii`/`Utf32` use `str` native in `api`; `Utf16` uses a wrapper because Python `str` cannot preserve unpaired UTF-16 code units.
- Collection and text functions accept both canonical package-qualified calls (`list.map(xs, …)`, `utf8.len(s)`) and receiver sugar (`xs.map(…)`, `s.len()`); both require importing the home package from `std`. The legacy `Str` type was removed in 0.17.0 and replaced by `Ascii`/`Utf8`/`Utf16`/`Utf32`/`Bytes`.
