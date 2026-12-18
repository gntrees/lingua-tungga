use std::collections::BTreeMap;
use super::core::{LtDisp, LtValidate};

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
