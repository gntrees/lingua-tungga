#!/usr/bin/env bash
# Compile a hand-written C consumer against the generated `api` surface.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-$root/out/example-c}"
rm -rf "$out"

if [ -n "${LT_BIN:-}" ]; then
  "$LT_BIN" build -t c "$root/tests/surface/shop.lt" --out "$out"
else
  cargo run -q --manifest-path "$root/Cargo.toml" --bin lt -- \
    build -t c "$root/tests/surface/shop.lt" --out "$out"
fi

cc -std=c11 -Wall -Wextra -Werror -I "$out/c" \
  "$out/c/lt_runtime.c" "$out/c/lt_fixed.c" "$out/c/lt_gen.c" "$root/examples/c/consumer.c" \
  -lm -o "$out/c/consumer"
"$out/c/consumer"
