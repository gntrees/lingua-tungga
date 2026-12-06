#!/usr/bin/env bash
# Build the Rust staticlib and link a plain C caller against it.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
cargo build --quiet --release --manifest-path "$here/Cargo.toml"

lib="$here/target/release/libshop_abi.a"
out="$here/target/release/consumer"
cc -std=c11 -Wall -Wextra -I "$here/include" "$here/consumer.c" "$lib" \
  -lpthread -ldl -lm -o "$out"
"$out"
