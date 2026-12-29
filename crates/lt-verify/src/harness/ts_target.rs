use super::*;

struct TsSyntax;

impl Syntax for TsSyntax {
    fn quote(&self, s: &str) -> String {
        double_quote(s)
    }
    fn bool_lit(&self, b: bool) -> String {
        if b {
            "true".to_string()
        } else {
            "false".to_string()
        }
    }
    fn and_expr(&self, l: &str, r: &str) -> String {
        format!("({} ? ({}) : ltvBool(false))", l, r)
    }
    fn or_expr(&self, l: &str, r: &str) -> String {
        format!("({} ? ltvBool(true) : ({}))", l, r)
    }
    fn if_expr(&self, c: &str, t: &str, f: &str) -> String {
        format!("({} ? ({}) : ({}))", c, t, f)
    }
}

const LIB: &str = r#"
type LVal =
  | { k: "int"; n: bigint }
  | { k: "bool"; b: boolean }
  | { k: "str"; s: string }
  | { k: "unit" };

const ltvIntS = (s: string): LVal => ({ k: "int", n: BigInt(s) });
const ltvBool = (b: boolean): LVal => ({ k: "bool", b });
const ltvStr = (s: string): LVal => ({ k: "str", s });
const ltvUnit = (): LVal => ({ k: "unit" });
const ltvNum = (v: LVal): bigint => {
  if (v.k !== "int") throw new Error("expected int LVal");
  return v.n;
};
const ltvTruth = (v: LVal): boolean => {
  if (v.k !== "bool") throw new Error("expected bool LVal");
  return v.b;
};
const ltvStrVal = (v: LVal): string => {
  if (v.k !== "str") throw new Error("expected str LVal");
  return v.s;
};
const ltvLen = (v: LVal): LVal => {
  if (v.k === "str") return ltvIntS(String([...v.s].length));
  throw new Error("len unsupported on this value");
};
const ltvEq = (a: LVal, b: LVal): LVal => {
  if (a.k !== b.k) return ltvBool(false);
  if (a.k === "int") return ltvBool(a.n === (b as any).n);
  if (a.k === "bool") return ltvBool(a.b === (b as any).b);
  if (a.k === "str") return ltvBool(a.s === (b as any).s);
  return ltvBool(true);
};
const ltvNe = (a: LVal, b: LVal): LVal => ltvNot(ltvEq(a, b));
const ltvCmp = (a: LVal, b: LVal): number => {
  if (a.k === "int" && b.k === "int") {
    return a.n < b.n ? -1 : a.n > b.n ? 1 : 0;
  }
  if (a.k === "str" && b.k === "str") return a.s < b.s ? -1 : a.s > b.s ? 1 : 0;
  if (a.k === "bool" && b.k === "bool") return a.b === b.b ? 0 : a.b ? 1 : -1;
  return 0;
};
const ltvLt = (a: LVal, b: LVal): LVal => ltvBool(ltvCmp(a, b) < 0);
const ltvLe = (a: LVal, b: LVal): LVal => ltvBool(ltvCmp(a, b) <= 0);
const ltvGt = (a: LVal, b: LVal): LVal => ltvBool(ltvCmp(a, b) > 0);
const ltvGe = (a: LVal, b: LVal): LVal => ltvBool(ltvCmp(a, b) >= 0);
const ltvAdd = (a: LVal, b: LVal): LVal => ({ k: "int", n: ltvNum(a) + ltvNum(b) });
const ltvSub = (a: LVal, b: LVal): LVal => ({ k: "int", n: ltvNum(a) - ltvNum(b) });
const ltvMul = (a: LVal, b: LVal): LVal => ({ k: "int", n: ltvNum(a) * ltvNum(b) });
const ltvDiv = (a: LVal, b: LVal): LVal => {
  const x = ltvNum(a), y = ltvNum(b);
  if (y === 0n) throw new Error("division by zero");
  return { k: "int", n: x / y };
};
const ltvRem = (a: LVal, b: LVal): LVal => {
  const x = ltvNum(a), y = ltvNum(b);
  if (y === 0n) throw new Error("division by zero");
  return { k: "int", n: x % y };
};
const ltvNeg = (a: LVal): LVal => ({ k: "int", n: -ltvNum(a) });
const ltvNot = (a: LVal): LVal => ltvBool(!ltvTruth(a));

class LtvRng {
  a: number;
  constructor(seed: number) { this.a = seed >>> 0; }
  next(): number {
    this.a = (this.a + 0x6d2b79f5) >>> 0;
    let t = this.a;
    t = Math.imul(t ^ (t >>> 15), t | 1) >>> 0;
    t = (t ^ (t + Math.imul(t ^ (t >>> 7), t | 61))) >>> 0;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296.0;
  }
}
const ltvPick = <T,>(rng: LtvRng, xs: readonly T[]): T => {
  const idx = Math.min(Math.floor(rng.next() * xs.length), xs.length - 1);
  return xs[idx];
};

type LtvDesc =
  | { kind: "num"; edges: bigint[]; special: boolean; unsigned: boolean; min: bigint; max: bigint }
  | { kind: "bool" }
  | { kind: "str" }
  | { kind: "unit" };

const ltvGen = (rng: LtvRng, d: LtvDesc): LVal => {
  if (d.kind === "num") {
    if (rng.next() < 0.55) return ltvIntS(ltvPick(rng, d.edges).toString());
    let v = BigInt(Math.floor(rng.next() * 21) - 10);
    if (d.unsigned) {
      if (v < 0n) v = -v;
    } else if (!d.special) {
      if (v < d.min) v = d.min;
      if (v > d.max) v = d.max;
    }
    return { k: "int", n: v };
  }
  if (d.kind === "bool") return ltvBool(rng.next() < 0.5);
  if (d.kind === "str") return ltvStr(ltvPick(rng, ["", "a", "ab", "abc", "hello"]));
  return ltvUnit();
};

const ltvShrinkValue = (v: LVal, d: LtvDesc): LVal[] => {
  if (d.kind === "num") {
    const n = ltvNum(v);
    const out: LVal[] = [];
    const add = (x: bigint) => {
      if (x === n) return;
      if (d.unsigned && x < 0n) return;
      if (!d.special) {
        if (x < d.min || x > d.max) return;
      }
      if (out.some((o) => o.k === "int" && o.n === x)) return;
      out.push({ k: "int", n: x });
    };
    add(0n);
    if (d.unsigned) {
      if (n > 1n) {
        add(n / 2n);
        add(n - 1n);
      }
    } else {
      if (n !== 1n && n !== -1n) add(n / 2n);
      if (n > 1n || n < -1n) add(n > 0n ? n - 1n : n + 1n);
    }
    return out;
  }
  if (d.kind === "bool") return v.k === "bool" && v.b ? [ltvBool(false)] : [];
  if (d.kind === "str") {
    if (v.k !== "str" || v.s === "") return [];
    const chars = [...v.s];
    const out = [ltvStr("")];
    if (chars.length > 1) out.push(ltvStr(chars.slice(0, chars.length - 1).join("")));
    return out;
  }
  return [];
};

const ltvJsonVal = (v: LVal): string => {
  if (v.k === "int") return JSON.stringify(v.n.toString());
  if (v.k === "bool") return v.b ? "true" : "false";
  if (v.k === "str") return JSON.stringify(v.s);
  return "null";
};
const ltvJsonObj = (pairs: [string, LVal][]): string =>
  "{" + pairs.map(([k, v]) => JSON.stringify(k) + ":" + ltvJsonVal(v)).join(",") + "}";
const ltvJsonArr = (vals: LVal[]): string => "[" + vals.map(ltvJsonVal).join(",") + "]";

const ltvEmitResult = (
  id: string, target: string, status: string, seed: number, attempts: number,
  accepted: number, minAccepted: number, shrunk: string | null, witness: string | null,
  reason: string | null
): void => {
  const parts = [
    '"obligation_id":' + JSON.stringify(id),
    '"target":' + JSON.stringify(target),
    '"status":' + JSON.stringify(status),
    '"seed":' + String(seed),
    '"attempts":' + String(attempts),
    '"accepted":' + String(accepted),
    '"min_accepted":' + String(minAccepted),
  ];
  if (shrunk !== null) parts.push('"shrunk_input":' + shrunk);
  if (witness !== null) parts.push('"witness_input":' + witness);
  if (reason !== null) parts.push('"reason":' + JSON.stringify(reason));
  console.log("LT_VERIFY_RESULT {" + parts.join(",") + "}");
};
let ltvFailedCount = 0;
"#;

fn desc_lit(d: &Desc) -> String {
    match d {
        Desc::Num {
            edges,
            special,
            unsigned,
            min,
            max,
        } => {
            let edges = edges
                .iter()
                .map(|e| format!("{}n", e))
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "{{ kind: \"num\", edges: [{}], special: {}, unsigned: {}, min: {}n, max: {}n }}",
                edges,
                if *special { "true" } else { "false" },
                if *unsigned { "true" } else { "false" },
                min,
                max
            )
        }
        Desc::Bool => "{ kind: \"bool\" }".to_string(),
        Desc::Str => "{ kind: \"str\" }".to_string(),
        Desc::Unit => "{ kind: \"unit\" }".to_string(),
    }
}

fn to_target(ty: &str, expr: &str) -> String {
    match scalar_kind(ty) {
        Some(ScalarKind::Fixed(ft)) if ft.bits() <= 32 => format!("Number(ltvNum({}))", expr),
        Some(ScalarKind::Fixed(_)) | Some(ScalarKind::Int) => format!("ltvNum({})", expr),
        Some(ScalarKind::Bool) => format!("ltvTruth({})", expr),
        Some(ScalarKind::Str) => format!("ltvStrVal({})", expr),
        _ => "undefined".to_string(),
    }
}

fn from_target(ty: &str, expr: &str) -> String {
    match scalar_kind(ty) {
        Some(ScalarKind::Fixed(ft)) if ft.bits() <= 32 => {
            format!("ltvIntS(String(Math.trunc({})))", expr)
        }
        Some(ScalarKind::Fixed(_)) | Some(ScalarKind::Int) => {
            format!("ltvIntS(({}).toString())", expr)
        }
        Some(ScalarKind::Bool) => format!("ltvBool({})", expr),
        Some(ScalarKind::Str) => format!("ltvStr({})", expr),
        _ => "ltvUnit()".to_string(),
    }
}

fn render_proc(
    syntax: &TsSyntax,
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

    out.push_str(&format!(
        "function ltvRun_{}(args: LVal[]): {{ ok: boolean; req: boolean }} {{\n",
        idx
    ));
    for (i, _) in proc.params.iter().enumerate() {
        out.push_str(&format!("  const a{} = args[{}];\n", i, i));
    }
    // Refined parameter predicates.
    for (i, p) in proc.params.iter().enumerate() {
        if let Some(pred) = &p.refine_pred {
            let mut pb = BTreeMap::new();
            pb.insert("self".to_string(), format!("a{}", i));
            let code = render_expr(syntax, pred, &pb, pkg)?;
            out.push_str(&format!(
                "  if (!ltvTruth({})) return {{ ok: true, req: false }};\n",
                code
            ));
        }
    }
    // Requires and assume clauses in declaration order.
    for c in &proc.guard_clauses {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "  if (!ltvTruth({})) return {{ ok: true, req: false }};\n",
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
        out.push_str(&format!("  {};\n  const outv: LVal = ltvUnit();\n", call));
    } else {
        out.push_str(&format!("  const res = {};\n", call));
        out.push_str(&format!(
            "  const outv: LVal = {};\n",
            from_target(proc.ret_type.as_deref().unwrap_or("Unit"), "res")
        ));
    }
    if proc.ensures.is_empty() {
        out.push_str("  return { ok: true, req: true };\n}\n");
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
            .join(" && ");
        out.push_str(&format!("  return {{ ok: {}, req: true }};\n}}\n", expr));
    }

    out.push_str(&format!(
        "function ltvShrink_{}(args: LVal[]): LVal[] {{\n",
        idx
    ));
    out.push_str("  let best = args.slice();\n");
    out.push_str("  for (let iter = 0; iter < 50; iter++) {\n");
    out.push_str("    let improved = false;\n");
    out.push_str("    for (let i = 0; i < args.length; i++) {\n");
    out.push_str("      const descs: LtvDesc[] = [");
    out.push_str(
        &proc
            .params
            .iter()
            .map(|p| desc_lit(&p.desc))
            .collect::<Vec<_>>()
            .join(", "),
    );
    out.push_str("];\n");
    out.push_str("      const cands = ltvShrinkValue(best[i], descs[i]);\n");
    out.push_str("      for (const cand of cands) {\n");
    out.push_str("        const trial = best.slice();\n");
    out.push_str("        trial[i] = cand;\n");
    let call_args: Vec<String> = (0..proc.params.len())
        .map(|i| format!("trial[{}]", i))
        .collect();
    out.push_str(&format!(
        "        const r = ltvRun_{}([{}]);\n",
        idx,
        call_args.join(", ")
    ));
    out.push_str("        if (r.req && !r.ok) { best = trial; improved = true; break; }\n");
    out.push_str("      }\n");
    out.push_str("      if (improved) break;\n");
    out.push_str("    }\n");
    out.push_str("    if (!improved) break;\n");
    out.push_str("  }\n");
    out.push_str("  return best;\n}\n");

    out.push_str(&format!("function ltvObligation_{}(): void {{\n", idx));
    out.push_str(&format!("  const rng = new LtvRng({});\n", proc.seed));
    out.push_str("  const descs: LtvDesc[] = [");
    out.push_str(
        &proc
            .params
            .iter()
            .map(|p| desc_lit(&p.desc))
            .collect::<Vec<_>>()
            .join(", "),
    );
    out.push_str("];\n");
    out.push_str("  let accepted = 0;\n  let attemptsDone = 0;\n  let failed = false;\n");
    out.push_str("  let shrunk: LVal[] | null = null;\n  let first: LVal[] | null = null;\n");
    out.push_str(&format!(
        "  for (let attempt = 0; attempt < {}; attempt++) {{\n",
        spec.attempts
    ));
    out.push_str("    attemptsDone += 1;\n");
    out.push_str("    const args: LVal[] = descs.map((d) => ltvGen(rng, d));\n");
    let arr_args: Vec<String> = (0..proc.params.len())
        .map(|i| format!("args[{}]", i))
        .collect();
    out.push_str(&format!(
        "    const r = ltvRun_{}([{}]);\n",
        idx,
        arr_args.join(", ")
    ));
    out.push_str("    if (!r.req) continue;\n");
    out.push_str("    accepted += 1;\n");
    out.push_str("    if (first === null) first = args.slice();\n");
    out.push_str(&format!(
        "    if (!r.ok) {{ failed = true; shrunk = ltvShrink_{}(args); break; }}\n",
        idx
    ));
    out.push_str("  }\n");
    out.push_str("  let status = \"tested\";\n  let reason: string | null = null;\n");
    out.push_str(&format!(
        "  if (failed && shrunk !== null) {{ status = \"failed\"; }}\n  else if (accepted === 0) {{ status = \"failed\"; reason = \"no_accepted_samples\"; }}\n  else if (accepted < {}) {{ status = \"unknown\"; reason = \"under-sampled\"; }}\n",
        spec.min_accepted
    ));
    out.push_str("  let reqStatus = \"tested\";\n  let reqReason: string | null = null;\n");
    out.push_str(&format!(
        "  if (accepted === 0) {{ reqStatus = \"failed\"; reqReason = \"no_accepted_samples\"; }}\n  else if (accepted < {}) {{ reqStatus = \"unknown\"; reqReason = \"under-sampled\"; }}\n",
        spec.min_accepted
    ));
    if proc.assumption_count > 0 {
        out.push_str("  if (status === \"tested\") status = \"assumed\";\n");
        out.push_str("  if (reqStatus === \"tested\") reqStatus = \"assumed\";\n");
    }
    let param_pairs: Vec<String> = proc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| format!("[{} , shrunk[{}]]", double_quote(&p.name), i))
        .collect();
    let first_pairs: Vec<String> = proc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| format!("[{} , first[{}]]", double_quote(&p.name), i))
        .collect();
    out.push_str(&format!(
        "  const shrunkJson = shrunk !== null ? ltvJsonObj([{}]) : null;\n",
        param_pairs.join(", ")
    ));
    if proc.api {
        out.push_str(&format!(
            "  const witnessJson = first !== null ? ltvJsonObj([{}]) : null;\n",
            first_pairs.join(", ")
        ));
    } else {
        out.push_str("  const witnessJson: string | null = null;\n");
    }
    for c in &proc.requires {
        out.push_str(&format!(
            "  ltvEmitResult({}, \"ts\", reqStatus, {}, attemptsDone, accepted, {}, null, witnessJson, reqReason);\n  if (reqStatus === \"failed\") ltvFailedCount += 1;\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    for c in &proc.ensures {
        out.push_str(&format!(
            "  ltvEmitResult({}, \"ts\", status, {}, attemptsDone, accepted, {}, shrunkJson, witnessJson, reason);\n  if (status === \"failed\") ltvFailedCount += 1;\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    out.push_str("}\n");
    Ok(out)
}

pub fn render(spec: &HarnessSpec, pkg: &Package) -> Result<String, String> {
    let syntax = TsSyntax;
    let header = format!(
        "// Generated by lt-verify (Tier 1 native property tests).\n// target: ts\n// deterministic-seed: SHA-256(file|procedure|idx) low 32 bits LE -> mulberry32\n// seeds: {} attempts\n// source: {}\n",
        spec.attempts, spec.file
    );
    let mut imports = String::new();
    let mut aliases: BTreeMap<String, String> = BTreeMap::new();
    let mut next_alias = 0usize;
    for proc in &spec.procs {
        if !aliases.contains_key(&proc.target_import) {
            let alias = format!("mod{}", next_alias);
            next_alias += 1;
            aliases.insert(proc.target_import.clone(), alias.clone());
            imports.push_str(&format!(
                "import * as {} from {};\n",
                alias,
                double_quote(&proc.target_import)
            ));
        }
    }
    let mut body = String::new();
    body.push_str(&header);
    body.push_str("import { test } from \"node:test\";\n");
    body.push_str("import assert from \"node:assert/strict\";\n");
    body.push_str(&imports);
    body.push_str(LIB);
    for (idx, proc) in spec.procs.iter().enumerate() {
        let alias = aliases
            .get(&proc.target_import)
            .cloned()
            .unwrap_or_else(|| "mod0".to_string());
        body.push_str(&render_proc(&syntax, spec, proc, pkg, idx, &alias)?);
    }
    body.push_str("function ltvDumpCandidates(n: number): boolean {\n");
    if let Some(first) = spec.procs.first() {
        body.push_str(&format!("  const rng = new LtvRng({});\n", first.seed));
        body.push_str("  const descs: LtvDesc[] = [");
        body.push_str(
            &first
                .params
                .iter()
                .map(|p| desc_lit(&p.desc))
                .collect::<Vec<_>>()
                .join(", "),
        );
        body.push_str("];\n  for (let k = 0; k < n; k++) {\n");
        body.push_str("    const args = descs.map((d) => ltvGen(rng, d));\n");
        body.push_str("    console.log(\"LT_VERIFY_CANDIDATE \" + ltvJsonArr(args));\n");
        body.push_str("  }\n  return true;\n");
    } else {
        body.push_str("  return false;\n");
    }
    body.push_str("}\nfunction ltvRunAll(): number {\n");
    body.push_str("  const dump = process.env.LT_VERIFY_DUMP_CANDIDATES;\n");
    body.push_str("  if (dump !== undefined && dump !== \"\") {\n");
    body.push_str("    if (ltvDumpCandidates(parseInt(dump, 10))) return 0;\n  }\n");
    for idx in 0..spec.procs.len() {
        body.push_str(&format!("  ltvObligation_{}();\n", idx));
    }
    body.push_str("  return ltvFailedCount;\n}\n");
    body.push_str(&format!(
        "test({}, () => {{\n  const failed = ltvRunAll();\n  assert.equal(failed, 0, \"failed obligations for target ts\");\n}});\n",
        double_quote(&format!("contracts: {}", spec.file))
    ));
    Ok(body)
}
