use super::core::{LtBoundary, LtDisp, LtValidate};

impl<T: LtValidate, E: LtValidate> LtValidate for Result<T, E> {
    fn lt_validate(&self) {
        match self {
            Ok(value) => value.lt_validate(),
            Err(error) => error.lt_validate(),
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

impl<T: LtBoundary, E: LtBoundary> LtBoundary for Result<T, E> {
    fn lt_boundary(self) -> Self {
        match self { Ok(v) => Ok(v.lt_boundary()), Err(e) => Err(e.lt_boundary()) }
    }
}
