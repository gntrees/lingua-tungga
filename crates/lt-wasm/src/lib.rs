//! WebAssembly entry point for the Lingua Tungga compiler.
//!
//! The browser playground sends a source graph as JSON and receives
//! diagnostics plus generated TypeScript, Python, and Go modules. Nothing in
//! this crate touches the filesystem or the network: modules are resolved from
//! an in-memory [`MapLoader`], so URL imports are rejected by the loader.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use lt_hir::{check_entries, normalize, FileDiagnostic, MapLoader, ModuleId, Program};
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

/// The compiler response. `outputs` is empty when `ok` is false.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CompileResponse {
    pub ok: bool,
    pub diagnostics: Vec<Diagnostic>,
    pub outputs: BTreeMap<String, Vec<EmittedFile>>,
}

#[derive(Debug, Deserialize)]
pub struct CompileRequest {
    pub files: BTreeMap<String, String>,
    pub entry: String,
}

/// Compile a source graph and return a JSON [`CompileResponse`].
///
/// `files_json` is a JSON object mapping relative paths to source text.
/// `entry` names the file whose packages are the build roots. Local imports
/// are resolved against that map; `https://` imports fail with a diagnostic.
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
            "{{\"ok\":false,\"diagnostics\":[{{\"file\":\"\",\"line\":1,\"col\":1,\"end_line\":1,\"end_col\":1,\"message\":\"serialization failed: {}\",\"severity\":\"error\"}}],\"outputs\":{{}}}}",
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
    let checked = check_entries(&[entry], &mut loader);
    if !checked.diagnostics.is_empty() {
        return CompileResponse {
            ok: false,
            diagnostics: collect_diagnostics(&checked.diagnostics, &sources),
            outputs: BTreeMap::new(),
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
        };
    }

    let mut outputs = BTreeMap::new();
    outputs.insert("ts".to_string(), emitted(lt_emit_ts::emit_package(&ir)));
    outputs.insert("py".to_string(), emitted(lt_emit_py::emit_package(&ir)));
    outputs.insert("go".to_string(), emitted(lt_emit_go::emit_package(&ir)));

    CompileResponse {
        ok: true,
        diagnostics: Vec::new(),
        outputs,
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
    };
    serde_json::to_string(&response)
        .unwrap_or_else(|_| "{\"ok\":false,\"diagnostics\":[],\"outputs\":{}}".to_string())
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
                "package money {\n  export fn double(n: Int) -> Int {\n    n * 2\n  }\n}\n",
            )],
            "main.lt",
        ));
        assert!(response.ok, "{:?}", response.diagnostics);
        for target in ["ts", "py", "go"] {
            let files = response.outputs.get(target).expect(target);
            assert!(!files.is_empty());
            assert!(files
                .iter()
                .any(|file| file.contents.to_lowercase().contains("double")));
        }
    }

    #[test]
    fn reports_a_type_error_with_a_range() {
        let response = compile_graph(request(
            &[(
                "main.lt",
                "package broken {\n  export fn f() -> Int {\n    \"text\"\n  }\n}\n",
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
                    "package main {\n  import util\n  export fn run() -> Int { util.answer() }\n}\n",
                ),
                (
                    "_util.lt",
                    "package util {\n  export fn answer() -> Int { 42 }\n}\n",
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
                "package main {\n  import remote \"https://example.com/remote.lt\"\n  export fn run() -> Int { remote.answer() }\n}\n",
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
                "package p {\n  export fn f() -> Int { \"😀\" @ }\n}\n",
            )],
            "main.lt",
        ));
        let diagnostic = response.diagnostics.first().expect("diagnostic");
        // `@` is the 30th char but the 31st UTF-16 code unit of line 2.
        assert_eq!(
            (diagnostic.line, diagnostic.col, diagnostic.end_col),
            (2, 31, 32)
        );
    }

    #[test]
    fn ranges_a_parse_error_that_never_became_a_module() {
        // No `{`: the diagnostic has no module, but the request still holds the
        // source and the span covers `export` on line 2.
        let response = compile_graph(request(
            &[("main.lt", "package p\n  export fn f() -> Int { 1 }\n")],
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
                "package p {\n  export fn f() -> Int {\n    map.empty()\n  }\n}\n",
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
                "package p {\n  export fn f() -> Int {\n    \"text\"\n  }\n}\n",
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
                "package p {\n  export fn f() -> Int {\n    <A></B>\n  }\n}\n",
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
