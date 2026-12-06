//! Rust ABI spike for the Lingua Tungga runtime-free `api` profile.
//!
//! Not a backend: this only proves that the C contract shapes survive a real
//! Rust `staticlib`/`cdylib` and a plain C caller. The emitter will generate
//! these shapes instead of hand-writing them.

use std::os::raw::c_char;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LtStr {
    pub ptr: *const u8,
    pub len: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Book {
    pub title: LtStr,
    pub pages: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ArrI64x2 {
    pub v: [i64; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Grid {
    pub cells: ArrI64x2,
}

/// API enums are emitted as an explicit tag + union, never as a Rust `enum`.
/// This keeps the layout identical to C without relying on `repr(C)` enum
/// payload rules.
#[repr(C)]
#[derive(Clone, Copy)]
pub union GenrePayload {
    pub reference: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Genre {
    pub tag: u8,
    pub payload: GenrePayload,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct OptBook {
    pub tag: u8,
    pub value: Book,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union ResI64StrPayload {
    pub ok: i64,
    pub err: LtStr,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ResI64Str {
    pub tag: u8,
    pub payload: ResI64StrPayload,
}

#[no_mangle]
pub extern "C" fn shop_book(title: LtStr, pages: i64) -> Book {
    Book { title, pages }
}

#[no_mangle]
pub extern "C" fn shop_make_grid(a: i64, b: i64) -> Grid {
    Grid {
        cells: ArrI64x2 { v: [a, b] },
    }
}

#[no_mangle]
pub extern "C" fn shop_first_cell(grid: Grid) -> OptBook {
    OptBook {
        tag: 0,
        value: Book {
            title: LtStr {
                ptr: std::ptr::null(),
                len: 0,
            },
            pages: grid.cells.v[0],
        },
    }
}

#[no_mangle]
pub extern "C" fn shop_label(book: Book) -> Genre {
    if book.pages > 100 {
        Genre {
            tag: 1,
            payload: GenrePayload {
                reference: book.pages,
            },
        }
    } else {
        Genre {
            tag: 0,
            payload: GenrePayload { reference: 0 },
        }
    }
}

#[no_mangle]
pub extern "C" fn shop_parse(text: LtStr) -> OptBook {
    let bytes = if text.ptr.is_null() || text.len == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(text.ptr, text.len) }
    };
    if bytes.is_empty() {
        OptBook {
            tag: 0,
            value: Book {
                title: LtStr {
                    ptr: std::ptr::null(),
                    len: 0,
                },
                pages: 0,
            },
        }
    } else {
        OptBook {
            tag: 1,
            value: Book {
                title: text,
                pages: bytes.len() as i64,
            },
        }
    }
}

/// LT `Int` arithmetic must wrap. The emitter must never rely on Rust's
/// debug-mode overflow checks.
#[no_mangle]
pub extern "C" fn shop_iadd(a: i64, b: i64) -> i64 {
    a.wrapping_add(b)
}

#[no_mangle]
pub extern "C" fn shop_imul(a: i64, b: i64) -> i64 {
    a.wrapping_mul(b)
}

/// `Str.len` counts Unicode scalar values, matching the other targets.
#[no_mangle]
pub extern "C" fn shop_str_len(text: LtStr) -> i64 {
    if text.ptr.is_null() {
        return 0;
    }
    let bytes = unsafe { std::slice::from_raw_parts(text.ptr, text.len) };
    match std::str::from_utf8(bytes) {
        Ok(value) => value.chars().count() as i64,
        Err(_) => text.len as i64,
    }
}

#[no_mangle]
pub extern "C" fn shop_result_ok(value: i64) -> ResI64Str {
    ResI64Str {
        tag: 0,
        payload: ResI64StrPayload { ok: value },
    }
}

/* Layout probes: the C caller compares these with sizeof/offsetof. */
#[no_mangle]
pub extern "C" fn shop_sizeof_book() -> usize {
    std::mem::size_of::<Book>()
}

#[no_mangle]
pub extern "C" fn shop_offsetof_book_pages() -> usize {
    std::mem::offset_of!(Book, pages)
}

#[no_mangle]
pub extern "C" fn shop_sizeof_grid() -> usize {
    std::mem::size_of::<Grid>()
}

#[no_mangle]
pub extern "C" fn shop_sizeof_genre() -> usize {
    std::mem::size_of::<Genre>()
}

#[no_mangle]
pub extern "C" fn shop_offsetof_genre_payload() -> usize {
    std::mem::offset_of!(Genre, payload)
}

#[no_mangle]
pub extern "C" fn shop_sizeof_optbook() -> usize {
    std::mem::size_of::<OptBook>()
}

#[no_mangle]
pub extern "C" fn shop_offsetof_optbook_value() -> usize {
    std::mem::offset_of!(OptBook, value)
}

#[no_mangle]
pub extern "C" fn shop_sizeof_result() -> usize {
    std::mem::size_of::<ResI64Str>()
}

#[no_mangle]
pub extern "C" fn shop_offsetof_result_payload() -> usize {
    std::mem::offset_of!(ResI64Str, payload)
}

#[no_mangle]
pub extern "C" fn shop_result_err(ptr: *const c_char, len: usize) -> ResI64Str {
    ResI64Str {
        tag: 1,
        payload: ResI64StrPayload {
            err: LtStr {
                ptr: ptr.cast::<u8>(),
                len,
            },
        },
    }
}
