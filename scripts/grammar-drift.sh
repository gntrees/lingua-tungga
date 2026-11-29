#!/usr/bin/env bash
# Parse every .lt file in the repository with the tree-sitter grammar and fail
# when a file does not parse cleanly. This is the guard against the grammar
# drifting away from the compiler's syntax.
#
# Requires the tree-sitter CLI (`npm install -g tree-sitter-cli` or
# `cargo install tree-sitter-cli`). Generated parser sources are not committed,
# so run `npm install && npx tree-sitter generate` once in the grammar dir.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
grammar="$root/editors/tree-sitter-lingua-tungga"

ts_bin=""
if command -v tree-sitter >/dev/null 2>&1; then
  ts_bin="$(command -v tree-sitter)"
elif [ -x "$grammar/node_modules/.bin/tree-sitter" ]; then
  ts_bin="$grammar/node_modules/.bin/tree-sitter"
fi
if [ -z "$ts_bin" ]; then
  echo "grammar-drift: SKIP — tree-sitter CLI not installed" >&2
  exit 0
fi
if [ ! -f "$grammar/src/parser.c" ]; then
  echo "grammar-drift: SKIP — run (cd $grammar && npm install && npx tree-sitter generate)" >&2
  exit 0
fi

allowlist="$grammar/known-failures.txt"
is_known() {
  [ -f "$allowlist" ] && grep -qxF "${1#$root/}" "$allowlist"
}

failed=0
count=0
known=0
while IFS= read -r file; do
  count=$((count + 1))
  if is_known "$file"; then
    known=$((known + 1))
    continue
  fi
  if ! (cd "$grammar" && "$ts_bin" parse --quiet "$file") >/dev/null 2>&1; then
    echo "grammar-drift: parse failed — ${file#$root/}" >&2
    (cd "$grammar" && "$ts_bin" parse "$file" 2>&1 | grep -m3 -E "ERROR|MISSING") >&2 || true
    failed=$((failed + 1))
  fi
done < <(find "$root/tests" "$root/examples" "$root/playground" "$root/bench" \
  -name '*.lt' -type f 2>/dev/null | sort)

if [ "$failed" -gt 0 ]; then
  echo "grammar-drift: $failed of $count files did not parse" >&2
  exit 1
fi
echo "grammar-drift: $count files parsed ($known known failures skipped)"
