"""Lingua Tungga runtime (Python). Generated packages inline this file."""

from __future__ import annotations

import textwrap
from typing import Any, cast

from .option import None_, Opt, Some

# --- Str helpers (indexing is by Unicode code point) -----------------------


def str_len(value: str) -> int:
    return len(value)


def str_slice(value: str, start: int, end: int) -> str:
    return value[start:end]


def str_chars(value: str) -> list[str]:
    return list(value)


def str_trim_indent(value: str) -> str:
    return textwrap.dedent(value).strip("\n")


def str_split(value: str, separator: str) -> list[str]:
    if separator == "":
        return list(value)
    return value.split(separator)


def str_replace(value: str, old: str, new: str) -> str:
    return value.replace(old, new) if old else value


def str_parse_int(value: str) -> Opt[int]:
    text = value.strip()
    digits = text[1:] if text[:1] in ("+", "-") else text
    # ASCII only: `isdigit()` also accepts other scripts' digits, which `int()`
    # then reads as a different number (or rejects outright).
    if not digits or not all(char in "0123456789" for char in digits):
        return None_()
    parsed = int(text)
    if parsed < -(1 << 63) or parsed > (1 << 63) - 1:
        return None_()
    return Some(parsed)



def str_char(value: str, index: int) -> "Opt[str]":
    """One code point per index; out of range is `None`."""
    chars = list(value)
    if index < 0 or index >= len(chars):
        return None_()
    return Some(chars[index])


def validate_str(value: str) -> None:
    if "\x00" in value:
        raise ValueError("Str contains U+0000")
    for ch in value:
        code = ord(ch)
        if 0xD800 <= code <= 0xDFFF:
            raise ValueError("Str contains a lone surrogate")


__all__ = ['str_char', 'str_chars', 'str_len', 'str_parse_int', 'str_replace', 'str_slice', 'str_split', 'str_trim_indent', 'validate_str']
