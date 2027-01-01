// Shared traits and scalar runtime implementations.
pub trait LtDisp {
    fn lt_disp(&self) -> String;
}

pub trait LtValidate {
    fn lt_validate(&self) {}
}

impl LtValidate for i64 {}
macro_rules! fixed_core {
    ($($ty:ty),*) => {
        $(
            impl LtValidate for $ty {}
            impl LtDisp for $ty {
                fn lt_disp(&self) -> String { self.to_string() }
            }
        )*
    };
}
fixed_core!(u8, u16, u32, u64, u128, i8, i16, i32, i128);
impl LtValidate for bool {}
impl LtValidate for () {}
impl LtValidate for *mut core::ffi::c_void {}
impl LtValidate for *const core::ffi::c_void {}

macro_rules! imply_validate_fn {
    () => {
        impl<R> LtValidate for fn() -> R {}
        impl<R> LtValidate for extern "C" fn() -> R {}
    };
    ($($arg:ident),+) => {
        impl<R, $($arg),+> LtValidate for fn($($arg),+) -> R {}
        impl<R, $($arg),+> LtValidate for extern "C" fn($($arg),+) -> R {}
    };
}
imply_validate_fn!();
imply_validate_fn!(A);
imply_validate_fn!(A, B);
imply_validate_fn!(A, B, C);
imply_validate_fn!(A, B, C, D);
imply_validate_fn!(A, B, C, D, E);
imply_validate_fn!(A, B, C, D, E, F);
imply_validate_fn!(A, B, C, D, E, F, G);
imply_validate_fn!(A, B, C, D, E, F, G, H);
imply_validate_fn!(A, B, C, D, E, F, G, H, I);
imply_validate_fn!(A, B, C, D, E, F, G, H, I, J);
imply_validate_fn!(A, B, C, D, E, F, G, H, I, J, K);
imply_validate_fn!(A, B, C, D, E, F, G, H, I, J, K, L);
impl LtValidate for String {
    fn lt_validate(&self) { validate_str(self); }
}
impl LtValidate for str {
    fn lt_validate(&self) { validate_str(self); }
}

/// Host strings crossing `api` must satisfy the LT `Str` invariant.
pub fn validate_str(value: &str) {
    if value.as_bytes().contains(&0) {
        panic!("Str contains U+0000");
    }
}

impl LtDisp for i64 {
    fn lt_disp(&self) -> String { self.to_string() }
}
impl LtDisp for bool {
    fn lt_disp(&self) -> String { self.to_string() }
}
impl LtDisp for String {
    fn lt_disp(&self) -> String { self.clone() }
}
impl LtDisp for str {
    fn lt_disp(&self) -> String { self.to_string() }
}
impl LtDisp for () {
    fn lt_disp(&self) -> String { "()".to_string() }
}


/// Convert a host `Ascii` value under `api(convert)`: non-ASCII -> '?'.
pub fn ascii_boundary(value: String) -> String {
    value.chars().map(|ch| if (ch as u32) <= 0x7F { ch } else { '?' }).collect()
}

/// Convert a host value crossing `api(convert)`.
pub trait LtBoundary {
    fn lt_boundary(self) -> Self;
}

macro_rules! boundary_identity {
    ($($ty:ty),*) => {
        $(impl LtBoundary for $ty { fn lt_boundary(self) -> Self { self } })*
    };
}
boundary_identity!(u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize, bool, (), *mut core::ffi::c_void, *const core::ffi::c_void);
impl<R> LtBoundary for fn() -> R { fn lt_boundary(self) -> Self { self } }
impl<R> LtBoundary for extern "C" fn() -> R { fn lt_boundary(self) -> Self { self } }
macro_rules! boundary_fn {
    ($($arg:ident),+) => {
        impl<R, $($arg),+> LtBoundary for fn($($arg),+) -> R { fn lt_boundary(self) -> Self { self } }
        impl<R, $($arg),+> LtBoundary for extern "C" fn($($arg),+) -> R { fn lt_boundary(self) -> Self { self } }
    };
}
boundary_fn!(A);
boundary_fn!(A, B);
boundary_fn!(A, B, C);
boundary_fn!(A, B, C, D);
boundary_fn!(A, B, C, D, E);
boundary_fn!(A, B, C, D, E, F);
boundary_fn!(A, B, C, D, E, F, G);
boundary_fn!(A, B, C, D, E, F, G, H);
boundary_fn!(A, B, C, D, E, F, G, H, I);
boundary_fn!(A, B, C, D, E, F, G, H, I, J);
boundary_fn!(A, B, C, D, E, F, G, H, I, J, K);
boundary_fn!(A, B, C, D, E, F, G, H, I, J, K, L);
impl LtBoundary for String { fn lt_boundary(self) -> Self { self } }

pub fn expect_contains<S: AsRef<str>>(ok: bool, needle: S) {
    if !ok {
        panic!(
            "assertion failed: expected container to contain {}",
            needle.as_ref()
        );
    }
}
