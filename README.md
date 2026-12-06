# Lingua Tungga

One source for pure logic and data models that behave **identically** in TypeScript, Python, and Go.

```lt
package money {
  export struct Price {
    amount: Int
    currency: Str
  }

  export fn format(p: Price) -> Str {
    `${p.amount / 100}.${p.amount % 100} ${p.currency}`
  }
}
```

The same file compiles to three ordinary libraries. There is no runtime to install, no interop layer, and no generated code to edit.

```sh
lt build -t ts src/money.lt   # -> out/ts
lt build -t py src/money.lt   # -> out/py
lt build -t go src/money.lt   # -> out/go
```

Documentation: **<https://lingua-tungga.gntrees.com/>**

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/gntrees/lingua-tungga/main/scripts/install.sh | bash
# pin a version: LT_VERSION=v0.11.0 ... | bash
# from source: cargo install --path crates/lt-cli
```

```sh
lt init                            # project: lt.toml, src/<package>.lt, .gitignore
lt check src/                      # resolve imports and type-check the graph
lt fmt src/                        # canonical formatting (idempotent)
lt fmt --check src/                # exit 1 when a file is not formatted
lt build -t ts examples/library/catalog.lt
lt test  -t ts tests/conformance/*.lt --out out/conf --run
lt add foo --git https://github.com/foo/bar --version "^1.2"
lt update foo                      # re-resolve one dependency, rewrite lt.lock
lt update --all                    # re-resolve the whole graph
lt vendor                          # copy locked sources into vendor/
lt migrate --write                 # rewrite v2 imports to v3
lt lsp                             # LSP over stdio
lt playground                      # static example gallery -> out/playground
```

The interactive playground compiles in the browser, without installing anything: **<https://lingua-tungga.gntrees.com/playground.html>**

## Not Haxe

Lingua Tungga has no runtime of its own, no UI, no `main`, and no IO. The output is a **library** for the host language. The goal is one set of business rules and algorithms, written once, with no behavioral drift between targets.

## Status

| | |
|---|---|
| Phase | M9 — distribution (CI, release binaries, installer) |
| Status | **experimental** — no compatibility promise before 1.0 |
| Language | `.lt` |
| Compiler | Rust, binary `lt` |
| Targets | TypeScript, Python, Go, C, Rust (100% conformance in all five) |
| License | MIT |

## Documentation

- [Documentation site](https://lingua-tungga.gntrees.com/) — guide, reference, playground, examples. Built from `docs/` by the Vite + Solid app in `site/`.
- [`docs/spec.md`](docs/spec.md) — language specification v2.1
- [`docs/grammar.ebnf`](docs/grammar.ebnf) — formal grammar
- [`editors/README.md`](editors/README.md) — tree-sitter grammar, VS Code, Zed, Neovim, Helix, Emacs
- [`PLAN.md`](PLAN.md) — project decisions, architecture, milestones, risks
- [`engineering/`](engineering/) — repository-only engineering notes (release, cache, audit, agent policy)
- [`docs/import-v3.md`](docs/import-v3.md) — import v3 design note

## Development

```sh
./scripts/check.sh          # fmt + clippy + test (what CI runs on every push)
./scripts/check.sh --full   # + three-target conformance + playground
./scripts/release.sh v0.11.0 # bump and open the release PR
./scripts/docs-build.sh     # build the documentation site and playground
cd site && npm run dev      # live docs at http://127.0.0.1:3000
```

CI per push runs only Ubuntu and the TypeScript target; the full matrix (macOS, Windows, Python, Go) runs on `main`, and the playground runs nightly. Everything heavy can run locally with `--full`.

Builds use the [Kache](engineering/kache.md) compiler cache. `cargo build` and `cargo test` need no extra step.

Repository structure: `lt-syntax` (lexer, AST, parser, formatter), `lt-hir` (module loader, symbol tables, type checker), `lt-ir` (typed IR and lowering), `lt-emit-ts` / `lt-emit-py` / `lt-emit-go` / `lt-emit-c` / `lt-emit-rs` (backends and inline runtimes), `lt-pkg` (manifest, dependency resolution, lockfile, vendor), `lt-playground` (static gallery), `lt-wasm` (browser compiler), and `lt-cli` (binary `lt`). The workspace has Rust tests across all crates, 105 conformance tests across 38 files and five targets, 60 playground cases, and 11 diagnostic cases.
