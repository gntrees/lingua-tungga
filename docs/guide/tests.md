# Tests

Tests are package items. They are compiled only by `lt test`, never by `lt build`.

```lt
money :: package {
  expect :: use "std"

  formats_with_currency :: test {
    p :: Price(amount: 12.50, currency: "IDR")
    expect.eq(format_price(p), "12.50 IDR")
  }
}
```

- A test has a single `snake_case` identifier name and no string title: `name :: test { ... }`.
- Test names are unique within its package and share the package namespace with all other package items under the casefold + underscore-insensitive collision rule. Tests cannot be listed in an `expose` block and `api` is rejected on tests.
- Target test function names derive from the identifier. The TypeScript `it(...)` display label humanises underscores to spaces (`formats with currency`); identifiers and functions keep the source identifier.
- A test body is a normal statement block. It may call private declarations in the same package.
- Assertions use the `expect` package from `std`; the package must use `expect :: use "std"`. Assertions are valid only inside a test: `expect.eq(a, b)`, `expect.not_equal(a, b)`, `expect.true(x)`, `expect.false(x)`, `expect.contains(haystack, needle)`, and the shape predicates `expect.some(option)`, `expect.none(option)`, `expect.ok(result)`, `expect.err(result)`. Shape-predicate failures include the observed value in a deterministic message.
- There is no mocking, setup, teardown, or parallel execution. Tests must be deterministic and pure.

## Run the tests

```sh
lt test -t ts src/money.lt --out out/test --run
lt test -t py src/money.lt --out out/test --run
lt test -t go src/money.lt --out out/test --run
```

`--run` uses the native runner: `vitest`, `pytest`, `go test`, `cc`, or `cargo test`. Without it, `lt test` only emits the test files. The generated test project includes the target runtime and a manifest, so a single command is enough.

A target is considered conformant only when its entire test suite passes. The repository's conformance flow runs the same `.lt` tests against all five targets.

## Complete example

```lt
{{#include ../../playground/cases/functions/generic.lt}}
```
