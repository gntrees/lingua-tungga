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
use lt_ir::lower_program;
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
    let out = manifest
        .as_ref()
        .and_then(|manifest| manifest.build.out.clone())
        .unwrap_or_else(|| "out".to_string());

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
        Some(manifest) => {
            let mut dependencies = MapDependencies {
                manifest,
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

    // Emitted module names are package names. The checker rejects duplicate
    // package names, so they are unique within one request.
    let names: Vec<String> = checked
        .program
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();
    let (ir, lower_diagnostics) = lower_program(&checked.program, &checked.types, names);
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
    outputs.insert("c".to_string(), emitted(lt_emit_c::emit_package(&ir)));
    outputs.insert("rs".to_string(), emitted(lt_emit_rs::emit_package(&ir)));

    let mut usage = BTreeMap::new();
    usage.insert("ts".to_string(), emitted(lt_emit_ts::emit_usage(&ir)));
    usage.insert("py".to_string(), emitted(lt_emit_py::emit_usage(&ir)));
    usage.insert("go".to_string(), emitted(lt_emit_go::emit_usage(&ir)));
    // The C emitter returns the library files together with the example; the
    // playground lists the example itself under `usage/`.
    usage.insert(
        "c".to_string(),
        emitted(lt_emit_c::emit_usage(&ir))
            .into_iter()
            .filter(|file| file.path.starts_with("usage/"))
            .collect(),
    );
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
        if dir.as_os_str().is_empty() || dir == Path::new(".") {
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
    manifest: lt_pkg::Manifest,
    /// Directory that owns `lt.toml`; `[dependencies]` paths resolve from it.
    root: PathBuf,
}

impl DependencyResolver for MapDependencies {
    fn project_root(&mut self, _entry: &Path) -> Result<PathBuf, String> {
        Ok(self.root.clone())
    }

    fn resolve(&mut self, from: &Path, key: &str) -> Result<ResolvedDependency, String> {
        let spec = self
            .manifest
            .dependencies
            .get(key)
            .ok_or_else(|| format!("dependency `{key}` is not declared in lt.toml"))?;
        if spec.git.is_some() {
            return Err(format!(
                "dependency `{key}` uses `git`; the playground only resolves `path` dependencies"
            ));
        }
        let Some(path) = &spec.path else {
            return Err(format!("dependency `{key}` needs `path`"));
        };
        let root = normalize(from.join(path));
        Ok(ResolvedDependency {
            key: key.to_string(),
            source: format!("path:{}", root.display()),
            root,
        })
    }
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
                "money :: package {\n  export double :: (n: I64) -> Result<I64, NumError> {\n    n * 2\n  }\n}\n",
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
                    "main :: package {\n  export double :: (n: I64) -> Result<I64, NumError> { n * 2 }\n  doubles :: test { expect.eq(double(2), 4) }\n}\n",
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
                    "main :: package { export f :: () -> I64 { 1 } }\n",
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
                    "main :: package {\n  util :: import from \"util\"\n  export run :: () -> I64 { util.answer() }\n}\n",
                ),
                ("deps/util/util.lt", "util :: package {\n  export answer :: () -> I64 { 42 }\n}\n"),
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
                    "main :: package {\n  util :: import from \"util\"\n  export run :: () -> I64 { util.answer() }\n}\n",
                ),
                ("deps/util/util.lt", "util :: package {\n  export answer :: () -> I64 { 42 }\n}\n"),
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
                    "main :: package {\n  util :: import from \"util\"\n  export run :: () -> I64 { util.answer() }\n}\n",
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
                "broken :: package {\n  export f :: () -> I64 {\n    \"text\"\n  }\n}\n",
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
                    "main :: package {\n  util :: import\n  export run :: () -> I64 { util.answer() }\n}\n",
                ),
                (
                    "_util.lt",
                    "util :: package {\n  export answer :: () -> I64 { 42 }\n}\n",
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
                "main :: package {\n  remote :: import from \"https://example.com/remote.lt\"\n  export run :: () -> I64 { remote.answer() }\n}\n",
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
                "p :: package {\n  export f :: () -> I64 { \"😀\" @ }\n}\n",
            )],
            "main.lt",
        ));
        let diagnostic = response.diagnostics.first().expect("diagnostic");
        // `@` is the 31st char but the 32nd UTF-16 code unit of line 2.
        assert_eq!(
            (diagnostic.line, diagnostic.col, diagnostic.end_col),
            (2, 32, 33)
        );
    }

    #[test]
    fn ranges_a_parse_error_that_never_became_a_module() {
        // No `{`: the diagnostic has no module, but the request still holds the
        // source and the span covers `export` on line 2.
        let response = compile_graph(request(
            &[("main.lt", "p :: package\n  export f :: () -> I64 { 1 }\n")],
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
            (2, 3, 2, 9)
        );
    }

    #[test]
    fn widens_an_empty_range_to_one_column() {
        let response = compile_graph(request(
            &[(
                "main.lt",
                "p :: package {\n  export f :: () -> I64 {\n    map.empty()\n  }\n}\n",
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
                "p :: package {\n  export f :: () -> I64 {\n    \"text\"\n  }\n}\n",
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
                "p :: package {\n  export f :: () -> I64 {\n    <A></B>\n  }\n}\n",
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
}
