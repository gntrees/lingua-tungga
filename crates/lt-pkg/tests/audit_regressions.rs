use lt_pkg::registry::canonical_index_url;

#[test]
fn registry_urls_reject_embedded_credentials() {
    let error = canonical_index_url("https://user:secret@example.test/index").unwrap_err();
    assert!(
        error.contains("userinfo") || error.contains("credentials"),
        "{error}"
    );
    let error = canonical_index_url("https://token@example.test/index").unwrap_err();
    assert!(
        error.contains("userinfo") || error.contains("credentials"),
        "{error}"
    );
    let error = canonical_index_url("http://user:secret@127.0.0.1:8080/index").unwrap_err();
    assert!(
        error.contains("userinfo") || error.contains("credentials"),
        "{error}"
    );
    assert!(canonical_index_url("https://registry.example/index").is_ok());
    assert!(canonical_index_url("http://127.0.0.1:8080/index").is_ok());
}
