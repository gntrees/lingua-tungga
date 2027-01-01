// Tier 1 test emission: one native harness per input file and selected target.
// Harnesses contain the shared PRNG/sampler/shrinker logic, call the compiled
// LT package procedures, evaluate contracts natively, and print
// `LT_VERIFY_RESULT {...}` lines (design amendment A2).

use crate::harness;
use crate::verify::CliOptions;
use lt_hir::{BoundaryMode, DependencyResolver};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const TIER1_TARGETS: [&str; 5] = ["ts", "py", "go", "c", "rs"];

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

fn sanitize_base(raw: &str) -> String {
    let base: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if base.is_empty() {
        "input".to_string()
    } else {
        base
    }
}

fn effective_attempts(opts: &CliOptions) -> u64 {
    let base = opts.seeds.unwrap_or(1000);
    if opts.fuzz {
        base.saturating_mul(2)
    } else {
        base
    }
}

pub fn emit_tests(opts: &CliOptions) -> Result<Vec<String>, String> {
    emit_tests_inner(opts, None, BoundaryMode::Convert)
}

pub fn emit_tests_with_context(
    opts: &CliOptions,
    resolver: &mut dyn DependencyResolver,
    boundary: BoundaryMode,
) -> Result<Vec<String>, String> {
    emit_tests_inner(opts, Some(resolver), boundary)
}

fn emit_tests_inner(
    opts: &CliOptions,
    mut resolver: Option<&mut dyn DependencyResolver>,
    boundary: BoundaryMode,
) -> Result<Vec<String>, String> {
    let raw_targets: Vec<String> = if opts.targets.is_empty() {
        vec!["ts".to_string()]
    } else {
        opts.targets.clone()
    };
    let mut targets: Vec<String> = Vec::new();
    for target in raw_targets {
        if !TIER1_TARGETS.contains(&target.as_str()) {
            return Err(format!(
                "unknown Tier 1 target '{}' (expected ts|py|go|c|rs)",
                target
            ));
        }
        if !targets.contains(&target) {
            targets.push(target);
        }
    }

    let parsed = match resolver.as_mut() {
        Some(deps) => crate::verify::parse_files_for_verify_with_context(
            &opts.files,
            Some(&mut **deps),
            boundary,
        )?,
        None => crate::verify::parse_files_for_verify_with_context(&opts.files, None, boundary)?,
    };
    let ir = match resolver.as_mut() {
        Some(deps) => harness::compile_ir_with_context(&opts.files, Some(&mut **deps), boundary)?,
        None => harness::compile_ir_with_context(&opts.files, None, boundary)?,
    };
    let out_abs = abs_path(&opts.out_dir);
    fs::create_dir_all(&out_abs)
        .map_err(|e| format!("cannot create '{}': {}", out_abs.display(), e))?;
    let attempts = effective_attempts(opts);
    let min_accepted = std::cmp::min(100, std::cmp::max(1, attempts / 10));
    let single = opts.files.len() == 1;

    let mut bases: Vec<String> = Vec::new();
    let mut used_bases: BTreeMap<String, ()> = BTreeMap::new();
    for file in &opts.files {
        let base_raw = Path::new(file)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("input.lt");
        let base = sanitize_base(base_raw);
        let mut candidate = base.clone();
        let mut suffix = 2usize;
        while used_bases.contains_key(&candidate) {
            candidate = format!("{}_{}", base, suffix);
            suffix += 1;
        }
        used_bases.insert(candidate.clone(), ());
        bases.push(candidate);
    }

    let mut written = Vec::new();
    for target in &targets {
        let dir = out_abs.join(target);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create '{}': {}", dir.display(), e))?;
        harness::write_compiled_package(target, &ir, &dir)?;
        let mut rs_harnesses: Vec<String> = Vec::new();
        for (idx, pf) in parsed.iter().enumerate() {
            let spec =
                harness::build_harness_spec(target, &pf.pkg, &pf.file, &ir, attempts, min_accepted);
            let rendered = harness::render_harness(&spec, &pf.pkg)?;
            let filename = harness::target_filename(target, &bases[idx], single);
            let dest = dir.join(&filename);
            fs::write(&dest, rendered.content)
                .map_err(|e| format!("cannot write '{}': {}", dest.display(), e))?;
            written.push(dest.to_string_lossy().to_string());
            if target == "rs" {
                rs_harnesses.push(filename);
            }
        }
        if target == "rs" {
            harness::add_rust_test_entries(&dir, &rs_harnesses)?;
        }
    }
    Ok(written)
}
