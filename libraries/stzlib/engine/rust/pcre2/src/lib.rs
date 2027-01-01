//! stz_pcre2 -- pcre2 10.47, compiled once for every group that calls it, so a program that holds several groups (the
//! browser's) holds one pcre2. Here is the part of its C interface they use, declared by hand from the vendored `pcre2.h` (pcre2 10.47) with
//! PCRE2_CODE_UNIT_WIDTH 8, so the names are the `_8` ones the static library defines. No binding generator.

use std::ffi::{c_int, c_void};

#[repr(C)]
pub struct Code {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct MatchData {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct MatchContext {
    _opaque: [u8; 0],
}

// compile options (pcre2.h lines 119-135)
pub const CASELESS: u32 = 0x0000_0008;
pub const DOTALL: u32 = 0x0000_0020;
pub const EXTENDED: u32 = 0x0000_0080;
pub const MULTILINE: u32 = 0x0000_0400;
pub const UCP: u32 = 0x0002_0000;
pub const UNGREEDY: u32 = 0x0004_0000;
pub const UTF: u32 = 0x0008_0000;
// match options (pcre2.h lines 102-104, 183-184)
pub const ANCHORED: u32 = 0x8000_0000;
pub const NO_UTF_CHECK: u32 = 0x4000_0000;
pub const ENDANCHORED: u32 = 0x2000_0000;
pub const PARTIAL_SOFT: u32 = 0x0000_0010;
pub const PARTIAL_HARD: u32 = 0x0000_0020;
// results and pattern_info (pcre2.h lines 351, 462-464, 538)
pub const ERROR_PARTIAL: c_int = -2;
pub const INFO_NAMECOUNT: u32 = 17;
pub const INFO_NAMEENTRYSIZE: u32 = 18;
pub const INFO_NAMETABLE: u32 = 19;
pub const UNSET: usize = usize::MAX;

unsafe extern "C" {
    pub fn pcre2_compile_8(
        pattern: *const u8,
        length: usize,
        options: u32,
        errorcode: *mut c_int,
        erroroffset: *mut usize,
        ccontext: *mut c_void,
    ) -> *mut Code;
    pub fn pcre2_code_free_8(code: *mut Code);
    pub fn pcre2_match_data_create_from_pattern_8(code: *const Code, gcontext: *mut c_void) -> *mut MatchData;
    pub fn pcre2_match_data_free_8(md: *mut MatchData);
    pub fn pcre2_match_8(
        code: *const Code,
        subject: *const u8,
        length: usize,
        startoffset: usize,
        options: u32,
        md: *mut MatchData,
        mcontext: *mut MatchContext,
    ) -> c_int;
    pub fn pcre2_get_ovector_pointer_8(md: *mut MatchData) -> *mut usize;
    pub fn pcre2_match_context_create_8(gcontext: *mut c_void) -> *mut MatchContext;
    pub fn pcre2_match_context_free_8(mcontext: *mut MatchContext);
    pub fn pcre2_set_match_limit_8(mcontext: *mut MatchContext, value: u32) -> c_int;
    pub fn pcre2_set_depth_limit_8(mcontext: *mut MatchContext, value: u32) -> c_int;
    pub fn pcre2_substring_number_from_name_8(code: *const Code, name: *const u8) -> c_int;
    pub fn pcre2_pattern_info_8(code: *const Code, what: u32, where_: *mut c_void) -> c_int;
}
