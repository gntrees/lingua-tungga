//! LSP server over stdio: diagnostics, hover, go-to-definition, references,
//! completion, signature help, symbols, highlights, formatting, rename and
//! import quick fixes.
//!
//! Imports are resolved through an overlay loader, so buffers the editor has
//! open win over what is on disk. `didChange` is debounced on a worker thread;
//! every other request reads the last completed check.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use lt_hir::{
    check_entries_with_dependencies, normalize, CheckOutput, FsLoader, Program, SourceLoader,
};
use lt_pkg::{Manager, Mode};
use lt_syntax::ast;
use lt_syntax::{format_file_with_comments, parse, tokenize_full, Span};
use serde_json::{json, Value};

/// Serializes every frame written to stdout: the main loop and the debounce
/// worker both publish, and a frame must never interleave with another.
fn write_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

#[derive(Clone, Debug, Default)]
struct LspProfileConfig {
    profiles: Vec<String>,
    config_vars: BTreeMap<String, String>,
}

struct Job {
    path: String,
    docs: HashMap<String, String>,
    generation: u32,
    profile_config: LspProfileConfig,
}

enum Message {
    Job(Job),
    Stop,
}

type Results = Arc<Mutex<HashMap<String, (u32, Arc<CheckOutput>)>>>;

pub fn run(profiles: Vec<String>, config_vars: BTreeMap<String, String>) -> i32 {
    let stdin = std::io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let mut profile_config = LspProfileConfig {
        profiles,
        config_vars,
    };
    // A `Stdout` handle (not a long-lived lock) so the debounce worker can
    // write its diagnostics without deadlocking against the main loop.
    let mut out = std::io::stdout();
    let mut docs: HashMap<String, String> = HashMap::new();
    // One completed check per document: a request must read the analysis of
    // its own `textDocument.uri`, not whichever file finished last.
    let mut analyses: HashMap<String, CheckOutput> = HashMap::new();
    let mut last_path: Option<String> = None;
    let mut generations: HashMap<String, u32> = HashMap::new();
    let results: Results = Arc::new(Mutex::new(HashMap::new()));
    let (sender, receiver) = mpsc::channel::<Message>();
    let worker = {
        let results = Arc::clone(&results);
        thread::spawn(move || worker_loop(receiver, results))
    };

    while let Some(message) = read_message(&mut reader) {
        drain_results(&results, &generations, &mut analyses, &mut last_path);
        let Ok(request) = serde_json::from_slice::<Value>(&message) else {
            continue;
        };
        let method = request
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let id = request.get("id").cloned();
        match method.as_str() {
            "initialize" => {
                profile_config = merge_initialize_options(&request, &profile_config);
                reply(
                    &mut out,
                    id,
                    json!({"capabilities": {
                        "textDocumentSync": 1,
                        "hoverProvider": true,
                        "definitionProvider": true,
                        "documentHighlightProvider": true,
                        "documentFormattingProvider": true,
                        "documentSymbolProvider": true,
                        "referencesProvider": true,
                        "workspaceSymbolProvider": true,
                        "completionProvider": {"triggerCharacters": [".", ":"]},
                        "signatureHelpProvider": {"triggerCharacters": ["(", ","]},
                        "renameProvider": {"prepareProvider": true},
                        "codeActionProvider": {"codeActionKinds": ["quickfix"]},
                        "documentLinkProvider": {}
                    }}),
                );
            }
            "shutdown" => reply(&mut out, id, Value::Null),
            "exit" => break,
            "textDocument/didOpen" | "textDocument/didChange" => {
                let Some((path, text)) = document(&request) else {
                    continue;
                };
                docs.insert(path.clone(), text.clone());
                let generation = {
                    let entry = generations.entry(path.clone()).or_insert(0);
                    *entry += 1;
                    *entry
                };
                if method == "textDocument/didChange" {
                    let _ = sender.send(Message::Job(Job {
                        path: path.clone(),
                        docs: docs.clone(),
                        generation,
                        profile_config: profile_config.clone(),
                    }));
                    continue;
                }
                let output = analyse(&path, &docs, &profile_config);
                for (target, items) in diagnostics(&path, &output, &docs) {
                    notify(
                        &mut out,
                        "textDocument/publishDiagnostics",
                        json!({"uri": target, "diagnostics": items}),
                    );
                }
                last_path = Some(path.clone());
                analyses.insert(path, output);
            }
            "textDocument/hover" => {
                let result = match (request_path(&request), position(&request)) {
                    (Some(path), Some((line, character))) => match analyses.get(&path) {
                        Some(output) => {
                            let text = docs.get(&path).cloned().unwrap_or_default();
                            let offset = offset_at(&text, line, character);
                            match hover(output, &path, offset) {
                                Some(ty) => json!({
                                    "contents": {"kind": "plaintext", "value": ty}
                                }),
                                None => Value::Null,
                            }
                        }
                        None => Value::Null,
                    },
                    _ => Value::Null,
                };
                reply(&mut out, id, result);
            }
            "textDocument/definition" => {
                let result = match (request_path(&request), position(&request)) {
                    (Some(path), Some((line, character))) => match analyses.get(&path) {
                        Some(output) => {
                            let text = docs.get(&path).cloned().unwrap_or_default();
                            let offset = offset_at(&text, line, character);
                            match definition(output, &path, &text, offset) {
                                Some((file, line, col)) => json!({
                                    "uri": uri(&file),
                                    "range": {
                                        "start": {"line": line, "character": col},
                                        "end": {"line": line, "character": col + 1}
                                    }
                                }),
                                None => Value::Null,
                            }
                        }
                        None => Value::Null,
                    },
                    _ => Value::Null,
                };
                reply(&mut out, id, result);
            }
            "textDocument/completion" => {
                let result = match (request_path(&request), position(&request)) {
                    (Some(path), Some((line, character))) => match analyses.get(&path) {
                        Some(output) => {
                            let text = docs.get(&path).cloned().unwrap_or_default();
                            completions(output, &path, &text, offset_at(&text, line, character))
                        }
                        None => Vec::new(),
                    },
                    _ => Vec::new(),
                };
                reply(
                    &mut out,
                    id,
                    json!({"isIncomplete": false, "items": result}),
                );
            }
            "textDocument/signatureHelp" => {
                let result = match (request_path(&request), position(&request)) {
                    (Some(path), Some((line, character))) => match analyses.get(&path) {
                        Some(output) => {
                            let text = docs.get(&path).cloned().unwrap_or_default();
                            signature_help(output, &path, &text, offset_at(&text, line, character))
                        }
                        None => Value::Null,
                    },
                    _ => Value::Null,
                };
                reply(&mut out, id, result);
            }
            "textDocument/references" => {
                let result = match (request_path(&request), position(&request)) {
                    (Some(path), Some((line, character))) => match analyses.get(&path) {
                        Some(output) => {
                            let text = docs.get(&path).cloned().unwrap_or_default();
                            references(output, &path, &text, offset_at(&text, line, character))
                        }
                        None => Vec::new(),
                    },
                    _ => Vec::new(),
                };
                reply(&mut out, id, json!(result));
            }
            "workspace/symbol" => {
                let query = request
                    .get("params")
                    .and_then(|params| params.get("query"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let result = match last_path.as_ref().and_then(|path| analyses.get(path)) {
                    Some(output) => workspace_symbols(output, query),
                    None => analyses
                        .values()
                        .next()
                        .map(|output| workspace_symbols(output, query))
                        .unwrap_or_default(),
                };
                reply(&mut out, id, json!(result));
            }
            "textDocument/documentHighlight" => {
                let result = match (request_path(&request), position(&request)) {
                    (Some(path), Some((line, character))) => match analyses.get(&path) {
                        Some(output) => {
                            let text = docs.get(&path).cloned().unwrap_or_default();
                            let offset = offset_at(&text, line, character);
                            highlights(output, &path, &text, offset)
                        }
                        None => Vec::new(),
                    },
                    _ => Vec::new(),
                };
                reply(&mut out, id, json!(result));
            }
            "textDocument/formatting" => {
                let result = match request_path(&request) {
                    Some(path) => docs
                        .get(&path)
                        .map(|text| formatting_edits(text))
                        .unwrap_or_default(),
                    None => Vec::new(),
                };
                reply(&mut out, id, json!(result));
            }
            "textDocument/documentSymbol" => {
                let result = match request_path(&request) {
                    Some(path) => match analyses.get(&path) {
                        Some(output) => symbols(output, &path),
                        None => Vec::new(),
                    },
                    None => Vec::new(),
                };
                reply(&mut out, id, json!(result));
            }
            "textDocument/prepareRename" => {
                let result = match (request_path(&request), position(&request)) {
                    (Some(path), Some((line, character))) => match analyses.get(&path) {
                        Some(output) => {
                            let text = docs.get(&path).cloned().unwrap_or_default();
                            let offset = offset_at(&text, line, character);
                            match rename_target(output, &path, &text, offset) {
                                Some(target) => json!({
                                    "range": span_range(&text, cursor_span(&text, offset)),
                                    "placeholder": target.name
                                }),
                                None => Value::Null,
                            }
                        }
                        None => Value::Null,
                    },
                    _ => Value::Null,
                };
                reply(&mut out, id, result);
            }
            "textDocument/rename" => {
                let new_name = request
                    .get("params")
                    .and_then(|params| params.get("newName"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let result = match (request_path(&request), position(&request)) {
                    (Some(path), Some((line, character))) => match analyses.get(&path) {
                        Some(output) => {
                            let text = docs.get(&path).cloned().unwrap_or_default();
                            let offset = offset_at(&text, line, character);
                            match rename_target(output, &path, &text, offset) {
                                Some(target) => match rename_edits(output, &target, new_name) {
                                    Ok(edit) => {
                                        reply(&mut out, id, edit);
                                        continue;
                                    }
                                    Err(message) => {
                                        error(&mut out, id, -32602, &message);
                                        continue;
                                    }
                                },
                                None => Value::Null,
                            }
                        }
                        None => Value::Null,
                    },
                    _ => Value::Null,
                };
                reply(&mut out, id, result);
            }
            "textDocument/documentLink" => {
                let result = match request_path(&request) {
                    Some(path) => match analyses.get(&path) {
                        Some(output) => document_links(output, &path),
                        None => Vec::new(),
                    },
                    None => Vec::new(),
                };
                reply(&mut out, id, json!(result));
            }
            "textDocument/codeAction" => {
                let result = match (request_path(&request), position_of(&request)) {
                    (Some(path), Some(_)) => match analyses.get(&path) {
                        Some(output) => {
                            let text = docs.get(&path).cloned().unwrap_or_default();
                            code_actions(output, &path, &text, &request)
                        }
                        None => Vec::new(),
                    },
                    _ => Vec::new(),
                };
                reply(&mut out, id, json!(result));
            }
            _ => {
                if id.is_some() {
                    reply(&mut out, id, Value::Null);
                }
            }
        }
    }
    let _ = sender.send(Message::Stop);
    let _ = worker.join();
    0
}

fn read_message(reader: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            break;
        }
        if let Some(value) = trimmed.strip_prefix("Content-Length:") {
            length = value.trim().parse().ok()?;
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).ok()?;
    Some(body)
}

fn send(out: &mut impl Write, value: Value) {
    let _guard = write_lock().lock().expect("stdout lock");
    let body = serde_json::to_string(&value).unwrap_or_default();
    let _ = write!(out, "Content-Length: {}\r\n\r\n{}", body.len(), body);
    let _ = out.flush();
}

fn reply(out: &mut impl Write, id: Option<Value>, result: Value) {
    send(
        out,
        json!({"jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "result": result}),
    );
}

fn notify(out: &mut impl Write, method: &str, params: Value) {
    send(
        out,
        json!({"jsonrpc": "2.0", "method": method, "params": params}),
    );
}

fn error(out: &mut impl Write, id: Option<Value>, code: i64, message: &str) {
    send(
        out,
        json!({
            "jsonrpc": "2.0",
            "id": id.unwrap_or(Value::Null),
            "error": {"code": code, "message": message}
        }),
    );
}

fn uri(path: &str) -> String {
    if path.starts_with("file://") {
        return path.to_string();
    }
    // A file URI uses forward slashes and an absolute path (`file:///C:/…`),
    // while Windows hands us `C:\…`.
    let mut normalized = path.replace('\\', "/");
    if !normalized.starts_with('/') {
        normalized.insert(0, '/');
    }
    let mut encoded = String::with_capacity(normalized.len());
    for byte in normalized.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                encoded.push(byte as char);
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    format!("file://{encoded}")
}

fn path_of(uri: &str) -> String {
    let decoded = percent_decode(uri.strip_prefix("file://").unwrap_or(uri));
    // `file:///C:/dir` names `C:/dir` on Windows; the leading slash belongs to
    // the URI, not to a rooted POSIX path.
    if cfg!(windows) {
        if let Some(rest) = decoded.strip_prefix('/') {
            let bytes = rest.as_bytes();
            if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
                // Keep native separators so overlay keys match the loader's
                // normalized `Path` display.
                return rest.replace('/', "\\");
            }
        }
    }
    decoded
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) =
                (hex_digit(bytes[index + 1]), hex_digit(bytes[index + 2]))
            {
                out.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn document(request: &Value) -> Option<(String, String)> {
    let params = request.get("params")?;
    let text_document = params.get("textDocument")?;
    let uri = text_document.get("uri")?.as_str()?;
    // LSP puts the buffer in `textDocument.text` for didOpen and in
    // `contentChanges` for didChange (full sync). `params.text` is only what
    // older hand-rolled test clients sent.
    let text = text_document
        .get("text")
        .and_then(Value::as_str)
        .or_else(|| params.get("text").and_then(Value::as_str))
        .or_else(|| params.get("contentChanges")?.get(0)?.get("text")?.as_str())?;
    Some((path_of(uri), text.to_string()))
}

/// The document a request is about, as a filesystem path.
fn request_path(request: &Value) -> Option<String> {
    let uri = request
        .get("params")?
        .get("textDocument")?
        .get("uri")?
        .as_str()?;
    Some(path_of(uri))
}

fn position(request: &Value) -> Option<(u32, u32)> {
    let position = request.get("params")?.get("position")?;
    Some((
        position.get("line")?.as_u64()? as u32,
        position.get("character")?.as_u64()? as u32,
    ))
}

/// `codeAction` carries a range instead of a position.
fn position_of(request: &Value) -> Option<(u32, u32)> {
    if let Some(position) = position(request) {
        return Some(position);
    }
    let start = request.get("params")?.get("range")?.get("start")?;
    Some((
        start.get("line")?.as_u64()? as u32,
        start.get("character")?.as_u64()? as u32,
    ))
}

/// 0-based line and UTF-16 column of a byte offset, as LSP positions use.
fn lsp_position(source: &str, offset: usize) -> (u32, u32) {
    let offset = offset.min(source.len());
    let line_start = source[..offset]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let line = source[..line_start].matches('\n').count() as u32;
    let character = source[line_start..offset]
        .chars()
        .map(char::len_utf16)
        .sum::<usize>() as u32;
    (line, character)
}

/// Loader used for every check: buffers the editor has open win over disk, and
/// imports are read from the filesystem relative to the entry file.
struct Overlay<'a> {
    docs: &'a HashMap<String, String>,
}

impl SourceLoader for Overlay<'_> {
    fn read(&mut self, path: &Path) -> Option<String> {
        self.docs
            .get(&path.display().to_string())
            .cloned()
            .or_else(|| std::fs::read_to_string(path).ok())
    }

    fn list(&mut self, root: &Path) -> Vec<PathBuf> {
        let mut out = FsLoader.list(root);
        for path in self.docs.keys() {
            let path = PathBuf::from(path);
            if path.extension().and_then(|ext| ext.to_str()) == Some("lt")
                && !lt_hir::is_config_lt_path(&path)
                && (root == Path::new(".") || path.starts_with(root))
                && !out.contains(&path)
            {
                out.push(path);
            }
        }
        out.sort();
        out
    }
}

fn merge_initialize_options(request: &Value, current: &LspProfileConfig) -> LspProfileConfig {
    let mut out = current.clone();
    let Some(options) = request
        .get("params")
        .and_then(|params| params.get("initializationOptions"))
    else {
        return out;
    };
    if out.profiles.is_empty() {
        let profile_value = options
            .get("profiles")
            .or_else(|| options.get("profile"))
            .or_else(|| {
                options
                    .get("lt")
                    .and_then(|lt| lt.get("profiles").or_else(|| lt.get("profile")))
            });
        if let Some(value) = profile_value {
            if let Some(text) = value.as_str() {
                out.profiles = text
                    .split(',')
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
                    .collect();
            } else if let Some(items) = value.as_array() {
                out.profiles = items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect();
            }
        }
    }
    let vars_value = options
        .get("configVars")
        .or_else(|| options.get("config_vars"))
        .or_else(|| {
            options
                .get("lt")
                .and_then(|lt| lt.get("configVars").or_else(|| lt.get("config_vars")))
        });
    if let Some(value) = vars_value {
        if let Some(object) = value.as_object() {
            for (key, value) in object {
                if let Some(text) = value.as_str() {
                    out.config_vars
                        .entry(key.clone())
                        .or_insert_with(|| text.to_string());
                }
            }
        } else if let Some(items) = value.as_array() {
            for item in items {
                if let Some(raw) = item.as_str() {
                    if let Some((key, value)) = raw.split_once('=') {
                        if !key.is_empty() {
                            out.config_vars
                                .entry(key.to_string())
                                .or_insert_with(|| value.to_string());
                        }
                    }
                }
            }
        }
    }
    out
}

fn analyse(
    path: &str,
    docs: &HashMap<String, String>,
    profile_config: &LspProfileConfig,
) -> CheckOutput {
    let mut loader = Overlay { docs };
    let root = lsp_project_root(Path::new(path));
    let env = std::env::var("LT_PROFILE").ok();
    let mut manager = Manager::new_with_profile_config(
        &root,
        Mode::Locked,
        &profile_config.profiles,
        env.as_deref(),
        "lsp",
        &profile_config.config_vars,
    );
    let mut output =
        check_entries_with_dependencies(&[PathBuf::from(path)], &mut loader, &mut manager);
    if let Some(error) = manager.load_error {
        output.diagnostics.insert(
            0,
            lt_hir::FileDiagnostic {
                path: normalize(PathBuf::from(path)),
                diagnostic: lt_syntax::Diagnostic::error(error, Span::default(), 1, 1),
            },
        );
    }
    output
}

fn lsp_project_root(entry: &Path) -> PathBuf {
    let mut directory = normalize(
        entry
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(".")),
    );
    let start = directory.clone();
    loop {
        let candidate = if directory == Path::new(".") {
            PathBuf::from("lt.toml")
        } else {
            directory.join("lt.toml")
        };
        if candidate.is_file() {
            return directory;
        }
        if !directory.pop() {
            return start;
        }
    }
}

fn span_range(source: &str, span: Span) -> Value {
    let (start_line, start_character) = lsp_position(source, span.start);
    let (end_line, end_character) = lsp_position(source, span.end);
    json!({
        "start": {"line": start_line, "character": start_character},
        "end": {"line": end_line, "character": end_character}
    })
}

fn diagnostics(
    opened: &str,
    output: &CheckOutput,
    docs: &HashMap<String, String>,
) -> Vec<(String, Vec<Value>)> {
    let mut grouped: HashMap<String, Vec<Value>> = HashMap::new();
    // Always publish for the opened file, even when the list is empty, so that
    // stale squiggles disappear after a fix.
    grouped.insert(uri(opened), Vec::new());
    for file in &output.diagnostics {
        let path = file.path.display().to_string();
        let source = docs.get(&path).map(String::as_str);
        grouped
            .entry(uri(&path))
            .or_default()
            .push(diagnostic_json(source, &file.diagnostic));
    }
    grouped.into_iter().collect()
}

fn diagnostic_json(source: Option<&str>, diagnostic: &lt_syntax::Diagnostic) -> Value {
    let (start, end) = match source {
        Some(text) => {
            let (start_line, start_character) = lsp_position(text, diagnostic.span.start);
            let (end_line, end_character) = lsp_position(text, diagnostic.span.end);
            let start = json!({"line": start_line, "character": start_character});
            let mut end = json!({"line": end_line, "character": end_character});
            if end == start {
                // A zero-width span would draw nothing; underline one column.
                end = json!({"line": start_line, "character": start_character + 1});
            }
            (start, end)
        }
        None => (
            json!({
                "line": diagnostic.line.saturating_sub(1),
                "character": diagnostic.col.saturating_sub(1)
            }),
            json!({
                "line": diagnostic.line.saturating_sub(1),
                "character": diagnostic.col
            }),
        ),
    };
    json!({
        "range": {"start": start, "end": end},
        "severity": 1,
        "source": "lt",
        "message": diagnostic.message
    })
}

fn offset_at(text: &str, line: u32, character: u32) -> usize {
    let mut offset = 0;
    for (index, current) in text.split_inclusive('\n').enumerate() {
        if index as u32 == line {
            let mut units = 0u32;
            for (at, ch) in current.char_indices() {
                if units >= character {
                    return offset + at;
                }
                units += ch.len_utf16() as u32;
            }
            return offset + current.len();
        }
        offset += current.len();
    }
    text.len()
}

/// Every module declared in `path`, in load order.
fn modules_at_path(program: &Program, path: &str) -> Vec<usize> {
    let target = Path::new(path);
    let exact: Vec<usize> = program
        .modules
        .iter()
        .enumerate()
        .filter(|(_, module)| module.path == target)
        .map(|(index, _)| index)
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    // Windows canonicalization can disagree about `C:\` vs `\\?\C:\`, and
    // the URI may use a different case than the loader stored.
    let Ok(canonical) = std::fs::canonicalize(target) else {
        return Vec::new();
    };
    program
        .modules
        .iter()
        .enumerate()
        .filter(|(_, module)| {
            std::fs::canonicalize(&module.path)
                .map(|candidate| candidate == canonical)
                .unwrap_or(false)
        })
        .map(|(index, _)| index)
        .collect()
}

fn module_of(program: &Program, path: &str) -> Option<usize> {
    modules_at_path(program, path).into_iter().next()
}

/// Module whose package block contains `offset`. A file may declare several
/// packages, so the first module with a matching path is not enough for
/// position-based requests.
fn module_at(program: &Program, path: &str, offset: usize) -> Option<usize> {
    let modules = modules_at_path(program, path);
    modules
        .iter()
        .copied()
        .find(|&index| {
            let span = program.modules[index].ast.span;
            span.start <= offset && offset <= span.end
        })
        .or_else(|| modules.first().copied())
}

/// Byte offset just after the last non-name char in `text` (0 if none).
/// Uses ad-hoc char iteration so multi-byte punctuation stays on a valid
/// UTF-8 boundary.
fn qualifier_name_start(text: &str) -> usize {
    text.char_indices()
        .filter(|(_, ch)| !(ch.is_alphanumeric() || *ch == '_'))
        .map(|(index, ch)| index + ch.len_utf8())
        .next_back()
        .unwrap_or(0)
}

fn hover(output: &CheckOutput, path: &str, offset: usize) -> Option<String> {
    let module_id = module_at(&output.program, path, offset)?;
    if let Some((decl_module, decl)) = output.refs.at(module_id, offset) {
        if let Some(alias) = output.program.modules[decl_module]
            .aliases
            .iter()
            .find(|alias| alias.span == decl)
        {
            return Some(format!("type alias `{}`", alias.name));
        }
    }
    let mut best: Option<(usize, String)> = None;
    for (owner, span, ty) in output.types.iter() {
        if owner != module_id || span.start > offset || offset > span.end {
            continue;
        }
        let length = span.end - span.start;
        if best.as_ref().is_none_or(|(current, _)| length < *current) {
            best = Some((length, ty.to_string()));
        }
    }
    if let Some((_, ty)) = best {
        return Some(ty);
    }
    let module = &output.program.modules[module_id];
    let (word, span) = word_span_at(&module.source, offset)?;
    if module.handles.iter().any(|handle| handle.name == word) {
        return Some(format!("handle({word})"));
    }
    let before = module.source[..span.start].trim_end();
    let resolved = if let Some(stripped) = before.strip_suffix('.') {
        let qualifier_start = qualifier_name_start(stripped);
        let qualifier = &stripped[qualifier_start..];
        module
            .imports
            .iter()
            .find(|import| import.binding == qualifier)
            .and_then(|import| {
                visible_handle_name(
                    &output.program,
                    module_id,
                    import.module,
                    &word,
                    &mut std::collections::HashSet::new(),
                )
            })
    } else {
        module.imports.iter().find_map(|import| {
            import.items.iter().find_map(|item| {
                if item.binding != word {
                    return None;
                }
                visible_handle_name(
                    &output.program,
                    module_id,
                    import.module,
                    &item.name,
                    &mut std::collections::HashSet::new(),
                )
            })
        })
    };
    resolved.map(|name| format!("handle({name})"))
}

fn visible_handle_name(
    program: &lt_hir::Program,
    viewer: usize,
    module: usize,
    name: &str,
    seen: &mut std::collections::HashSet<usize>,
) -> Option<String> {
    if !seen.insert(module) {
        return None;
    }
    let module_info = &program.modules[module];
    if module_info
        .handles
        .iter()
        .any(|handle| handle.name == name && lt_hir::visible_to(program, module, name, viewer))
    {
        return Some(name.to_string());
    }
    for import in &module_info.imports {
        for item in &import.items {
            if item.is_export
                && item.binding == name
                && lt_hir::visible_to(program, module, name, viewer)
            {
                if let Some(found) =
                    visible_handle_name(program, viewer, import.module, &item.name, seen)
                {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn word_at(text: &str, offset: usize) -> Option<String> {
    let bytes = text.as_bytes();
    let mut start = offset.min(bytes.len());
    while start > 0 && is_word(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = offset.min(bytes.len());
    while end < bytes.len() && is_word(bytes[end]) {
        end += 1;
    }
    (start < end).then(|| text[start..end].to_string())
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn definition(
    output: &CheckOutput,
    path: &str,
    text: &str,
    offset: usize,
) -> Option<(String, u32, u32)> {
    let (decl_module, decl) = declaration_at(output, path, text, offset)?;
    let module = &output.program.modules[decl_module];
    let name_span = declaration_name_span(output, decl_module, decl);
    let (line, character) = lsp_position(&module.source, name_span.start);
    Some((module.path.display().to_string(), line, character))
}

fn highlights(output: &CheckOutput, path: &str, text: &str, offset: usize) -> Vec<Value> {
    let module_id = module_at(&output.program, path, offset)
        .or_else(|| output.program.modules.iter().position(|m| m.source == text));
    let Some(module_id) = module_id else {
        return Vec::new();
    };
    let module = &output.program.modules[module_id];
    let declaration = output.refs.at(module_id, offset).or_else(|| {
        let (word, span) = word_span_at(&module.source, offset)?;
        let found = fallback_declaration(&output.program, module_id, &module.source, span, &word)?;
        if found.0 != module_id {
            return None;
        }
        let name_span = declaration_name_span(output, found.0, found.1);
        (name_span.start <= span.start && span.end <= name_span.end).then_some(found)
    });
    let mut spans = match declaration {
        Some((decl_module, decl)) => {
            let name_span = declaration_name_span(output, decl_module, decl);
            output
                .refs
                .occurrences(module_id, (decl_module, decl))
                .into_iter()
                .map(|span| {
                    if decl_module == module_id && span == decl {
                        name_span
                    } else {
                        span
                    }
                })
                .collect()
        }
        None => Vec::new(),
    };
    if spans.is_empty() {
        // Fallback for positions the checker did not record (for example a
        // parameter use inside a construct that is not type checked). Stay
        // inside the enclosing function so same-named locals do not leak.
        if let Some(word) = word_at(&module.source, offset) {
            if let Some(function) = module
                .functions
                .iter()
                .find(|function| function.span.start <= offset && offset <= function.span.end)
            {
                spans = word_spans(&module.source, function.span, &word);
            }
        }
    }
    spans
        .into_iter()
        .map(|span| json!({"range": span_range(&module.source, span), "kind": 1}))
        .collect()
}

/// Byte spans of `word` inside `region`, on identifier boundaries.
fn word_spans(source: &str, region: Span, word: &str) -> Vec<Span> {
    let Some(text) = source.get(region.start..region.end) else {
        return Vec::new();
    };
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(index) = text[from..].find(word) {
        let start = from + index;
        let end = start + word.len();
        let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '_');
        if boundary(text[..start].chars().next_back()) && boundary(text[end..].chars().next()) {
            spans.push(Span::new(region.start + start, region.start + end));
        }
        from = end;
    }
    spans
}

fn formatting_edits(text: &str) -> Vec<Value> {
    let lexed = tokenize_full(text);
    if !lexed.errors.is_empty() {
        return Vec::new();
    }
    let parsed = parse(text);
    if !parsed.diagnostics.is_empty() {
        return Vec::new();
    }
    let Ok(formatted) = format_file_with_comments(&parsed.file, text, &lexed.comments) else {
        return Vec::new();
    };
    if formatted == text {
        return Vec::new();
    }
    let (end_line, end_character) = lsp_position(text, text.len());
    vec![json!({
        "range": {
            "start": {"line": 0, "character": 0},
            "end": {"line": end_line, "character": end_character}
        },
        "newText": formatted
    })]
}

fn symbols(output: &CheckOutput, path: &str) -> Vec<Value> {
    // A file may declare several packages, so every module at `path` must
    // contribute its symbols.
    let mut entries: Vec<(usize, String, u32, Span)> = Vec::new();
    for module_id in modules_at_path(&output.program, path) {
        let module = &output.program.modules[module_id];
        for strukt in &module.structs {
            entries.push((module_id, strukt.name.clone(), 23, strukt.span));
        }
        for handle in &module.handles {
            entries.push((module_id, handle.name.clone(), 5, handle.span));
        }
        for enumeration in &module.enums {
            entries.push((module_id, enumeration.name.clone(), 10, enumeration.span));
        }
        for function in &module.functions {
            entries.push((module_id, function.name.clone(), 12, function.span));
        }
        for binding in &module.bindings {
            entries.push((module_id, binding.name.clone(), 13, binding.span));
        }
        for alias in &module.aliases {
            entries.push((module_id, alias.name.clone(), 5, alias.span));
        }
        for test in &module.tests {
            entries.push((module_id, test.title.clone(), 12, test.span));
        }
    }
    entries.sort_by_key(|(_, _, _, span)| span.start);
    entries
        .into_iter()
        .map(|(module_id, name, kind, span)| {
            let module = &output.program.modules[module_id];
            let range = span_range(&module.source, span);
            json!({
                "name": name,
                "kind": kind,
                "range": range,
                "selectionRange": range
            })
        })
        .collect()
}

fn declaration_at(
    output: &CheckOutput,
    path: &str,
    text: &str,
    offset: usize,
) -> Option<(usize, Span)> {
    let module_id = module_at(&output.program, path, offset)
        .or_else(|| output.program.modules.iter().position(|m| m.source == text))?;
    if let Some(found) = output.refs.at(module_id, offset) {
        return Some(found);
    }
    let (word, span) = word_span_at(text, offset)?;
    fallback_declaration(&output.program, module_id, text, span, &word)
}

fn local_declaration(module: &lt_hir::Module, word: &str) -> Option<Span> {
    module
        .structs
        .iter()
        .map(|d| (&d.name, d.span))
        .chain(module.enums.iter().map(|d| (&d.name, d.span)))
        .chain(module.handles.iter().map(|d| (&d.name, d.span)))
        .chain(module.functions.iter().map(|d| (&d.name, d.span)))
        .chain(module.bindings.iter().map(|d| (&d.name, d.span)))
        .chain(module.aliases.iter().map(|d| (&d.name, d.span)))
        .find(|(name, _)| *name == word)
        .map(|(_, span)| span)
}

/// An exported declaration reachable from `module_id`, following re-exports.
fn public_declaration(
    program: &lt_hir::Program,
    viewer: usize,
    module_id: usize,
    word: &str,
    seen: &mut HashSet<usize>,
) -> Option<(usize, Span)> {
    if !seen.insert(module_id) {
        return None;
    }
    let module = &program.modules[module_id];
    let visible = |name: &str| lt_hir::visible_to(program, module_id, name, viewer);
    let found = module
        .structs
        .iter()
        .filter(|d| d.is_export && visible(&d.name))
        .map(|d| (&d.name, d.span))
        .chain(
            module
                .enums
                .iter()
                .filter(|d| d.is_export && visible(&d.name))
                .map(|d| (&d.name, d.span)),
        )
        .chain(
            module
                .handles
                .iter()
                .filter(|d| d.is_export && visible(&d.name))
                .map(|d| (&d.name, d.span)),
        )
        .chain(
            module
                .functions
                .iter()
                .filter(|d| d.is_export && visible(&d.name))
                .map(|d| (&d.name, d.span)),
        )
        .chain(
            module
                .bindings
                .iter()
                .filter(|d| d.is_export && visible(&d.name))
                .map(|d| (&d.name, d.span)),
        )
        .chain(
            module
                .aliases
                .iter()
                .filter(|d| d.is_export && visible(&d.name))
                .map(|d| (&d.name, d.span)),
        )
        .find(|(name, _)| *name == word)
        .map(|(_, span)| span);
    if let Some(span) = found {
        return Some((module_id, span));
    }
    for import in &module.imports {
        for item in &import.items {
            if item.is_export && item.binding == word && visible(word) {
                if let Some(found) =
                    public_declaration(program, viewer, import.module, &item.name, seen)
                {
                    return Some(found);
                }
            }
        }
    }
    None
}

/// Cursor qualifier immediately before `.word`, if any.
fn qualifier_before(text: &str, word_start: usize) -> Option<(usize, usize)> {
    let before = text.get(..word_start)?.trim_end();
    let without_dot = before.strip_suffix('.')?.trim_end();
    let start = qualifier_name_start(without_dot);
    (start < without_dot.len()).then_some((start, without_dot.len()))
}

fn fallback_declaration(
    program: &lt_hir::Program,
    module_id: usize,
    text: &str,
    word_span: Span,
    word: &str,
) -> Option<(usize, Span)> {
    let module = &program.modules[module_id];
    if let Some(span) = local_declaration(module, word) {
        return Some((module_id, span));
    }
    if let Some((start, end)) = qualifier_before(text, word_span.start) {
        let qualifier = &text[start..end];
        if let Some(import) = module
            .imports
            .iter()
            .find(|import| import.binding == qualifier)
        {
            if let Some(found) =
                public_declaration(program, module_id, import.module, word, &mut HashSet::new())
            {
                return Some(found);
            }
        }
    }
    for import in &module.imports {
        for item in &import.items {
            if item.binding == word {
                if let Some(found) = public_declaration(
                    program,
                    module_id,
                    import.module,
                    &item.name,
                    &mut HashSet::new(),
                ) {
                    return Some(found);
                }
            }
        }
    }
    if let Some(prelude) = program.prelude() {
        if let Some(found) =
            public_declaration(program, module_id, prelude, word, &mut HashSet::new())
        {
            return Some(found);
        }
    }
    None
}

fn item(label: &str, kind: u32, detail: Option<String>) -> Value {
    let mut value = json!({"label": label, "kind": kind});
    if let Some(detail) = detail {
        value["detail"] = json!(detail);
    }
    value
}

fn member_prefix(text: &str, offset: usize) -> Option<(String, String)> {
    let before = text.get(..offset)?.trim_end();
    let owner = before.strip_suffix('.')?;
    let start = qualifier_name_start(owner);
    let name = owner[start..].to_string();
    (!name.is_empty()).then_some((name, owner[..start].to_string()))
}

fn completions(output: &CheckOutput, path: &str, text: &str, offset: usize) -> Vec<Value> {
    let Some(module_id) = module_at(&output.program, path, offset)
        .or_else(|| output.program.modules.iter().position(|m| m.source == text))
    else {
        return Vec::new();
    };
    let module = &output.program.modules[module_id];
    let mut items = Vec::new();

    // `Enum.` offers its variants and nothing else.
    if let Some((owner, _)) = member_prefix(text, offset) {
        if let Some(decl) = module.enums.iter().find(|decl| decl.name == owner) {
            return decl
                .variants
                .iter()
                .map(|variant| item(&variant.name, 20, None))
                .collect();
        }
        let namespace_members: Option<&[&str]> = match owner.as_str() {
            "utf8" => Some(&[
                "len",
                "trim",
                "trim_indent",
                "lower",
                "upper",
                "split",
                "starts_with",
                "ends_with",
                "contains",
                "replace",
                "slice",
                "chars",
                "parse_int",
                "parse_decimal",
                "to_ascii",
                "to_utf8",
                "to_utf16",
                "to_utf32",
                "to_bytes_le",
                "to_bytes_be",
            ]),
            "bytes" => Some(&[
                "empty",
                "from_utf8",
                "from_ascii",
                "from_utf16_le",
                "from_utf16_be",
                "from_utf32_le",
                "from_utf32_be",
                "to_utf8",
                "to_ascii",
                "to_utf16_le",
                "to_utf16_be",
                "to_utf32_le",
                "to_utf32_be",
                "len",
                "get",
                "slice",
                "concat",
            ]),
            _ => None,
        };
        if let Some(members) = namespace_members {
            return members.iter().map(|name| item(name, 3, None)).collect();
        }
    }

    for keyword in [
        "package", "expose", "use", "as", "api", "abi", "struct", "enum", "test", "if", "else",
        "for", "in", "while", "match", "return", "break", "continue", "true", "false", "None",
        "Some", "Ok", "Err",
    ] {
        items.push(item(keyword, 14, None));
    }
    for builtin_type in [
        "Bool",
        "Decimal",
        "JsonNumber",
        "Ascii",
        "Utf8",
        "Utf16",
        "Utf32",
        "Bytes",
        "U8",
        "U16",
        "U32",
        "U64",
        "U128",
        "I8",
        "I16",
        "I32",
        "I64",
        "I128",
    ] {
        items.push(item(builtin_type, 7, None));
    }
    for pseudo in [
        "utf8", "bytes", "list", "map", "dict", "set", "array", "option", "result", "display",
        "json", "expect", "ord", "eq", "int", "decimal",
    ] {
        items.push(item(pseudo, 9, None));
    }
    for function in &module.functions {
        items.push(item(
            &function.name,
            3,
            Some(format!("{} -> {}", signature_label(function), function.ret)),
        ));
    }
    for strukt in &module.structs {
        items.push(item(&strukt.name, 22, None));
    }
    for alias in &module.aliases {
        items.push(item(&alias.name, 5, None));
    }
    for handle in &module.handles {
        items.push(item(&handle.name, 7, None));
    }
    for enumeration in &module.enums {
        items.push(item(&enumeration.name, 13, None));
    }
    for binding in &module.bindings {
        items.push(item(&binding.name, 6, Some(binding.ty.to_string())));
    }

    if let Some(function) = module
        .functions
        .iter()
        .find(|function| function.span.start <= offset && offset <= function.span.end)
    {
        for (name, ty, _) in &function.params {
            items.push(item(name, 6, Some(ty.to_string())));
        }
        if let ast::PackageItem::Fn(decl) = &module.ast.items[function.ast_index] {
            if let Some(body) = &decl.body {
                for statement in &body.stmts {
                    if statement.span().start >= offset {
                        continue;
                    }
                    match statement {
                        ast::Stmt::Let { name, .. } => items.push(item(name, 6, None)),
                        ast::Stmt::For { var, .. } => items.push(item(var, 6, None)),
                        _ => {}
                    }
                }
            }
        }
    }
    items
}

fn signature_label(function: &lt_hir::FnInfo) -> String {
    let params: Vec<String> = function
        .params
        .iter()
        .map(|(name, ty, _)| format!("{name}: {ty}"))
        .collect();
    format!("{} :: ({})", function.name, params.join(", "))
}

fn signature_help(output: &CheckOutput, path: &str, text: &str, offset: usize) -> Value {
    let Some((callee_start, open)) = enclosing_call(text, offset) else {
        return Value::Null;
    };
    let Some((decl_module, decl_span)) = declaration_at(output, path, text, callee_start) else {
        return Value::Null;
    };
    let Some(function) = output.program.modules[decl_module]
        .functions
        .iter()
        .find(|function| function.span == decl_span)
    else {
        return Value::Null;
    };
    let mut active = 0u32;
    let mut depth = 0i32;
    for byte in text[open + 1..offset.min(text.len())].bytes() {
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => active += 1,
            _ => {}
        }
    }
    let parameters: Vec<Value> = function
        .params
        .iter()
        .map(|(name, ty, _)| json!({"label": format!("{name}: {ty}")}))
        .collect();
    json!({
        "signatures": [{
            "label": format!("{} -> {}", signature_label(function), function.ret),
            "parameters": parameters
        }],
        "activeParameter": active.min(function.params.len().saturating_sub(1) as u32)
    })
}

/// Byte offsets of the callee name and the unmatched `(` around `offset`.
fn enclosing_call(text: &str, offset: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut index = offset.min(bytes.len());
    let open = loop {
        if index == 0 {
            return None;
        }
        index -= 1;
        match bytes[index] {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' => {
                if depth == 0 {
                    if bytes[index] == b'(' {
                        break index;
                    }
                    return None;
                }
                depth -= 1;
            }
            _ => {}
        }
    };
    let mut end = open;
    while end > 0 && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
        start -= 1;
    }
    (start < end).then_some((start, open))
}

fn references(output: &CheckOutput, path: &str, text: &str, offset: usize) -> Vec<Value> {
    let Some(declaration) = declaration_at(output, path, text, offset) else {
        return Vec::new();
    };
    let name_span = declaration_name_span(output, declaration.0, declaration.1);
    output
        .refs
        .references(declaration)
        .into_iter()
        .map(|(module_id, span)| {
            let module = &output.program.modules[module_id];
            let replaced = if module_id == declaration.0 && span == declaration.1 {
                name_span
            } else {
                span
            };
            json!({
                "uri": uri(&module.path.display().to_string()),
                "range": span_range(&module.source, replaced)
            })
        })
        .collect()
}

fn workspace_symbols(output: &CheckOutput, query: &str) -> Vec<Value> {
    let needle = query.to_lowercase();
    let mut found = Vec::new();
    for module in &output.program.modules {
        let mut push = |name: &str, kind: u32, span: Span| {
            if needle.is_empty() || name.to_lowercase().contains(&needle) {
                found.push(json!({
                    "name": name,
                    "kind": kind,
                    "location": {
                        "uri": uri(&module.path.display().to_string()),
                        "range": span_range(&module.source, span)
                    }
                }));
            }
        };
        for strukt in &module.structs {
            push(&strukt.name, 22, strukt.span);
        }
        for handle in &module.handles {
            push(&handle.name, 5, handle.span);
        }
        for enumeration in &module.enums {
            push(&enumeration.name, 13, enumeration.span);
        }
        for function in &module.functions {
            push(&function.name, 3, function.span);
        }
        for binding in &module.bindings {
            push(&binding.name, 6, binding.span);
        }
        for alias in &module.aliases {
            push(&alias.name, 5, alias.span);
        }
    }
    found
}

// ------------------------------------------------------------------ rename

#[derive(Clone, Copy, PartialEq, Eq)]
enum NameRule {
    PascalCase,
    TypeAlias,
    SnakeCase,
    UpperSnakeCase,
    LowercaseSnake,
}

struct RenameTarget {
    module: usize,
    /// Declaration identity used by the checker's reference table.
    decl: Span,
    name: String,
    /// The identifier itself, which is narrower than `decl` for package items.
    name_span: Span,
    name_rule: NameRule,
    /// Set when the rename is driven by spans instead of the reference table
    /// (import aliases, whose qualifier uses the checker does not record).
    explicit: Option<Vec<Span>>,
}

fn word_span_at(text: &str, offset: usize) -> Option<(String, Span)> {
    let bytes = text.as_bytes();
    let mut start = offset.min(bytes.len());
    while start > 0 && is_word(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = offset.min(bytes.len());
    while end < bytes.len() && is_word(bytes[end]) {
        end += 1;
    }
    (start < end).then(|| (text[start..end].to_string(), Span::new(start, end)))
}

fn cursor_span(text: &str, offset: usize) -> Span {
    word_span_at(text, offset)
        .map(|(_, span)| span)
        .unwrap_or(Span::new(offset, offset))
}

fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// `from`, `import`, and `export` are ordinary identifiers and `in`/`as` are
/// soft/contextual: the compiler accepts them as names in the right positions,
/// so rename must not reject them as hard keywords. `test` and `handle` are
/// contextual after `::`; the freed keywords (`let`, `fn`, `mut`, `class`,
/// `pub`, `static`, `self`) are ordinary identifiers.
fn is_hard_keyword(name: &str) -> bool {
    matches!(
        name,
        "package"
            | "expose"
            | "use"
            | "api"
            | "abi"
            | "struct"
            | "enum"
            | "test"
            | "return"
            | "break"
            | "continue"
            | "if"
            | "else"
            | "for"
            | "while"
            | "match"
            | "true"
            | "false"
            | "None"
            | "_"
    )
}

fn is_pascal_case(name: &str) -> bool {
    matches!(name.chars().next(), Some(first) if first.is_ascii_uppercase())
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn is_type_alias_name(name: &str) -> bool {
    is_pascal_case(name) && name.chars().any(|ch| ch.is_ascii_lowercase())
}

fn is_snake_case(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

fn is_upper_snake_case(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_uppercase() => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_')
}

fn is_lowercase_snake(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

/// Name and name span of a declaration span. Local bindings are stored as the
/// identifier itself; package items store the whole item.
fn decl_name(
    output: &CheckOutput,
    module_id: usize,
    decl: Span,
) -> Option<(String, Span, NameRule)> {
    let module = output.program.modules.get(module_id)?;
    let mut found: Option<(String, NameRule)> = None;
    if let Some(declaration) = module.structs.iter().find(|item| item.span == decl) {
        found = Some((declaration.name.clone(), NameRule::PascalCase));
    } else if let Some(declaration) = module.enums.iter().find(|item| item.span == decl) {
        found = Some((declaration.name.clone(), NameRule::PascalCase));
    } else if let Some(declaration) = module.handles.iter().find(|item| item.span == decl) {
        found = Some((declaration.name.clone(), NameRule::PascalCase));
    } else if let Some(declaration) = module.functions.iter().find(|item| item.span == decl) {
        found = Some((declaration.name.clone(), NameRule::SnakeCase));
    } else if let Some(declaration) = module.bindings.iter().find(|item| item.span == decl) {
        found = Some((declaration.name.clone(), NameRule::UpperSnakeCase));
    } else if let Some(declaration) = module.aliases.iter().find(|item| item.span == decl) {
        found = Some((declaration.name.clone(), NameRule::TypeAlias));
    } else {
        for strukt in &module.structs {
            if let Some(field) = strukt.fields.iter().find(|item| item.span == decl) {
                found = Some((field.name.clone(), NameRule::SnakeCase));
                break;
            }
        }
        if found.is_none() {
            for enumeration in &module.enums {
                if let Some(variant) = enumeration.variants.iter().find(|item| item.span == decl) {
                    found = Some((variant.name.clone(), NameRule::PascalCase));
                    break;
                }
            }
        }
    }
    if found.is_none() {
        // A local binding is stored as the identifier span itself.
        if let Some(text) = module.source.get(decl.start..decl.end) {
            if is_identifier(text) {
                found = Some((text.to_string(), NameRule::SnakeCase));
            }
        }
    }
    let (name, rule) = found?;
    let name_span = word_spans(&module.source, decl, &name)
        .into_iter()
        .next()
        .unwrap_or(decl);
    Some((name, name_span, rule))
}

/// The identifier span of a declaration: package items store the whole item,
/// so highlights and references must point at the name, not the body.
fn declaration_name_span(output: &CheckOutput, module_id: usize, decl: Span) -> Span {
    decl_name(output, module_id, decl)
        .map(|(_, name_span, _)| name_span)
        .unwrap_or(decl)
}

/// Span of the imported source name inside an `ImportItemInfo` span. Import v5
/// writes `source as alias` (and optional `export` prefix), so the source name
/// is the first word inside the item span.
fn import_item_source_span(source: &str, span: Span, name: &str) -> Option<Span> {
    let text = source.get(span.start..span.end)?;
    let mut from = 0;
    while let Some(index) = text[from..].find(name) {
        let start = from + index;
        let end = start + name.len();
        let before = text[..start].chars().next_back();
        let after = text[end..].chars().next();
        let boundary = |c: Option<char>| c.is_none_or(|ch| !ch.is_alphanumeric() && ch != '_');
        if boundary(before) && boundary(after) {
            return Some(Span::new(span.start + start, span.start + end));
        }
        from = end;
    }
    None
}

fn rename_target(
    output: &CheckOutput,
    path: &str,
    text: &str,
    offset: usize,
) -> Option<RenameTarget> {
    let (word, cursor) = word_span_at(text, offset)?;
    if is_hard_keyword(&word) {
        return None;
    }
    let module_id = module_at(&output.program, path, offset)
        .or_else(|| output.program.modules.iter().position(|m| m.source == text))?;

    if let Some((decl_module, decl)) = output.refs.at(module_id, offset) {
        let (name, name_span, name_rule) = decl_name(output, decl_module, decl)?;
        // A different word means this position is an import alias or a field,
        // which refers to the declaration but is not the same name.
        if name != word {
            return None;
        }
        return Some(RenameTarget {
            module: decl_module,
            decl,
            name,
            name_span,
            name_rule,
            explicit: None,
        });
    }

    // Cursor on the source name of an aliased import item (`Price as P`).
    // Resolve it to the declaring package, then rename_edits also updates the
    // import source token.
    {
        let module = &output.program.modules[module_id];
        for import in &module.imports {
            for item in &import.items {
                if item.alias.is_none() || item.name != word {
                    continue;
                }
                let Some(item_span) =
                    import_item_source_span(&module.source, item.span, &item.name)
                else {
                    continue;
                };
                if !(item_span.start <= cursor.start && cursor.end <= item_span.end) {
                    continue;
                }
                if let Some((decl_module, decl)) = public_declaration(
                    &output.program,
                    module_id,
                    import.module,
                    &item.name,
                    &mut HashSet::new(),
                ) {
                    if let Some((name, name_span, name_rule)) = decl_name(output, decl_module, decl)
                    {
                        if name == word {
                            return Some(RenameTarget {
                                module: decl_module,
                                decl,
                                name,
                                name_span,
                                name_rule,
                                explicit: None,
                            });
                        }
                    }
                }
            }
        }
    }

    // Only a cursor on the alias itself or on a qualifier use may rename it;
    // otherwise a shadowing local with the same name would be rewritten.
    if let Some(target) = import_alias_target(output, module_id, &word, cursor) {
        return Some(target);
    }

    let module = &output.program.modules[module_id];
    let items = module
        .structs
        .iter()
        .map(|item| (&item.name, item.span, NameRule::PascalCase))
        .chain(
            module
                .enums
                .iter()
                .map(|item| (&item.name, item.span, NameRule::PascalCase)),
        )
        .chain(
            module
                .handles
                .iter()
                .map(|item| (&item.name, item.span, NameRule::PascalCase)),
        )
        .chain(
            module
                .functions
                .iter()
                .map(|item| (&item.name, item.span, NameRule::SnakeCase)),
        )
        .chain(
            module
                .bindings
                .iter()
                .map(|item| (&item.name, item.span, NameRule::UpperSnakeCase)),
        )
        .chain(
            module
                .aliases
                .iter()
                .map(|item| (&item.name, item.span, NameRule::TypeAlias)),
        );
    for (name, decl, name_rule) in items {
        if name != &word {
            continue;
        }
        let hit = word_spans(&module.source, decl, name)
            .into_iter()
            .find(|span| span.start <= cursor.start && cursor.end <= span.end);
        if let Some(name_span) = hit {
            return Some(RenameTarget {
                module: module_id,
                decl,
                name: word,
                name_span,
                name_rule,
                explicit: None,
            });
        }
    }

    for strukt in &module.structs {
        for field in &strukt.fields {
            let hit = word_spans(&module.source, field.span, &field.name)
                .into_iter()
                .find(|span| span.start <= cursor.start && cursor.end <= span.end);
            if let Some(name_span) = hit {
                return Some(RenameTarget {
                    module: module_id,
                    decl: field.span,
                    name: field.name.clone(),
                    name_span,
                    name_rule: NameRule::SnakeCase,
                    explicit: None,
                });
            }
        }
    }
    for enumeration in &module.enums {
        for variant in &enumeration.variants {
            let hit = word_spans(&module.source, enumeration.span, &variant.name)
                .into_iter()
                .find(|span| {
                    span.start <= cursor.start
                        && cursor.end <= span.end
                        && span.start >= variant.span.start
                        && span.end <= variant.span.end
                });
            if let Some(name_span) = hit {
                return Some(RenameTarget {
                    module: module_id,
                    decl: variant.span,
                    name: variant.name.clone(),
                    name_span,
                    name_rule: NameRule::PascalCase,
                    explicit: None,
                });
            }
        }
    }

    // A local declaration the checker recorded as a use target.
    for (_, _, decl_module, decl) in output.refs.iter() {
        if decl_module == module_id && decl == cursor {
            return Some(RenameTarget {
                module: module_id,
                decl: cursor,
                name: word,
                name_span: cursor,
                name_rule: NameRule::SnakeCase,
                explicit: None,
            });
        }
    }
    None
}

/// True when the cursor sits on a name immediately followed by `.`, i.e. a
/// package-qualifier use such as `l.double`.
fn is_qualifier_use(source: &str, cursor: Span) -> bool {
    let mut next = cursor.end;
    let bytes = source.as_bytes();
    while next < bytes.len() && bytes[next] == b' ' {
        next += 1;
    }
    source[next..].starts_with('.')
}

/// `lib as l` / `lib as l { double } :: import`: renaming `l` is file-local,
/// and the checker does not record qualifier uses, so collect them from the
/// source instead.
fn import_alias_target(
    output: &CheckOutput,
    module_id: usize,
    word: &str,
    cursor: Span,
) -> Option<RenameTarget> {
    let module = &output.program.modules[module_id];
    let region = module.ast.span;
    if cursor.start < region.start || cursor.end > region.end {
        return None;
    }
    for import in &module.imports {
        if import.binding == import.package {
            continue;
        }
        let decl = module.source.get(import.span.start..import.span.end)?;
        let boundary = |c: Option<char>| c.is_none_or(|ch| !ch.is_alphanumeric() && ch != '_');
        let binding_at = decl.match_indices(&import.binding).find_map(|(start, _)| {
            let end = start + import.binding.len();
            if !boundary(decl[..start].chars().next_back()) || !boundary(decl[end..].chars().next())
            {
                return None;
            }
            let before = decl[..start].trim_end();
            let is_after_as = before
                .strip_suffix("as")
                .is_some_and(|rest| boundary(rest.chars().next_back()));
            is_after_as.then_some(start)
        });
        let Some(binding_at) = binding_at else {
            continue;
        };
        let alias_span = Span::new(
            import.span.start + binding_at,
            import.span.start + binding_at + import.binding.len(),
        );
        let on_alias = alias_span.start <= cursor.start && cursor.end <= alias_span.end;
        if word != import.binding || (!on_alias && !is_qualifier_use(&module.source, cursor)) {
            continue;
        }
        let mut spans = vec![alias_span];
        let bytes = module.source.as_bytes();
        let name = import.binding.as_bytes();
        // Stay inside this package: another package in the same file may use
        // the same alias for a different import.
        let text = &module.source[region.start..region.end];
        let mut from = 0;
        while let Some(index) = text[from..].find(&import.binding) {
            let start = region.start + from + index;
            let end = start + import.binding.len();
            let before = module.source[..start].chars().next_back();
            let after = module.source[end..].chars().next();
            let boundary = |c: Option<char>| c.is_none_or(|ch| !ch.is_alphanumeric() && ch != '_');
            let mut next = end;
            while next < bytes.len() && bytes[next] == b' ' {
                next += 1;
            }
            if start != alias_span.start
                && boundary(before)
                && boundary(after)
                && module.source[next..].starts_with('.')
                && output.refs.at(module_id, start).is_none()
            {
                spans.push(Span::new(start, end));
            }
            from += index + import.binding.len();
            if name.is_empty() {
                break;
            }
        }
        spans.sort_by_key(|span| span.start);
        spans.dedup();
        return Some(RenameTarget {
            module: module.id,
            decl: alias_span,
            name: import.binding.clone(),
            name_span: alias_span,
            name_rule: NameRule::LowercaseSnake,
            explicit: Some(spans),
        });
    }
    None
}

/// Import v5 has no path/URL imports; the trailing strings are manifest
/// dependency keys, not clickable URLs, so no document links are produced.
fn document_links(_output: &CheckOutput, _path: &str) -> Vec<Value> {
    Vec::new()
}

fn validate_new_name(target: &RenameTarget, new_name: &str) -> Result<(), String> {
    if !is_identifier(new_name) {
        return Err(format!("`{new_name}` is not a valid identifier"));
    }
    if is_hard_keyword(new_name) {
        return Err(format!(
            "`{new_name}` is a keyword; rename it to `{new_name}_`"
        ));
    }
    match target.name_rule {
        NameRule::PascalCase if !is_pascal_case(new_name) => {
            return Err(format!("type `{new_name}` must be `PascalCase`"));
        }
        NameRule::TypeAlias if !is_pascal_case(new_name) => {
            return Err(format!(
                "type alias `{new_name}` must be `PascalCase` with at least one lowercase letter (e.g. `Url`)"
            ));
        }
        NameRule::TypeAlias if !is_type_alias_name(new_name) => {
            return Err(format!(
                "type alias `{new_name}` must be `PascalCase` with at least one lowercase letter (e.g. `Url`); uppercase-only names are reserved for `UPPER_SNAKE_CASE` bindings"
            ));
        }
        NameRule::SnakeCase if !is_snake_case(new_name) => {
            return Err(format!("name `{new_name}` must be `snake_case`"));
        }
        NameRule::UpperSnakeCase if !is_upper_snake_case(new_name) => {
            return Err(format!("binding `{new_name}` must be `UPPER_SNAKE_CASE`"));
        }
        NameRule::LowercaseSnake if !is_lowercase_snake(new_name) => {
            return Err(format!(
                "import binding `{new_name}` must be `lowercase_snake`"
            ));
        }
        _ => {}
    }
    Ok(())
}

fn rename_edits(
    output: &CheckOutput,
    target: &RenameTarget,
    new_name: &str,
) -> Result<Value, String> {
    validate_new_name(target, new_name)?;
    let mut changes: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    if let Some(spans) = &target.explicit {
        let module = &output.program.modules[target.module];
        let entry = changes
            .entry(uri(&module.path.display().to_string()))
            .or_default();
        for span in spans {
            entry.push(json!({
                "range": span_range(&module.source, *span),
                "newText": new_name
            }));
        }
        return Ok(json!({ "changes": changes }));
    }
    for (module_id, span) in output.refs.references((target.module, target.decl)) {
        let module = &output.program.modules[module_id];
        let replaced = if module_id == target.module && span == target.decl {
            target.name_span
        } else {
            span
        };
        if module.source.get(replaced.start..replaced.end) != Some(target.name.as_str()) {
            // Local import aliases refer to the declaration but keep their own
            // spelling (`P :: Point`); renaming the declaration leaves them.
            continue;
        }
        changes
            .entry(uri(&module.path.display().to_string()))
            .or_default()
            .push(json!({
                "range": span_range(&module.source, replaced),
                "newText": new_name
            }));
    }
    // Aliased import items store their reference span at the tail of the item;
    // rename the source token explicitly so `Price as P` becomes `Cost as P`
    // while the local alias `P` stays untouched. Only package-level
    // declarations can be imported, so a local/field rename must not rewrite
    // unrelated import items that happen to share its spelling.
    let package_decl = {
        let module = &output.program.modules[target.module];
        module
            .structs
            .iter()
            .any(|item| item.span == target.decl && item.name == target.name)
            || module
                .enums
                .iter()
                .any(|item| item.span == target.decl && item.name == target.name)
            || module
                .handles
                .iter()
                .any(|item| item.span == target.decl && item.name == target.name)
            || module
                .functions
                .iter()
                .any(|item| item.span == target.decl && item.name == target.name)
            || module
                .bindings
                .iter()
                .any(|item| item.span == target.decl && item.name == target.name)
    };
    if package_decl {
        for module in &output.program.modules {
            for import in &module.imports {
                if import.module != target.module {
                    continue;
                }
                for item in &import.items {
                    if item.alias.is_none() || item.name != target.name {
                        continue;
                    }
                    if let Some(span) =
                        import_item_source_span(&module.source, item.span, &item.name)
                    {
                        let edit = json!({
                            "range": span_range(&module.source, span),
                            "newText": new_name
                        });
                        let entry = changes
                            .entry(uri(&module.path.display().to_string()))
                            .or_default();
                        if !entry.iter().any(|existing| existing == &edit) {
                            entry.push(edit);
                        }
                    }
                }
            }
        }
    }
    Ok(json!({ "changes": changes }))
}

// -------------------------------------------------------------- quick fixes

/// Extract the use binding label from
/// `use \`label\` is never used; remove it or reference one of its names`.
fn unused_import_name(message: &str) -> Option<String> {
    let rest = message
        .strip_prefix("use `")
        .or_else(|| message.strip_prefix("unused use `"))?;
    let end = rest.find('`')?;
    if !rest[end + 1..].contains("never used") {
        return None;
    }
    Some(rest[..end].to_string())
}

/// Byte range of the lines touched by `span`, including the trailing newline.
fn line_bounds(source: &str, span: Span) -> (usize, usize) {
    let start = source[..span.start]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let end = source[span.end..]
        .find('\n')
        .map(|index| span.end + index + 1)
        .unwrap_or(source.len());
    (start, end)
}

fn import_for_unused<'a>(
    module: &'a lt_hir::Module,
    label: &str,
) -> Option<&'a lt_hir::ImportInfo> {
    module
        .imports
        .iter()
        .find(|import| import.binding == label)
        .or_else(|| module.imports.iter().find(|import| import.package == label))
        .or_else(|| {
            module.imports.iter().find(|import| {
                import.binding != import.package
                    && format!("{} as {}", import.package, import.binding) == label
            })
        })
        .or_else(|| {
            module.imports.iter().find(|import| {
                label.starts_with(&format!("{} ", import.package))
                    || label.starts_with(&format!("{}{{", import.package))
            })
        })
        .or_else(|| {
            module.imports.iter().find(|import| {
                import
                    .items
                    .iter()
                    .any(|item| item.binding == label || item.name == label)
            })
        })
}

fn remove_import_edit(module: &lt_hir::Module, label: &str) -> Option<Value> {
    let import = import_for_unused(module, label)?;
    let source = &module.source;
    let bytes = source.as_bytes();
    let (line_start, line_end) = line_bounds(source, import.span);
    let same_span = |other: &lt_hir::ImportInfo| {
        other.span.start == import.span.start && other.span.end == import.span.end
    };
    let next_sibling = module
        .imports
        .iter()
        .filter(|other| {
            !same_span(other)
                && other.span.start >= line_start
                && other.span.start < line_end
                && other.span.start >= import.span.end
        })
        .map(|other| other.span.start)
        .min();
    let prev_sibling_end = module
        .imports
        .iter()
        .filter(|other| {
            !same_span(other)
                && other.span.start >= line_start
                && other.span.start < line_end
                && other.span.end <= import.span.start
        })
        .map(|other| other.span.end)
        .max();

    if let Some(next_start) = next_sibling {
        let comma = source[import.span.end..next_start]
            .find(',')
            .map(|index| import.span.end + index)
            .or_else(|| {
                source[import.span.start..import.span.end]
                    .rfind(',')
                    .map(|index| import.span.start + index)
            })
            .or_else(|| {
                source[line_start..import.span.start]
                    .rfind(',')
                    .map(|index| line_start + index)
            });
        let comma = comma?;
        let mut end = comma + 1;
        while end < line_end && matches!(bytes[end], b' ' | b'\t') {
            end += 1;
        }
        return Some(json!({
            "range": span_range(source, Span::new(import.span.start, end)),
            "newText": ""
        }));
    }
    if let Some(prev_end) = prev_sibling_end {
        let comma = source[prev_end..import.span.start]
            .rfind(',')
            .map(|index| prev_end + index)
            .or_else(|| {
                source[import.span.start..import.span.end]
                    .find(',')
                    .map(|index| import.span.start + index)
            })
            .or_else(|| {
                source[line_start..import.span.start]
                    .rfind(',')
                    .map(|index| line_start + index)
            });
        let comma = comma?;
        return Some(json!({
            "range": span_range(source, Span::new(comma, import.span.end)),
            "newText": ""
        }));
    }

    Some(json!({
        "range": span_range(source, Span::new(line_start, line_end)),
        "newText": ""
    }))
}

fn unknown_name(message: &str) -> Option<(String, bool)> {
    let (rest, want_type) = if let Some(rest) = message.strip_prefix("unknown type `") {
        (rest, true)
    } else if let Some(rest) = message.strip_prefix("unknown function or type `") {
        (rest, false)
    } else if let Some(rest) = message.strip_prefix("unknown function `") {
        (rest, false)
    } else if let Some(rest) = message.strip_prefix("unknown variable `") {
        (rest, false)
    } else {
        return None;
    };
    Some((rest.strip_suffix('`')?.to_string(), want_type))
}

fn find_export(
    program: &Program,
    current: usize,
    name: &str,
    want_type: bool,
) -> Option<(usize, bool)> {
    for (index, module) in program.modules.iter().enumerate() {
        if index == current || program.prelude() == Some(index) {
            continue;
        }
        let visible = |name: &str| lt_hir::visible_to(program, index, name, current);
        if module
            .structs
            .iter()
            .any(|item| item.is_export && item.name == name && visible(&item.name))
            || module
                .enums
                .iter()
                .any(|item| item.is_export && item.name == name && visible(&item.name))
            || module
                .handles
                .iter()
                .any(|item| item.is_export && item.name == name && visible(&item.name))
        {
            return Some((index, true));
        }
        if !want_type
            && (module
                .functions
                .iter()
                .any(|item| item.is_export && item.name == name && visible(&item.name))
                || module
                    .bindings
                    .iter()
                    .any(|item| item.is_export && item.name == name && visible(&item.name)))
        {
            return Some((index, false));
        }
    }
    None
}

fn insertion_edit(source: &str, offset: usize, text: &str) -> Value {
    let (line, character) = lsp_position(source, offset);
    let position = json!({"line": line, "character": character});
    json!({
        "range": {"start": position.clone(), "end": position},
        "newText": text
    })
}

/// Add `name` to the import of `target`, creating a new import when needed.
fn import_edit(
    program: &lt_hir::Program,
    module: &lt_hir::Module,
    target: &lt_hir::Module,
    name: &str,
) -> Option<Value> {
    if let Some(existing) = module
        .imports
        .iter()
        .find(|import| import.module == target.id)
    {
        let decl = module.source.get(existing.span.start..existing.span.end)?;
        if let Some(close) = decl.rfind('}') {
            let before = decl[..close].trim_end();
            let insertion = if before.ends_with('{') {
                name.to_string()
            } else if before.ends_with(',') {
                format!(" {name}")
            } else {
                format!(", {name}")
            };
            return Some(insertion_edit(
                &module.source,
                existing.span.start + close,
                &insertion,
            ));
        }
        // Qualifier import without destructuring: `lib :: import` or
        // `lib as l :: import "key"`. Insert the item list before `::`.
        let at = existing.span.start
            + decl
                .find("::")
                .map(|index| decl[..index].trim_end().len())
                .unwrap_or(decl.len());
        return Some(insertion_edit(
            &module.source,
            at,
            &format!(" {{ {name} }}"),
        ));
    }

    let dependency = if target.dependency == module.dependency {
        String::new()
    } else {
        let dependency = &program.dependencies[target.dependency];
        // A transitive dependency is not addressable from the root manifest;
        // let the user add the direct dependency first.
        if dependency.key.contains('/') {
            return None;
        }
        format!(" \"{}\"", dependency.key)
    };
    let line = format!("{} {{ {name} }} :: use{dependency}", target.name);
    let block = module
        .source
        .get(module.ast.span.start..module.ast.span.end)?;
    let open = module.ast.span.start + block.find('{')? + 1;
    let Some(last) = module.imports.iter().map(|import| import.span.end).max() else {
        return Some(insertion_edit(&module.source, open, &format!("\n  {line}")));
    };
    let newline = module.source[last..]
        .find('\n')
        .map(|index| last + index + 1)
        .unwrap_or(last);
    Some(insertion_edit(
        &module.source,
        newline,
        &format!("  {line}\n"),
    ))
}

fn code_actions(output: &CheckOutput, path: &str, text: &str, request: &Value) -> Vec<Value> {
    let requested_module = position_of(request)
        .map(|(line, character)| offset_at(text, line, character))
        .and_then(|offset| module_at(&output.program, path, offset))
        .or_else(|| module_of(&output.program, path))
        .or_else(|| output.program.modules.iter().position(|m| m.source == text));
    let diagnostics = request
        .get("params")
        .and_then(|params| params.get("context"))
        .and_then(|context| context.get("diagnostics"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut actions = Vec::new();
    let mut seen: HashSet<(usize, String)> = HashSet::new();
    for diagnostic in diagnostics {
        let Some(message) = diagnostic.get("message").and_then(Value::as_str) else {
            continue;
        };
        // A file may hold several packages: act on the one that owns the
        // diagnostic, falling back to the requested position.
        let module_id = diagnostic
            .get("range")
            .and_then(|range| range.get("start"))
            .and_then(|start| {
                Some((
                    start.get("line")?.as_u64()? as u32,
                    start.get("character")?.as_u64()? as u32,
                ))
            })
            .map(|(line, character)| offset_at(text, line, character))
            .and_then(|offset| module_at(&output.program, path, offset))
            .or(requested_module);
        let Some(module_id) = module_id else {
            continue;
        };
        let module = &output.program.modules[module_id];
        if let Some(name) = unused_import_name(message) {
            if let Some(edit) = remove_import_edit(module, &name) {
                actions.push(json!({
                    "title": format!("Remove unused use `{name}`"),
                    "kind": "quickfix",
                    "diagnostics": [diagnostic],
                    "edit": {"changes": { uri(&module.path.display().to_string()): [edit] }}
                }));
            }
            continue;
        }
        let Some((name, want_type)) = unknown_name(message) else {
            continue;
        };
        if !seen.insert((module_id, name.clone())) {
            continue;
        }
        let Some((target_id, _)) = find_export(&output.program, module_id, &name, want_type) else {
            continue;
        };
        let target = &output.program.modules[target_id];
        let Some(edit) = import_edit(&output.program, module, target, &name) else {
            continue;
        };
        actions.push(json!({
            "title": format!("Import `{name}` from `{}`", target.name),
            "kind": "quickfix",
            "diagnostics": [diagnostic],
            "edit": {"changes": { uri(&module.path.display().to_string()): [edit] }}
        }));
    }
    actions
}

fn worker_loop(receiver: Receiver<Message>, results: Results) {
    let mut pending: HashMap<String, Job> = HashMap::new();
    loop {
        match receiver.recv() {
            Ok(Message::Job(job)) => {
                pending.insert(job.path.clone(), job);
                thread::sleep(Duration::from_millis(150));
                while let Ok(message) = receiver.try_recv() {
                    match message {
                        Message::Job(job) => {
                            pending.insert(job.path.clone(), job);
                        }
                        Message::Stop => {
                            for (_, job) in pending.drain() {
                                publish(job, &results);
                            }
                            return;
                        }
                    }
                }
                for (_, job) in pending.drain() {
                    publish(job, &results);
                }
            }
            Ok(Message::Stop) | Err(_) => return,
        }
    }
}

fn publish(job: Job, results: &Results) {
    let output = analyse(&job.path, &job.docs, &job.profile_config);
    {
        // `send` takes the frame lock and then writes, so the stdout handle
        // itself must not be locked first (that would invert the order).
        let mut out = std::io::stdout();
        for (target, items) in diagnostics(&job.path, &output, &job.docs) {
            notify(
                &mut out,
                "textDocument/publishDiagnostics",
                json!({"uri": target, "diagnostics": items}),
            );
        }
    }
    if let Ok(mut map) = results.lock() {
        map.insert(job.path, (job.generation, Arc::new(output)));
    }
}

fn drain_results(
    results: &Results,
    generations: &HashMap<String, u32>,
    analyses: &mut HashMap<String, CheckOutput>,
    last_path: &mut Option<String>,
) {
    let Ok(mut map) = results.lock() else {
        return;
    };
    for (path, (generation, output)) in map.drain() {
        if generations.get(&path) != Some(&generation) {
            continue;
        }
        if let Ok(output) = Arc::try_unwrap(output) {
            *last_path = Some(path.clone());
            analyses.insert(path, output);
        }
    }
}
