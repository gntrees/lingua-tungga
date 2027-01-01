// Fixed-width LT integer types, exact values, literals, and checked arithmetic.
//
// This module implements the value-level semantics of `docs/spec.md` §5.1a and
// §8 for U8/U16/U32/U64/U128 and I8/I16/I32/I64/I128: checked `+ - * / %`
// and unary `-`, truncating division, dividend-signed remainder, MIN/-1
// overflow for division, and `MIN % -1 == Ok(0)`.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IntType {
    U8,
    U16,
    U32,
    U64,
    U128,
    I8,
    I16,
    I32,
    I64,
    I128,
}

impl IntType {
    pub fn from_name(name: &str) -> Option<IntType> {
        Some(match name {
            "U8" => IntType::U8,
            "U16" => IntType::U16,
            "U32" => IntType::U32,
            "U64" => IntType::U64,
            "U128" => IntType::U128,
            "I8" => IntType::I8,
            "I16" => IntType::I16,
            "I32" => IntType::I32,
            "I64" => IntType::I64,
            "I128" => IntType::I128,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            IntType::U8 => "U8",
            IntType::U16 => "U16",
            IntType::U32 => "U32",
            IntType::U64 => "U64",
            IntType::U128 => "U128",
            IntType::I8 => "I8",
            IntType::I16 => "I16",
            IntType::I32 => "I32",
            IntType::I64 => "I64",
            IntType::I128 => "I128",
        }
    }

    pub fn is_signed(self) -> bool {
        matches!(
            self,
            IntType::I8 | IntType::I16 | IntType::I32 | IntType::I64 | IntType::I128
        )
    }

    pub fn bits(self) -> u32 {
        match self {
            IntType::U8 | IntType::I8 => 8,
            IntType::U16 | IntType::I16 => 16,
            IntType::U32 | IntType::I32 => 32,
            IntType::U64 | IntType::I64 => 64,
            IntType::U128 | IntType::I128 => 128,
        }
    }

    /// Minimum value of a signed type (or 0 for unsigned types).
    pub fn min_i128(self) -> i128 {
        if !self.is_signed() {
            return 0;
        }
        let bits = self.bits();
        if bits == 128 {
            i128::MIN
        } else {
            -(1i128 << (bits - 1))
        }
    }

    /// Maximum value as i128; `None` for U128 (whose max exceeds i128::MAX).
    pub fn max_i128(self) -> Option<i128> {
        let bits = self.bits();
        if self.is_signed() {
            if bits == 128 {
                Some(i128::MAX)
            } else {
                Some((1i128 << (bits - 1)) - 1)
            }
        } else if bits == 128 {
            None
        } else {
            Some((1i128 << bits) - 1)
        }
    }

    pub fn max_u128(self) -> Option<u128> {
        if self.is_signed() {
            None
        } else {
            let bits = self.bits();
            Some(if bits == 128 {
                u128::MAX
            } else {
                (1u128 << bits) - 1
            })
        }
    }

    /// Symbolic bounds usable by the i128-rational solver. 128-bit types have
    /// a bound whose magnitude does not fit safely in i128 intermediate
    /// arithmetic, so they return `None` and symbolic overflow checks degrade
    /// to `unknown` rather than risking overflow/panic in the solver.
    pub fn symbolic_bounds(self) -> Option<(i128, i128)> {
        if self.bits() == 128 {
            return None;
        }
        if self.is_signed() {
            self.max_i128().map(|max| (self.min_i128(), max))
        } else {
            self.max_i128().map(|max| (0, max))
        }
    }

    pub fn contains_i128(self, v: i128) -> bool {
        if self.is_signed() {
            v >= self.min_i128() && self.max_i128().map(|m| v <= m).unwrap_or(false)
        } else {
            v >= 0 && self.max_i128().map(|m| v <= m).unwrap_or(true)
        }
    }

    pub fn contains_u128(self, v: u128) -> bool {
        if self.is_signed() {
            false
        } else {
            v <= self.max_u128().unwrap_or(u128::MAX)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumError {
    DivisionByZero,
    Overflow,
    ScaleOverflow,
    NonTerminating,
}

impl NumError {
    pub fn as_str(self) -> &'static str {
        match self {
            NumError::DivisionByZero => "DivisionByZero",
            NumError::Overflow => "Overflow",
            NumError::ScaleOverflow => "ScaleOverflow",
            NumError::NonTerminating => "NonTerminating",
        }
    }
}

impl fmt::Display for NumError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Exact runtime value of a fixed-width integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntValue {
    Signed(i128),
    Unsigned(u128),
}

impl IntValue {
    pub fn as_i128(self) -> Option<i128> {
        match self {
            IntValue::Signed(v) => Some(v),
            IntValue::Unsigned(v) => i128::try_from(v).ok(),
        }
    }

    pub fn as_u128(self) -> Option<u128> {
        match self {
            IntValue::Unsigned(v) => Some(v),
            IntValue::Signed(v) => u128::try_from(v).ok(),
        }
    }

    pub fn is_signed(self) -> bool {
        matches!(self, IntValue::Signed(_))
    }

    pub fn to_string_radix10(self) -> String {
        match self {
            IntValue::Signed(v) => v.to_string(),
            IntValue::Unsigned(v) => v.to_string(),
        }
    }
}

impl fmt::Display for IntValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IntValue::Signed(v) => write!(f, "{}", v),
            IntValue::Unsigned(v) => write!(f, "{}", v),
        }
    }
}

fn check_signed(ty: IntType, v: i128) -> Result<IntValue, NumError> {
    if ty.is_signed() && ty.contains_i128(v) {
        Ok(IntValue::Signed(v))
    } else {
        Err(NumError::Overflow)
    }
}

fn check_unsigned(ty: IntType, v: u128) -> Result<IntValue, NumError> {
    if !ty.is_signed() && ty.contains_u128(v) {
        Ok(IntValue::Unsigned(v))
    } else {
        Err(NumError::Overflow)
    }
}

fn signed_pair(ty: IntType, a: IntValue, b: IntValue) -> Result<(i128, i128), NumError> {
    if !ty.is_signed() {
        return Err(NumError::Overflow);
    }
    match (a, b) {
        (IntValue::Signed(x), IntValue::Signed(y)) => Ok((x, y)),
        _ => Err(NumError::Overflow),
    }
}

fn unsigned_pair(ty: IntType, a: IntValue, b: IntValue) -> Result<(u128, u128), NumError> {
    if ty.is_signed() {
        return Err(NumError::Overflow);
    }
    match (a, b) {
        (IntValue::Unsigned(x), IntValue::Unsigned(y)) => Ok((x, y)),
        _ => Err(NumError::Overflow),
    }
}

pub fn checked_add(ty: IntType, a: IntValue, b: IntValue) -> Result<IntValue, NumError> {
    if ty.is_signed() {
        let (x, y) = signed_pair(ty, a, b)?;
        let r = x.checked_add(y).ok_or(NumError::Overflow)?;
        check_signed(ty, r)
    } else {
        let (x, y) = unsigned_pair(ty, a, b)?;
        let r = x.checked_add(y).ok_or(NumError::Overflow)?;
        check_unsigned(ty, r)
    }
}

pub fn checked_sub(ty: IntType, a: IntValue, b: IntValue) -> Result<IntValue, NumError> {
    if ty.is_signed() {
        let (x, y) = signed_pair(ty, a, b)?;
        let r = x.checked_sub(y).ok_or(NumError::Overflow)?;
        check_signed(ty, r)
    } else {
        let (x, y) = unsigned_pair(ty, a, b)?;
        let r = x.checked_sub(y).ok_or(NumError::Overflow)?;
        check_unsigned(ty, r)
    }
}

pub fn checked_mul(ty: IntType, a: IntValue, b: IntValue) -> Result<IntValue, NumError> {
    if ty.is_signed() {
        let (x, y) = signed_pair(ty, a, b)?;
        let r = x.checked_mul(y).ok_or(NumError::Overflow)?;
        check_signed(ty, r)
    } else {
        let (x, y) = unsigned_pair(ty, a, b)?;
        let r = x.checked_mul(y).ok_or(NumError::Overflow)?;
        check_unsigned(ty, r)
    }
}

pub fn checked_div(ty: IntType, a: IntValue, b: IntValue) -> Result<IntValue, NumError> {
    if ty.is_signed() {
        let (x, y) = signed_pair(ty, a, b)?;
        if y == 0 {
            return Err(NumError::DivisionByZero);
        }
        if x == ty.min_i128() && y == -1 {
            return Err(NumError::Overflow);
        }
        // Rust integer division truncates toward zero, matching LT §8.
        let r = x.checked_div(y).ok_or(NumError::Overflow)?;
        check_signed(ty, r)
    } else {
        let (x, y) = unsigned_pair(ty, a, b)?;
        if y == 0 {
            return Err(NumError::DivisionByZero);
        }
        let r = x.checked_div(y).ok_or(NumError::Overflow)?;
        check_unsigned(ty, r)
    }
}

pub fn checked_rem(ty: IntType, a: IntValue, b: IntValue) -> Result<IntValue, NumError> {
    if ty.is_signed() {
        let (x, y) = signed_pair(ty, a, b)?;
        if y == 0 {
            return Err(NumError::DivisionByZero);
        }
        // `MIN % -1 == Ok(0)` (and any x % -1 == 0); avoid Rust's MIN%-1 panic.
        if y == -1 {
            return check_signed(ty, 0).map(|_| IntValue::Signed(0));
        }
        let r = x.checked_rem(y).ok_or(NumError::Overflow)?;
        check_signed(ty, r)
    } else {
        let (x, y) = unsigned_pair(ty, a, b)?;
        if y == 0 {
            return Err(NumError::DivisionByZero);
        }
        let r = x.checked_rem(y).ok_or(NumError::Overflow)?;
        check_unsigned(ty, r)
    }
}

pub fn checked_neg(ty: IntType, a: IntValue) -> Result<IntValue, NumError> {
    if ty.is_signed() {
        let x = match a {
            IntValue::Signed(v) => v,
            IntValue::Unsigned(_) => return Err(NumError::Overflow),
        };
        if x == ty.min_i128() {
            return Err(NumError::Overflow);
        }
        check_signed(ty, -x)
    } else {
        let x = match a {
            IntValue::Unsigned(v) => v,
            IntValue::Signed(_) => return Err(NumError::Overflow),
        };
        if x == 0 {
            Ok(IntValue::Unsigned(0))
        } else {
            Err(NumError::Overflow)
        }
    }
}

/// A decimal integer literal with sign-magnitude representation so both
/// `I128::MIN` and `U128::MAX` parse losslessly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntLit {
    pub neg: bool,
    pub mag: u128,
}

impl IntLit {
    pub fn from_i64(v: i64) -> Self {
        IntLit::from_i128(v as i128)
    }

    pub fn from_i128(v: i128) -> Self {
        if v < 0 {
            if v == i128::MIN {
                IntLit {
                    neg: true,
                    mag: (i128::MAX as u128) + 1,
                }
            } else {
                IntLit {
                    neg: true,
                    mag: (-v) as u128,
                }
            }
        } else {
            IntLit {
                neg: false,
                mag: v as u128,
            }
        }
    }

    pub fn parse_decimal(s: &str) -> Option<Self> {
        let (neg, digits) = if let Some(rest) = s.strip_prefix('-') {
            (true, rest)
        } else if let Some(rest) = s.strip_prefix('+') {
            (false, rest)
        } else {
            (false, s)
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mag: u128 = digits.parse().ok()?;
        Some(IntLit {
            neg: neg && mag != 0,
            mag,
        })
    }

    pub fn is_negative(self) -> bool {
        self.neg && self.mag != 0
    }

    pub fn negate(self) -> Option<Self> {
        if self.mag == 0 {
            return Some(IntLit { neg: false, mag: 0 });
        }
        // Magnitudes up to 2^128-1 are representable; negative 2^128 overflows.
        let mag = self.mag;
        if self.neg && mag == (1u128 << 127) {
            // -(2^127) == i128::MIN fits; represented fine either way.
        }
        Some(IntLit {
            neg: !self.neg,
            mag,
        })
    }

    pub fn to_i128(self) -> Option<i128> {
        if self.neg {
            if self.mag == (1u128 << 127) {
                Some(i128::MIN)
            } else if self.mag <= i128::MAX as u128 {
                Some(-(self.mag as i128))
            } else {
                None
            }
        } else if self.mag <= i128::MAX as u128 {
            Some(self.mag as i128)
        } else {
            None
        }
    }

    pub fn to_i64(self) -> Option<i64> {
        self.to_i128().and_then(|v| i64::try_from(v).ok())
    }

    pub fn to_u128(self) -> Option<u128> {
        if self.neg {
            None
        } else {
            Some(self.mag)
        }
    }

    pub fn to_f64(self) -> f64 {
        let m = self.mag as f64;
        if self.neg {
            -m
        } else {
            m
        }
    }

    pub fn fits_type(self, ty: IntType) -> bool {
        if ty.is_signed() {
            self.to_i128().map(|v| ty.contains_i128(v)).unwrap_or(false)
        } else {
            self.to_u128().map(|v| ty.contains_u128(v)).unwrap_or(false)
        }
    }

    pub fn to_typed_value(self, ty: IntType) -> Option<IntValue> {
        if !self.fits_type(ty) {
            return None;
        }
        if ty.is_signed() {
            self.to_i128().map(IntValue::Signed)
        } else {
            self.to_u128().map(IntValue::Unsigned)
        }
    }
}

impl fmt::Display for IntLit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.neg && self.mag != 0 {
            write!(f, "-{}", self.mag)
        } else {
            write!(f, "{}", self.mag)
        }
    }
}
