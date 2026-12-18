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


__all__ = [
    'bytes_concat',
    'bytes_empty',
    'bytes_from_str',
    'bytes_get',
    'bytes_len',
    'bytes_slice',
    'bytes_to_str',
]
