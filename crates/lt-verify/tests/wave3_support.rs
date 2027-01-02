use lt_verify::frontend::parse_program;
use lt_verify::obligation::Status;
use lt_verify::property::{tier1_options, verify_contracts};
use lt_verify::runtime::Runtime;
use lt_verify::support::{module_helper, resolve_std_helper};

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
