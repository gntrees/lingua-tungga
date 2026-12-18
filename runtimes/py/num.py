"""Lingua Tungga runtime (Python, numeric error/rounding enums). Generated packages inline this file."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any


@dataclass(frozen=True)
class NumError:
    tag: str
    values: tuple[Any, ...]
    order: int

    def to_display(self) -> str:
        return f"NumError.{self.tag}"

    def __str__(self) -> str:
        return self.to_display()


NumError.division_by_zero = NumError("DivisionByZero", (), 0)
NumError.overflow = NumError("Overflow", (), 1)
NumError.scale_overflow = NumError("ScaleOverflow", (), 2)
NumError.non_terminating = NumError("NonTerminating", (), 3)
NumError.invalid_scale = NumError("InvalidScale", (), 4)

NumError.DivisionByZero = NumError.division_by_zero
NumError.Overflow = NumError.overflow
NumError.ScaleOverflow = NumError.scale_overflow
NumError.NonTerminating = NumError.non_terminating
NumError.InvalidScale = NumError.invalid_scale


@dataclass(frozen=True)
class Rounding:
    tag: str
    values: tuple[Any, ...]
    order: int

    def to_display(self) -> str:
        return f"Rounding.{self.tag}"

    def __str__(self) -> str:
        return self.to_display()


Rounding.half_even = Rounding("HalfEven", (), 0)
Rounding.half_up = Rounding("HalfUp", (), 1)
Rounding.trunc = Rounding("Trunc", (), 2)
Rounding.floor = Rounding("Floor", (), 3)
Rounding.ceil = Rounding("Ceil", (), 4)

Rounding.HalfEven = Rounding.half_even
Rounding.HalfUp = Rounding.half_up
Rounding.Trunc = Rounding.trunc
Rounding.Floor = Rounding.floor
Rounding.Ceil = Rounding.ceil


__all__ = ["NumError", "Rounding"]


# --- Checked Int arithmetic -------------------------------------------------

from .result import Err, Ok, Res  # noqa: E402

MIN_I64 = -(1 << 63)
MAX_I64 = (1 << 63) - 1


def _int_result(value: int) -> Res[int, NumError]:
    if MIN_I64 <= value <= MAX_I64:
        return Ok(value)
    return Err(NumError.overflow)


def int_add(a: int, b: int) -> Res[int, NumError]:
    return _int_result(a + b)


def int_sub(a: int, b: int) -> Res[int, NumError]:
    return _int_result(a - b)


def int_mul(a: int, b: int) -> Res[int, NumError]:
    return _int_result(a * b)


def _trunc_div(a: int, b: int) -> int:
    quotient = abs(a) // abs(b)
    return -quotient if (a < 0) != (b < 0) else quotient


def int_div(a: int, b: int) -> Res[int, NumError]:
    if b == 0:
        return Err(NumError.division_by_zero)
    if a == MIN_I64 and b == -1:
        return Err(NumError.overflow)
    return Ok(_trunc_div(a, b))


def int_rem(a: int, b: int) -> Res[int, NumError]:
    if b == 0:
        return Err(NumError.division_by_zero)
    if a == MIN_I64 and b == -1:
        return Ok(0)
    return Ok(a - _trunc_div(a, b) * b)


def int_neg(a: int) -> Res[int, NumError]:
    if a == MIN_I64:
        return Err(NumError.overflow)
    return Ok(-a)


__all__.extend(["int_add", "int_sub", "int_mul", "int_div", "int_rem", "int_neg"])
