//! Minimal LSP server over stdio: diagnostics, hover, go-to-definition.
//!
//! One document is checked at a time with an in-memory loader; imports are not
//! resolved, so a file that imports another package reports those diagnostics.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use lt_hir::{check_entries, CheckOutput, Program, SourceLoader};
use lt_syntax::span::line_col_at;
use lt_syntax::{format_file_with_comments, parse, tokenize_full, Span};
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
                    "definitionProvider": true,
                    "documentHighlightProvider": true,
                    "documentFormattingProvider": true,
                    "documentSymbolProvider": true
                }}),
            ),
            "shutdown" => reply(&mut out, id, Value::Null),
            "exit" => break,
            "textDocument/didOpen" | "textDocument/didChange" => {
                let Some((path, text)) = document(&request) else {
                    continue;
                };
                docs.insert(path.clone(), text.clone());
                let output = analyse(&path, &docs);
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
            "textDocument/documentHighlight" => {
                let result = match (&last, position(&request)) {
                    (Some((path, output)), Some((line, character))) => {
                        let text = docs.get(path).cloned().unwrap_or_default();
                        let offset = offset_at(&text, line, character);
                        highlights(output, path, &text, offset)
                    }
                    _ => Vec::new(),
                };
                reply(&mut out, id, json!(result));
            }
            "textDocument/formatting" => {
                let result = match &last {
                    Some((path, _)) => docs
                        .get(path)
                        .map(|text| formatting_edits(text))
                        .unwrap_or_default(),
                    None => Vec::new(),
                };
                reply(&mut out, id, json!(result));
            }
            "textDocument/documentSymbol" => {
                let result = match &last {
                    Some((path, output)) => symbols(output, path),
                    None => Vec::new(),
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
}

fn analyse(path: &str, docs: &HashMap<String, String>) -> CheckOutput {
    let mut loader = Overlay { docs };
    check_entries(&[PathBuf::from(path)], &mut loader)
}

fn span_range(source: &str, span: Span) -> Value {
    let start = line_col_at(source, span.start);
    let end = line_col_at(source, span.end);
    json!({
        "start": {
            "line": start.line.saturating_sub(1),
            "character": start.col.saturating_sub(1)
        },
        "end": {
            "line": end.line.saturating_sub(1),
            "character": end.col.saturating_sub(1)
        }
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
    let target = Path::new(path);
    if let Some(index) = program
        .modules
        .iter()
        .position(|module| module.path == target)
    {
        return Some(index);
    }
    // Windows canonicalization can disagree about `C:\` vs `\\?\C:\`, and
    // the URI may use a different case than the loader stored.
    let canonical = std::fs::canonicalize(target).ok()?;
    program.modules.iter().position(|module| {
        std::fs::canonicalize(&module.path)
            .map(|candidate| candidate == canonical)
            .unwrap_or(false)
    })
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
    path: &str,
    text: &str,
    offset: usize,
) -> Option<(String, u32, u32)> {
    if let Some(module_id) = module_of(&output.program, path) {
        if let Some((decl_module, decl)) = output.refs.at(module_id, offset) {
            let module = &output.program.modules[decl_module];
            let loc = line_col_at(&module.source, decl.start);
            return Some((module.path.display().to_string(), loc.line, loc.col));
        }
    }
    let word = word_at(text, offset)?;
    let _ = text;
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

fn highlights(output: &CheckOutput, path: &str, text: &str, offset: usize) -> Vec<Value> {
    let module_id = module_of(&output.program, path)
        .or_else(|| output.program.modules.iter().position(|m| m.source == text));
    let Some(module_id) = module_id else {
        return Vec::new();
    };
    let module = &output.program.modules[module_id];
    let mut spans = match output.refs.at(module_id, offset) {
        Some(decl) => output.refs.occurrences(module_id, decl),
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
    let end = line_col_at(text, text.len());
    vec![json!({
        "range": {
            "start": {"line": 0, "character": 0},
            "end": {
                "line": end.line.saturating_sub(1),
                "character": end.col.saturating_sub(1)
            }
        },
        "newText": formatted
    })]
}

fn symbols(output: &CheckOutput, path: &str) -> Vec<Value> {
    let Some(module_id) = module_of(&output.program, path) else {
        return Vec::new();
    };
    let module = &output.program.modules[module_id];
    let mut entries: Vec<(&str, String, u32, Span)> = Vec::new();
    for strukt in &module.structs {
        entries.push(("struct", strukt.name.clone(), 23, strukt.span));
    }
    for enumeration in &module.enums {
        entries.push(("enum", enumeration.name.clone(), 10, enumeration.span));
    }
    for function in &module.functions {
        entries.push(("function", function.name.clone(), 12, function.span));
    }
    for binding in &module.bindings {
        entries.push(("variable", binding.name.clone(), 13, binding.span));
    }
    for test in &module.tests {
        entries.push(("test", test.title.clone(), 12, test.span));
    }
    entries.sort_by_key(|(_, _, _, span)| span.start);
    entries
        .into_iter()
        .map(|(_, name, kind, span)| {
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
