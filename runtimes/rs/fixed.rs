// Checked fixed-width integer operations (all ten types).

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
            pub fn abs(a: $ty) -> Result<$ty, NumError> {
                if a == <$ty>::MIN { Err(NumError::Overflow) } else if a < 0 { Ok(-a) } else { Ok(a) }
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
            pub fn abs(a: $ty) -> Result<$ty, NumError> {
                Ok(a)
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
