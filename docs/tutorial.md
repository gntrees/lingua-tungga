# Tutorial: from zero to a host library

This tutorial builds a small library (a book catalog), tests it, and runs it as a TypeScript, Python, and Go package. C and Rust follow the same flow; see [Backends](backends/index.md). The complete example lives in [`examples/library`](../examples/library).

The normative description of every rule is the [language specification](spec.md). This page is the shortest path from an empty directory to a tested host library.

## 1. Install the compiler

```sh
curl -fsSL https://raw.githubusercontent.com/gntrees/lingua-tungga/main/scripts/install.sh | bash
lt --help
```

Or build from source:

```sh
cargo build --release
export PATH="$PWD/target/release:$PATH"
```

To run tests you also need the native toolchain:

| Target | Requires |
|---|---|
| TypeScript | Node 20+ |
| Python | Python 3.11+ |
| Go | Go 1.22+ |

See [Install](install.md) for pins and mirrors.

## 2. Create a project

```sh
lt init library
cd library
```

This creates the `library/` project with `lt.toml`, `src/library.lt`, and
`.gitignore`; the package name is normalized from the directory (`my-app`
becomes `my_app`). The catalog below uses two ordinary packages, so delete the
scaffold `src/library.lt` and add the two files shown next.

## 3. Write the model

`examples/library/book.lt`:

```lt
{{#include ../examples/library/book.lt}}
```

Things to note:

- A file declares one or more `name :: package { ... }` blocks; each block is a module with its own use declarations and trailing `expose` clauses.
- A `struct` is only data. Behavior lives in package-level functions; `b.genre_label()` is sugar for `genre_label(b)`.
- All fields are immutable. There is no `null`; absence uses `Option<T>`.
- `match` must be exhaustive.
- A plain template uses `Display`. `I64`, `Utf8`, `Decimal<S, W>`, and structs all have it.

## 4. Write the logic

`examples/library/catalog.lt`:

```lt
{{#include ../examples/library/catalog.lt}}
```

Language notes:

- Use declarations live inside the package block, before the first non-use item, and are source-first: `book { Book } :: use` takes `Book` from the package `book` in the same dependency. Without `{ … }`, the package is bound as a qualifier (`book.Book`); `book as b { Book } :: use` renames that qualifier. A dependency adds a trailing key string, for example `post { Post } :: use "blog"`. Standard-library packages use the built-in `std` key: `list, map, utf8 :: use "std"` (no `lt.toml` entry or lock entry). Multi-import is comma-separated on one line. Visibility is a trailing `expose` block: `expose { Price }` is public, `expose { Price } to billing` is qualified, and listing an imported binding re-exposes it with the same originating package and nominal type. There is no wildcard use or exposure.
- Collections are immutable: `push` and `add` return a new value.
- A function whose parameters are not struct-typed is an ordinary function: call `empty()`.
- Parameter order determines the receiver: `add(c, book)` can be written `c.add(book)`.
- `::` is an immutable binding/definition and may hold runtime expressions; `:=` declares a mutable local, and `=` is assignment only. Struct fields are never mutable.

## 5. Write tests

`examples/library/catalog_test.lt`:

```lt
{{#include ../examples/library/catalog_test.lt}}
```

- Tests are package items written `name :: test { … }` with a `snake_case` identifier; test names share the package namespace and collision rules.
- `sample :: () -> I64 { … }` is a private helper because it is not listed in an `expose` block.
- `expect.*` assertions are valid only in tests and require `expect :: use "std"`: `expect.eq`, `expect.not_equal`, `expect.true`, and `expect.false`.

## 6. Check and format

```sh
lt check examples/library/catalog_test.lt
lt fmt examples/library
```

`lt fmt` preserves comments. Inline comments (`x: I64 // note`) are rejected; move them to their own line.

## 7. Compile and run

```sh
lt test -t ts examples/library/catalog_test.lt --out out/lib --run
lt test -t py examples/library/catalog_test.lt --out out/lib --run
lt test -t go examples/library/catalog_test.lt --out out/lib --run
```

`--run` uses the native runner: `vitest`, `pytest`, or `go test`. Without it, only the test files are emitted.

To build only the library:

```sh
lt build -t ts examples/library/catalog.lt --out out/lib
lt build -t py examples/library/catalog.lt --out out/lib
lt build -t go examples/library/catalog.lt --out out/lib
```

One package becomes one host module. The example has two library packages across three files (`book.lt`, `catalog.lt`, `catalog_test.lt`); `lt build` emits two modules because the test package is only emitted by `lt test`:

```
out/ts/src/book.ts, out/ts/src/catalog.ts
out/py/gen/book.py, out/py/gen/catalog.py
out/go/gen/book/book.go, out/go/gen/catalog/catalog.go
```

C and Rust use the same package-to-module rule; their output layout is in [Backends](backends/index.md).

The TypeScript result is roughly:

```ts
export class _lt_book_Book {
  readonly title: string;
  readonly author: string;
  readonly genre: _lt_book_Genre;
  readonly year: bigint;
}
```

Only `api` declarations keep a stable target name. A declaration that is only exposed (without `api`) is importable from LT, but the emitters mangle its target name by package: `_lt_<package>_<name>` in TypeScript and Python, `Lt_<Package><Name>` in Go. Fields and local names still follow the target convention: `snake_case` becomes `camelCase` in TypeScript. Declarations not listed in an `expose` block stay private in LT.

## 8. Depend on a git repository

External dependencies are declared in `lt.toml`:

```toml
[dependencies]
foo = { git = "https://github.com/foo/bar", version = "^1.2" }
```

The use declaration adds a trailing dependency key and the package name inside that repository:

```lt
user { User } :: use "foo"
```

`lt update` resolves versions and writes `lt.lock` (commit and SHA-256). `lt build` and `lt check` never write the lock; an incomplete lock is an error. Related commands:

```sh
lt add foo --git https://github.com/foo/bar --version "^1.2"
lt update foo      # one dependency and its closure
lt update --all
lt vendor          # copy locked sources into vendor/ for offline CI
```

See [Packages and dependencies](package-manager.md), the [language specification](spec.md) for v6 **Exposure** and **Use declarations**, the [import v5 design note](import-v5.md) for historical syntax, and the [import v4 design note](import-v4.md) for identity and addressing.

## 9. What this language does not do

There is no IO, async, exceptions, inheritance, `null`, typeclass, or `main`. A Lingua Tungga program is a pure library; side effects (HTTP, files, UI) remain in the host language.
