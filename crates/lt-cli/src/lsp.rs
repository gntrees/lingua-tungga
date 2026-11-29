//! Minimal LSP server over stdio: diagnostics, hover, go-to-definition.
//!
//! One document is checked at a time with an in-memory loader; imports are not
//! resolved, so a file that imports another package reports those diagnostics.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use lt_hir::{check_entries, CheckOutput, MapLoader, Program};
use lt_syntax::span::line_col_at;
use serde_json::{json, Value};

pub fn run() -> i32 {
    let stdin = std::io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut docs: HashMap<String, String> = HashMap::new();
    let mut last: Option<(String, CheckOutput)> = None;

    while let Some(message) = read_message(&mut reader) {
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
            "initialize" => reply(
                &mut out,
                id,
                json!({"capabilities": {
                    "textDocumentSync": 1,
                    "hoverProvider": true,
                    "definitionProvider": true
                }}),
            ),
            "shutdown" => reply(&mut out, id, Value::Null),
            "exit" => break,
            "textDocument/didOpen" | "textDocument/didChange" => {
                let Some((path, text)) = document(&request) else {
                    continue;
                };
                docs.insert(path.clone(), text.clone());
                let output = analyse(&path, &text);
                for (target, items) in diagnostics(&path, &output, &docs) {
                    notify(
                        &mut out,
                        "textDocument/publishDiagnostics",
                        json!({"uri": target, "diagnostics": items}),
                    );
                }
                last = Some((path, output));
            }
            "textDocument/hover" => {
                let result = match (&last, position(&request)) {
                    (Some((path, output)), Some((line, character))) => {
                        let text = docs.get(path).cloned().unwrap_or_default();
                        let offset = offset_at(&text, line, character);
                        match hover(output, path, offset) {
                            Some(ty) => json!({
                                "contents": {"kind": "plaintext", "value": ty}
                            }),
                            None => Value::Null,
                        }
                    }
                    _ => Value::Null,
                };
                reply(&mut out, id, result);
            }
            "textDocument/definition" => {
                let result = match (&last, position(&request)) {
                    (Some((path, output)), Some((line, character))) => {
                        let text = docs.get(path).cloned().unwrap_or_default();
                        let offset = offset_at(&text, line, character);
                        match definition(output, path, &text, offset) {
                            Some((file, line, col)) => json!({
                                "uri": uri(&file),
                                "range": range(line, col)
                            }),
                            None => Value::Null,
                        }
                    }
                    _ => Value::Null,
                };
                reply(&mut out, id, result);
            }
            _ => {
                if id.is_some() {
                    reply(&mut out, id, Value::Null);
                }
            }
        }
    }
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

fn uri(path: &str) -> String {
    if path.starts_with("file://") {
        path.to_string()
    } else {
        format!("file://{path}")
    }
}

fn path_of(uri: &str) -> String {
    uri.strip_prefix("file://").unwrap_or(uri).to_string()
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

fn position(request: &Value) -> Option<(u32, u32)> {
    let position = request.get("params")?.get("position")?;
    Some((
        position.get("line")?.as_u64()? as u32,
        position.get("character")?.as_u64()? as u32,
    ))
}

fn range(line: u32, col: u32) -> Value {
    json!({
        "start": {"line": line.saturating_sub(1), "character": col.saturating_sub(1)},
        "end": {"line": line.saturating_sub(1), "character": col}
    })
}

fn analyse(path: &str, text: &str) -> CheckOutput {
    let mut loader = MapLoader::new();
    loader.add(path, text);
    check_entries(&[PathBuf::from(path)], &mut loader)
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
            let start_at = line_col_at(text, diagnostic.span.start);
            let end_at = line_col_at(text, diagnostic.span.end);
            let (start_line, start_col) = (start_at.line, start_at.col);
            let (end_line, end_col) = (end_at.line, end_at.col);
            let start = json!({
                "line": start_line.saturating_sub(1),
                "character": start_col.saturating_sub(1)
            });
            let mut end = json!({
                "line": end_line.saturating_sub(1),
                "character": end_col.saturating_sub(1)
            });
            if end == start {
                // A zero-width span would draw nothing; underline one column.
                end = json!({
                    "line": start_line.saturating_sub(1),
                    "character": start_col
                });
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
            return offset + character as usize;
        }
        offset += current.len();
    }
    text.len()
}

fn module_of(program: &Program, path: &str) -> Option<usize> {
    program
        .modules
        .iter()
        .position(|module| module.path == Path::new(path))
}

fn hover(output: &CheckOutput, path: &str, offset: usize) -> Option<String> {
    let module = module_of(&output.program, path)?;
    let mut best: Option<(usize, String)> = None;
    for (owner, span, ty) in output.types.iter() {
        if owner != module || span.start > offset || offset > span.end {
            continue;
        }
        let length = span.end - span.start;
        if best.as_ref().is_none_or(|(current, _)| length < *current) {
            best = Some((length, ty.to_string()));
        }
    }
    best.map(|(_, ty)| ty)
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
    _path: &str,
    text: &str,
    offset: usize,
) -> Option<(String, u32, u32)> {
    let word = word_at(text, offset)?;
    for module in &output.program.modules {
        let mut spans: Vec<(String, lt_syntax::Span)> = Vec::new();
        spans.extend(
            module
                .structs
                .iter()
                .map(|decl| (decl.name.clone(), decl.span)),
        );
        spans.extend(
            module
                .enums
                .iter()
                .map(|decl| (decl.name.clone(), decl.span)),
        );
        spans.extend(
            module
                .functions
                .iter()
                .map(|decl| (decl.name.clone(), decl.span)),
        );
        spans.extend(
            module
                .bindings
                .iter()
                .map(|decl| (decl.name.clone(), decl.span)),
        );
        for (name, span) in spans {
            if name == word {
                let loc = line_col_at(&module.source, span.start);
                return Some((module.path.display().to_string(), loc.line, loc.col));
            }
        }
    }
    None
}
