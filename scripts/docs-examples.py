#!/usr/bin/env python3
"""Build the playground example manifest from the executable cases.

Every entry in the manifest comes from `playground/cases` or
`playground/diagnostics`; nothing is hand-copied. A case's sibling `_*.lt`
files are included so imports resolve in the browser.
"""

import json
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CASES = ROOT / "playground" / "cases"
DIAGNOSTICS = ROOT / "playground" / "diagnostics"
OUT = ROOT / "site" / "public" / "assets" / "playground" / "examples.json"


def meta_for(path: Path) -> dict:
    meta_path = path.with_suffix(".toml")
    if not meta_path.is_file():
        return {}
    with meta_path.open("rb") as handle:
        return tomllib.load(handle)


def entry_for(path: Path) -> dict:
    group = path.parent.name if path.parent != CASES else "root"
    files = {path.name: path.read_text()}
    for support in sorted(path.parent.glob("_*.lt")):
        files[support.name] = support.read_text()
    meta = meta_for(path)
    return {
        "id": str(path.relative_to(CASES).with_suffix("")).replace("\\", "/"),
        "group": group,
        "title": meta.get("title") or path.stem.replace("_", " "),
        "why": meta.get("why", ""),
        "feature": meta.get("feature", ""),
        "spec": meta.get("spec", ""),
        "kind": "case",
        "entry": path.name,
        "files": files,
    }


def diagnostic_for(path: Path) -> dict:
    meta = meta_for(path)
    return {
        "id": "diagnostics/" + path.stem,
        "group": "diagnostics",
        "title": meta.get("title") or path.stem.replace("_", " "),
        "why": meta.get("why", ""),
        "feature": meta.get("feature", "diagnostics/strict"),
        "spec": meta.get("spec", "#15"),
        "kind": "diagnostic",
        "expect": meta.get("expect", ""),
        "entry": path.name,
        "files": {path.name: path.read_text()},
    }


def main() -> int:
    if not CASES.is_dir():
        print(f"missing {CASES}", file=sys.stderr)
        return 1

    examples = []
    for path in sorted(CASES.rglob("*.lt")):
        if path.name.startswith("_"):
            continue
        if path.with_suffix(".toml").is_file() or path.name:
            examples.append(entry_for(path))

    if DIAGNOSTICS.is_dir():
        for path in sorted(DIAGNOSTICS.glob("*.lt")):
            examples.append(diagnostic_for(path))

    examples.sort(key=lambda item: (item["group"], item["id"]))
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(examples, indent=2) + "\n")
    print(f"wrote {OUT.relative_to(ROOT)} ({len(examples)} examples)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
