//! Host-only value helpers for the interpreter: Decimal, Bytes, JsonNumber.

use crate::int::NumError;
use crate::json::{parse_json, Json};
use crate::value::{bool_, err, fixed, none, ok, some, str_, Val};
use lt_hir::DecimalWidth;

pub const MAX_SCALE: u8 = 28;

pub fn pow10_i128(exp: u32) -> Option<i128> {
    10i128.checked_pow(exp)
}

pub fn dec_fits(coef: i128, width: DecimalWidth) -> bool {
    match width {
        DecimalWidth::I64 => coef >= i64::MIN as i128 && coef <= i64::MAX as i128,
        DecimalWidth::I128 => true,
    }
}

pub fn dec_format(coef: i128, scale: u8) -> String {
    if scale == 0 {
        return coef.to_string();
    }
    let scale = scale as usize;
    let sign = if coef < 0 { "-" } else { "" };
    let digits = coef.unsigned_abs().to_string();
    let padded = if digits.len() <= scale {
        format!("{}{}", "0".repeat(scale - digits.len() + 1), digits)
    } else {
        digits
    };
    let split = padded.len() - scale;
    format!("{sign}{}.{}", &padded[..split], &padded[split..])
}

fn decimal_parts(text: &str) -> Option<(bool, String, i64, i64)> {
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    let mut neg = false;
    if matches!(bytes.get(pos), Some(b'+') | Some(b'-')) {
        neg = bytes[pos] == b'-';
        pos += 1;
    }
    let int_start = pos;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        pos += 1;
    }
    if pos == int_start {
        return None;
    }
    let int_part = &text[int_start..pos];
    let mut frac = "";
    if bytes.get(pos) == Some(&b'.') {
        pos += 1;
        let frac_start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos == frac_start {
            return None;
        }
        frac = &text[frac_start..pos];
    }
    let mut exp: i64 = 0;
    if matches!(bytes.get(pos), Some(b'e') | Some(b'E')) {
        pos += 1;
        let mut exp_neg = false;
        if matches!(bytes.get(pos), Some(b'+') | Some(b'-')) {
            exp_neg = bytes[pos] == b'-';
            pos += 1;
        }
        let exp_start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos == exp_start {
            return None;
        }
        let trimmed = text[exp_start..pos].trim_start_matches('0');
        if trimmed.len() > 6 {
            return None;
        }
        let mag = if trimmed.is_empty() {
            0
        } else {
            trimmed.parse::<i64>().ok()?
        };
        exp = if exp_neg { -mag } else { mag };
    }
    if pos != bytes.len() {
        return None;
    }
    let mut digits = String::with_capacity(int_part.len() + frac.len());
    digits.push_str(int_part);
    digits.push_str(frac);
    let trimmed = digits.trim_start_matches('0').to_string();
    Some((neg && !trimmed.is_empty(), trimmed, frac.len() as i64, exp))
}

/// Parse a dynamic `Decimal` lexeme (strict grammar, no around whitespace).
pub fn dec_parse_dynamic(text: &str) -> Option<(i128, u8)> {
    let (neg, mut digits, frac_len, exp) = decimal_parts(text)?;
    if digits.is_empty() {
        return Some((0, 0));
    }
    let mut scale = frac_len - exp;
    if scale > MAX_SCALE as i64 {
        let excess = scale - MAX_SCALE as i64;
        let trailing = digits.chars().rev().take_while(|c| *c == '0').count() as i64;
        if trailing < excess {
            return None;
        }
        let keep = digits.len() - excess as usize;
        digits.truncate(keep);
        scale = MAX_SCALE as i64;
    }
    if scale < 0 {
        let shift = -scale;
        if shift > 39 || digits.len() as i64 + shift > 39 {
            return None;
        }
        digits.push_str(&"0".repeat(shift as usize));
        scale = 0;
    }
    let magnitude = digits.parse::<u128>().ok()?;
    let coef = if neg {
        if magnitude == (1u128 << 127) {
            i128::MIN
        } else if magnitude < (1u128 << 127) {
            -(magnitude as i128)
        } else {
            return None;
        }
    } else if magnitude <= i128::MAX as u128 {
        magnitude as i128
    } else {
        return None;
    };
    Some((coef, scale as u8))
}

pub fn dec_parse_fixed(text: &str, scale: u8, width: DecimalWidth) -> Option<i128> {
    let (neg, mut digits, frac_len, exp) = decimal_parts(text)?;
    if digits.is_empty() {
        return Some(0);
    }
    let shift = exp - frac_len + scale as i64;
    let magnitude = if shift >= 0 {
        if shift > 40 || digits.len() as i64 + shift > 40 {
            return None;
        }
        digits.push_str(&"0".repeat(shift as usize));
        digits.parse::<u128>().ok()?
    } else {
        let drop = -shift;
        if drop > digits.len() as i64 {
            return None;
        }
        let end = digits.len() - drop as usize;
        if digits.as_bytes()[end..].iter().any(|b| *b != b'0') {
            return None;
        }
        let kept = &digits[..end];
        if kept.is_empty() {
            0
        } else {
            kept.parse::<u128>().ok()?
        }
    };
    let coef = if neg {
        if magnitude == (1u128 << 127) {
            i128::MIN
        } else if magnitude < (1u128 << 127) {
            -(magnitude as i128)
        } else {
            return None;
        }
    } else if magnitude <= i128::MAX as u128 {
        magnitude as i128
    } else {
        return None;
    };
    dec_fits(coef, width).then_some(coef)
}

pub fn dec_cmp(a: (i128, u8), b: (i128, u8)) -> std::cmp::Ordering {
    let key = |(coef, scale): (i128, u8)| -> (bool, String, String) {
        if coef == 0 {
            return (false, "0".to_string(), String::new());
        }
        let neg = coef < 0;
        let digits = coef.unsigned_abs().to_string();
        let scale = scale as usize;
        let (int_part, frac) = if digits.len() <= scale {
            (
                "0".to_string(),
                format!("{}{}", "0".repeat(scale - digits.len()), digits),
            )
        } else {
            let split = digits.len() - scale;
            (digits[..split].to_string(), digits[split..].to_string())
        };
        let int_part = int_part.trim_start_matches('0');
        let int_part = if int_part.is_empty() { "0" } else { int_part };
        (neg, int_part.to_string(), frac)
    };
    let (an, ai, af) = key(a);
    let (bn, bi, bf) = key(b);
    if an != bn {
        return if an {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        };
    }
    let max_frac = af.len().max(bf.len());
    let ap = format!("{}{}", af, "0".repeat(max_frac - af.len()));
    let bp = format!("{}{}", bf, "0".repeat(max_frac - bf.len()));
    let ord = ai
        .len()
        .cmp(&bi.len())
        .then_with(|| ai.cmp(&bi))
        .then_with(|| ap.cmp(&bp));
    if an {
        ord.reverse()
    } else {
        ord
    }
}

pub fn dec_align(coef: i128, from: u8, to: u8) -> Option<i128> {
    if from == to {
        return Some(coef);
    }
    if from < to {
        coef.checked_mul(pow10_i128((to - from) as u32)?)
    } else {
        let drops = pow10_i128((from - to) as u32)?;
        if coef % drops != 0 {
            None
        } else {
            Some(coef / drops)
        }
    }
}

fn round_quotient(num: i128, den: i128, mode: &str) -> Option<i128> {
    if den == 0 {
        return None;
    }
    let (num, den) = if den < 0 { (-num, -den) } else { (num, den) };
    let q = num / den;
    let r = num % den;
    if r == 0 {
        return Some(q);
    }
    let negative = num < 0;
    let twice = r.unsigned_abs().checked_mul(2)?;
    let den_u = den.unsigned_abs();
    let away = if negative { -1 } else { 1 };
    Some(match mode {
        "Trunc" => q,
        "Floor" => {
            if negative {
                q - 1
            } else {
                q
            }
        }
        "Ceil" => {
            if negative {
                q
            } else {
                q + 1
            }
        }
        "HalfUp" => {
            if twice >= den_u {
                q + away
            } else {
                q
            }
        }
        "HalfEven" => {
            if twice > den_u {
                q + away
            } else if twice < den_u {
                q
            } else if q % 2 == 0 {
                q
            } else {
                q + away
            }
        }
        _ => q,
    })
}

pub fn dec_round_to_scale(coef: i128, from: u8, to: u8, mode: &str) -> Option<i128> {
    if from == to {
        return Some(coef);
    }
    if from < to {
        coef.checked_mul(pow10_i128((to - from) as u32)?)
    } else {
        let den = pow10_i128((from - to) as u32)?;
        round_quotient(coef, den, mode)
    }
}

pub fn dec_add(a: (i128, u8), b: (i128, u8)) -> Result<(i128, u8), NumError> {
    let scale = a.1.max(b.1);
    let left = dec_align(a.0, a.1, scale).ok_or(NumError::Overflow)?;
    let right = dec_align(b.0, b.1, scale).ok_or(NumError::Overflow)?;
    left.checked_add(right)
        .map(|v| (v, scale))
        .ok_or(NumError::Overflow)
}

pub fn dec_sub(a: (i128, u8), b: (i128, u8)) -> Result<(i128, u8), NumError> {
    let scale = a.1.max(b.1);
    let left = dec_align(a.0, a.1, scale).ok_or(NumError::Overflow)?;
    let right = dec_align(b.0, b.1, scale).ok_or(NumError::Overflow)?;
    left.checked_sub(right)
        .map(|v| (v, scale))
        .ok_or(NumError::Overflow)
}

pub fn dec_mul(a: (i128, u8), b: (i128, u8)) -> Result<(i128, u8), NumError> {
    let scale = a.1 as u16 + b.1 as u16;
    if scale > MAX_SCALE as u16 {
        return Err(NumError::ScaleOverflow);
    }
    a.0.checked_mul(b.0)
        .map(|v| (v, scale as u8))
        .ok_or(NumError::Overflow)
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

pub fn dec_div(a: (i128, u8), b: (i128, u8)) -> Result<(i128, u8), NumError> {
    if b.0 == 0 {
        return Err(NumError::DivisionByZero);
    }
    let base_scale = a.1.max(b.1);
    if a.0 == 0 {
        return Ok((0, base_scale));
    }
    let mut numerator = dec_align(a.0, a.1, base_scale).ok_or(NumError::Overflow)?;
    let mut denominator = dec_align(b.0, b.1, base_scale).ok_or(NumError::Overflow)?;
    if denominator < 0 {
        numerator = numerator.checked_neg().ok_or(NumError::Overflow)?;
        denominator = denominator.checked_neg().ok_or(NumError::Overflow)?;
    }
    let g = gcd(numerator.unsigned_abs(), denominator.unsigned_abs());
    numerator /= g as i128;
    denominator /= g as i128;
    let mut rest = denominator.unsigned_abs();
    let mut twos = 0u32;
    let mut fives = 0u32;
    while rest.is_multiple_of(2) {
        rest /= 2;
        twos += 1;
    }
    while rest.is_multiple_of(5) {
        rest /= 5;
        fives += 1;
    }
    if rest != 1 {
        return Err(NumError::NonTerminating);
    }
    let required = twos.max(fives);
    let scale = (base_scale as u32).max(required);
    if scale > MAX_SCALE as u32 {
        return Err(NumError::ScaleOverflow);
    }
    let power = pow10_i128(scale).ok_or(NumError::Overflow)?;
    if power % denominator != 0 {
        return Err(NumError::NonTerminating);
    }
    let factor = power / denominator;
    let scaled = numerator.checked_mul(factor).ok_or(NumError::Overflow)?;
    Ok((scaled, scale as u8))
}

pub fn dec_rem(a: (i128, u8), b: (i128, u8)) -> Result<(i128, u8), NumError> {
    if b.0 == 0 {
        return Err(NumError::DivisionByZero);
    }
    let scale = a.1.max(b.1);
    let left = dec_align(a.0, a.1, scale).ok_or(NumError::Overflow)?;
    let right = dec_align(b.0, b.1, scale).ok_or(NumError::Overflow)?;
    let rem = if right == -1 {
        0
    } else {
        left.checked_rem(right).ok_or(NumError::Overflow)?
    };
    Ok((rem, scale))
}

pub fn dec_round_scaled(args: &[Val], mode: &Val) -> Result<(i128, u8), NumError> {
    let num = match args.first() {
        Some(Val::Int(v)) => *v,
        Some(Val::Decimal { coef, .. }) => *coef,
        _ => return Err(NumError::Overflow),
    };
    let _ = mode;
    Ok((num, 0))
}

// --- Bytes -------------------------------------------------------------

pub fn bytes_to_str(kind: lt_hir::TextType, bytes: &[u8], little: bool) -> Option<String> {
    match kind {
        lt_hir::TextType::Utf8 | lt_hir::TextType::Ascii => {
            if kind == lt_hir::TextType::Ascii && bytes.iter().any(|b| *b > 0x7F) {
                return None;
            }
            std::str::from_utf8(bytes).ok().map(str::to_string)
        }
        lt_hir::TextType::Utf16 => {
            if !bytes.len().is_multiple_of(2) {
                return None;
            }
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|chunk| {
                    if little {
                        u16::from_le_bytes([chunk[0], chunk[1]])
                    } else {
                        u16::from_be_bytes([chunk[0], chunk[1]])
                    }
                })
                .collect();
            let mut out = String::new();
            for ch in char::decode_utf16(units) {
                match ch {
                    Ok(c) => out.push(c),
                    Err(_) => return None,
                }
            }
            Some(out)
        }
        lt_hir::TextType::Utf32 => {
            if !bytes.len().is_multiple_of(4) {
                return None;
            }
            let mut out = String::new();
            for chunk in bytes.chunks_exact(4) {
                let cp = if little {
                    u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
                } else {
                    u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
                };
                out.push(char::from_u32(cp)?);
            }
            Some(out)
        }
    }
}

pub fn text_to_bytes(kind: lt_hir::TextType, text: &str, little: bool) -> Option<Vec<u8>> {
    match kind {
        lt_hir::TextType::Utf8 => Some(text.as_bytes().to_vec()),
        lt_hir::TextType::Ascii => {
            if text.chars().any(|ch| ch as u32 > 0x7F) {
                None
            } else {
                Some(text.as_bytes().to_vec())
            }
        }
        lt_hir::TextType::Utf16 => {
            let units: Vec<u16> = text.encode_utf16().collect();
            let mut out = Vec::with_capacity(units.len() * 2);
            for unit in units {
                let b = if little {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                };
                out.extend_from_slice(&b);
            }
            Some(out)
        }
        lt_hir::TextType::Utf32 => {
            let mut out = Vec::new();
            for ch in text.chars() {
                let b = if little {
                    (ch as u32).to_le_bytes()
                } else {
                    (ch as u32).to_be_bytes()
                };
                out.extend_from_slice(&b);
            }
            Some(out)
        }
    }
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

pub fn hex_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        out.push((hex_val(pair[0])? << 4) | hex_val(pair[1])?);
    }
    Some(out)
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(B64[(b0 >> 2) as usize] as char);
        out.push(B64[(((b0 & 3) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            B64[(((b1 & 15) << 2) | (b2 >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[(b2 & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn b64_val(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::new();
    for (i, chunk) in bytes.chunks_exact(4).enumerate() {
        let last = (i + 1) * 4 == bytes.len();
        let c0 = b64_val(chunk[0])?;
        let c1 = b64_val(chunk[1])?;
        let pad2 = chunk[2] == b'=';
        let pad3 = chunk[3] == b'=';
        if pad2 && !pad3 {
            return None;
        }
        if (pad2 || pad3) && !last {
            return None;
        }
        if pad2 {
            if c1 & 0x0F != 0 {
                return None;
            }
            out.push((c0 << 2) | (c1 >> 4));
            continue;
        }
        let c2 = b64_val(chunk[2])?;
        if pad3 {
            if c2 & 0x03 != 0 {
                return None;
            }
            out.push((c0 << 2) | (c1 >> 4));
            out.push(((c1 & 0x0F) << 4) | (c2 >> 2));
            continue;
        }
        let c3 = b64_val(chunk[3])?;
        out.push((c0 << 2) | (c1 >> 4));
        out.push(((c1 & 0x0F) << 4) | (c2 >> 2));
        out.push(((c2 & 0x03) << 6) | c3);
    }
    Some(out)
}

// --- JSON <-> Value ----------------------------------------------------

pub fn valid_json_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    if bytes.get(pos) == Some(&b'-') {
        pos += 1;
    }
    match bytes.get(pos) {
        Some(b'0') => pos += 1,
        Some(b'1'..=b'9') => {
            pos += 1;
            while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                pos += 1;
            }
        }
        _ => return false,
    }
    if bytes.get(pos) == Some(&b'.') {
        pos += 1;
        let start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos == start {
            return false;
        }
    }
    if matches!(bytes.get(pos), Some(b'e') | Some(b'E')) {
        pos += 1;
        if matches!(bytes.get(pos), Some(b'+') | Some(b'-')) {
            pos += 1;
        }
        let start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos == start {
            return false;
        }
    }
    pos == bytes.len()
}

fn value_variant(ir: &lt_ir::IrProgram, prelude: usize, variant: &str, payload: Vec<Val>) -> Val {
    Val::Variant {
        ty: crate::ir_interp::named_tag(ir, prelude, "Value"),
        variant: variant.to_string(),
        payload,
    }
}

fn json_to_value(ir: &lt_ir::IrProgram, prelude: usize, json: &Json) -> Val {
    match json {
        Json::Null => value_variant(ir, prelude, "Null", Vec::new()),
        Json::Bool(b) => value_variant(ir, prelude, "Bool", vec![bool_(*b)]),
        Json::Num(n) => value_variant(
            ir,
            prelude,
            "Int",
            vec![fixed(
                crate::int::IntType::I64,
                crate::int::IntValue::Signed(*n as i128),
            )],
        ),
        Json::RawNum(raw) => {
            if !raw.contains('.') && !raw.contains('e') && !raw.contains('E') {
                if let Ok(n) = raw.parse::<i64>() {
                    return value_variant(
                        ir,
                        prelude,
                        "Int",
                        vec![fixed(
                            crate::int::IntType::I64,
                            crate::int::IntValue::Signed(n as i128),
                        )],
                    );
                }
            }
            value_variant(ir, prelude, "Number", vec![Val::JsonNumber(raw.clone())])
        }
        Json::Str(s) => value_variant(ir, prelude, "Str", vec![str_(s)]),
        Json::Arr(items) => value_variant(
            ir,
            prelude,
            "Array",
            vec![Val::List(
                items
                    .iter()
                    .map(|item| json_to_value(ir, prelude, item))
                    .collect(),
            )],
        ),
        Json::Obj(fields) => value_variant(
            ir,
            prelude,
            "Object",
            vec![Val::Dict(
                fields
                    .iter()
                    .map(|(k, v)| (str_(k), json_to_value(ir, prelude, v)))
                    .collect(),
            )],
        ),
    }
}

fn value_to_json(val: &Val) -> Result<Json, String> {
    let Val::Variant {
        variant, payload, ..
    } = val
    else {
        return Err("json expects a json.Value".to_string());
    };
    match variant.as_str() {
        "Null" => Ok(Json::Null),
        "Bool" => match payload.first() {
            Some(Val::Bool(b)) => Ok(Json::Bool(*b)),
            _ => Err("json.Value.Bool expects Bool".to_string()),
        },
        "Int" => match payload.first() {
            Some(v) => match crate::value::numeric_i128(v) {
                Some(n) => Ok(Json::Num(n as i64)),
                None => Err("json.Value.Int expects I64".to_string()),
            },
            None => Err("json.Value.Int expects I64".to_string()),
        },
        "Number" => match payload.first() {
            Some(Val::JsonNumber(raw)) => Ok(Json::RawNum(raw.clone())),
            _ => Err("json.Value.Number expects JsonNumber".to_string()),
        },
        "Str" => match payload.first() {
            Some(Val::Str(s)) => Ok(Json::Str(s.clone())),
            _ => Err("json.Value.Str expects Utf8".to_string()),
        },
        "Array" => match payload.first() {
            Some(Val::List(items)) => items
                .iter()
                .map(value_to_json)
                .collect::<Result<Vec<_>, _>>()
                .map(Json::Arr),
            _ => Err("json.Value.Array expects List".to_string()),
        },
        "Object" => match payload.first() {
            Some(Val::Dict(entries)) => {
                let mut fields = Vec::new();
                for (k, v) in entries {
                    let Val::Str(key) = k else {
                        return Err("json object keys must be strings".to_string());
                    };
                    fields.push((key.clone(), value_to_json(v)?));
                }
                Ok(Json::Obj(fields))
            }
            _ => Err("json.Value.Object expects Dict".to_string()),
        },
        other => Err(format!("unknown json.Value variant `{other}`")),
    }
}

pub fn decode_json_ir(
    ir: &lt_ir::IrProgram,
    prelude: usize,
    text: &str,
    pretty: bool,
    args: &[Val],
) -> Result<Val, String> {
    if pretty {
        let value = args
            .first()
            .ok_or_else(|| "json.pretty expects 2 arguments".to_string())?;
        let json = value_to_json(value)?;
        let indent = args
            .get(1)
            .and_then(crate::value::numeric_i128)
            .unwrap_or(2)
            .max(0) as usize;
        return Ok(str_(&pretty_json(&json, indent)));
    }
    if args.len() == 1 {
        if let Some(value) = args.first() {
            if matches!(value, Val::Variant { .. }) {
                let json = value_to_json(value)?;
                return Ok(str_(&json.to_string()));
            }
        }
    }
    let parsed = parse_json(text).map_err(|e| e.to_string())?;
    Ok(json_to_value(ir, prelude, &parsed))
}

pub fn json_parse_result(ir: &lt_ir::IrProgram, prelude: usize, text: &str) -> Val {
    match parse_json(text) {
        Ok(json) => ok(json_to_value(ir, prelude, &json)),
        Err(e) => err(str_(&e)),
    }
}

pub fn pretty_json(json: &Json, indent: usize) -> String {
    fn write(v: &Json, out: &mut String, depth: usize, indent: usize) {
        match v {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Num(n) => out.push_str(&n.to_string()),
            Json::RawNum(raw) => out.push_str(raw),
            Json::Str(s) => out.push_str(&crate::json::quote(s)),
            Json::Arr(items) => {
                if items.is_empty() {
                    out.push_str("[]");
                    return;
                }
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push('\n');
                    out.push_str(&" ".repeat((depth + 1) * indent));
                    write(item, out, depth + 1, indent);
                }
                out.push('\n');
                out.push_str(&" ".repeat(depth * indent));
                out.push(']');
            }
            Json::Obj(fields) => {
                if fields.is_empty() {
                    out.push_str("{}");
                    return;
                }
                out.push('{');
                for (i, (k, val)) in fields.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push('\n');
                    out.push_str(&" ".repeat((depth + 1) * indent));
                    out.push_str(&crate::json::quote(k));
                    out.push_str(": ");
                    write(val, out, depth + 1, indent);
                }
                out.push('\n');
                out.push_str(&" ".repeat(depth * indent));
                out.push('}');
            }
        }
    }
    let mut out = String::new();
    write(json, &mut out, 0, indent);
    out
}

pub fn json_number_result(text: &str) -> Val {
    if valid_json_number(text) {
        some(Val::JsonNumber(text.to_string()))
    } else {
        none()
    }
}

pub fn stringify_value(val: &Val, pretty: bool, indent: usize) -> Result<String, String> {
    let json = value_to_json(val)?;
    if pretty {
        Ok(pretty_json(&json, indent))
    } else {
        Ok(json.to_string())
    }
}
