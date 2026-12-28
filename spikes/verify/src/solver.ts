// Tier 3 (symbolic execution + built-in linear verifier) and shared formula
// utilities used by Tier 4 refinements. No external solver is required for the
// spike; `--solver z3` is accepted by the CLI only when a z3 binary exists.

import type { Expr, FnDecl, Package, Stmt, TypeExpr } from "./lang.ts";
import type { CallCtx, Runtime } from "./runtime.ts";
import { EvalError, evalExpr, newCtx, pretty, snake, unit, valueToJson } from "./runtime.ts";

export class Unknown extends Error {
  reason: string;
  constructor(reason: string) {
    super(reason);
    this.reason = reason;
    this.name = "Unknown";
  }
}

// ---------- exact fractions ----------

function gcd(a: bigint, b: bigint): bigint {
  a = a < 0n ? -a : a;
  b = b < 0n ? -b : b;
  while (b) {
    const t = a % b;
    a = b;
    b = t;
  }
  return a || 1n;
}

export class Frac {
  n: bigint;
  d: bigint;
  constructor(n: bigint, d: bigint = 1n) {
    if (d === 0n) throw new Error("zero denominator");
    if (d < 0n) {
      n = -n;
      d = -d;
    }
    const g = gcd(n, d);
    this.n = n / g;
    this.d = d / g;
  }
  static from(x: number | bigint | Frac): Frac {
    if (x instanceof Frac) return x;
    if (typeof x === "bigint") return new Frac(x);
    if (!Number.isInteger(x)) return new Frac(BigInt(Math.round(x * 1e6)), 1000000n);
    return new Frac(BigInt(x));
  }
  add(o: Frac): Frac {
    return new Frac(this.n * o.d + o.n * this.d, this.d * o.d);
  }
  sub(o: Frac): Frac {
    return new Frac(this.n * o.d - o.n * this.d, this.d * o.d);
  }
  mul(o: Frac): Frac {
    return new Frac(this.n * o.n, this.d * o.d);
  }
  div(o: Frac): Frac {
    if (o.n === 0n) throw new Error("division by zero");
    return new Frac(this.n * o.d, this.d * o.n);
  }
  neg(): Frac {
    return new Frac(-this.n, this.d);
  }
  sign(): number {
    return this.n === 0n ? 0 : this.n > 0n ? 1 : -1;
  }
  isZero(): boolean {
    return this.n === 0n;
  }
  eq(o: Frac): boolean {
    return this.n === o.n && this.d === o.d;
  }
  toNumber(): number {
    return Number(this.n) / Number(this.d);
  }
  toString(): string {
    return this.d === 1n ? String(this.n) : `${this.n}/${this.d}`;
  }
}

export const F0 = new Frac(0n);

// ---------- linear expressions ----------

export type Lin = { c: Frac; t: Map<string, Frac> };

export function linNum(n: number): Lin {
  return { c: Frac.from(n), t: new Map() };
}

export function linVar(name: string): Lin {
  const t = new Map<string, Frac>();
  t.set(name, Frac.from(1));
  return { c: F0, t };
}

export function linConst(x: Lin): FrcOrNull {
  return x.t.size === 0 ? x.c : null;
}
type FrcOrNull = Frac | null;

function clean(l: Lin): Lin {
  for (const [k, v] of [...l.t.entries()]) if (v.isZero()) l.t.delete(k);
  if (l.t.size === 0) l.c = l.c;
  return l;
}

export function linAdd(a: Lin, b: Lin): Lin {
  const t = new Map(a.t);
  for (const [k, v] of b.t) t.set(k, (t.get(k) ?? F0).add(v));
  return clean({ c: a.c.add(b.c), t });
}

export function linSub(a: Lin, b: Lin): Lin {
  return linAdd(a, { c: b.c.neg(), t: new Map([...b.t].map(([k, v]) => [k, v.neg()])) });
}

export function linNeg(a: Lin): Lin {
  return { c: a.c.neg(), t: new Map([...a.t].map(([k, v]) => [k, v.neg()])) };
}

export function linScale(a: Lin, k: Frac): Lin {
  const t = new Map<string, Frac>();
  for (const [name, v] of a.t) t.set(name, v.mul(k));
  return clean({ c: a.c.mul(k), t });
}

// ---------- formulas ----------

export type F =
  | { k: "const"; v: boolean }
  | { k: "cmp"; op: string; l: Lin; r: Lin }
  | { k: "and"; xs: F[] }
  | { k: "or"; xs: F[] }
  | { k: "not"; f: F };

export function fConst(v: boolean): F {
  return { k: "const", v };
}

export function fAnd(xs: F[]): F {
  const flat: F[] = [];
  for (const x of xs) {
    if (x.k === "const") {
      if (!x.v) return fConst(false);
      continue;
    }
    if (x.k === "and") flat.push(...x.xs);
    else flat.push(x);
  }
  if (flat.length === 0) return fConst(true);
  if (flat.length === 1) return flat[0];
  return { k: "and", xs: flat };
}

export function fOr(xs: F[]): F {
  const flat: F[] = [];
  for (const x of xs) {
    if (x.k === "const") {
      if (x.v) return fConst(true);
      continue;
    }
    if (x.k === "or") flat.push(...x.xs);
    else flat.push(x);
  }
  if (flat.length === 0) return fConst(false);
  if (flat.length === 1) return flat[0];
  return { k: "or", xs: flat };
}

export function fNot(f: F): F {
  return { k: "not", f };
}

export function mkCmp(op: string, l: Lin, r: Lin): F {
  const d = linSub(l, r);
  if (d.t.size === 0) {
    const c = d.c.sign();
    let v: boolean;
    switch (op) {
      case "==":
        v = c === 0;
        break;
      case "!=":
        v = c !== 0;
        break;
      case "<":
        v = c < 0;
        break;
      case "<=":
        v = c <= 0;
        break;
      case ">":
        v = c > 0;
        break;
      case ">=":
        v = c >= 0;
        break;
      default:
        throw new Unknown("nonlinear");
    }
    return fConst(v);
  }
  return { k: "cmp", op, l, r };
}

// ---------- symbolic values and execution ----------

export type SV =
  | { k: "num"; lin: Lin }
  | { k: "bool"; f: F }
  | { k: "struct"; type: string; fields: Record<string, SV> };

function svBool(f: F): SV {
  return { k: "bool", f };
}
function svNum(lin: Lin): SV {
  return { k: "num", lin };
}

type Outcome = {
  conds: F[];
  env: Map<string, SV>;
  last: SV | null;
  done: boolean;
  ret: SV | null;
};

type SymCtx = {
  pkg: Package;
  fns: Map<string, FnDecl>;
  structs: Map<string, { fields: { name: string; ty: TypeExpr }[] }>;
  stack: string[];
  inlining: number;
  loopCount: number;
  vcs: VC[];
};

export type VC = {
  kind: string;
  clauseIndex?: number;
  line?: number;
  conds: F[];
  post: F;
  idSuffix?: string;
};

function collectModified(stmts: Stmt[], out: Set<string>): void {
  for (const s of stmts) {
    switch (s.k) {
      case "assign":
        out.add(s.name);
        break;
      case "let":
        if (s.mutable) out.add(s.name);
        break;
      case "if":
        collectModified(s.then, out);
        if (s.els) collectModified(s.els, out);
        break;
      case "while":
        collectModified(s.body, out);
        break;
    }
  }
}

function exprBoolToF(e: Expr, env: Map<string, SV>, ctx: SymCtx): F {
  const sv = evalSym(e, env, ctx);
  if (sv.k !== "bool") throw new Unknown("non_bool_condition");
  return sv.f;
}

function evalSym(e: Expr, env: Map<string, SV>, ctx: SymCtx): SV {
  switch (e.k) {
    case "num":
      return svNum(linNum(e.v));
    case "bool":
      return svBool(fConst(e.v));
    case "str":
      throw new Unknown("unsupported: string");
    case "path": {
      if (e.parts.length === 1) {
        const v = env.get(e.parts[0]);
        if (!v) throw new Unknown(`unbound:${e.parts[0]}`);
        return v;
      }
      let cur = env.get(e.parts[0]);
      if (!cur) throw new Unknown(`unbound:${e.parts[0]}`);
      for (let i = 1; i < e.parts.length; i++) {
        if (cur.k !== "struct") throw new Unknown("non_struct_field");
        const f = cur.fields[e.parts[i]];
        if (!f) throw new Unknown(`unknown_field:${e.parts[i]}`);
        cur = f;
      }
      return cur;
    }
    case "un": {
      const v = evalSym(e.e, env, ctx);
      if (e.op === "-") {
        if (v.k !== "num") throw new Unknown("unary_-_on_non_num");
        return svNum(linNeg(v.lin));
      }
      if (e.op === "!") {
        if (v.k !== "bool") throw new Unknown("bang_on_non_bool");
        return svBool(fNot(v.f));
      }
      throw new Unknown(`unary:${e.op}`);
    }
    case "bin": {
      if (e.op === "&&" || e.op === "||") {
        const l = evalSym(e.l, env, ctx);
        const r = evalSym(e.r, env, ctx);
        if (l.k !== "bool" || r.k !== "bool") throw new Unknown("logic_on_non_bool");
        return svBool(e.op === "&&" ? fAnd([l.f, r.f]) : fOr([l.f, r.f]));
      }
      const l = evalSym(e.l, env, ctx);
      const r = evalSym(e.r, env, ctx);
      if (["==", "!=", "<", "<=", ">", ">="].includes(e.op)) {
        if (l.k === "num" && r.k === "num") {
          return svBool(mkCmp(e.op, l.lin, r.lin));
        }
        throw new Unknown("comparison_on_non_num");
      }
      if (l.k !== "num" || r.k !== "num") throw new Unknown("arith_on_non_num");
      switch (e.op) {
        case "+":
          return svNum(linAdd(l.lin, r.lin));
        case "-":
          return svNum(linSub(l.lin, r.lin));
        case "*": {
          const lc = linConst(l.lin);
          const rc = linConst(r.lin);
          if (lc) return svNum(linScale(r.lin, lc));
          if (rc) return svNum(linScale(l.lin, rc));
          throw new Unknown("nonlinear");
        }
        case "/": {
          const lc = linConst(l.lin);
          const rc = linConst(r.lin);
          if (lc && rc) {
            if (rc.isZero()) throw new Unknown("division_by_zero");
            return svNum(linNum(Math.trunc(lc.toNumber() / rc.toNumber())));
          }
          if (!rc) throw new Unknown("nonlinear");
          if (rc.isZero()) throw new Unknown("division_by_zero");
          // Symbolic truncating division is only linear when every coefficient
          // and the constant are exactly divisible by the constant divisor.
          const scaled = linScale(l.lin, Frac.from(1).div(rc));
          const integral =
            scaled.c.d === 1n &&
            [...scaled.t.values()].every((v) => v.d === 1n);
          if (!integral) throw new Unknown("division");
          return svNum(scaled);
        }
        case "%": {
          const lc = linConst(l.lin);
          const rc = linConst(r.lin);
          if (lc && rc) {
            if (rc.isZero()) throw new Unknown("division_by_zero");
            return svNum(linNum(lc.toNumber() % rc.toNumber()));
          }
          throw new Unknown("rem");
        }
      }
      throw new Unknown(`binop:${e.op}`);
    }
    case "call": {
      if (e.callee.k !== "path") throw new Unknown("call_of_non_path");
      const parts = e.callee.parts;
      if (parts.length === 1) {
        const name = parts[0];
        if (ctx.structs.has(name)) {
          const fields: Record<string, SV> = {};
          for (const a of e.args) {
            if (a.name === null) throw new Unknown("positional_struct");
            fields[a.name] = evalSym(a.e, env, ctx);
          }
          return { k: "struct", type: name, fields };
        }
        const fn = ctx.fns.get(name);
        if (!fn) throw new Unknown(`unknown_fn:${name}`);
        const args = e.args.map((a) => evalSym(a.e, env, ctx));
        return inlineCall(fn, args, ctx);
      }
      throw new Unknown("qualified_call");
    }
    case "list":
    case "record":
    case "lambda":
    case "if":
      throw new Unknown("unsupported_spec_expr");
  }
}

function inlineCall(fn: FnDecl, args: SV[], ctx: SymCtx): SV {
  if (ctx.stack.includes(fn.name)) throw new Unknown("recursion");
  if (ctx.inlining <= 0) throw new Unknown("inlining");
  ctx.inlining--;
  if (fn.params.length !== args.length) throw new Unknown("arity");
  const fenv = new Map<string, SV>();
  fn.params.forEach((p, i) => fenv.set(p.name, args[i]));
  const pre: F[] = fn.clauses
    .filter((c) => c.kind === "requires")
    .map((c) => exprBoolToF(c.e, fenv, ctx));
  ctx.stack.push(fn.name);
  try {
    const outs = execBlock(fn.body, pre, fenv, ctx);
    const res = finishOutcomes(outs);
    if (res.length !== 1) throw new Unknown("inlining");
    return res[0].val;
  } finally {
    ctx.inlining++;
    ctx.stack.pop();
  }
}

function finishOutcomes(outs: Outcome[]): { conds: F[]; val: SV }[] {
  const res: { conds: F[]; val: SV }[] = [];
  for (const o of outs) {
    if (o.done) {
      if (o.ret) res.push({ conds: o.conds, val: o.ret });
    } else if (o.last) {
      res.push({ conds: o.conds, val: o.last });
    }
  }
  return res;
}

function execBlock(
  stmts: Stmt[],
  conds: F[],
  env: Map<string, SV>,
  ctx: SymCtx,
): Outcome[] {
  let outs: Outcome[] = [
    { conds: [...conds], env: new Map(env), last: null, done: false, ret: null },
  ];
  for (const s of stmts) {
    const next: Outcome[] = [];
    for (const o of outs) {
      if (o.done) {
        next.push(o);
        continue;
      }
      next.push(...execStmt(s, o, ctx));
    }
    outs = next;
  }
  return outs;
}

function execStmt(s: Stmt, o: Outcome, ctx: SymCtx): Outcome[] {
  switch (s.k) {
    case "let": {
      const v = evalSym(s.e, o.env, ctx);
      const env = new Map(o.env);
      env.set(s.name, v);
      return [{ ...o, env, last: v }];
    }
    case "assign": {
      const v = evalSym(s.e, o.env, ctx);
      const env = new Map(o.env);
      env.set(s.name, v);
      return [{ ...o, env, last: v }];
    }
    case "expr": {
      const v = evalSym(s.e, o.env, ctx);
      return [{ ...o, last: v }];
    }
    case "assume": {
      const f = exprBoolToF(s.e, o.env, ctx);
      return [{ ...o, conds: [...o.conds, f] }];
    }
    case "return": {
      const v = s.e ? evalSym(s.e, o.env, ctx) : svNum(linNum(0));
      return [{ ...o, done: true, ret: v, last: v }];
    }
    case "if": {
      const cond = exprBoolToF(s.cond, o.env, ctx);
      const thenOuts = execBlock(s.then, [...o.conds, cond], new Map(o.env), ctx);
      let elseOuts: Outcome[];
      if (s.els) {
        elseOuts = execBlock(s.els, [...o.conds, fNot(cond)], new Map(o.env), ctx);
      } else {
        elseOuts = [
          { ...o, conds: [...o.conds, fNot(cond)], env: new Map(o.env), last: null },
        ];
      }
      return [...thenOuts, ...elseOuts];
    }
    case "while": {
      if (!s.invariant) throw new Unknown("loop");
      const inv = exprBoolToF(s.invariant, o.env, ctx);
      const cond = exprBoolToF(s.cond, o.env, ctx);
      const loopOrd = ++ctx.loopCount;
      const loopLine = s.line;
      const entry: VC = {
        kind: "loop_entry",
        conds: o.conds,
        post: inv,
        idSuffix: `#loop[${loopLine}].entry`,
      };
      ctx.vcs.push(entry);
      // Havoc variables modified in the loop body, keeping others.
      const modified = new Set<string>();
      collectModified(s.body, modified);
      const envH = new Map(o.env);
      for (const name of modified) {
        if (envH.has(name)) {
          envH.set(name, svNum(linVar(`__loop_${loopLine}_${loopOrd}_${name}`)));
        }
      }
      const invH = exprBoolToF(s.invariant, envH, ctx);
      const condH = exprBoolToF(s.cond, envH, ctx);
      // Preservation VC: assume invariant and condition, execute body, prove invariant.
      const bodyOuts = execBlock(
        s.body,
        [...o.conds, invH, condH],
        new Map(envH),
        ctx,
      );
      const returnOuts: Outcome[] = [];
      for (const bo of bodyOuts) {
        const invAfter = exprBoolToF(s.invariant, bo.env, ctx);
        ctx.vcs.push({
          kind: "loop_preserve",
          conds: bo.conds,
          post: invAfter,
          idSuffix: `#loop[${loopLine}].preserve`,
        });
        if (bo.done) returnOuts.push(bo);
      }
      // Exit path: havoc state, assume invariant and not condition. The exit
      // obligation records that the invariant is the fact available on exit.
      const exit: Outcome = {
        conds: [...o.conds, invH, fNot(condH)],
        env: envH,
        last: null,
        done: false,
        ret: null,
      };
      ctx.vcs.push({
        kind: "loop_exit",
        conds: exit.conds,
        post: invH,
        idSuffix: `#loop[${loopLine}].exit`,
      });
      return [exit, ...returnOuts];
    }
  }
}

// ---------- DNF / Fourier-Motzkin ----------

type Constraint = { coeffs: Map<string, Frac>; rhs: Frac };

class TooComplex extends Error {}

function nnf(f: F, neg = false): F {
  switch (f.k) {
    case "const":
      return fConst(neg ? !f.v : f.v);
    case "not":
      return nnf(f.f, !neg);
    case "and":
      return neg ? fOr(f.xs.map((x) => nnf(x, true))) : fAnd(f.xs.map((x) => nnf(x, false)));
    case "or":
      return neg ? fAnd(f.xs.map((x) => nnf(x, true))) : fOr(f.xs.map((x) => nnf(x, false)));
    case "cmp": {
      const op = neg ? NEG_OP[f.op] : f.op;
      return mkCmp(op, f.l, f.r);
    }
  }
}

const NEG_OP: Record<string, string> = {
  "==": "!=",
  "!=": "==",
  "<": ">=",
  "<=": ">",
  ">": "<=",
  ">=": "<",
};

// Constraint from Lin <= 0.
function toConstraint(l: Lin): Constraint {
  return { coeffs: new Map(l.t), rhs: l.c.neg() };
}

function cmpToDnf(op: string, l: Lin, r: Lin): Constraint[][] {
  const d = linSub(l, r);
  switch (op) {
    case "<=":
      return [[toConstraint(d)]];
    case "<":
      // integer: d < 0  <=> d <= -1 <=> d + 1 <= 0
      return [[toConstraint(linAdd(d, linNum(1)))]];
    case ">":
      // d > 0 <=> -d + 1 <= 0
      return [[toConstraint(linAdd(linNeg(d), linNum(1)))]];
    case ">=":
      return [[toConstraint(linNeg(d))]];
    case "==":
      return [[toConstraint(d), toConstraint(linNeg(d))]];
    case "!=": {
      // d != 0 <=> d <= -1 or d >= 1
      const a = toConstraint(linAdd(d, linNum(1)));
      const b = toConstraint(linAdd(linNeg(d), linNum(1)));
      return [[a], [b]];
    }
    default:
      throw new Unknown(`op:${op}`);
  }
}

function dnf(f: F): Constraint[][] {
  switch (f.k) {
    case "const":
      return f.v ? [[]] : [];
    case "not":
      return dnf(nnf(f));
    case "cmp":
      return cmpToDnf(f.op, f.l, f.r);
    case "or": {
      const out: Constraint[][] = [];
      for (const x of f.xs) {
        out.push(...dnf(x));
        if (out.length > 256) throw new TooComplex();
      }
      return out;
    }
    case "and": {
      let terms: Constraint[][] = [[]];
      for (const x of f.xs) {
        const dx = dnf(x);
        const nt: Constraint[][] = [];
        for (const a of terms) {
          for (const b of dx) {
            nt.push([...a, ...b]);
            if (nt.length > 256) throw new TooComplex();
          }
        }
        terms = nt;
      }
      return terms;
    }
  }
}

function prune(cs: Constraint[]): Constraint[] | "unsat" {
  const out: Constraint[] = [];
  for (const c of cs) {
    if (c.coeffs.size === 0) {
      if (c.rhs.sign() < 0) return "unsat";
      continue;
    }
    out.push(c);
  }
  return out;
}

function fmUnsat(cs0: Constraint[]): boolean | "too_complex" {
  const first = prune(cs0);
  if (first === "unsat") return true;
  let cs: Constraint[] = first;
  if (cs.length > 400) return "too_complex";
  // Repeat elimination until no variables remain.
  let guard = 0;
  while (cs.some((c) => c.coeffs.size > 0)) {
    if (++guard > 64) return "too_complex";
    // pick first variable present
    const varName = cs.find((c) => c.coeffs.size > 0)!.coeffs.keys().next().value as string;
    const pos: { c: Constraint; a: Frac }[] = [];
    const neg: { c: Constraint; a: Frac }[] = [];
    const rest: Constraint[] = [];
    for (const c of cs) {
      const a = c.coeffs.get(varName);
      if (!a || a.isZero()) {
        rest.push(c);
      } else if (a.sign() > 0) {
        pos.push({ c, a });
      } else {
        neg.push({ c, a });
      }
    }
    const others = rest.map((c) => {
      const coeffs = new Map(c.coeffs);
      coeffs.delete(varName);
      return { coeffs, rhs: c.rhs };
    });
    const combined: Constraint[] = [...others];
    for (const p of pos) {
      for (const n of neg) {
        const ca = p.a;
        const cb = n.a.neg();
        // p.a>0, n.a<0. Multiply p by (-n.a) and n by p.a, add.
        const coeffs = new Map<string, Frac>();
        for (const [k, v] of p.c.coeffs) {
          if (k === varName) continue;
          coeffs.set(k, v.mul(cb));
        }
        for (const [k, v] of n.c.coeffs) {
          if (k === varName) continue;
          coeffs.set(k, (coeffs.get(k) ?? F0).add(v.mul(ca)));
        }
        const rhs = p.c.rhs.mul(cb).add(n.c.rhs.mul(ca));
        combined.push({ coeffs, rhs });
        if (combined.length > 400) return "too_complex";
      }
    }
    const next = prune(combined);
    if (next === "unsat") return true;
    cs = next;
  }
  return false;
}

function evalConstraint(c: Constraint, asn: Map<string, number>): boolean {
  let lhs = 0;
  for (const [k, v] of c.coeffs) lhs += v.toNumber() * (asn.get(k) ?? 0);
  return lhs <= c.rhs.toNumber() + 1e-9;
}

function findAssignment(cs: Constraint[], vars: string[]): Map<string, number> | null {
  // Exhaustive small domain, then deterministic pseudo-random probes.
  const dom = [-8, -5, -3, -2, -1, 0, 1, 2, 3, 5, 8];
  const n = vars.length;
  let limit = 30000;
  if (n === 0) {
    return cs.every((c) => evalConstraint(c, new Map())) ? new Map() : null;
  }
  const idx = new Array(n).fill(0);
  const asn = new Map<string, number>();
  while (limit-- > 0) {
    let ok = true;
    for (let i = 0; i < n; i++) {
      asn.set(vars[i], dom[idx[i]]);
    }
    for (const c of cs) {
      if (!evalConstraint(c, asn)) {
        ok = false;
        break;
      }
    }
    if (ok) return new Map(asn);
    let i = 0;
    while (i < n) {
      idx[i]++;
      if (idx[i] < dom.length) break;
      idx[i] = 0;
      i++;
    }
    if (i === n) break;
  }
  let seed = 12345;
  const rnd = () => {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    return seed;
  };
  const asn2 = new Map<string, number>();
  for (let t = 0; t < 2000; t++) {
    for (const v of vars) asn2.set(v, (rnd() % 41) - 20);
    if (cs.every((c) => evalConstraint(c, asn2))) return new Map(asn2);
  }
  return null;
}

export type VCResult =
  | { valid: true }
  | { valid: false; counterexample: Record<string, string> }
  | { valid: "unknown"; reason: string };

export function checkVC(conds: F[], post: F): VCResult {
  try {
    const formula = fAnd([...conds, fNot(post)]);
    const terms = dnf(nnf(formula));
    let sawComplete = true;
    for (const term of terms) {
      const r = prune(term);
      if (r === "unsat") continue;
      const unsat = fmUnsat(r);
      if (unsat === "too_complex") {
        sawComplete = false;
        continue;
      }
      if (unsat === true) continue;
      // Satisfiable over rationals; find an integer counterexample.
      const vars = new Set<string>();
      for (const c of r) for (const k of c.coeffs.keys()) vars.add(k);
      const vlist = [...vars].sort();
      const asn = findAssignment(r, vlist);
      if (asn) {
        const cex: Record<string, string> = {};
        for (const [k, v] of asn) cex[k] = String(v);
        return { valid: false, counterexample: cex };
      }
      sawComplete = false;
    }
    if (sawComplete) return { valid: true };
    return { valid: "unknown", reason: "solver-incomplete" };
  } catch (e) {
    if (e instanceof TooComplex) return { valid: "unknown", reason: "solver-complexity" };
    if (e instanceof Unknown) return { valid: "unknown", reason: e.reason };
    return { valid: "unknown", reason: "solver-error" };
  }
}

// Is `formula` satisfiable? Returns a concrete integer model when found.
export function checkSat(formula: F): { sat: boolean | "unknown"; model?: Record<string, string> } {
  try {
    const terms = dnf(nnf(formula));
    let unknown = false;
    for (const term of terms) {
      const r = prune(term);
      if (r === "unsat") continue;
      const unsat = fmUnsat(r);
      if (unsat === "too_complex") {
        unknown = true;
        continue;
      }
      if (unsat === true) continue;
      const vars = new Set<string>();
      for (const c of r) for (const k of c.coeffs.keys()) vars.add(k);
      const vlist = [...vars].sort();
      const asn = findAssignment(r, vlist);
      if (asn) {
        const model: Record<string, string> = {};
        for (const [k, v] of asn) model[k] = String(v);
        return { sat: true, model };
      }
      unknown = true;
    }
    if (unknown) return { sat: "unknown" };
    return { sat: false };
  } catch (e) {
    return { sat: "unknown" };
  }
}

// ---------- function verification (Tier 3 + Tier 4 refinement returns) ----------

export type Obligation = {
  id: string;
  procedure: string;
  kind: string;
  file?: string;
  line?: number;
  status: "proven" | "tested" | "failed" | "unknown" | "assumed";
  trivially_satisfied: boolean;
  counterexample?: unknown;
  assumptions: { file: string; line: number }[];
  reason: string | null;
  target?: string;
  targets?: unknown[];
  shrunk_input?: unknown;
  witness_input?: unknown;
  called_procedures?: string[];
  model_only?: boolean;
  [k: string]: unknown;
};

export class Verifier {
  pkg: Package;
  file: string;
  runtime: Runtime;

  constructor(pkg: Package, file: string, runtime: Runtime) {
    this.pkg = pkg;
    this.file = file;
    this.runtime = runtime;
  }

  private symCtx(): SymCtx {
    return {
      pkg: this.pkg,
      fns: new Map(this.pkg.functions.map((f) => [f.name, f])),
      structs: new Map(this.pkg.structs.map((s) => [s.name, s])),
      stack: [],
      inlining: 50,
      loopCount: 0,
      vcs: [],
    };
  }

  verifySmtProcedure(fn: FnDecl): Obligation[] {
    const qual = `${this.pkg.name}.${fn.name}`;
    const obs: Obligation[] = [];
    const requires = fn.clauses.filter((c) => c.kind === "requires");
    const ensures = fn.clauses.filter((c) => c.kind === "ensures");
    const assumes = fn.clauses.filter((c) => c.kind === "assume");
    const assumptionList = assumes.map((_, i) => ({ file: this.file, line: fn.line + i }));
    const mark = (status: Obligation["status"]): Obligation["status"] =>
      assumes.length > 0 && (status === "proven" || status === "tested") ? "assumed" : status;

    // requires: every clause must be satisfiable (vacuity check).
    const ctx0 = this.symCtx();
    const paramEnv = new Map<string, SV>();
    fn.params.forEach((p) => paramEnv.set(p.name, svNum(linVar(p.name))));
    let paramPre: F[] = [];
    let assumePre: F[] = [];
    let preReason: string | null = null;
    try {
      for (const p of fn.params) {
        const ref = this.pkg.refines.find((r) => r.name === p.ty.name);
        if (ref) {
          const envRef = new Map(paramEnv);
          envRef.set("self", paramEnv.get(p.name)!);
          paramPre.push(exprBoolToF(ref.predicate, envRef, ctx0));
        }
      }
      assumePre = assumes.map((c) => exprBoolToF(c.e, paramEnv, ctx0));
    } catch (e) {
      preReason = e instanceof Unknown ? e.reason : "precondition";
    }
    if (preReason) {
      const reason = `unknown: ${preReason}`;
      requires.forEach((_, idx) => {
        obs.push({
          id: `${qual}#requires[${idx}]`,
          procedure: qual,
          kind: "requires",
          file: this.file,
          line: fn.line,
          status: mark("unknown"),
          trivially_satisfied: false,
          assumptions: assumptionList,
          reason,
        });
      });
      ensures.forEach((_, idx) => {
        obs.push({
          id: `${qual}#ensures[${idx}]`,
          procedure: qual,
          kind: "ensures",
          file: this.file,
          line: fn.line,
          status: mark("unknown"),
          trivially_satisfied: false,
          assumptions: assumptionList,
          reason,
        });
      });
      if (fn.ret && isRefinedTypeName(fn.ret, this.pkg)) {
        obs.push({
          id: `${qual}#refine[ret]`,
          procedure: qual,
          kind: "refine",
          file: this.file,
          line: fn.line,
          status: mark("unknown"),
          trivially_satisfied: false,
          assumptions: assumptionList,
          reason,
        });
      }
      return obs;
    }
    requires.forEach((c, idx) => {
      const id = `${qual}#requires[${idx}]`;
      try {
        const f = exprBoolToF(c.e, paramEnv, ctx0);
        const sat = checkSat(
          fAnd([...paramPre, ...assumePre, ...requires.map((r) => exprBoolToF(r.e, paramEnv, ctx0))]),
        );
        if (sat.sat === false) {
          obs.push({
            id,
            procedure: qual,
            kind: "requires",
            file: this.file,
            line: fn.line,
            status: mark("failed"),
            trivially_satisfied: false,
            counterexample: null,
            assumptions: assumptionList,
            reason: "unsatisfiable_requires",
          });
        } else if (sat.sat === "unknown") {
          obs.push({
            id,
            procedure: qual,
            kind: "requires",
            file: this.file,
            line: fn.line,
            status: mark("unknown"),
            trivially_satisfied: false,
            assumptions: assumptionList,
            reason: "solver-incomplete",
          });
        } else {
          obs.push({
            id,
            procedure: qual,
            kind: "requires",
            file: this.file,
            line: fn.line,
            status: mark("proven"),
            trivially_satisfied: false,
            assumptions: assumptionList,
            reason: null,
          });
        }
      } catch (e) {
        obs.push(unknownOb("requires", e, id, qual, this.file, fn.line, mark, assumptionList));
      }
    });

    // Body symbolic execution.
    let outcomes: { conds: F[]; val: SV }[] = [];
    let ctx: SymCtx | null = null;
    try {
      ctx = this.symCtx();
      const env = new Map<string, SV>();
      fn.params.forEach((p) => env.set(p.name, svNum(linVar(p.name))));
      const pre = [
        ...paramPre,
        ...assumePre,
        ...requires.map((r) => exprBoolToF(r.e, env, ctx)),
      ];
      const outs = execBlock(fn.body, pre, env, ctx);
      outcomes = finishOutcomes(outs);
    } catch (e) {
      const reason = e instanceof Unknown ? e.reason : "analysis_error";
      const status = reason === "recursion" ? "unknown" : "unknown";
      for (let i = 0; i < ensures.length; i++) {
        obs.push({
          id: `${qual}#ensures[${i}]`,
          procedure: qual,
          kind: "ensures",
          file: this.file,
          line: fn.line,
          status: mark(status),
          trivially_satisfied: false,
          assumptions: assumptionList,
          reason: `unknown: ${reason}`,
        });
      }
      if (fn.ret && isRefinedTypeName(fn.ret, this.pkg)) {
        obs.push({
          id: `${qual}#refine[ret]`,
          procedure: qual,
          kind: "refine",
          file: this.file,
          line: fn.line,
          status: mark("unknown"),
          trivially_satisfied: false,
          assumptions: assumptionList,
          reason: `unknown: ${reason}`,
        });
      }
      return obs;
    }

    ensures.forEach((c, idx) => {
      const id = `${qual}#ensures[${idx}]`;
      let allValid = true;
      let anyFailed: Record<string, string> | null = null;
      let anyUnknown = false;
      const trivial = isSyntacticallyTrue(c.e);
      for (const out of outcomes) {
        try {
          const env = new Map<string, SV>();
          // Recover outcome env? finishOutcomes dropped env; re-run minimal by
          // keeping env in finishOutcomes below. Here out only has conds+val;
          // params are represented in conds formulas, and ensures uses params
          // plus out; we re-evaluate with param env.
          // We need env for params; saved in ctx? Use fresh param linVars.
          fn.params.forEach((p) => env.set(p.name, svNum(linVar(p.name))));
          env.set("out", out.val);
          const post = exprBoolToF(c.e, env, ctx);
          const r = checkVC(out.conds, post);
          if (r.valid === false) {
            allValid = false;
            if (!anyFailed) anyFailed = r.counterexample;
          } else if (r.valid === "unknown") {
            anyUnknown = true;
          }
        } catch (e) {
          anyUnknown = true;
        }
      }
      if (allValid && !anyUnknown && outcomes.length > 0) {
        obs.push({
          id,
          procedure: qual,
          kind: "ensures",
          file: this.file,
          line: fn.line,
          status: mark("proven"),
          trivially_satisfied: trivial,
          assumptions: assumptionList,
          reason: null,
        });
      } else if (anyFailed) {
        obs.push({
          id,
          procedure: qual,
          kind: "ensures",
          file: this.file,
          line: fn.line,
          status: mark("failed"),
          trivially_satisfied: false,
          counterexample: anyFailed,
          assumptions: assumptionList,
          reason: null,
        });
      } else {
        obs.push({
          id,
          procedure: qual,
          kind: "ensures",
          file: this.file,
          line: fn.line,
          status: mark("unknown"),
          trivially_satisfied: false,
          assumptions: assumptionList,
          reason: "solver-incomplete",
        });
      }
    });

    // Loop obligations collected by symbolic execution.
    if (ctx) {
      // Group VCs by idSuffix.
      const groups = new Map<string, VC[]>();
      for (const vc of ctx.vcs) {
        const suffix = vc.idSuffix ?? "#loop";
        if (!groups.has(suffix)) groups.set(suffix, []);
        groups.get(suffix)!.push(vc);
      }
      for (const [suffix, vcs] of groups) {
        const id = `${qual}${suffix}`;
        let failed: Record<string, string> | null = null;
        let unknown = false;
        for (const vc of vcs) {
          const r = checkVC(vc.conds, vc.post);
          if (r.valid === false) failed = r.counterexample;
          else if (r.valid === "unknown") unknown = true;
        }
        obs.push({
          id,
          procedure: qual,
          kind: vcs[0].kind,
          file: this.file,
          line: fn.line,
          status: failed ? mark("failed") : unknown ? mark("unknown") : mark("proven"),
          trivially_satisfied: false,
          counterexample: failed ?? undefined,
          assumptions: assumptionList,
          reason: failed ? null : unknown ? "solver-incomplete" : null,
        });
      }
    }

    // Tier 4: refined return type construction obligation.
    if (fn.ret && isRefinedTypeName(fn.ret, this.pkg)) {
      const refName = fn.ret.name;
      const ref = this.pkg.refines.find((r) => r.name === refName)!;
      const id = `${qual}#refine[ret]`;
      if (outcomes.length === 0) {
        obs.push({
          id,
          procedure: qual,
          kind: "refine",
          file: this.file,
          line: fn.line,
          status: mark("unknown"),
          trivially_satisfied: false,
          assumptions: assumptionList,
          reason: "no_return_path",
        });
      } else {
      let allValid = true;
      let failed: Record<string, string> | null = null;
      let unknown = false;
      for (const out of outcomes) {
        try {
          const env = new Map<string, SV>();
          fn.params.forEach((p) => env.set(p.name, svNum(linVar(p.name))));
          env.set("self", out.val);
          const post = exprBoolToF(ref.predicate, env, ctx);
          const r = checkVC(out.conds, post);
          if (r.valid === false) {
            allValid = false;
            if (!failed) failed = r.counterexample;
          } else if (r.valid === "unknown") unknown = true;
        } catch {
          unknown = true;
        }
      }
      obs.push({
        id,
        procedure: qual,
        kind: "refine",
        file: this.file,
        line: fn.line,
        status: failed ? mark("failed") : unknown || !allValid ? mark("unknown") : mark("proven"),
        trivially_satisfied: false,
        counterexample: failed ?? undefined,
        assumptions: assumptionList,
        reason: failed ? null : unknown ? "solver-incomplete" : null,
      });
      }
    }

    return obs;
  }

  verifyAllSmts(): Obligation[] {
    const out: Obligation[] = [];
    // Refined parameter rejection on api boundary (Tier 4/§4).
    for (const fn of this.pkg.functions) {
      if (!fn.api) continue;
      for (const p of fn.params) {
        if (containsRefinedOrInvariant(p.ty, this.pkg, new Set())) {
          out.push({
            id: `${this.pkg.name}.${fn.name}#param[${p.name}]`,
            procedure: `${this.pkg.name}.${fn.name}`,
            kind: "refine",
            file: this.file,
            line: fn.line,
            status: "failed",
            trivially_satisfied: false,
            assumptions: [],
            reason: "refined_param_rejected",
          });
        }
      }
    }
    for (const fn of this.pkg.functions) {
      if (fn.ghost) continue;
      const hasSpec =
        fn.clauses.length > 0 ||
        (fn.ret !== null && isRefinedTypeName(fn.ret, this.pkg)) ||
        fn.params.some((p) => containsRefinedOrInvariant(p.ty, this.pkg, new Set()));
      if (!hasSpec) continue;
      out.push(...this.verifySmtProcedure(fn));
    }
    return out;
  }
}

function unknownOb(
  kind: string,
  e: unknown,
  id: string,
  procedure: string,
  file: string,
  line: number,
  mark: (s: Obligation["status"]) => Obligation["status"],
  assumptions: { file: string; line: number }[],
): Obligation {
  const reason = e instanceof Unknown ? `unknown: ${e.reason}` : "unknown: solver-error";
  return {
    id,
    procedure,
    kind,
    file,
    line,
    status: mark("unknown"),
    trivially_satisfied: false,
    assumptions,
    reason,
  };
}

export function isSyntacticallyTrue(e: Expr): boolean {
  return e.k === "bool" && e.v === true;
}

export function isRefinedTypeName(ty: TypeExpr, pkg: Package): boolean {
  if (ty.name === "Option" || ty.name === "Result" || ty.args?.length) return false;
  return pkg.refines.some((r) => r.name === ty.name);
}

export function containsRefinedOrInvariant(
  ty: TypeExpr,
  pkg: Package,
  seen: Set<string>,
): boolean {
  if (pkg.refines.some((r) => r.name === ty.name)) return true;
  const st = pkg.structs.find((s) => s.name === ty.name);
  if (st) {
    if (st.invariant) return true;
    if (seen.has(ty.name)) return false;
    seen.add(ty.name);
    return st.fields.some((f) => containsRefinedOrInvariant(f.ty, pkg, seen));
  }
  const en = pkg.enums.find((e) => e.name === ty.name);
  if (en) {
    if (en.invariant) return true;
    if (seen.has(ty.name)) return false;
    seen.add(ty.name);
    return en.variants.some((v) => v.payload.some((p) => containsRefinedOrInvariant(p, pkg, seen)));
  }
  return ty.args.some((a) => containsRefinedOrInvariant(a, pkg, seen));
}

// unused helpers kept local; silence TS unused warnings for imports.
void EvalError;
void newCtx;
void pretty;
void unit;
void valueToJson;
void evalExpr;
void snake;
