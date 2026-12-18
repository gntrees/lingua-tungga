#!/usr/bin/env python3
"""One-off migration of old LT declaration syntax to the Jai-style syntax.

This is a standalone, stdlib-only codemod for the pre-1.0 syntax cut described
in engineering/jai-syntax-plan.md (Slice B).  It rewrites all old package,
type, function, binding, destructuring, test, lambda, function-type, and import
forms.  Comments, strings, templates, and JSX are left untouched (templates are
treated as opaque, so code inside `${...}` is not rewritten).

Usage:
    python3 scripts/migrate_syntax.py [--check] [PATH ...]

PATH may be files or directories (searched recursively for *.lt).  With no
paths, the repository corpus directories are used.  --check (alias
--dry-run) reports files that would change and exits non-zero without writing.
The rewrite is designed to be idempotent on already-migrated code.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path
from typing import List, Optional, Tuple


# ---------------------------------------------------------------------------
# Tokenizer
# ---------------------------------------------------------------------------


class Token:
    __slots__ = ("kind", "text", "start", "end", "line")

    def __init__(self, kind: str, text: str, start: int, end: int, line: int):
        self.kind = kind
        self.text = text
        self.start = start
        self.end = end
        self.line = line

    def __repr__(self) -> str:  # pragma: no cover - debugging aid
        return f"Token({self.kind!r}, {self.text!r}, {self.start}:{self.end})"


_MULTI_PUNCT = (
    "::",
    ":=",
    "->",
    "=>",
    "==",
    "!=",
    "<=",
    ">=",
    "&&",
    "||",
    "..",
    "?.",
)


def _scan_string(src: str, i: int) -> int:
    """Scan a double-quoted string starting at i, returning the end offset."""
    n = len(src)
    j = i + 1
    while j < n:
        c = src[j]
        if c == "\\":
            j += 2
        elif c == '"':
            return j + 1
        else:
            j += 1
    return n


def _scan_template(src: str, i: int) -> int:
    """Scan a backtick template (including nested `${...}`) from i."""
    n = len(src)
    j = i + 1
    while j < n:
        c = src[j]
        if c == "\\":
            j += 2
        elif c == "`":
            return j + 1
        elif c == "$" and j + 1 < n and src[j + 1] == "{":
            j += 2
            depth = 1
            while j < n and depth > 0:
                c2 = src[j]
                if c2 == '"':
                    j = _scan_string(src, j)
                elif c2 == "`":
                    j = _scan_template(src, j)
                elif c2 == "/" and j + 1 < n and src[j + 1] == "/":
                    j += 2
                    while j < n and src[j] != "\n":
                        j += 1
                elif c2 == "/" and j + 1 < n and src[j + 1] == "*":
                    j += 2
                    while j + 1 < n and not (src[j] == "*" and src[j + 1] == "/"):
                        j += 1
                    j = min(n, j + 2)
                elif c2 == "{":
                    depth += 1
                    j += 1
                elif c2 == "}":
                    depth -= 1
                    j += 1
                else:
                    j += 1
        else:
            j += 1
    return n


def tokenize(src: str) -> List[Token]:
    """Return significant tokens; whitespace and comments are skipped.

    Strings, templates, and comments are recognized first so keyword text
    inside them is never treated as code.
    """
    toks: List[Token] = []
    i = 0
    n = len(src)
    line = 1

    def advance_line(chunk: str) -> None:
        nonlocal line
        line += chunk.count("\n")

    while i < n:
        c = src[i]
        if c.isspace():
            j = i + 1
            while j < n and src[j].isspace():
                j += 1
            advance_line(src[i:j])
            i = j
            continue
        if c == "/" and i + 1 < n and src[i + 1] == "/":
            j = i + 2
            while j < n and src[j] != "\n":
                j += 1
            advance_line(src[i:j])
            i = j
            continue
        if c == "/" and i + 1 < n and src[i + 1] == "*":
            j = i + 2
            while j + 1 < n and not (src[j] == "*" and src[j + 1] == "/"):
                j += 1
            j = min(n, j + 2)
            advance_line(src[i:j])
            i = j
            continue
        if c == '"':
            j = _scan_string(src, i)
            text = src[i:j]
            toks.append(Token("string", text, i, j, line))
            advance_line(text)
            i = j
            continue
        if c == "`":
            j = _scan_template(src, i)
            text = src[i:j]
            toks.append(Token("template", text, i, j, line))
            advance_line(text)
            i = j
            continue
        if c.isalpha() or c == "_":
            j = i + 1
            while j < n and (src[j].isalnum() or src[j] == "_"):
                j += 1
            text = src[i:j]
            toks.append(Token("ident", text, i, j, line))
            i = j
            continue
        if c.isdigit():
            j = i + 1
            while j < n and (src[j].isalnum() or src[j] == "_"):
                j += 1
            text = src[i:j]
            toks.append(Token("number", text, i, j, line))
            i = j
            continue
        matched = None
        for p in _MULTI_PUNCT:
            if src.startswith(p, i):
                matched = p
                break
        if matched is not None:
            j = i + len(matched)
            toks.append(Token("punct", matched, i, j, line))
            i = j
            continue
        toks.append(Token("punct", c, i, i + 1, line))
        i += 1
    return toks


# ---------------------------------------------------------------------------
# Edit helpers
# ---------------------------------------------------------------------------


def apply_edits(src: str, edits: List[Tuple[int, int, str]]) -> str:
    if not edits:
        return src
    edits = sorted(edits, key=lambda e: (e[0], e[1]))
    out: List[str] = []
    pos = 0
    for start, end, repl in edits:
        if start < pos:
            raise ValueError(f"overlapping edits at {start} (already at {pos})")
        if start > end:
            raise ValueError(f"invalid edit span {start}:{end}")
        out.append(src[pos:start])
        out.append(repl)
        pos = end
    out.append(src[pos:])
    return "".join(out)


def matching_token(toks: List[Token], start: int, open_text: str, close_text: str) -> Optional[int]:
    """Return index of the matching closer for toks[start] (an opener)."""
    if start >= len(toks) or toks[start].text != open_text:
        return None
    depth = 0
    for i in range(start, len(toks)):
        if toks[i].text == open_text:
            depth += 1
        elif toks[i].text == close_text:
            depth -= 1
            if depth == 0:
                return i
    return None


def matching_angle(toks: List[Token], start: int) -> Optional[int]:
    if start >= len(toks) or toks[start].text != "<":
        return None
    depth = 0
    for i in range(start, len(toks)):
        t = toks[i].text
        if t == "<":
            depth += 1
        elif t == ">":
            depth -= 1
            if depth == 0:
                return i
        elif t in (";", "{"):
            return None
    return None


def modifier_prefix(toks: List[Token], keyword_index: int) -> Tuple[int, str]:
    """Return (start_token_index, canonical modifier prefix) before a keyword."""
    j = keyword_index
    has_api = False
    has_export = False
    while j > 0 and toks[j - 1].text in ("api", "export"):
        j -= 1
        if toks[j].text == "api":
            has_api = True
        elif toks[j].text == "export":
            has_export = True
    if j > 0 and toks[j - 1].text == "::":
        # Already new-style declaration; modifiers are on the LHS of `::`.
        return keyword_index, ""
    prefix = ""
    if has_export:
        prefix += "export "
    if has_api:
        prefix += "api "
    return j, prefix


# ---------------------------------------------------------------------------
# Pass 1: package headers
# ---------------------------------------------------------------------------


def migrate_packages(src: str) -> str:
    toks = tokenize(src)
    edits: List[Tuple[int, int, str]] = []
    for i, tok in enumerate(toks):
        if tok.text != "package":
            continue
        if i > 0 and toks[i - 1].text == "::":
            continue
        if i + 2 >= len(toks):
            continue
        name = toks[i + 1]
        if name.kind != "ident" or toks[i + 2].text != "{":
            continue
        edits.append((tok.start, name.end, f"{name.text} :: package"))
    return apply_edits(src, edits)


# ---------------------------------------------------------------------------
# Pass 2: struct / enum / handle declarations
# ---------------------------------------------------------------------------


def migrate_types(src: str) -> str:
    toks = tokenize(src)
    edits: List[Tuple[int, int, str]] = []
    i = 0
    while i < len(toks):
        tok = toks[i]
        if tok.text not in ("struct", "enum", "handle"):
            i += 1
            continue
        if i > 0 and toks[i - 1].text == "::":
            i += 1
            continue
        if i + 1 >= len(toks) or toks[i + 1].kind != "ident":
            i += 1
            continue
        name_idx = i + 1
        name_tok = toks[name_idx]
        header_last_idx = name_idx
        if tok.text in ("struct", "enum"):
            next_idx = name_idx + 1
            if next_idx < len(toks) and toks[next_idx].text == "<":
                close = matching_angle(toks, next_idx)
                if close is None:
                    i += 1
                    continue
                header_last_idx = close
                next_idx = close + 1
            if next_idx >= len(toks) or toks[next_idx].text != "{":
                i += 1
                continue
        j, mods = modifier_prefix(toks, i)
        header_end = toks[header_last_idx].end
        header_text = src[name_tok.start:header_end]
        repl = f"{mods}{header_text} :: {tok.text}"
        edits.append((toks[j].start, header_end, repl))
        i = header_last_idx + 1
    return apply_edits(src, edits)


# ---------------------------------------------------------------------------
# Pass 3: imports
# ---------------------------------------------------------------------------


def parse_import_entry(
    toks: List[Token], pos: int, limit: int
) -> Optional[Tuple[dict, int, int, int]]:
    """Parse one old import entry starting at toks[pos].

    Returns (entry, next_pos, start_idx, end_idx_exclusive) or None.  Does not
    consume a leading `import` keyword or trailing `export`.
    """
    if pos >= limit:
        return None
    start_idx = pos
    pkg_tok = toks[pos]
    if pkg_tok.kind != "ident":
        return None
    package = pkg_tok.text
    pos += 1

    alias = None
    if pos < limit and toks[pos].text == "as":
        pos += 1
        if pos >= limit or toks[pos].kind != "ident":
            return None
        alias = toks[pos].text
        pos += 1

    items: List[Tuple[str, Optional[str]]] = []
    if pos < limit and toks[pos].text == "{":
        open_idx = pos
        close = matching_token(toks, open_idx, "{", "}")
        if close is None or close >= limit:
            return None
        pos = open_idx + 1
        while pos < close:
            if toks[pos].kind != "ident":
                return None
            item_name = toks[pos].text
            pos += 1
            item_alias = None
            if pos < close and toks[pos].text == "as":
                pos += 1
                if pos >= close or toks[pos].kind != "ident":
                    return None
                item_alias = toks[pos].text
                pos += 1
            items.append((item_name, item_alias))
            if pos < close and toks[pos].text == ",":
                pos += 1
                continue
            if pos < close:
                return None
        pos = close + 1

    from_key = None
    source_explicit = alias is not None
    if pos < limit and toks[pos].text == "from":
        pos += 1
        if pos >= limit or toks[pos].kind not in ("string", "template"):
            return None
        from_key = toks[pos].text
        pos += 1
    elif pos < limit and toks[pos].kind in ("string", "template"):
        # Legacy v3 trailing path string: turn it into a `from` key so the
        # result has the new grammar shape.
        from_key = toks[pos].text
        pos += 1
        source_explicit = source_explicit  # unchanged; binding == package

    entry = {
        "package": package,
        "alias": alias,
        "items": items,
        "from": from_key,
        "export": False,
        "source_explicit": source_explicit,
    }
    return entry, pos, start_idx, pos


def format_new_import(entry: dict) -> str:
    prefix = "export " if entry.get("export") else ""
    binding = entry["alias"] or entry["package"]
    items = entry["items"]
    if items:
        rendered = []
        for name, alias in items:
            if alias:
                rendered.append(f"{alias} :: {name}")
            else:
                rendered.append(name)
        head = f"{binding} {{ {', '.join(rendered)} }}"
    else:
        head = binding
    out = f"{prefix}{head} :: import"
    if entry["alias"] is not None:
        out += " " + entry["package"]
    if entry["from"] is not None:
        out += " from " + entry["from"]
    return out


def migrate_imports(src: str) -> str:
    toks = tokenize(src)
    edits: List[Tuple[int, int, str]] = []
    i = 0
    while i < len(toks):
        tok = toks[i]
        if tok.text != "import" or (i > 0 and toks[i - 1].text == "::"):
            i += 1
            continue

        export_idx = None
        if i > 0 and toks[i - 1].text == "export":
            export_idx = i - 1
        prefix_start = toks[export_idx].start if export_idx is not None else tok.start

        # Import group: import ( ... ) -> flatten entries one per line.
        if i + 1 < len(toks) and toks[i + 1].text == "(":
            open_idx = i + 1
            close_idx = matching_token(toks, open_idx, "(", ")")
            if close_idx is None:
                i += 1
                continue
            entries = []
            pos = open_idx + 1
            group_ok = True
            while pos < close_idx:
                parsed = parse_import_entry(toks, pos, close_idx)
                if parsed is None:
                    group_ok = False
                    break
                entry, next_pos, start_idx, end_idx = parsed
                entry["export"] = export_idx is not None
                entry["start"] = toks[start_idx].start
                entry["end"] = toks[end_idx - 1].end
                entries.append(entry)
                pos = next_pos
            if not group_ok:
                i = close_idx + 1
                continue

            inner_start = toks[open_idx].end
            inner_end = toks[close_idx].start
            inner = src[inner_start:inner_end]
            inner_edits = [
                (e["start"] - inner_start, e["end"] - inner_start, format_new_import(e))
                for e in entries
            ]
            inner_new = apply_edits(inner, inner_edits)
            lines = inner_new.split("\n")
            while lines and lines[0].strip() == "":
                lines.pop(0)
            while lines and lines[-1].strip() == "":
                lines.pop()

            line_start = src.rfind("\n", 0, prefix_start) + 1
            before = src[line_start:prefix_start]
            base_indent = before if before.strip() == "" else ""
            out_lines: List[str] = []
            for idx, line in enumerate(lines):
                stripped = line.strip()
                if stripped == "":
                    out_lines.append("")
                elif idx == 0:
                    out_lines.append(stripped)
                else:
                    out_lines.append(base_indent + stripped)
            edits.append((prefix_start, toks[close_idx].end, "\n".join(out_lines)))
            i = close_idx + 1
            continue

        parsed = parse_import_entry(toks, i + 1, len(toks))
        if parsed is None:
            i += 1
            continue
        entry, next_pos, start_idx, end_idx = parsed
        entry["export"] = export_idx is not None
        repl = format_new_import(entry)
        edits.append((prefix_start, toks[end_idx - 1].end, repl))
        i = end_idx
    return apply_edits(src, edits)


# ---------------------------------------------------------------------------
# Pass 4: named functions, then lambdas and function types
# ---------------------------------------------------------------------------


def migrate_named_functions(src: str) -> str:
    toks = tokenize(src)
    edits: List[Tuple[int, int, str]] = []
    i = 0
    while i < len(toks):
        tok = toks[i]
        if tok.text != "fn":
            i += 1
            continue
        if i > 0 and toks[i - 1].text == "::":
            i += 1
            continue
        if i + 1 >= len(toks) or toks[i + 1].kind != "ident":
            i += 1
            continue
        name_idx = i + 1
        next_idx = name_idx + 1
        header_last_idx = name_idx
        if next_idx < len(toks) and toks[next_idx].text == "<":
            close = matching_angle(toks, next_idx)
            if close is None:
                i += 1
                continue
            header_last_idx = close
            next_idx = close + 1
        if next_idx >= len(toks) or toks[next_idx].text != "(":
            i += 1
            continue
        j, mods = modifier_prefix(toks, i)
        header_end = toks[header_last_idx].end
        header_text = src[toks[name_idx].start:header_end]
        repl = f"{mods}{header_text} ::"
        if header_end >= len(src) or not src[header_end].isspace():
            repl += " "
        edits.append((toks[j].start, header_end, repl))
        i = header_last_idx + 1
    return apply_edits(src, edits)


def _matching_delim(
    toks: List[Token],
    start: int,
    open_text: str,
    close_text: str,
    limit: Optional[int] = None,
) -> Optional[int]:
    if limit is None:
        limit = len(toks)
    if start >= limit or toks[start].text != open_text:
        return None
    depth = 0
    for i in range(start, limit):
        text = toks[i].text
        if text == open_text:
            depth += 1
        elif text == close_text:
            depth -= 1
            if depth == 0:
                return i
    return None


def _is_type_name(text: str) -> bool:
    """Strict PascalCase-ish type name: uppercase start, no underscores."""
    return bool(text) and text[0].isupper() and "_" not in text and all(
        ch.isalnum() for ch in text
    )


def _parse_type_tokens(toks: List[Token], pos: int, limit: int) -> Optional[int]:
    """Consume one old/new type within toks[pos:limit]; return the next index."""
    if pos >= limit:
        return None
    text = toks[pos].text
    if text == "fn":
        pos += 1
        if pos >= limit or toks[pos].text != "(":
            return None
        close = _matching_delim(toks, pos, "(", ")", limit)
        if close is None:
            return None
        if not _is_type_list_tokens(toks, pos + 1, close):
            return None
        pos = close + 1
        if pos < limit and toks[pos].text == "->":
            pos += 1
            return _parse_type_tokens(toks, pos, limit)
        return pos
    if text == "(":
        close = _matching_delim(toks, pos, "(", ")", limit)
        if close is None:
            return None
        if not _is_type_list_tokens(toks, pos + 1, close):
            return None
        pos = close + 1
        if pos < limit and toks[pos].text == "->":
            pos += 1
            return _parse_type_tokens(toks, pos, limit)
        return pos
    if toks[pos].kind != "ident":
        return None
    segments = [toks[pos].text]
    pos += 1
    while pos + 1 < limit and toks[pos].text == "." and toks[pos + 1].kind == "ident":
        segments.append(toks[pos + 1].text)
        pos += 2
    if not _is_type_name(segments[-1]):
        return None
    if pos < limit and toks[pos].text == "<":
        close = _matching_delim(toks, pos, "<", ">", limit)
        if close is None:
            return None
        if not _is_type_list_tokens(toks, pos + 1, close):
            return None
        pos = close + 1
    while pos < limit and toks[pos].text == "[":
        close = _matching_delim(toks, pos, "[", "]", limit)
        if close is None:
            return None
        if close != pos + 2 or toks[pos + 1].kind != "number":
            return None
        pos = close + 1
    if pos < limit and toks[pos].text == "?":
        pos += 1
    return pos


def _is_type_list_tokens(toks: List[Token], start: int, end: int) -> bool:
    if start == end:
        return True
    pos = start
    while pos < end:
        nxt = _parse_type_tokens(toks, pos, end)
        if nxt is None or nxt <= pos:
            return False
        pos = nxt
        if pos == end:
            return True
        if toks[pos].text != ",":
            return False
        pos += 1
        if pos == end:
            return False
    return pos == end


def _paren_is_type_list(toks: List[Token], open_idx: int) -> bool:
    close = _matching_delim(toks, open_idx, "(", ")")
    if close is None:
        return False
    if close + 1 < len(toks) and toks[close + 1].text in ("=>", "->"):
        return True
    if open_idx > 0 and toks[open_idx - 1].text in ("fn", "::"):
        return True
    return False


def _innermost_group(toks: List[Token], index: int) -> Optional[Tuple[str, int]]:
    stack: List[Tuple[str, int]] = []
    closers = {")": "(", "]": "[", "}": "{"}
    for i in range(index):
        text = toks[i].text
        if text in ("(", "[", "{"):
            stack.append((text, i))
        elif text in closers:
            if stack and stack[-1][0] == closers[text]:
                stack.pop()
    return stack[-1] if stack else None


def _colon_is_type_annotation(toks: List[Token], colon_idx: int) -> bool:
    if colon_idx == 0:
        return False
    before = toks[colon_idx - 1]
    if before.kind in ("string", "template", "number"):
        return False
    group = _innermost_group(toks, colon_idx)
    if group is not None:
        kind, open_idx = group
        if kind == "(" and not _paren_is_type_list(toks, open_idx):
            # Named argument / struct constructor field, not a type annotation.
            return False
        if kind == "[":
            return False
    return True


def _generic_angle_at(toks: List[Token], lt_idx: int) -> bool:
    if lt_idx <= 0:
        return False
    before = toks[lt_idx - 1]
    if before.kind != "ident" or not _is_type_name(before.text):
        return False
    return matching_angle(toks, lt_idx) is not None


def _in_type_angle(toks: List[Token], index: int) -> bool:
    depth = 0
    for j in range(index - 1, -1, -1):
        text = toks[j].text
        if text == ">":
            depth += 1
        elif text == "<":
            if depth == 0:
                return _generic_angle_at(toks, j)
            depth -= 1
    return False


def _comma_is_type_context(toks: List[Token], comma_idx: int) -> bool:
    if _in_type_angle(toks, comma_idx):
        return True
    group = _innermost_group(toks, comma_idx)
    if group is not None:
        kind, open_idx = group
        if kind == "(":
            return _paren_is_type_list(toks, open_idx)
    return False


def _fn_in_type_position(toks: List[Token], fn_idx: int) -> bool:
    if fn_idx == 0:
        return False
    prev = toks[fn_idx - 1].text
    if prev == ":":
        return _colon_is_type_annotation(toks, fn_idx - 1)
    if prev == "->":
        return True
    if prev == "<":
        return _generic_angle_at(toks, fn_idx - 1)
    if prev == ",":
        return _comma_is_type_context(toks, fn_idx - 1)
    if prev == "(":
        return _paren_is_type_list(toks, fn_idx - 1)
    return False


def migrate_proc_literals(src: str) -> str:
    """Remove remaining old `fn` before `(` without touching new `fn(...)` calls.

    Old lambdas (`fn(...) =>`) and function types (`fn(...) -> ...`) are
    unambiguous from the following arrow.  A Unit-returning function type
    (`fn(Int)`) has no arrow, so it is only rewritten when it sits in a type
    position and its contents are a valid type list, leaving calls such as
    `fn(0)`, `foo(fn(x))` and `fn(User(...))` alone.
    """
    toks = tokenize(src)
    edits: List[Tuple[int, int, str]] = []
    for i, tok in enumerate(toks):
        if tok.text != "fn":
            continue
        if i > 0 and toks[i - 1].text in ("::", ".", "?."):
            continue
        if i + 1 >= len(toks) or toks[i + 1].text != "(":
            continue
        open_idx = i + 1
        close = _matching_delim(toks, open_idx, "(", ")")
        if close is None:
            continue
        after = toks[close + 1].text if close + 1 < len(toks) else ""
        if after in ("=>", "->"):
            edits.append((tok.start, toks[open_idx].start, ""))
            continue
        if not _fn_in_type_position(toks, i):
            continue
        if not _is_type_list_tokens(toks, open_idx + 1, close):
            continue
        edits.append((tok.start, toks[open_idx].start, ""))
    return apply_edits(src, edits)


# ---------------------------------------------------------------------------
# Pass 5: let bindings and destructuring
# ---------------------------------------------------------------------------


def migrate_lets(src: str) -> str:
    toks = tokenize(src)
    edits: List[Tuple[int, int, str]] = []
    i = 0
    while i < len(toks):
        tok = toks[i]
        if tok.text != "let":
            i += 1
            continue

        export_idx = None
        if i > 0 and toks[i - 1].text == "export":
            export_idx = i - 1
        prefix_start = toks[export_idx].start if export_idx is not None else tok.start
        is_mut = False
        idx = i + 1
        if idx < len(toks) and toks[idx].text == "mut":
            is_mut = True
            idx += 1
        if idx >= len(toks) or toks[idx].kind != "ident":
            i += 1
            continue

        # Destructuring: let [mut] TypePath [as alias] { field [as local], ... } = expr
        type_start_idx = idx
        p = idx + 1
        while (
            p + 1 < len(toks)
            and toks[p].text == "."
            and toks[p + 1].kind == "ident"
        ):
            p += 2
        if p < len(toks) and toks[p].text == "{":
            close = matching_token(toks, p, "{", "}")
            if close is not None:
                # Only treat this as destructuring if the closing brace is
                # followed by `=` (or an optional `: Type` then `=` on the same
                # statement, never across the next declaration).
                eq_idx = None
                q = close + 1
                if q < len(toks) and toks[q].text == "=":
                    eq_idx = q
                elif q < len(toks) and toks[q].text == ":":
                    line_no = toks[close].line
                    while q < len(toks) and toks[q].line == line_no:
                        if toks[q].text == "=":
                            eq_idx = q
                            break
                        if toks[q].text in ("}", "{"):
                            break
                        q += 1
                if eq_idx is not None:
                    q = eq_idx
                    op = ":=" if is_mut else "::"
                    # Remove `let [mut]` (and keep `export` if it was there).
                    prefix_repl = "export " if export_idx is not None else ""
                    edits.append(
                        (prefix_start, toks[type_start_idx].start, prefix_repl)
                    )
                    edits.append((toks[q].start, toks[q].end, op))
                    # Interior aliases: `field as local` -> `local :: field`.
                    r = p + 1
                    while r < close:
                        if (
                            r + 2 < close
                            and toks[r].kind == "ident"
                            and toks[r + 1].text == "as"
                            and toks[r + 2].kind == "ident"
                        ):
                            field = toks[r].text
                            local = toks[r + 2].text
                            edits.append(
                                (
                                    toks[r].start,
                                    toks[r + 2].end,
                                    f"{local} :: {field}",
                                )
                            )
                            r += 3
                        else:
                            r += 1
                    i = close + 1
                    continue

        # Simple binding: let [mut] name [: Type] = expr
        name_tok = toks[idx]
        eq_idx = None
        for q in range(idx + 1, len(toks)):
            if toks[q].text == "=":
                eq_idx = q
                break
            if toks[q].text == "}":
                break
        if eq_idx is None:
            i += 1
            continue
        eq_tok = toks[eq_idx]
        type_part = src[name_tok.end : eq_tok.start].rstrip()
        mods = "export " if export_idx is not None else ""
        op = ":=" if is_mut else "::"
        repl = f"{mods}{name_tok.text}{type_part} {op}"
        if eq_tok.end >= len(src) or not src[eq_tok.end].isspace():
            repl += " "
        edits.append((prefix_start, eq_tok.end, repl))
        i = eq_idx + 1
    return apply_edits(src, edits)


# ---------------------------------------------------------------------------
# Pass 6: tests
# ---------------------------------------------------------------------------


def slugify_title(title: str) -> str:
    # Use the decoded-ish interior of the string literal.
    if len(title) >= 2 and title[0] == '"' and title[-1] == '"':
        body = title[1:-1]
    else:
        body = title
    body = body.replace("\\n", " ").replace("\\t", " ").replace('\\"', '"')
    slug = re.sub(r"[^A-Za-z0-9]+", "_", body).strip("_").lower()
    if not slug:
        slug = "test"
    if slug[0].isdigit():
        slug = "test_" + slug
    return slug


def normalize_name(name: str) -> str:
    return name.casefold().replace("_", "")


def _find_package_ranges(toks: List[Token]) -> List[Tuple[int, int, str]]:
    """Return (open_brace_index, close_brace_index, package_name) ranges."""
    ranges: List[Tuple[int, int, str]] = []
    i = 0
    while i < len(toks):
        if toks[i].text != "package":
            i += 1
            continue
        name = "package"
        open_idx = None
        if i > 0 and toks[i - 1].text == "::" and i >= 2 and toks[i - 2].kind == "ident":
            name = toks[i - 2].text
            if i + 1 < len(toks) and toks[i + 1].text == "{":
                open_idx = i + 1
        elif i + 2 < len(toks) and toks[i + 1].kind == "ident" and toks[i + 2].text == "{":
            name = toks[i + 1].text
            open_idx = i + 2
        if open_idx is None:
            i += 1
            continue
        close_idx = matching_token(toks, open_idx, "{", "}")
        if close_idx is None:
            i += 1
            continue
        ranges.append((open_idx, close_idx, name))
        i = close_idx + 1
    return ranges


def _collect_top_level_names(toks: List[Token], open_idx: int, close_idx: int) -> set:
    names = set()
    brace = paren = bracket = 0
    for i in range(open_idx + 1, close_idx):
        t = toks[i]
        if t.text == "{":
            brace += 1
            continue
        if t.text == "}":
            brace -= 1
            continue
        if t.text == "(":
            paren += 1
            continue
        if t.text == ")":
            paren -= 1
            continue
        if t.text == "[":
            bracket += 1
            continue
        if t.text == "]":
            bracket -= 1
            continue
        if brace or paren or bracket:
            continue
        if t.kind != "ident":
            continue
        nxt = toks[i + 1].text if i + 1 < close_idx else ""
        prev = toks[i - 1].text if i - 1 > open_idx else ""
        if prev == ".":
            continue
        if nxt == "::" or nxt == ":":
            names.add(t.text)
        elif nxt == "<":
            # Generic declaration: Name<T> :: ...
            close = matching_angle(toks, i + 1)
            if close is not None and close + 1 < close_idx and toks[close + 1].text == "::":
                names.add(t.text)
    return names


def migrate_tests(src: str) -> str:
    toks = tokenize(src)
    ranges = _find_package_ranges(toks)
    if not ranges:
        return src
    edits: List[Tuple[int, int, str]] = []
    for open_idx, close_idx, _pkg_name in ranges:
        used = {
            normalize_name(n)
            for n in _collect_top_level_names(toks, open_idx, close_idx)
        }
        brace = paren = bracket = 0
        i = open_idx + 1
        while i < close_idx:
            t = toks[i]
            if t.text == "{":
                brace += 1
                i += 1
                continue
            if t.text == "}":
                brace -= 1
                i += 1
                continue
            if t.text == "(":
                paren += 1
                i += 1
                continue
            if t.text == ")":
                paren -= 1
                i += 1
                continue
            if t.text == "[":
                bracket += 1
                i += 1
                continue
            if t.text == "]":
                bracket -= 1
                i += 1
                continue
            if brace or paren or bracket:
                i += 1
                continue
            if t.text == "test" and (i == 0 or toks[i - 1].text != "::"):
                if (
                    i + 2 < close_idx
                    and toks[i + 1].kind == "string"
                    and toks[i + 2].text == "{"
                ):
                    title_tok = toks[i + 1]
                    base = slugify_title(title_tok.text)
                    candidate = base
                    suffix = 2
                    while normalize_name(candidate) in used:
                        candidate = f"{base}_{suffix}"
                        suffix += 1
                    used.add(normalize_name(candidate))
                    repl = f"{candidate} :: test"
                    if title_tok.end >= len(src) or not src[title_tok.end].isspace():
                        repl += " "
                    edits.append((t.start, title_tok.end, repl))
            i += 1
    return apply_edits(src, edits)


# ---------------------------------------------------------------------------
# Driver
# ---------------------------------------------------------------------------


def migrate_source(src: str) -> str:
    src = migrate_packages(src)
    src = migrate_types(src)
    src = migrate_imports(src)
    src = migrate_named_functions(src)
    src = migrate_proc_literals(src)
    src = migrate_lets(src)
    src = migrate_tests(src)
    return src


def self_test() -> None:
    """Lightweight regression checks for the codemod's tricky rewrites."""
    cases = [
        ("let f: fn(Int) = fn(x) => x", "let f: (Int) = (x) => x"),
        ("x: fn(Int) :: v", "x: (Int) :: v"),
        ("f :: (g: fn(Int)) -> Int { g(1) }", "f :: (g: (Int)) -> Int { g(1) }"),
        ("X: fn() :: v", "X: () :: v"),
        ("X: fn(Int) -> Str :: v", "X: (Int) -> Str :: v"),
        ("X: Box<fn(Int)> :: v", "X: Box<(Int)> :: v"),
        ("X: Map<Str, fn(Int)> :: v", "X: Map<Str, (Int)> :: v"),
        ("X: fn(fn(Int)) :: v", "X: ((Int)) :: v"),
        ("X: fn(Str, fn(Int)) -> Bool :: v", "X: (Str, (Int)) -> Bool :: v"),
        ("fn(0)", "fn(0)"),
        ("x :: fn(0)\n", "x :: fn(0)\n"),
        ("foo(fn(x))", "foo(fn(x))"),
        ("fn(User(x: 1))", "fn(User(x: 1))"),
        ("let x = fn(User(x: 1))", "let x = fn(User(x: 1))"),
        ("Point(x: fn(Int))", "Point(x: fn(Int))"),
        ("obj.fn(Int)", "obj.fn(Int)"),
        ("x < fn(Int)", "x < fn(Int)"),
        ("foo(1, fn(Int))", "foo(1, fn(Int))"),
        ("let y = fn(x) => x", "let y = (x) => x"),
        ("let z: fn() = fn() => 1", "let z: () = () => 1"),
    ]
    for src, expected in cases:
        got = migrate_proc_literals(src)
        assert got == expected, f"{src!r} -> {got!r}, expected {expected!r}"
        assert migrate_proc_literals(got) == got, f"not idempotent: {got!r}"

    already_new = (
        'freed_keywords :: package {\n'
        '  fn :: (x: Int) -> Int { x + 1 }\n'
        '  call :: () -> Int { fn(0) }\n'
        '  use :: () -> Int { foo(fn(x)) + fn(User(x: 1)) }\n'
        '}\n'
    )
    assert migrate_source(already_new) == already_new


DEFAULT_PATHS = ("examples", "tests/conformance", "playground", "bench")


def collect_files(paths: List[str]) -> List[Path]:
    files: List[Path] = []
    for raw in paths:
        p = Path(raw)
        if p.is_dir():
            files.extend(sorted(p.rglob("*.lt")))
        elif p.is_file():
            files.append(p)
        else:
            print(f"warning: path not found: {raw}", file=sys.stderr)
    # De-duplicate, preserving sorted order.
    seen = set()
    out = []
    for f in files:
        key = f.resolve()
        if key not in seen:
            seen.add(key)
            out.append(f)
    return out


def main(argv: Optional[List[str]] = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", "--dry-run", dest="check", action="store_true",
                        help="report files that would change without writing")
    parser.add_argument("--self-test", dest="self_test", action="store_true",
                        help="run the codemod regression checks and exit")
    parser.add_argument("paths", nargs="*", help="files or directories to migrate")
    args = parser.parse_args(argv)

    if args.self_test:
        self_test()
        print("self-test: ok")
        return 0

    paths = args.paths
    if not paths:
        paths = [p for p in DEFAULT_PATHS if Path(p).exists()]
    files = collect_files(paths)
    if not files:
        print("no .lt files found", file=sys.stderr)
        return 2

    changed = []
    errors = []
    for path in files:
        try:
            original = path.read_text(encoding="utf-8")
        except OSError as exc:
            errors.append(f"{path}: {exc}")
            continue
        try:
            updated = migrate_source(original)
        except Exception as exc:  # pragma: no cover - defensive reporting
            errors.append(f"{path}: migration failed: {exc}")
            continue
        if updated != original:
            changed.append(path)
            if not args.check:
                path.write_text(updated, encoding="utf-8")
            print(f"{'would update' if args.check else 'updated'} {path}")
        elif args.check:
            pass

    print(f"{len(files)} .lt files scanned, {len(changed)} changed, {len(errors)} errors")
    for err in errors:
        print(f"error: {err}", file=sys.stderr)
    if errors:
        return 2
    if args.check and changed:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
