//! Part B of STRING-SPLIT-01: the counting functions of the string group, ported from `engine/src/string/count.zig`
//! and their bridges in `ring_bridge_string.zig` at stzlib 9f08c4dec, function for function.
//!
//! Units, as count.zig counts them: a string is walked CODEPOINT by codepoint, each cut by its lead byte's announced
//! length and decoded without validation (a byte that leads nothing is read as a codepoint of its own value); an
//! index (`*_at`) is a CODEPOINT counted from 1, -1 (or the empty text) outside the string; a find result's positions
//! are codepoints from 1. Some counters read BYTES and know ASCII only, as Zig's do: count_upper, count_lower,
//! count_digits, count_spaces, digit_sum, count_vowels, count_consonants, count_paragraphs, count_substring and
//! count_words_matching (words split by spaces alone).
//!
//! The char types of `*_chars_of_type`: 0 letter, 1 digit, 2 space, 3 upper, 4 lower, 5 punctuation, 6 symbol, 7 mark,
//! 8 control, 9 number, 10 Arabic, 11 Latin, 12 Greek, 13 Cyrillic, 14 Hebrew, 15 CJK, 16 Devanagari, 17 Thai, 18 an
//! Arabic letter, 19 a Latin letter, 20 an ASCII vowel; any other number matches nothing.
//!
//! One difference: count_unique_chars counts every distinct multibyte codepoint; Zig remembers the first 512 in a
//! fixed array and counts each later one again at every occurrence.

use crate::core::{
    StzFindResult, StzString, codepoint_index_to_byte_offset, decode_codepoint, to_external, to_internal, utf8_decode,
    utf8_seq_len,
};
use crate::{unicode, word_break};
use std::collections::{HashMap, HashSet};

fn count_i32(n: usize) -> i32 {
    i32::try_from(n).expect("a count past 2^31")
}

fn flag(b: bool) -> i32 {
    if b { 1 } else { 0 }
}

/// Each codepoint of `bytes`, as count.zig walks them: (byte offset, announced length, value as decodeCodepoint
/// reads it).
fn walk(bytes: &[u8]) -> Vec<(usize, usize, i32)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let cp_len = utf8_seq_len(bytes[i]).unwrap_or(1);
        out.push((i, cp_len, decode_codepoint(bytes, i, cp_len)));
        i += cp_len;
    }
    out
}

pub fn matches_char_type(cp: i32, char_type: i32) -> bool {
    match char_type {
        0 => unicode::is_letter(cp) == 1,
        1 => unicode::is_digit(cp) == 1,
        2 => unicode::is_space(cp) == 1,
        3 => unicode::is_upper(cp) == 1,
        4 => unicode::is_lower(cp) == 1,
        5 => unicode::is_punctuation(cp) == 1,
        6 => unicode::is_symbol(cp) == 1,
        7 => unicode::is_mark(cp) == 1,
        8 => unicode::is_control(cp) == 1,
        9 => unicode::is_number(cp) == 1,
        10 => unicode::is_arabic(cp) == 1,
        11 => unicode::is_latin(cp) == 1,
        12 => unicode::is_greek(cp) == 1,
        13 => unicode::is_cyrillic(cp) == 1,
        14 => unicode::is_hebrew(cp) == 1,
        15 => unicode::is_cjk(cp) == 1,
        16 => unicode::is_devanagari(cp) == 1,
        17 => unicode::is_thai(cp) == 1,
        18 => unicode::is_arabic(cp) == 1 && unicode::is_letter(cp) == 1,
        19 => unicode::is_latin(cp) == 1 && unicode::is_letter(cp) == 1,
        20 => matches!(u8::try_from(cp), Ok(b'a' | b'e' | b'i' | b'o' | b'u' | b'A' | b'E' | b'I' | b'O' | b'U')),
        _ => false,
    }
}

fn str_count_chars_of_type(h: Option<&StzString>, char_type: i32) -> i32 {
    let Some(s) = h else { return 0 };
    let bytes = s.slice();
    count_i32(walk(&bytes).iter().filter(|&&(_, _, cp)| matches_char_type(cp, char_type)).count())
}

/// 1 when every codepoint passes `test`; 0 for an empty string.
fn all_of(h: Option<&StzString>, test: impl Fn(i32) -> bool) -> i32 {
    let Some(s) = h else { return 0 };
    let bytes = s.slice();
    if bytes.is_empty() {
        return 0;
    }
    flag(walk(&bytes).iter().all(|&(_, _, cp)| test(cp)))
}

/// 1 when some codepoint passes `test`.
fn any_of(h: Option<&StzString>, test: fn(i32) -> i32) -> i32 {
    let Some(s) = h else { return 0 };
    let bytes = s.slice();
    flag(walk(&bytes).iter().any(|&(_, _, cp)| test(cp) == 1))
}

/// The codepoints of a type, in order (Zig's str_extract_chars_of_type); None for no string.
fn str_extract_chars_of_type(h: Option<&StzString>, char_type: i32) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    let mut out = Vec::new();
    for (i, cp_len, cp) in walk(&bytes) {
        if matches_char_type(cp, char_type) {
            out.extend_from_slice(&bytes[i..(i + cp_len).min(bytes.len())]);
        }
    }
    Some(StzString::from_vec(out))
}

/// The codepoint at a 1-based codepoint index, decoded as Zig decodes it; -1 outside the string or at a byte that
/// leads nothing.
fn cp_at(h: Option<&StzString>, cp_index: i32) -> i32 {
    let Some(s) = h else { return -1 };
    let src = s.slice();
    if i64::from(cp_index) < crate::core::INDEX_BASE {
        return -1;
    }
    let idx = to_internal(i64::from(cp_index));
    let byte_offset = codepoint_index_to_byte_offset(&src, idx);
    if byte_offset >= src.len() {
        return -1;
    }
    let Some(cp_len) = utf8_seq_len(src[byte_offset]) else { return -1 };
    decode_codepoint(&src, byte_offset, cp_len)
}

/// std.unicode.utf8Decode of a slice whose length is chosen by the caller: one byte is its own value, unchecked; two
/// to four bytes must be one valid sequence (None otherwise); a length that does not match its lead byte, or past 4,
/// is Zig's `unreachable` (the host stops there), refused here by a panic.
fn zig_utf8_decode(bytes: &[u8]) -> Option<u32> {
    match bytes.len() {
        1 => Some(u32::from(bytes[0])),
        2..=4 => {
            assert!(utf8_seq_len(bytes[0]) == Some(bytes.len()), "a UTF-8 sequence cut against its lead byte");
            utf8_decode(bytes)
        }
        _ => panic!("a UTF-8 sequence of more than 4 bytes"),
    }
}

/// Each codepoint taken as a validated UTF-8 sequence, stopping at the first that is not one (count_char and kin).
fn valid_cps(buf: &[u8]) -> Vec<(usize, usize, u32)> {
    let mut out = Vec::new();
    let mut off = 0;
    while off < buf.len() {
        let Some(cp_len) = utf8_seq_len(buf[off]) else { break };
        if off + cp_len > buf.len() {
            break;
        }
        let Some(cp) = utf8_decode(&buf[off..off + cp_len]) else { break };
        out.push((off, cp_len, cp));
        off += cp_len;
    }
    out
}

/// Each codepoint cut by its announced length, stopping at a byte that leads nothing or a cut sequence (count_runs
/// and kin).
fn cut_cps(buf: &[u8]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut off = 0;
    while off < buf.len() {
        let Some(cp_len) = utf8_seq_len(buf[off]) else { break };
        if off + cp_len > buf.len() {
            break;
        }
        out.push((off, cp_len));
        off += cp_len;
    }
    out
}

// ---- the bridges of part B (seam.decl's count:: names) -----------------------------------------------------------------

pub fn string_count_chars_of_type(h: Option<&StzString>, char_type: i32) -> i32 {
    str_count_chars_of_type(h, char_type)
}

/// The type of the codepoint at a 1-based index: 3 upper, 4 lower, 0 another letter, 1 digit, 2 space, 5 anything
/// else; -1 outside the string.
pub fn string_char_type_at(h: Option<&StzString>, cp_index: i32) -> i32 {
    let cp = cp_at(h, cp_index);
    if cp < 0 {
        return -1;
    }
    if unicode::is_upper(cp) == 1 {
        3
    } else if unicode::is_lower(cp) == 1 {
        4
    } else if unicode::is_letter(cp) == 1 {
        0
    } else if unicode::is_digit(cp) == 1 {
        1
    } else if unicode::is_space(cp) == 1 {
        2
    } else {
        5
    }
}

/// The positions (codepoints from 1) of the codepoints of a type: a find result, empty for no string.
pub fn string_find_chars_of_type(h: Option<&StzString>, char_type: i32) -> Option<StzFindResult> {
    let mut r = StzFindResult::new();
    if let Some(s) = h {
        let bytes = s.slice();
        for (k, &(_, _, cp)) in walk(&bytes).iter().enumerate() {
            if matches_char_type(cp, char_type) {
                r.positions.push(to_external(k));
            }
        }
    }
    Some(r)
}

pub fn string_extract_chars_of_type(h: Option<&StzString>, char_type: i32) -> Option<StzString> {
    str_extract_chars_of_type(h, char_type)
}

/// Each distinct codepoint once, in first-seen order.
pub fn string_unique_chars(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (i, cp_len, cp) in walk(&bytes) {
        if seen.insert(cp) {
            out.extend_from_slice(&bytes[i..(i + cp_len).min(bytes.len())]);
        }
    }
    Some(StzString::from_vec(out))
}

pub fn string_unique_char_count(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let bytes = s.slice();
    count_i32(walk(&bytes).iter().map(|&(_, _, cp)| cp).collect::<HashSet<i32>>().len())
}

pub fn string_count_leading_char(h: Option<&StzString>, cp: u32) -> i32 {
    let Some(s) = h else { return 0 };
    let buf = s.slice();
    count_i32(valid_cps(&buf).iter().take_while(|&&(_, _, c)| c == cp).count())
}

pub fn string_count_trailing_char(h: Option<&StzString>, cp: u32) -> i32 {
    let Some(s) = h else { return 0 };
    let buf = s.slice();
    let mut count = 0;
    let mut pos = buf.len();
    while pos > 0 {
        let mut start = pos - 1;
        while start > 0 && buf[start] & 0xC0 == 0x80 {
            start -= 1;
        }
        match zig_utf8_decode(&buf[start..pos]) {
            Some(c) if c == cp => {
                count += 1;
                pos = start;
            }
            _ => break,
        }
    }
    count
}

pub fn string_count_char(h: Option<&StzString>, cp: u32) -> i32 {
    let Some(s) = h else { return 0 };
    let buf = s.slice();
    count_i32(valid_cps(&buf).iter().filter(|&&(_, _, c)| c == cp).count())
}

/// Occurrences of the needle's bytes, overlapping.
pub fn string_count_overlapping(h: Option<&StzString>, needle: &[u8]) -> i32 {
    let Some(s) = h else { return 0 };
    let buf = s.slice();
    if needle.is_empty() || needle.len() > buf.len() {
        return 0;
    }
    count_i32(buf.windows(needle.len()).filter(|w| *w == needle).count())
}

pub fn string_char_unicode_at(h: Option<&StzString>, idx: i32) -> i32 {
    cp_at(h, idx)
}

pub fn string_char_category_at(h: Option<&StzString>, idx: i32) -> i32 {
    let cp = cp_at(h, idx);
    if cp < 0 { -1 } else { unicode::category(cp) }
}

/// The two-letter category name ("Lu") of the codepoint at a 1-based index; the empty text outside the string.
pub fn string_char_category_string_at(h: Option<&StzString>, idx: i32) -> Vec<u8> {
    let cp = cp_at(h, idx);
    if cp < 0 { Vec::new() } else { unicode::category_string(cp) }
}

fn is_at(h: Option<&StzString>, idx: i32, test: fn(i32) -> i32) -> i32 {
    let cp = cp_at(h, idx);
    if cp < 0 { -1 } else { test(cp) }
}

pub fn string_char_is_punctuation_at(h: Option<&StzString>, idx: i32) -> i32 {
    is_at(h, idx, unicode::is_punctuation)
}

pub fn string_char_is_symbol_at(h: Option<&StzString>, idx: i32) -> i32 {
    is_at(h, idx, unicode::is_symbol)
}

pub fn string_char_is_mark_at(h: Option<&StzString>, idx: i32) -> i32 {
    is_at(h, idx, unicode::is_mark)
}

pub fn string_char_is_control_at(h: Option<&StzString>, idx: i32) -> i32 {
    is_at(h, idx, unicode::is_control)
}

pub fn string_char_is_space_at(h: Option<&StzString>, idx: i32) -> i32 {
    is_at(h, idx, unicode::is_space)
}

/// The codepoints of the string that are one of the codepoints of `chars`.
pub fn string_count_any_char(h: Option<&StzString>, chars: &[u8]) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() || chars.is_empty() {
        return 0;
    }
    let set = cut_cps(chars);
    let mut count = 0;
    for (off, cp_len) in cut_cps(&src) {
        let here = &src[off..off + cp_len];
        if set.iter().any(|&(c, l)| l == cp_len && &chars[c..c + l] == here) {
            count += 1;
        }
    }
    count
}

/// The runs of equal codepoints; 0 for an empty string.
pub fn string_count_runs(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() {
        return 0;
    }
    let mut runs = 1;
    let mut prev: i32 = -1;
    for (off, cp_len) in cut_cps(&src) {
        let cp = decode_codepoint(&src, off, cp_len);
        if prev >= 0 && cp != prev {
            runs += 1;
        }
        prev = cp;
    }
    runs
}

pub fn string_count_consonants(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    let mut count = 0;
    for (off, cp_len) in cut_cps(&src) {
        if cp_len == 1 {
            let lower = crate::ascii::lower(src[off]);
            if lower.is_ascii_lowercase() && !matches!(lower, b'a' | b'e' | b'i' | b'o' | b'u') {
                count += 1;
            }
        }
    }
    count
}

pub fn string_count_vowels(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    let mut count = 0;
    for (off, cp_len) in cut_cps(&src) {
        if cp_len == 1 && matches!(src[off], b'a' | b'e' | b'i' | b'o' | b'u' | b'A' | b'E' | b'I' | b'O' | b'U') {
            count += 1;
        }
    }
    count
}

/// The longest run of one codepoint; 0 for an empty string.
pub fn string_longest_run(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() {
        return 0;
    }
    let mut max_run = 1;
    let mut cur_run = 1;
    let mut prev: Option<(usize, usize)> = None;
    for (off, cp_len) in cut_cps(&src) {
        if let Some((ps, pl)) = prev {
            if cp_len == pl && src[off..off + cp_len] == src[ps..ps + pl] {
                cur_run += 1;
                if cur_run > max_run {
                    max_run = cur_run;
                }
            } else {
                cur_run = 1;
            }
        }
        prev = Some((off, cp_len));
    }
    max_run
}

/// The sentences (word_break's SentenceIter) that hold at least one word.
pub fn string_count_sentences(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() {
        return 0;
    }
    count_i32(word_break::SentenceIter::new(&src).filter(|sp| word_break::count_words(&src[sp.start..sp.end]) > 0).count())
}

pub fn string_digit_sum(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    let mut sum: i32 = 0;
    for &c in src.iter() {
        if c.is_ascii_digit() {
            sum += i32::from(c - b'0');
        }
    }
    sum
}

pub fn string_count_upper(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    count_i32(s.slice().iter().filter(|c| c.is_ascii_uppercase()).count())
}

pub fn string_count_lower(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    count_i32(s.slice().iter().filter(|c| c.is_ascii_lowercase()).count())
}

/// The distinct codepoints, ASCII bytes and validated multibyte codepoints, stopping at a sequence that is not one.
pub fn string_count_unique_chars(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() {
        return 0;
    }
    let mut seen_ascii = [false; 256];
    let mut seen_mb: HashSet<u32> = HashSet::new();
    let mut count = 0;
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = utf8_seq_len(src[off]) else { break };
        if off + cp_len > src.len() {
            break;
        }
        if cp_len == 1 {
            let b = usize::from(src[off]);
            if !seen_ascii[b] {
                seen_ascii[b] = true;
                count += 1;
            }
        } else {
            let Some(cp) = utf8_decode(&src[off..off + cp_len]) else { break };
            if seen_mb.insert(cp) {
                count += 1;
            }
        }
        off += cp_len;
    }
    count
}

/// 1 + the places where two or more line feeds follow one another; 0 for an empty string.
pub fn string_count_paragraphs(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() {
        return 0;
    }
    let mut count = 1;
    let mut i = 0;
    while i + 1 < src.len() {
        if src[i] == b'\n' && src[i + 1] == b'\n' {
            count += 1;
            while i + 1 < src.len() && src[i + 1] == b'\n' {
                i += 1;
            }
        }
        i += 1;
    }
    count
}

/// Occurrences of the needle's bytes that do not overlap.
pub fn string_count_substring(h: Option<&StzString>, needle: &[u8]) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    // the bridge passes the needle's length as a c_int (@intCast)
    let nlen = i32::try_from(needle.len()).expect("a text past 2^31 bytes");
    if nlen <= 0 {
        return 0;
    }
    let n = needle.len();
    let mut count = 0;
    let mut i = 0;
    while i + n <= src.len() {
        if &src[i..i + n] == needle {
            count += 1;
            i += n;
        } else {
            i += 1;
        }
    }
    count
}

/// The words (runs between spaces) equal to the pattern.
pub fn string_count_words_matching(h: Option<&StzString>, pattern: &[u8]) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    let plen = i32::try_from(pattern.len()).expect("a text past 2^31 bytes");
    if plen < 1 {
        return 0;
    }
    count_i32(src.split(|&b| b == b' ').filter(|w| !w.is_empty() && *w == pattern).count())
}

pub fn string_count_digits(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    count_i32(s.slice().iter().filter(|c| c.is_ascii_digit()).count())
}

pub fn string_count_spaces(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    count_i32(s.slice().iter().filter(|&&c| c == b' ').count())
}

pub fn string_count_letters(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 0)
}

pub fn string_count_punctuation(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 5)
}

pub fn string_count_symbols(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 6)
}

pub fn string_count_marks(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 7)
}

pub fn string_count_controls(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 8)
}

pub fn string_count_arabic(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 10)
}

pub fn string_count_latin(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 11)
}

pub fn string_count_greek(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 12)
}

pub fn string_count_cyrillic(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 13)
}

pub fn string_count_hebrew(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 14)
}

pub fn string_count_arabic_letters(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 18)
}

pub fn string_count_latin_letters(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 19)
}

pub fn string_is_arabic(h: Option<&StzString>) -> i32 {
    all_of(h, |cp| unicode::is_arabic(cp) != 0)
}

pub fn string_is_latin(h: Option<&StzString>) -> i32 {
    all_of(h, |cp| unicode::is_latin(cp) != 0)
}

pub fn string_is_arabic_letters(h: Option<&StzString>) -> i32 {
    all_of(h, |cp| unicode::is_arabic(cp) == 1 && unicode::is_letter(cp) == 1)
}

pub fn string_is_latin_letters(h: Option<&StzString>) -> i32 {
    all_of(h, |cp| unicode::is_latin(cp) == 1 && unicode::is_letter(cp) == 1)
}

pub fn string_only_arabic(h: Option<&StzString>) -> Option<StzString> {
    str_extract_chars_of_type(h, 10)
}

pub fn string_only_latin(h: Option<&StzString>) -> Option<StzString> {
    str_extract_chars_of_type(h, 11)
}

pub fn string_only_arabic_letters(h: Option<&StzString>) -> Option<StzString> {
    str_extract_chars_of_type(h, 18)
}

pub fn string_only_latin_letters(h: Option<&StzString>) -> Option<StzString> {
    str_extract_chars_of_type(h, 19)
}

pub fn string_is_greek(h: Option<&StzString>) -> i32 {
    all_of(h, |cp| unicode::is_greek(cp) != 0)
}

pub fn string_is_cyrillic(h: Option<&StzString>) -> i32 {
    all_of(h, |cp| unicode::is_cyrillic(cp) != 0)
}

pub fn string_is_hebrew(h: Option<&StzString>) -> i32 {
    all_of(h, |cp| unicode::is_hebrew(cp) != 0)
}

pub fn string_has_arabic(h: Option<&StzString>) -> i32 {
    any_of(h, unicode::is_arabic)
}

pub fn string_has_latin(h: Option<&StzString>) -> i32 {
    any_of(h, unicode::is_latin)
}

pub fn string_has_greek(h: Option<&StzString>) -> i32 {
    any_of(h, unicode::is_greek)
}

pub fn string_has_cyrillic(h: Option<&StzString>) -> i32 {
    any_of(h, unicode::is_cyrillic)
}

pub fn string_has_hebrew(h: Option<&StzString>) -> i32 {
    any_of(h, unicode::is_hebrew)
}

pub fn string_count_cjk(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 15)
}

pub fn string_count_devanagari(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 16)
}

pub fn string_count_thai(h: Option<&StzString>) -> i32 {
    str_count_chars_of_type(h, 17)
}

/// Each codepoint seen a second time, once, in the order its second occurrence comes, joined by NUL bytes; None for
/// no string.
pub fn string_duplicated_chars(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    let mut counts: HashMap<i32, u8> = HashMap::new();
    let mut out: Vec<u8> = Vec::new();
    for (i, cp_len, cp) in walk(&bytes) {
        let e = counts.entry(cp).or_insert(0);
        if *e == 0 {
            *e = 1;
        } else if *e == 1 {
            if !out.is_empty() {
                out.push(0);
            }
            out.extend_from_slice(&bytes[i..(i + cp_len).min(bytes.len())]);
            *e = 2;
        }
    }
    Some(StzString::from_vec(out))
}

/// The values string_guard_b.haro expects, checked here against this port before the guard is frozen (they come from
/// the Zig source and hand arithmetic; a test that fails is a question to the Zig source, not to the guard).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::find::*;

    fn st(t: &str) -> StzString {
        StzString::from_vec(t.as_bytes().to_vec())
    }

    fn count(r: Option<StzFindResult>) -> usize {
        r.map_or(0, |r| r.positions.len())
    }

    fn data(r: Option<StzString>) -> Vec<u8> {
        r.map(|s| s.to_vec()).unwrap_or_default()
    }

    #[test]
    fn seam_values() {
        let s1 = st("Hello World 123");
        let h = Some(&s1);
        assert_eq!(string_find_first(h, b"o"), 5);
        assert_eq!(string_find_first_from(h, b"o", 6), 8);
        assert_eq!(string_byte_to_cp(h, 3), 3);
        assert_eq!(string_count_of(h, b"l"), 3);
        assert_eq!(count(string_find_dup_secutive_chars(h, 1)), 1);
        assert_eq!(count(string_find_dup_secutive_sub_string(Some(&st("abab")), b"ab", 1)), 1);
        assert_eq!(string_find_last(h, b"o"), 8);
        assert_eq!(string_find_nth(h, b"l", 3), 10);
        assert_eq!((string_starts_with_digit(h), string_ends_with_letter(h), string_ends_with_digit(h)), (0, 0, 1));
        assert_eq!(data(string_duplicate_substrings_cs(Some(&st("abab")), 1)), b"a\0ab\0b");
        assert_eq!(string_starts_with_any(h, b"x|He"), 1);
        assert_eq!(string_ends_with_any(h, b"12|23"), 1);
        assert_eq!(data(string_between_first_cs(Some(&st("a[b]c")), b"[", b"]", 1)), b"b");
        assert_eq!(string_find_first_cs(h, b"WORLD", 0), 7);
        assert_eq!(string_find_first_from_cs(h, b"O", 6, 0), 8);
        assert_eq!(string_find_last_cs(h, b"L", 0), 10);
        assert_eq!(string_find_nth_cs(h, b"L", 2, 0), 4);
        assert_eq!(string_ends_with_cs(h, b"WORLD 123", 0), 1);
        assert_eq!(data(string_section_cp(h, 1, 5)), b"Hello");
        assert_eq!(string_count_chars_of_type(h, 0), 10);
        assert_eq!(string_char_type_at(h, 1), 3);
        assert_eq!(data(string_extract_chars_of_type(h, 1)), b"123");
        assert_eq!(data(string_unique_chars(Some(&st("hello")))), b"helo");
        assert_eq!(string_count_overlapping(Some(&st("aaaa")), b"aa"), 3);
        assert_eq!(string_char_category_string_at(h, 1), b"Lu");
        assert_eq!(string_char_is_symbol_at(Some(&st("a+b")), 2), 1);
        assert_eq!(string_char_is_mark_at(Some(&st("e\u{301}")), 2), 1);
        assert_eq!(string_char_is_control_at(Some(&st("a\t")), 2), 1);
        assert_eq!(string_count_any_char(h, b"lo"), 5);
        assert_eq!((string_count_runs(Some(&st("aabccc"))), string_longest_run(Some(&st("aabccc")))), (3, 3));
        assert_eq!((string_count_consonants(h), string_count_vowels(h)), (7, 3));
        assert_eq!(string_count_sentences(Some(&st("One. Two! Three?"))), 3);
        assert_eq!((string_digit_sum(h), string_count_upper(h), string_count_lower(h)), (6, 2, 8));
        assert_eq!(string_count_unique_chars(h), 11);
        assert_eq!(string_count_paragraphs(Some(&st("a\n\nb"))), 2);
        assert_eq!(string_count_substring(Some(&st("aaaa")), b"aa"), 2);
        assert_eq!(string_count_words_matching(Some(&st("a b a")), b"a"), 2);
        assert_eq!(string_count_punctuation(Some(&st("a,b.c!"))), 3);
        assert_eq!(string_count_symbols(Some(&st("a+b=c"))), 2);
        assert_eq!(string_count_controls(Some(&st("\ta\n"))), 2);
        assert_eq!(string_count_arabic(Some(&st("abبت"))), 2);
        assert_eq!(string_count_latin(h), 10);
        assert_eq!(string_count_arabic_letters(Some(&st("بت٣"))), 2);
        assert_eq!(data(string_only_arabic_letters(Some(&st("ب٣")))), "ب".as_bytes());
        assert_eq!(string_count_cjk(Some(&st("日本"))), 2);
        assert_eq!((string_count_devanagari(Some(&st("क"))), string_count_thai(Some(&st("ก")))), (1, 1));
        assert_eq!(data(string_duplicated_chars(Some(&st("abcab")))), b"a\0b");
    }

    #[test]
    fn find_and_count_scenes() {
        let s = st("aébéc");
        let h = Some(&s);
        assert_eq!(string_find_first(h, b"b"), 3);
        assert_eq!(string_find_first_from(h, "é".as_bytes(), 3), 4);
        assert_eq!(string_find_first_from(h, "é".as_bytes(), 5), -1);
        assert_eq!(string_find_nth(h, "é".as_bytes(), 2), 4);
        assert_eq!((string_byte_to_cp(h, 4), string_byte_to_cp(h, 3)), (3, -1));
        assert_eq!(string_find_first_cs(h, "É".as_bytes(), 0), 2);
        assert_eq!(string_find_first_cs(h, "É".as_bytes(), 1), -1);
        assert_eq!(string_find_first_from(Some(&st("abcabc")), b"abc", 2), 4);
        assert_eq!(string_find_first_from(Some(&st("abc")), b"a", 0), 1);
        assert_eq!(string_starts_with_cs(Some(&st("ÉCOLE")), "éco".as_bytes(), 0), 1);
        assert_eq!(string_equals_cs(Some(&st("STRASSE")), Some(&st("straße")), 0), 1);
        assert_eq!(string_find_last_cs(Some(&st("aAa")), b"A", 0), 3);
        assert_eq!(data(string_section_cp(h, 2, 4)), "ébé".as_bytes());
        let d = string_find_dup_secutive_chars(Some(&st("aAbb")), 0).unwrap();
        assert_eq!(d.positions, vec![2, 4]);
        let t = string_find_dup_secutive_sub_string(Some(&st("xabab")), b"AB", 0).unwrap();
        assert_eq!(t.positions, vec![4]);
        assert_eq!(string_find_char(h, 233).unwrap().positions, vec![2, 4]);
        assert_eq!(data(string_duplicate_substrings_cs(Some(&st("aA")), 0)), b"A");
        assert_eq!(str_find_cs(Some(&st("éaéa")), b"a", 1).unwrap().positions, vec![2, 4]);
        assert_eq!(string_char_type_at(Some(&st("日")), 1), 0);
        assert_eq!(string_char_category_at(Some(&st("Hello World 123")), 13), 9);
        assert_eq!(string_count_leading_char(Some(&st("ééa")), 233), 2);
        assert_eq!(string_count_trailing_char(Some(&st("aéé")), 233), 2);
        assert_eq!(string_count_any_char(h, "éc".as_bytes()), 3);
        assert_eq!(string_count_sentences(Some(&st("Mr. Smith left. He ran."))), 2);
        assert_eq!(string_count_paragraphs(Some(&st("a\n\n\nb\n\nc"))), 3);
        assert_eq!(string_count_words_matching(Some(&st("ab  ab abc")), b"ab"), 2);
        assert_eq!(string_count_latin(h), 5);
        assert_eq!(data(string_duplicated_chars(Some(&st("aéaé")))), "a\0é".as_bytes());
    }
}
