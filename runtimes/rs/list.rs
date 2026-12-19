use super::core::{LtBoundary, LtDisp, LtValidate};

impl<T: LtValidate> LtValidate for Vec<T> {
    fn lt_validate(&self) {
        for item in self {
            item.lt_validate();
        }
    }
}

impl<T: LtDisp> LtDisp for Vec<T> {
    fn lt_disp(&self) -> String {
        let parts: Vec<String> = self.iter().map(|x| x.lt_disp()).collect();
        format!("List({})", parts.join(", "))
    }
}

impl<T: LtBoundary> LtBoundary for Vec<T> {
    fn lt_boundary(self) -> Self { self.into_iter().map(LtBoundary::lt_boundary).collect() }
}
