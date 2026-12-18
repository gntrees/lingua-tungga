# Command line

The binary is `lt`. `check`, `fmt`, and `migrate` accept files or directories; a directory is searched recursively for `*.lt`. `ast` accepts one or more files. `build`, `api`, `test`, and `ir` take entry files.

```text
lt help | -h | --help                                    show usage
lt init [dir] [--name <pkg>] [--force]                   create a package (cwd by default)
lt check [--offline] <path>...                           resolve imports and type check
lt fmt [--check] <path>...                               format in place, or check formatting
lt ast <path>...                                         dump the AST (debugging)
lt build -t ts|py|go|c|rs [--offline] <entry>            compile a package
lt api [--offline] [--target ts|py|go|c|rs] <entry>      print the `api` manifest as JSON
lt test -t ts|py|go|c|rs [--offline] <entry>...          emit and optionally run tests
lt ir <entry>                                            dump the typed IR (debugging)
lt add <key> --git <url> --version <req> [--root <dir>]
lt add <key> --path <dir> [--root <dir>]
lt remove <key>                                          remove a dependency
lt update <key>|--all                                    re-resolve dependencies, rewrite lt.lock
lt vendor [--offline] [path]...                          copy locked sources into vendor/
lt migrate [--write] [--split] [path]...                 migrate v3 imports to v4
lt lsp                                                   LSP server over stdio
lt playground                                            write the playground corpus JSON
```

## `lt init`

```sh
lt init                 # current directory
lt init money           # ./money
lt init money --name billing
lt init money --force
```

Creates `lt.toml`, `src/<package>.lt`, and `.gitignore` with `/out`. The package name is derived from the directory and normalized to `lowercase_snake`; `--name` overrides it. Existing files are not overwritten unless `--force` is given.

## `lt check`

```sh
lt check src/
lt check --offline src/
```

Resolves the import graph and type-checks every entry. Diagnostics are printed with a source snippet. Exit code is `0` on success, `1` when any file fails, and `2` when the command line is invalid, a path does not exist, or no `.lt` file is found. `--offline` forbids network access; an incomplete `lt.lock` is an error.

## `lt fmt`

```sh
lt fmt src/ tests/
lt fmt --check src/
```

`lt fmt` rewrites files in the canonical form. `lt fmt --check` prints the files that differ and exits `1` without writing. Formatting is idempotent.

## `lt build`

```sh
lt build -t ts src/money.lt
lt build -t py src/money.lt --out out
lt build -t c  src/money.lt --out out
lt build -t rs src/money.lt --offline
```

| Flag | Default | Meaning |
|---|---|---|
| `-t`, `--target` | `ts` | `ts`, `py`, `go`, `c`, or `rs` |
| `--out` | `[build] out`, else `out` | output root; the target name is appended |
| `--offline` | off | forbid network access |

`build` writes the library package only. Test declarations stay out of the output. It never writes `lt.lock`.

## `lt api`

```sh
lt api src/money.lt
lt api --offline src/money.lt
lt api --target ts src/money.lt
```

Prints the `api` contract manifest as deterministic JSON. Only `api` declarations are listed; see [the API surface design](design/api-surface.md) for the manifest shape.

| Flag | Default | Meaning |
|---|---|---|
| `--offline` | off | forbid network access |
| `--target` | canonical | `ts`, `py`, `go`, `c`, or `rs`: map names and types to that target |

Without `--target`, the manifest uses canonical source-level names and types. With `--target`, types are always mapped to the selected target; names are mapped where that target requires it (function/field/parameter names as appropriate; `UPPER_SNAKE_CASE` bindings map to `MAX_AMOUNT` in TypeScript/Python/C/Rust and `MaxAmount`/`maxAmount` in Go; Rust keeps canonical names; variant names remap for Python and Go). For C, item names use `<package>_<name>`, parameters use `l_*`, fields are unchanged, and types use `lt_*`/`Lt_*` spellings.

## `lt test`

```sh
lt test -t ts tests/*.lt --out out/conf --run
```

| Flag | Default | Meaning |
|---|---|---|
| `-t`, `--target` | `ts` | `ts`, `py`, `go`, `c`, or `rs` |
| `--out` | `[build] out`, else `out` | output root; the target name is appended |
| `--run` | off | run `vitest`, `pytest`, `go test`, the C test binary, or `cargo test` |
| `--usage` | off | emit a calling example per package (all five targets) |
| `--offline` | off | forbid network access |

Test declarations use a `snake_case` identifier name (`name :: test { ... }`, no string title) that shares the package namespace and collision rules; target test function names derive from that identifier, and TypeScript display labels humanise underscores to spaces.

Without `--run`, the generated files are written and the command prints the native command to run. `--usage` is used by the playground corpus and works on every target: C writes `usage/<package>.c` and links the generated `liblt.a`; Rust writes `examples/<package>.rs` and runs with `cargo run --example`; Python writes `usage/<module>.py` and runs from the output root as `python -m usage.<module>` (so the example needs no `sys.path` setup of its own).

## Dependencies

```sh
lt add foo --git https://github.com/foo/bar --version "^1.2"
lt add foo --git https://github.com/foo/bar --version "^1.2" --root packages/foo
lt add utils --path ../utils
lt remove foo
lt update foo
lt update --all
lt vendor
lt vendor --offline
lt vendor packages/app
```

- `add` writes the dependency to `lt.toml`. `--root` selects a subdirectory inside the checkout.
- `remove` deletes it from `lt.toml` and `lt.lock`.
- `update` resolves versions and rewrites `lt.lock`; `--all` walks the whole graph.
- `vendor` copies locked sources into `vendor/` for offline builds. Positional paths select the project root; without them the current project is used.

See [Packages and dependencies](package-manager.md), [import v4](import-v4.md), and the [import v3 dependency design](import-v3.md).

## `lt migrate`

```sh
lt migrate              # report v3 imports that need rewriting
lt migrate --write      # rewrite them in place
lt migrate --write --split
lt migrate --write src/ # restrict the scan to src/
```

With no path, `migrate` scans the current directory and skips `target/`, `out/`, `vendor/`, and `.git/`. `--write` rewrites v3 file-path specifiers to v4 package-addressed imports and updates `lt.toml` when migration introduces a dependency. `--split` also splits a file that contains multiple packages into one file per package. Ambiguous cases are rejected.

## `lt ast` and `lt ir`

```sh
lt ast src/money.lt tests/conformance/basics.lt
lt ir src/money.lt
```

`ast` accepts one or more files; `ir` takes one entry. Both print a Rust debug representation to stdout. They are debugging aids, not a stable format.

## `lt lsp`

```sh
lt lsp
```

An LSP server over stdio: diagnostics, hover, definition, references, completion, signature help, symbols, highlights, formatting, rename, and import quick fixes.

## `lt playground`

```sh
lt playground
lt playground --root playground --out out/corpus.json
lt playground --allow-stale
```

Writes the playground corpus as one JSON document at `out/corpus.json`: every case's
sources and metadata, the tutorial curriculum order, feature coverage, per-target
status, and recorded stdout. The
documentation site consumes it from `site/public/assets/playground/corpus.json`; the
`content` script in `site/package.json` refreshes it with `--allow-stale`. `--allow-stale`
permits writing when `evidence.json` does not match the current cases.

Per-case status and usage output cover all five targets. `evidence.json` records the
conformance counts and the recorded case output for every target, so the site reports
the full five-target state. The site compiles sources itself with `lt-wasm`, so the
corpus carries no generated code. Usage examples appear under `usage/<target>/` and
`examples/`, outside the `[build] out` tree.

Each `[[feature]]` in `playground/features.toml` declares a `group` — `basic`
(core values, operators, bindings, functions, classes, enums, control flow),
`advanced` (collections, generics, closures, imports, JSON/JSX, `api` contracts),
or `debugging` (diagnostics and test assertions). A missing or unknown group is an error.

`playground/curriculum.toml` defines the tutorial order. Each `[[chapter]]` has an
`id`, `title`, optional `intro`, and an ordered `cases` list; `lt playground` rejects
unknown or duplicate case ids and requires every case to appear exactly once. A case's
sidecar `.toml` may add `try` (a hands-on prompt) and `docs` (a site path). The playground
tree shows the chapters with numbered lessons, visited progress, and previous/next
navigation.

In the playground, `lt.toml` is an editable virtual file: `[build] out` decides the
displayed output root, and `[dependencies]` resolves `path` entries from the same file
set. Git dependencies stay offline-only.

## Exit codes

| Code | Meaning |
|---|---|
| `0` | success |
| `1` | compilation, formatting, dependency, or test failure |
| `2` | invalid command line; `check`, `fmt`, and `migrate` also use `2` for a missing path or an empty scan |
