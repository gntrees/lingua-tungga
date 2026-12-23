use std::cmp::Ordering;
use super::core::{LtBoundary, LtDisp, LtValidate};
use super::utf8::Utf8;

/// Insertion-ordered dictionary. Equality ignores order; display keeps it.
#[derive(Clone, Debug, Default)]
pub struct LtDict<V> {
    pub entries: Vec<(Utf8, V)>,
}

impl<V> LtDict<V> {
    pub fn new() -> Self {
        LtDict { entries: Vec::new() }
    }

    pub fn len(&self) -> u64 {
        self.entries.len() as u64
    }

    pub fn get(&self, key: &Utf8) -> Option<&V> {
        self.entries
            .iter()
            .find(|(entry_key, _)| entry_key == key)
            .map(|(_, value)| value)
    }

    /// Last write wins; the original position is kept.
    pub fn insert(mut self, key: Utf8, value: V) -> Self {
        if let Some(entry) = self.entries.iter_mut().find(|(entry_key, _)| *entry_key == key) {
            entry.1 = value;
        } else {
            self.entries.push((key, value));
        }
        self
    }

    pub fn remove(mut self, key: &Utf8) -> Self {
        self.entries.retain(|(entry_key, _)| entry_key != key);
        self
    }

    /// Clone the value for a read. `DictGet`/`DictContainsKey` are reads, not
    /// removals, so they must not mutate (or consume) the dictionary.
    pub fn get_cloned(&self, key: &Utf8) -> Option<V>
    where
        V: Clone,
    {
        self.get(key).cloned()
    }

    /// Move one entry out. Unlike `remove`, this returns the value and does not
    /// require `V: Clone`, so a generic `DictGet` can use it.
    pub fn take(&mut self, key: &Utf8) -> Option<V> {
        let index = self
            .entries
            .iter()
            .position(|(entry_key, _)| entry_key == key)?;
        Some(self.entries.remove(index).1)
    }

    pub fn keys(&self) -> Vec<Utf8> {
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

impl<V: LtValidate> LtValidate for LtDict<V> {
    fn lt_validate(&self) {
        for (key, value) in &self.entries {
            key.lt_validate();
            value.lt_validate();
        }
    }
}

impl<V: LtDisp> LtDisp for LtDict<V> {
    fn lt_disp(&self) -> String {
        let parts: Vec<String> = self
            .entries
            .iter()
            .map(|(key, value)| format!("{}: {}", key.0, value.lt_disp()))
            .collect();
        format!("Dict({})", parts.join(", "))
    }
}

impl<V: LtBoundary> LtBoundary for LtDict<V> {
    fn lt_boundary(self) -> Self {
        LtDict { entries: self.entries.into_iter().map(|(k, v)| (k, v.lt_boundary())).collect() }
    }
}
