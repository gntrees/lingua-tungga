use super::core::{LtBoundary, LtDisp, LtValidate};

impl<T: LtValidate, const N: usize> LtValidate for [T; N] {
    fn lt_validate(&self) {
        for item in self {
            item.lt_validate();
        }
    }
}

impl<T: LtDisp, const N: usize> LtDisp for [T; N] {
    fn lt_disp(&self) -> String {
        let parts: Vec<String> = self.iter().map(|x| x.lt_disp()).collect();
        format!("Array({})", parts.join(", "))
    }
}

impl<T: LtBoundary, const N: usize> LtBoundary for [T; N] {
    fn lt_boundary(self) -> Self { self.map(LtBoundary::lt_boundary) }
}
