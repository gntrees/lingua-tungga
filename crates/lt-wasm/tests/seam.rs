use serde_json::Value;

fn compile_json(files: Value, entry: &str) -> Value {
    let response = lt_wasm::compile(&files.to_string(), entry);
    serde_json::from_str(&response).expect("compile response is JSON")
}

#[test]
fn public_compile_boundary_reports_success_and_all_target_outputs() {
    let files = serde_json::json!({
        "main.lt": "main :: package {\n  export answer :: () -> I64 { 42 }\n}\n"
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
        "main.lt": "broken :: package {\n  export f :: () -> I64 {\n    \"text\"\n  }\n}\n"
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
