"""Lingua Tungga runtime (Python). Generated packages inline this file."""

from __future__ import annotations

from functools import cmp_to_key
from typing import Any, Callable, Iterable, TypeVar, cast

from .display import cmp, disp, eq
from .option import None_, Opt, Some

T = TypeVar("T")
U = TypeVar("U")
A = TypeVar("A")
P = TypeVar("P")


# --- List<T>: native Python list -------------------------------------------


def list_len(items: list[T]) -> int:
    return len(items)


def list_get(items: list[T], index: int) -> Opt[T]:
    if index < 0 or index >= len(items):
        return None_()
    return Some(items[index])


def list_push(items: list[T], value: T) -> list[T]:
    return [*items, value]


def list_push_mut(items: list[T], value: T) -> list[T]:
    """Append in place; only emitted when ownership analysis proves `items` is unique."""
    items.append(value)
    return items


def list_pop(items: list[T]) -> Opt[T]:
    if not items:
        return None_()
    return Some(items[-1])


def list_map(items: list[T], f: Callable[[T], U]) -> list[U]:
    return [f(item) for item in items]


def list_filter(items: list[T], f: Callable[[T], bool]) -> list[T]:
    return [item for item in items if f(item)]


def list_fold(items: list[T], init: A, f: Callable[[A, T], A]) -> A:
    result = init
    for item in items:
        result = f(result, item)
    return result


def list_any(items: list[T], f: Callable[[T], bool]) -> bool:
    return any(f(item) for item in items)


def list_all(items: list[T], f: Callable[[T], bool]) -> bool:
    return all(f(item) for item in items)


def list_sort(items: list[T]) -> list[T]:
    return sorted(items, key=cmp_to_key(cmp))


def list_enumerate(items: list[T], make: Callable[[int, T], P]) -> list[P]:
    return [make(index, item) for index, item in enumerate(items)]


def list_zip(left: list[T], right: list[U], make: Callable[[T, U], P]) -> list[P]:
    return [make(a, b) for a, b in zip(left, right)]


def list_sort_by(items: list[T], key: Callable[[T], Any]) -> list[T]:
    def compare(left: T, right: T) -> int:
        return cmp(key(left), key(right))

    return sorted(items, key=cmp_to_key(compare))


def list_reverse(items: list[T]) -> list[T]:
    return list(reversed(items))


def list_concat(left: list[T], right: list[T]) -> list[T]:
    return [*left, *right]


def list_contains(items: list[T], value: T) -> bool:
    return any(eq(item, value) for item in items)


def list_index_of(items: list[T], value: T) -> Opt[int]:
    for index, item in enumerate(items):
        if eq(item, value):
            return Some(index)
    return None_()


def list_join(items: list[str], separator: str) -> str:
    return separator.join(disp(cast(Any, item)) for item in items)


def _list_clamp(index: int, length: int) -> int:
    if index <= 0:
        return 0
    if index >= length:
        return length
    return index


def list_slice(items: list[T], start: int, end: int) -> list[T]:
    length = len(items)
    first = _list_clamp(start, length)
    last = _list_clamp(end, length)
    if first > last:
        return []
    return list(items[first:last])


def list_take(items: list[T], count: int) -> list[T]:
    return list(items[: _list_clamp(count, len(items))])


def list_drop(items: list[T], count: int) -> list[T]:
    return list(items[_list_clamp(count, len(items)) :])


def list_flat_map(items: list[T], f: Callable[[T], list[U]]) -> list[U]:
    out: list[U] = []
    for item in items:
        out.extend(f(item))
    return out


def list_unique(items: list[T]) -> list[T]:
    out: list[T] = []
    for item in items:
        if not any(eq(seen, item) for seen in out):
            out.append(item)
    return out


def list_min(items: list[T]) -> Opt[T]:
    if not items:
        return None_()
    best = items[0]
    for item in items[1:]:
        if cmp(item, best) < 0:
            best = item
    return Some(best)


def list_max(items: list[T]) -> Opt[T]:
    if not items:
        return None_()
    best = items[0]
    for item in items[1:]:
        if cmp(item, best) > 0:
            best = item
    return Some(best)


__all__ = [
    'list_all',
    'list_any',
    'list_concat',
    'list_contains',
    'list_enumerate',
    'list_filter',
    'list_flat_map',
    'list_fold',
    'list_get',
    'list_index_of',
    'list_join',
    'list_len',
    'list_map',
    'list_max',
    'list_min',
    'list_pop',
    'list_push',
    'list_push_mut',
    'list_reverse',
    'list_slice',
    'list_sort',
    'list_sort_by',
    'list_take',
    'list_drop',
    'list_unique',
    'list_zip',
]
