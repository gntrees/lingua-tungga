//! Playground corpus exporter.
//!
//! Cases live in `playground/cases/<group>/<id>.lt` with a sibling
//! `<id>.toml`; diagnostic cases live in `playground/diagnostics/`.
//! The output is one JSON document for the docs site: case sources, metadata,
//! feature coverage, and recorded status/stdout. The site compiles sources
//! itself with the WebAssembly build, so no generated code is exported here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use lt_hir::{check_entries, MapLoader, Program};
use lt_ir::lower_program;
use lt_ir::usage_block;
use lt_ir::{IrBlock, IrElse, IrExpr, IrLambdaBody, IrStmt, VariantRef};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
pub struct Feature {
    pub id: String,
    /// Tree section: `basic`, `advanced`, or `debugging`.
    pub group: String,
    pub title: String,
    #[serde(default)]
    pub spec: String,
}

#[derive(Debug, Clone, Deserialize)]
struct FeatureFile {
    #[serde(default)]
    feature: Vec<Feature>,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct CaseMeta {
    #[serde(default)]
    title: String,
    #[serde(default)]
    feature: String,
    #[serde(default)]
    why: String,
    #[serde(default, rename = "try")]
    try_it: String,
    #[serde(default)]
    docs: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    expect: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct CurriculumFile {
    #[serde(default)]
    chapter: Vec<Chapter>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct Chapter {
    id: String,
    title: String,
    #[serde(default)]
    intro: String,
    cases: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Case {
    pub id: String,
    pub title: String,
    pub why: String,
    #[serde(rename = "try")]
    pub try_it: String,
    pub docs: String,
    pub feature: String,
    pub spec: String,
    pub kind: String,
    /// File the site compiles as the build root, relative to [`files`].
    pub entry: String,
    /// Every source the case needs, including `_name.lt` import helpers.
    pub files: BTreeMap<String, String>,
    /// Per-target standard output recorded by `scripts/playground.sh`.
    pub stdout: BTreeMap<String, Vec<String>>,
    pub diagnostic: Option<String>,
    pub status: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
struct FeatureOutput {
    id: String,
    group: String,
    title: String,
    spec: String,
    cases: Vec<String>,
}

#[derive(Serialize)]
struct Corpus {
    schema: u32,
    generated_at: String,
    git: serde_json::Value,
    stale: bool,
    targets: serde_json::Value,
    case_targets: Vec<String>,
    features: Vec<FeatureOutput>,
    curriculum: Vec<Chapter>,
    cases: Vec<Case>,
}

pub struct Options {
    pub root: PathBuf,
    pub out: PathBuf,
    pub allow_stale: bool,
}

#[derive(Debug, Default)]
pub struct Summary {
    pub cases: usize,
    pub diagnostics: usize,
    pub features: usize,
    pub stale_evidence: bool,
    pub output: PathBuf,
}

#[derive(Deserialize, Default)]
struct Evidence {
    #[serde(default)]
    generated_at: String,
    #[serde(default)]
    git: Option<serde_json::Value>,
    #[serde(default)]
    targets: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    case_targets: Vec<String>,
    #[serde(default)]
    cases: BTreeMap<String, BTreeMap<String, bool>>,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct UsageRun {
    #[serde(default)]
    status: String,
    #[serde(default)]
    lines: Vec<String>,
}

#[derive(Deserialize, Default)]
struct UsageFile {
    #[serde(default)]
    cases: BTreeMap<String, BTreeMap<String, UsageRun>>,
}

pub fn generate(options: &Options) -> Result<Summary, String> {
    let features_path = options.root.join("features.toml");
    let feature_text = std::fs::read_to_string(&features_path)
        .map_err(|error| format!("{}: {error}", features_path.display()))?;
    let feature_file: FeatureFile = toml::from_str(&feature_text)
        .map_err(|error| format!("{}: {error}", features_path.display()))?;
    if feature_file.feature.is_empty() {
        return Err("playground/features.toml has no [[feature]] entries".to_string());
    }

    let curriculum_path = options.root.join("curriculum.toml");
    let curriculum_text = std::fs::read_to_string(&curriculum_path)
        .map_err(|error| format!("{}: {error}", curriculum_path.display()))?;
    let curriculum: CurriculumFile = toml::from_str(&curriculum_text)
        .map_err(|error| format!("{}: {error}", curriculum_path.display()))?;
    if curriculum.chapter.is_empty() {
        return Err("playground/curriculum.toml has no [[chapter]] entries".to_string());
    }

    let mut cases = Vec::new();
    load_dir(&options.root.join("cases"), "", "run", &mut cases)?;
    // `scripts/playground.sh` records every non-underscore `.lt` under `cases/`
    // whatever its sidecar `kind`, so freshness must use that same set.
    let recorded_case_ids: BTreeSet<String> = cases.iter().map(|case| case.id.clone()).collect();
    load_dir(
        &options.root.join("diagnostics"),
        "diag/",
        "diagnostic",
        &mut cases,
    )?;
    cases.sort_by(|a, b| a.id.cmp(&b.id));

    let case_ids: BTreeSet<String> = cases.iter().map(|case| case.id.clone()).collect();
    let mut chapter_ids: BTreeSet<&str> = BTreeSet::new();
    let mut planned: BTreeSet<String> = BTreeSet::new();
    for chapter in &curriculum.chapter {
        if !chapter_ids.insert(chapter.id.as_str()) {
            return Err(format!(
                "playground/curriculum.toml lists chapter `{}` more than once",
                chapter.id
            ));
        }
        if chapter.cases.is_empty() {
            return Err(format!(
                "playground/curriculum.toml chapter `{}` has no cases",
                chapter.id
            ));
        }
        for id in &chapter.cases {
            if !case_ids.contains(id) {
                return Err(format!(
                    "playground/curriculum.toml references unknown case `{id}`"
                ));
            }
            if !planned.insert(id.clone()) {
                return Err(format!(
                    "playground/curriculum.toml lists case `{id}` more than once"
                ));
            }
        }
    }
    let unplaced: Vec<&str> = case_ids
        .difference(&planned)
        .map(|id| id.as_str())
        .collect();
    if !unplaced.is_empty() {
        return Err(format!(
            "cases missing from playground/curriculum.toml: {}",
            unplaced.join(", ")
        ));
    }

    let known: BTreeSet<String> = feature_file.feature.iter().map(|f| f.id.clone()).collect();
    let mut covered: BTreeSet<String> = BTreeSet::new();
    for case in &cases {
        if !known.contains(&case.feature) {
            return Err(format!(
                "case `{}` references unknown feature `{}`",
                case.id, case.feature
            ));
        }
        covered.insert(case.feature.clone());
    }
    let missing: Vec<&str> = feature_file
        .feature
        .iter()
        .filter(|feature| !covered.contains(&feature.id))
        .map(|feature| feature.id.as_str())
        .collect();
    if !missing.is_empty() {
        return Err(format!("features without a case: {}", missing.join(", ")));
    }

    let specs: BTreeMap<&str, &str> = feature_file
        .feature
        .iter()
        .map(|feature| (feature.id.as_str(), feature.spec.as_str()))
        .collect();
    for case in &mut cases {
        case.spec = specs
            .get(case.feature.as_str())
            .copied()
            .unwrap_or_default()
            .to_string();
    }

    let evidence_path = options.root.join("evidence.json");
    let evidence: Option<Evidence> = read_json(&evidence_path)?;
    let usage_path = options.root.join("usage.json");
    let usage: UsageFile = read_json(&usage_path)?.unwrap_or_default();

    let run_ids: BTreeSet<String> = cases
        .iter()
        .filter(|case| case.kind == "run")
        .map(|case| case.id.clone())
        .collect();

    let mut stale = false;
    if let Some(evidence) = &evidence {
        let recorded: BTreeSet<String> = evidence.cases.keys().cloned().collect();
        if recorded != recorded_case_ids {
            stale = true;
            if !options.allow_stale {
                return Err(format!(
                    "evidence.json does not match the current cases ({} recorded, {} current); run scripts/playground.sh",
                    recorded.len(),
                    recorded_case_ids.len()
                ));
            }
        }
    }

    let mut diagnostics = 0;
    for case in &mut cases {
        if case.kind == "diagnostic" {
            diagnostics += 1;
            case.status.insert("diag".to_string(), "ok".to_string());
            continue;
        }
        if let Some(evidence) = &evidence {
            if let Some(recorded) = evidence.cases.get(&case.id) {
                for target in ["ts", "py", "go", "c", "rs"] {
                    // A target absent from the entry was never recorded, which is
                    // `not run`, not `fail`.
                    let status = match recorded.get(target).copied() {
                        Some(true) => "pass",
                        Some(false) => "fail",
                        None => continue,
                    };
                    case.status.insert(target.to_string(), status.to_string());
                }
            }
        }
        for target in ["ts", "py", "go", "c", "rs"] {
            case.status
                .entry(target.to_string())
                .or_insert_with(|| "not-run".to_string());
        }
        if let Some(recorded) = usage.cases.get(&case.id) {
            for (target, run) in recorded {
                case.stdout.insert(target.clone(), run.lines.clone());
                if run.status == "fail" {
                    case.status.insert(target.clone(), "fail".to_string());
                }
            }
        }
    }

    for feature in &feature_file.feature {
        if !["basic", "advanced", "debugging"].contains(&feature.group.as_str()) {
            return Err(format!(
                "feature `{}` has invalid group `{}`; expected basic, advanced, or debugging",
                feature.id, feature.group
            ));
        }
    }

    let features: Vec<FeatureOutput> = feature_file
        .feature
        .iter()
        .map(|feature| FeatureOutput {
            id: feature.id.clone(),
            group: feature.group.clone(),
            title: feature.title.clone(),
            spec: feature.spec.clone(),
            cases: cases
                .iter()
                .filter(|case| case.feature == feature.id)
                .map(|case| case.id.clone())
                .collect(),
        })
        .collect();

    let summary = Summary {
        cases: run_ids.len(),
        diagnostics,
        features: feature_file.feature.len(),
        stale_evidence: stale,
        output: options.out.clone(),
    };

    let corpus = Corpus {
        schema: 1,
        generated_at: evidence
            .as_ref()
            .map(|evidence| evidence.generated_at.clone())
            .unwrap_or_default(),
        git: evidence
            .as_ref()
            .and_then(|evidence| evidence.git.clone())
            .unwrap_or(serde_json::Value::Null),
        stale,
        targets: evidence
            .as_ref()
            .map(|evidence| serde_json::Value::Object(evidence.targets.clone()))
            .unwrap_or(serde_json::Value::Null),
        case_targets: evidence
            .as_ref()
            .map(|evidence| evidence.case_targets.clone())
            .unwrap_or_default(),
        features,
        curriculum: curriculum.chapter,
        cases,
    };

    let mut text = serde_json::to_string(&corpus)
        .map_err(|error| format!("corpus serialization failed: {error}"))?;
    text.push('\n');
    if let Some(parent) = summary.output.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("{}: {error}", parent.display()))?;
        }
    }
    std::fs::write(&summary.output, text)
        .map_err(|error| format!("{}: {error}", summary.output.display()))?;
    Ok(summary)
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn load_dir(dir: &Path, prefix: &str, kind: &str, cases: &mut Vec<Case>) -> Result<(), String> {
    if !dir.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|error| format!("{}: {error}", dir.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();

    for path in entries {
        if path.is_dir() {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            load_dir(&path, &format!("{prefix}{name}/"), kind, cases)?;
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some("lt") {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or_else(|| format!("{}: invalid file name", path.display()))?
            .to_string();
        // `_name.lt` files are import targets for a case, never cases themselves.
        if stem.starts_with('_') {
            continue;
        }
        let id = format!("{prefix}{stem}");
        cases.push(build_case(&path, &stem, &id, kind)?);
    }
    Ok(())
}

fn build_case(path: &Path, stem: &str, id: &str, kind: &str) -> Result<Case, String> {
    let source =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let meta_path = path.with_extension("toml");
    let meta_text = std::fs::read_to_string(&meta_path).map_err(|error| {
        format!(
            "{}: {error} (every case needs a sidecar .toml)",
            meta_path.display()
        )
    })?;
    let meta: CaseMeta =
        toml::from_str(&meta_text).map_err(|error| format!("{}: {error}", meta_path.display()))?;
    let effective_kind = if meta.kind.is_empty() {
        kind
    } else {
        meta.kind.as_str()
    };

    let case_file = format!("{stem}.lt");
    let mut files = BTreeMap::new();
    files.insert(case_file.clone(), source.clone());
    let mut loader = MapLoader::new();
    loader.add(&case_file, &source);
    // Sibling `_name.lt` files exist only as import targets for this case.
    if let Some(dir) = path.parent() {
        let mut helpers: Vec<PathBuf> = std::fs::read_dir(dir)
            .map_err(|error| format!("{}: {error}", dir.display()))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("lt"))
            .collect();
        helpers.sort();
        for helper in helpers {
            let Some(name) = helper.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !name.starts_with('_') {
                continue;
            }
            let text = std::fs::read_to_string(&helper)
                .map_err(|error| format!("{}: {error}", helper.display()))?;
            files.insert(name.to_string(), text.clone());
            loader.add(name, &text);
        }
    }
    let checked = check_entries(&[PathBuf::from(&case_file)], &mut loader);

    let mut outputs = BTreeMap::new();
    let mut usage = BTreeMap::new();
    let mut diagnostic = None;

    if effective_kind == "diagnostic" {
        let mut messages: Vec<String> = checked
            .diagnostics
            .iter()
            .map(|file| file.diagnostic.message.clone())
            .collect();
        if checked.is_ok() {
            let (_, lower_diagnostics) = lower_program(
                &checked.program,
                &checked.types,
                module_names(&checked.program, stem),
            );
            messages.extend(
                lower_diagnostics
                    .into_iter()
                    .map(|(_, diagnostic)| diagnostic.message),
            );
        }
        if messages.is_empty() {
            return Err(format!(
                "{}: expected a compile error, but it type checked",
                id
            ));
        }
        let expect = meta
            .expect
            .as_deref()
            .ok_or_else(|| format!("{}: diagnostic cases need `expect = \"...\"`", id))?;
        let found = messages
            .iter()
            .find(|message| message.contains(expect))
            .cloned();
        let Some(message) = found else {
            return Err(format!(
                "{}: no diagnostic contains `{expect}`; got {:?}",
                id, messages
            ));
        };
        diagnostic = Some(message);
    } else {
        if !checked.is_ok() {
            let messages: Vec<String> = checked
                .diagnostics
                .iter()
                .map(|file| file.diagnostic.message.clone())
                .collect();
            return Err(format!("{}: does not type check: {:?}", id, messages));
        }
        // `module_names` renames the case's module to the file stem, so two
        // packages in one file would both become that module: the emitters
        // overwrite each other's files and `pick` sees only one of them.
        let case_path = Path::new(&case_file);
        if checked
            .program
            .modules
            .iter()
            .filter(|module| module.path == case_path)
            .count()
            > 1
        {
            return Err(format!(
                "{}: the case file declares more than one package; keep one package per file",
                id
            ));
        }
        let (ir, lower_diagnostics) = lower_program(
            &checked.program,
            &checked.types,
            module_names(&checked.program, stem),
        );
        if !lower_diagnostics.is_empty() {
            return Err(format!("{}: lowering failed", id));
        }
        let ts = lt_emit_ts::emit_package(&ir);
        let py = lt_emit_py::emit_package(&ir);
        let go = lt_emit_go::emit_package(&ir);
        outputs.insert(
            "ts".to_string(),
            pick_output(id, "ts", ts, &stems("src", stem, "ts"))?,
        );
        outputs.insert(
            "py".to_string(),
            pick_output(id, "py", py, &stems("gen", stem, "py"))?,
        );
        outputs.insert(
            "go".to_string(),
            pick_output(id, "go", go, &format!("gen/{stem}/{stem}.go"))?,
        );

        let module = ir
            .modules
            .iter()
            .find(|module| module.name == stem)
            .or_else(|| ir.modules.first())
            .ok_or_else(|| format!("{}: lowering produced no module", id))?;
        let exported = module.functions.iter().filter(|f| f.is_export).count()
            + module.bindings.iter().filter(|b| b.is_export).count()
            + module.structs.iter().filter(|s| s.is_export).count()
            + module.enums.iter().filter(|e| e.is_export).count();
        if exported == 0 {
            return Err(format!(
                "{}: exports nothing; every executable case needs at least one `export` declaration",
                id
            ));
        }
        if usage_block(module).is_none() {
            return Err(format!(
                "{}: has no test statements; usage examples are derived from `test` blocks",
                id
            ));
        }
        // Usage examples run against the published package, where private
        // declarations are not exported. A test that calls one cannot appear in
        // a runnable example; reject the case instead of emitting broken code.
        for test in &module.tests {
            if let Some(name) = private_usage_ref(module, &test.body) {
                return Err(format!(
                    "{}: test `{}` uses private `{}`; usage examples must only use `export` declarations",
                    id, test.title, name
                ));
            }
        }
        // The generated usage program is a replay of the test bodies, so an
        // export no test mentions has no target-language example at all.
        let mut used = BTreeSet::new();
        for test in &module.tests {
            collect_block(&test.body, &mut used);
        }
        for function in module
            .functions
            .iter()
            .filter(|function| function.is_export)
        {
            if !used.contains(&function.name) {
                return Err(format!(
                    "{}: exported function `{}` is never called in a `test` block; add a call so the target-language usage example covers it",
                    id, function.name
                ));
            }
        }
        for binding in module.bindings.iter().filter(|binding| binding.is_export) {
            if !used.contains(&binding.name) {
                return Err(format!(
                    "{}: exported value `{}` is never used in a `test` block; add a call so the target-language usage example covers it",
                    id, binding.name
                ));
            }
        }
        usage.insert(
            "ts".to_string(),
            pick(lt_emit_ts::emit_usage(&ir), &format!("src/{stem}.usage.ts")).unwrap_or_default(),
        );
        usage.insert(
            "py".to_string(),
            pick(lt_emit_py::emit_usage(&ir), &format!("usage/{stem}.py")).unwrap_or_default(),
        );
        let go_usage = pick(
            lt_emit_go::emit_usage(&ir),
            &format!("usage/{stem}/main.go"),
        )
        .unwrap_or_default();
        // The contract is the only thing a consumer can name. A case that
        // declares `api` surface must therefore not leak the `*Impl` runtime
        // entry points into its Go example.
        if declares_api(module) && go_usage.contains("Impl") {
            return Err(format!(
                "{id}: the Go usage example names an `api` runtime implementation; call the public wrapper instead"
            ));
        }
        usage.insert("go".to_string(), go_usage);
        usage.insert(
            "c".to_string(),
            pick(lt_emit_c::emit_usage(&ir), &format!("usage/{stem}.c")).unwrap_or_default(),
        );
        usage.insert(
            "rs".to_string(),
            pick(lt_emit_rs::emit_usage(&ir), &format!("examples/{stem}.rs")).unwrap_or_default(),
        );
        for (target, code) in &usage {
            if code.is_empty() {
                return Err(format!("{}: no usage program emitted for `{target}`", id));
            }
        }
    }

    Ok(Case {
        id: id.to_string(),
        title: if meta.title.is_empty() {
            stem.replace('_', " ")
        } else {
            meta.title.clone()
        },
        why: meta.why.clone(),
        try_it: meta.try_it.clone(),
        docs: meta.docs.clone(),
        feature: meta.feature.clone(),
        spec: String::new(),
        kind: effective_kind.to_string(),
        entry: case_file,
        files,
        stdout: BTreeMap::new(),
        diagnostic,
        status: BTreeMap::new(),
    })
}

/// One output name per module, in module order. A case that imports pulls extra
/// modules into the program, and every one of them needs a name. The case itself
/// keeps the file stem so its output path is predictable; imported packages keep
/// their declared name.
/// A package that promises an api contract, so its Go usage example may only
/// name the public surface.
fn declares_api(module: &lt_ir::IrModule) -> bool {
    module.functions.iter().any(|decl| decl.is_api)
        || module.structs.iter().any(|decl| decl.is_api)
        || module.enums.iter().any(|decl| decl.is_api)
}

fn module_names(program: &Program, stem: &str) -> Vec<String> {
    program
        .modules
        .iter()
        .map(|module| {
            if module.path.file_stem().and_then(|name| name.to_str()) == Some(stem) {
                stem.to_string()
            } else {
                module.name.clone()
            }
        })
        .collect()
}

fn stems(dir: &str, stem: &str, ext: &str) -> String {
    format!("{dir}/{stem}.{ext}")
}

/// Names of package-level functions and bindings mentioned by a block.
fn collect_block(block: &IrBlock, used: &mut BTreeSet<String>) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Let { value, .. } => collect_expr(value, used),
            IrStmt::Assign { value, .. } => collect_expr(value, used),
            IrStmt::Return(value) => {
                if let Some(value) = value {
                    collect_expr(value, used);
                }
            }
            IrStmt::Break | IrStmt::Continue => {}
            IrStmt::For { iter, body, .. } => {
                collect_expr(iter, used);
                collect_block(body, used);
            }
            IrStmt::While { cond, body } => {
                collect_expr(cond, used);
                collect_block(body, used);
            }
            IrStmt::Expr(expr) => collect_expr(expr, used),
        }
    }
}

fn collect_expr(expr: &IrExpr, used: &mut BTreeSet<String>) {
    match expr {
        IrExpr::Int(_) | IrExpr::Float(_) | IrExpr::Str(_) | IrExpr::Bool(_) => {}
        IrExpr::List { items, .. } => {
            for item in items {
                collect_expr(item, used);
            }
        }
        IrExpr::DictLit { entries, .. } => {
            for (key, value) in entries {
                collect_expr(key, used);
                collect_expr(value, used);
            }
        }
        IrExpr::OrdCmp { left, right, .. } => {
            collect_expr(left, used);
            collect_expr(right, used);
        }
        IrExpr::CallValue { callee, args, .. } => {
            collect_expr(callee, used);
            for arg in args {
                collect_expr(arg, used);
            }
        }
        IrExpr::MapFrom { entries, .. } => collect_expr(entries, used),
        IrExpr::Json { args, .. } => {
            for arg in args {
                collect_expr(arg, used);
            }
        }
        IrExpr::EmptyCollection { .. } | IrExpr::Var(_) => {}
        IrExpr::BindingRef { name, .. } => {
            used.insert(name.clone());
        }
        IrExpr::Field { base, .. } => collect_expr(base, used),
        IrExpr::Upcast { value, .. } | IrExpr::WrapFnPtr { value, .. } => collect_expr(value, used),
        IrExpr::StructNew { args, .. } => {
            for (_, arg) in args {
                collect_expr(arg, used);
            }
        }
        IrExpr::NewVariant { args, .. } => {
            for arg in args {
                collect_expr(arg, used);
            }
        }
        IrExpr::FnCall { name, args, .. } => {
            used.insert(name.clone());
            for arg in args {
                collect_expr(arg, used);
            }
        }
        IrExpr::FnRef { name, .. } => {
            used.insert(name.clone());
        }
        IrExpr::Builtin { receiver, args, .. } => {
            collect_expr(receiver, used);
            for arg in args {
                collect_expr(arg, used);
            }
        }
        IrExpr::Math { args, .. } => {
            for arg in args {
                collect_expr(arg, used);
            }
        }
        IrExpr::Expect { args, .. } => {
            for arg in args {
                collect_expr(arg, used);
            }
        }
        IrExpr::Print { value } | IrExpr::ToStr { value, .. } | IrExpr::Try { value, .. } => {
            collect_expr(value, used)
        }
        IrExpr::Template { exprs, .. } => {
            for expr in exprs {
                collect_expr(expr, used);
            }
        }
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            collect_expr(cond, used);
            collect_block(then_block, used);
            match else_branch {
                Some(IrElse::Block(block)) => collect_block(block, used),
                Some(IrElse::If(expr)) => collect_expr(expr, used),
                None => {}
            }
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            collect_expr(scrutinee, used);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_expr(guard, used);
                }
                collect_block(&arm.body, used);
            }
        }
        IrExpr::Bin { lhs, rhs, .. } => {
            collect_expr(lhs, used);
            collect_expr(rhs, used);
        }
        IrExpr::Un { value, .. } => collect_expr(value, used),
        IrExpr::Lambda { body, .. } => match body {
            IrLambdaBody::Expr(expr) => collect_expr(expr, used),
            IrLambdaBody::Block(block) => collect_block(block, used),
        },
    }
}

/// The first private declaration a test body references, if any. Usage examples
/// are emitted against the published package (private declarations hidden), so
/// such a test cannot produce a runnable calling example.
fn private_usage_ref(module: &lt_ir::IrModule, block: &IrBlock) -> Option<String> {
    block.stmts.iter().find_map(|stmt| match stmt {
        IrStmt::Let { value, .. } | IrStmt::Assign { value, .. } => {
            private_usage_expr(module, value)
        }
        IrStmt::Return(value) => value
            .as_ref()
            .and_then(|value| private_usage_expr(module, value)),
        IrStmt::Break | IrStmt::Continue => None,
        IrStmt::For { iter, body, .. } => {
            private_usage_expr(module, iter).or_else(|| private_usage_ref(module, body))
        }
        IrStmt::While { cond, body } => {
            private_usage_expr(module, cond).or_else(|| private_usage_ref(module, body))
        }
        IrStmt::Expr(expr) => private_usage_expr(module, expr),
    })
}

fn private_usage_expr(module: &lt_ir::IrModule, expr: &IrExpr) -> Option<String> {
    fn value(module: &lt_ir::IrModule, name: &str) -> Option<String> {
        let private = module
            .functions
            .iter()
            .any(|decl| decl.name == name && !decl.is_export && !decl.is_api)
            || module
                .bindings
                .iter()
                .any(|decl| decl.name == name && !decl.is_export);
        private.then(|| name.to_string())
    }

    fn kind(module: &lt_ir::IrModule, name: &str) -> Option<String> {
        let private = module
            .structs
            .iter()
            .any(|decl| decl.name == name && !decl.is_export && !decl.is_api)
            || module
                .enums
                .iter()
                .any(|decl| decl.name == name && !decl.is_export && !decl.is_api);
        private.then(|| name.to_string())
    }

    match expr {
        IrExpr::Int(_)
        | IrExpr::Float(_)
        | IrExpr::Str(_)
        | IrExpr::Bool(_)
        | IrExpr::EmptyCollection { .. }
        | IrExpr::Var(_) => None,
        IrExpr::List { items, .. } => items
            .iter()
            .find_map(|item| private_usage_expr(module, item)),
        IrExpr::DictLit { entries, .. } => entries.iter().find_map(|(key, value)| {
            private_usage_expr(module, key).or_else(|| private_usage_expr(module, value))
        }),
        IrExpr::OrdCmp { left, right, .. } => {
            private_usage_expr(module, left).or_else(|| private_usage_expr(module, right))
        }
        IrExpr::CallValue { callee, args, .. } => private_usage_expr(module, callee)
            .or_else(|| args.iter().find_map(|arg| private_usage_expr(module, arg))),
        IrExpr::MapFrom { entries, .. } => private_usage_expr(module, entries),
        IrExpr::Json { args, .. } => args.iter().find_map(|arg| private_usage_expr(module, arg)),
        IrExpr::BindingRef {
            module: target,
            name,
            ..
        } => {
            if *target == module.id {
                if let Some(found) = value(module, name) {
                    return Some(found);
                }
            }
            None
        }
        IrExpr::Field { base, .. } => private_usage_expr(module, base),
        IrExpr::Upcast { value, .. } | IrExpr::WrapFnPtr { value, .. } => {
            private_usage_expr(module, value)
        }
        IrExpr::StructNew {
            module: target,
            strukt,
            args,
            ..
        } => {
            if *target == module.id {
                if let Some(found) = kind(module, strukt) {
                    return Some(found);
                }
            }
            args.iter()
                .find_map(|(_, arg)| private_usage_expr(module, arg))
        }
        IrExpr::NewVariant { target, args, .. } => {
            if let VariantRef::Enum {
                module: target,
                name,
            } = target
            {
                if *target == module.id {
                    if let Some(found) = kind(module, name) {
                        return Some(found);
                    }
                }
            }
            args.iter().find_map(|arg| private_usage_expr(module, arg))
        }
        IrExpr::FnCall {
            module: target,
            name,
            args,
            ..
        } => {
            if *target == module.id {
                if let Some(found) = value(module, name) {
                    return Some(found);
                }
            }
            args.iter().find_map(|arg| private_usage_expr(module, arg))
        }
        IrExpr::FnRef {
            module: target,
            name,
            ..
        } => {
            if *target == module.id {
                value(module, name)
            } else {
                None
            }
        }
        IrExpr::Builtin { receiver, args, .. } => private_usage_expr(module, receiver)
            .or_else(|| args.iter().find_map(|arg| private_usage_expr(module, arg))),
        IrExpr::Math { args, .. } => args.iter().find_map(|arg| private_usage_expr(module, arg)),
        IrExpr::Expect { args, .. } => args.iter().find_map(|arg| private_usage_expr(module, arg)),
        IrExpr::Print { value } | IrExpr::ToStr { value, .. } | IrExpr::Try { value, .. } => {
            private_usage_expr(module, value)
        }
        IrExpr::Template { exprs, .. } => exprs
            .iter()
            .find_map(|expr| private_usage_expr(module, expr)),
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => private_usage_expr(module, cond)
            .or_else(|| private_usage_ref(module, then_block))
            .or_else(|| match else_branch {
                Some(IrElse::Block(block)) => private_usage_ref(module, block),
                Some(IrElse::If(expr)) => private_usage_expr(module, expr),
                None => None,
            }),
        IrExpr::Match {
            scrutinee, arms, ..
        } => private_usage_expr(module, scrutinee).or_else(|| {
            arms.iter().find_map(|arm| {
                arm.guard
                    .as_ref()
                    .and_then(|guard| private_usage_expr(module, guard))
                    .or_else(|| private_usage_ref(module, &arm.body))
            })
        }),
        IrExpr::Bin { lhs, rhs, .. } => {
            private_usage_expr(module, lhs).or_else(|| private_usage_expr(module, rhs))
        }
        IrExpr::Un { value, .. } => private_usage_expr(module, value),
        IrExpr::Lambda { body, .. } => match body {
            IrLambdaBody::Expr(expr) => private_usage_expr(module, expr),
            IrLambdaBody::Block(block) => private_usage_ref(module, block),
        },
    }
}

fn pick(files: Vec<impl EmittedLike>, path: &str) -> Option<String> {
    files
        .into_iter()
        .find(|file| file.path_string() == path)
        .map(|file| file.contents_string())
}

fn pick_output<T: EmittedLike>(
    id: &str,
    target: &str,
    files: Vec<T>,
    path: &str,
) -> Result<String, String> {
    pick(files, path).ok_or_else(|| format!("{id}: no {target} output emitted for `{path}`"))
}

trait EmittedLike {
    fn path_string(&self) -> String;
    fn contents_string(&self) -> String;
}

impl EmittedLike for lt_emit_ts::EmittedFile {
    fn path_string(&self) -> String {
        self.path.to_string_lossy().replace('\\', "/")
    }
    fn contents_string(&self) -> String {
        self.contents.clone()
    }
}

impl EmittedLike for lt_emit_py::EmittedFile {
    fn path_string(&self) -> String {
        self.path.to_string_lossy().replace('\\', "/")
    }
    fn contents_string(&self) -> String {
        self.contents.clone()
    }
}

impl EmittedLike for lt_emit_go::EmittedFile {
    fn path_string(&self) -> String {
        self.path.to_string_lossy().replace('\\', "/")
    }
    fn contents_string(&self) -> String {
        self.contents.clone()
    }
}

impl EmittedLike for lt_emit_c::EmittedFile {
    fn path_string(&self) -> String {
        self.path.to_string_lossy().replace('\\', "/")
    }
    fn contents_string(&self) -> String {
        self.contents.clone()
    }
}

impl EmittedLike for lt_emit_rs::EmittedFile {
    fn path_string(&self) -> String {
        self.path.to_string_lossy().replace('\\', "/")
    }
    fn contents_string(&self) -> String {
        self.contents.clone()
    }
}
