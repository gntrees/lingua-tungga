//! Semantic types used by the checker.

use std::collections::HashMap;
use std::fmt;

use lt_syntax::Span;

/// Module id reserved for types the compiler knows without a source file.
pub const BUILTIN: usize = usize::MAX;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TypeName {
    pub module: usize,
    pub name: String,
}

impl TypeName {
    pub fn builtin(name: &str) -> Self {
        Self {
            module: BUILTIN,
            name: name.to_string(),
        }
    }

    pub fn is_builtin(&self) -> bool {
        self.module == BUILTIN
    }
}

impl fmt::Display for TypeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// `api` parameter boundary conversion mode (`convert` default or `trap`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BoundaryMode {
    #[default]
    Convert,
    Trap,
    /// `api abi` procedures are always strict: validate inputs, never convert
    /// or use a project-configured boundary mode.
    Strict,
}

impl BoundaryMode {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "convert" => Some(BoundaryMode::Convert),
            "trap" => Some(BoundaryMode::Trap),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            BoundaryMode::Convert => "convert",
            BoundaryMode::Trap => "trap",
            BoundaryMode::Strict => "strict",
        }
    }
}

/// A parsed `Bytes` endian helper method: `(is_get, bits, signed, little)`.
pub fn parse_endian_helper(name: &str) -> Option<(bool, u16, bool, bool)> {
    let (is_get, rest) = if let Some(rest) = name.strip_prefix("get_") {
        (true, rest)
    } else if let Some(rest) = name.strip_prefix("put_") {
        (false, rest)
    } else {
        return None;
    };
    let (kind, bits, suffix) = match rest.as_bytes() {
        [kind, b'8', tail @ ..] => (*kind, 8u16, tail),
        [kind, b'1', b'6', tail @ ..] => (*kind, 16, tail),
        [kind, b'3', b'2', tail @ ..] => (*kind, 32, tail),
        [kind, b'6', b'4', tail @ ..] => (*kind, 64, tail),
        [kind, b'1', b'2', b'8', tail @ ..] => (*kind, 128, tail),
        _ => return None,
    };
    let signed = match kind {
        b'i' => true,
        b'u' => false,
        _ => return None,
    };
    let suffix = std::str::from_utf8(suffix).ok()?;
    let little = match suffix {
        "" if bits == 8 => true,
        "_le" => true,
        "_be" => false,
        _ => return None,
    };
    Some((is_get, bits, signed, little))
}

/// The fixed integer type for a width/signed pair.
pub fn fixed_int_for(bits: u16, signed: bool) -> Option<FixedInt> {
    Some(match (bits, signed) {
        (8, false) => FixedInt::U8,
        (16, false) => FixedInt::U16,
        (32, false) => FixedInt::U32,
        (64, false) => FixedInt::U64,
        (128, false) => FixedInt::U128,
        (8, true) => FixedInt::I8,
        (16, true) => FixedInt::I16,
        (32, true) => FixedInt::I32,
        (64, true) => FixedInt::I64,
        (128, true) => FixedInt::I128,
        _ => return None,
    })
}

/// A parsed Decimal literal: coefficient and explicit fractional scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecimalLit {
    pub coef: i128,
    pub scale: u8,
}

/// Coefficient width allowed by fixed-scale `Decimal<S, W>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DecimalWidth {
    I64,
    I128,
}

impl DecimalWidth {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "I64" => DecimalWidth::I64,
            "I128" => DecimalWidth::I128,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            DecimalWidth::I64 => "I64",
            DecimalWidth::I128 => "I128",
        }
    }

    pub fn bits(self) -> u32 {
        match self {
            DecimalWidth::I64 => 64,
            DecimalWidth::I128 => 128,
        }
    }

    pub fn min(self) -> i128 {
        match self {
            DecimalWidth::I64 => i64::MIN as i128,
            DecimalWidth::I128 => i128::MIN,
        }
    }

    pub fn max(self) -> i128 {
        match self {
            DecimalWidth::I64 => i64::MAX as i128,
            DecimalWidth::I128 => i128::MAX,
        }
    }

    pub fn fits(self, value: i128) -> bool {
        value >= self.min() && value <= self.max()
    }
}

/// Parse a decimal literal for an explicit fixed-scale target.
pub fn parse_decimal_literal_for(
    raw: &str,
    negative: bool,
    scale: u8,
    width: DecimalWidth,
) -> Result<DecimalLit, String> {
    if scale > 28 {
        return Err("Decimal scale must be in 0..=28".to_string());
    }
    let clean = raw.replace('_', "");
    let (int_part, frac_part) = clean
        .split_once('.')
        .ok_or_else(|| "decimal literal needs a decimal point".to_string())?;
    if int_part.is_empty() || frac_part.is_empty() {
        return Err("decimal literal needs digits on both sides of `.`".to_string());
    }
    if int_part.len() + frac_part.len() > 200 {
        return Err(format!(
            "decimal literal does not fit in `Decimal<{scale}, {}>`",
            width.name()
        ));
    }
    let mut digits_int = int_part.trim_start_matches('0').to_string();
    if digits_int.is_empty() {
        digits_int.push('0');
    }
    let target = scale as usize;
    let frac = if frac_part.len() > target {
        if frac_part[target..].bytes().any(|b| b != b'0') {
            return Err(format!(
                "decimal literal has a non-zero digit beyond scale {scale}"
            ));
        }
        &frac_part[..target]
    } else {
        frac_part
    };
    let mut digits = String::with_capacity(digits_int.len() + target);
    digits.push_str(&digits_int);
    digits.push_str(frac);
    for _ in frac.len()..target {
        digits.push('0');
    }
    let trimmed = digits.trim_start_matches('0');
    let magnitude = if trimmed.is_empty() {
        0u128
    } else {
        trimmed.parse::<u128>().map_err(|_| {
            format!(
                "decimal literal does not fit in `Decimal<{scale}, {}>`",
                width.name()
            )
        })?
    };
    let min_mag = width.min().unsigned_abs();
    let max_mag = width.max() as u128;
    let coef = if negative {
        if magnitude > min_mag {
            return Err(format!(
                "decimal literal does not fit in `Decimal<{scale}, {}>`",
                width.name()
            ));
        }
        if magnitude == min_mag {
            width.min()
        } else {
            -(magnitude as i128)
        }
    } else {
        if magnitude > max_mag {
            return Err(format!(
                "decimal literal does not fit in `Decimal<{scale}, {}>`",
                width.name()
            ));
        }
        magnitude as i128
    };
    let _ = &mut digits_int;
    Ok(DecimalLit { coef, scale })
}

/// Parse a source decimal literal (`digits.digits`, `_` allowed inside digit
/// runs). Excess trailing fractional zeros are trimmed only as far as needed to
/// reach scale 28; non-zero precision beyond 28 is rejected, never rounded.
pub fn parse_decimal_literal(raw: &str) -> Result<DecimalLit, String> {
    parse_signed_decimal_literal(raw, false)
}

/// Parse a decimal literal with an optional leading minus folded into it.
/// Negative literals may use the full `i128` range including `i128::MIN`
/// (magnitude `2^127`), while positive literals stop at `i128::MAX`.
pub fn parse_signed_decimal_literal(raw: &str, negative: bool) -> Result<DecimalLit, String> {
    let clean = raw.replace('_', "");
    let (int_part, frac_part) = clean
        .split_once('.')
        .ok_or_else(|| "decimal literal needs a decimal point".to_string())?;
    if int_part.is_empty() || frac_part.is_empty() {
        return Err("decimal literal needs digits on both sides of `.`".to_string());
    }
    let mut frac = frac_part.to_string();
    while frac.len() > 28 && frac.ends_with('0') {
        frac.pop();
    }
    if frac.len() > 28 {
        return Err(
            "decimal literal needs more than 28 fractional digits; trim it or use a rounded operation"
                .to_string(),
        );
    }
    let mut digits = String::with_capacity(int_part.len() + frac.len());
    digits.push_str(int_part);
    digits.push_str(&frac);
    let magnitude = digits
        .parse::<u128>()
        .map_err(|_| "decimal literal does not fit in a signed 128-bit coefficient".to_string())?;
    let coef = if negative {
        let limit = 1u128 << 127;
        if magnitude > limit {
            return Err("decimal literal does not fit in a signed 128-bit coefficient".to_string());
        } else if magnitude == limit {
            i128::MIN
        } else {
            -(magnitude as i128)
        }
    } else {
        if magnitude > i128::MAX as u128 {
            return Err("decimal literal does not fit in a signed 128-bit coefficient".to_string());
        }
        magnitude as i128
    };
    Ok(DecimalLit {
        coef,
        scale: frac.len() as u8,
    })
}

/// Public fixed-width integer types. Values are two's-complement bit patterns
/// of exactly `bits` bits; signedness controls comparison, shifts and checked
/// bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FixedInt {
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    I128,
    U128,
}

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

impl FixedInt {
    pub const ALL: [FixedInt; 10] = [
        FixedInt::U8,
        FixedInt::U16,
        FixedInt::U32,
        FixedInt::U64,
        FixedInt::I8,
        FixedInt::I16,
        FixedInt::I32,
        FixedInt::I64,
        FixedInt::I128,
        FixedInt::U128,
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "U8" => FixedInt::U8,
            "U16" => FixedInt::U16,
            "U32" => FixedInt::U32,
            "U64" => FixedInt::U64,
            "I8" => FixedInt::I8,
            "I16" => FixedInt::I16,
            "I32" => FixedInt::I32,
            "I64" => FixedInt::I64,
            "I128" => FixedInt::I128,
            "U128" => FixedInt::U128,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            FixedInt::U8 => "U8",
            FixedInt::U16 => "U16",
            FixedInt::U32 => "U32",
            FixedInt::U64 => "U64",
            FixedInt::I8 => "I8",
            FixedInt::I16 => "I16",
            FixedInt::I32 => "I32",
            FixedInt::I64 => "I64",
            FixedInt::I128 => "I128",
            FixedInt::U128 => "U128",
        }
    }

    pub fn bits(self) -> u32 {
        match self {
            FixedInt::U8 | FixedInt::I8 => 8,
            FixedInt::U16 | FixedInt::I16 => 16,
            FixedInt::U32 | FixedInt::I32 => 32,
            FixedInt::U64 | FixedInt::I64 => 64,
            FixedInt::I128 | FixedInt::U128 => 128,
        }
    }

    pub fn signed(self) -> bool {
        matches!(
            self,
            FixedInt::I8 | FixedInt::I16 | FixedInt::I32 | FixedInt::I64 | FixedInt::I128
        )
    }

    pub fn mask(self) -> u128 {
        if self.bits() == 128 {
            u128::MAX
        } else {
            (1u128 << self.bits()) - 1
        }
    }

    /// Validate and encode a source integer literal as its width-bit pattern.
    pub fn parse_literal(self, raw: &str, negative: bool) -> Result<u128, String> {
        let magnitude = match parse_integer_magnitude(raw) {
            Ok(value) => value,
            Err(IntegerLiteralError::Overflow) => {
                return Err(format!(
                    "integer literal does not fit in `{}` ({} bits)",
                    self.name(),
                    self.bits()
                ));
            }
            Err(error) => return Err(error.message()),
        };
        if negative {
            if !self.signed() {
                return Err(format!(
                    "negative integer literal does not fit in `{}`",
                    self.name()
                ));
            }
            let limit = 1u128 << (self.bits() - 1);
            if magnitude > limit {
                return Err(format!(
                    "integer literal does not fit in `{}` ({} bits)",
                    self.name(),
                    self.bits()
                ));
            }
            Ok((0u128.wrapping_sub(magnitude)) & self.mask())
        } else {
            let max = if self.signed() {
                (1u128 << (self.bits() - 1)) - 1
            } else {
                self.mask()
            };
            if magnitude > max {
                return Err(format!(
                    "integer literal does not fit in `{}` ({} bits)",
                    self.name(),
                    self.bits()
                ));
            }
            Ok(magnitude & self.mask())
        }
    }

    /// Decode a width-bit pattern as the mathematical signed value when signed.
    pub fn to_i128(self, bits: u128) -> i128 {
        let bits = bits & self.mask();
        if !self.signed() || self.bits() == 128 {
            return bits as i128;
        }
        let sign = 1u128 << (self.bits() - 1);
        if bits & sign != 0 {
            (bits as i128) - (1i128 << self.bits())
        } else {
            bits as i128
        }
    }
}

/// Built-in encoded text types. `Str` is the legacy NUL-free string and is
/// kept separately until the final migration phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextType {
    Ascii,
    Utf8,
    Utf16,
    Utf32,
}

impl TextType {
    pub const ALL: [TextType; 4] = [
        TextType::Ascii,
        TextType::Utf8,
        TextType::Utf16,
        TextType::Utf32,
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "Ascii" => TextType::Ascii,
            "Utf8" => TextType::Utf8,
            "Utf16" => TextType::Utf16,
            "Utf32" => TextType::Utf32,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            TextType::Ascii => "Ascii",
            TextType::Utf8 => "Utf8",
            TextType::Utf16 => "Utf16",
            TextType::Utf32 => "Utf32",
        }
    }

    /// The type of one unit when indexed or iterated.
    pub fn unit_ty(self) -> Ty {
        match self {
            TextType::Ascii => Ty::Fixed(FixedInt::U8),
            TextType::Utf8 => Ty::Fixed(FixedInt::U32),
            TextType::Utf16 => Ty::Fixed(FixedInt::U16),
            TextType::Utf32 => Ty::Fixed(FixedInt::U32),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    Int,
    Fixed(FixedInt),
    /// Legacy dynamic `Decimal` kept temporarily for unmigrated tests.
    Decimal,
    /// Fixed-scale `Decimal<S, W>`; coefficient width and scale are in the type.
    DecimalFixed {
        scale: u8,
        width: DecimalWidth,
    },
    /// Validated nominal JSON number preserving its exact lexeme.
    JsonNumber,
    Bool,
    Str,
    /// Encoded immutable text value (`Ascii`/`Utf8`/`Utf16`/`Utf32`).
    Text(TextType),
    /// Immutable byte sequence (no NUL / UTF-8 invariant).
    Bytes,
    Unit,
    List(Box<Ty>),
    /// String-keyed, insertion-ordered map built from `["a": 1]` literals.
    Dict(Box<Ty>),
    Map(Box<Ty>, Box<Ty>),
    Set(Box<Ty>),
    /// Fixed-size array: `Array(element, dims)`, dims outermost first.
    Array(Box<Ty>, Vec<u64>),
    Option(Box<Ty>),
    Result(Box<Ty>, Box<Ty>),
    /// A function value: parameter types and a return type.
    Fn(Vec<Ty>, Box<Ty>),
    /// A thin C function pointer: `(A, B) -> R` written in an `api`
    /// position. Unlike `Fn`, it carries no environment and crosses the
    /// contract boundary as a plain host function pointer.
    FnPtr(Vec<Ty>, Box<Ty>),
    /// Nominal class or enum type, with type arguments.
    Named(TypeName, Vec<Ty>),
    /// `api handle Name`: an opaque, pointer-sized value owned by the host.
    Handle(TypeName),
    /// A type parameter, only valid inside a declaration.
    Generic(String),
    /// An inference variable, only valid while checking a body.
    Var(u32),
    /// Poison value: an error was already reported, do not cascade.
    Error,
}

impl Ty {
    pub fn list(inner: Ty) -> Ty {
        Ty::List(Box::new(inner))
    }

    pub fn set(inner: Ty) -> Ty {
        Ty::Set(Box::new(inner))
    }

    pub fn dict(value: Ty) -> Ty {
        Ty::Dict(Box::new(value))
    }

    pub fn option(inner: Ty) -> Ty {
        Ty::Option(Box::new(inner))
    }

    pub fn result(ok: Ty, err: Ty) -> Ty {
        Ty::Result(Box::new(ok), Box::new(err))
    }

    pub fn function(params: Vec<Ty>, ret: Ty) -> Ty {
        Ty::Fn(params, Box::new(ret))
    }

    pub fn fn_ptr(params: Vec<Ty>, ret: Ty) -> Ty {
        Ty::FnPtr(params, Box::new(ret))
    }

    pub fn map(key: Ty, value: Ty) -> Ty {
        Ty::Map(Box::new(key), Box::new(value))
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Ty::Error)
    }

    pub fn is_var(&self) -> bool {
        matches!(self, Ty::Var(_))
    }

    pub fn text(kind: TextType) -> Ty {
        Ty::Text(kind)
    }

    pub fn decimal_fixed(scale: u8, width: DecimalWidth) -> Ty {
        Ty::DecimalFixed { scale, width }
    }

    pub fn as_text(&self) -> Option<TextType> {
        match self {
            Ty::Text(kind) => Some(*kind),
            _ => None,
        }
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Int => f.write_str("Int"),
            Ty::Fixed(kind) => f.write_str(kind.name()),
            Ty::Decimal => f.write_str("Decimal"),
            Ty::DecimalFixed { scale, width } => write!(f, "Decimal<{scale}, {}>", width.name()),
            Ty::JsonNumber => f.write_str("JsonNumber"),
            Ty::Bool => f.write_str("Bool"),
            Ty::Str => f.write_str("Str"),
            Ty::Text(kind) => f.write_str(kind.name()),
            Ty::Bytes => f.write_str("Bytes"),
            Ty::Unit => f.write_str("Unit"),
            Ty::List(inner) => write!(f, "List<{inner}>"),
            Ty::Map(key, value) => write!(f, "Map<{key}, {value}>"),
            Ty::Set(inner) => write!(f, "Set<{inner}>"),
            Ty::Array(inner, dims) => {
                write!(f, "{inner}")?;
                for length in dims {
                    write!(f, "[{length}]")?;
                }
                Ok(())
            }
            Ty::Dict(value) => write!(f, "Dict<{value}>"),
            Ty::Option(inner) => write!(f, "Option<{inner}>"),
            Ty::Result(ok, err) => write!(f, "Result<{ok}, {err}>"),
            Ty::Fn(params, ret) => {
                let rendered: Vec<String> = params.iter().map(Ty::to_string).collect();
                write!(f, "({}) -> {ret}", rendered.join(", "))
            }
            Ty::FnPtr(params, ret) => {
                let rendered: Vec<String> = params.iter().map(Ty::to_string).collect();
                write!(f, "({}) -> {ret}", rendered.join(", "))
            }
            Ty::Named(name, args) => {
                if args.is_empty() {
                    write!(f, "{name}")
                } else {
                    let rendered: Vec<String> = args.iter().map(Ty::to_string).collect();
                    write!(f, "{}<{}>", name, rendered.join(", "))
                }
            }
            Ty::Handle(name) => write!(f, "handle({})", name.name),
            Ty::Generic(name) => f.write_str(name),
            Ty::Var(_) => f.write_str("?"),
            Ty::Error => f.write_str("<error>"),
        }
    }
}

pub type Subst = HashMap<String, Ty>;

/// Any closure type inside `ty`, including `ty` itself.
pub fn contains_function(ty: &Ty) -> bool {
    match ty {
        Ty::Fn(_, _) => true,
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            contains_function(inner)
        }
        Ty::Array(inner, _) => contains_function(inner),
        Ty::Map(key, value) | Ty::Result(key, value) => {
            contains_function(key) || contains_function(value)
        }
        Ty::FnPtr(params, ret) => params.iter().any(contains_function) || contains_function(ret),
        Ty::Named(_, args) => args.iter().any(contains_function),
        _ => false,
    }
}

/// Any thin contract function pointer inside `ty`, including `ty` itself.
pub fn contains_fnptr(ty: &Ty) -> bool {
    match ty {
        Ty::FnPtr(_, _) => true,
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            contains_fnptr(inner)
        }
        Ty::Array(inner, _) => contains_fnptr(inner),
        Ty::Map(key, value) | Ty::Result(key, value) => {
            contains_fnptr(key) || contains_fnptr(value)
        }
        Ty::Fn(params, ret) => params.iter().any(contains_fnptr) || contains_fnptr(ret),
        Ty::Named(_, args) => args.iter().any(contains_fnptr),
        _ => false,
    }
}

/// Types of every checked expression, keyed by module and byte span.
#[derive(Debug, Default)]
pub struct TypeTable {
    entries: HashMap<(usize, usize, usize), Ty>,
}

impl TypeTable {
    pub fn insert(&mut self, module: usize, span: (usize, usize), ty: Ty) {
        self.entries.insert((module, span.0, span.1), ty);
    }

    pub fn get(&self, module: usize, span: (usize, usize)) -> Option<&Ty> {
        self.entries.get(&(module, span.0, span.1))
    }

    /// Every recorded expression type, for tooling that has to find the type at
    /// a source offset.
    pub fn iter(&self) -> impl Iterator<Item = (usize, lt_syntax::Span, &Ty)> {
        self.entries
            .iter()
            .map(|((module, start, end), ty)| (*module, lt_syntax::Span::new(*start, *end), ty))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

pub fn substitute(ty: &Ty, subst: &Subst) -> Ty {
    match ty {
        Ty::Generic(name) => subst.get(name).cloned().unwrap_or_else(|| ty.clone()),
        Ty::List(inner) => Ty::list(substitute(inner, subst)),
        Ty::Set(inner) => Ty::set(substitute(inner, subst)),
        Ty::Option(inner) => Ty::option(substitute(inner, subst)),
        Ty::Dict(inner) => Ty::dict(substitute(inner, subst)),
        Ty::Map(key, value) => Ty::map(substitute(key, subst), substitute(value, subst)),
        Ty::Result(ok, err) => Ty::result(substitute(ok, subst), substitute(err, subst)),
        Ty::Fn(params, ret) => Ty::Fn(
            params
                .iter()
                .map(|param| substitute(param, subst))
                .collect(),
            Box::new(substitute(ret, subst)),
        ),
        Ty::FnPtr(params, ret) => Ty::FnPtr(
            params
                .iter()
                .map(|param| substitute(param, subst))
                .collect(),
            Box::new(substitute(ret, subst)),
        ),
        Ty::Named(name, args) => Ty::Named(
            name.clone(),
            args.iter().map(|arg| substitute(arg, subst)).collect(),
        ),
        _ => ty.clone(),
    }
}

/// Does this type mention any of the given generic parameter names?
pub fn mentions_any_generic(ty: &Ty, generics: &[String]) -> bool {
    match ty {
        Ty::Generic(name) => generics.iter().any(|g| g == name),
        Ty::List(inner) | Ty::Set(inner) | Ty::Option(inner) | Ty::Dict(inner) => {
            mentions_any_generic(inner, generics)
        }
        Ty::Map(key, value) | Ty::Result(key, value) => {
            mentions_any_generic(key, generics) || mentions_any_generic(value, generics)
        }
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
            params
                .iter()
                .any(|param| mentions_any_generic(param, generics))
                || mentions_any_generic(ret, generics)
        }
        Ty::Named(_, args) => args.iter().any(|arg| mentions_any_generic(arg, generics)),
        _ => false,
    }
}

/// Name occurrences resolved while checking: where the use is, and which
/// declaration (module + span) it refers to. Editors use it for
/// go-to-definition and for highlighting every occurrence of the same binding.
#[derive(Debug, Default)]
pub struct Refs {
    entries: Vec<(usize, Span, usize, Span)>,
}

impl Refs {
    pub fn insert(&mut self, module: usize, from: Span, declaration: (usize, Span)) {
        self.entries
            .push((module, from, declaration.0, declaration.1));
    }

    /// Smallest use span containing `offset`, and the declaration it resolves
    /// to. Smallest wins so that `x` inside `x.field` resolves to `x`.
    pub fn at(&self, module: usize, offset: usize) -> Option<(usize, Span)> {
        let mut best: Option<(usize, usize, Span)> = None;
        for (owner, from, decl_module, decl) in &self.entries {
            if *owner != module || from.start > offset || offset > from.end {
                continue;
            }
            let length = from.end - from.start;
            if best
                .as_ref()
                .is_none_or(|(current, _, _)| length < *current)
            {
                best = Some((length, *decl_module, *decl));
            }
        }
        best.map(|(_, module, decl)| (module, decl))
    }

    /// Every use span in `module` that resolves to `decl` in `decl_module`.
    pub fn occurrences(&self, module: usize, declaration: (usize, Span)) -> Vec<Span> {
        let mut spans: Vec<Span> = self
            .entries
            .iter()
            .filter(|(owner, _, decl_module, decl)| {
                *owner == module && *decl_module == declaration.0 && *decl == declaration.1
            })
            .map(|(_, from, _, _)| *from)
            .collect();
        if declaration.0 == module {
            spans.push(declaration.1);
        }
        spans.sort_by_key(|span| span.start);
        spans.dedup();
        spans
    }

    /// Every module/span that refers to `declaration`, including the
    /// declaration itself.
    pub fn references(&self, declaration: (usize, Span)) -> Vec<(usize, Span)> {
        let mut found: Vec<(usize, Span)> = self
            .entries
            .iter()
            .filter(|(_, _, decl_module, decl)| {
                *decl_module == declaration.0 && *decl == declaration.1
            })
            .map(|(module, from, _, _)| (*module, *from))
            .collect();
        found.push((declaration.0, declaration.1));
        found.sort_by_key(|(module, span)| (*module, span.start));
        found.dedup();
        found
    }

    pub fn iter(&self) -> impl Iterator<Item = (usize, Span, usize, Span)> + '_ {
        self.entries
            .iter()
            .map(|(module, from, decl_module, decl)| (*module, *from, *decl_module, *decl))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod decimal_tests {
    use super::{parse_decimal_literal, DecimalLit};

    #[test]
    fn parses_and_preserves_scale() {
        assert_eq!(
            parse_decimal_literal("1_000.50"),
            Ok(DecimalLit {
                coef: 100050,
                scale: 2
            })
        );
        assert_eq!(
            parse_decimal_literal("0.000"),
            Ok(DecimalLit { coef: 0, scale: 3 })
        );
    }

    #[test]
    fn signed_literals_allow_i128_min_under_minus() {
        use super::parse_signed_decimal_literal;
        assert_eq!(
            parse_signed_decimal_literal("17014118346046923173168730371588410572.8", true),
            Ok(DecimalLit {
                coef: i128::MIN,
                scale: 1
            })
        );
        assert!(
            parse_signed_decimal_literal("17014118346046923173168730371588410572.8", false)
                .is_err()
        );
        assert!(
            parse_signed_decimal_literal("17014118346046923173168730371588410572.9", true).is_err()
        );
    }

    #[test]
    fn trims_only_excess_trailing_zeros() {
        let raw = format!("1.{}", "0".repeat(30));
        assert_eq!(
            parse_decimal_literal(&raw),
            Ok(DecimalLit {
                coef: 10_i128.pow(28),
                scale: 28
            })
        );
        let at_limit = format!("1.{}1", "0".repeat(27));
        assert!(parse_decimal_literal(&at_limit).is_ok());
        let over_limit = format!("1.{}1", "0".repeat(28));
        assert!(parse_decimal_literal(&over_limit).is_err());
        assert!(parse_decimal_literal("1").is_err());
        assert!(parse_decimal_literal("1.").is_err());
        assert!(parse_decimal_literal(".5").is_err());
        assert!(parse_decimal_literal(&format!("{}.0", "9".repeat(40))).is_err());
    }
}
