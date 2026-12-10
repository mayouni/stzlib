//! Part A of STRING-SPLIT-01: the Unicode layer the string group calls, over the vendored utf8proc 2.11.3 (built by
//! build.rs with stz_cbuild, as engine/rust/unicode/build.rs builds it).
//!
//! Ported from `engine/src/unicode.zig` at stzlib 9f08c4dec, function for function, in the shape the string modules
//! call it. A codepoint is an i32, a text is bytes. Two changes of shape, no change of answer: a text answer is a
//! `Vec` rather than bytes written into the caller's buffer (each caller that cut at its buffer says so in its own
//! file), and the null pointer Zig answers for a failed map is `None`.
//!
//! The utf8proc declarations are written by hand from the vendored `utf8proc.h`, as engine/rust/unicode/src/ffi.rs
//! writes them; `unsafe` appears only at those calls.

use std::ffi::{CStr, c_char, c_int};
use std::ptr::null_mut;

mod sys {
    use std::ffi::{c_char, c_int};

    /// The head of `utf8proc_property_t`: its first three utf8proc_propval_t (int16) fields, read through the pointer
    /// utf8proc_get_property answers, never made here.
    #[repr(C)]
    pub struct PropertyHead {
        pub _category: i16,
        pub _combining_class: i16,
        pub bidi_class: i16,
    }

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
    }
}

// options (utf8proc.h, utf8proc_option_t)
const OPT_STABLE: c_int = 1 << 1;
const OPT_COMPAT: c_int = 1 << 2;
const OPT_COMPOSE: c_int = 1 << 3;
const OPT_DECOMPOSE: c_int = 1 << 4;
const OPT_CASEFOLD: c_int = 1 << 10;
const OPT_STRIPMARK: c_int = 1 << 13;

// general categories (utf8proc.h, utf8proc_category_t)
pub const CAT_LU: c_int = 1;
pub const CAT_LL: c_int = 2;
pub const CAT_LT: c_int = 3;
pub const CAT_LM: c_int = 4;
pub const CAT_LO: c_int = 5;
pub const CAT_MN: c_int = 6;
pub const CAT_MC: c_int = 7;
pub const CAT_ME: c_int = 8;
pub const CAT_ND: c_int = 9;
pub const CAT_NL: c_int = 10;
pub const CAT_NO: c_int = 11;
pub const CAT_PC: c_int = 12;
pub const CAT_PS: c_int = 14;
pub const CAT_PE: c_int = 15;
pub const CAT_PI: c_int = 16;
pub const CAT_PF: c_int = 17;
pub const CAT_PO: c_int = 18;
pub const CAT_SM: c_int = 19;
pub const CAT_SO: c_int = 22;
pub const CAT_ZS: c_int = 23;
pub const CAT_CC: c_int = 26;
pub const CAT_CF: c_int = 27;

// ---- utf8proc, each call behind one safe function ----------------------------------------------------------------------

/// The codepoint at the start of `s` and its length in bytes; None when `s` is empty or starts with no valid sequence.
pub fn next_cp(s: &[u8]) -> Option<(i32, usize)> {
    let len = isize::try_from(s.len()).ok()?;
    let mut cp: i32 = -1;
    // SAFETY: utf8proc_iterate reads at most `len` bytes of s and writes one i32 to cp.
    let consumed = unsafe { sys::utf8proc_iterate(s.as_ptr(), len, &mut cp) };
    if consumed < 1 {
        return None;
    }
    Some((cp, usize::try_from(consumed).ok()?))
}

/// The UTF-8 bytes of `cp` as utf8proc_encode_char writes them; empty when it writes none.
pub fn encode_char(cp: i32) -> Vec<u8> {
    let mut buf = [0u8; 4];
    // SAFETY: utf8proc_encode_char writes at most 4 bytes, and buf holds 4.
    let n = unsafe { sys::utf8proc_encode_char(cp, buf.as_mut_ptr()) };
    let n = usize::try_from(n).unwrap_or(0).min(4);
    buf[..n].to_vec()
}

fn map(src: &[u8], options: c_int) -> Option<Vec<u8>> {
    let len = isize::try_from(src.len()).ok()?;
    let mut dst: *mut u8 = null_mut();
    // SAFETY: utf8proc_map reads `len` bytes of src; on success it points dst at a buffer it allocated.
    let r = unsafe { sys::utf8proc_map(src.as_ptr(), len, &mut dst, options) };
    if r < 0 || dst.is_null() {
        if !dst.is_null() {
            // SAFETY: allocated by utf8proc_map, freed once.
            unsafe { sys::utf8proc_free(dst) };
        }
        return None;
    }
    let n = usize::try_from(r).unwrap_or(0);
    // SAFETY: utf8proc_map wrote r bytes at dst.
    let out = unsafe { std::slice::from_raw_parts(dst, n) }.to_vec();
    // SAFETY: allocated by utf8proc_map, freed once.
    unsafe { sys::utf8proc_free(dst) };
    Some(out)
}

pub fn category(cp: i32) -> c_int {
    // SAFETY: reads utf8proc's static tables; any i32 is accepted.
    unsafe { sys::utf8proc_category(cp) }
}

/// The two-letter category name ("Lu", "Nd").
pub fn category_string(cp: i32) -> Vec<u8> {
    // SAFETY: utf8proc_category_string answers one of its static NUL-terminated names for any i32.
    let p: *const c_char = unsafe { sys::utf8proc_category_string(cp) };
    // SAFETY: p is a static NUL-terminated text.
    unsafe { CStr::from_ptr(p) }.to_bytes().to_vec()
}

fn codepoint_valid(cp: i32) -> bool {
    // SAFETY: a pure function of its argument.
    unsafe { sys::utf8proc_codepoint_valid(cp) }
}

fn flag(b: bool) -> c_int {
    if b { 1 } else { 0 }
}

pub fn is_letter(cp: i32) -> c_int {
    let c = category(cp);
    flag((CAT_LU..=CAT_LO).contains(&c))
}

pub fn is_digit(cp: i32) -> c_int {
    flag(category(cp) == CAT_ND)
}

pub fn is_number(cp: i32) -> c_int {
    flag((CAT_ND..=CAT_NO).contains(&category(cp)))
}

/// The numeric value of a digit or number codepoint; -1 when it has none (unicode.zig's three steps: ASCII, the
/// compatibility decomposition read as digits, the place in a run of Nd).
pub fn numeric_value(cp: i32) -> i64 {
    if !codepoint_valid(cp) {
        return -1;
    }
    if (0x30..=0x39).contains(&cp) {
        return i64::from(cp - 0x30);
    }
    let cat = category(cp);
    if !(CAT_ND..=CAT_NO).contains(&cat) {
        return -1;
    }
    let enc = encode_char(cp);
    if !enc.is_empty() {
        if let Some(s) = map(&enc, OPT_DECOMPOSE | OPT_COMPAT | OPT_STABLE) {
            let mut all_digits = true;
            let mut value: i64 = 0;
            for &ch in &s {
                if !ch.is_ascii_digit() || value > 1_000_000_000_000 {
                    all_digits = false;
                    break;
                }
                value = value * 10 + i64::from(ch - b'0');
            }
            if all_digits && !s.is_empty() {
                return value;
            }
        }
    }
    if cat == CAT_ND {
        let mut back: i32 = 0;
        while back < 9 {
            let prev = cp - back - 1;
            if prev < 0 || category(prev) != CAT_ND {
                break;
            }
            back += 1;
        }
        return i64::from(back);
    }
    -1
}

pub fn is_upper(cp: i32) -> c_int {
    // SAFETY: reads utf8proc's static tables.
    unsafe { sys::utf8proc_isupper(cp) }
}

pub fn is_lower(cp: i32) -> c_int {
    // SAFETY: reads utf8proc's static tables.
    unsafe { sys::utf8proc_islower(cp) }
}

pub fn is_space(cp: i32) -> c_int {
    if category(cp) == CAT_ZS {
        return 1;
    }
    flag(matches!(cp, 0x09 | 0x0A | 0x0B | 0x0C | 0x0D | 0x20 | 0x85 | 0xA0))
}

pub fn is_punctuation(cp: i32) -> c_int {
    flag((CAT_PC..=CAT_PO).contains(&category(cp)))
}

pub fn is_symbol(cp: i32) -> c_int {
    flag((CAT_SM..=CAT_SO).contains(&category(cp)))
}

pub fn is_mark(cp: i32) -> c_int {
    flag((CAT_MN..=CAT_ME).contains(&category(cp)))
}

pub fn is_control(cp: i32) -> c_int {
    let c = category(cp);
    flag(c == CAT_CC || c == CAT_CF)
}

pub fn bidi_class(cp: i32) -> c_int {
    // SAFETY: utf8proc_get_property answers a pointer into its static table for any i32.
    let p = unsafe { sys::utf8proc_get_property(cp) };
    // SAFETY: p points at a property record whose first three fields are PropertyHead's.
    c_int::from(unsafe { (*p).bidi_class })
}

pub fn charwidth(cp: i32) -> c_int {
    // SAFETY: reads utf8proc's static tables.
    unsafe { sys::utf8proc_charwidth(cp) }
}

pub fn is_valid(cp: i32) -> c_int {
    flag(codepoint_valid(cp))
}

pub fn is_arabic(cp: i32) -> c_int {
    flag(matches!(cp, 0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF | 0x1EE00..=0x1EEFF))
}

pub fn is_latin(cp: i32) -> c_int {
    flag(
        matches!(cp, 0x0041..=0x005A | 0x0061..=0x007A)
            || ((0x00C0..=0x00FF).contains(&cp) && cp != 0x00D7 && cp != 0x00F7)
            || matches!(cp, 0x0100..=0x024F | 0x0250..=0x02AF | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF | 0xAB30..=0xAB6F | 0xFB00..=0xFB06),
    )
}

pub fn is_greek(cp: i32) -> c_int {
    flag(matches!(cp, 0x0370..=0x03FF | 0x1F00..=0x1FFF))
}

pub fn is_cyrillic(cp: i32) -> c_int {
    flag(matches!(cp, 0x0400..=0x04FF | 0x0500..=0x052F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F | 0x1C80..=0x1C8F))
}

pub fn is_hebrew(cp: i32) -> c_int {
    flag(matches!(cp, 0x0590..=0x05FF | 0xFB1D..=0xFB4F))
}

pub fn is_cjk(cp: i32) -> c_int {
    flag(matches!(cp, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x3040..=0x309F | 0x30A0..=0x30FF | 0xAC00..=0xD7AF | 0x20000..=0x2A6DF))
}

pub fn is_devanagari(cp: i32) -> c_int {
    flag(matches!(cp, 0x0900..=0x097F | 0xA8E0..=0xA8FF))
}

pub fn is_thai(cp: i32) -> c_int {
    flag((0x0E00..=0x0E7F).contains(&cp))
}

pub fn to_lower(cp: i32) -> i32 {
    // SAFETY: reads utf8proc's static tables.
    unsafe { sys::utf8proc_tolower(cp) }
}

pub fn to_upper(cp: i32) -> i32 {
    // SAFETY: reads utf8proc's static tables.
    unsafe { sys::utf8proc_toupper(cp) }
}

pub fn to_title(cp: i32) -> i32 {
    // SAFETY: reads utf8proc's static tables.
    unsafe { sys::utf8proc_totitle(cp) }
}

// ---- case conversion of a text, with SpecialCasing's one-to-many mappings ----------------------------------------------

fn special_upper(cp: i32) -> Option<&'static [i32]> {
    Some(match cp {
        0x00DF => &[0x53, 0x53],
        0x0149 => &[0x02BC, 0x4E],
        0x01F0 => &[0x4A, 0x30C],
        0x1E96 => &[0x48, 0x331],
        0x1E97 => &[0x54, 0x308],
        0x1E98 => &[0x57, 0x30A],
        0x1E99 => &[0x59, 0x30A],
        0x1E9A => &[0x41, 0x2BE],
        0x1F50 => &[0x3A5, 0x313],
        0x1F52 => &[0x3A5, 0x313, 0x300],
        0x1F54 => &[0x3A5, 0x313, 0x301],
        0x1F56 => &[0x3A5, 0x313, 0x342],
        0x1FB6 => &[0x391, 0x342],
        0x1FC6 => &[0x397, 0x342],
        0x1FD6 => &[0x399, 0x342],
        0x1FE6 => &[0x3A5, 0x342],
        0x1FF6 => &[0x3A9, 0x342],
        0xFB00 => &[0x46, 0x46],
        0xFB01 => &[0x46, 0x49],
        0xFB02 => &[0x46, 0x4C],
        0xFB03 => &[0x46, 0x46, 0x49],
        0xFB04 => &[0x46, 0x46, 0x4C],
        0xFB05 => &[0x53, 0x54],
        0xFB06 => &[0x53, 0x54],
        0xFB13 => &[0x544, 0x546],
        0xFB14 => &[0x544, 0x535],
        0xFB15 => &[0x544, 0x538],
        0xFB16 => &[0x54E, 0x546],
        0xFB17 => &[0x544, 0x53D],
        _ => return None,
    })
}

fn special_lower(cp: i32) -> Option<&'static [i32]> {
    match cp {
        0x0130 => Some(&[0x69, 0x307]),
        _ => None,
    }
}

/// Each codepoint mapped (one to many), until the first byte that starts no valid sequence.
fn case_convert_full(src: &[u8], special: fn(i32) -> Option<&'static [i32]>, simple: fn(i32) -> i32) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    let mut pos = 0;
    while pos < src.len() {
        let Some((cp, consumed)) = next_cp(&src[pos..]) else { break };
        match special(cp) {
            Some(seq) => {
                for &m in seq {
                    let e = encode_char(m);
                    if e.is_empty() {
                        return out;
                    }
                    out.extend_from_slice(&e);
                }
            }
            None => {
                let e = encode_char(simple(cp));
                if e.is_empty() {
                    return out;
                }
                out.extend_from_slice(&e);
            }
        }
        pos += consumed;
    }
    out
}

/// The text in lower case (İ becomes i and a combining dot), whole.
pub fn to_lower_str(data: &[u8]) -> Vec<u8> {
    case_convert_full(data, special_lower, to_lower)
}

/// The text in upper case (ß becomes SS, the ligatures expand), whole.
pub fn to_upper_str(data: &[u8]) -> Vec<u8> {
    case_convert_full(data, special_upper, to_upper)
}

/// The text with each word's first letter in title case and the rest of its letters in lower case, whole; a word
/// starts after any codepoint that is neither a letter nor a digit.
pub fn to_title_str(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut pos = 0;
    let mut after_boundary = true;
    while pos < data.len() {
        let Some((cp, consumed)) = next_cp(&data[pos..]) else { break };
        let letter = is_letter(cp) == 1;
        let mapped = if after_boundary && letter {
            to_title(cp)
        } else if !after_boundary && letter {
            to_lower(cp)
        } else {
            cp
        };
        let e = encode_char(mapped);
        if e.is_empty() {
            break;
        }
        out.extend_from_slice(&e);
        after_boundary = is_letter(cp) == 0 && is_digit(cp) == 0;
        pos += consumed;
    }
    out
}

// ---- normalization, folding, marks -------------------------------------------------------------------------------------

/// NFC (0), NFD (1), NFKC (2) or NFKD (3); None for an empty text, another form, or a text utf8proc refuses.
pub fn normalize(data: &[u8], form: c_int) -> Option<Vec<u8>> {
    if data.is_empty() {
        return None;
    }
    let opts = OPT_STABLE
        | match form {
            0 => OPT_COMPOSE,
            1 => OPT_DECOMPOSE,
            2 => OPT_COMPOSE | OPT_COMPAT,
            3 => OPT_DECOMPOSE | OPT_COMPAT,
            _ => return None,
        };
    map(data, opts)
}

/// The case fold (NFC); None for an empty text or a text utf8proc refuses.
pub fn casefold(data: &[u8]) -> Option<Vec<u8>> {
    if data.is_empty() {
        return None;
    }
    map(data, OPT_STABLE | OPT_COMPOSE | OPT_CASEFOLD)
}

/// The text without its combining marks (NFC); None for an empty text or a text utf8proc refuses.
pub fn strip_marks(data: &[u8]) -> Option<Vec<u8>> {
    if data.is_empty() {
        return None;
    }
    map(data, OPT_STABLE | OPT_COMPOSE | OPT_STRIPMARK)
}

// ---- graphemes, iteration, positions -----------------------------------------------------------------------------------

/// Extended grapheme clusters, counted up to the first byte that starts no valid sequence.
pub fn grapheme_count(data: &[u8]) -> c_int {
    let mut count: c_int = 0;
    let mut pos = 0;
    let mut prev_cp: i32 = -1;
    let mut state: i32 = 0;
    while pos < data.len() {
        let Some((cp, consumed)) = next_cp(&data[pos..]) else { break };
        // SAFETY: state is this loop's own i32, as utf8proc_grapheme_break_stateful's contract asks.
        if prev_cp < 0 || unsafe { sys::utf8proc_grapheme_break_stateful(prev_cp, cp, &mut state) } {
            count += 1;
        }
        prev_cp = cp;
        pos += consumed;
    }
    count
}

pub fn grapheme_break(cp1: i32, cp2: i32) -> c_int {
    // SAFETY: a null state is allowed (stateless break).
    flag(unsafe { sys::utf8proc_grapheme_break_stateful(cp1, cp2, null_mut()) })
}

/// The codepoint at byte offset `pos` (0-based); -1 past the end or at a byte that starts no valid sequence.
pub fn iterate(data: &[u8], pos: usize) -> i32 {
    if pos >= data.len() {
        return -1;
    }
    next_cp(&data[pos..]).map_or(-1, |(cp, _)| cp)
}

/// The length in bytes of the codepoint at byte offset `pos` (0-based); 0 past the end or at a bad byte.
pub fn cp_byte_len(data: &[u8], pos: usize) -> c_int {
    if pos >= data.len() {
        return 0;
    }
    next_cp(&data[pos..]).map_or(0, |(_, n)| c_int::try_from(n).unwrap_or(0))
}

/// The UTF-8 bytes of `cp`; empty for a value utf8proc does not encode.
pub fn encode(cp: i32) -> Vec<u8> {
    encode_char(cp)
}

fn one_based(pos: usize) -> c_int {
    c_int::try_from(pos).expect("a byte position past 2^31") + 1
}

/// The 1-based byte position where the 1-based codepoint `cp_index` starts (one past the end for the count plus
/// one); -1 for an index below 1 or past that.
pub fn cp_to_byte(data: &[u8], cp_index: c_int) -> c_int {
    if data.is_empty() || cp_index < 1 {
        return -1;
    }
    let target = usize::try_from(cp_index - 1).expect("checked above");
    let mut pos = 0;
    let mut cp_count = 0;
    while pos < data.len() {
        if cp_count == target {
            return one_based(pos);
        }
        let Some((_, consumed)) = next_cp(&data[pos..]) else { break };
        pos += consumed;
        cp_count += 1;
    }
    if cp_count == target { one_based(pos) } else { -1 }
}

/// The 1-based codepoint index of the codepoint that starts at the 1-based byte `byte_pos`; -1 when no codepoint
/// starts there.
pub fn byte_to_cp(data: &[u8], byte_pos: c_int) -> c_int {
    if data.is_empty() || byte_pos < 1 {
        return -1;
    }
    let target = usize::try_from(byte_pos - 1).expect("checked above");
    let mut pos = 0;
    let mut cp_count = 0;
    while pos < data.len() {
        if pos == target {
            return one_based(cp_count);
        }
        let Some((_, consumed)) = next_cp(&data[pos..]) else { break };
        pos += consumed;
        cp_count += 1;
    }
    if pos == target { one_based(cp_count) } else { -1 }
}
