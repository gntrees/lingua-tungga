// CLI for lt-verify, matching the spike CLI surface.
// `lt-verify [verify] [-t ts] [--out DIR] [--strict|--allow-unproven]
//            [--level contracts|model|smt|all] [--solver builtin]
//            [--seeds N] [--fuzz] [--json] [--emit-tests] <file...>`

use lt_verify::verify::{emit_tests, format_human, run_verify, CliOptions, Levels};
use std::process::exit;

fn usage() -> ! {
    eprintln!(
        "lt-verify (Tiers 1-4 prototype, pure Rust std port)

usage:
  lt-verify [verify] [options] <file.lt>...

options:
  --level contracts|model|smt|all   default: contracts + model
  --strict                          promote unknown/assumed to errors
  --allow-unproven                  downgrade failed obligations to warnings
  --solver builtin                  required for --level smt
  --seeds N                         Tier 1 attempt budget (default 1000)
  --fuzz                            double the Tier 1 budget
  --json                            print the receipt JSON
  --emit-tests -t ts --out DIR      generate a target TS property test file
  -t ts                             target for Tier 1 (only ts supported)
  --out DIR                         output dir (default out/verify)
"
    );
    exit(2);
}

fn main() {
    let mut argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.first().map(|s| s.as_str()) == Some("verify") {
        argv.remove(0);
    }
    let mut opts = CliOptions::default();
    let mut i = 0usize;
    while i < argv.len() {
        let a = argv[i].as_str();
        match a {
            "--help" | "-h" => usage(),
            "--strict" => opts.strict = true,
            "--allow-unproven" => opts.allow_unproven = true,
            "--json" => opts.json = true,
            "--fuzz" => opts.fuzz = true,
            "--emit-tests" => opts.emit_tests = true,
            "--level" => {
                i += 1;
                let v = match argv.get(i) {
                    Some(v) => v.as_str(),
                    None => usage(),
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
                            _ => usage(),
                        }
                    }
                }
                opts.levels = levels;
            }
            "--solver" => {
                i += 1;
                match argv.get(i) {
                    Some(v) => opts.solver = Some(v.clone()),
                    None => usage(),
                }
            }
            "--seeds" => {
                i += 1;
                let v = match argv.get(i) {
                    Some(v) => v,
                    None => usage(),
                };
                match v.parse::<i64>() {
                    Ok(n) if n > 0 => opts.seeds = Some(n as u64),
                    _ => usage(),
                }
            }
            "-t" => {
                i += 1;
                match argv.get(i) {
                    Some(v) => opts.target = v.clone(),
                    None => usage(),
                }
            }
            "--out" => {
                i += 1;
                match argv.get(i) {
                    Some(v) => opts.out_dir = v.clone(),
                    None => usage(),
                }
            }
            other if other.starts_with('-') => usage(),
            _ => opts.files.push(a.to_string()),
        }
        i += 1;
    }

    if opts.files.is_empty() {
        usage();
    }
    if opts.strict && opts.allow_unproven {
        eprintln!("verify: --strict and --allow-unproven are mutually exclusive");
        exit(2);
    }
    if opts.target != "ts" {
        eprintln!("verify: the spike only supports -t ts");
        exit(2);
    }
    if opts.emit_tests {
        match emit_tests(&opts) {
            Ok(written) => {
                for f in written {
                    println!("wrote {}", f);
                }
                exit(0);
            }
            Err(e) => {
                eprintln!("verify: {}", e);
                exit(2);
            }
        }
    }
    if opts.levels.smt {
        match opts.solver.as_deref() {
            Some("builtin") => {}
            Some(other) => {
                eprintln!(
                    "verify: external solver adapter '{}' is not implemented in the spike; use --solver builtin",
                    other
                );
                exit(2);
            }
            None => {
                eprintln!("verify: --level smt requires --solver builtin (or an external z3 adapter, not wired in the spike)");
                exit(2);
            }
        }
    }
    match run_verify(&opts) {
        Ok(run) => {
            if opts.json {
                println!("{}", run.receipt.to_json().to_string_pretty());
            } else {
                println!("{}", format_human(&run.receipt));
            }
            exit(if run.errors > 0 { 1 } else { 0 });
        }
        Err(e) => {
            eprintln!("verify: {}", e);
            exit(2);
        }
    }
}
