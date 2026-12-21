//! Registry protocol client and configuration.
//!
//! This module owns the sparse HTTP registry transport, archive safety, and
//! the content-addressed registry cache. The resolver and manifest logic live
//! in `lib.rs`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const REGISTRY_FORMAT: u32 = 1;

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
        let file: File = toml::from_str(text).map_err(|error| format!("invalid config: {error}"))?;
        let mut registries = BTreeMap::new();
        for (name, raw) in file.registries {
            if name.is_empty()
                || !name
                    .chars()
                    .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-')
            {
                return Err(format!("invalid registry name `{name}`"));
            }
            let index = canonical_index_url(&raw.index)?;
            if let Some(log) = &raw.transparency_log {
                canonical_http_url(log, "transparency_log")?;
            }
            registries.insert(
                name,
                RegistryEntry {
                    index,
                    transparency_log: raw.transparency_log.clone(),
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
        let name = self
            .default
            .as_deref()
            .ok_or_else(|| "no default registry configured; pass `--registry <name>`".to_string())?;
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
    if value.starts_with("https://") {
        return Ok(value.to_string());
    }
    if value.starts_with("http://") {
        if is_loopback_http(value) || std::env::var("LT_ALLOW_INSECURE_REGISTRY").is_ok() {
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

/// Fetch and parse `<index>/<package>.json`, using the cache when offline.
pub fn fetch_index(
    entry: &RegistryEntry,
    package: &str,
    cache_dir: &Path,
    offline: bool,
) -> Result<IndexFile, String> {
    let _ = (entry, package, cache_dir, offline);
    Err("registry client not implemented yet".to_string())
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
    let _ = (entry, package, version, checksum, cache_dir, offline);
    Err("registry client not implemented yet".to_string())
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

pub fn publish_archive(
    entry: &RegistryEntry,
    package: &str,
    version: &str,
    archive: &[u8],
    token: Option<&str>,
) -> Result<(), String> {
    let _ = (entry, package, version, archive, token);
    Err("registry client not implemented yet".to_string())
}

pub fn yank_version(
    entry: &RegistryEntry,
    package: &str,
    version: &str,
    yanked: bool,
    token: Option<&str>,
) -> Result<(), String> {
    let _ = (entry, package, version, yanked, token);
    Err("registry client not implemented yet".to_string())
}

pub fn upload_attestation(
    entry: &RegistryEntry,
    package: &str,
    version: &str,
    bytes: &[u8],
    token: Option<&str>,
) -> Result<(), String> {
    let _ = (entry, package, version, bytes, token);
    Err("registry client not implemented yet".to_string())
}

pub fn exchange_oidc(entry: &RegistryEntry, oidc_token: &str) -> Result<String, String> {
    let _ = (entry, oidc_token);
    Err("registry client not implemented yet".to_string())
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
    let _ = (entry, package, version, checksum, checkpoint);
    Err("registry client not implemented yet".to_string())
}
