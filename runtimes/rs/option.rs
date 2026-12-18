use super::core::{LtDisp, LtValidate};

impl<T: LtValidate> LtValidate for Option<T> {
    fn lt_validate(&self) {
        if let Some(value) = self {
            value.lt_validate();
        }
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
