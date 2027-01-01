use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use lt_hir::DependencyResolver;
use lt_pkg::registry::{self, IndexDependency, IndexFile, IndexVersion};
use lt_pkg::{sha256_hex, Lockfile, Manager, Mode};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-registry-{tag}-{}-{}",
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

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

fn file_url(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    #[cfg(windows)]
    let path = format!("/{path}");
    format!("file://{path}")
}

fn open_manager(root: &Path, mode: Mode, cache: &Path) -> Manager {
    let mut manager = Manager::new(root, mode);
    manager.cache_dir = cache.to_path_buf();
    assert!(
        manager.load_error.is_none(),
        "unexpected load error: {:?}",
        manager.load_error
    );
    manager
}

fn make_archive(manifest: &str, files: &[(&str, &str)]) -> (Vec<u8>, String) {
    let mut entries = vec![("lt.toml".to_string(), manifest.as_bytes().to_vec())];
    for (path, text) in files {
        entries.push((path.to_string(), text.as_bytes().to_vec()));
    }
    let bytes = registry::build_archive(&entries).unwrap();
    let checksum = sha256_hex(&bytes);
    (bytes, checksum)
}

fn write_file_registry(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut archives = Vec::new();

    let (money_bytes, money_sum) = make_archive(
        "[dependencies]\ndecimal = { registry = \"main\", version = \"^1.0\" }\n",
        &[(
            "money.lt",
            "money :: package {\n  cents :: (x: I64) -> I64 { x }\n\n  expose { cents }\n}\n",
        )],
    );
    archives.push(("money/1.2.0.tar.gz".to_string(), money_bytes));
    let (decimal_bytes, decimal_sum) = make_archive(
        "[dependencies]\n",
        &[(
            "decimal.lt",
            "decimal :: package {\n  zero :: () -> I64 { 0 }\n\n  expose { zero }\n}\n",
        )],
    );
    archives.push(("decimal/1.0.0.tar.gz".to_string(), decimal_bytes));

    for (path, bytes) in &archives {
        write_binary(&root.join(path), bytes);
    }

    let money_index = IndexFile {
        format: 1,
        name: "money".to_string(),
        versions: vec![IndexVersion {
            version: "1.2.0".to_string(),
            checksum: money_sum,
            yanked: false,
            dependencies: vec![IndexDependency {
                name: "decimal".to_string(),
                requirement: "^1.0".to_string(),
                registry: None,
            }],
            attestation: None,
            attestation_sha256: None,
        }],
    };
    let decimal_index = IndexFile {
        format: 1,
        name: "decimal".to_string(),
        versions: vec![IndexVersion {
            version: "1.0.0".to_string(),
            checksum: decimal_sum,
            yanked: false,
            dependencies: Vec::new(),
            attestation: None,
            attestation_sha256: None,
        }],
    };
    write(
        &root.join("money.json"),
        &serde_json::to_string_pretty(&money_index).unwrap(),
    );
    write(
        &root.join("decimal.json"),
        &serde_json::to_string_pretty(&decimal_index).unwrap(),
    );
    archives
}

fn write_binary(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn registry_dependency_resolves_locks_vendors_and_offline() {
    let _guard = ENV_LOCK.lock().unwrap();
    let base = temp_dir("file");
    let registry_root = base.join("registry");
    std::fs::create_dir_all(&registry_root).unwrap();
    let archives = write_file_registry(&registry_root);

    let config_path = base.join("config.toml");
    write(
        &config_path,
        &format!(
            "[registries.main]\nindex = \"{}\"\n",
            file_url(&registry_root)
        ),
    );
    std::env::set_var("LT_CONFIG", &config_path);

    let project = base.join("app");
    write(
        &project.join("lt.toml"),
        "[dependencies]\nmoney = { registry = \"main\", version = \"^1.0\" }\n",
    );
    let cache = base.join("cache");
    let mut update = open_manager(&project, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();

    let lock = Lockfile::load(&project.join("lt.lock")).unwrap();
    assert_eq!(lock.version, 3);
    let money_id = format!("registry+{}#money@1.2.0", file_url(&registry_root));
    let decimal_id = format!("registry+{}#decimal@1.0.0", file_url(&registry_root));
    assert_eq!(lock.roots.get("money"), Some(&money_id));
    let money = lock.packages.get(&money_id).expect("money node");
    let decimal = lock.packages.get(&decimal_id).expect("decimal node");
    assert_eq!(money.kind, "registry");
    assert_eq!(money.version.as_deref(), Some("1.2.0"));
    assert_eq!(
        money.checksum.as_deref(),
        Some(sha256_hex(&archives[0].1).as_str())
    );
    assert_eq!(
        money.registry.as_deref(),
        Some(file_url(&registry_root).as_str())
    );
    assert_eq!(money.dependencies.len(), 1);
    assert_eq!(money.dependencies[0].key, "decimal");
    assert_eq!(money.dependencies[0].id, decimal_id);
    assert_eq!(
        decimal.source,
        format!("registry+{}#decimal", file_url(&registry_root))
    );
    assert!(money.files.iter().any(|file| file.path == "money.lt"));
    assert!(decimal.files.iter().any(|file| file.path == "decimal.lt"));

    // The archive blob is stored content-addressed under the cache.
    let checksum = money.checksum.clone().unwrap();
    let blob = cache
        .join("blobs")
        .join("sha256")
        .join(&checksum[..2])
        .join(&checksum);
    assert!(
        blob.is_file(),
        "missing content-addressed blob {}",
        blob.display()
    );

    // Locked resolution extracts from cache and verifies per-file hashes.
    let mut locked = open_manager(&project, Mode::Locked, &cache);
    let resolved = locked.resolve(&project, "money").unwrap();
    assert_eq!(
        resolved.root,
        cache.join("registry").join("src").join(&checksum)
    );
    assert!(resolved.root.join("money.lt").is_file());

    // Tampering with the extracted tree is caught.
    write(&resolved.root.join("money.lt"), "tampered");
    let mut tampered = open_manager(&project, Mode::Locked, &cache);
    let error = tampered.resolve(&project, "money").unwrap_err();
    assert!(error.contains("checksum mismatch"), "{error}");
    // Restore the extracted tree from the verified blob for the vendor test.
    std::fs::remove_dir_all(cache.join("registry").join("src").join(&checksum)).unwrap();
    update = open_manager(&project, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();

    // Vendoring copies both registry packages; offline resolution then works
    // after the cache is removed.
    let mut vendor_manager = open_manager(&project, Mode::Locked, &cache);
    assert_eq!(vendor_manager.vendor().unwrap(), 2);
    assert!(vendor_manager
        .vendor_dir
        .join("registry")
        .join("src")
        .join(&checksum)
        .join("money.lt")
        .is_file());
    std::fs::remove_dir_all(&cache).unwrap();
    let mut offline = open_manager(&project, Mode::Locked, &cache);
    offline.offline = true;
    let resolved = offline.resolve(&project, "money").unwrap();
    assert!(resolved.root.join("money.lt").is_file());
    assert!(resolved.root.starts_with(project.join("vendor")));

    // A fresh project sees yanked versions excluded with a clear message.
    let money_index_path = registry_root.join("money.json");
    let mut index: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&money_index_path).unwrap()).unwrap();
    index["versions"][0]["yanked"] = serde_json::Value::Bool(true);
    write(
        &money_index_path,
        &serde_json::to_string_pretty(&index).unwrap(),
    );
    let yanked_project = base.join("yanked-app");
    write(
        &yanked_project.join("lt.toml"),
        "[dependencies]\nmoney = { registry = \"main\", version = \"=1.2.0\" }\n",
    );
    let yanked_cache = base.join("yanked-cache");
    let mut yanked = open_manager(&yanked_project, Mode::Update, &yanked_cache);
    let error = yanked.update_all().unwrap_err();
    assert!(error.contains("yanked"), "{error}");
    assert!(error.contains("1.2.0"), "{error}");

    // A lock that already records a yanked version stays usable and warns.
    let text = std::fs::read_to_string(project.join("lt.lock")).unwrap();
    let text = text.replace("yanked = false", "yanked = true");
    std::fs::write(project.join("lt.lock"), text).unwrap();
    let mut locked_yanked = open_manager(&project, Mode::Locked, &cache);
    locked_yanked.resolve(&project, "money").unwrap();
    assert!(
        locked_yanked
            .warnings
            .iter()
            .any(|warning| warning.contains("yanked")),
        "expected a yanked warning: {:?}",
        locked_yanked.warnings
    );

    // A checksum mismatch in the index fails before extraction.
    let mut wrong = index.clone();
    wrong["versions"][0]["yanked"] = serde_json::Value::Bool(false);
    wrong["versions"][0]["checksum"] = serde_json::Value::String("0".repeat(64));
    write(
        &money_index_path,
        &serde_json::to_string_pretty(&wrong).unwrap(),
    );
    let mismatch_project = base.join("mismatch-app");
    write(
        &mismatch_project.join("lt.toml"),
        "[dependencies]\nmoney = { registry = \"main\", version = \"=1.2.0\" }\n",
    );
    let mismatch_cache = base.join("mismatch-cache");
    let mut mismatch = open_manager(&mismatch_project, Mode::Update, &mismatch_cache);
    let error = mismatch.update_all().unwrap_err();
    assert!(error.contains("checksum mismatch"), "{error}");

    std::env::remove_var("LT_CONFIG");
}

#[derive(Clone, Default)]
struct ServerState {
    /// package -> version -> (archive, checksum, yanked, attestation digest)
    packages: HashMap<String, HashMap<String, StoredPackage>>,
    /// version -> transparency entry
    log: Vec<LogEntry>,
    oidc_exchanges: usize,
    last_publish_token: Option<String>,
    last_attestation_token: Option<String>,
    last_yank_token: Option<String>,
    last_publish_format: Option<String>,
    fail_attestation_once: bool,
}

#[derive(Clone)]
struct StoredPackage {
    archive: Vec<u8>,
    checksum: String,
    yanked: bool,
    attestation_sha256: Option<String>,
    attestation: Option<Vec<u8>>,
    dependencies: Vec<IndexDependency>,
}

#[derive(Clone)]
struct LogEntry {
    seq: u64,
    prev: String,
    hash: String,
    package: String,
    version: String,
    checksum: String,
}

fn log_hash(prev: &str, package: &str, version: &str, checksum: &str) -> String {
    sha256_hex(format!("{prev}\n{package}@{version}\n{checksum}").as_bytes())
}

struct RegistryServer {
    base: String,
    state: Arc<Mutex<ServerState>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl RegistryServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let state = Arc::new(Mutex::new(ServerState::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_state = Arc::clone(&state);
        let thread_stop = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        // Accepted sockets inherit non-blocking mode from a
                        // non-blocking listener on Windows; force blocking.
                        let _ = stream.set_nonblocking(false);
                        let _ = handle_connection(stream, &thread_state);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base: format!("http://{address}"),
            state,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for RegistryServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn handle_connection(stream: TcpStream, state: &Arc<Mutex<ServerState>>) -> std::io::Result<()> {
    let mut stream = stream;
    let reader_stream = stream.try_clone()?;
    let mut reader = BufReader::new(reader_stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    if length > 0 {
        reader.read_exact(&mut body)?;
    }
    let path = target.split('?').next().unwrap_or("/");
    let query = target.split_once('?').map(|(_, query)| query).unwrap_or("");
    let auth = headers.get("authorization").cloned();
    let (status, response_body, content_type) =
        route(state, &method, path, query, &auth, &body, &headers);
    let reason = match status {
        200 => "OK",
        201 => "Created",
        401 => "Unauthorized",
        404 => "Not Found",
        409 => "Conflict",
        _ => "Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        response_body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(&response_body)?;
    stream.flush()?;
    let _ = stream.shutdown(Shutdown::Write);
    Ok(())
}

fn bearer(auth: &Option<String>) -> Option<String> {
    auth.as_deref()
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::to_string)
}

fn index_json(state: &ServerState, package: &str) -> Option<Vec<u8>> {
    let versions = state.packages.get(package)?;
    let mut entries: Vec<IndexVersion> = versions
        .iter()
        .map(|(version, stored)| IndexVersion {
            version: version.clone(),
            checksum: stored.checksum.clone(),
            yanked: stored.yanked,
            dependencies: stored.dependencies.clone(),
            attestation: stored
                .attestation_sha256
                .as_ref()
                .map(|_| format!("{package}/{version}/attestation")),
            attestation_sha256: stored.attestation_sha256.clone(),
        })
        .collect();
    entries.sort_by(|a, b| a.version.cmp(&b.version));
    let index = IndexFile {
        format: 1,
        name: package.to_string(),
        versions: entries,
    };
    Some(serde_json::to_vec(&index).unwrap())
}

fn route(
    state: &Arc<Mutex<ServerState>>,
    method: &str,
    path: &str,
    query: &str,
    auth: &Option<String>,
    body: &[u8],
    headers: &HashMap<String, String>,
) -> (u16, Vec<u8>, &'static str) {
    if path == "/api/oidc/exchange" && method == "POST" {
        let parsed: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
        let mut guard = state.lock().unwrap();
        guard.oidc_exchanges += 1;
        if parsed.get("token").and_then(|value| value.as_str()) == Some("oidc-source") {
            return (
                200,
                br#"{"token":"short-lived"}"#.to_vec(),
                "application/json",
            );
        }
        return (
            401,
            br#"{"error":"bad oidc token"}"#.to_vec(),
            "application/json",
        );
    }
    if let Some(rest) = path.strip_prefix("/api/publish/") {
        let Some((package, version)) = rest.split_once('/') else {
            return (404, Vec::new(), "application/json");
        };
        let mut guard = state.lock().unwrap();
        guard.last_publish_token = bearer(auth);
        guard.last_publish_format = headers.get("content-type").cloned();
        if guard.last_publish_token.as_deref() != Some("secret")
            && guard.last_publish_token.as_deref() != Some("short-lived")
        {
            return (401, Vec::new(), "application/json");
        }
        let versions = guard.packages.entry(package.to_string()).or_default();
        if versions.contains_key(version) {
            return (409, b"version exists".to_vec(), "text/plain");
        }
        let checksum = sha256_hex(body);
        versions.insert(
            version.to_string(),
            StoredPackage {
                archive: body.to_vec(),
                checksum: checksum.clone(),
                yanked: false,
                attestation_sha256: None,
                attestation: None,
                dependencies: Vec::new(),
            },
        );
        let seq = guard.log.len() as u64 + 1;
        let prev = guard
            .log
            .last()
            .map(|entry| entry.hash.clone())
            .unwrap_or_default();
        let hash = log_hash(&prev, package, version, &checksum);
        guard.log.push(LogEntry {
            seq,
            prev,
            hash,
            package: package.to_string(),
            version: version.to_string(),
            checksum,
        });
        return (201, Vec::new(), "application/json");
    }
    if let Some(rest) = path.strip_prefix("/api/attestation/") {
        let Some((package, version)) = rest.split_once('/') else {
            return (404, Vec::new(), "application/json");
        };
        let mut guard = state.lock().unwrap();
        guard.last_attestation_token = bearer(auth);
        if method != "PUT"
            || guard.last_attestation_token.as_deref() != Some("secret")
                && guard.last_attestation_token.as_deref() != Some("short-lived")
        {
            return (401, Vec::new(), "application/json");
        }
        if guard.fail_attestation_once {
            guard.fail_attestation_once = false;
            return (500, b"transient attestation failure".to_vec(), "text/plain");
        }
        let digest = sha256_hex(body);
        if let Some(stored) = guard
            .packages
            .get_mut(package)
            .and_then(|versions| versions.get_mut(version))
        {
            stored.attestation_sha256 = Some(digest);
            stored.attestation = Some(body.to_vec());
            return (201, Vec::new(), "application/json");
        }
        return (404, Vec::new(), "application/json");
    }
    if let Some(rest) = path.strip_prefix("/api/yank/") {
        let Some((package, version)) = rest.split_once('/') else {
            return (404, Vec::new(), "application/json");
        };
        let mut guard = state.lock().unwrap();
        guard.last_yank_token = bearer(auth);
        if guard.last_yank_token.as_deref() != Some("secret")
            && guard.last_yank_token.as_deref() != Some("short-lived")
        {
            return (401, Vec::new(), "application/json");
        }
        let parsed: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
        let yanked = parsed
            .get("yanked")
            .and_then(|value| value.as_bool())
            .unwrap_or(true);
        if let Some(stored) = guard
            .packages
            .get_mut(package)
            .and_then(|versions| versions.get_mut(version))
        {
            stored.yanked = yanked;
            return (200, Vec::new(), "application/json");
        }
        return (404, Vec::new(), "application/json");
    }

    if path.starts_with("/log/api/entry/") && method == "GET" {
        let rest = path.trim_start_matches("/log/api/entry/");
        let Some((package, version)) = rest.split_once('/') else {
            return (404, Vec::new(), "application/json");
        };
        let guard = state.lock().unwrap();
        let Some(entry) = guard
            .log
            .iter()
            .find(|entry| entry.package == package && entry.version == version)
        else {
            return (404, Vec::new(), "application/json");
        };
        let body = serde_json::json!({
            "seq": entry.seq,
            "prev": entry.prev,
            "hash": entry.hash,
            "package": entry.package,
            "version": entry.version,
            "checksum": entry.checksum,
        });
        return (200, serde_json::to_vec(&body).unwrap(), "application/json");
    }
    if path == "/log/api/chain" && method == "GET" {
        let mut from = 1u64;
        let mut to = u64::MAX;
        for pair in query.split('&') {
            if let Some((key, value)) = pair.split_once('=') {
                if key == "from" {
                    from = value.parse().unwrap_or(1);
                } else if key == "to" {
                    to = value.parse().unwrap_or(u64::MAX);
                }
            }
        }
        let guard = state.lock().unwrap();
        let entries: Vec<_> = guard
            .log
            .iter()
            .filter(|entry| entry.seq >= from && entry.seq <= to)
            .map(|entry| {
                serde_json::json!({
                    "seq": entry.seq,
                    "prev": entry.prev,
                    "hash": entry.hash,
                    "package": entry.package,
                    "version": entry.version,
                    "checksum": entry.checksum,
                })
            })
            .collect();
        return (
            200,
            serde_json::to_vec(&entries).unwrap(),
            "application/json",
        );
    }

    if method == "GET" {
        let path = path.trim_start_matches('/');
        if let Some((package, rest)) = path.split_once('/') {
            if let Some(version) = rest.strip_suffix("/attestation") {
                let guard = state.lock().unwrap();
                if let Some(bytes) = guard
                    .packages
                    .get(package)
                    .and_then(|versions| versions.get(version))
                    .and_then(|stored| stored.attestation.clone())
                {
                    return (200, bytes, "application/json");
                }
                return (404, Vec::new(), "application/json");
            }
            if let Some(version) = rest.strip_suffix(".tar.gz") {
                let guard = state.lock().unwrap();
                if let Some(stored) = guard
                    .packages
                    .get(package)
                    .and_then(|versions| versions.get(version))
                {
                    return (200, stored.archive.clone(), "application/gzip");
                }
                return (404, Vec::new(), "application/json");
            }
        } else if let Some(package) = path.strip_suffix(".json") {
            let guard = state.lock().unwrap();
            if let Some(bytes) = index_json(&guard, package) {
                return (200, bytes, "application/json");
            }
            return (404, Vec::new(), "application/json");
        }
    }
    (404, Vec::new(), "application/json")
}

#[test]
fn registry_publish_yank_trust_and_checksum_flows() {
    let _guard = ENV_LOCK.lock().unwrap();
    let server = RegistryServer::start();
    let base = temp_dir("http");
    let config_path = base.join("config.toml");
    write(
        &config_path,
        &format!(
            "default = \"main\"\n\n[registries.main]\nindex = \"{}\"\ntransparency_log = \"{}/log\"\n",
            server.base, server.base
        ),
    );
    std::env::set_var("LT_CONFIG", &config_path);
    std::env::set_var("LT_TOKEN_MAIN", "secret");

    let package_dir = base.join("money");
    write(
        &package_dir.join("lt.toml"),
        "[package]\nname = \"money\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n\n[dependencies]\n",
    );
    write(
        &package_dir.join("money.lt"),
        "money :: package {\n  cents :: (x: I64) -> I64 { x }\n\n  expose { cents }\n}\n",
    );
    write(&package_dir.join(".hidden"), "not packaged");
    write(
        &package_dir.join("vendor/extra.lt"),
        "vendor :: package {}\n",
    );
    let attestation_path = base.join("attestation.json");
    write(&attestation_path, "{\"builder\":\"test\"}");
    let attestation_sum = sha256_hex(std::fs::read(&attestation_path).unwrap().as_slice());

    let mut publisher = open_manager(&package_dir, Mode::Update, &base.join("pub-cache"));
    server.state.lock().unwrap().fail_attestation_once = true;
    let error = publisher
        .publish(Some("main"), Some(&attestation_path), false)
        .unwrap_err();
    assert!(error.contains("500"), "{error}");
    assert!(server.state.lock().unwrap().packages.contains_key("money"));
    assert!(server.state.lock().unwrap().packages["money"]["1.0.0"]
        .attestation_sha256
        .is_none());
    // Retrying hits 409 on the immutable version but still uploads the
    // attestation, so the failed post-publish step is recoverable.
    publisher
        .publish(Some("main"), Some(&attestation_path), false)
        .unwrap();
    assert_eq!(
        server.state.lock().unwrap().last_publish_token.as_deref(),
        Some("secret")
    );
    assert_eq!(
        server.state.lock().unwrap().last_publish_format.as_deref(),
        Some("application/gzip")
    );
    assert_eq!(server.state.lock().unwrap().oidc_exchanges, 0);
    assert_eq!(
        server.state.lock().unwrap().packages["money"]["1.0.0"]
            .attestation_sha256
            .as_deref(),
        Some(attestation_sum.as_str())
    );

    // A missing attestation file fails before publishing anything.
    let broken_dir = base.join("broken");
    write(
        &broken_dir.join("lt.toml"),
        "[package]\nname = \"broken\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n\n[dependencies]\n",
    );
    write(&broken_dir.join("broken.lt"), "broken :: package {}\n");
    let mut broken = open_manager(&broken_dir, Mode::Update, &base.join("broken-cache"));
    let missing = base.join("missing-attestation.json");
    let error = broken
        .publish(Some("main"), Some(&missing), false)
        .unwrap_err();
    assert!(error.contains("missing-attestation.json"), "{error}");
    assert!(!server.state.lock().unwrap().packages.contains_key("broken"));

    // The index now advertises the archive checksum and attestation digest.
    let index_bytes = {
        let guard = server.state.lock().unwrap();
        assert!(guard.packages.contains_key("money"));
        index_json(&guard, "money").unwrap()
    };
    let index: serde_json::Value = serde_json::from_slice(&index_bytes).unwrap();
    let version = &index["versions"][0];
    assert_eq!(version["version"], "1.0.0");
    assert_eq!(version["attestation_sha256"], attestation_sum.as_str());
    let published_checksum = version["checksum"].as_str().unwrap().to_string();

    // Republishing the same immutable version is rejected.
    let error = publisher.publish(Some("main"), None, false).unwrap_err();
    assert!(error.contains("already published"), "{error}");

    // A project resolves, verifies, locks and vendors the registry package.
    let project = base.join("app");
    write(
        &project.join("lt.toml"),
        "[dependencies]\nmoney = { registry = \"main\", version = \"^1.0\" }\n",
    );
    let cache = base.join("app-cache");
    let mut update = open_manager(&project, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();
    let lock = Lockfile::load(&project.join("lt.lock")).unwrap();
    let id = format!("registry+{}#money@1.0.0", server.base);
    let node = lock.packages.get(&id).expect("locked registry node");
    assert_eq!(node.kind, "registry");
    assert_eq!(node.checksum.as_deref(), Some(published_checksum.as_str()));
    assert_eq!(node.attestation.as_deref(), Some(attestation_sum.as_str()));
    let checkpoint = node
        .log_checkpoint
        .clone()
        .expect("transparency checkpoint");
    assert!(checkpoint.starts_with("1:"), "{checkpoint}");
    assert_eq!(
        checkpoint.split_once(':').unwrap().1,
        server.state.lock().unwrap().log[0].hash
    );
    let extracted = cache.join("registry").join("src").join(&published_checksum);
    assert!(extracted.join("money.lt").is_file());
    assert!(!extracted.join(".hidden").exists());
    assert!(!extracted.join("vendor").exists());

    // Attestation bytes are fetched and verified against the index digest.
    {
        let mut guard = server.state.lock().unwrap();
        let stored = guard
            .packages
            .get_mut("money")
            .unwrap()
            .get_mut("1.0.0")
            .unwrap();
        stored.attestation = Some(b"tampered attestation".to_vec());
    }
    let bad_attestation = base.join("bad-attestation");
    write(
        &bad_attestation.join("lt.toml"),
        "[dependencies]\nmoney = { registry = \"main\", version = \"^1.0\" }\n",
    );
    let mut bad_manager = open_manager(&bad_attestation, Mode::Update, &base.join("bad-att-cache"));
    let error = bad_manager.update_all().unwrap_err();
    assert!(error.contains("attestation"), "{error}");
    assert!(error.contains("checksum mismatch"), "{error}");
    {
        let mut guard = server.state.lock().unwrap();
        let stored = guard
            .packages
            .get_mut("money")
            .unwrap()
            .get_mut("1.0.0")
            .unwrap();
        stored.attestation = Some(std::fs::read(&attestation_path).unwrap());
    }

    let mut vendor_manager = open_manager(&project, Mode::Locked, &cache);
    assert_eq!(vendor_manager.vendor().unwrap(), 1);

    // OIDC trusted publishing uses the exchanged short-lived token.
    let other_dir = base.join("other");
    write(
        &other_dir.join("lt.toml"),
        "[package]\nname = \"other\"\nversion = \"2.0.0\"\nlicense = \"MIT\"\n\n[dependencies]\n",
    );
    write(&other_dir.join("other.lt"), "other :: package {}\n");
    std::env::set_var("LT_OIDC_TOKEN", "oidc-source");
    let mut oidc_publisher = open_manager(&other_dir, Mode::Update, &base.join("other-cache"));
    oidc_publisher.publish(Some("main"), None, true).unwrap();
    std::env::remove_var("LT_OIDC_TOKEN");
    {
        let guard = server.state.lock().unwrap();
        assert_eq!(guard.oidc_exchanges, 1);
        assert_eq!(guard.last_publish_token.as_deref(), Some("short-lived"));
    }

    // Yanking marks the version and prevents fresh resolution.
    let mut yanker = open_manager(&project, Mode::Update, &cache);
    yanker.yank("money", "1.0.0", Some("main"), true).unwrap();
    assert!(server.state.lock().unwrap().packages["money"]["1.0.0"].yanked);
    let fresh = base.join("fresh");
    write(
        &fresh.join("lt.toml"),
        "[dependencies]\nmoney = { registry = \"main\", version = \"^1.0\" }\n",
    );
    let mut fresh_manager = open_manager(&fresh, Mode::Update, &base.join("fresh-cache"));
    let error = fresh_manager.update_all().unwrap_err();
    assert!(error.contains("yanked"), "{error}");

    // A locked version stays buildable when the registry later yanks it.
    let mut locked = open_manager(&project, Mode::Locked, &cache);
    locked.resolve(&project, "money").unwrap();
    assert!(!locked
        .warnings
        .iter()
        .any(|warning| warning.contains("yanked")));

    // A corrupted archive checksum fails before extraction.
    {
        let mut guard = server.state.lock().unwrap();
        let money = guard
            .packages
            .get_mut("money")
            .unwrap()
            .get_mut("1.0.0")
            .unwrap();
        money.yanked = false;
        money.checksum = "1".repeat(64);
    }
    let corrupt = base.join("corrupt");
    write(
        &corrupt.join("lt.toml"),
        "[dependencies]\nmoney = { registry = \"main\", version = \"=1.0.0\" }\n",
    );
    let mut corrupt_manager = open_manager(&corrupt, Mode::Update, &base.join("corrupt-cache"));
    let error = corrupt_manager.update_all().unwrap_err();
    assert!(error.contains("checksum mismatch"), "{error}");

    std::env::remove_var("LT_TOKEN_MAIN");
    std::env::remove_var("LT_CONFIG");
}

#[test]
fn registry_index_cache_is_scoped_by_index_url_and_validates_attestation_digest() {
    let base = temp_dir("index-key");
    let reg_a = base.join("a");
    let reg_b = base.join("b");
    std::fs::create_dir_all(&reg_a).unwrap();
    std::fs::create_dir_all(&reg_b).unwrap();
    let index_for = |version: &str| IndexFile {
        format: 1,
        name: "money".to_string(),
        versions: vec![IndexVersion {
            version: version.to_string(),
            checksum: "a".repeat(64),
            yanked: false,
            dependencies: Vec::new(),
            attestation: None,
            attestation_sha256: None,
        }],
    };
    write(
        &reg_a.join("money.json"),
        &serde_json::to_string(&index_for("1.0.0")).unwrap(),
    );
    write(
        &reg_b.join("money.json"),
        &serde_json::to_string(&index_for("2.0.0")).unwrap(),
    );
    let entry_for = |root: &Path| registry::RegistryEntry {
        index: file_url(root),
        transparency_log: None,
        transparency_checkpoint: None,
    };
    let entry_a = entry_for(&reg_a);
    let entry_b = entry_for(&reg_b);
    let cache = base.join("cache");

    let index_a = registry::fetch_index(&entry_a, "money", &cache, false).unwrap();
    assert_eq!(index_a.versions[0].version, "1.0.0");
    // Offline against a different registry index must not reuse A's cache.
    let error = registry::fetch_index(&entry_b, "money", &cache, true).unwrap_err();
    assert!(error.contains("not cached"), "{error}");

    let index_b = registry::fetch_index(&entry_b, "money", &cache, false).unwrap();
    assert_eq!(index_b.versions[0].version, "2.0.0");
    let cached_a = registry::fetch_index(&entry_a, "money", &cache, true).unwrap();
    let cached_b = registry::fetch_index(&entry_b, "money", &cache, true).unwrap();
    assert_eq!(cached_a.versions[0].version, "1.0.0");
    assert_eq!(cached_b.versions[0].version, "2.0.0");

    // Attestation metadata requires a valid digest paired with a URL.
    let bad_dir = base.join("bad");
    std::fs::create_dir_all(&bad_dir).unwrap();
    let mut bad = index_for("1.0.0");
    bad.versions[0].attestation = Some("money/1.0.0/attestation".to_string());
    bad.versions[0].attestation_sha256 = Some("not-a-sha256".to_string());
    write(
        &bad_dir.join("money.json"),
        &serde_json::to_string(&bad).unwrap(),
    );
    let error = registry::fetch_index(
        &entry_for(&bad_dir),
        "money",
        &base.join("bad-cache"),
        false,
    )
    .unwrap_err();
    assert!(error.contains("invalid sha256 checksum"), "{error}");
}

#[test]
fn attestation_urls_are_policy_checked_and_cached_offline() {
    let base = temp_dir("att-policy");
    let registry_root = base.join("registry");
    std::fs::create_dir_all(&registry_root).unwrap();
    let bundle = b"{\"ok\":true}";
    let digest = sha256_hex(bundle);
    write(
        &registry_root.join("att.json"),
        std::str::from_utf8(bundle).unwrap(),
    );
    let entry = registry::RegistryEntry {
        index: file_url(&registry_root),
        transparency_log: None,
        transparency_checkpoint: None,
    };
    let cache = base.join("cache");

    registry::verify_attestation(&entry, "att.json", &digest, &cache, false).unwrap();
    std::fs::remove_file(registry_root.join("att.json")).unwrap();
    registry::verify_attestation(&entry, "att.json", &digest, &cache, true).unwrap();
    let fresh_cache = base.join("fresh-cache");
    let error =
        registry::verify_attestation(&entry, "att.json", &digest, &fresh_cache, true).unwrap_err();
    assert!(error.contains("offline"), "{error}");

    // Relative traversal and absolute file URLs outside the index root fail
    // before reading any local file.
    let outside = base.join("outside.json");
    write(&outside, std::str::from_utf8(bundle).unwrap());
    let error = registry::verify_attestation(&entry, "../outside.json", &digest, &cache, false)
        .unwrap_err();
    assert!(error.contains("inside"), "{error}");
    let absolute_outside = format!("file://{}", outside.display());
    let error = registry::verify_attestation(&entry, &absolute_outside, &digest, &cache, false)
        .unwrap_err();
    assert!(error.contains("escapes"), "{error}");

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let link = registry_root.join("link.json");
        symlink(&outside, &link).unwrap();
        let error =
            registry::verify_attestation(&entry, "link.json", &digest, &cache, false).unwrap_err();
        assert!(error.contains("symlink"), "{error}");
        std::fs::remove_file(&link).unwrap();
    }

    // A remote index may not direct the client to local files or plain HTTP.
    let remote = registry::RegistryEntry {
        index: "https://registry.example/index".to_string(),
        transparency_log: None,
        transparency_checkpoint: None,
    };
    let error = registry::verify_attestation(
        &remote,
        "file:///tmp/attestation.json",
        &digest,
        &cache,
        false,
    )
    .unwrap_err();
    assert!(error.contains("not a local file registry"), "{error}");
    let error = registry::verify_attestation(
        &remote,
        "http://registry.example/attestation.json",
        &digest,
        &cache,
        false,
    )
    .unwrap_err();
    assert!(error.contains("plain http"), "{error}");
    let error = registry::verify_attestation(
        &remote,
        "http://127.0.0.1:9/attestation.json",
        &digest,
        &cache,
        false,
    )
    .unwrap_err();
    assert!(error.contains("plain http"), "{error}");
}

#[test]
fn configured_transparency_checkpoint_is_the_trust_anchor() {
    let _guard = ENV_LOCK.lock().unwrap();
    let base = temp_dir("checkpoint-anchor");
    let registry_root = base.join("registry");
    std::fs::create_dir_all(&registry_root).unwrap();
    let (archive, checksum) =
        make_archive("[dependencies]\n", &[("solo.lt", "solo :: package {}\n")]);
    write_binary(&registry_root.join("solo/1.0.0.tar.gz"), &archive);
    let index = IndexFile {
        format: 1,
        name: "solo".to_string(),
        versions: vec![IndexVersion {
            version: "1.0.0".to_string(),
            checksum: checksum.clone(),
            yanked: false,
            dependencies: Vec::new(),
            attestation: None,
            attestation_sha256: None,
        }],
    };
    write(
        &registry_root.join("solo.json"),
        &serde_json::to_string_pretty(&index).unwrap(),
    );

    let log_root = base.join("log");
    let prev = String::new();
    let hash = sha256_hex(format!("{prev}\nsolo@1.0.0\n{checksum}").as_bytes());
    let entry = serde_json::json!({
        "seq": 1,
        "prev": prev,
        "hash": hash,
        "package": "solo",
        "version": "1.0.0",
        "checksum": checksum,
    });
    write(
        &log_root.join("api/entry/solo/1.0.0"),
        &serde_json::to_string(&entry).unwrap(),
    );

    let config_path = base.join("config.toml");
    let write_config = |checkpoint: Option<&str>| {
        let mut text = format!(
            "[registries.main]\nindex = \"{}\"\ntransparency_log = \"{}\"\n",
            file_url(&registry_root),
            file_url(&log_root)
        );
        if let Some(checkpoint) = checkpoint {
            text.push_str(&format!("transparency_checkpoint = \"{checkpoint}\"\n"));
        }
        write(&config_path, &text);
    };
    write_config(None);
    std::env::set_var("LT_CONFIG", &config_path);

    let project = base.join("app");
    write(
        &project.join("lt.toml"),
        "[dependencies]\nsolo = { registry = \"main\", version = \"^1.0\" }\n",
    );
    let cache = base.join("cache");
    let mut first = open_manager(&project, Mode::Update, &cache);
    first.update_all().unwrap();
    first.save().unwrap();
    let lock = Lockfile::load(&project.join("lt.lock")).unwrap();
    let locked_source = format!("registry+{}#solo", file_url(&registry_root));
    let node = lock
        .packages
        .values()
        .find(|package| package.source == locked_source)
        .unwrap();
    assert_eq!(
        node.log_checkpoint.as_deref(),
        Some(format!("1:{hash}").as_str())
    );

    // The previous lock checkpoint matches the log, but the configured
    // trusted checkpoint does not and must win as the trust anchor.
    write_config(Some(&format!("1:{}", "0".repeat(64))));
    let mut second = open_manager(&project, Mode::Update, &cache);
    let error = second.update_all().unwrap_err();
    assert!(error.contains("hash mismatch"), "{error}");

    // A compatible configured checkpoint verifies normally.
    write_config(Some(&format!("1:{hash}")));
    let mut third = open_manager(&project, Mode::Update, &cache);
    third.update_all().unwrap();
    std::env::remove_var("LT_CONFIG");
}

#[test]
fn locked_registry_attestation_is_verified_against_cache() {
    let _guard = ENV_LOCK.lock().unwrap();
    let base = temp_dir("locked-attestation");
    let registry_root = base.join("registry");
    std::fs::create_dir_all(&registry_root).unwrap();
    let (archive, checksum) =
        make_archive("[dependencies]\n", &[("solo.lt", "solo :: package {}\n")]);
    write_binary(&registry_root.join("solo/1.0.0.tar.gz"), &archive);
    let bundle = b"{\"builder\":\"test\"}";
    write(
        &registry_root.join("att.json"),
        std::str::from_utf8(bundle).unwrap(),
    );
    let digest = sha256_hex(bundle);
    let index = IndexFile {
        format: 1,
        name: "solo".to_string(),
        versions: vec![IndexVersion {
            version: "1.0.0".to_string(),
            checksum,
            yanked: false,
            dependencies: Vec::new(),
            attestation: Some("att.json".to_string()),
            attestation_sha256: Some(digest.clone()),
        }],
    };
    write(
        &registry_root.join("solo.json"),
        &serde_json::to_string_pretty(&index).unwrap(),
    );
    let config_path = base.join("config.toml");
    write(
        &config_path,
        &format!(
            "[registries.main]\nindex = \"{}\"\n",
            file_url(&registry_root)
        ),
    );
    std::env::set_var("LT_CONFIG", &config_path);

    let project = base.join("app");
    write(
        &project.join("lt.toml"),
        "[dependencies]\nsolo = { registry = \"main\", version = \"^1.0\" }\nlocal = { path = \"local\" }\n",
    );
    write(&project.join("local").join("lt.toml"), "[dependencies]\n");
    write(
        &project.join("local").join("local.lt"),
        "local :: package {}\n",
    );
    let cache = base.join("cache");
    let mut update = open_manager(&project, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();
    let lock = Lockfile::load(&project.join("lt.lock")).unwrap();
    let node = lock
        .packages
        .values()
        .find(|package| package.kind == "registry")
        .unwrap();
    assert_eq!(node.attestation.as_deref(), Some(digest.as_str()));
    let cached = cache.join("registry").join("attestations").join(&digest);
    assert_eq!(std::fs::read(&cached).unwrap(), bundle);

    let mut locked = open_manager(&project, Mode::Locked, &cache);
    locked.resolve(&project, "solo").unwrap();

    // Tampering with the cached bytes must fail locked resolution.
    write_binary(&cached, b"tampered attestation");
    let mut tampered = open_manager(&project, Mode::Locked, &cache);
    let error = tampered.resolve(&project, "solo").unwrap_err();
    assert!(error.contains("attestation checksum mismatch"), "{error}");

    // The pinned locked metadata path in update_key must verify cached bytes
    // too instead of treating the attestation as absent.
    let mut pinned = open_manager(&project, Mode::Update, &cache);
    let error = pinned.update_key("local").unwrap_err();
    assert!(error.contains("attestation checksum mismatch"), "{error}");

    // Missing cached bytes are an error rather than a skipped check.
    std::fs::remove_file(&cached).unwrap();
    let mut missing = open_manager(&project, Mode::Locked, &cache);
    let error = missing.resolve(&project, "solo").unwrap_err();
    assert!(error.contains("not cached"), "{error}");

    write_binary(&cached, bundle);
    let mut restored = open_manager(&project, Mode::Locked, &cache);
    restored.resolve(&project, "solo").unwrap();
    std::env::remove_var("LT_CONFIG");
}
