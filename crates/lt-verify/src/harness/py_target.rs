use super::*;

struct PySyntax;

impl Syntax for PySyntax {
    fn quote(&self, s: &str) -> String {
        double_quote(s)
    }
    fn bool_lit(&self, b: bool) -> String {
        if b {
            "True".to_string()
        } else {
            "False".to_string()
        }
    }
    fn and_expr(&self, l: &str, r: &str) -> String {
        format!("(({}) if {} else ltvBool(False))", r, l)
    }
    fn or_expr(&self, l: &str, r: &str) -> String {
        format!("(ltvBool(True) if {} else ({}))", l, r)
    }
    fn if_expr(&self, c: &str, t: &str, f: &str) -> String {
        format!("(({}) if {} else ({}))", t, c, f)
    }
    fn struct_lit(&self, name: &str, fields: &[(String, String)]) -> String {
        let fields = fields
            .iter()
            .map(|(fname, val)| format!("({}, {})", double_quote(fname), val))
            .collect::<Vec<_>>()
            .join(", ");
        format!("ltvStruct({}, [{}])", self.quote(name), fields)
    }
    fn let_expr(&self, name: &str, value: &str, body: &str) -> String {
        format!("(lambda {name}: ({body}))({value})")
    }
    fn clause_eval(&self, code: &str) -> String {
        format!("ltvClause(lambda: ({code}))")
    }
    fn lambda_expr(&self, _id: usize, body: &str, captures: &[String]) -> String {
        format!(
            "ltvClosure(lambda args, env: ({}), [{}])",
            body,
            captures.join(", ")
        )
    }
    fn lambda_arg_ref(&self, index: usize) -> String {
        format!("ltvArg(args, {index})")
    }
    fn lambda_env_ref(&self, index: usize) -> String {
        format!("ltvEnv(env, {index})")
    }
    fn and_bool(&self, l: &str, r: &str) -> String {
        format!("(({}) and ({}))", l, r)
    }
    fn or_bool(&self, l: &str, r: &str) -> String {
        format!("(({}) or ({}))", l, r)
    }
}

const LIB: &str = r#"
import json
import math
import os
import sys
import unittest
from functools import cmp_to_key

def ltvIntS(s):
    return ("int", int(s))

def ltvBool(b):
    return ("bool", bool(b))

def ltvStr(s):
    return ("str", str(s))

def ltvUnit():
    return ("unit",)

def ltvList(items):
    return ("list", list(items))

def ltvStruct(name, fields):
    return ("struct", name, list(fields))

def ltvVariant(name, tag, payload):
    return ("variant", name, tag, list(payload))

def ltvClosure(fn, env):
    return ("closure", fn, list(env))

def ltvArg(args, index):
    return args[index]

def ltvEnv(env, index):
    return env[index]

def ltvEnumShort(name):
    return name.rsplit("::", 1)[-1]

def ltvCall(f, args):
    if f[0] != "closure":
        raise ValueError("expected closure")
    return f[1](args, f[2])

def ltvSome(v):
    return ltvVariant("Option", "Some", [v])

def ltvNone():
    return ltvVariant("Option", "None", [])

def ltvOk(v):
    return ltvVariant("Result", "Ok", [v])

def ltvErr(v):
    return ltvVariant("Result", "Err", [v])

def ltvMapOf(entries):
    out = []
    for key, value in entries:
        ltvMapInsert(out, key, value)
    return ("map", out)

def ltvDictOf(entries):
    out = []
    for key, value in entries:
        ltvDictInsert(out, key, value)
    return ("dict", out)

def ltvSetOf(items):
    out = []
    for item in items:
        if not any(ltvEqRaw(existing, item) for existing in out):
            out.append(item)
    out.sort(key=cmp_to_key(ltvCmp))
    return ("set", out)

def ltvMapInsert(entries, key, value):
    for index, (existing, _) in enumerate(entries):
        if ltvEqRaw(existing, key):
            entries[index] = (key, value)
            return
    index = 0
    while index < len(entries) and ltvCmp(entries[index][0], key) < 0:
        index += 1
    entries.insert(index, (key, value))

def ltvDictInsert(entries, key, value):
    for index, (existing, _) in enumerate(entries):
        if ltvEqRaw(existing, key):
            entries[index] = (key, value)
            return
    entries.append((key, value))

def ltvMap(items):
    if items[0] != "list":
        raise ValueError("expected list for map literal")
    entries = []
    for pair in items[1]:
        if pair[0] != "list" or len(pair[1]) != 2:
            raise ValueError("expected map entry pair")
        entries.append((pair[1][0], pair[1][1]))
    return ltvMapOf(entries)

def ltvDict(items):
    if items[0] != "list":
        raise ValueError("expected list for dict literal")
    entries = []
    for pair in items[1]:
        if pair[0] != "list" or len(pair[1]) != 2:
            raise ValueError("expected dict entry pair")
        entries.append((pair[1][0], pair[1][1]))
    return ltvDictOf(entries)

def ltvSet(items):
    if items[0] != "list":
        raise ValueError("expected list for set literal")
    return ltvSetOf(items[1])

def ltvMapFrom(items):
    if items[0] != "list":
        raise ValueError("map.from expects a list of entries")
    entries = []
    for item in items[1]:
        if item[0] == "struct":
            fields = dict(item[2])
            key = fields["key"] if "key" in fields else fields.get("first")
            value = fields["value"] if "value" in fields else fields.get("second")
            if key is None or value is None:
                raise ValueError("map.from entry is missing key/value")
            entries.append((key, value))
        elif item[0] == "list" and len(item[1]) == 2:
            entries.append((item[1][0], item[1][1]))
        else:
            raise ValueError("map.from expects Entry(key, value) values")
    return ltvMapOf(entries)

def ltvPatNullary(v, name):
    return not (v[0] == "variant" and ltvEnumOrder(v[1], name) >= 0) or v[2] == name

def ltvPatVariant(v, tag, argc):
    return v[0] == "variant" and v[2] == tag and len(v[3]) == argc

def ltvPatNone(v):
    return v[0] == "variant" and v[1] == "Option" and v[2] == "None"

def ltvPatStruct(v):
    return v[0] == "struct"

def ltvHasField(v, name):
    return v[0] == "struct" and any(fname == name for fname, _ in v[2])

def ltvPatField(v, name):
    return ltvField(v, name)

def ltvPatPayload(v, index):
    if v[0] != "variant" or index < 0 or index >= len(v[3]):
        raise ValueError("expected variant payload")
    return v[3][index]

def ltvMatchFail():
    raise ValueError("non-exhaustive match in contract")

class LtvPropagate(Exception):
    def __init__(self, value):
        self.value = value

def ltvTry(v):
    if v[0] == "variant":
        if (v[1] == "Option" and v[2] == "Some") or (v[1] == "Result" and v[2] == "Ok"):
            return v[3][0]
        if (v[1] == "Option" and v[2] == "None") or (v[1] == "Result" and v[2] == "Err"):
            raise LtvPropagate(v)
    raise ValueError("`?` expects Option or Result")

def ltvClause(fn):
    try:
        return ltvTruth(fn())
    except LtvPropagate:
        return False

def ltvNum(v):
    if v[0] != "int":
        raise ValueError("expected int LVal")
    return v[1]

def ltvTruth(v):
    if v[0] != "bool":
        raise ValueError("expected bool LVal")
    return v[1]

def ltvStrVal(v):
    if v[0] != "str":
        raise ValueError("expected str LVal")
    return v[1]

def ltvLen(v):
    if v[0] == "str":
        return ("int", len(v[1]))
    if v[0] == "list":
        return ("int", len(v[1]))
    if v[0] == "map" or v[0] == "dict":
        return ("int", len(v[1]))
    if v[0] == "set":
        return ("int", len(v[1]))
    raise ValueError("len unsupported on this value")

def ltvField(v, name):
    if v[0] == "struct":
        for fname, fval in v[2]:
            if fname == name:
                return fval
    raise ValueError("field unsupported on this value: " + name)

def ltvIndex(v, idx):
    if v[0] == "list":
        n = ltvNum(idx)
        if n < 0 or n >= len(v[1]):
            return ltvNone()
        return ltvSome(v[1][n])
    if v[0] == "str":
        n = ltvNum(idx)
        chars = list(v[1])
        if n < 0 or n >= len(chars):
            return ltvNone()
        return ltvSome(ltvStr(chars[n]))
    if v[0] == "map" or v[0] == "dict":
        for key, value in v[1]:
            if ltvEqRaw(key, idx):
                return ltvSome(value)
        return ltvNone()
    raise ValueError("index unsupported on this value")

def ltvEqRaw(a, b):
    if a[0] != b[0]:
        return False
    kind = a[0]
    if kind == "unit":
        return True
    if kind == "int" or kind == "bool" or kind == "str":
        return a[1] == b[1]
    if kind == "list":
        return len(a[1]) == len(b[1]) and all(ltvEqRaw(x, y) for x, y in zip(a[1], b[1]))
    if kind == "map":
        return len(a[1]) == len(b[1]) and all(
            ltvEqRaw(a[1][i][0], b[1][i][0]) and ltvEqRaw(a[1][i][1], b[1][i][1])
            for i in range(len(a[1])))
    if kind == "dict":
        return len(a[1]) == len(b[1]) and all(
            any(ltvEqRaw(k, ok) and ltvEqRaw(v, ov) for ok, ov in b[1])
            for k, v in a[1])
    if kind == "set":
        return len(a[1]) == len(b[1]) and all(
            any(ltvEqRaw(item, other) for other in b[1]) for item in a[1])
    if kind == "struct":
        return a[1] == b[1] and len(a[2]) == len(b[2]) and all(
            an == bn and ltvEqRaw(av, bv) for (an, av), (bn, bv) in zip(a[2], b[2]))
    if kind == "closure":
        return a is b
    return a[1] == b[1] and a[2] == b[2] and len(a[3]) == len(b[3]) and all(
        ltvEqRaw(x, y) for x, y in zip(a[3], b[3]))

def ltvEq(a, b):
    return ("bool", ltvEqRaw(a, b))

def ltvNe(a, b):
    return ltvNot(ltvEq(a, b))

def ltvRank(v):
    order = {"int": 0, "bool": 1, "str": 2, "unit": 3, "list": 4, "map": 5, "dict": 6, "set": 7, "struct": 8, "variant": 9, "closure": 10}
    return order[v[0]]

def ltvCmpSeq(xs, ys):
    for x, y in zip(xs, ys):
        step = ltvCmp(x, y)
        if step != 0:
            return step
    return -1 if len(xs) < len(ys) else (1 if len(xs) > len(ys) else 0)

def ltvCmpPairs(xs, ys):
    for (ak, av), (bk, bv) in zip(xs, ys):
        step = ltvCmp(ak, bk)
        if step != 0:
            return step
        step = ltvCmp(av, bv)
        if step != 0:
            return step
    return -1 if len(xs) < len(ys) else (1 if len(xs) > len(ys) else 0)

def ltvStrCmp(a, b):
    return -1 if a < b else (1 if a > b else 0)

def ltvCmp(a, b):
    ra, rb = ltvRank(a), ltvRank(b)
    if ra != rb:
        return -1 if ra < rb else 1
    kind = a[0]
    if kind == "int" or kind == "str":
        return -1 if a[1] < b[1] else (1 if a[1] > b[1] else 0)
    if kind == "bool":
        return 0 if a[1] == b[1] else (1 if a[1] else -1)
    if kind == "unit":
        return 0
    if kind == "list":
        return ltvCmpSeq(a[1], b[1])
    if kind == "map":
        return ltvCmpPairs(a[1], b[1])
    if kind == "dict":
        def sorted_entries(entries):
            return sorted(entries, key=cmp_to_key(lambda x, y: ltvCmp(x[0], y[0])))
        return ltvCmpPairs(sorted_entries(a[1]), sorted_entries(b[1]))
    if kind == "set":
        return ltvCmpSeq(a[1], b[1])
    if kind == "struct":
        step = ltvStrCmp(a[1], b[1])
        if step != 0:
            return step
        return ltvCmpSeq([v for _, v in a[2]], [v for _, v in b[2]])
    if kind == "closure":
        return 0
    step = ltvStrCmp(a[1], b[1])
    if step != 0:
        return step
    ao = ltvEnumOrder(a[1], a[2])
    bo = ltvEnumOrder(b[1], b[2])
    step = (0 if ao == bo else (-1 if ao < bo else 1)) if ao >= 0 and bo >= 0 else ltvStrCmp(a[2], b[2])
    if step != 0:
        return step
    return ltvCmpSeq(a[3], b[3])

def ltvLt(a, b):
    return ("bool", ltvCmp(a, b) < 0)

def ltvLe(a, b):
    return ("bool", ltvCmp(a, b) <= 0)

def ltvGt(a, b):
    return ("bool", ltvCmp(a, b) > 0)

def ltvGe(a, b):
    return ("bool", ltvCmp(a, b) >= 0)

def ltvAdd(a, b):
    return ("int", ltvNum(a) + ltvNum(b))

def ltvSub(a, b):
    return ("int", ltvNum(a) - ltvNum(b))

def ltvMul(a, b):
    return ("int", ltvNum(a) * ltvNum(b))

def ltvTruncDivInt(x, y):
    if y == 0:
        raise ZeroDivisionError("division by zero")
    q = abs(x) // abs(y)
    if (x < 0) != (y < 0):
        q = -q
    return q

def ltvDiv(a, b):
    return ("int", ltvTruncDivInt(ltvNum(a), ltvNum(b)))

def ltvRem(a, b):
    x = ltvNum(a)
    y = ltvNum(b)
    return ("int", x - ltvTruncDivInt(x, y) * y)

def ltvNeg(a):
    return ("int", -ltvNum(a))

def ltvNot(a):
    return ("bool", not ltvTruth(a))

_LTV_ASCII_WS = " \t\n\r"

def _ltv_trim_ascii(value):
    return value.strip(_LTV_ASCII_WS)

def _ltv_is_ws(ch):
    cp = ord(ch)
    return (
        0x0009 <= cp <= 0x000D or cp == 0x0020 or cp == 0x0085 or cp == 0x00A0
        or cp == 0x1680 or 0x2000 <= cp <= 0x200A
        or cp in (0x2028, 0x2029, 0x202F, 0x205F, 0x3000)
    )

def _ltv_blank(line):
    return all(_ltv_is_ws(ch) for ch in line)

def _ltv_ws_count(line):
    count = 0
    for ch in line:
        if not _ltv_is_ws(ch):
            break
        count += 1
    return count

def ltvParseFixed(base, bits, signed):
    if base[0] != "str":
        raise ValueError("parse expects Utf8")
    t = _ltv_trim_ascii(base[1])
    if not t:
        return ltvNone()
    neg = False
    body = t
    if body[0] in ("+", "-"):
        neg = body[0] == "-"
        body = body[1:]
    if not body or not all("0" <= ch <= "9" for ch in body):
        return ltvNone()
    if not signed and neg:
        return ltvNone()
    sig = body.lstrip("0") or "0"
    if len(sig) > 39:
        return ltvNone()
    mag = int(sig)
    if signed:
        limit = 1 << (bits - 1)
        if neg:
            if mag > limit:
                return ltvNone()
            n = -mag
        else:
            if mag >= limit:
                return ltvNone()
            n = mag
    else:
        if mag > (1 << bits) - 1:
            return ltvNone()
        n = mag
    return ltvSome(("int", n))

def ltvMethod(base, name, arg_list):
    if arg_list[0] != "list":
        raise ValueError("expected method args")
    args = arg_list[1]
    if name == "len" and len(args) == 0:
        return ltvLen(base)
    if name == "get" and len(args) == 1:
        if base[0] == "str":
            n = ltvNum(args[0])
            chars = list(base[1])
            if n < 0 or n >= len(chars):
                return ltvNone()
            return ltvSome(ltvIntS(str(ord(chars[n]))))
        return ltvIndex(base, args[0])
    if name == "contains" and len(args) == 1:
        if base[0] == "list":
            return ("bool", any(ltvEqRaw(item, args[0]) for item in base[1]))
        if base[0] == "map" or base[0] == "dict":
            return ("bool", any(ltvEqRaw(k, args[0]) for k, _ in base[1]))
        if base[0] == "set":
            return ("bool", any(ltvEqRaw(item, args[0]) for item in base[1]))
        if base[0] == "str" and args[0][0] == "str":
            return ("bool", args[0][1] in base[1])
        raise ValueError("contains unsupported on this value")
    if name == "contains_key" and len(args) == 1:
        if base[0] == "map" or base[0] == "dict":
            return ("bool", any(ltvEqRaw(k, args[0]) for k, _ in base[1]))
        raise ValueError("contains_key expects Map or Dict")
    if name == "keys" and len(args) == 0:
        if base[0] == "map" or base[0] == "dict":
            return ltvList([k for k, _ in base[1]])
        raise ValueError("keys expects Map or Dict")
    if name == "values" and len(args) == 0:
        if base[0] == "map" or base[0] == "dict":
            return ltvList([v for _, v in base[1]])
        raise ValueError("values expects Map or Dict")
    if name == "entries" and len(args) == 0:
        if base[0] == "map" or base[0] == "dict":
            return ltvList([ltvStruct("Pair", [("first", k), ("second", v)]) for k, v in base[1]])
        raise ValueError("entries expects Map or Dict")
    if name == "insert":
        if base[0] == "map" and len(args) == 2:
            return ltvMapOf(list(base[1]) + [(args[0], args[1])])
        if base[0] == "dict" and len(args) == 2:
            return ltvDictOf(list(base[1]) + [(args[0], args[1])])
        if base[0] == "set" and len(args) == 1:
            return ltvSetOf(list(base[1]) + [args[0]])
        raise ValueError("insert unsupported on this value")
    if name == "remove" and len(args) == 1:
        if base[0] == "map":
            return ltvMapOf([(k, v) for k, v in base[1] if not ltvEqRaw(k, args[0])])
        if base[0] == "dict":
            return ltvDictOf([(k, v) for k, v in base[1] if not ltvEqRaw(k, args[0])])
        if base[0] == "set":
            return ltvSetOf([item for item in base[1] if not ltvEqRaw(item, args[0])])
        raise ValueError("remove unsupported on this value")
    if name in ("union", "intersect", "difference") and len(args) == 1:
        if base[0] == "set" and args[0][0] == "set":
            right = args[0][1]
            if name == "union":
                return ltvSetOf(list(base[1]) + list(right))
            if name == "intersect":
                return ltvSetOf([item for item in base[1] if any(ltvEqRaw(item, o) for o in right)])
            return ltvSetOf([item for item in base[1] if not any(ltvEqRaw(item, o) for o in right)])
        raise ValueError("set operation expects Set")
    if name == "is_some" and len(args) == 0 and base[0] == "variant":
        return ("bool", base[1] == "Option" and base[2] == "Some")
    if name == "is_none" and len(args) == 0 and base[0] == "variant":
        return ("bool", base[1] == "Option" and base[2] == "None")
    if name == "is_ok" and len(args) == 0 and base[0] == "variant":
        return ("bool", base[1] == "Result" and base[2] == "Ok")
    if name == "is_err" and len(args) == 0 and base[0] == "variant":
        return ("bool", base[1] == "Result" and base[2] == "Err")
    if name == "unwrap_or" and len(args) == 1 and base[0] == "variant":
        if base[1] == "Option":
            return base[3][0] if base[2] == "Some" else args[0]
        if base[1] == "Result":
            return base[3][0] if base[2] == "Ok" else args[0]
    if name == "push" and len(args) == 1 and base[0] == "list":
        return ltvList(list(base[1]) + [args[0]])
    if name == "pop" and len(args) == 0 and base[0] == "list":
        return ltvSome(base[1][-1]) if base[1] else ltvNone()
    if name == "reverse" and len(args) == 0 and base[0] == "list":
        return ltvList(list(reversed(base[1])))
    if name == "concat" and len(args) == 1 and base[0] == "list" and args[0][0] == "list":
        return ltvList(list(base[1]) + list(args[0][1]))
    if name == "slice" and len(args) == 2 and base[0] == "list":
        length = len(base[1])
        start = max(0, min(length, ltvNum(args[0])))
        end = max(0, min(length, ltvNum(args[1])))
        return ltvList([] if start > end else list(base[1])[start:end])
    if name == "take" and len(args) == 1 and base[0] == "list":
        length = len(base[1])
        end = max(0, min(length, ltvNum(args[0])))
        return ltvList(list(base[1])[:end])
    if name == "drop" and len(args) == 1 and base[0] == "list":
        length = len(base[1])
        start = max(0, min(length, ltvNum(args[0])))
        return ltvList(list(base[1])[start:])
    if name == "flat_map" and len(args) == 1 and base[0] == "list":
        out = []
        for item in base[1]:
            produced = ltvCall(args[0], [item])
            if produced[0] != "list":
                raise ValueError("flat_map mapper must return list")
            out.extend(produced[1])
        return ltvList(out)
    if name == "unique" and len(args) == 0 and base[0] == "list":
        out = []
        for item in base[1]:
            if not any(ltvEqRaw(seen, item) for seen in out):
                out.append(item)
        return ltvList(out)
    if name == "min" and len(args) == 0 and base[0] == "list":
        if not base[1]:
            return ltvNone()
        best = base[1][0]
        for item in base[1][1:]:
            if ltvCmp(item, best) < 0:
                best = item
        return ltvSome(best)
    if name == "max" and len(args) == 0 and base[0] == "list":
        if not base[1]:
            return ltvNone()
        best = base[1][0]
        for item in base[1][1:]:
            if ltvCmp(item, best) > 0:
                best = item
        return ltvSome(best)
    if name == "index_of" and len(args) == 1 and base[0] == "list":
        for i, item in enumerate(base[1]):
            if ltvEqRaw(item, args[0]):
                return ltvSome(ltvIntS(str(i)))
        return ltvNone()
    if name == "join" and len(args) == 1 and base[0] == "list" and args[0][0] == "str":
        return ltvStr(args[0][1].join(ltvStrVal(item) for item in base[1]))
    if name == "map" and len(args) == 1:
        f = args[0]
        if base[0] == "list":
            return ltvList([ltvCall(f, [item]) for item in base[1]])
        if base[0] == "variant" and base[1] == "Option":
            return ltvSome(ltvCall(f, [base[3][0]])) if base[2] == "Some" else ltvNone()
        if base[0] == "variant" and base[1] == "Result":
            return ltvOk(ltvCall(f, [base[3][0]])) if base[2] == "Ok" else base
    if name == "filter" and len(args) == 1 and base[0] == "list":
        return ltvList([item for item in base[1] if ltvTruth(ltvCall(args[0], [item]))])
    if name == "fold" and len(args) == 2 and base[0] == "list":
        acc = args[0]
        for item in base[1]:
            acc = ltvCall(args[1], [acc, item])
        return acc
    if name in ("any", "all") and len(args) == 1 and base[0] == "list":
        result = name == "all"
        for item in base[1]:
            ok = ltvTruth(ltvCall(args[0], [item]))
            if name == "any" and ok:
                result = True
                break
            if name == "all" and not ok:
                result = False
                break
        return ltvBool(result)
    if name == "sort" and len(args) == 0 and base[0] == "list":
        return ltvList(sorted(base[1], key=cmp_to_key(ltvCmp)))
    if name == "sort_by" and len(args) == 1 and base[0] == "list":
        keyed = [(ltvCall(args[0], [item]), item) for item in base[1]]
        keyed.sort(key=cmp_to_key(lambda x, y: ltvCmp(x[0], y[0])))
        return ltvList([item for _, item in keyed])
    if name == "enumerate" and len(args) == 0 and base[0] == "list":
        return ltvList([ltvStruct("Pair", [("first", ltvIntS(str(i))), ("second", item)]) for i, item in enumerate(base[1])])
    if name == "zip" and len(args) == 1 and base[0] == "list" and args[0][0] == "list":
        return ltvList([ltvStruct("Pair", [("first", a), ("second", b)]) for a, b in zip(base[1], args[0][1])])
    if name == "and_then" and len(args) == 1 and base[0] == "variant":
        if base[1] == "Option":
            return ltvCall(args[0], [base[3][0]]) if base[2] == "Some" else ltvNone()
        if base[1] == "Result":
            return ltvCall(args[0], [base[3][0]]) if base[2] == "Ok" else base
    if name == "map_err" and len(args) == 1 and base[0] == "variant" and base[1] == "Result":
        return ltvErr(ltvCall(args[0], [base[3][0]])) if base[2] == "Err" else base
    if base[0] == "str":
        text = base[1]
        if name == "trim" and len(args) == 0:
            return ltvStr(_ltv_trim_ascii(text))
        if name == "trim_indent" and len(args) == 0:
            lines = text.split("\n")
            if lines and lines[0] == "":
                lines.pop(0)
            while lines and _ltv_blank(lines[-1]):
                lines.pop()
            non_blank = [line for line in lines if not _ltv_blank(line)]
            cut = min((_ltv_ws_count(line) for line in non_blank), default=0)
            return ltvStr("\n".join(line[cut:] for line in lines))
        if name == "lower" and len(args) == 0:
            return ltvStr("".join(chr(ord(ch) + 32) if "A" <= ch <= "Z" else ch for ch in text))
        if name == "upper" and len(args) == 0:
            return ltvStr("".join(chr(ord(ch) - 32) if "a" <= ch <= "z" else ch for ch in text))
        if name == "chars" and len(args) == 0:
            return ltvList([ltvStr(ch) for ch in text])
        if name == "split" and len(args) == 1 and args[0][0] == "str":
            if args[0][1] == "":
                return ltvList([ltvStr(ch) for ch in text])
            return ltvList([ltvStr(part) for part in text.split(args[0][1])])
        if name in ("starts_with", "ends_with") and len(args) == 1 and args[0][0] == "str":
            ok = text.startswith(args[0][1]) if name == "starts_with" else text.endswith(args[0][1])
            return ltvBool(ok)
        if name == "replace" and len(args) == 2 and args[0][0] == "str" and args[1][0] == "str":
            return ltvStr(text if args[0][1] == "" else text.replace(args[0][1], args[1][1]))
        if name == "slice" and len(args) == 2:
            chars = list(text)
            start = ltvNum(args[0])
            end = ltvNum(args[1])
            if start < 0:
                start += len(chars)
            if end < 0:
                end += len(chars)
            start = max(0, min(len(chars), start))
            end = max(0, min(len(chars), end))
            if start > end:
                start = end
            return ltvStr("".join(chars[start:end]))
        if name == "parse_int" and len(args) == 0:
            trimmed = _ltv_trim_ascii(text)
            negative = trimmed[:1] == "-"
            digits = trimmed[1:] if trimmed[:1] in ("+", "-") else trimmed
            if not digits or not all("0" <= ch <= "9" for ch in digits):
                return ltvNone()
            significant = digits.lstrip("0") or "0"
            if len(significant) > 19:
                return ltvNone()
            value = -int(significant) if negative else int(significant)
            if value < -9223372036854775808 or value > 9223372036854775807:
                return ltvNone()
            return ltvSome(("int", value))
        if name in ("to_ascii", "to_utf8", "to_utf16", "to_utf32") and len(args) == 0:
            if name == "to_ascii" and any(ord(ch) > 0x7F for ch in text):
                return ltvNone()
            return ltvSome(ltvStr(text))
    if name == "abs" and len(args) == 0 and base[0] == "int":
        return ("int", abs(base[1]))
    if name == "ok_or" and len(args) == 1 and base[0] == "variant" and base[1] == "Option":
        return ltvOk(base[3][0]) if base[2] == "Some" else ltvErr(args[0])
    if name == "filter" and len(args) == 1 and base[0] == "variant" and base[1] == "Option":
        if base[2] == "None":
            return ltvNone()
        return base if ltvTruth(ltvCall(args[0], [base[3][0]])) else ltvNone()
    if name == "or_else" and len(args) == 1 and base[0] == "variant":
        if base[1] == "Option":
            return base if base[2] == "Some" else ltvCall(args[0], [])
        if base[1] == "Result":
            return base if base[2] == "Ok" else ltvCall(args[0], [base[3][0]])
    if name == "unwrap_or_else" and len(args) == 1 and base[0] == "variant" and base[1] == "Result":
        return base[3][0] if base[2] == "Ok" else ltvCall(args[0], [base[3][0]])
    if name in ("expect_some", "expect_none", "expect_ok", "expect_err") and len(args) == 0 and base[0] == "variant":
        want_name = "Option" if name in ("expect_some", "expect_none") else "Result"
        want_tag = "Some" if name == "expect_some" else "None" if name == "expect_none" else "Ok" if name == "expect_ok" else "Err"
        if base[1] != want_name or base[2] != want_tag:
            raise AssertionError("expectation failed: expected " + want_name + "." + want_tag)
        return ltvUnit()
    if base[0] == "set" and len(args) == 1 and args[0][0] == "set":
        left = base[1]; right = args[0][1]
        if name == "is_subset":
            return ltvBool(all(any(ltvEqRaw(item, o) for o in right) for item in left))
        if name == "is_superset":
            return ltvBool(all(any(ltvEqRaw(item, o) for o in left) for item in right))
        if name == "symmetric_difference":
            return ltvSetOf([item for item in left if not any(ltvEqRaw(item, o) for o in right)] + [item for item in right if not any(ltvEqRaw(item, o) for o in left)])
    if base[0] == "str":
        text = base[1]
        if name == "byte_len" and len(args) == 0:
            return ltvIntS(str(len(text.encode("utf-8"))))
        if name == "utf16_len" and len(args) == 0:
            return ltvIntS(str(sum(2 if ord(ch) > 0xFFFF else 1 for ch in text)))
        if name == "find" and len(args) == 1 and args[0][0] == "str":
            idx = text.find(args[0][1])
            return ltvNone() if idx < 0 else ltvSome(ltvIntS(str(idx)))
        if name == "lines" and len(args) == 0:
            if text == "":
                return ltvList([])
            parts = text.split("\n")
            if text.endswith("\n"):
                parts.pop()
            return ltvList([ltvStr(p[:-1] if p.endswith("\r") else p) for p in parts])
        if name == "repeat" and len(args) == 1:
            n = ltvNum(args[0])
            return ltvStr("" if n <= 0 else text * n)
        if name == "parse_bool" and len(args) == 0:
            t = _ltv_trim_ascii(text)
            if t == "true":
                return ltvSome(ltvBool(True))
            if t == "false":
                return ltvSome(ltvBool(False))
            return ltvNone()
    raise ValueError("unsupported method " + name)

class LtvRng:
    def __init__(self, seed):
        self.a = seed & 0xFFFFFFFF

    def next(self):
        self.a = (self.a + 0x6D2B79F5) & 0xFFFFFFFF
        t = self.a
        t = ((t ^ (t >> 15)) * (t | 1)) & 0xFFFFFFFF
        t = (t ^ ((t + (((t ^ (t >> 7)) * (t | 61)) & 0xFFFFFFFF)) & 0xFFFFFFFF)) & 0xFFFFFFFF
        return ((t ^ (t >> 14)) & 0xFFFFFFFF) / 4294967296.0

def ltvPickIndex(rng, n):
    return min(int(math.floor(rng.next() * n)), n - 1)

def ltvPick(rng, xs):
    return xs[ltvPickIndex(rng, len(xs))]

def ltvGen(rng, d):
    kind = d[0]
    if kind == "stop":
        raise ValueError("recursive descriptor cutoff sampled directly")
    if kind == "num":
        _, edges, special, unsigned, lo, hi = d
        if rng.next() < 0.55:
            return ("int", ltvPick(rng, edges))
        v = int(math.floor(rng.next() * 21)) - 10
        if unsigned:
            if v < 0:
                v = -v
        elif not special:
            if v < lo:
                v = lo
            if v > hi:
                v = hi
        return ("int", v)
    if kind == "bool":
        return ("bool", rng.next() < 0.5)
    if kind == "str":
        return ("str", ltvPick(rng, ["", "a", "ab", "abc", "hello"]))
    if kind == "unit":
        return ("unit",)
    if kind == "option":
        if d[1][0] == "stop":
            return ltvNone()
        if rng.next() < 0.25:
            return ltvNone()
        return ltvSome(ltvGen(rng, d[1]))
    if kind == "result":
        if d[1][0] == "stop":
            if d[2][0] == "stop":
                raise ValueError("recursive descriptor cutoff sampled directly")
            return ltvErr(ltvGen(rng, d[2]))
        if d[2][0] == "stop":
            return ltvOk(ltvGen(rng, d[1]))
        is_ok = rng.next() < 0.6
        return ltvOk(ltvGen(rng, d[1])) if is_ok else ltvErr(ltvGen(rng, d[2]))
    if kind == "list":
        if d[1][0] == "stop":
            return ltvList([])
        n = 0
        if rng.next() >= 0.25:
            n = int(math.floor(rng.next() * 3)) + 1
        return ltvList([ltvGen(rng, d[1]) for _ in range(n)])
    if kind == "map":
        if d[1][0] == "stop" or d[2][0] == "stop":
            return ltvMapOf([])
        n = 0
        if rng.next() >= 0.25:
            n = int(math.floor(rng.next() * 3)) + 1
        entries = []
        for _ in range(n):
            key = ltvGen(rng, d[1])
            value = ltvGen(rng, d[2])
            entries.append((key, value))
        return ltvMapOf(entries)
    if kind == "dict":
        if d[1][0] == "stop":
            return ltvDictOf([])
        n = 0
        if rng.next() >= 0.25:
            n = int(math.floor(rng.next() * 3)) + 1
        entries = []
        for i in range(n):
            value = ltvGen(rng, d[1])
            entries.append((ltvStr("k" + str(i)), value))
        return ltvDictOf(entries)
    if kind == "set":
        if d[1][0] == "stop":
            return ltvSetOf([])
        n = 0
        if rng.next() >= 0.25:
            n = int(math.floor(rng.next() * 3)) + 1
        return ltvSetOf([ltvGen(rng, d[1]) for _ in range(n)])
    if kind == "struct":
        return ltvStruct(d[1], [(fname, ltvGen(rng, fd)) for fname, fd in d[2]])
    if ltvEnumShort(d[1]) == "NumError" and len(d[2]) == 4:
        tag = "Overflow" if rng.next() < 0.5 else "DivisionByZero"
        return ltvVariant(d[1], tag, [])
    idx = ltvPickIndex(rng, len(d[2]))
    tag, pdescs = d[2][idx]
    return ltvVariant(d[1], tag, [ltvGen(rng, pd) for pd in pdescs])

def ltvShrinkDesc(v, d):
    kind = d[0]
    if kind == "stop":
        return []
    if kind == "num":
        _, _, special, unsigned, lo, hi = d
        n = ltvNum(v)
        out = []
        def add(x):
            if x == n:
                return
            if unsigned and x < 0:
                return
            if not special and (x < lo or x > hi):
                return
            if x in [o[1] for o in out]:
                return
            out.append(("int", x))
        add(0)
        if unsigned:
            if n > 1:
                add(ltvTruncDivInt(n, 2))
                add(n - 1)
        else:
            if n != 1 and n != -1:
                add(ltvTruncDivInt(n, 2))
            if n > 1 or n < -1:
                add(n - 1 if n > 0 else n + 1)
        return out
    if kind == "bool":
        return [("bool", False)] if v[0] == "bool" and v[1] else []
    if kind == "str":
        if v[0] != "str" or v[1] == "":
            return []
        chars = list(v[1])
        out = [("str", "")]
        if len(chars) > 1:
            out.append(("str", "".join(chars[:-1])))
        return out
    if kind == "option":
        if v[0] != "variant" or v[2] != "Some":
            return []
        return [ltvNone()] + [ltvSome(c) for c in ltvShrinkDesc(v[3][0], d[1])]
    if kind == "result":
        if v[0] != "variant":
            return []
        pd = d[1] if v[2] == "Ok" else d[2]
        return [ltvVariant("Result", v[2], [c]) for c in ltvShrinkDesc(v[3][0], pd)]
    if kind == "enum":
        if v[0] != "variant":
            return []
        pdescs = None
        for tag, descs in d[2]:
            if tag == v[2]:
                pdescs = descs
        if pdescs is None:
            return []
        out = []
        for i in range(len(v[3])):
            for cand in ltvShrinkDesc(v[3][i], pdescs[i]):
                nxt = list(v[3])
                nxt[i] = cand
                out.append(ltvVariant(v[1], v[2], nxt))
        return out
    if kind == "list":
        if v[0] != "list" or len(v[1]) == 0:
            return []
        out = [ltvList([]), ltvList(v[1][:-1])]
        for i in range(len(v[1])):
            for cand in ltvShrinkDesc(v[1][i], d[1]):
                nxt = list(v[1])
                nxt[i] = cand
                out.append(ltvList(nxt))
        return out
    if kind == "map":
        if v[0] != "map" or len(v[1]) == 0:
            return []
        out = [ltvMapOf([])]
        entries = list(v[1])
        for i in range(len(entries)):
            removed = list(entries)
            removed.pop(i)
            out.append(ltvMapOf(removed))
            for cand in ltvShrinkDesc(entries[i][0], d[1]):
                nxt = []
                for j, (k, val) in enumerate(entries):
                    nxt.append((cand, val) if j == i else (k, val))
                out.append(ltvMapOf(nxt))
            for cand in ltvShrinkDesc(entries[i][1], d[2]):
                nxt = list(entries)
                nxt[i] = (nxt[i][0], cand)
                out.append(ltvMapOf(nxt))
        return out
    if kind == "dict":
        if v[0] != "dict" or len(v[1]) == 0:
            return []
        out = [("dict", [])]
        entries = list(v[1])
        for i in range(len(entries)):
            removed = list(entries)
            removed.pop(i)
            out.append(("dict", removed))
            for cand in ltvShrinkDesc(entries[i][0], ("str",)):
                nxt = list(entries)
                nxt[i] = (cand, nxt[i][1])
                out.append(("dict", nxt))
            for cand in ltvShrinkDesc(entries[i][1], d[1]):
                nxt = list(entries)
                nxt[i] = (nxt[i][0], cand)
                out.append(("dict", nxt))
        return out
    if kind == "set":
        if v[0] != "set" or len(v[1]) == 0:
            return []
        out = [ltvSetOf([])]
        items = list(v[1])
        for i in range(len(items)):
            removed = list(items)
            removed.pop(i)
            out.append(ltvSetOf(removed))
            for cand in ltvShrinkDesc(items[i], d[1]):
                nxt = []
                for j, item in enumerate(items):
                    nxt.append(cand if j == i else item)
                out.append(ltvSetOf(nxt))
        return out
    if kind == "struct":
        if v[0] != "struct":
            return []
        out = []
        for i in range(len(v[2])):
            for cand in ltvShrinkDesc(v[2][i][1], d[2][i][1]):
                nxt = [(n, x) for n, x in v[2]]
                nxt[i] = (v[2][i][0], cand)
                out.append(ltvStruct(v[1], nxt))
        return out
    return []

def ltvShrinkValue(v, d):
    return ltvShrinkDesc(v, d)

def ltvJsonVal(v, d):
    kind = d[0]
    if kind == "stop":
        raise ValueError("recursive descriptor cutoff in JSON")
    if kind == "num":
        return json.dumps(str(ltvNum(v)))
    if kind == "bool":
        return "true" if ltvTruth(v) else "false"
    if kind == "str":
        return json.dumps(ltvStrVal(v))
    if kind == "unit":
        return "null"
    if kind == "list":
        return "[" + ",".join(ltvJsonVal(item, d[1]) for item in v[1]) + "]"
    if kind == "option":
        return "null" if v[2] == "None" else ltvJsonVal(v[3][0], d[1])
    if kind == "result":
        if v[2] == "Ok":
            return ltvJsonVal(v[3][0], d[1])
        return "{\"Err\":" + ltvJsonVal(v[3][0], d[2]) + "}"
    if kind == "map" or kind == "dict":
        key_desc = d[1] if kind == "map" else ("str",)
        value_desc = d[2] if kind == "map" else d[1]
        return "[" + ",".join(
            "[" + ltvJsonVal(k, key_desc) + "," + ltvJsonVal(val, value_desc) + "]"
            for k, val in v[1]) + "]"
    if kind == "set":
        return "[" + ",".join(ltvJsonVal(item, d[1]) for item in v[1]) + "]"
    if kind == "struct":
        pairs = []
        for i in range(min(len(d[2]), len(v[2]))):
            fname = d[2][i][0]
            pairs.append((fname, ltvJsonVal(v[2][i][1], d[2][i][1])))
        pairs.sort(key=lambda item: item[0])
        return "{" + ",".join(json.dumps(fname) + ":" + val for fname, val in pairs) + "}"
    if len(v[3]) == 0:
        return json.dumps(ltvEnumShort(d[1]) + "." + v[2])
    pdescs = None
    for tag, descs in d[2]:
        if tag == v[2]:
            pdescs = descs
    if pdescs is None:
        raise ValueError("unknown variant " + v[2])
    return "{" + json.dumps(v[2]) + ":[" + ",".join(
        ltvJsonVal(item, pdescs[i]) for i, item in enumerate(v[3])) + "]}"

def ltvJsonObj(pairs):
    return "{" + ",".join(json.dumps(k) + ":" + ltvJsonVal(v, d) for k, v, d in pairs) + "}"

def ltvJsonArr(vals, descs):
    return "[" + ",".join(ltvJsonVal(v, descs[i]) for i, v in enumerate(vals)) + "]"

def ltvEmitResult(obligation_id, target, status, seed, attempts, accepted, min_accepted, shrunk=None, witness=None, reason=None):
    parts = [
        '"obligation_id":' + json.dumps(obligation_id),
        '"target":' + json.dumps(target),
        '"status":' + json.dumps(status),
        '"seed":' + str(seed),
        '"attempts":' + str(attempts),
        '"accepted":' + str(accepted),
        '"min_accepted":' + str(min_accepted),
    ]
    if shrunk is not None:
        parts.append('"shrunk_input":' + shrunk)
    if witness is not None:
        parts.append('"witness_input":' + witness)
    if reason is not None:
        parts.append('"reason":' + json.dumps(reason))
    print("LT_VERIFY_RESULT {" + ",".join(parts) + "}")

ltvFailedCount = 0
"#;

fn py_desc_lit(n: &DescNode) -> String {
    match &n.desc {
        Desc::Num {
            edges,
            special,
            unsigned,
            min,
            max,
        } => format!(
            "(\"num\", [{}], {}, {}, {}, {})",
            edges
                .iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join(", "),
            if *special { "True" } else { "False" },
            if *unsigned { "True" } else { "False" },
            min,
            max
        ),
        Desc::Bool => "(\"bool\",)".to_string(),
        Desc::Str => "(\"str\",)".to_string(),
        Desc::Unit => "(\"unit\",)".to_string(),
        Desc::Option(inner) => format!("(\"option\", {})", py_desc_lit(inner)),
        Desc::Result(ok, err) => format!("(\"result\", {}, {})", py_desc_lit(ok), py_desc_lit(err)),
        Desc::List(inner) => format!("(\"list\", {})", py_desc_lit(inner)),
        Desc::Map(key, value) => format!("(\"map\", {}, {})", py_desc_lit(key), py_desc_lit(value)),
        Desc::Dict(value) => format!("(\"dict\", {})", py_desc_lit(value)),
        Desc::Set(inner) => format!("(\"set\", {})", py_desc_lit(inner)),
        Desc::Struct { name, fields, .. } => {
            let fields = fields
                .iter()
                .map(|(fname, fdesc)| format!("({}, {})", double_quote(fname), py_desc_lit(fdesc)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("(\"struct\", {}, [{}])", double_quote(name), fields)
        }
        Desc::Enum {
            qualified_name,
            variants,
            ..
        } => {
            let variants = variants
                .iter()
                .map(|(vname, payload)| {
                    let payload = payload
                        .iter()
                        .map(py_desc_lit)
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("({}, [{}])", double_quote(vname), payload)
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "(\"enum\", {}, [{}])",
                double_quote(qualified_name),
                variants
            )
        }

        Desc::Stop => "(\"stop\",)".to_string(),
    }
}

fn collect_nodes(node: &DescNode, nodes: &mut Vec<DescNode>) -> usize {
    if let Some(i) = nodes.iter().position(|n| n == node) {
        return i;
    }
    let id = nodes.len();
    nodes.push(node.clone());
    match &node.desc {
        Desc::Option(inner) | Desc::List(inner) | Desc::Dict(inner) | Desc::Set(inner) => {
            collect_nodes(inner, nodes);
        }
        Desc::Result(ok, err) | Desc::Map(ok, err) => {
            collect_nodes(ok, nodes);
            collect_nodes(err, nodes);
        }
        Desc::Struct { fields, .. } => {
            for (_, f) in fields {
                collect_nodes(f, nodes);
            }
        }
        Desc::Enum { variants, .. } => {
            for (_, ps) in variants {
                for p in ps {
                    collect_nodes(p, nodes);
                }
            }
        }
        _ => {}
    }
    id
}

fn child_id(nodes: &[DescNode], child: &DescNode) -> usize {
    nodes
        .iter()
        .position(|n| n == child)
        .expect("interned child")
}

fn py_to_body(nodes: &[DescNode], id: usize, _alias: &str, prefix: &str) -> String {
    let node = &nodes[id];
    let v = "v";
    match &node.desc {
        Desc::Num { .. } | Desc::Bool | Desc::Str => match &node.desc {
            Desc::Num { .. } => format!("return ltvNum({v})"),
            Desc::Bool => format!("return ltvTruth({v})"),
            _ => format!("return ltvStrVal({v})"),
        },
        Desc::Unit => "return None".to_string(),
        Desc::List(inner) => {
            let cid = child_id(nodes, inner);
            format!("if {v}[0] != \"list\":\n        raise ValueError(\"expected list\")\n    return [{prefix}{cid}(item) for item in {v}[1]]")
        }
        Desc::Map(key, value) => {
            let kid = child_id(nodes, key);
            let vid = child_id(nodes, value);
            if target_native_key("py", &key.ty) {
                format!(
                    "if {v}[0] != \"map\":\n        raise ValueError(\"expected map\")\n    return {{{prefix}{kid}(k): {prefix}{vid}(val) for k, val in {v}[1]}}"
                )
            } else {
                format!(
                    "if {v}[0] != \"map\":\n        raise ValueError(\"expected map\")\n    return ltvrt.LMap.create(({prefix}{kid}(k), {prefix}{vid}(val)) for k, val in {v}[1])"
                )
            }
        }
        Desc::Dict(value) => {
            let vid = child_id(nodes, value);
            format!(
                "if {v}[0] != \"dict\":\n        raise ValueError(\"expected dict\")\n    return ltvrt.dict_of((ltvStrVal(k), {prefix}{vid}(val)) for k, val in {v}[1])"
            )
        }
        Desc::Set(inner) => {
            let iid = child_id(nodes, inner);
            if target_native_key("py", &inner.ty) {
                format!(
                    "if {v}[0] != \"set\":\n        raise ValueError(\"expected set\")\n    return set({prefix}{iid}(item) for item in {v}[1])"
                )
            } else {
                format!(
                    "if {v}[0] != \"set\":\n        raise ValueError(\"expected set\")\n    return ltvrt.LSet.create({prefix}{iid}(item) for item in {v}[1])"
                )
            }
        }
        Desc::Option(inner) => {
            let cid = child_id(nodes, inner);
            format!("if {v}[0] != \"variant\":\n        raise ValueError(\"expected option\")\n    if {v}[2] == \"Some\":\n        return ltvrt.Some({prefix}{cid}({v}[3][0]))\n    return ltvrt.None_()")
        }
        Desc::Result(ok, err) => {
            let oid = child_id(nodes, ok);
            let eid = child_id(nodes, err);
            format!("if {v}[0] != \"variant\":\n        raise ValueError(\"expected result\")\n    if {v}[2] == \"Ok\":\n        return ltvrt.Ok({prefix}{oid}({v}[3][0]))\n    return ltvrt.Err({prefix}{eid}({v}[3][0]))")
        }
        Desc::Struct { fields, .. } => {
            let target = node.target_ty.clone();
            let args: Vec<String> = fields
                .iter()
                .enumerate()
                .map(|(i, (_, fdesc))| {
                    let cid = child_id(nodes, fdesc);
                    format!("{prefix}{cid}({v}[2][{i}][1])")
                })
                .collect();
            format!(
                "if {v}[0] != \"struct\":\n        raise ValueError(\"expected struct\")\n    return {target}({})",
                args.join(", ")
            )
        }
        Desc::Enum { name, variants, .. } => {
            let builtin_enum = name == "NumError" || name == "Rounding";
            let target = if builtin_enum {
                format!("ltvrt.{}", name)
            } else {
                node.target_ty.clone()
            };
            let mut arms = String::new();
            for (vname, payload) in variants {
                let attr = lt_emit_py::py::variant_member(vname);
                if payload.is_empty() {
                    arms.push_str(&format!(
                        "    if {v}[2] == {}:\n        return {target}.{attr}\n",
                        double_quote(vname)
                    ));
                } else {
                    let args: Vec<String> = payload
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let cid = child_id(nodes, p);
                            format!("{prefix}{cid}({v}[3][{i}])")
                        })
                        .collect();
                    arms.push_str(&format!(
                        "    if {v}[2] == {}:\n        return {target}.{attr}({})\n",
                        double_quote(vname),
                        args.join(", ")
                    ));
                }
            }
            format!(
                "if {v}[0] != \"variant\":\n        raise ValueError(\"expected variant\")\n{arms}    raise ValueError(\"unknown variant \" + {v}[2])"
            )
        }
        Desc::Stop => "raise ValueError(\"recursive descriptor cutoff\")".to_string(),
    }
}

fn py_from_body(nodes: &[DescNode], id: usize, prefix: &str) -> String {
    let node = &nodes[id];
    let x = "x";
    match &node.desc {
        Desc::Num { .. } => format!("return (\"int\", int({x}))"),
        Desc::Bool => format!("return (\"bool\", bool({x}))"),
        Desc::Str => format!("return (\"str\", str({x}))"),
        Desc::Unit => "return ltvUnit()".to_string(),
        Desc::List(inner) => {
            let cid = child_id(nodes, inner);
            format!("return ltvList([{prefix}{cid}(item) for item in {x}])")
        }
        Desc::Map(key, value) => {
            let kid = child_id(nodes, key);
            let vid = child_id(nodes, value);
            if target_native_key("py", &key.ty) {
                format!(
                    "return ltvMapOf([({prefix}{kid}(k), {prefix}{vid}(val)) for k, val in {x}.items()])"
                )
            } else {
                format!(
                    "return ltvMapOf([({prefix}{kid}(k), {prefix}{vid}(val)) for k, val in {x}.entries])"
                )
            }
        }
        Desc::Dict(value) => {
            let vid = child_id(nodes, value);
            format!("return ltvDictOf([(ltvStr(k), {prefix}{vid}(val)) for k, val in {x}.items()])")
        }
        Desc::Set(inner) => {
            let iid = child_id(nodes, inner);
            if target_native_key("py", &inner.ty) {
                format!("return ltvSetOf([{prefix}{iid}(item) for item in {x}])")
            } else {
                format!("return ltvSetOf([{prefix}{iid}(item) for item in {x}.items])")
            }
        }
        Desc::Option(inner) => {
            let cid = child_id(nodes, inner);
            format!("if {x}.tag == \"some\":\n        return ltvSome({prefix}{cid}({x}.values[0]))\n    return ltvNone()")
        }
        Desc::Result(ok, err) => {
            let oid = child_id(nodes, ok);
            let eid = child_id(nodes, err);
            format!("if {x}.tag == \"ok\":\n        return ltvOk({prefix}{oid}({x}.values[0]))\n    return ltvErr({prefix}{eid}({x}.values[0]))")
        }
        Desc::Struct { name, fields, .. } => {
            let parts: Vec<String> = fields
                .iter()
                .map(|(fname, fdesc)| {
                    let cid = child_id(nodes, fdesc);
                    format!(
                        "({}, {prefix}{cid}(getattr({x}, {})))",
                        double_quote(fname),
                        double_quote(&lt_emit_py::py::field_member(fname))
                    )
                })
                .collect();
            format!(
                "return ltvStruct({}, [{}])",
                double_quote(name),
                parts.join(", ")
            )
        }
        Desc::Enum {
            qualified_name,
            variants,
            ..
        } => {
            let mut arms = String::new();
            for (idx, (vname, payload)) in variants.iter().enumerate() {
                let lead = if idx == 0 { "" } else { "    " };
                if payload.is_empty() {
                    arms.push_str(&format!(
                        "{lead}if {x}.tag == {}:\n        return ltvVariant({}, {}, [])\n",
                        double_quote(vname),
                        double_quote(qualified_name),
                        double_quote(vname)
                    ));
                } else {
                    let args: Vec<String> = payload
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let cid = child_id(nodes, p);
                            format!("{prefix}{cid}({x}.values[{i}])")
                        })
                        .collect();
                    arms.push_str(&format!(
                        "{lead}if {x}.tag == {}:\n        return ltvVariant({}, {}, [{}])\n",
                        double_quote(vname),
                        double_quote(qualified_name),
                        double_quote(vname),
                        args.join(", ")
                    ));
                }
            }
            format!("{arms}    raise ValueError(\"unknown variant \" + {x}.tag)")
        }
        Desc::Stop => "raise ValueError(\"recursive descriptor cutoff\")".to_string(),
    }
}

fn render_proc(
    syntax: &PySyntax,
    spec: &HarnessSpec,
    proc: &ProcSpec,
    pkg: &Package,
    idx: usize,
    alias: &str,
) -> Result<String, String> {
    let mut out = String::new();
    let mut bindings = BTreeMap::new();
    for (i, p) in proc.params.iter().enumerate() {
        bindings.insert(p.name.clone(), format!("a{}", i));
    }
    let mut ensure_bindings = bindings.clone();
    ensure_bindings.insert("out".to_string(), "outv".to_string());

    let mut nodes: Vec<DescNode> = Vec::new();
    for p in &proc.params {
        collect_nodes(&p.node, &mut nodes);
    }
    collect_nodes(&proc.ret_node, &mut nodes);
    for nid in 0..nodes.len() {
        out.push_str(&format!(
            "def ltvTo_{idx}_{nid}(v):\n    {}\n",
            py_to_body(&nodes, nid, alias, &format!("ltvTo_{idx}_"))
        ));
        out.push_str(&format!(
            "def ltvFrom_{idx}_{nid}(x):\n    {}\n",
            py_from_body(&nodes, nid, &format!("ltvFrom_{idx}_"))
        ));
    }

    out.push_str(&format!("def ltvRun_{}(args):\n", idx));
    for (i, _) in proc.params.iter().enumerate() {
        out.push_str(&format!("    a{} = args[{}]\n", i, i));
    }
    for (i, p) in proc.params.iter().enumerate() {
        if let Some(pred) = &p.refine_pred {
            let mut pb = BTreeMap::new();
            pb.insert("self".to_string(), format!("a{}", i));
            let code = render_expr(syntax, pred, &pb, pkg)?;
            out.push_str(&format!(
                "    if not {}:\n        return (0, False, 0)\n",
                syntax.clause_eval(&code)
            ));
        }
    }
    out.push_str("    reqMask = 0\n");
    for (k, c) in proc.requires.iter().enumerate() {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "    if {}:\n        reqMask |= {}\n",
            syntax.clause_eval(&code),
            1usize << k
        ));
    }
    for c in &proc.guard_clauses {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "    if not {}:\n        return (0, False, reqMask)\n",
            syntax.clause_eval(&code)
        ));
    }
    let mut arg_exprs = Vec::new();
    for (i, p) in proc.params.iter().enumerate() {
        let nid = child_id(&nodes, &p.node);
        arg_exprs.push(format!("ltvTo_{idx}_{nid}(a{})", i));
    }
    let call = format!("{}.{}({})", alias, proc.target_symbol, arg_exprs.join(", "));
    let is_unit = matches!(proc.ret_node.desc, Desc::Unit);
    if is_unit {
        out.push_str(&format!("    {}\n    outv = ltvUnit()\n", call));
    } else {
        let rid = child_id(&nodes, &proc.ret_node);
        out.push_str(&format!("    res = {}\n", call));
        out.push_str(&format!("    outv = ltvFrom_{idx}_{rid}(res)\n"));
    }
    if proc.ensures.is_empty() {
        out.push_str("    return (0, True, reqMask)\n");
    } else {
        let checks: Vec<String> = proc
            .ensures
            .iter()
            .map(|c| render_expr(syntax, &c.expr, &ensure_bindings, pkg))
            .collect::<Result<_, _>>()?;
        out.push_str("    fail = 0\n");
        for (k, c) in checks.iter().enumerate() {
            out.push_str(&format!(
                "    if not {}:\n        fail |= {}\n",
                syntax.clause_eval(c),
                1usize << k
            ));
        }
        out.push_str("    return (fail, True, reqMask)\n");
    }

    let descs_lit = proc
        .params
        .iter()
        .map(|p| py_desc_lit(&p.node))
        .collect::<Vec<_>>()
        .join(", ");
    out.push_str(&format!("def ltvShrink_{}(args, target_mask):\n", idx));
    out.push_str("    best = list(args)\n");
    out.push_str(&format!("    descs = [{}]\n", descs_lit));
    out.push_str("    for _ in range(50):\n");
    out.push_str("        improved = False\n");
    out.push_str("        for i in range(len(args)):\n");
    out.push_str("            for cand in ltvShrinkValue(best[i], descs[i]):\n");
    out.push_str("                trial = list(best)\n");
    out.push_str("                trial[i] = cand\n");
    out.push_str(&format!("                r = ltvRun_{}(trial)\n", idx));
    out.push_str("                if r[1] and (r[0] & target_mask) != 0:\n");
    out.push_str("                    best = trial\n");
    out.push_str("                    improved = True\n");
    out.push_str("                    break\n");
    out.push_str("            if improved:\n");
    out.push_str("                break\n");
    out.push_str("        if not improved:\n");
    out.push_str("            break\n");
    out.push_str("    return best\n");

    out.push_str(&format!("def ltvObligation_{}():\n", idx));
    out.push_str("    global ltvFailedCount\n");
    out.push_str(&format!("    rng = LtvRng({})\n", proc.seed));
    out.push_str(&format!("    descs = [{}]\n", descs_lit));
    out.push_str("    accepted = 0\n    attemptsDone = 0\n    first = None\n");
    for k in 0..proc.requires.len() {
        out.push_str(&format!("    reqSatisfied_{k} = 0\n"));
    }
    for k in 0..proc.ensures.len() {
        out.push_str(&format!("    failed_{k} = False\n    shrunk_{k} = None\n"));
    }
    out.push_str(&format!("    for _ in range({}):\n", spec.attempts));
    out.push_str("        attemptsDone += 1\n");
    out.push_str("        args = [ltvGen(rng, d) for d in descs]\n");
    out.push_str(&format!("        r = ltvRun_{}(args)\n", idx));
    for k in 0..proc.requires.len() {
        out.push_str(&format!(
            "        if (r[2] & {}) != 0:\n            reqSatisfied_{k} += 1\n",
            1usize << k
        ));
    }
    out.push_str("        if not r[1]:\n            continue\n");
    out.push_str("        accepted += 1\n");
    out.push_str("        if first is None:\n            first = list(args)\n");
    for k in 0..proc.ensures.len() {
        let mask = 1usize << k;
        out.push_str(&format!(
            "        if not failed_{k} and (r[0] & {mask}) != 0:\n            failed_{k} = True\n            shrunk_{k} = ltvShrink_{idx}(args, {mask})\n"
        ));
    }
    if !proc.ensures.is_empty() {
        let all: Vec<String> = (0..proc.ensures.len())
            .map(|k| format!("failed_{k}"))
            .collect();
        out.push_str(&format!(
            "        if {}:\n            break\n",
            all.join(" and ")
        ));
    }
    let param_pairs: Vec<String> = proc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| {
            format!(
                "({}, first[{}], {})",
                double_quote(&p.name),
                i,
                py_desc_lit(&p.node)
            )
        })
        .collect();
    if proc.api {
        out.push_str(&format!(
            "    witnessJson = ltvJsonObj([{}]) if first is not None else None\n",
            param_pairs.join(", ")
        ));
    } else {
        out.push_str("    witnessJson = None\n");
    }
    for (k, c) in proc.requires.iter().enumerate() {
        out.push_str(&format!(
            "    reqStatus_{k} = \"tested\"\n    reqReason_{k} = None\n"
        ));
        out.push_str(&format!(
            "    if reqSatisfied_{k} == 0:\n        reqStatus_{k} = \"failed\"\n        reqReason_{k} = \"no_accepted_samples\"\n    elif reqSatisfied_{k} < {}:\n        reqStatus_{k} = \"unknown\"\n        reqReason_{k} = \"under-sampled\"\n",
            spec.min_accepted
        ));
        if proc.assumption_count > 0 {
            out.push_str(&format!(
                "    if reqStatus_{k} == \"tested\":\n        reqStatus_{k} = \"assumed\"\n"
            ));
        }
        out.push_str(&format!(
            "    ltvEmitResult({}, \"py\", reqStatus_{k}, {}, attemptsDone, accepted, {}, None, witnessJson, reqReason_{k})\n    if reqStatus_{k} == \"failed\":\n        ltvFailedCount += 1\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    for (k, c) in proc.ensures.iter().enumerate() {
        out.push_str(&format!(
            "    status_{k} = \"tested\"\n    reason_{k} = None\n"
        ));
        out.push_str(&format!(
            "    if failed_{k} and shrunk_{k} is not None:\n        status_{k} = \"failed\"\n    elif accepted == 0:\n        status_{k} = \"failed\"\n        reason_{k} = \"no_accepted_samples\"\n    elif accepted < {}:\n        status_{k} = \"unknown\"\n        reason_{k} = \"under-sampled\"\n",
            spec.min_accepted
        ));
        if proc.assumption_count > 0 {
            out.push_str(&format!(
                "    if status_{k} == \"tested\":\n        status_{k} = \"assumed\"\n"
            ));
        }
        let shrunk_pairs: Vec<String> = proc
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                format!(
                    "({}, shrunk_{}[{}], {})",
                    double_quote(&p.name),
                    k,
                    i,
                    py_desc_lit(&p.node)
                )
            })
            .collect();
        out.push_str(&format!(
            "    shrunkJson_{k} = ltvJsonObj([{}]) if shrunk_{k} is not None else None\n",
            shrunk_pairs.join(", ")
        ));
        out.push_str(&format!(
            "    ltvEmitResult({}, \"py\", status_{k}, {}, attemptsDone, accepted, {}, shrunkJson_{k}, witnessJson, reason_{k})\n    if status_{k} == \"failed\":\n        ltvFailedCount += 1\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    Ok(out)
}

pub fn render(spec: &HarnessSpec, pkg: &Package) -> Result<String, String> {
    let syntax = PySyntax;
    let header = format!(
        "#!/usr/bin/env python3\n# Generated by lt-verify (Tier 1 native property tests).\n# target: py\n# deterministic-seed: SHA-256(file|procedure|idx) low 32 bits LE -> mulberry32\n# seeds: {} attempts\n# source: {}\n",
        spec.attempts, spec.file
    );
    let mut imports = String::new();
    for (id, path) in &spec.module_imports {
        imports.push_str(&format!("import {} as m{}\n", path, id));
    }
    let mut body = String::new();
    body.push_str(&header);
    body.push_str(
        "import os\nimport sys\nsys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))\nimport lt_runtime as ltvrt\n",
    );
    body.push_str(&imports);
    body.push_str(LIB);
    body.push_str(&format!(
        "ltvEnumOrders = [{}]\ndef ltvEnumOrder(name, tag):\n    for n, tags in ltvEnumOrders:\n        if n == name and tag in tags:\n            return tags.index(tag)\n    return -1\n",
        enum_order_table(spec, pkg)
            .iter()
            .map(|(name, tags)| format!(
                "({}, [{}])",
                double_quote(name),
                tags.iter()
                    .map(|t| double_quote(t))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    for (idx, proc) in spec.procs.iter().enumerate() {
        let alias = format!("m{}", proc.module_id);
        body.push_str(&render_proc(&syntax, spec, proc, pkg, idx, &alias)?);
    }
    body.push_str("def ltvDumpCandidates(n):\n");
    if let Some(first) = spec.procs.first() {
        body.push_str(&format!("    rng = LtvRng({})\n", first.seed));
        let descs = first
            .params
            .iter()
            .map(|p| py_desc_lit(&p.node))
            .collect::<Vec<_>>()
            .join(", ");
        body.push_str(&format!(
            "    descs = [{}]\n    for _ in range(n):\n",
            descs
        ));
        body.push_str("        args = [ltvGen(rng, d) for d in descs]\n");
        body.push_str("        print(\"LT_VERIFY_CANDIDATE \" + ltvJsonArr(args, descs))\n");
        body.push_str("    return True\n");
    } else {
        body.push_str("    return False\n");
    }
    body.push_str("def ltvRunAll():\n");
    body.push_str("    dump = os.environ.get(\"LT_VERIFY_DUMP_CANDIDATES\")\n");
    body.push_str("    if dump:\n");
    body.push_str("        if ltvDumpCandidates(int(dump)):\n            return 0\n");
    for idx in 0..spec.procs.len() {
        body.push_str(&format!("    ltvObligation_{}()\n", idx));
    }
    body.push_str("    return ltvFailedCount\n");
    body.push_str("class VerifyContractsTest(unittest.TestCase):\n");
    body.push_str("    def test_contracts(self):\n");
    body.push_str("        failed = ltvRunAll()\n");
    body.push_str(
        "        self.assertEqual(failed, 0, \"failed obligations for target py\")\n\n\n",
    );
    body.push_str("if __name__ == \"__main__\":\n    unittest.main()\n");
    Ok(body)
}
