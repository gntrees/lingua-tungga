// Minimal JSON value + parser/serializer (no external crates).

#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(i64),
    /// A JSON number preserved as its exact source lexeme (for big integers,
    /// decimals and exponent forms that do not fit in `i64`).
    RawNum(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn str(s: impl Into<String>) -> Json {
        Json::Str(s.into())
    }

    pub fn obj(fields: Vec<(&str, Json)>) -> Json {
        Json::Obj(
            fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        )
    }

    pub fn number(raw: impl Into<String>) -> Json {
        Json::RawNum(raw.into())
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Obj(fields) => Some(fields),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(items) => Some(items),
            _ => None,
        }
    }

    pub fn to_string(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0, false);
        out
    }

    pub fn to_string_pretty(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0, true);
        out
    }

    fn write(&self, out: &mut String, indent: usize, pretty: bool) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Num(n) => out.push_str(&n.to_string()),
            Json::RawNum(raw) => out.push_str(raw),
            Json::Str(s) => out.push_str(&quote(s)),
            Json::Arr(items) => {
                if items.is_empty() {
                    out.push_str("[]");
                    return;
                }
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    if pretty {
                        out.push('\n');
                        out.push_str(&" ".repeat(indent + 2));
                    }
                    item.write(out, indent + 2, pretty);
                }
                if pretty {
                    out.push('\n');
                    out.push_str(&" ".repeat(indent));
                }
                out.push(']');
            }
            Json::Obj(fields) => {
                if fields.is_empty() {
                    out.push_str("{}");
                    return;
                }
                out.push('{');
                for (i, (k, v)) in fields.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    if pretty {
                        out.push('\n');
                        out.push_str(&" ".repeat(indent + 2));
                    }
                    out.push_str(&quote(k));
                    out.push(':');
                    if pretty {
                        out.push(' ');
                    }
                    v.write(out, indent + 2, pretty);
                }
                if pretty {
                    out.push('\n');
                    out.push_str(&" ".repeat(indent));
                }
                out.push('}');
            }
        }
    }
}

pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

const MAX_JSON_DEPTH: usize = 128;

/// Parse one JSON document. Numbers keep their exact lexeme in
/// [`Json::RawNum`] so big integers and decimals lose no precision.
pub fn parse_json(input: &str) -> Result<Json, String> {
    let bytes = input.as_bytes();
    let mut pos = 0usize;
    let value = parse_value(bytes, &mut pos, 0)?;
    skip_ws(bytes, &mut pos);
    if pos != bytes.len() {
        return Err(format!("trailing characters in JSON at byte {pos}"));
    }
    Ok(value)
}

fn skip_ws(b: &[u8], p: &mut usize) {
    while *p < b.len() && matches!(b[*p], b' ' | b'\t' | b'\r' | b'\n') {
        *p += 1;
    }
}

fn parse_value(b: &[u8], p: &mut usize, depth: usize) -> Result<Json, String> {
    if depth > MAX_JSON_DEPTH {
        return Err("JSON nesting is too deep".to_string());
    }
    skip_ws(b, p);
    let c = *b
        .get(*p)
        .ok_or_else(|| "unexpected end of JSON".to_string())?;
    match c {
        b'{' => {
            *p += 1;
            let mut fields = Vec::new();
            skip_ws(b, p);
            if b.get(*p) == Some(&b'}') {
                *p += 1;
                return Ok(Json::Obj(fields));
            }
            loop {
                skip_ws(b, p);
                if b.get(*p) != Some(&b'"') {
                    return Err(format!("expected object key string at byte {}", *p));
                }
                let key = parse_string(b, p)?;
                skip_ws(b, p);
                if b.get(*p) != Some(&b':') {
                    return Err(format!("expected ':' after object key at byte {}", *p));
                }
                *p += 1;
                let value = parse_value(b, p, depth + 1)?;
                fields.push((key, value));
                skip_ws(b, p);
                match b.get(*p) {
                    Some(b',') => *p += 1,
                    Some(b'}') => {
                        *p += 1;
                        break;
                    }
                    _ => {
                        return Err(format!(
                            "expected ',' or '}}' in JSON object at byte {}",
                            *p
                        ))
                    }
                }
            }
            Ok(Json::Obj(fields))
        }
        b'[' => {
            *p += 1;
            let mut items = Vec::new();
            skip_ws(b, p);
            if b.get(*p) == Some(&b']') {
                *p += 1;
                return Ok(Json::Arr(items));
            }
            loop {
                let value = parse_value(b, p, depth + 1)?;
                items.push(value);
                skip_ws(b, p);
                match b.get(*p) {
                    Some(b',') => *p += 1,
                    Some(b']') => {
                        *p += 1;
                        break;
                    }
                    _ => return Err(format!("expected ',' or ']' in JSON array at byte {}", *p)),
                }
            }
            Ok(Json::Arr(items))
        }
        b'"' => Ok(Json::Str(parse_string(b, p)?)),
        b't' => {
            if b[*p..].starts_with(b"true") {
                *p += 4;
                Ok(Json::Bool(true))
            } else {
                Err(format!("invalid JSON token at byte {}", *p))
            }
        }
        b'f' => {
            if b[*p..].starts_with(b"false") {
                *p += 5;
                Ok(Json::Bool(false))
            } else {
                Err(format!("invalid JSON token at byte {}", *p))
            }
        }
        b'n' => {
            if b[*p..].starts_with(b"null") {
                *p += 4;
                Ok(Json::Null)
            } else {
                Err(format!("invalid JSON token at byte {}", *p))
            }
        }
        b'-' | b'0'..=b'9' => {
            let start = *p;
            if b[*p] == b'-' {
                *p += 1;
            }
            match b.get(*p) {
                Some(b'0') => *p += 1,
                Some(b'1'..=b'9') => {
                    *p += 1;
                    while *p < b.len() && b[*p].is_ascii_digit() {
                        *p += 1;
                    }
                }
                _ => return Err(format!("invalid JSON number at byte {start}")),
            }
            if b.get(*p) == Some(&b'.') {
                *p += 1;
                let frac_start = *p;
                while *p < b.len() && b[*p].is_ascii_digit() {
                    *p += 1;
                }
                if *p == frac_start {
                    return Err(format!("invalid JSON number fraction at byte {start}"));
                }
            }
            if matches!(b.get(*p), Some(b'e') | Some(b'E')) {
                *p += 1;
                if matches!(b.get(*p), Some(b'+') | Some(b'-')) {
                    *p += 1;
                }
                let exp_start = *p;
                while *p < b.len() && b[*p].is_ascii_digit() {
                    *p += 1;
                }
                if *p == exp_start {
                    return Err(format!("invalid JSON number exponent at byte {start}"));
                }
            }
            let raw = std::str::from_utf8(&b[start..*p])
                .map_err(|e| format!("invalid JSON number: {e}"))?;
            Ok(Json::RawNum(raw.to_string()))
        }
        _ => Err(format!("unexpected JSON character '{}'", c as char)),
    }
}

fn parse_string(b: &[u8], p: &mut usize) -> Result<String, String> {
    if b.get(*p) != Some(&b'"') {
        return Err("expected JSON string".to_string());
    }
    *p += 1;
    let mut out = String::new();
    while *p < b.len() {
        let c = b[*p];
        *p += 1;
        match c {
            b'"' => return Ok(out),
            b'\\' => {
                let esc = *b.get(*p).ok_or_else(|| "unterminated escape".to_string())?;
                *p += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{08}'),
                    b'f' => out.push('\u{0c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = parse_hex4(b, p)?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if b.get(*p) != Some(&b'\\') || b.get(*p + 1) != Some(&b'u') {
                                return Err("unpaired UTF-16 surrogate in JSON string".to_string());
                            }
                            *p += 2;
                            let low = parse_hex4(b, p)?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("invalid low surrogate in JSON string".to_string());
                            }
                            let cp =
                                0x10000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                            out.push(
                                char::from_u32(cp)
                                    .ok_or_else(|| "invalid Unicode escape".to_string())?,
                            );
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return Err("unpaired low surrogate in JSON string".to_string());
                        } else {
                            out.push(
                                char::from_u32(code as u32)
                                    .ok_or_else(|| "invalid Unicode escape".to_string())?,
                            );
                        }
                    }
                    other => {
                        return Err(format!("invalid JSON escape '\\{}'", other as char));
                    }
                }
            }
            c if c < 0x20 => {
                return Err("unescaped control character in JSON string".to_string());
            }
            _ => {
                // Copy one UTF-8 scalar from the input slice.
                let start = *p - 1;
                let width = utf8_width(c);
                if start + width > b.len() {
                    return Err("truncated UTF-8 in JSON string".to_string());
                }
                let text = std::str::from_utf8(&b[start..start + width])
                    .map_err(|_| "invalid UTF-8 in JSON string".to_string())?;
                out.push_str(text);
                *p = start + width;
            }
        }
    }
    Err("unterminated JSON string".to_string())
}

fn parse_hex4(b: &[u8], p: &mut usize) -> Result<u16, String> {
    if *p + 4 > b.len() {
        return Err("truncated \\u escape in JSON string".to_string());
    }
    let mut value = 0u16;
    for _ in 0..4 {
        let digit = match b[*p] {
            b'0'..=b'9' => b[*p] - b'0',
            b'a'..=b'f' => b[*p] - b'a' + 10,
            b'A'..=b'F' => b[*p] - b'A' + 10,
            _ => return Err("invalid \\u escape in JSON string".to_string()),
        };
        value = (value << 4) | digit as u16;
        *p += 1;
    }
    Ok(value)
}

fn utf8_width(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if first & 0xE0 == 0xC0 {
        2
    } else if first & 0xF0 == 0xE0 {
        3
    } else {
        4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_deep_json_nesting() {
        let deep = format!("{}0{}", "[".repeat(5000), "]".repeat(5000));
        let error = parse_json(&deep).unwrap_err();
        assert!(error.contains("too deep"), "{error}");
    }

    #[test]
    fn accepts_nesting_within_limit() {
        let nested = format!(
            "{}0{}",
            "[".repeat(MAX_JSON_DEPTH),
            "]".repeat(MAX_JSON_DEPTH)
        );
        assert!(parse_json(&nested).is_ok());
    }
}
