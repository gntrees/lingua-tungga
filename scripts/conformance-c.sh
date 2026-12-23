#!/usr/bin/env bash
# C conformance: emit every entry, compile with cc, run the test binary.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-$root/out/conformance}"
flags="${LT_EXTRA_FLAGS:-}"
rm -rf "$out"

if [ -n "${LT_BIN:-}" ]; then
  "$LT_BIN" test -t c $flags "$root"/tests/conformance/*.lt --out "$out"
else
  cargo run -q --manifest-path "$root/Cargo.toml" --bin lt -- \
    test -t c "$root"/tests/conformance/*.lt --out "$out"
fi

cd "$out/c"
mapfile -t sources < <(find . -name '*.c' -print | sort)
cc -std=c11 -O2 -Wall -Wextra -I. "${sources[@]}" -lm -o tests
./tests
