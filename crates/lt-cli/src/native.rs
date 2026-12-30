//! Native package plugin protocol: staging directories, `result.json`
//! validation, provider invocation, and diagnostics.
//!
//! See `docs/design/native-packages.md` for the normative protocol. This
//! module deliberately depends only on `std` + `serde_json` so it can be unit
//! tested without loading an LT program.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

pub const PROTOCOL_VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeDiagnostic {
    pub severity: Severity,
    pub code: String,
    pub message: String,
    pub item: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedResult {
    /// Relative, normalized POSIX paths inside the staging directory.
    pub files: Vec<String>,
    pub diagnostics: Vec<NativeDiagnostic>,
}

impl ValidatedResult {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
    }
}

/// Validate `result.json` and every file it lists against the staging root.
/// `reserved` contains compiler-owned relative paths (skeleton, wrapper,
/// `result.json`) that plugins may not list.
pub fn validate_result_json(
    text: &str,
    staging: &Path,
    reserved: &BTreeSet<String>,
) -> Result<ValidatedResult, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("invalid result.json: {error}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| "result.json must be a JSON object".to_string())?;

    let version = object
        .get("protocol_version")
        .ok_or_else(|| "result.json is missing `protocol_version`".to_string())?;
    let Some(version) = version.as_u64() else {
        return Err("result.json `protocol_version` must be an integer".to_string());
    };
    if version != PROTOCOL_VERSION {
        return Err(format!(
            "result.json protocol_version {version} is not supported (expected {PROTOCOL_VERSION})"
        ));
    }

    let files_value = object
        .get("files")
        .ok_or_else(|| "result.json is missing `files`".to_string())?;
    let files_array = files_value
        .as_array()
        .ok_or_else(|| "result.json `files` must be an array".to_string())?;

    let staging_canonical = staging
        .canonicalize()
        .map_err(|error| format!("{}: {error}", staging.display()))?;

    let mut files = Vec::new();
    let mut seen = BTreeSet::new();
    for entry in files_array {
        let Some(raw) = entry.as_str() else {
            return Err("result.json `files` entries must be strings".to_string());
        };
        let relative = normalize_relative_path(raw)?;
        if relative == "result.json" {
            return Err("result.json must not list itself in `files`".to_string());
        }
        if reserved.contains(&relative) {
            return Err(format!(
                "plugin output `{relative}` conflicts with a compiler-owned file"
            ));
        }
        if !seen.insert(relative.clone()) {
            return Err(format!("duplicate plugin output path `{relative}`"));
        }
        let path = staging.join(&relative);
        let metadata = std::fs::symlink_metadata(&path)
            .map_err(|error| format!("plugin output `{relative}` is missing: {error}"))?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return Err(format!(
                "plugin output `{relative}` must be a regular file (not a symlink or directory)"
            ));
        }
        let canonical = path
            .canonicalize()
            .map_err(|error| format!("plugin output `{relative}`: {error}"))?;
        if !canonical.starts_with(&staging_canonical) {
            return Err(format!(
                "plugin output `{relative}` escapes the staging directory"
            ));
        }
        files.push(relative);
    }

    let mut diagnostics = Vec::new();
    if let Some(value) = object.get("diagnostics") {
        let array = value
            .as_array()
            .ok_or_else(|| "result.json `diagnostics` must be an array".to_string())?;
        for entry in array {
            let diagnostic = entry
                .as_object()
                .ok_or_else(|| "result.json diagnostics entries must be objects".to_string())?;
            let code = diagnostic
                .get("code")
                .and_then(|value| value.as_str())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| "diagnostic is missing non-empty `code`".to_string())?;
            let message = diagnostic
                .get("message")
                .and_then(|value| value.as_str())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| "diagnostic is missing non-empty `message`".to_string())?;
            let severity = match diagnostic.get("severity").and_then(|value| value.as_str()) {
                None | Some("error") => Severity::Error,
                Some("warning") => Severity::Warning,
                Some(other) => {
                    return Err(format!(
                        "diagnostic severity must be `error` or `warning`, found `{other}`"
                    ))
                }
            };
            let item = match diagnostic.get("item") {
                None | Some(serde_json::Value::Null) => None,
                Some(value) => Some(
                    value
                        .as_str()
                        .ok_or_else(|| "diagnostic `item` must be a string".to_string())?
                        .to_string(),
                ),
            };
            diagnostics.push(NativeDiagnostic {
                severity,
                code: code.to_string(),
                message: message.to_string(),
                item,
            });
        }
    }

    Ok(ValidatedResult { files, diagnostics })
}

/// A path listed in `result.json` must be a non-empty relative POSIX path with
/// no `.`/`..` segments, no root/prefix, and no backslashes.
pub fn normalize_relative_path(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err("plugin output path must not be empty".to_string());
    }
    if raw.contains('\\') {
        return Err(format!(
            "plugin output path `{raw}` must use `/` separators"
        ));
    }
    let path = Path::new(raw);
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                let part = part
                    .to_str()
                    .ok_or_else(|| format!("plugin output path `{raw}` is not UTF-8"))?;
                if part.is_empty() {
                    return Err(format!("plugin output path `{raw}` has an empty segment"));
                }
                parts.push(part.to_string());
            }
            Component::CurDir
            | Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_) => {
                return Err(format!(
                    "plugin output path `{raw}` must be a clean relative path without `.` or `..`"
                ));
            }
        }
    }
    if parts.is_empty() {
        return Err(format!("plugin output path `{raw}` names no file"));
    }
    let normalized = parts.join("/");
    if normalized != raw {
        return Err(format!(
            "plugin output path `{raw}` must be normalized as `{normalized}`"
        ));
    }
    Ok(normalized)
}

/// Run the configured provider argv with `--contract` and `--out` in
/// `working_dir` (the root project for root providers, or the dependency
/// package root for providers marked `cwd = "dependency"`).
/// Returns a fatal error for execution failure or non-zero exit; stdout/stderr
/// tails are attached for diagnosis.
pub fn run_provider(
    argv: &[String],
    contract: &Path,
    staging: &Path,
    working_dir: &Path,
) -> Result<(), String> {
    let Some((program, args)) = argv.split_first() else {
        return Err("native provider argv must not be empty".to_string());
    };
    let output = Command::new(program)
        .args(args.iter().map(OsString::from))
        .arg("--contract")
        .arg(contract)
        .arg("--out")
        .arg(staging)
        .current_dir(working_dir)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run native provider `{program}`: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let status = output
        .status
        .code()
        .map(|code| code.to_string())
        .unwrap_or_else(|| "terminated by signal".to_string());
    let stderr = tail(&String::from_utf8_lossy(&output.stderr));
    let stdout = tail(&String::from_utf8_lossy(&output.stdout));
    let mut message = format!("native provider `{program}` failed (exit {status})");
    if !stderr.is_empty() {
        message.push_str(&format!("\nstderr:\n{stderr}"));
    }
    if !stdout.is_empty() {
        message.push_str(&format!("\nstdout:\n{stdout}"));
    }
    Err(message)
}

fn tail(text: &str) -> String {
    const LIMIT: usize = 4000;
    if text.len() <= LIMIT {
        return text.trim_end().to_string();
    }
    let mut start = text.len() - LIMIT;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &text[start..])
}

/// Create a fresh staging directory under `parent`, removing a previous one
/// with the same name. The returned path is absolute when `parent` is absolute.
pub fn fresh_staging_dir(parent: &Path, tag: &str) -> Result<PathBuf, String> {
    let safe = tag
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .collect::<String>();
    let dir = parent.join(format!(".lt-native-{safe}-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    }
    std::fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn staging(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lt-native-test-{tag}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn relative_paths() {
        assert_eq!(normalize_relative_path("impl.ts").unwrap(), "impl.ts");
        assert_eq!(
            normalize_relative_path("sub/impl.ts").unwrap(),
            "sub/impl.ts"
        );
        assert!(normalize_relative_path("../escape.ts").is_err());
        assert!(normalize_relative_path("/abs.ts").is_err());
        assert!(normalize_relative_path("a/../b.ts").is_err());
        assert!(normalize_relative_path("./a.ts").is_err());
        assert!(normalize_relative_path("a\\b.ts").is_err());
        assert!(normalize_relative_path("").is_err());
    }

    #[test]
    fn validates_result_and_paths() {
        let dir = staging("result");
        std::fs::write(dir.join("impl.ts"), "export const x = 1;").unwrap();
        let reserved: BTreeSet<String> = ["fs.ts".to_string(), "result.json".to_string()]
            .into_iter()
            .collect();
        let ok = validate_result_json(
            r#"{"protocol_version":1,"files":["impl.ts"],"diagnostics":[{"severity":"warning","code":"W1","message":"hi"}]}"#,
            &dir,
            &reserved,
        )
        .unwrap();
        assert_eq!(ok.files, vec!["impl.ts"]);
        assert!(!ok.has_errors());
        assert_eq!(ok.diagnostics.len(), 1);

        let missing_version = validate_result_json(r#"{"files":[]}"#, &dir, &reserved).unwrap_err();
        assert!(
            missing_version.contains("protocol_version"),
            "{missing_version}"
        );

        let conflicting = validate_result_json(
            r#"{"protocol_version":1,"files":["fs.ts"]}"#,
            &dir,
            &reserved,
        )
        .unwrap_err();
        assert!(conflicting.contains("compiler-owned"), "{conflicting}");

        let missing = validate_result_json(
            r#"{"protocol_version":1,"files":["nope.ts"]}"#,
            &dir,
            &reserved,
        )
        .unwrap_err();
        assert!(missing.contains("missing"), "{missing}");

        let error_diag = validate_result_json(
            r#"{"protocol_version":1,"files":[],"diagnostics":[{"code":"E1","message":"bad"}]}"#,
            &dir,
            &reserved,
        )
        .unwrap();
        assert!(error_diag.has_errors());

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    #[cfg(unix)]
    fn rejects_symlink_escape() {
        let dir = staging("symlink");
        let outside = dir.parent().unwrap().join(format!(
            "lt-native-outside-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&outside, "x").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("link.ts")).unwrap();
        let reserved = BTreeSet::new();
        let error = validate_result_json(
            r#"{"protocol_version":1,"files":["link.ts"]}"#,
            &dir,
            &reserved,
        )
        .unwrap_err();
        assert!(error.contains("regular file"), "{error}");
        let _ = std::fs::remove_file(outside);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/* --- contract JSON ---------------------------------------------------- */

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Contract {
    pub protocol_version: u64,
    pub target: String,
    pub package: ContractPackage,
    pub staging_dir: String,
    pub skeleton_files: Vec<ContractSkeletonFile>,
    pub imports: Vec<ContractImport>,
    pub types: Vec<ContractType>,
    pub functions: Vec<ContractFunction>,
    pub bindings: Vec<ContractBinding>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContractPackage {
    pub name: String,
    pub dependency: String,
    pub dependency_key: Option<String>,
    pub is_root: bool,
    pub output_module: String,
    /// Output directory that owns plugin-owned files, relative to the target
    /// output root and using `/` separators. Plugin files must stay inside it.
    pub output_dir: String,
    /// Compiler-owned module file containing the public wrapper, relative to
    /// the target output root.
    pub module_file: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContractSkeletonFile {
    pub role: String,
    /// Absolute path inside the staging mirror.
    pub path: String,
    /// Path relative to the target output root.
    pub relative: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContractImport {
    pub binding: String,
    pub package: String,
    pub dependency: String,
    pub target_module: String,
    /// Target identifier that the generated wrapper uses to qualify imported
    /// declarations, when the target has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    /// Imported items with their local bindings and per-item re-export flags.
    pub items: Vec<ContractImportItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContractImportItem {
    pub name: String,
    pub binding: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    pub is_export: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContractType {
    pub kind: String,
    pub name: String,
    pub target_name: String,
    pub generics: Vec<String>,
    pub is_export: bool,
    pub is_api: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpanInfo {
    pub file: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContractFunction {
    pub name: String,
    pub impl_name: String,
    pub is_export: bool,
    pub is_api: bool,
    pub is_receiver: bool,
    pub params: Vec<ContractParam>,
    pub ret: ContractTypeRef,
    pub span: SpanInfo,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContractParam {
    pub name: String,
    pub lt_type: String,
    pub target_type: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContractTypeRef {
    pub lt_type: String,
    pub target_type: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContractBinding {
    pub name: String,
    pub impl_name: String,
    pub is_export: bool,
    pub lt_type: String,
    pub target_type: String,
    pub span: SpanInfo,
}

impl Contract {
    pub fn to_json(&self) -> Result<String, String> {
        let mut text = serde_json::to_string_pretty(self)
            .map_err(|error| format!("cannot serialize native contract: {error}"))?;
        text.push('\n');
        Ok(text)
    }
}
