//! The part of utf8proc's C interface the list group calls, declared by hand from the vendored `utf8proc.h` (utf8proc
//! 2.11.3, built with UTF8PROC_STATIC, so each name is a plain C symbol), as casefold.zig and unicode.zig declare
//! them. No binding generator.
//!
//! Types as utf8proc.h names them on this target: utf8proc_int32_t is int32_t (i32), utf8proc_ssize_t is ptrdiff_t
//! (isize), utf8proc_option_t and utf8proc_category_t are enums (int).

use std::ffi::c_int;

/// `UTF8PROC_CASEFOLD = (1<<10)` (utf8proc.h, utf8proc_option_t).
pub const CASEFOLD: c_int = 1 << 10;

// general categories (utf8proc.h, utf8proc_category_t)
pub const CAT_LU: c_int = 1;
pub const CAT_LL: c_int = 2;
pub const CAT_LT: c_int = 3;
pub const CAT_LM: c_int = 4;
pub const CAT_LO: c_int = 5;
pub const CAT_ND: c_int = 9;

unsafe extern "C" {
    /// Reads one codepoint of UTF-8 into `codepoint_ref`; the bytes read, or a negative error.
    pub fn utf8proc_iterate(s: *const u8, strlen: isize, codepoint_ref: *mut i32) -> isize;
    /// Writes one codepoint as UTF-8 into `dst` (4 bytes at most); the bytes written.
    pub fn utf8proc_encode_char(codepoint: i32, dst: *mut u8) -> isize;
    /// The codepoints of one codepoint's decomposition written to `dst`, or the size it needs, or a negative error.
    /// `last_boundclass` is read only with UTF8PROC_CHARBOUND, which this crate never sets, so it may be null.
    pub fn utf8proc_decompose_char(
        codepoint: i32,
        dst: *mut i32,
        bufsize: isize,
        options: c_int,
        last_boundclass: *mut c_int,
    ) -> isize;
    /// The general category of a codepoint (utf8proc_category_t).
    pub fn utf8proc_category(codepoint: i32) -> c_int;
}
