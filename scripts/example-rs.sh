#!/usr/bin/env bash
# Build a native Rust example against the generated `api` surface.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-$root/out/example-rs}"
rm -rf "$out"

if [ -n "${LT_BIN:-}" ]; then
  "$LT_BIN" test -t rs --usage "$root/tests/surface/shop.lt" --out "$out"
else
  cargo run -q --manifest-path "$root/Cargo.toml" --bin lt -- \
    test -t rs --usage "$root/tests/surface/shop.lt" --out "$out"
fi

cargo test --quiet --manifest-path "$out/rs/Cargo.toml"
if [ -f "$out/rs/examples/shop.rs" ]; then
  cargo run --quiet --manifest-path "$out/rs/Cargo.toml" --example shop >/dev/null
fi
