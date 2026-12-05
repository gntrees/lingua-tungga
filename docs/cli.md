# Command line

The binary is `lt`. Paths may be files or directories; a directory is searched recursively for `*.lt`.

```text
lt check <path>...              resolve imports and type check
lt fmt [--check] <path>         format in place, or check formatting
lt ast <path>                   dump the AST (debugging)
lt build -t ts|py|go <entry>    compile a package
lt test  -t ts|py|go <entry>... emit and optionally run tests
lt ir <entry>                   dump the typed IR (debugging)
lt update <entry>...            re-resolve URL imports and rewrite lt.lock
lt vendor <entry>...            copy locked remote files into vendor/
lt lsp                          LSP server over stdio
lt playground                   generate the static example gallery
```

## `lt check`

```sh
lt check src/
```

Resolves the import graph and type-checks every entry. Diagnostics are printed with a source snippet. Exit code is `1` when any file fails and `0` otherwise.

## `lt fmt`

```sh
lt fmt src/
lt fmt --check src/
```

`lt fmt` rewrites files in the canonical form. `lt fmt --check` prints the files that differ and exits `1` without writing. Formatting is idempotent.

## `lt build`

```sh
lt build -t ts src/money.lt
lt build -t py src/money.lt --out out
lt build -t go src/money.lt
```

| Flag | Default | Meaning |
|---|---|---|
| `-t`, `--target` | `ts` | `ts`, `py`, or `go` |
| `--out` | `out` | output root; the target name is appended |

`build` writes the library package only. Test declarations stay out of the output.

## `lt test`

```sh
lt test -t ts tests/*.lt --out out/conf --run
```

| Flag | Default | Meaning |
|---|---|---|
| `-t`, `--target` | `ts` | `ts`, `py`, or `go` |
| `--out` | `out` | output root; the target name is appended |
| `--run` | off | run `vitest`, `pytest`, or `go test` |
| `--usage` | off | also emit a runnable calling example per package |

Without `--run`, the generated files are written and the command prints the native command to run. `--usage` is used by the documentation gallery.

## `lt ast` and `lt ir`

```sh
lt ast src/money.lt
lt ir src/money.lt
```

Both print a Rust debug representation to stdout. They are debugging aids, not a stable format.

## `lt update` and `lt vendor`

```sh
lt update app.lt
lt vendor app.lt
```

`update` resolves URL imports again and rewrites `lt.lock`. `vendor` copies the locked objects into `vendor/` so a build can run offline. See [Packages and URL imports](package-manager.md).

## `lt lsp`

```sh
lt lsp
```

An LSP server over stdio: diagnostics, hover, definition, references, completion, signature help, symbols, highlights, formatting, rename, and import quick fixes.

## `lt playground`

```sh
lt playground
lt playground --root playground --out out/playground
lt playground --allow-stale
```

Generates the static gallery at `out/playground/index.html`. `--allow-stale` permits generation when `evidence.json` does not match the current cases.

## Exit codes

| Code | Meaning |
|---|---|
| `0` | success |
| `1` | compilation, formatting, or test failure |
| `2` | invalid command line |
