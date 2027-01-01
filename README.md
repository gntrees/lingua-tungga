# Lingua Tungga

One source for pure logic and data models that behave **identically** in TypeScript, Python, Go, C, and Rust.

```lt
money :: package {
  Price :: struct {
    amount: Decimal<2, I64>
    currency: Utf8
  }

  format :: (p: Price) -> Utf8 {
    `${p.amount} ${p.currency}`
  }

  expose { Price, format }
}
```

Declarations are Jai-shaped without Jai semantics: `name :: package { ... }` is the only top-level form; package items are name-first with contract modifiers after `::` (`Name [<Generics>] :: api [abi] <RHS>`, including `api(convert)`/`api(trap)`); visibility is a trailing `expose` block (`expose { ... }` public and `expose { ... } to billing, wallet/audit` qualified, including **Re-exposure**); `::` is an immutable binding or definition (runtime expressions are allowed), `:=` declares a mutable local, `=` is assignment only, procedures/lambdas/test declarations use the same new forms (`f :: (params) -> Ret { }`, `(x) => expr`, `name :: test { }`), and **Use declarations** are source-first (`source [as local] { items } :: use ["key"]`, e.g. `list, map, utf8 :: use "std"` for explicit stdlib packages). `import` and `export` are ordinary identifiers; old syntax is rejected with migration diagnostics.

The same file compiles to five ordinary libraries. There is no runtime to install, no interop layer, and no generated code to edit.

```sh
lt build -t ts src/money.lt   # -> out/ts
lt build -t py src/money.lt   # -> out/py
lt build -t go src/money.lt   # -> out/go
lt build -t c  src/money.lt   # -> out/c
lt build -t rs src/money.lt   # -> out/rs
```

Documentation: **<https://lingua-tungga.gntrees.com/>**

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/gntrees/lingua-tungga/main/scripts/install.sh | bash
# pin a version: LT_VERSION=v0.19.0 ... | bash
# from source: cargo install --path crates/lt-cli
```

```sh
lt init                            # project: lt.toml, src/<package>.lt, .gitignore
lt check src/                      # resolve imports and type-check the graph
lt fmt src/                        # canonical formatting (idempotent)
lt fmt --check src/                # exit 1 when a file is not formatted
lt build -t ts examples/library/catalog.lt
lt api examples/library/catalog.lt # print the `api` contract manifest as JSON
lt test  -t ts tests/conformance/*.lt --out out/conf --run
lt add foo --git https://github.com/foo/bar --version "^1.2"
lt update foo                      # re-resolve one dependency, rewrite lt.lock
lt update --all                    # re-resolve the whole graph
lt vendor                          # copy locked sources into vendor/
lt verify src/money.lt            # verify contracts and models (add --level smt --solver builtin for SMT)
lt migrate --write                 # migrate v3 imports to v6 `use` syntax
lt lsp                             # LSP over stdio
lt playground                      # write the corpus JSON for the docs site -> out/corpus.json
```

The interactive playground compiles in the browser, without installing anything: **<https://lingua-tungga.gntrees.com/playground>**

## Not Haxe

Lingua Tungga has no runtime of its own, no UI, no `main`, and no IO. The output is a **library** for the host language. The goal is one set of business rules and algorithms, written once, with no behavioral drift between targets.

## Status

| | |
|---|---|
| Phase | 0.20.x — v6 Exposure/Use syntax, Project profiles, explicit `std` packages, native packages, verification, `lt run`/`lt call`, and `api abi` C ABI v1 |
| Status | **experimental** — no compatibility promise before 1.0 |
| Language | `.lt` |
| Compiler | Rust, binary `lt` |
| Targets | TypeScript, Python, Go, C, Rust (100% conformance in all five) |
| License | MIT |

## Documentation

- [Documentation site](https://lingua-tungga.gntrees.com/) — guide, reference, playground, examples. Most pages are built from `docs/` by the Vite + Solid app in `site/`; the landing page is `site/src/routes/index.tsx`.
- [`docs/spec.md`](docs/spec.md) — language specification v6.0
- [`docs/grammar.ebnf`](docs/grammar.ebnf) — formal grammar
- [`editors/README.md`](editors/README.md) — tree-sitter grammar, VS Code, Zed, Neovim, Helix, Emacs
- [`AGENTS.md`](AGENTS.md) — agent navigation, workflow, issue tracker, and domain docs
- [`CODING_STANDARDS.md`](CODING_STANDARDS.md) — TDD seams and review standards
- [`GLOSSARY.md`](GLOSSARY.md) — project domain vocabulary
- [`engineering/status.md`](engineering/status.md) — current status and work order; historical plans live in [`engineering/archive/`](engineering/archive/)
- [`engineering/`](engineering/) — repository-only engineering notes (release, cache, audit, archive)
- [`docs/agents/workflow.md`](docs/agents/workflow.md) — after-grill pipeline, combined code review, and PR rules
- [`docs/adr/`](docs/adr/) — architecture decision records
- [`docs/import-v5.md`](docs/import-v5.md) — historical import v5 syntax and explicit `std` packages
- [`docs/import-v4.md`](docs/import-v4.md) — package identity and addressing
- [`CHANGELOG.md`](CHANGELOG.md) — breaking syntax cut, naming/emitter changes, and migration script notes
- [`docs/import-v3.md`](docs/import-v3.md) — dependency, manifest, and lock design

## Development

```sh
./scripts/check.sh          # fmt + clippy + workspace tests
./scripts/check.sh --full   # + five-target conformance + C/Rust consumers + playground (read-only)
./scripts/check.sh --refresh # same as --full, regenerate playground usage/evidence
./scripts/release.sh v0.19.0 # bump and open the release PR
./scripts/docs-build.sh     # build the documentation site and playground
cd site && npm run dev      # live docs at http://127.0.0.1:3000
```

CI runs Ubuntu and Windows on every push and pull request; TypeScript, C, and Rust conformance also run on every PR; Python/Go and macOS run on `main`; the playground runs nightly. Everything heavy can run locally with `--full`.

Builds use the [Kache](engineering/kache.md) compiler cache. `cargo build` and `cargo test` need no extra step.

Agent workflow: TDD with agreed test seams and a combined three-axis `code-review` before the PR; see [`AGENTS.md`](AGENTS.md) and [`docs/agents/workflow.md`](docs/agents/workflow.md).

Repository structure: `lt-syntax` (lexer, AST, parser, formatter), `lt-hir` (module loader, symbol tables, type checker), `lt-ir` (typed IR and lowering), `lt-emit-ts` / `lt-emit-py` / `lt-emit-go` / `lt-emit-c` / `lt-emit-rs` (backends and inline runtimes), `lt-interp` (shared IR interpreter and JSON codec), `lt-pkg` (manifest, dependency resolution, lockfile, vendor), `lt-playground` (playground corpus exporter), `lt-wasm` (browser compiler), and `lt-cli` (binary `lt`). The workspace has Rust tests across all crates, a five-target conformance suite in `tests/conformance/`, and playground and diagnostic cases under `playground/`.
