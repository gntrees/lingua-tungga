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

// --- Fixed-width integers ---------------------------------------------------

macro_rules! fixed_signed_module {
    ($module:ident, $ty:ty) => {
        pub mod $module {
            use super::super::decimal::NumError;
            pub type Value = $ty;

            pub fn add(a: $ty, b: $ty) -> Result<$ty, NumError> {
                a.checked_add(b).ok_or(NumError::Overflow)
            }
            pub fn sub(a: $ty, b: $ty) -> Result<$ty, NumError> {
                a.checked_sub(b).ok_or(NumError::Overflow)
            }
            pub fn mul(a: $ty, b: $ty) -> Result<$ty, NumError> {
                a.checked_mul(b).ok_or(NumError::Overflow)
            }
            pub fn div(a: $ty, b: $ty) -> Result<$ty, NumError> {
                if b == 0 {
                    return Err(NumError::DivisionByZero);
                }
                if a == <$ty>::MIN && b == -1 {
                    return Err(NumError::Overflow);
                }
                Ok(a / b)
            }
            pub fn rem(a: $ty, b: $ty) -> Result<$ty, NumError> {
                if b == 0 {
                    return Err(NumError::DivisionByZero);
                }
                if a == <$ty>::MIN && b == -1 {
                    return Ok(0);
                }
                Ok(a % b)
            }
            pub fn neg(a: $ty) -> Result<$ty, NumError> {
                a.checked_neg().ok_or(NumError::Overflow)
            }
            pub fn bit_and(a: $ty, b: $ty) -> $ty { a & b }
            pub fn bit_or(a: $ty, b: $ty) -> $ty { a | b }
            pub fn bit_xor(a: $ty, b: $ty) -> $ty { a ^ b }
            pub fn bit_not(a: $ty) -> $ty { !a }
            pub fn shl(a: $ty, count: u64) -> $ty {
                a.wrapping_shl((count % (<$ty>::BITS as u64)) as u32)
            }
            pub fn shr(a: $ty, count: u64) -> $ty {
                a >> ((count % (<$ty>::BITS as u64)) as u32)
            }
        }
    };
}

macro_rules! fixed_unsigned_module {
    ($module:ident, $ty:ty) => {
        pub mod $module {
            use super::super::decimal::NumError;
            pub type Value = $ty;

            pub fn add(a: $ty, b: $ty) -> Result<$ty, NumError> {
                a.checked_add(b).ok_or(NumError::Overflow)
            }
            pub fn sub(a: $ty, b: $ty) -> Result<$ty, NumError> {
                a.checked_sub(b).ok_or(NumError::Overflow)
            }
            pub fn mul(a: $ty, b: $ty) -> Result<$ty, NumError> {
                a.checked_mul(b).ok_or(NumError::Overflow)
            }
            pub fn div(a: $ty, b: $ty) -> Result<$ty, NumError> {
                if b == 0 {
                    return Err(NumError::DivisionByZero);
                }
                Ok(a / b)
            }
            pub fn rem(a: $ty, b: $ty) -> Result<$ty, NumError> {
                if b == 0 {
                    return Err(NumError::DivisionByZero);
                }
                Ok(a % b)
            }
            pub fn neg(a: $ty) -> Result<$ty, NumError> {
                if a == 0 { Ok(0) } else { Err(NumError::Overflow) }
            }
            pub fn bit_and(a: $ty, b: $ty) -> $ty { a & b }
            pub fn bit_or(a: $ty, b: $ty) -> $ty { a | b }
            pub fn bit_xor(a: $ty, b: $ty) -> $ty { a ^ b }
            pub fn bit_not(a: $ty) -> $ty { !a }
            pub fn shl(a: $ty, count: u64) -> $ty {
                a.wrapping_shl((count % (<$ty>::BITS as u64)) as u32)
            }
            pub fn shr(a: $ty, count: u64) -> $ty {
                a >> ((count % (<$ty>::BITS as u64)) as u32)
            }
        }
    };
}

fixed_unsigned_module!(u8, u8);
fixed_unsigned_module!(u16, u16);
fixed_unsigned_module!(u32, u32);
fixed_unsigned_module!(u64, u64);
fixed_unsigned_module!(u128, u128);
fixed_signed_module!(i8, i8);
fixed_signed_module!(i16, i16);
fixed_signed_module!(i32, i32);
fixed_signed_module!(i64, i64);
fixed_signed_module!(i128, i128);
