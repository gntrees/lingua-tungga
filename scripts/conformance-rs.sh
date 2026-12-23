#!/usr/bin/env bash
# Rust conformance: emit every entry and run cargo test.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-$root/out/conformance}"
flags="${LT_EXTRA_FLAGS:-}"
rm -rf "$out"

sources=("$root"/tests/conformance/*.lt)
if [ -d "$root/tests/conformance-rs" ]; then
  sources+=("$root"/tests/conformance-rs/*.lt)
fi

if [ -n "${LT_BIN:-}" ]; then
  "$LT_BIN" test -t rs $flags "${sources[@]}" --out "$out"
else
  cargo run -q --manifest-path "$root/Cargo.toml" --bin lt -- \
    test -t rs $flags "${sources[@]}" --out "$out"
fi

cargo test --quiet --manifest-path "$out/rs/Cargo.toml"
