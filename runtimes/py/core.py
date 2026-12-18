"""Lingua Tungga runtime (Python). Generated packages inline this file."""

from __future__ import annotations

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


__all__ = ['iadd', 'idiv', 'imul', 'ineg', 'irem', 'isub']
