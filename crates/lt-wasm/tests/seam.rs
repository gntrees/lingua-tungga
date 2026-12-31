use serde_json::Value;

fn compile_json(files: Value, entry: &str) -> Value {
    let response = lt_wasm::compile(&files.to_string(), entry);
    serde_json::from_str(&response).expect("compile response is JSON")
}

#[test]
fn public_compile_boundary_reports_success_and_all_target_outputs() {
    let files = serde_json::json!({
        "main.lt": "main :: package {\n  answer :: () -> I64 { 42 }\n\n  expose { answer }\n}\n"
    });
    let response = compile_json(files, "main.lt");

    assert_eq!(response["ok"], true, "response: {response}");
    for target in ["ts", "py", "go", "c", "rs"] {
        let outputs = response["outputs"][target]
            .as_array()
            .unwrap_or_else(|| panic!("missing {target} outputs: {response}"));
        assert!(!outputs.is_empty(), "empty {target} outputs");
    }
    assert_eq!(response["out"], "out");
}

#[test]
fn public_compile_boundary_returns_positioned_diagnostics() {
    let files = serde_json::json!({
        "main.lt": "broken :: package {\n  f :: () -> I64 {\n    \"text\"\n  }\n\n  expose { f }\n}\n"
    });
    let response = compile_json(files, "main.lt");

    assert_eq!(response["ok"], false, "response: {response}");
    let diagnostics = response["diagnostics"]
        .as_array()
        .expect("diagnostics array");
    assert!(!diagnostics.is_empty());
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic["file"], "main.lt");
    assert!(diagnostic["line"].as_u64().unwrap() >= 2);
    assert!(diagnostic["col"].as_u64().unwrap() >= 1);
    assert!(diagnostic["message"]
        .as_str()
        .is_some_and(|m| !m.is_empty()));
}

#[test]
fn public_compile_boundary_rejects_malformed_input_without_panicking() {
    let response: Value =
        serde_json::from_str(&lt_wasm::compile("not-json", "main.lt")).expect("error JSON");
    assert_eq!(response["ok"], false);
    assert!(response["diagnostics"][0]["message"]
        .as_str()
        .is_some_and(|m| m.contains("JSON")));
}

#[test]
fn prelude_output_name_avoids_a_user_value_package() {
    let files = serde_json::json!({
        "main.lt": "value :: package {\n  expect, json { Value } :: use \"std\"\n  f :: () -> I64 { 1 }\n  t :: test { expect.eq(json.stringify(Value.Int(1)), \"1\") }\n\n  expose { f }\n}\n"
    });
    let response = compile_json(files, "main.lt");
    assert_eq!(response["ok"], true, "response: {response}");
    for target in ["ts", "py", "go", "c", "rs"] {
        let outputs = response["outputs"][target]
            .as_array()
            .unwrap_or_else(|| panic!("missing {target} outputs"));
        let mut paths = std::collections::BTreeSet::new();
        for file in outputs {
            let path = file["path"].as_str().expect("path");
            assert!(
                paths.insert(path.to_string()),
                "{target} has duplicate output path `{path}`: {outputs:?}"
            );
        }
    }
    let rust = response["outputs"]["rs"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|file| file["contents"].as_str())
        .collect::<String>();
    assert!(rust.contains("pub mod lt_core"), "{rust}");
    assert_eq!(rust.matches("pub mod value").count(), 1, "{rust}");
}

#[test]
fn duplicate_normalized_request_paths_are_rejected() {
    let files = serde_json::json!({
        "./main.lt": "p :: package { f :: () -> I64 { 1 }\n  expose { f }\n}\n",
        "main.lt": "q :: package { g :: () -> I64 { \"bad\" }\n  expose { g }\n}\n"
    });
    let response = compile_json(files, "./main.lt");
    assert_eq!(response["ok"], false, "response: {response}");
    let message = response["diagnostics"][0]["message"].as_str().unwrap();
    assert!(message.contains("./main.lt"), "{message}");
    assert!(message.contains("main.lt"), "{message}");
    assert!(message.contains("normalize"), "{message}");
}

#[test]
fn manifest_lookup_does_not_escape_the_virtual_root() {
    for entry in ["/main.lt", "../main.lt"] {
        let files = serde_json::json!({
            "/main.lt": "p :: package { f :: () -> I64 { 1 }\n  expose { f }\n}\n",
            "../main.lt": "q :: package { g :: () -> I64 { 1 }\n  expose { g }\n}\n",
            "lt.toml": "[build]\nout = \"dist\"\n"
        });
        let response = compile_json(files, entry);
        assert_eq!(response["ok"], true, "{entry}: {response}");
        assert_eq!(response["out"], "out", "{entry}: {response}");
    }
}
