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
}

const LIB: &str = r#"
import json
import math
import os
import sys
import unittest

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

def ltvSome(v):
    return ltvVariant("Option", "Some", [v])

def ltvNone():
    return ltvVariant("Option", "None", [])

def ltvOk(v):
    return ltvVariant("Result", "Ok", [v])

def ltvErr(v):
    return ltvVariant("Result", "Err", [v])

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
    raise ValueError("len unsupported on this value")

def ltvField(v, name):
    if v[0] == "struct":
        for fname, fval in v[2]:
            if fname == name:
                return fval
    raise ValueError("field unsupported on this value: " + name)

def ltvIndex(v, idx):
    n = ltvNum(idx)
    if v[0] == "list":
        if n < 0 or n >= len(v[1]):
            raise ValueError("list index out of range")
        return v[1][n]
    if v[0] == "str":
        chars = list(v[1])
        if n < 0 or n >= len(chars):
            raise ValueError("string index out of range")
        return ("str", chars[n])
    raise ValueError("index unsupported on this value")

def ltvEq(a, b):
    if a[0] != b[0]:
        return ("bool", False)
    kind = a[0]
    if kind == "unit":
        return ("bool", True)
    if kind == "int" or kind == "bool" or kind == "str":
        return ("bool", a[1] == b[1])
    if kind == "list":
        return ("bool", len(a[1]) == len(b[1]) and all(ltvEq(x, y)[1] for x, y in zip(a[1], b[1])))
    if kind == "struct":
        return ("bool", a[1] == b[1] and len(a[2]) == len(b[2]) and all(
            an == bn and ltvEq(av, bv)[1] for (an, av), (bn, bv) in zip(a[2], b[2])))
    return ("bool", a[1] == b[1] and a[2] == b[2] and len(a[3]) == len(b[3]) and all(
        ltvEq(x, y)[1] for x, y in zip(a[3], b[3])))

def ltvNe(a, b):
    return ltvNot(ltvEq(a, b))

def ltvCmp(a, b):
    if a[0] == "int" and b[0] == "int":
        return -1 if a[1] < b[1] else (1 if a[1] > b[1] else 0)
    if a[0] == "str" and b[0] == "str":
        return -1 if a[1] < b[1] else (1 if a[1] > b[1] else 0)
    if a[0] == "bool" and b[0] == "bool":
        return 0 if a[1] == b[1] else (1 if a[1] else -1)
    return 0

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
        if rng.next() < 0.25:
            return ltvNone()
        return ltvSome(ltvGen(rng, d[1]))
    if kind == "result":
        is_ok = rng.next() < 0.6
        return ltvOk(ltvGen(rng, d[1])) if is_ok else ltvErr(ltvGen(rng, d[2]))
    if kind == "list":
        n = 0
        if rng.next() >= 0.25:
            n = int(math.floor(rng.next() * 3)) + 1
        return ltvList([ltvGen(rng, d[1]) for _ in range(n)])
    if kind == "struct":
        return ltvStruct(d[1], [(fname, ltvGen(rng, fd)) for fname, fd in d[2]])
    if d[1] == "NumError" and len(d[2]) == 4:
        tag = "Overflow" if rng.next() < 0.5 else "DivisionByZero"
        return ltvVariant(d[1], tag, [])
    idx = ltvPickIndex(rng, len(d[2]))
    tag, pdescs = d[2][idx]
    return ltvVariant(d[1], tag, [ltvGen(rng, pd) for pd in pdescs])

def ltvShrinkDesc(v, d):
    kind = d[0]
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
    if kind == "struct":
        parts = []
        for i in range(min(len(d[2]), len(v[2]))):
            fname = d[2][i][0]
            parts.append(json.dumps(fname) + ":" + ltvJsonVal(v[2][i][1], d[2][i][1]))
        return "{" + ",".join(parts) + "}"
    if len(v[3]) == 0:
        return json.dumps(d[1] + "." + v[2])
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
        Desc::Struct { name, fields, .. } => {
            let fields = fields
                .iter()
                .map(|(fname, fdesc)| format!("({}, {})", double_quote(fname), py_desc_lit(fdesc)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("(\"struct\", {}, [{}])", double_quote(name), fields)
        }
        Desc::Enum { name, variants, .. } => {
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
            format!("(\"enum\", {}, [{}])", double_quote(name), variants)
        }
    }
}

fn slug_of(module_name: &str) -> String {
    module_name
        .rsplit('/')
        .next()
        .unwrap_or("")
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect()
}

fn py_named_target(name: &str, module_name: &str, is_api: bool, is_export: bool) -> String {
    if is_api || !is_export {
        name.to_string()
    } else {
        format!("_lt_{}_{}", slug_of(module_name), name)
    }
}

fn collect_nodes(node: &DescNode, nodes: &mut Vec<DescNode>) -> usize {
    if let Some(i) = nodes.iter().position(|n| n == node) {
        return i;
    }
    let id = nodes.len();
    nodes.push(node.clone());
    match &node.desc {
        Desc::Option(inner) | Desc::List(inner) => {
            collect_nodes(inner, nodes);
        }
        Desc::Result(ok, err) => {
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

fn py_to_body(nodes: &[DescNode], id: usize, alias: &str, prefix: &str) -> String {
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
        Desc::Option(inner) => {
            let cid = child_id(nodes, inner);
            format!("if {v}[0] != \"variant\":\n        raise ValueError(\"expected option\")\n    if {v}[2] == \"Some\":\n        return ltvrt.Some({prefix}{cid}({v}[3][0]))\n    return ltvrt.None_()")
        }
        Desc::Result(ok, err) => {
            let oid = child_id(nodes, ok);
            let eid = child_id(nodes, err);
            format!("if {v}[0] != \"variant\":\n        raise ValueError(\"expected result\")\n    if {v}[2] == \"Ok\":\n        return ltvrt.Ok({prefix}{oid}({v}[3][0]))\n    return ltvrt.Err({prefix}{eid}({v}[3][0]))")
        }
        Desc::Struct {
            name,
            module_name,
            is_api,
            is_export,
            fields,
        } => {
            let target = py_named_target(name, module_name, *is_api, *is_export);
            let args: Vec<String> = fields
                .iter()
                .enumerate()
                .map(|(i, (_, fdesc))| {
                    let cid = child_id(nodes, fdesc);
                    format!("{prefix}{cid}({v}[2][{i}][1])")
                })
                .collect();
            format!(
                "if {v}[0] != \"struct\":\n        raise ValueError(\"expected struct\")\n    return {alias}.{target}({})",
                args.join(", ")
            )
        }
        Desc::Enum {
            name,
            module_name,
            is_api,
            is_export,
            variants,
        } => {
            let num_error = name == "NumError";
            let target = if num_error {
                "ltvrt.NumError".to_string()
            } else {
                format!(
                    "{alias}.{}",
                    py_named_target(name, module_name, *is_api, *is_export)
                )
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
        Desc::Enum { name, variants, .. } => {
            let mut arms = String::new();
            for (idx, (vname, payload)) in variants.iter().enumerate() {
                let lead = if idx == 0 { "" } else { "    " };
                if payload.is_empty() {
                    arms.push_str(&format!(
                        "{lead}if {x}.tag == {}:\n        return ltvVariant({}, {}, [])\n",
                        double_quote(vname),
                        double_quote(name),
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
                        double_quote(name),
                        double_quote(vname),
                        args.join(", ")
                    ));
                }
            }
            format!("{arms}    raise ValueError(\"unknown variant \" + {x}.tag)")
        }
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
                "    if not ltvTruth({}):\n        return (True, False)\n",
                code
            ));
        }
    }
    for c in &proc.guard_clauses {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "    if not ltvTruth({}):\n        return (True, False)\n",
            code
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
        out.push_str("    return (True, True)\n");
    } else {
        let checks: Vec<String> = proc
            .ensures
            .iter()
            .map(|c| render_expr(syntax, &c.expr, &ensure_bindings, pkg))
            .collect::<Result<_, _>>()?;
        let expr = checks
            .iter()
            .map(|c| format!("ltvTruth({})", c))
            .collect::<Vec<_>>()
            .join(" and ");
        out.push_str(&format!("    return ({}, True)\n", expr));
    }

    let descs_lit = proc
        .params
        .iter()
        .map(|p| py_desc_lit(&p.node))
        .collect::<Vec<_>>()
        .join(", ");
    out.push_str(&format!("def ltvShrink_{}(args):\n", idx));
    out.push_str("    best = list(args)\n");
    out.push_str(&format!("    descs = [{}]\n", descs_lit));
    out.push_str("    for _ in range(50):\n");
    out.push_str("        improved = False\n");
    out.push_str("        for i in range(len(args)):\n");
    out.push_str("            for cand in ltvShrinkValue(best[i], descs[i]):\n");
    out.push_str("                trial = list(best)\n");
    out.push_str("                trial[i] = cand\n");
    out.push_str(&format!("                r = ltvRun_{}(trial)\n", idx));
    out.push_str("                if r[1] and not r[0]:\n");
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
    out.push_str("    accepted = 0\n    attemptsDone = 0\n    failed = False\n    shrunk = None\n    first = None\n");
    out.push_str(&format!("    for _ in range({}):\n", spec.attempts));
    out.push_str("        attemptsDone += 1\n");
    out.push_str("        args = [ltvGen(rng, d) for d in descs]\n");
    out.push_str(&format!("        r = ltvRun_{}(args)\n", idx));
    out.push_str("        if not r[1]:\n            continue\n");
    out.push_str("        accepted += 1\n");
    out.push_str("        if first is None:\n            first = list(args)\n");
    out.push_str(&format!(
        "        if not r[0]:\n            failed = True\n            shrunk = ltvShrink_{}(args)\n            break\n",
        idx
    ));
    out.push_str("    status = \"tested\"\n    reason = None\n");
    out.push_str(&format!(
        "    if failed and shrunk is not None:\n        status = \"failed\"\n    elif accepted == 0:\n        status = \"failed\"\n        reason = \"no_accepted_samples\"\n    elif accepted < {}:\n        status = \"unknown\"\n        reason = \"under-sampled\"\n",
        spec.min_accepted
    ));
    out.push_str("    reqStatus = \"tested\"\n    reqReason = None\n");
    out.push_str(&format!(
        "    if accepted == 0:\n        reqStatus = \"failed\"\n        reqReason = \"no_accepted_samples\"\n    elif accepted < {}:\n        reqStatus = \"unknown\"\n        reqReason = \"under-sampled\"\n",
        spec.min_accepted
    ));
    if proc.assumption_count > 0 {
        out.push_str("    if status == \"tested\":\n        status = \"assumed\"\n");
        out.push_str("    if reqStatus == \"tested\":\n        reqStatus = \"assumed\"\n");
    }
    let param_pairs: Vec<String> = proc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| {
            format!(
                "({}, shrunk[{}], {})",
                double_quote(&p.name),
                i,
                py_desc_lit(&p.node)
            )
        })
        .collect();
    let first_pairs: Vec<String> = proc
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
    out.push_str(&format!(
        "    shrunkJson = ltvJsonObj([{}]) if shrunk is not None else None\n",
        param_pairs.join(", ")
    ));
    if proc.api {
        out.push_str(&format!(
            "    witnessJson = ltvJsonObj([{}]) if first is not None else None\n",
            first_pairs.join(", ")
        ));
    } else {
        out.push_str("    witnessJson = None\n");
    }
    for c in &proc.requires {
        out.push_str(&format!(
            "    ltvEmitResult({}, \"py\", reqStatus, {}, attemptsDone, accepted, {}, None, witnessJson, reqReason)\n    if reqStatus == \"failed\":\n        ltvFailedCount += 1\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    for c in &proc.ensures {
        out.push_str(&format!(
            "    ltvEmitResult({}, \"py\", status, {}, attemptsDone, accepted, {}, shrunkJson, witnessJson, reason)\n    if status == \"failed\":\n        ltvFailedCount += 1\n",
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
    let mut aliases: BTreeMap<String, String> = BTreeMap::new();
    let mut imports = String::new();
    let mut next_alias = 0usize;
    for proc in &spec.procs {
        if !aliases.contains_key(&proc.target_import) {
            let alias = format!("mod{}", next_alias);
            next_alias += 1;
            aliases.insert(proc.target_import.clone(), alias.clone());
            imports.push_str(&format!("import {} as {}\n", proc.target_import, alias));
        }
    }
    let mut body = String::new();
    body.push_str(&header);
    body.push_str(
        "import os\nimport sys\nsys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))\nimport lt_runtime as ltvrt\n",
    );
    body.push_str(&imports);
    body.push_str(LIB);
    for (idx, proc) in spec.procs.iter().enumerate() {
        let alias = aliases
            .get(&proc.target_import)
            .cloned()
            .unwrap_or_else(|| "mod0".to_string());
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
