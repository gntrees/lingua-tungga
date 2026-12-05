#!/usr/bin/env bash
# Build the documentation site, including the WebAssembly playground.
#
# Requires: cargo, wasm-pack, node/npm, python3.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

echo "== wasm compiler =="
wasm-pack build crates/lt-wasm \
  --target web \
  --release \
  --out-dir "$root/site/public/assets/playground/pkg" \
  --out-name lt_wasm

echo "== examples manifest =="
python3 scripts/docs-examples.py

echo "== example gallery =="
cargo run -q --bin lt -- playground
mkdir -p site/public/gallery
cp out/playground/index.html site/public/gallery/index.html

echo "== content checks =="
python3 scripts/docs-check.py

echo "== site =="
(
  cd site
  if [ -d node_modules ]; then
    npm install --no-audit --no-fund
  elif [ -f package-lock.json ]; then
    npm ci --no-audit --no-fund
  else
    npm install --no-audit --no-fund
  fi
  npm run build
)

echo "site built at site/dist/client/index.html"
