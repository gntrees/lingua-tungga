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
title = "Runnable cases"
spec = "#1"

[[feature]]
id = "demo/diag"
title = "Error cases"
spec = "#15"
"##,
    );
    write(
        root,
        "cases/demo/ok.lt",
        "package ok {\n\n  export fn identity(n: Int) -> Int {\n    n\n  }\n\n  test \"passes\" {\n    expect.eq(identity(1), 1)\n  }\n\n}\n",
    );
    write(
        root,
        "cases/demo/ok.toml",
        "title = \"A runnable case\"\nfeature = \"demo/run\"\nwhy = \"because\"\n",
    );
    write(
        root,
        "diagnostics/bad.lt",
        "package bad {\n\n  export struct A {\n    field: Missing\n  }\n\n}\n",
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
        out: root.join("out"),
        allow_stale,
    }
}

#[test]
fn generates_a_page_from_cases() {
    let root = temp_root("ok");
    fixture(&root);
    let summary = generate(&options(&root, true)).unwrap();
    assert_eq!(summary.cases, 1);
    assert_eq!(summary.diagnostics, 1);
    assert_eq!(summary.features, 2);
    assert!(!summary.stale_evidence);

    let html = std::fs::read_to_string(root.join("out/index.html")).unwrap();
    assert!(html.contains("A runnable case"), "case missing from page");
    assert!(
        html.contains("A failing case"),
        "diagnostic missing from page"
    );
    assert!(html.contains("unknown type"), "diagnostic message missing");
    assert!(html.contains("const DATA ="), "data missing");
}

#[test]
fn page_carries_usage_programs_and_recorded_output() {
    let root = temp_root("usage");
    fixture(&root);
    write(
        &root,
        "usage.json",
        r#"{"schema":1,"cases":{"demo/ok":{"ts":{"status":"pass","lines":["1"]},"py":{"status":"pass","lines":["1"]},"go":{"status":"fail","lines":[]}}}}"#,
    );
    generate(&options(&root, true)).unwrap();

    let html = std::fs::read_to_string(root.join("out/index.html")).unwrap();
    assert!(
        html.contains("m0._lt_ok_identity(1"),
        "usage program missing from page"
    );
    assert!(
        html.contains("lt.print("),
        "usage program should print instead of assert"
    );
    assert!(html.contains("\"usageOutput\""), "usage output missing");
    assert!(
        html.contains("\"go\":\"fail\""),
        "usage failure should mark go"
    );
}

#[test]
fn rejects_cases_that_export_nothing() {
    let root = temp_root("noexport");
    fixture(&root);
    write(
        &root,
        "cases/demo/ok.lt",
        "package ok {\n\n  test \"passes\" {\n    expect.eq(1, 1)\n  }\n\n}\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("exports nothing"), "{error}");
}

#[test]
fn refuses_features_without_cases() {
    let root = temp_root("coverage");
    fixture(&root);
    write(
        &root,
        "features.toml",
        "[[feature]]\nid = \"demo/run\"\ntitle = \"ada\"\n\n[[feature]]\nid = \"demo/diag\"\ntitle = \"ada juga\"\n\n[[feature]]\nid = \"demo/missing\"\ntitle = \"tidak ada\"\n",
    );
    let error = generate(&options(&root, true)).unwrap_err();
    assert!(error.contains("without a case"), "{error}");
    assert!(error.contains("demo/missing"), "{error}");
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
    let html = std::fs::read_to_string(root.join("out/index.html")).unwrap();
    assert!(html.contains("\"stale\":true"), "stale flag missing");
}

fn data_blob(html: &str) -> &str {
    let start = html.find("const DATA = ").expect("data missing") + "const DATA = ".len();
    let end = html[start..].find(";\n").expect("data terminator missing") + start;
    &html[start..end]
}

#[test]
fn data_blob_cannot_close_the_script() {
    let root = temp_root("script");
    fixture(&root);
    write(
        &root,
        "cases/demo/ok.lt",
        "package ok {\n\n  // </script><script>alert(1)</script>\n  export fn identity(n: Int) -> Int {\n    n\n  }\n\n  test \"passes\" {\n    expect.eq(identity(1), 1)\n  }\n\n}\n",
    );
    write(
        &root,
        "usage.json",
        "{\"schema\":1,\"cases\":{\"demo/ok\":{\"ts\":{\"status\":\"pass\",\"lines\":[\"</script>\"]},\"py\":{\"status\":\"pass\",\"lines\":[\"</script>\"]},\"go\":{\"status\":\"pass\",\"lines\":[\"</script>\"]}}}}",
    );
    generate(&options(&root, true)).unwrap();

    let html = std::fs::read_to_string(root.join("out/index.html")).unwrap();
    let blob = data_blob(&html);
    assert!(
        !blob.contains("</script>"),
        "raw </script> inside the data blob"
    );

    let data: serde_json::Value = serde_json::from_str(blob).expect("data blob is not JSON");
    let case = &data["cases"][0];
    assert!(
        case["source"]
            .as_str()
            .unwrap()
            .contains("// </script><script>alert(1)</script>"),
        "source did not round-trip: {}",
        case["source"]
    );
    assert_eq!(case["usageOutput"]["ts"][0], "</script>");
    assert_eq!(case["usageOutput"]["py"][0], "</script>");
    assert_eq!(case["usageOutput"]["go"][0], "</script>");
}

#[test]
fn rejects_a_case_whose_module_is_skipped() {
    let root = temp_root("value");
    fixture(&root);
    write(
        &root,
        "cases/demo/value.lt",
        "package case_value {\n\n  export fn identity(n: Int) -> Int {\n    n\n  }\n\n  test \"passes\" {\n    expect.eq(identity(1), 1)\n  }\n\n}\n",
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
        "package multi {\n\n  import helper { twice }\n\n  export fn quadruple(n: Int) -> Int {\n    twice(twice(n))\n  }\n\n  test \"doubles twice\" {\n    expect.eq(quadruple(2), 8)\n  }\n\n}\n\npackage helper {\n\n  export fn twice(n: Int) -> Int {\n    n * 2\n  }\n\n}\n",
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
        "package bad {\n\n  export fn big() -> Int {\n    99999999999999999999\n  }\n\n}\n",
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

    let html = std::fs::read_to_string(root.join("out/index.html")).unwrap();
    let data: serde_json::Value = serde_json::from_str(data_blob(&html)).unwrap();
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
fn punctuation_is_not_highlighted_as_a_keyword() {
    let root = temp_root("highlight");
    fixture(&root);
    generate(&options(&root, true)).unwrap();

    let html = std::fs::read_to_string(root.join("out/index.html")).unwrap();
    let data: serde_json::Value = serde_json::from_str(data_blob(&html)).unwrap();
    let source_html = data["cases"][0]["sourceHtml"].as_str().unwrap();
    assert!(
        source_html.contains("class=\"tok-kw\">package</span>"),
        "keywords should still be highlighted: {source_html}"
    );
    for punctuation in ["{", "(", ":", ".", "-&gt;"] {
        assert!(
            !source_html.contains(&format!("class=\"tok-kw\">{punctuation}</span>")),
            "`{punctuation}` highlighted as a keyword: {source_html}"
        );
    }
}

#[test]
fn diagnostic_cases_under_cases_count_as_recorded() {
    let root = temp_root("case-diagnostic");
    fixture(&root);
    write(
        &root,
        "cases/demo/bad.lt",
        "package bad {\n\n  export struct A {\n    field: Missing\n  }\n\n}\n",
    );
    write(
        &root,
        "cases/demo/bad.toml",
        "title = \"bad under cases\"\nfeature = \"demo/run\"\nkind = \"diagnostic\"\nexpect = \"unknown type\"\n",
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
