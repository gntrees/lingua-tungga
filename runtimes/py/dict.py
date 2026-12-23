"""Lingua Tungga runtime (Python). Generated packages inline this file."""

from __future__ import annotations

from typing import Callable, Iterable, TypeVar

from .option import None_, Opt, Some

V = TypeVar("V")
P = TypeVar("P")


# --- Dict<V>: native insertion-ordered dict with string keys ---------------


def dict_of(entries: Iterable[tuple[str, V]]) -> dict[str, V]:
    out: dict[str, V] = {}
    for key, value in entries:
        out[key] = value
    return out


def dict_empty() -> dict[str, V]:
    return {}


def dict_len(value: dict[str, V]) -> int:
    return len(value)


def dict_get(value: dict[str, V], key: str) -> Opt[V]:
    if key in value:
        return Some(value[key])
    return None_()


def dict_insert(value: dict[str, V], key: str, item: V) -> dict[str, V]:
    out = dict(value)
    out[key] = item
    return out


def dict_remove(value: dict[str, V], key: str) -> dict[str, V]:
    return {entry_key: entry_value for entry_key, entry_value in value.items() if entry_key != key}


def dict_insert_mut(value: dict[str, V], key: str, item: V) -> dict[str, V]:
    value[key] = item
    return value


def dict_remove_mut(value: dict[str, V], key: str) -> dict[str, V]:
    value.pop(key, None)
    return value


def dict_entries(value: dict[str, V], make: Callable[[str, V], P]) -> list[P]:
    return [make(key, item) for key, item in value.items()]


def dict_keys(value: dict[str, V]) -> list[str]:
    return list(value.keys())


def dict_values(value: dict[str, V]) -> list[V]:
    return list(value.values())


def dict_contains_key(value: dict[str, V], key: str) -> bool:
    return key in value


__all__ = [
    'dict_contains_key',
    'dict_empty',
    'dict_entries',
    'dict_get',
    'dict_insert',
    'dict_insert_mut',
    'dict_keys',
    'dict_len',
    'dict_of',
    'dict_remove',
    'dict_remove_mut',
    'dict_values',
]
