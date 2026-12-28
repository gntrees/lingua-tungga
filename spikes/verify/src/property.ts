// Tier 1: seeded property tests over contracts with accepted-count accounting
// and greedy shrinking. Runs on the spike's TypeScript runtime (target ts).

import { createHash } from "node:crypto";
import type { FnDecl, Package, TypeExpr } from "./lang.ts";
import type { Obligation } from "./solver.ts";
import { isRefinedTypeName, isSyntacticallyTrue } from "./solver.ts";
import {
  EvalError,
  Runtime,
  bool,
  canonical,
  evalContract,
  int,
  newCtx,
  pretty,
  str,
  valueToJson,
  type Val,
} from "./runtime.ts";

export type Tier1Options = {
  attempts: number;
  minAccepted: number;
  target: string;
};

export function tier1Options(seeds: number | null, fuzz: boolean, target = "ts"): Tier1Options {
  let attempts = seeds ?? 1000;
  if (fuzz) attempts *= 2;
  const minAccepted = Math.min(100, Math.max(1, Math.floor(attempts / 10)));
  return { attempts, minAccepted, target };
}

// Deterministic PRNG: mulberry32 seeded from sha256 of file+procedure+clause.
export function seedFor(file: string, proc: string, idx: number): number {
  const h = createHash("sha256").update(`${file}|${proc}|${idx}`).digest();
  return h.readUInt32LE(0);
}

function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function pick<T>(rng: () => number, xs: T[]): T {
  return xs[Math.floor(rng() * xs.length)];
}

function baseType(ty: TypeExpr, pkg: Package): TypeExpr {
  const ref = pkg.refines.find((r) => r.name === ty.name);
  return ref ? baseType(ref.base, pkg) : ty;
}

function genValue(
  ty0: TypeExpr,
  rng: () => number,
  pkg: Package,
  depth = 0,
): Val {
  const ty = baseType(ty0, pkg);
  if (depth > 4) return int(0);
  const name = ty.name;
  const unsigned = /^U/.test(name);
  if (
    [
      "U8",
      "U16",
      "U32",
      "U64",
      "U128",
      "I8",
      "I16",
      "I32",
      "I64",
      "I128",
      "Int",
      "Z",
      "Nat",
    ].includes(name)
  ) {
    const edges = unsigned
      ? [0, 1, 2, 3, 5, 10, 20, 255]
      : [-10, -5, -1, 0, 1, 2, 3, 5, 10, 255];
    if (rng() < 0.55) return int(pick(rng, edges));
    const v = Math.floor(rng() * 21) - 10;
    return int(unsigned ? Math.abs(v) : v);
  }
  if (name === "Bool") return bool(rng() < 0.5);
  if (["Utf8", "Ascii", "Str"].includes(name)) {
    return str(pick(rng, ["", "a", "ab", "abc", "hello"]));
  }
  if (name === "Option") {
    if (rng() < 0.25 || ty.args.length === 0) {
      return { k: "variant", type: "Option", variant: "None", payload: [] };
    }
    return {
      k: "variant",
      type: "Option",
      variant: "Some",
      payload: [genValue(ty.args[0], rng, pkg, depth + 1)],
    };
  }
  if (name === "Result") {
    const inner = ty.args[0] ?? { name: "I64", args: [] };
    const errTy = ty.args[1] ?? { name: "I64", args: [] };
    const okv = rng() < 0.6;
    return {
      k: "variant",
      type: "Result",
      variant: okv ? "Ok" : "Err",
      payload: [genValue(okv ? inner : errTy, rng, pkg, depth + 1)],
    };
  }
  if (name === "List" || (ty.args.length === 1 && name === "Set")) {
    const inner = ty.args[0] ?? { name: "I64", args: [] };
    const n = rng() < 0.25 ? 0 : Math.floor(rng() * 3) + 1;
    const items: Val[] = [];
    for (let i = 0; i < n; i++) items.push(genValue(inner, rng, pkg, depth + 1));
    return { k: "list", items };
  }
  const st = pkg.structs.find((s) => s.name === name);
  if (st) {
    const fields: Record<string, Val> = {};
    for (const f of st.fields) fields[f.name] = genValue(f.ty, rng, pkg, depth + 1);
    return { k: "struct", type: name, fields };
  }
  const en = pkg.enums.find((e) => e.name === name);
  if (en && en.variants.length > 0) {
    const v = pick(rng, en.variants);
    return {
      k: "variant",
      type: name,
      variant: v.name,
      payload: v.payload.map((p) => genValue(p, rng, pkg, depth + 1)),
    };
  }
  return int(0);
}

function simpleShrink(v: Val, ty0: TypeExpr, pkg: Package): Val[] {
  const ty = baseType(ty0, pkg);
  switch (v.k) {
    case "int": {
      const out: Val[] = [];
      if (v.v !== 0) out.push(int(0));
      if (v.v !== 1 && v.v !== -1) {
        const half = Math.trunc(v.v / 2);
        if (half !== v.v) out.push(int(half));
      }
      if (Math.abs(v.v) > 1) out.push(int(v.v > 0 ? v.v - 1 : v.v + 1));
      return out;
    }
    case "bool":
      return v.v ? [bool(false)] : [];
    case "str": {
      if (v.v.length === 0) return [];
      const out = [str("")];
      if (v.v.length > 1) out.push(str(v.v.slice(0, -1)));
      return out;
    }
    case "list": {
      const out: Val[] = [];
      if (v.items.length > 0) {
        out.push({ k: "list", items: [] });
        out.push({ k: "list", items: v.items.slice(0, -1) });
        for (let i = 0; i < v.items.length; i++) {
          const inner = ty.args[0] ?? { name: "I64", args: [] };
          for (const s of simpleShrink(v.items[i], inner, pkg)) {
            out.push({ k: "list", items: v.items.map((x, j) => (j === i ? s : x)) });
          }
        }
      }
      return out;
    }
    case "struct": {
      const st = pkg.structs.find((s) => s.name === v.type);
      if (!st) return [];
      const out: Val[] = [];
      for (const f of st.fields) {
        const cur = v.fields[f.name];
        if (cur === undefined) continue;
        for (const s of simpleShrink(cur, f.ty, pkg)) {
          const fields = { ...v.fields, [f.name]: s };
          out.push({ k: "struct", type: v.type, fields });
        }
      }
      return out;
    }
    case "variant": {
      const out: Val[] = [];
      if (v.type === "Option" && v.variant === "Some") {
        out.push({ k: "variant", type: "Option", variant: "None", payload: [] });
      }
      for (let i = 0; i < v.payload.length; i++) {
        for (const s of simpleShrink(v.payload[i], ty.args[i] ?? { name: "I64", args: [] }, pkg)) {
          const payload = v.payload.map((x, j) => (j === i ? s : x));
          out.push({ k: "variant", type: v.type, variant: v.variant, payload });
        }
      }
      return out;
    }
    default:
      return [];
  }
}

type RunResult = { ok: boolean; requiresOk: boolean; error?: string };

function runCase(
  rt: Runtime,
  fn: FnDecl,
  args: Val[],
): RunResult {
  const ctx = newCtx();
  const bindings: Record<string, Val> = {};
  fn.params.forEach((p, i) => (bindings[p.name] = args[i]));
  try {
    // Refined/invariant parameter values must satisfy their predicates.
    for (const p of fn.params) {
      const ref = rt.refines.get(p.ty.name);
      if (!ref) continue;
      const refBind: Record<string, Val> = { self: bindings[p.name] };
      if (!evalContract(ref.predicate, refBind, rt, ctx)) {
        return { ok: true, requiresOk: false };
      }
    }
    const pre = fn.clauses.filter((c) => c.kind === "requires" || c.kind === "assume");
    for (const c of pre) {
      if (!evalContract(c.e, bindings, rt, ctx)) return { ok: true, requiresOk: false };
    }
    let out: Val;
    try {
      out = rt.callFn(fn.name, args, ctx);
    } catch (e) {
      return { ok: false, requiresOk: true, error: e instanceof Error ? e.message : String(e) };
    }
    const bindings2 = { ...bindings, out };
    for (const c of fn.clauses) {
      if (c.kind !== "ensures") continue;
      if (!evalContract(c.e, bindings2, rt, ctx)) return { ok: false, requiresOk: true };
    }
    return { ok: true, requiresOk: true };
  } catch (e) {
    return {
      ok: false,
      requiresOk: true,
      error: e instanceof EvalError ? e.message : String(e),
    };
  }
}

function shrink(
  rt: Runtime,
  fn: FnDecl,
  args: Val[],
  pkg: Package,
): Val[] {
  let best = args.map((x) => x);
  for (let round = 0; round < 50; round++) {
    let improved = false;
    for (let i = 0; i < best.length; i++) {
      const ty = fn.params[i].ty;
      for (const cand of simpleShrink(best[i], ty, pkg)) {
        const trial = best.map((x, j) => (j === i ? cand : x));
        const r = runCase(rt, fn, trial);
        if (r.requiresOk && !r.ok) {
          best = trial;
          improved = true;
          break;
        }
      }
      if (improved) break;
    }
    if (!improved) break;
  }
  return best;
}

export type Tier1Outcome = {
  obligations: Obligation[];
  witnesses: Record<string, Record<string, Val>>;
};

export function verifyContracts(
  pkg: Package,
  rt: Runtime,
  file: string,
  opts: Tier1Options,
): Tier1Outcome {
  const out: Obligation[] = [];
  const witnesses: Record<string, Record<string, Val>> = {};

  for (const fn of pkg.functions) {
    if (fn.ghost) continue;
    const ensures = fn.clauses.filter((c) => c.kind === "ensures");
    const requires = fn.clauses.filter((c) => c.kind === "requires");
    if (ensures.length === 0 && requires.length === 0) continue;
    const qual = `${pkg.name}.${fn.name}`;
    // Skip generic-ish functions (none in spike parser) and refined param
    // boundary errors are handled by SMT level.
    const assumes = fn.clauses.filter((c) => c.kind === "assume");
    const assumptionList = assumes.map((_, i) => ({ file, line: fn.line + i }));
    const markAssumed = (st: Obligation["status"]): Obligation["status"] =>
      assumptionList.length > 0 && (st === "tested" || st === "proven") ? "assumed" : st;
    const seed = seedFor(file, qual, 0);
    const rng = mulberry32(seed);
    let accepted = 0;
    let attemptsDone = 0;
    let failed = false;
    let shrunk: Val[] | null = null;
    let firstAccepted: Val[] | null = null;
    for (let i = 0; i < opts.attempts; i++) {
      attemptsDone++;
      const args = fn.params.map((p) => genValue(p.ty, rng, pkg));
      const r = runCase(rt, fn, args);
      if (!r.requiresOk) continue;
      accepted++;
      if (!firstAccepted) firstAccepted = args;
      if (!r.ok) {
        failed = true;
        shrunk = shrink(rt, fn, args, pkg);
        break;
      }
    }
    const baseTarget = {
      target: opts.target,
      seed,
      attempts: attemptsDone,
      accepted,
      min_accepted: opts.minAccepted,
    };
    let status: Obligation["status"];
    let reason: string | null = null;
    if (failed && shrunk) {
      status = "failed";
    } else if (accepted === 0) {
      status = "failed";
      reason = "no_accepted_samples";
    } else if (accepted < opts.minAccepted) {
      status = "unknown";
      reason = "under-sampled";
    } else {
      status = "tested";
    }
    const shrunkJson = shrunk
      ? Object.fromEntries(
          fn.params.map((p, i) => [p.name, valueToJson(shrunk![i])]),
        )
      : undefined;
    const targetEntry: Record<string, unknown> = {
      ...baseTarget,
      status,
    };
    if (shrunkJson) targetEntry.shrunk_input = shrunkJson;
    // Requires obligations report sampling/vacuity, not ensures failures.
    const reqStatus: Obligation["status"] =
      accepted === 0 && !failed
        ? "failed"
        : accepted === 0 && failed
          ? "failed"
          : accepted < opts.minAccepted
            ? "unknown"
            : "tested";
    const reqReason =
      accepted === 0
        ? "no_accepted_samples"
        : accepted < opts.minAccepted
          ? "under-sampled"
          : null;
    requires.forEach((_, idx) => {
      const st = markAssumed(reqStatus);
      out.push({
        id: `${qual}#requires[${idx}]`,
        procedure: qual,
        kind: "requires",
        file,
        line: fn.line,
        status: st,
        trivially_satisfied: false,
        assumptions: assumptionList,
        reason: reqReason,
        targets: [{ ...baseTarget, status: st }],
      });
    });
    ensures.forEach((clause, idx) => {
      const st = markAssumed(status);
      const entry = { ...targetEntry, status: st };
      out.push({
        id: `${qual}#ensures[${idx}]`,
        procedure: qual,
        kind: "ensures",
        file,
        line: fn.line,
        status: st,
        trivially_satisfied: isSyntacticallyTrue(clause.e),
        counterexample: shrunkJson,
        assumptions: assumptionList,
        reason,
        targets: [entry],
      });
    });
    if (firstAccepted && fn.api) {
      const w: Record<string, Val> = {};
      fn.params.forEach((p, i) => {
        w[p.name] = firstAccepted![i];
      });
      witnesses[qual] = w;
    }
  }
  return { obligations: out, witnesses };
}

export { canonical, pretty };
