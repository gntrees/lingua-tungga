"""Lingua Tungga runtime (Python, numeric error/rounding enums). Generated packages inline this file."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any, ClassVar

from .option import None_, Opt, Some
from .result import Err, Ok, Res


@dataclass(frozen=True)
class NumError:
    tag: str
    values: tuple[Any, ...]
    order: int

    def to_display(self) -> str:
        return f"NumError.{self.tag}"

    def __str__(self) -> str:
        return self.to_display()

    division_by_zero: ClassVar["NumError"]
    overflow: ClassVar["NumError"]
    scale_overflow: ClassVar["NumError"]
    non_terminating: ClassVar["NumError"]
    DivisionByZero: ClassVar["NumError"]
    Overflow: ClassVar["NumError"]
    ScaleOverflow: ClassVar["NumError"]
    NonTerminating: ClassVar["NumError"]


NumError.division_by_zero = NumError("DivisionByZero", (), 0)
NumError.overflow = NumError("Overflow", (), 1)
NumError.scale_overflow = NumError("ScaleOverflow", (), 2)
NumError.non_terminating = NumError("NonTerminating", (), 3)

NumError.DivisionByZero = NumError.division_by_zero
NumError.Overflow = NumError.overflow
NumError.ScaleOverflow = NumError.scale_overflow
NumError.NonTerminating = NumError.non_terminating


@dataclass(frozen=True)
class Rounding:
    tag: str
    values: tuple[Any, ...]
    order: int

    def to_display(self) -> str:
        return f"Rounding.{self.tag}"

    def __str__(self) -> str:
        return self.to_display()

    half_even: ClassVar["Rounding"]
    half_up: ClassVar["Rounding"]
    trunc: ClassVar["Rounding"]
    floor: ClassVar["Rounding"]
    ceil: ClassVar["Rounding"]
    HalfEven: ClassVar["Rounding"]
    HalfUp: ClassVar["Rounding"]
    Trunc: ClassVar["Rounding"]
    Floor: ClassVar["Rounding"]
    Ceil: ClassVar["Rounding"]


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


# --- Checked Int arithmetic -------------------------------------------------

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


__all__ = [
    "NumError",
    "Rounding",
    "int_add",
    "int_sub",
    "int_mul",
    "int_div",
    "int_rem",
    "int_neg",
    "fixed_add",
    "fixed_sub",
    "fixed_mul",
    "fixed_div",
    "fixed_rem",
    "fixed_neg",
    "fixed_abs",
    "fixed_bit_and",
    "fixed_bit_or",
    "fixed_bit_xor",
    "fixed_bit_not",
    "fixed_shl",
    "fixed_shr",
    "fixed_to",
    "fixed_try_to",
    "boundary_fixed",
]


# --- Fixed-width integer helpers -------------------------------------------


def _fixed_bounds(bits: int, signed: bool) -> tuple[int, int]:
    if signed:
        return -(1 << (bits - 1)), (1 << (bits - 1)) - 1
    return 0, (1 << bits) - 1


def _fixed_norm(value: int, bits: int, signed: bool) -> int:
    mask = (1 << bits) - 1
    value &= mask
    if signed and value >= (1 << (bits - 1)):
        value -= 1 << bits
    return value


def _fixed_check(value: int, bits: int, signed: bool) -> Res[int, NumError]:
    low, high = _fixed_bounds(bits, signed)
    if low <= value <= high:
        return Ok(value)
    return Err(NumError.overflow)


def fixed_add(a: int, b: int, bits: int, signed: bool) -> Res[int, NumError]:
    return _fixed_check(a + b, bits, signed)


def fixed_sub(a: int, b: int, bits: int, signed: bool) -> Res[int, NumError]:
    return _fixed_check(a - b, bits, signed)


def fixed_mul(a: int, b: int, bits: int, signed: bool) -> Res[int, NumError]:
    return _fixed_check(a * b, bits, signed)


def fixed_div(a: int, b: int, bits: int, signed: bool) -> Res[int, NumError]:
    if b == 0:
        return Err(NumError.division_by_zero)
    if signed:
        low, _high = _fixed_bounds(bits, True)
        if a == low and b == -1:
            return Err(NumError.overflow)
        quotient = abs(a) // abs(b)
        if (a < 0) != (b < 0):
            quotient = -quotient
        return Ok(quotient)
    return Ok(a // b)


def fixed_rem(a: int, b: int, bits: int, signed: bool) -> Res[int, NumError]:
    if b == 0:
        return Err(NumError.division_by_zero)
    if signed:
        low, _high = _fixed_bounds(bits, True)
        if a == low and b == -1:
            return Ok(0)
        quotient = abs(a) // abs(b)
        if (a < 0) != (b < 0):
            quotient = -quotient
        return Ok(a - quotient * b)
    return Ok(a % b)


def fixed_neg(a: int, bits: int, signed: bool) -> Res[int, NumError]:
    if not signed:
        return Ok(0) if a == 0 else Err(NumError.overflow)
    return _fixed_check(-a, bits, signed)


def fixed_abs(a: int, bits: int, signed: bool) -> Res[int, NumError]:
    if not signed:
        return Ok(a)
    return _fixed_check(-a if a < 0 else a, bits, signed)


def fixed_bit_and(a: int, b: int, bits: int, signed: bool) -> int:
    return _fixed_norm(a & b, bits, signed)


def fixed_bit_or(a: int, b: int, bits: int, signed: bool) -> int:
    return _fixed_norm(a | b, bits, signed)


def fixed_bit_xor(a: int, b: int, bits: int, signed: bool) -> int:
    return _fixed_norm(a ^ b, bits, signed)


def fixed_bit_not(a: int, bits: int, signed: bool) -> int:
    return _fixed_norm(~a, bits, signed)


def fixed_shl(a: int, count: int, bits: int, signed: bool) -> int:
    shift = count % bits
    return _fixed_norm(a << shift, bits, signed)


def fixed_shr(a: int, count: int, bits: int, signed: bool) -> int:
    shift = count % bits
    if signed:
        return _fixed_norm(a >> shift, bits, signed)
    mask = (1 << bits) - 1
    return (a & mask) >> shift


def fixed_to(
    value: int, from_bits: int, from_signed: bool, to_bits: int, to_signed: bool
) -> int:
    del from_bits, from_signed
    return _fixed_norm(value, to_bits, to_signed)


def fixed_try_to(
    value: int, from_bits: int, from_signed: bool, to_bits: int, to_signed: bool
) -> Opt[int]:
    del from_bits, from_signed
    low, high = _fixed_bounds(to_bits, to_signed)
    if low <= value <= high:
        return Some(value)
    return None_()


def boundary_fixed(value: Any, bits: int, signed: bool, mode: str) -> int:
    import math

    if isinstance(value, bool):
        raise ValueError("boundary fixed integer expected")
    if isinstance(value, int):
        integer = value
    elif isinstance(value, float):
        if not math.isfinite(value):
            raise ValueError("boundary fixed integer is not finite")
        if mode == "trap" and value != math.trunc(value):
            raise ValueError("boundary fixed integer has a fraction")
        integer = math.trunc(value)
    else:
        raise ValueError("boundary fixed integer expected")
    low, high = _fixed_bounds(bits, signed)
    if mode == "trap":
        if not (low <= integer <= high):
            raise ValueError("boundary fixed integer out of range")
        return integer
    return _fixed_norm(integer, bits, signed)
