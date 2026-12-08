# Editor support

Everything here is built on two things that already exist in the compiler:

- `editors/tree-sitter-lingua-tungga` — the grammar and highlight queries.
- `lt lsp` — diagnostics, hover, go-to-definition, references, completion,
  signature help, document/workspace symbols, highlights, formatting, rename and
  import quick fixes over stdio.
- `lt fmt` — formatting.

The grammar lives in this workspace so the same corpus the conformance suite
runs can be parsed by it (`scripts/grammar-drift.sh`).

> **Verification status (2026-12-08).** The verification machine had no editor
> binaries (`nvim`, `hx`, `emacs`, `code` and `zed` are all missing), so only
> the non-editor halves were exercised here: manifests, generated parser, wasm
> builds, the VS Code package, and static checks of the Lua/Emacs files. The
> per-editor checklist from issue #2 still needs a real editor session. This
> directory therefore documents editor **packages**, not verified editor
> support.
>
> Environment: Linux x64, Node 22.23.5, npm 10.9.9, Cargo 1.96.0, tree-sitter
> CLI 0.27.2, `wasm32-wasip2` target.
>
> | Editor | Verified here | Needs a real editor run |
> | --- | --- | --- |
> | Neovim | `luaparse` (Lua 5.3) parses both Lua files; `tree-sitter query` compiles every query copy | `:set ft?` → `lingua-tungga`, `:Inspect`, `:checkhealth vim.lsp` lists `lingua_tungga`, `K` (issue #2) |
> | Helix | `languages.toml` parses with `tomllib`; query copies match the canonical queries; `tree-sitter query` compiles them | `hx examples/words.lt`, `space k`, `gd` (issue #2) |
> | Emacs | `.el` parentheses balance; every treesit font-lock rule compiles against the grammar via `tree-sitter query` | `treesit-explore-mode`, `eldoc`, `xref-find-definitions` (issue #2) |
> | Zed | `scripts/zed-extension-wasm.sh` and `scripts/zed-dev-extension.sh`; `cargo build --release --target wasm32-wasip2`; extension component exports `language-server-command`; `scripts/grammar-wasm.sh` exports `tree_sitter_lingua_tungga`; `extension.toml` and `config.toml` parse; `out/zed-extension` points at the snapshot repo and SHA | `zed: install dev extension` on `out/zed-extension`, then confirm `lt lsp` starts (issue #2) |
> | VS Code | `npm ci`, `npm run compile`, `npm run package`; contribution paths exist; TextMate grammar tokenizes `examples/words.lt` (25 scopes); `extension.js` exports `activate`/`deactivate` | open `examples/`, colours, hover, `F12`, *Format Document* (issue #2) |
>
> `lt` must be on `PATH` for every editor below. Either
> `cargo install --path crates/lt-cli` or export the built binary:
> `export PATH="$PWD/target/release:$PATH"`.

## tree-sitter grammar

```sh
cd editors/tree-sitter-lingua-tungga
npm install
npx tree-sitter generate      # writes src/parser.c (not committed)
```

Drift check against the repository corpus (conformance, examples, playground,
bench):

```sh
scripts/grammar-drift.sh      # parses every *.lt and fails on ERROR nodes
```

Current result: 125 files, 5 known failures (`known-failures.txt`): three hit
the newline limitation described below, two are deliberate syntax-error cases
from `playground/diagnostics/` that exist to exercise `lt check` diagnostics.

The script uses a global `tree-sitter` if present, otherwise
`editors/tree-sitter-lingua-tungga/node_modules/.bin/tree-sitter`, and skips
with a message when neither exists (so CI without node still passes). Files
that the grammar cannot parse yet are listed with their reason in
`editors/tree-sitter-lingua-tungga/known-failures.txt`; that list must stay
short and explained.

There is no `test/corpus/` directory, so `npx tree-sitter test` reports
`Test corpus not found` and checks nothing. The corpus gate is
`scripts/grammar-drift.sh`; query syntax and node names are checked with:

```sh
cd editors/tree-sitter-lingua-tungga
for q in queries/*.scm; do
  npx tree-sitter query "$q" ../../examples/words.lt >/dev/null
done
```

Notes and known gaps:

- Lingua Tungga has **contextual keywords**: `from`, `to`, `in` and `as` are
  legal field/function/binding names (`tests/conformance/keywords.lt`). The
  grammar therefore does not set `word: $ => $.identifier`; tree-sitter's
  state-dependent lexer resolves the ambiguity. If a corpus file fails to parse,
  that is the first thing to adjust.
- JSX children are expression children in braces (`<Label value="x">{x}</Label>`),
  not raw expressions.
- Template strings (`\`a ${b}\``) and tagged templates (``tag`...` ``) have
  separate rules; interpolations are re-parsed by the same grammar through
  `injections.scm`.
- **Newlines end statements.** The compiler stops a `return` value and a
  statement at a line break; tree-sitter has no newline token, so
  `x = 100` followed by a line starting with `[` parses as an index expression.
  This is why `tests/conformance/closures.lt`,
  `tests/conformance/audit_2026_12.lt` and
  `tests/conformance/audit_2026_12_rust_closures.lt` are in
  `known-failures.txt`. A proper fix needs an external scanner that makes
  newlines significant.
- `playground/` contains deliberate syntax-error cases; the drift script parses
  them too, so the two strict-diagnostic import cases are allowlisted as well.

## VS Code

```sh
cd editors/vscode
npm ci
npm run compile
code --extensionDevelopmentPath="$PWD"   # or: npm run package
```

Provides: TextMate highlighting, snippets, and the LSP client (`lt lsp`), so
completion, hover, go-to-definition, references, rename, import quick fixes and
symbols come from the server. Formatting comes from the server
(`textDocument/formatting`), so format-on-save needs no external command.
Settings: `linguaTungga.server.path` (default `lt`),
`linguaTungga.trace.server`.

Checked here: `npm ci`, `npm run compile`, `npm run package` (`@vscode/vsce`
3.9.2), and every path in the manifest resolves. The TextMate grammar
tokenizes `examples/words.lt` into 25 distinct scopes through vscode-textmate.
Still needs a human check: launch with `--extensionDevelopmentPath`, open a
`.lt` file from `examples/`, confirm colours, hover a binding, `F12` on a
struct/function name, and *Format Document*.

## Zed

Zed clones grammars from a repository root, so publish
`editors/tree-sitter-lingua-tungga` as its own repo
(`gntrees/tree-sitter-lingua-tungga`) or split it:

```sh
git subtree split --prefix editors/tree-sitter-lingua-tungga -b ts-lingua-tungga
```

Point `[grammars.lingua_tungga]` in `extension.toml` at that repo and a commit
SHA, then install it as a dev extension (`zed: install dev extension`) and
choose the `editors/zed` directory.

Two details that cost real time when wiring it by hand:

- The grammar key is `lingua_tungga`, **not** `lingua-tungga`. Zed looks up the
  exported symbol `tree_sitter_<key>` in the compiled wasm, and dashes cannot
  appear in a C symbol. `config.toml` must say `grammar = "lingua_tungga"` and
  the wasm must be `grammars/lingua_tungga.wasm`.
- `npx tree-sitter build --wasm` writes `tree-sitter-lingua_tungga.wasm` (using
  the wasi-sdk it downloads) but Zed expects `grammars/lingua_tungga.wasm`.
  Use the wrapper, which generates and builds the expected path:

  ```sh
  scripts/grammar-wasm.sh
  ```

**Language server.** `src/lib.rs` is the Rust half: it answers
`language_server_command` with `lt lsp` (resolved through `worktree.which`, so
`PATH` must contain `lt`; an explicit `lsp.lingua-tungga.binary.path` in
settings overrides it). Build it:

```sh
rustup target add wasm32-wasip2
cd editors/zed && cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/lingua_tungga.wasm extension.wasm
```

`scripts/zed-dev-extension.sh` does all of it: snapshots the grammar (including
the generated `src/parser.c`) into a local git repo under `out/zed-grammar`,
copies the crate sources and `languages/` into `out/zed-extension`, and points
its `extension.toml` at that repo. Install `out/zed-extension` with
`zed: install dev extension` — Zed then compiles both the Rust crate and the
grammar itself, which is why the crate sources and `src/parser.c` must be in
those directories.

Do **not** copy the extension into
`~/.local/share/zed/extensions/installed/` by hand: that loads the language and
grammar but not the Rust lib, so no server starts and nothing is logged.

Status: here, `scripts/zed-extension-wasm.sh` and `scripts/zed-dev-extension.sh`
both exit 0. The extension wasm is a component that exports
`language-server-command`, and the snapshot `out/zed-extension` points at a
local `out/zed-grammar` repo at a pinned SHA. The server was **not observed
starting**: no Zed binary exists on this machine. Install `out/zed-extension`
with `zed: install dev extension` once to verify; if it fails, Zed's log
(`zed: open log`) names the reason.

Without the server Zed still gives highlighting, brackets and outline. For
hover/definition without extra setup, use VS Code.

Verify: `zed <file>.lt` → the tab shows *Lingua Tungga*, `ctrl-shift-o` lists
functions/structs, and the log (`zed: open log`) has no `failed to load language`.

## Neovim

The plugin directory is a normal `runtimepath` entry:

```lua
-- lazy.nvim
{ dir = "path/to/lingua-tungga/editors/neovim" }
-- or, without a plugin manager
vim.opt.runtimepath:append("path/to/lingua-tungga/editors/neovim")
```

It registers the `.lt` filetype, maps the tree-sitter language name, starts
`lt lsp` (root markers: `lt.lock`, `vendor`, `.git`), and adds buffer-local `K`
(hover), `gd` (definition) and `<leader>lf` (`lt fmt`).

The ftplugin file is `ftplugin/lingua-tungga.lua`, matching the **filetype**.
It used to be `lingua_tungga.lua`, which Neovim never loads for a dashed
filetype, so the server silently never started.

Static check here: both Lua files parse with `luaparse` (Lua 5.3), the query
copies compile with `tree-sitter query`, and the ftplugin name matches the
filetype. The headless check below still needs a Neovim binary.

Headless check (no parser needed, proves the LSP half):

```sh
nvim --headless -u NONE \
  -c 'set rtp+=path/to/lingua-tungga/editors/neovim' \
  -c 'edit main.lt' \
  -c 'lua vim.wait(15000, function() return #vim.lsp.get_clients({bufnr=0}) > 0 end, 100)' \
  -c 'lua print(vim.bo.filetype, #vim.lsp.get_clients({bufnr=0}))' \
  -c 'qa!'
```

`lingua-tungga 1` means the filetype was detected and the client attached.

Highlighting needs a parser built from the grammar. With nvim-treesitter:

```lua
require("nvim-treesitter.parsers").lingua_tungga = {
  install_info = {
    url = "https://github.com/gntrees/tree-sitter-lingua-tungga",
    files = { "src/parser.c" },
  },
}
```

Verify: `:set ft?` shows `lingua-tungga`, `:Inspect` shows treesitter captures,
`:checkhealth vim.lsp` lists `lingua_tungga`, `K` on a binding shows its type.

## Helix

Append `editors/helix/languages.toml` to `~/.config/helix/languages.toml`,
copy `editors/helix/runtime/queries/lingua-tungga` to
`~/.config/helix/runtime/queries/lingua-tungga`, and build the grammar:

```sh
cd editors/tree-sitter-lingua-tungga && npm install && npx tree-sitter generate
hx --grammar build editors/tree-sitter-lingua-tungga
```

Static check here: `languages.toml` parses, the three query copies are
byte-identical to `editors/tree-sitter-lingua-tungga/queries`, and they compile
with `tree-sitter query` against `examples/words.lt`. `hx` was not available,
so the `Verify` line is still a checklist.

Verify: `hx examples/words.lt`, then `:lsp-workspace-symbol`/hover (`space k`)
and `gd`.

## Emacs

```elisp
(add-to-list 'load-path "path/to/lingua-tungga/editors/emacs")
(require 'lingua-tungga-mode)
(add-hook 'lingua-tungga-mode-hook #'eglot-ensure)
```

Install the grammar once from Emacs 29+:

```elisp
(add-to-list 'treesit-language-source-alist
             '(lingua-tungga "https://github.com/gntrees/tree-sitter-lingua-tungga"))
M-x treesit-install-language-grammar RET lingua-tungga RET
```

`eglot-server-programs` is extended with `("lt" "lsp")` when Eglot loads.

Static check here: the file's parentheses balance and the
`treesit-font-lock-rules` pattern list compiles against the generated grammar
(run through `tree-sitter query`). That check caught `"break"`/`"continue"`
being listed as anonymous tokens although the grammar exposes them only as the
named `break_statement`/`continue_statement` nodes; they are now captured as
nodes. An Emacs binary was not available, so `Verify` still needs a real run.

Verify: open a `.lt` file, `M-x treesit-explore-mode`, hover with `eldoc`,
`M-x xref-find-definitions`.

## What is missing

- **None of the five editors has been launched here.** Manifests, generated
  parser, wasm builds, the VS Code package and static Lua/Emacs checks passed,
  but every "Verify" line is a checklist, not a claim. See the status table
  above.
- `lt lsp` analyses the graph reachable from the file the editor opened. A file
  that nothing imports, and that imports nothing, is checked on its own, so a
  name living in a module outside that graph has no quick fix to offer.
- Rename covers functions, structs, enums, bindings and locals. Struct fields,
  enum variants and import aliases are deliberately rejected instead of being
  renamed partially.
- No `semanticTokens`, `inlayHint`, `documentLink` (URL imports are not
  clickable) or workspace-wide diagnostics yet.
- Sync is full-text on every change, debounced by 150 ms on a worker thread; no
  incremental `contentChanges` ranges.
- Grammar and queries are shared by copy, not by symlink, because not every
  editor can follow links outside its runtime directory. Update
  `editors/tree-sitter-lingua-tungga/queries` first, then copy.
