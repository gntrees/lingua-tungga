"""Lingua Tungga runtime (Python). Generated packages inline this file."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any, Callable, Generic, Iterable, TypeVar, cast

from .display import disp, eq

T = TypeVar("T")


def set_len(value: set[T]) -> int:
    return len(value)


def set_insert(value: set[T], item: T) -> set[T]:
    out = set(value)
    out.add(item)
    return out


def set_remove(value: set[T], item: T) -> set[T]:
    out = set(value)
    out.discard(item)
    return out


def set_contains(value: set[T], item: T) -> bool:
    return item in value


def set_union(left: set[T], right: set[T]) -> set[T]:
    return left | right


def set_intersect(left: set[T], right: set[T]) -> set[T]:
    return left & right


def set_difference(left: set[T], right: set[T]) -> set[T]:
    return left - right


def set_is_subset(left: set[T], right: set[T]) -> bool:
    return left <= right


def set_is_superset(left: set[T], right: set[T]) -> bool:
    return left >= right


def set_symmetric_difference(left: set[T], right: set[T]) -> set[T]:
    return left ^ right


def set_items(value: set[T]) -> list[T]:
    return sorted(value, key=cmp_key())


# --- Ordered-entry fallback for unhashable/composite elements ---------------


@dataclass(frozen=True)
class LSet(Generic[T]):
    items: tuple[T, ...]

    @staticmethod
    def empty() -> "LSet[Any]":
        return LSet(())

    def _from(self, values: Iterable[T]) -> "LSet[T]":
        unique: list[T] = []
        for value in values:
            if not any(eq(existing, value) for existing in unique):
                unique.append(value)
        unique.sort(key=cmp_key())
        return LSet(tuple(unique))

    @staticmethod
    def create(values: Iterable[T]) -> "LSet[T]":
        return LSet[T](())._from(values)

    def len(self) -> int:
        return len(self.items)

    def insert(self, value: T) -> "LSet[T]":
        return self._from((*self.items, value))

    def remove(self, value: T) -> "LSet[T]":
        return self._from(item for item in self.items if not eq(item, value))

    def contains(self, value: T) -> bool:
        return any(eq(item, value) for item in self.items)

    def union(self, other: "LSet[T]") -> "LSet[T]":
        return self._from((*self.items, *other.items))

    def intersect(self, other: "LSet[T]") -> "LSet[T]":
        return self._from(item for item in self.items if other.contains(item))

    def difference(self, other: "LSet[T]") -> "LSet[T]":
        return self._from(item for item in self.items if not other.contains(item))

    def is_subset(self, other: "LSet[T]") -> bool:
        return all(other.contains(item) for item in self.items)

    def is_superset(self, other: "LSet[T]") -> bool:
        return other.is_subset(self)

    def symmetric_difference(self, other: "LSet[T]") -> "LSet[T]":
        return self._from(
            [item for item in self.items if not other.contains(item)]
            + [item for item in other.items if not self.contains(item)]
        )

    def lt_eq(self, other: Any) -> bool:
        if not isinstance(other, LSet) or len(other.items) != len(self.items):
            return False
        return all(eq(left, right) for left, right in zip(self.items, other.items))

    def lt_cmp(self, other: Any) -> int:
        from .core import _compare_items

        if not isinstance(other, LSet):
            return 0
        return _compare_items(self.items, other.items)

    def to_display(self) -> str:
        return "Set(" + ", ".join(disp(item) for item in self.items) + ")"

    def __str__(self) -> str:
        return self.to_display()


def cmp_key() -> Any:
    from functools import cmp_to_key
    from .display import cmp

    return cmp_to_key(cmp)


__all__ = [
    'LSet',
    'set_contains',
    'set_difference',
    'set_is_subset',
    'set_is_superset',
    'set_symmetric_difference',
    'set_items',
    'set_insert',
    'set_intersect',
    'set_len',
    'set_remove',
    'set_union',
]
