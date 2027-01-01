use std::path::{Path, PathBuf};

use lt_playground::{generate, Options};

fn temp_root(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-playground-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let dir = std::env::temp_dir().join(unique);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &Path, path: &str, contents: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, contents).unwrap();
}

fn fixture(root: &Path) {
    write(
        root,
        "features.toml",
        r##"
[[feature]]
id = "demo/run"
group = "basic"
title = "Runnable cases"
spec = "#1"

[[feature]]
id = "demo/diag"
group = "debugging"
title = "Error cases"
spec = "#15"
"##,
    );
    write(
        root,
        "cases/demo/ok.lt",
        "ok :: package {\n  expect :: use \"std\"\n\n  identity :: (n: I64) -> I64 {\n    n\n  }\n\n  passes :: test {\n    expect.eq(identity(1), 1)\n  }\n\n  expose { identity }\n}\n",
    );
    write(
        root,
        "curriculum.toml",
        r#"
[[chapter]]
id = "start"
title = "Start"
intro = "The first lesson"
cases = ["demo/ok"]

[[chapter]]
id = "errors"
title = "Errors"
cases = ["diag/bad"]
"#,
    );
    write(
        root,
        "cases/demo/ok.toml",
        "title = \"A runnable case\"\nfeature = \"demo/run\"\nwhy = \"because\"\ntry = \"change it\"\ndocs = \"/docs/demo\"\n",
    );
    write(
        root,
        "diagnostics/bad.lt",
        "bad :: package {\n\n  A :: struct {\n    field: Missing\n  }\n\n  expose { A }\n}\n",
    );
    write(
        root,
        "diagnostics/bad.toml",
        "title = \"A failing case\"\nfeature = \"demo/diag\"\nwhy = \"must fail\"\nexpect = \"unknown type\"\n",
    );
}

fn options(root: &Path, allow_stale: bool) -> Options {
    Options {
        root: root.to_path_buf(),
        out: root.join("out/corpus.json"),
        allow_stale,
    }
}

fn corpus(root: &Path) -> serde_json::Value {
    let text = std::fs::read_to_string(root.join("out/corpus.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn writes_a_corpus_from_cases() {
    let root = temp_root("ok");
    fixture(&root);
    let summary = generate(&options(&root, true)).unwrap();
    assert_eq!(summary.cases, 1);
    assert_eq!(summary.diagnostics, 1);
    assert_eq!(summary.features, 2);
    assert!(!summary.stale_evidence);
    assert!(summary.output.ends_with("out/corpus.json"));

    let data = corpus(&root);
    assert_eq!(data["schema"], 1);
    let run = data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "demo/ok")
        .unwrap();
    assert_eq!(run["title"], "A runnable case");
    assert_eq!(run["why"], "because");
    assert_eq!(run["feature"], "demo/run");
    assert_eq!(run["spec"], "#1");
    assert_eq!(run["kind"], "run");
    assert_eq!(run["try"], "change it");
    assert_eq!(run["docs"], "/docs/demo");
    assert_eq!(data["curriculum"][0]["id"], "start");
    assert_eq!(data["curriculum"][0]["title"], "Start");
    assert_eq!(data["curriculum"][0]["intro"], "The first lesson");
    assert_eq!(data["curriculum"][0]["cases"][0], "demo/ok");
    assert_eq!(data["curriculum"][1]["cases"][0], "diag/bad");
    assert_eq!(run["entry"], "ok.lt");
    assert!(run["files"]["ok.lt"].as_str().unwrap().contains("identity"));
    let diagnostic = data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "diag/bad")
        .unwrap();
    assert!(
        diagnostic["diagnostic"]
            .as_str()
            .unwrap()
            .contains("unknown type"),
        "recorded diagnostic missing"
    );
    let feature = data["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|feature| feature["id"] == "demo/run")
        .unwrap();
    assert_eq!(feature["cases"][0], "demo/ok");
    assert_eq!(feature["group"], "basic");
}

#[test]
fn corpus_carries_recorded_status_and_stdout() {
    let root = temp_root("usage");
    fixture(&root);
    write(
        &root,
        "usage.json",
        r#"{"schema":1,"cases":{"demo/ok":{"ts":{"status":"pass","lines":["1"]},"py":{"status":"pass","lines":["1"]},"go":{"status":"fail","lines":[]}}}}"#,
    );
    generate(&options(&root, true)).unwrap();

    let data = corpus(&root);
    let case = data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "demo/ok")
        .unwrap();
    assert_eq!(case["stdout"]["ts"][0], "1");
    assert_eq!(case["stdout"]["py"][0], "1");
    assert_eq!(case["status"]["go"], "fail");
    // Recorded `pass`/`fail` lives in evidence.json; usage.json only marks failures.
    assert_eq!(case["status"]["ts"], "not-run");
}

#[test]
fn corpus_includes_import_helpers_as_files() {
    let root = temp_root("helpers");
    fixture(&root);
    write(
        &root,
        "cases/demo/_helper.lt",
        "helper :: package {\n\n  twice :: (n: I64) -> Result<I64, NumError> {\n    n * 2\n  }\n\n  expose { twice }\n}\n",
    );
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n  helper { twice } :: use\n  expect :: use \"std\"\n\n  identity :: (n: I64) -> Result<I64, NumError> {\n    twice(n)? / 2\n  }\n\n  passes :: test {\n    expect.eq(identity(2), 2)\n  }\n\n  expose { identity }\n}\n",
    );
    generate(&options(&root, true)).unwrap();

    let data = corpus(&root);
    let case = data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "demo/ok")
        .unwrap();
    assert_eq!(case["entry"], "ok.lt");
    assert_eq!(
        case["files"]["_helper.lt"].as_str().unwrap(),
        "helper :: package {\n\n  twice :: (n: I64) -> Result<I64, NumError> {\n    n * 2\n  }\n\n  expose { twice }\n}\n"
    );
}

#[test]
fn rejects_cases_that_export_nothing() {
    let root = temp_root("noexport");
    fixture(&root);
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n  expect :: use \"std\"\n\n  passes :: test {\n    expect.eq(1, 1)\n  }\n\n}\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("exports nothing"), "{error}");
}

#[test]
fn rejects_a_usage_test_that_calls_a_private_declaration() {
    let root = temp_root("privateusage");
    fixture(&root);
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n  expect :: use \"std\"\n\n  hidden :: () -> I64 {\n    1\n  }\n\n  identity :: (n: I64) -> Result<I64, NumError> {\n    hidden() + n\n  }\n\n  passes :: test {\n    expect.eq(hidden(), 1)\n  }\n\n  expose { identity }\n}\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("uses private `hidden`"), "{error}");
}

#[test]
fn corpus_carries_the_curriculum_order() {
    let root = temp_root("curriculum-order");
    fixture(&root);
    write(
        &root,
        "curriculum.toml",
        "[[chapter]]\nid = \"start\"\ntitle = \"Start\"\nintro = \"One\"\ncases = [\"diag/bad\", \"demo/ok\"]\n",
    );
    generate(&options(&root, true)).unwrap();
    let data = corpus(&root);
    assert_eq!(data["curriculum"][0]["cases"][0], "diag/bad");
    assert_eq!(data["curriculum"][0]["cases"][1], "demo/ok");
    assert_eq!(data["curriculum"][0]["intro"], "One");
}

#[test]
fn rejects_unknown_curriculum_cases() {
    let root = temp_root("curriculum-unknown");
    fixture(&root);
    write(
        &root,
        "curriculum.toml",
        "[[chapter]]\nid = \"start\"\ntitle = \"Start\"\ncases = [\"demo/ok\", \"diag/bad\", \"demo/nope\"]\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("unknown case `demo/nope`"), "{error}");
}

#[test]
fn rejects_duplicate_curriculum_cases() {
    let root = temp_root("curriculum-dup");
    fixture(&root);
    write(
        &root,
        "curriculum.toml",
        "[[chapter]]\nid = \"start\"\ntitle = \"Start\"\ncases = [\"demo/ok\", \"diag/bad\", \"demo/ok\"]\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(
        error.contains("lists case `demo/ok` more than once"),
        "{error}"
    );
}

#[test]
fn rejects_cases_missing_from_the_curriculum() {
    let root = temp_root("curriculum-missing");
    fixture(&root);
    write(
        &root,
        "curriculum.toml",
        "[[chapter]]\nid = \"start\"\ntitle = \"Start\"\ncases = [\"demo/ok\"]\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(
        error.contains("missing from playground/curriculum.toml"),
        "{error}"
    );
    assert!(error.contains("diag/bad"), "{error}");
}

#[test]
fn refuses_features_without_cases() {
    let root = temp_root("coverage");
    fixture(&root);
    write(
        &root,
        "features.toml",
        "[[feature]]\nid = \"demo/run\"\ngroup = \"basic\"\ntitle = \"ada\"\n\n[[feature]]\nid = \"demo/diag\"\ngroup = \"debugging\"\ntitle = \"ada juga\"\n\n[[feature]]\nid = \"demo/missing\"\ngroup = \"advanced\"\ntitle = \"tidak ada\"\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("without a case"), "{error}");
    assert!(error.contains("demo/missing"), "{error}");
}

#[test]
fn rejects_features_with_an_unknown_group() {
    let root = temp_root("group");
    fixture(&root);
    write(
        &root,
        "features.toml",
        "[[feature]]\nid = \"demo/run\"\ngroup = \"expert\"\ntitle = \"ada\"\n\n[[feature]]\nid = \"demo/diag\"\ngroup = \"debugging\"\ntitle = \"ada juga\"\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("invalid group `expert`"), "{error}");
}

#[test]
fn stale_evidence_is_rejected_unless_allowed() {
    let root = temp_root("stale");
    fixture(&root);
    write(
        &root,
        "evidence.json",
        r#"{"schema":1,"generated_at":"now","targets":{},"cases":{"other/case":{"ts":true,"py":true,"go":true}}}"#,
    );
    let error = generate(&options(&root, false)).unwrap_err();
    assert!(error.contains("does not match"), "{error}");
    assert!(error.contains("scripts/playground.sh"), "{error}");

    let summary = generate(&options(&root, true)).unwrap();
    assert!(summary.stale_evidence);
    assert_eq!(corpus(&root)["stale"], true);
}

#[test]
fn accepts_a_case_named_value() {
    let root = temp_root("value");
    fixture(&root);
    write(
        &root,
        "cases/demo/value.lt",
        "case_value :: package {\n  expect :: use \"std\"\n\n  identity :: (n: I64) -> I64 {\n    n\n  }\n\n  passes :: test {\n    expect.eq(identity(1), 1)\n  }\n\n  expose { identity }\n}\n",
    );
    write(
        &root,
        "cases/demo/value.toml",
        "title = \"value\"\nfeature = \"demo/run\"\n",
    );
    write(
        &root,
        "curriculum.toml",
        "[[chapter]]\nid = \"start\"\ntitle = \"Start\"\nintro = \"The first lesson\"\ncases = [\"demo/ok\", \"demo/value\", \"diag/bad\"]\n",
    );
    let summary = generate(&options(&root, true)).unwrap();
    assert_eq!(summary.cases, 2);
    let data = corpus(&root);
    let case = data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "demo/value")
        .unwrap();
    assert_eq!(case["title"], "value");
}

#[test]
fn rejects_a_case_file_with_two_packages() {
    let root = temp_root("multi");
    fixture(&root);
    write(
        &root,
        "cases/demo/multi.lt",
        "multi :: package {\n  helper { twice } :: use\n  expect :: use \"std\"\n\n  quadruple :: (n: I64) -> Result<I64, NumError> {\n    twice(twice(n)?)\n  }\n\n  doubles_twice :: test {\n    expect.eq(quadruple(2), 8)\n  }\n\n  expose { quadruple }\n}\n\nhelper :: package {\n\n  twice :: (n: I64) -> Result<I64, NumError> {\n    n * 2\n  }\n\n  expose { twice }\n}\n",
    );
    write(
        &root,
        "cases/demo/multi.toml",
        "title = \"multi\"\nfeature = \"demo/run\"\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("more than one package"), "{error}");
    assert!(error.contains("demo/multi"), "{error}");
}

#[test]
fn corrupt_evidence_is_reported() {
    let root = temp_root("corrupt-evidence");
    fixture(&root);
    write(&root, "evidence.json", r#"{"schema":1,"cases":{"demo/ok":"#);
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("evidence.json"), "{error}");
}

#[test]
fn corrupt_usage_is_reported() {
    let root = temp_root("corrupt-usage");
    fixture(&root);
    write(&root, "usage.json", r#"{"schema":1,"cases":{"demo/ok":"#);
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("usage.json"), "{error}");
}

#[test]
fn wrong_diagnostic_expectation_fails_generation() {
    let root = temp_root("diag");
    fixture(&root);
    write(
        &root,
        "diagnostics/bad.toml",
        "title = \"Kasus gagal\"\nfeature = \"demo/diag\"\nwhy = \"harus gagal\"\nexpect = \"pesan yang tidak ada\"\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("no diagnostic contains"), "{error}");
}

#[test]
fn wrong_expect_reports_lowering_diagnostics() {
    let root = temp_root("lowering-expect");
    fixture(&root);
    write(
        &root,
        "diagnostics/bad.lt",
        "bad :: package {\n\n  big :: () -> I64 {\n    99999999999999999999\n  }\n\n  expose { big }\n}\n",
    );
    write(
        &root,
        "diagnostics/bad.toml",
        "title = \"oversized literal\"\nfeature = \"demo/diag\"\nexpect = \"pesan yang tidak ada\"\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("no diagnostic contains"), "{error}");
    assert!(error.contains("does not fit"), "{error}");
}

#[test]
fn unrecorded_targets_are_not_run() {
    let root = temp_root("partial-evidence");
    fixture(&root);
    write(
        &root,
        "evidence.json",
        r#"{"schema":1,"generated_at":"now","targets":{},"case_targets":["ts"],"cases":{"demo/ok":{"ts":true}}}"#,
    );
    let summary = generate(&options(&root, false)).unwrap();
    assert!(!summary.stale_evidence);

    let data = corpus(&root);
    let case = data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "demo/ok")
        .unwrap();
    assert_eq!(case["status"]["ts"], "pass");
    assert_eq!(case["status"]["py"], "not-run");
    assert_eq!(case["status"]["go"], "not-run");
}

#[test]
fn diagnostic_cases_under_cases_count_as_recorded() {
    let root = temp_root("case-diagnostic");
    fixture(&root);
    write(
        &root,
        "cases/demo/bad.lt",
        "bad :: package {\n\n  A :: struct {\n    field: Missing\n  }\n\n  expose { A }\n}\n",
    );
    write(
        &root,
        "cases/demo/bad.toml",
        "title = \"bad under cases\"\nfeature = \"demo/run\"\nkind = \"diagnostic\"\nexpect = \"unknown type\"\n",
    );
    write(
        &root,
        "curriculum.toml",
        "[[chapter]]\nid = \"start\"\ntitle = \"Start\"\ncases = [\"demo/ok\", \"demo/bad\", \"diag/bad\"]\n",
    );
    write(
        &root,
        "evidence.json",
        r#"{"schema":1,"generated_at":"now","targets":{},"case_targets":["ts"],"cases":{"demo/ok":{"ts":true},"demo/bad":{"ts":true}}}"#,
    );
    let summary = generate(&options(&root, false)).unwrap();
    assert!(!summary.stale_evidence);
    assert_eq!(summary.cases, 1);
    assert_eq!(summary.diagnostics, 2);
}

#[test]
fn rejects_duplicate_case_ids_across_cases_and_diagnostics() {
    let root = temp_root("duplicate-id");
    fixture(&root);
    write(
        &root,
        "cases/diag/bad.lt",
        "bad :: package {\n\n  A :: struct {\n    field: Missing\n  }\n\n  expose { A }\n}\n",
    );
    write(
        &root,
        "cases/diag/bad.toml",
        "title = \"A failing case\"\nfeature = \"demo/run\"\nkind = \"diagnostic\"\nexpect = \"unknown type\"\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("duplicate case id `diag/bad`"), "{error}");
    assert!(error.contains("cases/diag/bad.lt"), "{error}");
    assert!(error.contains("diagnostics/bad.lt"), "{error}");
}

#[test]
fn rejects_a_usage_test_that_matches_a_private_enum() {
    let root = temp_root("private-enum-match");
    fixture(&root);
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n  expect :: use \"std\"\n\n  Hidden :: enum {\n    A\n  }\n\n  make :: () -> Hidden {\n    Hidden.A\n  }\n\n  passes :: test {\n    match make() {\n      Hidden.A => expect.true(true)\n    }\n  }\n\n  expose { make }\n}\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("uses private `Hidden`"), "{error}");
}

#[test]
fn rejects_a_usage_test_with_a_private_binding_pattern_type() {
    let root = temp_root("private-binding-match");
    fixture(&root);
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n  expect :: use \"std\"\n\n  Hidden :: struct {\n    x: I64\n  }\n\n  make :: () -> Hidden {\n    Hidden(x: 1)\n  }\n\n  passes :: test {\n    match make() {\n      hidden => expect.eq(hidden.x, 1)\n    }\n  }\n\n  expose { make }\n}\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("uses private `Hidden`"), "{error}");
}

#[test]
fn imported_calls_do_not_cover_same_named_local_exports() {
    let root = temp_root("cross-module-coverage");
    fixture(&root);
    write(
        &root,
        "cases/demo/_helper.lt",
        "helper :: package {\n\n  foo :: (n: I64) -> I64 {\n    n\n  }\n\n  expose { foo }\n}\n",
    );
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n  helper :: use\n  expect :: use \"std\"\n\n  foo :: (n: I64) -> I64 {\n    n\n  }\n\n  bar :: (n: I64) -> I64 {\n    n\n  }\n\n  passes :: test {\n    expect.eq(helper.foo(1), 1)\n    expect.eq(bar(1), 1)\n  }\n\n  expose { bar, foo }\n}\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(
        error.contains("exported function `foo` is never called"),
        "{error}"
    );
}

#[test]
fn api_usage_allows_names_that_merely_contain_impl() {
    let root = temp_root("api-impl-names");
    fixture(&root);
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n  expect :: use \"std\"\n\n  imply :: api (n: I64) -> I64 {\n    n\n  }\n\n  implement :: api (n: I64) -> I64 {\n    n\n  }\n\n  implode :: api (n: I64) -> I64 {\n    n\n  }\n\n  passes :: test {\n    expect.eq(imply(1), 1)\n    expect.eq(implement(1), 1)\n    expect.eq(implode(1), 1)\n  }\n\n  expose { implement, implode, imply }\n}\n",
    );
    generate(&options(&root, true)).unwrap();
}

#[test]
fn rejects_an_unknown_case_kind() {
    let root = temp_root("bad-kind");
    fixture(&root);
    write(
        &root,
        "cases/demo/typo.lt",
        "typo :: package {\n  expect :: use \"std\"\n\n  identity :: (n: I64) -> I64 {\n    n\n  }\n\n  passes :: test {\n    expect.eq(identity(1), 1)\n  }\n\n  expose { identity }\n}\n",
    );
    write(
        &root,
        "cases/demo/typo.toml",
        "title = \"typo\"\nfeature = \"demo/run\"\nkind = \"diagnsotic\"\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("invalid kind `diagnsotic`"), "{error}");
    assert!(error.contains("demo/typo"), "{error}");
}

#[test]
fn corpus_omits_unimported_import_helpers() {
    let root = temp_root("unused-helper");
    fixture(&root);
    write(
        &root,
        "cases/demo/_used.lt",
        "used :: package {\n\n  twice :: (n: I64) -> I64 {\n    n\n  }\n\n  expose { twice }\n}\n",
    );
    write(
        &root,
        "cases/demo/_unused.lt",
        "unused :: package {\n\n  nope :: () -> I64 {\n    0\n  }\n\n  expose { nope }\n}\n",
    );
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n  used { twice } :: use\n  expect :: use \"std\"\n\n  identity :: (n: I64) -> I64 {\n    twice(n)\n  }\n\n  passes :: test {\n    expect.eq(identity(2), 2)\n  }\n\n  expose { identity }\n}\n",
    );
    generate(&options(&root, true)).unwrap();

    let data = corpus(&root);
    let case = data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "demo/ok")
        .unwrap();
    let files = case["files"].as_object().unwrap();
    assert!(files.contains_key("_used.lt"));
    assert!(!files.contains_key("_unused.lt"), "{files:?}");
}

#[test]
fn allows_a_usage_test_matching_an_exported_enum_with_a_shared_variant_name() {
    let root = temp_root("public-enum-match");
    fixture(&root);
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n  expect :: use \"std\"\n\n  Hidden :: enum {\n    A\n    B\n  }\n\n  Visible :: enum {\n    A\n    B\n  }\n\n  make :: () -> Visible {\n    Visible.A\n  }\n\n  passes :: test {\n    match make() {\n      Visible.A => expect.true(true)\n      Visible.B => expect.true(true)\n    }\n  }\n\n  expose { Visible, make }\n}\n",
    );
    generate(&options(&root, true)).unwrap();
}

#[test]
fn rejects_a_usage_binding_pattern_of_a_private_api_handle() {
    let root = temp_root("private-handle-match");
    fixture(&root);
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n  expect :: use \"std\"\n\n  Secret :: api handle\n\n  make :: () -> Option<Secret> {\n    None\n  }\n\n  passes :: test {\n    match make() {\n      Some(secret) => expect.true(true)\n      None => expect.true(true)\n    }\n  }\n\n  expose { make }\n}\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("uses private `Secret`"), "{error}");
}

#[test]
fn keeps_a_failing_import_helper_in_the_case_files() {
    let root = temp_root("failing-helper");
    fixture(&root);
    write(
        &root,
        "cases/demo/_helper.lt",
        "ok :: package {\n\n  y :: () -> I64 {\n    2\n  }\n\n  expose { y }\n}\n",
    );
    write(
        &root,
        "cases/demo/_other.lt",
        "helper :: package {\n\n  x :: () -> I64 {\n    1\n  }\n\n  expose { x }\n}\n",
    );
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n  helper { x } :: use\n  expect :: use \"std\"\n\n  passes :: test {\n    expect.eq(x(), 1)\n  }\n\n}\n",
    );
    write(
        &root,
        "cases/demo/ok.toml",
        "title = \"duplicate package\"\nfeature = \"demo/run\"\nkind = \"diagnostic\"\nexpect = \"already declared in `_helper.lt`\"\n",
    );
    generate(&options(&root, true)).unwrap();

    let data = corpus(&root);
    let case = data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "demo/ok")
        .unwrap();
    let files = case["files"].as_object().unwrap();
    assert!(files.contains_key("_helper.lt"), "{files:?}");
}

#[test]
fn rejects_a_usage_test_that_binds_a_private_type_with_let() {
    let root = temp_root("private-let");
    fixture(&root);
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n  expect :: use \"std\"\n\n  Hidden :: struct {\n    x: I64\n  }\n\n  make :: () -> Hidden {\n    Hidden(x: 1)\n  }\n\n  passes :: test {\n    hidden :: make()\n    expect.true(true)\n  }\n\n  expose { make }\n}\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("uses private `Hidden`"), "{error}");
}

#[test]
fn rejects_a_usage_test_that_renders_a_private_type_in_a_literal() {
    let root = temp_root("private-literal");
    fixture(&root);
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n  list { List } :: use \"std\"\n  expect :: use \"std\"\n\n  Hidden :: struct {\n    x: I64\n  }\n\n  make :: () -> Hidden {\n    Hidden(x: 1)\n  }\n\n  passes :: test {\n    xs: List<Hidden> :: [make()]\n    expect.true(true)\n  }\n\n  expose { make }\n}\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("uses private `Hidden`"), "{error}");
}

#[test]
fn api_usage_allows_public_names_ending_in_impl() {
    let root = temp_root("api-impl-suffix");
    fixture(&root);
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n  expect :: use \"std\"\n\n  optimize_impl :: api (n: I64) -> I64 {\n    n\n  }\n\n  passes :: test {\n    expect.eq(optimize_impl(1), 1)\n  }\n\n  expose { optimize_impl }\n}\n",
    );
    generate(&options(&root, true)).unwrap();
}

#[test]
fn rejects_duplicate_feature_ids() {
    let root = temp_root("duplicate-feature");
    fixture(&root);
    write(
        &root,
        "features.toml",
        "[[feature]]\nid = \"demo/run\"\ngroup = \"basic\"\ntitle = \"One\"\nspec = \"#1\"\n\n[[feature]]\nid = \"demo/diag\"\ngroup = \"debugging\"\ntitle = \"Two\"\nspec = \"#15\"\n\n[[feature]]\nid = \"demo/run\"\ngroup = \"basic\"\ntitle = \"Again\"\nspec = \"#2\"\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("more than once"), "{error}");
    assert!(error.contains("demo/run"), "{error}");
}

#[cfg(unix)]
#[test]
fn skips_symlinked_directory_cycles() {
    let root = temp_root("symlink-loop");
    fixture(&root);
    std::os::unix::fs::symlink(".", root.join("cases/demo/loop")).unwrap();
    let summary = generate(&options(&root, true)).unwrap();
    assert_eq!(summary.cases, 1);
    let data = corpus(&root);
    let ids: Vec<&str> = data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| case["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["demo/ok", "diag/bad"]);
}

#[cfg(unix)]
#[test]
fn skips_symlinked_case_inputs_outside_cases_root() {
    let root = temp_root("symlink-outside");
    fixture(&root);
    let outside = temp_root("symlink-outside-target");
    write(
        &outside,
        "leak.lt",
        "leak :: package {\n  secret :: () -> Utf8 { \"TOP_SECRET\" }\n\n  expose { secret }\n}\n",
    );
    write(&outside, "leak.toml", "title = \"leak\"\nwhy = \"leak\"\ntry = \"leak\"\ndocs = \"/docs/leak\"\nfeature = \"demo/run\"\n");
    std::os::unix::fs::symlink(outside.join("leak.lt"), root.join("cases/demo/leak.lt")).unwrap();
    std::os::unix::fs::symlink(outside.join("leak.toml"), root.join("cases/demo/leak.toml"))
        .unwrap();
    std::os::unix::fs::symlink(&outside, root.join("cases/outside-dir")).unwrap();
    write(
        &outside,
        "_secret.lt",
        "secret_helper :: package {\n  value :: () -> Utf8 { \"TOP_SECRET\" }\n\n  expose { value }\n}\n",
    );
    std::os::unix::fs::symlink(
        outside.join("_secret.lt"),
        root.join("cases/demo/_secret.lt"),
    )
    .unwrap();

    let summary = generate(&options(&root, true)).unwrap();
    assert_eq!(summary.cases, 1);
    let data = corpus(&root);
    let ids: Vec<&str> = data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| case["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["demo/ok", "diag/bad"]);
    let text = std::fs::read_to_string(root.join("out/corpus.json")).unwrap();
    assert!(!text.contains("TOP_SECRET"), "{text}");
    assert!(!text.contains("outside-dir"), "{text}");
}

#[cfg(unix)]
#[test]
fn rejects_non_utf8_case_directory_names() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let root = temp_root("bad-dir-name");
    fixture(&root);
    let name = OsString::from_vec(vec![b'd', b'e', b'm', b'o', 0xff]);
    std::fs::create_dir_all(root.join("cases").join(name)).unwrap();
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("invalid directory name"), "{error}");
}
