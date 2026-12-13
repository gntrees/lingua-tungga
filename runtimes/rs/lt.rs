use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

pub trait LtDisp {
    fn lt_disp(&self) -> String;
}

impl LtDisp for i64 {
    fn lt_disp(&self) -> String { self.to_string() }
}
impl LtDisp for f64 {
    fn lt_disp(&self) -> String { disp_f64(*self) }
}
impl LtDisp for bool {
    fn lt_disp(&self) -> String { self.to_string() }
}
impl LtDisp for String {
    fn lt_disp(&self) -> String { self.clone() }
}
impl LtDisp for str {
    fn lt_disp(&self) -> String { self.to_string() }
}
impl LtDisp for () {
    fn lt_disp(&self) -> String { "()".to_string() }
}
impl<T: LtDisp, const N: usize> LtDisp for [T; N] {
    fn lt_disp(&self) -> String {
        let parts: Vec<String> = self.iter().map(|x| x.lt_disp()).collect();
        format!("Array({})", parts.join(", "))
    }
}
impl<T: LtDisp> LtDisp for Vec<T> {
    fn lt_disp(&self) -> String {
        let parts: Vec<String> = self.iter().map(|x| x.lt_disp()).collect();
        format!("List({})", parts.join(", "))
    }
}
impl<T: LtDisp> LtDisp for Option<T> {
    fn lt_disp(&self) -> String {
        match self {
            None => "None".to_string(),
            Some(value) => format!("Some({})", value.lt_disp()),
        }
    }
}
impl<T: LtDisp, E: LtDisp> LtDisp for Result<T, E> {
    fn lt_disp(&self) -> String {
        match self {
            Ok(value) => format!("Ok({})", value.lt_disp()),
            Err(error) => format!("Err({})", error.lt_disp()),
        }
    }
}
impl<K: LtDisp + Ord, V: LtDisp> LtDisp for BTreeMap<K, V> {
    fn lt_disp(&self) -> String {
        let parts: Vec<String> = self
            .iter()
            .map(|(key, value)| format!("{}: {}", key.lt_disp(), value.lt_disp()))
            .collect();
        format!("Map({})", parts.join(", "))
    }
}
impl<T: LtDisp + Ord> LtDisp for BTreeSet<T> {
    fn lt_disp(&self) -> String {
        let parts: Vec<String> = self.iter().map(|value| value.lt_disp()).collect();
        format!("Set({})", parts.join(", "))
    }
}

pub fn disp_f64(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if value.fract() == 0.0 {
        return format!("{value:.1}");
    }
    format!("{value}")
}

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

pub fn parse_f64(value: &str) -> Option<f64> {
    let parsed = value.trim().parse::<f64>().ok()?;
    if parsed.is_finite() { Some(parsed) } else { None }
}

pub fn str_char_at(value: &str, index: i64) -> Option<String> {
    if index < 0 {
        return None;
    }
    value.chars().nth(index as usize).map(String::from)
}

/// Insertion-ordered dictionary. Equality ignores order; display keeps it.
#[derive(Clone, Debug, Default)]
pub struct LtDict<V> {
    pub entries: Vec<(String, V)>,
}

impl<V> LtDict<V> {
    pub fn new() -> Self {
        LtDict { entries: Vec::new() }
    }

    pub fn len(&self) -> i64 {
        self.entries.len() as i64
    }

    pub fn get(&self, key: &str) -> Option<&V> {
        self.entries
            .iter()
            .find(|(entry_key, _)| entry_key == key)
            .map(|(_, value)| value)
    }

    /// Last write wins; the original position is kept.
    pub fn insert(mut self, key: String, value: V) -> Self {
        if let Some(entry) = self.entries.iter_mut().find(|(entry_key, _)| *entry_key == key) {
            entry.1 = value;
        } else {
            self.entries.push((key, value));
        }
        self
    }

    pub fn remove(mut self, key: &str) -> Self {
        self.entries.retain(|(entry_key, _)| entry_key != key);
        self
    }

    /// Move one entry out. Unlike `remove`, this returns the value and does not
    /// require `V: Clone`, so a generic `DictGet` can use it.
    pub fn take(&mut self, key: &str) -> Option<V> {
        let index = self
            .entries
            .iter()
            .position(|(entry_key, _)| entry_key == key)?;
        Some(self.entries.remove(index).1)
    }

    pub fn keys(&self) -> Vec<String> {
        self.entries.iter().map(|(key, _)| key.clone()).collect()
    }

    pub fn values(&self) -> Vec<V>
    where
        V: Clone,
    {
        self.entries.iter().map(|(_, value)| value.clone()).collect()
    }
}

impl<V: PartialEq> PartialEq for LtDict<V> {
    fn eq(&self, other: &Self) -> bool {
        if self.entries.len() != other.entries.len() {
            return false;
        }
        self.entries
            .iter()
            .all(|(key, value)| other.get(key) == Some(value))
    }
}

impl<V: Eq> Eq for LtDict<V> {}

impl<V: Ord + Clone> PartialOrd for LtDict<V> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<V: Ord + Clone> Ord for LtDict<V> {
    fn cmp(&self, other: &Self) -> Ordering {
        let mut left = self.entries.clone();
        let mut right = other.entries.clone();
        left.sort_by(|a, b| a.0.cmp(&b.0));
        right.sort_by(|a, b| a.0.cmp(&b.0));
        for (a, b) in left.iter().zip(right.iter()) {
            let by_key = a.0.cmp(&b.0);
            if by_key != Ordering::Equal {
                return by_key;
            }
            let by_value = a.1.cmp(&b.1);
            if by_value != Ordering::Equal {
                return by_value;
            }
        }
        left.len().cmp(&right.len())
    }
}

impl<V: LtDisp> LtDisp for LtDict<V> {
    fn lt_disp(&self) -> String {
        let parts: Vec<String> = self
            .entries
            .iter()
            .map(|(key, value)| format!("{key}: {}", value.lt_disp()))
            .collect();
        format!("Dict({})", parts.join(", "))
    }
}
