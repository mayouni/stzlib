//! Part F of STRING-SPLIT-01: the format functions of the string group, ported from `engine/src/string/format.zig` and
//! their bridges in `ring_bridge_string.zig` at stzlib 9f08c4dec, function for function.
//!
//! Units, as format.zig counts them: `rotate`, `repeat_to_length`, `truncate`, `mask`, `abbreviate`, `wrap_at` (until
//! its first wrap, see below) and `substrings_of_n_chars` count CODEPOINTS; `swap_chars` takes CODEPOINT positions
//! counted from 1; `hide` and `chop` count BYTES and `hide` masks with one byte, the first of its mask text read as a
//! C string (NUL for the empty text); `truncate_words` and the word functions split at spaces (`reverse_words` at
//! Unicode spaces). A case argument of 0 compares without case (case-folded); the `*substrings*` and `unique_chars`
//! answers are texts separated by NUL.
//!
//! Differences from the Zig column, each one a fixed table of the Zig answered whole here: `sort_words_cs` sorts every
//! word (Zig reads the first 256 and drops the rest), `unique_words_cs` with case remembers every word (Zig, the first
//! 256), `deduplicate_lines_cs` with case reads every line (Zig stops after 1,024 distinct lines), `reverse_words` keeps
//! every word (Zig, 8,192), `swap_chars` keeps every codepoint (Zig, 32,768). `substrings_count` answers n(n+1)/2 up to
//! i32's range where Zig's 32-bit product overflows from n = 46,341 and stops the host; `scan_int`, `to_ordinal` and
//! `run_length_decode` refuse a number past their integer where Zig's overflow stops the host, and `repeat_char`
//! refuses a codepoint past 2^21 (Zig's cast to u21). On a text that is not UTF-8, `reverse`, `all_substrings_cs` and
//! `substrings_of_n_chars` answer from the codepoints as cut where Zig reads past its offset table, and
//! `deduplicate_lines_cs` and `unique_words_cs` without case compare such a line or word as bytes where Zig frees a
//! slice it does not own.

use std::collections::HashSet;

use crate::core::{StzString, room, write_repeated, casefold_alloc, ci_match, decode_codepoint, str_from, str_new, to_internal, utf8_codepoint_count, utf8_decode, utf8_seq_len, INDEX_BASE};
use crate::unicode;

// ---- walks -------------------------------------------------------------------------------------------------------------

/// The codepoints as cut by their lead bytes, (offset, length) each, stopping at a byte that leads nothing or a
/// codepoint cut by the end.
fn cuts(buf: &[u8]) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut off = 0;
    while off < buf.len() {
        let Some(l) = utf8_seq_len(buf[off]) else { break };
        if off + l > buf.len() {
            break;
        }
        v.push((off, l));
        off += l;
    }
    v
}

/// The codepoints a validated walk decodes, (offset, length, codepoint) each, stopping where `cuts` stops or at a
/// sequence that does not decode.
fn decoded(buf: &[u8]) -> Vec<(usize, usize, u32)> {
    let mut v = Vec::new();
    for (off, l) in cuts(buf) {
        let Some(cp) = utf8_decode(&buf[off..off + l]) else { break };
        v.push((off, l, cp));
    }
    v
}

/// The codepoints as cut by their lead bytes, one byte for a byte that leads nothing, the last cut to the end.
fn loose_cuts(buf: &[u8]) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < buf.len() {
        let l = utf8_seq_len(buf[i]).unwrap_or(1);
        v.push((i, (i + l).min(buf.len())));
        i += l;
    }
    v
}

fn cp_i32(cp: u32) -> i32 {
    i32::try_from(cp).expect("a codepoint below 2^31")
}

fn own(v: Vec<u8>) -> Option<StzString> {
    Some(StzString::from_vec(v))
}

fn copy_of(s: &StzString) -> Option<StzString> {
    own(s.to_vec())
}

fn width(n: i32) -> Option<usize> {
    if n > 0 { usize::try_from(n).ok() } else { None }
}

// ---- structural transforms ---------------------------------------------------------------------------------------------

/// The codepoints in reverse order; the empty string for no string.
pub fn string_reverse(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    if src.is_empty() {
        return str_new();
    }
    let mut out = Vec::with_capacity(src.len());
    for &(a, b) in loose_cuts(&src).iter().rev() {
        out.extend_from_slice(&src[a..b]);
    }
    own(out)
}

/// The string `count` times; the empty string below 1 or for no string.
pub fn string_repeat(h: Option<&StzString>, count: i32) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    let Some(n) = width(count) else { return str_new() };
    if src.is_empty() {
        return str_new();
    }
    let mut out = room(src.len().checked_mul(n));
    write_repeated(&mut out, &src, n);
    own(out)
}

/// The two strings one after the other, no string read as the empty one.
pub fn string_concat(h1: Option<&StzString>, h2: Option<&StzString>) -> Option<StzString> {
    let mut out = Vec::new();
    if let Some(a) = h1 {
        out.extend_from_slice(&a.slice());
    }
    if let Some(b) = h2 {
        out.extend_from_slice(&b.slice());
    }
    own(out)
}

pub fn string_copy(h: Option<&StzString>) -> Option<StzString> {
    copy_of(h?)
}

fn sort_chars(h: Option<&StzString>, descending: bool) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    let mut cps: Vec<u32> = decoded(&buf).into_iter().map(|(_, _, cp)| cp).collect();
    cps.sort_unstable();
    if descending {
        cps.reverse();
    }
    let mut out = Vec::with_capacity(buf.len());
    for cp in cps {
        if let Some(c) = char::from_u32(cp) {
            let mut enc = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut enc).as_bytes());
        }
    }
    own(out)
}

pub fn string_sort_chars_asc(h: Option<&StzString>) -> Option<StzString> {
    sort_chars(h, false)
}

pub fn string_sort_chars_desc(h: Option<&StzString>) -> Option<StzString> {
    sort_chars(h, true)
}

/// The codepoint `cp` `count` times; None for a value that is no codepoint.
pub fn string_repeat_char(cp: u32, count: i32) -> Option<StzString> {
    let Some(n) = width(count) else { return str_new() };
    // Zig's @intCast to u21 stops the host for a value past 2^21; here it is refused
    assert!(cp < (1 << 21), "a codepoint past 2^21");
    let c = char::from_u32(cp)?;
    let mut enc = [0u8; 4];
    let unit = c.encode_utf8(&mut enc).as_bytes();
    let mut out = room(unit.len().checked_mul(n));
    write_repeated(&mut out, unit, n);
    own(out)
}

/// The codepoints rotated `n` places to the left (to the right below 0).
pub fn string_rotate(h: Option<&StzString>, n: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_from(&src);
    }
    let c = cuts(&src);
    if c.is_empty() {
        return str_from(&src);
    }
    let cpi = i64::try_from(c.len()).expect("a count past i64");
    let mut rot = i64::from(n) % cpi;
    if rot < 0 {
        rot += cpi;
    }
    if rot == 0 {
        return str_from(&src);
    }
    let k = usize::try_from(rot).expect("non-negative");
    let off = c.get(k).map_or(src.len(), |&(o, _)| o);
    own([&src[off..], &src[..off]].concat())
}

/// The string repeated until it counts `target` codepoints, the last copy cut.
pub fn string_repeat_to_length(h: Option<&StzString>, target: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let Some(target) = width(target) else { return str_new() };
    if src.is_empty() {
        return str_new();
    }
    let c = cuts(&src);
    if c.is_empty() {
        return str_new();
    }
    let mut out = room(target.div_ceil(c.len()).checked_mul(src.len()));
    let mut written = 0;
    while written < target {
        let remaining = target - written;
        if remaining >= c.len() {
            out.extend_from_slice(&src);
            written += c.len();
        } else {
            let poff = c.get(remaining).map_or(src.len(), |&(o, _)| o);
            out.extend_from_slice(&src[..poff]);
            written += remaining;
        }
    }
    own(out)
}

/// The codepoints at `pos1` and `pos2` (counted from 1) swapped; the text as it is when either is outside it.
pub fn string_swap_chars(h: Option<&StzString>, pos1: i32, pos2: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() || i64::from(pos1) < INDEX_BASE || i64::from(pos2) < INDEX_BASE || pos1 == pos2 {
        return str_from(&src);
    }
    let p1 = to_internal(i64::from(pos1));
    let p2 = to_internal(i64::from(pos2));
    let c = cuts(&src);
    if p1 >= c.len() || p2 >= c.len() {
        return str_from(&src);
    }
    let mut out = Vec::with_capacity(src.len());
    for idx in 0..c.len() {
        let actual = if idx == p1 {
            p2
        } else if idx == p2 {
            p1
        } else {
            idx
        };
        let (o, l) = c[actual];
        out.extend_from_slice(&src[o..o + l]);
    }
    own(out)
}

/// The string, then its codepoints in reverse order.
pub fn string_mirror(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out = src.to_vec();
    let mut off = src.len();
    while off > 0 {
        off -= 1;
        while off > 0 && src[off] & 0xC0 == 0x80 {
            off -= 1;
        }
        let Some(l) = utf8_seq_len(src[off]) else { break };
        // a lead byte announcing more bytes than remain: Zig slices past the end and stops; here it is refused
        out.extend_from_slice(&src[off..off + l]);
        if off == 0 {
            break;
        }
    }
    own(out)
}

/// Each codepoint `n` times.
pub fn string_repeat_each_char(h: Option<&StzString>, n: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let Some(count) = width(n) else { return str_new() };
    let c = cuts(&src);
    let bytes: usize = c.iter().map(|&(_, l)| l).sum();
    let mut out = room(bytes.checked_mul(count));
    for (o, l) in c {
        write_repeated(&mut out, &src[o..o + l], count);
    }
    own(out)
}

// ---- formatting and presentation ---------------------------------------------------------------------------------------

/// The codepoints separated by one space.
pub fn string_spacify(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    let pieces: Vec<&[u8]> = cuts(&buf).into_iter().map(|(o, l)| &buf[o..o + l]).collect();
    own(pieces.join(&b' '))
}

/// The byte length of each codepoint, one digit each, separated by one space.
pub fn string_bytes_per_char(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    let digits: Vec<[u8; 1]> =
        cuts(&buf).into_iter().map(|(_, l)| [b'0' + u8::try_from(l).expect("a length of 1 to 4")]).collect();
    own(digits.join(&b' '))
}

/// "char:count" lines, a line feed after each, in the order the codepoints first appear.
pub fn string_char_frequency(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    if buf.is_empty() {
        return str_new();
    }
    let mut cps: Vec<u32> = Vec::new();
    let mut counts: Vec<usize> = Vec::new();
    for (_, _, cp) in decoded(&buf) {
        match cps.iter().position(|&e| e == cp) {
            Some(i) => counts[i] += 1,
            None => {
                cps.push(cp);
                counts.push(1);
            }
        }
    }
    let mut out = Vec::new();
    for (cp, n) in cps.iter().zip(&counts) {
        let Some(c) = char::from_u32(*cp) else { continue };
        let mut enc = [0u8; 4];
        out.extend_from_slice(c.encode_utf8(&mut enc).as_bytes());
        out.push(b':');
        out.extend_from_slice(n.to_string().as_bytes());
        out.push(b'\n');
    }
    own(out)
}

/// The first `max_cp` codepoints and the ellipsis when the string holds more; the string itself when it fits.
pub fn string_truncate(h: Option<&StzString>, max_cp: i32, ell: &[u8]) -> Option<StzString> {
    let s = h?;
    let Some(max) = width(max_cp) else { return str_new() };
    let buf = s.slice();
    let mut cp_count = 0;
    let mut off = 0;
    let mut cut_off = 0;
    while off < buf.len() {
        if cp_count == max {
            cut_off = off;
            break;
        }
        let Some(l) = utf8_seq_len(buf[off]) else { break };
        if off + l > buf.len() {
            break;
        }
        off += l;
        cp_count += 1;
    }
    if cp_count <= max && off >= buf.len() {
        return copy_of(s);
    }
    if cut_off == 0 {
        cut_off = off;
    }
    own([&buf[..cut_off], ell].concat())
}

/// A line feed in place of the last space once a line reaches `width` codepoints. After a wrap the line goes on
/// counting from the BYTES that follow that space, as Zig counts it.
pub fn string_wrap_at(h: Option<&StzString>, width_cp: i32) -> Option<StzString> {
    let s = h?;
    let Some(w) = width(width_cp) else { return copy_of(s) };
    let buf = s.slice();
    let mut out: Vec<u8> = Vec::new();
    let mut line_cp = 0;
    let mut last_space: Option<usize> = None;
    for (o, l, cp) in decoded(&buf) {
        if cp == u32::from(b'\n') {
            out.push(b'\n');
            line_cp = 0;
            last_space = None;
            continue;
        }
        if cp == u32::from(b' ') {
            last_space = Some(out.len());
        }
        out.extend_from_slice(&buf[o..o + l]);
        line_cp += 1;
        if line_cp >= w {
            if let Some(p) = last_space {
                out[p] = b'\n';
                line_cp = out.len() - p - 1;
                last_space = None;
            }
        }
    }
    own(out)
}

pub fn string_ensure_prefix_cs(h: Option<&StzString>, pfx: &[u8], case: i32) -> Option<StzString> {
    let s = h?;
    if pfx.is_empty() {
        return copy_of(s);
    }
    let buf = s.slice();
    let has = if case == 0 { buf.len() >= pfx.len() && ci_match(&buf[..pfx.len()], pfx) } else { buf.starts_with(pfx) };
    if has { copy_of(s) } else { own([pfx, &buf[..]].concat()) }
}

pub fn string_ensure_prefix(h: Option<&StzString>, pfx: &[u8]) -> Option<StzString> {
    string_ensure_prefix_cs(h, pfx, 1)
}

pub fn string_ensure_suffix_cs(h: Option<&StzString>, sfx: &[u8], case: i32) -> Option<StzString> {
    let s = h?;
    if sfx.is_empty() {
        return copy_of(s);
    }
    let buf = s.slice();
    let has = if case == 0 {
        buf.len() >= sfx.len() && ci_match(&buf[buf.len() - sfx.len()..], sfx)
    } else {
        buf.ends_with(sfx)
    };
    if has { copy_of(s) } else { own([&buf[..], sfx].concat()) }
}

pub fn string_ensure_suffix(h: Option<&StzString>, sfx: &[u8]) -> Option<StzString> {
    string_ensure_suffix_cs(h, sfx, 1)
}

/// The codepoints for which `keep` holds; the empty string for no string.
fn only(h: Option<&StzString>, keep: fn(i32) -> i32) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    let mut out = Vec::new();
    for (o, l, cp) in decoded(&src) {
        if keep(cp_i32(cp)) != 0 {
            out.extend_from_slice(&src[o..o + l]);
        }
    }
    own(out)
}

pub fn string_only_letters(h: Option<&StzString>) -> Option<StzString> {
    only(h, unicode::is_letter)
}

pub fn string_only_digits(h: Option<&StzString>) -> Option<StzString> {
    only(h, unicode::is_digit)
}

pub fn string_only_punctuation(h: Option<&StzString>) -> Option<StzString> {
    only(h, unicode::is_punctuation)
}

pub fn string_only_symbols(h: Option<&StzString>) -> Option<StzString> {
    only(h, unicode::is_symbol)
}

pub fn string_only_spaces(h: Option<&StzString>) -> Option<StzString> {
    only(h, unicode::is_space)
}

pub fn string_only_marks(h: Option<&StzString>) -> Option<StzString> {
    only(h, unicode::is_mark)
}

pub fn string_only_controls(h: Option<&StzString>) -> Option<StzString> {
    only(h, unicode::is_control)
}

/// The separator between each two codepoints.
pub fn string_interleave(h: Option<&StzString>, sep: &[u8]) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    if src.is_empty() {
        return str_new();
    }
    if sep.is_empty() {
        return str_from(&src);
    }
    let pieces: Vec<&[u8]> = cuts(&src).into_iter().map(|(o, l)| &src[o..o + l]).collect();
    own(pieces.join(sep))
}

pub fn string_surround(h: Option<&StzString>, prefix: &[u8], suffix: &[u8]) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    own([prefix, &s.slice()[..], suffix].concat())
}

/// Every codepoint but the first and the last `keep` replaced by the mask text.
pub fn string_mask(h: Option<&StzString>, mask: &[u8], keep: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() || mask.is_empty() {
        return str_from(&src);
    }
    let keep_n = usize::try_from(keep).unwrap_or(0);
    let c = cuts(&src);
    if c.len() <= keep_n * 2 {
        return str_from(&src);
    }
    let mut out = Vec::new();
    for (idx, &(o, l)) in c.iter().enumerate() {
        if idx < keep_n || idx >= c.len() - keep_n {
            out.extend_from_slice(&src[o..o + l]);
        } else {
            out.extend_from_slice(mask);
        }
    }
    own(out)
}

/// The ASCII vowels only.
pub fn string_only_vowels(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_from(&src);
    }
    let mut out = Vec::new();
    for (o, l) in cuts(&src) {
        if l == 1 && matches!(src[o], b'a' | b'e' | b'i' | b'o' | b'u' | b'A' | b'E' | b'I' | b'O' | b'U') {
            out.push(src[o]);
        }
    }
    own(out)
}

/// ASCII letters lowered and digits kept; a run of spaces, tabs, hyphens and underscores one hyphen, none first or
/// last; everything else dropped.
pub fn string_slug(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_from(&src);
    }
    let mut out = Vec::new();
    let mut prev_hyphen = true;
    for (o, l) in cuts(&src) {
        if l != 1 {
            continue;
        }
        let c = src[o];
        if c.is_ascii_uppercase() {
            out.push(c + 32);
            prev_hyphen = false;
        } else if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
            prev_hyphen = false;
        } else if matches!(c, b' ' | b'_' | b'-' | b'\t') && !prev_hyphen {
            out.push(b'-');
            prev_hyphen = true;
        }
    }
    if out.last() == Some(&b'-') {
        out.pop();
    }
    own(out)
}

/// A space before an ASCII capital that follows a small letter, or that ends a run of capitals before a small letter.
pub fn string_camel_to_words(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_from(&src);
    }
    let mut out = Vec::with_capacity(src.len());
    for i in 0..src.len() {
        let c = src[i];
        if i > 0 && c.is_ascii_uppercase() {
            let prev = src[i - 1];
            if prev.is_ascii_lowercase()
                || (prev.is_ascii_uppercase() && i + 1 < src.len() && src[i + 1].is_ascii_lowercase())
            {
                out.push(b' ');
            }
        }
        out.push(c);
    }
    own(out)
}

/// The first codepoint of each word, words split at spaces, tabs, line feeds and carriage returns.
pub fn string_initials(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_from(&src);
    }
    let mut out = Vec::new();
    let mut in_word = false;
    for (o, l) in cuts(&src) {
        if l == 1 && matches!(src[o], b' ' | b'\t' | b'\n' | b'\r') {
            in_word = false;
        } else if !in_word {
            out.extend_from_slice(&src[o..o + l]);
            in_word = true;
        }
    }
    own(out)
}

const SMALL_WORDS: [&[u8]; 13] = [b"the", b"a", b"an", b"of", b"in", b"on", b"at", b"to", b"for", b"and", b"but", b"or", b"is"];

fn is_small_word(word: &[u8]) -> bool {
    if word.len() > 16 {
        return false;
    }
    let lower = word.to_ascii_lowercase();
    SMALL_WORDS.iter().any(|&w| w == lower.as_slice())
}

/// Each word with an ASCII small first letter capitalized, except the small words after the first.
pub fn string_title_smart(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_from(&src);
    }
    let mut out = Vec::with_capacity(src.len());
    let mut off = 0;
    let mut first_word = true;
    while off < src.len() {
        while off < src.len() && (src[off] == b' ' || src[off] == b'\t') {
            out.push(src[off]);
            off += 1;
        }
        if off >= src.len() {
            break;
        }
        let start = off;
        while off < src.len() && src[off] != b' ' && src[off] != b'\t' {
            off += 1;
        }
        let word = &src[start..off];
        if (first_word || !is_small_word(word)) && word[0].is_ascii_lowercase() {
            out.push(word[0] - 32);
            out.extend_from_slice(&word[1..]);
        } else {
            out.extend_from_slice(word);
        }
        first_word = false;
    }
    own(out)
}

/// The most frequent BYTE, as a one-byte string; the first in byte order on a tie.
pub fn string_char_frequency_top(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_new();
    }
    let mut freq = [0u32; 256];
    for &c in src.iter() {
        freq[usize::from(c)] += 1;
    }
    let mut max_idx = 0u8;
    let mut max_count = 0;
    for (b, &f) in (0u8..=255).zip(freq.iter()) {
        if f > max_count {
            max_count = f;
            max_idx = b;
        }
    }
    own(vec![max_idx])
}

pub fn string_wrap_with(h: Option<&StzString>, u8: &[u8], u82: &[u8]) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    // the bridge passes each length as a c_int
    let _ = (i32::try_from(u8.len()).expect("a text past 2^31 bytes"), i32::try_from(u82.len()).expect("a text past 2^31 bytes"));
    own([u8, &src[..], u82].concat())
}

/// At most `max_len` codepoints: past it, the first `max_len - 3` and "..." (just "..." below 3).
pub fn string_abbreviate(h: Option<&StzString>, max_len: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let Ok(limit) = usize::try_from(max_len) else { return str_new() };
    if utf8_codepoint_count(&src) <= limit {
        return own(src.to_vec());
    }
    let text_len = limit.saturating_sub(3);
    let c = cuts(&src);
    let off = if text_len < c.len() {
        c[text_len].0
    } else {
        c.last().map_or(0, |&(o, l)| o + l)
    };
    own([&src[..off], b"..."].concat())
}

/// Everything between a < and the next > dropped, the brackets with it.
pub fn string_strip_tags(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out = Vec::with_capacity(src.len());
    let mut in_tag = false;
    for &c in src.iter() {
        if c == b'<' {
            in_tag = true;
        } else if c == b'>' {
            in_tag = false;
        } else if !in_tag {
            out.push(c);
        }
    }
    own(out)
}

/// As `slug`, byte by byte, a leading hyphen kept.
pub fn string_to_slug(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out = Vec::with_capacity(src.len());
    let mut prev_was_dash = false;
    for &c in src.iter() {
        if c.is_ascii_uppercase() {
            out.push(c + 32);
            prev_was_dash = false;
        } else if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
            prev_was_dash = false;
        } else if matches!(c, b' ' | b'_' | b'-' | b'\t') && !prev_was_dash {
            out.push(b'-');
            prev_was_dash = true;
        }
    }
    if out.last() == Some(&b'-') {
        out.pop();
    }
    own(out)
}

/// The key a case-insensitive comparison reads: the case fold, the bytes themselves where there is none.
fn fold_key(t: &[u8]) -> Vec<u8> {
    casefold_alloc(t).unwrap_or_else(|| t.to_vec())
}

/// Each line seen before dropped (case 0: compared case-folded), the others joined by line feeds.
pub fn string_deduplicate_lines_cs(h: Option<&StzString>, case: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let mut kept: Vec<&[u8]> = Vec::new();
    for line in src.split(|&b| b == b'\n') {
        let key = if case == 0 { fold_key(line) } else { line.to_vec() };
        if seen.insert(key) {
            kept.push(line);
        }
    }
    own(kept.join(&b'\n'))
}

pub fn string_deduplicate_lines(h: Option<&StzString>) -> Option<StzString> {
    string_deduplicate_lines_cs(h, 1)
}

/// "N: " before each line, counted from 1.
pub fn string_number_lines(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out = Vec::new();
    for (i, line) in src.split(|&b| b == b'\n').enumerate() {
        if i > 0 {
            out.push(b'\n');
        }
        out.extend_from_slice((i + 1).to_string().as_bytes());
        out.extend_from_slice(b": ");
        out.extend_from_slice(line);
    }
    own(out)
}

/// The first byte of the mask text read as a C string: NUL for the empty text.
fn c_first_byte(t: &[u8]) -> u8 {
    t.first().copied().unwrap_or(0)
}

/// Every BYTE but the first `kf` and the last `kl` replaced by the mask byte.
pub fn string_hide(h: Option<&StzString>, u8: &[u8], kf: i32, kl: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let kf = usize::try_from(kf).unwrap_or(0);
    let kl = usize::try_from(kl).unwrap_or(0);
    if kf + kl >= src.len() {
        return own(src.to_vec());
    }
    let mask = vec![c_first_byte(u8); src.len() - kl - kf];
    own([&src[..kf], &mask[..], &src[src.len() - kl..]].concat())
}

/// The string without its last BYTE.
pub fn string_chop(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    own(src[..src.len().saturating_sub(1)].to_vec())
}

/// The first run of digits as an integer, negative after a leading minus; 0 when there is none.
pub fn string_scan_int(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    scan_int(&s.slice())
}

fn scan_int(src: &[u8]) -> i32 {
    let mut val: i32 = 0;
    let mut neg = false;
    let mut started = false;
    for &c in src {
        if !started && c == b'-' {
            neg = true;
            started = true;
        } else if c.is_ascii_digit() {
            // Zig's c_int arithmetic stops the host past i32; here it is refused
            val = val.checked_mul(10).and_then(|v| v.checked_add(i32::from(c - b'0'))).expect("a number past i32");
            started = true;
        } else if started {
            break;
        }
    }
    if neg { -val } else { val }
}

/// The leading number (spaces skipped, a sign, digits with one point, an exponent) as a double; 0 when there is none.
pub fn string_to_number(h: Option<&StzString>) -> f64 {
    let Some(s) = h else { return 0.0 };
    let src = s.slice();
    let mut i = 0;
    while i < src.len() && matches!(src[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    let start = i;
    if i < src.len() && (src[i] == b'-' || src[i] == b'+') {
        i += 1;
    }
    let mut seen_digit = false;
    let mut seen_dot = false;
    while i < src.len() {
        let c = src[i];
        if c.is_ascii_digit() {
            seen_digit = true;
        } else if c == b'.' && !seen_dot {
            seen_dot = true;
        } else {
            break;
        }
        i += 1;
    }
    if seen_digit && i < src.len() && (src[i] == b'e' || src[i] == b'E') {
        let mut j = i + 1;
        if j < src.len() && (src[j] == b'-' || src[j] == b'+') {
            j += 1;
        }
        let mut exp_digit = false;
        while j < src.len() && src[j].is_ascii_digit() {
            exp_digit = true;
            j += 1;
        }
        if exp_digit {
            i = j;
        }
    }
    if !seen_digit {
        return 0.0;
    }
    std::str::from_utf8(&src[start..i]).ok().and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0)
}

/// The string and the English ordinal suffix of its first integer.
pub fn string_to_ordinal(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let num = scan_int(&src);
    let abs_num = num.unsigned_abs();
    let suffix: &[u8] = if (11..=13).contains(&(abs_num % 100)) {
        b"th"
    } else {
        match abs_num % 10 {
            1 => b"st",
            2 => b"nd",
            3 => b"rd",
            _ => b"th",
        }
    };
    own([&src[..], suffix].concat())
}

// ---- words -------------------------------------------------------------------------------------------------------------

/// The words (runs between Unicode spaces) in reverse order, joined by one space.
pub fn string_reverse_words(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_from(&src);
    }
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut in_word = false;
    let mut word_start = 0;
    let mut off = 0;
    for (o, l) in cuts(&src) {
        let is_space = unicode::is_space(decode_codepoint(&src, o, l)) != 0;
        if !is_space && !in_word {
            word_start = o;
            in_word = true;
        } else if is_space && in_word {
            words.push((word_start, o));
            in_word = false;
        }
        off = o + l;
    }
    if in_word {
        words.push((word_start, off));
    }
    if words.is_empty() {
        return str_from(&src);
    }
    let pieces: Vec<&[u8]> = words.iter().rev().map(|&(a, b)| &src[a..b]).collect();
    own(pieces.join(&b' '))
}

/// The runs between spaces.
fn space_words(src: &[u8]) -> Vec<&[u8]> {
    src.split(|&b| b == b' ').filter(|w| !w.is_empty()).collect()
}

/// The words sorted (case 0: by their case fold), stable, joined by one space.
pub fn string_sort_words_cs(h: Option<&StzString>, case: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut words = space_words(&src);
    if case == 0 {
        let mut keyed: Vec<(Vec<u8>, &[u8])> = words.iter().map(|&w| (fold_key(w), w)).collect();
        keyed.sort_by(|a, b| a.0.cmp(&b.0));
        words = keyed.into_iter().map(|(_, w)| w).collect();
    } else {
        words.sort();
    }
    own(words.join(&b' '))
}

pub fn string_sort_words(h: Option<&StzString>) -> Option<StzString> {
    string_sort_words_cs(h, 1)
}

/// Each word seen before dropped (case 0: compared case-folded), the others joined by one space.
pub fn string_unique_words_cs(h: Option<&StzString>, case: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let mut kept: Vec<&[u8]> = Vec::new();
    for w in space_words(&src) {
        let key = if case == 0 { fold_key(w) } else { w.to_vec() };
        if seen.insert(key) {
            kept.push(w);
        }
    }
    own(kept.join(&b' '))
}

pub fn string_unique_words(h: Option<&StzString>) -> Option<StzString> {
    string_unique_words_cs(h, 1)
}

/// Each run of one BYTE as its length and the byte: aaabbc is 3a2b1c.
pub fn string_run_length_encode(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out = Vec::new();
    let mut i = 0;
    while i < src.len() {
        let ch = src[i];
        let mut count = 1;
        while i + count < src.len() && src[i + count] == ch {
            count += 1;
        }
        out.extend_from_slice(count.to_string().as_bytes());
        out.push(ch);
        i += count;
    }
    own(out)
}

/// The inverse of run_length_encode: a missing or zero count is 1; a count with no byte after it ends the text.
pub fn string_run_length_decode(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out = Vec::new();
    let mut i = 0;
    while i < src.len() {
        let mut count: usize = 0;
        while i < src.len() && src[i].is_ascii_digit() {
            // Zig's usize arithmetic stops the host past its range; here it is refused
            count = count.checked_mul(10).and_then(|c| c.checked_add(usize::from(src[i] - b'0'))).expect("a count past usize");
            i += 1;
        }
        if count == 0 {
            count = 1;
        }
        if i >= src.len() {
            break;
        }
        let ch = src[i];
        i += 1;
        out.extend(std::iter::repeat_n(ch, count));
    }
    own(out)
}

/// The text from its first word to the end of word `n`, the spacing between them kept.
pub fn string_truncate_words(h: Option<&StzString>, n: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let Some(max) = width(n) else { return str_new() };
    let mut word_count = 0;
    let mut pos = 0;
    let mut last_end = 0;
    while pos < src.len() {
        while pos < src.len() && src[pos] == b' ' {
            pos += 1;
        }
        if pos >= src.len() {
            break;
        }
        while pos < src.len() && src[pos] != b' ' {
            pos += 1;
        }
        word_count += 1;
        last_end = pos;
        if word_count >= max {
            break;
        }
    }
    if last_end == 0 {
        return str_new();
    }
    let start = src.iter().take_while(|&&c| c == b' ').count();
    own(src[start..last_end].to_vec())
}

/// Each run between spaces with its BYTES reversed, the spaces kept.
pub fn string_reverse_each_word(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out = Vec::with_capacity(src.len());
    let mut pos = 0;
    while pos < src.len() {
        if src[pos] == b' ' {
            out.push(b' ');
            pos += 1;
        } else {
            let start = pos;
            while pos < src.len() && src[pos] != b' ' {
                pos += 1;
            }
            out.extend(src[start..pos].iter().rev());
        }
    }
    own(out)
}

// ---- substrings --------------------------------------------------------------------------------------------------------

/// The start of every codepoint and the end of the text: `count + 1` offsets, the codepoints cut by their lead bytes
/// (a byte that leads nothing is one).
fn cp_offsets(src: &[u8], count: usize) -> Vec<usize> {
    let mut v = Vec::with_capacity(count + 1);
    let mut i = 0;
    while i < src.len() && v.len() < count {
        v.push(i);
        i += utf8_seq_len(src[i]).unwrap_or(1);
    }
    v.resize(count, src.len());
    v.push(src.len());
    v
}

/// Every substring, by codepoints, from each start in order and each end in order, separated by NUL; case 0 keeps
/// each distinct substring once.
pub fn string_all_substrings_cs(h: Option<&StzString>, case: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_new();
    }
    let n = utf8_codepoint_count(&src);
    let offs = cp_offsets(&src, n);
    let mut seen: HashSet<&[u8]> = HashSet::new();
    let mut out = Vec::new();
    let mut first = true;
    for i in 0..n {
        for j in i + 1..=n {
            let sub = &src[offs[i].min(offs[j])..offs[j]];
            if case == 0 && !seen.insert(sub) {
                continue;
            }
            if !first {
                out.push(0);
            }
            out.extend_from_slice(sub);
            first = false;
        }
    }
    own(out)
}

/// Each distinct codepoint once, separated by NUL; case 0 lowers a capital before comparing and answers it lowered.
pub fn string_unique_chars_cs(h: Option<&StzString>, case: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_new();
    }
    let mut seen: HashSet<i32> = HashSet::new();
    let mut out = Vec::new();
    let mut first = true;
    let mut i = 0;
    while i < src.len() {
        let Some(l) = utf8_seq_len(src[i]) else {
            i += 1;
            continue;
        };
        if i + l > src.len() {
            break;
        }
        let cp = decode_codepoint(&src, i, l);
        let key = if case == 0 && unicode::is_upper(cp) == 1 { unicode::to_lower(cp) } else { cp };
        if seen.insert(key) {
            if !first {
                out.push(0);
            }
            if case == 0 {
                let Some(c) = u32::try_from(key).ok().and_then(char::from_u32) else {
                    i += l;
                    continue;
                };
                let mut enc = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut enc).as_bytes());
            } else {
                out.extend_from_slice(&src[i..i + l]);
            }
            first = false;
        }
        i += l;
    }
    own(out)
}

/// n(n + 1) / 2 for a string of n codepoints.
pub fn string_substrings_count(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let n = i64::try_from(utf8_codepoint_count(&s.slice())).expect("a count past i64");
    i32::try_from(n * (n + 1) / 2).expect("a count of substrings past i32")
}

/// Every substring of exactly `n` codepoints, in order, separated by NUL; checked as UTF-8.
pub fn string_substrings_of_n_chars(h: Option<&StzString>, n: i32) -> Option<StzString> {
    let Some(s) = h else { return str_from(b"") };
    let src = s.slice();
    let Some(wanted) = width(n) else { return str_from(b"") };
    if src.is_empty() {
        return str_from(b"");
    }
    let cp_count = utf8_codepoint_count(&src);
    if wanted > cp_count {
        return str_from(b"");
    }
    let mut offs = Vec::with_capacity(cp_count + 1);
    let mut byte_pos = 0;
    while byte_pos < src.len() {
        offs.push(byte_pos);
        let b = src[byte_pos];
        byte_pos += if b < 0x80 {
            1
        } else if b < 0xE0 {
            2
        } else if b < 0xF0 {
            3
        } else {
            4
        };
    }
    offs.push(byte_pos.min(src.len()));
    let windows = (offs.len() - 1).min(cp_count);
    if wanted > windows {
        return str_from(b"");
    }
    let mut out = Vec::new();
    for i in 0..=windows - wanted {
        if i > 0 {
            out.push(0);
        }
        let end = offs[i + wanted].min(src.len());
        out.extend_from_slice(&src[offs[i]..end]);
    }
    str_from(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str) -> StzString {
        StzString::from_vec(t.as_bytes().to_vec())
    }

    fn text(r: Option<StzString>) -> String {
        String::from_utf8(r.expect("an answer").to_vec()).expect("UTF-8")
    }

    // the cases of format.zig's own tests
    #[test]
    fn format_zig_cases() {
        assert_eq!(text(string_substrings_of_n_chars(Some(&s("Hello")), 2)), "He\0el\0ll\0lo");
        assert_eq!(text(string_reverse(Some(&s("hello")))), "olleh");
        assert_eq!(text(string_repeat(Some(&s("ab")), 3)), "ababab");
        assert_eq!(text(string_concat(Some(&s("Hello")), Some(&s(" World")))), "Hello World");
        assert_eq!(text(string_slug(Some(&s("Hello World! Test")))), "hello-world-test");
        assert_eq!(text(string_sort_words(Some(&s("banana apple cherry")))), "apple banana cherry");
        assert_eq!(text(string_run_length_encode(Some(&s("aaabbc")))), "3a2b1c");
        assert_eq!(string_substrings_count(Some(&s("abc"))), 6);
        assert_eq!(text(string_all_substrings_cs(Some(&s("abc")), 1)), "a\0ab\0abc\0b\0bc\0c");
        assert_eq!(text(string_all_substrings_cs(Some(&s("aba")), 0)), "a\0ab\0aba\0b\0ba");
        assert_eq!(text(string_unique_chars_cs(Some(&s("AaBbCc")), 0)), "a\0b\0c");
        assert_eq!(text(string_unique_chars_cs(Some(&s("AaBbCc")), 1)), "A\0a\0B\0b\0C\0c");
        assert_eq!(text(string_only_punctuation(Some(&s("Hello, world! 42.")))), ",!.");
        assert_eq!(text(string_only_symbols(Some(&s("a+b=c $5")))), "+=$");
        assert_eq!(text(string_only_spaces(Some(&s("a b\tc")))), " \t");
        assert_eq!(text(string_only_marks(Some(&s("Hello")))), "");
        assert_eq!(text(string_only_controls(Some(&s("A\u{1}B\u{2}C")))), "\u{1}\u{2}");
        assert_eq!(text(string_sort_words_cs(Some(&s("Banana apple Cherry")), 0)), "apple Banana Cherry");
        assert_eq!(text(string_unique_words_cs(Some(&s("Hello hello HELLO world")), 0)), "Hello world");
        assert_eq!(text(string_deduplicate_lines_cs(Some(&s("Hello\nhello\nWorld\nworld")), 0)), "Hello\nWorld");
        assert_eq!(text(string_ensure_prefix_cs(Some(&s("Hello World")), b"hello", 0)), "Hello World");
    }

    #[test]
    fn numbers_words_and_widths() {
        assert_eq!(text(string_truncate(Some(&s("abcd")), 3, b"...")), "abc...");
        assert_eq!(text(string_truncate(Some(&s("abc")), 3, b"...")), "abc");
        assert_eq!(text(string_wrap_at(Some(&s("aa bb cc")), 4)), "aa\nbb\ncc");
        assert_eq!(text(string_rotate(Some(&s("abcde")), -1)), "eabcd");
        assert_eq!(text(string_repeat_to_length(Some(&s("ab")), 5)), "ababa");
        assert_eq!(text(string_swap_chars(Some(&s("abc")), 1, 3)), "cba");
        assert_eq!(text(string_mirror(Some(&s("ab")))), "abba");
        assert_eq!(text(string_mask(Some(&s("secret")), b"*", 1)), "s****t");
        assert_eq!(text(string_abbreviate(Some(&s("abcdefgh")), 6)), "abc...");
        assert_eq!(text(string_abbreviate(Some(&s("abcdefgh")), 2)), "...");
        assert_eq!(text(string_hide(Some(&s("abcdef")), b"#", 1, 2)), "a###ef");
        assert_eq!(string_scan_int(Some(&s("x-42y7"))), -42);
        assert_eq!(string_to_number(Some(&s("  -1.5e2xyz"))), -150.0);
        assert_eq!(string_to_number(Some(&s("1."))), 1.0);
        assert_eq!(text(string_to_ordinal(Some(&s("112")))), "112th");
        assert_eq!(text(string_to_ordinal(Some(&s("23")))), "23rd");
        assert_eq!(text(string_number_lines(Some(&s("a\n")))), "1: a\n2: ");
        assert_eq!(text(string_title_smart(Some(&s("the lord of the rings")))), "The Lord of the Rings");
        assert_eq!(text(string_camel_to_words(Some(&s("parseHTMLString")))), "parse HTML String");
        assert_eq!(text(string_truncate_words(Some(&s("  one  two three")), 2)), "one  two");
        assert_eq!(text(string_run_length_decode(Some(&s("3a0b2")))), "aaab");
        assert_eq!(text(string_reverse_words(Some(&s(" one two\u{2003}three ")))), "three two one");
        assert!(string_repeat_char(0xD800, 2).is_none());
        assert_eq!(text(string_repeat_char(0xE9, 2)), "\u{e9}\u{e9}");
        let many: Vec<String> = (0..300).map(|i| format!("w{i:03}")).collect();
        let mut rev = many.clone();
        rev.reverse();
        assert_eq!(text(string_sort_words(Some(&s(&rev.join(" "))))), many.join(" "));
    }
}
