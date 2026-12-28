import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { parseProgram } from "../src/lang.ts";
import { Runtime, int, some, none, evalExpr, newCtx, Env } from "../src/runtime.ts";
import { tier1Options } from "../src/property.ts";

const ROOT = resolve(import.meta.dirname, "..");
const CLI = join(ROOT, "src/cli.ts");

function runCli(args: string[]): { status: number; stdout: string; stderr: string } {
  const r = spawnSync(process.execPath, [CLI, ...args], {
    cwd: ROOT,
    encoding: "utf8",
  });
  return { status: r.status ?? 1, stdout: r.stdout ?? "", stderr: r.stderr ?? "" };
}

test("Tier 1: witnessed pass, shrinking failure, no-accepted failure", () => {
  const r = runCli([
    "--json",
    "--level",
    "contracts",
    "--seeds",
    "200",
    "examples/contracts.lt",
  ]);
  assert.equal(r.status, 1);
  const receipt = JSON.parse(r.stdout);
  const byId = new Map(receipt.obligations.map((o: any) => [o.id, o]));
  assert.equal(byId.get("contracts.clamp#ensures[0]").status, "tested");
  assert.equal(byId.get("contracts.clamp#ensures[1]").status, "tested");
  assert.equal(byId.get("contracts.clamp#ensures[2]").status, "tested");
  assert.deepEqual(byId.get("contracts.clamp#ensures[0]").targets[0].target, "ts");
  assert.ok(receipt.witness_input["contracts.clamp"].hi);

  const broken = byId.get("contracts.broken_clamp#ensures[0]");
  assert.equal(broken.status, "failed");
  assert.ok(broken.counterexample);
  assert.ok(Number(broken.targets[0].shrunk_input.lo) >= 1);

  const bad = byId.get("contracts.bad_requires#ensures[0]");
  assert.equal(bad.status, "failed");
  assert.equal(bad.reason, "no_accepted_samples");
  assert.equal(bad.targets[0].accepted, 0);
});

test("Tier 1: deterministic seed and accepted-count formula", () => {
  const a = runCli(["--json", "--level", "contracts", "--seeds", "50", "examples/contracts.lt"]);
  const b = runCli(["--json", "--level", "contracts", "--seeds", "50", "examples/contracts.lt"]);
  const ra = JSON.parse(a.stdout);
  const rb = JSON.parse(b.stdout);
  assert.deepEqual(ra.obligations, rb.obligations);
  const opts = tier1Options(50, false, "ts");
  assert.equal(opts.attempts, 50);
  assert.equal(opts.minAccepted, 5);
  const fuzz = tier1Options(50, true, "ts");
  assert.equal(fuzz.attempts, 100);
  assert.equal(fuzz.minAccepted, 10);
});

test("Tier 2: model checker shortest trace, model-only label, real calls", () => {
  const r = runCli(["--json", "--level", "model", "examples/models.lt"]);
  assert.equal(r.status, 1);
  const receipt = JSON.parse(r.stdout);
  const byId = new Map(receipt.obligations.map((o: any) => [o.id, o]));
  const unsafe: any = byId.get("models.unsafe_airlock#model");
  assert.equal(unsafe.status, "failed");
  assert.deepEqual(unsafe.counterexample.trace, ["Action.Inner", "Action.Outer"]);
  assert.equal(unsafe.counterexample.state.inner, "Door.Open");
  assert.equal(unsafe.counterexample.state.outer, "Door.Open");
  assert.equal(unsafe.model_only, false);
  assert.ok(unsafe.called_procedures.includes("models.step_inner"));
  assert.ok(unsafe.called_procedures.includes("models.step_outer"));

  const safe: any = byId.get("models.safe_airlock#model");
  assert.equal(safe.status, "proven");
  assert.equal(safe.model_only, false);

  const pure: any = byId.get("models.pure_model#model");
  assert.equal(pure.status, "proven");
  assert.equal(pure.model_only, true);
  assert.deepEqual(pure.called_procedures, []);
});

test("Tier 3: SMT proves contracts, reports counterexample, loop invariants", () => {
  const r = runCli([
    "--json",
    "--level",
    "smt",
    "--solver",
    "builtin",
    "examples/contracts.lt",
  ]);
  assert.equal(r.status, 1);
  const receipt = JSON.parse(r.stdout);
  assert.equal(receipt.solver.name, "builtin-linear");
  const byId = new Map(receipt.obligations.map((o: any) => [o.id, o]));
  assert.equal(byId.get("contracts.clamp#ensures[0]").status, "proven");
  assert.equal(byId.get("contracts.clamp#ensures[1]").status, "proven");
  assert.equal(byId.get("contracts.clamp#ensures[2]").status, "proven");
  const broken: any = byId.get("contracts.broken_clamp#ensures[0]");
  assert.equal(broken.status, "failed");
  assert.ok(Number(broken.counterexample.lo) > Number(broken.counterexample.x));
  const badReq: any = byId.get("contracts.bad_requires#requires[0]");
  assert.equal(badReq.status, "failed");
  assert.equal(badReq.reason, "unsatisfiable_requires");
  assert.equal(byId.get("contracts.count_down#loop[1].entry").status, "proven");
  assert.equal(byId.get("contracts.count_down#loop[1].preserve").status, "proven");
  assert.equal(byId.get("contracts.count_down#ensures[0]").status, "proven");
});

test("Tier 3: unknown recursion/loop and solver requirement", () => {
  const r = runCli([
    "--json",
    "--level",
    "smt",
    "--solver",
    "builtin",
    "examples/unknowns.lt",
  ]);
  const receipt = JSON.parse(r.stdout);
  const byId = new Map(receipt.obligations.map((o: any) => [o.id, o]));
  assert.equal(byId.get("unknowns.rec_sum#ensures[0]").status, "unknown");
  assert.equal(byId.get("unknowns.rec_sum#ensures[0]").reason, "unknown: recursion");
  assert.equal(byId.get("unknowns.no_invariant#ensures[0]").status, "unknown");
  assert.equal(byId.get("unknowns.no_invariant#ensures[0]").reason, "unknown: loop");

  const noSolver = runCli(["--level", "smt", "examples/contracts.lt"]);
  assert.equal(noSolver.status, 2);
  assert.match(noSolver.stderr, /solver/);
});

test("Tier 4: refinement return proof, counterexample, api parameter rejection", () => {
  const r = runCli([
    "--json",
    "--level",
    "smt",
    "--solver",
    "builtin",
    "examples/refine.lt",
  ]);
  assert.equal(r.status, 1);
  const receipt = JSON.parse(r.stdout);
  const byId = new Map(receipt.obligations.map((o: any) => [o.id, o]));
  assert.equal(byId.get("refine_demo.mk_month#refine[ret]").status, "proven");
  const bad: any = byId.get("refine_demo.bad_month#refine[ret]");
  assert.equal(bad.status, "failed");
  assert.ok(bad.counterexample.n !== undefined);
  const param: any = byId.get("refine_demo.consume_month#param[m]");
  assert.equal(param.status, "failed");
  assert.equal(param.reason, "refined_param_rejected");

  // Generated runtime check_<type> constructor.
  const src = `
    pkg_demo :: package {
      export Month :: refine U8 where self >= 1 && self <= 12
      export api check_ok :: (n: I64) -> Option<Month> { check_month(n) }
    }`;
  const pkg = parseProgram(src);
  const rt = new Runtime(pkg);
  const fn = pkg.functions[0];
  assert.equal(fn.name, "check_ok");
  const ctx = newCtx();
  const yes = rt.callFn("check_ok", [int(5)], ctx);
  const no = rt.callFn("check_ok", [int(0)], ctx);
  assert.equal(JSON.stringify(yes), JSON.stringify(some(int(5))));
  assert.equal(JSON.stringify(no), JSON.stringify(none));
});

test("CLI: strict/allow-unproven handling, emit-tests, exit codes", () => {
  const both = runCli(["--strict", "--allow-unproven", "examples/contracts.lt"]);
  assert.equal(both.status, 2);

  const strict = runCli([
    "--strict",
    "--level",
    "smt",
    "--solver",
    "builtin",
    "examples/unknowns.lt",
  ]);
  // unknowns are private? they are api/export => unknown promoted to error.
  assert.equal(strict.status, 1);

  const allow = runCli([
    "--allow-unproven",
    "--level",
    "smt",
    "--solver",
    "builtin",
    "examples/contracts.lt",
  ]);
  assert.equal(allow.status, 0);

  const dir = mkdtempSync(join(tmpdir(), "verify-emit-"));
  const emit = runCli(["--emit-tests", "-t", "ts", "--out", dir, "examples/refine.lt"]);
  assert.equal(emit.status, 0);
  assert.ok(existsSync(join(dir, "verify_refine_lt.test.ts")));
  const run = spawnSync(process.execPath, ["--test", join(dir, "verify_refine_lt.test.ts")], {
    encoding: "utf8",
  });
  assert.equal(run.status, 0, run.stderr + run.stdout);
});
