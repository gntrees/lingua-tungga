use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use lt_pkg::registry::canonical_index_url;
use lt_pkg::{Manager, Mode};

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

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvCleanup;
impl Drop for EnvCleanup {
    fn drop(&mut self) {
        std::env::remove_var("LT_CONFIG");
        std::env::remove_var("LT_TOKEN_LOCAL");
    }
}

struct TempProject(PathBuf);
impl TempProject {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "lt-pkg-audit-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, contents).unwrap();
}

type Handler = dyn Fn(&str, &str, &[u8]) -> (u16, Vec<u8>) + Send + Sync + 'static;

struct PublishServer {
    base: String,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PublishServer {
    fn start(handler: Arc<Handler>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                        let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(5)));
                        let handler = Arc::clone(&handler);
                        std::thread::spawn(move || serve(stream, handler));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                    Err(_) => std::thread::sleep(std::time::Duration::from_millis(2)),
                }
            }
        });
        Self {
            base: format!("http://127.0.0.1:{}", address.port()),
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for PublishServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(mut stream: TcpStream, handler: Arc<Handler>) {
    let mut request = Vec::new();
    let mut buffer = [0u8; 4096];
    let header_end;
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return,
            Ok(n) => {
                request.extend_from_slice(&buffer[..n]);
                if let Some(index) = request.windows(4).position(|part| part == b"\r\n\r\n") {
                    header_end = index + 4;
                    break;
                }
            }
            Err(_) => return,
        }
    }
    let header_text = String::from_utf8_lossy(&request[..header_end]).into_owned();
    let mut lines = header_text.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");
    let mut content_length = 0usize;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    while request.len() < header_end + content_length {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => request.extend_from_slice(&buffer[..n]),
            Err(_) => break,
        }
    }
    let body = &request[header_end..request.len().min(header_end + content_length)];
    let (status, response_body) = handler(method, path, body);
    let reason = match status {
        200 => "OK",
        409 => "Conflict",
        404 => "Not Found",
        _ => "Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        response_body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(&response_body);
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Write);
}

fn configure_registry(project: &TempProject, base: &str, token: &str) {
    let config = project.path().join("config.toml");
    write(
        &config,
        &format!("[registries.local]\nindex = \"{base}/index\"\n"),
    );
    std::env::set_var("LT_CONFIG", &config);
    std::env::set_var("LT_TOKEN_LOCAL", token);
}

#[test]
fn publish_archive_supports_paths_longer_than_100_bytes() {
    let _lock = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _cleanup = EnvCleanup;
    let posts: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&posts);
    let handler: Arc<Handler> = Arc::new(move |method, path, body| {
        if method == "POST" && path == "/index/api/publish/demo/1.0.0" {
            captured.lock().unwrap().push(body.to_vec());
            (200, Vec::new())
        } else {
            (404, Vec::new())
        }
    });
    let server = PublishServer::start(handler);
    let project = TempProject::new("long-archive");
    configure_registry(&project, &server.base, "test-token");
    let long_dir = format!("native/{}/asset.txt", "a".repeat(120));
    write(
        &project.path().join("lt.toml"),
        "[package]\nname = \"demo\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n",
    );
    write(&project.path().join(&long_dir), "payload");
    let mut manager = Manager::new(project.path(), Mode::Update);
    manager.cache_dir = project.path().join("cache");
    manager.publish(Some("local"), None, false).unwrap();
    let uploaded = posts.lock().unwrap().clone();
    assert_eq!(uploaded.len(), 1);
    let decoder = flate2::read::GzDecoder::new(uploaded[0].as_slice());
    let mut archive = tar::Archive::new(decoder);
    let mut found = false;
    for entry in archive.entries().unwrap() {
        let mut entry = entry.unwrap();
        if entry.path().unwrap().to_string_lossy().replace('\\', "/") == long_dir {
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            assert_eq!(text, "payload");
            found = true;
        }
    }
    assert!(found, "long path missing from published archive");
}

#[test]
fn already_published_checksum_mismatch_is_rejected() {
    let _lock = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _cleanup = EnvCleanup;
    let attestations: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&attestations);
    let handler: Arc<Handler> = Arc::new(move |method, path, body| match (method, path) {
        ("POST", "/index/api/publish/demo/1.0.0") => (409, Vec::new()),
        ("GET", "/index/demo.json") => {
            let checksum = "a".repeat(64);
            let index = format!(
                    "{{\"format\":1,\"name\":\"demo\",\"versions\":[{{\"version\":\"1.0.0\",\"checksum\":\"{checksum}\",\"yanked\":false,\"dependencies\":[]}}]}}"
                );
            (200, index.into_bytes())
        }
        ("PUT", "/index/api/attestation/demo/1.0.0") => {
            captured.lock().unwrap().push(body.to_vec());
            (200, Vec::new())
        }
        _ => (404, Vec::new()),
    });
    let server = PublishServer::start(handler);
    let project = TempProject::new("published-checksum");
    configure_registry(&project, &server.base, "test-token");
    write(
        &project.path().join("lt.toml"),
        "[package]\nname = \"demo\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n",
    );
    write(&project.path().join("demo.lt"), "demo :: package {}\n");
    let attestation = project.path().join("attestation.json");
    write(&attestation, "{\"bundle\":true}");
    let mut manager = Manager::new(project.path(), Mode::Update);
    manager.cache_dir = project.path().join("cache");
    let error = manager
        .publish(Some("local"), Some(&attestation), false)
        .unwrap_err();
    assert!(error.contains("differs from published"), "{error}");
    assert!(attestations.lock().unwrap().is_empty());
}
