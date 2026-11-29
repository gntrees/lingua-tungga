#!/usr/bin/env bash
# Build the Zed extension's Rust half and place it next to extension.toml.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
dir="$root/editors/zed"

if ! rustup target list --installed 2>/dev/null | grep -qx wasm32-wasip2; then
  rustup target add wasm32-wasip2
fi

(cd "$dir" && cargo build --release --target wasm32-wasip2)
cp "$dir/target/wasm32-wasip2/release/lingua_tungga.wasm" "$dir/extension.wasm"
echo "zed-extension-wasm: wrote editors/zed/extension.wasm"
