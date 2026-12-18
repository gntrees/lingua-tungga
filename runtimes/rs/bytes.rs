use super::core::{LtDisp, LtValidate};

impl LtValidate for u8 {}

impl LtDisp for Vec<u8> {
    fn lt_disp(&self) -> String {
        let parts: Vec<String> = self.iter().map(|byte| byte.to_string()).collect();
        format!("Bytes({})", parts.join(", "))
    }
}

pub fn bytes_empty() -> Vec<u8> {
    Vec::new()
}

pub fn bytes_from_str(value: &str) -> Vec<u8> {
    value.as_bytes().to_vec()
}

pub fn bytes_to_str(value: &[u8]) -> Option<String> {
    if value.contains(&0) {
        return None;
    }
    std::str::from_utf8(value).ok().map(str::to_string)
}

pub fn bytes_len(value: &[u8]) -> i64 {
    value.len() as i64
}

pub fn bytes_get(value: &[u8], index: i64) -> Option<i64> {
    if index < 0 || (index as usize) >= value.len() {
        None
    } else {
        Some(value[index as usize] as i64)
    }
}

pub fn bytes_slice(value: &[u8], start: i64, end: i64) -> Vec<u8> {
    let len = value.len() as i64;
    let from = if start < 0 { start.saturating_add(len) } else { start }.clamp(0, len);
    let to = if end < 0 { end.saturating_add(len) } else { end }.clamp(0, len);
    if from >= to {
        return Vec::new();
    }
    value[from as usize..to as usize].to_vec()
}

pub fn bytes_concat(left: &[u8], right: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(left.len() + right.len());
    out.extend_from_slice(left);
    out.extend_from_slice(right);
    out
}
