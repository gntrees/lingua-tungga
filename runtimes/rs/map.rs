use std::collections::BTreeMap;
use super::core::{LtBoundary, LtDisp, LtValidate};

impl<K: LtValidate + Ord, V: LtValidate> LtValidate for BTreeMap<K, V> {
    fn lt_validate(&self) {
        for (key, value) in self {
            key.lt_validate();
            value.lt_validate();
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

impl<K: LtBoundary + Ord, V: LtBoundary> LtBoundary for BTreeMap<K, V> {
    fn lt_boundary(self) -> Self {
        self.into_iter().map(|(k, v)| (k.lt_boundary(), v.lt_boundary())).collect()
    }
}
