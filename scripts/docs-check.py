#!/usr/bin/env python3
"""Cheap documentation checks that do not need a browser.

- Every `{{#include path}}` resolves.
- Every local Markdown link resolves to a file in `docs/`.
- No public page contains common Indonesian function words.
- Required site files exist.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / "docs"
INCLUDE_RE = re.compile(r"\{\{#include\s+([^}\s:]+)")
LINK_RE = re.compile(r"\[[^\]]*\]\(([^)]+)\)")
INDONESIAN = re.compile(
    r"\b(dan|yang|dengan|untuk|adalah|tidak|bisa|harus|dari|ke|ini|itu|pada|dalam|atau|sebagai)\b",
    re.IGNORECASE,
)



def fail(message: str) -> None:
    print(f"docs-check: {message}", file=sys.stderr)
    raise SystemExit(1)


def check_includes() -> int:
    count = 0
    for page in sorted(DOCS.rglob("*.md")):
        text = page.read_text()
        for match in INCLUDE_RE.finditer(text):
            target = (page.parent / match.group(1)).resolve()
            if not target.is_file():
                fail(f"{page.relative_to(ROOT)} includes missing {match.group(1)}")
            count += 1
    return count


def check_links() -> int:
    count = 0
    for page in sorted(DOCS.rglob("*.md")):
        text = page.read_text()
        for match in LINK_RE.finditer(text):
            link = match.group(1).split("#", 1)[0]
            if not link or "://" in link or link.startswith(("mailto:", "/")):
                continue
            if link.endswith(".md") or "/" in link or link.endswith(".ebnf"):
                target = (page.parent / link).resolve()
                if not target.exists():
                    fail(f"{page.relative_to(ROOT)} links to missing {link}")
                count += 1
    return count


def check_language() -> int:
    roots = [
        DOCS,
        ROOT / "README.md",
        ROOT / "PLAN.md",
        ROOT / "CHANGELOG.md",
        ROOT / "editors",
        ROOT / "engineering",
    ]
    pages = []
    for root in roots:
        if root.is_dir():
            pages.extend(sorted(root.rglob("*.md")))
        elif root.is_file():
            pages.append(root)
    count = 0
    for page in pages:
        if page.name == "SUMMARY.md":
            continue
        text = page.read_text()
        for line_no, line in enumerate(text.splitlines(), 1):
            if line.lstrip().startswith(("#", "|", "```", "{{#include")):
                continue
            found = INDONESIAN.search(line)
            if found:
                fail(
                    f"{page.relative_to(ROOT)}:{line_no} contains Indonesian word "
                    f"`{found.group(1)}`"
                )
        count += 1
    return count


def check_required() -> None:
    required = [
        ROOT / "site" / "package.json",
        ROOT / "site" / "vite.config.ts",
        ROOT / "site" / "src" / "App.tsx",
        ROOT / "site" / "public" / "akasia.svg",
        ROOT / "site" / "public" / "favicon.svg",
        DOCS / "SUMMARY.md",
        DOCS / "index.md",
        DOCS / "spec.md",
        DOCS / "stdlib.md",
        DOCS / "cli.md",
        DOCS / "CNAME",
    ]
    for path in required:
        if not path.is_file():
            fail(f"missing {path.relative_to(ROOT)}")


def main() -> int:
    check_required()
    includes = check_includes()
    links = check_links()
    pages = check_language()
    print(f"docs-check: {includes} includes, {links} links, {pages} pages")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
