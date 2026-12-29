//! Part E of STRING-SPLIT-01: the inspect functions of the string group -- the predicates, each answering 1 or 0 --
//! ported from `engine/src/string/inspect.zig` and their bridges in `ring_bridge_string.zig` at stzlib 9f08c4dec,
//! function for function, in the Zig order of tests and walks.
//!
//! Every bridge reads its string with `getHandle` (the null handle 0 and Haro's empty text are no string, and each
//! function answers what Zig answers for null) and answers `@floatFromInt` of a c_int: an i32 here.
//!
//! THE TWO WALKS of inspect.zig, kept apart because they answer differently on bytes that are not UTF-8:
//! * the LENIENT walk: a lead byte's announced length, 1 for a byte that leads nothing (`catch 1`), and the codepoint
//!   decoded without checks by `decodeCodepoint` (a lone continuation byte reads as its own value, a cut sequence as
//!   0) -- [`walk_lenient`];
//! * the STRICT walk: a byte that leads nothing, a sequence that runs past the end, or one std.unicode.utf8Decode
//!   refuses (overlong, a surrogate, past U+10FFFF) stops it, and each function says whether that answers 0 or ends
//!   the walk -- [`lead_fits`], [`decode_at`].
//!
//! Differences from the Zig column (each in part E's report):
//! * str_is_balanced counts its brackets on a stack of 1024 in Zig and answers 0 past it; here the stack grows, so a
//!   text nested 1025 deep and balanced answers 1.
//! * str_is_palindrome_words keeps the first 256 words in Zig and judges them alone; here every word is judged.
//! * str_is_palindrome indexes past the end on a text that is not UTF-8 when its two codepoint counts disagree, which
//!   stops the host in Zig; here that call is refused (the panic stz_seam turns into a refusal).

use crate::core::{self, StzString, decode_codepoint, utf8_decode, utf8_seq_len};
use crate::unicode;
use std::collections::{HashMap, HashSet};

// ---- the walks, shared by part E's three files -------------------------------------------------------------------------

/// std.unicode.utf8ByteSequenceLength with Zig's `catch 1`: a byte that leads nothing counts as one.
pub(crate) fn len_or_1(b: u8) -> usize {
    utf8_seq_len(b).unwrap_or(1)
}

/// The lenient walk: every (byte offset, codepoint length, decodeCodepoint value) in order. The last step may announce
/// more bytes than are left; its value is then 0, as Zig's decodeCodepoint answers, and the walk ends after it.
pub(crate) fn walk_lenient(bytes: &[u8]) -> Vec<(usize, usize, i32)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let cp_len = len_or_1(bytes[i]);
        out.push((i, cp_len, decode_codepoint(bytes, i, cp_len)));
        i += cp_len;
    }
    out
}

/// The length a lead byte at `off` announces, when it is a lead byte and the sequence fits in `buf` (the strict walk's
/// first two checks); None otherwise.
pub(crate) fn lead_fits(buf: &[u8], off: usize) -> Option<usize> {
    let l = utf8_seq_len(*buf.get(off)?)?;
    if off + l > buf.len() { None } else { Some(l) }
}

/// The strict walk's step: the codepoint std.unicode.utf8Decode answers for the sequence at `off`, and its length;
/// None at any of the three failures.
pub(crate) fn decode_at(buf: &[u8], off: usize) -> Option<(u32, usize)> {
    let l = lead_fits(buf, off)?;
    Some((utf8_decode(&buf[off..off + l])?, l))
}

/// A decoded codepoint (at most U+10FFFF) as the i32 unicode.zig takes.
pub(crate) fn cp_i32(cp: u32) -> i32 {
    i32::try_from(cp).expect("a decoded codepoint is below 2^21")
}

/// Zig's `@intCast` of the lowered codepoint back to u21 when it is not negative, the codepoint itself otherwise.
fn lower_u32(cp: u32) -> u32 {
    let lower = unicode::to_lower(cp_i32(cp));
    if lower >= 0 { u32::try_from(lower).expect("a lowered codepoint is below 2^21") } else { cp }
}

fn flag(b: bool) -> i32 {
    if b { 1 } else { 0 }
}

/// Each codepoint of the lenient walk passes `test`; 0 for no string or an empty one.
fn all_lenient(h: Option<&StzString>, test: impl Fn(i32) -> bool) -> i32 {
    let Some(s) = h else { return 0 };
    let bytes = s.slice();
    if bytes.is_empty() {
        return 0;
    }
    flag(walk_lenient(&bytes).iter().all(|&(_, _, cp)| test(cp)))
}

/// Some codepoint of the lenient walk passes `test`; 0 for no string.
fn any_lenient(h: Option<&StzString>, test: impl Fn(i32) -> bool) -> i32 {
    let Some(s) = h else { return 0 };
    let bytes = s.slice();
    flag(walk_lenient(&bytes).iter().any(|&(_, _, cp)| test(cp)))
}

// ---- the predicates ----------------------------------------------------------------------------------------------------

/// stzenginestringisempty (ring_StringIsEmpty): 1 for no BYTES; 1 for no string.
pub fn string_is_empty(h: Option<&StzString>) -> i32 {
    match h {
        Some(s) => flag(s.size() == 0),
        None => 1,
    }
}

/// stzenginestringisnumeric (ring_StringIsNumeric): every BYTE an ASCII digit; 0 for an empty text.
pub fn string_is_numeric(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let bytes = s.slice();
    if bytes.is_empty() {
        return 0;
    }
    flag(bytes.iter().all(|&b| b.is_ascii_digit()))
}

/// stzenginestringisalpha (ring_StringIsAlpha): every codepoint (lenient walk) a letter.
pub fn string_is_alpha(h: Option<&StzString>) -> i32 {
    all_lenient(h, |cp| unicode::is_letter(cp) == 1)
}

/// stzenginestringispalindrome (ring_StringIsPalindrome): the CODEPOINTS read the same both ways, compared as bytes; 1
/// for an empty text or one codepoint.
pub fn string_is_palindrome(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() {
        return 1;
    }
    let cp_count = core::utf8_codepoint_count(&src);
    if cp_count <= 1 {
        return 1;
    }
    // where each codepoint begins, listed once: counted from the start for each pair, the time grew with the square of the
    // text (SECURITY-TEXTCOST-01). An index past the walk's last is where the walk ended.
    let mut starts = Vec::with_capacity(cp_count);
    let mut end = 0;
    while end < src.len() {
        starts.push(end);
        end += len_or_1(src[end]);
    }
    let mut left: usize = 0;
    let mut right: usize = cp_count - 1;
    while left < right {
        let left_offset = starts.get(left).copied().unwrap_or(end);
        let right_offset = starts.get(right).copied().unwrap_or(end);
        // Zig indexes here unchecked; on a text that is not UTF-8 an offset can be the end, and the index panics
        let left_len = len_or_1(src[left_offset]);
        let right_len = len_or_1(src[right_offset]);
        if left_len != right_len {
            return 0;
        }
        if src[left_offset..left_offset + left_len] != src[right_offset..right_offset + right_len] {
            return 0;
        }
        left += 1;
        right -= 1;
    }
    1
}

/// stzenginestringisascii (ring_StringIsAscii): every BYTE below 128; 1 for no string.
pub fn string_is_ascii(h: Option<&StzString>) -> i32 {
    match h {
        Some(s) => flag(s.is_ascii()),
        None => 1,
    }
}

/// The letters of the lenient walk all pass `case`, and there is one; 0 for no string or an empty one.
fn letters_all(h: Option<&StzString>, case: fn(i32) -> i32) -> i32 {
    let Some(s) = h else { return 0 };
    let bytes = s.slice();
    if bytes.is_empty() {
        return 0;
    }
    let mut has_letter = false;
    for &(_, _, cp) in &walk_lenient(&bytes) {
        if unicode::is_letter(cp) != 0 {
            has_letter = true;
            if case(cp) == 0 {
                return 0;
            }
        }
    }
    flag(has_letter)
}

/// stzenginestringisuppercase (ring_StringIsUppercase): every letter upper case, and one letter at least.
pub fn string_is_uppercase(h: Option<&StzString>) -> i32 {
    letters_all(h, unicode::is_upper)
}

/// stzenginestringislowercase (ring_StringIsLowercase): every letter lower case, and one letter at least.
pub fn string_is_lowercase(h: Option<&StzString>) -> i32 {
    letters_all(h, unicode::is_lower)
}

/// stzenginestringiswhitespace (ring_StringIsWhitespace): every codepoint a space; 0 for an empty text.
pub fn string_is_whitespace(h: Option<&StzString>) -> i32 {
    all_lenient(h, |cp| unicode::is_space(cp) != 0)
}

/// stzenginestringisonlytype (ring_StringIsOnlyType): every codepoint of the type 0 letter, 1 digit, 2 space, 3
/// upper, 4 lower, 5 punctuation, 6 symbol, 7 mark, 8 control, 9 number; another type matches nothing.
pub fn string_is_only_type(h: Option<&StzString>, char_type: i32) -> i32 {
    all_lenient(h, |cp| {
        let r = match char_type {
            0 => unicode::is_letter(cp),
            1 => unicode::is_digit(cp),
            2 => unicode::is_space(cp),
            3 => unicode::is_upper(cp),
            4 => unicode::is_lower(cp),
            5 => unicode::is_punctuation(cp),
            6 => unicode::is_symbol(cp),
            7 => unicode::is_mark(cp),
            8 => unicode::is_control(cp),
            9 => unicode::is_number(cp),
            _ => 0,
        };
        r != 0
    })
}

/// stzenginestringistitlecase (ring_StringIsTitleCase): each letter after a space (or at the start) upper case, every
/// other letter lower case, and one letter at least. A codepoint that is neither a letter nor a space starts no word.
pub fn string_is_title_case(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let bytes = s.slice();
    if bytes.is_empty() {
        return 0;
    }
    let mut after_space = true;
    let mut has_letter = false;
    for &(_, _, cp) in &walk_lenient(&bytes) {
        if unicode::is_letter(cp) != 0 {
            has_letter = true;
            if after_space {
                if unicode::is_upper(cp) == 0 {
                    return 0;
                }
            } else if unicode::is_lower(cp) == 0 {
                return 0;
            }
            after_space = false;
        } else {
            after_space = unicode::is_space(cp) != 0;
        }
    }
    flag(has_letter)
}

/// stzenginestringisalphaonly (ring_StringIsAlphaOnly): isonlytype 0, letters.
pub fn string_is_alpha_only(h: Option<&StzString>) -> i32 {
    string_is_only_type(h, 0)
}

/// stzenginestringisalnum (ring_StringIsAlnum): every codepoint a letter or a digit (lenient walk).
pub fn string_is_alnum(h: Option<&StzString>) -> i32 {
    all_lenient(h, |cp| unicode::is_letter(cp) != 0 || unicode::is_digit(cp) != 0)
}

/// stzenginestringcontainschar (ring_StringContainsChar): a codepoint of the lenient walk equals the CODEPOINT number
/// `cp`.
pub fn string_contains_char(h: Option<&StzString>, cp: i32) -> i32 {
    any_lenient(h, |v| v == cp)
}

/// stzenginestringisword (ring_StringIsWord): every codepoint a letter, a digit, a hyphen (U+002D, U+2010), an
/// underscore, an Arabic harakah (U+064B to U+0652) or the tatweel (U+0640), and not all of them digits. A byte that
/// leads nothing, or a sequence cut by the end, answers 0.
pub fn string_is_word(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() {
        return 0;
    }
    let mut all_digits = true;
    let mut i = 0;
    while i < src.len() {
        let Some(cp_len) = lead_fits(&src, i) else { return 0 };
        let cp = decode_codepoint(&src, i, cp_len);
        if unicode::is_letter(cp) == 1 {
            all_digits = false;
        } else if unicode::is_digit(cp) == 1 {
            // a digit keeps all_digits as it is
        } else if cp == 0x2D || cp == 0x2010 || cp == 0x5F || (0x064B..=0x0652).contains(&cp) || cp == 0x0640 {
            all_digits = false;
        } else {
            return 0;
        }
        i += cp_len;
    }
    flag(!all_digits)
}

/// stzenginestringisnumericstring (ring_StringIsNumericString): an optional leading + or -, then one digit or more
/// (any Unicode digit, strict walk).
pub fn string_is_numeric_string(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let buf = s.slice();
    if buf.is_empty() {
        return 0;
    }
    let mut off = 0;
    if buf[0] == b'+' || buf[0] == b'-' {
        off = 1;
        if off >= buf.len() {
            return 0;
        }
    }
    let mut has_digit = false;
    while off < buf.len() {
        let Some((cp, cp_len)) = decode_at(&buf, off) else { return 0 };
        if unicode::is_digit(cp_i32(cp)) == 0 {
            return 0;
        }
        has_digit = true;
        off += cp_len;
    }
    flag(has_digit)
}

/// The BYTES after an optional two-byte prefix `0x`/`0X` (or the given letter), one at least, each passing `test`.
fn prefixed_digits(h: Option<&StzString>, letter: u8, test: impl Fn(u8) -> bool) -> i32 {
    let Some(s) = h else { return 0 };
    let buf = s.slice();
    if buf.is_empty() {
        return 0;
    }
    let mut off = 0;
    if buf.len() >= 2 && buf[0] == b'0' && (buf[1] == letter || buf[1] == letter.to_ascii_uppercase()) {
        off = 2;
        if off >= buf.len() {
            return 0;
        }
    }
    let mut has = false;
    while off < buf.len() {
        if !test(buf[off]) {
            return 0;
        }
        has = true;
        off += 1;
    }
    flag(has)
}

/// stzenginestringishexstring (ring_StringIsHexString): an optional 0x or 0X, then hex digits (BYTES).
pub fn string_is_hex_string(h: Option<&StzString>) -> i32 {
    prefixed_digits(h, b'x', |b| b.is_ascii_hexdigit())
}

/// stzenginestringisbinarystring (ring_StringIsBinaryString): an optional 0b or 0B, then 0s and 1s.
pub fn string_is_binary_string(h: Option<&StzString>) -> i32 {
    prefixed_digits(h, b'b', |b| b == b'0' || b == b'1')
}

/// stzenginestringisoctalstring (ring_StringIsOctalString): an optional 0o or 0O, then 0 to 7.
pub fn string_is_octal_string(h: Option<&StzString>) -> i32 {
    prefixed_digits(h, b'o', |b| (b'0'..=b'7').contains(&b))
}

/// The CODEPOINTS (strict walk) in order, each against the one before; 1 for an empty text, 0 for a text not UTF-8.
fn chars_sorted(h: Option<&StzString>, out_of_order: fn(u32, u32) -> bool) -> i32 {
    let Some(s) = h else { return 0 };
    let buf = s.slice();
    if buf.is_empty() {
        return 1;
    }
    let mut off = 0;
    let mut prev_cp: u32 = 0;
    let mut first = true;
    while off < buf.len() {
        let Some((cp, cp_len)) = decode_at(&buf, off) else { return 0 };
        if !first && out_of_order(cp, prev_cp) {
            return 0;
        }
        prev_cp = cp;
        first = false;
        off += cp_len;
    }
    1
}

/// stzenginestringischarssortedasc (ring_StringIsCharsSortedAsc): each codepoint no smaller than the one before.
pub fn string_is_chars_sorted_asc(h: Option<&StzString>) -> i32 {
    chars_sorted(h, |cp, prev| cp < prev)
}

/// stzenginestringischarssorteddesc (ring_StringIsCharsSortedDesc): each codepoint no larger than the one before.
pub fn string_is_chars_sorted_desc(h: Option<&StzString>) -> i32 {
    chars_sorted(h, |cp, prev| cp > prev)
}

/// The codepoints of a set text (strict walk, ending at the first failure), lowered for case 0.
fn set_codepoints(chars: &[u8], case: i32) -> Vec<u32> {
    let mut set = Vec::new();
    let mut coff = 0;
    while coff < chars.len() {
        let Some((cv, cl)) = decode_at(chars, coff) else { break };
        set.push(if case == 0 { lower_u32(cv) } else { cv });
        coff += cl;
    }
    set
}

/// The codepoints of the string (strict walk, ending at the first failure), lowered for case 0.
fn text_codepoints(buf: &[u8], case: i32) -> Vec<u32> {
    set_codepoints(buf, case)
}

/// stzenginestringcontainsanyofcs (ring_StringContainsAnyOfCS): a CODEPOINT of the string is one of the set's; case 0
/// compares both lowered (one codepoint to one). 0 for an empty set.
pub fn string_contains_any_of_cs(h: Option<&StzString>, s: &[u8], case: i32) -> i32 {
    let Some(st) = h else { return 0 };
    let buf = st.slice();
    if s.is_empty() {
        return 0;
    }
    let set = set_codepoints(s, case);
    flag(text_codepoints(&buf, case).iter().any(|cp| set.contains(cp)))
}

/// stzenginestringcontainsanyof (ring_StringContainsAnyOf): containsanyofcs with case 1.
pub fn string_contains_any_of(h: Option<&StzString>, chars: &[u8]) -> i32 {
    string_contains_any_of_cs(h, chars, 1)
}

/// stzenginestringcontainsallofcs (ring_StringContainsAllOfCS): every CODEPOINT of the set is in the string; 1 for an
/// empty set.
pub fn string_contains_all_of_cs(h: Option<&StzString>, s: &[u8], case: i32) -> i32 {
    let Some(st) = h else { return 0 };
    let buf = st.slice();
    if s.is_empty() {
        return 1;
    }
    let set = set_codepoints(s, case);
    let text = text_codepoints(&buf, case);
    flag(set.iter().all(|cp| text.contains(cp)))
}

/// stzenginestringcontainsallof (ring_StringContainsAllOf): containsallofcs with case 1.
pub fn string_contains_all_of(h: Option<&StzString>, chars: &[u8]) -> i32 {
    string_contains_all_of_cs(h, chars, 1)
}

/// stzenginestringisalphanumeric (ring_StringIsAlphanumeric): every codepoint a letter or a digit, strict walk (a
/// text that is not UTF-8 answers 0).
pub fn string_is_alphanumeric(h: Option<&StzString>) -> i32 {
    strict_all(h, |cp| unicode::is_letter(cp) != 0 || unicode::is_digit(cp) != 0)
}

/// Every codepoint of the strict walk passes `test`, a failure answering 0; 0 for no string or an empty one.
fn strict_all(h: Option<&StzString>, test: impl Fn(i32) -> bool) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() {
        return 0;
    }
    let mut off = 0;
    while off < src.len() {
        let Some((cp, cp_len)) = decode_at(&src, off) else { return 0 };
        if !test(cp_i32(cp)) {
            return 0;
        }
        off += cp_len;
    }
    1
}

/// stzenginestringisdigit (ring_StringIsDigit): every codepoint a digit (Nd), strict walk.
pub fn string_is_digit(h: Option<&StzString>) -> i32 {
    strict_all(h, |cp| unicode::is_digit(cp) != 0)
}

/// stzenginestringisblank (ring_StringIsBlank): no string, an empty text, or spaces only. The walk ends, answering 1,
/// at a byte that leads nothing or a sequence cut by the end.
pub fn string_is_blank(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 1 };
    let src = s.slice();
    if src.is_empty() {
        return 1;
    }
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = lead_fits(&src, off) else { break };
        if unicode::is_space(decode_codepoint(&src, off, cp_len)) == 0 {
            return 0;
        }
        off += cp_len;
    }
    1
}

/// stzenginestringisidentifier (ring_StringIsIdentifier): a letter or _ first, then letters, digits and _. The walk
/// ends, answering 1, at a byte that leads nothing or a sequence cut by the end.
pub fn string_is_identifier(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() {
        return 0;
    }
    let mut off = 0;
    let mut first = true;
    while off < src.len() {
        let Some(cp_len) = lead_fits(&src, off) else { break };
        let cp = decode_codepoint(&src, off, cp_len);
        let ok = cp == 0x5F || unicode::is_letter(cp) != 0 || (!first && unicode::is_digit(cp) != 0);
        if !ok {
            return 0;
        }
        first = false;
        off += cp_len;
    }
    1
}

/// stzenginestringcontainsonlycs (ring_StringContainsOnlyCS): every CODEPOINT of the string is one of the set's; case 0
/// compares lowered codepoints, case 1 the bytes of each. 1 for no string or an empty one, 0 for an empty set; the walk
/// ends, answering 1, at the first codepoint it cannot read.
pub fn string_contains_only_cs(h: Option<&StzString>, s: &[u8], case: i32) -> i32 {
    let Some(st) = h else { return 1 };
    let src = st.slice();
    if src.is_empty() {
        return 1;
    }
    if s.is_empty() {
        return 0;
    }
    if case == 0 {
        let mut set: HashSet<i32> = HashSet::new();
        let mut coff = 0;
        while coff < s.len() {
            let Some((cv, cl)) = decode_at(s, coff) else { break };
            set.insert(unicode::to_lower(cp_i32(cv)));
            coff += cl;
        }
        let mut off = 0;
        while off < src.len() {
            let Some((cp, cp_len)) = decode_at(&src, off) else { break };
            if !set.contains(&unicode::to_lower(cp_i32(cp))) {
                return 0;
            }
            off += cp_len;
        }
        return 1;
    }
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = lead_fits(&src, off) else { break };
        let mut found = false;
        let mut coff = 0;
        while coff < s.len() {
            let Some(c_len) = lead_fits(s, coff) else { break };
            if c_len == cp_len && src[off..off + cp_len] == s[coff..coff + c_len] {
                found = true;
                break;
            }
            coff += c_len;
        }
        if !found {
            return 0;
        }
        off += cp_len;
    }
    1
}

/// stzenginestringcontainsonly (ring_StringContainsOnly): containsonlycs with case 1.
pub fn string_contains_only(h: Option<&StzString>, chars: &[u8]) -> i32 {
    string_contains_only_cs(h, chars, 1)
}

/// stzenginestringisanagramcs (ring_StringIsAnagramCS): the two texts hold the same CODEPOINTS as often (lowered for
/// case 0); 1 for two empty texts, 0 when either is no string. A walk ends at the first codepoint it cannot read.
pub fn string_is_anagram_cs(h1: Option<&StzString>, h2: Option<&StzString>, case: i32) -> i32 {
    let Some(s1) = h1 else { return 0 };
    let Some(s2) = h2 else { return 0 };
    // two handles may name the same string: both are only read
    let src1 = s1.slice();
    let src2 = s2.slice();
    if src1.is_empty() && src2.is_empty() {
        return 1;
    }
    let mut counts: HashMap<i32, i64> = HashMap::new();
    for (src, step) in [(&src1, 1_i64), (&src2, -1_i64)] {
        let mut off = 0;
        while off < src.len() {
            let Some(cp_len) = lead_fits(src, off) else { break };
            let mut cp = decode_codepoint(src, off, cp_len);
            if case == 0 {
                cp = unicode::to_lower(cp);
            }
            *counts.entry(cp).or_insert(0) += step;
            off += cp_len;
        }
    }
    flag(counts.values().all(|&v| v == 0))
}

/// stzenginestringisanagram (ring_StringIsAnagram): isanagramcs with case 1.
pub fn string_is_anagram(h1: Option<&StzString>, h2: Option<&StzString>) -> i32 {
    string_is_anagram_cs(h1, h2, 1)
}

/// stzenginestringispangram (ring_StringIsPangram): every ASCII letter a to z, in either case; 0 for fewer than 26
/// BYTES.
pub fn string_is_pangram(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.len() < 26 {
        return 0;
    }
    let mut seen = [false; 26];
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = lead_fits(&src, off) else { break };
        if cp_len == 1 {
            let c = src[off];
            if c.is_ascii_lowercase() {
                seen[usize::from(c - b'a')] = true;
            } else if c.is_ascii_uppercase() {
                seen[usize::from(c - b'A')] = true;
            }
        }
        off += cp_len;
    }
    flag(seen.iter().all(|&b| b))
}

/// stzenginestringisbalanced (ring_StringIsBalanced): the ASCII brackets ( [ { close in order; 1 for no string. Any
/// depth (Zig's stack of 1024 answers 0 past it: a divergence).
pub fn string_is_balanced(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 1 };
    let src = s.slice();
    let mut stack: Vec<u8> = Vec::new();
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = lead_fits(&src, off) else { break };
        if cp_len == 1 {
            let c = src[off];
            if c == b'(' || c == b'[' || c == b'{' {
                stack.push(c);
            } else if c == b')' || c == b']' || c == b'}' {
                let Some(open) = stack.pop() else { return 0 };
                let expected = match c {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                if open != expected {
                    return 0;
                }
            }
        }
        off += cp_len;
    }
    flag(stack.is_empty())
}

/// stzenginestringisemaillike (ring_StringIsEmailLike): 5 BYTES or more, exactly one @, something before it, and after
/// it a domain holding a dot that neither starts nor ends it.
pub fn string_is_email_like(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.len() < 5 {
        return 0;
    }
    let mut at_pos: Option<usize> = None;
    let mut at_count = 0;
    for (i, &c) in src.iter().enumerate() {
        if c == b'@' {
            at_count += 1;
            at_pos = Some(i);
        }
    }
    if at_count != 1 {
        return 0;
    }
    let Some(atp) = at_pos else { return 0 };
    if atp == 0 || atp >= src.len() - 1 {
        return 0;
    }
    let domain = &src[atp + 1..];
    if !domain.contains(&b'.') {
        return 0;
    }
    if domain[0] == b'.' || domain[domain.len() - 1] == b'.' {
        return 0;
    }
    1
}

/// stzenginestringisurllike (ring_StringIsUrlLike): it starts with https:// or http://.
pub fn string_is_url_like(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    flag(src.starts_with(b"https://") || src.starts_with(b"http://"))
}

/// stzenginestringisfloat (ring_StringIsFloat): an optional sign, ASCII digits, one dot, ASCII digits, and a digit on
/// one side of the dot at least.
pub fn string_is_float(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() {
        return 0;
    }
    let mut off = 0;
    if src[off] == b'+' || src[off] == b'-' {
        off += 1;
    }
    if off >= src.len() {
        return 0;
    }
    let mut has_digits_before = false;
    while off < src.len() && src[off].is_ascii_digit() {
        has_digits_before = true;
        off += 1;
    }
    if off >= src.len() || src[off] != b'.' {
        return 0;
    }
    off += 1;
    let mut has_digits_after = false;
    while off < src.len() && src[off].is_ascii_digit() {
        has_digits_after = true;
        off += 1;
    }
    if off != src.len() {
        return 0;
    }
    flag(has_digits_before || has_digits_after)
}

/// stzenginestringiscamelcase (ring_StringIsCamelCase): 2 BYTES or more, an ASCII lower case letter first, an ASCII
/// upper case letter after it, and ASCII letters and digits only.
pub fn string_is_camel_case(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.len() < 2 {
        return 0;
    }
    if !src[0].is_ascii_lowercase() {
        return 0;
    }
    if !src[1..].iter().any(u8::is_ascii_uppercase) {
        return 0;
    }
    flag(src.iter().all(u8::is_ascii_alphanumeric))
}

/// The snake and kebab shapes: an ASCII lower case letter first, then lower case letters, digits and single `sep`s, not
/// ending in one, and one at least.
fn separated_lower(h: Option<&StzString>, sep: u8) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() || !src[0].is_ascii_lowercase() {
        return 0;
    }
    let mut prev_sep = false;
    for &c in src.iter() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            prev_sep = false;
        } else if c == sep {
            if prev_sep {
                return 0;
            }
            prev_sep = true;
        } else {
            return 0;
        }
    }
    if src[src.len() - 1] == sep {
        return 0;
    }
    flag(src.contains(&sep))
}

/// stzenginestringissnakecase (ring_StringIsSnakeCase): lower case words joined by single underscores, two words at
/// least.
pub fn string_is_snake_case(h: Option<&StzString>) -> i32 {
    separated_lower(h, b'_')
}

/// stzenginestringiskebabcase (ring_StringIsKebabCase): lower case words joined by single hyphens, two words at least.
pub fn string_is_kebab_case(h: Option<&StzString>) -> i32 {
    separated_lower(h, b'-')
}

/// stzenginestringispalindromewords (ring_StringIsPalindromeWords): the words (runs of BYTES other than the space
/// 0x20) read the same in reverse order; 1 for an empty text or one word. Every word is judged (Zig judges the first
/// 256 alone: a divergence).
pub fn string_is_palindrome_words(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() {
        return 1;
    }
    let words: Vec<&[u8]> = src.split(|&b| b == b' ').filter(|w| !w.is_empty()).collect();
    let wc = words.len();
    if wc <= 1 {
        return 1;
    }
    flag((0..wc / 2).all(|j| words[j] == words[wc - 1 - j]))
}

/// stzenginestringisisogram (ring_StringIsIsogram): no ASCII letter twice, in either case; 1 for an empty text.
pub fn string_is_isogram(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() {
        return 1;
    }
    let mut seen = [false; 256];
    for &c in src.iter() {
        let ch = c.to_ascii_lowercase();
        if ch.is_ascii_lowercase() {
            if seen[usize::from(ch)] {
                return 0;
            }
            seen[usize::from(ch)] = true;
        }
    }
    1
}

/// stzenginestringcontainslatin (ring_StringContainsLatin): an ASCII letter, or a BYTE 0xC3 to 0xC5 (the lead bytes
/// of U+00C0 to U+017F).
pub fn string_contains_latin(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    flag(src.iter().any(|&c| c.is_ascii_alphabetic() || (0xC3..=0xC5).contains(&c)))
}

/// stzenginestringcontainsarabic (ring_StringContainsArabic): a codepoint U+0600 to U+06FF. A byte that leads nothing
/// is stepped over; a sequence cut by the end ends the walk.
pub fn string_contains_arabic(h: Option<&StzString>) -> i32 {
    any_skipping(h, |cp| (0x0600..=0x06FF).contains(&cp), |_| false)
}

/// The walk of containsarabic and hasmixedcase: a byte that leads nothing is stepped over, a sequence cut by the end
/// ends the walk; 1 at the first codepoint `hit` takes, or when `done` says so after one.
fn any_skipping(h: Option<&StzString>, hit: impl Fn(i32) -> bool, mut done: impl FnMut(i32) -> bool) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    let mut i = 0;
    while i < src.len() {
        let Some(cp_len) = utf8_seq_len(src[i]) else {
            i += 1;
            continue;
        };
        if i + cp_len > src.len() {
            break;
        }
        let cp = decode_codepoint(&src, i, cp_len);
        if hit(cp) || done(cp) {
            return 1;
        }
        i += cp_len;
    }
    0
}

/// stzenginestringhasmixedcase (ring_StringHasMixedCase): an upper case codepoint and a lower case one.
pub fn string_has_mixed_case(h: Option<&StzString>) -> i32 {
    let mut has_upper = false;
    let mut has_lower = false;
    any_skipping(
        h,
        |_| false,
        |cp| {
            if unicode::is_upper(cp) == 1 {
                has_upper = true;
            }
            if unicode::is_lower(cp) == 1 {
                has_lower = true;
            }
            has_upper && has_lower
        },
    )
}

/// stzenginestringispunctuation (ring_StringIsPunctuation2, Zig's str_is_punctuation): every codepoint punctuation (Pc
/// to Po); 0 for an empty text.
pub fn string_is_punctuation2(h: Option<&StzString>) -> i32 {
    all_lenient(h, |cp| unicode::is_punctuation(cp) != 0)
}

/// stzenginestringissymbol (ring_StringIsSymbol): every codepoint a symbol (Sm to So).
pub fn string_is_symbol(h: Option<&StzString>) -> i32 {
    all_lenient(h, |cp| unicode::is_symbol(cp) != 0)
}

/// stzenginestringismark (ring_StringIsMark): every codepoint a mark (Mn to Me).
pub fn string_is_mark(h: Option<&StzString>) -> i32 {
    all_lenient(h, |cp| unicode::is_mark(cp) != 0)
}

/// stzenginestringiscontrol (ring_StringIsControl): every codepoint a control (Cc or Cf).
pub fn string_is_control(h: Option<&StzString>) -> i32 {
    all_lenient(h, |cp| unicode::is_control(cp) != 0)
}

/// stzenginestringhaspunctuation (ring_StringHasPunctuation): a codepoint that is punctuation.
pub fn string_has_punctuation(h: Option<&StzString>) -> i32 {
    any_lenient(h, |cp| unicode::is_punctuation(cp) != 0)
}

/// stzenginestringhassymbol (ring_StringHasSymbol): a codepoint that is a symbol.
pub fn string_has_symbol(h: Option<&StzString>) -> i32 {
    any_lenient(h, |cp| unicode::is_symbol(cp) != 0)
}

/// stzenginestringhasmark (ring_StringHasMark): a codepoint that is a mark.
pub fn string_has_mark(h: Option<&StzString>) -> i32 {
    any_lenient(h, |cp| unicode::is_mark(cp) != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str) -> StzString {
        StzString::from_vec(t.as_bytes().to_vec())
    }

    /// The palindrome test as it was, each index counted from the start.
    fn palindrome_counted(src: &[u8]) -> i32 {
        let n = core::utf8_codepoint_count(src);
        if n <= 1 {
            return 1;
        }
        let (mut left, mut right) = (0, n - 1);
        while left < right {
            let a = core::codepoint_index_to_byte_offset(src, left);
            let b = core::codepoint_index_to_byte_offset(src, right);
            let (la, lb) = (len_or_1(src[a]), len_or_1(src[b]));
            if la != lb || src[a..a + la] != src[b..b + lb] {
                return 0;
            }
            left += 1;
            right -= 1;
        }
        1
    }

    #[test]
    fn a_palindrome_is_what_it_was() {
        const PARTS: [&[u8]; 6] = [b"a", b"b", "\u{e9}".as_bytes(), "\u{1f600}".as_bytes(), b"\x80", b"\xc3"];
        let mut yes = 0;
        // every text of up to six parts; the broken ones may be refused (a panic the seam catches), by both alike
        for len in 0..=6_u32 {
            for code in 0..6_usize.pow(len) {
                let mut text = Vec::new();
                let mut rest = code;
                for _ in 0..len {
                    text.extend_from_slice(PARTS[rest % 6]);
                    rest /= 6;
                }
                let h = StzString::from_vec(text.clone());
                let new = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| string_is_palindrome(Some(&h)))).ok();
                let old = std::panic::catch_unwind(|| palindrome_counted(&text)).ok();
                assert_eq!(new, old, "{text:?}");
                yes += usize::from(new == Some(1));
            }
        }
        assert!(yes > 200, "too few palindromes to compare: {yes}");
    }

    #[test]
    fn the_zig_files_own_tests() {
        assert_eq!(string_is_word(Some(&s("Hello"))), 1);
        assert_eq!(string_is_word(Some(&s("well-known"))), 1);
        assert_eq!(string_is_word(Some(&s("my_var"))), 1);
        assert_eq!(string_is_word(Some(&s("12345"))), 0);
        assert_eq!(string_is_word(Some(&s(""))), 0);
        assert_eq!(string_is_word(Some(&s("hello123"))), 1);
        assert_eq!(string_is_word(Some(&s("hello world"))), 0);
        assert_eq!(string_contains_latin(Some(&s("12345"))), 0);
        assert_eq!(string_contains_latin(Some(&s("123abc"))), 1);
        assert_eq!(string_contains_arabic(Some(&s("\u{645}\u{631}\u{62D}\u{628}\u{627}"))), 1);
        assert_eq!(string_contains_arabic(Some(&s("Hello"))), 0);
        assert_eq!(string_has_mixed_case(Some(&s("Hello"))), 1);
        assert_eq!(string_has_mixed_case(Some(&s("HELLO"))), 0);
        assert_eq!(string_is_empty(Some(&s(""))), 1);
        assert_eq!(string_is_numeric(Some(&s("12a45"))), 0);
        assert_eq!(string_is_palindrome(Some(&s("racecar"))), 1);
        assert_eq!(string_is_palindrome(Some(&s("hello"))), 0);
        assert_eq!(string_is_uppercase(Some(&s("HELLO"))), 1);
        assert_eq!(string_is_lowercase(Some(&s("HELLO"))), 0);
        assert_eq!(string_is_balanced(Some(&s("(a[b{c}d]e)"))), 1);
        assert_eq!(string_is_balanced(Some(&s("(a[b{c]d}e)"))), 0);
        assert_eq!(string_is_email_like(Some(&s("user@example.com"))), 1);
        assert_eq!(string_is_email_like(Some(&s("noatsign.com"))), 0);
        assert_eq!(string_is_camel_case(Some(&s("camelCase"))), 1);
        assert_eq!(string_is_snake_case(Some(&s("camelCase"))), 0);
        assert_eq!(string_is_snake_case(Some(&s("snake_case"))), 1);
        assert_eq!(string_is_pangram(Some(&s("the quick brown fox jumps over the lazy dog"))), 1);
        assert_eq!(string_is_anagram(Some(&s("listen")), Some(&s("silent"))), 1);
        assert_eq!(string_is_anagram(Some(&s("listen")), Some(&s("hello"))), 0);
        assert_eq!(string_is_hex_string(Some(&s("0xDEAD"))), 1);
        assert_eq!(string_is_binary_string(Some(&s("0b1010"))), 1);
        assert_eq!(string_is_octal_string(Some(&s("0o7654"))), 1);
        assert_eq!(string_is_punctuation2(Some(&s(".,!?"))), 1);
        assert_eq!(string_is_punctuation2(Some(&s("Hello!"))), 0);
        assert_eq!(string_is_symbol(Some(&s("+=$"))), 1);
        assert_eq!(string_is_symbol(Some(&s("+a"))), 0);
        assert_eq!(string_has_punctuation(Some(&s("Hello, world!"))), 1);
    }

    #[test]
    fn the_two_divergences_answer_whole() {
        let deep = "(".repeat(1025) + &")".repeat(1025);
        assert_eq!(string_is_balanced(Some(&s(&deep))), 1);
        let words = "a ".repeat(256) + "b";
        assert_eq!(string_is_palindrome_words(Some(&s(&words))), 0);
        // a lone continuation byte reads as its own value in the lenient walk: 0xA9 is the copyright sign, a symbol
        assert_eq!(string_is_symbol(Some(&StzString::from_vec(vec![0xA9]))), 1);
    }
}
