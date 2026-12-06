#!/usr/bin/env bash
# Rust conformance: emit every entry and run cargo test.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-$root/out/conformance}"
rm -rf "$out"

if [ -n "${LT_BIN:-}" ]; then
  "$LT_BIN" test -t rs "$root"/tests/conformance/*.lt --out "$out"
else
  cargo run -q --manifest-path "$root/Cargo.toml" --bin lt -- \
    test -t rs "$root"/tests/conformance/*.lt --out "$out"
fi

cargo test --quiet --manifest-path "$out/rs/Cargo.toml"
