//! The part of utf8proc's C interface unicode.rs uses, declared by hand from the vendored `utf8proc.h` (utf8proc
//! 2.11.3, built with UTF8PROC_STATIC, so every name is a plain C symbol). No binding generator.
//!
//! Types as utf8proc.h names them on this target: utf8proc_int32_t is i32, utf8proc_ssize_t is ptrdiff_t (isize),
//! utf8proc_bool is C's bool, utf8proc_option_t and utf8proc_category_t are enums (int).

use std::ffi::{c_char, c_int};

/// The head of `utf8proc_property_t` (utf8proc.h, struct utf8proc_property_struct): its first three fields, each a
/// utf8proc_propval_t (int16). Only ever read through the pointer utf8proc_get_property answers, never made here.
#[repr(C)]
pub struct PropertyHead {
    pub _category: i16,
    pub _combining_class: i16,
    pub bidi_class: i16,
}

// options (utf8proc.h, utf8proc_option_t)
pub const STABLE: c_int = 1 << 1;
pub const COMPAT: c_int = 1 << 2;
pub const COMPOSE: c_int = 1 << 3;
pub const DECOMPOSE: c_int = 1 << 4;
pub const CASEFOLD: c_int = 1 << 10;
pub const STRIPMARK: c_int = 1 << 13;

// an error of utf8proc_map (utf8proc.h line 223)
pub const ERROR_OVERFLOW: isize = -2;

// general categories (utf8proc.h, utf8proc_category_t)
pub const CAT_LU: c_int = 1;
pub const CAT_LO: c_int = 5;
pub const CAT_MN: c_int = 6;
pub const CAT_ME: c_int = 8;
pub const CAT_ND: c_int = 9;
pub const CAT_NO: c_int = 11;
pub const CAT_PC: c_int = 12;
pub const CAT_PO: c_int = 18;
pub const CAT_SM: c_int = 19;
pub const CAT_SO: c_int = 22;
pub const CAT_ZS: c_int = 23;
pub const CAT_CC: c_int = 26;
pub const CAT_CF: c_int = 27;

unsafe extern "C" {
    pub fn utf8proc_iterate(s: *const u8, strlen: isize, codepoint_ref: *mut i32) -> isize;
    pub fn utf8proc_encode_char(codepoint: i32, dst: *mut u8) -> isize;
    pub fn utf8proc_codepoint_valid(codepoint: i32) -> bool;
    pub fn utf8proc_get_property(codepoint: i32) -> *const PropertyHead;
    pub fn utf8proc_category(codepoint: i32) -> c_int;
    pub fn utf8proc_category_string(codepoint: i32) -> *const c_char;
    pub fn utf8proc_tolower(c: i32) -> i32;
    pub fn utf8proc_toupper(c: i32) -> i32;
    pub fn utf8proc_totitle(c: i32) -> i32;
    pub fn utf8proc_islower(c: i32) -> c_int;
    pub fn utf8proc_isupper(c: i32) -> c_int;
    pub fn utf8proc_charwidth(codepoint: i32) -> c_int;
    pub fn utf8proc_grapheme_break_stateful(c1: i32, c2: i32, state: *mut i32) -> bool;
    pub fn utf8proc_map(s: *const u8, strlen: isize, dstptr: *mut *mut u8, options: c_int) -> isize;
    pub fn utf8proc_free(ptr: *mut u8);
    pub fn utf8proc_errmsg(errcode: isize) -> *const c_char;
}
