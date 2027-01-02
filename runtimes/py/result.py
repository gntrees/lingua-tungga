"""Lingua Tungga runtime (Python). Generated packages inline this file."""

from __future__ import annotations

import json
import re
import textwrap
from dataclasses import dataclass, field
from functools import cmp_to_key
from typing import Any, Callable, Generic, Iterable, Sequence, TypeVar, cast
from .display import disp, disp_desc

T = TypeVar("T")
U = TypeVar("U")
A = TypeVar("A")
K = TypeVar("K")
V = TypeVar("V")
E = TypeVar("E")
P = TypeVar("P")
F = TypeVar("F")

@dataclass(frozen=True)
class Res(Generic[T, E]):
    tag: str  # "ok" | "err"
    values: tuple[Any, ...]
    order: int
    kind: Any = field(default=None, compare=False, repr=False)

    def to_display(self) -> str:
        if self.kind is not None:
            return disp_desc(self, self.kind)
        if self.tag == "ok":
            return f"Ok({disp(self.values[0])})"
        return f"Err({disp(self.values[0])})"

    def __str__(self) -> str:
        return self.to_display()


def Ok(value: T, kind: Any = None) -> Res[T, Any]:
    return Res("ok", (value,), 0, kind)


def Err(value: E, kind: Any = None) -> Res[Any, E]:
    return Res("err", (value,), 1, kind)


def res_is_ok(value: Res[Any, Any]) -> bool:
    return value.tag == "ok"


def res_is_err(value: Res[Any, Any]) -> bool:
    return value.tag == "err"


def res_unwrap(value: Res[T, E]) -> T:
    if value.tag == "err":
        raise ValueError(f"unwrap on Err({disp(value.values[0])})")
    return cast(T, value.values[0])


def res_unwrap_or(value: Res[T, E], fallback: T) -> T:
    return cast(T, value.values[0]) if value.tag == "ok" else fallback


def res_map(value: Res[T, E], f: Callable[[T], U]) -> Res[U, E]:
    return (
        Ok(f(cast(T, value.values[0])))
        if value.tag == "ok"
        else Err(cast(E, value.values[0]))
    )


def res_map_err(value: Res[T, E], f: Callable[[E], F]) -> Res[T, F]:
    return (
        Ok(cast(T, value.values[0]))
        if value.tag == "ok"
        else Err(f(cast(E, value.values[0])))
    )


def res_and_then(value: Res[T, E], f: Callable[[T], Res[U, E]]) -> Res[U, E]:
    return (
        f(cast(T, value.values[0]))
        if value.tag == "ok"
        else Err(cast(E, value.values[0]))
    )

__all__ = ['Err', 'Ok', 'Res', 'res_and_then', 'res_is_err', 'res_is_ok', 'res_map', 'res_map_err', 'res_or_else', 'res_unwrap', 'res_unwrap_or', 'res_unwrap_or_else']


def res_or_else(value: Res[T, E], f: Callable[[E], Res[T, F]]) -> Res[T, F]:
    if value.tag == "ok":
        return Ok(cast(T, value.values[0]))
    return f(cast(E, value.values[0]))


def res_unwrap_or_else(value: Res[T, E], f: Callable[[E], T]) -> T:
    if value.tag == "ok":
        return cast(T, value.values[0])
    return f(cast(E, value.values[0]))
