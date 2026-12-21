"""Lingua Tungga runtime (Python). Generated packages inline this file."""

from __future__ import annotations

from dataclasses import fields, is_dataclass
from typing import Any, TypeVar, cast

T = TypeVar("T")


# --- Display, equality, ordering -------------------------------------------


def print_value(value: Any) -> None:
    print(disp(value))


def disp(value: Any) -> str:
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, int):
        return str(value)
    if isinstance(value, str):
        return value
    if isinstance(value, bytes):
        return "Bytes(" + ", ".join(str(byte) for byte in value) + ")"
    if value is None:
        return "None"
    if isinstance(value, tuple):
        return "Array(" + ", ".join(disp(item) for item in value) + ")"
    if isinstance(value, list):
        return "List(" + ", ".join(disp(item) for item in value) + ")"
    if isinstance(value, (set, frozenset)):
        items = sorted(value, key=_cmp_key)
        return "Set(" + ", ".join(disp(item) for item in items) + ")"
    if isinstance(value, dict):
        entries = sorted(value.items(), key=_entry_key)
        return "Map(" + ", ".join(f"{disp(key)}: {disp(item)}" for key, item in entries) + ")"
    display = getattr(value, "to_display", None)
    if callable(display):
        return cast(str, display())
    return str(value)


def _cmp_key(value: Any) -> Any:
    from functools import cmp_to_key

    return cmp_to_key(cmp)(value)


def _entry_key(entry: tuple[Any, Any]) -> Any:
    from functools import cmp_to_key

    def compare(left: tuple[Any, Any], right: tuple[Any, Any]) -> int:
        return cmp(left[0], right[0])

    return cmp_to_key(compare)(entry)


def eq(a: Any, b: Any) -> bool:
    # Structural equality for native containers, records, options and results.
    if isinstance(a, bool) or isinstance(b, bool):
        return isinstance(a, bool) and isinstance(b, bool) and a == b
    if a is None or b is None:
        return a is None and b is None
    if isinstance(a, str) or isinstance(b, str):
        return isinstance(a, str) and isinstance(b, str) and a == b
    if isinstance(a, bytes) or isinstance(b, bytes):
        return isinstance(a, bytes) and isinstance(b, bytes) and a == b
    if isinstance(a, int) and isinstance(b, int):
        return a == b
    if isinstance(a, list) or isinstance(b, list):
        return (
            isinstance(a, list)
            and isinstance(b, list)
            and len(a) == len(b)
            and all(eq(left, right) for left, right in zip(a, b))
        )
    if isinstance(a, tuple) or isinstance(b, tuple):
        return (
            isinstance(a, tuple)
            and isinstance(b, tuple)
            and len(a) == len(b)
            and all(eq(left, right) for left, right in zip(a, b))
        )
    if isinstance(a, set) or isinstance(b, set):
        if not isinstance(a, set) or not isinstance(b, set) or len(a) != len(b):
            return False
        right_items = list(b)
        return all(any(eq(item, other) for other in right_items) for item in a)
    if isinstance(a, dict) or isinstance(b, dict):
        if not isinstance(a, dict) or not isinstance(b, dict) or len(a) != len(b):
            return False
        right_entries = list(b.items())
        return all(
            any(eq(key, other_key) and eq(value, other_value) for other_key, other_value in right_entries)
            for key, value in a.items()
        )
    custom = getattr(a, "lt_eq", None)
    if callable(custom):
        return bool(custom(b))
    if is_dataclass(a) and is_dataclass(b) and type(a) is type(b):
        return all(
            eq(getattr(a, field.name), getattr(b, field.name))
            for field in fields(a)
            if field.compare
        )
    return bool(a == b)


def _compare_native_dicts(left: dict[Any, Any], right: dict[Any, Any]) -> int:
    left_entries = sorted(left.items(), key=_entry_key)
    right_entries = sorted(right.items(), key=_entry_key)
    for (left_key, left_value), (right_key, right_value) in zip(left_entries, right_entries):
        step = cmp(left_key, right_key)
        if step != 0:
            return step
        step = cmp(left_value, right_value)
        if step != 0:
            return step
    return len(left_entries) - len(right_entries)


def _compare_native_sets(left: set[Any], right: set[Any]) -> int:
    left_items = sorted(left, key=_cmp_key)
    right_items = sorted(right, key=_cmp_key)
    for left_item, right_item in zip(left_items, right_items):
        step = cmp(left_item, right_item)
        if step != 0:
            return step
    return len(left_items) - len(right_items)


def cmp(a: Any, b: Any) -> int:
    compare_method = getattr(a, "lt_cmp", None)
    if callable(compare_method):
        return cast(int, compare_method(b))
    if hasattr(a, "order") and hasattr(b, "order") and hasattr(a, "values") and hasattr(b, "values"):
        if a.order != b.order:
            return -1 if a.order < b.order else 1
        for left, right in zip(a.values, b.values):
            step = cmp(left, right)
            if step != 0:
                return step
        return len(a.values) - len(b.values)
    if isinstance(a, bool) and isinstance(b, bool):
        return (a > b) - (a < b)
    if isinstance(a, int) and isinstance(b, int):
        return (a > b) - (a < b)
    if isinstance(a, str) and isinstance(b, str):
        return (a > b) - (a < b)
    if isinstance(a, bytes) and isinstance(b, bytes):
        return (a > b) - (a < b)
    if isinstance(a, list) and isinstance(b, list):
        for left, right in zip(a, b):
            step = cmp(left, right)
            if step != 0:
                return step
        return (len(a) > len(b)) - (len(a) < len(b))
    if isinstance(a, tuple) and isinstance(b, tuple):
        for left, right in zip(a, b):
            step = cmp(left, right)
            if step != 0:
                return step
        return (len(a) > len(b)) - (len(a) < len(b))
    if isinstance(a, set) and isinstance(b, set):
        return _compare_native_sets(a, b)
    if isinstance(a, dict) and isinstance(b, dict):
        return _compare_native_dicts(a, b)
    left, right = disp(a), disp(b)
    return (left > right) - (left < right)


def disp_desc(value: Any, desc: Any) -> str:
    kind = desc[0]
    if kind == "list":
        return "List(" + ", ".join(disp_desc(item, desc[1]) for item in value) + ")"
    if kind == "array":
        return "Array(" + ", ".join(disp_desc(item, desc[1]) for item in value) + ")"
    if kind == "set":
        if isinstance(value, set):
            items: list[Any] = sorted(value, key=_cmp_key)
        else:
            items = list(value.items)
        return "Set(" + ", ".join(disp_desc(item, desc[1]) for item in items) + ")"
    if kind == "map":
        if isinstance(value, dict):
            entries = sorted(value.items(), key=_entry_key)
        else:
            entries = list(value.entries)
        return (
            "Map("
            + ", ".join(
                f"{disp_desc(key, desc[1])}: {disp_desc(item, desc[2])}"
                for key, item in entries
            )
            + ")"
        )
    if kind == "dict":
        return (
            "Dict("
            + ", ".join(
                f"{key}: {disp_desc(item, desc[1])}" for key, item in value.items()
            )
            + ")"
        )
    if kind == "option":
        if value.tag == "none":
            return "None"
        return f"Some({disp_desc(value.values[0], desc[1])})"
    if kind == "result":
        if value.tag == "ok":
            return f"Ok({disp_desc(value.values[0], desc[1])})"
        return f"Err({disp_desc(value.values[0], desc[2])})"
    if kind == "decimal_fixed":
        scale = desc[1]
        if scale == 0:
            return str(value)
        sign = "-" if value < 0 else ""
        digits = str(abs(value))
        if len(digits) <= scale:
            digits = "0" * (scale - len(digits) + 1) + digits
        return f"{sign}{digits[:-scale]}.{digits[-scale:]}"
    if kind == "json_number":
        return str(value)
    return disp(value)


def _copy_any(value: Any) -> Any:
    if value is None or isinstance(value, (bool, int, str, bytes)):
        return value
    if isinstance(value, list):
        return [_copy_any(item) for item in value]
    if isinstance(value, tuple):
        return tuple(_copy_any(item) for item in value)
    if isinstance(value, set):
        return {_copy_any(item) for item in value}
    if isinstance(value, dict):
        return {_copy_any(key): _copy_any(item) for key, item in value.items()}
    if is_dataclass(value):
        constructor: Any = type(value)
        copied = constructor(
            **{field.name: _copy_any(getattr(value, field.name)) for field in fields(value)}
        )
        if hasattr(value, "_lt_descs"):
            object.__setattr__(copied, "_lt_descs", getattr(value, "_lt_descs"))
        if hasattr(value, "_lt_type"):
            object.__setattr__(copied, "_lt_type", getattr(value, "_lt_type"))
        return copied
    return value


def _copy_desc(value: Any, desc: Any) -> Any:
    kind = desc[0]
    if kind == "list":
        return [_copy_desc(item, desc[1]) for item in value]
    if kind == "array":
        return tuple(_copy_desc(item, desc[1]) for item in value)
    if kind == "set":
        if isinstance(value, set):
            return {_copy_desc(item, desc[1]) for item in value}
        return type(value).create(_copy_desc(item, desc[1]) for item in value.items)
    if kind == "map":
        if isinstance(value, dict):
            copied = {
                _copy_desc(key, desc[1]): _copy_desc(item, desc[2])
                for key, item in value.items()
            }
            keys = sorted(copied.keys(), key=_cmp_key)
            return {key: copied[key] for key in keys}
        return type(value).create(
            (_copy_desc(key, desc[1]), _copy_desc(item, desc[2]))
            for key, item in value.entries
        )
    if kind == "dict":
        return {key: _copy_desc(item, desc[1]) for key, item in value.items()}
    if kind == "option":
        if value.tag == "none":
            return value
        return type(value)(
            value.tag,
            (_copy_desc(value.values[0], desc[1]),),
            value.order,
            value.kind,
        )
    if kind == "result":
        payload_desc = desc[1] if value.tag == "ok" else desc[2]
        return type(value)(
            value.tag,
            (_copy_desc(value.values[0], payload_desc),),
            value.order,
            value.kind,
        )
    if kind == "named":
        return _copy_any(value) if desc[1] else value
    if kind == "named_struct":
        copied = type(value)(
            **{
                field.name: _copy_desc(getattr(value, field.name), field_desc)
                for field, field_desc in zip(fields(value), desc[1])
            }
        )
        if hasattr(value, "_lt_descs"):
            object.__setattr__(copied, "_lt_descs", getattr(value, "_lt_descs"))
        if hasattr(value, "_lt_type"):
            object.__setattr__(copied, "_lt_type", getattr(value, "_lt_type"))
        return copied
    if kind == "named_enum":
        for tag, payload_descs in desc[1]:
            if value.tag == tag:
                copied = type(value)(
                    value.tag,
                    tuple(
                        _copy_desc(item, item_desc)
                        for item, item_desc in zip(value.values, payload_descs)
                    ),
                    value.order,
                )
                if hasattr(value, "_lt_descs"):
                    object.__setattr__(copied, "_lt_descs", getattr(value, "_lt_descs"))
                if hasattr(value, "_lt_type"):
                    object.__setattr__(copied, "_lt_type", getattr(value, "_lt_type"))
                return copied
        return value
    return value


def copy_desc(value: T, desc: Any) -> T:
    return cast(T, _copy_desc(value, desc))


def with_desc(value: T, desc: Any) -> T:
    try:
        object.__setattr__(value, "_lt_descs", desc)
    except (AttributeError, TypeError):
        pass
    return value


_UNSET = object()


def match_type(actual: Any, pattern: Any, bindings: list[Any] | None = None) -> bool:
    if bindings is None:
        bindings = []
    if (
        isinstance(pattern, list)
        and len(pattern) == 2
        and pattern[0] == "$var"
        and isinstance(pattern[1], int)
    ):
        index = pattern[1]
        while len(bindings) <= index:
            bindings.append(_UNSET)
        if bindings[index] is _UNSET:
            bindings[index] = actual
            return True
        return bool(bindings[index] == actual)
    if isinstance(actual, list) and isinstance(pattern, list):
        if len(actual) != len(pattern):
            return False
        return all(match_type(a, p, bindings) for a, p in zip(actual, pattern))
    return bool(actual == pattern)


def with_type(value: T, ty: Any, fresh: bool = False) -> T:
    if fresh:
        any_value: Any = value
        constructor: Any = type(any_value)
        value = cast(T, constructor(any_value.tag, any_value.values, any_value.order))
    try:
        object.__setattr__(value, "_lt_type", ty)
    except (AttributeError, TypeError):
        pass
    return value

__all__ = [
    'cmp',
    'copy_desc',
    'disp',
    'disp_desc',
    'eq',
    'match_type',
    'print_value',
    'with_desc',
    'with_type',
]
