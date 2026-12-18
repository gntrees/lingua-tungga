"""Lingua Tungga runtime (Python). Generated packages inline this file."""

from __future__ import annotations

import json
import re
import textwrap
from dataclasses import dataclass, fields, is_dataclass
from functools import cmp_to_key
from typing import Any, Callable, Generic, Iterable, Sequence, TypeVar, cast
from .display import cmp

T = TypeVar("T")
U = TypeVar("U")
A = TypeVar("A")
K = TypeVar("K")
V = TypeVar("V")
E = TypeVar("E")
P = TypeVar("P")
F = TypeVar("F")

def ordering(result: int, less: T, equal: T, greater: T) -> T:
    """Turn a `cmp` result into the prelude's `Ordering` variants."""
    if result < 0:
        return less
    if result > 0:
        return greater
    return equal

__all__ = ['ordering']
