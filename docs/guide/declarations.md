# Declarations

Every package item is name-first with `::`:

```lt
[export] [api] Name [<Generics>] :: <struct|enum|handle|binding|procedure|test|import>
```

`export` and `api` are prefix modifiers in that canonical order. Types (`struct`,
`enum`, `handle`, enum variants), type parameters, and import type aliases use
`PascalCase`; functions, fields, parameters, locals, and import value aliases
use `snake_case`; package-level bindings use `UPPER_SNAKE_CASE`.

## Contract surface (`api`)

`api` marks the declarations that generated target code exposes as its stable
contract. It is independent of `export`:

```lt
export api parse :: (s: Utf8) -> Option<Book>  // contract + importable from LT
api encode :: (b: Book) -> Utf8                // contract, LT-private
export helper :: (b: Book) -> I64              // LT-only, not contract
scratch :: () {}                               // private to the package
```

- `api` applies to `struct`, `enum`, `handle`, and procedures. `api` bindings,
  `api` tests, and `api` imports do not exist. Tests reject `export` and `api`.
  Procedures may write `api(convert)` or `api(trap)` to set the parameter boundary
  mode; bare `api` uses the `[api] boundary` default from `lt.toml`.
- `api` is the public target-native surface. Its signatures may use built-ins,
  collections, fixed arrays, generics, function values, `api handle`, and
  other `api`-marked types; every named user type in a signature, field, or
  payload must itself be declared `api` (explicit closure).
- Recursive `api` type graphs remain rejected by the checker, except through a
  function pointer signature where the pointer breaks the by-value cycle. A
  target that cannot represent a construct (for example a generic `api`
  declaration in C) reports a target-specific diagnostic instead of silently
  dropping it.
- `export` without `api` remains visible to other LT packages, but target code
  renames it out of the contract namespace. Run `lt api <entry>` to print the
  canonical manifest of `api` declarations.

## Structs

```lt
export User :: struct {
  name: Utf8
  age: I64
  address: Address?
}
```

- Fields are immutable. There are no private fields; construction across packages must be able to fill every field.
- Construction uses named arguments and requires every field: `User(name: "Ada", age: 36, address: None)`. Order is free.
- There is no constructor, inheritance, `override`, or `abstract`.
- An empty struct is valid and useful as a marker: `export Unit :: struct {}`.
- Generics attach to the name: `export Box<T> :: struct { value: T }`.
- At most one field may be `embed`; see [Types](types.md#widening-with-embed).

## Handles

An opaque host-owned value is declared with `api`:

```lt
export api Store :: handle
```

It has no fields and no constructor; LT never allocates or frees it.
`Option<Store>` is the nullable form, and `Store` cannot be compared, ordered,
or displayed.

## Enums

```lt
export Role :: enum {
  Admin
  Member(I64)
  Guest
}
```

- A variant may have no payload or one or more payload types.
- An enum without payloads is a typed constant.
- Enums have no fields. Behavior lives in package-level functions that take the enum as a parameter; receiver sugar works (`role.label()` ≡ `label(role)`).
- Variants are referenced as `Role.Member(3)`, or with a qualifier from another package (`models.Role.Member(3)`).

## Procedures and receivers

Named procedures use the same `(...) -> Ret { ... }` form as procedure types;
there is no `fn` keyword. `-> Ret` is optional for `Unit`/no result.

```lt
export add :: (c: Catalog, b: Book) -> Catalog {
  Catalog(books: c.books.push(b))
}

// c.add(b) is add(c, b)

export empty :: () -> Catalog { Catalog(books: []) }
```

A receiver procedure is an ordinary procedure whose **first parameter** has a
struct or enum type. There is no `self` keyword and no marker. (The names
`fn`, `let`, `mut`, `as`, `class`, `pub`, `static`, and `self` are ordinary
identifiers now, not reserved words.)

Rules:

- The sugar `value.f(args)` applies only when a procedure `f` exists in the package where the value's type is declared. There is no dynamic dispatch.
- A receiver procedure must live in the same package as its receiver type.
- Overloading is allowed only when the receiver type differs. Overloading by name or arity is forbidden.
- Parameters have nominal or primitive types. No varargs and no default values.
- A procedure whose parameters are not struct-typed is an ordinary procedure: call `empty()`, not `catalog.empty()`.

## Package-level bindings

```lt
money :: package {
  export DEFAULT_CURRENCY :: "IDR"
  LOOKUP: Map<Utf8, I64> :: map.empty()
}
```

`::` declares an immutable binding or definition. It may contain a runtime
expression (`p :: Price(...)` is valid); there is no compile-time-only
evaluator and no comptime. Bindings are eager and parameterless. They may refer
to other bindings in the same package as long as no cycle forms. `export`
exposes them as `money.DEFAULT_CURRENCY` or through destructuring. Use
`UPPER_SNAKE_CASE` for package-level bindings.

## Tests

```lt
formats_with_currency :: test {
  p :: Price(amount: 1250, currency: "IDR")
  expect.eq(format_price(p), "12.50 IDR")
}
```

A test is a package item with a single `snake_case` identifier name; it has no
string title, and it rejects `export`/`api`. Test names share the package
namespace and its collision rule. Tests are not emitted by `lt build`; only
`lt test` produces native test files. A test body is a normal statement block
with no parameters and no return type, and it may use private declarations.

## Complete example

```lt
{{#include ../../playground/cases/functions/receiver.lt}}
```
