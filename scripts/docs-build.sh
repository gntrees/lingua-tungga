#!/usr/bin/env bash
# Build the documentation site, including the WebAssembly playground.
#
# Requires: cargo, wasm-pack, mdbook, node/npm, python3.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

echo "== wasm compiler =="
wasm-pack build crates/lt-wasm \
  --target web \
  --release \
  --out-dir "$root/docs/assets/playground/pkg" \
  --out-name lt_wasm

echo "== editor bundle =="
(
  cd web/playground
  if [ -f package-lock.json ]; then npm ci --no-audit --no-fund; else npm install --no-audit --no-fund; fi
  npm run build
)

echo "== examples manifest =="
python3 scripts/docs-examples.py

echo "== example gallery =="
cargo run -q --bin lt -- playground
mkdir -p docs/assets/gallery
cp out/playground/index.html docs/assets/gallery/index.html

echo "== book =="
python3 scripts/docs-check.py
mdbook build

echo "site built at book/index.html"
