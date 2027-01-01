"""Lingua Tungga runtime (Python). Generated packages inline this file."""

from __future__ import annotations

import json
import re
import textwrap
from dataclasses import dataclass, fields, is_dataclass
from functools import cmp_to_key
from typing import Any, Callable, Generic, Iterable, Sequence, TypeVar, cast
from .display import disp, eq

T = TypeVar("T")
U = TypeVar("U")
A = TypeVar("A")
K = TypeVar("K")
V = TypeVar("V")
E = TypeVar("E")
P = TypeVar("P")
F = TypeVar("F")

# --- Test assertions --------------------------------------------------------


def expect_equal(actual: Any, expected: Any) -> None:
    if not eq(actual, expected):
        raise AssertionError(
            f"assertion failed: expected {disp(expected)}, got {disp(actual)}"
        )


def expect_not_equal(actual: Any, expected: Any) -> None:
    if eq(actual, expected):
        raise AssertionError(
            f"assertion failed: expected {disp(actual)} to differ from {disp(expected)}"
        )


def expect_true(value: bool) -> None:
    if not value:
        raise AssertionError("assertion failed: expected true")


def expect_false(value: bool) -> None:
    if value:
        raise AssertionError("assertion failed: expected false")

def expect_contains(ok: bool, needle: Any) -> None:
    if not ok:
        raise AssertionError(
            f"assertion failed: expected container to contain {disp(needle)}"
        )

__all__ = ['expect_contains', 'expect_equal', 'expect_false', 'expect_not_equal', 'expect_true']
