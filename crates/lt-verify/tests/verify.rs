// Integration tests porting the 13 scenarios from spikes/verify/test/verify.test.ts.
// Core tests are Rust-only; generated TS tests are exercised only if node exists.

use lt_verify::frontend::{parse_program, parse_program_lenient};
use lt_verify::json::Json;
use lt_verify::obligation::{Ce, Obligation, Status};
use lt_verify::property::{tier1_options, verify_contracts, Tier1Options};
use lt_verify::runtime::{canonical, int, new_ctx, none, some, Runtime, Val};
use lt_verify::solver::Verifier;
use lt_verify::verify::{run_verify, CliOptions, Levels, VerifyRun};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{}", env!("CARGO_MANIFEST_DIR"), name)
}

fn default_opts(file: &str) -> CliOptions {
    CliOptions {
        files: vec![file.to_string()],
        ..Default::default()
    }
}

fn run_levels(file: &str, levels: Levels, seeds: Option<u64>, fuzz: bool) -> VerifyRun {
    let mut o = default_opts(file);
    o.levels = levels;
    o.seeds = seeds;
    o.fuzz = fuzz;
    run_verify(&o).expect("run_verify failed")
}

fn contracts_only() -> Levels {
    Levels {
        contracts: true,
        model: false,
        smt: false,
    }
}
fn model_only() -> Levels {
    Levels {
        contracts: false,
        model: true,
        smt: false,
    }
}
fn smt_only() -> Levels {
    Levels {
        contracts: false,
        model: false,
        smt: true,
    }
}

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lt-verify"))
        .args(args)
        .output()
        .expect("spawn lt-verify")
}

fn by_id<'a>(obs: &'a [Obligation], id: &str) -> &'a Obligation {
    obs.iter()
        .find(|o| o.id == id)
        .unwrap_or_else(|| panic!("missing obligation {}", id))
}

fn check_smt(src: &str) -> BTreeMap<String, Obligation> {
    let pkg = parse_program_lenient(src).expect("parse");
    let verifier = Verifier::new(&pkg, "inline.lt");
    verifier
        .verify_all_smts()
        .into_iter()
        .map(|o| (o.id.clone(), o))
        .collect()
}

fn json_field<'a>(j: &'a Json, key: &str) -> Option<&'a Json> {
    match j {
        Json::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

fn json_str(j: &Json) -> Option<&str> {
    match j {
        Json::Str(s) => Some(s),
        _ => None,
    }
}

fn json_num(j: &Json) -> Option<i64> {
    match j {
        Json::Num(n) => Some(*n),
        _ => None,
    }
}

fn cex_obj(o: &Obligation) -> &Json {
    match &o.counterexample {
        Ce::Value(j) => j,
        _ => panic!("expected counterexample object for {}", o.id),
    }
}

fn target0(o: &Obligation) -> &Json {
    &o.targets.as_ref().expect("targets")[0]
}

fn temp_file(name: &str, content: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("lt-verify-test-{}-{}", std::process::id(), n));
    fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    fs::write(&p, content).unwrap();
    p
}

fn has_node() -> bool {
    Command::new("node")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn has_tool(name: &str, version_arg: &str) -> bool {
    Command::new(name)
        .arg(version_arg)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn temp_dir(prefix: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("{}-{}-{}", prefix, std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn only_file(dir: &std::path::Path) -> PathBuf {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    assert_eq!(files.len(), 1, "expected one file in {}", dir.display());
    files.remove(0)
}

fn run_harness(
    target: &str,
    generated: &std::path::Path,
    workdir: &std::path::Path,
    bin: &str,
) -> Option<std::process::Output> {
    let output = match target {
        "ts" => Command::new("node")
            .arg("--test")
            .arg(generated)
            .env_remove("NODE_TEST_CONTEXT")
            .env("LT_VERIFY_BIN", bin)
            .current_dir(workdir)
            .output(),
        "py" => Command::new("python3")
            .arg(generated)
            .env("LT_VERIFY_BIN", bin)
            .current_dir(workdir)
            .output(),
        "go" => Command::new("go")
            .arg("test")
            .arg(generated.file_name().unwrap())
            .env("LT_VERIFY_BIN", bin)
            .current_dir(generated.parent().unwrap())
            .output(),
        "c" => {
            let exe = workdir.join("verify_c_harness");
            let compile = Command::new("cc")
                .args(["-std=c99", "-Wall", "-Wextra", "-o"])
                .arg(&exe)
                .arg(generated)
                .output()
                .unwrap();
            if !compile.status.success() {
                panic!(
                    "cc compile failed: {}{}",
                    String::from_utf8_lossy(&compile.stdout),
                    String::from_utf8_lossy(&compile.stderr)
                );
            }
            Command::new(&exe)
                .env("LT_VERIFY_BIN", bin)
                .current_dir(workdir)
                .output()
        }
        "rs" => {
            let exe = workdir.join("verify_rs_harness");
            let compile = Command::new("rustc")
                .arg("--test")
                .arg(generated)
                .arg("-o")
                .arg(&exe)
                .output()
                .unwrap();
            if !compile.status.success() {
                panic!(
                    "rustc compile failed: {}{}",
                    String::from_utf8_lossy(&compile.stdout),
                    String::from_utf8_lossy(&compile.stderr)
                );
            }
            Command::new(&exe)
                .env("LT_VERIFY_BIN", bin)
                .current_dir(workdir)
                .output()
        }
        _ => panic!("unknown target {}", target),
    };
    match output {
        Ok(out) => Some(out),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("{} unavailable; skipping {}", target, target);
            None
        }
        Err(e) => panic!("failed to run {} harness: {}", target, e),
    }
}

fn target_tool_available(target: &str) -> bool {
    match target {
        "ts" => has_node(),
        "py" => has_tool("python3", "--version"),
        "go" => has_tool("go", "version"),
        "c" => has_tool("cc", "--version"),
        "rs" => has_tool("rustc", "--version"),
        _ => false,
    }
}

#[test]
fn tier1_witnessed_pass_shrinking_failure_no_accepted_failure() {
    let contracts = fixture("contracts.lt");
    let run = run_levels(&contracts, contracts_only(), Some(200), false);
    let by = |id: &str| by_id(&run.receipt.obligations, id);

    for i in 0..3 {
        let o = by(&format!("contracts.clamp#ensures[{}]", i));
        assert_eq!(o.status, Status::Tested);
        assert_eq!(
            json_str(json_field(target0(o), "target").unwrap()),
            Some("ts")
        );
    }
    let witness = run
        .receipt
        .witness_input
        .get("contracts.clamp")
        .expect("witness for clamp");
    assert!(witness.contains_key("hi"));

    let broken = by("contracts.broken_clamp#ensures[0]");
    assert_eq!(broken.status, Status::Failed);
    assert!(matches!(broken.counterexample, Ce::Value(_)));
    let shrunk = json_field(target0(broken), "shrunk_input").unwrap();
    let x: i64 = json_str(json_field(shrunk, "x").unwrap())
        .unwrap()
        .parse()
        .unwrap();
    let lo: i64 = json_str(json_field(shrunk, "lo").unwrap())
        .unwrap()
        .parse()
        .unwrap();
    let hi: i64 = json_str(json_field(shrunk, "hi").unwrap())
        .unwrap()
        .parse()
        .unwrap();
    // The shrunk input must still satisfy requires (lo <= hi) and break
    // ensures (x < lo); it need not be a unique global minimum.
    assert!(
        lo <= hi,
        "shrunk input must keep requires: lo={} hi={}",
        lo,
        hi
    );
    assert!(
        x < lo,
        "shrunk input must still fail ensures: x={} lo={}",
        x,
        lo
    );

    let bad = by("contracts.bad_requires#ensures[0]");
    assert_eq!(bad.status, Status::Failed);
    assert_eq!(bad.reason.as_deref(), Some("no_accepted_samples"));
    assert_eq!(
        json_num(json_field(target0(bad), "accepted").unwrap()),
        Some(0)
    );

    // Receipt shape basics.
    assert_eq!(run.receipt.version, 1);
    assert_eq!(run.receipt.sources.len(), 1);
    assert_eq!(run.receipt.sources[0].sha256.len(), 64);
    assert_eq!(run.receipt.sources[0].spec_sha256.len(), 64);
    assert_eq!(run.receipt.targets, vec!["ts".to_string()]);

    // CLI exit code for a failing contract.
    let out = cli(&[
        "--json",
        "--level",
        "contracts",
        "--seeds",
        "200",
        &contracts,
    ]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn tier1_deterministic_seed_and_accepted_count_formula() {
    let contracts = fixture("contracts.lt");
    let a = cli(&[
        "--json",
        "--level",
        "contracts",
        "--seeds",
        "50",
        &contracts,
    ]);
    let b = cli(&[
        "--json",
        "--level",
        "contracts",
        "--seeds",
        "50",
        &contracts,
    ]);
    assert_eq!(a.status.code(), Some(1));
    assert_eq!(a.stdout, b.stdout);
    let opts = tier1_options(Some(50), false, "ts");
    assert_eq!(opts.attempts, 50);
    assert_eq!(opts.min_accepted, 5);
    let fuzz = tier1_options(Some(50), true, "ts");
    assert_eq!(fuzz.attempts, 100);
    assert_eq!(fuzz.min_accepted, 10);

    let ra = run_levels(&contracts, contracts_only(), Some(50), false);
    let rb = run_levels(&contracts, contracts_only(), Some(50), false);
    assert_eq!(
        ra.receipt.to_json().to_string(),
        rb.receipt.to_json().to_string()
    );
}

#[test]
fn tier2_model_checker_shortest_trace_model_only_and_real_calls() {
    let models = fixture("models.lt");
    let run = run_levels(&models, model_only(), None, false);
    let by = |id: &str| by_id(&run.receipt.obligations, id);

    let unsafe_ob = by("models.unsafe_airlock#model");
    assert_eq!(unsafe_ob.status, Status::Failed);
    let ce = cex_obj(unsafe_ob);
    let trace = match json_field(ce, "trace").unwrap() {
        Json::Arr(items) => items
            .iter()
            .map(|i| json_str(i).unwrap().to_string())
            .collect::<Vec<_>>(),
        _ => panic!("trace must be array"),
    };
    assert_eq!(trace, vec!["Action.Inner", "Action.Outer"]);
    let state = json_field(ce, "state").unwrap();
    assert_eq!(
        json_str(json_field(state, "inner").unwrap()),
        Some("Door.Open")
    );
    assert_eq!(
        json_str(json_field(state, "outer").unwrap()),
        Some("Door.Open")
    );
    assert_eq!(unsafe_ob.model_only, Some(false));
    let called = unsafe_ob.called_procedures.as_ref().unwrap();
    assert!(called.contains(&"models.step_inner".to_string()));
    assert!(called.contains(&"models.step_outer".to_string()));

    let safe = by("models.safe_airlock#model");
    assert_eq!(safe.status, Status::Proven);
    assert_eq!(safe.model_only, Some(false));

    let pure = by("models.pure_model#model");
    assert_eq!(pure.status, Status::Proven);
    assert_eq!(pure.model_only, Some(true));
    assert_eq!(pure.called_procedures.as_ref().unwrap().len(), 0);

    let out = cli(&["--json", "--level", "model", &models]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn tier3_smt_proves_contracts_reports_counterexample_and_loop_invariants() {
    let contracts = fixture("contracts.lt");
    let run = run_levels(&contracts, smt_only(), None, false);
    assert_eq!(run.receipt.solver.as_ref().unwrap().name, "builtin-linear");
    let by = |id: &str| by_id(&run.receipt.obligations, id);

    for i in 0..3 {
        assert_eq!(
            by(&format!("contracts.clamp#ensures[{}]", i)).status,
            Status::Proven
        );
    }
    let broken = by("contracts.broken_clamp#ensures[0]");
    assert_eq!(broken.status, Status::Failed);
    let ce = cex_obj(broken);
    let lo: i64 = json_str(json_field(ce, "lo").unwrap())
        .unwrap()
        .parse()
        .unwrap();
    let x: i64 = json_str(json_field(ce, "x").unwrap())
        .unwrap()
        .parse()
        .unwrap();
    assert!(lo > x, "expected lo > x, got lo={} x={}", lo, x);

    let bad_req = by("contracts.bad_requires#requires[0]");
    assert_eq!(bad_req.status, Status::Failed);
    assert_eq!(bad_req.reason.as_deref(), Some("unsatisfiable_requires"));

    let loop_ids: Vec<&str> = run
        .receipt
        .obligations
        .iter()
        .map(|o| o.id.as_str())
        .filter(|id| id.contains("#loop["))
        .collect();
    assert_eq!(loop_ids.len(), 3);
    assert!(loop_ids.iter().any(|id| id.ends_with(".entry")));
    assert!(loop_ids.iter().any(|id| id.ends_with(".preserve")));
    assert!(loop_ids.iter().any(|id| id.ends_with(".exit")));
    for id in loop_ids {
        assert_eq!(by(id).status, Status::Proven);
    }
    assert_eq!(by("contracts.count_down#ensures[0]").status, Status::Proven);

    let out = cli(&[
        "--json", "--level", "smt", "--solver", "builtin", &contracts,
    ]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn tier3_unknown_recursion_loop_and_solver_requirement() {
    let unknowns = fixture("unknowns.lt");
    let run = run_levels(&unknowns, smt_only(), None, false);
    let rec = by_id(&run.receipt.obligations, "unknowns.rec_sum#ensures[0]");
    assert_eq!(rec.status, Status::Unknown);
    assert_eq!(rec.reason.as_deref(), Some("unknown: recursion"));
    let no_inv = by_id(&run.receipt.obligations, "unknowns.no_invariant#ensures[0]");
    assert_eq!(no_inv.status, Status::Unknown);
    assert_eq!(no_inv.reason.as_deref(), Some("unknown: loop"));

    let contracts = fixture("contracts.lt");
    let no_solver = cli(&["--level", "smt", &contracts]);
    assert_eq!(no_solver.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&no_solver.stderr).contains("solver"));
}

#[test]
fn tier4_refinement_return_proof_counterexample_api_param_rejection_and_runtime_check() {
    let refine = fixture("refine.lt");
    let run = run_levels(&refine, smt_only(), None, false);
    let by = |id: &str| by_id(&run.receipt.obligations, id);
    assert_eq!(
        by("refine_demo.mk_month#refine[ret]").status,
        Status::Proven
    );
    let bad = by("refine_demo.bad_month#refine[ret]");
    assert_eq!(bad.status, Status::Failed);
    assert!(json_field(cex_obj(bad), "n").is_some());
    // Private refined parameters keep the checker-visible grammar; the
    // public API rejection obligation is exercised below through the engine.

    // Generated runtime check_<type> constructor.
    let src = r#"
    pkg_demo :: package {
      export Month :: refine U8 where self >= 1 && self <= 12
      export api check_ok :: (n: U8) -> Option<Month> { check_month(n) }
    }"#;
    let pkg = parse_program(src).expect("strict parse");
    let mut rt = Runtime::new(&pkg);
    let fn_decl = &pkg.functions[0];
    assert_eq!(fn_decl.name, "check_ok");
    let mut ctx = new_ctx(200000);
    let yes = rt.call_fn("check_ok", vec![int(5)], &mut ctx).unwrap();
    let no = rt.call_fn("check_ok", vec![int(0)], &mut ctx).unwrap();
    assert_eq!(canonical(&yes), canonical(&some(int(5))));
    assert_eq!(canonical(&no), canonical(&none()));

    // CLI exit 1 due to failed public refine obligations.
    let out = cli(&["--json", "--level", "smt", "--solver", "builtin", &refine]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn cli_strict_allow_unproven_emit_tests_and_exit_codes() {
    let contracts = fixture("contracts.lt");
    let unknowns = fixture("unknowns.lt");
    let refine = fixture("refine.lt");

    let both = cli(&["--strict", "--allow-unproven", &contracts]);
    assert_eq!(both.status.code(), Some(2));

    let strict = cli(&[
        "--strict", "--level", "smt", "--solver", "builtin", &unknowns,
    ]);
    assert_eq!(strict.status.code(), Some(1));

    let allow = cli(&[
        "--allow-unproven",
        "--level",
        "smt",
        "--solver",
        "builtin",
        &contracts,
    ]);
    assert_eq!(allow.status.code(), Some(0));

    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("lt-verify-emit-{}-{}", std::process::id(), n));
    let dir_str = dir.to_string_lossy().to_string();
    let emit = cli(&["--emit-tests", "-t", "ts", "--out", &dir_str, &refine]);
    assert_eq!(emit.status.code(), Some(0));
    let generated = dir.join("ts").join("verify_refine_lt.test.ts");
    assert!(generated.exists());
    let content = fs::read_to_string(&generated).unwrap();
    assert!(content.contains("spawnSync"));
    assert!(content.contains("--level"));
    if has_node() {
        let run = Command::new("node")
            .arg("--test")
            .arg(&generated)
            .env_remove("NODE_TEST_CONTEXT")
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "generated refine test failed: {}{}",
            String::from_utf8_lossy(&run.stderr),
            String::from_utf8_lossy(&run.stdout)
        );
    }

    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir2 = std::env::temp_dir().join(format!("lt-verify-emit-{}-{}", std::process::id(), n));
    let dir2_str = dir2.to_string_lossy().to_string();
    let emit2 = cli(&["--emit-tests", "-t", "ts", "--out", &dir2_str, &contracts]);
    assert_eq!(emit2.status.code(), Some(0));
    let generated2 = dir2.join("ts").join("verify_contracts_lt.test.ts");
    assert!(generated2.exists());
    if has_node() {
        let run2 = Command::new("node")
            .arg("--test")
            .arg(&generated2)
            .env_remove("NODE_TEST_CONTEXT")
            .output()
            .unwrap();
        assert!(
            !run2.status.success(),
            "generated contracts test should fail on broken_clamp"
        );
    }
}

#[test]
fn emit_tests_five_targets_layout_content_and_determinism() {
    let refine = fixture("refine.lt");
    let dir = temp_dir("lt-verify-emit-all");
    let dir_str = dir.to_string_lossy().to_string();
    let emit = cli(&[
        "--emit-tests",
        "-t",
        "ts",
        "-t",
        "py",
        "-t",
        "go",
        "-t",
        "c",
        "-t",
        "rs",
        "--seeds",
        "25",
        "--out",
        &dir_str,
        &refine,
    ]);
    assert_eq!(
        emit.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );

    let expected = [
        (
            "ts",
            "verify_refine_lt.test.ts",
            "import { test } from \"node:test\";",
        ),
        ("py", "test_verify_refine_lt.py", "import unittest"),
        ("go", "verify_refine_lt_test.go", "func TestVerify_"),
        ("c", "verify_test.c", "int main(void)"),
        ("rs", "verify_test.rs", "#[test]"),
    ];
    for (target, filename, marker) in expected {
        let path = dir.join(target).join(filename);
        assert!(path.is_file(), "missing {}", path.display());
        let content = fs::read_to_string(&path).unwrap();
        assert!(content.contains(&format!("target: {}", target)));
        assert!(content.contains("deterministic-seed"));
        assert!(content.contains("--json"));
        assert!(content.contains("--level"));
        assert!(content.contains("contracts"));
        assert!(content.contains("--seeds"));
        assert!(content.contains("25"));
        assert!(content.contains("LT_VERIFY_BIN"));
        assert!(content.contains("failed"));
        assert!(content.contains(marker), "{} missing {}", filename, marker);
    }

    // `-t all` selects the same five targets under the canonical directories.
    let dir_all = temp_dir("lt-verify-emit-all-flag");
    let dir_all_str = dir_all.to_string_lossy().to_string();
    let emit_all = cli(&[
        "--emit-tests",
        "-t",
        "all",
        "--seeds",
        "25",
        "--out",
        &dir_all_str,
        &refine,
    ]);
    assert_eq!(
        emit_all.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit_all.stderr)
    );
    for (target, filename, _) in expected {
        let path = dir_all.join(target).join(filename);
        assert!(path.is_file(), "missing {}", path.display());
        let content = fs::read_to_string(&path).unwrap();
        let original = fs::read_to_string(dir.join(target).join(filename)).unwrap();
        assert_eq!(content, original, "non-deterministic {} emission", target);
    }

    // Unknown targets and non-ts runtime verification are rejected clearly.
    let bad_dir = temp_dir("lt-verify-emit-bad");
    let bad = cli(&[
        "--emit-tests",
        "-t",
        "wasm",
        "--out",
        &bad_dir.to_string_lossy(),
        &refine,
    ]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("unknown target"));

    let runtime_bad = cli(&["-t", "py", "--level", "contracts", &refine]);
    assert_eq!(runtime_bad.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&runtime_bad.stderr);
    assert!(stderr.contains("runtime Tier 1"));
    assert!(stderr.contains("--emit-tests"));
}

#[test]
fn emitted_harnesses_run_with_available_toolchains() {
    let refine_src = fs::read_to_string(fixture("refine.lt")).unwrap();
    let weird = temp_file("weird name (path).lt", &refine_src);
    let weird_str = weird.to_string_lossy().to_string();
    let dir = temp_dir("lt-verify-emit-run");
    let emit = cli(&[
        "--emit-tests",
        "-t",
        "all",
        "--seeds",
        "100",
        "--out",
        &dir.to_string_lossy(),
        &weird_str,
    ]);
    assert_eq!(
        emit.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let bin = env!("CARGO_BIN_EXE_lt-verify");
    for target in ["ts", "py", "go", "c", "rs"] {
        if target == "c" && cfg!(windows) {
            eprintln!("C PTY harness uses POSIX fork/wait; skipping on Windows");
            continue;
        }
        if !target_tool_available(target) {
            eprintln!("{} toolchain unavailable; skipping harness run", target);
            continue;
        }
        let generated = only_file(&dir.join(target));
        let out = run_harness(target, &generated, &dir, bin).unwrap();
        assert!(
            out.status.success(),
            "{} harness failed on weird source path: {}{}",
            target,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn emitted_harnesses_fail_on_failed_obligation_even_when_exit_zero() {
    let src =
        "private_fail :: package {\n  broken :: (x: I64) -> I64\n    ensures out > x\n  { x }\n}\n";
    let file = temp_file("private_fail.lt", src);
    let file_str = file.to_string_lossy().to_string();
    let check = cli(&["--json", "--level", "contracts", "--seeds", "20", &file_str]);
    assert_eq!(
        check.status.code(),
        Some(0),
        "private failed obligation should be a warning exit 0"
    );
    let receipt = String::from_utf8_lossy(&check.stdout);
    assert!(receipt.contains("\"status\": \"failed\""));

    let dir = temp_dir("lt-verify-emit-fail");
    let emit = cli(&[
        "--emit-tests",
        "-t",
        "all",
        "--seeds",
        "20",
        "--out",
        &dir.to_string_lossy(),
        &file_str,
    ]);
    assert_eq!(
        emit.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let bin = env!("CARGO_BIN_EXE_lt-verify");
    for target in ["ts", "py", "go", "c", "rs"] {
        if target == "c" && cfg!(windows) {
            eprintln!("C PTY harness uses POSIX fork/wait; skipping on Windows");
            continue;
        }
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping failing harness run",
                target
            );
            continue;
        }
        let generated = only_file(&dir.join(target));
        let out = run_harness(target, &generated, &dir, bin).unwrap();
        assert!(
            !out.status.success(),
            "{} harness should fail on failed obligations",
            target
        );
    }
}

#[test]
fn tier3_truncating_division_not_linearized_unsoundly() {
    let by = check_smt(
        r#"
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
    }"#,
    );
    let div2 = by.get("div_demo.div2#ensures[0]").unwrap();
    assert_eq!(div2.status, Status::Unknown);
    assert_eq!(div2.reason.as_deref(), Some("unknown: division"));
    assert_eq!(
        by.get("div_demo.half7#ensures[0]").unwrap().status,
        Status::Proven
    );
    assert_eq!(
        by.get("div_demo.modconst#ensures[0]").unwrap().status,
        Status::Proven
    );
}

#[test]
fn tier4_empty_refined_return_body_is_not_proven() {
    let by = check_smt(
        r#"
    empty_demo :: package {
      M :: refine U8 where self >= 1 && self <= 12
      export api bad_empty :: (n: I64) -> M {}
    }"#,
    );
    let ob = by.get("empty_demo.bad_empty#refine[ret]").unwrap();
    assert_eq!(ob.status, Status::Unknown);
    assert_eq!(ob.reason.as_deref(), Some("no_return_path"));
}

#[test]
fn assume_clauses_and_vacuity_flags() {
    let src = r#"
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
    }"#;
    let pkg = parse_program(src).expect("strict parse");
    let verifier = Verifier::new(&pkg, "inline.lt");
    let smt: BTreeMap<String, Obligation> = verifier
        .verify_all_smts()
        .into_iter()
        .map(|o| (o.id.clone(), o))
        .collect();
    let assumed = smt.get("misc_demo.assumed_fn#ensures[0]").unwrap();
    assert_eq!(assumed.status, Status::Assumed);
    assert!(!assumed.assumptions.is_empty());
    let vac = smt.get("misc_demo.vac#ensures[0]").unwrap();
    assert!(vac.trivially_satisfied);
    let non_vac = smt.get("misc_demo.non_vac#ensures[0]").unwrap();
    assert!(!non_vac.trivially_satisfied);

    let mut rt = Runtime::new(&pkg);
    let t1opts: Tier1Options = tier1_options(Some(100), false, "ts");
    let t1 = verify_contracts(&pkg, &mut rt, "inline.lt", &t1opts);
    let t1_assumed = t1
        .obligations
        .iter()
        .find(|o| o.id == "misc_demo.assumed_fn#ensures[0]")
        .unwrap();
    assert_eq!(t1_assumed.status, Status::Assumed);
    assert!(!t1_assumed.assumptions.is_empty());
    let t1_vac = t1
        .obligations
        .iter()
        .find(|o| o.id == "misc_demo.vac#ensures[0]")
        .unwrap();
    assert!(t1_vac.trivially_satisfied);
}

#[test]
fn enum_invariant_parses_rejects_api_param_and_runtime_check_validates() {
    let src = r#"
    enum_demo :: package {
      export api Color :: enum {
        Red
        Blue
      } invariant self == Color.Red
      export api use_color :: (c: Color) -> I64
        ensures out == 0
      { 0 }
      export api check_ok :: (c: Color) -> Option<Color> { check_color(c) }
    }"#;
    let pkg = parse_program_lenient(src).expect("engine fragment parse");
    let en = pkg.enums.iter().find(|e| e.name == "Color").unwrap();
    assert!(en.invariant.is_some());
    let verifier = Verifier::new(&pkg, "inline.lt");
    let by: BTreeMap<String, Obligation> = verifier
        .verify_all_smts()
        .into_iter()
        .map(|o| (o.id.clone(), o))
        .collect();
    let param = by.get("enum_demo.use_color#param[c]").unwrap();
    assert_eq!(param.status, Status::Failed);
    assert_eq!(param.reason.as_deref(), Some("refined_param_rejected"));

    let mut rt = Runtime::new(&pkg);
    let color_tag = pkg.enum_tag("Color").expect("canonical enum tag");
    let red = Val::Variant {
        ty: color_tag.clone(),
        variant: "Red".to_string(),
        payload: vec![],
    };
    let blue = Val::Variant {
        ty: color_tag,
        variant: "Blue".to_string(),
        payload: vec![],
    };
    let mut ctx = new_ctx(200000);
    let yes = rt.call_fn("check_ok", vec![red.clone()], &mut ctx).unwrap();
    let no = rt
        .call_fn("check_ok", vec![blue.clone()], &mut ctx)
        .unwrap();
    assert_eq!(canonical(&yes), canonical(&some(red)));
    assert_eq!(canonical(&no), canonical(&none()));
}

#[test]
fn tier4_refined_parameter_predicate_assumed_in_private_proofs() {
    let file = temp_file(
        "refine_test.lt",
        r#"p :: package {
      M :: refine U8 where self >= 1 && self <= 12
      helper :: (m: M) -> U8
        ensures out >= 1
      { m }
    }"#,
    );
    let path = file.to_string_lossy().to_string();
    let run = run_levels(&path, smt_only(), None, false);
    let ob = by_id(&run.receipt.obligations, "p.helper#ensures[0]");
    assert_eq!(ob.status, Status::Proven);
    let out = cli(&["--json", "--level", "smt", "--solver", "builtin", &path]);
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn nonlinear_refinement_or_assume_preconditions_become_unknown_not_crash() {
    let src = r#"pre_demo :: package {
      M :: refine U8 where self * self >= 1
      export api f :: (m: M) -> U8
        ensures out == m
      { m }
      export api g :: (x: I64) -> I64
        assume x * x >= 0
        ensures out == x
      { x }
    }"#;
    let pkg = parse_program_lenient(src).expect("lenient parse");
    let verifier = Verifier::new(&pkg, "pre.lt");
    let obs: BTreeMap<String, Obligation> = verifier
        .verify_all_smts()
        .into_iter()
        .map(|o| (o.id.clone(), o))
        .collect();
    let f = obs.get("pre_demo.f#ensures[0]").expect("f ensures");
    assert_eq!(f.status, Status::Unknown);
    assert_eq!(f.reason.as_deref(), Some("unknown: nonlinear"));
    let g = obs.get("pre_demo.g#ensures[0]").expect("g ensures");
    assert_eq!(g.status, Status::Unknown);
    assert_eq!(g.reason.as_deref(), Some("unknown: nonlinear"));
}

#[test]
fn parser_accepts_typed_lambda_and_limits_call() {
    let src = r#"
model_demo :: package {
  S :: struct {
    a: I64
  }
  A :: enum {
    One
    Two
  }
  m :: verify.model {
    state: S
    action: A
    init: [S(a: 1)]
    actions: (s: S) => [A.One, A.Two]
    step: (s: S, a: A) => if a == A.One { Some(S(a: s.a)) } else { None }
    check: (s: S) => s.a == 1
    limits: Limits(max_states: 50, max_depth: 10)
  }
}
"#;
    let pkg = lt_verify::parse_program(src).expect("parse model");
    assert_eq!(pkg.models.len(), 1);
    assert_eq!(pkg.models[0].max_states, Some(50));
    assert_eq!(pkg.models[0].max_depth, Some(10));
}

#[test]
fn spec_hash_strips_comments_without_merging_tokens() {
    let a = lt_verify::hash::spec_hash("a//c\nb");
    let b = lt_verify::hash::spec_hash("a\nb");
    let c = lt_verify::hash::spec_hash("ab");
    assert_eq!(a, b);
    assert_ne!(a, c);
}
