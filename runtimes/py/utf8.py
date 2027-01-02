"""Lingua Tungga runtime (Python text/utf8 domain)."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any, Literal, overload

from .option import None_, Opt, Some


class Utf16:
    """Wrapper around UTF-16 code units; unpaired surrogates are preserved."""

    __slots__ = ("units",)

    def __init__(self, units: tuple[int, ...] | list[int]) -> None:
        self.units: tuple[int, ...] = tuple(int(unit) for unit in units)

    @classmethod
    def from_str(cls, value: str) -> "Utf16":
        return cls(_str_units(value))

    def __eq__(self, other: object) -> bool:
        return isinstance(other, Utf16) and self.units == other.units

    def __lt__(self, other: object) -> bool:
        return isinstance(other, Utf16) and self.units < other.units

    def __le__(self, other: object) -> bool:
        return isinstance(other, Utf16) and self.units <= other.units

    def __gt__(self, other: object) -> bool:
        return isinstance(other, Utf16) and self.units > other.units

    def __ge__(self, other: object) -> bool:
        return isinstance(other, Utf16) and self.units >= other.units

    def lt_cmp(self, other: object) -> int:
        if not isinstance(other, Utf16):
            return 0
        if self.units < other.units:
            return -1
        if self.units > other.units:
            return 1
        return 0

    def lt_eq(self, other: object) -> bool:
        return isinstance(other, Utf16) and self.units == other.units

    def __hash__(self) -> int:
        return hash(self.units)

    def __str__(self) -> str:
        return _units_str(self.units)

    def __repr__(self) -> str:
        return f"Utf16({self.units!r})"


def _str_units(value: str) -> tuple[int, ...]:
    out: list[int] = []
    for ch in value:
        code = ord(ch)
        if code <= 0xFFFF:
            out.append(code)
        else:
            code -= 0x10000
            out.append(0xD800 + (code >> 10))
            out.append(0xDC00 + (code & 0x3FF))
    return tuple(out)


def _units_str(units: tuple[int, ...] | list[int]) -> str:
    # Decode pairs to scalar values; a lone surrogate becomes U+FFFD for display.
    out: list[str] = []
    index = 0
    while index < len(units):
        unit = units[index]
        if 0xD800 <= unit <= 0xDBFF and index + 1 < len(units) and 0xDC00 <= units[index + 1] <= 0xDFFF:
            cp = 0x10000 + ((unit - 0xD800) << 10) + (units[index + 1] - 0xDC00)
            out.append(chr(cp))
            index += 2
            continue
        if 0xD800 <= unit <= 0xDFFF:
            out.append("\ufffd")
        else:
            out.append(chr(unit))
        index += 1
    return "".join(out)


def _has_lone_surrogate(value: str) -> bool:
    return any(0xD800 <= ord(ch) <= 0xDFFF for ch in value)


def _unit_list(kind: str, value: Any) -> list[int]:
    if kind == "utf16":
        return list(value.units) if isinstance(value, Utf16) else [ord(ch) for ch in str(value)]
    return [ord(ch) for ch in str(value)]


def text_len(kind: str, value: Any) -> int:
    if kind == "utf16":
        return len(value.units) if isinstance(value, Utf16) else len(str(value).encode("utf-16-le", "surrogatepass")) // 2
    return len(str(value))


def text_slice(kind: str, value: Any, start: int, end: int) -> Any:
    if kind == "utf16":
        units = _unit_list("utf16", value)
        length = len(units)
        from_index = max(0, min(length, start + length if start < 0 else start))
        to_index = max(0, min(length, end + length if end < 0 else end))
        if from_index > to_index:
            from_index = to_index
        return Utf16(units[from_index:to_index])
    text = str(value)
    return text[start:end]


def text_get(kind: str, value: Any, index: int) -> Opt[int]:
    if index < 0:
        return None_()
    if kind == "utf16":
        units = _unit_list("utf16", value)
        if index >= len(units):
            return None_()
        return Some(units[index])
    text = str(value)
    if index >= len(text):
        return None_()
    return Some(ord(text[index]))


def text_index(kind: str, value: Any, index: int) -> Opt[Any]:
    if index < 0:
        return None_()
    if kind == "utf16":
        units = _unit_list("utf16", value)
        if index >= len(units):
            return None_()
        return Some(Utf16([units[index]]))
    text = str(value)
    if index >= len(text):
        return None_()
    return Some(text[index])


def text_chars(kind: str, value: Any) -> list[Any]:
    if kind == "utf16":
        return [Utf16([unit]) for unit in _unit_list("utf16", value)]
    return list(str(value))


def text_convert(source: str, target: str, value: Any) -> Opt[Any]:
    if source == "utf16":
        if target == "utf16":
            return Some(value if isinstance(value, Utf16) else Utf16.from_str(str(value)))
        units = _unit_list("utf16", value)
        try:
            chars = _utf16_decode(units)
        except ValueError:
            return None_()
        return _from_chars(list(chars), target)
    if source == "ascii":
        text = str(value)
        if any(ord(ch) > 0x7F for ch in text):
            return None_()
        return _from_chars(list(text), target)
    text = str(value)
    if _has_lone_surrogate(text):
        return None_()
    return _from_chars(list(text), target)


def _utf16_decode(units: list[int]) -> str:
    out: list[str] = []
    index = 0
    while index < len(units):
        unit = units[index]
        if 0xD800 <= unit <= 0xDBFF:
            if index + 1 >= len(units):
                raise ValueError("lone high surrogate")
            low = units[index + 1]
            if not 0xDC00 <= low <= 0xDFFF:
                raise ValueError("lone high surrogate")
            cp = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00)
            out.append(chr(cp))
            index += 2
            continue
        if 0xDC00 <= unit <= 0xDFFF:
            raise ValueError("lone low surrogate")
        out.append(chr(unit))
        index += 1
    return "".join(out)


def _from_chars(chars: list[str], target: str) -> Opt[Any]:
    if target == "ascii":
        if any(ord(ch) > 0x7F for ch in chars):
            return None_()
        return Some("".join(chars))
    if target == "utf16":
        return Some(Utf16.from_str("".join(chars)))
    return Some("".join(chars))


def text_to_bytes(source: str, endian: str, value: Any) -> bytes:
    if source == "ascii":
        text = str(value)
        return bytes(ord(ch) & 0x7F for ch in text)
    if source == "utf8":
        return str(value).encode("utf-8")
    little = endian != "be"
    if source == "utf16":
        out = bytearray()
        for unit in _unit_list("utf16", value):
            out.extend(int(unit).to_bytes(2, "little" if little else "big"))
        return bytes(out)
    text = str(value)
    if _has_lone_surrogate(text):
        raise ValueError("Utf32 contains a lone surrogate")
    out = bytearray()
    for ch in text:
        out.extend(ord(ch).to_bytes(4, "little" if little else "big"))
    return bytes(out)


def text_to_bytes_option(source: str, endian: str, value: Any) -> Opt[bytes]:
    if source in ("utf8", "utf32") and _has_lone_surrogate(str(value)):
        return None_()
    if source == "ascii" and any(ord(ch) > 0x7F for ch in str(value)):
        return None_()
    return Some(text_to_bytes(source, endian, value))


@overload
def bytes_to_text(target: Literal["ascii", "utf8", "utf32"], endian: str, value: bytes) -> Opt[str]: ...

@overload
def bytes_to_text(target: Literal["utf16"], endian: str, value: bytes) -> Opt[Utf16]: ...

def bytes_to_text(target: str, endian: str, value: bytes) -> Opt[Any]:
    if target == "ascii":
        if any(byte > 0x7F for byte in value):
            return None_()
        return Some(value.decode("ascii"))
    if target == "utf8":
        try:
            return Some(value.decode("utf-8"))
        except UnicodeDecodeError:
            return None_()
    little = endian != "be"
    if target == "utf16":
        if len(value) % 2 != 0:
            return None_()
        units = [
            int.from_bytes(
                value[index : index + 2], "little" if little else "big"
            )
            for index in range(0, len(value), 2)
        ]
        return Some(Utf16(units))
    if len(value) % 4 != 0:
        return None_()
    chars: list[str] = []
    for index in range(0, len(value), 4):
        cp = int.from_bytes(
            value[index : index + 4], "little" if little else "big"
        )
        if cp > 0x10FFFF or 0xD800 <= cp <= 0xDFFF:
            return None_()
        chars.append(chr(cp))
    return Some("".join(chars))


def validate_text(kind: str, value: Any) -> None:
    if kind == "utf16":
        if not isinstance(value, Utf16):
            raise ValueError("expected Utf16")
        for unit in value.units:
            if not 0 <= unit <= 0xFFFF:
                raise ValueError("invalid Utf16 code unit")
        return
    if not isinstance(value, str):
        raise ValueError(f"expected {kind} str")
    if kind == "ascii":
        if any(ord(ch) > 0x7F for ch in value):
            raise ValueError("Ascii contains a non-ASCII code point")
        return
    if _has_lone_surrogate(value):
        raise ValueError(f"{kind} contains a lone surrogate")


# --- Full text operations on Utf8 -----------------------------------------


def utf8_len(value: str) -> int:
    return len(value)


def utf8_slice(value: str, start: int, end: int) -> str:
    return value[start:end]


def utf8_chars(value: str) -> list[str]:
    return list(value)


_ASCII_WS = " \t\n\r"


def _trim_ascii(value: str) -> str:
    return value.strip(_ASCII_WS)


def _is_unicode_whitespace(ch: str) -> bool:
    cp = ord(ch)
    return (
        0x0009 <= cp <= 0x000D
        or cp == 0x0020
        or cp == 0x0085
        or cp == 0x00A0
        or cp == 0x1680
        or 0x2000 <= cp <= 0x200A
        or cp in (0x2028, 0x2029, 0x202F, 0x205F, 0x3000)
    )


def _is_blank_line(line: str) -> bool:
    return all(_is_unicode_whitespace(ch) for ch in line)


def _leading_whitespace_count(line: str) -> int:
    count = 0
    for ch in line:
        if not _is_unicode_whitespace(ch):
            break
        count += 1
    return count


def utf8_trim(value: str) -> str:
    return _trim_ascii(value)


def utf8_trim_indent(value: str) -> str:
    lines = value.split("\n")
    if lines and lines[0] == "":
        lines = lines[1:]
    while lines and _is_blank_line(lines[-1]):
        lines.pop()
    non_blank = [line for line in lines if not _is_blank_line(line)]
    common = min((_leading_whitespace_count(line) for line in non_blank), default=0)
    return "\n".join(line[common:] for line in lines)


def utf8_lower(value: str) -> str:
    return "".join(
        chr(ord(ch) + 32) if "A" <= ch <= "Z" else ch for ch in value
    )


def utf8_upper(value: str) -> str:
    return "".join(
        chr(ord(ch) - 32) if "a" <= ch <= "z" else ch for ch in value
    )


def utf8_split(value: str, separator: str) -> list[str]:
    if separator == "":
        return list(value)
    return value.split(separator)


def utf8_starts_with(value: str, prefix: str) -> bool:
    return value.startswith(prefix)


def utf8_ends_with(value: str, suffix: str) -> bool:
    return value.endswith(suffix)


def utf8_contains(value: str, needle: str) -> bool:
    return needle in value


def utf8_replace(value: str, old: str, new: str) -> str:
    return value.replace(old, new) if old else value


def utf8_byte_len(value: str) -> int:
    return len(value.encode("utf-8"))


def utf8_utf16_len(value: str) -> int:
    return len(value.encode("utf-16-le")) // 2


def utf8_find(value: str, needle: str) -> Opt[int]:
    if needle == "":
        return Some(0)
    index = value.find(needle)
    if index < 0:
        return None_()
    return Some(index)


def utf8_lines(value: str) -> list[str]:
    if value == "":
        return []
    parts = value.split("\n")
    if value.endswith("\n"):
        parts.pop()
    return [line[:-1] if line.endswith("\r") else line for line in parts]


def utf8_repeat(value: str, count: int) -> str:
    length = utf8_byte_len(value)
    if length == 0 or count == 0:
        return ""
    max_repeat_bytes = (1 << 53) - 1
    if count > max_repeat_bytes // length:
        raise OverflowError("utf8.repeat length overflow")
    return value * count


def utf8_parse_int(value: str) -> Opt[int]:
    text = _trim_ascii(value)
    negative = text[:1] == "-"
    digits = text[1:] if text[:1] in ("+", "-") else text
    if not digits or not all(char in "0123456789" for char in digits):
        return None_()
    # Bound the digit count before calling int(): Python 3.11+ rejects very
    # long digit strings with ValueError instead of parsing them.
    significant = digits.lstrip("0") or "0"
    if len(significant) > 19:
        return None_()
    parsed = -int(significant) if negative else int(significant)
    if parsed < -(1 << 63) or parsed > (1 << 63) - 1:
        return None_()
    return Some(parsed)


text_validate = validate_text

__all__ = [
    "Utf16",
    "bytes_to_text",
    "text_chars",
    "text_convert",
    "text_get",
    "text_index",
    "text_len",
    "text_slice",
    "text_to_bytes",
    "text_to_bytes_option",
    "text_validate",
    "validate_text",
    "utf8_byte_len",
    "utf8_chars",
    "utf8_contains",
    "utf8_ends_with",
    "utf8_find",
    "utf8_len",
    "utf8_lines",
    "utf8_lower",
    "utf8_parse_bool",
    "utf8_parse_fixed",
    "utf8_parse_int",
    "utf8_repeat",
    "utf8_replace",
    "utf8_slice",
    "utf8_split",
    "utf8_starts_with",
    "utf8_trim",
    "utf8_trim_indent",
    "utf8_upper",
    "utf8_utf16_len",
    "boundary_text",
]


def boundary_text(kind: str, value: Any, mode: str) -> Any:
    if mode == "trap":
        validate_text(kind, value)
        return value
    if kind == "utf16":
        if not isinstance(value, Utf16):
            raise ValueError("expected Utf16")
        return value
    if not isinstance(value, str):
        raise ValueError(f"expected {kind} str")
    if kind == "ascii":
        return "".join(ch if ord(ch) <= 0x7F else "?" for ch in value)
    out: list[str] = []
    for ch in value:
        code = ord(ch)
        if 0xD800 <= code <= 0xDFFF:
            out.append("\ufffd")
        else:
            out.append(ch)
    return "".join(out)


def utf8_parse_bool(value: str) -> Opt[bool]:
    text = _trim_ascii(value)
    if text == "true":
        return Some(True)
    if text == "false":
        return Some(False)
    return None_()


def utf8_parse_fixed(value: str, bits: int, signed: bool) -> Opt[int]:
    text = _trim_ascii(value)
    if not text:
        return None_()
    negative = False
    body = text
    if body[:1] in ("+", "-"):
        negative = body[0] == "-"
        body = body[1:]
    if not body or not all(ch in "0123456789" for ch in body):
        return None_()
    if not signed and negative:
        return None_()
    significant = body.lstrip("0") or "0"
    if len(significant) > 40:
        return None_()
    magnitude = int(significant)
    parsed = -magnitude if negative else magnitude
    if signed:
        lo = -(1 << (bits - 1))
        hi = (1 << (bits - 1)) - 1
    else:
        lo = 0
        hi = (1 << bits) - 1
    if parsed < lo or parsed > hi:
        return None_()
    return Some(parsed)
