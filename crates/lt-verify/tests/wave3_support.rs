use lt_verify::frontend::parse_program;
use lt_verify::obligation::Status;
use lt_verify::property::{tier1_options, verify_contracts};
use lt_verify::runtime::Runtime;
use lt_verify::support::{module_helper, resolve_std_helper};
use lt_verify::verify::{run_verify, CliOptions, Levels};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_file(tag: &str, name: &str, source: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "lt-verify-wave3-support-{}-{}-{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, source).unwrap();
    path
}

fn target_tool_available(target: &str) -> bool {
    let (program, arg) = match target {
        "ts" => ("node", "--version"),
        "py" => ("python3", "--version"),
        "go" => ("go", "version"),
        "c" => ("cc", "--version"),
        "rs" => ("cargo", "--version"),
        _ => return false,
    };
    Command::new(program)
        .arg(arg)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn check_tested(src: &str, file: &str) {
    let pkg = parse_program(src).expect("strict wave3 verifier fixture");
    let mut rt = Runtime::new(&pkg);
    let opts = tier1_options(Some(20), false, "ts");
    let outcome = verify_contracts(&pkg, &mut rt, file, &opts);
    assert!(!outcome.obligations.is_empty());
    for ob in &outcome.obligations {
        assert_ne!(
            ob.reason.as_deref(),
            Some("unknown: unsupported-construct"),
            "{}: {:?}",
            ob.id,
            ob.status
        );
        assert_ne!(ob.status, Status::Failed, "{}: {:?}", ob.id, ob.reason);
        assert_eq!(ob.status, Status::Tested, "{}: {:?}", ob.id, ob.reason);
    }
}

#[test]
fn wave3_list_slice_take_drop_are_supported_in_shared_interpreter_and_harnesses() {
    let src = r#"wave3_verify :: package {
  list :: use "std"

  slice_contract :: api () -> Bool
    requires true
    ensures list.slice([1, 2, 3, 4], 1, 3) == [2, 3]
    ensures [1, 2, 3, 4].slice(3, 1) == []
    ensures list.slice([1, 2, 3], 0, 99) == [1, 2, 3]
    ensures list.slice([1, 2, 3], 99, 100) == []
    ensures list.take([1, 2, 3], 2) == [1, 2]
    ensures [1, 2, 3].take(99) == [1, 2, 3]
    ensures list.drop([1, 2, 3], 2) == [3]
    ensures [1, 2, 3].drop(99) == []
  { true }
}"#;
    check_tested(src, "wave3_verify.lt");
    let pkg = parse_program(src).expect("strict wave3 verifier fixture");
    let ir = pkg.ir_program.as_ref().expect("compiler IR attached");
    for item in ["slice", "take", "drop"] {
        let helper = resolve_std_helper(&pkg, &["list".to_string(), item.to_string()])
            .unwrap_or_else(|| panic!("list.{item} resolved"));
        assert_eq!(helper.std_package, "list");
        assert_eq!(helper.method, item);
        assert!(!helper.host_only);
        let direct =
            module_helper("list", item).unwrap_or_else(|| panic!("module helper list.{item}"));
        assert_eq!(direct.arity, helper.arity);
    }
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec =
            lt_verify::harness::build_harness_spec(target, &pkg, "wave3_verify.lt", ir, 10, 1);
        let id = "wave3_verify.slice_contract#ensures[0]".to_string();
        assert!(
            spec.supported_ids.contains(&id),
            "{target} should support slice_contract: skipped {:?}",
            spec.skipped_ids
        );
        assert!(
            spec.skipped_ids.is_empty(),
            "{target} should support every ensures: skipped {:?}",
            spec.skipped_ids
        );
    }
}

#[test]
fn wave3_list_flat_map_unique_min_max_are_supported_in_shared_interpreter_and_harnesses() {
    let src = r#"wave3_verify_more :: package {
  list :: use "std"

  more_contract :: api () -> Bool
    requires true
    ensures list.flat_map([1, 2, 3], (x) => [x]) == [1, 2, 3]
    ensures list.flat_map([1, 2], (x) => [x, x]) == [1, 1, 2, 2]
    ensures [1, 2, 3].flat_map((x) => if x == 2 { [8, 7] } else { [x] }) == [1, 8, 7, 3]
    ensures list.unique([3, 1, 3, 2, 1]) == [3, 1, 2]
    ensures [1, 1, 2].unique() == [1, 2]
    ensures list.min([3, 1, 2, 1]) == Some(1)
    ensures list.max([3, 1, 3, 2]) == Some(3)
    ensures [3, 1].min() == Some(1)
    ensures [1, 2, 3].max() == Some(3)
    ensures list.min(list.drop([1], 1)) == None
    ensures list.max(list.drop([1], 1)) == None
  { true }
}"#;
    check_tested(src, "wave3_verify_more.lt");
    let pkg = parse_program(src).expect("strict wave3 verifier fixture");
    let ir = pkg.ir_program.as_ref().expect("compiler IR attached");
    for (item, arity) in [("flat_map", 2), ("unique", 1), ("min", 1), ("max", 1)] {
        let helper = resolve_std_helper(&pkg, &["list".to_string(), item.to_string()])
            .unwrap_or_else(|| panic!("list.{item} resolved"));
        assert_eq!(helper.std_package, "list");
        assert_eq!(helper.method, item);
        assert_eq!(helper.arity, arity);
        assert!(!helper.host_only);
        let direct =
            module_helper("list", item).unwrap_or_else(|| panic!("module helper list.{item}"));
        assert_eq!(direct.arity, helper.arity);
    }
    for target in ["ts", "py", "go", "c", "rs"] {
        let spec =
            lt_verify::harness::build_harness_spec(target, &pkg, "wave3_verify_more.lt", ir, 10, 1);
        assert!(
            spec.skipped_ids.is_empty(),
            "{target} should support every ensures: skipped {:?}",
            spec.skipped_ids
        );
        for index in 0..11 {
            let id = format!("wave3_verify_more.more_contract#ensures[{index}]");
            assert!(
                spec.supported_ids.contains(&id),
                "{target} missing supported ensures[{index}]: {:?}",
                spec.supported_ids
            );
        }
    }
}

const WAVE3_HARNESS_SRC: &str = r#"wave3_harness :: package {
  list :: use "std"

  slice_contract :: api () -> Bool
    requires true
    ensures list.slice([1, 2, 3, 4], 1, 3) == [2, 3]
    ensures [1, 2, 3, 4].slice(3, 1) == []
    ensures list.slice([1, 2, 3], 0, 99) == [1, 2, 3]
    ensures list.slice([1, 2, 3], 99, 100) == []
    ensures list.take([1, 2, 3], 2) == [1, 2]
    ensures [1, 2, 3].take(99) == [1, 2, 3]
    ensures list.drop([1, 2, 3], 2) == [3]
    ensures [1, 2, 3].drop(99) == []
  { true }

  transform_contract :: api () -> Bool
    requires true
    ensures list.flat_map([1, 2, 3], (x) => [x]) == [1, 2, 3]
    ensures list.flat_map([1, 2], (x) => [x, x]) == [1, 1, 2, 2]
    ensures [1, 2, 3].flat_map((x) => if x == 2 { [8, 7] } else { [x] }) == [1, 8, 7, 3]
    ensures list.unique([3, 1, 3, 2, 1]) == [3, 1, 2]
    ensures [1, 1, 2].unique() == [1, 2]
    ensures list.min([3, 1, 2, 1]) == Some(1)
    ensures list.max([3, 1, 3, 2]) == Some(3)
    ensures [3, 1].min() == Some(1)
    ensures [1, 2, 3].max() == Some(3)
    ensures list.min(list.drop([1], 1)) == None
    ensures list.max(list.drop([1], 1)) == None
  { true }
}"#;

#[test]
fn wave3_list_helper_contracts_execute_in_native_harnesses() {
    let available: Vec<String> = ["ts", "py", "go", "c", "rs"]
        .into_iter()
        .filter(|target| target_tool_available(target))
        .map(str::to_string)
        .collect();
    if available.is_empty() {
        eprintln!("no target toolchain available; skipping wave3 harness execution");
        return;
    }
    let file = temp_file("harness", "wave3_harness.lt", WAVE3_HARNESS_SRC);
    let opts = CliOptions {
        files: vec![file.to_string_lossy().to_string()],
        levels: Levels {
            contracts: true,
            model: false,
            smt: false,
        },
        seeds: Some(5),
        targets: available.clone(),
        ..CliOptions::default()
    };
    let run = run_verify(&opts).expect("run verifier harnesses");
    let expected_counts = [("slice_contract", 8usize), ("transform_contract", 11usize)];
    for (proc, count) in expected_counts {
        for index in 0..count {
            let id = format!("wave3_harness.{proc}#ensures[{index}]");
            let ob = run
                .receipt
                .obligations
                .iter()
                .find(|obligation| obligation.id == id)
                .unwrap_or_else(|| panic!("missing obligation {id}"));
            assert_eq!(ob.status, Status::Tested, "{id}: {:?}", ob.reason);
            let targets = ob.targets.as_ref().expect("target entries");
            assert_eq!(targets.len(), available.len(), "{id} targets: {targets:?}");
            for entry in targets {
                let text = entry.to_string();
                assert!(
                    text.contains("\"status\":\"tested\"")
                        || text.contains("\"status\": \"tested\""),
                    "{id} target entry must be tested: {text}"
                );
            }
        }
    }

    let pkg = parse_program(WAVE3_HARNESS_SRC).expect("parse wave3 harness fixture");
    let ir = pkg.ir_program.as_ref().expect("IR attached");
    for target in &available {
        let spec =
            lt_verify::harness::build_harness_spec(target, &pkg, "wave3_harness.lt", ir, 5, 1);
        assert!(
            spec.skipped_ids.is_empty(),
            "{target} must stage both wave3 contracts: skipped {:?}",
            spec.skipped_ids
        );
        let rendered = lt_verify::harness::render_harness(&spec, &pkg).expect("render harness");
        assert!(
            rendered.content.contains("ltvMethod"),
            "{target} harness must render method dispatch"
        );
    }
}
