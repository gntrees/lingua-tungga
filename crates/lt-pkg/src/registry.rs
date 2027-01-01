//! Registry protocol client and configuration.
//!
//! This module owns the sparse HTTP registry transport, archive safety, and
//! the content-addressed registry cache. The resolver and manifest logic live
//! in `lib.rs`.

use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use flate2::read::GzDecoder;
use flate2::{Compression, GzBuilder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const REGISTRY_FORMAT: u32 = 1;

const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RESPONSE_SIZE: u64 = 512 * 1024 * 1024;
const SHORT_BODY_CHARS: usize = 200;

#[derive(Debug, Clone, Default)]
pub struct RegistryConfig {
    pub registries: BTreeMap<String, RegistryEntry>,
    pub default: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryEntry {
    /// Canonical base URL of the registry (no trailing slash).
    pub index: String,
    /// Optional transparency-log base URL.
    pub transparency_log: Option<String>,
    /// Optional `seq:hash` checkpoint trusted by the user config.
    pub transparency_checkpoint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexDependency {
    pub name: String,
    pub requirement: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexVersion {
    pub version: String,
    pub checksum: String,
    #[serde(default)]
    pub yanked: bool,
    #[serde(default)]
    pub dependencies: Vec<IndexDependency>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attestation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attestation_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexFile {
    pub format: u32,
    pub name: String,
    pub versions: Vec<IndexVersion>,
}

pub fn config_path() -> PathBuf {
    if let Ok(path) = std::env::var("LT_CONFIG") {
        return PathBuf::from(path);
    }
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::var("HOME")
                .map(|home| PathBuf::from(home).join(".config"))
                .unwrap_or_else(|_| PathBuf::from("."))
        });
    base.join("lt").join("config.toml")
}

pub fn credentials_path() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::var("HOME")
                .map(|home| PathBuf::from(home).join(".config"))
                .unwrap_or_else(|_| PathBuf::from("."))
        });
    base.join("lt").join("credentials.toml")
}

impl RegistryConfig {
    pub fn load() -> Result<Self, String> {
        let path = config_path();
        if !path.is_file() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        Self::parse(&text).map_err(|error| format!("{}: {error}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct File {
            #[serde(default)]
            default: Option<String>,
            #[serde(default)]
            registries: BTreeMap<String, RawEntry>,
        }
        #[derive(Deserialize)]
        struct RawEntry {
            index: String,
            #[serde(default)]
            transparency_log: Option<String>,
            #[serde(default)]
            transparency_checkpoint: Option<String>,
        }
        let file: File =
            toml::from_str(text).map_err(|error| format!("invalid config: {error}"))?;
        let mut registries = BTreeMap::new();
        for (name, raw) in file.registries {
            if name.is_empty()
                || !name.chars().all(|ch| {
                    ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-'
                })
            {
                return Err(format!("invalid registry name `{name}`"));
            }
            let index = canonical_index_url(&raw.index)?;
            let transparency_log = match &raw.transparency_log {
                Some(log) => Some(canonical_http_url(log, "transparency_log")?),
                None => None,
            };
            registries.insert(
                name,
                RegistryEntry {
                    index,
                    transparency_log,
                    transparency_checkpoint: raw.transparency_checkpoint.clone(),
                },
            );
        }
        if let Some(default) = &file.default {
            if !registries.contains_key(default) {
                return Err(format!("default registry `{default}` is not configured"));
            }
        }
        Ok(Self {
            registries,
            default: file.default,
        })
    }

    pub fn resolve(&self, name: &str) -> Result<RegistryEntry, String> {
        self.registries
            .get(name)
            .cloned()
            .ok_or_else(|| format!("registry `{name}` is not configured"))
    }

    /// Resolve a registry name, or an already-configured canonical index URL.
    pub fn resolve_name_or_index(&self, value: &str) -> Result<RegistryEntry, String> {
        if let Ok(entry) = self.resolve(value) {
            return Ok(entry);
        }
        let canonical = canonical_index_url(value)?;
        self.registries
            .values()
            .find(|entry| entry.index == canonical)
            .cloned()
            .ok_or_else(|| {
                format!(
                    "registry `{value}` is not configured; add it to the user config `[registries]`"
                )
            })
    }

    pub fn find_by_index(&self, index: &str) -> Option<(String, RegistryEntry)> {
        let canonical = canonical_index_url(index).ok()?;
        self.registries
            .iter()
            .find(|(_, entry)| entry.index == canonical)
            .map(|(name, entry)| (name.clone(), entry.clone()))
    }

    pub fn default_entry(&self) -> Result<(String, RegistryEntry), String> {
        let name = self.default.as_deref().ok_or_else(|| {
            "no default registry configured; pass `--registry <name>`".to_string()
        })?;
        Ok((name.to_string(), self.resolve(name)?))
    }

    /// Token lookup: env `LT_TOKEN_<NAME_UPPER>` first, then credentials file.
    pub fn token(&self, name: &str) -> Result<Option<String>, String> {
        let env_name = format!(
            "LT_TOKEN_{}",
            name.chars()
                .map(|ch| {
                    if ch.is_ascii_alphanumeric() {
                        ch.to_ascii_uppercase()
                    } else {
                        '_'
                    }
                })
                .collect::<String>()
        );
        if let Ok(token) = std::env::var(&env_name) {
            if !token.is_empty() {
                return Ok(Some(token));
            }
        }
        let path = credentials_path();
        if !path.is_file() {
            return Ok(None);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?
                .permissions()
                .mode()
                & 0o777;
            if mode & 0o077 != 0 {
                return Err(format!(
                    "{} must not be readable by other users (chmod 600)",
                    path.display()
                ));
            }
        }
        #[derive(Deserialize)]
        struct Credentials {
            #[serde(default)]
            registries: BTreeMap<String, String>,
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let creds: Credentials =
            toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(creds
            .registries
            .get(name)
            .cloned()
            .filter(|token| !token.is_empty()))
    }
}

pub fn canonical_index_url(value: &str) -> Result<String, String> {
    canonical_http_url(value, "registry index")
}

fn canonical_http_url(value: &str, what: &str) -> Result<String, String> {
    let value = value.trim().trim_end_matches('/');
    if value.is_empty() {
        return Err(format!("{what} URL is empty"));
    }
    if let Some(rest) = value.strip_prefix("file://") {
        if rest.is_empty() {
            return Err(format!("{what} URL `{value}` has no path"));
        }
        return Ok(format!("file://{}", rest.trim_end_matches('/')));
    }
    if value.starts_with("https://") || value.starts_with("http://") {
        let scheme_end = value.find("://").unwrap() + 3;
        let authority = value[scheme_end..]
            .split(['/', '?', '#'])
            .next()
            .unwrap_or("");
        if authority.contains('@') {
            return Err(format!(
                "{what} URL `{value}` must not contain userinfo or credentials"
            ));
        }
    }
    if value.starts_with("https://") {
        return Ok(value.to_string());
    }
    if value.starts_with("http://") {
        if is_loopback_http(value)
            || std::env::var("LT_ALLOW_INSECURE_REGISTRY").ok().as_deref() == Some("1")
        {
            return Ok(value.to_string());
        }
        return Err(format!(
            "{what} URL `{value}` uses plain http; use https or loopback http"
        ));
    }
    Err(format!(
        "{what} URL `{value}` must start with https:// (file:// for local test registries)"
    ))
}

fn is_loopback_http(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = if authority.starts_with('[') {
        authority
            .split_once(']')
            .map(|(host, _)| format!("{host}]"))
            .unwrap_or_else(|| authority.to_string())
    } else {
        authority.split(':').next().unwrap_or(authority).to_string()
    };
    matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]")
}

fn validate_package_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let valid_start = matches!(chars.next(), Some(ch) if ch.is_ascii_lowercase());
    let valid_rest = chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_');
    if valid_start && valid_rest {
        Ok(())
    } else {
        Err(format!(
            "invalid package name `{name}`: must match [a-z][a-z0-9_]*"
        ))
    }
}

fn validate_version(version: &str) -> Result<(), String> {
    semver::Version::parse(version)
        .map(|_| ())
        .map_err(|_| format!("invalid package version `{version}`: expected semver"))
}

fn validate_checksum(checksum: &str, context: &str) -> Result<(), String> {
    if checksum.len() == 64 && checksum.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(format!(
            "{context}: invalid sha256 checksum `{checksum}`: expected 64 hex characters"
        ))
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn index_cache_path(cache_dir: &Path, index: &str, package: &str) -> PathBuf {
    let registry_key = &sha256_hex(index.as_bytes())[..16];
    cache_dir
        .join("registry")
        .join("index")
        .join(registry_key)
        .join(format!("{package}.json"))
}

fn temp_sibling(parent: &Path, tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let counter = NEXT.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(".lt-{tag}-{}-{counter}", std::process::id()))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("cache path {} has no parent", path.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("create cache directory {}: {error}", parent.display()))?;
    let tmp = temp_sibling(parent, "tmp");
    if let Err(error) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("write cache file {}: {error}", tmp.display()));
    }
    if let Err(error) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("store cache file {}: {error}", path.display()));
    }
    Ok(())
}

struct HttpResponse {
    status: u16,
    body: Vec<u8>,
}

#[cfg(not(target_arch = "wasm32"))]
fn http_agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(HTTP_TIMEOUT))
        .timeout_connect(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
        .build();
    config.into()
}

#[cfg(not(target_arch = "wasm32"))]
fn collect_response(
    mut response: ureq::http::Response<ureq::Body>,
    context: &str,
) -> Result<HttpResponse, String> {
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_SIZE)
        .read_to_vec()
        .map_err(|error| format!("{context}: failed to read response body: {error}"))?;
    Ok(HttpResponse { status, body })
}

#[cfg(not(target_arch = "wasm32"))]
fn http_get(url: &str, token: Option<&str>, context: &str) -> Result<HttpResponse, String> {
    let agent = http_agent();
    let mut request = agent.get(url);
    let auth;
    if let Some(token) = token {
        auth = format!("Bearer {token}");
        request = request.header("Authorization", auth.as_str());
    }
    let response = request
        .call()
        .map_err(|error| format!("{context}: request failed: {error}"))?;
    collect_response(response, context)
}

#[cfg(target_arch = "wasm32")]
fn http_get(_url: &str, _token: Option<&str>, _context: &str) -> Result<HttpResponse, String> {
    Err("registry network access is not supported in wasm builds".to_string())
}

#[cfg(target_arch = "wasm32")]
fn http_send(
    _method: &str,
    _url: &str,
    _headers: &[(&str, &str)],
    _body: &[u8],
    _context: &str,
) -> Result<HttpResponse, String> {
    Err("registry network access is not supported in wasm builds".to_string())
}

#[cfg(not(target_arch = "wasm32"))]
fn http_send(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    context: &str,
) -> Result<HttpResponse, String> {
    let agent = http_agent();
    let response = match method {
        "POST" => {
            let mut request = agent.post(url);
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            request.send(body)
        }
        "PUT" => {
            let mut request = agent.put(url);
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            request.send(body)
        }
        _ => return Err(format!("{context}: unsupported HTTP method `{method}`")),
    }
    .map_err(|error| format!("{context}: request failed: {error}"))?;
    collect_response(response, context)
}

fn parse_file_url(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    // `file:///C:/...` carries a leading `/` before the Windows drive letter.
    #[cfg(windows)]
    let rest = rest
        .strip_prefix('/')
        .filter(|candidate| candidate.as_bytes().get(1) == Some(&b':'))
        .unwrap_or(rest);
    Some(PathBuf::from(rest))
}

fn short_body(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let trimmed = text.trim();
    let mut short: String = trimmed.chars().take(SHORT_BODY_CHARS).collect();
    if trimmed.chars().count() > SHORT_BODY_CHARS {
        short.push_str("...");
    }
    short
}

fn http_status_error(context: &str, response: &HttpResponse) -> String {
    let body = short_body(&response.body);
    if body.is_empty() {
        format!("{context}: server returned status {}", response.status)
    } else {
        format!(
            "{context}: server returned status {}: {body}",
            response.status
        )
    }
}

fn fetch_bytes(url: &str, token: Option<&str>, context: &str) -> Result<Vec<u8>, String> {
    if let Some(path) = parse_file_url(url) {
        return std::fs::read(&path)
            .map_err(|error| format!("{context}: {}: {error}", path.display()));
    }
    let response = http_get(url, token, context)?;
    if !(200..=299).contains(&response.status) {
        return Err(http_status_error(context, &response));
    }
    Ok(response.body)
}

fn require_token<'a>(token: Option<&'a str>, operation: &str) -> Result<&'a str, String> {
    match token {
        Some(token) if !token.is_empty() => Ok(token),
        _ => Err(format!(
            "{operation} requires a registry token; set LT_TOKEN_<REGISTRY> or add it to ~/.config/lt/credentials.toml"
        )),
    }
}

fn require_http_base(entry: &RegistryEntry, operation: &str) -> Result<String, String> {
    let base = entry.index.trim_end_matches('/');
    if base.starts_with("https://") || base.starts_with("http://") {
        Ok(base.to_string())
    } else {
        Err(format!(
            "{operation} requires an http(s) registry, found `{base}`"
        ))
    }
}

fn validate_index_file(
    index: IndexFile,
    expected_package: &str,
    context: &str,
) -> Result<IndexFile, String> {
    if index.format != REGISTRY_FORMAT {
        return Err(format!(
            "{context}: unsupported index format {} (expected {REGISTRY_FORMAT})",
            index.format
        ));
    }
    if index.name != expected_package {
        return Err(format!(
            "{context}: index name `{}` does not match requested package `{expected_package}`",
            index.name
        ));
    }
    for version in &index.versions {
        semver::Version::parse(&version.version).map_err(|_| {
            format!(
                "{context}: invalid version `{}` in index for `{expected_package}`",
                version.version
            )
        })?;
        validate_checksum(&version.checksum, context)?;
        match (&version.attestation, &version.attestation_sha256) {
            (Some(_), Some(digest)) => validate_checksum(digest, context)?,
            (None, None) => {}
            _ => {
                return Err(format!(
                    "{context}: version `{}` must include both `attestation` and `attestation_sha256`",
                    version.version
                ));
            }
        }
        for dependency in &version.dependencies {
            validate_package_name(&dependency.name)
                .map_err(|error| format!("{context}: dependency {error}"))?;
            if dependency.requirement.trim().is_empty() {
                return Err(format!(
                    "{context}: dependency `{}` in version `{}` has an empty requirement",
                    dependency.name, version.version
                ));
            }
        }
    }
    Ok(index)
}

/// Fetch and parse `<index>/<package>.json`, using the cache when offline.
pub fn fetch_index(
    entry: &RegistryEntry,
    package: &str,
    cache_dir: &Path,
    offline: bool,
) -> Result<IndexFile, String> {
    validate_package_name(package)?;
    let cache_path = index_cache_path(cache_dir, &entry.index, package);
    if offline {
        if cache_path.is_file() {
            let bytes = std::fs::read(&cache_path).map_err(|error| {
                format!(
                    "read cached registry index {}: {error}",
                    cache_path.display()
                )
            })?;
            let index: IndexFile = serde_json::from_slice(&bytes).map_err(|error| {
                format!("cached registry index for `{package}`: invalid JSON: {error}")
            })?;
            return validate_index_file(index, package, "cached registry index");
        }
        return Err(format!(
            "registry index for `{package}` is not cached; run `lt update` while online to fetch it"
        ));
    }
    let base = entry.index.trim_end_matches('/');
    let url = format!("{base}/{package}.json");
    let context = format!("fetch registry index `{package}`");
    let bytes = fetch_bytes(&url, None, &context)?;
    let index: IndexFile = serde_json::from_slice(&bytes)
        .map_err(|error| format!("{context}: invalid JSON: {error}"))?;
    let index = validate_index_file(index, package, &context)?;
    write_atomic(&cache_path, &bytes).map_err(|error| format!("{context}: {error}"))?;
    Ok(index)
}

/// Fetch, verify, store, and extract an archive. Returns the extracted tree.
pub fn fetch_archive(
    entry: &RegistryEntry,
    package: &str,
    version: &str,
    checksum: &str,
    cache_dir: &Path,
    offline: bool,
) -> Result<PathBuf, String> {
    validate_package_name(package)?;
    validate_version(version)?;
    validate_checksum(checksum, "fetch archive")?;
    let checksum = checksum.to_ascii_lowercase();
    let extracted = extracted_cache_path(cache_dir, &checksum);
    if looks_like_extracted(&extracted) {
        return Ok(extracted);
    }
    let blob = archive_cache_path(cache_dir, &checksum);
    let bytes = if blob.is_file() {
        let cached = std::fs::read(&blob)
            .map_err(|error| format!("read cached archive {}: {error}", blob.display()))?;
        let actual = sha256_hex(&cached);
        if actual != checksum {
            return Err(format!(
                "cached archive checksum mismatch for `{package}@{version}`: expected {checksum}, found {actual}"
            ));
        }
        cached
    } else if offline {
        return Err(format!(
            "archive `{package}@{version}` is not cached; run `lt update` while online to fetch it"
        ));
    } else {
        let base = entry.index.trim_end_matches('/');
        let url = format!("{base}/{package}/{version}.tar.gz");
        let context = format!("fetch archive `{package}@{version}`");
        let downloaded = fetch_bytes(&url, None, &context)?;
        let actual = sha256_hex(&downloaded);
        if actual != checksum {
            return Err(format!(
                "archive checksum mismatch for `{package}@{version}`: expected {checksum}, found {actual}"
            ));
        }
        write_atomic(&blob, &downloaded).map_err(|error| format!("{context}: {error}"))?;
        downloaded
    };
    extract_archive_atomic(&bytes, &extracted, package, version)?;
    Ok(extracted)
}

pub fn archive_cache_path(cache_dir: &Path, checksum: &str) -> PathBuf {
    cache_dir
        .join("blobs")
        .join("sha256")
        .join(checksum.get(..2).unwrap_or("00"))
        .join(checksum)
}

pub fn extracted_cache_path(cache_dir: &Path, checksum: &str) -> PathBuf {
    cache_dir.join("registry").join("src").join(checksum)
}

fn looks_like_extracted(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    match std::fs::read_dir(dir) {
        Ok(mut entries) => entries.next().is_some(),
        Err(_) => false,
    }
}

fn extract_archive_atomic(
    bytes: &[u8],
    extracted: &Path,
    package: &str,
    version: &str,
) -> Result<(), String> {
    let parent = extracted
        .parent()
        .ok_or_else(|| format!("extracted cache path {} has no parent", extracted.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("create cache directory {}: {error}", parent.display()))?;
    let tmp = temp_sibling(parent, "extract");
    std::fs::create_dir(&tmp)
        .map_err(|error| format!("create temporary extraction dir {}: {error}", tmp.display()))?;
    if let Err(error) = extract_tar_gz(bytes, &tmp) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(format!("extract `{package}@{version}`: {error}"));
    }
    if let Err(error) = std::fs::rename(&tmp, extracted) {
        let raced = looks_like_extracted(extracted);
        let _ = std::fs::remove_dir_all(&tmp);
        if !raced {
            return Err(format!(
                "move extracted archive into cache {}: {error}",
                extracted.display()
            ));
        }
    }
    Ok(())
}

fn extract_tar_gz(bytes: &[u8], dest: &Path) -> Result<(), String> {
    let mut decoder = GzDecoder::new(bytes);
    let mut seen = HashSet::new();
    {
        let mut archive = tar::Archive::new(&mut decoder);
        let entries = archive
            .entries()
            .map_err(|error| format!("invalid registry archive: {error}"))?;
        for entry in entries {
            let mut entry =
                entry.map_err(|error| format!("invalid registry archive entry: {error}"))?;
            let entry_type = entry.header().entry_type();
            let is_dir = if entry_type == tar::EntryType::Directory {
                true
            } else if entry_type == tar::EntryType::Regular {
                false
            } else {
                return Err(format!(
                    "unsafe archive entry type `{}`: only regular files and directories are allowed",
                    entry_type.as_byte() as char
                ));
            };
            let raw_path = entry
                .path()
                .map_err(|error| format!("invalid archive entry path: {error}"))?
                .into_owned();
            let normalized = normalize_archive_path(&raw_path)?;
            let Some(normalized) = normalized else {
                if is_dir {
                    continue;
                }
                return Err("unsafe archive entry with an empty path".to_string());
            };
            if !seen.insert(normalized.clone()) {
                return Err(format!(
                    "duplicate archive entry `{}`",
                    normalized.display()
                ));
            }
            let out_path = dest.join(&normalized);
            if is_dir {
                if out_path.exists() && !out_path.is_dir() {
                    return Err(format!(
                        "archive directory `{}` conflicts with a file",
                        normalized.display()
                    ));
                }
                std::fs::create_dir_all(&out_path)
                    .map_err(|error| format!("create directory {}: {error}", out_path.display()))?;
            } else {
                if let Some(parent) = out_path.parent() {
                    std::fs::create_dir_all(parent).map_err(|error| {
                        format!("create directory {}: {error}", parent.display())
                    })?;
                }
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&out_path)
                    .map_err(|error| format!("create file {}: {error}", out_path.display()))?;
                std::io::copy(&mut entry, &mut file)
                    .map_err(|error| format!("write file {}: {error}", out_path.display()))?;
            }
        }
    }
    // Drain any remaining gzip bytes so the CRC/trailer is validated.
    let mut sink = std::io::sink();
    std::io::copy(&mut decoder, &mut sink)
        .map_err(|error| format!("invalid gzip archive: {error}"))?;
    Ok(())
}

fn normalize_archive_path(path: &Path) -> Result<Option<PathBuf>, String> {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => normalized.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(format!(
                    "unsafe archive entry `{}`: path traversal (`..`) is not allowed",
                    path.display()
                ));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "unsafe archive entry `{}`: absolute paths are not allowed",
                    path.display()
                ));
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        Ok(None)
    } else {
        Ok(Some(normalized))
    }
}

fn lexical_normalize_path(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::Normal(part) => out.push(part),
        }
    }
    Some(out)
}

fn resolve_attestation_url(entry: &RegistryEntry, raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("attestation verification: empty attestation URL".to_string());
    }
    if Path::new(raw)
        .components()
        .any(|component| matches!(component, Component::ParentDir))
        && !raw.starts_with("http://")
        && !raw.starts_with("https://")
    {
        return Err(format!(
            "attestation URL `{raw}` must stay inside the registry index"
        ));
    }
    if raw.starts_with("http://") || raw.starts_with("https://") {
        if raw.starts_with("http://")
            && !(is_loopback_http(raw) && index_is_local_or_loopback(&entry.index))
        {
            return Err(format!(
                "attestation URL `{raw}` uses plain http; plain http attestations require a loopback or local file registry"
            ));
        }
        return canonical_http_url(raw, "attestation URL");
    }
    if raw.contains("://") && !raw.starts_with("file://") {
        return Err(format!(
            "attestation URL `{raw}` uses an unsupported scheme"
        ));
    }
    if raw.starts_with("//") {
        return Err(format!(
            "attestation URL `{raw}` must not be protocol-relative"
        ));
    }
    if let Some(index_root) = parse_file_url(&entry.index) {
        let index_root = lexical_normalize_path(&index_root)
            .ok_or_else(|| format!("invalid registry index path `{}`", entry.index))?;
        let target = if let Some(local) = raw.strip_prefix("file://") {
            PathBuf::from(local)
        } else if raw.starts_with('/') {
            PathBuf::from(raw)
        } else {
            index_root.join(raw)
        };
        let target = lexical_normalize_path(&target)
            .ok_or_else(|| format!("invalid attestation path `{raw}`"))?;
        if !target.starts_with(&index_root) {
            return Err(format!(
                "attestation URL `{raw}` escapes the registry index root"
            ));
        }
        if target.exists() {
            let canonical_root = std::fs::canonicalize(&index_root).map_err(|error| {
                format!(
                    "cannot resolve registry index root {}: {error}",
                    index_root.display()
                )
            })?;
            let canonical_target = std::fs::canonicalize(&target).map_err(|error| {
                format!(
                    "cannot resolve attestation path {}: {error}",
                    target.display()
                )
            })?;
            if !canonical_target.starts_with(&canonical_root) {
                return Err(format!(
                    "attestation URL `{raw}` escapes the registry index root through a symlink"
                ));
            }
        }
        return Ok(format!("file://{}", target.display()));
    }
    if raw.starts_with("file://") {
        return Err(
            "attestation URL uses `file://` but the registry index is not a local file registry"
                .to_string(),
        );
    }
    let base = canonical_http_url(&entry.index, "registry index")?;
    let resolved = if raw.starts_with('/') {
        let scheme_end = base
            .find("://")
            .map(|index| index + 3)
            .ok_or_else(|| format!("invalid registry index URL `{base}`"))?;
        let after_scheme = &base[scheme_end..];
        let authority_end = after_scheme
            .find('/')
            .map(|index| scheme_end + index)
            .unwrap_or(base.len());
        format!("{}{}", &base[..authority_end], raw)
    } else {
        format!("{}/{}", base.trim_end_matches('/'), raw)
    };
    if resolved.starts_with("http://")
        && !(is_loopback_http(&resolved) && index_is_local_or_loopback(&entry.index))
    {
        return Err(format!(
            "attestation URL `{raw}` uses plain http; plain http attestations require a loopback or local file registry"
        ));
    }
    canonical_http_url(&resolved, "attestation URL")
}

fn index_is_local_or_loopback(index: &str) -> bool {
    index.starts_with("file://") || is_loopback_http(index)
}

/// Fetch an attestation bundle and verify its SHA-256 against the index digest.
/// Relative URLs resolve against the registry index base; local file bundles
/// are allowed only for a local file registry and must stay inside its root.
pub fn verify_attestation(
    entry: &RegistryEntry,
    url: &str,
    expected_sha256: &str,
    cache_dir: &Path,
    offline: bool,
) -> Result<(), String> {
    validate_checksum(expected_sha256, "attestation verification")?;
    let expected = expected_sha256.to_ascii_lowercase();
    let resolved = resolve_attestation_url(entry, url)?;
    let cache_path = cache_dir
        .join("registry")
        .join("attestations")
        .join(&expected);
    let bytes = if cache_path.is_file() {
        std::fs::read(&cache_path)
            .map_err(|error| format!("read cached attestation {}: {error}", cache_path.display()))?
    } else if offline {
        return Err(format!(
            "offline: attestation `{url}` is not cached; run `lt update` online first"
        ));
    } else {
        let bytes = fetch_bytes(&resolved, None, "fetch attestation")?;
        let actual = sha256_hex(&bytes);
        if !actual.eq_ignore_ascii_case(&expected) {
            return Err(format!(
                "fetch attestation from `{resolved}`: checksum mismatch (index says {expected}, found {actual})"
            ));
        }
        write_atomic(&cache_path, &bytes)?;
        bytes
    };
    let actual = sha256_hex(&bytes);
    if !actual.eq_ignore_ascii_case(&expected) {
        return Err(format!(
            "attestation checksum mismatch for `{url}`: index says {expected}, found {actual}"
        ));
    }
    Ok(())
}

/// Verify an already-cached attestation bundle against its locked digest.
pub fn verify_cached_attestation(expected_sha256: &str, cache_dir: &Path) -> Result<(), String> {
    validate_checksum(expected_sha256, "attestation verification")?;
    let expected = expected_sha256.to_ascii_lowercase();
    let cache_path = cache_dir
        .join("registry")
        .join("attestations")
        .join(&expected);
    let bytes = std::fs::read(&cache_path).map_err(|error| {
        format!(
            "locked attestation `{expected_sha256}` is not cached at {}: {error}; run `lt update` online first",
            cache_path.display()
        )
    })?;
    let actual = sha256_hex(&bytes);
    if !actual.eq_ignore_ascii_case(&expected) {
        return Err(format!(
            "attestation checksum mismatch for locked digest `{expected_sha256}`: found {actual}"
        ));
    }
    Ok(())
}

/// Build a deterministic gzip-compressed tar archive from `(path, bytes)` pairs.
pub fn build_archive(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut encoder = GzBuilder::new()
        .mtime(0)
        .operating_system(255)
        .write(Vec::new(), Compression::default());
    let result = (|| -> Result<(), String> {
        let mut builder = tar::Builder::new(&mut encoder);
        for (path, data) in entries {
            let raw = Path::new(path);
            let normalized = normalize_archive_path(raw)?
                .ok_or_else(|| format!("archive entry `{path}` has an empty path"))?;
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Regular);
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_mtime(0);
            header.set_uid(0);
            header.set_gid(0);
            builder
                .append_data(&mut header, &normalized, data.as_slice())
                .map_err(|error| format!("build archive entry `{path}`: {error}"))?;
        }
        builder
            .finish()
            .map_err(|error| format!("finish archive: {error}"))?;
        Ok(())
    })();
    result?;
    encoder
        .finish()
        .map_err(|error| format!("finish gzip archive: {error}"))
}

fn auth_suffix(response: &HttpResponse) -> String {
    let body = short_body(&response.body);
    if body.is_empty() {
        String::new()
    } else {
        format!(": {body}")
    }
}

pub fn publish_archive(
    entry: &RegistryEntry,
    package: &str,
    version: &str,
    archive: &[u8],
    token: Option<&str>,
) -> Result<(), String> {
    validate_package_name(package)?;
    validate_version(version)?;
    let token = require_token(token, "publishing")?;
    let base = require_http_base(entry, "publishing")?;
    let url = format!("{base}/api/publish/{package}/{version}");
    let auth = format!("Bearer {token}");
    let context = format!("publish `{package}@{version}`");
    let response = http_send(
        "POST",
        &url,
        &[
            ("Authorization", auth.as_str()),
            ("Content-Type", "application/gzip"),
        ],
        archive,
        &context,
    )?;
    match response.status {
        200..=299 => Ok(()),
        409 => Err(format!(
            "{context}: version already published: `{package}@{version}`"
        )),
        401 | 403 => Err(format!(
            "{context}: registry authentication failed (status {}){}",
            response.status,
            auth_suffix(&response)
        )),
        _ => Err(http_status_error(&context, &response)),
    }
}

pub fn yank_version(
    entry: &RegistryEntry,
    package: &str,
    version: &str,
    yanked: bool,
    token: Option<&str>,
) -> Result<(), String> {
    validate_package_name(package)?;
    validate_version(version)?;
    let token = require_token(token, "yanking")?;
    let base = require_http_base(entry, "yanking")?;
    let url = format!("{base}/api/yank/{package}/{version}");
    let auth = format!("Bearer {token}");
    let context = format!("yank `{package}@{version}`");
    let body = serde_json::to_vec(&serde_json::json!({ "yanked": yanked }))
        .map_err(|error| format!("{context}: encode request: {error}"))?;
    let response = http_send(
        "POST",
        &url,
        &[
            ("Authorization", auth.as_str()),
            ("Content-Type", "application/json"),
        ],
        &body,
        &context,
    )?;
    match response.status {
        200..=299 => Ok(()),
        401 | 403 => Err(format!(
            "{context}: registry authentication failed (status {}){}",
            response.status,
            auth_suffix(&response)
        )),
        _ => Err(http_status_error(&context, &response)),
    }
}

pub fn upload_attestation(
    entry: &RegistryEntry,
    package: &str,
    version: &str,
    bytes: &[u8],
    token: Option<&str>,
) -> Result<(), String> {
    validate_package_name(package)?;
    validate_version(version)?;
    let token = require_token(token, "attestation upload")?;
    let base = require_http_base(entry, "attestation upload")?;
    let url = format!("{base}/api/attestation/{package}/{version}");
    let auth = format!("Bearer {token}");
    let context = format!("upload attestation for `{package}@{version}`");
    let response = http_send(
        "PUT",
        &url,
        &[
            ("Authorization", auth.as_str()),
            ("Content-Type", "application/json"),
        ],
        bytes,
        &context,
    )?;
    match response.status {
        200 | 201 => Ok(()),
        401 | 403 => Err(format!(
            "{context}: registry authentication failed (status {}){}",
            response.status,
            auth_suffix(&response)
        )),
        _ => Err(http_status_error(&context, &response)),
    }
}

pub fn exchange_oidc(entry: &RegistryEntry, oidc_token: &str) -> Result<String, String> {
    if oidc_token.trim().is_empty() {
        return Err("OIDC token exchange: OIDC token is empty".to_string());
    }
    let base = require_http_base(entry, "OIDC token exchange")?;
    let url = format!("{base}/api/oidc/exchange");
    let context = "OIDC token exchange";
    let body = serde_json::to_vec(&serde_json::json!({ "token": oidc_token }))
        .map_err(|error| format!("{context}: encode request: {error}"))?;
    let response = http_send(
        "POST",
        &url,
        &[("Content-Type", "application/json")],
        &body,
        context,
    )?;
    if !(200..=299).contains(&response.status) {
        return Err(http_status_error(context, &response));
    }
    #[derive(Deserialize)]
    struct ExchangeResponse {
        #[serde(default)]
        token: Option<String>,
    }
    let parsed: ExchangeResponse = serde_json::from_slice(&response.body)
        .map_err(|error| format!("{context}: invalid response JSON: {error}"))?;
    match parsed.token {
        Some(token) if !token.is_empty() => Ok(token),
        _ => Err(format!(
            "{context}: response did not include a non-empty token"
        )),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TransparencyEntry {
    seq: u64,
    prev: String,
    hash: String,
    package: String,
    version: String,
    checksum: String,
}

/// Entry hash formula:
/// `sha256_hex(format!("{prev}\n{package}@{version}\n{checksum}"))`.
fn transparency_hash(prev: &str, package: &str, version: &str, checksum: &str) -> String {
    let input = format!("{prev}\n{package}@{version}\n{checksum}");
    sha256_hex(input.as_bytes())
}

pub(crate) fn parse_checkpoint(raw: &str) -> Result<(u64, String), String> {
    let raw = raw.trim();
    let (seq_text, hash) = raw.split_once(':').ok_or_else(|| {
        format!("malformed transparency checkpoint `{raw}`: expected `<seq>:<hash>`")
    })?;
    let seq = seq_text.parse::<u64>().map_err(|_| {
        format!("malformed transparency checkpoint `{raw}`: invalid sequence number")
    })?;
    if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!(
            "malformed transparency checkpoint `{raw}`: invalid hash"
        ));
    }
    Ok((seq, hash.to_ascii_lowercase()))
}

fn validate_live_entry(
    live: &TransparencyEntry,
    package: &str,
    version: &str,
    checksum: &str,
    context: &str,
) -> Result<(), String> {
    if live.package != package {
        return Err(format!(
            "{context}: log entry package `{}` does not match `{package}`",
            live.package
        ));
    }
    if live.version != version {
        return Err(format!(
            "{context}: log entry version `{}` does not match `{version}`",
            live.version
        ));
    }
    if !live.checksum.eq_ignore_ascii_case(checksum) {
        return Err(format!(
            "{context}: log entry checksum `{}` does not match `{checksum}`",
            live.checksum
        ));
    }
    let computed = transparency_hash(&live.prev, &live.package, &live.version, &live.checksum);
    if live.hash != computed {
        return Err(format!(
            "{context}: log entry hash mismatch (log says `{}`, computed `{computed}`)",
            live.hash
        ));
    }
    Ok(())
}

/// Verify the optional transparency-log entry and return the current
/// `seq:hash` checkpoint.
pub fn verify_transparency(
    entry: &RegistryEntry,
    package: &str,
    version: &str,
    checksum: &str,
    checkpoint: Option<&str>,
) -> Result<String, String> {
    let Some(log) = entry.transparency_log.as_deref() else {
        return Ok(checkpoint.unwrap_or("").to_string());
    };
    validate_package_name(package)?;
    validate_version(version)?;
    validate_checksum(checksum, "transparency verification")?;
    let checkpoint = match checkpoint {
        Some(raw) => Some(parse_checkpoint(raw)?),
        None => None,
    };
    let log = log.trim_end_matches('/');
    let context = format!("transparency log `{package}@{version}`");
    let entry_url = format!("{log}/api/entry/{package}/{version}");
    let bytes = fetch_bytes(&entry_url, None, &context)?;
    let live: TransparencyEntry = serde_json::from_slice(&bytes)
        .map_err(|error| format!("{context}: invalid entry JSON: {error}"))?;
    validate_live_entry(&live, package, version, checksum, &context)?;
    if let Some((checkpoint_seq, checkpoint_hash)) = &checkpoint {
        if *checkpoint_seq > live.seq {
            return Err(format!(
                "{context}: transparency checkpoint seq {checkpoint_seq} is ahead of log seq {}",
                live.seq
            ));
        }
        if *checkpoint_seq == live.seq {
            if &live.hash != checkpoint_hash {
                return Err(format!(
                    "{context}: transparency checkpoint hash mismatch at seq {}",
                    live.seq
                ));
            }
        } else {
            let chain_url = format!(
                "{log}/api/chain?from={}&to={}",
                checkpoint_seq + 1,
                live.seq
            );
            let chain_context = format!("transparency log chain for `{package}@{version}`");
            let chain_bytes = fetch_bytes(&chain_url, None, &chain_context)?;
            let chain: Vec<TransparencyEntry> = serde_json::from_slice(&chain_bytes)
                .map_err(|error| format!("{chain_context}: invalid chain JSON: {error}"))?;
            let expected_len = (live.seq - checkpoint_seq) as usize;
            if chain.len() != expected_len {
                return Err(format!(
                    "{chain_context}: expected {expected_len} entries from seq {} to {}, found {}",
                    checkpoint_seq + 1,
                    live.seq,
                    chain.len()
                ));
            }
            let mut previous_hash = checkpoint_hash.clone();
            for (item, expected_seq) in chain.iter().zip((checkpoint_seq + 1)..) {
                if item.seq != expected_seq {
                    return Err(format!(
                        "{chain_context}: expected entry seq {expected_seq}, found {}",
                        item.seq
                    ));
                }
                if item.prev != previous_hash {
                    return Err(format!(
                        "{chain_context}: entry seq {} prev hash `{}` does not match previous hash `{previous_hash}`",
                        item.seq, item.prev
                    ));
                }
                let computed =
                    transparency_hash(&item.prev, &item.package, &item.version, &item.checksum);
                if item.hash != computed {
                    return Err(format!(
                        "{chain_context}: entry seq {} hash mismatch (log says `{}`, computed `{computed}`)",
                        item.seq, item.hash
                    ));
                }
                previous_hash = item.hash.clone();
            }
            let Some(last) = chain.last() else {
                return Err(format!(
                    "{chain_context}: chain is missing the current entry at seq {}",
                    live.seq
                ));
            };
            if last.seq != live.seq || last.hash != live.hash {
                return Err(format!(
                    "{chain_context}: chain tail does not match the current log entry at seq {}",
                    live.seq
                ));
            }
        }
    }
    Ok(format!("{}:{}", live.seq, live.hash))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::thread::JoinHandle;

    static ENV_LOCK: Mutex<()> = Mutex::new(());
    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn env_lock() -> MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner())
    }

    struct EnvGuard {
        key: &'static str,
        previous: Option<String>,
    }

    impl EnvGuard {
        fn set(key: &'static str, value: &str) -> Self {
            let previous = std::env::var(key).ok();
            std::env::set_var(key, value);
            Self { key, previous }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match &self.previous {
                Some(previous) => std::env::set_var(self.key, previous),
                None => std::env::remove_var(self.key),
            }
        }
    }

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "lt-registry-test-{tag}-{}-{counter}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    struct TestHttpRequest {
        method: String,
        path: String,
        headers: HashMap<String, String>,
        body: Vec<u8>,
    }

    struct TestHttpResponse {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    impl TestHttpResponse {
        fn json(status: u16, value: serde_json::Value) -> Self {
            Self::bytes(
                status,
                "application/json",
                serde_json::to_vec(&value).unwrap(),
            )
        }

        fn bytes(status: u16, content_type: &str, body: impl Into<Vec<u8>>) -> Self {
            Self {
                status,
                headers: vec![("Content-Type".to_string(), content_type.to_string())],
                body: body.into(),
            }
        }
    }

    struct TestServer {
        base: String,
        requests: Arc<Mutex<Vec<TestHttpRequest>>>,
        stop: Arc<AtomicBool>,
        handle: Option<JoinHandle<()>>,
    }

    impl TestServer {
        fn start<F>(handler: F) -> Self
        where
            F: Fn(&TestHttpRequest) -> TestHttpResponse + Send + 'static,
        {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            listener.set_nonblocking(true).unwrap();
            let requests = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let requests_thread = Arc::clone(&requests);
            let stop_thread = Arc::clone(&stop);
            let handle = std::thread::spawn(move || {
                while !stop_thread.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            // Accepted sockets inherit non-blocking mode from a
                            // non-blocking listener on Windows; force blocking.
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                            serve_connection(stream, &handler, &requests_thread);
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                base: format!("http://{addr}"),
                requests,
                stop,
                handle: Some(handle),
            }
        }

        fn base(&self) -> &str {
            &self.base
        }

        fn take_requests(&self) -> Vec<TestHttpRequest> {
            std::mem::take(&mut *self.requests.lock().unwrap())
        }
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn find_header_end(bytes: &[u8]) -> Option<usize> {
        bytes
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .map(|position| position + 4)
    }

    fn serve_connection<F>(
        mut stream: TcpStream,
        handler: &F,
        requests: &Arc<Mutex<Vec<TestHttpRequest>>>,
    ) where
        F: Fn(&TestHttpRequest) -> TestHttpResponse,
    {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 1024];
        let header_end = loop {
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(read) => {
                    buffer.extend_from_slice(&chunk[..read]);
                    if let Some(end) = find_header_end(&buffer) {
                        break end;
                    }
                    if buffer.len() > 64 * 1024 {
                        return;
                    }
                }
            }
        };
        let head = String::from_utf8_lossy(&buffer[..header_end - 4]).to_string();
        let mut lines = head.split("\r\n");
        let Some(request_line) = lines.next() else {
            return;
        };
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let path = parts.next().unwrap_or("").to_string();
        let mut headers = HashMap::new();
        for line in lines {
            if let Some((name, value)) = line.split_once(':') {
                headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
            }
        }
        let content_length = headers
            .get("content-length")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        let mut body = buffer[header_end..].to_vec();
        while body.len() < content_length {
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => body.extend_from_slice(&chunk[..read]),
            }
        }
        if body.len() > content_length {
            body.truncate(content_length);
        }
        let request = TestHttpRequest {
            method,
            path,
            headers,
            body,
        };
        let response = handler(&request);
        requests.lock().unwrap().push(request);
        let reason = match response.status {
            200 => "OK",
            201 => "Created",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            409 => "Conflict",
            500 => "Internal Server Error",
            _ => "Status",
        };
        let mut output = format!(
            "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
            response.status,
            reason,
            response.body.len()
        );
        for (name, value) in &response.headers {
            output.push_str(&format!("{name}: {value}\r\n"));
        }
        output.push_str("\r\n");
        let _ = stream.write_all(output.as_bytes());
        let _ = stream.write_all(&response.body);
        let _ = stream.flush();
        // Graceful FIN avoids a Windows reset/abort race when closing right
        // after the response bytes are written.
        let _ = stream.shutdown(Shutdown::Write);
    }

    fn write_octal(field: &mut [u8], value: u64) {
        let width = field.len() - 1;
        let text = format!("{value:0width$o}");
        field[..width].copy_from_slice(text.as_bytes());
        field[width] = 0;
    }

    fn raw_tar(entries: &[(&str, u8, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (name, typeflag, data) in entries {
            let mut header = [0u8; 512];
            let name_bytes = name.as_bytes();
            assert!(name_bytes.len() < 100);
            header[..name_bytes.len()].copy_from_slice(name_bytes);
            write_octal(&mut header[100..108], 0o644);
            write_octal(&mut header[108..116], 0);
            write_octal(&mut header[116..124], 0);
            write_octal(&mut header[124..136], data.len() as u64);
            write_octal(&mut header[136..148], 0);
            for byte in &mut header[148..156] {
                *byte = b' ';
            }
            header[156] = *typeflag;
            header[257..263].copy_from_slice(b"ustar\0");
            header[263..265].copy_from_slice(b"00");
            let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
            let checksum = format!("{sum:06o}\0 ");
            header[148..156].copy_from_slice(checksum.as_bytes());
            out.extend_from_slice(&header);
            if *typeflag == b'0' {
                out.extend_from_slice(data);
                let pad = (512 - (data.len() % 512)) % 512;
                out.resize(out.len() + pad, 0);
            }
        }
        out.resize(out.len() + 1024, 0);
        out
    }

    fn gzip_bytes(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    fn registry_entry(base: &str) -> RegistryEntry {
        RegistryEntry {
            index: base.to_string(),
            transparency_log: None,
            transparency_checkpoint: None,
        }
    }

    #[test]
    fn config_parse_canonicalizes_urls_and_validates_entries() {
        let text = r#"
default = "main"

[registries.main]
index = "https://registry.example/index/"
transparency_log = "https://registry.example/log/"
transparency_checkpoint = "12:abc"

[registries.local]
index = "file:///tmp/lt-registry/"

[registries.loop]
index = "http://127.0.0.1:8080/index/"
"#;
        let config = RegistryConfig::parse(text).unwrap();
        assert_eq!(config.default.as_deref(), Some("main"));
        let main = config.resolve("main").unwrap();
        assert_eq!(main.index, "https://registry.example/index");
        assert_eq!(
            main.transparency_log.as_deref(),
            Some("https://registry.example/log")
        );
        assert_eq!(main.transparency_checkpoint.as_deref(), Some("12:abc"));
        assert_eq!(
            config.resolve("local").unwrap().index,
            "file:///tmp/lt-registry"
        );
        assert_eq!(
            config.resolve("loop").unwrap().index,
            "http://127.0.0.1:8080/index"
        );
        let (found_name, found_entry) = config
            .find_by_index("https://registry.example/index/")
            .unwrap();
        assert_eq!(found_name, "main");
        assert_eq!(found_entry.index, main.index);
        assert_eq!(
            config
                .resolve_name_or_index("https://registry.example/index")
                .unwrap()
                .index,
            main.index
        );
        assert_eq!(config.default_entry().unwrap().0, "main");

        assert!(RegistryConfig::parse(
            "[registries.insecure]\nindex = \"http://example.com/index\"\n"
        )
        .is_err());
        assert!(RegistryConfig::parse("[registries.Bad]\nindex = \"https://x\"\n").is_err());
        assert!(RegistryConfig::parse(
            "default = \"missing\"\n[registries.main]\nindex = \"https://x\"\n"
        )
        .is_err());
        assert!(RegistryConfig::parse("[registries.main]\nindex = \"ftp://x\"\n").is_err());
    }

    #[test]
    fn config_load_uses_lt_config_override() {
        let _lock = env_lock();
        let dir = TempDir::new("config-load");
        let path = dir.path().join("custom.toml");
        std::fs::write(
            &path,
            "default = \"main\"\n[registries.main]\nindex = \"https://registry.example/index\"\n",
        )
        .unwrap();
        let _guard = EnvGuard::set("LT_CONFIG", path.to_str().unwrap());
        assert_eq!(config_path(), path);
        let config = RegistryConfig::load().unwrap();
        assert_eq!(config.default.as_deref(), Some("main"));
    }

    #[cfg(unix)]
    #[test]
    fn token_env_precedes_credentials_and_file_mode_is_checked() {
        let _lock = env_lock();
        let dir = TempDir::new("credentials");
        let _xdg = EnvGuard::set("XDG_CONFIG_HOME", dir.path().to_str().unwrap());
        let credentials_dir = dir.path().join("lt");
        std::fs::create_dir_all(&credentials_dir).unwrap();
        let credentials = credentials_dir.join("credentials.toml");
        std::fs::write(
            &credentials,
            "[registries]\nmain = \"file-token\"\nunique-main = \"file-token\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&credentials, std::fs::Permissions::from_mode(0o644)).unwrap();
        let config = RegistryConfig::default();
        let error = config.token("main").unwrap_err();
        assert!(error.contains("chmod 600"), "{error}");

        std::fs::set_permissions(&credentials, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(config.token("main").unwrap().as_deref(), Some("file-token"));
        assert_eq!(config.token("missing").unwrap(), None);

        let _env = EnvGuard::set("LT_TOKEN_UNIQUE_MAIN", "env-token");
        assert_eq!(
            config.token("unique-main").unwrap().as_deref(),
            Some("env-token")
        );
    }

    #[test]
    fn fetch_index_online_cache_and_offline_behavior() {
        let checksum_a = "a".repeat(64);
        let checksum_b = "b".repeat(64);
        let index_json = serde_json::json!({
            "format": 1,
            "name": "money",
            "versions": [
                {
                    "version": "1.0.0",
                    "checksum": checksum_a,
                    "yanked": true,
                    "dependencies": [
                        {"name": "decimal", "requirement": "^1.0"}
                    ]
                },
                {
                    "version": "1.1.0",
                    "checksum": checksum_b,
                    "yanked": false,
                    "dependencies": []
                }
            ]
        });
        let body = serde_json::to_vec(&index_json).unwrap();
        let server = TestServer::start(move |request| {
            if request.method == "GET" && request.path == "/index/money.json" {
                TestHttpResponse::bytes(200, "application/json", body.clone())
            } else {
                TestHttpResponse::bytes(404, "text/plain", b"not found".to_vec())
            }
        });
        let entry = registry_entry(&format!("{}/index", server.base()));
        let cache = TempDir::new("index-cache");
        let index = fetch_index(&entry, "money", cache.path(), false).unwrap();
        assert_eq!(index.format, 1);
        assert_eq!(index.name, "money");
        assert_eq!(index.versions.len(), 2);
        assert!(index.versions[0].yanked);
        let requests = server.take_requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, "/index/money.json");
        let cache_key = &sha256_hex(entry.index.as_bytes())[..16];
        assert!(cache
            .path()
            .join("registry/index")
            .join(cache_key)
            .join("money.json")
            .is_file());
        drop(server);

        let cached = fetch_index(&entry, "money", cache.path(), true).unwrap();
        assert_eq!(cached.versions.len(), 2);
        let missing = fetch_index(&entry, "other", cache.path(), true).unwrap_err();
        assert!(missing.contains("lt update"), "{missing}");
        assert!(fetch_index(&entry, "Bad", cache.path(), false).is_err());
    }

    #[test]
    fn fetch_index_validates_metadata_and_supports_file_urls() {
        let dir = TempDir::new("file-index");
        let registry = dir.path().join("registry");
        std::fs::create_dir_all(&registry).unwrap();
        let entry = registry_entry(&format!("file://{}", registry.display()));
        let cache = TempDir::new("file-index-cache");
        let good_checksum = "a".repeat(64);

        let bad_format = serde_json::json!({"format": 2, "name": "money", "versions": []});
        std::fs::write(
            registry.join("money.json"),
            serde_json::to_vec(&bad_format).unwrap(),
        )
        .unwrap();
        let error = fetch_index(&entry, "money", cache.path(), false).unwrap_err();
        assert!(error.contains("format"), "{error}");

        let bad_name = serde_json::json!({"format": 1, "name": "other", "versions": []});
        std::fs::write(
            registry.join("money.json"),
            serde_json::to_vec(&bad_name).unwrap(),
        )
        .unwrap();
        let error = fetch_index(&entry, "money", cache.path(), false).unwrap_err();
        assert!(error.contains("does not match"), "{error}");

        let bad_checksum = serde_json::json!({
            "format": 1,
            "name": "money",
            "versions": [{"version": "1.0.0", "checksum": "abc", "yanked": false}]
        });
        std::fs::write(
            registry.join("money.json"),
            serde_json::to_vec(&bad_checksum).unwrap(),
        )
        .unwrap();
        let error = fetch_index(&entry, "money", cache.path(), false).unwrap_err();
        assert!(error.contains("checksum"), "{error}");

        let bad_dependency = serde_json::json!({
            "format": 1,
            "name": "money",
            "versions": [{
                "version": "1.0.0",
                "checksum": good_checksum,
                "yanked": false,
                "dependencies": [{"name": "Bad", "requirement": "^1"}]
            }]
        });
        std::fs::write(
            registry.join("money.json"),
            serde_json::to_vec(&bad_dependency).unwrap(),
        )
        .unwrap();
        let error = fetch_index(&entry, "money", cache.path(), false).unwrap_err();
        assert!(error.contains("invalid package name"), "{error}");
    }

    #[test]
    fn fetch_archive_verifies_extracts_and_uses_cache() {
        let entries = vec![
            (
                "lt.toml".to_string(),
                b"[package]\nname = \"money\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n".to_vec(),
            ),
            ("src/money.lt".to_string(), b"fn main() {}\n".to_vec()),
        ];
        let archive = build_archive(&entries).unwrap();
        let checksum = sha256_hex(&archive);
        let body = archive.clone();
        let server = TestServer::start(move |request| {
            if request.method == "GET" && request.path == "/money/1.0.0.tar.gz" {
                TestHttpResponse::bytes(200, "application/gzip", body.clone())
            } else {
                TestHttpResponse::bytes(404, "text/plain", b"missing".to_vec())
            }
        });
        let entry = registry_entry(server.base());
        let cache = TempDir::new("archive-cache");
        let extracted =
            fetch_archive(&entry, "money", "1.0.0", &checksum, cache.path(), false).unwrap();
        assert_eq!(extracted, extracted_cache_path(cache.path(), &checksum));
        assert_eq!(
            std::fs::read_to_string(extracted.join("src/money.lt")).unwrap(),
            "fn main() {}\n"
        );
        assert_eq!(
            std::fs::read(archive_cache_path(cache.path(), &checksum)).unwrap(),
            archive
        );
        let requests = server.take_requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, "/money/1.0.0.tar.gz");
        drop(server);

        let again = fetch_archive(&entry, "money", "1.0.0", &checksum, cache.path(), true).unwrap();
        assert_eq!(again, extracted);
        std::fs::remove_dir_all(&extracted).unwrap();
        let re_extracted =
            fetch_archive(&entry, "money", "1.0.0", &checksum, cache.path(), true).unwrap();
        assert!(re_extracted.join("lt.toml").is_file());
        let missing = fetch_archive(
            &entry,
            "money",
            "2.0.0",
            &"c".repeat(64),
            cache.path(),
            true,
        )
        .unwrap_err();
        assert!(missing.contains("lt update"), "{missing}");
    }

    #[test]
    fn fetch_archive_rejects_checksum_mismatch() {
        let archive = build_archive(&[("lt.toml".to_string(), b"contents".to_vec())]).unwrap();
        let body = archive.clone();
        let server = TestServer::start(move |_| {
            TestHttpResponse::bytes(200, "application/gzip", body.clone())
        });
        let entry = registry_entry(server.base());
        let cache = TempDir::new("checksum-mismatch");
        let wrong = "0".repeat(64);
        let error =
            fetch_archive(&entry, "money", "1.0.0", &wrong, cache.path(), false).unwrap_err();
        assert!(error.contains("checksum mismatch"), "{error}");
        assert!(!archive_cache_path(cache.path(), &wrong).exists());
        assert!(!extracted_cache_path(cache.path(), &wrong).exists());

        let good = sha256_hex(&archive);
        write_atomic(&archive_cache_path(cache.path(), &good), b"corrupt").unwrap();
        let error = fetch_archive(&entry, "money", "1.0.0", &good, cache.path(), true).unwrap_err();
        assert!(error.contains("mismatch"), "{error}");

        let error = fetch_archive(&entry, "money", "1.0.0", "xyz", cache.path(), true).unwrap_err();
        assert!(error.contains("checksum"), "{error}");
    }

    #[test]
    fn safe_extraction_rejects_traversal_links_and_duplicates() {
        let root = TempDir::new("extract");
        let safe_tar = raw_tar(&[
            ("pkg", b'5', b""),
            ("pkg/a.lt", b'0', b"fn a() {}"),
            ("pkg/sub/b.lt", b'0', b"fn b() {}"),
        ]);
        let dest = root.path().join("safe");
        std::fs::create_dir(&dest).unwrap();
        extract_tar_gz(&gzip_bytes(&safe_tar), &dest).unwrap();
        assert_eq!(
            std::fs::read_to_string(dest.join("pkg/a.lt")).unwrap(),
            "fn a() {}"
        );
        assert_eq!(
            std::fs::read_to_string(dest.join("pkg/sub/b.lt")).unwrap(),
            "fn b() {}"
        );

        let nested_dest = root.path().join("nested").join("dest");
        std::fs::create_dir_all(&nested_dest).unwrap();
        let absolute_name = format!("{}/abs-evil.txt", root.path().display());
        let cases = vec![
            raw_tar(&[("../evil.txt", b'0', b"x")]),
            raw_tar(&[(absolute_name.as_str(), b'0', b"x")]),
            raw_tar(&[("link", b'2', b"")]),
            raw_tar(&[("hard", b'1', b"")]),
            raw_tar(&[("device", b'3', b"")]),
            raw_tar(&[("dup", b'0', b"a"), ("dup", b'0', b"b")]),
        ];
        for case in cases {
            let gz = gzip_bytes(&case);
            let error = extract_tar_gz(&gz, &nested_dest).unwrap_err();
            assert!(!error.is_empty());
        }
        assert!(!root.path().join("nested/evil.txt").exists());
        assert!(!root.path().join("abs-evil.txt").exists());
        let not_gzip_dest = root.path().join("not-gzip");
        std::fs::create_dir(&not_gzip_dest).unwrap();
        assert!(extract_tar_gz(b"not gzip", &not_gzip_dest).is_err());

        let registry = root.path().join("registry");
        let package_dir = registry.join("money");
        std::fs::create_dir_all(&package_dir).unwrap();
        let malicious = gzip_bytes(&raw_tar(&[("../escape.lt", b'0', b"evil")]));
        let checksum = sha256_hex(&malicious);
        std::fs::write(package_dir.join("1.0.0.tar.gz"), &malicious).unwrap();
        let entry = registry_entry(&format!("file://{}", registry.display()));
        let cache = TempDir::new("extract-fetch");
        let error =
            fetch_archive(&entry, "money", "1.0.0", &checksum, cache.path(), false).unwrap_err();
        assert!(error.contains("unsafe"), "{error}");
        assert!(!cache.path().join("registry/src").join("escape.lt").exists());
        assert!(!registry.join("escape.lt").exists());
    }

    #[test]
    fn publish_archive_handles_success_conflict_and_auth_errors() {
        let server = TestServer::start(|request| match request.path.as_str() {
            "/api/publish/money/1.0.0" => {
                TestHttpResponse::bytes(201, "application/json", b"{}".to_vec())
            }
            "/api/publish/money/2.0.0" => {
                TestHttpResponse::bytes(409, "text/plain", b"exists".to_vec())
            }
            "/api/publish/money/3.0.0" => {
                TestHttpResponse::bytes(401, "text/plain", b"bad token".to_vec())
            }
            "/api/publish/money/4.0.0" => {
                TestHttpResponse::bytes(403, "text/plain", b"forbidden".to_vec())
            }
            "/api/publish/money/5.0.0" => {
                TestHttpResponse::bytes(500, "text/plain", b"kaboom".to_vec())
            }
            _ => TestHttpResponse::bytes(404, "text/plain", b"missing".to_vec()),
        });
        let entry = registry_entry(server.base());
        let archive = b"archive-bytes";
        publish_archive(&entry, "money", "1.0.0", archive, Some("secret")).unwrap();
        let requests = server.take_requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "POST");
        assert_eq!(
            requests[0].headers.get("authorization").map(String::as_str),
            Some("Bearer secret")
        );
        assert_eq!(
            requests[0].headers.get("content-type").map(String::as_str),
            Some("application/gzip")
        );
        assert_eq!(requests[0].body, archive);

        let conflict =
            publish_archive(&entry, "money", "2.0.0", archive, Some("secret")).unwrap_err();
        assert!(conflict.contains("version already published"), "{conflict}");
        let unauthorized =
            publish_archive(&entry, "money", "3.0.0", archive, Some("secret")).unwrap_err();
        assert!(unauthorized.contains("authentication"), "{unauthorized}");
        let forbidden =
            publish_archive(&entry, "money", "4.0.0", archive, Some("secret")).unwrap_err();
        assert!(forbidden.contains("authentication"), "{forbidden}");
        let server_error =
            publish_archive(&entry, "money", "5.0.0", archive, Some("secret")).unwrap_err();
        assert!(server_error.contains("500"), "{server_error}");
        assert!(server_error.contains("kaboom"), "{server_error}");
        let missing_token = publish_archive(&entry, "money", "1.0.0", archive, None).unwrap_err();
        assert!(missing_token.contains("token"), "{missing_token}");

        let file_entry = registry_entry("file:///tmp/registry");
        let error =
            publish_archive(&file_entry, "money", "1.0.0", archive, Some("secret")).unwrap_err();
        assert!(error.contains("http(s)"), "{error}");
    }

    #[test]
    fn yank_version_sends_expected_json_and_auth() {
        let server = TestServer::start(|request| {
            if request.path == "/api/yank/money/3.0.0" {
                TestHttpResponse::bytes(401, "text/plain", b"nope".to_vec())
            } else {
                TestHttpResponse::bytes(200, "application/json", b"{}".to_vec())
            }
        });
        let entry = registry_entry(server.base());
        yank_version(&entry, "money", "1.0.0", true, Some("tok")).unwrap();
        yank_version(&entry, "money", "2.0.0", false, Some("tok")).unwrap();
        let requests = server.take_requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].path, "/api/yank/money/1.0.0");
        assert_eq!(
            requests[0].headers.get("authorization").map(String::as_str),
            Some("Bearer tok")
        );
        assert_eq!(
            requests[0].headers.get("content-type").map(String::as_str),
            Some("application/json")
        );
        let first: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
        assert_eq!(first["yanked"], serde_json::json!(true));
        let second: serde_json::Value = serde_json::from_slice(&requests[1].body).unwrap();
        assert_eq!(second["yanked"], serde_json::json!(false));

        let error = yank_version(&entry, "money", "3.0.0", true, Some("tok")).unwrap_err();
        assert!(error.contains("authentication"), "{error}");
    }

    #[test]
    fn attestation_upload_uses_put_and_accepts_200_or_201() {
        let server = TestServer::start(|request| match request.path.as_str() {
            "/api/attestation/money/1.0.0" => {
                TestHttpResponse::bytes(201, "application/json", b"{}".to_vec())
            }
            "/api/attestation/money/2.0.0" => {
                TestHttpResponse::bytes(200, "application/json", b"{}".to_vec())
            }
            "/api/attestation/money/3.0.0" => {
                TestHttpResponse::bytes(401, "text/plain", b"denied".to_vec())
            }
            _ => TestHttpResponse::bytes(404, "text/plain", b"missing".to_vec()),
        });
        let entry = registry_entry(server.base());
        let bytes = b"{\"bundle\":true}";
        upload_attestation(&entry, "money", "1.0.0", bytes, Some("token")).unwrap();
        upload_attestation(&entry, "money", "2.0.0", bytes, Some("token")).unwrap();
        let requests = server.take_requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].method, "PUT");
        assert_eq!(requests[0].path, "/api/attestation/money/1.0.0");
        assert_eq!(requests[0].body, bytes);
        assert_eq!(
            requests[0].headers.get("authorization").map(String::as_str),
            Some("Bearer token")
        );
        assert_eq!(
            requests[0].headers.get("content-type").map(String::as_str),
            Some("application/json")
        );
        let error = upload_attestation(&entry, "money", "3.0.0", bytes, Some("token")).unwrap_err();
        assert!(error.contains("authentication"), "{error}");
    }

    #[test]
    fn attestation_loopback_http_requires_local_or_loopback_index() {
        let remote = registry_entry("https://registry.example/index");
        let error =
            resolve_attestation_url(&remote, "http://127.0.0.1:8080/attestation.json").unwrap_err();
        assert!(error.contains("plain http"), "{error}");
        let resolved = resolve_attestation_url(&remote, "attestation.json").unwrap();
        assert_eq!(resolved, "https://registry.example/index/attestation.json");

        let loopback = registry_entry("http://127.0.0.1:8080/index");
        assert_eq!(
            resolve_attestation_url(&loopback, "http://127.0.0.1:8080/attestation.json").unwrap(),
            "http://127.0.0.1:8080/attestation.json"
        );

        let file = registry_entry("file:///tmp/lt-registry");
        assert_eq!(
            resolve_attestation_url(&file, "http://127.0.0.1:8080/attestation.json").unwrap(),
            "http://127.0.0.1:8080/attestation.json"
        );
    }

    #[test]
    fn oidc_exchange_posts_token_without_auth_and_returns_short_lived_token() {
        let server = TestServer::start(|request| {
            if request.path != "/api/oidc/exchange" {
                return TestHttpResponse::bytes(404, "text/plain", b"missing".to_vec());
            }
            let parsed: serde_json::Value = match serde_json::from_slice(&request.body) {
                Ok(value) => value,
                Err(_) => return TestHttpResponse::bytes(400, "text/plain", b"bad json".to_vec()),
            };
            if parsed["token"] == serde_json::json!("oidc-jwt") {
                TestHttpResponse::json(200, serde_json::json!({"token": "short-lived"}))
            } else {
                TestHttpResponse::bytes(401, "text/plain", b"bad oidc token".to_vec())
            }
        });
        let entry = registry_entry(server.base());
        let token = exchange_oidc(&entry, "oidc-jwt").unwrap();
        assert_eq!(token, "short-lived");
        let requests = server.take_requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].path, "/api/oidc/exchange");
        assert_eq!(requests[0].headers.get("authorization"), None);
        assert_eq!(
            requests[0].headers.get("content-type").map(String::as_str),
            Some("application/json")
        );
        let body: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
        assert_eq!(body["token"], serde_json::json!("oidc-jwt"));

        let error = exchange_oidc(&entry, "wrong-jwt").unwrap_err();
        assert!(error.contains("401"), "{error}");
        assert!(error.contains("bad oidc token"), "{error}");
        assert!(exchange_oidc(&entry, "").is_err());

        let invalid_server =
            TestServer::start(|_| TestHttpResponse::json(200, serde_json::json!({"token": ""})));
        let invalid_entry = registry_entry(invalid_server.base());
        assert!(exchange_oidc(&invalid_entry, "oidc-jwt").is_err());
    }

    fn transparency_entry(
        seq: u64,
        prev: &str,
        package: &str,
        version: &str,
        checksum: &str,
    ) -> (String, serde_json::Value) {
        let hash = transparency_hash(prev, package, version, checksum);
        let value = serde_json::json!({
            "seq": seq,
            "prev": prev,
            "hash": hash,
            "package": package,
            "version": version,
            "checksum": checksum,
        });
        (hash, value)
    }

    #[test]
    fn transparency_verifies_entries_and_checkpoint_chain() {
        let checksum = "a".repeat(64);
        let other_checksum = "b".repeat(64);
        let genesis = "0".repeat(64);
        let (hash1, entry1) = transparency_entry(1, &genesis, "money", "1.0.0", &checksum);
        let (hash2, entry2) = transparency_entry(2, &hash1, "other", "2.0.0", &other_checksum);
        let (hash3, entry3) = transparency_entry(3, &hash2, "money", "1.0.0", &checksum);
        let entry3_body = serde_json::to_vec(&entry3).unwrap();
        let chain_body =
            serde_json::to_vec(&serde_json::json!([entry2.clone(), entry3.clone()])).unwrap();
        let server = TestServer::start(move |request| {
            if request.method == "GET" && request.path == "/log/api/entry/money/1.0.0" {
                TestHttpResponse::bytes(200, "application/json", entry3_body.clone())
            } else if request.method == "GET" && request.path == "/log/api/chain?from=2&to=3" {
                TestHttpResponse::bytes(200, "application/json", chain_body.clone())
            } else {
                TestHttpResponse::bytes(404, "text/plain", b"missing".to_vec())
            }
        });
        let mut entry = registry_entry(server.base());
        entry.transparency_log = Some(format!("{}/log", server.base()));
        let _ = entry1;

        let current = verify_transparency(&entry, "money", "1.0.0", &checksum, None).unwrap();
        assert_eq!(current, format!("3:{hash3}"));
        let requests = server.take_requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, "/log/api/entry/money/1.0.0");
        assert_eq!(requests[0].headers.get("authorization"), None);

        let checkpoint = format!("1:{hash1}");
        let updated =
            verify_transparency(&entry, "money", "1.0.0", &checksum, Some(&checkpoint)).unwrap();
        assert_eq!(updated, format!("3:{hash3}"));
        let requests = server.take_requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].path, "/log/api/entry/money/1.0.0");
        assert_eq!(requests[1].path, "/log/api/chain?from=2&to=3");

        let same_checkpoint = format!("3:{hash3}");
        let same = verify_transparency(&entry, "money", "1.0.0", &checksum, Some(&same_checkpoint))
            .unwrap();
        assert_eq!(same, same_checkpoint);
        assert_eq!(server.take_requests().len(), 1);

        let wrong_hash_checkpoint = format!("3:{}", "d".repeat(64));
        let error = verify_transparency(
            &entry,
            "money",
            "1.0.0",
            &checksum,
            Some(&wrong_hash_checkpoint),
        )
        .unwrap_err();
        assert!(error.contains("hash mismatch"), "{error}");

        let ahead_checkpoint = format!("4:{}", "d".repeat(64));
        let error =
            verify_transparency(&entry, "money", "1.0.0", &checksum, Some(&ahead_checkpoint))
                .unwrap_err();
        assert!(error.contains("ahead"), "{error}");

        let error =
            verify_transparency(&entry, "money", "1.0.0", &checksum, Some("bogus")).unwrap_err();
        assert!(error.contains("malformed"), "{error}");
        let error =
            verify_transparency(&entry, "money", "1.0.0", &checksum, Some("1:xyz")).unwrap_err();
        assert!(error.contains("malformed"), "{error}");

        let no_log = registry_entry(server.base());
        assert_eq!(
            verify_transparency(&no_log, "money", "1.0.0", &checksum, Some("5:abc")).unwrap(),
            "5:abc"
        );
        assert_eq!(
            verify_transparency(&no_log, "money", "1.0.0", &checksum, None).unwrap(),
            ""
        );
    }

    #[test]
    fn transparency_rejects_tampered_entries_and_broken_chains() {
        let checksum = "a".repeat(64);
        let other_checksum = "b".repeat(64);
        let genesis = "0".repeat(64);
        let (hash1, _) = transparency_entry(1, &genesis, "money", "1.0.0", &checksum);
        let (hash2, entry2) = transparency_entry(2, &hash1, "other", "2.0.0", &other_checksum);
        let (_hash3, mut entry3) = transparency_entry(3, &hash2, "money", "1.0.0", &checksum);

        let log_dir = TempDir::new("transparency-file-log");
        let entry_dir = log_dir.path().join("api/entry/money");
        std::fs::create_dir_all(&entry_dir).unwrap();
        let mut base_entry = registry_entry("https://registry.example/index");
        base_entry.transparency_log = Some(format!("file://{}", log_dir.path().display()));

        let mut wrong_package = entry3.clone();
        wrong_package["package"] = serde_json::json!("other");
        std::fs::write(
            entry_dir.join("1.0.0"),
            serde_json::to_vec(&wrong_package).unwrap(),
        )
        .unwrap();
        assert!(verify_transparency(&base_entry, "money", "1.0.0", &checksum, None).is_err());

        let mut wrong_checksum = entry3.clone();
        wrong_checksum["checksum"] = serde_json::json!(other_checksum);
        std::fs::write(
            entry_dir.join("1.0.0"),
            serde_json::to_vec(&wrong_checksum).unwrap(),
        )
        .unwrap();
        assert!(verify_transparency(&base_entry, "money", "1.0.0", &checksum, None).is_err());

        entry3["hash"] = serde_json::json!("e".repeat(64));
        std::fs::write(
            entry_dir.join("1.0.0"),
            serde_json::to_vec(&entry3).unwrap(),
        )
        .unwrap();
        let error =
            verify_transparency(&base_entry, "money", "1.0.0", &checksum, None).unwrap_err();
        assert!(error.contains("hash mismatch"), "{error}");

        // Chain with a broken prev link fails.
        let (hash3b, mut entry3b) = transparency_entry(3, &hash2, "money", "1.0.0", &checksum);
        entry3b["hash"] = serde_json::json!(hash3b);
        let mut broken_entry2 = entry2.clone();
        broken_entry2["prev"] = serde_json::json!("f".repeat(64));
        let live_body = serde_json::to_vec(&entry3b).unwrap();
        let chain_body = serde_json::to_vec(&serde_json::json!([broken_entry2, entry3b])).unwrap();
        let server = TestServer::start(move |request| {
            if request.path == "/log/api/entry/money/1.0.0" {
                TestHttpResponse::bytes(200, "application/json", live_body.clone())
            } else if request.path == "/log/api/chain?from=2&to=3" {
                TestHttpResponse::bytes(200, "application/json", chain_body.clone())
            } else {
                TestHttpResponse::bytes(404, "text/plain", b"missing".to_vec())
            }
        });
        let mut http_entry = registry_entry(server.base());
        http_entry.transparency_log = Some(format!("{}/log", server.base()));
        let checkpoint = format!("1:{hash1}");
        let error =
            verify_transparency(&http_entry, "money", "1.0.0", &checksum, Some(&checkpoint))
                .unwrap_err();
        assert!(error.contains("prev"), "{error}");

        // Chain returning the wrong sequence range fails.
        let (_, good_entry2) = transparency_entry(2, &hash1, "other", "2.0.0", &other_checksum);
        let (_, good_entry3) = transparency_entry(3, &hash2, "money", "1.0.0", &checksum);
        let good_live = serde_json::to_vec(&good_entry3).unwrap();
        let bad_range_chain =
            serde_json::to_vec(&serde_json::json!([good_entry2.clone()])).unwrap();
        let server = TestServer::start(move |request| {
            if request.path == "/log/api/entry/money/1.0.0" {
                TestHttpResponse::bytes(200, "application/json", good_live.clone())
            } else if request.path == "/log/api/chain?from=2&to=3" {
                TestHttpResponse::bytes(200, "application/json", bad_range_chain.clone())
            } else {
                TestHttpResponse::bytes(404, "text/plain", b"missing".to_vec())
            }
        });
        let mut http_entry = registry_entry(server.base());
        http_entry.transparency_log = Some(format!("{}/log", server.base()));
        let error =
            verify_transparency(&http_entry, "money", "1.0.0", &checksum, Some(&checkpoint))
                .unwrap_err();
        assert!(error.contains("expected"), "{error}");
    }
}
