// Unicode-aware string helpers.
pub fn str_slice(value: &str, start: i64, end: i64) -> String {
    let chars: Vec<char> = value.chars().collect();
    let len = chars.len() as i64;
    // A negative index counts from the end, as the managed targets do.
    let start = if start < 0 { start + len } else { start };
    let end = if end < 0 { end + len } else { end };
    let from = start.clamp(0, len);
    let to = end.clamp(0, len);
    if from >= to {
        return String::new();
    }
    chars[from as usize..to as usize].iter().collect()
}

pub fn str_split(value: &str, separator: &str) -> Vec<String> {
    if separator.is_empty() {
        return value.chars().map(String::from).collect();
    }
    value.split(separator).map(String::from).collect()
}

pub fn str_trim_indent(value: &str) -> String {
    let mut lines: Vec<&str> = value.split('\n').collect();
    if lines.first().is_some_and(|line| line.is_empty()) {
        lines.remove(0);
    }
    let indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len().saturating_sub(line.trim_start().len()))
        .min()
        .unwrap_or(0);
    let mut out: Vec<String> = lines
        .iter()
        .map(|line| {
            if line.len() >= indent {
                line[indent..].to_string()
            } else {
                String::new()
            }
        })
        .collect();
    while out.last().is_some_and(|line| line.trim().is_empty()) {
        out.pop();
    }
    out.join("\n")
}

pub fn parse_i64(value: &str) -> Option<i64> {
    value.trim().parse::<i64>().ok()
}

pub fn str_char_at(value: &str, index: i64) -> Option<String> {
    if index < 0 {
        return None;
    }
    value.chars().nth(index as usize).map(String::from)
}
