"""Lingua Tungga runtime (Python). Generated packages inline this file."""

from __future__ import annotations

from dataclasses import fields, is_dataclass
from typing import Any, Callable, Iterable, TypeVar

T = TypeVar("T")
U = TypeVar("U")
A = TypeVar("A")
K = TypeVar("K")
V = TypeVar("V")
E = TypeVar("E")
P = TypeVar("P")
F = TypeVar("F")


def _compare_items(left: tuple[Any, ...], right: tuple[Any, ...]) -> int:
    """Lexicographic order, so collections do not fall back to display strings."""
    from .display import cmp

    for left_item, right_item in zip(left, right):
        step = cmp(left_item, right_item)
        if step != 0:
            return step
    return len(left) - len(right)


def _compare_entries(
    left: tuple[tuple[Any, Any], ...], right: tuple[tuple[Any, Any], ...]
) -> int:
    from .display import cmp

    for (left_key, left_value), (right_key, right_value) in zip(left, right):
        step = cmp(left_key, right_key)
        if step != 0:
            return step
        step = cmp(left_value, right_value)
        if step != 0:
            return step
    return len(left) - len(right)


# --- Int: i64 with wrapping overflow ---------------------------------------

_MASK = (1 << 64) - 1
_SIGN = 1 << 63


def _i64(value: int) -> int:
    value &= _MASK
    return value - (1 << 64) if value >= _SIGN else value


def iadd(a: int, b: int) -> int:
    return _i64(a + b)


def isub(a: int, b: int) -> int:
    return _i64(a - b)


def imul(a: int, b: int) -> int:
    return _i64(a * b)


def idiv(a: int, b: int) -> int:
    if b == 0:
        raise ZeroDivisionError("integer division by zero")
    quotient = abs(a) // abs(b)
    if (a < 0) != (b < 0):
        quotient = -quotient
    return _i64(quotient)


def irem(a: int, b: int) -> int:
    return _i64(a - idiv(a, b) * b)


def ineg(a: int) -> int:
    return _i64(-a)


def validate_any(value: Any, _seen: set[int] | None = None) -> None:
    if isinstance(value, str):
        if "\x00" in value:
            raise ValueError("Str contains U+0000")
        for ch in value:
            code = ord(ch)
            if 0xD800 <= code <= 0xDFFF:
                raise ValueError("Str contains a lone surrogate")
        return
    if value is None or isinstance(value, (bool, int, float, bytes)):
        return
    if callable(value):
        return
    if _seen is None:
        _seen = set()
    ident = id(value)
    if ident in _seen:
        return
    _seen.add(ident)
    if isinstance(value, dict):
        for key, item in value.items():
            validate_any(key, _seen)
            validate_any(item, _seen)
    elif isinstance(value, (list, tuple, set, frozenset)):
        for item in value:
            validate_any(item, _seen)
    elif is_dataclass(value):
        if (
            type(value).__name__ == "Decimal"
            and hasattr(value, "coef")
            and hasattr(value, "scale")
        ):
            coef = value.coef
            scale = value.scale
            ok_coef = isinstance(coef, int) and not isinstance(coef, bool) and -(1 << 127) <= coef <= (1 << 127) - 1
            ok_scale = isinstance(scale, int) and not isinstance(scale, bool) and 0 <= scale <= 28
            if not ok_coef or not ok_scale:
                raise ValueError("invalid Decimal")
        for field in fields(value):
            validate_any(getattr(value, field.name), _seen)


__all__ = ['iadd', 'idiv', 'imul', 'ineg', 'irem', 'isub', 'validate_any']
