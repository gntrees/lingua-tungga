// Tier 2: explicit-state model checking with shortest action traces.
import type { ModelDecl, Package } from "./lang.ts";
import type { Obligation } from "./solver.ts";
import {
  EvalError,
  Runtime,
  callLambda,
  canonical,
  evalExpr,
  newCtx,
  pretty,
  valueToJson,
  type Val,
} from "./runtime.ts";
import { Env } from "./runtime.ts";

function hasFn(v: Val): boolean {
  switch (v.k) {
    case "fn":
      return true;
    case "list":
      return v.items.some(hasFn);
    case "struct":
      return Object.values(v.fields).some(hasFn);
    case "variant":
      return v.payload.some(hasFn);
    default:
      return false;
  }
}

export function verifyModel(
  pkg: Package,
  rt: Runtime,
  model: ModelDecl,
  file: string,
): Obligation {
  const qual = `${pkg.name}.${model.name}`;
  const id = `${qual}#model`;
  const maxStates = model.maxStates ?? 100000;
  const maxDepth = model.maxDepth;
  const base = {
    id,
    procedure: qual,
    kind: "model",
    file,
    line: model.line,
    trivially_satisfied: false,
    assumptions: [] as { file: string; line: number }[],
  };
  try {
    const env = new Env();
    const ctx = newCtx(200000);
    rt.collecting = true;
    rt.called.clear();
    const initVal = evalExpr(model.init, env, rt, ctx);
    if (initVal.k !== "list") {
      return {
        ...base,
        status: "unknown",
        reason: "model_error",
        called_procedures: [],
        model_only: true,
      };
    }
    const actionsFn = evalExpr(model.actions, env, rt, ctx);
    const stepFn = evalExpr(model.step, env, rt, ctx);
    const checkFn = evalExpr(model.check, env, rt, ctx);
    if (actionsFn.k !== "fn" || stepFn.k !== "fn" || checkFn.k !== "fn") {
      return {
        ...base,
        status: "unknown",
        reason: "model_error",
        called_procedures: [],
        model_only: true,
      };
    }
    type Node = { state: Val; trace: Val[]; depth: number };
    const queue: Node[] = [];
    const visited = new Set<string>();
    for (const s of initVal.items) {
      if (hasFn(s)) throw new EvalError("model state cannot contain a procedure");
      const key = canonical(s);
      if (!visited.has(key)) {
        visited.add(key);
        queue.push({ state: s, trace: [], depth: 0 });
      }
    }
    let head = 0;
    let limitReason: string | null = null;
    while (head < queue.length) {
      const node = queue[head++];
      const cctx = newCtx(50000);
      const chk = callLambda(checkFn, [node.state], rt, cctx);
      if (chk.k !== "bool") throw new EvalError("model check must return Bool");
      if (!chk.v) {
        rt.collecting = false;
        const called = [...rt.called].sort();
        return {
          ...base,
          status: "failed",
          counterexample: {
            trace: node.trace.map(pretty),
            state: valueToJson(node.state),
            violated_check: `${qual}_check`,
          },
          called_procedures: called,
          model_only: called.length === 0,
          reason: null,
        };
      }
      const actx = newCtx(50000);
      const acts = callLambda(actionsFn, [node.state], rt, actx);
      if (acts.k !== "list") throw new EvalError("model actions must return List");
      if (maxDepth !== null && node.depth >= maxDepth && acts.items.length > 0) {
        limitReason = "limit: max_depth";
        break;
      }
      for (const a of acts.items) {
        const sctx = newCtx(50000);
        const nxt = callLambda(stepFn, [node.state, a], rt, sctx);
        if (nxt.k !== "variant" || nxt.type !== "Option") {
          throw new EvalError("model step must return Option<State>");
        }
        let nextState: Val | null = null;
        if (nxt.variant === "None") nextState = null;
        else if (nxt.variant === "Some") nextState = nxt.payload[0] ?? null;
        else throw new EvalError("model step must return Option<State>");
        if (nextState === null) continue;
        if (hasFn(nextState)) throw new EvalError("model state cannot contain a procedure");
        const key = canonical(nextState);
        if (visited.has(key)) continue;
        if (visited.size >= maxStates) {
          limitReason = "limit: max_states";
          break;
        }
        visited.add(key);
        queue.push({ state: nextState, trace: [...node.trace, a], depth: node.depth + 1 });
      }
      if (limitReason) break;
    }
    rt.collecting = false;
    const called = [...rt.called].sort();
    return {
      ...base,
      status: limitReason ? "unknown" : "proven",
      reason: limitReason,
      called_procedures: called,
      model_only: called.length === 0,
    };
  } catch (e) {
    rt.collecting = false;
    const called = [...rt.called].sort();
    const msg = e instanceof Error ? e.message : String(e);
    const fuel =
      msg.includes("fuel exhausted") ||
      msg.includes("step limit") ||
      msg.includes("depth exceeded");
    return {
      ...base,
      status: "unknown",
      reason: fuel ? "unknown: fuel" : "model_error",
      called_procedures: called,
      model_only: called.length === 0,
    };
  }
}
