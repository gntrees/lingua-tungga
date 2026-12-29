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
    raise ValueError("len unsupported on this value")

def ltvEq(a, b):
    if a[0] != b[0]:
        return ("bool", False)
    if a[0] == "unit":
        return ("bool", True)
    return ("bool", a[1] == b[1])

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

def ltvPick(rng, xs):
    idx = min(int(math.floor(rng.next() * len(xs))), len(xs) - 1)
    return xs[idx]

def ltvGen(rng, desc):
    kind = desc[0]
    if kind == "num":
        _, edges, special, unsigned, lo, hi = desc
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
    return ("unit",)

def ltvShrinkValue(v, desc):
    kind = desc[0]
    if kind == "num":
        _, _, special, unsigned, lo, hi = desc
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
    return []

def ltvJsonVal(v):
    if v[0] == "int":
        return json.dumps(str(v[1]))
    if v[0] == "bool":
        return "true" if v[1] else "false"
    if v[0] == "str":
        return json.dumps(v[1])
    return "null"

def ltvJsonObj(pairs):
    return "{" + ",".join(json.dumps(k) + ":" + ltvJsonVal(v) for k, v in pairs) + "}"

def ltvJsonArr(vals):
    return "[" + ",".join(ltvJsonVal(v) for v in vals) + "]"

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

fn desc_lit(d: &Desc) -> String {
    match d {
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
    }
}

fn to_target(ty: &str, expr: &str) -> String {
    match scalar_kind(ty) {
        Some(ScalarKind::Fixed(_)) | Some(ScalarKind::Int) => format!("ltvNum({})", expr),
        Some(ScalarKind::Bool) => format!("ltvTruth({})", expr),
        Some(ScalarKind::Str) => format!("ltvStrVal({})", expr),
        _ => "None".to_string(),
    }
}

fn from_target(ty: &str, expr: &str) -> String {
    match scalar_kind(ty) {
        Some(ScalarKind::Fixed(_)) | Some(ScalarKind::Int) => format!("(\"int\", int({}))", expr),
        Some(ScalarKind::Bool) => format!("(\"bool\", bool({}))", expr),
        Some(ScalarKind::Str) => format!("(\"str\", str({}))", expr),
        _ => "ltvUnit()".to_string(),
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
        arg_exprs.push(to_target(&p.base_type, &format!("a{}", i)));
    }
    let call = format!("{}.{}({})", alias, proc.target_symbol, arg_exprs.join(", "));
    let is_unit = proc.ret_type.as_deref() == Some("Unit");
    if is_unit {
        out.push_str(&format!("    {}\n    outv = ltvUnit()\n", call));
    } else {
        out.push_str(&format!("    res = {}\n", call));
        out.push_str(&format!(
            "    outv = {}\n",
            from_target(proc.ret_type.as_deref().unwrap_or("Unit"), "res")
        ));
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

    out.push_str(&format!("def ltvShrink_{}(args):\n", idx));
    out.push_str("    best = list(args)\n");
    out.push_str("    descs = [");
    out.push_str(
        &proc
            .params
            .iter()
            .map(|p| desc_lit(&p.desc))
            .collect::<Vec<_>>()
            .join(", "),
    );
    out.push_str("]\n");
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
    out.push_str("    descs = [");
    out.push_str(
        &proc
            .params
            .iter()
            .map(|p| desc_lit(&p.desc))
            .collect::<Vec<_>>()
            .join(", "),
    );
    out.push_str("]\n");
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
        .map(|(i, p)| format!("({}, shrunk[{}])", double_quote(&p.name), i))
        .collect();
    let first_pairs: Vec<String> = proc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| format!("({}, first[{}])", double_quote(&p.name), i))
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
        "import os\nimport sys\nsys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))\n",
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
        body.push_str("    descs = [");
        body.push_str(
            &first
                .params
                .iter()
                .map(|p| desc_lit(&p.desc))
                .collect::<Vec<_>>()
                .join(", "),
        );
        body.push_str("]\n    for _ in range(n):\n");
        body.push_str("        args = [ltvGen(rng, d) for d in descs]\n");
        body.push_str("        print(\"LT_VERIFY_CANDIDATE \" + ltvJsonArr(args))\n");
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
