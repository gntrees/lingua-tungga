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
