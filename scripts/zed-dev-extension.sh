#!/usr/bin/env bash
# Prepare a ready-to-install Zed dev extension for Lingua Tungga.
#
# It builds the Rust half, snapshots the tree-sitter grammar into a local git
# repo (Zed clones grammars from a repository), and points the extension at
# that repo. Output: out/zed-extension — pick that directory with
# `zed: install dev extension`.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
grammar_src="$root/editors/tree-sitter-lingua-tungga"
grammar_repo="$root/out/zed-grammar"
dest="$root/out/zed-extension"

echo "== building the extension wasm"
if ! rustup target list --installed 2>/dev/null | grep -qx wasm32-wasip2; then
  rustup target add wasm32-wasip2
fi
(cd "$root/editors/zed" && cargo build --release --target wasm32-wasip2)

echo "== snapshotting the grammar into $grammar_repo"
rm -rf "$grammar_repo"
mkdir -p "$grammar_repo"
cp "$grammar_src/grammar.js" "$grammar_src/package.json" "$grammar_repo/"
cp -R "$grammar_src/queries" "$grammar_repo/queries"
if [ -f "$grammar_src/package-lock.json" ]; then
  cp "$grammar_src/package-lock.json" "$grammar_repo/"
fi
(
  cd "$grammar_repo"
  git init -q -b main
  git add -A
  git -c user.email=dev@lingua-tungga -c user.name="Lingua Tungga" \
    commit -qm "tree-sitter-lingua-tungga snapshot"
)
rev="$(git -C "$grammar_repo" rev-parse HEAD)"

echo "== assembling $dest"
rm -rf "$dest"
mkdir -p "$dest"
cp -R "$root/editors/zed/languages" "$dest/languages"
cp "$root/editors/zed/extension.toml" "$dest/extension.toml"
cp "$root/editors/zed/target/wasm32-wasip2/release/lingua_tungga.wasm" "$dest/extension.wasm"
python3 - "$dest/extension.toml" "$grammar_repo" "$rev" <<'PY'
import re, sys
path, repo, rev = sys.argv[1:4]
text = open(path).read()
text = re.sub(
    r'(\[grammars\.lingua_tungga\]\nrepository = ")[^"]*("\nrev = ")[^"]*(")',
    lambda m: f"{m.group(1)}file://{repo}{m.group(2)}{rev}{m.group(3)}",
    text,
)
open(path, "w").write(text)
PY

echo
echo "Next:"
echo "  1. Make sure \`lt\` is on PATH:  cargo install --path $root/crates/lt-cli"
echo "  2. In Zed: zed: install dev extension -> choose $dest"
echo "  3. Open a .lt file; hover (ctrl-k ctrl-i) and F12 should use \`lt lsp\`."
