"""Lingua Tungga runtime (Python, JsonNumber domain)."""

from __future__ import annotations

import re
from typing import Any, NewType

from .option import None_, Opt, Some

JsonNumber = NewType("JsonNumber", str)

_JSON_NUMBER_RE = re.compile(r"-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?")


def json_number_valid(text: str) -> bool:
    return isinstance(text, str) and _JSON_NUMBER_RE.fullmatch(text) is not None


def json_number_parse(text: str) -> Opt[JsonNumber]:
    if not json_number_valid(text):
        return None_()
    return Some(JsonNumber(text))


def json_number_display(value: JsonNumber) -> str:
    return str(value)


def json_number_eq(a: JsonNumber, b: JsonNumber) -> bool:
    return str(a) == str(b)


def json_number_cmp(a: JsonNumber, b: JsonNumber) -> int:
    left, right = str(a), str(b)
    return (left > right) - (left < right)


def validate_json_number(value: Any) -> None:
    if not isinstance(value, str) or not json_number_valid(value):
        raise ValueError("invalid JsonNumber")


__all__ = [
    "JsonNumber", "json_number_valid", "json_number_parse", "json_number_display",
    "json_number_eq", "json_number_cmp", "validate_json_number",
]
