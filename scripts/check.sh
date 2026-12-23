#!/usr/bin/env bash
# Full local gate. CI only runs the fast subset; run this before a release or
# when you touched the emitters.
#
#   ./scripts/check.sh            fmt + clippy + test
#   ./scripts/check.sh --full     + C/Rust consumers + five-target conformance (read-only)
#   ./scripts/check.sh --refresh  same as --full, regenerates playground usage/evidence
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

full=0
refresh=0
for arg in "$@"; do
  case "$arg" in
    --full) full=1 ;;
    --refresh) full=1; refresh=1 ;;
    -h|--help) sed -n '2,7p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "check: unknown argument $arg" >&2; exit 2 ;;
  esac
done

echo "== fmt =="
cargo fmt --all --check

echo "== clippy =="
cargo clippy --workspace --all-targets -- -D warnings

echo "== test =="
cargo test --workspace

if [ "$full" -eq 1 ]; then
  echo "== ownership differential =="
  # The ownership pass rewrites build-up loops to in-place builtins. Emitting
  # the same corpus with `--no-ownership` must behave identically.
  bash scripts/ownership-differential.sh
  echo "== C consumer (c) =="
  bash scripts/example-c.sh
  echo "== C consumer (rs) =="
  bash scripts/example-rs.sh
  echo "== playground (five conformance suites + cases) =="
  if [ "$refresh" -eq 1 ]; then
    bash scripts/playground.sh --refresh
  else
    bash scripts/playground.sh --check
  fi
else
  echo
  echo "skipped conformance and playground; rerun with --full"
fi
