// Orchestration for the verification spike: receipts, verdicts, exit codes.
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { parseProgram, type Package } from "./lang.ts";
import { Runtime, valueToJson, type Val } from "./runtime.ts";
import { verifyContracts, tier1Options, type Tier1Options } from "./property.ts";
import { verifyModel } from "./model.ts";
import { Verifier, type Obligation } from "./solver.ts";

export type Levels = { contracts: boolean; model: boolean; smt: boolean };

export type CliOptions = {
  files: string[];
  levels: Levels;
  strict: boolean;
  allowUnproven: boolean;
  json: boolean;
  solver: string | null;
  seeds: number | null;
  fuzz: boolean;
  emitTests: boolean;
  target: string;
  outDir: string;
};

export type Receipt = {
  version: number;
  sources: { path: string; sha256: string; spec_sha256: string }[];
  target_semantics: string;
  targets: string[];
  solver: { name: string; version: string } | null;
  model_checker: { max_states: number; max_depth: null } | null;
  witness_input: Record<string, Record<string, unknown>>;
  obligations: Obligation[];
};

function sha256(s: string): string {
  return createHash("sha256").update(s).digest("hex");
}

function specHash(text: string): string {
  // Spike simplification: comments and insignificant whitespace removed.
  // It covers the whole file, so any spec edit changes the hash.
  const noComments = text.replace(/\/\/[^\n]*/g, "");
  return sha256(noComments.replace(/\s+/g, " ").trim());
}

export function parseFiles(files: string[]): { file: string; pkg: Package; text: string }[] {
  return files.map((file) => {
    const text = readFileSync(file, "utf8");
    return { file, pkg: parseProgram(text), text };
  });
}

export function runVerify(opts: CliOptions): { receipt: Receipt; errors: number; warnings: number } {
  const parsed = parseFiles(opts.files);
  const allObs: Obligation[] = [];
  const witnesses: Record<string, Record<string, unknown>> = {};
  const t1opts: Tier1Options = tier1Options(opts.seeds, opts.fuzz, opts.target);

  for (const { file, pkg, text } of parsed) {
    const rt = new Runtime(pkg);
    if (opts.levels.contracts) {
      const r = verifyContracts(pkg, rt, file, t1opts);
      allObs.push(...r.obligations);
      for (const [proc, args] of Object.entries(r.witnesses)) {
        const j: Record<string, unknown> = {};
        for (const [k, v] of Object.entries(args)) j[k] = valueToJson(v);
        witnesses[proc] = j;
      }
    }
    if (opts.levels.model) {
      for (const m of pkg.models) allObs.push(verifyModel(pkg, rt, m, file));
    }
    if (opts.levels.smt) {
      const v = new Verifier(pkg, file, rt);
      allObs.push(...v.verifyAllSmts());
    }
    void text;
  }

  let errors = 0;
  let warnings = 0;
  for (const o of allObs) {
    const sev = severity(o, parsed, opts);
    if (sev === "error") errors++;
    else if (sev === "warning") warnings++;
  }

  const receipt: Receipt = {
    version: 1,
    sources: parsed.map(({ file, text }) => ({
      path: file,
      sha256: sha256(text),
      spec_sha256: specHash(text),
    })),
    target_semantics: "lt-core-v5-spike",
    targets: opts.levels.contracts ? [opts.target] : [],
    solver: opts.levels.smt ? { name: "builtin-linear", version: "0.1" } : null,
    model_checker: opts.levels.model ? { max_states: 100000, max_depth: null } : null,
    witness_input: witnesses,
    obligations: allObs,
  };
  return { receipt, errors, warnings };
}

function severity(
  o: Obligation,
  parsed: { pkg: Package }[],
  opts: CliOptions,
): "error" | "warning" | "ok" {
  let isPublic = false;
  if (o.kind === "model") {
    isPublic = true;
  } else {
    const [pkgName, procName] = o.procedure.split(".");
    const p = parsed.find((x) => x.pkg.name === pkgName);
    const fn = p?.pkg.functions.find((f) => f.name === procName);
    isPublic = !!fn && (fn.api || fn.exported);
    if (o.kind === "refine" && o.reason === "refined_param_rejected") isPublic = true;
  }
  if (o.status === "failed") {
    if (opts.allowUnproven) return "warning";
    return isPublic ? "error" : "warning";
  }
  if (o.status === "unknown" || o.status === "assumed") {
    return opts.strict ? "error" : "warning";
  }
  if (o.trivially_satisfied) return "warning";
  return "ok";
}

export function formatHuman(r: Receipt): string {
  const lines: string[] = [];
  for (const o of r.obligations) {
    const extra = o.reason
      ? ` (${o.reason})`
      : o.trivially_satisfied
        ? " (vacuous contract)"
        : "";
    const cex =
      o.counterexample !== undefined
        ? ` counterexample=${JSON.stringify(o.counterexample)}`
        : "";
    lines.push(
      `${o.file ?? ""}:${o.line ?? 0}: ${o.id} [${o.status}]${extra}${cex}`,
    );
  }
  const c = (s: string) => r.obligations.filter((o) => o.status === s).length;
  lines.push(
    `summary: proven=${c("proven")} tested=${c("tested")} failed=${c("failed")} unknown=${c("unknown")} assumed=${c("assumed")}`,
  );
  return lines.join("\n");
}

export function emitTests(opts: CliOptions): string[] {
  const out: string[] = [];
  const outAbs = resolve(opts.outDir);
  mkdirSync(outAbs, { recursive: true });
  for (const file of opts.files) {
    const abs = resolve(file);
    const modDir = dirname(new URL(import.meta.url).pathname);
    const langUrl = pathToFileURL(join(modDir, "lang.ts")).href;
    const runtimeUrl = pathToFileURL(join(modDir, "runtime.ts")).href;
    const propertyUrl = pathToFileURL(join(modDir, "property.ts")).href;
    const base = basename(file).replace(/[^A-Za-z0-9_]/g, "_");
    const content = `// Generated by spikes/verify (Tier 1 property tests, target ${opts.target}).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { parseProgram } from ${JSON.stringify(langUrl)};
import { Runtime } from ${JSON.stringify(runtimeUrl)};
import { verifyContracts, tier1Options } from ${JSON.stringify(propertyUrl)};

test("contracts: ${file}", () => {
  const pkg = parseProgram(readFileSync(${JSON.stringify(abs)}, "utf8"));
  const { obligations } = verifyContracts(pkg, new Runtime(pkg), ${JSON.stringify(file)}, tier1Options(${opts.seeds ?? "null"}, ${opts.fuzz}, ${JSON.stringify(opts.target)}));
  const bad = obligations.filter((o) => o.status === "failed");
  assert.deepEqual(bad, []);
});
`;
    const dest = join(outAbs, `verify_${base}.test.ts`);
    writeFileSync(dest, content);
    out.push(dest);
  }
  return out;
}
