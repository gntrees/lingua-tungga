// Orchestration for the verifier: receipts, verdicts, exit codes.
// Ported from spikes/verify/src/verify.ts.

use crate::ast::Package;
pub use crate::emit::emit_tests;
use crate::external::{resolve_backend, SolverBackend};
use crate::frontend;
use crate::harness::{self, HarnessResult};
use crate::hash::sha256_hex;
use crate::json::Json;
use crate::model::verify_model;
use crate::obligation::{reason, Ce, Obligation, Status};
use crate::property::{tier1_options, verify_contracts, Tier1Options};
use crate::runtime::{value_to_json, Runtime};
use crate::solver::Verifier;
use lt_hir::{BoundaryMode, DependencyResolver};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};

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

pub(crate) fn parse_files_for_verify_with_context(
    files: &[String],
    resolver: Option<&mut dyn DependencyResolver>,
    boundary: BoundaryMode,
) -> Result<Vec<ParsedFile>, String> {
    let loaded = frontend::parse_files_for_verify_with_context(files, resolver, boundary)?;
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

static HARNESS_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn harness_temp_dir(tag: &str) -> Result<std::path::PathBuf, String> {
    let n = HARNESS_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "lt-verify-harness-{}-{}-{}",
        tag,
        std::process::id(),
        n
    ));
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("cannot create harness dir '{}': {}", dir.display(), e))?;
    Ok(dir)
}

fn parse_status(raw: &str) -> Option<Status> {
    match raw {
        "proven" => Some(Status::Proven),
        "tested" => Some(Status::Tested),
        "failed" => Some(Status::Failed),
        "unknown" => Some(Status::Unknown),
        "assumed" => Some(Status::Assumed),
        _ => None,
    }
}

fn status_rank(s: Status) -> u8 {
    match s {
        Status::Proven => 0,
        Status::Tested => 1,
        Status::Assumed => 2,
        Status::Unknown => 3,
        Status::Failed => 4,
    }
}

fn synthetic_result(obligation_id: &str, target: &str, reason: &str) -> HarnessResult {
    HarnessResult {
        obligation_id: obligation_id.to_string(),
        target: target.to_string(),
        status: "unknown".to_string(),
        seed: 0,
        attempts: 0,
        accepted: 0,
        min_accepted: 0,
        shrunk_input: None,
        witness_input: None,
        reason: Some(reason.to_string()),
    }
}

fn target_entry_from_result(r: &HarnessResult) -> Json {
    let mut fields = vec![
        ("target".to_string(), Json::Str(r.target.clone())),
        ("seed".to_string(), Json::Num(r.seed)),
        ("attempts".to_string(), Json::Num(r.attempts)),
        ("accepted".to_string(), Json::Num(r.accepted)),
        ("min_accepted".to_string(), Json::Num(r.min_accepted)),
        ("status".to_string(), Json::Str(r.status.clone())),
    ];
    if let Some(sh) = &r.shrunk_input {
        fields.push(("shrunk_input".to_string(), sh.clone()));
    }
    Json::Obj(fields)
}

fn retarget_entry(entry: &Json, target: &str) -> Json {
    match entry {
        Json::Obj(fields) => Json::Obj(
            fields
                .iter()
                .map(|(k, v)| {
                    if k == "target" {
                        (k.clone(), Json::Str(target.to_string()))
                    } else {
                        (k.clone(), v.clone())
                    }
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

fn run_native_target(
    target: &str,
    pf: &ParsedFile,
    ir: &lt_ir::IrProgram,
    t1opts: &Tier1Options,
) -> BTreeMap<String, HarnessResult> {
    let mut out = BTreeMap::new();
    let spec = harness::build_harness_spec(
        target,
        &pf.pkg,
        &pf.file,
        ir,
        t1opts.attempts,
        t1opts.min_accepted,
    );
    for id in &spec.skipped_ids {
        let procedure = id.split('#').next().unwrap_or("");
        let fn_name = procedure.rsplit('.').next().unwrap_or(procedure);
        let reason = if pf
            .pkg
            .functions
            .iter()
            .find(|f| f.name == fn_name)
            .is_some_and(|f| pf.pkg.has_generic_contract_context(f))
        {
            "unknown: generic"
        } else {
            "unknown: unsupported-construct"
        };
        out.insert(id.clone(), synthetic_result(id, target, reason));
    }
    if spec.supported_ids.is_empty() {
        return out;
    }
    let rendered = match harness::render_harness(&spec, &pf.pkg) {
        Ok(r) => r,
        Err(_) => {
            for id in &spec.supported_ids {
                out.insert(
                    id.clone(),
                    synthetic_result(id, target, "unknown: runner-error"),
                );
            }
            return out;
        }
    };
    let single = true;
    let base = std::path::Path::new(&pf.file)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("input.lt")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>();
    let filename = harness::target_filename(target, &base, single);
    let dir = match harness_temp_dir(&format!("{}-{}", target, spec.supported_ids.len())) {
        Ok(d) => d,
        Err(_) => {
            for id in &spec.supported_ids {
                out.insert(
                    id.clone(),
                    synthetic_result(id, target, "unknown: runner-error"),
                );
            }
            return out;
        }
    };
    let result = (|| -> Result<Vec<HarnessResult>, ()> {
        harness::write_compiled_package(target, ir, &dir).map_err(|_| ())?;
        std::fs::write(dir.join(&filename), rendered.content).map_err(|_| ())?;
        if target == "rs" {
            harness::add_rust_test_entries(&dir, std::slice::from_ref(&filename))
                .map_err(|_| ())?;
        }
        let harness_path = dir.join(&filename);
        let outcome = harness::run_harness(target, &dir, &harness_path, &filename);
        if outcome.unavailable {
            let mut res = Vec::new();
            for id in &spec.supported_ids {
                res.push(synthetic_result(id, target, "unknown: runner-unavailable"));
            }
            return Ok(res);
        }
        if outcome.error.is_some() {
            let mut res = Vec::new();
            for id in &spec.supported_ids {
                res.push(synthetic_result(id, target, "unknown: runner-error"));
            }
            return Ok(res);
        }
        let parsed = outcome.results();
        let mut by_id: BTreeMap<String, HarnessResult> = BTreeMap::new();
        for r in parsed {
            if r.target == target {
                by_id.entry(r.obligation_id.clone()).or_insert(r);
            }
        }
        let mut res = Vec::new();
        for id in &spec.supported_ids {
            if let Some(r) = by_id.get(id) {
                res.push(r.clone());
            } else {
                res.push(synthetic_result(id, target, "unknown: runner-error"));
            }
        }
        Ok(res)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    match result {
        Ok(results) => {
            for r in results {
                out.insert(r.obligation_id.clone(), r);
            }
        }
        Err(()) => {
            for id in &spec.supported_ids {
                out.insert(
                    id.clone(),
                    synthetic_result(id, target, "unknown: runner-error"),
                );
            }
        }
    }
    out
}

fn apply_native_results(
    baseline: Vec<Obligation>,
    targets: &[String],
    native: &BTreeMap<String, BTreeMap<String, HarnessResult>>,
    witnesses: &mut BTreeMap<String, BTreeMap<String, Json>>,
) -> Vec<Obligation> {
    let mut result = Vec::new();
    for mut ob in baseline {
        let baseline_entry = ob.targets.as_ref().and_then(|ts| ts.first()).cloned();
        let mut entries = Vec::new();
        let mut best: Option<(Status, Option<String>, Option<Json>)> = None;
        for target in targets {
            if let Some(r) = native.get(target).and_then(|m| m.get(&ob.id)) {
                let st = parse_status(&r.status).unwrap_or(Status::Unknown);
                entries.push(target_entry_from_result(r));
                let cand = (st, r.reason.clone(), r.shrunk_input.clone());
                if best
                    .as_ref()
                    .map(|(s, _, _)| status_rank(st) > status_rank(*s))
                    .unwrap_or(true)
                {
                    best = Some(cand);
                }
                if let Some(Json::Obj(fields)) = &r.witness_input {
                    let mut map = BTreeMap::new();
                    for (k, v) in fields {
                        map.insert(k.clone(), v.clone());
                    }
                    witnesses.insert(ob.procedure.clone(), map);
                }
            } else {
                if let Some(entry) = &baseline_entry {
                    entries.push(retarget_entry(entry, target));
                }
                let cand_status = ob.status;
                let cand_reason = ob.reason.clone();
                let cand_shrunk = baseline_entry.as_ref().and_then(|e| match e {
                    Json::Obj(fields) => fields
                        .iter()
                        .find(|(k, _)| k == "shrunk_input")
                        .map(|(_, v)| v.clone()),
                    _ => None,
                });
                if best
                    .as_ref()
                    .map(|(s, _, _)| status_rank(cand_status) > status_rank(*s))
                    .unwrap_or(true)
                {
                    best = Some((cand_status, cand_reason, cand_shrunk));
                }
            }
        }
        if !entries.is_empty() {
            ob.targets = Some(entries);
        }
        if let Some((st, reason, shrunk)) = best {
            ob.status = st;
            ob.reason = reason;
            if ob.kind == "ensures" && st == Status::Failed {
                if let Some(sh) = shrunk {
                    ob.counterexample = Ce::Value(sh);
                }
            } else if st != Status::Failed {
                ob.counterexample = Ce::Absent;
            }
        }
        result.push(ob);
    }
    result
}

pub fn run_verify(opts: &CliOptions) -> Result<VerifyRun, String> {
    run_verify_inner(opts, None, BoundaryMode::Convert)
}

pub fn run_verify_with_context(
    opts: &CliOptions,
    resolver: &mut dyn DependencyResolver,
    boundary: BoundaryMode,
) -> Result<VerifyRun, String> {
    run_verify_inner(opts, Some(resolver), boundary)
}

fn run_verify_inner(
    opts: &CliOptions,
    mut resolver: Option<&mut dyn DependencyResolver>,
    boundary: BoundaryMode,
) -> Result<VerifyRun, String> {
    let solver_backend: Option<SolverBackend> = if opts.levels.smt {
        Some(resolve_backend(opts.solver.as_deref())?)
    } else {
        None
    };
    let parsed = match resolver.as_mut() {
        Some(deps) => {
            parse_files_for_verify_with_context(&opts.files, Some(&mut **deps), boundary)?
        }
        None => parse_files_for_verify_with_context(&opts.files, None, boundary)?,
    };
    let mut all_obs: Vec<Obligation> = Vec::new();
    let mut decl_seen: BTreeSet<String> = BTreeSet::new();
    let mut witnesses: BTreeMap<String, BTreeMap<String, Json>> = BTreeMap::new();
    let primary_target = opts.targets.first().map(String::as_str).unwrap_or("ts");
    let t1opts = tier1_options(opts.seeds, opts.fuzz, primary_target);
    let selected_targets: Vec<String> = if opts.targets.is_empty() {
        vec!["ts".to_string()]
    } else {
        opts.targets.clone()
    };
    let ir_opt = if opts.levels.contracts {
        match resolver.as_mut() {
            Some(deps) => {
                harness::compile_ir_with_context(&opts.files, Some(&mut **deps), boundary).ok()
            }
            None => harness::compile_ir_with_context(&opts.files, None, boundary).ok(),
        }
    } else {
        None
    };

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
            let mut native: BTreeMap<String, BTreeMap<String, HarnessResult>> = BTreeMap::new();
            if let Some(ir) = &ir_opt {
                for target in &selected_targets {
                    let target_opts = tier1_options(opts.seeds, opts.fuzz, target);
                    native.insert(
                        target.clone(),
                        run_native_target(target, pf, ir, &target_opts),
                    );
                }
            }
            let merged =
                apply_native_results(r.obligations, &selected_targets, &native, &mut witnesses);
            all_obs.extend(merged);
            for (proc_name, args) in r.witnesses {
                witnesses.entry(proc_name).or_insert_with(|| {
                    let mut j = BTreeMap::new();
                    for (k, v) in args {
                        j.insert(k, value_to_json(&v));
                    }
                    j
                });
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

    // D11: generic contract obligations may be emitted by declaration support
    // collection and by contracts-level verification; keep one entry per id.
    let mut generic_ids: BTreeSet<String> = BTreeSet::new();
    all_obs.retain(|o| {
        let is_generic = o
            .reason
            .as_deref()
            .map(|r| reason::code(r) == reason::GENERIC)
            .unwrap_or(false);
        !is_generic || generic_ids.insert(o.id.clone())
    });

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
            selected_targets.clone()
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
