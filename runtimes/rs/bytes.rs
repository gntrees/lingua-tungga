use super::core::{LtDisp, LtValidate};

/// Bytes is `Vec<u8>` in Rust, so its display goes through this explicit
/// helper to stay distinct from `List<U8>` (which uses `List(...)`).
pub fn bytes_disp(value: &[u8]) -> String {
    let parts: Vec<String> = value.iter().map(|byte| byte.to_string()).collect();
    format!("Bytes({})", parts.join(", "))
}

pub fn bytes_empty() -> Vec<u8> {
    Vec::new()
}

pub fn bytes_from_str(value: &str) -> Vec<u8> {
    value.as_bytes().to_vec()
}

pub fn bytes_to_str(value: &[u8]) -> Option<String> {
    if value.contains(&0) {
        return None;
    }
    std::str::from_utf8(value).ok().map(str::to_string)
}

pub fn bytes_len(value: &[u8]) -> i64 {
    value.len() as i64
}

pub fn bytes_get(value: &[u8], index: i64) -> Option<i64> {
    if index < 0 || (index as usize) >= value.len() {
        None
    } else {
        Some(value[index as usize] as i64)
    }
}

pub fn bytes_slice(value: &[u8], start: i64, end: i64) -> Vec<u8> {
    let len = value.len() as i64;
    let from = if start < 0 { start.saturating_add(len) } else { start }.clamp(0, len);
    let to = if end < 0 { end.saturating_add(len) } else { end }.clamp(0, len);
    if from >= to {
        return Vec::new();
    }
    value[from as usize..to as usize].to_vec()
}

pub fn bytes_concat(left: &[u8], right: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(left.len() + right.len());
    out.extend_from_slice(left);
    out.extend_from_slice(right);
    out
}


// --- Endian helpers for fixed-width integers -------------------------------

pub trait EndianBytes: Sized + Copy {
    const WIDTH: usize;
    fn endian_from_le(bytes: &[u8]) -> Option<Self>;
    fn endian_from_be(bytes: &[u8]) -> Option<Self>;
    fn endian_to_le(self) -> Vec<u8>;
    fn endian_to_be(self) -> Vec<u8>;
}

macro_rules! endian_impl {
    ($ty:ty, $width:expr) => {
        impl EndianBytes for $ty {
            const WIDTH: usize = $width;
            fn endian_from_le(bytes: &[u8]) -> Option<Self> {
                let array: [u8; $width] = bytes.try_into().ok()?;
                Some(<$ty>::from_le_bytes(array))
            }
            fn endian_from_be(bytes: &[u8]) -> Option<Self> {
                let array: [u8; $width] = bytes.try_into().ok()?;
                Some(<$ty>::from_be_bytes(array))
            }
            fn endian_to_le(self) -> Vec<u8> {
                self.to_le_bytes().to_vec()
            }
            fn endian_to_be(self) -> Vec<u8> {
                self.to_be_bytes().to_vec()
            }
        }
    };
}

endian_impl!(u8, 1);
endian_impl!(u16, 2);
endian_impl!(u32, 4);
endian_impl!(u64, 8);
endian_impl!(u128, 16);
endian_impl!(i8, 1);
endian_impl!(i16, 2);
endian_impl!(i32, 4);
endian_impl!(i64, 8);
endian_impl!(i128, 16);

pub fn bytes_get_endian<T: EndianBytes>(
    value: &[u8],
    offset: u64,
    little: bool,
) -> Option<T> {
    let start = usize::try_from(offset).ok()?;
    let end = start.checked_add(T::WIDTH)?;
    let slice = value.get(start..end)?;
    if little {
        T::endian_from_le(slice)
    } else {
        T::endian_from_be(slice)
    }
}

pub fn bytes_put_endian<T: EndianBytes>(
    value: &[u8],
    offset: u64,
    item: T,
    little: bool,
) -> Option<Vec<u8>> {
    let start = usize::try_from(offset).ok()?;
    let end = start.checked_add(T::WIDTH)?;
    if end > value.len() {
        return None;
    }
    let raw = if little {
        item.endian_to_le()
    } else {
        item.endian_to_be()
    };
    let mut out = value.to_vec();
    out[start..end].copy_from_slice(&raw);
    Some(out)
}
