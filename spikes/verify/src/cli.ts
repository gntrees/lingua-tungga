#!/usr/bin/env node
import { basename } from "node:path";
import { emitTests, formatHuman, runVerify, type CliOptions, type Levels } from "./verify.ts";

function usage(): never {
  console.error(
    `verify spike (Tiers 1-4 prototype)

usage:
  node spikes/verify/src/cli.ts [verify] [options] <file.lt>...

options:
  --level contracts|model|smt|all   default: contracts + model
  --strict                          promote unknown/assumed to errors
  --allow-unproven                  downgrade failed obligations to warnings
  --solver builtin                  required for --level smt in the spike
  --seeds N                         Tier 1 attempt budget (default 1000)
  --fuzz                            double the Tier 1 budget
  --json                            print the receipt JSON
  --emit-tests -t ts --out DIR      generate a target TS property test file
  -t ts                             target for Tier 1 (only ts in the spike)
  --out DIR                         output dir (default out/verify)
`,
  );
  process.exit(2);
}

const argv = process.argv.slice(2);
if (argv[0] === "verify") argv.shift();
const opts: CliOptions = {
  files: [],
  levels: { contracts: true, model: true, smt: false },
  strict: false,
  allowUnproven: false,
  json: false,
  solver: null,
  seeds: null,
  fuzz: false,
  emitTests: false,
  target: "ts",
  outDir: "out/verify",
};

let levelSet = false;
for (let i = 0; i < argv.length; i++) {
  const a = argv[i];
  if (a === "--help" || a === "-h") usage();
  else if (a === "--strict") opts.strict = true;
  else if (a === "--allow-unproven") opts.allowUnproven = true;
  else if (a === "--json") opts.json = true;
  else if (a === "--fuzz") opts.fuzz = true;
  else if (a === "--emit-tests") opts.emitTests = true;
  else if (a === "--level") {
    const v = argv[++i];
    if (!v) usage();
    const levels: Levels = { contracts: false, model: false, smt: false };
    if (v === "all") {
      levels.contracts = levels.model = levels.smt = true;
    } else {
      for (const part of v.split(",")) {
        if (part === "contracts") levels.contracts = true;
        else if (part === "model") levels.model = true;
        else if (part === "smt") levels.smt = true;
        else usage();
      }
    }
    opts.levels = levels;
    levelSet = true;
  } else if (a === "--solver") {
    const v = argv[++i];
    if (!v) usage();
    opts.solver = v;
  } else if (a === "--seeds") {
    const v = Number(argv[++i]);
    if (!Number.isInteger(v) || v <= 0) usage();
    opts.seeds = v;
  } else if (a === "-t") {
    const v = argv[++i];
    if (!v) usage();
    opts.target = v;
  } else if (a === "--out") {
    const v = argv[++i];
    if (!v) usage();
    opts.outDir = v;
  } else if (a.startsWith("-")) {
    usage();
  } else {
    opts.files.push(a);
  }
}
void levelSet;
if (opts.files.length === 0) usage();
if (opts.strict && opts.allowUnproven) {
  console.error("verify: --strict and --allow-unproven are mutually exclusive");
  process.exit(2);
}
if (opts.target !== "ts") {
  console.error("verify: the spike only supports -t ts");
  process.exit(2);
}
if (opts.emitTests) {
  try {
    const written = emitTests(opts);
    for (const f of written) console.log(`wrote ${f}`);
    process.exit(0);
  } catch (e) {
    console.error(`verify: ${e instanceof Error ? e.message : String(e)}`);
    process.exit(2);
  }
}
const needsSolver = opts.levels.smt;
if (needsSolver) {
  if (opts.solver !== "builtin") {
    console.error(
      opts.solver
        ? `verify: external solver adapter '${opts.solver}' is not implemented in the spike; use --solver builtin`
        : "verify: --level smt requires --solver builtin (or an external z3 adapter, not wired in the spike)",
    );
    process.exit(2);
  }
}
try {
  const { receipt, errors } = runVerify(opts);
  if (opts.json) {
    console.log(JSON.stringify(receipt, null, 2));
  } else {
    console.log(formatHuman(receipt));
  }
  process.exit(errors > 0 ? 1 : 0);
} catch (e) {
  console.error(`verify: ${e instanceof Error ? e.message : String(e)}`);
  process.exit(2);
}
void basename;
