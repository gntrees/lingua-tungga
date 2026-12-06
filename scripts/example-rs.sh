#!/usr/bin/env bash
# Compile the same plain C consumer against the generated Rust `api` surface.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-$root/out/example-rs}"
rm -rf "$out"

if [ -n "${LT_BIN:-}" ]; then
  "$LT_BIN" build -t rs "$root/tests/surface/shop.lt" --out "$out"
else
  cargo run -q --manifest-path "$root/Cargo.toml" --bin lt -- \
    build -t rs "$root/tests/surface/shop.lt" --out "$out"
fi

cargo build --quiet --release --manifest-path "$out/rs/Cargo.toml"
cc -std=c11 -Wall -Wextra -I "$out/rs" \
  "$root/examples/c/consumer.c" "$out/rs/target/release/liblingua_tungga_out.a" \
  -lpthread -ldl -lm -o "$out/rs/consumer"
"$out/rs/consumer"
