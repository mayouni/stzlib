//! The two functions of utf8proc's C interface casefold.rs calls, declared by hand from the vendored `utf8proc.h`
//! (utf8proc 2.11.3, built with UTF8PROC_STATIC, so each name is a plain C symbol), as casefold.zig declares them.
//!
//! Types as utf8proc.h names them on this target: utf8proc_int32_t is int32_t (i32), utf8proc_ssize_t is ptrdiff_t
//! (isize), utf8proc_option_t an enum (int).

use std::ffi::c_int;

/// `UTF8PROC_CASEFOLD = (1<<10)` (utf8proc.h line 189, utf8proc_option_t).
pub const CASEFOLD: c_int = 1 << 10;

unsafe extern "C" {
    /// utf8proc.h line 481: reads one codepoint of UTF-8 into `codepoint_ref`; the bytes read, or a negative error.
    pub fn utf8proc_iterate(s: *const u8, strlen: isize, codepoint_ref: *mut i32) -> isize;
    /// utf8proc.h, utf8proc_decompose_char: the codepoints written to `dst`, or the size it needs, or a negative error.
    /// `last_boundclass` is read only with UTF8PROC_CHARBOUND, which casefold.rs never sets, so it may be null.
    pub fn utf8proc_decompose_char(
        codepoint: i32,
        dst: *mut i32,
        bufsize: isize,
        options: c_int,
        last_boundclass: *mut c_int,
    ) -> isize;
}
