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
use std::sync::Mutex;

static COUNTER: AtomicUsize = AtomicUsize::new(0);
static HARNESS_LOCK: Mutex<()> = Mutex::new(());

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

fn find_harness(dir: &std::path::Path, target: &str) -> PathBuf {
    let entries = fs::read_dir(dir).unwrap();
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let ok = match target {
            "ts" => name.starts_with("verify_") && name.ends_with(".test.ts"),
            "py" => name.starts_with("test_verify_") && name.ends_with(".py"),
            "go" => name.starts_with("verify_") && name.ends_with("_test.go"),
            "c" => name.starts_with("verify_") && name.ends_with(".c"),
            "rs" => name.starts_with("verify_") && name.ends_with(".rs"),
            _ => false,
        };
        if ok {
            return p;
        }
    }
    panic!("no {} harness found in {}", target, dir.display());
}

fn run_generated_harness(
    target: &str,
    target_dir: &std::path::Path,
    generated: &std::path::Path,
    extra_env: Option<(&str, &str)>,
) -> Option<std::process::Output> {
    let _harness_guard = HARNESS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _file_lock = if target == "rs" {
        Some(lt_verify::harness::acquire_harness_lock().expect("acquire rust harness file lock"))
    } else {
        None
    };
    let build_cmd = |cmd: &mut Command| {
        if let Some((k, v)) = extra_env {
            cmd.env(k, v);
        }
        cmd.current_dir(target_dir);
    };
    let output = match target {
        "ts" => {
            let mut cmd = Command::new("node");
            cmd.arg("--experimental-strip-types")
                .arg("--test")
                .arg(generated)
                .env_remove("NODE_TEST_CONTEXT");
            build_cmd(&mut cmd);
            cmd.output()
        }
        "py" => {
            let mut cmd = Command::new("python3");
            cmd.arg(generated);
            build_cmd(&mut cmd);
            cmd.output()
        }
        "go" => {
            let mut cmd = Command::new("go");
            cmd.arg("test")
                .arg("-v")
                .arg(generated.file_name().unwrap());
            build_cmd(&mut cmd);
            cmd.output()
        }
        "c" => {
            let exe = target_dir.join("verify_c_harness");
            let mut sources: Vec<PathBuf> = fs::read_dir(target_dir)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.extension().and_then(|s| s.to_str()) == Some("c")
                        && p.file_name() != generated.file_name()
                })
                .collect();
            sources.sort();
            let compile = Command::new("cc")
                .args(["-std=c11", "-I"])
                .arg(target_dir)
                .arg(generated)
                .args(&sources)
                .arg("-lm")
                .arg("-o")
                .arg(&exe)
                .output()
                .unwrap();
            if !compile.status.success() {
                panic!(
                    "cc compile failed: {}{}",
                    String::from_utf8_lossy(&compile.stdout),
                    String::from_utf8_lossy(&compile.stderr)
                );
            }
            let mut cmd = Command::new(&exe);
            build_cmd(&mut cmd);
            cmd.output()
        }
        "rs" => {
            let stem = generated
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("verify_test");
            let mut cmd = Command::new("cargo");
            cmd.env("CARGO_BUILD_JOBS", "1")
                .env("CARGO_INCREMENTAL", "0")
                .env("CARGO_PROFILE_TEST_DEBUG", "0")
                .env("CARGO_PROFILE_DEV_DEBUG", "0")
                .arg("test")
                .arg("--manifest-path")
                .arg(target_dir.join("Cargo.toml"))
                .arg("--test")
                .arg(stem)
                .arg("--")
                .arg("--nocapture");
            build_cmd(&mut cmd);
            cmd.output()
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
        "rs" => has_tool("cargo", "--version"),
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
      Month :: refine U8 where self >= 1 && self <= 12
      check_ok :: api (n: U8) -> Option<Month> { check_month(n) }
    

  expose { Month, check_ok }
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
    assert!(content.contains("mulberry32"));
    assert!(content.contains("ltvGen"));
    assert!(content.contains("ltvShrinkValue"));
    assert!(content.contains("LT_VERIFY_RESULT"));
    assert!(content.contains("./src/refine_demo.ts"));
    assert!(!content.contains("LT_VERIFY_BIN"));
    assert!(!content.contains("spawnSync"));
    assert!(!content.contains("--level"));
    if has_node() {
        let run = run_generated_harness("ts", &dir.join("ts"), &generated, None).unwrap();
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
        let run2 = run_generated_harness("ts", &dir2.join("ts"), &generated2, None).unwrap();
        assert!(
            !run2.status.success(),
            "generated contracts test should fail on broken_clamp"
        );
        assert!(String::from_utf8_lossy(&run2.stdout).contains("broken_clamp"));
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
        assert!(content.contains("mulberry32"));
        assert!(content.contains("ltvGen"));
        assert!(content.contains("ltvShrinkValue"));
        assert!(content.contains("LT_VERIFY_RESULT"));
        assert!(content.contains("refine_demo"));
        assert!(content.contains("25"));
        assert!(content.contains("failed"));
        assert!(!content.contains("LT_VERIFY_BIN"));
        assert!(!content.contains("spawnSync"));
        assert!(!content.contains("--json"));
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

    let runtime_py = cli(&[
        "-t",
        "py",
        "--level",
        "contracts",
        "--seeds",
        "25",
        "--json",
        &refine,
    ]);
    if target_tool_available("py") {
        assert_eq!(
            runtime_py.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&runtime_py.stderr)
        );
        let out = String::from_utf8_lossy(&runtime_py.stdout);
        assert!(out.contains("\"target\": \"py\""), "{out}");
        assert!(out.contains("refine_demo.mk_month#requires[0]"), "{out}");
    }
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
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!("{} toolchain unavailable; skipping harness run", target);
            continue;
        }
        let target_dir = dir.join(target);
        let generated = find_harness(&target_dir, target);
        let out = run_generated_harness(target, &target_dir, &generated, None).unwrap();
        assert!(
            out.status.success(),
            "{} harness failed on weird source path: {}{}",
            target,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
        .replace("\\#", "#");
        assert!(
            combined.contains("LT_VERIFY_RESULT "),
            "{target}: {combined}"
        );
        assert!(
            combined.contains("refine_demo.mk_month#requires[0]"),
            "{target}: {combined}"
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
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping failing harness run",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        let generated = find_harness(&target_dir, target);
        let out = run_generated_harness(target, &target_dir, &generated, None).unwrap();
        assert!(
            !out.status.success(),
            "{} harness should fail on failed obligations: {}{}",
            target,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
        .replace("\\#", "#");
        assert!(
            combined.contains("\"status\":\"failed\""),
            "{target}: {combined}"
        );
        assert!(
            combined.contains("private_fail.broken#ensures[0]"),
            "{target}: {combined}"
        );
    }
}

#[test]
fn tier3_truncating_division_not_linearized_unsoundly() {
    let by = check_smt(
        r#"
    div_demo :: package {
      div2 :: api (x: I64) -> I64
        ensures out == x
      { (x / 2) * 2 }
      half7 :: api () -> I64
        ensures out == 3
      { 7 / 2 }
      modconst :: api () -> I64
        ensures out == -1
      { -7 % 2 }
    

  expose { div2, half7, modconst }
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
      bad_empty :: api (n: I64) -> M {}
    

  expose { bad_empty }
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
      Color :: api enum {
        Red
        Blue
      } invariant self == Color.Red
      use_color :: api (c: Color) -> I64
        ensures out == 0
      { 0 }
      check_ok :: api (c: Color) -> Option<Color> { check_color(c) }
    

  expose { Color, check_ok, use_color }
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
      f :: api (m: M) -> U8
        ensures out == m
      { m }
      g :: api (x: I64) -> I64
        assume x * x >= 0
        ensures out == x
      { x }
    

  expose { f, g }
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

#[test]
fn harness_result_protocol_parser_handles_node_tap_prefix_and_escapes() {
    let output = concat!(
        "# LT_VERIFY_RESULT {\"obligation_id\":\"p.f\\#requires[0]\",\"target\":\"ts\",\"status\":\"tested\",\"seed\":7,\"attempts\":3,\"accepted\":2,\"min_accepted\":1,\"witness_input\":{\"x\":\"4\"}}\n",
        "LT_VERIFY_RESULT {\"obligation_id\":\"p.f#ensures[0]\",\"target\":\"py\",\"status\":\"failed\",\"seed\":7,\"attempts\":3,\"accepted\":2,\"min_accepted\":1,\"shrunk_input\":{\"x\":\"0\"},\"reason\":\"under-sampled\"}\n",
        "noise\n"
    );
    let parsed = lt_verify::harness::parse_result_lines(output);
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].obligation_id, "p.f#requires[0]");
    assert_eq!(parsed[0].target, "ts");
    assert_eq!(parsed[0].status, "tested");
    assert_eq!(parsed[0].accepted, 2);
    assert_eq!(parsed[0].min_accepted, 1);
    assert!(parsed[0].witness_input.is_some());
    assert_eq!(parsed[1].obligation_id, "p.f#ensures[0]");
    assert_eq!(parsed[1].status, "failed");
    assert_eq!(parsed[1].reason.as_deref(), Some("under-sampled"));
    assert!(parsed[1].shrunk_input.is_some());
}

#[cfg(unix)]
#[test]
fn harness_runner_error_and_unavailable_map_to_unknown_reasons() {
    use std::os::unix::fs::PermissionsExt;
    let refine = fixture("refine.lt");

    let empty = temp_dir("lt-verify-no-tools");
    let unavailable = Command::new(env!("CARGO_BIN_EXE_lt-verify"))
        .args([
            "--json",
            "--level",
            "contracts",
            "--seeds",
            "5",
            "-t",
            "py",
            &refine,
        ])
        .env("PATH", &empty)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&unavailable.stdout);
    assert!(out.contains("\"status\": \"unknown\""), "{out}");
    assert!(out.contains("unknown: runner-unavailable"), "{out}");
    assert!(out.contains("refine_demo.mk_month#requires[0]"), "{out}");

    let fake_dir = temp_dir("lt-verify-fake-python");
    let fake = fake_dir.join("python3");
    fs::write(&fake, "#!/bin/sh\nexit 1\n").unwrap();
    let mut perms = fs::metadata(&fake).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&fake, perms).unwrap();
    let crashed = Command::new(env!("CARGO_BIN_EXE_lt-verify"))
        .args([
            "--json",
            "--level",
            "contracts",
            "--seeds",
            "5",
            "-t",
            "py",
            &refine,
        ])
        .env("PATH", &fake_dir)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&crashed.stdout);
    assert!(out.contains("\"status\": \"unknown\""), "{out}");
    assert!(out.contains("unknown: runner-error"), "{out}");
    assert!(!out.contains("runner-unavailable"), "{out}");
}

#[test]
fn native_harness_cross_target_candidate_sequence_is_golden() {
    let expected = [
        "[\"-4\",\"5\",true,\"a\"]",
        "[\"-3\",\"6\",false,\"\"]",
        "[\"-3\",\"20\",false,\"\"]",
        "[\"-4\",\"2\",false,\"a\"]",
    ];
    let dir = temp_dir("lt-verify-conformance");
    let out = Command::new(env!("CARGO_BIN_EXE_lt-verify"))
        .args([
            "--emit-tests",
            "-t",
            "all",
            "--seeds",
            "20",
            "--out",
            &dir.to_string_lossy(),
            "tests/fixtures/tier1_conformance.lt",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "emit failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!("{} toolchain unavailable; skipping conformance run", target);
            continue;
        }
        let target_dir = dir.join(target);
        let harness = find_harness(&target_dir, target);
        let run = run_generated_harness(
            target,
            &target_dir,
            &harness,
            Some(("LT_VERIFY_DUMP_CANDIDATES", "4")),
        )
        .unwrap();
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        assert!(run.status.success(), "{target} dump failed: {combined}");
        let candidates = lt_verify::harness::parse_candidate_lines(&combined)
            .into_iter()
            .map(|j| j.to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            candidates,
            expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "{target} candidate sequence diverged: {combined}"
        );
    }
}

fn harness_result<'a>(
    results: &'a [lt_verify::harness::HarnessResult],
    id: &str,
) -> &'a lt_verify::harness::HarnessResult {
    results
        .iter()
        .find(|r| r.obligation_id == id)
        .unwrap_or_else(|| panic!("missing harness result {id}"))
}

#[test]
fn native_harness_u64_above_i64_preserved_across_targets() {
    let src = r#"u64_probe :: package {
  bad :: api (x: U64) -> U64
    ensures out < 5
  { 18446744073709551615 }

  max_echo :: api () -> U64
    ensures out == 18446744073709551615
  { 18446744073709551615 }

  expose { bad, max_echo }
}
"#;
    let file = temp_file("u64-probe.lt", src);
    let file_s = file.to_string_lossy().to_string();
    let dir = temp_dir("lt-verify-u64-native");
    let emit = cli(&[
        "--emit-tests",
        "-t",
        "all",
        "--seeds",
        "20",
        "--out",
        &dir.to_string_lossy(),
        &file_s,
    ]);
    assert_eq!(
        emit.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!("{} toolchain unavailable; skipping U64 harness run", target);
            continue;
        }
        let target_dir = dir.join(target);
        let harness = find_harness(&target_dir, target);
        let out = run_generated_harness(target, &target_dir, &harness, None).unwrap();
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let results = lt_verify::harness::parse_result_lines(&combined);
        assert_eq!(
            harness_result(&results, "u64_probe.bad#ensures[0]").status,
            "failed",
            "{target}: {combined}"
        );
        assert_eq!(
            harness_result(&results, "u64_probe.max_echo#ensures[0]").status,
            "tested",
            "{target}: {combined}"
        );
    }
}

#[test]
fn native_harness_zero_arg_conformance_and_candidate_dump() {
    let src = r#"zero_probe :: package {
  get :: api () -> I64
    ensures out == 0
  { 0 }

  broken :: () -> I64
    ensures out == 0
  { 1 }

  expose { get }
}
"#;
    let file = temp_file("zero-probe.lt", src);
    let file_s = file.to_string_lossy().to_string();
    let dir = temp_dir("lt-verify-zero-args");
    let emit = cli(&[
        "--emit-tests",
        "-t",
        "all",
        "--seeds",
        "20",
        "--out",
        &dir.to_string_lossy(),
        &file_s,
    ]);
    assert_eq!(
        emit.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping zero-arg harness run",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        let harness = find_harness(&target_dir, target);
        let out = run_generated_harness(target, &target_dir, &harness, None).unwrap();
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let results = lt_verify::harness::parse_result_lines(&combined);
        assert_eq!(
            harness_result(&results, "zero_probe.get#ensures[0]").status,
            "tested",
            "{target}: {combined}"
        );
        assert_eq!(
            harness_result(&results, "zero_probe.broken#ensures[0]").status,
            "failed",
            "{target}: {combined}"
        );

        let dump = run_generated_harness(
            target,
            &target_dir,
            &harness,
            Some(("LT_VERIFY_DUMP_CANDIDATES", "2")),
        )
        .unwrap();
        let dump_out = format!(
            "{}{}",
            String::from_utf8_lossy(&dump.stdout),
            String::from_utf8_lossy(&dump.stderr)
        );
        let candidates = lt_verify::harness::parse_candidate_lines(&dump_out);
        assert_eq!(
            candidates.iter().map(|j| j.to_string()).collect::<Vec<_>>(),
            vec!["[]".to_string(), "[]".to_string()],
            "{target} zero-arg candidates: {dump_out}"
        );
    }
}

#[test]
fn native_harness_rust_keyword_procedure_uses_raw_identifiers() {
    let src = r#"kw_probe :: package {
  async :: (x: I64) -> I64
    ensures out == x
  { x }

  try :: (x: I64) -> I64
    ensures out == x
  { x }

  box :: (x: I64) -> I64
    ensures out == x
  { x }

  yield :: (x: I64) -> I64
    ensures out == x
  { x }
}
"#;
    let file = temp_file("kw-probe.lt", src);
    let file_s = file.to_string_lossy().to_string();
    let dir = temp_dir("lt-verify-rs-keywords");
    let emit = cli(&[
        "--emit-tests",
        "-t",
        "rs",
        "--seeds",
        "20",
        "--out",
        &dir.to_string_lossy(),
        &file_s,
    ]);
    assert_eq!(
        emit.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let target_dir = dir.join("rs");
    let harness = find_harness(&target_dir, "rs");
    let content = fs::read_to_string(&harness).unwrap();
    assert!(content.contains("kw_probe::r#async"), "{content}");
    assert!(content.contains("kw_probe::r#try"), "{content}");
    assert!(content.contains("kw_probe::r#box"), "{content}");
    assert!(content.contains("kw_probe::r#yield"), "{content}");
    if target_tool_available("rs") {
        let out = run_generated_harness("rs", &target_dir, &harness, None).unwrap();
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let results = lt_verify::harness::parse_result_lines(&combined);
        for name in ["async", "try", "box", "yield"] {
            assert_eq!(
                harness_result(&results, &format!("kw_probe.{name}#ensures[0]")).status,
                "tested",
                "{combined}"
            );
        }
    }
}

#[test]
fn native_harness_python_private_lt_procedure_uses_renamed_symbol() {
    let src = r#"py_probe :: package {
  lt :: (x: I64) -> I64
    ensures out == x
  { x }

  lt_2 :: (x: I64) -> I64
    ensures out == x
  { x }
}
"#;
    let file = temp_file("py-probe.lt", src);
    let file_s = file.to_string_lossy().to_string();
    let dir = temp_dir("lt-verify-py-lt");
    let emit = cli(&[
        "--emit-tests",
        "-t",
        "py",
        "--seeds",
        "20",
        "--out",
        &dir.to_string_lossy(),
        &file_s,
    ]);
    assert_eq!(
        emit.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let target_dir = dir.join("py");
    let harness = find_harness(&target_dir, "py");
    let content = fs::read_to_string(&harness).unwrap();
    assert!(content.contains("._lt_3("), "{content}");
    assert!(content.contains("._lt_2("), "{content}");
    if target_tool_available("py") {
        let out = run_generated_harness("py", &target_dir, &harness, None).unwrap();
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let results = lt_verify::harness::parse_result_lines(&combined);
        assert_eq!(
            harness_result(&results, "py_probe.lt#ensures[0]").status,
            "tested",
            "{combined}"
        );
        assert_eq!(
            harness_result(&results, "py_probe.lt_2#ensures[0]").status,
            "tested",
            "{combined}"
        );
    }
}

#[test]
fn emit_tests_tolerates_predicate_support_diagnostics_in_mixed_file() {
    let src = r#"mixed_probe :: package {
  Bad :: api refine U8 where if self > 0 { self <= 12 } else { false }

  good :: api (x: I64) -> I64
    ensures out == x
  { x }

  expose { Bad, good }
}
"#;
    let file = temp_file("mixed-probe.lt", src);
    let file_s = file.to_string_lossy().to_string();
    let dir = temp_dir("lt-verify-mixed-emit");
    let emit = cli(&[
        "--emit-tests",
        "-t",
        "all",
        "--seeds",
        "20",
        "--out",
        &dir.to_string_lossy(),
        &file_s,
    ]);
    assert_eq!(
        emit.status.code(),
        Some(0),
        "mixed predicate-support file should still emit: {}{}",
        String::from_utf8_lossy(&emit.stdout),
        String::from_utf8_lossy(&emit.stderr)
    );
    for target in ["ts", "py", "go", "c", "rs"] {
        let target_dir = dir.join(target);
        let harness = find_harness(&target_dir, target);
        let content = fs::read_to_string(&harness).unwrap();
        assert!(content.contains("mixed_probe.good#ensures[0]"), "{target}");
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping mixed harness run",
                target
            );
            continue;
        }
        let out = run_generated_harness(target, &target_dir, &harness, None).unwrap();
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let results = lt_verify::harness::parse_result_lines(&combined);
        assert_eq!(
            harness_result(&results, "mixed_probe.good#ensures[0]").status,
            "tested",
            "{target}: {combined}"
        );
    }
}

#[test]
fn emit_tests_drops_generic_public_invariants_when_tolerating_diagnostics() {
    let src = r#"generic_mixed :: package {
  Box<T> :: api struct { value: T } invariant self.value == self.value

  good :: api (x: I64) -> I64
    ensures out == x
  { x }

  expose { Box, good }
}
"#;
    let file = temp_file("generic-mixed.lt", src);
    let file_s = file.to_string_lossy().to_string();
    let dir = temp_dir("lt-verify-generic-mixed-emit");
    let emit = cli(&[
        "--emit-tests",
        "-t",
        "rs",
        "--seeds",
        "20",
        "--out",
        &dir.to_string_lossy(),
        &file_s,
    ]);
    assert_eq!(
        emit.status.code(),
        Some(0),
        "generic invariant mixed file should still emit: {}{}",
        String::from_utf8_lossy(&emit.stdout),
        String::from_utf8_lossy(&emit.stderr)
    );
    let target_dir = dir.join("rs");
    let lib = fs::read_to_string(target_dir.join("src/lib.rs")).unwrap();
    assert!(
        !lib.contains("check_box"),
        "generic invariant must not emit check_box<T>: {lib}"
    );
    let harness = find_harness(&target_dir, "rs");
    let content = fs::read_to_string(&harness).unwrap();
    assert!(
        content.contains("generic_mixed.good#ensures[0]"),
        "{content}"
    );
}

#[test]
fn native_harness_composite_conformance_candidates_and_statuses() {
    let expected = [
        "[\"4\",\"0\",[\"5\"],{\"a\":\"4\",\"b\":false},\"Color.Red\",\"8\",\"20\"]",
        "[\"2\",\"-10\",[],{\"a\":\"3\",\"b\":false},{\"Rgb\":[\"3\",\"0\"]},\"10\",\"1\"]",
        "[\"4\",\"5\",[],{\"a\":\"2\",\"b\":true},\"Color.Red\",\"-8\",\"5\"]",
        "[\"2\",{\"Err\":\"2\"},[\"0\"],{\"a\":\"0\",\"b\":false},\"Color.Red\",\"-10\",\"10\"]",
    ];
    // The Rust property sampler is the golden reference for the shared
    // mulberry32 sequence over composite types.
    let src = fs::read_to_string(fixture("tier1_composites.lt")).unwrap();
    let pkg = lt_verify::frontend::parse_program(&src).expect("parse fixtures");
    let golden = lt_verify::property::candidate_sequence(
        &pkg,
        "combo",
        "tests/fixtures/tier1_composites.lt",
        4,
    )
    .expect("rust candidate sequence");
    let golden = golden
        .into_iter()
        .map(|args| {
            let vals: Vec<String> = args
                .iter()
                .map(|v| lt_verify::runtime::value_to_json(v).to_string())
                .collect();
            format!("[{}]", vals.join(","))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        golden,
        expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        "golden composite candidate sequence drifted"
    );

    let dir = temp_dir("lt-verify-composite-conformance");
    let out = Command::new(env!("CARGO_BIN_EXE_lt-verify"))
        .args([
            "--emit-tests",
            "-t",
            "all",
            "--seeds",
            "30",
            "--out",
            &dir.to_string_lossy(),
            "tests/fixtures/tier1_composites.lt",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "emit failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping composite conformance",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        let harness = find_harness(&target_dir, target);
        let dump = run_generated_harness(
            target,
            &target_dir,
            &harness,
            Some(("LT_VERIFY_DUMP_CANDIDATES", "4")),
        )
        .unwrap();
        let dump_out = format!(
            "{}{}",
            String::from_utf8_lossy(&dump.stdout),
            String::from_utf8_lossy(&dump.stderr)
        );
        assert!(
            dump.status.success(),
            "{target} composite dump failed: {dump_out}"
        );
        let candidates = lt_verify::harness::parse_candidate_lines(&dump_out)
            .into_iter()
            .map(|j| j.to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            candidates,
            expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "{target} composite candidates diverged: {dump_out}"
        );

        let run = run_generated_harness(target, &target_dir, &harness, None).unwrap();
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        assert!(
            run.status.success(),
            "{target} composite harness failed: {combined}"
        );
        let results = lt_verify::harness::parse_result_lines(&combined);
        for id in [
            "composites.combo#ensures[0]",
            "composites.option_echo#ensures[0]",
            "composites.result_ok#ensures[0]",
            "composites.list_echo#ensures[0]",
            "composites.pair_echo#requires[0]",
            "composites.pair_echo#ensures[0]",
            "composites.color_echo#ensures[0]",
            "composites.wide_echo#ensures[0]",
            "composites.u128_max#ensures[0]",
            "composites.numerr_echo#ensures[0]",
            "composites.option_ctor#ensures[0]",
            "composites.color_ctor#ensures[0]",
            "composites.empty_list#ensures[0]",
        ] {
            assert_eq!(
                harness_result(&results, id).status,
                "tested",
                "{target} {id}: {combined}"
            );
        }
        assert_eq!(
            harness_result(&results, "composites.hidden#requires[0]").status,
            "assumed",
            "{target}: {combined}"
        );
        assert_eq!(
            harness_result(&results, "composites.hidden#ensures[0]").status,
            "assumed",
            "{target}: {combined}"
        );
        // Structured witness JSON is preserved for composite api parameters.
        let pair = harness_result(&results, "composites.pair_echo#ensures[0]");
        let witness = pair
            .witness_input
            .as_ref()
            .expect("composite witness")
            .to_string();
        assert!(
            witness.contains("\"p\"") && witness.contains("\"a\"") && witness.contains("\"b\""),
            "{target} composite witness: {witness}"
        );
    }
}

#[test]
fn native_harness_composite_failing_shrink_case() {
    let src = r#"shrink_probe :: package {
  list { List } :: use "std"
  CompositePair :: api struct {
    a: I64
    b: Bool
  }

  Color :: api enum {
    Red
    Rgb(U8, U8)
  }

  bad_pair :: api (p: CompositePair) -> I64
    requires p.a >= 0
    ensures out == 99
  { 0 }

  bad_list :: api (xs: List<I64>) -> I64
    ensures out == 99
  { 0 }

  bad_color :: api (c: Color) -> I64
    ensures out == 99
  { 0 }

  expose { Color, CompositePair, bad_color, bad_list, bad_pair }
}
"#;
    let file = temp_file("shrink-probe.lt", src);
    let file_s = file.to_string_lossy().to_string();
    let dir = temp_dir("lt-verify-composite-shrink");
    let emit = cli(&[
        "--emit-tests",
        "-t",
        "all",
        "--seeds",
        "20",
        "--out",
        &dir.to_string_lossy(),
        &file_s,
    ]);
    assert_eq!(
        emit.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping composite shrink check",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        let harness = find_harness(&target_dir, target);
        let out = run_generated_harness(target, &target_dir, &harness, None).unwrap();
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let results = lt_verify::harness::parse_result_lines(&combined);
        let pair = harness_result(&results, "shrink_probe.bad_pair#ensures[0]");
        assert_eq!(pair.status, "failed", "{target}: {combined}");
        assert_eq!(
            pair.shrunk_input.as_ref().map(|j| j.to_string()).as_deref(),
            Some("{\"p\":{\"a\":\"0\",\"b\":false}}"),
            "{target} shrunk pair: {combined}"
        );
        let list = harness_result(&results, "shrink_probe.bad_list#ensures[0]");
        assert_eq!(list.status, "failed", "{target}: {combined}");
        assert_eq!(
            list.shrunk_input.as_ref().map(|j| j.to_string()).as_deref(),
            Some("{\"xs\":[]}"),
            "{target} shrunk list: {combined}"
        );
        let color = harness_result(&results, "shrink_probe.bad_color#ensures[0]");
        assert_eq!(color.status, "failed", "{target}: {combined}");
        let shrunk = color
            .shrunk_input
            .as_ref()
            .map(|j| j.to_string())
            .unwrap_or_default();
        assert!(
            shrunk.contains("\"c\":\"Color.Red\"") || shrunk.contains("\"c\":{\"Rgb\":"),
            "{target} shrunk color: {shrunk}"
        );
    }
}

#[test]
fn native_harness_composite_fallback_for_remaining_gaps() {
    let src = r#"fallback_probe :: package {
  dict { Dict }, map { Map }, set { Set } :: use "std"
  FallbackPair :: api struct {
    a: I64
  }

  good :: api (p: FallbackPair) -> I64
    ensures out == p.a
  { p.a }

  map_echo :: api (m: Map<I64, I64>) -> I64
    ensures true
  { 0 }

  dict_echo :: api (d: Dict<I64>) -> I64
    ensures true
  { 0 }

  set_echo :: api (s: Set<I64>) -> I64
    ensures true
  { 0 }

  dec_echo :: api (d: Decimal<1>) -> I64
    ensures true
  { 0 }

  ascii_echo :: api (s: Ascii) -> Ascii
    ensures out == s
  { s }

  expose { FallbackPair, ascii_echo, dec_echo, dict_echo, good, map_echo, set_echo }
}
"#;
    let file = temp_file("fallback-probe.lt", src);
    let file_s = file.to_string_lossy().to_string();
    let pkg = lt_verify::frontend::parse_program(src).expect("parse fallback fixture");
    let ir = lt_verify::harness::compile_ir(std::slice::from_ref(&file_s))
        .expect("compile fallback fixture");
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec = lt_verify::harness::build_harness_spec(target, &pkg, &file_s, &ir, 20, 2);
        assert!(
            spec.supported_ids
                .iter()
                .any(|id| id.contains("fallback_probe.good")),
            "{target} should support composite struct procedure"
        );
        for name in ["map_echo", "dict_echo", "set_echo"] {
            assert!(
                spec.supported_ids
                    .iter()
                    .any(|id| id.contains(&format!("fallback_probe.{name}"))),
                "{target} should now support native public {name}: skipped {:?}",
                spec.skipped_ids
            );
            assert!(
                !spec
                    .skipped_ids
                    .iter()
                    .any(|id| id.contains(&format!("fallback_probe.{name}"))),
                "{target} should not keep {name} on fallback"
            );
        }
        let dec_skipped = spec
            .skipped_ids
            .iter()
            .any(|id| id.contains("fallback_probe.dec_echo"));
        assert!(dec_skipped, "{target} must keep Decimal on fallback");
        let ascii_skipped = spec
            .skipped_ids
            .iter()
            .any(|id| id.contains("fallback_probe.ascii_echo"));
        assert!(!ascii_skipped, "{target} supports Ascii");
    }
    // Map/Dict/Set are staged natively; only genuinely unsupported types stay
    // on the Rust engine fallback with `unknown: unsupported-construct`.
    let run = run_levels(&file_s, contracts_only(), Some(10), false);
    for name in ["map_echo", "dict_echo", "set_echo"] {
        let ob = by_id(
            &run.receipt.obligations,
            &format!("fallback_probe.{name}#ensures[0]"),
        );
        assert_ne!(
            ob.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "{name} must be staged natively, not kept on the Rust fallback"
        );
        assert!(ob.targets.as_ref().is_some_and(|t| !t.is_empty()));
    }
    let dec = by_id(
        &run.receipt.obligations,
        "fallback_probe.dec_echo#ensures[0]",
    );
    if dec.status == Status::Unknown {
        assert_eq!(
            dec.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "Decimal must stay on the Rust fallback"
        );
    }
    assert!(dec.targets.as_ref().is_some_and(|t| !t.is_empty()));
}

#[cfg(unix)]
#[test]
fn verify_contracts_stages_native_composite_harness_instead_of_fallback() {
    let empty = temp_dir("lt-verify-composite-no-tools");
    let fixture = fixture("tier1_composites.lt");
    let out = Command::new(env!("CARGO_BIN_EXE_lt-verify"))
        .args([
            "--json",
            "--level",
            "contracts",
            "--seeds",
            "20",
            "-t",
            "py",
            &fixture,
        ])
        .env("PATH", &empty)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&out.stdout);
    assert!(out.contains("\"status\": \"unknown\""), "{out}");
    assert!(out.contains("unknown: runner-unavailable"), "{out}");
    assert!(out.contains("composites.combo#ensures[0]"), "{out}");
    assert!(out.contains("\"target\": \"py\""), "{out}");
}

fn emit_fixture_all_targets(fixture_name: &str, seeds: &str) -> PathBuf {
    let dir = temp_dir(&format!("lt-verify-{}", fixture_name));
    let rel = format!("tests/fixtures/{}", fixture_name);
    let out = Command::new(env!("CARGO_BIN_EXE_lt-verify"))
        .args([
            "--emit-tests",
            "-t",
            "all",
            "--seeds",
            seeds,
            "--out",
            &dir.to_string_lossy(),
            &rel,
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "emit failed for {}: {}{}",
        fixture_name,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    dir
}

fn run_target_harness_text(
    target: &str,
    target_dir: &std::path::Path,
    extra_env: Option<(&str, &str)>,
) -> (String, std::process::Output) {
    let harness = find_harness(target_dir, target);
    let out = run_generated_harness(target, target_dir, &harness, extra_env).unwrap();
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (combined, out)
}

#[test]
fn native_harness_indexing_contracts_are_option_across_targets() {
    let dir = emit_fixture_all_targets("tier1_indexing.lt", "20");
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping indexing harness",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        let (dump_text, dump) = run_target_harness_text(
            target,
            &target_dir,
            Some(("LT_VERIFY_DUMP_CANDIDATES", "20")),
        );
        assert!(
            dump.status.success(),
            "{target} index dump failed: {dump_text}"
        );
        let candidates = lt_verify::harness::parse_candidate_lines(&dump_text);
        let has_empty = candidates.iter().any(|j| {
            matches!(j, Json::Arr(args) if args.len() == 1 && matches!(&args[0], Json::Arr(xs) if xs.is_empty()))
        });
        let has_nonempty = candidates.iter().any(|j| {
            matches!(j, Json::Arr(args) if args.len() == 1 && matches!(&args[0], Json::Arr(xs) if !xs.is_empty()))
        });
        assert!(
            has_empty && has_nonempty,
            "{target} indexing candidates must cover empty and non-empty lists: {dump_text}"
        );

        let (text, _out) = run_target_harness_text(target, &target_dir, None);
        let results = lt_verify::harness::parse_result_lines(&text);
        for suffix in ["#ensures[0]", "#ensures[1]", "#ensures[2]"] {
            let id = format!("indexing_probe.index_contracts{suffix}");
            assert_eq!(
                harness_result(&results, &id).status,
                "tested",
                "{target} {id}: {text}"
            );
        }
        // Option semantics must not make `Some(7) != Some(7)` evaluate true.
        assert_eq!(
            harness_result(&results, "indexing_probe.index_negative#ensures[0]").status,
            "failed",
            "{target} negative indexing contract: {text}"
        );
    }
}

#[test]
fn native_harness_mixed_clause_statuses_are_independent_across_targets() {
    let dir = emit_fixture_all_targets("tier1_mixed_clauses.lt", "20");
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping mixed-clause harness",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        let (text, _out) = run_target_harness_text(target, &target_dir, None);
        let results = lt_verify::harness::parse_result_lines(&text);
        for (id, expected) in [
            ("mixed_clauses.mixed_ensures#ensures[0]", "tested"),
            ("mixed_clauses.mixed_ensures#ensures[1]", "failed"),
            ("mixed_clauses.mixed_requires#requires[0]", "tested"),
            ("mixed_clauses.mixed_requires#requires[1]", "failed"),
        ] {
            assert_eq!(
                harness_result(&results, id).status,
                expected,
                "{target} {id}: {text}"
            );
        }
    }
}

#[test]
fn native_harness_rounding_enums_convert_across_targets() {
    let dir = emit_fixture_all_targets("tier1_rounding.lt", "20");
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping rounding harness",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        if target == "ts" || target == "py" {
            let harness = find_harness(&target_dir, target);
            let content = fs::read_to_string(&harness).unwrap();
            assert!(
                content.contains("ltvrt.Rounding"),
                "{target} harness must resolve Rounding through the runtime: {content}"
            );
            assert!(
                !content.contains("mod0.Rounding"),
                "{target} harness must not reference the generated module for Rounding"
            );
        }
        let (text, _out) = run_target_harness_text(target, &target_dir, None);
        let results = lt_verify::harness::parse_result_lines(&text);
        for proc in ["rounding_echo", "rounding_const", "rounding_result"] {
            let id = format!("rounding_probe.{proc}#ensures[0]");
            assert_eq!(
                harness_result(&results, &id).status,
                "tested",
                "{target} {id}: {text}"
            );
        }
    }
}

#[test]
fn native_harness_supports_path_len_on_params_and_fields_across_targets() {
    let rel = "tests/fixtures/tier1_len.lt";
    let src = fs::read_to_string(fixture("tier1_len.lt")).unwrap();
    let pkg = parse_program(&src).expect("parse len fixture");
    let ir =
        lt_verify::harness::compile_ir(&[fixture("tier1_len.lt")]).expect("compile len fixture");
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec = lt_verify::harness::build_harness_spec(target, &pkg, rel, &ir, 20, 2);
        assert!(
            spec.supported_ids
                .iter()
                .any(|id| id.contains("len_probe.xs_len#ensures[0]")),
            "{target} must natively support xs.len(): skipped {:?}",
            spec.skipped_ids
        );
        assert!(
            spec.supported_ids
                .iter()
                .any(|id| id.contains("len_probe.bag_len#ensures[0]")),
            "{target} must natively support p.xs.len(): skipped {:?}",
            spec.skipped_ids
        );
        assert!(
            !spec.skipped_ids.iter().any(|id| id.contains("len_probe.")),
            "{target} unexpectedly skipped len fixture: {:?}",
            spec.skipped_ids
        );
    }

    let dir = emit_fixture_all_targets("tier1_len.lt", "20");
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!("{} toolchain unavailable; skipping len harness", target);
            continue;
        }
        let target_dir = dir.join(target);
        let (text, _out) = run_target_harness_text(target, &target_dir, None);
        let results = lt_verify::harness::parse_result_lines(&text);
        for proc in ["xs_len", "bag_len"] {
            let id = format!("len_probe.{proc}#ensures[0]");
            assert_eq!(
                harness_result(&results, &id).status,
                "tested",
                "{target} {id}: {text}"
            );
        }
    }
}

#[test]
fn native_harness_u64_candidate_sequence_is_golden() {
    let rel = "tests/fixtures/tier1_u64.lt";
    let expected = ["[\"5\"]", "[\"20\"]", "[\"8\"]", "[\"20\"]"];
    let src = fs::read_to_string(fixture("tier1_u64.lt")).unwrap();
    let pkg = parse_program(&src).expect("parse u64 fixture");
    let golden = lt_verify::property::candidate_sequence(&pkg, "sample", rel, 4)
        .expect("rust candidate sequence");
    let golden = golden
        .into_iter()
        .map(|args| {
            let vals: Vec<String> = args
                .iter()
                .map(|v| lt_verify::runtime::value_to_json(v).to_string())
                .collect();
            format!("[{}]", vals.join(","))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        golden,
        expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        "golden U64 candidate sequence drifted"
    );

    let dir = emit_fixture_all_targets("tier1_u64.lt", "20");
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping U64 candidate harness",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        let (text, _out) = run_target_harness_text(
            target,
            &target_dir,
            Some(("LT_VERIFY_DUMP_CANDIDATES", "4")),
        );
        let candidates = lt_verify::harness::parse_candidate_lines(&text)
            .into_iter()
            .map(|j| j.to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            candidates,
            expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "{target} U64 candidates diverged: {text}"
        );
    }
}

#[test]
fn native_harness_collection_conformance_candidates_and_statuses() {
    let rel = "tests/fixtures/tier1_collections.lt";
    let expected = [
        r#"[[["Grade.Mid","10"]],[["k0",false]],[]]"#,
        r#"[[["Grade.Mid","4"]],[["k0",false]],[{"a":"5","z":"1"},{"a":"3","z":"2"}]]"#,
        r#"[[["Grade.Low","10"],["Grade.Mid","1"]],[["k0",true],["k1",false]],[]]"#,
        r#"[[["Grade.Low","2"]],[],[]]"#,
    ];
    let src = fs::read_to_string(fixture("tier1_collections.lt")).unwrap();
    let pkg = parse_program(&src).expect("parse collection fixture");
    let golden = lt_verify::property::candidate_sequence(&pkg, "combo", rel, 4)
        .expect("rust collection candidate sequence");
    let golden = golden
        .into_iter()
        .map(|args| {
            let vals: Vec<String> = args
                .iter()
                .map(|v| lt_verify::runtime::value_to_json(v).to_string())
                .collect();
            format!("[{}]", vals.join(","))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        golden,
        expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        "golden collection candidate sequence drifted"
    );

    let dir = emit_fixture_all_targets("tier1_collections.lt", "30");
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping collection conformance",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        let (dump_text, dump) = run_target_harness_text(
            target,
            &target_dir,
            Some(("LT_VERIFY_DUMP_CANDIDATES", "4")),
        );
        assert!(
            dump.status.success(),
            "{target} collection dump failed: {dump_text}"
        );
        let candidates = lt_verify::harness::parse_candidate_lines(&dump_text)
            .into_iter()
            .map(|j| j.to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            candidates,
            expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "{target} collection candidates diverged: {dump_text}"
        );

        let (text, _out) = run_target_harness_text(target, &target_dir, None);
        let results = lt_verify::harness::parse_result_lines(&text);
        for proc in [
            "echo_map",
            "echo_dict",
            "echo_set",
            "nested",
            "combo",
            "map_order",
            "dict_order",
            "set_order",
            "key_order",
            "contract_ops",
        ] {
            let ids: Vec<String> = results
                .iter()
                .filter(|r| r.obligation_id.starts_with(&format!("collections.{proc}#")))
                .map(|r| r.obligation_id.clone())
                .collect();
            assert!(
                !ids.is_empty(),
                "{target} missing obligations for {proc}: {text}"
            );
            for id in ids {
                assert_eq!(
                    harness_result(&results, &id).status,
                    "tested",
                    "{target} {id}: {text}"
                );
            }
        }
        for id in [
            "collections.guarded#requires[0]",
            "collections.guarded#ensures[0]",
        ] {
            assert_eq!(
                harness_result(&results, id).status,
                "assumed",
                "{target} {id}: {text}"
            );
        }
    }
}

#[test]
fn native_harness_collection_failing_shrink_case() {
    let src = r#"shrink_collections :: package {
  dict { Dict }, list { List }, map { Map }, set { Set } :: use "std"
  bad_map :: api (m: Map<I64, I64>) -> I64
    requires m.len() >= 1
    ensures out == 99
  { 0 }

  bad_dict :: api (d: Dict<I64>) -> I64
    requires d.len() >= 1
    ensures out == 99
  { 0 }

  bad_set :: api (s: Set<I64>) -> I64
    requires s.len() >= 1
    ensures out == 99
  { 0 }

  bad_nested :: api (m: Map<I64, List<I64>>) -> I64
    requires m.len() >= 1
    ensures out == 99
  { 0 }

  expose { bad_dict, bad_map, bad_nested, bad_set }
}
"#;
    let file = temp_file("shrink-collections.lt", src);
    let file_s = file.to_string_lossy().to_string();
    let dir = temp_dir("lt-verify-collection-shrink");
    let emit = cli(&[
        "--emit-tests",
        "-t",
        "all",
        "--seeds",
        "20",
        "--out",
        &dir.to_string_lossy(),
        &file_s,
    ]);
    assert_eq!(
        emit.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping collection shrink check",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        let (text, _out) = run_target_harness_text(target, &target_dir, None);
        let results = lt_verify::harness::parse_result_lines(&text);
        for (proc, expected) in [
            ("bad_map", "{\"m\":[[\"0\",\"0\"]]}"),
            ("bad_dict", "{\"d\":[[\"\",\"0\"]]}"),
            ("bad_set", "{\"s\":[\"0\"]}"),
            ("bad_nested", "{\"m\":[[\"0\",[]]]}"),
        ] {
            let id = format!("shrink_collections.{proc}#ensures[0]");
            let res = harness_result(&results, &id);
            assert_eq!(res.status, "failed", "{target} {id}: {text}");
            assert_eq!(
                res.shrunk_input.as_ref().map(|j| j.to_string()).as_deref(),
                Some(expected),
                "{target} {id} shrunk input: {text}"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn verify_contracts_stages_native_collection_harness_instead_of_fallback() {
    let empty = temp_dir("lt-verify-collection-no-tools");
    let fixture = fixture("tier1_collections.lt");
    let out = Command::new(env!("CARGO_BIN_EXE_lt-verify"))
        .args([
            "--json",
            "--level",
            "contracts",
            "--seeds",
            "20",
            "-t",
            "py",
            &fixture,
        ])
        .env("PATH", &empty)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&out.stdout);
    assert!(out.contains("\"status\": \"unknown\""), "{out}");
    assert!(out.contains("unknown: runner-unavailable"), "{out}");
    assert!(out.contains("collections.echo_map#ensures[0]"), "{out}");
    assert!(out.contains("collections.contract_ops#ensures[9]"), "{out}");
    assert!(out.contains("\"target\": \"py\""), "{out}");
    assert!(
        !out.contains("unknown: unsupported-construct"),
        "collection procedures must not stay on the fallback: {out}"
    );
}

fn emit_inline_all_targets(tag: &str, src: &str, seeds: &str) -> PathBuf {
    let file = temp_file(&format!("{tag}.lt"), src);
    let dir = temp_dir(&format!("lt-verify-{tag}"));
    let out = cli(&[
        "--emit-tests",
        "-t",
        "all",
        "--seeds",
        seeds,
        "--out",
        &dir.to_string_lossy(),
        &file.to_string_lossy(),
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "emit failed for {tag}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    dir
}

fn assert_obligations_tested_across_targets(dir: &std::path::Path, tag: &str, ids: &[&str]) {
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!("{} toolchain unavailable; skipping {tag}", target);
            continue;
        }
        let target_dir = dir.join(target);
        let (text, out) = run_target_harness_text(target, &target_dir, None);
        assert!(
            out.status.success(),
            "{target} {tag} harness failed: {text}"
        );
        let results = lt_verify::harness::parse_result_lines(&text);
        for id in ids {
            assert_eq!(
                harness_result(&results, id).status,
                "tested",
                "{target} {id}: {text}"
            );
        }
    }
}

#[test]
fn native_harness_wave11_dict_ordering_and_string_contracts_across_targets() {
    let src = r#"wave11_native :: package {
  map, utf8 :: use "std"
  dict_contract_order :: api () -> Bool
    requires true
    ensures map.empty().insert(["b": 1, "a": 9], 0).insert(["a": 9, "b": 2], 1).keys() == [["b": 1, "a": 9], ["a": 9, "b": 2]]
    ensures ["a": 1, "b": 2] == ["b": 2, "a": 1]
  { true }

  string_get_param :: api (s: Utf8) -> Option<U32>
    requires true
    ensures out == s.get(0)
  { s.get(0) }

  string_get_literal :: api () -> Bool
    requires true
    ensures "ABC".get(0) == Some(65)
    ensures "é".get(0) == Some(233)
    ensures "A".get(1) == None
  { true }

  string_contains_param :: api (s: Utf8) -> Bool
    requires true
    ensures out == s.contains("b")
  { s.contains("b") }

  string_contains_literal :: api () -> Bool
    requires true
    ensures "abc".contains("bc") == true
    ensures "abc".contains("zz") == false
  { true }

  expose { dict_contract_order, string_contains_literal, string_contains_param, string_get_literal, string_get_param }
}"#;
    let dir = emit_inline_all_targets("wave11-native", src, "20");
    assert_obligations_tested_across_targets(
        &dir,
        "wave11 dict/string contracts",
        &[
            "wave11_native.dict_contract_order#ensures[0]",
            "wave11_native.dict_contract_order#ensures[1]",
            "wave11_native.string_get_param#ensures[0]",
            "wave11_native.string_get_literal#ensures[0]",
            "wave11_native.string_get_literal#ensures[1]",
            "wave11_native.string_get_literal#ensures[2]",
            "wave11_native.string_contains_param#ensures[0]",
            "wave11_native.string_contains_literal#ensures[0]",
            "wave11_native.string_contains_literal#ensures[1]",
        ],
    );
}

#[test]
fn native_harness_wave11_enum_contract_ordering_across_targets() {
    let src = r#"wave11_enums :: package {
  map :: use "std"
  ContractOnly :: api enum {
    Zeta
    Alpha
  }

  result_order :: api (x: I64) -> Bool
    requires true
    ensures map.empty().insert(Err(1), 0).insert(Ok(1), 0).keys() == [Ok(1), Err(1)]
  { true }

  option_order :: api (x: I64) -> Bool
    requires true
    ensures map.empty().insert(Some(2), 0).insert(None, 0).keys() == [None, Some(2)]
  { true }

  contract_enum_order :: api (x: I64) -> Bool
    requires true
    ensures map.empty().insert(ContractOnly.Alpha, 0).insert(ContractOnly.Zeta, 0).keys() == [ContractOnly.Zeta, ContractOnly.Alpha]
  { true }

  expose { ContractOnly, contract_enum_order, option_order, result_order }
}"#;
    let dir = emit_inline_all_targets("wave11-enums", src, "20");
    assert_obligations_tested_across_targets(
        &dir,
        "wave11 enum contracts",
        &[
            "wave11_enums.result_order#ensures[0]",
            "wave11_enums.option_order#ensures[0]",
            "wave11_enums.contract_enum_order#ensures[0]",
        ],
    );
}

#[test]
fn native_harness_wave11_qualified_enum_insert_constructor_contract() {
    // Variant names are normally PascalCase, but the harness must not treat a
    // qualified enum constructor whose last segment matches a collection
    // method as a method call. Parse leniently so this regression can name the
    // variant `insert` directly.
    let src = r#"wave11_ctor :: package {
  Grade :: api enum {
    Low
    insert(I64)
  }

  make_grade :: api (x: I64) -> Grade
    requires true
    ensures out == Grade.insert(x)
  { Grade.insert(x) }

  expose { Grade, make_grade }
}"#;
    let pkg = parse_program_lenient(src).expect("lenient parse for insert variant");
    let ir = pkg.ir_program.as_ref().expect("compiler IR attached");
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec = lt_verify::harness::build_harness_spec(target, &pkg, "inline.lt", ir, 20, 2);
        assert!(
            spec.supported_ids
                .iter()
                .any(|id| id.contains("wave11_ctor.make_grade#ensures[0]")),
            "{target} must support Grade.insert contract natively; skipped {:?}",
            spec.skipped_ids
        );
        assert!(
            !spec.skipped_ids.iter().any(|id| id.contains("make_grade")),
            "{target} unexpectedly skipped Grade.insert contract: {:?}",
            spec.skipped_ids
        );
        let rendered =
            lt_verify::harness::render_harness(&spec, &pkg).expect("render Grade.insert harness");
        assert!(
            rendered
                .content
                .contains("ltvVariant(\"wave11_ctor::Grade\", \"insert\""),
            "{target} must render Grade.insert as an enum variant constructor"
        );
    }
}

#[test]
fn native_harness_wave13_trim_indent_and_parse_int_match_runtime_across_targets() {
    let long_digits = "9".repeat(5000);
    let leading_zero_digits = format!("{}1", "0".repeat(5000));
    let src = r#"wave13_std :: package {
  utf8 :: use "std"
  trim_tab :: api () -> Bool
    requires true
    ensures "\ta\n\tb".trim_indent() == "a\nb"
  { true }

  trim_spaces_leading_line :: api () -> Bool
    requires true
    ensures "  \n  a".trim_indent() == "\na"
  { true }

  trim_keeps_whitespace_remainder :: api () -> Bool
    requires true
    ensures "   \n  a".trim_indent() == " \na"
  { true }

  trim_keeps_final_trailing_spaces :: api () -> Bool
    requires true
    ensures "a\nb  ".trim_indent() == "a\nb  "
  { true }

  trim_unicode_indent :: api () -> Bool
    requires true
    ensures "\u{3000}a\n\u{3000}  b".trim_indent() == "a\n  b"
  { true }

  trim_drops_blank_edges :: api () -> Bool
    requires true
    ensures "\n    a\n      b\n".trim_indent() == "a\n  b"
  { true }

  parse_int_nul :: api () -> Bool
    requires true
    ensures "1\u{0}a".parse_int() == None
    ensures "1\u{0}".parse_int() == None
    ensures "-2\u{0}3".parse_int() == None
    ensures " 42 ".parse_int() == Some(42)
    ensures "9223372036854775808".parse_int() == None
    ensures "__LONG_DIGITS__".parse_int() == None
    ensures "__LEADING_ZERO_DIGITS__".parse_int() == Some(1)
  { true }

  expose { parse_int_nul, trim_drops_blank_edges, trim_keeps_final_trailing_spaces, trim_keeps_whitespace_remainder, trim_spaces_leading_line, trim_tab, trim_unicode_indent }
}"#
    .replace("__LONG_DIGITS__", &long_digits)
    .replace("__LEADING_ZERO_DIGITS__", &leading_zero_digits);
    let dir = emit_inline_all_targets("wave13-stdio", &src, "20");
    assert_obligations_tested_across_targets(
        &dir,
        "wave13 trim_indent/parse_int contracts",
        &[
            "wave13_std.trim_tab#ensures[0]",
            "wave13_std.trim_spaces_leading_line#ensures[0]",
            "wave13_std.trim_keeps_whitespace_remainder#ensures[0]",
            "wave13_std.trim_keeps_final_trailing_spaces#ensures[0]",
            "wave13_std.trim_unicode_indent#ensures[0]",
            "wave13_std.trim_drops_blank_edges#ensures[0]",
            "wave13_std.parse_int_nul#ensures[0]",
            "wave13_std.parse_int_nul#ensures[1]",
            "wave13_std.parse_int_nul#ensures[2]",
            "wave13_std.parse_int_nul#ensures[3]",
            "wave13_std.parse_int_nul#ensures[4]",
            "wave13_std.parse_int_nul#ensures[5]",
            "wave13_std.parse_int_nul#ensures[6]",
        ],
    );
}

#[test]
fn native_harness_wave13_same_named_enums_use_distinct_qualified_identities() {
    let base = temp_dir("lt-verify-wave13-same-enum");
    let src_dir = base.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(
        src_dir.join("pkg_a.lt"),
        "pkg_a :: package {\n  Tag :: api enum {\n    A\n    B\n  }\n\n  expose { Tag }\n}\n",
    )
    .unwrap();
    fs::write(
        src_dir.join("pkg_b.lt"),
        "pkg_b :: package {\n  Tag :: api enum {\n    B\n    A\n  }\n\n  expose { Tag }\n}\n",
    )
    .unwrap();
    let entry_src = r#"pkg_entry :: package {
  map :: use "std"
  pkg_a as a :: use
  pkg_b as b :: use

  echo_a :: api (t: a.Tag) -> a.Tag
    requires true
    ensures out == t
  { t }

  echo_b :: api (t: b.Tag) -> b.Tag
    requires true
    ensures out == t
  { t }

  order_a :: api () -> Bool
    requires true
    ensures map.empty().insert(a.Tag.B, 0).insert(a.Tag.A, 0).keys() == [a.Tag.A, a.Tag.B]
  { true }

  order_b :: api () -> Bool
    requires true
    ensures map.empty().insert(b.Tag.A, 0).insert(b.Tag.B, 0).keys() == [b.Tag.B, b.Tag.A]
  { true }

  expose { echo_a, echo_b, order_a, order_b }
}"#;
    let entry = src_dir.join("pkg_entry.lt");
    fs::write(&entry, entry_src).unwrap();
    let files = vec![entry.to_string_lossy().to_string()];
    let loaded = lt_verify::frontend::parse_files(&files).expect("parse same-named-enum packages");
    let pkg = &loaded[0].pkg;
    let ir = lt_verify::harness::compile_ir(&files).expect("compile same-named-enum packages");
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec = lt_verify::harness::build_harness_spec(target, pkg, "pkg_entry.lt", &ir, 20, 2);
        assert!(
            spec.skipped_ids.is_empty(),
            "{target} must stage same-named enum contracts: {:?}",
            spec.skipped_ids
        );
        let table = lt_verify::harness::enum_order_table(&spec, pkg);
        assert!(
            table.contains(&(
                "pkg_a::Tag".to_string(),
                vec!["A".to_string(), "B".to_string()]
            )),
            "{target} missing qualified pkg_a::Tag order: {table:?}"
        );
        assert!(
            table.contains(&(
                "pkg_b::Tag".to_string(),
                vec!["B".to_string(), "A".to_string()]
            )),
            "{target} missing qualified pkg_b::Tag order: {table:?}"
        );
    }

    let out_dir = temp_dir("lt-verify-wave13-same-enum-out");
    let out = cli(&[
        "--emit-tests",
        "-t",
        "all",
        "--seeds",
        "20",
        "--out",
        &out_dir.to_string_lossy(),
        &files[0],
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "emit failed for same-named enums: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_obligations_tested_across_targets(
        &out_dir,
        "wave13 same-named enums",
        &[
            "pkg_entry.echo_a#ensures[0]",
            "pkg_entry.echo_b#ensures[0]",
            "pkg_entry.order_a#ensures[0]",
            "pkg_entry.order_b#ensures[0]",
        ],
    );
}

#[test]
fn native_harness_wave13_same_named_enums_different_variants_and_payload_arities() {
    let base = temp_dir("lt-verify-wave13-enum-arities");
    let src_dir = base.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(
        src_dir.join("pkg_a.lt"),
        r#"pkg_a :: package {
  Tag :: api enum {
    Alpha
    Pair(I64, I64)
  }
  wrap_a :: api (x: I64) -> Tag
    ensures true
  { Tag.Pair(x, x) }

  expose { Tag, wrap_a }
}
"#,
    )
    .unwrap();
    fs::write(
        src_dir.join("pkg_b.lt"),
        r#"pkg_b :: package {
  Tag :: api enum {
    Beta
    Pair(I64)
    Triple(I64, I64, I64)
  }
  wrap_b :: api (x: I64) -> Tag
    ensures true
  { Tag.Pair(x) }

  expose { Tag, wrap_b }
}
"#,
    )
    .unwrap();
    let entry_src = r#"pkg_entry :: package {
  pkg_a as a :: use
  pkg_b as b :: use

  check_a :: api (x: I64, y: I64) -> Bool
    requires (match a.Tag.Pair(x, y) {
      a.Tag.Pair(l, r) => l <= r
      _ => false
    })
    ensures out
  { true }

  check_b :: api (x: I64) -> Bool
    requires (match b.Tag.Pair(x) {
      b.Tag.Pair(v) => v == x
      _ => false
    })
    ensures out
  { true }

  expose { check_a, check_b }
}
"#;
    let entry = src_dir.join("pkg_entry.lt");
    fs::write(&entry, entry_src).unwrap();
    let files = vec![entry.to_string_lossy().to_string()];
    let loaded =
        lt_verify::frontend::parse_files(&files).expect("parse same-named enum arity packages");
    let pkg = &loaded[0].pkg;
    let ir =
        lt_verify::harness::compile_ir(&files).expect("compile same-named enum arity packages");
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec = lt_verify::harness::build_harness_spec(target, pkg, "pkg_entry.lt", &ir, 20, 2);
        assert!(
            spec.skipped_ids.is_empty(),
            "{target} must support both same-named enum payload arities: {:?}",
            spec.skipped_ids
        );
        for id in [
            "pkg_entry.check_a#requires[0]",
            "pkg_entry.check_a#ensures[0]",
            "pkg_entry.check_b#requires[0]",
            "pkg_entry.check_b#ensures[0]",
        ] {
            assert!(
                spec.supported_ids.iter().any(|supported| supported == id),
                "{target} missing supported contract {id}: {:?}",
                spec.supported_ids
            );
        }
        let table = lt_verify::harness::enum_order_table(&spec, pkg);
        assert!(
            table.contains(&(
                "pkg_a::Tag".to_string(),
                vec!["Alpha".to_string(), "Pair".to_string()]
            )),
            "{target} wrong pkg_a::Tag order metadata: {table:?}"
        );
        assert!(
            table.contains(&(
                "pkg_b::Tag".to_string(),
                vec!["Beta".to_string(), "Pair".to_string(), "Triple".to_string()]
            )),
            "{target} wrong pkg_b::Tag order metadata: {table:?}"
        );
        assert!(
            !table.iter().any(|(name, _)| name == "Tag"),
            "{target} must keep same-named enum metadata owner-qualified: {table:?}"
        );
    }

    let out_dir = temp_dir("lt-verify-wave13-enum-arities-out");
    let out = cli(&[
        "--emit-tests",
        "-t",
        "all",
        "--seeds",
        "20",
        "--out",
        &out_dir.to_string_lossy(),
        &files[0],
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "emit failed for same-named enum arities: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_obligations_tested_across_targets(
        &out_dir,
        "wave13 same-named enum arities",
        &[
            "pkg_entry.check_a#requires[0]",
            "pkg_entry.check_a#ensures[0]",
            "pkg_entry.check_b#requires[0]",
            "pkg_entry.check_b#ensures[0]",
        ],
    );
}

#[test]
fn native_harness_contract_expression_conformance_candidates_and_statuses() {
    let rel = "tests/fixtures/tier1_contract_exprs.lt";
    let expected = [
        r#"[null,"7",{"x":"5","y":"-1"},{"Rgb":["2","255"]},"abc"]"#,
        r#"["-6",{"Err":"NumError.DivisionByZero"},{"x":"255","y":"-7"},{"Rgb":["7","3"]},"ab"]"#,
        r#"[null,"3",{"x":"4","y":"-1"},{"Rgb":["20","7"]},""]"#,
        r#"["2","7",{"x":"1","y":"3"},{"Rgb":["2","3"]},""]"#,
    ];
    let fixture_path = fixture("tier1_contract_exprs.lt");
    let src = fs::read_to_string(&fixture_path).unwrap();
    let pkg = parse_program(&src).expect("parse contract expression fixture");
    let ir = lt_verify::harness::compile_ir(std::slice::from_ref(&fixture_path))
        .expect("compile contract expression fixture");
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec = lt_verify::harness::build_harness_spec(target, &pkg, rel, &ir, 30, 3);
        assert!(
            spec.skipped_ids.is_empty(),
            "{target} must stage every contract-expression procedure natively: {:?}",
            spec.skipped_ids
        );
    }
    let golden = lt_verify::property::candidate_sequence(&pkg, "sample", rel, 4)
        .expect("rust candidate sequence");
    let golden = golden
        .into_iter()
        .map(|args| {
            let vals: Vec<String> = args
                .iter()
                .map(|v| lt_verify::runtime::value_to_json(v).to_string())
                .collect();
            format!("[{}]", vals.join(","))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        golden,
        expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        "golden contract-expression candidate sequence drifted"
    );

    let dir = temp_dir("lt-verify-contract-exprs");
    let out = Command::new(env!("CARGO_BIN_EXE_lt-verify"))
        .args([
            "--emit-tests",
            "-t",
            "all",
            "--seeds",
            "30",
            "--out",
            &dir.to_string_lossy(),
            rel,
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "emit failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let expected_ids = [
        "contract_exprs.map_from_contract#requires[0]",
        "contract_exprs.map_from_contract#ensures[0]",
        "contract_exprs.map_from_contract#ensures[1]",
        "contract_exprs.map_from_contract#ensures[2]",
        "contract_exprs.map_from_contract#ensures[3]",
        "contract_exprs.struct_contract#requires[0]",
        "contract_exprs.struct_contract#ensures[0]",
        "contract_exprs.struct_contract#ensures[1]",
        "contract_exprs.struct_contract#ensures[2]",
        "contract_exprs.match_contract#requires[0]",
        "contract_exprs.match_contract#ensures[0]",
        "contract_exprs.match_contract#ensures[1]",
        "contract_exprs.match_contract#ensures[2]",
        "contract_exprs.match_contract#ensures[3]",
        "contract_exprs.match_guard_value#requires[0]",
        "contract_exprs.match_guard_value#ensures[0]",
        "contract_exprs.try_result#requires[0]",
        "contract_exprs.try_result#ensures[0]",
        "contract_exprs.try_option#requires[0]",
        "contract_exprs.try_option#ensures[0]",
        "contract_exprs.ascii_contract#requires[0]",
        "contract_exprs.ascii_contract#ensures[0]",
        "contract_exprs.ascii_contract#ensures[1]",
        "contract_exprs.ascii_nul#requires[0]",
        "contract_exprs.ascii_nul#ensures[0]",
    ];
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping contract expression conformance",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        let (dump_text, dump) = run_target_harness_text(
            target,
            &target_dir,
            Some(("LT_VERIFY_DUMP_CANDIDATES", "4")),
        );
        assert!(
            dump.status.success(),
            "{target} contract-expression dump failed: {dump_text}"
        );
        let candidates = lt_verify::harness::parse_candidate_lines(&dump_text)
            .into_iter()
            .map(|j| j.to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            candidates,
            expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "{target} contract-expression candidates diverged: {dump_text}"
        );

        let (text, run) = run_target_harness_text(target, &target_dir, None);
        assert!(
            run.status.success(),
            "{target} contract-expression harness failed: {text}"
        );
        let results = lt_verify::harness::parse_result_lines(&text);
        for id in expected_ids {
            assert_eq!(
                harness_result(&results, id).status,
                "tested",
                "{target} {id}: {text}"
            );
        }
        let try_result = harness_result(&results, "contract_exprs.try_result#requires[0]");
        assert!(
            try_result.accepted > 0 && try_result.accepted < 30,
            "{target} `?` propagation must reject failing Option/Result values: {text}"
        );
        let ascii = harness_result(&results, "contract_exprs.ascii_contract#ensures[0]");
        assert_eq!(ascii.status, "tested", "{target}: {text}");
    }
}

#[test]
fn native_harness_contract_expression_failing_shrink_case() {
    let src = r#"shrink_contract_exprs :: package {
  ascii, map { Entry } :: use "std"
  ContractPair :: api struct {
    x: I64
    y: I64
  }

  bad_match :: api (p: ContractPair) -> I64
    requires (match p {
      ContractPair { x, y } => x >= 0 && y >= 0
    })
    ensures ContractPair(x: 0, y: 0).x == 1
  { 0 }

  bad_map_from :: api () -> I64
    requires true
    ensures map.from([Entry(key: 1, value: "a")]).len() == 2
  { 0 }

  bad_try :: api (r: Result<I64, NumError>) -> Result<I64, NumError>
    requires r? >= 0
    ensures r? >= 100
  { r }

  bad_ascii :: api (s: Ascii) -> I64
    requires s.len() >= 1
    ensures s.len() == 99
  { 0 }

  expose { ContractPair, bad_ascii, bad_map_from, bad_match, bad_try }
}
"#;
    let file = temp_file("shrink-contract-exprs.lt", src);
    let dir = temp_dir("lt-verify-contract-exprs-shrink");
    let emit = cli(&[
        "--emit-tests",
        "-t",
        "all",
        "--seeds",
        "20",
        "--out",
        &dir.to_string_lossy(),
        &file.to_string_lossy(),
    ]);
    assert_eq!(
        emit.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let mut ascii_shrunk_reference: Option<String> = None;
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping contract-expression shrink check",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        let (text, _out) = run_target_harness_text(target, &target_dir, None);
        let results = lt_verify::harness::parse_result_lines(&text);
        for (proc, expected) in [
            ("bad_match", "{\"p\":{\"x\":\"0\",\"y\":\"0\"}}"),
            ("bad_map_from", "{}"),
            ("bad_try", "{\"r\":\"0\"}"),
        ] {
            let id = format!("shrink_contract_exprs.{proc}#ensures[0]");
            let res = harness_result(&results, &id);
            assert_eq!(res.status, "failed", "{target} {id}: {text}");
            assert_eq!(
                res.shrunk_input.as_ref().map(|j| j.to_string()).as_deref(),
                Some(expected),
                "{target} {id} shrunk input: {text}"
            );
        }
        let ascii = harness_result(&results, "shrink_contract_exprs.bad_ascii#ensures[0]");
        assert_eq!(ascii.status, "failed", "{target}: {text}");
        let shrunk = ascii
            .shrunk_input
            .as_ref()
            .map(|j| j.to_string())
            .expect("ascii shrunk input");
        let parsed = lt_verify::harness::parse_json(&shrunk).expect("parse shrunk json");
        let sval = match &parsed {
            Json::Obj(fields) => fields
                .iter()
                .find(|(k, _)| k == "s")
                .and_then(|(_, v)| match v {
                    Json::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .expect("s field"),
            _ => panic!("expected object: {shrunk}"),
        };
        assert_eq!(
            sval.chars().count(),
            1,
            "{target} bad_ascii shrunk input: {text}"
        );
        if let Some(reference) = &ascii_shrunk_reference {
            assert_eq!(
                reference, &shrunk,
                "{target} bad_ascii shrink diverged: {text}"
            );
        } else {
            ascii_shrunk_reference = Some(shrunk);
        }
    }
}

#[cfg(unix)]
#[test]
fn verify_contracts_stages_native_contract_expressions_instead_of_fallback() {
    let empty = temp_dir("lt-verify-contract-exprs-no-tools");
    let fixture = fixture("tier1_contract_exprs.lt");
    let out = Command::new(env!("CARGO_BIN_EXE_lt-verify"))
        .args([
            "--json",
            "--level",
            "contracts",
            "--seeds",
            "20",
            "-t",
            "py",
            "-t",
            "c",
            &fixture,
        ])
        .env("PATH", &empty)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&out.stdout);
    assert!(out.contains("\"status\": \"unknown\""), "{out}");
    assert!(out.contains("unknown: runner-unavailable"), "{out}");
    for id in [
        "contract_exprs.map_from_contract#ensures[0]",
        "contract_exprs.struct_contract#ensures[0]",
        "contract_exprs.match_contract#ensures[0]",
        "contract_exprs.match_guard_value#ensures[0]",
        "contract_exprs.try_result#ensures[0]",
        "contract_exprs.try_option#ensures[0]",
        "contract_exprs.ascii_contract#ensures[0]",
        "contract_exprs.ascii_nul#ensures[0]",
    ] {
        assert!(out.contains(id), "{out}");
    }
    assert!(out.contains("\"target\": \"py\""), "{out}");
    assert!(out.contains("\"target\": \"c\""), "{out}");
    assert!(
        !out.contains("unknown: unsupported-construct"),
        "contract expressions and C Ascii must not stay on the Rust fallback: {out}"
    );
}

#[test]
fn contract_block_returns_match_fallback_and_native_harness_gap() {
    let src = r#"block_return_harness :: package {
  match_return :: api (o: Option<I64>) -> Bool
    requires true
    ensures (match o {
      Some(v) => { return true }
      None => true
    })
  { true }

  if_return :: api (b: Bool) -> Bool
    requires true
    ensures (if b { return true } else { false })
  { true }

  match_return_try :: api (r: Result<I64, NumError>) -> Result<Bool, NumError>
    requires true
    ensures (match r {
      Ok(_) => { return Ok(r? > 0) }
      Err(_) => true
    })
  { Ok(true) }

  if_return_try :: api (r: Result<I64, NumError>) -> Result<Bool, NumError>
    requires true
    ensures (if true { return Ok(r? > 0) } else { false })
  { Ok(true) }

  expose { if_return, if_return_try, match_return, match_return_try }
}
"#;
    let file = temp_file("block-return-harness.lt", src);
    let file_s = file.to_string_lossy().to_string();
    let pkg = parse_program(src).expect("parse block-return harness fixture");
    let ir = lt_verify::harness::compile_ir(std::slice::from_ref(&file_s))
        .expect("compile block-return harness fixture");
    let procs = [
        "match_return",
        "if_return",
        "match_return_try",
        "if_return_try",
    ];
    let run = run_levels(&file_s, contracts_only(), Some(30), false);
    for proc in procs {
        let id = format!("block_return_harness.{proc}#ensures[0]");
        let ob = by_id(&run.receipt.obligations, &id);
        assert_eq!(ob.status, Status::Unknown, "{id}: {:?}", ob.reason);
        assert_eq!(
            ob.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "{id}"
        );
        for target in ["ts", "py", "go", "c", "rs"] {
            let spec = lt_verify::harness::build_harness_spec(target, &pkg, &file_s, &ir, 10, 1);
            assert!(
                spec.skipped_ids.contains(&id),
                "{target} must reject block return for {id}; supported={:?} skipped={:?}",
                spec.supported_ids,
                spec.skipped_ids
            );
            assert!(
                !spec.supported_ids.contains(&id),
                "{target} must not stage block return natively for {id}"
            );
            let rendered =
                lt_verify::harness::render_harness(&spec, &pkg).expect("render rejected harness");
            assert!(
                !rendered.content.contains(&id),
                "{target} harness must not contain {id}"
            );
        }
    }
}

#[test]
fn contract_helper_with_explicit_return_is_not_rejected() {
    let src = r#"p :: package {
  helper :: (x: I64) -> Bool
    ensures out == (x > 0)
  { return x > 0 }
  foo :: api (x: I64) -> Bool
    requires true
    ensures out == helper(x)
  { x > 0 }

  expose { foo }
}
"#;
    let file = temp_file("helper-return.lt", src);
    let run = run_levels(&file.to_string_lossy(), contracts_only(), Some(50), false);
    let ensures = by_id(&run.receipt.obligations, "p.foo#ensures[0]");
    assert_eq!(ensures.status, Status::Tested, "{:?}", ensures.reason);
    let requires = by_id(&run.receipt.obligations, "p.foo#requires[0]");
    assert_eq!(requires.status, Status::Tested, "{:?}", requires.reason);
}

#[test]
fn native_harness_generic_instantiations_conformance_shrinking() {
    let rel = "tests/fixtures/tier1_generics.lt";
    let path = fixture("tier1_generics.lt");
    let src = fs::read_to_string(&path).unwrap();
    let pkg = parse_program(&src).expect("parse generic fixture");
    let ir = lt_verify::harness::compile_ir(std::slice::from_ref(&path))
        .expect("compile generic fixture");
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec = lt_verify::harness::build_harness_spec(target, &pkg, rel, &ir, 20, 2);
        assert!(
            spec.skipped_ids.is_empty(),
            "{target} must support generic instantiations natively: {:?}",
            spec.skipped_ids
        );
        assert!(
            spec.supported_ids
                .iter()
                .any(|id| id == "tier1_generics.box_echo#ensures[0]"),
            "{target} missing generic box_echo support"
        );
    }
    let expected = [
        r#"[{"value":"-1"},{"Item":["3"]},{"boxed":{"value":"-10"},"maybe":{"Item":["255"]}}]"#,
        r#"[{"value":"0"},"Maybe.Empty",{"boxed":{"value":"-1"},"maybe":{"Item":["1"]}}]"#,
        r#"[{"value":"9"},"Maybe.Empty",{"boxed":{"value":"1"},"maybe":"Maybe.Empty"}]"#,
        r#"[{"value":"-1"},{"Item":["1"]},{"boxed":{"value":"2"},"maybe":{"Item":["5"]}}]"#,
    ];
    let dir = emit_fixture_all_targets("tier1_generics.lt", "20");
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!("{} toolchain unavailable; skipping generic harness", target);
            continue;
        }
        let target_dir = dir.join(target);
        let (dump_text, dump) = run_target_harness_text(
            target,
            &target_dir,
            Some(("LT_VERIFY_DUMP_CANDIDATES", "4")),
        );
        assert!(
            dump.status.success(),
            "{target} generic dump failed: {dump_text}"
        );
        let candidates = lt_verify::harness::parse_candidate_lines(&dump_text)
            .into_iter()
            .map(|j| j.to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            candidates,
            expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "{target} generic candidates diverged: {dump_text}"
        );
        let (text, _out) = run_target_harness_text(target, &target_dir, None);
        let results = lt_verify::harness::parse_result_lines(&text);
        for proc in [
            "sample",
            "box_echo",
            "maybe_echo",
            "nested_echo",
            "box_ctor",
            "maybe_ctor",
        ] {
            let ids: Vec<String> = results
                .iter()
                .filter(|r| {
                    r.obligation_id
                        .starts_with(&format!("tier1_generics.{proc}#"))
                })
                .map(|r| r.obligation_id.clone())
                .collect();
            assert!(!ids.is_empty(), "{target} missing {proc}: {text}");
            for id in ids {
                assert_eq!(
                    harness_result(&results, &id).status,
                    "tested",
                    "{target} {id}: {text}"
                );
            }
        }
        let bad_box = harness_result(&results, "tier1_generics.bad_box#ensures[0]");
        assert_eq!(bad_box.status, "failed", "{target}: {text}");
        assert_eq!(
            bad_box
                .shrunk_input
                .as_ref()
                .map(|j| j.to_string())
                .as_deref(),
            Some(r#"{"b":{"value":"0"}}"#),
            "{target} bad_box shrink: {text}"
        );
        let bad_maybe = harness_result(&results, "tier1_generics.bad_maybe#ensures[0]");
        assert_eq!(bad_maybe.status, "failed", "{target}: {text}");
        assert_eq!(
            bad_maybe
                .shrunk_input
                .as_ref()
                .map(|j| j.to_string())
                .as_deref(),
            Some(r#"{"m":"Maybe.Empty"}"#),
            "{target} bad_maybe shrink: {text}"
        );
    }
}

#[test]
fn native_harness_cross_module_types_conformance_shrinking() {
    let rel = "tests/fixtures/tier1_cross_module.lt";
    let path = fixture("tier1_cross_module.lt");
    let loaded = lt_verify::frontend::parse_files(std::slice::from_ref(&path))
        .expect("parse cross-module fixture");
    let pkg = &loaded[0].pkg;
    let ir = lt_verify::harness::compile_ir(std::slice::from_ref(&path))
        .expect("compile cross-module fixture");
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec = lt_verify::harness::build_harness_spec(target, pkg, rel, &ir, 20, 2);
        assert!(
            spec.skipped_ids.is_empty(),
            "{target} must support cross-module named types natively: {:?}",
            spec.skipped_ids
        );
    }
    let expected = [
        r#"[{"x":"2","y":"1"},{"point":{"x":"8","y":"-5"},"tag":"Tag.A"},{"B":["10"]}]"#,
        r#"[{"x":"-1","y":"5"},{"point":{"x":"1","y":"-10"},"tag":"Tag.A"},"Tag.A"]"#,
        r#"[{"x":"-9","y":"-5"},{"point":{"x":"255","y":"255"},"tag":{"B":["3"]}},{"B":["10"]}]"#,
        r#"[{"x":"-6","y":"-1"},{"point":{"x":"5","y":"3"},"tag":{"B":["-8"]}},{"B":["5"]}]"#,
    ];
    let dir = emit_fixture_all_targets("tier1_cross_module.lt", "20");
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping cross-module harness",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        let (dump_text, dump) = run_target_harness_text(
            target,
            &target_dir,
            Some(("LT_VERIFY_DUMP_CANDIDATES", "4")),
        );
        assert!(
            dump.status.success(),
            "{target} cross-module dump failed: {dump_text}"
        );
        let candidates = lt_verify::harness::parse_candidate_lines(&dump_text)
            .into_iter()
            .map(|j| j.to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            candidates,
            expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "{target} cross-module candidates diverged: {dump_text}"
        );
        let (text, _out) = run_target_harness_text(target, &target_dir, None);
        let results = lt_verify::harness::parse_result_lines(&text);
        for proc in ["sample", "use_point", "wrap_echo", "tag_echo", "make_point"] {
            let ids: Vec<String> = results
                .iter()
                .filter(|r| r.obligation_id.starts_with(&format!("xmod_probe.{proc}#")))
                .map(|r| r.obligation_id.clone())
                .collect();
            assert!(!ids.is_empty(), "{target} missing {proc}: {text}");
            for id in ids {
                assert_eq!(
                    harness_result(&results, &id).status,
                    "tested",
                    "{target} {id}: {text}"
                );
            }
        }
        let bad_point = harness_result(&results, "xmod_probe.bad_point#ensures[0]");
        assert_eq!(bad_point.status, "failed", "{target}: {text}");
        assert_eq!(
            bad_point
                .shrunk_input
                .as_ref()
                .map(|j| j.to_string())
                .as_deref(),
            Some(r#"{"p":{"x":"0","y":"0"}}"#),
            "{target} bad_point shrink: {text}"
        );
    }
}

#[test]
fn native_harness_recursive_types_bounded_conformance_shrinking() {
    let rel = "tests/fixtures/tier1_recursive.lt";
    let path = fixture("tier1_recursive.lt");
    let src = fs::read_to_string(&path).unwrap();
    let pkg = parse_program(&src).expect("parse recursive fixture");
    let ir = lt_verify::harness::compile_ir(std::slice::from_ref(&path))
        .expect("compile recursive fixture");
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec = lt_verify::harness::build_harness_spec(target, &pkg, rel, &ir, 20, 2);
        assert!(
            spec.skipped_ids.is_empty(),
            "{target} must support recursive types natively: {:?}",
            spec.skipped_ids
        );
    }
    let expected = [
        r#"[{"children":[],"value":"-5"}]"#,
        r#"[{"children":[{"children":[{"children":[{"children":[],"value":"0"},{"children":[],"value":"-9"},{"children":[],"value":"-5"}],"value":"1"},{"children":[{"children":[],"value":"10"},{"children":[],"value":"7"}],"value":"-8"},{"children":[{"children":[],"value":"3"},{"children":[],"value":"10"}],"value":"10"}],"value":"-10"},{"children":[{"children":[{"children":[],"value":"8"},{"children":[],"value":"1"},{"children":[],"value":"7"}],"value":"3"},{"children":[{"children":[],"value":"-5"},{"children":[],"value":"5"}],"value":"3"}],"value":"1"},{"children":[{"children":[{"children":[],"value":"-5"}],"value":"5"},{"children":[],"value":"255"}],"value":"-5"}],"value":"0"}]"#,
        r#"[{"children":[{"children":[{"children":[{"children":[],"value":"4"}],"value":"-3"}],"value":"8"},{"children":[{"children":[],"value":"3"}],"value":"3"}],"value":"10"}]"#,
    ];
    let dir = emit_fixture_all_targets("tier1_recursive.lt", "20");
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping recursive harness",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        let (dump_text, dump) = run_target_harness_text(
            target,
            &target_dir,
            Some(("LT_VERIFY_DUMP_CANDIDATES", "3")),
        );
        assert!(
            dump.status.success(),
            "{target} recursive dump failed: {dump_text}"
        );
        let candidates = lt_verify::harness::parse_candidate_lines(&dump_text)
            .into_iter()
            .map(|j| j.to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            candidates,
            expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "{target} recursive candidates diverged: {dump_text}"
        );
        assert!(
            candidates.iter().all(|c| c.len() < 4096),
            "{target} recursive candidates must stay depth-bounded"
        );
        let (text, _out) = run_target_harness_text(target, &target_dir, None);
        let results = lt_verify::harness::parse_result_lines(&text);
        for proc in ["node_echo", "tree_echo", "holder_echo", "sample"] {
            let ids: Vec<String> = results
                .iter()
                .filter(|r| {
                    r.obligation_id
                        .starts_with(&format!("tier1_recursive.{proc}#"))
                })
                .map(|r| r.obligation_id.clone())
                .collect();
            assert!(!ids.is_empty(), "{target} missing {proc}: {text}");
            for id in ids {
                assert_eq!(
                    harness_result(&results, &id).status,
                    "tested",
                    "{target} {id}: {text}"
                );
            }
        }
        let bad_node = harness_result(&results, "tier1_recursive.bad_node#ensures[0]");
        assert_eq!(bad_node.status, "failed", "{target}: {text}");
        assert_eq!(
            bad_node
                .shrunk_input
                .as_ref()
                .map(|j| j.to_string())
                .as_deref(),
            Some(r#"{"n":{"children":[],"value":"0"}}"#),
            "{target} bad_node shrink: {text}"
        );
        let bad_tree = harness_result(&results, "tier1_recursive.bad_tree#ensures[0]");
        assert_eq!(bad_tree.status, "failed", "{target}: {text}");
        assert_eq!(
            bad_tree
                .shrunk_input
                .as_ref()
                .map(|j| j.to_string())
                .as_deref(),
            Some(r#"{"t":{"Branch":[[]]}}"#),
            "{target} bad_tree shrink: {text}"
        );
    }
}

#[test]
fn native_harness_contract_blocks_lambdas_helpers_and_methods() {
    let rel = "tests/fixtures/tier1_contract_blocks_methods.lt";
    let path = fixture("tier1_contract_blocks_methods.lt");
    let src = fs::read_to_string(&path).unwrap();
    let pkg = parse_program(&src).expect("parse contract methods fixture");
    let ir = lt_verify::harness::compile_ir(std::slice::from_ref(&path))
        .expect("compile contract methods fixture");
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec = lt_verify::harness::build_harness_spec(target, &pkg, rel, &ir, 20, 2);
        assert!(
            spec.skipped_ids.is_empty(),
            "{target} must support blocks/lambdas/helpers/methods natively: {:?}",
            spec.skipped_ids
        );
    }
    let expected = [
        r#"[["-5","0","0"],"abc"]"#,
        r#"[["-1","-9"],"a"]"#,
        r#"[["-10","-2","-10"],"ab"]"#,
    ];
    let dir = emit_fixture_all_targets("tier1_contract_blocks_methods.lt", "20");
    for target in ["ts", "py", "go", "c", "rs"] {
        if !target_tool_available(target) {
            eprintln!(
                "{} toolchain unavailable; skipping contract methods harness",
                target
            );
            continue;
        }
        let target_dir = dir.join(target);
        let (dump_text, dump) = run_target_harness_text(
            target,
            &target_dir,
            Some(("LT_VERIFY_DUMP_CANDIDATES", "3")),
        );
        assert!(
            dump.status.success(),
            "{target} methods dump failed: {dump_text}"
        );
        let candidates = lt_verify::harness::parse_candidate_lines(&dump_text)
            .into_iter()
            .map(|j| j.to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            candidates,
            expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "{target} methods candidates diverged: {dump_text}"
        );
        let (text, _out) = run_target_harness_text(target, &target_dir, None);
        let results = lt_verify::harness::parse_result_lines(&text);
        for proc in [
            "sample",
            "blocks",
            "match_block",
            "helpers",
            "text_methods",
            "list_methods",
        ] {
            let ids: Vec<String> = results
                .iter()
                .filter(|r| {
                    r.obligation_id
                        .starts_with(&format!("contract_methods.{proc}#"))
                })
                .map(|r| r.obligation_id.clone())
                .collect();
            assert!(!ids.is_empty(), "{target} missing {proc}: {text}");
            for id in ids {
                assert_eq!(
                    harness_result(&results, &id).status,
                    "tested",
                    "{target} {id}: {text}"
                );
            }
        }
        let bad_methods = harness_result(&results, "contract_methods.bad_methods#ensures[0]");
        assert_eq!(bad_methods.status, "failed", "{target}: {text}");
        assert_eq!(
            bad_methods
                .shrunk_input
                .as_ref()
                .map(|j| j.to_string())
                .as_deref(),
            Some(r#"{"xs":["0"]}"#),
            "{target} bad_methods shrink: {text}"
        );
    }
}

#[cfg(unix)]
#[test]
fn verify_contracts_stages_new_tier1_fixtures_instead_of_fallback() {
    let empty = temp_dir("lt-verify-new-fixtures-no-tools");
    let cases = [
        (
            "tests/fixtures/tier1_generics.lt",
            "tier1_generics.box_echo#ensures[0]",
        ),
        (
            "tests/fixtures/tier1_cross_module.lt",
            "xmod_probe.wrap_echo#ensures[0]",
        ),
        (
            "tests/fixtures/tier1_recursive.lt",
            "tier1_recursive.tree_echo#ensures[0]",
        ),
        (
            "tests/fixtures/tier1_contract_blocks_methods.lt",
            "contract_methods.list_methods#ensures[0]",
        ),
    ];
    for (rel, id) in cases {
        let out = Command::new(env!("CARGO_BIN_EXE_lt-verify"))
            .args([
                "--json",
                "--level",
                "contracts",
                "--seeds",
                "10",
                "-t",
                "py",
                "-t",
                "c",
                rel,
            ])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .env("PATH", &empty)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("\"status\": \"unknown\""),
            "{rel}: {stdout}"
        );
        assert!(
            stdout.contains("unknown: runner-unavailable"),
            "{rel}: {stdout}"
        );
        assert!(stdout.contains(id), "{rel}: {stdout}");
        assert!(
            !stdout.contains("unknown: unsupported-construct"),
            "{rel} must be staged natively, not left on the Rust fallback: {stdout}"
        );
    }
}
