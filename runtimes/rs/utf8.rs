// Encoded text types and their explicit conversions.
use super::bytes::Bytes;
use super::core::{LtBoundary, LtDisp, LtValidate};
use std::fmt;

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ascii(pub String);

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Utf8(pub String);

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Utf16(pub Vec<u16>);

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Utf32(pub Vec<char>);

pub fn utf16_display(value: &Utf16) -> String {
    let mut out = String::new();
    for unit in char::decode_utf16(value.0.iter().copied()) {
        match unit {
            Ok(ch) => out.push(ch),
            Err(_) => out.push('\u{FFFD}'),
        }
    }
    out
}

impl fmt::Display for Ascii {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl fmt::Display for Utf8 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl fmt::Display for Utf16 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&utf16_display(self))
    }
}
impl fmt::Display for Utf32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.iter().collect::<String>())
    }
}
impl LtDisp for Ascii {
    fn lt_disp(&self) -> String { self.to_string() }
}
impl LtDisp for Utf8 {
    fn lt_disp(&self) -> String { self.to_string() }
}
impl LtDisp for Utf16 {
    fn lt_disp(&self) -> String { self.to_string() }
}
impl LtDisp for Utf32 {
    fn lt_disp(&self) -> String { self.to_string() }
}

impl LtValidate for Ascii {
    fn lt_validate(&self) {
        if !self.0.is_ascii() {
            panic!("Ascii contains a non-ASCII code point");
        }
    }
}
impl LtValidate for Utf8 {
    fn lt_validate(&self) {}
}
impl LtValidate for Utf16 {
    fn lt_validate(&self) {}
}
impl LtValidate for Utf32 {
    fn lt_validate(&self) {}
}

fn clamp_range(length: u64, start: u64, end: u64) -> (usize, usize) {
    let end = end.min(length);
    let start = start.min(length).min(end);
    (start as usize, end as usize)
}

// --- Unit operations -------------------------------------------------------

pub fn ascii_len(value: &Ascii) -> u64 {
    value.0.len() as u64
}

pub fn ascii_slice(value: &Ascii, start: u64, end: u64) -> Ascii {
    let bytes = value.0.as_bytes();
    let (from, to) = clamp_range(bytes.len() as u64, start, end);
    Ascii(String::from_utf8_lossy(&bytes[from..to]).into_owned())
}

pub fn ascii_get(value: &Ascii, index: u64) -> Option<u8> {
    value.0.as_bytes().get(index as usize).copied()
}

pub fn ascii_index(value: &Ascii, index: u64) -> Option<Ascii> {
    value
        .0
        .as_bytes()
        .get(index as usize)
        .map(|byte| Ascii((*byte as char).to_string()))
}

pub fn ascii_chars(value: &Ascii) -> Vec<Ascii> {
    value
        .0
        .chars()
        .map(|ch| Ascii(ch.to_string()))
        .collect()
}

pub fn utf16_len(value: &Utf16) -> u64 {
    value.0.len() as u64
}

pub fn utf16_slice(value: &Utf16, start: u64, end: u64) -> Utf16 {
    let (from, to) = clamp_range(value.0.len() as u64, start, end);
    Utf16(value.0[from..to].to_vec())
}

pub fn utf16_get(value: &Utf16, index: u64) -> Option<u16> {
    value.0.get(index as usize).copied()
}

pub fn utf16_index(value: &Utf16, index: u64) -> Option<Utf16> {
    value
        .0
        .get(index as usize)
        .map(|unit| Utf16(vec![*unit]))
}

pub fn utf16_chars(value: &Utf16) -> Vec<Utf16> {
    value.0.iter().map(|unit| Utf16(vec![*unit])).collect()
}

pub fn utf32_len(value: &Utf32) -> u64 {
    value.0.len() as u64
}

pub fn utf32_slice(value: &Utf32, start: u64, end: u64) -> Utf32 {
    let (from, to) = clamp_range(value.0.len() as u64, start, end);
    Utf32(value.0[from..to].to_vec())
}

pub fn utf32_get(value: &Utf32, index: u64) -> Option<u32> {
    value.0.get(index as usize).map(|ch| *ch as u32)
}

pub fn utf32_index(value: &Utf32, index: u64) -> Option<Utf32> {
    value
        .0
        .get(index as usize)
        .map(|ch| Utf32(vec![*ch]))
}

pub fn utf32_chars(value: &Utf32) -> Vec<Utf32> {
    value.0.iter().map(|ch| Utf32(vec![*ch])).collect()
}

// --- Conversions -----------------------------------------------------------

fn ascii_valid(value: &Ascii) -> Option<Vec<char>> {
    if value.0.is_ascii() {
        Some(value.0.chars().collect())
    } else {
        None
    }
}

fn utf16_points(value: &Utf16) -> Option<Vec<char>> {
    let mut out = Vec::new();
    for unit in char::decode_utf16(value.0.iter().copied()) {
        out.push(unit.ok()?);
    }
    Some(out)
}

fn points_to_utf16(points: &[char]) -> Utf16 {
    let mut out = Vec::new();
    for ch in points {
        let mut buf = [0u16; 2];
        out.extend_from_slice(ch.encode_utf16(&mut buf));
    }
    Utf16(out)
}

fn points_to_ascii(points: &[char]) -> Option<Ascii> {
    if points.iter().any(|ch| (*ch as u32) > 0x7f) {
        return None;
    }
    Some(Ascii(points.iter().collect()))
}

pub fn ascii_to_ascii(value: &Ascii) -> Option<Ascii> {
    ascii_valid(value).map(|_| value.clone())
}
pub fn utf8_to_utf8(value: &Utf8) -> Option<Utf8> {
    Some(value.clone())
}
pub fn utf16_to_utf16(value: &Utf16) -> Option<Utf16> {
    Some(value.clone())
}
pub fn utf32_to_utf32(value: &Utf32) -> Option<Utf32> {
    Some(value.clone())
}

pub fn ascii_to_utf8(value: &Ascii) -> Option<Utf8> {
    ascii_valid(value).map(|_| Utf8(value.0.clone()))
}
pub fn ascii_to_utf16(value: &Ascii) -> Option<Utf16> {
    ascii_valid(value).map(|points| points_to_utf16(&points))
}
pub fn ascii_to_utf32(value: &Ascii) -> Option<Utf32> {
    ascii_valid(value).map(|points| Utf32(points))
}
pub fn ascii_to_bytes(value: &Ascii) -> Option<Bytes> {
    ascii_valid(value).map(|_| Bytes(value.0.as_bytes().to_vec()))
}

pub fn utf8_to_ascii(value: &Utf8) -> Option<Ascii> {
    points_to_ascii(&value.0.chars().collect::<Vec<_>>())
}
pub fn utf8_to_utf16(value: &Utf8) -> Option<Utf16> {
    Some(Utf16(value.0.encode_utf16().collect()))
}
pub fn utf8_to_utf32(value: &Utf8) -> Option<Utf32> {
    Some(Utf32(value.0.chars().collect()))
}
pub fn utf8_to_bytes(value: &Utf8) -> Option<Bytes> {
    Some(Bytes(value.0.as_bytes().to_vec()))
}

pub fn utf16_to_utf8(value: &Utf16) -> Option<Utf8> {
    utf16_points(value).map(|points| Utf8(points.iter().collect()))
}
pub fn utf16_to_ascii(value: &Utf16) -> Option<Ascii> {
    utf16_points(value).and_then(|points| points_to_ascii(&points))
}
pub fn utf16_to_utf32(value: &Utf16) -> Option<Utf32> {
    utf16_points(value).map(Utf32)
}
pub fn utf16_to_bytes_le(value: &Utf16) -> Option<Bytes> {
    let mut out = Vec::with_capacity(value.0.len() * 2);
    for unit in &value.0 {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    Some(Bytes(out))
}
pub fn utf16_to_bytes_be(value: &Utf16) -> Option<Bytes> {
    let mut out = Vec::with_capacity(value.0.len() * 2);
    for unit in &value.0 {
        out.extend_from_slice(&unit.to_be_bytes());
    }
    Some(Bytes(out))
}

pub fn utf32_to_utf8(value: &Utf32) -> Option<Utf8> {
    Some(Utf8(value.0.iter().collect()))
}
pub fn utf32_to_ascii(value: &Utf32) -> Option<Ascii> {
    points_to_ascii(&value.0)
}
pub fn utf32_to_utf16(value: &Utf32) -> Option<Utf16> {
    Some(points_to_utf16(&value.0))
}
pub fn utf32_to_bytes_le(value: &Utf32) -> Option<Bytes> {
    let mut out = Vec::with_capacity(value.0.len() * 4);
    for ch in &value.0 {
        out.extend_from_slice(&(*ch as u32).to_le_bytes());
    }
    Some(Bytes(out))
}
pub fn utf32_to_bytes_be(value: &Utf32) -> Option<Bytes> {
    let mut out = Vec::with_capacity(value.0.len() * 4);
    for ch in &value.0 {
        out.extend_from_slice(&(*ch as u32).to_be_bytes());
    }
    Some(Bytes(out))
}

// Infallible encoders used by bytes.from_* namespace calls.
pub fn ascii_bytes_raw(value: &Ascii) -> Bytes {
    Bytes(value.0.as_bytes().to_vec())
}
pub fn utf8_bytes_raw(value: &Utf8) -> Bytes {
    Bytes(value.0.as_bytes().to_vec())
}
pub fn utf16_bytes_le_raw(value: &Utf16) -> Bytes {
    utf16_to_bytes_le(value).unwrap_or_default()
}
pub fn utf16_bytes_be_raw(value: &Utf16) -> Bytes {
    utf16_to_bytes_be(value).unwrap_or_default()
}
pub fn utf32_bytes_le_raw(value: &Utf32) -> Bytes {
    utf32_to_bytes_le(value).unwrap_or_default()
}
pub fn utf32_bytes_be_raw(value: &Utf32) -> Bytes {
    utf32_to_bytes_be(value).unwrap_or_default()
}

pub fn bytes_to_utf8(value: &Bytes) -> Option<Utf8> {
    let value = &value.0;
    std::str::from_utf8(value).ok().map(|text| Utf8(text.to_string()))
}
pub fn bytes_to_ascii(value: &Bytes) -> Option<Ascii> {
    let value = &value.0;
    if value.iter().all(|byte| *byte <= 0x7f) {
        Some(Ascii(value.iter().map(|byte| *byte as char).collect()))
    } else {
        None
    }
}
pub fn bytes_to_utf16_le(value: &Bytes) -> Option<Utf16> {
    let value = &value.0;
    if value.len() % 2 != 0 {
        return None;
    }
    Some(Utf16(
        value
            .chunks_exact(2)
            .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
            .collect(),
    ))
}
pub fn bytes_to_utf16_be(value: &Bytes) -> Option<Utf16> {
    let value = &value.0;
    if value.len() % 2 != 0 {
        return None;
    }
    Some(Utf16(
        value
            .chunks_exact(2)
            .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]))
            .collect(),
    ))
}
pub fn bytes_to_utf32_le(value: &Bytes) -> Option<Utf32> {
    let value = &value.0;
    if value.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::new();
    for chunk in value.chunks_exact(4) {
        let raw = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        out.push(char::from_u32(raw)?);
    }
    Some(Utf32(out))
}
pub fn bytes_to_utf32_be(value: &Bytes) -> Option<Utf32> {
    let value = &value.0;
    if value.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::new();
    for chunk in value.chunks_exact(4) {
        let raw = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        out.push(char::from_u32(raw)?);
    }
    Some(Utf32(out))
}

// --- Full text operations on Utf8 -----------------------------------------

pub fn utf8_len(value: &Utf8) -> u64 {
    value.0.chars().count() as u64
}

pub fn utf8_slice(value: &Utf8, start: u64, end: u64) -> Utf8 {
    let chars: Vec<char> = value.0.chars().collect();
    let (from, to) = clamp_range(chars.len() as u64, start, end);
    Utf8(chars[from..to].iter().collect())
}

pub fn utf8_chars(value: &Utf8) -> Vec<Utf8> {
    value.0.chars().map(|ch| Utf8(ch.to_string())).collect()
}

pub fn utf8_get(value: &Utf8, index: u64) -> Option<u32> {
    value.0.chars().nth(index as usize).map(|ch| ch as u32)
}

pub fn utf8_index(value: &Utf8, index: u64) -> Option<Utf8> {
    value
        .0
        .chars()
        .nth(index as usize)
        .map(|ch| Utf8(ch.to_string()))
}

pub fn utf8_trim(value: &Utf8) -> Utf8 {
    Utf8(
        value
            .0
            .trim_matches(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r'))
            .to_string(),
    )
}
pub fn utf8_lower(value: &Utf8) -> Utf8 {
    Utf8(
        value
            .0
            .chars()
            .map(|ch| {
                if ch.is_ascii_uppercase() {
                    ch.to_ascii_lowercase()
                } else {
                    ch
                }
            })
            .collect(),
    )
}
pub fn utf8_upper(value: &Utf8) -> Utf8 {
    Utf8(
        value
            .0
            .chars()
            .map(|ch| {
                if ch.is_ascii_lowercase() {
                    ch.to_ascii_uppercase()
                } else {
                    ch
                }
            })
            .collect(),
    )
}
fn is_unicode_whitespace(ch: char) -> bool {
    let cp = ch as u32;
    (0x0009..=0x000D).contains(&cp)
        || cp == 0x0020
        || cp == 0x0085
        || cp == 0x00A0
        || cp == 0x1680
        || (0x2000..=0x200A).contains(&cp)
        || matches!(cp, 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000)
}
fn is_blank_line(line: &str) -> bool {
    line.chars().all(is_unicode_whitespace)
}
fn leading_whitespace_count(line: &str) -> usize {
    line.chars().take_while(|ch| is_unicode_whitespace(*ch)).count()
}
pub fn utf8_trim_indent(value: &Utf8) -> Utf8 {
    let mut lines: Vec<&str> = value.0.split('\n').collect();
    if lines.first().is_some_and(|line| line.is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|line| is_blank_line(line)) {
        lines.pop();
    }
    let indent = lines
        .iter()
        .filter(|line| !is_blank_line(line))
        .map(|line| leading_whitespace_count(line))
        .min()
        .unwrap_or(0);
    let out: Vec<String> = lines
        .iter()
        .map(|line| line.chars().skip(indent).collect())
        .collect();
    Utf8(out.join("\n"))
}
pub fn utf8_split(value: &Utf8, separator: &Utf8) -> Vec<Utf8> {
    if separator.0.is_empty() {
        value.0.chars().map(|ch| Utf8(ch.to_string())).collect()
    } else {
        value
            .0
            .split(&separator.0)
            .map(|part| Utf8(part.to_string()))
            .collect()
    }
}
pub fn utf8_starts_with(value: &Utf8, prefix: &Utf8) -> bool {
    value.0.starts_with(&prefix.0)
}
pub fn utf8_ends_with(value: &Utf8, suffix: &Utf8) -> bool {
    value.0.ends_with(&suffix.0)
}
pub fn utf8_contains(value: &Utf8, needle: &Utf8) -> bool {
    value.0.contains(&needle.0)
}
pub fn utf8_replace(value: &Utf8, from: &Utf8, to: &Utf8) -> Utf8 {
    if from.0.is_empty() {
        value.clone()
    } else {
        Utf8(value.0.replace(&from.0, &to.0))
    }
}
pub fn utf8_byte_len(value: &Utf8) -> u64 {
    value.0.len() as u64
}
pub fn utf8_utf16_len(value: &Utf8) -> u64 {
    value.0.encode_utf16().count() as u64
}
pub fn utf8_find(value: &Utf8, needle: &Utf8) -> Option<u64> {
    if needle.0.is_empty() {
        return Some(0);
    }
    value
        .0
        .find(&needle.0)
        .map(|byte_index| value.0[..byte_index].chars().count() as u64)
}
pub fn utf8_lines(value: &Utf8) -> Vec<Utf8> {
    if value.0.is_empty() {
        return Vec::new();
    }
    let mut parts: Vec<&str> = value.0.split('\n').collect();
    if value.0.ends_with('\n') {
        parts.pop();
    }
    parts
        .into_iter()
        .map(|line| Utf8(line.strip_suffix('\r').unwrap_or(line).to_string()))
        .collect()
}
pub fn utf8_repeat(value: &Utf8, count: u64) -> Utf8 {
    if count == 0 || value.0.is_empty() {
        return Utf8(String::new());
    }
    const MAX_REPEAT_BYTES: u64 = (1u64 << 53) - 1;
    let length = value.0.len() as u64;
    if count > MAX_REPEAT_BYTES / length {
        panic!("utf8.repeat length overflow");
    }
    let total = usize::try_from(count * length)
        .ok()
        .filter(|total| *total <= isize::MAX as usize)
        .unwrap_or_else(|| panic!("utf8.repeat length overflow"));
    let count = usize::try_from(count).unwrap_or_else(|_| panic!("utf8.repeat length overflow"));
    let mut out = String::with_capacity(total);
    for _ in 0..count {
        out.push_str(&value.0);
    }
    Utf8(out)
}

pub fn utf8_parse_int(value: &Utf8) -> Option<i64> {
    value
        .0
        .trim_matches(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r'))
        .parse::<i64>()
        .ok()
}

pub fn utf8_join(items: &[Utf8], separator: &Utf8) -> Utf8 {
    let parts: Vec<String> = items.iter().map(|item| item.0.clone()).collect();
    Utf8(parts.join(&separator.0))
}


impl LtBoundary for Ascii {
    fn lt_boundary(self) -> Self {
        Ascii(self.0.chars().map(|ch| if (ch as u32) <= 0x7F { ch } else { '?' }).collect())
    }
}
impl LtBoundary for Utf8 {
    fn lt_boundary(self) -> Self { self }
}
impl LtBoundary for Utf16 {
    fn lt_boundary(self) -> Self { self }
}
impl LtBoundary for Utf32 {
    fn lt_boundary(self) -> Self { self }
}


pub fn hex_encode(value: &Bytes) -> Utf8 {
    let mut out = String::with_capacity(value.0.len() * 2);
    for byte in &value.0 {
        out.push_str(&format!("{byte:02x}"));
    }
    Utf8(out)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn hex_decode(value: &Utf8) -> Option<Bytes> {
    let bytes = value.0.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Some(Bytes(out))
}

const BASE64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(value: &Bytes) -> Utf8 {
    let data = &value.0;
    let mut out = String::with_capacity(((data.len() + 2) / 3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let has1 = chunk.len() > 1;
        let has2 = chunk.len() > 2;
        let b1 = if has1 { chunk[1] } else { 0 };
        let b2 = if has2 { chunk[2] } else { 0 };
        out.push(BASE64_ALPHABET[(b0 >> 2) as usize] as char);
        out.push(BASE64_ALPHABET[(((b0 & 3) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if has1 {
            BASE64_ALPHABET[(((b1 & 15) << 2) | (b2 >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if has2 {
            BASE64_ALPHABET[(b2 & 63) as usize] as char
        } else {
            '='
        });
    }
    Utf8(out)
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

pub fn base64_decode(value: &Utf8) -> Option<Bytes> {
    let bytes = value.0.as_bytes();
    if bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(words_len_helper(bytes.len()));
    for (index, chunk) in bytes.chunks_exact(4).enumerate() {
        let last = index + 1 == bytes.len() / 4;
        let c0 = base64_value(chunk[0])?;
        let c1 = base64_value(chunk[1])?;
        let pad2 = chunk[2] == b'=';
        let pad3 = chunk[3] == b'=';
        if pad2 && !pad3 {
            return None;
        }
        if (pad2 || pad3) && !last {
            return None;
        }
        if pad2 {
            if c1 & 0x0f != 0 {
                return None;
            }
            out.push((c0 << 2) | (c1 >> 4));
            continue;
        }
        let c2 = base64_value(chunk[2])?;
        if pad3 {
            if c2 & 0x03 != 0 {
                return None;
            }
            out.push((c0 << 2) | (c1 >> 4));
            out.push(((c1 & 0x0f) << 4) | (c2 >> 2));
            continue;
        }
        let c3 = base64_value(chunk[3])?;
        out.push((c0 << 2) | (c1 >> 4));
        out.push(((c1 & 0x0f) << 4) | (c2 >> 2));
        out.push(((c2 & 0x03) << 6) | c3);
    }
    Some(Bytes(out))
}

fn words_len_helper(len: usize) -> usize {
    (len / 4) * 3
}

pub fn utf8_parse_bool(value: &Utf8) -> Option<bool> {
    match value
        .0
        .trim_matches(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r'))
    {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

pub fn utf8_parse_i128(value: &Utf8, bits: u32) -> Option<i128> {
    let text = value
        .0
        .trim_matches(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r'));
    if text.is_empty() {
        return None;
    }
    let (negative, body) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    if body.is_empty() || !body.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let significant = body.trim_start_matches('0');
    let digits = if significant.is_empty() { "0" } else { significant };
    if digits.len() > 39 {
        return None;
    }
    let magnitude: u128 = digits.parse().ok()?;
    let max_magnitude = if bits == 128 {
        1u128 << 127
    } else {
        1u128 << (bits - 1)
    };
    if negative {
        if magnitude > max_magnitude {
            return None;
        }
        if magnitude == (1u128 << 127) {
            Some(i128::MIN)
        } else {
            Some(-(magnitude as i128))
        }
    } else if magnitude < max_magnitude {
        Some(magnitude as i128)
    } else {
        None
    }
}

pub fn utf8_parse_u128(value: &Utf8, bits: u32) -> Option<u128> {
    let text = value
        .0
        .trim_matches(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r'));
    if text.is_empty() {
        return None;
    }
    let body = text.strip_prefix('+').unwrap_or(text);
    if body.starts_with('-') || body.is_empty() || !body.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let significant = body.trim_start_matches('0');
    let digits = if significant.is_empty() { "0" } else { significant };
    if digits.len() > 39 {
        return None;
    }
    let magnitude: u128 = digits.parse().ok()?;
    let max = if bits == 128 {
        u128::MAX
    } else {
        (1u128 << bits) - 1
    };
    (magnitude <= max).then_some(magnitude)
}
