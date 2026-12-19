use std::collections::BTreeSet;
use super::core::{LtBoundary, LtDisp, LtValidate};

impl<T: LtValidate + Ord> LtValidate for BTreeSet<T> {
    fn lt_validate(&self) {
        for value in self {
            value.lt_validate();
        }
    }
}

impl<T: LtDisp + Ord> LtDisp for BTreeSet<T> {
    fn lt_disp(&self) -> String {
        let parts: Vec<String> = self.iter().map(|value| value.lt_disp()).collect();
        format!("Set({})", parts.join(", "))
    }
}

impl<T: LtBoundary + Ord> LtBoundary for BTreeSet<T> {
    fn lt_boundary(self) -> Self { self.into_iter().map(LtBoundary::lt_boundary).collect() }
}
