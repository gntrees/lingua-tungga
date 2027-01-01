#!/usr/bin/env bash
# Verify every playground case on all targets.
#
#   ./scripts/playground.sh            verify and compare usage.json/evidence.json (read-only)
#   ./scripts/playground.sh --check    same
#   ./scripts/playground.sh --refresh  regenerate playground/usage.json and evidence.json
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

mode="check"
for arg in "$@"; do
  case "$arg" in
    --check) mode="check" ;;
    --refresh) mode="refresh" ;;
    -h|--help)
      sed -n '2,6p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *) echo "playground: unknown argument $arg" >&2; exit 2 ;;
  esac
done

if [ "$mode" = "check" ]; then
  out_dir="$(mktemp -d)"
  trap 'rm -rf "$out_dir"' EXIT
else
  out_dir="$root/playground"
fi
export PLAYGROUND_MODE="$mode"
export PLAYGROUND_OUT_DIR="$out_dir"

if ! command -v go >/dev/null 2>&1 && [ -x /mnt/A29EE2F79EE2C341/tools/go/bin/go ]; then
  export PATH="/mnt/A29EE2F79EE2C341/tools/go/bin:$PATH"
fi
# Local tool cache, only when it exists and is writable. On CI (or any machine
# without it) let the Go toolchain use its default locations.
local_tools="/mnt/A29EE2F79EE2C341/tools"
if [ -z "${GOCACHE:-}" ] && [ -w "$local_tools/go-cache" ]; then
  export GOCACHE="$local_tools/go-cache"
fi
if [ -z "${GOPATH:-}" ] && [ -w "$local_tools/go-path" ]; then
  export GOPATH="$local_tools/go-path"
fi

lt() { cargo run -q --bin lt -- "$@"; }

# `_name.lt` files are import targets for a case, not cases themselves.
cases=(playground/cases/*/[!_]*.lt)
case_count=${#cases[@]}
conformance_count=$(grep -ahE '^[[:space:]]*[a-z_][a-z0-9_]*[[:space:]]*::[[:space:]]*test([[:space:]]*\{|[[:space:]]*$)' tests/conformance/*.lt | wc -l | tr -d ' ')

echo "== playground: ${case_count} cases, ${conformance_count} conformance tests =="
rm -rf out/playground-cases

echo "== TypeScript =="
lt test -t ts "${cases[@]}" --out out/playground-cases --usage
(
  cd out/playground-cases/ts
  # Reuse the conformance install when present so a local --full run needs no
  # network at all.
  if [ -d "$root/out/conformance/ts/node_modules" ]; then
    cp -R "$root/out/conformance/ts/node_modules" ./node_modules
  else
    npm install --prefer-offline --no-audit --no-fund >/dev/null
  fi
  ./node_modules/.bin/tsc -p tsconfig.json
  ./node_modules/.bin/vitest run
)

echo "== Python =="
lt test -t py "${cases[@]}" --out out/playground-cases --usage
(
  cd out/playground-cases/py
  if [ -x "$root/out/conformance/py/.venv/bin/python" ]; then
    cp -R "$root/out/conformance/py/.venv" .venv
  else
    python3 -m venv .venv
  fi
  if ! .venv/bin/python -c "import pytest, mypy" >/dev/null 2>&1; then
    .venv/bin/pip -q install pytest mypy
  fi
  .venv/bin/python -m mypy --strict .
  .venv/bin/python -m pytest -q
)

echo "== Go =="
lt test -t go "${cases[@]}" --out out/playground-cases --usage
(
  cd out/playground-cases/go
  go vet ./...
  go test ./...
)

echo "== C =="
lt test -t c "${cases[@]}" --out out/playground-cases --usage
echo "== Rust =="
lt test -t rs "${cases[@]}" --out out/playground-cases --usage

echo "== conformance suites =="
bash scripts/conformance.sh
bash scripts/conformance-py.sh
bash scripts/conformance-go.sh
bash scripts/conformance-c.sh
bash scripts/conformance-rs.sh

echo "== usage programs =="
python3 - <<'PY'
import json, os, re, subprocess, sys
from datetime import datetime, timezone
from pathlib import Path

root = Path("playground")
here = Path.cwd()
ts_bin = (here / "out/playground-cases/ts/node_modules/.bin/vite-node").resolve()
py_bin = (here / "out/playground-cases/py/.venv/bin/python").resolve()

# The emitted module is named after the package declaration, inside the case's
# group directory. `collections/map.lt` may declare `package map_case`.
cases_to_module = {}
for path in sorted((root / "cases").rglob("*.lt")):
    if path.name.startswith("_"):
        continue
    relative = path.relative_to(root / "cases")
    case_id = str(relative.with_suffix("")).replace(os.sep, "/")
    found = re.search(
        r"^\s*([A-Za-z_][A-Za-z0-9_]*)\s*::\s*package\b", path.read_text(), re.MULTILINE
    )
    if not found:
        print(f"no package declaration in {path}", file=sys.stderr)
        sys.exit(1)
    group = relative.parent.as_posix()
    module = found.group(1) if group == "." else f"{group}/{found.group(1)}"
    cases_to_module[case_id] = module

cases = {}
failures = []
# The C usage programs link one library that contains every case.
c_root = Path("out/playground-cases/c")
build = subprocess.run(["make"], cwd=c_root, capture_output=True, text=True)
if build.returncode != 0:
    print(build.stderr, file=sys.stderr)
    sys.exit(1)

for case, module in cases_to_module.items():
    cases[case] = {}
    for target in ("ts", "py", "go", "c", "rs"):
        if target == "ts":
            command = [str(ts_bin), f"src/{module}.usage.ts"]
            cwd = "out/playground-cases/ts"
        elif target == "py":
            command = [str(py_bin), "-m", f"usage.{module.replace('/', '_')}"]
            cwd = "out/playground-cases/py"
        elif target == "go":
            command = ["go", "run", f"./usage/{module}"]
            cwd = "out/playground-cases/go"
        elif target == "c":
            command = [
                "cc", "-std=c11", "-I.", f"usage/{module}.c",
                "liblt.a", "-lm", "-o", "usage_bin",
            ]
            cwd = "out/playground-cases/c"
        else:
            command = [
                "cargo", "run", "--offline", "--example",
                module.replace("/", "_"),
            ]
            cwd = "out/playground-cases/rs"
        if target == "c":
            build = subprocess.run(command, cwd=cwd, capture_output=True, text=True)
            if build.returncode != 0:
                tail = (build.stderr.strip().splitlines() or [""])[-1]
                cases[case][target] = {"status": "fail", "lines": []}
                failures.append(f"{case} [{target}]: {tail}")
                continue
            run = subprocess.run(["./usage_bin"], cwd=cwd, capture_output=True, text=True)
        else:
            run = subprocess.run(command, cwd=cwd, capture_output=True, text=True)
        status = "pass" if run.returncode == 0 else "fail"
        cases[case][target] = {
            "status": status,
            "lines": run.stdout.splitlines(),
        }
        if status == "fail":
            tail = (run.stderr.strip().splitlines() or [""])[-1]
            failures.append(f"{case} [{target}]: {tail}")

    variants = {}
    for target, run in cases[case].items():
        if run["status"] != "pass":
            continue
        variants.setdefault(tuple(run["lines"]), []).append(target)
    if len(variants) > 1:
        detail = "; ".join(
            f"{','.join(targets)}={list(lines)}" for lines, targets in variants.items()
        )
        failures.append(f"{case}: stdout differs: {detail}")

usage = {
    "schema": 1,
    "generated_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "cases": cases,
}
mode = os.environ["PLAYGROUND_MODE"]
out_path = Path(os.environ["PLAYGROUND_OUT_DIR"]) / "usage.json"
out_path.write_text(json.dumps(usage, indent=2) + "\n")
if failures:
    for failure in failures:
        print(f"usage failed: {failure}", file=sys.stderr)
    sys.exit(1)
if mode == "check":
    committed = root / "usage.json"
    if not committed.is_file():
        print("playground: playground/usage.json is missing; run ./scripts/playground.sh --refresh", file=sys.stderr)
        sys.exit(1)

    def normalized(path):
        data = json.loads(path.read_text())
        data.pop("generated_at", None)
        data.pop("git", None)
        data.pop("tools", None)
        return data

    if normalized(out_path) != normalized(committed):
        print("playground: playground/usage.json is stale; run ./scripts/playground.sh --refresh", file=sys.stderr)
        sys.exit(1)
    print(f"playground/usage.json matches committed evidence ({len(cases_to_module)} cases x 5 targets)")
else:
    print(f"wrote playground/usage.json ({len(cases_to_module)} cases x 5 targets)")
PY

echo "== evidence =="
python3 - "$case_count" "$conformance_count" <<'PY'
import json, os, re, subprocess, sys
from datetime import datetime, timezone
from pathlib import Path

case_count = int(sys.argv[1])
conformance = int(sys.argv[2])
root = Path("playground")
ids = []
for path in sorted((root / "cases").rglob("*.lt")):
    if path.name.startswith("_"):
        continue
    ids.append(str(path.relative_to(root / "cases").with_suffix("")).replace(os.sep, "/"))

def version(command):
    try:
        out = subprocess.run(command, capture_output=True, text=True, check=True).stdout.strip()
        return out.splitlines()[0] if out else ""
    except Exception:
        return "unknown"

try:
    commit = subprocess.run(["git", "rev-parse", "--short", "HEAD"], capture_output=True, text=True, check=True).stdout.strip()
    dirty = bool(subprocess.run(["git", "status", "--porcelain"], capture_output=True, text=True).stdout.strip())
except Exception:
    commit, dirty = "", False

evidence = {
    "schema": 1,
    "generated_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "git": {"commit": commit, "dirty": dirty},
    "tools": {
        "rustc": version(["rustc", "--version"]),
        "cc": version(["cc", "--version"]),
        "node": version(["node", "--version"]),
        "python": version(["python3", "--version"]),
        "go": version(["go", "version"]),
    },
    "targets": {
        "ts": {
            "suite": "vitest",
            "cases": case_count,
            "passed": case_count,
            "conformance": conformance,
            "conformance_passed": conformance,
        },
        "py": {
            "suite": "pytest+mypy",
            "cases": case_count,
            "passed": case_count,
            "conformance": conformance,
            "conformance_passed": conformance,
        },
        "go": {
            "suite": "go test+vet",
            "cases": case_count,
            "passed": case_count,
            "conformance": conformance,
            "conformance_passed": conformance,
        },
        "c": {
            "suite": "cc+run usage",
            "cases": case_count,
            "passed": case_count,
            "conformance": conformance,
            "conformance_passed": conformance,
        },
        "rs": {
            "suite": "cargo run --example",
            "cases": case_count,
            "passed": case_count,
            "conformance": conformance,
            "conformance_passed": conformance,
        },
    },
    "case_targets": ["ts", "py", "go", "c", "rs"],
    "cases": {
        case: {"ts": True, "py": True, "go": True, "c": True, "rs": True}
        for case in ids
    },
}
mode = os.environ["PLAYGROUND_MODE"]
out_path = Path(os.environ["PLAYGROUND_OUT_DIR"]) / "evidence.json"
out_path.write_text(json.dumps(evidence, indent=2) + "\n")
if mode == "check":
    committed = root / "evidence.json"
    if not committed.is_file():
        print("playground: playground/evidence.json is missing; run ./scripts/playground.sh --refresh", file=sys.stderr)
        sys.exit(1)

    def normalized(path):
        data = json.loads(path.read_text())
        data.pop("generated_at", None)
        data.pop("git", None)
        data.pop("tools", None)
        return data

    if normalized(out_path) != normalized(committed):
        print("playground: playground/evidence.json is stale; run ./scripts/playground.sh --refresh", file=sys.stderr)
        sys.exit(1)
    print(f"playground/evidence.json matches committed evidence ({len(ids)} cases)")
else:
    print(f"wrote playground/evidence.json ({len(ids)} cases)")
PY

lt playground
