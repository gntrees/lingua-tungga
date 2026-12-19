// Validated nominal JSON number lexeme.
use super::core::{LtBoundary, LtDisp, LtValidate};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct JsonNumber(pub String);

impl fmt::Display for JsonNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl LtDisp for JsonNumber {
    fn lt_disp(&self) -> String { self.0.clone() }
}
impl LtValidate for JsonNumber {
    fn lt_validate(&self) {
        assert!(json_number_valid(&self.0), "invalid JsonNumber");
    }
}

pub fn json_number_valid(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut index = 0;
    if index < len && bytes[index] == b'-' {
        index += 1;
    }
    if index >= len {
        return false;
    }
    if bytes[index] == b'0' {
        index += 1;
        if index < len && bytes[index].is_ascii_digit() {
            return false;
        }
    } else if matches!(bytes[index], b'1'..=b'9') {
        index += 1;
        while index < len && bytes[index].is_ascii_digit() {
            index += 1;
        }
    } else {
        return false;
    }
    if index < len && bytes[index] == b'.' {
        index += 1;
        let start = index;
        while index < len && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return false;
        }
    }
    if index < len && matches!(bytes[index], b'e' | b'E') {
        index += 1;
        if index < len && matches!(bytes[index], b'+' | b'-') {
            index += 1;
        }
        let start = index;
        while index < len && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return false;
        }
    }
    index == len
}

pub fn json_number_parse(text: &str) -> Option<JsonNumber> {
    if json_number_valid(text) {
        Some(JsonNumber(text.to_string()))
    } else {
        None
    }
}


impl LtBoundary for JsonNumber {
    fn lt_boundary(self) -> Self {
        assert!(json_number_valid(&self.0), "invalid JsonNumber");
        self
    }
}
