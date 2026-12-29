// Orchestration for the verifier: receipts, verdicts, exit codes.
// Ported from spikes/verify/src/verify.ts.

use crate::ast::Package;
pub use crate::emit::emit_tests;
use crate::external::{resolve_backend, SolverBackend};
use crate::frontend;
use crate::hash::sha256_hex;
use crate::json::Json;
use crate::model::verify_model;
use crate::obligation::{reason, Ce, Obligation, Status};
use crate::property::{tier1_options, verify_contracts};
use crate::runtime::{value_to_json, Runtime};
use crate::solver::Verifier;
use std::collections::{BTreeMap, BTreeSet};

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
    pub targets: Vec<String>,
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
            targets: vec!["ts".to_string()],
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
    let loaded = frontend::parse_files(files)?;
    Ok(loaded
        .into_iter()
        .map(|f| ParsedFile {
            file: f.file,
            pkg: f.pkg,
            text: f.text,
        })
        .collect())
}

fn parse_files_for_verify(files: &[String]) -> Result<Vec<ParsedFile>, String> {
    let loaded = frontend::parse_files_for_verify(files)?;
    Ok(loaded
        .into_iter()
        .map(|f| ParsedFile {
            file: f.file,
            pkg: f.pkg,
            text: f.text,
        })
        .collect())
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
    let parsed = parse_files_for_verify(&opts.files)?;
    let mut all_obs: Vec<Obligation> = Vec::new();
    let mut decl_seen: BTreeSet<String> = BTreeSet::new();
    let mut witnesses: BTreeMap<String, BTreeMap<String, Json>> = BTreeMap::new();
    let primary_target = opts.targets.first().map(String::as_str).unwrap_or("ts");
    let t1opts = tier1_options(opts.seeds, opts.fuzz, primary_target);

    for pf in &parsed {
        // A4/A9 declaration-support failures are receipt obligations on every
        // level (including default/contracts/model), across imports.
        crate::solver::collect_declaration_support_obligations(
            &pf.pkg,
            &pf.file,
            &mut decl_seen,
            &mut all_obs,
        );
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
            all_obs.extend(v.verify_all_smts_with_seen(&mut decl_seen));
        }
    }

    // A9: enforce the structured reason/status contract before counting and
    // writing the receipt.
    for o in &mut all_obs {
        if let Some(raw) = o.reason.take() {
            let normalized = reason::normalize_solver_reason(&raw);
            if let Some(allowed) = reason::allowed_status(&normalized) {
                if o.status != allowed {
                    o.status = allowed;
                    if allowed == Status::Unknown {
                        o.counterexample = Ce::Absent;
                    }
                }
            }
            o.reason = Some(normalized);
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
                spec_sha256: frontend::spec_sha256(&pf.pkg),
            })
            .collect(),
        target_semantics: "lt-core-v5-spike".to_string(),
        targets: if opts.levels.contracts {
            vec![primary_target.to_string()]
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

fn find_package<'a>(
    pkg: &'a Package,
    name: &str,
    seen: &mut BTreeSet<String>,
) -> Option<&'a Package> {
    if pkg.name == name {
        return Some(pkg);
    }
    let key = if pkg.key.is_empty() {
        format!("name:{}", pkg.name)
    } else {
        pkg.key.clone()
    };
    if !seen.insert(key) {
        return None;
    }
    for (_, dep) in &pkg.imports {
        if let Some(found) = find_package(dep, name, seen) {
            return Some(found);
        }
    }
    None
}

fn severity(o: &Obligation, parsed: &[ParsedFile], opts: &CliOptions) -> Severity {
    let mut is_public = false;
    if o.kind == "model" {
        is_public = true;
    } else {
        let mut it = o.procedure.split('.');
        let pkg_name = it.next().unwrap_or("");
        let proc_name = it.next().unwrap_or("");
        let mut seen = BTreeSet::new();
        let found = parsed
            .iter()
            .find_map(|x| find_package(&x.pkg, pkg_name, &mut seen));
        if let Some(p) = found {
            if let Some(f) = p.find_fn(proc_name) {
                is_public = f.api || f.exported;
            }
            if o.reason
                .as_deref()
                .map(reason::is_error_level_reason)
                .unwrap_or(false)
            {
                if let Some(d) = p.find_refine(proc_name) {
                    is_public = is_public || d.api || d.exported;
                }
                if let Some(d) = p.find_struct(proc_name) {
                    is_public = is_public || d.api || d.exported;
                }
                if let Some(d) = p.find_enum(proc_name) {
                    is_public = is_public || d.api || d.exported;
                }
            }
        }
        if o.reason
            .as_deref()
            .map(|r| reason::code(r) == reason::REFINED_PARAM_REJECTED)
            .unwrap_or(false)
        {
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
        let extra = if let Some(raw) = &o.reason {
            format!(" ({})", reason::normalize(raw))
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
