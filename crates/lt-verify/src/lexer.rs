// Lexer ported from spikes/verify/src/lang.ts.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Id,
    Num,
    Str,
    Punct,
    Nl,
    Eof,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub v: String,
    pub line: usize,
}

const PUNCT2: [&str; 10] = ["::", ":=", "->", "=>", "==", "!=", "<=", ">=", "&&", "||"];

pub fn lex(src: &str) -> Result<Vec<Token>, String> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut line = 1usize;
    while i < bytes.len() {
        let c = src[i..].chars().next().unwrap();
        let clen = c.len_utf8();
        if c == ' ' || c == '\t' || c == '\r' {
            i += clen;
            continue;
        }
        if c == '\n' {
            out.push(Token {
                kind: TokenKind::Nl,
                v: "\n".to_string(),
                line,
            });
            line += 1;
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == '"' {
            let mut j = i + 1;
            let mut s = String::new();
            let mut chars = src[j..].char_indices().peekable();
            let mut closed = false;
            while let Some((off, ch)) = chars.next() {
                if ch == '"' {
                    j += off + 1;
                    closed = true;
                    break;
                }
                if ch == '\\' {
                    if let Some((_, next_ch)) = chars.next() {
                        s.push(next_ch);
                    } else {
                        j += off + 1;
                        break;
                    }
                } else {
                    s.push(ch);
                }
            }
            if !closed {
                return Err(format!("line {}: unterminated string", line));
            }
            out.push(Token {
                kind: TokenKind::Str,
                v: s,
                line,
            });
            i = j;
            continue;
        }
        if c.is_ascii_digit() {
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            out.push(Token {
                kind: TokenKind::Num,
                v: src[i..j].to_string(),
                line,
            });
            i = j;
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let mut j = i;
            while j < bytes.len() {
                let ch = src[j..].chars().next().unwrap();
                if ch.is_ascii_alphanumeric() || ch == '_' {
                    j += ch.len_utf8();
                } else {
                    break;
                }
            }
            out.push(Token {
                kind: TokenKind::Id,
                v: src[i..j].to_string(),
                line,
            });
            i = j;
            continue;
        }
        let rest = &src[i..];
        let two = if rest.len() >= 2 { &rest[..2] } else { "" };
        if PUNCT2.contains(&two) {
            out.push(Token {
                kind: TokenKind::Punct,
                v: two.to_string(),
                line,
            });
            i += 2;
            continue;
        }
        if "(){}[],.:=+-*/%<>!?".contains(c) {
            out.push(Token {
                kind: TokenKind::Punct,
                v: c.to_string(),
                line,
            });
            i += clen;
            continue;
        }
        return Err(format!(
            "line {}: unexpected character {}",
            line,
            escape_char(c)
        ));
    }
    out.push(Token {
        kind: TokenKind::Eof,
        v: String::new(),
        line,
    });
    Ok(out)
}

fn escape_char(c: char) -> String {
    // Roughly JSON.stringify(c) for diagnostics.
    match c {
        '"' => "\"\\\"\"".to_string(),
        '\\' => "\"\\\\\"".to_string(),
        _ => format!("\"{}\"", c),
    }
}
