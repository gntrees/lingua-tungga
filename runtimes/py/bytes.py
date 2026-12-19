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
    'bytes_concat',
    'bytes_empty',
    'bytes_from_str',
    'bytes_get',
    'bytes_get_int',
    'bytes_len',
    'bytes_put_int',
    'bytes_slice',
    'bytes_to_str',
]
