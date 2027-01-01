# Editor support

Everything here is built on two things that already exist in the compiler:

- `editors/tree-sitter-lingua-tungga` — the grammar and highlight queries.
- `lt lsp` — diagnostics, hover, go-to-definition, references, completion,
  signature help, document/workspace symbols, highlights, formatting, rename and
  use-declaration quick fixes over stdio.
- `lt fmt` — formatting.

The grammar lives in this workspace so the same corpus the conformance suite
runs can be parsed by it (`scripts/grammar-drift.sh`).

> **Verification status (2026-12-08).** Neovim, Helix and Emacs ran headless on
> the verification machine. VS Code and Zed have no binary there and stay in
> the manual column.
>
> Environment: Linux x64, Neovim 0.10.4, Helix 25.07.1, Emacs 30.1 (no GUI),
> Node 22.23.5, npm 10.9.9, Cargo 1.96.0, tree-sitter CLI 0.27.2,
> `wasm32-wasip2`. `lt` 0.14.0 was built with
> `cargo build --release -p lt-cli` and `target/release` was on `PATH`.
>
> The parser was generated with `tree-sitter generate --abi 14`: Neovim 0.10
> accepts ABI 13–14 and refuses the CLI 0.27 default (15). Emacs 30.1 and
> Helix 25.07 load the ABI 14 parser.
>
> | Editor | Verified here | Needs a real editor run |
> | --- | --- | --- |
> | Neovim 0.10.4 | `:set ft?` → `lingua-tungga`; `:Inspect` on a type shows `@variable`/`@type` captures (541 highlight captures in `examples/words.lt`); `:checkhealth vim.lsp` lists `lingua_tungga`; `K` on `counts` floats `Dict<I64>`; `gd` on the `count(text)` call jumps to `count ::` | visual colours (captures were inspected programmatically); everything else from issue #2 passed |
> | Helix 25.07.1 | `hx --health lingua-tungga` → server `lt lsp`, parser ✓, highlight queries ✓; a PTY session of `examples/words.lt` opened with zero diagnostics; `space k` on `taken` showed `I64`; `gd` on `count(text)` moved the cursor to `count` | visual colours; generic hover popups (`Dict<I64>`) are blank — see the Helix section |
> | Emacs 30.1 | `emacs -Q --batch` loads the mode and reports `lingua-tungga-mode` with parser `(lingua-tungga)`; `treesit-explore-mode` opens `*tree-sitter explorer for words.lt*` starting `(source_file (comment) (comment) (package_declaration …`; Eglot connects to `lt lsp`; eldoc returns `Dict<I64>`; `xref-find-definitions "count"` lands on `count ::` | interactive font-lock appearance and the echo-area popup; everything from issue #2 was observed programmatically |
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

Current result: 173 files, 10 known failures (`known-failures.txt`): five hit
the newline limitation described below, two contain literal NUL bytes in string
literals (a tree-sitter input limitation), and three are deliberate syntax-error
cases from `playground/diagnostics/` that exist to exercise `lt check` diagnostics.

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

- Lingua Tungga has **contextual keywords**: `to` is contextual only in
  exposure clauses, `as` is contextual only in use/destructuring alias positions,
  `in` remains soft-name capable in name positions, and `test`/`handle` are
  contextual after `::`. The freed keywords `from`, `import`, `export`, `let`,
  `fn`, `mut`, `class`, `pub`, `static` and `self` are ordinary identifiers.
  `expose`, `use`, `api`, and `abi` are active keywords; old `:: import` and
  prefix `export` spellings are rejected. The grammar therefore does not set
  `word: $ => $.identifier`; tree-sitter's state-dependent lexer resolves the
  ambiguity. If a corpus file fails to parse, that is the first thing to
  adjust.
- JSX children are expression children in braces (`<Label value="x">{x}</Label>`),
  not raw expressions.
- Template strings (`\`a ${b}\``) and tagged templates (``tag`...` ``) have
  separate rules; interpolations are re-parsed by the same grammar through
  `injections.scm`.
- **Newlines end statements.** The compiler stops a `return` value and a
  statement at a line break; tree-sitter has no newline token, so
  `x := 100` followed by a line starting with `[` parses as an index expression.
  This is why `tests/conformance/closures.lt`,
  `tests/conformance/audit_2026_12.lt` and
  `tests/conformance/audit_2026_12_rust_closures.lt` are in
  `known-failures.txt`. A proper fix needs an external scanner that makes
  newlines significant.
- `playground/` contains deliberate syntax-error cases; the drift script parses
  them too, so the strict-diagnostic syntax-error cases are allowlisted as well.

## VS Code

```sh
cd editors/vscode
npm ci
npm run compile
code --extensionDevelopmentPath="$PWD"   # or: npm run package
```

Provides: TextMate highlighting, snippets, and the LSP client (`lt lsp`), so
completion, hover, go-to-definition, references, rename, use-declaration quick fixes and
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

Static check: both Lua files parse with `luaparse` (Lua 5.3), the query copies
compile with `tree-sitter query`, and the ftplugin name matches the filetype.

Headless LSP check (no parser needed, proves the LSP half). `-u NONE` disables
plugins and filetype detection in Neovim, so load the plugin and turn filetype
detection on explicitly:

```sh
nvim --headless -u NONE \
  --cmd 'set rtp+=path/to/lingua-tungga/editors/neovim' \
  --cmd 'runtime plugin/lingua_tungga.lua' \
  --cmd 'filetype plugin indent on' \
  -c 'edit examples/words.lt' \
  -c 'lua vim.wait(20000, function() return #vim.lsp.get_clients({bufnr=0}) > 0 end, 100)' \
  -c 'lua print(vim.bo.filetype, #vim.lsp.get_clients({bufnr=0}))' \
  -c 'qa!'
```

Observed: `lingua-tungga 1` — filetype detected and client attached.

Highlighting needs a parser built from the grammar. With nvim-treesitter:

```lua
require("nvim-treesitter.parsers").lingua_tungga = {
  install_info = {
    url = "https://github.com/gntrees/tree-sitter-lingua-tungga",
    files = { "src/parser.c" },
  },
}
```

Neovim 0.10 loads language ABI 13–14. tree-sitter CLI 0.27 generates ABI 15 by
default, so build a standalone parser with `--abi 14` when not using a
nvim-treesitter version that pins an older CLI:

```sh
cd editors/tree-sitter-lingua-tungga
npm install
npx tree-sitter generate --abi 14
mkdir -p /some/rtp/parser
cc -O2 -shared -fPIC -I src src/parser.c -o /some/rtp/parser/lingua_tungga.so
```

Add `/some/rtp` to `runtimepath`; `examples/words.lt` then parses as
`source_file` with no ERROR nodes and the highlight query yields 541 captures.

Observed in 0.10.4:

- `vim.bo.filetype` → `lingua-tungga`.
- `:Inspect` with the cursor on `Dict` in `-> Dict<I64>` →
  `@variable.lingua_tungga links to @variable` and
  `@type.lingua_tungga links to Type`.
- `:checkhealth vim.lsp` →
  `- lingua_tungga (id: 1)`, `Command: lt lsp`, `Attached buffers: 1`.
- `K` on `counts` opens a float containing `Dict<I64>`.
- `gd` on the `count(text)` call moves the cursor to `count :: (text: Utf8) -> Dict<I64> {`.

## Helix

Append `editors/helix/languages.toml` to `~/.config/helix/languages.toml`,
copy `editors/helix/runtime/queries/lingua-tungga` to
`~/.config/helix/runtime/queries/lingua-tungga`, and build the grammar. Helix
loads `<config>/runtime/grammars/lingua-tungga.so`; compiling that file directly
is faster and more predictable than `hx --grammar build`, which walks every
grammar in Helix's default language set (245 of them in 25.07) and reports a
failure for each source directory that was not fetched:

```sh
cd editors/tree-sitter-lingua-tungga
npm install
npx tree-sitter generate --abi 14
mkdir -p ~/.config/helix/runtime/grammars
cc -O2 -shared -fPIC -I src src/parser.c \
  -o ~/.config/helix/runtime/grammars/lingua-tungga.so
```

Static check: `languages.toml` parses, the three query copies are
byte-identical to `editors/tree-sitter-lingua-tungga/queries`, and they compile
with `tree-sitter query` against `examples/words.lt`.

Observed in 25.07.1 with the grammar and `lt` on `PATH`:

- `hx --health lingua-tungga` →

  ```text
  Configured language servers:
    ✓ lingua-tungga-lsp: .../target/release/lt
  Tree-sitter parser: ✓
  Highlight queries: ✓
  ```

  Textobject and indent queries are absent (the language defines neither).
- A PTY session with `hx examples/words.lt`: the LSP opened the document and
  published zero diagnostics; there was no
  `Skipping syntax config ... parser's shared library does not exist` line in
  the Helix log.
- `space k` on `taken` (`taken := 0`) sent
  `textDocument/hover` and drew `I64` in the popup.
- `gd` on the `count(text)` call in `ranked` sent
  `textDocument/definition`; the server answered with `words.lt` at `count`'s
  declaration, and the editor moved the cursor there.

Known gap: hovering a generic type such as `counts: Dict<I64>` returns
`` Dict<I64> `` from the server, but Helix 25.07 parses hover contents as
markdown, treats `<Int>` as inline HTML, and draws an empty popup. Its log says
`unhandled markdown event InlineHtml(Borrowed("<I64>"))` twice. Hovering a
non-generic type (`I64`, `Utf8`, …) works. The server keeps returning plain
text because wrapping the type in markdown backticks would leak backticks into
Neovim's and Eglot's hover/eldoc text.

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

Real checks here (Emacs 30.1, `-Q --batch`, grammar built from this repo):

```sh
emacs -Q --batch -L editors/emacs \
  -l editors/emacs/lingua-tungga-mode-tests.el \
  -f ert-run-tests-batch-and-exit
```

The mode used to fail on load with `void-function treesit-font-lock-rules`:
`treesit-available-p` is autoloaded but `treesit.el` is not, so the call that
builds `lingua-tungga--font-lock-rules` ran before its definition existed. The
mode now starts with `(require 'treesit nil t)`; the ERT file above is the
regression test and passes on this machine.

Observed with `examples/words.lt` open and Eglot connected to `lt lsp`:

- `major-mode` → `lingua-tungga-mode`; `treesit-parser-list` → `(lingua-tungga)`.
- `treesit-explore-mode` is a command; it opens
  `*tree-sitter explorer for words.lt*` whose text starts
  `(source_file (comment) (comment) (package_declaration package (identifier) {`.
  In batch it prompts `Language:` and reads the language name from stdin; an
  interactive frame selects it without a prompt.
- Eglot's hover hook (`eglot-hover-eldoc-function`) on the `counts` binding
  returns `Dict<I64>` — this is the string eldoc displays.
- `xref-find-definitions "count"` moves to the declaration
  `count :: (text: Utf8) -> Dict<I64> {`.

What still needs an interactive frame: the visual font-lock result and the
eldoc echo-area rendering itself, as opposed to the string its hook returns.

## What is missing

- **Two of the five editors have not been launched.** Neovim 0.10.4, Helix
  25.07.1 and Emacs 30.1 were driven headless as recorded above; no VS Code or
  Zed binary exists on this machine, so their *Verify* lines remain checklists.
- Helix 25.07 draws an empty hover popup for generic types (`Dict<I64>`,
  `List<Utf8>`) because it renders hover text as markdown and drops generic `<...>` text as
  inline HTML. Plain types work. The fix belongs in Helix's hover renderer or
  in a client capability the server can honour without hurting Neovim/Eglot.
- `lt lsp` analyses the graph reachable from the file the editor opened. A file
  that nothing imports, and that imports nothing, is checked on its own, so a
  name living in a module outside that graph has no quick fix to offer.
- Rename covers functions, structs, enums, bindings and locals. Struct fields,
  enum variants and use aliases are deliberately rejected instead of being
  renamed partially.
- No `semanticTokens`, `inlayHint`, `documentLink` (URL dependencies are not
  clickable) or workspace-wide diagnostics yet.
- Sync is full-text on every change, debounced by 150 ms on a worker thread; no
  incremental `contentChanges` ranges.
- Grammar and queries are shared by copy, not by symlink, because not every
  editor can follow links outside its runtime directory. Update
  `editors/tree-sitter-lingua-tungga/queries` first, then copy.
