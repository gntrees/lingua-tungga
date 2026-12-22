use std::cmp::Ordering;
use std::fmt;

use super::core::{LtBoundary, LtDisp, LtValidate};

const MAX_SCALE: u8 = 28;
const MAX_SCALE_I64: i64 = 28;
const LIMBS: usize = 8;

const fn build_pow10() -> [i128; MAX_SCALE as usize + 1] {
    let mut table = [1i128; MAX_SCALE as usize + 1];
    let mut index = 1;
    while index < table.len() {
        table[index] = table[index - 1] * 10;
        index += 1;
    }
    table
}

const POW10: [i128; MAX_SCALE as usize + 1] = build_pow10();

#[derive(Clone, Copy, Debug)]
pub struct DecimalDynamic {
    pub coef: i128,
    pub scale: u8,
}

impl DecimalDynamic {
    /// Trusted constructor for validated literals and runtime results.
    pub const fn new(coef: i128, scale: u8) -> Self {
        DecimalDynamic { coef, scale }
    }

    pub const fn try_new(coef: i128, scale: u8) -> Option<Self> {
        if scale <= MAX_SCALE {
            Some(DecimalDynamic { coef, scale })
        } else {
            None
        }
    }

    pub const fn validate(&self) -> bool {
        self.scale <= MAX_SCALE
    }

    pub const fn coef(&self) -> i128 {
        self.coef
    }

    pub const fn scale(&self) -> u8 {
        self.scale
    }
}

impl LtValidate for DecimalDynamic {
    fn lt_validate(&self) {
        assert!(self.validate(), "DecimalDynamic scale out of range");
    }
}

impl LtDisp for DecimalDynamic {
    fn lt_disp(&self) -> String {
        format_decimal(self)
    }
}

impl fmt::Display for DecimalDynamic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&format_decimal(self))
    }
}

impl PartialEq for DecimalDynamic {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for DecimalDynamic {}

impl PartialOrd for DecimalDynamic {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for DecimalDynamic {
    fn cmp(&self, other: &Self) -> Ordering {
        if self.scale == other.scale {
            return self.coef.cmp(&other.coef);
        }
        let scale = self.scale.max(other.scale);
        let left = Big::from_i128(self.coef).mul(&Big::pow10((scale - self.scale) as usize));
        let right = Big::from_i128(other.coef).mul(&Big::pow10((scale - other.scale) as usize));
        left.cmp_signed(&right)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NumError {
    DivisionByZero,
    Overflow,
    ScaleOverflow,
    NonTerminating,
}

impl LtValidate for NumError {}

impl LtDisp for NumError {
    fn lt_disp(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for NumError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NumError::DivisionByZero => "NumError.DivisionByZero",
            NumError::Overflow => "NumError.Overflow",
            NumError::ScaleOverflow => "NumError.ScaleOverflow",
            NumError::NonTerminating => "NumError.NonTerminating",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rounding {
    HalfEven,
    HalfUp,
    Trunc,
    Floor,
    Ceil,
}

impl LtValidate for Rounding {}

impl LtDisp for Rounding {
    fn lt_disp(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for Rounding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Rounding::HalfEven => "Rounding.HalfEven",
            Rounding::HalfUp => "Rounding.HalfUp",
            Rounding::Trunc => "Rounding.Trunc",
            Rounding::Floor => "Rounding.Floor",
            Rounding::Ceil => "Rounding.Ceil",
        })
    }
}

fn format_decimal(value: &DecimalDynamic) -> String {
    if value.scale == 0 {
        return value.coef.to_string();
    }
    let negative = value.coef < 0;
    let digits = value.coef.unsigned_abs().to_string();
    let scale = value.scale as usize;
    let padded = if digits.len() <= scale {
        let mut text = String::with_capacity(scale + 1);
        for _ in 0..(scale + 1 - digits.len()) {
            text.push('0');
        }
        text.push_str(&digits);
        text
    } else {
        digits
    };
    let split = padded.len() - scale;
    let mut out = String::with_capacity(padded.len() + 2);
    if negative {
        out.push('-');
    }
    out.push_str(&padded[..split]);
    out.push('.');
    out.push_str(&padded[split..]);
    out
}

pub fn decimal_from_int(value: i64) -> DecimalDynamic {
    DecimalDynamic::new(value as i128, 0)
}

pub fn decimal_to_int(value: DecimalDynamic) -> Option<i64> {
    if value.scale > MAX_SCALE {
        return None;
    }
    let parsed = if value.scale == 0 {
        value.coef
    } else {
        let divisor = POW10[value.scale as usize];
        if value.coef % divisor != 0 {
            return None;
        }
        value.coef / divisor
    };
    if parsed < i64::MIN as i128 || parsed > i64::MAX as i128 {
        None
    } else {
        Some(parsed as i64)
    }
}

pub fn decimal_scale(value: DecimalDynamic) -> i64 {
    value.scale as i64
}

fn aligned_coef(value: DecimalDynamic, scale: u8) -> Big {
    Big::from_i128(value.coef).mul(&Big::pow10((scale - value.scale) as usize))
}

pub fn decimal_add(left: DecimalDynamic, right: DecimalDynamic) -> Result<DecimalDynamic, NumError> {
    let scale = left.scale.max(right.scale);
    let coef = aligned_coef(left, scale).add(&aligned_coef(right, scale));
    match coef.to_i128() {
        Some(coef) => Ok(DecimalDynamic::new(coef, scale)),
        None => Err(NumError::Overflow),
    }
}

pub fn decimal_sub(left: DecimalDynamic, right: DecimalDynamic) -> Result<DecimalDynamic, NumError> {
    let scale = left.scale.max(right.scale);
    let coef = aligned_coef(left, scale).sub(&aligned_coef(right, scale));
    match coef.to_i128() {
        Some(coef) => Ok(DecimalDynamic::new(coef, scale)),
        None => Err(NumError::Overflow),
    }
}

pub fn decimal_mul(left: DecimalDynamic, right: DecimalDynamic) -> Result<DecimalDynamic, NumError> {
    let scale = left.scale as u16 + right.scale as u16;
    if scale > MAX_SCALE as u16 {
        return Err(NumError::ScaleOverflow);
    }
    let coef = Big::from_i128(left.coef).mul(&Big::from_i128(right.coef));
    match coef.to_i128() {
        Some(coef) => Ok(DecimalDynamic::new(coef, scale as u8)),
        None => Err(NumError::Overflow),
    }
}

pub fn decimal_div(left: DecimalDynamic, right: DecimalDynamic) -> Result<DecimalDynamic, NumError> {
    if right.coef == 0 {
        return Err(NumError::DivisionByZero);
    }
    let start = left.scale.max(right.scale);
    if left.coef == 0 {
        return Ok(DecimalDynamic::new(0, start));
    }
    let mut numerator = if right.scale >= left.scale {
        Big::from_i128(left.coef).mul(&Big::pow10((right.scale - left.scale) as usize))
    } else {
        Big::from_i128(left.coef)
    };
    let mut denominator = if right.scale >= left.scale {
        Big::from_i128(right.coef)
    } else {
        Big::from_i128(right.coef).mul(&Big::pow10((left.scale - right.scale) as usize))
    };
    if denominator.is_negative() {
        numerator = numerator.neg();
        denominator = denominator.neg();
    }
    let negative = numerator.is_negative();
    let numerator = numerator.abs();
    let common = gcd_big(&numerator, &denominator);
    let numerator = numerator.div_exact_abs(&common);
    let denominator = denominator.div_exact_abs(&common);

    let mut rest = denominator;
    let mut twos = 0usize;
    while rest.is_even() {
        rest = rest.div_small(2).0;
        twos += 1;
    }
    let mut fives = 0usize;
    loop {
        let (quotient, remainder) = rest.div_small(5);
        if remainder != 0 {
            break;
        }
        rest = quotient;
        fives += 1;
    }
    if rest.cmp_abs(&Big::one()) != Ordering::Equal {
        return Err(NumError::NonTerminating);
    }
    let required = twos.max(fives);
    let scale = (start as usize).max(required);
    if scale > MAX_SCALE as usize {
        return Err(NumError::ScaleOverflow);
    }
    let scaled = numerator.mul(&Big::pow10(scale));
    let (mut coefficient, remainder) = scaled.div_rem_abs(&denominator);
    debug_assert!(remainder.is_zero());
    if negative {
        coefficient = coefficient.neg();
    }
    match coefficient.to_i128() {
        Some(coef) => Ok(DecimalDynamic::new(coef, scale as u8)),
        None => Err(NumError::Overflow),
    }
}

pub fn decimal_rem(left: DecimalDynamic, right: DecimalDynamic) -> Result<DecimalDynamic, NumError> {
    if right.coef == 0 {
        return Err(NumError::DivisionByZero);
    }
    let scale = left.scale.max(right.scale);
    let left_aligned = aligned_coef(left, scale);
    let right_aligned = aligned_coef(right, scale);
    let left_fit = left_aligned.to_i128();
    let right_fit = right_aligned.to_i128();
    if left_fit.is_none() || right_fit.is_none() {
        return Err(NumError::Overflow);
    }
    let (_, remainder) = left_aligned.abs().div_rem_abs(&right_aligned.abs());
    let mut coefficient = remainder;
    if left.coef < 0 {
        coefficient = coefficient.neg();
    }
    match coefficient.to_i128() {
        Some(coef) => Ok(DecimalDynamic::new(coef, scale)),
        None => Err(NumError::Overflow),
    }
}

pub fn decimal_neg(value: DecimalDynamic) -> Result<DecimalDynamic, NumError> {
    if value.coef == i128::MIN {
        return Err(NumError::Overflow);
    }
    Ok(DecimalDynamic::new(-value.coef, value.scale))
}

pub fn decimal_abs(value: DecimalDynamic) -> Result<DecimalDynamic, NumError> {
    if value.coef == i128::MIN {
        return Err(NumError::Overflow);
    }
    Ok(DecimalDynamic::new(value.coef.abs(), value.scale))
}

fn validate_scale(scale: i64) -> Option<u8> {
    if (0..=MAX_SCALE_I64).contains(&scale) {
        Some(scale as u8)
    } else {
        None
    }
}

fn rounded_coefficient(num: &Big, den: &Big, scale: u8, mode: Rounding) -> Big {
    let scaled = num.mul(&Big::pow10(scale as usize));
    if scaled.is_zero() {
        return Big::zero();
    }
    let negative = scaled.is_negative();
    let magnitude = scaled.abs();
    let (quotient, remainder) = magnitude.div_rem_abs(den);
    if remainder.is_zero() {
        return if negative { quotient.neg() } else { quotient };
    }
    let rounded = match mode {
        Rounding::Trunc => quotient,
        Rounding::Floor => {
            if negative {
                quotient.add(&Big::one())
            } else {
                quotient
            }
        }
        Rounding::Ceil => {
            if negative {
                quotient
            } else {
                quotient.add(&Big::one())
            }
        }
        Rounding::HalfEven => {
            let twice = remainder.add(&remainder);
            match twice.cmp_abs(den) {
                Ordering::Less => quotient,
                Ordering::Greater => quotient.add(&Big::one()),
                Ordering::Equal => {
                    if quotient.is_odd() {
                        quotient.add(&Big::one())
                    } else {
                        quotient
                    }
                }
            }
        }
        Rounding::HalfUp => {
            let twice = remainder.add(&remainder);
            if twice.cmp_abs(den) != Ordering::Less {
                quotient.add(&Big::one())
            } else {
                quotient
            }
        }
    };
    if negative {
        rounded.neg()
    } else {
        rounded
    }
}

fn rounded_decimal(coefficient: Big, scale: u8) -> Result<DecimalDynamic, NumError> {
    match coefficient.to_i128() {
        Some(coef) => Ok(DecimalDynamic::new(coef, scale)),
        None => Err(NumError::Overflow),
    }
}

pub fn decimal_round(value: DecimalDynamic, scale: i64, mode: Rounding) -> Result<DecimalDynamic, NumError> {
    let target = match validate_scale(scale) {
        Some(target) => target,
        None => return Err(NumError::ScaleOverflow),
    };
    if value.scale == target {
        return Ok(DecimalDynamic::new(value.coef, target));
    }
    if value.scale < target {
        let coef = Big::from_i128(value.coef).mul(&Big::pow10((target - value.scale) as usize));
        return rounded_decimal(coef, target);
    }
    let denominator = Big::pow10((value.scale - target) as usize);
    let coefficient = rounded_coefficient(&Big::from_i128(value.coef), &denominator, 0, mode);
    rounded_decimal(coefficient, target)
}

pub fn decimal_add_round(
    left: DecimalDynamic,
    right: DecimalDynamic,
    scale: i64,
    mode: Rounding,
) -> Result<DecimalDynamic, NumError> {
    let target = match validate_scale(scale) {
        Some(target) => target,
        None => return Err(NumError::ScaleOverflow),
    };
    let common = left.scale.max(right.scale);
    let num = aligned_coef(left, common).add(&aligned_coef(right, common));
    let denominator = Big::pow10(common as usize);
    let coefficient = rounded_coefficient(&num, &denominator, target, mode);
    rounded_decimal(coefficient, target)
}

pub fn decimal_sub_round(
    left: DecimalDynamic,
    right: DecimalDynamic,
    scale: i64,
    mode: Rounding,
) -> Result<DecimalDynamic, NumError> {
    let target = match validate_scale(scale) {
        Some(target) => target,
        None => return Err(NumError::ScaleOverflow),
    };
    let common = left.scale.max(right.scale);
    let num = aligned_coef(left, common).sub(&aligned_coef(right, common));
    let denominator = Big::pow10(common as usize);
    let coefficient = rounded_coefficient(&num, &denominator, target, mode);
    rounded_decimal(coefficient, target)
}

pub fn decimal_mul_round(
    left: DecimalDynamic,
    right: DecimalDynamic,
    scale: i64,
    mode: Rounding,
) -> Result<DecimalDynamic, NumError> {
    let target = match validate_scale(scale) {
        Some(target) => target,
        None => return Err(NumError::ScaleOverflow),
    };
    let num = Big::from_i128(left.coef).mul(&Big::from_i128(right.coef));
    let denominator = Big::pow10(left.scale as usize + right.scale as usize);
    let coefficient = rounded_coefficient(&num, &denominator, target, mode);
    rounded_decimal(coefficient, target)
}

pub fn decimal_div_round(
    left: DecimalDynamic,
    right: DecimalDynamic,
    scale: i64,
    mode: Rounding,
) -> Result<DecimalDynamic, NumError> {
    let target = match validate_scale(scale) {
        Some(target) => target,
        None => return Err(NumError::ScaleOverflow),
    };
    if right.coef == 0 {
        return Err(NumError::DivisionByZero);
    }
    let mut num = Big::from_i128(left.coef).mul(&Big::pow10(right.scale as usize));
    let mut denominator = Big::from_i128(right.coef).mul(&Big::pow10(left.scale as usize));
    if denominator.is_negative() {
        num = num.neg();
        denominator = denominator.neg();
    }
    let coefficient = rounded_coefficient(&num, &denominator, target, mode);
    rounded_decimal(coefficient, target)
}

fn parse_u128_digits(digits: &str) -> Option<u128> {
    let mut value = 0u128;
    for byte in digits.bytes() {
        let digit = (byte - b'0') as u128;
        value = value.checked_mul(10)?.checked_add(digit)?;
    }
    Some(value)
}

fn signed_coefficient(negative: bool, magnitude: u128) -> Option<i128> {
    if negative {
        if magnitude > (1u128 << 127) {
            None
        } else if magnitude == (1u128 << 127) {
            Some(i128::MIN)
        } else {
            Some(-(magnitude as i128))
        }
    } else if magnitude > i128::MAX as u128 {
        None
    } else {
        Some(magnitude as i128)
    }
}

pub fn decimal_parse(text: &str) -> Option<DecimalDynamic> {
    const EXPONENT_CAP: i128 = 1_000_000_000_000;
    let bytes = text.as_bytes();
    let len = bytes.len();
    if len == 0 {
        return None;
    }
    let mut index = 0usize;
    let mut negative = false;
    match bytes[0] {
        b'+' => index = 1,
        b'-' => {
            negative = true;
            index = 1;
        }
        _ => {}
    }
    let int_start = index;
    while index < len && bytes[index].is_ascii_digit() {
        index += 1;
    }
    if index == int_start {
        return None;
    }
    let int_part = &text[int_start..index];
    let mut frac_part = "";
    if index < len && bytes[index] == b'.' {
        index += 1;
        let frac_start = index;
        while index < len && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == frac_start {
            return None;
        }
        frac_part = &text[frac_start..index];
    }
    let mut exponent: i128 = 0;
    if index < len && (bytes[index] == b'e' || bytes[index] == b'E') {
        index += 1;
        let mut exp_negative = false;
        if index < len && (bytes[index] == b'+' || bytes[index] == b'-') {
            exp_negative = bytes[index] == b'-';
            index += 1;
        }
        let exp_start = index;
        while index < len && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == exp_start {
            return None;
        }
        let exp_text = &text[exp_start..index];
        let trimmed = exp_text.trim_start_matches('0');
        let magnitude = if trimmed.is_empty() {
            0
        } else if trimmed.len() > 12 {
            EXPONENT_CAP
        } else {
            trimmed.parse::<i128>().ok()?
        };
        exponent = if exp_negative { -magnitude } else { magnitude };
    }
    if index != len {
        return None;
    }
    let scale = frac_part.len() as i128 - exponent;
    let mut combined = String::with_capacity(int_part.len() + frac_part.len());
    combined.push_str(int_part);
    combined.push_str(frac_part);
    let digits = combined.trim_start_matches('0');
    if digits.is_empty() {
        if scale < 0 {
            return Some(DecimalDynamic::new(0, 0));
        }
        if scale > MAX_SCALE as i128 {
            return Some(DecimalDynamic::new(0, MAX_SCALE));
        }
        return Some(DecimalDynamic::new(0, scale as u8));
    }
    if scale < 0 {
        let shift = -scale;
        if shift > 39 || digits.len() as i128 + shift > 39 {
            return None;
        }
        let mut magnitude = parse_u128_digits(digits)?;
        for _ in 0..(shift as usize) {
            magnitude = magnitude.checked_mul(10)?;
        }
        let coef = signed_coefficient(negative, magnitude)?;
        return Some(DecimalDynamic::new(coef, 0));
    }
    if scale <= MAX_SCALE as i128 {
        if digits.len() > 39 {
            return None;
        }
        let magnitude = parse_u128_digits(digits)?;
        let coef = signed_coefficient(negative, magnitude)?;
        return Some(DecimalDynamic::new(coef, scale as u8));
    }
    let excess = scale - MAX_SCALE as i128;
    let trailing = digits
        .bytes()
        .rev()
        .take_while(|byte| *byte == b'0')
        .count() as i128;
    if excess > trailing {
        return None;
    }
    let kept_len = digits.len() - excess as usize;
    let kept = &digits[..kept_len];
    if kept.len() > 39 {
        return None;
    }
    let magnitude = parse_u128_digits(kept)?;
    let coef = signed_coefficient(negative, magnitude)?;
    Some(DecimalDynamic::new(coef, MAX_SCALE))
}

pub fn decimal_parse_raw(text: &str) -> Option<DecimalDynamic> {
    decimal_parse(text)
}

pub fn decimal_json_string(value: DecimalDynamic) -> String {
    if value.scale > 0 {
        format_decimal(&value)
    } else {
        format!("{}e0", value.coef)
    }
}

fn gcd_big(left: &Big, right: &Big) -> Big {
    let mut a = *left;
    let mut b = *right;
    while !b.is_zero() {
        let (_, remainder) = a.div_rem_abs(&b);
        a = b;
        b = remainder;
    }
    a
}

/// Fixed-width signed 512-bit helper for exact wide intermediates.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Big {
    neg: bool,
    mag: [u64; LIMBS],
}

impl Big {
    const fn zero() -> Self {
        Big {
            neg: false,
            mag: [0; LIMBS],
        }
    }

    fn one() -> Self {
        Big::from_u64(1)
    }

    fn from_u64(value: u64) -> Self {
        let mut mag = [0u64; LIMBS];
        mag[0] = value;
        Big { neg: false, mag }
    }

    fn from_u128_mag(value: u128) -> Self {
        let mut mag = [0u64; LIMBS];
        mag[0] = value as u64;
        mag[1] = (value >> 64) as u64;
        Big { neg: false, mag }
    }

    fn from_i128(value: i128) -> Self {
        let mut out = Big::from_u128_mag(value.unsigned_abs());
        out.neg = value < 0 && !out.is_zero();
        out
    }

    fn is_zero(&self) -> bool {
        self.mag.iter().all(|&limb| limb == 0)
    }

    fn is_negative(&self) -> bool {
        self.neg && !self.is_zero()
    }

    fn is_even(&self) -> bool {
        self.mag[0] & 1 == 0
    }

    fn is_odd(&self) -> bool {
        self.mag[0] & 1 == 1
    }

    fn abs(&self) -> Self {
        Big {
            neg: false,
            mag: self.mag,
        }
    }

    fn neg(&self) -> Self {
        Big {
            neg: !self.neg && !self.is_zero(),
            mag: self.mag,
        }
    }

    fn to_i128(&self) -> Option<i128> {
        if self.is_zero() {
            return Some(0);
        }
        for limb in self.mag.iter().skip(2) {
            if *limb != 0 {
                return None;
            }
        }
        let low = (self.mag[0] as u128) | ((self.mag[1] as u128) << 64);
        if self.neg {
            if low > (1u128 << 127) {
                None
            } else if low == (1u128 << 127) {
                Some(i128::MIN)
            } else {
                Some(-(low as i128))
            }
        } else if low > i128::MAX as u128 {
            None
        } else {
            Some(low as i128)
        }
    }

    fn pow10(exponent: usize) -> Self {
        let mut out = Big::one();
        let mut remaining = exponent;
        while remaining > 0 {
            out = out.mul_small(10);
            remaining -= 1;
        }
        out
    }

    fn mul_small(&self, factor: u64) -> Self {
        let mut mag = [0u64; LIMBS];
        let mut carry = 0u128;
        for index in 0..LIMBS {
            let current = self.mag[index] as u128 * factor as u128 + carry;
            mag[index] = current as u64;
            carry = current >> 64;
        }
        let mut out = Big { neg: self.neg, mag };
        out.neg = out.neg && !out.is_zero();
        out
    }

    fn cmp_abs(&self, other: &Self) -> Ordering {
        for index in (0..LIMBS).rev() {
            if self.mag[index] != other.mag[index] {
                return self.mag[index].cmp(&other.mag[index]);
            }
        }
        Ordering::Equal
    }

    fn cmp_signed(&self, other: &Self) -> Ordering {
        let left_negative = self.is_negative();
        let right_negative = other.is_negative();
        if left_negative != right_negative {
            return if left_negative {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        let ordering = self.cmp_abs(other);
        if left_negative {
            ordering.reverse()
        } else {
            ordering
        }
    }

    fn add_abs(left: &[u64; LIMBS], right: &[u64; LIMBS]) -> [u64; LIMBS] {
        let mut out = [0u64; LIMBS];
        let mut carry = 0u128;
        for index in 0..LIMBS {
            let sum = left[index] as u128 + right[index] as u128 + carry;
            out[index] = sum as u64;
            carry = sum >> 64;
        }
        out
    }

    fn sub_abs(left: &[u64; LIMBS], right: &[u64; LIMBS]) -> [u64; LIMBS] {
        let mut out = [0u64; LIMBS];
        let mut borrow = 0u128;
        for index in 0..LIMBS {
            let subtrahend = right[index] as u128 + borrow;
            let minuend = left[index] as u128;
            if minuend >= subtrahend {
                out[index] = (minuend - subtrahend) as u64;
                borrow = 0;
            } else {
                out[index] = ((1u128 << 64) + minuend - subtrahend) as u64;
                borrow = 1;
            }
        }
        out
    }

    fn add(&self, other: &Self) -> Self {
        if self.is_zero() {
            return *other;
        }
        if other.is_zero() {
            return *self;
        }
        if self.neg == other.neg {
            Big {
                neg: self.neg,
                mag: Big::add_abs(&self.mag, &other.mag),
            }
        } else {
            match self.cmp_abs(other) {
                Ordering::Equal => Big::zero(),
                Ordering::Greater => Big {
                    neg: self.neg,
                    mag: Big::sub_abs(&self.mag, &other.mag),
                },
                Ordering::Less => Big {
                    neg: other.neg,
                    mag: Big::sub_abs(&other.mag, &self.mag),
                },
            }
        }
    }

    fn sub(&self, other: &Self) -> Self {
        self.add(&other.neg())
    }

    fn mul(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return Big::zero();
        }
        let mut mag = [0u64; LIMBS];
        for i in 0..LIMBS {
            if self.mag[i] == 0 {
                continue;
            }
            let mut carry = 0u128;
            for j in 0..(LIMBS - i) {
                let current =
                    mag[i + j] as u128 + self.mag[i] as u128 * other.mag[j] as u128 + carry;
                mag[i + j] = current as u64;
                carry = current >> 64;
            }
        }
        let mut out = Big {
            neg: self.neg != other.neg,
            mag,
        };
        out.neg = out.neg && !out.is_zero();
        out
    }

    fn bit_len(&self) -> usize {
        for index in (0..LIMBS).rev() {
            if self.mag[index] != 0 {
                let bits = 64 - self.mag[index].leading_zeros() as usize;
                return index * 64 + bits;
            }
        }
        0
    }

    fn div_rem_abs(&self, divisor: &Self) -> (Self, Self) {
        debug_assert!(!self.neg && !divisor.neg && !divisor.is_zero());
        if divisor.is_zero() {
            return (Big::zero(), Big::zero());
        }
        if divisor.mag.iter().skip(1).all(|&limb| limb == 0) {
            let (quotient, remainder) = self.div_small(divisor.mag[0]);
            return (quotient.abs(), Big::from_u64(remainder));
        }
        let mut quotient = Big::zero();
        let mut remainder = Big::zero();
        let bits = self.bit_len();
        for bit in (0..bits).rev() {
            let mut carry = 0u64;
            for limb in remainder.mag.iter_mut() {
                let next_carry = (*limb >> 63) & 1;
                *limb = (*limb << 1) | carry;
                carry = next_carry;
            }
            let source_bit = (self.mag[bit / 64] >> (bit % 64)) & 1;
            remainder.mag[0] |= source_bit;
            if remainder.cmp_abs(divisor) != Ordering::Less {
                remainder.mag = Big::sub_abs(&remainder.mag, &divisor.mag);
                quotient.mag[bit / 64] |= 1u64 << (bit % 64);
            }
        }
        (quotient, remainder)
    }

    fn div_exact_abs(&self, divisor: &Self) -> Self {
        self.div_rem_abs(divisor).0
    }

    fn div_small(&self, divisor: u64) -> (Self, u64) {
        debug_assert!(divisor != 0);
        let mut quotient = [0u64; LIMBS];
        let mut remainder = 0u128;
        for index in (0..LIMBS).rev() {
            let current = (remainder << 64) | self.mag[index] as u128;
            quotient[index] = (current / divisor as u128) as u64;
            remainder = current % divisor as u128;
        }
        let mut out = Big {
            neg: self.neg,
            mag: quotient,
        };
        out.neg = out.neg && !out.is_zero();
        (out, remainder as u64)
    }
}

// --- Fixed-scale DecimalDynamic<S, W> ---------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Decimal<const S: u8, W>(pub W);

impl<const S: u8, W> Decimal<S, W> {
    pub const fn new(value: W) -> Self {
        Decimal(value)
    }
}

impl<const S: u8> fmt::Display for Decimal<S, i64> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&format_decimal(&DecimalDynamic::new(self.0 as i128, S)))
    }
}
impl<const S: u8> fmt::Display for Decimal<S, i128> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&format_decimal(&DecimalDynamic::new(self.0, S)))
    }
}
impl<const S: u8> LtDisp for Decimal<S, i64> {
    fn lt_disp(&self) -> String { self.to_string() }
}
impl<const S: u8> LtDisp for Decimal<S, i128> {
    fn lt_disp(&self) -> String { self.to_string() }
}
impl<const S: u8> LtValidate for Decimal<S, i64> {}
impl<const S: u8> LtValidate for Decimal<S, i128> {}

fn fx_fits(value: i128, bits: u8) -> bool {
    if bits == 64 {
        value >= i64::MIN as i128 && value <= i64::MAX as i128
    } else {
        true
    }
}

fn fx_result(value: i128, bits: u8) -> Result<i128, NumError> {
    if fx_fits(value, bits) {
        Ok(value)
    } else {
        Err(NumError::Overflow)
    }
}

pub fn decimal_fixed_from_int(value: i128, scale: u8, bits: u8) -> Result<i128, NumError> {
    let factor = Big::pow10(scale as usize);
    let product = Big::from_i128(value).mul(&factor);
    match product.to_i128() {
        Some(value) if fx_fits(value, bits) => Ok(value),
        _ => Err(NumError::Overflow),
    }
}

pub fn decimal_fixed_from_u128(value: u128, scale: u8, bits: u8) -> Result<i128, NumError> {
    let product = Big::from_u128_mag(value).mul(&Big::pow10(scale as usize));
    match product.to_i128() {
        Some(value) if fx_fits(value, bits) => Ok(value),
        _ => Err(NumError::Overflow),
    }
}

pub fn decimal_fixed_add(a: i128, b: i128, bits: u8) -> Result<i128, NumError> {
    match a.checked_add(b) {
        Some(value) => fx_result(value, bits),
        None => Err(NumError::Overflow),
    }
}

pub fn decimal_fixed_sub(a: i128, b: i128, bits: u8) -> Result<i128, NumError> {
    match a.checked_sub(b) {
        Some(value) => fx_result(value, bits),
        None => Err(NumError::Overflow),
    }
}

pub fn decimal_fixed_mul(a: i128, b: i128, bits: u8) -> Result<i128, NumError> {
    let product = Big::from_i128(a).mul(&Big::from_i128(b));
    match product.to_i128() {
        Some(value) if fx_fits(value, bits) => Ok(value),
        _ => Err(NumError::Overflow),
    }
}

pub fn decimal_fixed_rem(a: i128, b: i128, bits: u8) -> Result<i128, NumError> {
    if b == 0 {
        return Err(NumError::DivisionByZero);
    }
    let value = if b == -1 { 0 } else { a % b };
    fx_result(value, bits)
}

pub fn decimal_fixed_neg(a: i128, bits: u8) -> Result<i128, NumError> {
    match a.checked_neg() {
        Some(value) => fx_result(value, bits),
        None => Err(NumError::Overflow),
    }
}

pub fn decimal_fixed_abs(a: i128, bits: u8) -> Result<i128, NumError> {
    match a.checked_abs() {
        Some(value) => fx_result(value, bits),
        None => Err(NumError::Overflow),
    }
}

pub fn decimal_fixed_div(a: i128, b: i128, scale: u8, bits: u8) -> Result<i128, NumError> {
    if b == 0 {
        return Err(NumError::DivisionByZero);
    }
    if a == 0 {
        return Ok(0);
    }
    let mut numerator = Big::from_i128(a).mul(&Big::pow10(scale as usize));
    let mut denominator = Big::from_i128(b);
    let negative = numerator.is_negative() != denominator.is_negative();
    numerator = numerator.abs();
    denominator = denominator.abs();
    let common = gcd_big(&numerator, &denominator);
    let numerator = numerator.div_exact_abs(&common);
    let denominator = denominator.div_exact_abs(&common);
    let mut rest = denominator;
    let mut twos = 0usize;
    while rest.is_even() {
        rest = rest.div_small(2).0;
        twos += 1;
    }
    let mut fives = 0usize;
    loop {
        let (quotient, remainder) = rest.div_small(5);
        if remainder != 0 {
            break;
        }
        rest = quotient;
        fives += 1;
    }
    if rest.cmp_abs(&Big::one()) != Ordering::Equal {
        return Err(NumError::NonTerminating);
    }
    if twos.max(fives) > scale as usize {
        return Err(NumError::ScaleOverflow);
    }
    let (mut quotient, remainder) = numerator.div_rem_abs(&denominator);
    if !remainder.is_zero() {
        return Err(NumError::ScaleOverflow);
    }
    if negative {
        quotient = quotient.neg();
    }
    match quotient.to_i128() {
        Some(value) if fx_fits(value, bits) => Ok(value),
        _ => Err(NumError::Overflow),
    }
}

fn fx_rounded(num: &Big, den: &Big, to_scale: u8, bits: u8, mode: Rounding) -> Result<i128, NumError> {
    let coefficient = rounded_coefficient(num, den, to_scale, mode);
    match coefficient.to_i128() {
        Some(value) if fx_fits(value, bits) => Ok(value),
        _ => Err(NumError::Overflow),
    }
}

pub fn decimal_fixed_round(
    value: i128,
    from_scale: u8,
    to_scale: u8,
    bits: u8,
    mode: Rounding,
) -> Result<i128, NumError> {
    if to_scale >= from_scale {
        let scaled = Big::from_i128(value).mul(&Big::pow10((to_scale - from_scale) as usize));
        return match scaled.to_i128() {
            Some(value) if fx_fits(value, bits) => Ok(value),
            _ => Err(NumError::Overflow),
        };
    }
    let denominator = Big::pow10((from_scale - to_scale) as usize);
    fx_rounded(&Big::from_i128(value), &denominator, 0, bits, mode)
}

pub fn decimal_fixed_add_round(
    a: i128,
    b: i128,
    s1: u8,
    s2: u8,
    to_scale: u8,
    bits: u8,
    mode: Rounding,
) -> Result<i128, NumError> {
    let common = s1.max(s2);
    let left = Big::from_i128(a).mul(&Big::pow10((common - s1) as usize));
    let right = Big::from_i128(b).mul(&Big::pow10((common - s2) as usize));
    fx_rounded(&left.add(&right), &Big::pow10(common as usize), to_scale, bits, mode)
}

pub fn decimal_fixed_sub_round(
    a: i128,
    b: i128,
    s1: u8,
    s2: u8,
    to_scale: u8,
    bits: u8,
    mode: Rounding,
) -> Result<i128, NumError> {
    let common = s1.max(s2);
    let left = Big::from_i128(a).mul(&Big::pow10((common - s1) as usize));
    let right = Big::from_i128(b).mul(&Big::pow10((common - s2) as usize));
    fx_rounded(&left.sub(&right), &Big::pow10(common as usize), to_scale, bits, mode)
}

pub fn decimal_fixed_mul_round(
    a: i128,
    b: i128,
    s1: u8,
    s2: u8,
    to_scale: u8,
    bits: u8,
    mode: Rounding,
) -> Result<i128, NumError> {
    let numerator = Big::from_i128(a).mul(&Big::from_i128(b));
    let denominator = Big::pow10((s1 as usize) + (s2 as usize));
    fx_rounded(&numerator, &denominator, to_scale, bits, mode)
}

pub fn decimal_fixed_div_round(
    a: i128,
    b: i128,
    s1: u8,
    s2: u8,
    to_scale: u8,
    bits: u8,
    mode: Rounding,
) -> Result<i128, NumError> {
    if b == 0 {
        return Err(NumError::DivisionByZero);
    }
    let mut numerator = Big::from_i128(a).mul(&Big::pow10(s2 as usize));
    let mut denominator = Big::from_i128(b).mul(&Big::pow10(s1 as usize));
    if denominator.is_negative() {
        numerator = numerator.neg();
        denominator = denominator.neg();
    }
    fx_rounded(&numerator, &denominator, to_scale, bits, mode)
}

pub fn decimal_fixed_parse(text: &str, scale: u8, bits: u8) -> Option<i128> {
    let parsed = decimal_parse(text)?;
    let value = if scale >= parsed.scale {
        let scaled = Big::from_i128(parsed.coef).mul(&Big::pow10((scale - parsed.scale) as usize));
        scaled.to_i128()?
    } else {
        let divisor = POW10[(parsed.scale - scale) as usize];
        if parsed.coef % divisor != 0 {
            return None;
        }
        parsed.coef / divisor
    };
    if fx_fits(value, bits) {
        Some(value)
    } else {
        None
    }
}

pub fn decimal_fixed_disp(value: i128, scale: u8) -> String {
    format_decimal(&DecimalDynamic::new(value, scale))
}


impl<const S: u8> LtBoundary for Decimal<S, i64> {
    fn lt_boundary(self) -> Self { self }
}
impl<const S: u8> LtBoundary for Decimal<S, i128> {
    fn lt_boundary(self) -> Self { self }
}
impl LtBoundary for NumError { fn lt_boundary(self) -> Self { self } }
impl LtBoundary for Rounding { fn lt_boundary(self) -> Self { self } }
