use super::core::{LtBoundary, LtDisp, LtValidate};
use std::fmt;

/// Immutable byte sequence. It is a newtype rather than `Vec<u8>` so nested
/// containers display it as `Bytes(...)` instead of `List(...)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bytes(pub Vec<u8>);

impl fmt::Display for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&bytes_disp(&self.0))
    }
}

impl LtDisp for Bytes {
    fn lt_disp(&self) -> String {
        self.to_string()
    }
}

impl LtValidate for Bytes {}

impl LtBoundary for Bytes {
    fn lt_boundary(self) -> Self {
        self
    }
}

pub fn bytes_disp(value: &[u8]) -> String {
    let parts: Vec<String> = value.iter().map(|byte| byte.to_string()).collect();
    format!("Bytes({})", parts.join(", "))
}

pub fn bytes_empty() -> Bytes {
    Bytes(Vec::new())
}

pub fn bytes_from_str(value: &str) -> Bytes {
    Bytes(value.as_bytes().to_vec())
}

pub fn bytes_len(value: &Bytes) -> u64 {
    value.0.len() as u64
}

pub fn bytes_get(value: &Bytes, index: u64) -> Option<u8> {
    value.0.get(index as usize).copied()
}

pub fn bytes_slice(value: &Bytes, start: u64, end: u64) -> Bytes {
    let len = value.0.len() as u64;
    let from = start.min(len);
    let to = end.min(len);
    if from >= to {
        return Bytes(Vec::new());
    }
    Bytes(value.0[from as usize..to as usize].to_vec())
}

pub fn bytes_concat(left: &Bytes, right: &Bytes) -> Bytes {
    let mut out = Vec::with_capacity(left.0.len() + right.0.len());
    out.extend_from_slice(&left.0);
    out.extend_from_slice(&right.0);
    Bytes(out)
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
    value: &Bytes,
    offset: u64,
    little: bool,
) -> Option<T> {
    let start = usize::try_from(offset).ok()?;
    let end = start.checked_add(T::WIDTH)?;
    let slice = value.0.get(start..end)?;
    if little {
        T::endian_from_le(slice)
    } else {
        T::endian_from_be(slice)
    }
}

pub fn bytes_put_endian<T: EndianBytes>(
    value: &Bytes,
    offset: u64,
    item: T,
    little: bool,
) -> Option<Bytes> {
    let start = usize::try_from(offset).ok()?;
    let end = start.checked_add(T::WIDTH)?;
    if end > value.0.len() {
        return None;
    }
    let raw = if little {
        item.endian_to_le()
    } else {
        item.endian_to_be()
    };
    let mut out = value.0.clone();
    out[start..end].copy_from_slice(&raw);
    Some(Bytes(out))
}

