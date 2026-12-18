"""Lingua Tungga runtime (Python). Generated packages inline this file."""

from __future__ import annotations

from dataclasses import dataclass
from functools import cmp_to_key
from typing import Any, Callable, Generic, Iterable, TypeVar, cast

from .core import _compare_entries
from .display import cmp, disp, eq
from .option import None_, Opt, Some

K = TypeVar("K")
V = TypeVar("V")
E = TypeVar("E")
P = TypeVar("P")


def _sorted_entries(value: dict[K, V]) -> list[tuple[K, V]]:
    def compare(left: tuple[K, V], right: tuple[K, V]) -> int:
        return cmp(left[0], right[0])

    return sorted(value.items(), key=cmp_to_key(compare))


def map_len(value: dict[K, V]) -> int:
    return len(value)


def map_get(value: dict[K, V], key: K) -> Opt[V]:
    if key in value:
        return Some(value[key])
    return None_()


def _sorted_dict(value: dict[K, V]) -> dict[K, V]:
    keys = sorted(value.keys(), key=cmp_key())
    return {key: value[key] for key in keys}


def cmp_key() -> Any:
    from functools import cmp_to_key

    return cmp_to_key(cmp)


def map_insert(value: dict[K, V], key: K, item: V) -> dict[K, V]:
    out = dict(value)
    out[key] = item
    return _sorted_dict(out)


def map_remove(value: dict[K, V], key: K) -> dict[K, V]:
    out = dict(value)
    out.pop(key, None)
    return _sorted_dict(out)


def map_keys(value: dict[K, V]) -> list[K]:
    return [key for key, _ in _sorted_entries(value)]


def map_values(value: dict[K, V]) -> list[V]:
    return [item for _, item in _sorted_entries(value)]


def map_entries(value: dict[K, V], make: Callable[[K, V], P]) -> list[P]:
    return [make(key, item) for key, item in _sorted_entries(value)]


def map_contains_key(value: dict[K, V], key: K) -> bool:
    return key in value


def native_map_from(
    entries: list[E], key: Callable[[E], K], value: Callable[[E], V]
) -> dict[K, V]:
    out: dict[K, V] = {}
    for entry in entries:
        out[key(entry)] = value(entry)
    return _sorted_dict(out)


# --- Ordered-entry fallback for unhashable/composite keys -------------------


@dataclass(frozen=True)
class LMap(Generic[K, V]):
    entries: tuple[tuple[K, V], ...]

    @staticmethod
    def empty() -> "LMap[K, V]":
        return LMap(())

    def _from(self, entries: Iterable[tuple[K, V]]) -> "LMap[K, V]":
        def compare_entries(left: tuple[K, V], right: tuple[K, V]) -> int:
            return cmp(left[0], right[0])

        sorted_entries = sorted(entries, key=cmp_to_key(compare_entries))
        # Sorted keys make equal keys adjacent, so one pass replaces the old
        # O(n^2) scan. The later entry wins, which keeps `insert` last-wins.
        unique: list[tuple[K, V]] = []
        for entry in sorted_entries:
            if unique and eq(unique[-1][0], entry[0]):
                unique[-1] = entry
            else:
                unique.append(entry)
        return LMap(tuple(unique))

    @staticmethod
    def create(entries: Iterable[tuple[K, V]]) -> "LMap[K, V]":
        return LMap[K, V](())._from(entries)

    def len(self) -> int:
        return len(self.entries)

    def _slot(self, key: K) -> int:
        low, high = 0, len(self.entries) - 1
        while low <= high:
            middle = (low + high) // 2
            step = cmp(self.entries[middle][0], key)
            if step == 0:
                return middle
            if step < 0:
                low = middle + 1
            else:
                high = middle - 1
        return -1

    def get(self, key: K) -> Opt[V]:
        slot = self._slot(key)
        if slot >= 0 and eq(self.entries[slot][0], key):
            return Some(self.entries[slot][1])
        # Pathological keys (NaN) break the order, so fall back to a scan.
        for entry_key, entry_value in self.entries:
            if eq(entry_key, key):
                return Some(entry_value)
        return None_()

    def insert(self, key: K, value: V) -> "LMap[K, V]":
        return self._from((*self.entries, (key, value)))

    def remove(self, key: K) -> "LMap[K, V]":
        return self._from(entry for entry in self.entries if not eq(entry[0], key))

    def entries_pairs(self, make: Callable[[K, V], P]) -> list[P]:
        return [make(key, value) for key, value in self.entries]

    def keys(self) -> list[K]:
        return [entry[0] for entry in self.entries]

    def values(self) -> list[V]:
        return [entry[1] for entry in self.entries]

    def contains_key(self, key: K) -> bool:
        slot = self._slot(key)
        if slot >= 0 and eq(self.entries[slot][0], key):
            return True
        return any(eq(entry[0], key) for entry in self.entries)

    def lt_eq(self, other: Any) -> bool:
        if not isinstance(other, LMap) or len(other.entries) != len(self.entries):
            return False
        return all(
            eq(left[0], right[0]) and eq(left[1], right[1])
            for left, right in zip(self.entries, other.entries)
        )

    def lt_cmp(self, other: Any) -> int:
        if not isinstance(other, LMap):
            return 0
        return _compare_entries(self.entries, other.entries)

    def to_display(self) -> str:
        return (
            "Map("
            + ", ".join(f"{disp(key)}: {disp(value)}" for key, value in self.entries)
            + ")"
        )

    def __str__(self) -> str:
        return self.to_display()


def map_from(
    entries: list[E], key: Callable[[E], K], value: Callable[[E], V]
) -> "LMap[K, V]":
    """One bulk build: collect every pair, then sort and dedupe once."""
    return LMap.create((key(entry), value(entry)) for entry in entries)


__all__ = [
    'LMap',
    'map_contains_key',
    'map_entries',
    'map_from',
    'map_get',
    'map_insert',
    'map_keys',
    'map_len',
    'map_remove',
    'map_values',
    'native_map_from',
]
