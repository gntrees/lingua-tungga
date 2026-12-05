# Tutorial: from zero to three targets

This tutorial builds a small library (a book catalog), tests it, and runs it as a TypeScript, Python, and Go package. The complete example lives in [`examples/library`](../examples/library).

The normative description of every rule is the [language specification](spec.md). This page is the shortest path from an empty directory to three working libraries.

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

## 2. Write the model

`examples/library/book.lt`:

```lt
{{#include ../examples/library/book.lt}}
```

Things to note:

- A `package` block wraps every declaration. One file may contain more than one block.
- A `struct` is only data. Behavior lives in package-level functions; `b.genre_label()` is sugar for `genre_label(b)`.
- All fields are immutable. There is no `null`; absence uses `Option<T>`.
- `match` must be exhaustive.
- A plain template uses `Display`. `Int`, `Str`, and structs all have it.

## 3. Write the logic

`examples/library/catalog.lt`:

```lt
{{#include ../examples/library/catalog.lt}}
```

Language notes:

- Imports name **packages**, not symbols: `import book { Book } "./book.lt"` imports the package `book` from that file and takes `Book`. Without `{ … }`, the package is bound as a qualifier (`book.Book`).
- Collections are immutable: `push` and `add` return a new value.
- A function whose parameters are not struct-typed is an ordinary function: call `empty()`.
- Parameter order determines the receiver: `add(c, book)` can be written `c.add(book)`.
- `mut` is only for local variables; struct fields are never mutable.

## 4. Write tests

`examples/library/catalog_test.lt`:

```lt
{{#include ../examples/library/catalog_test.lt}}
```

- Tests are package items written `test "title" { … }`; titles are unique per package.
- `fn sample()` is a private helper because it has no `export`.
- Assertions use `expect.eq`, `expect.not_equal`, `expect.true`, and `expect.false`.

## 5. Check and format

```sh
lt check examples/library/catalog_test.lt
lt fmt examples/library
```

`lt fmt` preserves comments. Inline comments (`x: Int // note`) are rejected; move them to their own line.

## 6. Compile and run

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

One package becomes one host module. The example has two packages in two files, so the output is two modules:

```
out/ts/src/book.ts, out/ts/src/catalog.ts
out/py/gen/book.py, out/py/gen/catalog.py
out/go/gen/book/book.go, out/go/gen/catalog/catalog.go
```

The TypeScript result is roughly:

```ts
export class Book {
  readonly title: string;
  readonly author: string;
  readonly genre: Genre;
  readonly year: bigint;
}
```

Names follow the target convention: `snake_case` becomes `camelCase` in TypeScript. Declarations without `export` stay private in LT; the emitters add a `_` prefix (TypeScript, Python) or keep a lowercase initial (Go) so the package's own tests can still call them.

## 7. Import from GitHub

```lt
import user { User } "https://raw.githubusercontent.com/foo/bar/v1.2.0/src/user.lt"
```

The first build writes `lt.lock` (commit and SHA-256). Later builds are offline. Related commands:

```sh
lt update app.lt   # accept a new version, rewrite the lock
lt vendor app.lt   # save objects into vendor/ for offline CI
```

See [Packages and URL imports](package-manager.md).

## 8. What this language does not do

There is no IO, async, exceptions, inheritance, `null`, typeclass, or `main`. A Lingua Tungga program is a pure library; side effects (HTTP, files, UI) remain in the host language.
