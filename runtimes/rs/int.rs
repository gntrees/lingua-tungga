// Checked Int arithmetic (i64, two's complement).

use super::decimal::NumError;

pub fn int_add(a: i64, b: i64) -> Result<i64, NumError> {
    a.checked_add(b).ok_or(NumError::Overflow)
}

pub fn int_sub(a: i64, b: i64) -> Result<i64, NumError> {
    a.checked_sub(b).ok_or(NumError::Overflow)
}

pub fn int_mul(a: i64, b: i64) -> Result<i64, NumError> {
    a.checked_mul(b).ok_or(NumError::Overflow)
}

pub fn int_div(a: i64, b: i64) -> Result<i64, NumError> {
    if b == 0 {
        return Err(NumError::DivisionByZero);
    }
    a.checked_div(b).ok_or(NumError::Overflow)
}

pub fn int_rem(a: i64, b: i64) -> Result<i64, NumError> {
    if b == 0 {
        return Err(NumError::DivisionByZero);
    }
    if a == i64::MIN && b == -1 {
        return Ok(0);
    }
    a.checked_rem(b).ok_or(NumError::Overflow)
}

pub fn int_neg(a: i64) -> Result<i64, NumError> {
    a.checked_neg().ok_or(NumError::Overflow)
}
