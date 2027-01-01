# Errors: Option, Result, and `?`

Lingua Tungga has no exceptions. Expected failure is a value: `Option<T>` for absence and `Result<T, E>` for a reason.

## Option

```lt
catalog :: package {
  list { List } :: use "std"

  find :: (c: Catalog, title: Utf8) -> Option<Book> {
    c.books.filter((b) => b.title == title).get(0)
  }

  expose { find }
}
```

`Option` and its constructors are core. The helper functions `option.is_some`, `option.is_none`,
`option.unwrap_or`, `option.map`, `option.and_then`, `option.ok_or`, `option.filter`, and
`option.or_else` (and their receiver sugar `o.is_some()` etc.) require
`option :: use "std"`. `or_else` takes a lazy `() -> Option<T>` fallback; `ok_or` takes
an eager error value and returns a `Result`.

There is no `option.unwrap`; handle `None` with `match`, `?`, or `unwrap_or`.

## Result

```lt
numbers :: package {
  utf8 :: use "std"

  parse :: (text: Utf8) -> Result<I64, Utf8> {
    match utf8.parse_int(text) {
      Some(value) => Ok(value)
      None => Err("not a number")
    }
  }

  expose { parse }
}
```

`Result` and its constructors are core. The helper functions `result.is_ok`, `result.is_err`,
`result.unwrap_or`, `result.map`, `result.map_err`, `result.and_then`, `result.or_else`,
and `result.unwrap_or_else` (and their receiver sugar) require `result :: use "std"`.
`or_else` and `unwrap_or_else` take closures so the fallback is evaluated only on `Err`.

There is no `result.unwrap`; handle `Err` with `match`, `?`, or `unwrap_or`.

## Numeric errors

Checked arithmetic returns `Result<T, NumError>`. `NumError` is a core enum with no
payload and no message function:

```lt
NumError :: enum {
  DivisionByZero
  Overflow
  ScaleOverflow
  NonTerminating
}
```

Fixed-width integer overflow, division or remainder by zero, and `Decimal<S, W>` overflow,
scale overflow, or non-terminating division become `Err(...)`; no operation wraps, rounds
silently, or traps. Invalid scales/widths are compile errors because they are part of the
`Decimal<S, W>` type. `Display` for `NumError` is deterministic structural data.

Numeric operators accept `T` or `Result<T, NumError>` operands. Operands evaluate left to
right; the first `Err` operand is returned directly, otherwise operands are unwrapped and
the operation is computed. This expression-level auto-propagation does not extend to user
functions or other error types. Explicit rounding functions (`decimal.round`,
`decimal.add_round`, `sub_round`, `mul_round`, `div_round`, after using `decimal`
from `std`) also auto-propagate numeric `Result` arguments.

Comparisons `== != < <= > >=` return `Bool` for plain operands and auto-propagate a
numeric `Result<T, NumError>` operand exactly like arithmetic: operands evaluate left to
right, the first `Err` is returned, and a successful comparison yields
`Result<Bool, NumError>`. Other `Result` error types must be handled with `?` or `match`.
`&&`, `||`, `!`, and `if` conditions remain `Bool`, so consume a propagated comparison
with `?` or `match`.

## The `?` operator

`expr?` unwraps `Ok`/`Some` and returns the `Err`/`None` from the enclosing procedure.

```lt
numbers :: package {
  double :: (text: Utf8) -> Result<I64, Utf8> {
    value :: parse(text)?
    match value * 2 {
      Ok(doubled) => Ok(doubled)
      Err(_) => Err("overflow")
    }
  }

  expose { double }
}
```

Rules:

- `?` on `Option<T>` requires a procedure returning `Option<U>`.
- `?` on `Result<T, E>` requires a procedure returning `Result<U, E>`.
- `Option` and `Result` cannot be mixed in one procedure.
- Inside a lambda, `?` returns from the lambda. The lambda's result type must be the matching `Option`/`Result`; `(x) => Some(x?)` is valid, while `(x) => x?` is a type error because the lambda must return `Option`.
- Every `match` must be exhaustive through nested patterns; a non-exhaustive `match` is
a compile error, never a runtime trap.

## Traps

LT-level operations have no traps. Arithmetic failures are `Result` values, partial lookups
return `Option`, and missing `match` arms are compile errors. Traps that remain are host
failures outside language semantics, using the host's native mechanism and never used as
normal flow:

- losses under `api(trap)`, or non-convertible boundary inputs under `api(convert)` (for
  example NaN/Infinity for fixed-width numbers or cross-domain values); default
  `api(convert)` lossy conversions are documented in the specification and are not traps;
- unbounded recursion (stack overflow; the host stack limit is not part of the contract);
- out-of-memory;
- FFI misuse;
- test-runner `expect.*` assertion failures.

Out-of-bounds indexing does **not** trap: `xs[i]`, `m[k]`, `d["k"]`, and `s[i]` return `None`.

## What stays in the host

IO, async, concurrency, and HTTP are outside the language. A package returns values; the host decides what to do with them.

## Complete example

```lt
{{#include ../../playground/cases/result/question.lt}}
```
