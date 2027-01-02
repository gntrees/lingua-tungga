"""Lingua Tungga runtime (bytes domain). Generated packages inline this file."""

from __future__ import annotations

from .option import None_, Opt, Some


def bytes_empty() -> bytes:
    return b""


def bytes_from_str(value: str) -> bytes:
    return value.encode("utf-8")


def bytes_to_str(value: bytes) -> Opt[str]:
    if b"\x00" in value:
        return None_()
    try:
        return Some(value.decode("utf-8"))
    except UnicodeDecodeError:
        return None_()


def bytes_len(value: bytes) -> int:
    return len(value)


def bytes_get(value: bytes, index: int) -> Opt[int]:
    if index < 0 or index >= len(value):
        return None_()
    return Some(value[index])


def bytes_slice(value: bytes, start: int, end: int) -> bytes:
    return value[start:end]


def bytes_concat(left: bytes, right: bytes) -> bytes:
    return left + right


def bytes_get_int(
    value: bytes, offset: int, bits: int, signed: bool, little: bool
) -> Opt[int]:
    width = bits // 8
    if offset < 0 or offset + width > len(value):
        return None_()
    chunk = value[offset : offset + width]
    return Some(int.from_bytes(chunk, "little" if little else "big", signed=signed))


def bytes_put_int(
    value: bytes, offset: int, item: int, bits: int, signed: bool, little: bool
) -> Opt[bytes]:
    del signed
    width = bits // 8
    if offset < 0 or offset + width > len(value):
        return None_()
    raw = (item & ((1 << bits) - 1)).to_bytes(width, "little" if little else "big", signed=False)
    out = value[:offset] + raw + value[offset + width :]
    return Some(out)


__all__ = [
    'base64_decode',
    'base64_encode',
    'bytes_concat',
    'bytes_empty',
    'bytes_from_str',
    'bytes_get',
    'bytes_get_int',
    'bytes_len',
    'bytes_put_int',
    'bytes_slice',
    'bytes_to_str',
    'hex_decode',
    'hex_encode',
]


_HEX_DIGITS = "0123456789abcdef"


def hex_encode(value: bytes) -> str:
    return "".join(f"{byte:02x}" for byte in value)


def _hex_nibble(ch: str) -> int:
    if "0" <= ch <= "9":
        return ord(ch) - 48
    if "a" <= ch <= "f":
        return ord(ch) - 87
    if "A" <= ch <= "F":
        return ord(ch) - 55
    return -1


def hex_decode(value: str) -> Opt[bytes]:
    if len(value) % 2 != 0:
        return None_()
    out = bytearray()
    for index in range(0, len(value), 2):
        hi = _hex_nibble(value[index])
        lo = _hex_nibble(value[index + 1])
        if hi < 0 or lo < 0:
            return None_()
        out.append((hi << 4) | lo)
    return Some(bytes(out))


_B64_ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"


def base64_encode(value: bytes) -> str:
    out: list[str] = []
    for index in range(0, len(value), 3):
        b0 = value[index]
        has1 = index + 1 < len(value)
        has2 = index + 2 < len(value)
        b1 = value[index + 1] if has1 else 0
        b2 = value[index + 2] if has2 else 0
        out.append(_B64_ALPHABET[b0 >> 2])
        out.append(_B64_ALPHABET[((b0 & 3) << 4) | (b1 >> 4)])
        out.append(_B64_ALPHABET[((b1 & 15) << 2) | (b2 >> 6)] if has1 else "=")
        out.append(_B64_ALPHABET[b2 & 63] if has2 else "=")
    return "".join(out)


def _b64_value(ch: str) -> int:
    code = ord(ch)
    if 65 <= code <= 90:
        return code - 65
    if 97 <= code <= 122:
        return code - 71
    if 48 <= code <= 57:
        return code + 4
    if ch == "+":
        return 62
    if ch == "/":
        return 63
    return -1


def base64_decode(value: str) -> Opt[bytes]:
    if len(value) % 4 != 0:
        return None_()
    out = bytearray()
    for index in range(0, len(value), 4):
        last = index + 4 == len(value)
        c0 = _b64_value(value[index])
        c1 = _b64_value(value[index + 1])
        ch2 = value[index + 2]
        ch3 = value[index + 3]
        pad2 = ch2 == "="
        pad3 = ch3 == "="
        if c0 < 0 or c1 < 0:
            return None_()
        if pad2 and not pad3:
            return None_()
        if (pad2 or pad3) and not last:
            return None_()
        if pad2:
            if (c1 & 0x0F) != 0:
                return None_()
            out.append((c0 << 2) | (c1 >> 4))
            continue
        c2 = _b64_value(ch2)
        if c2 < 0:
            return None_()
        if pad3:
            if (c2 & 0x03) != 0:
                return None_()
            out.append((c0 << 2) | (c1 >> 4))
            out.append(((c1 & 0x0F) << 4) | (c2 >> 2))
            continue
        c3 = _b64_value(ch3)
        if c3 < 0:
            return None_()
        out.append((c0 << 2) | (c1 >> 4))
        out.append(((c1 & 0x0F) << 4) | (c2 >> 2))
        out.append(((c2 & 0x03) << 6) | c3)
    return Some(bytes(out))
