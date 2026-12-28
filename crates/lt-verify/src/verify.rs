// Orchestration for the verifier: receipts, verdicts, exit codes.
// Ported from spikes/verify/src/verify.ts.

use crate::ast::Package;
use crate::external::{resolve_backend, SolverBackend};
use crate::hash::{sha256_hex, spec_hash};
use crate::json::{quote, Json};
use crate::model::verify_model;
use crate::obligation::{Ce, Obligation, Status};
use crate::parser::parse_program;
use crate::property::{tier1_options, verify_contracts};
use crate::runtime::{value_to_json, Runtime};
use crate::solver::Verifier;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy)]
pub struct Levels {
    pub contracts: bool,
    pub model: bool,
    pub smt: bool,
}

impl Default for Levels {
    fn default() -> Self {
        Levels {
            contracts: true,
            model: true,
            smt: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CliOptions {
    pub files: Vec<String>,
    pub levels: Levels,
    pub strict: bool,
    pub allow_unproven: bool,
    pub json: bool,
    pub solver: Option<String>,
    pub seeds: Option<u64>,
    pub fuzz: bool,
    pub emit_tests: bool,
    pub target: String,
    pub out_dir: String,
}

impl Default for CliOptions {
    fn default() -> Self {
        CliOptions {
            files: Vec::new(),
            levels: Levels::default(),
            strict: false,
            allow_unproven: false,
            json: false,
            solver: None,
            seeds: None,
            fuzz: false,
            emit_tests: false,
            target: "ts".to_string(),
            out_dir: "out/verify".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SourceInfo {
    pub path: String,
    pub sha256: String,
    pub spec_sha256: String,
}

#[derive(Debug, Clone)]
pub struct SolverInfo {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone)]
pub struct ModelCheckerInfo {
    pub max_states: i64,
    pub max_depth: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct Receipt {
    pub version: i64,
    pub sources: Vec<SourceInfo>,
    pub target_semantics: String,
    pub targets: Vec<String>,
    pub solver: Option<SolverInfo>,
    pub model_checker: Option<ModelCheckerInfo>,
    pub witness_input: BTreeMap<String, BTreeMap<String, Json>>,
    pub obligations: Vec<Obligation>,
}

impl Receipt {
    pub fn to_json(&self) -> Json {
        let sources = self
            .sources
            .iter()
            .map(|s| {
                Json::obj(vec![
                    ("path", Json::Str(s.path.clone())),
                    ("sha256", Json::Str(s.sha256.clone())),
                    ("spec_sha256", Json::Str(s.spec_sha256.clone())),
                ])
            })
            .collect();
        let targets = self.targets.iter().cloned().map(Json::Str).collect();
        let solver = match &self.solver {
            Some(s) => Json::obj(vec![
                ("name", Json::Str(s.name.clone())),
                ("version", Json::Str(s.version.clone())),
            ]),
            None => Json::Null,
        };
        let model_checker = match &self.model_checker {
            Some(m) => Json::obj(vec![
                ("max_states", Json::Num(m.max_states)),
                (
                    "max_depth",
                    match m.max_depth {
                        Some(d) => Json::Num(d),
                        None => Json::Null,
                    },
                ),
            ]),
            None => Json::Null,
        };
        let witness_input = Json::Obj(
            self.witness_input
                .iter()
                .map(|(proc, args)| {
                    (
                        proc.clone(),
                        Json::Obj(args.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
                    )
                })
                .collect(),
        );
        let obligations = self.obligations.iter().map(|o| o.to_json()).collect();
        Json::obj(vec![
            ("version", Json::Num(self.version)),
            ("sources", Json::Arr(sources)),
            ("target_semantics", Json::Str(self.target_semantics.clone())),
            ("targets", Json::Arr(targets)),
            ("solver", solver),
            ("model_checker", model_checker),
            ("witness_input", witness_input),
            ("obligations", Json::Arr(obligations)),
        ])
    }
}

pub struct ParsedFile {
    pub file: String,
    pub pkg: Package,
    pub text: String,
}

pub fn parse_files(files: &[String]) -> Result<Vec<ParsedFile>, String> {
    let mut out = Vec::new();
    for file in files {
        let text =
            fs::read_to_string(file).map_err(|e| format!("cannot read '{}': {}", file, e))?;
        let pkg = parse_program(&text).map_err(|e| format!("{}: {}", file, e))?;
        out.push(ParsedFile {
            file: file.clone(),
            pkg,
            text,
        });
    }
    Ok(out)
}

pub struct VerifyRun {
    pub receipt: Receipt,
    pub errors: usize,
    pub warnings: usize,
}

pub fn run_verify(opts: &CliOptions) -> Result<VerifyRun, String> {
    let solver_backend: Option<SolverBackend> = if opts.levels.smt {
        Some(resolve_backend(opts.solver.as_deref())?)
    } else {
        None
    };
    let parsed = parse_files(&opts.files)?;
    let mut all_obs: Vec<Obligation> = Vec::new();
    let mut witnesses: BTreeMap<String, BTreeMap<String, Json>> = BTreeMap::new();
    let t1opts = tier1_options(opts.seeds, opts.fuzz, &opts.target);

    for pf in &parsed {
        let mut rt = Runtime::new(&pf.pkg);
        if opts.levels.contracts {
            let r = verify_contracts(&pf.pkg, &mut rt, &pf.file, &t1opts);
            all_obs.extend(r.obligations);
            for (proc_name, args) in r.witnesses {
                let mut j = BTreeMap::new();
                for (k, v) in args {
                    j.insert(k, value_to_json(&v));
                }
                witnesses.insert(proc_name, j);
            }
        }
        if opts.levels.model {
            for m in &pf.pkg.models {
                all_obs.push(verify_model(&pf.pkg, &mut rt, m, &pf.file));
            }
        }
        if opts.levels.smt {
            let backend = solver_backend.clone().unwrap_or(SolverBackend::Builtin);
            let v = Verifier::with_backend(&pf.pkg, &pf.file, backend);
            all_obs.extend(v.verify_all_smts());
        }
    }

    let mut errors = 0usize;
    let mut warnings = 0usize;
    for o in &all_obs {
        match severity(o, &parsed, opts) {
            Severity::Error => errors += 1,
            Severity::Warning => warnings += 1,
            Severity::Ok => {}
        }
    }

    let receipt = Receipt {
        version: 1,
        sources: parsed
            .iter()
            .map(|pf| SourceInfo {
                path: pf.file.clone(),
                sha256: sha256_hex(pf.text.as_bytes()),
                spec_sha256: spec_hash(&pf.text),
            })
            .collect(),
        target_semantics: "lt-core-v5-spike".to_string(),
        targets: if opts.levels.contracts {
            vec![opts.target.clone()]
        } else {
            Vec::new()
        },
        solver: if opts.levels.smt {
            let b = solver_backend.unwrap_or(SolverBackend::Builtin);
            Some(SolverInfo {
                name: b.name().to_string(),
                version: b.version().to_string(),
            })
        } else {
            None
        },
        model_checker: if opts.levels.model {
            Some(ModelCheckerInfo {
                max_states: 100000,
                max_depth: None,
            })
        } else {
            None
        },
        witness_input: witnesses,
        obligations: all_obs,
    };
    Ok(VerifyRun {
        receipt,
        errors,
        warnings,
    })
}

#[derive(PartialEq, Eq)]
enum Severity {
    Error,
    Warning,
    Ok,
}

fn severity(o: &Obligation, parsed: &[ParsedFile], opts: &CliOptions) -> Severity {
    let mut is_public = false;
    if o.kind == "model" {
        is_public = true;
    } else {
        let mut it = o.procedure.split('.');
        let pkg_name = it.next().unwrap_or("");
        let proc_name = it.next().unwrap_or("");
        if let Some(p) = parsed.iter().find(|x| x.pkg.name == pkg_name) {
            if let Some(f) = p.pkg.find_fn(proc_name) {
                is_public = f.api || f.exported;
            }
        }
        if o.kind == "refine" && o.reason.as_deref() == Some("refined_param_rejected") {
            is_public = true;
        }
    }
    if o.status == Status::Failed {
        if opts.allow_unproven {
            Severity::Warning
        } else if is_public {
            Severity::Error
        } else {
            Severity::Warning
        }
    } else if o.status == Status::Unknown || o.status == Status::Assumed {
        if opts.strict {
            Severity::Error
        } else {
            Severity::Warning
        }
    } else if o.trivially_satisfied {
        Severity::Warning
    } else {
        Severity::Ok
    }
}

pub fn format_human(r: &Receipt) -> String {
    let mut lines: Vec<String> = Vec::new();
    for o in &r.obligations {
        let extra = if let Some(reason) = &o.reason {
            format!(" ({})", reason)
        } else if o.trivially_satisfied {
            " (vacuous contract)".to_string()
        } else {
            String::new()
        };
        let cex = match &o.counterexample {
            Ce::Absent => String::new(),
            Ce::Null => " counterexample=null".to_string(),
            Ce::Value(j) => format!(" counterexample={}", j.to_string()),
        };
        lines.push(format!(
            "{}:{}: {} [{}]{}{}",
            o.file.as_deref().unwrap_or(""),
            o.line.unwrap_or(0),
            o.id,
            o.status.as_str(),
            extra,
            cex
        ));
    }
    let count = |s: Status| r.obligations.iter().filter(|o| o.status == s).count();
    lines.push(format!(
        "summary: proven={} tested={} failed={} unknown={} assumed={}",
        count(Status::Proven),
        count(Status::Tested),
        count(Status::Failed),
        count(Status::Unknown),
        count(Status::Assumed)
    ));
    lines.join("\n")
}

fn abs_path(p: &str) -> PathBuf {
    let path = Path::new(p);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|d| d.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

pub fn emit_tests(opts: &CliOptions) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let out_abs = abs_path(&opts.out_dir);
    fs::create_dir_all(&out_abs)
        .map_err(|e| format!("cannot create '{}': {}", out_abs.display(), e))?;
    let bin = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "lt-verify".to_string());
    for file in &opts.files {
        let abs = abs_path(file);
        let abs = fs::canonicalize(&abs).unwrap_or(abs);
        let abs_str = abs.to_string_lossy().to_string();
        let base_raw = Path::new(file)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("input.lt");
        let base: String = base_raw
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let mut arg_strings: Vec<String> = vec![
            quote("verify"),
            quote("--json"),
            quote("--level"),
            quote("contracts"),
        ];
        if let Some(seeds) = opts.seeds {
            arg_strings.push(quote("--seeds"));
            arg_strings.push(quote(&seeds.to_string()));
        }
        if opts.fuzz {
            arg_strings.push(quote("--fuzz"));
        }
        arg_strings.push(quote(&abs_str));
        let args_js = format!("[{}]", arg_strings.join(", "));
        let content = format!(
            "// Generated by lt-verify (Tier 1 property tests, target {target}).\n\
import {{ test }} from \"node:test\";\n\
import assert from \"node:assert/strict\";\n\
import {{ spawnSync }} from \"node:child_process\";\n\
\n\
const BIN = process.env.LT_VERIFY_BIN ?? {bin};\n\
\n\
test(\"contracts: {title}\", () => {{\n\
  const r = spawnSync(BIN, {args}, {{ encoding: \"utf8\" }});\n\
  if (r.error) throw r.error;\n\
  assert.equal(r.status, 0, (r.stderr ?? \"\") + (r.stdout ?? \"\"));\n\
}});\n",
            target = opts.target,
            bin = quote(&bin),
            title = file.replace('"', "\\\""),
            args = args_js,
        );
        let dest = out_abs.join(format!("verify_{}.test.ts", base));
        fs::write(&dest, content)
            .map_err(|e| format!("cannot write '{}': {}", dest.display(), e))?;
        out.push(dest.to_string_lossy().to_string());
    }
    Ok(out)
}
