//! WebAssembly entry point for the Lingua Tungga compiler.
//!
//! The browser playground sends a source graph as JSON and receives
//! diagnostics, generated TypeScript/Python/Go packages, and runnable
//! target-language usage examples. Nothing in this crate touches the
//! filesystem or the network: modules are resolved from an in-memory
//! [`MapLoader`], an optional virtual `lt.toml` supplies `[build] out` and
//! `path` dependencies, and URL imports are rejected.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use lt_hir::{
    check_entries, check_entries_with_dependencies, normalize, DependencyResolver, FileDiagnostic,
    MapLoader, ModuleId, Program, ResolvedDependency,
};
use serde::{Deserialize, Serialize};

/// One diagnostic, with a 1-based range suitable for editor gutters.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub end_line: u32,
    pub end_col: u32,
    pub message: String,
    pub severity: &'static str,
}

/// One emitted file. `path` is relative to the target package root.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EmittedFile {
    pub path: String,
    pub contents: String,
}

/// The compiler response. `outputs` and `usage` are empty when `ok` is false.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CompileResponse {
    pub ok: bool,
    pub diagnostics: Vec<Diagnostic>,
    /// Generated package per target. Paths are relative to the target root.
    pub outputs: BTreeMap<String, Vec<EmittedFile>>,
    /// Runnable "call it from the target language" example per target,
    /// derived from the package's `test` statements.
    pub usage: BTreeMap<String, Vec<EmittedFile>>,
    /// Resolved `[build] out` from `lt.toml`, without the target segment.
    pub out: String,
}

#[derive(Debug, Deserialize)]
pub struct CompileRequest {
    pub files: BTreeMap<String, String>,
    pub entry: String,
}

/// Compile a source graph and return a JSON [`CompileResponse`].
///
/// `files_json` is a JSON object mapping relative paths to source text. A
/// virtual `lt.toml` at or above the entry is read for `[build] out` and
/// `[dependencies]` (`path` only). Local imports are resolved against the map;
/// `https://` and `git` imports fail with a diagnostic.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn compile(files_json: &str, entry: &str) -> String {
    let files: BTreeMap<String, String> = match serde_json::from_str(files_json) {
        Ok(files) => files,
        Err(error) => return encode_error(format!("invalid files JSON: {error}")),
    };
    let request = CompileRequest {
        files,
        entry: entry.to_string(),
    };
    serde_json::to_string(&compile_graph(request)).unwrap_or_else(|error| {
        format!(
            "{{\"ok\":false,\"diagnostics\":[{{\"file\":\"\",\"line\":1,\"col\":1,\"end_line\":1,\"end_col\":1,\"message\":\"serialization failed: {}\",\"severity\":\"error\"}}],\"outputs\":{{}},\"usage\":{{}},\"out\":\"out\"}}",
            escape_json(&error.to_string())
        )
    })
}

/// The Rust-native entry point, used by tests and by `compile`.
pub fn compile_graph(request: CompileRequest) -> CompileResponse {
    let mut seen_paths: BTreeMap<PathBuf, &str> = BTreeMap::new();
    for key in request.files.keys() {
        let normalized = normalize(PathBuf::from(key));
        if let Some(previous) = seen_paths.insert(normalized.clone(), key.as_str()) {
            return CompileResponse {
                ok: false,
                diagnostics: vec![plain_diagnostic(
                    key.clone(),
                    format!(
                        "files `{previous}` and `{key}` normalize to the same path `{}`",
                        normalized.display()
                    ),
                )],
                outputs: BTreeMap::new(),
                usage: BTreeMap::new(),
                out: "out".to_string(),
            };
        }
    }
    let mut loader = MapLoader::new();
    for (path, source) in &request.files {
        loader.add(path, source);
    }

    let (manifest, manifest_root) = match manifest_for(&request) {
        Ok(found) => found,
        Err((key, message)) => {
            return CompileResponse {
                ok: false,
                diagnostics: vec![plain_diagnostic(key, message)],
                outputs: BTreeMap::new(),
                usage: BTreeMap::new(),
                out: "out".to_string(),
            };
        }
    };
    let out = match manifest
        .as_ref()
        .and_then(|manifest| manifest.build.out.clone())
    {
        Some(out) if manifest_root == Path::new(".") => out,
        Some(out) => manifest_root.join(out).to_string_lossy().replace('\\', "/"),
        None => "out".to_string(),
    };
    let boundary = manifest
        .as_ref()
        .map(|manifest| manifest.api.boundary)
        .unwrap_or(lt_hir::BoundaryMode::Convert);

    // Diagnostics carry loader-normalized paths, but the editor keys files by
    // the request key, and files that fail to parse never become modules, so
    // keep the request's source and key indexed by the normalized path.
    let sources: Sources<'_> = request
        .files
        .iter()
        .map(|(key, source)| {
            (
                normalize(PathBuf::from(key)),
                (key.as_str(), source.as_str()),
            )
        })
        .collect();

    let entry = PathBuf::from(&request.entry);
    let checked = match manifest {
        Some(_) => {
            let files = request
                .files
                .iter()
                .map(|(key, source)| (normalize(PathBuf::from(key)), source.clone()))
                .collect();
            let mut dependencies = MapDependencies {
                files,
                manifests: BTreeMap::new(),
                root: manifest_root,
            };
            check_entries_with_dependencies(&[entry], &mut loader, &mut dependencies)
        }
        None => check_entries(&[entry], &mut loader),
    };
    if !checked.diagnostics.is_empty() {
        return CompileResponse {
            ok: false,
            diagnostics: collect_diagnostics(&checked.diagnostics, &sources),
            outputs: BTreeMap::new(),
            usage: BTreeMap::new(),
            out,
        };
    }

    // Package names are unique per dependency, not per build. Mirror the CLI
    // output layout: external packages live under `_deps/<key>/` so two
    // dependencies (or a dependency and the root project) may share a package
    // name without their emitted files colliding.
    let user_has_value_package = checked
        .program
        .modules
        .iter()
        .any(|module| module.path != Path::new(lt_hir::PRELUDE_PATH) && module.name == "value");
    let prelude_output_name = if user_has_value_package {
        let mut candidate = "lt_core".to_string();
        let mut suffix = 1;
        while checked.program.modules.iter().any(|module| {
            module.path != Path::new(lt_hir::PRELUDE_PATH) && module.name == candidate
        }) {
            candidate = format!("lt_core_{suffix}");
            suffix += 1;
        }
        candidate
    } else {
        "value".to_string()
    };
    let names: Vec<String> = checked
        .program
        .modules
        .iter()
        .map(|module| {
            if module.path == Path::new(lt_hir::PRELUDE_PATH) {
                return prelude_output_name.clone();
            }
            let dependency = &checked.program.dependencies[module.dependency];
            if dependency.is_root {
                return module.name.clone();
            }
            let relative = module
                .path
                .strip_prefix(&dependency.root)
                .map(Path::to_path_buf)
                .unwrap_or_else(|_| PathBuf::from(&module.name));
            format!(
                "_deps/{}/{}",
                dependency.key,
                output_name(&relative, &module.name)
            )
        })
        .collect();
    let (ir, lower_diagnostics) =
        lt_ir::lower_program_with_boundary(&checked.program, &checked.types, names, boundary);
    if !lower_diagnostics.is_empty() {
        return CompileResponse {
            ok: false,
            diagnostics: lower_diagnostics
                .iter()
                .map(|(module, diagnostic)| {
                    diagnostic_for(&checked.program, *module, diagnostic, &sources)
                })
                .collect(),
            outputs: BTreeMap::new(),
            usage: BTreeMap::new(),
            out,
        };
    }

    let mut outputs = BTreeMap::new();
    outputs.insert("ts".to_string(), emitted(lt_emit_ts::emit_package(&ir)));
    outputs.insert("py".to_string(), emitted(lt_emit_py::emit_package(&ir)));
    outputs.insert("go".to_string(), emitted(lt_emit_go::emit_package(&ir)));
    let mut c_outputs = Vec::new();
    let mut c_usage = Vec::new();
    for file in emitted(lt_emit_c::emit_usage_without_tests(&ir)) {
        if file.path.starts_with("usage/") {
            c_usage.push(file);
        } else {
            c_outputs.push(file);
        }
    }
    outputs.insert("c".to_string(), c_outputs);
    outputs.insert("rs".to_string(), emitted(lt_emit_rs::emit_package(&ir)));

    let mut usage = BTreeMap::new();
    usage.insert("ts".to_string(), emitted(lt_emit_ts::emit_usage(&ir)));
    usage.insert("py".to_string(), emitted(lt_emit_py::emit_usage(&ir)));
    usage.insert("go".to_string(), emitted(lt_emit_go::emit_usage(&ir)));
    // The C emitter returns the library files together with the example in
    // one pass; the library half must be the package emitted above so the
    // example compiles against it (helpers registered while rendering tests
    // and usage live in that same package).
    usage.insert("c".to_string(), c_usage);
    usage.insert("rs".to_string(), emitted(lt_emit_rs::emit_usage(&ir)));

    CompileResponse {
        ok: true,
        diagnostics: Vec::new(),
        outputs,
        usage,
        out,
    }
}

/// The playground ships `lt.toml` as another virtual file. Like the CLI, the
/// manifest is looked up from the entry's directory upwards; the virtual file
/// map has no filesystem, so the search stops at the request root.
fn manifest_for(
    request: &CompileRequest,
) -> Result<(Option<lt_pkg::Manifest>, PathBuf), (String, String)> {
    let files: BTreeMap<PathBuf, (&str, &str)> = request
        .files
        .iter()
        .map(|(key, source)| {
            (
                normalize(PathBuf::from(key)),
                (key.as_str(), source.as_str()),
            )
        })
        .collect();
    let entry = normalize(PathBuf::from(&request.entry));
    let mut dir = entry
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    loop {
        let key = normalize(dir.join("lt.toml"));
        if let Some((key, text)) = files.get(&key) {
            return match lt_pkg::Manifest::parse(text) {
                Ok(manifest) => Ok((Some(manifest), dir)),
                Err(message) => Err(((*key).to_string(), message)),
            };
        }
        let parent_component = dir
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir));
        let at_root = dir.parent().is_none();
        if dir.as_os_str().is_empty() || dir == Path::new(".") || parent_component || at_root {
            break;
        }
        dir = dir
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(""));
    }
    Ok((None, PathBuf::from(".")))
}

/// `[dependencies]` resolved against the same in-memory file map as the
/// sources. Git dependencies have no checkout in the browser.
struct MapDependencies {
    /// Normalized virtual files, so the manifest at each package root can be
    /// read without touching the filesystem.
    files: BTreeMap<PathBuf, String>,
    manifests: BTreeMap<PathBuf, lt_pkg::Manifest>,
    /// Directory that owns the root `lt.toml`; project root discovery reports
    /// it to the loader.
    root: PathBuf,
}

impl MapDependencies {
    fn manifest_at(&mut self, from: &Path) -> Result<lt_pkg::Manifest, String> {
        let from = normalize(from.to_path_buf());
        if let Some(manifest) = self.manifests.get(&from) {
            return Ok(manifest.clone());
        }
        let path = normalize(from.join("lt.toml"));
        let Some(text) = self.files.get(&path) else {
            return Err(format!(
                "`{}` has no `lt.toml`; a dependency must declare its own manifest",
                from.display()
            ));
        };
        let manifest = lt_pkg::Manifest::parse(text)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        self.manifests.insert(from, manifest.clone());
        Ok(manifest)
    }
}

impl DependencyResolver for MapDependencies {
    fn project_root(&mut self, _entry: &Path) -> Result<PathBuf, String> {
        Ok(self.root.clone())
    }

    fn resolve(&mut self, from: &Path, key: &str) -> Result<ResolvedDependency, String> {
        let manifest = self.manifest_at(from)?;
        let spec = manifest.dependencies.get(key).ok_or_else(|| {
            format!(
                "dependency `{key}` is not declared in `{}/lt.toml`",
                normalize(from.to_path_buf()).display()
            )
        })?;
        if spec.git.is_some() {
            return Err(format!(
                "dependency `{key}` uses `git`; the playground only resolves `path` dependencies"
            ));
        }
        let Some(path) = &spec.path else {
            return Err(format!("dependency `{key}` needs `path`"));
        };
        let path_ref = Path::new(path);
        if path_ref.is_absolute() || path_ref.has_root() {
            return Err(format!(
                "dependency `{key}` uses an absolute path `{path}`; path dependencies must be relative"
            ));
        }
        let raw_root = spec.root.as_deref().unwrap_or(".");
        if !safe_subdir(raw_root) {
            return Err(format!(
                "dependency `{key}` has root `{raw_root}`; root must stay inside the dependency"
            ));
        }
        let subdir = normalize_subdir(raw_root);
        let base = normalize(from.join(path));
        let root = if subdir == "." {
            base
        } else {
            normalize(base.join(subdir))
        };
        self.manifest_at(&root)?;
        Ok(ResolvedDependency {
            key: key.to_string(),
            source: format!("path:{}", root.display()),
            root,
        })
    }
}

/// Output module name from a path relative to its dependency root. The file
/// stem is free; the package name is the module name.
fn output_name(relative: &Path, package: &str) -> String {
    let directory = relative
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    match directory {
        Some(directory) => format!(
            "{}/{}",
            directory
                .components()
                .map(|component| component.as_os_str().to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join("/"),
            package
        ),
        None => package.to_string(),
    }
}

fn normalize_subdir(value: &str) -> String {
    let mut value = value.trim();
    while let Some(rest) = value.strip_prefix("./") {
        value = rest;
    }
    let value = value.trim_end_matches('/');
    if value.is_empty() {
        ".".to_string()
    } else {
        value.to_string()
    }
}

fn safe_subdir(value: &str) -> bool {
    let path = Path::new(value);
    !path.is_absolute()
        && path.components().all(|component| {
            !matches!(
                component,
                std::path::Component::ParentDir | std::path::Component::RootDir
            )
        })
}

fn plain_diagnostic(file: String, message: String) -> Diagnostic {
    Diagnostic {
        file,
        line: 1,
        col: 1,
        end_line: 1,
        end_col: 1,
        message,
        severity: "error",
    }
}

fn emitted(files: Vec<impl Into<EmittedFile>>) -> Vec<EmittedFile> {
    files.into_iter().map(Into::into).collect()
}

impl From<lt_emit_ts::EmittedFile> for EmittedFile {
    fn from(file: lt_emit_ts::EmittedFile) -> Self {
        Self {
            path: file.path.to_string_lossy().into_owned(),
            contents: file.contents,
        }
    }
}

impl From<lt_emit_py::EmittedFile> for EmittedFile {
    fn from(file: lt_emit_py::EmittedFile) -> Self {
        Self {
            path: file.path.to_string_lossy().into_owned(),
            contents: file.contents,
        }
    }
}

impl From<lt_emit_go::EmittedFile> for EmittedFile {
    fn from(file: lt_emit_go::EmittedFile) -> Self {
        Self {
            path: file.path.to_string_lossy().into_owned(),
            contents: file.contents,
        }
    }
}

impl From<lt_emit_c::EmittedFile> for EmittedFile {
    fn from(file: lt_emit_c::EmittedFile) -> Self {
        Self {
            path: file.path.to_string_lossy().into_owned(),
            contents: file.contents,
        }
    }
}

impl From<lt_emit_rs::EmittedFile> for EmittedFile {
    fn from(file: lt_emit_rs::EmittedFile) -> Self {
        Self {
            path: file.path.to_string_lossy().into_owned(),
            contents: file.contents,
        }
    }
}

/// Request key and source text, keyed by loader-normalized path.
type Sources<'a> = BTreeMap<PathBuf, (&'a str, &'a str)>;

fn collect_diagnostics(diagnostics: &[FileDiagnostic], sources: &Sources<'_>) -> Vec<Diagnostic> {
    diagnostics
        .iter()
        .map(|file| diagnostic_at(&file.path, &file.diagnostic, sources))
        .collect()
}

fn diagnostic_for(
    program: &Program,
    module: ModuleId,
    diagnostic: &lt_syntax::Diagnostic,
    sources: &Sources<'_>,
) -> Diagnostic {
    diagnostic_at(&program.modules[module].path, diagnostic, sources)
}

/// Convert a syntax diagnostic to the 1-based, UTF-16 range editors expect.
///
/// Both ends come from the byte span, not from `Diagnostic.line/col`: a
/// producer can disagree with its own span (the JSX closing-tag diagnostic
/// reports the `</` token's column for a span starting at the tag name).
fn diagnostic_at(
    path: &Path,
    diagnostic: &lt_syntax::Diagnostic,
    sources: &Sources<'_>,
) -> Diagnostic {
    let (file, start, mut end) = match sources.get(path) {
        Some((key, source)) => (
            (*key).to_string(),
            position_at(source, diagnostic.span.start),
            position_at(source, diagnostic.span.end),
        ),
        // The diagnostic is about a file that was never submitted, so there is
        // no source to measure; keep the producer's position.
        None => (
            path.to_string_lossy().into_owned(),
            (diagnostic.line, diagnostic.col),
            (diagnostic.line, diagnostic.col),
        ),
    };
    if end == start {
        // A zero-width span would draw nothing; underline one column.
        end = (start.0, start.1 + 1);
    }
    Diagnostic {
        file,
        line: start.0,
        col: start.1,
        end_line: end.0,
        end_col: end.1,
        message: diagnostic.message.clone(),
        severity: "error",
    }
}

/// 1-based line and UTF-16 column of a byte offset.
fn position_at(source: &str, offset: usize) -> (u32, u32) {
    let mut offset = offset.min(source.len());
    while !source.is_char_boundary(offset) {
        offset -= 1;
    }
    let line_start = source[..offset]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let line = source[..line_start].matches('\n').count() as u32 + 1;
    let col = source[line_start..offset]
        .chars()
        .map(char::len_utf16)
        .sum::<usize>() as u32
        + 1;
    (line, col)
}

fn encode_error(message: String) -> String {
    let response = CompileResponse {
        ok: false,
        diagnostics: vec![Diagnostic {
            file: String::new(),
            line: 1,
            col: 1,
            end_line: 1,
            end_col: 1,
            message,
            severity: "error",
        }],
        outputs: BTreeMap::new(),
        usage: BTreeMap::new(),
        out: "out".to_string(),
    };
    serde_json::to_string(&response).unwrap_or_else(|_| {
        "{\"ok\":false,\"diagnostics\":[],\"outputs\":{},\"usage\":{},\"out\":\"out\"}".to_string()
    })
}

fn escape_json(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn request(files: &[(&str, &str)], entry: &str) -> CompileRequest {
        CompileRequest {
            files: files
                .iter()
                .map(|(path, source)| (path.to_string(), source.to_string()))
                .collect::<HashMap<_, _>>()
                .into_iter()
                .collect(),
            entry: entry.to_string(),
        }
    }

    #[test]
    fn compiles_a_package_to_all_targets() {
        let response = compile_graph(request(
            &[(
                "main.lt",
                "money :: package {\n  double :: (n: I64) -> Result<I64, NumError> {\n    n * 2\n  }\n\n  expose { double }\n}\n",
            )],
            "main.lt",
        ));
        assert!(response.ok, "{:?}", response.diagnostics);
        for target in ["ts", "py", "go", "c", "rs"] {
            let files = response.outputs.get(target).expect(target);
            assert!(!files.is_empty());
            assert!(files
                .iter()
                .any(|file| file.contents.to_lowercase().contains("double")));
        }
        assert!(response.usage.get("c").expect("c usage").is_empty());
        assert!(response.usage.get("rs").expect("rs usage").is_empty());
    }

    #[test]
    fn reads_build_out_and_emits_usage() {
        let response = compile_graph(request(
            &[
                (
                    "main.lt",
                    "main :: package {\n  expect :: use \"std\"\n  double :: (n: I64) -> Result<I64, NumError> { n * 2 }\n  doubles :: test { expect.eq(double(2), 4) }\n\n  expose { double }\n}\n",
                ),
                ("lt.toml", "[build]\nout = \"dist\"\n"),
            ],
            "main.lt",
        ));
        assert!(response.ok, "{:?}", response.diagnostics);
        assert_eq!(response.out, "dist");
        let usage = response.usage.get("ts").expect("ts usage");
        assert!(usage.iter().any(|file| file.path.ends_with(".usage.ts")));
        assert!(usage.iter().any(|file| file.contents.contains("double")));
        let c_usage = response.usage.get("c").expect("c usage");
        assert!(c_usage
            .iter()
            .any(|file| { file.path.starts_with("usage/") && file.contents.contains("int main") }));
        let rs_usage = response.usage.get("rs").expect("rs usage");
        assert!(rs_usage
            .iter()
            .any(|file| file.path.ends_with(".rs") && file.contents.contains("fn main")));
    }

    #[test]
    fn reports_an_invalid_manifest_on_the_manifest_file() {
        let response = compile_graph(request(
            &[
                (
                    "main.lt",
                    "main :: package {\n  f :: () -> I64 { 1 }\n\n  expose { f }\n}\n",
                ),
                ("lt.toml", "[build]\nout = \"../escape\"\n"),
            ],
            "main.lt",
        ));
        assert!(!response.ok);
        assert_eq!(response.diagnostics[0].file, "lt.toml");
        assert!(response.diagnostics[0].message.contains("build.out"));
    }

    #[test]
    fn resolves_a_path_dependency_from_the_file_map() {
        let response = compile_graph(request(
            &[
                (
                    "main.lt",
                    "main :: package {\n  util :: use \"util\"\n  run :: () -> I64 { util.answer() }\n\n  expose { run }\n}\n",
                ),
                ("deps/util/lt.toml", "[dependencies]\n"),
                ("deps/util/util.lt", "util :: package {\n  answer :: () -> I64 { 42 }\n\n  expose { answer }\n}\n"),
                (
                    "lt.toml",
                    "[dependencies]\nutil = { path = \"deps/util\" }\n",
                ),
            ],
            "main.lt",
        ));
        assert!(response.ok, "{:?}", response.diagnostics);
        let ts = response.outputs.get("ts").expect("ts");
        assert!(ts.iter().any(|file| file.contents.contains("answer")));
    }

    #[test]
    fn finds_the_manifest_above_a_nested_entry() {
        let response = compile_graph(request(
            &[
                (
                    "src/main.lt",
                    "main :: package {\n  util :: use \"util\"\n  run :: () -> I64 { util.answer() }\n\n  expose { run }\n}\n",
                ),
                ("deps/util/lt.toml", "[dependencies]\n"),
                ("deps/util/util.lt", "util :: package {\n  answer :: () -> I64 { 42 }\n\n  expose { answer }\n}\n"),
                (
                    "lt.toml",
                    "[build]\nout = \"dist\"\n\n[dependencies]\nutil = { path = \"deps/util\" }\n",
                ),
            ],
            "src/main.lt",
        ));
        assert!(response.ok, "{:?}", response.diagnostics);
        assert_eq!(response.out, "dist");
    }

    #[test]
    fn rejects_a_git_dependency_in_the_playground() {
        let response = compile_graph(request(
            &[
                (
                    "main.lt",
                    "main :: package {\n  util :: use \"util\"\n  run :: () -> I64 { util.answer() }\n\n  expose { run }\n}\n",
                ),
                ("lt.toml", "[dependencies]\nutil = { git = \"https://example.com/util\", version = \"1\" }\n"),
            ],
            "main.lt",
        ));
        assert!(!response.ok);
        assert!(
            response
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("path")),
            "{:?}",
            response.diagnostics
        );
    }

    #[test]
    fn reports_a_type_error_with_a_range() {
        let response = compile_graph(request(
            &[(
                "main.lt",
                "broken :: package {\n  f :: () -> I64 {\n    \"text\"\n  }\n\n  expose { f }\n}\n",
            )],
            "main.lt",
        ));
        assert!(!response.ok);
        let diagnostic = response.diagnostics.first().expect("diagnostic");
        assert!(diagnostic.line >= 2);
        assert!(diagnostic.col >= 1);
        assert!((diagnostic.end_line, diagnostic.end_col) >= (diagnostic.line, diagnostic.col));
    }

    #[test]
    fn resolves_a_local_import() {
        let response = compile_graph(request(
            &[
                (
                    "main.lt",
                    "main :: package {\n  util :: use\n  run :: () -> I64 { util.answer() }\n\n  expose { run }\n}\n",
                ),
                (
                    "_util.lt",
                    "util :: package {\n  answer :: () -> I64 { 42 }\n\n  expose { answer }\n}\n",
                ),
            ],
            "main.lt",
        ));
        assert!(response.ok, "{:?}", response.diagnostics);
        let ts = response.outputs.get("ts").unwrap();
        assert!(ts.iter().any(|file| file.contents.contains("answer")));
    }

    #[test]
    fn rejects_remote_imports() {
        let response = compile_graph(request(
            &[(
                "main.lt",
                "main :: package {\n  remote :: use \"https://example.com/remote.lt\"\n  run :: () -> I64 { remote.answer() }\n\n  expose { run }\n}\n",
            )],
            "main.lt",
        ));
        assert!(!response.ok);
        assert!(!response.diagnostics.is_empty());
    }

    #[test]
    fn counts_columns_in_utf16_code_units() {
        let response = compile_graph(request(
            &[(
                "main.lt",
                "p :: package {\n  f :: () -> I64 { \"😀\" @ }\n\n  expose { f }\n}\n",
            )],
            "main.lt",
        ));
        let diagnostic = response.diagnostics.first().expect("diagnostic");
        // `@` is the 24th char but the 25th UTF-16 code unit of line 2.
        assert_eq!(
            (diagnostic.line, diagnostic.col, diagnostic.end_col),
            (2, 25, 26)
        );
    }

    #[test]
    fn ranges_a_parse_error_that_never_became_a_module() {
        // No `{`: the diagnostic has no module, but the request still holds the
        // source and the span covers `f` on line 2.
        let response = compile_graph(request(
            &[("main.lt", "p :: package\n  f :: () -> I64 { 1 }\n")],
            "main.lt",
        ));
        let diagnostic = response
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.message.contains("to start the package body"))
            .expect("package body diagnostic");
        assert_eq!(
            (
                diagnostic.line,
                diagnostic.col,
                diagnostic.end_line,
                diagnostic.end_col
            ),
            (2, 3, 2, 4)
        );
    }

    #[test]
    fn widens_an_empty_range_to_one_column() {
        let response = compile_graph(request(
            &[(
                "main.lt",
                "p :: package { map :: use \"std\"\n  f :: () -> I64 {\n    map.empty()\n  }\n\n  expose { f }\n}\n",
            )],
            "main.lt",
        ));
        let diagnostic = response
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.message.contains("cannot infer"))
            .expect("type diagnostic");
        assert_eq!(
            (
                diagnostic.line,
                diagnostic.col,
                diagnostic.end_line,
                diagnostic.end_col
            ),
            (3, 5, 3, 6)
        );
    }

    #[test]
    fn keys_diagnostics_by_the_request_key() {
        let response = compile_graph(request(
            &[(
                "./main.lt",
                "p :: package {\n  f :: () -> I64 {\n    \"text\"\n  }\n\n  expose { f }\n}\n",
            )],
            "./main.lt",
        ));
        assert!(!response.ok);
        assert!(!response.diagnostics.is_empty());
        for diagnostic in &response.diagnostics {
            assert_eq!(diagnostic.file, "./main.lt");
        }
    }

    #[test]
    fn starts_a_range_at_the_span_start() {
        // The JSX closing-tag diagnostic reports the `</` column but spans the
        // tag name `B`, so the start must come from the span.
        let response = compile_graph(request(
            &[(
                "main.lt",
                "p :: package {\n  f :: () -> I64 {\n    <A></B>\n  }\n\n  expose { f }\n}\n",
            )],
            "main.lt",
        ));
        let diagnostic = response
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.message.contains("JSX closing tag"))
            .expect("jsx diagnostic");
        assert_eq!(
            (
                diagnostic.line,
                diagnostic.col,
                diagnostic.end_line,
                diagnostic.end_col
            ),
            (3, 10, 3, 11)
        );
    }

    #[test]
    fn c_package_and_usage_come_from_one_emission() {
        let response = compile_graph(request(
            &[(
                "main.lt",
                "main :: package {\n  expect, json { Value } :: use \"std\"\n  uses_json :: test {\n    expect.eq(json.stringify(Value.Int(1)), \"1\")\n  }\n}\n",
            )],
            "main.lt",
        ));
        assert!(response.ok, "{:?}", response.diagnostics);
        let c = response.outputs.get("c").expect("c outputs");
        assert!(
            c.iter().any(|file| file.path == "lt_json.c"),
            "C package is missing the JSON runtime required by the usage example: {:?}",
            c.iter().map(|file| &file.path).collect::<Vec<_>>()
        );
        let api = c
            .iter()
            .find(|file| file.path == "lt_api.h")
            .expect("lt_api.h");
        assert!(
            api.contents.contains("LtJson_stringify"),
            "C package does not declare the helper used by the example"
        );
        let usage = response.usage.get("c").expect("c usage");
        assert!(usage
            .iter()
            .any(|file| file.path.starts_with("usage/") && file.contents.contains("LtJson_")));
    }

    #[test]
    fn applies_the_manifest_boundary_mode() {
        let response = compile_graph(request(
            &[
                (
                    "main.lt",
                    "p :: package {\n  echo :: api (a: Ascii) -> Ascii { a }\n\n  expose { echo }\n}\n",
                ),
                ("lt.toml", "[api]\nboundary = \"trap\"\n"),
            ],
            "main.lt",
        ));
        assert!(response.ok, "{:?}", response.diagnostics);
        let gen = response
            .outputs
            .get("c")
            .expect("c outputs")
            .iter()
            .find(|file| file.path == "lt_gen.c")
            .expect("lt_gen.c");
        assert!(
            gen.contents.contains("lt_validate_ascii("),
            "trap boundary was not applied:\n{}",
            gen.contents
        );
        assert!(
            !gen.contents.contains("lt_ascii_boundary("),
            "convert boundary was emitted despite [api] boundary = \"trap\""
        );
    }

    #[test]
    fn prefixes_dependency_modules_even_when_package_names_repeat() {
        let response = compile_graph(request(
            &[
                (
                    "main.lt",
                    "shared :: package {\n  shared as da :: use \"a\"\n  shared as db :: use \"b\"\n  root_make :: () -> I64 { 1 }\n  a_make :: () -> I64 { da.make() }\n  b_make :: () -> I64 { db.make() }\n\n  expose { a_make, b_make, root_make }\n}\n",
                ),
                ("lda/lt.toml", "[dependencies]\n"),
                (
                    "lda/shared.lt",
                    "shared :: package {\n  make :: () -> I64 { 2 }\n\n  expose { make }\n}\n",
                ),
                ("ldb/lt.toml", "[dependencies]\n"),
                (
                    "ldb/shared.lt",
                    "shared :: package {\n  make :: () -> I64 { 3 }\n\n  expose { make }\n}\n",
                ),
                (
                    "lt.toml",
                    "[dependencies]\na = { path = \"lda\" }\nb = { path = \"ldb\" }\n",
                ),
            ],
            "main.lt",
        ));
        assert!(response.ok, "{:?}", response.diagnostics);
        let ts = response.outputs.get("ts").expect("ts");
        let paths: Vec<&str> = ts
            .iter()
            .map(|file| file.path.as_str())
            .filter(|path| path.ends_with("shared.ts"))
            .collect();
        assert!(paths.contains(&"src/shared.ts"), "{paths:?}");
        assert!(paths.contains(&"src/_deps/a/shared.ts"), "{paths:?}");
        assert!(paths.contains(&"src/_deps/b/shared.ts"), "{paths:?}");
        let mut unique = paths.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(
            unique.len(),
            paths.len(),
            "duplicate output paths: {paths:?}"
        );
        let rs = response
            .outputs
            .get("rs")
            .and_then(|files| files.iter().find(|file| file.path == "src/lib.rs"))
            .expect("rs src/lib.rs");
        assert!(
            rs.contents.contains("pub mod __lt_dep_a_0_shared {"),
            "{}",
            rs.contents
        );
        assert!(
            rs.contents.contains("pub mod __lt_dep_b_0_shared {"),
            "{}",
            rs.contents
        );
        assert_eq!(
            rs.contents.matches("pub mod shared {").count(),
            1,
            "duplicate Rust modules: {}",
            rs.contents
        );
        let c_api = response
            .outputs
            .get("c")
            .and_then(|files| files.iter().find(|file| file.path == "lt_api.h"))
            .expect("c lt_api.h");
        assert!(
            c_api.contents.contains("Lt_____lt__dep__a__0__shared_make"),
            "{}",
            c_api.contents
        );
        assert!(
            c_api.contents.contains("Lt_____lt__dep__b__0__shared_make"),
            "{}",
            c_api.contents
        );
        let c_outputs = response.outputs.get("c").expect("c");
        assert!(
            !c_outputs.iter().any(|file| file.path == "tests.c"),
            "C package must not include tests.c: {:?}",
            c_outputs.iter().map(|file| &file.path).collect::<Vec<_>>()
        );
    }

    #[test]
    fn resolves_transitive_dependencies_from_their_own_manifest() {
        let response = compile_graph(request(
            &[
                (
                    "main.lt",
                    "main :: package {\n  util :: use \"util\"\n  run :: () -> I64 { util.answer() }\n\n  expose { run }\n}\n",
                ),
                (
                    "deps/util/lt.toml",
                    "[dependencies]\nleaf = { path = \"../leaf\" }\n",
                ),
                (
                    "deps/util/util.lt",
                    "util :: package {\n  leaf :: use \"leaf\"\n  answer :: () -> I64 { leaf.value() }\n\n  expose { answer }\n}\n",
                ),
                ("deps/leaf/lt.toml", "[dependencies]\n"),
                (
                    "deps/leaf/leaf.lt",
                    "leaf :: package {\n  value :: () -> I64 { 42 }\n\n  expose { value }\n}\n",
                ),
                (
                    "lt.toml",
                    "[dependencies]\nutil = { path = \"deps/util\" }\n",
                ),
            ],
            "main.lt",
        ));
        assert!(response.ok, "{:?}", response.diagnostics);
        let ts = response.outputs.get("ts").expect("ts");
        assert!(
            ts.iter().any(|file| file.contents.contains("answer")),
            "missing transitive package output"
        );
        assert!(
            ts.iter().any(|file| file.path.contains("_deps/util/leaf")),
            "transitive dependency was not scoped under its key: {:?}",
            ts.iter().map(|file| &file.path).collect::<Vec<_>>()
        );
    }

    #[test]
    fn applies_dependency_root_and_rejects_absolute_paths() {
        let response = compile_graph(request(
            &[
                (
                    "main.lt",
                    "main :: package {\n  util :: use \"util\"\n  run :: () -> I64 { util.answer() }\n\n  expose { run }\n}\n",
                ),
                ("deps/util/pkg/lt.toml", "[dependencies]\n"),
                (
                    "deps/util/pkg/util.lt",
                    "util :: package {\n  answer :: () -> I64 { 42 }\n\n  expose { answer }\n}\n",
                ),
                (
                    "lt.toml",
                    "[dependencies]\nutil = { path = \"deps/util\", root = \"pkg\" }\n",
                ),
            ],
            "main.lt",
        ));
        assert!(response.ok, "{:?}", response.diagnostics);
        let ts = response.outputs.get("ts").expect("ts");
        assert!(
            ts.iter().any(|file| file.path == "src/_deps/util/util.ts"),
            "dependency root was not applied to the output path: {:?}",
            ts.iter().map(|file| &file.path).collect::<Vec<_>>()
        );

        let absolute = compile_graph(request(
            &[
                (
                    "main.lt",
                    "main :: package {\n  util :: use \"util\"\n  run :: () -> I64 { util.answer() }\n\n  expose { run }\n}\n",
                ),
                (
                    "deps/util/util.lt",
                    "util :: package {\n  answer :: () -> I64 { 42 }\n\n  expose { answer }\n}\n",
                ),
                (
                    "lt.toml",
                    "[dependencies]\nutil = { path = \"/abs/util\" }\n",
                ),
            ],
            "main.lt",
        ));
        assert!(!absolute.ok);
        assert!(
            absolute
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("absolute path")),
            "{:?}",
            absolute.diagnostics
        );
    }

    #[test]
    fn joins_build_out_with_the_manifest_root() {
        let response = compile_graph(request(
            &[
                (
                    "sub/main.lt",
                    "main :: package {\n  answer :: () -> I64 { 42 }\n\n  expose { answer }\n}\n",
                ),
                ("sub/lt.toml", "[build]\nout = \"dist\"\n"),
            ],
            "sub/main.lt",
        ));
        assert!(response.ok, "{:?}", response.diagnostics);
        assert_eq!(response.out, "sub/dist");
    }

    #[test]
    fn rejects_a_path_dependency_without_its_own_manifest() {
        let response = compile_graph(request(
            &[
                (
                    "main.lt",
                    "main :: package {\n  util :: use \"util\"\n  run :: () -> I64 { util.answer() }\n\n  expose { run }\n}\n",
                ),
                (
                    "deps/util/util.lt",
                    "util :: package {\n  answer :: () -> I64 { 42 }\n\n  expose { answer }\n}\n",
                ),
                (
                    "lt.toml",
                    "[dependencies]\nutil = { path = \"deps/util\" }\n",
                ),
            ],
            "main.lt",
        ));
        assert!(!response.ok);
        assert!(
            response
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("has no `lt.toml`")),
            "{:?}",
            response.diagnostics
        );
    }

    #[test]
    fn dependency_names_are_injective_against_each_other_and_root_names() {
        let response = compile_graph(request(
            &[
                (
                    "main.lt",
                    "a_shared :: package {\n  shared as left :: use \"a\"\n  shared as right :: use \"a_b\"\n  root :: () -> I64 { 1 }\n  left_make :: () -> I64 { left.make() }\n  right_make :: () -> I64 { right.make() }\n\n  expose { left_make, right_make, root }\n}\n",
                ),
                ("dep_a/lt.toml", "[dependencies]\n"),
                (
                    "dep_a/b/shared.lt",
                    "shared :: package {\n  make :: () -> I64 { 2 }\n\n  expose { make }\n}\n",
                ),
                ("dep_b/lt.toml", "[dependencies]\n"),
                (
                    "dep_b/shared.lt",
                    "shared :: package {\n  make :: () -> I64 { 3 }\n\n  expose { make }\n}\n",
                ),
                (
                    "lt.toml",
                    "[dependencies]\na = { path = \"dep_a\" }\na_b = { path = \"dep_b\" }\n",
                ),
            ],
            "main.lt",
        ));
        assert!(response.ok, "{:?}", response.diagnostics);
        let rs = response
            .outputs
            .get("rs")
            .and_then(|files| files.iter().find(|file| file.path == "src/lib.rs"))
            .expect("rs src/lib.rs");
        for name in [
            "a_shared",
            "__lt_dep_a__b_0_shared",
            "__lt_dep_a_0_b_0_shared",
        ] {
            assert_eq!(
                rs.contents.matches(&format!("pub mod {name} {{")).count(),
                1,
                "missing or duplicate Rust module {name}: {}",
                rs.contents
            );
        }
        let c_api = response
            .outputs
            .get("c")
            .and_then(|files| files.iter().find(|file| file.path == "lt_api.h"))
            .expect("c lt_api.h");
        for symbol in [
            "Lt_a__shared_root",
            "Lt_____lt__dep__a__0__b__0__shared_make",
            "Lt_____lt__dep__a____b__0__shared_make",
        ] {
            assert_eq!(
                c_api.contents.matches(symbol).count(),
                1,
                "missing or duplicate C symbol {symbol}: {}",
                c_api.contents
            );
        }
    }
}
