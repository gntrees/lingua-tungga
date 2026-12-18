"""Lingua Tungga runtime (Python). Generated packages inline this file."""

from __future__ import annotations

import json
import re
from typing import Any

from .decimal import decimal_json_string, decimal_parse_raw
from .dict import dict_of
from .result import Err, Ok, Res


# --- JSON -------------------------------------------------------------------
# The reader builds the caller's `Value` through that class, so the runtime never
# needs to know the type. JSON numbers classify by lexeme: plain integers that
# fit i64 become `Int`; other integers and fractional/exponent tokens become
# exact `Decimal` values.


class _JsonError(Exception):
    pass


class _JsonReader:
    def __init__(self, text: str, make: Any) -> None:
        self.text = text
        self.make = make
        self.pos = 0

    def fail(self, message: str) -> None:
        raise _JsonError(f"{message} at offset {self.pos}")

    def space(self) -> None:
        while self.pos < len(self.text) and self.text[self.pos] in " \t\n\r":
            self.pos += 1

    def take(self) -> str:
        if self.pos >= len(self.text):
            self.fail("unexpected end of input")
        char = self.text[self.pos]
        self.pos += 1
        return char

    def expect(self, char: str) -> None:
        if self.take() != char:
            self.fail(f"expected `{char}`")

    def value(self, depth: int = 0) -> Any:
        if depth > 128:
            self.fail("nesting is too deep")
        self.space()
        if self.pos >= len(self.text):
            self.fail("unexpected end of input")
        char = self.text[self.pos]
        if char == "{":
            return self.object(depth)
        if char == "[":
            return self.array(depth)
        if char == '"':
            return getattr(self.make, "str")(self.string())
        if char == "-" or char.isdigit():
            return self.number()
        if self.text.startswith("true", self.pos):
            self.pos += 4
            return getattr(self.make, "bool")(True)
        if self.text.startswith("false", self.pos):
            self.pos += 5
            return getattr(self.make, "bool")(False)
        if self.text.startswith("null", self.pos):
            self.pos += 4
            return getattr(self.make, "null")
        self.fail("expected a value")

    def object(self, depth: int) -> Any:
        self.expect("{")
        entries: list[tuple[str, Any]] = []
        self.space()
        if self.pos < len(self.text) and self.text[self.pos] == "}":
            self.pos += 1
            return getattr(self.make, "object")(dict_of(entries))
        while True:
            self.space()
            if self.pos >= len(self.text) or self.text[self.pos] != '"':
                self.fail("expected a key")
            key = self.string()
            self.space()
            self.expect(":")
            entries.append((key, self.value(depth + 1)))
            self.space()
            char = self.take()
            if char == "}":
                return getattr(self.make, "object")(dict_of(entries))
            if char != ",":
                self.fail("expected `,` or `}`")

    def array(self, depth: int) -> Any:
        self.expect("[")
        items: list[Any] = []
        self.space()
        if self.pos < len(self.text) and self.text[self.pos] == "]":
            self.pos += 1
            return getattr(self.make, "array")(items)
        while True:
            items.append(self.value(depth + 1))
            self.space()
            char = self.take()
            if char == "]":
                return getattr(self.make, "array")(items)
            if char != ",":
                self.fail("expected `,` or `]`")

    def number(self) -> Any:
        start = self.pos
        if self.pos < len(self.text) and self.text[self.pos] == "-":
            self.pos += 1
        digits_start = self.pos
        while self.pos < len(self.text) and "0" <= self.text[self.pos] <= "9":
            self.pos += 1
        if self.pos == digits_start:
            self.pos = start
            self.fail("invalid number")
        is_integer = True
        if self.pos < len(self.text) and self.text[self.pos] == ".":
            is_integer = False
            self.pos += 1
            fraction_start = self.pos
            while self.pos < len(self.text) and "0" <= self.text[self.pos] <= "9":
                self.pos += 1
            if self.pos == fraction_start:
                self.pos = start
                self.fail("invalid number")
        if self.pos < len(self.text) and self.text[self.pos] in "eE":
            is_integer = False
            self.pos += 1
            if self.pos < len(self.text) and self.text[self.pos] in "+-":
                self.pos += 1
            exponent_start = self.pos
            while self.pos < len(self.text) and "0" <= self.text[self.pos] <= "9":
                self.pos += 1
            if self.pos == exponent_start:
                self.pos = start
                self.fail("invalid number")
        raw = self.text[start : self.pos]
        if not re.fullmatch(r"-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?", raw):
            self.pos = start
            self.fail("invalid number")
        if is_integer:
            digits = raw[1:] if raw.startswith("-") else raw
            if len(digits) <= 19:
                value = int(raw)
                if -(1 << 63) <= value <= (1 << 63) - 1:
                    return getattr(self.make, "int")(value)
        decimal = decimal_parse_raw(raw)
        if decimal is None:
            self.pos = start
            self.fail("number is out of range")
        return getattr(self.make, "decimal")(decimal)

    def string(self) -> str:
        self.expect('"')
        out: list[str] = []
        while True:
            char = self.take()
            if char == '"':
                return "".join(out)
            if char != "\\":
                if char < " ":
                    self.fail("control character in a string")
                out.append(char)
                continue
            escape = self.take()
            simple = {'"': '"', "\\": "\\", "/": "/", "b": "\b", "f": "\f", "n": "\n", "r": "\r", "t": "\t"}
            if escape in simple:
                out.append(simple[escape])
                continue
            if escape != "u":
                self.fail("invalid escape")
            hexdigits = self.text[self.pos : self.pos + 4]
            if len(hexdigits) != 4 or not all(c in "0123456789abcdefABCDEF" for c in hexdigits):
                self.fail("invalid escape")
            self.pos += 4
            unit = int(hexdigits, 16)
            if 0xD800 <= unit <= 0xDBFF:
                if self.text[self.pos : self.pos + 2] != "\\u":
                    self.fail("unpaired surrogate")
                self.pos += 2
                low_digits = self.text[self.pos : self.pos + 4]
                if len(low_digits) != 4 or not all(
                    c in "0123456789abcdefABCDEF" for c in low_digits
                ):
                    self.fail("unpaired surrogate")
                self.pos += 4
                low = int(low_digits, 16)
                if not (0xDC00 <= low <= 0xDFFF):
                    self.fail("unpaired surrogate")
                unit = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00)
            elif 0xDC00 <= unit <= 0xDFFF:
                self.fail("unpaired surrogate")
            if unit == 0:
                self.fail("NUL is not allowed in a Str")
            out.append(chr(unit))
            continue


def json_parse(text: str, make: Any) -> "Res[Any, str]":
    try:
        reader = _JsonReader(text, make)
        value = reader.value()
        reader.space()
        if reader.pos != len(reader.text):
            reader.fail("trailing input")
        return Ok(value)
    except _JsonError as error:
        return Err(str(error))


def json_stringify(value: Any) -> str:
    tag = value.tag
    if tag == "Null":
        return "null"
    if tag == "Bool":
        return "true" if value.values[0] else "false"
    if tag == "Int":
        return str(value.values[0])
    if tag == "Decimal":
        return decimal_json_string(value.values[0])
    if tag == "Str":
        return json.dumps(value.values[0], ensure_ascii=False)
    if tag == "Array":
        return "[" + ",".join(json_stringify(item) for item in value.values[0]) + "]"
    if tag == "Object":
        return (
            "{"
            + ",".join(
                json.dumps(key, ensure_ascii=False) + ":" + json_stringify(item)
                for key, item in value.values[0].items()
            )
            + "}"
        )
    raise AssertionError(f"json.stringify needs a Value, found {tag}")


def _json_pretty_at(value: Any, unit: str, depth: int) -> str:
    inner = unit * (depth + 1)
    outer = unit * depth
    if value.tag == "Array":
        items = value.values[0]
        if not items:
            return "[]"
        parts = [inner + _json_pretty_at(item, unit, depth + 1) for item in items]
        return "[\n" + ",\n".join(parts) + "\n" + outer + "]"
    if value.tag == "Object":
        entries = value.values[0]
        if not entries:
            return "{}"
        parts = [
            inner + json.dumps(key, ensure_ascii=False) + ": " + _json_pretty_at(item, unit, depth + 1)
            for key, item in entries.items()
        ]
        return "{\n" + ",\n".join(parts) + "\n" + outer + "}"
    return json_stringify(value)


def json_pretty(value: Any, indent: int) -> str:
    """Indented JSON; `indent` is the number of spaces per level (0 is compact)."""
    return _json_pretty_at(value, " " * max(indent, 0), 0)


__all__ = ['json_parse', 'json_pretty', 'json_stringify']
