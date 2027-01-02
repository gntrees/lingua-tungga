"""Lingua Tungga runtime (Python). Generated packages inline this file."""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Callable, Generic, TypeVar, cast

from .display import disp, disp_desc

T = TypeVar("T")
U = TypeVar("U")
E = TypeVar("E")


# --- Option / Result --------------------------------------------------------


@dataclass(frozen=True)
class Opt(Generic[T]):
    tag: str  # "some" | "none"
    values: tuple[Any, ...]
    order: int
    kind: Any = field(default=None, compare=False, repr=False)

    def to_display(self) -> str:
        if self.kind is not None:
            return disp_desc(self, self.kind)
        if self.tag == "none":
            return "None"
        return f"Some({disp(self.values[0])})"

    def __str__(self) -> str:
        return self.to_display()


def Some(value: T, kind: Any = None) -> Opt[T]:
    return Opt("some", (value,), 1, kind)


def None_(kind: Any = None) -> Opt[Any]:
    return Opt("none", (), 0, kind)


def array_get(items: tuple[Any, ...], index: int) -> Opt[Any]:
    if index < 0 or index >= len(items):
        return None_()
    return Some(items[index])


def opt_is_some(value: Opt[Any]) -> bool:
    return value.tag == "some"


def opt_is_none(value: Opt[Any]) -> bool:
    return value.tag == "none"


def opt_unwrap(value: Opt[T]) -> T:
    if value.tag == "none":
        raise ValueError("unwrap on None")
    return cast(T, value.values[0])


def opt_unwrap_or(value: Opt[T], fallback: T) -> T:
    return cast(T, value.values[0]) if value.tag == "some" else fallback


def opt_map(value: Opt[T], f: Callable[[T], U]) -> Opt[U]:
    return Some(f(cast(T, value.values[0]))) if value.tag == "some" else None_()


def opt_and_then(value: Opt[T], f: Callable[[T], Opt[U]]) -> Opt[U]:
    return f(cast(T, value.values[0])) if value.tag == "some" else None_()


__all__ = ['None_', 'Opt', 'Some', 'array_get', 'opt_and_then', 'opt_filter', 'opt_is_none', 'opt_is_some', 'opt_map', 'opt_ok_or', 'opt_or_else', 'opt_unwrap', 'opt_unwrap_or']


def opt_ok_or(value: Opt[T], err: E) -> Any:
    from .result import Err, Ok
    return Ok(cast(T, value.values[0])) if value.tag == "some" else Err(err)


def opt_filter(value: Opt[T], f: Callable[[T], bool]) -> Opt[T]:
    if value.tag == "some" and f(cast(T, value.values[0])):
        return value
    return None_()


def opt_or_else(value: Opt[T], f: Callable[[], Opt[T]]) -> Opt[T]:
    return value if value.tag == "some" else f()
