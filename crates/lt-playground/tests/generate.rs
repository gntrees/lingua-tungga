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
        "ok :: package {\n\n  export identity :: (n: Int) -> Int {\n    n\n  }\n\n  passes :: test {\n    expect.eq(identity(1), 1)\n  }\n\n}\n",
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
        "bad :: package {\n\n  export A :: struct {\n    field: Missing\n  }\n\n}\n",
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
        "helper :: package {\n\n  export twice :: (n: Int) -> Result<Int, NumError> {\n    n * 2\n  }\n\n}\n",
    );
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n\n  helper { twice } :: import\n\n  export identity :: (n: Int) -> Result<Int, NumError> {\n    twice(n)? / 2\n  }\n\n  passes :: test {\n    expect.eq(identity(2), 2)\n  }\n\n}\n",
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
        "helper :: package {\n\n  export twice :: (n: Int) -> Result<Int, NumError> {\n    n * 2\n  }\n\n}\n"
    );
}

#[test]
fn rejects_cases_that_export_nothing() {
    let root = temp_root("noexport");
    fixture(&root);
    write(
        &root,
        "cases/demo/ok.lt",
        "ok :: package {\n\n  passes :: test {\n    expect.eq(1, 1)\n  }\n\n}\n",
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
        "ok :: package {\n\n  hidden :: () -> Int {\n    1\n  }\n\n  export identity :: (n: Int) -> Result<Int, NumError> {\n    hidden() + n\n  }\n\n  passes :: test {\n    expect.eq(hidden(), 1)\n  }\n\n}\n",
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
fn rejects_a_case_whose_module_is_skipped() {
    let root = temp_root("value");
    fixture(&root);
    write(
        &root,
        "cases/demo/value.lt",
        "case_value :: package {\n\n  export identity :: (n: Int) -> Int {\n    n\n  }\n\n  passes :: test {\n    expect.eq(identity(1), 1)\n  }\n\n}\n",
    );
    write(
        &root,
        "cases/demo/value.toml",
        "title = \"value\"\nfeature = \"demo/run\"\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("no ts output emitted"), "{error}");
    assert!(error.contains("demo/value"), "{error}");
}

#[test]
fn rejects_a_case_file_with_two_packages() {
    let root = temp_root("multi");
    fixture(&root);
    write(
        &root,
        "cases/demo/multi.lt",
        "multi :: package {\n\n  helper { twice } :: import\n\n  export quadruple :: (n: Int) -> Result<Int, NumError> {\n    twice(twice(n)?)\n  }\n\n  doubles_twice :: test {\n    expect.eq(quadruple(2), 8)\n  }\n\n}\n\nhelper :: package {\n\n  export twice :: (n: Int) -> Result<Int, NumError> {\n    n * 2\n  }\n\n}\n",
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
        "bad :: package {\n\n  export big :: () -> Int {\n    99999999999999999999\n  }\n\n}\n",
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
        "bad :: package {\n\n  export A :: struct {\n    field: Missing\n  }\n\n}\n",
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
