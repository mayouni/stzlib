//! utf8proc, the engine's vendored copy, built by this library's build.rs (part G's addition): the NFC composition and
//! the simple lower-case clip_text.zig asks of it, and the general categories behind the Unicode classes part E keeps
//! (`crate::part_e::pretok`, clip_text.zig's `isLetterCp` and `isNumberCp`), answered here through its `Classes`.

use crate::part_e::pretok::Classes;
use std::ffi::{c_int, c_void};

unsafe extern "C" {
    fn utf8proc_tolower(c: i32) -> i32;
    fn utf8proc_category(codepoint: i32) -> c_int;
    fn utf8proc_map(s: *const u8, strlen: isize, dstptr: *mut *mut u8, options: c_int) -> isize;
    fn utf8proc_free(ptr: *mut c_void);
}

/// UTF8PROC_STABLE | UTF8PROC_COMPOSE: NFC, as clip_text.zig's OPT_STABLE_COMPOSE.
const OPT_STABLE_COMPOSE: c_int = 2 | 8;

/// utf8proc's answers to the Unicode classes' questions.
pub struct Utf8proc;

impl Classes for Utf8proc {
    /// utf8proc_category: 1 to 5 the letters (Lu Ll Lt Lm Lo), 9 to 11 the numbers (Nd Nl No); 0 (Cn) for a value
    /// that is no codepoint.
    fn category(&self, cp: u32) -> i32 {
        let Ok(c) = i32::try_from(cp) else { return 0 };
        // SAFETY: utf8proc_category reads its tables for any codepoint, and answers Cn for one outside them.
        unsafe { utf8proc_category(c) }
    }
}

/// The simple lower-case of a codepoint above ASCII (utf8proc_tolower); the codepoint itself when it has none.
pub fn to_lower(cp: u32) -> u32 {
    let Ok(c) = i32::try_from(cp) else { return cp };
    // SAFETY: utf8proc_tolower answers its argument for a codepoint it has no mapping for.
    let low = unsafe { utf8proc_tolower(c) };
    u32::try_from(low).unwrap_or(cp)
}

/// The text in NFC; None when utf8proc refuses it (not UTF-8) or cannot allocate, and the caller keeps the text.
pub fn nfc(text: &[u8]) -> Option<Vec<u8>> {
    if text.is_empty() {
        return None;
    }
    let len = isize::try_from(text.len()).ok()?;
    let mut out: *mut u8 = std::ptr::null_mut();
    // SAFETY: text is len bytes; utf8proc_map allocates the result with malloc and writes its address into `out`.
    let n = unsafe { utf8proc_map(text.as_ptr(), len, &raw mut out, OPT_STABLE_COMPOSE) };
    if out.is_null() {
        return None;
    }
    let result = usize::try_from(n).ok().map(|k| {
        // SAFETY: on success `out` holds k bytes (and a terminating zero) that utf8proc allocated.
        unsafe { std::slice::from_raw_parts(out.cast_const(), k) }.to_vec()
    });
    // SAFETY: `out` was allocated by utf8proc_map, freed once, here.
    unsafe { utf8proc_free(out.cast()) };
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_lower_case_and_nfc() {
        let u = Utf8proc;
        assert_eq!(u.category(0x00E9), 2); // e acute: Ll
        assert_eq!(u.category(0x00C9), 1); // E acute: Lu
        assert_eq!(u.category(0x0663), 9); // Arabic-Indic three: Nd
        assert_eq!(u.category(0x4E2D), 5); // a CJK ideograph: Lo
        assert_eq!(to_lower(0x00C9), 0x00E9);
        assert_eq!(to_lower(0x0130), 0x0069); // the simple mapping: I with a dot is i
        assert_eq!(nfc(b"e\xCC\x81").as_deref(), Some(&b"\xC3\xA9"[..])); // e + combining acute -> e acute
        assert_eq!(nfc(b"\xFF"), None);
    }
}
