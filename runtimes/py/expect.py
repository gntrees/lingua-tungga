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

__all__ = ['expect_contains', 'expect_equal', 'expect_err', 'expect_false', 'expect_none', 'expect_not_equal', 'expect_ok', 'expect_some', 'expect_true']


def expect_some(value: Any) -> None:
    if getattr(value, "tag", None) != "some":
        raise AssertionError(f"assertion failed: expected Some(_), got {disp(value)}")


def expect_none(value: Any) -> None:
    if getattr(value, "tag", None) != "none":
        raise AssertionError(f"assertion failed: expected None, got {disp(value)}")


def expect_ok(value: Any) -> None:
    if getattr(value, "tag", None) != "ok":
        raise AssertionError(f"assertion failed: expected Ok(_), got {disp(value)}")


def expect_err(value: Any) -> None:
    if getattr(value, "tag", None) != "err":
        raise AssertionError(f"assertion failed: expected Err(_), got {disp(value)}")
