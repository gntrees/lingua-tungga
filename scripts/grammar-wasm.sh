#!/usr/bin/env bash
# Build the tree-sitter grammar to wasm for Zed/Helix-style editors.
#
# `tree-sitter build --wasm` currently fails with "Failed to run wasi-sdk
# clang", so this calls the wasi-sdk driver that tree-sitter downloads itself.
# Usage: scripts/grammar-wasm.sh [output.wasm]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
grammar="$root/editors/tree-sitter-lingua-tungga"
out="${1:-$grammar/grammars/lingua_tungga.wasm}"
sdk="${WASI_SDK:-$HOME/.cache/tree-sitter/wasi-sdk}"

cd "$grammar"
if [ ! -x node_modules/.bin/tree-sitter ]; then
  echo "grammar-wasm: run 'npm install' in $grammar first" >&2
  exit 1
fi
node_modules/.bin/tree-sitter generate
if [ ! -x "$sdk/bin/clang" ]; then
  echo "grammar-wasm: wasi-sdk not found at $sdk" >&2
  echo "  run 'npx tree-sitter build --wasm' once to download it," >&2
  echo "  or set WASI_SDK to an unpacked wasi-sdk" >&2
  exit 1
fi

mkdir -p "$(dirname "$out")"
"$sdk/bin/clang" \
  --target=wasm32-wasip1 -std=c11 -O2 -fPIC -fno-exceptions -I src \
  -shared -nostartfiles -Wl,--no-entry -Wl,--export=tree_sitter_lingua_tungga \
  -o "$out" src/parser.c

echo "grammar-wasm: wrote ${out#$root/}"
