#!/usr/bin/env bash
# Runtime benchmark: emit bench/bench.lt for every target and time its usage
# program. Sizes are compiled in; run this on an idle machine.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
out="$root/out/bench"
rm -rf "$out"

lt() { cargo run -q --bin lt -- "$@"; }

for target in ts py go rs c; do
  lt test -t "$target" bench/bench.lt --out "$out" --usage >/dev/null
done

if [ -d "$root/out/conformance/ts/node_modules" ]; then
  cp -R "$root/out/conformance/ts/node_modules" "$out/ts/node_modules"
elif [ -d "$root/out/playground-cases/ts/node_modules" ]; then
  cp -R "$root/out/playground-cases/ts/node_modules" "$out/ts/node_modules"
else
  echo "bench: missing ts node_modules (run scripts/conformance.sh or scripts/playground.sh first)" >&2
  exit 1
fi
python="$root/out/conformance/py/.venv/bin/python"
if [ ! -x "$python" ]; then
  python="$(command -v python3)"
fi
if ! command -v go >/dev/null 2>&1 && [ -x /mnt/A29EE2F79EE2C341/tools/go/bin/go ]; then
  export PATH="/mnt/A29EE2F79EE2C341/tools/go/bin:$PATH"
fi

(cd "$out/go" && go build -o bench_usage ./usage/bench)
(cd "$out/rs" && cargo build -q --release --example bench)
(cd "$out/c" && cc -std=c11 -O2 -I. lt_*.c usage/bench.c -lm -o bench_usage)

time_best() {
  local label="$1"
  shift
  local best=""
  for _ in 1 2 3; do
    local start end elapsed
    start=$(date +%s%N)
    "$@" >/dev/null
    end=$(date +%s%N)
    elapsed=$(( (end - start) / 1000000 ))
    if [ -z "$best" ] || [ "$elapsed" -lt "$best" ]; then
      best="$elapsed"
    fi
  done
  printf '%-4s %6s ms\n' "$label" "$best"
}

echo "bench/bench.lt (best of 3)"
time_best ts sh -c "cd '$out/ts' && ./node_modules/.bin/vite-node src/bench.usage.ts"
time_best py sh -c "cd '$out/py' && '$python' -m usage.bench"
time_best go sh -c "cd '$out/go' && ./bench_usage"
time_best rs sh -c "cd '$out/rs' && ./target/release/examples/bench"
time_best c sh -c "cd '$out/c' && ./bench_usage"
