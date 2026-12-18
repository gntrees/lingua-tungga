use super::core::{LtDisp, LtValidate};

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
