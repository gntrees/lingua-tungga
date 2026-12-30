#!/usr/bin/env bash
# Verify the ownership pass is invisible: emit and run the conformance corpus
# twice — once with the pass, once with `--no-ownership` — on every target.
# `scripts/check.sh --full` runs this; CI runs it in the nightly job.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

targets="${OWNERSHIP_TARGETS:-ts py go c rs}"
mkdir -p "$root/out/ownership"

for target in $targets; do
  case "$target" in
    ts) runner="scripts/conformance.sh" ;;
    py) runner="scripts/conformance-py.sh" ;;
    go) runner="scripts/conformance-go.sh" ;;
    c) runner="scripts/conformance-c.sh" ;;
    rs) runner="scripts/conformance-rs.sh" ;;
    *) echo "ownership: unknown target $target" >&2; exit 2 ;;
  esac
  for mode in on off; do
    if [ "$mode" = off ]; then
      export LT_EXTRA_FLAGS="--no-ownership"
    else
      export LT_EXTRA_FLAGS=""
    fi
    out="$root/out/ownership/$target-$mode"
    echo "ownership: $target ($mode)"
    if ! bash "$runner" "$out" >"$out.log" 2>&1; then
      echo "ownership: $target ($mode) failed; see $out.log" >&2
      tail -20 "$out.log" >&2
      exit 1
    fi
  done
done
echo "ownership: both forms agree on $targets"
