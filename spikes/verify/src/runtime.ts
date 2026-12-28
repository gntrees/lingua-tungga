// Values and deterministic interpreter for the verification core.
export type Val =
  | { k: "int"; v: number }
  | { k: "bool"; v: boolean }
  | { k: "str"; v: string }
  | { k: "unit" }
  | { k: "list"; items: Val[] }
  | { k: "struct"; type: string; fields: Record<string, Val> }
  | { k: "variant"; type: string; variant: string; payload: Val[] }
  | { k: "fn"; params: string[]; body: Expr | Stmt[]; env: Env };

import type { Expr, FnDecl, Package, Stmt } from "./lang.ts";

export const int = (v: number): Val => ({ k: "int", v });
export const bool = (v: boolean): Val => ({ k: "bool", v });
export const str = (v: string): Val => ({ k: "str", v });
export const unit: Val = { k: "unit" };
export const some = (v: Val): Val => ({
  k: "variant",
  type: "Option",
  variant: "Some",
  payload: [v],
});
export const none: Val = {
  k: "variant",
  type: "Option",
  variant: "None",
  payload: [],
};
export const ok = (v: Val): Val => ({
  k: "variant",
  type: "Result",
  variant: "Ok",
  payload: [v],
});
export const err = (v: Val): Val => ({
  k: "variant",
  type: "Result",
  variant: "Err",
  payload: [v],
});

export function pretty(v: Val): string {
  switch (v.k) {
    case "int":
      return String(v.v);
    case "bool":
      return String(v.v);
    case "str":
      return JSON.stringify(v.v);
    case "unit":
      return "()";
    case "list":
      return "[" + v.items.map(pretty).join(", ") + "]";
    case "struct":
      return (
        v.type +
        "(" +
        Object.entries(v.fields)
          .map(([k, x]) => `${k}: ${pretty(x)}`)
          .join(", ") +
        ")"
      );
    case "variant":
      return (
        v.type +
        "." +
        v.variant +
        (v.payload.length ? "(" + v.payload.map(pretty).join(", ") + ")" : "")
      );
    case "fn":
      return "<fn>";
  }
}

export function canonical(v: Val): string {
  switch (v.k) {
    case "int":
      return `i:${v.v}`;
    case "bool":
      return `b:${v.v}`;
    case "str":
      return `s:${JSON.stringify(v.v)}`;
    case "unit":
      return "u";
    case "list":
      return `[${v.items.map(canonical).join(",")}]`;
    case "struct":
      return `{${v.type}:${Object.entries(v.fields)
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([k, x]) => `${k}=${canonical(x)}`)
        .join(",")}}`;
    case "variant":
      return `${v.type}.${v.variant}(${v.payload.map(canonical).join(",")})`;
    case "fn":
      return "<fn>";
  }
}

export function valEq(a: Val, b: Val): boolean {
  return canonical(a) === canonical(b);
}

export function valueToJson(v: Val): unknown {
  switch (v.k) {
    case "int":
      return String(v.v);
    case "bool":
      return v.v;
    case "str":
      return v.v;
    case "unit":
      return null;
    case "list":
      return v.items.map(valueToJson);
    case "struct": {
      const o: Record<string, unknown> = {};
      for (const [k, x] of Object.entries(v.fields)) o[k] = valueToJson(x);
      return o;
    }
    case "variant":
      if (v.type === "Option" && v.variant === "None") return null;
      if (v.type === "Option" && v.variant === "Some") return valueToJson(v.payload[0]);
      if (v.type === "Result" && v.variant === "Ok") return valueToJson(v.payload[0]);
      if (v.type === "Result" && v.variant === "Err") return { Err: valueToJson(v.payload[0]) };
      if (v.payload.length === 0) return `${v.type}.${v.variant}`;
      return { [v.variant]: v.payload.map(valueToJson) };
    case "fn":
      return "<fn>";
  }
}

type Binding = { v: Val; mutable: boolean };

export class Env {
  scopes: Map<string, Binding>[];
  constructor(parent?: Env) {
    this.scopes = parent ? parent.scopes.map((s) => new Map(s)) : [new Map()];
  }
  push(): void {
    this.scopes.push(new Map());
  }
  pop(): void {
    this.scopes.pop();
  }
  declare(name: string, v: Val, mutable: boolean): void {
    this.scopes[this.scopes.length - 1].set(name, { v, mutable });
  }
  has(name: string): boolean {
    for (let i = this.scopes.length - 1; i >= 0; i--) {
      if (this.scopes[i].has(name)) return true;
    }
    return false;
  }
  get(name: string): Val | undefined {
    for (let i = this.scopes.length - 1; i >= 0; i--) {
      const b = this.scopes[i].get(name);
      if (b) return b.v;
    }
    return undefined;
  }
  assign(name: string, v: Val): void {
    for (let i = this.scopes.length - 1; i >= 0; i--) {
      const b = this.scopes[i].get(name);
      if (b) {
        if (!b.mutable) throw new Error(`cannot assign to immutable local '${name}'`);
        b.v = v;
        return;
      }
    }
    throw new Error(`unknown local '${name}'`);
  }
}

export class EvalError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "EvalError";
  }
}

export type CallCtx = { fuel: number; depth: number; stack: string[] };

export function newCtx(fuel = 200000): CallCtx {
  return { fuel, depth: 0, stack: [] };
}

export class Runtime {
  pkg: Package;
  fns: Map<string, FnDecl>;
  structs: Map<string, { fields: { name: string; ty: any }[] }>;
  enums: Map<string, { variants: { name: string; payload: any[] }[] }>;
  refines: Map<string, { base: any; predicate: Expr }>;
  collecting = false;
  called: Set<string> = new Set();

  constructor(pkg: Package) {
    this.pkg = pkg;
    this.fns = new Map(pkg.functions.map((f) => [f.name, f]));
    this.structs = new Map(pkg.structs.map((s) => [s.name, s]));
    this.enums = new Map(pkg.enums.map((e) => [e.name, e]));
    this.refines = new Map(pkg.refines.map((r) => [r.name, r]));
  }

  callFn(name: string, args: Val[], ctx: CallCtx): Val {
    const fn = this.fns.get(name);
    if (!fn) throw new EvalError(`unknown function '${name}'`);
    if (!fn.ghost && this.collecting) this.called.add(`${this.pkg.name}.${name}`);
    if (ctx.stack.includes(name)) {
      if (ctx.depth > 64) throw new EvalError(`recursion depth exceeded in '${name}'`);
    }
    ctx.depth++;
    if (ctx.depth > 128) throw new EvalError("call depth exceeded");
    if (fn.params.length !== args.length) {
      throw new EvalError(
        `'${name}' expects ${fn.params.length} args, got ${args.length}`,
      );
    }
    const env = new Env();
    fn.params.forEach((p, i) => env.declare(p.name, args[i], false));
    ctx.stack.push(name);
    try {
      const r = evalStmts(fn.body, env, this, ctx);
      if (r.ret) return r.v;
      if (fn.ret && fn.ret.name !== "Unit") return r.v;
      return r.v;
    } finally {
      ctx.stack.pop();
      ctx.depth--;
    }
  }

  // Generated check_<type> constructor for refinements and invariant structs.
  checkRefined(typeName: string, args: Val[], ctx: CallCtx): Val {
    const ref = this.refines.get(typeName);
    if (!ref) throw new EvalError(`unknown refined type '${typeName}'`);
    if (args.length !== 1) throw new EvalError(`check_${snake(typeName)} takes 1 arg`);
    const env = new Env();
    env.declare("self", args[0], false);
    const okv = evalExpr(ref.predicate, env, this, ctx);
    if (okv.k !== "bool") throw new EvalError("refinement predicate is not Bool");
    return okv.v ? some(args[0]) : none;
  }
}

export function snake(name: string): string {
  return name
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/[^A-Za-z0-9]+/g, "_")
    .toLowerCase();
}

export function evalExpr(e: Expr, env: Env, rt: Runtime, ctx: CallCtx): Val {
  switch (e.k) {
    case "num":
      return int(e.v);
    case "bool":
      return bool(e.v);
    case "str":
      return str(e.v);
    case "list":
      return { k: "list", items: e.items.map((x) => evalExpr(x, env, rt, ctx)) };
    case "record": {
      const fields: Record<string, Val> = {};
      for (const [k, x] of e.fields) fields[k] = evalExpr(x, env, rt, ctx);
      return { k: "struct", type: "Record", fields };
    }
    case "path":
      return evalPath(e.parts, env, rt, ctx);
    case "lambda": {
      const envCopy = new Env(env);
      return { k: "fn", params: e.params, body: e.body, env: envCopy };
    }
    case "call":
      return evalCall(e, env, rt, ctx);
    case "un": {
      const v = evalExpr(e.e, env, rt, ctx);
      if (e.op === "!") {
        if (v.k !== "bool") throw new EvalError("! expects Bool");
        return bool(!v.v);
      }
      if (v.k !== "int") throw new EvalError("unary - expects Int");
      return int(-v.v);
    }
    case "bin":
      return evalBin(e, env, rt, ctx);
    case "if": {
      const c = evalExpr(e.cond, env, rt, ctx);
      if (c.k !== "bool") throw new EvalError("if condition is not Bool");
      if (c.v) return evalBlockValue(e.then, env, rt, ctx);
      if (e.els) return evalBlockValue(e.els, env, rt, ctx);
      return unit;
    }
  }
}

function evalPath(parts: string[], env: Env, rt: Runtime, ctx: CallCtx): Val {
  if (parts.length === 1) {
    const name = parts[0];
    const local = env.get(name);
    if (local !== undefined) return local;
    if (name === "None") return none;
    if (name === "true") return bool(true);
    if (name === "false") return bool(false);
    throw new EvalError(`unknown identifier '${name}'`);
  }
  const first = env.get(parts[0]);
  if (first !== undefined) {
    let cur = first;
    for (let i = 1; i < parts.length; i++) {
      if (cur.k === "struct") {
        const f = cur.fields[parts[i]];
        if (f === undefined) throw new EvalError(`no field '${parts[i]}' on ${cur.type}`);
        cur = f;
      } else {
        throw new EvalError(`cannot access .${parts[i]} on ${cur.k}`);
      }
    }
    return cur;
  }
  // Type.Variant path (Option.None, Door.Shut, ...)
  if (parts.length === 2) {
    const type = parts[0];
    const variant = parts[1];
    return { k: "variant", type, variant, payload: [] };
  }
  throw new EvalError(`unknown path '${parts.join(".")}'`);
}

function evalCall(e: Extract<Expr, { k: "call" }>, env: Env, rt: Runtime, ctx: CallCtx): Val {
  const callee = e.callee;
  const args = e.args.filter((a) => a.name === null).map((a) => evalExpr(a.e, env, rt, ctx));
  if (callee.k === "path") {
    // receiver method: base.final(...)
    if (callee.parts.length === 2 && env.has(callee.parts[0])) {
      const base = env.get(callee.parts[0])!;
      const method = callee.parts[1];
      if (method === "len" && args.length === 0) {
        if (base.k === "list") return int(base.items.length);
        if (base.k === "str") return int(base.v.length);
        throw new EvalError("len() expects List or Utf8");
      }
      throw new EvalError(`unknown method '${method}'`);
    }
    // qualified method chain: s.field.len()
    if (callee.parts.length > 2 && env.has(callee.parts[0])) {
      let cur = env.get(callee.parts[0])!;
      for (let i = 1; i < callee.parts.length - 1; i++) {
        if (cur.k !== "struct") throw new EvalError("bad receiver chain");
        cur = cur.fields[callee.parts[i]];
      }
      const method = callee.parts[callee.parts.length - 1];
      if (method === "len" && args.length === 0 && cur.k === "list") {
        return int(cur.items.length);
      }
      throw new EvalError(`unknown method '${method}'`);
    }
    const name = callee.parts.join(".");
    if (name === "Some" || name === "Ok" || name === "Err") {
      if (args.length !== 1) throw new EvalError(`${name} expects 1 arg`);
      return name === "Some" ? some(args[0]) : name === "Ok" ? ok(args[0]) : err(args[0]);
    }
    if (callee.parts.length === 2) {
      const type = callee.parts[0];
      const variant = callee.parts[1];
      if (rt.enums.has(type)) {
        return { k: "variant", type, variant, payload: args };
      }
      if (type === "Option") {
        return { k: "variant", type, variant, payload: args };
      }
      if (type === "Result") {
        return { k: "variant", type, variant, payload: args };
      }
    }
    if (callee.parts.length === 1) {
      const nm = callee.parts[0];
      const struct = rt.structs.get(nm);
      if (struct) {
        const fields: Record<string, Val> = {};
        for (const a of e.args) {
          if (a.name === null) throw new EvalError(`struct ${nm} needs named args`);
          fields[a.name] = evalExpr(a.e, env, rt, ctx);
        }
        for (const f of struct.fields) {
          if (!(f.name in fields)) throw new EvalError(`missing field '${f.name}' in ${nm}`);
        }
        return { k: "struct", type: nm, fields };
      }
      if (nm === "abs") {
        if (args.length !== 1 || args[0].k !== "int") throw new EvalError("abs expects Int");
        return int(Math.abs(args[0].v));
      }
      if (nm === "min" || nm === "max") {
        if (args.length !== 2 || args[0].k !== "int" || args[1].k !== "int") {
          throw new EvalError(`${nm} expects two Ints`);
        }
        return int(nm === "min" ? Math.min(args[0].v, args[1].v) : Math.max(args[0].v, args[1].v));
      }
      // Generated check_<type> refinement constructor
      for (const refName of rt.refines.keys()) {
        if (nm === `check_${snake(refName)}`) {
          return rt.checkRefined(refName, args, ctx);
        }
      }
      // Generated check_<type> constructor for invariant enums
      for (const [en, decl] of rt.enums.entries()) {
        if (nm === `check_${snake(en)}`) {
          if (args.length !== 1) throw new EvalError(`check_${snake(en)} arity mismatch`);
          const inv = rt.pkg.enums.find((e) => e.name === en)?.invariant;
          if (!inv) return some(args[0]);
          const env2 = new Env();
          env2.declare("self", args[0], false);
          const r = evalExpr(inv, env2, rt, ctx);
          if (r.k !== "bool") throw new EvalError("enum invariant is not Bool");
          return r.v ? some(args[0]) : none;
        }
      }
      // Generated check_<type> constructor for invariant structs
      for (const [sn, decl] of rt.structs.entries()) {
        if (nm === `check_${snake(sn)}`) {
          const fields: Record<string, Val> = {};
          decl.fields.forEach((f, i) => {
            if (i >= args.length) throw new EvalError(`check_${snake(sn)} arity mismatch`);
            fields[f.name] = args[i];
          });
          const sv: Val = { k: "struct", type: sn, fields };
          const inv = rt.pkg.structs.find((s) => s.name === sn)?.invariant;
          if (!inv) return some(sv);
          const env2 = new Env();
          for (const [k, v] of Object.entries(fields)) env2.declare(k, v, false);
          env2.declare("self", sv, false);
          const r = evalExpr(inv, env2, rt, ctx);
          if (r.k !== "bool") throw new EvalError("struct invariant is not Bool");
          return r.v ? some(sv) : none;
        }
      }
      return rt.callFn(nm, args, ctx);
    }
  }
  if (callee.k === "path" && callee.parts.length === 1) {
    // already handled above
  }
  const fnVal = evalExpr(callee, env, rt, ctx);
  if (fnVal.k !== "fn") throw new EvalError("callee is not callable");
  return callLambda(fnVal, args, rt, ctx);
}

export function callLambda(fn: Extract<Val, { k: "fn" }>, args: Val[], rt: Runtime, ctx: CallCtx): Val {
  if (args.length !== fn.params.length) {
    throw new EvalError(`lambda expects ${fn.params.length} args, got ${args.length}`);
  }
  const env = new Env(fn.env);
  fn.params.forEach((p, i) => env.declare(p, args[i], false));
  ctx.depth++;
  if (ctx.depth > 128) throw new EvalError("call depth exceeded");
  try {
    if (Array.isArray(fn.body)) {
      const r = evalStmts(fn.body, env, rt, ctx);
      return r.ret ? r.v : r.v;
    }
    return evalExpr(fn.body, env, rt, ctx);
  } finally {
    ctx.depth--;
  }
}

function evalBin(e: Extract<Expr, { k: "bin" }>, env: Env, rt: Runtime, ctx: CallCtx): Val {
  if (e.op === "&&") {
    const l = evalExpr(e.l, env, rt, ctx);
    if (l.k !== "bool") throw new EvalError("&& expects Bool");
    if (!l.v) return bool(false);
    const r = evalExpr(e.r, env, rt, ctx);
    if (r.k !== "bool") throw new EvalError("&& expects Bool");
    return r;
  }
  if (e.op === "||") {
    const l = evalExpr(e.l, env, rt, ctx);
    if (l.k !== "bool") throw new EvalError("|| expects Bool");
    if (l.v) return bool(true);
    const r = evalExpr(e.r, env, rt, ctx);
    if (r.k !== "bool") throw new EvalError("|| expects Bool");
    return r;
  }
  const l = evalExpr(e.l, env, rt, ctx);
  const r = evalExpr(e.r, env, rt, ctx);
  switch (e.op) {
    case "==":
      return bool(valEq(l, r));
    case "!=":
      return bool(!valEq(l, r));
    case "<":
    case "<=":
    case ">":
    case ">=": {
      if (l.k !== "int" || r.k !== "int") throw new EvalError("comparison expects Int");
      const ok =
        e.op === "<"
          ? l.v < r.v
          : e.op === "<="
            ? l.v <= r.v
            : e.op === ">"
              ? l.v > r.v
              : l.v >= r.v;
      return bool(ok);
    }
    case "+":
    case "-":
    case "*":
    case "/":
    case "%": {
      if (l.k === "str" && r.k === "str" && e.op === "+") return str(l.v + r.v);
      if (l.k !== "int" || r.k !== "int") throw new EvalError(`${e.op} expects Ints`);
      if ((e.op === "/" || e.op === "%") && r.v === 0) throw new EvalError("division by zero");
      switch (e.op) {
        case "+":
          return int(l.v + r.v);
        case "-":
          return int(l.v - r.v);
        case "*":
          return int(l.v * r.v);
        case "/":
          return int(Math.trunc(l.v / r.v));
        case "%":
          return int(l.v % r.v);
      }
      throw new EvalError("unreachable");
    }
  }
  throw new EvalError(`unknown operator ${e.op}`);
}

export function evalStmts(
  stmts: Stmt[],
  env: Env,
  rt: Runtime,
  ctx: CallCtx,
): { ret: boolean; v: Val } {
  let last: Val = unit;
  for (const s of stmts) {
    ctx.fuel--;
    if (ctx.fuel <= 0) throw new EvalError("fuel exhausted");
    switch (s.k) {
      case "let": {
        const v = evalExpr(s.e, env, rt, ctx);
        env.declare(s.name, v, s.mutable);
        last = v;
        break;
      }
      case "assign": {
        const v = evalExpr(s.e, env, rt, ctx);
        env.assign(s.name, v);
        last = v;
        break;
      }
      case "return": {
        const v = s.e ? evalExpr(s.e, env, rt, ctx) : unit;
        return { ret: true, v };
      }
      case "expr":
        last = evalExpr(s.e, env, rt, ctx);
        break;
      case "assume": {
        const v = evalExpr(s.e, env, rt, ctx);
        if (v.k !== "bool") throw new EvalError("assume expects Bool");
        break;
      }
      case "if": {
        const c = evalExpr(s.cond, env, rt, ctx);
        if (c.k !== "bool") throw new EvalError("if condition is not Bool");
        if (c.v) {
          env.push();
          const r = evalStmts(s.then, env, rt, ctx);
          env.pop();
          if (r.ret) return r;
          last = r.v;
        } else if (s.els) {
          env.push();
          const r = evalStmts(s.els, env, rt, ctx);
          env.pop();
          if (r.ret) return r;
          last = r.v;
        }
        break;
      }
      case "while": {
        let steps = 0;
        for (;;) {
          const c = evalExpr(s.cond, env, rt, ctx);
          if (c.k !== "bool") throw new EvalError("while condition is not Bool");
          if (!c.v) break;
          if (++steps > 100000) throw new EvalError("loop step limit exceeded");
          env.push();
          const r = evalStmts(s.body, env, rt, ctx);
          env.pop();
          if (r.ret) return r;
        }
        last = unit;
        break;
      }
    }
  }
  return { ret: false, v: last };
}

export function evalBlockValue(
  stmts: Stmt[],
  env: Env,
  rt: Runtime,
  ctx: CallCtx,
): Val {
  env.push();
  try {
    return evalStmts(stmts, env, rt, ctx).v;
  } finally {
    env.pop();
  }
}

export function evalContract(
  e: Expr,
  bindings: Record<string, Val>,
  rt: Runtime,
  ctx: CallCtx,
): boolean {
  const env = new Env();
  for (const [k, v] of Object.entries(bindings)) env.declare(k, v, false);
  const r = evalExpr(e, env, rt, ctx);
  if (r.k !== "bool") throw new EvalError("contract clause is not Bool");
  return r.v;
}
