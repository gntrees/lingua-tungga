"""Lingua Tungga runtime (Python, decimal domain). Generated packages inline this file."""

from __future__ import annotations

import math
import re
from dataclasses import dataclass
from typing import Any, cast

from .num import NumError, Rounding
from .option import None_, Opt, Some
from .result import Err, Ok, Res

_SCALE_MAX = 28
_I128_MIN = -(1 << 127)
_I128_MAX = (1 << 127) - 1
_I128_MAG_MAX_NEG = 1 << 127
_I64_MIN = -(1 << 63)
_I64_MAX = (1 << 63) - 1

_POW10: tuple[int, ...] = tuple(10**i for i in range(_SCALE_MAX + 1))
_DECIMAL_RE = re.compile(r"([+-]?)([0-9]+)(?:\.([0-9]+))?(?:[eE]([+-]?[0-9]+))?")
_ROUNDING_TAGS = ("HalfEven", "HalfUp", "Trunc", "Floor", "Ceil")


def _fits_i128(value: int) -> bool:
    return _I128_MIN <= value <= _I128_MAX


def _pow10(exponent: int) -> int:
    if 0 <= exponent <= _SCALE_MAX:
        return _POW10[exponent]
    return int(10**exponent)


@dataclass(frozen=True)
class Decimal:
    coef: int
    scale: int

    def __post_init__(self) -> None:
        if not isinstance(self.coef, int) or isinstance(self.coef, bool):
            raise ValueError("Decimal coef must be an integer")
        if not isinstance(self.scale, int) or isinstance(self.scale, bool):
            raise ValueError("Decimal scale must be an integer")
        if not _fits_i128(self.coef):
            raise ValueError("Decimal coefficient out of i128 range")
        if self.scale < 0 or self.scale > _SCALE_MAX:
            raise ValueError("Decimal scale out of range")

    def to_display(self) -> str:
        if self.scale == 0:
            return str(self.coef)
        sign = "-" if self.coef < 0 else ""
        digits = str(abs(self.coef))
        if len(digits) <= self.scale:
            digits = "0" * (self.scale - len(digits) + 1) + digits
        return f"{sign}{digits[:-self.scale]}.{digits[-self.scale:]}"

    def lt_eq(self, other: Any) -> bool:
        if not isinstance(other, Decimal):
            return False
        return self.lt_cmp(other) == 0

    def lt_cmp(self, other: Any) -> int:
        if not isinstance(other, Decimal):
            return 0
        if self.scale == other.scale:
            left, right = self.coef, other.coef
        elif self.scale < other.scale:
            left = self.coef * _pow10(other.scale - self.scale)
            right = other.coef
        else:
            left = self.coef
            right = other.coef * _pow10(self.scale - other.scale)
        return (left > right) - (left < right)

    def __str__(self) -> str:
        return self.to_display()


def decimal_from_int(value: int) -> Decimal:
    return Decimal(value, 0)


def decimal_to_int(value: Decimal) -> Opt[int]:
    if value.scale == 0:
        parsed = value.coef
    else:
        divisor = _pow10(value.scale)
        if value.coef % divisor != 0:
            return None_()
        parsed = value.coef // divisor
    if parsed < _I64_MIN or parsed > _I64_MAX:
        return None_()
    return Some(parsed)


def decimal_scale(value: Decimal) -> int:
    return value.scale


def _aligned_coef(value: Decimal, scale: int) -> int:
    return value.coef * _pow10(scale - value.scale)


def decimal_add(left: Decimal, right: Decimal) -> Res[Decimal, NumError]:
    scale = max(left.scale, right.scale)
    coef = _aligned_coef(left, scale) + _aligned_coef(right, scale)
    if not _fits_i128(coef):
        return Err(NumError.overflow)
    return Ok(Decimal(coef, scale))


def decimal_sub(left: Decimal, right: Decimal) -> Res[Decimal, NumError]:
    scale = max(left.scale, right.scale)
    coef = _aligned_coef(left, scale) - _aligned_coef(right, scale)
    if not _fits_i128(coef):
        return Err(NumError.overflow)
    return Ok(Decimal(coef, scale))


def decimal_mul(left: Decimal, right: Decimal) -> Res[Decimal, NumError]:
    scale = left.scale + right.scale
    if scale > _SCALE_MAX:
        return Err(NumError.scale_overflow)
    coef = left.coef * right.coef
    if not _fits_i128(coef):
        return Err(NumError.overflow)
    return Ok(Decimal(coef, scale))


def decimal_div(left: Decimal, right: Decimal) -> Res[Decimal, NumError]:
    if right.coef == 0:
        return Err(NumError.division_by_zero)
    start = max(left.scale, right.scale)
    if left.coef == 0:
        return Ok(Decimal(0, start))
    if right.scale >= left.scale:
        numerator = left.coef * _pow10(right.scale - left.scale)
        denominator = right.coef
    else:
        numerator = left.coef
        denominator = right.coef * _pow10(left.scale - right.scale)
    if denominator < 0:
        numerator = -numerator
        denominator = -denominator
    common = math.gcd(abs(numerator), denominator)
    numerator //= common
    denominator //= common
    twos = 0
    while denominator % 2 == 0:
        denominator //= 2
        twos += 1
    fives = 0
    while denominator % 5 == 0:
        denominator //= 5
        fives += 1
    if denominator != 1:
        return Err(NumError.non_terminating)
    required = max(twos, fives)
    scale = max(start, required)
    if scale > _SCALE_MAX:
        return Err(NumError.scale_overflow)
    coef = (numerator * _pow10(scale)) // (2**twos * 5**fives)
    if not _fits_i128(coef):
        return Err(NumError.overflow)
    return Ok(Decimal(coef, scale))


def decimal_rem(left: Decimal, right: Decimal) -> Res[Decimal, NumError]:
    if right.coef == 0:
        return Err(NumError.division_by_zero)
    scale = max(left.scale, right.scale)
    left_coef = _aligned_coef(left, scale)
    right_coef = _aligned_coef(right, scale)
    if not _fits_i128(left_coef) or not _fits_i128(right_coef):
        return Err(NumError.overflow)
    quotient = abs(left_coef) // abs(right_coef)
    if (left_coef < 0) != (right_coef < 0):
        quotient = -quotient
    coef = left_coef - quotient * right_coef
    if not _fits_i128(coef):
        return Err(NumError.overflow)
    return Ok(Decimal(coef, scale))


def decimal_neg(value: Decimal) -> Res[Decimal, NumError]:
    if value.coef == _I128_MIN:
        return Err(NumError.overflow)
    return Ok(Decimal(-value.coef, value.scale))


def decimal_abs(value: Decimal) -> Res[Decimal, NumError]:
    if value.coef == _I128_MIN:
        return Err(NumError.overflow)
    return Ok(Decimal(abs(value.coef), value.scale))


def _validate_round_args(scale: Any, mode: Any) -> tuple[int, str] | None:
    if not isinstance(scale, int) or isinstance(scale, bool):
        return None
    if scale < 0 or scale > _SCALE_MAX:
        return None
    if not isinstance(mode, Rounding):
        return None
    if mode.tag not in _ROUNDING_TAGS:
        return None
    return scale, mode.tag


def _rounded_coefficient(num: int, den: int, scale: int, tag: str) -> int:
    scaled = num * _pow10(scale)
    if scaled == 0:
        return 0
    negative = scaled < 0
    magnitude = -scaled if negative else scaled
    quotient, remainder = divmod(magnitude, den)
    if remainder == 0:
        rounded = quotient
    elif tag == "Trunc":
        rounded = quotient
    elif tag == "Floor":
        rounded = quotient + 1 if negative else quotient
    elif tag == "Ceil":
        rounded = quotient if negative else quotient + 1
    elif tag == "HalfEven":
        twice = remainder * 2
        if twice < den:
            rounded = quotient
        elif twice > den:
            rounded = quotient + 1
        else:
            rounded = quotient + (quotient & 1)
    elif tag == "HalfUp":
        rounded = quotient + 1 if remainder * 2 >= den else quotient
    else:
        rounded = quotient
    return -rounded if negative else rounded


def decimal_round(value: Decimal, scale: int, mode: Rounding) -> Res[Decimal, NumError]:
    validated = _validate_round_args(scale, mode)
    if validated is None:
        return Err(NumError.invalid_scale)
    target_scale, tag = validated
    if value.scale == target_scale:
        return Ok(Decimal(value.coef, target_scale))
    if value.scale < target_scale:
        coef = value.coef * _pow10(target_scale - value.scale)
        if not _fits_i128(coef):
            return Err(NumError.overflow)
        return Ok(Decimal(coef, target_scale))
    coef = _rounded_coefficient(
        value.coef, _pow10(value.scale - target_scale), 0, tag
    )
    if not _fits_i128(coef):
        return Err(NumError.overflow)
    return Ok(Decimal(coef, target_scale))


def decimal_add_round(
    left: Decimal, right: Decimal, scale: int, mode: Rounding
) -> Res[Decimal, NumError]:
    validated = _validate_round_args(scale, mode)
    if validated is None:
        return Err(NumError.invalid_scale)
    target_scale, tag = validated
    common = max(left.scale, right.scale)
    num = _aligned_coef(left, common) + _aligned_coef(right, common)
    coef = _rounded_coefficient(num, _pow10(common), target_scale, tag)
    if not _fits_i128(coef):
        return Err(NumError.overflow)
    return Ok(Decimal(coef, target_scale))


def decimal_sub_round(
    left: Decimal, right: Decimal, scale: int, mode: Rounding
) -> Res[Decimal, NumError]:
    validated = _validate_round_args(scale, mode)
    if validated is None:
        return Err(NumError.invalid_scale)
    target_scale, tag = validated
    common = max(left.scale, right.scale)
    num = _aligned_coef(left, common) - _aligned_coef(right, common)
    coef = _rounded_coefficient(num, _pow10(common), target_scale, tag)
    if not _fits_i128(coef):
        return Err(NumError.overflow)
    return Ok(Decimal(coef, target_scale))


def decimal_mul_round(
    left: Decimal, right: Decimal, scale: int, mode: Rounding
) -> Res[Decimal, NumError]:
    validated = _validate_round_args(scale, mode)
    if validated is None:
        return Err(NumError.invalid_scale)
    target_scale, tag = validated
    num = left.coef * right.coef
    den = _pow10(left.scale + right.scale)
    coef = _rounded_coefficient(num, den, target_scale, tag)
    if not _fits_i128(coef):
        return Err(NumError.overflow)
    return Ok(Decimal(coef, target_scale))


def decimal_div_round(
    left: Decimal, right: Decimal, scale: int, mode: Rounding
) -> Res[Decimal, NumError]:
    validated = _validate_round_args(scale, mode)
    if validated is None:
        return Err(NumError.invalid_scale)
    target_scale, tag = validated
    if right.coef == 0:
        return Err(NumError.division_by_zero)
    num = left.coef * _pow10(right.scale)
    den = right.coef * _pow10(left.scale)
    if den < 0:
        num = -num
        den = -den
    coef = _rounded_coefficient(num, den, target_scale, tag)
    if not _fits_i128(coef):
        return Err(NumError.overflow)
    return Ok(Decimal(coef, target_scale))


def _parse_exponent(text: str | None) -> int:
    if text is None:
        return 0
    negative = text.startswith("-")
    digits = text[1:] if text[0] in "+-" else text
    digits = digits.lstrip("0")
    if not digits:
        return 0
    # Bound absurd exponents before Python int conversion/pow; any value this
    # large is already far outside the representable range for non-zero inputs.
    magnitude = 10**12 if len(digits) > 12 else int(digits)
    return -magnitude if negative else magnitude


def _signed_coef(sign: str, magnitude: int) -> int | None:
    if sign == "-":
        if magnitude > _I128_MAG_MAX_NEG:
            return None
        return -magnitude
    if magnitude > _I128_MAX:
        return None
    return magnitude


def decimal_parse(text: str) -> Opt[Decimal]:
    if not isinstance(text, str):
        return None_()
    match = _DECIMAL_RE.fullmatch(text)
    if match is None:
        return None_()
    sign, int_part, frac_part, exp_part = match.groups()
    frac = frac_part or ""
    frac_len = len(frac)
    exponent = _parse_exponent(exp_part)
    scale = frac_len - exponent
    combined = int_part + frac
    digits = combined.lstrip("0")
    if digits == "":
        if scale < 0:
            return Some(Decimal(0, 0))
        if scale > _SCALE_MAX:
            return Some(Decimal(0, _SCALE_MAX))
        return Some(Decimal(0, scale))
    if scale < 0:
        shift = -scale
        if len(digits) + shift > 39:
            return None_()
        coef = _signed_coef(sign, int(digits) * _pow10(shift))
        if coef is None:
            return None_()
        return Some(Decimal(coef, 0))
    if scale <= _SCALE_MAX:
        if len(digits) > 39:
            return None_()
        coef = _signed_coef(sign, int(digits))
        if coef is None:
            return None_()
        return Some(Decimal(coef, scale))
    excess = scale - _SCALE_MAX
    trailing_zeros = len(digits) - len(digits.rstrip("0"))
    if excess > trailing_zeros:
        return None_()
    kept = digits[: len(digits) - excess]
    if len(kept) > 39:
        return None_()
    coef = _signed_coef(sign, int(kept))
    if coef is None:
        return None_()
    return Some(Decimal(coef, _SCALE_MAX))


def decimal_parse_raw(text: str) -> Decimal | None:
    parsed = decimal_parse(text)
    if parsed.tag == "some":
        return cast(Decimal, parsed.values[0])
    return None


def decimal_json_string(value: Decimal) -> str:
    if value.scale > 0:
        return value.to_display()
    return f"{value.coef}e0"


__all__ = [
    "Decimal",
    "decimal_abs",
    "decimal_add",
    "decimal_add_round",
    "decimal_div",
    "decimal_div_round",
    "decimal_from_int",
    "decimal_json_string",
    "decimal_mul",
    "decimal_mul_round",
    "decimal_neg",
    "decimal_parse",
    "decimal_parse_raw",
    "decimal_rem",
    "decimal_round",
    "decimal_scale",
    "decimal_sub",
    "decimal_sub_round",
    "decimal_to_int",
]


def validate_decimal(value: Any) -> None:
    if not isinstance(value, Decimal):
        raise ValueError("invalid Decimal")
    if not _fits_i128(value.coef) or not (0 <= value.scale <= _SCALE_MAX):
        raise ValueError("invalid Decimal")


try:
    __all__.append("validate_decimal")
except NameError:
    __all__ = ["validate_decimal"]
