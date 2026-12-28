import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, existsSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { parseProgram } from "../src/lang.ts";
import { Runtime, int, some, none, newCtx } from "../src/runtime.ts";
import { tier1Options, verifyContracts } from "../src/property.ts";
import { Verifier } from "../src/solver.ts";

const ROOT = resolve(import.meta.dirname, "..");
const CLI = join(ROOT, "src/cli.ts");

function runCli(args: string[]): { status: number; stdout: string; stderr: string } {
  const r = spawnSync(process.execPath, [CLI, ...args], {
    cwd: ROOT,
    encoding: "utf8",
  });
  return { status: r.status ?? 1, stdout: r.stdout ?? "", stderr: r.stderr ?? "" };
}

function cleanEnv(): NodeJS.ProcessEnv {
  const env = { ...process.env };
  delete env.NODE_TEST_CONTEXT;
  return env;
}

function checkSmt(src: string): Map<string, any> {
  const pkg = parseProgram(src);
  const obs = new Verifier(pkg, "inline.lt", new Runtime(pkg)).verifyAllSmts();
  return new Map(obs.map((o) => [o.id, o]));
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
  const loopIds = [...byId.keys()].filter((k: any) => k.includes("#loop["));
  assert.equal(loopIds.length, 3);
  assert.ok(loopIds.some((k: any) => k.endsWith(".entry")));
  assert.ok(loopIds.some((k: any) => k.endsWith(".preserve")));
  assert.ok(loopIds.some((k: any) => k.endsWith(".exit")));
  for (const id of loopIds) assert.equal((byId.get(id) as any).status, "proven");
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
    env: cleanEnv(),
  });
  assert.equal(run.status, 0, run.stderr + run.stdout);
  assert.match(run.stdout, /pass 1/);

  // A failing example must make the generated test fail too.
  const dir2 = mkdtempSync(join(tmpdir(), "verify-emit-"));
  const emit2 = runCli(["--emit-tests", "-t", "ts", "--out", dir2, "examples/contracts.lt"]);
  assert.equal(emit2.status, 0);
  const run2 = spawnSync(process.execPath, ["--test", join(dir2, "verify_contracts_lt.test.ts")], {
    encoding: "utf8",
    env: cleanEnv(),
  });
  assert.notEqual(run2.status, 0, run2.stderr + run2.stdout);
});

test("Tier 3: truncating division is not linearized unsoundly", () => {
  const byId = checkSmt(`
    div_demo :: package {
      export api div2 :: (x: I64) -> I64
        ensures out == x
      { (x / 2) * 2 }
      export api half7 :: () -> I64
        ensures out == 3
      { 7 / 2 }
      export api modconst :: () -> I64
        ensures out == -1
      { -7 % 2 }
    }`);
  const div2: any = byId.get("div_demo.div2#ensures[0]");
  assert.equal(div2.status, "unknown");
  assert.equal(div2.reason, "unknown: division");
  assert.equal(byId.get("div_demo.half7#ensures[0]").status, "proven");
  assert.equal(byId.get("div_demo.modconst#ensures[0]").status, "proven");
});

test("Tier 4: empty refined return body is not proven", () => {
  const byId = checkSmt(`
    empty_demo :: package {
      M :: refine U8 where self >= 1 && self <= 12
      export api bad_empty :: (n: I64) -> M {}
    }`);
  const ob: any = byId.get("empty_demo.bad_empty#refine[ret]");
  assert.equal(ob.status, "unknown");
  assert.equal(ob.reason, "no_return_path");
});

test("assume clauses and vacuity flags", () => {
  const src = `
    misc_demo :: package {
      assumed_fn :: (x: I64) -> I64
        assume x > 0
        ensures out > 0
      { x }
      vac :: (x: I64) -> I64
        ensures true
      { x }
      non_vac :: (x: I64) -> I64
        ensures out == x
      { x }
    }`;
  const pkg = parseProgram(src);
  const rt = new Runtime(pkg);
  const smt = new Verifier(pkg, "inline.lt", rt).verifyAllSmts();
  const byId = new Map(smt.map((o) => [o.id, o]));
  const assumed: any = byId.get("misc_demo.assumed_fn#ensures[0]");
  assert.equal(assumed.status, "assumed");
  assert.ok(assumed.assumptions.length > 0);
  const vac: any = byId.get("misc_demo.vac#ensures[0]");
  assert.equal(vac.trivially_satisfied, true);
  const nonVac: any = byId.get("misc_demo.non_vac#ensures[0]");
  assert.equal(nonVac.trivially_satisfied, false);
  // Tier 1 also propagates assume as an assumption and does not report a failure.
  const t1 = verifyContracts(pkg, rt, "inline.lt", tier1Options(100, false, "ts"));
  const t1Assumed = t1.obligations.find((o) => o.id === "misc_demo.assumed_fn#ensures[0]");
  assert.equal(t1Assumed.status, "assumed");
  assert.ok(t1Assumed.assumptions.length > 0);
  assert.equal(
    t1.obligations.find((o) => o.id === "misc_demo.vac#ensures[0]").trivially_satisfied,
    true,
  );
});

test("enum invariant parses, rejects api parameter, and runtime check validates", () => {
  const src = `
    enum_demo :: package {
      export api Color :: enum { Red, Blue } invariant self == Color.Red
      export api use_color :: (c: Color) -> I64
        ensures out == 0
      { 0 }
      export api check_ok :: (c: Color) -> Option<Color> { check_color(c) }
    }`;
  const pkg = parseProgram(src);
  const en = pkg.enums.find((e) => e.name === "Color")!;
  assert.ok(en.invariant !== null);
  const rt = new Runtime(pkg);
  const byId = new Map(
    new Verifier(pkg, "inline.lt", rt).verifyAllSmts().map((o) => [o.id, o]),
  );
  const param: any = byId.get("enum_demo.use_color#param[c]");
  assert.equal(param.status, "failed");
  assert.equal(param.reason, "refined_param_rejected");
  const red = { k: "variant" as const, type: "Color", variant: "Red", payload: [] };
  const blue = { k: "variant" as const, type: "Color", variant: "Blue", payload: [] };
  const ctx = newCtx();
  assert.deepEqual(rt.callFn("check_ok", [red], ctx), some(red));
  assert.deepEqual(rt.callFn("check_ok", [blue], ctx), none);
});

test("Tier 4: refined parameter predicate is assumed in private proofs", () => {
  const dir = mkdtempSync(join(tmpdir(), "verify-div-"));
  const file = join(dir, "refine_test.lt");
  writeFileSync(
    file,
    `p :: package {
      M :: refine U8 where self >= 1 && self <= 12
      helper :: (m: M) -> I64
        ensures out >= 1
      { m }
    }`,
  );
  const r = runCli(["--json", "--level", "smt", "--solver", "builtin", file]);
  const receipt = JSON.parse(r.stdout);
  const byId = new Map(receipt.obligations.map((o: any) => [o.id, o]));
  assert.equal(byId.get("p.helper#ensures[0]").status, "proven");
});

test("nonlinear refinement/assume preconditions become unknown, not a crash", () => {
  const dir = mkdtempSync(join(tmpdir(), "verify-pre-"));
  const file = join(dir, "pre.lt");
  writeFileSync(
    file,
    `pre_demo :: package {
      M :: refine U8 where self * self >= 1
      export api f :: (m: M) -> I64
        ensures out == m
      { m }
      export api g :: (x: I64) -> I64
        assume x * x >= 0
        ensures out == x
      { x }
    }`,
  );
  const r = runCli(["--json", "--level", "smt", "--solver", "builtin", file]);
  assert.notEqual(r.status, 2);
  const receipt = JSON.parse(r.stdout);
  const byId = new Map(receipt.obligations.map((o: any) => [o.id, o]));
  assert.equal(byId.get("pre_demo.f#ensures[0]").status, "unknown");
  assert.equal(byId.get("pre_demo.f#ensures[0]").reason, "unknown: nonlinear");
  assert.equal(byId.get("pre_demo.g#ensures[0]").status, "unknown");
  assert.equal(byId.get("pre_demo.g#ensures[0]").reason, "unknown: nonlinear");
});
