//! Shared integer literal parser for every compiler stage.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntegerLiteralError {
    MissingDigits,
    BadUnderscores,
    InvalidDigit { digit: char, radix: u32 },
    Overflow,
}

impl IntegerLiteralError {
    pub fn message(&self) -> String {
        match self {
            IntegerLiteralError::MissingDigits => "integer literal is missing digits".to_string(),
            IntegerLiteralError::BadUnderscores => {
                "numeric literal underscores must sit between digits".to_string()
            }
            IntegerLiteralError::InvalidDigit { digit, radix } => {
                format!("invalid digit `{digit}` for base-{radix} integer literal")
            }
            IntegerLiteralError::Overflow => "integer literal is too large".to_string(),
        }
    }
}

impl std::fmt::Display for IntegerLiteralError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

/// Parse a source integer literal (decimal, `0x`, `0b`, or `0o`) into its
/// unsigned magnitude. Underscores are allowed only between digits.
pub fn parse_integer_magnitude(raw: &str) -> Result<u128, IntegerLiteralError> {
    let (radix, digits) = if let Some(rest) = raw.strip_prefix("0x") {
        (16u32, rest)
    } else if let Some(rest) = raw.strip_prefix("0b") {
        (2u32, rest)
    } else if let Some(rest) = raw.strip_prefix("0o") {
        (8u32, rest)
    } else {
        (10u32, raw)
    };
    if digits.is_empty() {
        return Err(IntegerLiteralError::MissingDigits);
    }
    let chars: Vec<char> = digits.chars().collect();
    let mut magnitude = 0u128;
    let mut previous_underscore = false;
    for (index, ch) in chars.iter().copied().enumerate() {
        if ch == '_' {
            if index == 0
                || index + 1 == chars.len()
                || previous_underscore
                || chars[index + 1] == '_'
            {
                return Err(IntegerLiteralError::BadUnderscores);
            }
            previous_underscore = true;
            continue;
        }
        previous_underscore = false;
        let Some(digit) = ch.to_digit(radix) else {
            return Err(IntegerLiteralError::InvalidDigit { digit: ch, radix });
        };
        magnitude = magnitude
            .checked_mul(radix as u128)
            .and_then(|value| value.checked_add(digit as u128))
            .ok_or(IntegerLiteralError::Overflow)?;
    }
    Ok(magnitude)
}
