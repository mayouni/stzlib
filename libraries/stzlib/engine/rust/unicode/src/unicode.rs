//! The unicode group over utf8proc 2.11.3, ported from `engine/src/unicode.zig` at stzlib 9f08c4dec function for
//! function, together with what ring_bridge_unicode.zig adds (it answers a null result as an empty text).
//!
//! Units, as unicode.zig counts them: a code point is an i32; a text is UTF-8 bytes. `iterate` and `cp_byte_len` take
//! a byte offset counted from 0. `cp_to_byte` takes a code point index counted from 1 and answers a byte position
//! counted from 1; `byte_to_cp` the reverse, -1 when the byte is inside a code point.
//!
//! Differences from the Zig column, each in the batch report:
//! * the three case conversions of a text answer the text whole; the Zig bridge converts through a 4,096-byte buffer
//!   and answers what fitted (REGEX-CAPTUREBUF-01's class);
//! * a text the names read code points from (case conversion, normalization, folding, marks, graphemes) must be UTF-8
//!   and is refused at the seam when it is not; the Zig stops at the first bad byte and answers what it read, or an
//!   empty text;
//! * an error of utf8proc_map (memory) is refused with utf8proc's message; the Zig answers an empty text;
//! * the C exports of `stz_unicode_entry.zig` are not carried: no host loads them, Haro reaches the group through the
//!   registered names.

use crate::ffi;
use std::ffi::{CStr, c_int};
use std::ptr::null_mut;

// ---- utf8proc, each call behind one safe function ------------------------------------------------------------------

fn cat(cp: i32) -> c_int {
    // SAFETY: utf8proc_category reads utf8proc's static tables; any i32 is accepted (out of range answers Cn).
    unsafe { ffi::utf8proc_category(cp) }
}

fn codepoint_valid(cp: i32) -> bool {
    // SAFETY: a pure function of its argument.
    unsafe { ffi::utf8proc_codepoint_valid(cp) }
}

fn lower_of(cp: i32) -> i32 {
    // SAFETY: reads utf8proc's static tables; any i32 is accepted (one without a mapping answers itself).
    unsafe { ffi::utf8proc_tolower(cp) }
}

fn upper_of(cp: i32) -> i32 {
    // SAFETY: as lower_of
    unsafe { ffi::utf8proc_toupper(cp) }
}

fn title_of(cp: i32) -> i32 {
    // SAFETY: as lower_of
    unsafe { ffi::utf8proc_totitle(cp) }
}

/// The code point at the start of `s` and how many bytes it takes, as utf8proc_iterate reads it; None when `s` is
/// empty or does not start with a valid UTF-8 sequence.
fn next_cp(s: &[u8]) -> Option<(i32, usize)> {
    // a slice is never longer than isize::MAX bytes
    let len = isize::try_from(s.len()).ok()?;
    let mut cp: i32 = -1;
    // SAFETY: utf8proc_iterate reads at most `len` bytes of s (and none when len is 0), and writes one i32 to cp.
    let consumed = unsafe { ffi::utf8proc_iterate(s.as_ptr(), len, &mut cp) };
    if consumed < 1 {
        return None;
    }
    Some((cp, usize::try_from(consumed).ok()?))
}

/// The UTF-8 bytes utf8proc_encode_char writes for `cp`, into `buf`; answers how many (0 when it writes none).
fn encode_cp(cp: i32, buf: &mut [u8; 4]) -> usize {
    // SAFETY: utf8proc_encode_char writes at most 4 bytes to dst, and buf holds 4.
    let n = unsafe { ffi::utf8proc_encode_char(cp, buf.as_mut_ptr()) };
    usize::try_from(n).unwrap_or(0)
}

/// utf8proc_map over `src` with `options`: the bytes it answers, or its error code.
fn map(src: &[u8], options: c_int) -> Result<Vec<u8>, isize> {
    let len = isize::try_from(src.len()).map_err(|_| ffi::ERROR_OVERFLOW)?;
    let mut dst: *mut u8 = null_mut();
    // SAFETY: utf8proc_map reads `len` bytes of src; on success it points dst at a buffer it allocated holding the
    // answer's bytes, and on failure it leaves dst null.
    let r = unsafe { ffi::utf8proc_map(src.as_ptr(), len, &mut dst, options) };
    if r < 0 || dst.is_null() {
        if !dst.is_null() {
            // SAFETY: dst was allocated by utf8proc_map and is freed once, here.
            unsafe { ffi::utf8proc_free(dst) };
        }
        return Err(r);
    }
    let n = usize::try_from(r).unwrap_or(0);
    // SAFETY: utf8proc_map wrote r bytes at dst.
    let out = unsafe { std::slice::from_raw_parts(dst, n) }.to_vec();
    // SAFETY: dst was allocated by utf8proc_map and is freed once, here.
    unsafe { ffi::utf8proc_free(dst) };
    Ok(out)
}

/// A refusal's text for an error code of utf8proc_map.
fn map_error(code: isize) -> String {
    // SAFETY: utf8proc_errmsg answers one of its static NUL-terminated messages for any code.
    let msg = unsafe { CStr::from_ptr(ffi::utf8proc_errmsg(code)) };
    format!("utf8proc could not map the text: {}", msg.to_string_lossy())
}

fn flag(b: bool) -> i32 {
    if b { 1 } else { 0 }
}

// ---- character properties ------------------------------------------------------------------------------------------

pub fn category(cp: i32) -> i32 {
    cat(cp)
}

pub fn category_string(cp: i32) -> String {
    // SAFETY: utf8proc_category_string answers one of its static two-letter NUL-terminated names for any i32.
    let s = unsafe { CStr::from_ptr(ffi::utf8proc_category_string(cp)) };
    s.to_string_lossy().into_owned()
}

pub fn is_letter(cp: i32) -> i32 {
    let c = cat(cp);
    flag(c >= ffi::CAT_LU && c <= ffi::CAT_LO)
}

pub fn is_digit(cp: i32) -> i32 {
    flag(cat(cp) == ffi::CAT_ND)
}

pub fn is_number(cp: i32) -> i32 {
    let c = cat(cp);
    flag(c >= ffi::CAT_ND && c <= ffi::CAT_NO)
}

/// The number a character means, not the code point it is: ASCII digits; then a compatibility decomposition made of
/// ASCII digits only (circled, superscript, fullwidth...); then, for an Nd digit that does not decompose, its distance
/// back to the zero of its run of ten. -1 for a character that has none (0 is a real answer).
pub fn numeric_value(cp: i32) -> i64 {
    if !codepoint_valid(cp) {
        return -1;
    }
    if (i32::from(b'0')..=i32::from(b'9')).contains(&cp) {
        return i64::from(cp - i32::from(b'0'));
    }
    let c = cat(cp);
    if c < ffi::CAT_ND || c > ffi::CAT_NO {
        return -1;
    }
    // 1 -- compatibility decomposition, when it yields ASCII digits only
    let mut enc = [0u8; 4];
    let n = encode_cp(cp, &mut enc);
    if n > 0 {
        if let Ok(s) = map(&enc[..n], ffi::DECOMPOSE | ffi::COMPAT | ffi::STABLE) {
            if !s.is_empty() {
                let mut all_digits = true;
                let mut value: i64 = 0;
                for &ch in &s {
                    if !ch.is_ascii_digit() {
                        all_digits = false;
                        break;
                    }
                    // a decomposition long enough to overflow is not a digit sequence worth trusting
                    if value > 1_000_000_000_000 {
                        all_digits = false;
                        break;
                    }
                    value = value * 10 + i64::from(ch - b'0');
                }
                if all_digits {
                    return value;
                }
            }
        }
    }
    // 2 -- the decimal block, for an Nd digit that decomposes to itself
    if c == ffi::CAT_ND {
        let mut back: i32 = 0;
        while back < 9 {
            let prev = cp - back - 1;
            if prev < 0 {
                break;
            }
            if cat(prev) != ffi::CAT_ND {
                break;
            }
            back += 1;
        }
        return i64::from(back);
    }
    -1
}

pub fn is_upper(cp: i32) -> i32 {
    // SAFETY: reads utf8proc's static tables; any i32 is accepted.
    unsafe { ffi::utf8proc_isupper(cp) }
}

pub fn is_lower(cp: i32) -> i32 {
    // SAFETY: reads utf8proc's static tables; any i32 is accepted.
    unsafe { ffi::utf8proc_islower(cp) }
}

pub fn is_space(cp: i32) -> i32 {
    if cat(cp) == ffi::CAT_ZS {
        return 1;
    }
    flag(matches!(cp, 0x09 | 0x0A | 0x0B | 0x0C | 0x0D | 0x20 | 0x85 | 0xA0))
}

pub fn is_punctuation(cp: i32) -> i32 {
    let c = cat(cp);
    flag(c >= ffi::CAT_PC && c <= ffi::CAT_PO)
}

pub fn is_symbol(cp: i32) -> i32 {
    let c = cat(cp);
    flag(c >= ffi::CAT_SM && c <= ffi::CAT_SO)
}

pub fn is_mark(cp: i32) -> i32 {
    let c = cat(cp);
    flag(c >= ffi::CAT_MN && c <= ffi::CAT_ME)
}

pub fn is_control(cp: i32) -> i32 {
    let c = cat(cp);
    flag(c == ffi::CAT_CC || c == ffi::CAT_CF)
}

pub fn bidi_class(cp: i32) -> i32 {
    // SAFETY: utf8proc_get_property answers a pointer into utf8proc's static property table for any i32 (out of
    // range answers its first entry); PropertyHead is the head of that struct.
    let p = unsafe { &*ffi::utf8proc_get_property(cp) };
    i32::from(p.bidi_class)
}

pub fn charwidth(cp: i32) -> i32 {
    // SAFETY: reads utf8proc's static tables; any i32 is accepted.
    unsafe { ffi::utf8proc_charwidth(cp) }
}

pub fn is_valid(cp: i32) -> i32 {
    flag(codepoint_valid(cp))
}

// ---- script detection (code point ranges) --------------------------------------------------------------------------

/// Arabic: U+0600-06FF, U+0750-077F, U+08A0-08FF, U+FB50-FDFF, U+FE70-FEFF, U+1EE00-1EEFF
pub fn is_arabic(cp: i32) -> i32 {
    flag(
        (0x0600..=0x06FF).contains(&cp)
            || (0x0750..=0x077F).contains(&cp)
            || (0x08A0..=0x08FF).contains(&cp)
            || (0xFB50..=0xFDFF).contains(&cp)
            || (0xFE70..=0xFEFF).contains(&cp)
            || (0x1EE00..=0x1EEFF).contains(&cp),
    )
}

/// Latin: A-Z, a-z, U+00C0-00FF but the multiplication and division signs, U+0100-024F, U+0250-02AF (IPA),
/// U+1E00-1EFF, U+2C60-2C7F, U+A720-A7FF, U+AB30-AB6F, U+FB00-FB06
pub fn is_latin(cp: i32) -> i32 {
    flag(
        (0x0041..=0x005A).contains(&cp)
            || (0x0061..=0x007A).contains(&cp)
            || ((0x00C0..=0x00FF).contains(&cp) && cp != 0x00D7 && cp != 0x00F7)
            || (0x0100..=0x024F).contains(&cp)
            || (0x0250..=0x02AF).contains(&cp)
            || (0x1E00..=0x1EFF).contains(&cp)
            || (0x2C60..=0x2C7F).contains(&cp)
            || (0xA720..=0xA7FF).contains(&cp)
            || (0xAB30..=0xAB6F).contains(&cp)
            || (0xFB00..=0xFB06).contains(&cp),
    )
}

/// Greek: U+0370-03FF, U+1F00-1FFF
pub fn is_greek(cp: i32) -> i32 {
    flag((0x0370..=0x03FF).contains(&cp) || (0x1F00..=0x1FFF).contains(&cp))
}

/// Cyrillic: U+0400-04FF, U+0500-052F, U+2DE0-2DFF, U+A640-A69F, U+1C80-1C8F
pub fn is_cyrillic(cp: i32) -> i32 {
    flag(
        (0x0400..=0x04FF).contains(&cp)
            || (0x0500..=0x052F).contains(&cp)
            || (0x2DE0..=0x2DFF).contains(&cp)
            || (0xA640..=0xA69F).contains(&cp)
            || (0x1C80..=0x1C8F).contains(&cp),
    )
}

/// Hebrew: U+0590-05FF, U+FB1D-FB4F
pub fn is_hebrew(cp: i32) -> i32 {
    flag((0x0590..=0x05FF).contains(&cp) || (0xFB1D..=0xFB4F).contains(&cp))
}

/// CJK: U+4E00-9FFF, U+3400-4DBF, U+3040-309F (Hiragana), U+30A0-30FF (Katakana), U+AC00-D7AF (Hangul),
/// U+20000-2A6DF (Ext B)
pub fn is_cjk(cp: i32) -> i32 {
    flag(
        (0x4E00..=0x9FFF).contains(&cp)
            || (0x3400..=0x4DBF).contains(&cp)
            || (0x3040..=0x309F).contains(&cp)
            || (0x30A0..=0x30FF).contains(&cp)
            || (0xAC00..=0xD7AF).contains(&cp)
            || (0x20000..=0x2A6DF).contains(&cp),
    )
}

/// Devanagari: U+0900-097F, U+A8E0-A8FF
pub fn is_devanagari(cp: i32) -> i32 {
    flag((0x0900..=0x097F).contains(&cp) || (0xA8E0..=0xA8FF).contains(&cp))
}

/// Thai: U+0E00-0E7F
pub fn is_thai(cp: i32) -> i32 {
    flag((0x0E00..=0x0E7F).contains(&cp))
}

// ---- case conversion of one code point -----------------------------------------------------------------------------

pub fn to_lower(cp: i32) -> i32 {
    lower_of(cp)
}

pub fn to_upper(cp: i32) -> i32 {
    upper_of(cp)
}

pub fn to_title(cp: i32) -> i32 {
    title_of(cp)
}

// ---- case conversion of a text -------------------------------------------------------------------------------------

/// The unconditional full-case expansions of SpecialCasing.txt that utf8proc's 1:1 maps cannot give: the Latin set,
/// the clearest Greek breathing-mark ones and the Armenian ligatures (unicode.zig's specialUpper).
fn special_upper(cp: i32) -> Option<&'static [i32]> {
    let seq: &'static [i32] = match cp {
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
    };
    Some(seq)
}

/// unicode.zig's specialLower: the capital I with a dot above, to i and a combining dot above.
fn special_lower(cp: i32) -> Option<&'static [i32]> {
    match cp {
        0x0130 => Some(&[0x69, 0x307]),
        _ => None,
    }
}

/// The full upper case of `cp` into `dst`, answering how many code points (unicode.zig's stzUpperFull, with its
/// buffer of 8, which holds every expansion).
fn upper_full(cp: i32, dst: &mut [i32; 8]) -> usize {
    if let Some(seq) = special_upper(cp) {
        let n = seq.len().min(dst.len());
        dst[..n].copy_from_slice(&seq[..n]);
        return n;
    }
    dst[0] = upper_of(cp);
    1
}

/// The full lower case of `cp` into `dst` (unicode.zig's stzLowerFull).
fn lower_full(cp: i32, dst: &mut [i32; 8]) -> usize {
    if let Some(seq) = special_lower(cp) {
        let n = seq.len().min(dst.len());
        dst[..n].copy_from_slice(&seq[..n]);
        return n;
    }
    dst[0] = lower_of(cp);
    1
}

/// unicode.zig's caseConvertStrFull, writing into a growing buffer: the text whole, never cut at 4,096 bytes.
fn case_convert_full(src: &[u8], convert: fn(i32, &mut [i32; 8]) -> usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    let mut pos = 0;
    while pos < src.len() {
        let Some((cp, consumed)) = next_cp(&src[pos..]) else { break };
        let mut cps = [0i32; 8];
        let n = convert(cp, &mut cps);
        if n < 1 {
            break;
        }
        for &m in &cps[..n] {
            let mut enc = [0u8; 4];
            let k = encode_cp(m, &mut enc);
            if k < 1 {
                return out;
            }
            out.extend_from_slice(&enc[..k]);
        }
        pos += consumed;
    }
    out
}

pub fn to_lower_str(s: &str) -> Vec<u8> {
    if s.is_empty() {
        return Vec::new();
    }
    case_convert_full(s.as_bytes(), lower_full)
}

pub fn to_upper_str(s: &str) -> Vec<u8> {
    if s.is_empty() {
        return Vec::new();
    }
    case_convert_full(s.as_bytes(), upper_full)
}

/// Each letter after a boundary to title case, every other letter to lower case; a boundary is a code point that is
/// neither a letter nor a digit.
pub fn to_title_str(s: &str) -> Vec<u8> {
    if s.is_empty() {
        return Vec::new();
    }
    let src = s.as_bytes();
    let mut out = Vec::with_capacity(src.len());
    let mut pos = 0;
    let mut after_boundary = true;
    while pos < src.len() {
        let Some((cp, consumed)) = next_cp(&src[pos..]) else { break };
        let letter = is_letter(cp) == 1;
        let mapped = if after_boundary && letter {
            title_of(cp)
        } else if !after_boundary && letter {
            lower_of(cp)
        } else {
            cp
        };
        let mut enc = [0u8; 4];
        let k = encode_cp(mapped, &mut enc);
        if k < 1 {
            break;
        }
        out.extend_from_slice(&enc[..k]);
        after_boundary = is_letter(cp) == 0 && is_digit(cp) == 0;
        pos += consumed;
    }
    out
}

// ---- normalization, case folding, marks ----------------------------------------------------------------------------

/// Form 0 NFC, 1 NFD, 2 NFKC, 3 NFKD; any other form answers an empty text, as the Zig does.
pub fn normalize(s: &str, form: i32) -> Result<Vec<u8>, String> {
    if s.is_empty() {
        return Ok(Vec::new());
    }
    let opts = ffi::STABLE
        | match form {
            0 => ffi::COMPOSE,
            1 => ffi::DECOMPOSE,
            2 => ffi::COMPOSE | ffi::COMPAT,
            3 => ffi::DECOMPOSE | ffi::COMPAT,
            _ => return Ok(Vec::new()),
        };
    map(s.as_bytes(), opts).map_err(map_error)
}

pub fn casefold(s: &str) -> Result<Vec<u8>, String> {
    if s.is_empty() {
        return Ok(Vec::new());
    }
    map(s.as_bytes(), ffi::STABLE | ffi::COMPOSE | ffi::CASEFOLD).map_err(map_error)
}

pub fn strip_marks(s: &str) -> Result<Vec<u8>, String> {
    if s.is_empty() {
        return Ok(Vec::new());
    }
    map(s.as_bytes(), ffi::STABLE | ffi::COMPOSE | ffi::STRIPMARK).map_err(map_error)
}

// ---- grapheme clusters ---------------------------------------------------------------------------------------------

fn grapheme_break_stateful(c1: i32, c2: i32, state: Option<&mut i32>) -> bool {
    let p = match state {
        Some(s) => std::ptr::from_mut(s),
        None => null_mut(),
    };
    // SAFETY: utf8proc reads and writes one i32 through state when it is not null.
    unsafe { ffi::utf8proc_grapheme_break_stateful(c1, c2, p) }
}

/// How many extended grapheme clusters (UAX #29) the text holds.
pub fn grapheme_count(s: &str) -> i32 {
    let src = s.as_bytes();
    let mut count: i32 = 0;
    let mut pos = 0;
    let mut prev_cp: i32 = -1;
    let mut state: i32 = 0;
    while pos < src.len() {
        let Some((cp, consumed)) = next_cp(&src[pos..]) else { break };
        if prev_cp < 0 || grapheme_break_stateful(prev_cp, cp, Some(&mut state)) {
            count += 1;
        }
        prev_cp = cp;
        pos += consumed;
    }
    count
}

/// Whether a grapheme boundary falls between the two code points, judged on the pair alone.
pub fn grapheme_break(cp1: i32, cp2: i32) -> i32 {
    flag(grapheme_break_stateful(cp1, cp2, None))
}

// ---- UTF-8 iteration and offsets -----------------------------------------------------------------------------------

/// The code point starting at byte `pos` (from 0), or -1.
pub fn iterate(data: &[u8], pos: usize) -> i32 {
    if pos >= data.len() {
        return -1;
    }
    match next_cp(&data[pos..]) {
        Some((cp, _)) => cp,
        None => -1,
    }
}

/// How many bytes the code point starting at byte `pos` (from 0) takes, or 0.
pub fn cp_byte_len(data: &[u8], pos: usize) -> i32 {
    if pos >= data.len() {
        return 0;
    }
    match next_cp(&data[pos..]) {
        // a UTF-8 sequence is at most 4 bytes
        Some((_, consumed)) => i32::try_from(consumed).unwrap_or(0),
        None => 0,
    }
}

pub fn encode(cp: i32) -> Vec<u8> {
    let mut buf = [0u8; 4];
    let n = encode_cp(cp, &mut buf);
    buf[..n].to_vec()
}

/// A byte offset counted from 0, as a position counted from 1.
fn one_based(pos: usize) -> Result<i32, String> {
    let p = i32::try_from(pos).map_err(|_| format!("the position {pos} passes the largest 32-bit integer"))?;
    Ok(p + 1)
}

/// The byte position (from 1) where code point `cp_index` (from 1) starts; one past the last code point answers one
/// past the last byte; -1 otherwise.
pub fn cp_to_byte(data: &[u8], cp_index: i32) -> Result<i32, String> {
    if data.is_empty() || cp_index < 1 {
        return Ok(-1);
    }
    let target = usize::try_from(cp_index - 1).map_err(|e| e.to_string())?;
    let mut pos = 0;
    let mut cp_count: usize = 0;
    while pos < data.len() {
        if cp_count == target {
            return one_based(pos);
        }
        let Some((_, consumed)) = next_cp(&data[pos..]) else { break };
        pos += consumed;
        cp_count += 1;
    }
    if cp_count == target {
        return one_based(pos);
    }
    Ok(-1)
}

/// The code point index (from 1) that starts at byte `byte_pos` (from 1); one past the last byte answers one past the
/// last code point; -1 for a byte inside a code point, or outside the text.
pub fn byte_to_cp(data: &[u8], byte_pos: i32) -> Result<i32, String> {
    if data.is_empty() || byte_pos < 1 {
        return Ok(-1);
    }
    let target = usize::try_from(byte_pos - 1).map_err(|e| e.to_string())?;
    let mut pos = 0;
    let mut cp_count: usize = 0;
    while pos < data.len() {
        if pos == target {
            return one_based(cp_count);
        }
        let Some((_, consumed)) = next_cp(&data[pos..]) else { break };
        pos += consumed;
        cp_count += 1;
    }
    if pos == target {
        return one_based(cp_count);
    }
    Ok(-1)
}
