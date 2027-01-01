// Shared CLI entry point for `lt-verify` and `lt verify`.
use crate::emit::TIER1_TARGETS;
use crate::external::resolve_backend;
use crate::verify::{emit_tests, format_human, run_verify, CliOptions, Levels};
use lt_hir::{BoundaryMode, DependencyResolver};

fn usage() -> i32 {
    eprintln!(
        "lt verify [options] <file.lt>...

options:
  --level contracts|model|smt|all   default: contracts + model
  --strict                          promote unknown/assumed to errors
  --allow-unproven                  downgrade failed obligations to warnings
  --solver builtin|z3|PATH          required for --level smt
  --seeds N                         Tier 1 attempt budget (default 1000)
  --fuzz                            double the Tier 1 budget
  --json                            print the receipt JSON
  --emit-tests --out DIR            generate Tier 1 property test harnesses
                                    under DIR/<target>/ (one of ts|py|go|c|rs)
  -t ts|py|go|c|rs                  Tier 1 target (repeatable; default ts;
      |all                         all five; runs native target harnesses)
  --out DIR                         output dir (default out/verify)"
    );
    2
}

pub fn run(argv: &[String]) -> i32 {
    run_inner(argv, None, BoundaryMode::Convert, None)
}

pub fn run_with_context(
    argv: &[String],
    resolver: &mut dyn DependencyResolver,
    boundary: BoundaryMode,
    default_target: Option<&str>,
) -> i32 {
    run_inner(argv, Some(resolver), boundary, default_target)
}

fn run_inner(
    argv: &[String],
    mut resolver: Option<&mut dyn DependencyResolver>,
    boundary: BoundaryMode,
    default_target: Option<&str>,
) -> i32 {
    let mut args: Vec<String> = argv.to_vec();
    if args.first().map(String::as_str) == Some("verify") {
        args.remove(0);
    }
    let mut opts = CliOptions::default();
    let mut explicit_targets: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--help" | "-h" => return usage(),
            "--strict" => opts.strict = true,
            "--allow-unproven" => opts.allow_unproven = true,
            "--json" => opts.json = true,
            "--fuzz" => opts.fuzz = true,
            "--emit-tests" => opts.emit_tests = true,
            "--level" => {
                i += 1;
                let v = match args.get(i) {
                    Some(v) => v.as_str(),
                    None => return usage(),
                };
                let mut levels = Levels {
                    contracts: false,
                    model: false,
                    smt: false,
                };
                if v == "all" {
                    levels.contracts = true;
                    levels.model = true;
                    levels.smt = true;
                } else {
                    for part in v.split(',') {
                        match part {
                            "contracts" => levels.contracts = true,
                            "model" => levels.model = true,
                            "smt" => levels.smt = true,
                            _ => return usage(),
                        }
                    }
                }
                opts.levels = levels;
            }
            "--solver" => {
                i += 1;
                match args.get(i) {
                    Some(v) => opts.solver = Some(v.clone()),
                    None => return usage(),
                }
            }
            "--seeds" => {
                i += 1;
                let v = match args.get(i) {
                    Some(v) => v,
                    None => return usage(),
                };
                match v.parse::<i64>() {
                    Ok(n) if n > 0 => opts.seeds = Some(n as u64),
                    _ => return usage(),
                }
            }
            "-t" => {
                i += 1;
                let v = match args.get(i) {
                    Some(v) => v.as_str(),
                    None => return usage(),
                };
                for part in v.split(',') {
                    match part {
                        "ts" | "py" | "go" | "c" | "rs" => {
                            if !explicit_targets.contains(&part.to_string()) {
                                explicit_targets.push(part.to_string());
                            }
                        }
                        "all" => {
                            for target in TIER1_TARGETS {
                                if !explicit_targets.contains(&target.to_string()) {
                                    explicit_targets.push(target.to_string());
                                }
                            }
                        }
                        _ => {
                            eprintln!(
                                "verify: unknown target '{}' (expected ts|py|go|c|rs|all)",
                                part
                            );
                            return 2;
                        }
                    }
                }
            }
            "--out" => {
                i += 1;
                match args.get(i) {
                    Some(v) => opts.out_dir = v.clone(),
                    None => return usage(),
                }
            }
            other if other.starts_with('-') => return usage(),
            _ => opts.files.push(a.to_string()),
        }
        i += 1;
    }

    if opts.files.is_empty() {
        return usage();
    }
    if opts.strict && opts.allow_unproven {
        eprintln!("verify: --strict and --allow-unproven are mutually exclusive");
        return 2;
    }
    if !explicit_targets.is_empty() {
        opts.targets = explicit_targets;
    } else if let Some(target) = default_target {
        opts.targets = vec![target.to_string()];
    }
    if opts.levels.smt {
        match opts.solver.as_deref() {
            Some("builtin") => {}
            Some(spec) => {
                if let Err(e) = resolve_backend(Some(spec)) {
                    eprintln!("verify: {}", e);
                    return 2;
                }
            }
            None => {
                eprintln!("verify: --level smt requires --solver builtin|z3|PATH");
                return 2;
            }
        }
    }
    if opts.emit_tests {
        let result = match resolver.as_mut() {
            Some(deps) => crate::emit::emit_tests_with_context(&opts, &mut **deps, boundary),
            None => emit_tests(&opts),
        };
        match result {
            Ok(written) => {
                for f in written {
                    println!("wrote {}", f);
                }
                return 0;
            }
            Err(e) => {
                eprintln!("verify: {}", e);
                return 2;
            }
        }
    }
    let result = match resolver.as_mut() {
        Some(deps) => crate::verify::run_verify_with_context(&opts, &mut **deps, boundary),
        None => run_verify(&opts),
    };
    match result {
        Ok(run) => {
            if opts.json {
                println!("{}", run.receipt.to_json().to_string_pretty());
            } else {
                println!("{}", format_human(&run.receipt));
            }
            if run.errors > 0 {
                1
            } else {
                0
            }
        }
        Err(e) => {
            eprintln!("verify: {}", e);
            2
        }
    }
}
