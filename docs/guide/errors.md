# Errors: Option, Result, and `?`

Lingua Tungga has no exceptions. Expected failure is a value: `Option<T>` for absence and `Result<T, E>` for a reason.

## Option

```lt
export fn find(c: Catalog, title: Str) -> Option<Book> {
  c.books.filter(fn(b) => b.title == title).get(0)
}
```

`Option` methods: `is_some()`, `is_none()`, `unwrap_or(default)`, `map(fn)`, `and_then(fn)`.

There is no `option.unwrap`; handle `None` with `match`, `?`, or `unwrap_or`.

## Result

```lt
export fn parse(text: Str) -> Result<Int, Str> {
  match text.parse_int() {
    Some(value) => Ok(value)
    None => Err("not a number")
  }
}
```

`Result` methods: `is_ok()`, `is_err()`, `unwrap_or(default)`, `map(fn)`, `map_err(fn)`, `and_then(fn)`.

There is no `result.unwrap`; handle `Err` with `match`, `?`, or `unwrap_or`.

## Numeric errors

Checked arithmetic returns `Result<T, NumError>`. `NumError` is a built-in enum with no
payload and no message function:

```lt
enum NumError {
  DivisionByZero
  Overflow
  ScaleOverflow
  NonTerminating
  InvalidScale
}
```

`Int` overflow, division or remainder by zero, and `Decimal` overflow, scale overflow,
non-terminating division, or invalid rounding scale become `Err(...)`; no operation wraps,
rounds silently, or traps. `Display` for `NumError` is deterministic structural data.

Numeric operators accept `T` or `Result<T, NumError>` operands. Operands evaluate left to
right; the first `Err` operand is returned directly, otherwise operands are unwrapped and
the operation is computed. This expression-level auto-propagation does not extend to user
functions or other error types. Explicit rounding functions (`decimal.round`,
`decimal.add_round`, `sub_round`, `mul_round`, `div_round`) also auto-propagate numeric
`Result` arguments.

Comparisons `== != < <= > >=` always return `Bool` and accept plain values only; handle a
`Result` operand with `?` or `match` first.

## The `?` operator

`expr?` unwraps `Ok`/`Some` and returns the `Err`/`None` from the enclosing function.

```lt
export fn double(text: Str) -> Result<Int, Str> {
  let value = parse(text)?
  match value * 2 {
    Ok(doubled) => Ok(doubled)
    Err(_) => Err("overflow")
  }
}
```

Rules:

- `?` on `Option<T>` requires a function returning `Option<U>`.
- `?` on `Result<T, E>` requires a function returning `Result<U, E>`.
- `Option` and `Result` cannot be mixed in one function.
- Inside a lambda, `?` returns from the lambda. The lambda's result type must be the matching `Option`/`Result`; `fn(x) => Some(x?)` is valid, while `fn(x) => x?` is a type error because the lambda must return `Option`.
- Every `match` must be exhaustive through nested patterns; a non-exhaustive `match` is
a compile error, never a runtime trap.

## Traps

LT-level operations have no traps. Arithmetic failures are `Result` values, partial lookups
return `Option`, and missing `match` arms are compile errors. Traps that remain are host
failures outside language semantics, using the host's native mechanism and never used as
normal flow:

- invalid values at the `api` boundary (for example invalid UTF-8 or U+0000 in `Str`, or an
  invalid host `Decimal` with scale > 28 or a malformed coefficient);
- unbounded recursion (stack overflow; the host stack limit is not part of the contract);
- out-of-memory;
- test-runner `expect.*` assertion failures.

Out-of-bounds indexing does **not** trap: `xs[i]`, `m[k]`, `d["k"]`, and `s[i]` return `None`.

## What stays in the host

IO, async, concurrency, and HTTP are outside the language. A package returns values; the host decides what to do with them.

## Complete example

```lt
{{#include ../../playground/cases/result/question.lt}}
```
